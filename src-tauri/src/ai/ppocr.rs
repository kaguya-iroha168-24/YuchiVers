use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, RgbImage};
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Tensor;
use serde::Serialize;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::ai::ogkalu::Rect;
use crate::ai::ort_environment;
use crate::backend::workspace;

const DET_MODEL_NAME: &str = "ch_PP-OCRv4_det_infer.onnx";
const REC_MODEL_NAME: &str = "en_PP-OCRv4_rec_infer.onnx";
const DICT_FILE_NAME: &str = "en_dict.txt";

const IMAGENET_MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const IMAGENET_STD: [f32; 3] = [0.229, 0.224, 0.225];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrLine {
    pub text: String,
    pub confidence: f32,
    pub rect: Rect,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrOutput {
    pub engine: String,
    pub text: String,
    pub confidence: f32,
    pub lines: Vec<OcrLine>,
    pub elapsed_ms: u128,
}

struct PpOcrEngine {
    det: Session,
    rec: Session,
    det_input_name: String,
    rec_input_name: String,
    vocab: Vec<String>,
}

static PPOCR_ENGINE: OnceLock<Mutex<PpOcrEngine>> = OnceLock::new();

pub fn model_dir() -> Result<PathBuf, String> {
    Ok(workspace()?.join("resources/models/ppocr_v4_en"))
}

pub fn load_vocab(dict_path: &Path, num_classes: usize) -> Result<Vec<String>, String> {
    let raw = std::fs::read_to_string(dict_path)
        .map_err(|e| format!("Failed reading PP-OCR dictionary: {e}"))?;
    // PaddleOCR CTC convention: index 0 = blank, 1..N = dict lines, optional trailing space
    let mut chars = Vec::with_capacity(num_classes.max(97));
    chars.push(String::new());
    for line in raw.lines() {
        chars.push(line.to_string());
    }
    while chars.len() < num_classes {
        chars.push(" ".to_string());
    }
    Ok(chars)
}

fn get_or_init_engine() -> Result<&'static Mutex<PpOcrEngine>, String> {
    if let Some(existing) = PPOCR_ENGINE.get() {
        return Ok(existing);
    }
    let dir = model_dir()?;
    let det_path = dir.join(DET_MODEL_NAME);
    let rec_path = dir.join(REC_MODEL_NAME);
    let dict_path = dir.join(DICT_FILE_NAME);
    if !det_path.is_file() || !rec_path.is_file() || !dict_path.is_file() {
        return Err(format!(
            "PP-OCRv4 English ONNX model files missing in {}",
            dir.display()
        ));
    }

    let env = ort_environment()?;
    let det = Session::builder(env)
        .map_err(|e| format!("Failed creating PP-OCR det builder: {e}"))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| format!("Failed setting PP-OCR det opt level: {e}"))?
        .with_intra_threads(2)
        .map_err(|e| format!("Failed setting PP-OCR det threads: {e}"))?
        .with_inter_threads(1)
        .map_err(|e| format!("Failed setting PP-OCR det inter threads: {e}"))?
        .commit_from_file(&det_path)
        .map_err(|e| format!("Failed loading PP-OCR det model: {e}"))?;

    let rec = Session::builder(env)
        .map_err(|e| format!("Failed creating PP-OCR rec builder: {e}"))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| format!("Failed setting PP-OCR rec opt level: {e}"))?
        .with_intra_threads(2)
        .map_err(|e| format!("Failed setting PP-OCR rec threads: {e}"))?
        .with_inter_threads(1)
        .map_err(|e| format!("Failed setting PP-OCR rec inter threads: {e}"))?
        .commit_from_file(&rec_path)
        .map_err(|e| format!("Failed loading PP-OCR rec model: {e}"))?;

    let det_input_name = det
        .inputs()
        .first()
        .map(|i| i.name().to_string())
        .unwrap_or_else(|| "x".to_string());
    let rec_input_name = rec
        .inputs()
        .first()
        .map(|i| i.name().to_string())
        .unwrap_or_else(|| "x".to_string());

    let vocab = load_vocab(&dict_path, 97)?;
    let _ = PPOCR_ENGINE.set(Mutex::new(PpOcrEngine {
        det,
        rec,
        det_input_name,
        rec_input_name,
        vocab,
    }));
    PPOCR_ENGINE
        .get()
        .ok_or_else(|| "Failed storing PP-OCRv4 engine singleton.".to_string())
}

