use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, Rgb, RgbImage};
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Tensor;
use serde::Serialize;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use crate::ai::build_ort_session;
use crate::ai::ogkalu::Rect;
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

static PPOCR_ENGINE: Mutex<Option<PpOcrEngine>> = Mutex::new(None);

pub(crate) fn reset_session() {
    if let Ok(mut guard) = PPOCR_ENGINE.lock() {
        *guard = None;
    }
}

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

fn lock_or_init_engine() -> Result<std::sync::MutexGuard<'static, Option<PpOcrEngine>>, String> {
    let mut guard = PPOCR_ENGINE
        .lock()
        .map_err(|_| "PP-OCRv4 engine lock poisoned.".to_string())?;
    if guard.is_some() {
        return Ok(guard);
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

    // PP-OCRv4 runs on dynamic-shape text crops (e.g. 64x96, 48x112). Running these lightweight
    // 5-7 MB models on CPU avoids DirectML's ~150-250ms per-shape GPU shader recompilation (~10x faster).
    let cpu_threads = std::thread::available_parallelism()
        .map(|n| (n.get() / 2).clamp(2, 4))
        .unwrap_or(4);
    let (det, _det_ep) =
        build_ort_session(&det_path, GraphOptimizationLevel::Level3, cpu_threads, false, "PP-OCR det")?;
    let (rec, _rec_ep) =
        build_ort_session(&rec_path, GraphOptimizationLevel::Level3, cpu_threads, false, "PP-OCR rec")?;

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
    *guard = Some(PpOcrEngine {
        det,
        rec,
        det_input_name,
        rec_input_name,
        vocab,
    });
    Ok(guard)
}

// --- 1:1 Python OCR crop preprocessing & normalization (YuchiClean/services/ocr.py) ---

fn rgb_to_gray_vec(rgb: &RgbImage) -> Vec<u8> {
    let raw = rgb.as_raw();
    let mut gray = Vec::with_capacity((rgb.width() * rgb.height()) as usize);
    for px in raw.chunks_exact(3) {
        let g = (0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32).round();
        gray.push(g.clamp(0.0, 255.0) as u8);
    }
    gray
}

fn percentile_u8(sorted: &[u8], pct: f32) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0] as f32;
    }
    let pos = (pct / 100.0) * (sorted.len() - 1) as f32;
    let lo = pos.floor() as usize;
    let hi = pos.ceil().min((sorted.len() - 1) as f32) as usize;
    let frac = pos - lo as f32;
    sorted[lo] as f32 * (1.0 - frac) + sorted[hi] as f32 * frac
}

/// Detect dark bubbles (light text on dark background) matching `ocr.py::is_dark_bubble`.
pub fn is_dark_bubble(gray: &[u8], w: usize, h: usize) -> bool {
    if gray.is_empty() || w == 0 || h == 0 {
        return false;
    }
    let ring = (w.min(h) / 8).clamp(1, 3);
    let mut border_pixels = Vec::with_capacity(2 * ring * (w + h));
    for y in 0..ring.min(h) {
        border_pixels.extend_from_slice(&gray[y * w..(y + 1) * w]);
    }
    for y in h.saturating_sub(ring)..h {
        border_pixels.extend_from_slice(&gray[y * w..(y + 1) * w]);
    }
    for y in 0..h {
        for x in 0..ring.min(w) {
            border_pixels.push(gray[y * w + x]);
        }
        for x in w.saturating_sub(ring)..w {
            border_pixels.push(gray[y * w + x]);
        }
    }
    border_pixels.sort_unstable();
    let border_median = percentile_u8(&border_pixels, 50.0);

    let mut all_sorted = gray.to_vec();
    all_sorted.sort_unstable();
    let overall_median = percentile_u8(&all_sorted, 50.0);
    let p97 = percentile_u8(&all_sorted, 97.0);
    let p10 = percentile_u8(&all_sorted, 10.0);
    let dark_count = gray.iter().filter(|&&v| v < 110).count();
    let dark_ratio = dark_count as f32 / gray.len() as f32;

    let has_light_ink = p97 >= 155.0 && (p97 - p10) >= 65.0;
    if !has_light_ink {
        return false;
    }
    (border_median < 100.0 && overall_median < 110.0) || dark_ratio >= 0.60
}

