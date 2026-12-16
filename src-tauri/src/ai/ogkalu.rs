use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, RgbImage};
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Tensor;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::backend::workspace;

pub const DETECTOR_NAME: &str = "ogkalu_v4_s_int8";
pub const CONFIDENCE_THRESHOLD: f32 = 0.175;
pub const SFX_CONFIDENCE_THRESHOLD: f32 = 0.19;
pub const MODEL_SHA256: &str = "5fe9e4f576e49d4e7e8b0e029d6d3cdc252abd4694113e1cae120e62c931ea79";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedBox {
    pub rect: Rect,
    pub label: i64,
    pub score: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OgkaluDetectionOutput {
    pub detector: String,
    pub width: u32,
    pub height: u32,
    pub boxes: Vec<DetectedBox>,
}

static OGKALU_SESSION: OnceLock<Mutex<Session>> = OnceLock::new();

pub fn model_path() -> Result<PathBuf, String> {
    Ok(workspace()?.join("resources/models/ogkalu/detector-v4-s_int8.onnx"))
}

pub fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<(), String> {
    let mut file = File::open(path)
        .map_err(|_| "Ogkalu model missing. Restore the resources/models/ogkalu folder.".to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Failed reading Ogkalu model: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = format!("{:x}", hasher.finalize());
    if digest != expected_hex {
        return Err("Ogkalu model checksum mismatch. Restore the verified model.".into());
    }
    Ok(())
}

fn get_or_init_session() -> Result<&'static Mutex<Session>, String> {
    if let Some(existing) = OGKALU_SESSION.get() {
        return Ok(existing);
    }
    let path = model_path()?;
    if !path.is_file() {
        return Err("Ogkalu model missing. Restore the resources/models/ogkalu folder.".into());
    }
    verify_file_sha256(&path, MODEL_SHA256)?;

    let cpu_threads = std::thread::available_parallelism()
        .map(|n| (n.get() / 2).clamp(4, 8))
        .unwrap_or(4);

    let env = crate::ai::ort_environment()?;
    let session = Session::builder(env)
        .map_err(|e| format!("Failed creating ONNX session builder: {e}"))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| format!("Failed setting ONNX optimization level: {e}"))?
        .with_intra_threads(cpu_threads)
        .map_err(|e| format!("Failed setting ONNX intra threads: {e}"))?
        .with_inter_threads(1)
        .map_err(|e| format!("Failed setting ONNX inter threads: {e}"))?
        .commit_from_file(&path)
        .map_err(|e| format!("Failed loading Ogkalu ONNX model: {e}"))?;

    let _ = OGKALU_SESSION.set(Mutex::new(session));
    OGKALU_SESSION
        .get()
        .ok_or_else(|| "Failed to initialize Ogkalu session singleton.".to_string())
}

pub fn box_iou(a: Rect, b: Rect) -> f32 {
    let ix0 = a.x.max(b.x);
    let iy0 = a.y.max(b.y);
    let ix1 = (a.x + a.w).min(b.x + b.w);
    let iy1 = (a.y + a.h).min(b.y + b.h);
    if ix1 <= ix0 || iy1 <= iy0 {
        return 0.0;
    }
    let inter = (ix1 - ix0) as f64 * (iy1 - iy0) as f64;
    let union = (a.w as f64 * a.h as f64) + (b.w as f64 * b.h as f64) - inter;
    if union > 0.0 {
        (inter / union) as f32
    } else {
        0.0
    }
}