/// CTC greedy decoder matching `ppocr_v4_en._recognize_strip`.
pub fn ctc_greedy_decode(probs: &[f32], time_steps: usize, num_classes: usize, vocab: &[String]) -> (String, f32) {
    if time_steps == 0 || num_classes == 0 || probs.len() < time_steps * num_classes {
        return (String::new(), 0.0);
    }
    let mut text = String::new();
    let mut conf_sum = 0.0f32;
    let mut conf_count = 0usize;
    let mut prev_idx: Option<usize> = None;

    for t in 0..time_steps {
        let row = &probs[t * num_classes..(t + 1) * num_classes];
        let mut best_i = 0usize;
        let mut best_p = f32::NEG_INFINITY;
        for (i, &p) in row.iter().enumerate() {
            if p > best_p {
                best_p = p;
                best_i = i;
            }
        }
        if best_i != 0 && prev_idx != Some(best_i) && best_i < vocab.len() {
            text.push_str(&vocab[best_i]);
            conf_sum += best_p;
            conf_count += 1;
        }
        prev_idx = Some(best_i);
    }

    let trimmed = text.trim().to_string();
    let mean_conf = if conf_count > 0 {
        conf_sum / conf_count as f32
    } else {
        0.0
    };
    (trimmed, mean_conf)
}

fn detect_text_boxes(
    det: &mut Session,
    input_name: &str,
    rgb: &RgbImage,
) -> Result<Vec<Rect>, String> {
    let (src_w, src_h) = rgb.dimensions();
    let max_side = src_w.max(src_h);
    let ratio = if max_side > 960 {
        960.0 / max_side as f32
    } else {
        1.0
    };
    let resize_w = (((src_w as f32 * ratio) / 32.0).round() as u32 * 32).max(32);
    let resize_h = (((src_h as f32 * ratio) / 32.0).round() as u32 * 32).max(32);

    let resized = image::imageops::resize(rgb, resize_w, resize_h, FilterType::Triangle);
    let rw = resize_w as usize;
    let rh = resize_h as usize;
    let plane = rw * rh;
    let mut inp = vec![0.0f32; 3 * plane];
    let raw = resized.as_raw();
    // PP-OCRv4 det expects BGR channel order (matching OpenCV in ppocr_v4_en.py)
    for idx in 0..plane {
        let base = idx * 3;
        let r = raw[base] as f32 / 255.0;
        let g = raw[base + 1] as f32 / 255.0;
        let b = raw[base + 2] as f32 / 255.0;
        inp[idx] = (b - IMAGENET_MEAN[0]) / IMAGENET_STD[0];
        inp[plane + idx] = (g - IMAGENET_MEAN[1]) / IMAGENET_STD[1];
        inp[2 * plane + idx] = (r - IMAGENET_MEAN[2]) / IMAGENET_STD[2];
    }

    let tensor = Tensor::from_array(([1usize, 3, rh, rw], inp))
        .map_err(|e| format!("Failed creating PP-OCR det tensor: {e}"))?;
    let outputs = det
        .run(ort::inputs![input_name => tensor])
        .map_err(|e| format!("PP-OCR det inference failed: {e}"))?;
    let (_shape, prob_map) = outputs[0]
        .try_extract_tensor::<f32>()
        .map_err(|e| format!("Failed extracting PP-OCR det output: {e}"))?;

    if prob_map.len() < plane {
        return Ok(Vec::new());
    }

    // Connected components on thresholded probability map (> 0.30) + analytical unclip (1.60)
    let mut visited = vec![false; plane];
    let mut queue = VecDeque::new();
    let mut boxes: Vec<Rect> = Vec::new();
    let scale_x = src_w as f32 / rw as f32;
    let scale_y = src_h as f32 / rh as f32;

    for y in 0..rh {
        for x in 0..rw {
            let start = y * rw + x;
            if visited[start] || prob_map[start] <= 0.30 {
                continue;
            }
            visited[start] = true;
            queue.push_back((x, y));

            let (mut min_x, mut max_x) = (x, x);
            let (mut min_y, mut max_y) = (y, y);
            let mut prob_sum = 0.0f32;
            let mut pixel_count = 0usize;

            while let Some((cx, cy)) = queue.pop_front() {
                let p = prob_map[cy * rw + cx];
                prob_sum += p;
                pixel_count += 1;
                min_x = min_x.min(cx);
                max_x = max_x.max(cx);
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);

                for (dx, dy) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
                    let nx = cx as isize + dx;
                    let ny = cy as isize + dy;
                    if nx >= 0 && ny >= 0 && (nx as usize) < rw && (ny as usize) < rh {
                        let nidx = ny as usize * rw + nx as usize;
                        if !visited[nidx] && prob_map[nidx] > 0.30 {
                            visited[nidx] = true;
                            queue.push_back((nx as usize, ny as usize));
                        }
                    }
                }
            }

            let bw = (max_x - min_x + 1) as f32;
            let bh = (max_y - min_y + 1) as f32;
            if bw.min(bh) < 2.5 || pixel_count < 4 {
                continue;
            }
            let mean_score = prob_sum / pixel_count as f32;
            if mean_score < 0.50 {
                continue;
            }

            // Analytical unclip matching ppocr_v4_en.py
            let area = bw * bh;
            let perim = 2.0 * (bw + bh);
            let dist = (area * 1.60) / perim.max(1e-6);
            let ex0 = ((min_x as f32 - dist) * scale_x).floor().max(0.0) as u32;
            let ey0 = ((min_y as f32 - dist) * scale_y).floor().max(0.0) as u32;
            let ex1 = (((max_x + 1) as f32 + dist) * scale_x).ceil().min(src_w as f32) as u32;
            let ey1 = (((max_y + 1) as f32 + dist) * scale_y).ceil().min(src_h as f32) as u32;
            let w_est = ex1.saturating_sub(ex0);
            let h_est = ey1.saturating_sub(ey0);
            if w_est >= 4 && h_est >= 4 {
                boxes.push(Rect {
                    x: ex0,
                    y: ey0,
                    w: w_est,
                    h: h_est,
                });
                if boxes.len() >= 200 {
                    break;
                }
            }
        }
        if boxes.len() >= 200 {
            break;
        }
    }

    if boxes.is_empty() {
        return Ok(boxes);
    }

    // Sort top-to-bottom, grouping horizontal fragments on the same visual line left-to-right
    boxes.sort_by(|a, b| {
        let ay = a.y as f32 + a.h as f32 * 0.5;
        let by = b.y as f32 + b.h as f32 * 0.5;
        ay.total_cmp(&by).then_with(|| a.x.cmp(&b.x))
    });

    let mut heights: Vec<f32> = boxes.iter().map(|b| b.h as f32).collect();
    heights.sort_by(|a, b| a.total_cmp(b));
    let med_h = heights[heights.len() / 2];
    let line_tol = (med_h * 0.55).max(6.0);

    let mut grouped: Vec<Vec<Rect>> = Vec::new();
    for b in boxes {
        let cy = b.y as f32 + b.h as f32 * 0.5;
        let same_line = grouped.last().map(|line| {
            let avg_y: f32 = line.iter().map(|r| r.y as f32 + r.h as f32 * 0.5).sum::<f32>() / line.len() as f32;
            (cy - avg_y).abs() <= line_tol
        }).unwrap_or(false);
        if same_line {
            grouped.last_mut().unwrap().push(b);
        } else {
            grouped.push(vec![b]);
        }
    }

    let mut ordered = Vec::new();
    for mut line in grouped {
        line.sort_by_key(|r| r.x);
        ordered.extend(line);
    }
    Ok(ordered)
}