/// Whiten border-connected bubble frame arcs without clipping compact letters touching the box edge.
/// 1:1 port of `ocr.py::clean_bubble_border_safe`.
pub fn clean_bubble_border_safe(rgb: &RgbImage) -> RgbImage {
    let (w_u32, h_u32) = rgb.dimensions();
    let w = w_u32 as usize;
    let h = h_u32 as usize;
    if h < 12 || w < 12 {
        return rgb.clone();
    }
    let gray = rgb_to_gray_vec(rgb);
    let n = w * h;
    let mut visited = vec![false; n];
    let mut remove_mask = vec![false; n];
    let mut any_removed = false;
    let max_dim = w.max(h) as f32;
    let mut queue = VecDeque::new();
    let mut comp_pixels = Vec::new();

    for sy in 0..h {
        for sx in 0..w {
            let start = sy * w + sx;
            if visited[start] || gray[start] >= 155 {
                continue;
            }
            visited[start] = true;
            queue.clear();
            comp_pixels.clear();
            queue.push_back((sx, sy));

            let (mut min_x, mut max_x) = (sx, sx);
            let (mut min_y, mut max_y) = (sy, sy);

            while let Some((cx, cy)) = queue.pop_front() {
                comp_pixels.push(cy * w + cx);
                min_x = min_x.min(cx);
                max_x = max_x.max(cx);
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);

                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = cx as isize + dx;
                        let ny = cy as isize + dy;
                        if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                            let nidx = ny as usize * w + nx as usize;
                            if !visited[nidx] && gray[nidx] < 155 {
                                visited[nidx] = true;
                                queue.push_back((nx as usize, ny as usize));
                            }
                        }
                    }
                }
            }

            let cw = max_x - min_x + 1;
            let ch = max_y - min_y + 1;
            let area = comp_pixels.len();
            let touches_border = min_x == 0 || min_y == 0 || (min_x + cw >= w) || (min_y + ch >= h);
            if !touches_border {
                continue;
            }

            // 1) Long perimeter frame spanning >= 62% of crop width or height
            let spans_side = (cw as f32 >= 0.62 * w as f32) || (ch as f32 >= 0.62 * h as f32);
            // 2) Thin 1-3px sliced border sliver flush against the crop edge
            let thin_edge_sliver = (cw <= 3 && ch >= 10 && (min_x == 0 || min_x + cw >= w))
                || (ch <= 3 && cw >= 10 && (min_y == 0 || min_y + ch >= h));
            // 3) Curved bubble corner arc hugging the edge: large span but hollow bounding box
            let fill_ratio = area as f32 / (cw * ch).max(1) as f32;
            let touches_corner = (min_x == 0 && min_y == 0)
                || (min_x + cw >= w && min_y == 0)
                || (min_x == 0 && min_y + ch >= h)
                || (min_x + cw >= w && min_y + ch >= h);
            let corner_arc =
                cw.max(ch) as f32 >= 0.42 * max_dim && fill_ratio < 0.34 && touches_corner;

            if spans_side || thin_edge_sliver || corner_arc {
                for &pidx in &comp_pixels {
                    remove_mask[pidx] = true;
                }
                any_removed = true;
            }
        }
    }

    if !any_removed {
        return rgb.clone();
    }

    // Softly include 1px anti-aliased fringe of removed frame pixels only
    let mut out = rgb.clone();
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let mut whiten = remove_mask[idx];
            if !whiten && gray[idx] < 215 && gray[idx] >= 155 {
                'fringe: for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        let nx = x as isize + dx;
                        let ny = y as isize + dy;
                        if nx >= 0
                            && ny >= 0
                            && (nx as usize) < w
                            && (ny as usize) < h
                            && remove_mask[ny as usize * w + nx as usize]
                        {
                            whiten = true;
                            break 'fringe;
                        }
                    }
                }
            }
            if whiten {
                out.put_pixel(x as u32, y as u32, Rgb([255, 255, 255]));
            }
        }
    }
    out
}