/// Exact port of `ogkalu_text._nms_candidates`: deduplicates overlapping detections
/// across label 1 (bubble text) and label 2 (free/SFX text) plus nested low-confidence boxes.
pub fn nms_candidates(mut candidates: Vec<DetectedBox>, iou_threshold: f32) -> Vec<DetectedBox> {
    candidates.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<DetectedBox> = Vec::with_capacity(candidates.len());

    for cand in candidates {
        let r = cand.rect;
        let r_area = (r.w as f64 * r.h as f64).max(1.0);
        let mut duplicate = false;
        for k in &kept {
            if box_iou(r, k.rect) >= iou_threshold {
                duplicate = true;
                break;
            }
            let ix0 = r.x.max(k.rect.x);
            let iy0 = r.y.max(k.rect.y);
            let ix1 = (r.x + r.w).min(k.rect.x + k.rect.w);
            let iy1 = (r.y + r.h).min(k.rect.y + k.rect.h);
            if ix1 > ix0 && iy1 > iy0 {
                let inter = (ix1 - ix0) as f64 * (iy1 - iy0) as f64;
                if cand.score < 0.45
                    && (inter / r_area) >= 0.85
                    && (k.label == cand.label || k.score >= cand.score + 0.10)
                {
                    duplicate = true;
                    break;
                }
            }
        }
        if !duplicate {
            kept.push(cand);
        }
    }
    kept
}

fn rgb_to_nchw_640(tile: &RgbImage) -> Vec<f32> {
    let (tw, th) = tile.dimensions();
    let filter = if tw > 640 || th > 640 {
        FilterType::Triangle
    } else {
        FilterType::CatmullRom
    };
    let resized = image::imageops::resize(tile, 640, 640, filter);
    let plane = 640 * 640;
    let mut tensor = vec![0.0f32; 3 * plane];
    let raw = resized.as_raw();
    for idx in 0..plane {
        let base = idx * 3;
        tensor[idx] = raw[base] as f32 / 255.0;
        tensor[plane + idx] = raw[base + 1] as f32 / 255.0;
        tensor[2 * plane + idx] = raw[base + 2] as f32 / 255.0;
    }
    tensor
}

fn run_tile(
    session: &mut Session,
    tile: &RgbImage,
    include_free_text: bool,
    y_offset: u32,
) -> Result<Vec<DetectedBox>, String> {
    let (tw, th) = tile.dimensions();
    let img_data = rgb_to_nchw_640(tile);
    let img_tensor = Tensor::from_array(([1usize, 3, 640, 640], img_data))
        .map_err(|e| format!("Failed creating image input tensor: {e}"))?;
    let size_tensor = Tensor::from_array(([1usize, 2], vec![tw as i64, th as i64]))
        .map_err(|e| format!("Failed creating orig_target_sizes tensor: {e}"))?;

    let outputs = session
        .run(ort::inputs![
            "images" => img_tensor,
            "orig_target_sizes" => size_tensor,
        ])
        .map_err(|e| format!("Ogkalu ONNX inference failed: {e}"))?;

    let (_l_shape, labels) = outputs[0]
        .try_extract_tensor::<i64>()
        .map_err(|e| format!("Failed extracting labels tensor: {e}"))?;
    let (_b_shape, boxes) = outputs[1]
        .try_extract_tensor::<f32>()
        .map_err(|e| format!("Failed extracting boxes tensor: {e}"))?;
    let (_s_shape, scores) = outputs[2]
        .try_extract_tensor::<f32>()
        .map_err(|e| format!("Failed extracting scores tensor: {e}"))?;

    let count = labels.len().min(scores.len()).min(boxes.len() / 4);
    let mut candidates = Vec::new();
    for i in 0..count {
        let label = labels[i];
        let score = scores[i];
        let allowed = label == 1 || (include_free_text && label == 2);
        let min_thresh = if label == 2 {
            SFX_CONFIDENCE_THRESHOLD
        } else {
            CONFIDENCE_THRESHOLD
        };
        if !allowed || !score.is_finite() || score < min_thresh {
            continue;
        }
        let b = &boxes[i * 4..i * 4 + 4];
        if !b.iter().all(|v| v.is_finite()) {
            continue;
        }
        let left = b[0].floor().max(0.0) as u32;
        let top = b[1].floor().max(0.0) as u32;
        let right = (b[2].ceil().max(0.0) as u32).min(tw);
        let bottom = (b[3].ceil().max(0.0) as u32).min(th);
        if left < right && top < bottom {
            candidates.push(DetectedBox {
                rect: Rect {
                    x: left,
                    y: top + y_offset,
                    w: right - left,
                    h: bottom - top,
                },
                label,
                score,
            });
        }
    }
    Ok(candidates)
}