fn recognize_strip(
    rec: &mut Session,
    input_name: &str,
    vocab: &[String],
    strip: &RgbImage,
) -> Result<(String, f32), String> {
    let (w, h) = strip.dimensions();
    if w < 2 || h < 2 {
        return Ok((String::new(), 0.0));
    }
    let oriented = if h as f32 / (w.max(1) as f32) >= 1.8 {
        image::imageops::rotate270(strip)
    } else {
        strip.clone()
    };
    let (ow, oh) = oriented.dimensions();
    let img_h = 48u32;
    let ratio = ow as f32 / oh as f32;
    let target_w = ((img_h as f32 * ratio).ceil() as u32).clamp(16, 1280);
    let filter = if oh < img_h {
        FilterType::CatmullRom
    } else {
        FilterType::Triangle
    };
    let resized = image::imageops::resize(&oriented, target_w, img_h, filter);

    let tw = target_w as usize;
    let th = img_h as usize;
    let plane = tw * th;
    let mut inp = vec![0.0f32; 3 * plane];
    let raw = resized.as_raw();
    for idx in 0..plane {
        let base = idx * 3;
        let r = raw[base] as f32 / 255.0;
        let g = raw[base + 1] as f32 / 255.0;
        let b = raw[base + 2] as f32 / 255.0;
        inp[idx] = (b - 0.5) / 0.5;
        inp[plane + idx] = (g - 0.5) / 0.5;
        inp[2 * plane + idx] = (r - 0.5) / 0.5;
    }

    let tensor = Tensor::from_array(([1usize, 3, th, tw], inp))
        .map_err(|e| format!("Failed creating PP-OCR rec tensor: {e}"))?;
    let outputs = rec
        .run(ort::inputs![input_name => tensor])
        .map_err(|e| format!("PP-OCR rec inference failed: {e}"))?;
    let (shape, probs) = outputs[0]
        .try_extract_tensor::<f32>()
        .map_err(|e| format!("Failed extracting PP-OCR rec output: {e}"))?;

    let dims: &[i64] = shape;
    if dims.len() < 3 {
        return Ok((String::new(), 0.0));
    }
    let time_steps = dims[1].max(0) as usize;
    let num_classes = dims[2].max(0) as usize;
    Ok(ctc_greedy_decode(probs, time_steps, num_classes, vocab))
}