/// Auto-invert dark bubbles, safely clean border frames, upscale tiny crops, and add white padding.
/// 1:1 port of `ocr.py::preprocess_ocr_crop`.
pub fn preprocess_ocr_crop(
    crop: &RgbImage,
    pad: u32,
    min_short_side: u32,
    clean_border: bool,
) -> RgbImage {
    let mut work = crop.clone();
    let (w, h) = work.dimensions();
    let gray = rgb_to_gray_vec(&work);
    if is_dark_bubble(&gray, w as usize, h as usize) {
        for b in work.as_mut() {
            *b = 255 - *b;
        }
    }
    if clean_border {
        work = clean_bubble_border_safe(&work);
    }

    let (cw, ch) = work.dimensions();
    if cw.min(ch) < min_short_side || cw.max(ch) < 160 {
        let scale = (2000.0 / cw.max(ch).max(1) as f32).min(2.0);
        if scale > 1.05 {
            let nw = ((cw as f32 * scale).round() as u32).max(1);
            let nh = ((ch as f32 * scale).round() as u32).max(1);
            work = image::imageops::resize(&work, nw, nh, FilterType::CatmullRom);
        }
    }

    if pad > 0 {
        let (pw, ph) = work.dimensions();
        let mut padded = RgbImage::from_pixel(pw + pad * 2, ph + pad * 2, Rgb([255, 255, 255]));
        image::imageops::overlay(&mut padded, &work, pad as i64, pad as i64);
        padded
    } else {
        work
    }
}

/// Normalize line-break hyphenations and fullwidth ellipsis/punctuation for clean Latin/English OCR output.
/// 1:1 port of `ocr.py::normalize_ocr_text`.
pub fn normalize_ocr_text(text: &str) -> String {
    let trimmed = text.replace("\r\n", "\n").replace('\r', "\n");
    let raw_lines: Vec<&str> = trimmed
        .split('\n')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if raw_lines.is_empty() {
        return String::new();
    }

    // Rejoin broken words across line breaks (e.g. "CIVILI-\nZATION" -> "CIVILIZATION")
    let mut merged = String::new();
    for line in raw_lines {
        if merged.is_empty() {
            merged.push_str(line);
            continue;
        }
        let ends_with_word_hyphen = merged.ends_with('-') && {
            let prefix = &merged[..merged.len() - 1];
            let trailing_alpha = prefix
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_alphabetic())
                .count();
            trailing_alpha >= 2
        };
        let starts_with_word = line
            .chars()
            .take_while(|c| c.is_ascii_alphabetic())
            .count()
            >= 2;
        if ends_with_word_hyphen && starts_with_word {
            merged.pop();
            merged.push_str(line);
        } else {
            merged.push(' ');
            merged.push_str(line);
        }
    }

    let has_cjk = merged.chars().any(|c| {
        let u = c as u32;
        (0x3040..=0x30FF).contains(&u) || (0x3400..=0x9FFF).contains(&u)
    });

    let normalized = if !has_cjk {
        let replaced = merged
            .replace('．', ".")
            .replace('…', "...")
            .replace(['’', '‘'], "'")
            .replace(['“', '”'], "\"");
        // Remove whitespace directly before .,!?;:
        let mut compact = String::with_capacity(replaced.len());
        for ch in replaced.chars() {
            if matches!(ch, '.' | ',' | '!' | '?' | ';' | ':') {
                while compact.ends_with(' ') {
                    compact.pop();
                }
            }
            compact.push(ch);
        }
        compact
    } else {
        merged
    };

    // Collapse runs of whitespace into a single space
    normalized.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// AutoOCRProvider Latin/punctuation readability check (1:1 port of `ocr.py:419-423`).
pub fn is_plausible_latin_ocr(text: &str, confidence: Option<f32>) -> bool {
    let probe = text.trim();
    if probe.is_empty() {
        return false;
    }
    let letters = probe.chars().filter(|c| c.is_alphabetic()).count();
    let latin = probe.chars().filter(|c| c.is_ascii_alphabetic()).count();
    let mut run = 0usize;
    let mut has_two_latin = false;
    for ch in probe.chars() {
        if ch.is_ascii_alphabetic() {
            run += 1;
            if run >= 2 {
                has_two_latin = true;
                break;
            }
        } else {
            run = 0;
        }
    }
    let is_dots = probe.len() >= 2 && probe.chars().all(|c| c == '.' || c == '…');
    let is_excl = !probe.is_empty()
        && probe.chars().count() <= 3
        && probe.chars().all(|c| c == '!' || c == '?');
    let pure_punct = (is_dots || is_excl) && confidence.unwrap_or(1.0) >= 0.50;
    (has_two_latin && letters >= 2 && (latin as f32 / letters.max(1) as f32) >= 0.8) || pure_punct
}