pub fn detect_text_bubbles_in_image(
    img: &DynamicImage,
    include_free_text: bool,
) -> Result<OgkaluDetectionOutput, String> {
    let rgb = img.to_rgb8();
    let (width, height) = rgb.dimensions();
    let session_mutex = get_or_init_session()?;
    let mut session = session_mutex
        .lock()
        .map_err(|_| "Ogkalu ONNX session lock poisoned.".to_string())?;

    let mut raw_candidates = Vec::new();
    if height > ((width as f64) * 1.85) as u32 && height >= 1400 {
        let tile_h = height.min(((width as f64) * 1.4) as u32).max(800).min(height);
        let stride = (((tile_h as f64) * 0.8) as u32).max(1);
        let mut y_starts: Vec<u32> = Vec::new();
        let mut y = 0u32;
        let max_start = height.saturating_sub(tile_h);
        while y <= max_start {
            y_starts.push(y);
            if y == max_start {
                break;
            }
            y = y.saturating_add(stride);
        }
        if y_starts.last().map(|&last| last + tile_h < height).unwrap_or(true) {
            y_starts.push(max_start);
        }
        for y0 in y_starts {
            let h = tile_h.min(height - y0);
            let tile = rgb.view(0, y0, width, h).to_image();
            raw_candidates.extend(run_tile(&mut session, &tile, include_free_text, y0)?);
        }
    } else {
        raw_candidates.extend(run_tile(&mut session, &rgb, include_free_text, 0)?);
    }

    let boxes = nms_candidates(raw_candidates, 0.55);
    Ok(OgkaluDetectionOutput {
        detector: DETECTOR_NAME.to_string(),
        width,
        height,
        boxes,
    })
}

#[tauri::command]
pub(crate) async fn detect_text_bubbles_rust(
    image_path: String,
    include_free_text: Option<bool>,
) -> Result<OgkaluDetectionOutput, String> {
    let free_text = include_free_text.unwrap_or(true);
    tauri::async_runtime::spawn_blocking(move || {
        let img = image::open(Path::new(&image_path))
            .map_err(|e| format!("Failed opening image '{image_path}': {e}"))?;
        detect_text_bubbles_in_image(&img, free_text)
    })
    .await
    .map_err(|e| format!("Ogkalu detector worker failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nms_drops_overlapping_and_nested_low_score_boxes() {
        let boxes = vec![
            DetectedBox {
                rect: Rect { x: 10, y: 10, w: 100, h: 100 },
                label: 1,
                score: 0.90,
            },
            // Overlapping duplicate (IoU > 0.55)
            DetectedBox {
                rect: Rect { x: 14, y: 12, w: 96, h: 98 },
                label: 1,
                score: 0.70,
            },
            // Nested low-confidence box inside the 100x100 box
            DetectedBox {
                rect: Rect { x: 30, y: 30, w: 40, h: 40 },
                label: 2,
                score: 0.30,
            },
            // Separate valid box
            DetectedBox {
                rect: Rect { x: 200, y: 200, w: 80, h: 50 },
                label: 1,
                score: 0.80,
            },
        ];
        let kept = nms_candidates(boxes, 0.55);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].rect.x, 10);
        assert_eq!(kept[1].rect.x, 200);
    }

    #[test]
    fn real_ogkalu_onnx_model_loads_and_runs_inference() {
        let path = model_path().expect("workspace should resolve");
        if !path.is_file() {
            return;
        }
        let blank = DynamicImage::ImageRgb8(RgbImage::from_pixel(640, 640, image::Rgb([255, 255, 255])));
        let out = detect_text_bubbles_in_image(&blank, true).expect("ONNX inference should succeed");
        assert_eq!(out.detector, DETECTOR_NAME);
        assert_eq!((out.width, out.height), (640, 640));
    }
}