pub fn recognize_image(img: &DynamicImage) -> Result<OcrOutput, String> {
    let started = Instant::now();
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    let engine_mutex = get_or_init_engine()?;
    let mut engine = engine_mutex
        .lock()
        .map_err(|_| "PP-OCRv4 engine lock poisoned.".to_string())?;

    let PpOcrEngine {
        det,
        rec,
        det_input_name,
        rec_input_name,
        vocab,
    } = &mut *engine;

    let boxes = detect_text_boxes(det, det_input_name, &rgb)?;
    let mut lines: Vec<OcrLine> = Vec::new();

    if !boxes.is_empty() {
        for rect in boxes {
            let crop = rgb.view(rect.x, rect.y, rect.w, rect.h).to_image();
            let (txt, conf) = recognize_strip(rec, rec_input_name, vocab, &crop)?;
            if !txt.is_empty() && conf >= 0.30 {
                lines.push(OcrLine {
                    text: txt,
                    confidence: conf,
                    rect,
                });
            }
        }
    }

    if lines.is_empty() && w >= 4 && h >= 4 {
        let (txt, conf) = recognize_strip(rec, rec_input_name, vocab, &rgb)?;
        if !txt.is_empty() && conf >= 0.30 {
            lines.push(OcrLine {
                text: txt,
                confidence: conf,
                rect: Rect { x: 0, y: 0, w, h },
            });
        }
    }

    let full_text = lines
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let mean_conf = if lines.is_empty() {
        0.0
    } else {
        lines.iter().map(|l| l.confidence).sum::<f32>() / lines.len() as f32
    };

    Ok(OcrOutput {
        engine: "ppocr_v4_en_rust".to_string(),
        text: full_text,
        confidence: mean_conf,
        lines,
        elapsed_ms: started.elapsed().as_millis(),
    })
}

#[tauri::command]
pub(crate) async fn ocr_image_rust(
    image_path: String,
    rect: Option<Rect>,
) -> Result<OcrOutput, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut img = image::open(Path::new(&image_path))
            .map_err(|e| format!("Failed opening image '{image_path}': {e}"))?;
        if let Some(r) = rect {
            let (iw, ih) = img.dimensions();
            let x = r.x.min(iw.saturating_sub(1));
            let y = r.y.min(ih.saturating_sub(1));
            let w = r.w.min(iw.saturating_sub(x)).max(1);
            let h = r.h.min(ih.saturating_sub(y)).max(1);
            img = img.crop_imm(x, y, w, h);
        }
        recognize_image(&img)
    })
    .await
    .map_err(|e| format!("PP-OCR worker failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctc_decoder_collapses_repeats_and_blanks() {
        let vocab = vec!["".into(), "H".into(), "I".into(), "!".into()];
        // Sequence: blank, H, H, blank, I, ! -> "HI!"
        let probs = vec![
            0.9, 0.1, 0.0, 0.0, // blank
            0.0, 0.9, 0.1, 0.0, // H
            0.0, 0.8, 0.2, 0.0, // H (repeat collapsed)
            0.9, 0.0, 0.1, 0.0, // blank
            0.0, 0.0, 0.95, 0.05, // I
            0.0, 0.0, 0.05, 0.95, // !
        ];
        let (text, conf) = ctc_greedy_decode(&probs, 6, 4, &vocab);
        assert_eq!(text, "HI!");
        assert!((conf - (0.9 + 0.95 + 0.95) / 3.0).abs() < 1e-4);
    }

    #[test]
    fn real_ppocr_v4_models_load_and_run_inference() {
        let dir = model_dir().expect("workspace should resolve");
        if !dir.join(DET_MODEL_NAME).is_file() || !dir.join(REC_MODEL_NAME).is_file() {
            return;
        }
        let blank = DynamicImage::ImageRgb8(RgbImage::from_pixel(160, 64, image::Rgb([255, 255, 255])));
        let out = recognize_image(&blank).expect("PP-OCRv4 inference should succeed");
        assert_eq!(out.engine, "ppocr_v4_en_rust");
    }
}