/// CTC greedy decoder matching `ppocr_v4_en._recognize_strip`.
pub fn ctc_greedy_decode(
    probs: &[f32],
    time_steps: usize,
    num_classes: usize,
    vocab: &[String],
) -> (String, f32) {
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

#[derive(Debug, Clone)]
pub struct TextCropProbe {
    pub det_box_count: usize,
    pub det_max_prob: f32,
    pub rec_text: String,
    pub rec_conf: f32,
}

fn detect_text_boxes_with_stats(
    det: &mut Session,
    input_name: &str,
    rgb: &RgbImage,
) -> Result<(Vec<Rect>, f32), String> {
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
        return Ok((Vec::new(), 0.0));
    }

    let mut max_prob = 0.0f32;
    for &p in &prob_map[..plane] {
        if p > max_prob {
            max_prob = p;
        }
    }

    // 8-connected components on thresholded probability map (> 0.30) + analytical unclip (1.60)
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

                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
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
            let ex1 = (((max_x + 1) as f32 + dist) * scale_x)
                .ceil()
                .min(src_w as f32) as u32;
            let ey1 = (((max_y + 1) as f32 + dist) * scale_y)
                .ceil()
                .min(src_h as f32) as u32;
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
        return Ok((boxes, max_prob));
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
        let same_line = grouped
            .last()
            .map(|line| {
                let avg_y: f32 =
                    line.iter().map(|r| r.y as f32 + r.h as f32 * 0.5).sum::<f32>()
                        / line.len() as f32;
                (cy - avg_y).abs() <= line_tol
            })
            .unwrap_or(false);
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
    Ok((ordered, max_prob))
}

fn detect_text_boxes(
    det: &mut Session,
    input_name: &str,
    rgb: &RgbImage,
) -> Result<Vec<Rect>, String> {
    detect_text_boxes_with_stats(det, input_name, rgb).map(|(boxes, _)| boxes)
}

/// Lightweight multilingual text verification probe (`ch_PP-OCRv4_det` DBNet++ + `en_PP-OCRv4_rec`)
/// for verifying uncertain `text_free` candidates and identifying tiny margin page numbers.
pub fn probe_text_crop(crop: &RgbImage) -> Result<TextCropProbe, String> {
    let (cw, ch) = crop.dimensions();
    if cw < 3 || ch < 3 {
        return Ok(TextCropProbe {
            det_box_count: 0,
            det_max_prob: 0.0,
            rec_text: String::new(),
            rec_conf: 0.0,
        });
    }
    let gray = rgb_to_gray_vec(crop);
    let g_min = gray.iter().copied().min().unwrap_or(255);
    let g_max = gray.iter().copied().max().unwrap_or(255);
    if g_max.saturating_sub(g_min) < 12 {
        return Ok(TextCropProbe {
            det_box_count: 0,
            det_max_prob: 0.0,
            rec_text: String::new(),
            rec_conf: 0.0,
        });
    }

    // Pad with white border & upscale tiny crops cleanly without border-stripping (preserves thin edge letters)
    let rgb = preprocess_ocr_crop(crop, 16, 48, false);

    let mut engine_guard = lock_or_init_engine()?;
    let engine = engine_guard
        .as_mut()
        .ok_or_else(|| "PP-OCRv4 engine failed to initialize.".to_string())?;
    let PpOcrEngine {
        det,
        rec,
        det_input_name,
        rec_input_name,
        vocab,
    } = &mut *engine;

    let (boxes, det_max_prob) = detect_text_boxes_with_stats(det, det_input_name, &rgb)?;

    let mut best_text = String::new();
    let mut best_conf = 0.0f32;
    if !boxes.is_empty() {
        let mut parts = Vec::new();
        let mut conf_sum = 0.0f32;
        let mut conf_n = 0usize;
        for rect in boxes.iter().take(2) {
            let sub = rgb.view(rect.x, rect.y, rect.w, rect.h).to_image();
            if let Ok((txt, conf)) = recognize_strip(rec, rec_input_name, vocab, &sub, true) {
                if !txt.is_empty() && conf >= 0.30 {
                    parts.push(txt);
                    conf_sum += conf;
                    conf_n += 1;
                }
            }
        }
        if conf_n > 0 {
            best_text = parts.join(" ");
            best_conf = conf_sum / conf_n as f32;
        }
    }
    if best_text.is_empty() {
        if let Ok((txt, conf)) = recognize_strip(rec, rec_input_name, vocab, &rgb, false) {
            if !txt.is_empty() && conf >= 0.30 {
                best_text = txt;
                best_conf = conf;
            }
        }
    }

    Ok(TextCropProbe {
        det_box_count: boxes.len(),
        det_max_prob,
        rec_text: best_text,
        rec_conf: best_conf,
    })
}

fn recognize_strip(
    rec: &mut Session,
    input_name: &str,
    vocab: &[String],
    strip: &RgbImage,
    allow_rotate_vertical: bool,
) -> Result<(String, f32), String> {
    let (w, h) = strip.dimensions();
    if w < 2 || h < 2 {
        return Ok((String::new(), 0.0));
    }
    let oriented = if allow_rotate_vertical && h as f32 / (w.max(1) as f32) >= 1.8 {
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
    let raw_rgb = img.to_rgb8();
    let gray_check = rgb_to_gray_vec(&raw_rgb);
    let g_min = gray_check.iter().copied().min().unwrap_or(255);
    let g_max = gray_check.iter().copied().max().unwrap_or(255);
    if g_max.saturating_sub(g_min) < 2 {
        return Ok(OcrOutput {
            engine: "ppocr_v4_en".to_string(),
            text: String::new(),
            confidence: 0.0,
            lines: Vec::new(),
            elapsed_ms: started.elapsed().as_millis(),
        });
    }

    // 1:1 with PPOCRv4EnglishProvider: dark-bubble invert, safe border clean, upscale tiny crops, 14px white pad
    let rgb = preprocess_ocr_crop(&raw_rgb, 14, 64, true);
    let (w, h) = rgb.dimensions();

    let mut engine_guard = lock_or_init_engine()?;
    let engine = engine_guard
        .as_mut()
        .ok_or_else(|| "PP-OCRv4 engine failed to initialize.".to_string())?;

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
            let (txt, conf) = recognize_strip(rec, rec_input_name, vocab, &crop, true)?;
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
        // Fallback for tiny single-word or ellipsis crops where DBNet returns no contour (no vertical rotation!)
        let (txt, conf) = recognize_strip(rec, rec_input_name, vocab, &rgb, false)?;
        if !txt.is_empty() && conf >= 0.30 {
            lines.push(OcrLine {
                text: txt,
                confidence: conf,
                rect: Rect { x: 0, y: 0, w, h },
            });
        }
    }

    // Group fragments sharing the same visual horizontal line with " " and distinct lines with "\n"
    let mut heights: Vec<f32> = lines.iter().map(|l| l.rect.h as f32).collect();
    heights.sort_by(|a, b| a.total_cmp(b));
    let med_h = heights.get(heights.len() / 2).copied().unwrap_or(16.0);
    let line_tol = (med_h * 0.55).max(6.0);

    let mut visual_lines: Vec<Vec<&OcrLine>> = Vec::new();
    for line in &lines {
        let mid_y = line.rect.y as f32 + line.rect.h as f32 * 0.5;
        let same_row = visual_lines.last().map(|row| {
            let ref_mid =
                row.iter().map(|l| l.rect.y as f32 + l.rect.h as f32 * 0.5).sum::<f32>()
                    / row.len() as f32;
            (mid_y - ref_mid).abs() <= line_tol
        });
        if same_row == Some(true) {
            visual_lines.last_mut().unwrap().push(line);
        } else {
            visual_lines.push(vec![line]);
        }
    }
    let raw_joined = visual_lines
        .into_iter()
        .map(|mut row| {
            row.sort_by_key(|l| l.rect.x);
            row.into_iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n");

    let full_text = normalize_ocr_text(&raw_joined);
    let mean_conf = if lines.is_empty() {
        0.0
    } else {
        lines.iter().map(|l| l.confidence).sum::<f32>() / lines.len() as f32
    };

    Ok(OcrOutput {
        engine: "ppocr_v4_en".to_string(),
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
        let probs = vec![
            0.9, 0.1, 0.0, 0.0,
            0.0, 0.9, 0.1, 0.0,
            0.0, 0.8, 0.2, 0.0,
            0.9, 0.0, 0.1, 0.0,
            0.0, 0.0, 0.95, 0.05,
            0.0, 0.0, 0.05, 0.95,
        ];
        let (text, conf) = ctc_greedy_decode(&probs, 6, 4, &vocab);
        assert_eq!(text, "HI!");
        assert!((conf - (0.9 + 0.95 + 0.95) / 3.0).abs() < 1e-4);
    }

    #[test]
    fn normalize_ocr_text_rejoins_hyphenation_and_cleans_punctuation() {
        assert_eq!(
            normalize_ocr_text("THE WORLD'S FOUR\nGREAT CIVILI-\nSATIONS , SO TO SPEAK…"),
            "THE WORLD'S FOUR GREAT CIVILISATIONS, SO TO SPEAK..."
        );
        assert_eq!(normalize_ocr_text("HEY ,  YOU !"), "HEY, YOU!");
    }

    #[test]
    fn plausible_latin_check_matches_python_auto_ocr() {
        assert!(is_plausible_latin_ocr("HEY, YOU!", Some(0.9)));
        assert!(is_plausible_latin_ocr("...", Some(0.75)));
        assert!(!is_plausible_latin_ocr("日本語テスト", Some(0.95)));
        assert!(!is_plausible_latin_ocr("", Some(0.0)));
    }

    #[test]
    fn real_ppocr_v4_models_load_and_run_inference() {
        let dir = model_dir().expect("workspace should resolve");
        if !dir.join(DET_MODEL_NAME).is_file() || !dir.join(REC_MODEL_NAME).is_file() {
            return;
        }
        let blank = DynamicImage::ImageRgb8(RgbImage::from_pixel(160, 64, Rgb([255, 255, 255])));
        let out = recognize_image(&blank).expect("PP-OCRv4 inference should succeed");
        assert_eq!(out.engine, "ppocr_v4_en");
        assert!(out.text.is_empty());

        // Real comic-text tight crop + multi-line + dark bubble test
        let font_bytes = std::fs::read(r"C:\Windows\Fonts\arial.ttf")
            .or_else(|_| std::fs::read(r"C:\Windows\Fonts\segoeui.ttf"));
        if let Ok(font_bytes) = font_bytes {
            let render_bubble = |text: &str, w: u32, h: u32, dark: bool| -> DynamicImage {
                let bg = if dark {
                    image::Rgba([18, 18, 20, 255])
                } else {
                    image::Rgba([255, 255, 255, 255])
                };
                let fg = if dark {
                    [245, 245, 247, 255]
                } else {
                    [17, 18, 22, 255]
                };
                let mut canvas = image::RgbaImage::from_pixel(w, h, bg);
                let opts = crate::typeset::TypesetOptions {
                    padding: 2.0,
                    auto_fit: true,
                    minimum_size: 10.0,
                    ..Default::default()
                };
                let _ = crate::typeset::render_typeset_ex(
                    &mut canvas,
                    &font_bytes,
                    text,
                    Rect { x: 0, y: 0, w, h },
                    Some(26.0),
                    fg,
                    None,
                    1.12,
                    &opts,
                )
                .expect("typeset render");
                DynamicImage::ImageRgba8(canvas)
            };

            // 1) Tight crop like #14 ("HEY, YOU!")
            let tight = render_bubble("HEY, YOU!", 120, 40, false);
            let out_tight = recognize_image(&tight).expect("tight crop OCR");
            assert!(
                out_tight.text.to_ascii_uppercase().contains("HEY")
                    && out_tight.text.to_ascii_uppercase().contains("YOU"),
                "Expected 'HEY, YOU!' on tight crop, got: {:?}",
                out_tight.text
            );

            // 2) Multi-line bubble like #11
            let multi = render_bubble(
                "HUH, SEEMS LIKE I CAN READ HIS MIND IF I FOCUS...",
                180,
                220,
                false,
            );
            let out_multi = recognize_image(&multi).expect("multi-line bubble OCR");
            let up = out_multi.text.to_ascii_uppercase();
            assert!(
                up.contains("READ") && up.contains("MIND") && up.contains("FOCUS"),
                "Expected multi-line text, got: {:?}",
                out_multi.text
            );

            // 3) Dark bubble (white text on black)
            let dark_crop = render_bubble("GOTTA GET UP!", 180, 64, true);
            let out_dark = recognize_image(&dark_crop).expect("dark bubble OCR");
            let dup = out_dark.text.to_ascii_uppercase();
            assert!(
                dup.contains("GOTTA") && dup.contains("GET"),
                "Expected dark bubble OCR to invert and read cleanly, got: {:?}",
                out_dark.text
            );
        }
    }
}
