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
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::ai::build_ort_session;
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

static OGKALU_SESSION: Mutex<Option<Session>> = Mutex::new(None);
static OGKALU_LAST_USED_MS: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn reset_session() {
    if let Ok(mut guard) = OGKALU_SESSION.lock() {
        *guard = None;
    }
    OGKALU_LAST_USED_MS.store(0, Ordering::Relaxed);
}

pub(crate) fn unload_if_idle(idle_ms: u64) -> bool {
    let last = OGKALU_LAST_USED_MS.load(Ordering::Relaxed);
    if last == 0 || now_ms().saturating_sub(last) < idle_ms {
        return false;
    }
    if let Ok(mut guard) = OGKALU_SESSION.try_lock() {
        if guard.is_some() {
            *guard = None;
            OGKALU_LAST_USED_MS.store(0, Ordering::Relaxed);
            return true;
        }
    }
    false
}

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

fn lock_or_init_session() -> Result<std::sync::MutexGuard<'static, Option<Session>>, String> {
    // Release heavier YOLO26 sessions when switching to Ogkalu (single active detector slot)
    crate::ai::yolo26::reset_sessions();
    let mut guard = OGKALU_SESSION
        .lock()
        .map_err(|_| "Ogkalu ONNX session lock poisoned.".to_string())?;
    if guard.is_some() {
        OGKALU_LAST_USED_MS.store(now_ms(), Ordering::Relaxed);
        return Ok(guard);
    }
    let path = model_path()?;
    if !path.is_file() {
        return Err("Ogkalu model missing. Restore the resources/models/ogkalu folder.".into());
    }
    verify_file_sha256(&path, MODEL_SHA256)?;

    let cpu_threads = std::thread::available_parallelism()
        .map(|n| (n.get() / 2).clamp(4, 8))
        .unwrap_or(4);

    let (session, _provider) =
        build_ort_session(&path, GraphOptimizationLevel::Level3, cpu_threads, true, "Ogkalu")?;

    *guard = Some(session);
    OGKALU_LAST_USED_MS.store(now_ms(), Ordering::Relaxed);
    Ok(guard)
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
    let mut session_guard = lock_or_init_session()?;
    let session = session_guard
        .as_mut()
        .ok_or_else(|| "Ogkalu ONNX session failed to initialize.".to_string())?;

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
            raw_candidates.extend(run_tile(session, &tile, include_free_text, y0)?);
        }
    } else {
        raw_candidates.extend(run_tile(session, &rgb, include_free_text, 0)?);
    }

    let deduped = nms_candidates(raw_candidates, 0.55);
    let boxes: Vec<DetectedBox> = deduped
        .into_iter()
        .filter(|b| is_plausible_text_box(&rgb, b.rect, b.label, b.score))
        .collect();
    Ok(OgkaluDetectionOutput {
        detector: DETECTOR_NAME.to_string(),
        width,
        height,
        boxes,
    })
}

fn rgb_luma(r: u8, g: u8, b: u8) -> u8 {
    ((0.299 * r as f32) + (0.587 * g as f32) + (0.114 * b as f32))
        .round()
        .clamp(0.0, 255.0) as u8
}

fn otsu_threshold(gray: &[u8]) -> u8 {
    if gray.is_empty() {
        return 128;
    }
    let mut hist = [0u64; 256];
    for &v in gray {
        hist[v as usize] += 1;
    }
    let total = gray.len() as f64;
    let mut sum_all = 0.0f64;
    for (i, &c) in hist.iter().enumerate() {
        sum_all += i as f64 * c as f64;
    }
    let mut sum_b = 0.0f64;
    let mut w_b = 0.0f64;
    let mut max_var = -1.0f64;
    let mut best_t = 128u8;
    for (t, &c) in hist.iter().enumerate() {
        w_b += c as f64;
        if w_b <= 0.0 {
            continue;
        }
        let w_f = total - w_b;
        if w_f <= 0.0 {
            break;
        }
        sum_b += t as f64 * c as f64;
        let m_b = sum_b / w_b;
        let m_f = (sum_all - sum_b) / w_f;
        let diff = m_b - m_f;
        let var = w_b * w_f * diff * diff;
        if var > max_var {
            max_var = var;
            best_t = t as u8;
        }
    }
    best_t
}

fn has_confirmed_ocr_text(rgb: &RgbImage, rect: Rect) -> bool {
    let (img_w, img_h) = rgb.dimensions();
    let x = rect.x.min(img_w.saturating_sub(1));
    let y = rect.y.min(img_h.saturating_sub(1));
    let w = rect.w.min(img_w.saturating_sub(x));
    let h = rect.h.min(img_h.saturating_sub(y));
    if w < 12 || h < 12 {
        return false;
    }
    let crop = rgb.view(x, y, w, h).to_image();
    match crate::ai::ppocr::recognize_image(&DynamicImage::ImageRgb8(crop)) {
        Ok(out) => {
            let alnum_count = out.text.chars().filter(|c| c.is_alphanumeric()).count();
            alnum_count >= 3 && out.confidence >= 0.55
        }
        Err(_) => false,
    }
}

/// Port of `ogkalu_text._is_plausible_text_box`: rejects artwork outlines,
/// connected fragments, parallel hatching/blush, hollow emotes, wide artwork strips
/// (such as train/building windows), and outer-margin page numbers.
pub fn is_plausible_text_box(rgb: &RgbImage, rect: Rect, label: i64, score: f32) -> bool {
    let (img_w, img_h) = rgb.dimensions();
    if rect.w < 8 || rect.h < 8 || img_w == 0 || img_h == 0 {
        return false;
    }
    let width_frac = rect.w as f32 / img_w as f32;
    let aspect_wh = rect.w as f32 / rect.h.max(1) as f32;
    let page_area_frac = (rect.w as f64 * rect.h as f64) / (img_w as f64 * img_h as f64);
    let is_wide_strip = width_frac >= 0.36 && aspect_wh >= 2.6;
    let is_giant_box = page_area_frac >= 0.12;

    if label == 1 && score >= 0.72 && !is_wide_strip && !is_giant_box {
        return true;
    }
    let pad = 12u32;
    let x0 = rect.x.saturating_sub(pad);
    let y0 = rect.y.saturating_sub(pad);
    let x1 = (rect.x + rect.w + pad).min(img_w);
    let y1 = (rect.y + rect.h + pad).min(img_h);
    let rw = (x1 - x0) as usize;
    let rh = (y1 - y0) as usize;
    if rw == 0 || rh == 0 {
        return false;
    }

    let rx0 = (rect.x - x0) as usize;
    let ry0 = (rect.y - y0) as usize;
    let rx1 = (rx0 + rect.w as usize).min(rw);
    let ry1 = (ry0 + rect.h as usize).min(rh);
    let cw = rx1.saturating_sub(rx0);
    let ch = ry1.saturating_sub(ry0);
    if cw == 0 || ch == 0 {
        return false;
    }

    let mut roi_gray = vec![0u8; rw * rh];
    let mut crop_gray = Vec::with_capacity(cw * ch);
    let mut bright_count = 0usize;
    for y in 0..rh {
        for x in 0..rw {
            let p = rgb.get_pixel(x0 + x as u32, y0 + y as u32).0;
            let g = rgb_luma(p[0], p[1], p[2]);
            roi_gray[y * rw + x] = g;
            if x >= rx0 && x < rx1 && y >= ry0 && y < ry1 {
                crop_gray.push(g);
                if g >= 210 {
                    bright_count += 1;
                }
            }
        }
    }

    let thresh = otsu_threshold(&crop_gray).clamp(50, 200);
    // Connected components on ink pixels (<= thresh) in ROI
    let mut labels = vec![0u32; rw * rh];
    let mut next_label = 1u32;
    let mut stack = Vec::new();
    let mut keep_label = vec![false]; // index 0 = background
    let mut artwork_label = vec![false]; // index 0 = background

    for y in 0..rh {
        for x in 0..rw {
            let start = y * rw + x;
            if labels[start] != 0 || roi_gray[start] > thresh {
                continue;
            }
            let lbl = next_label;
            next_label += 1;
            labels[start] = lbl;
            stack.push((x, y));

            let (mut min_x, mut max_x) = (x, x);
            let (mut min_y, mut max_y) = (y, y);
            let mut area = 0usize;
            while let Some((cx, cy)) = stack.pop() {
                area += 1;
                min_x = min_x.min(cx);
                max_x = max_x.max(cx);
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);
                for (dx, dy) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
                    let nx = cx as isize + dx;
                    let ny = cy as isize + dy;
                    if nx >= 0 && ny >= 0 && (nx as usize) < rw && (ny as usize) < rh {
                        let nidx = ny as usize * rw + nx as usize;
                        if labels[nidx] == 0 && roi_gray[nidx] <= thresh {
                            labels[nidx] = lbl;
                            stack.push((nx as usize, ny as usize));
                        }
                    }
                }
            }

            let touches_outer = min_x == 0 || min_y == 0 || max_x + 1 >= rw || max_y + 1 >= rh;
            let outside = (rx0.saturating_sub(min_x))
                .max((max_x + 1).saturating_sub(rx1))
                .max(ry0.saturating_sub(min_y))
                .max((max_y + 1).saturating_sub(ry1));
            let too_big = area as f64 > 0.45 * (rw * rh) as f64;
            let kept = !touches_outer && outside < 8 && !too_big;
            keep_label.push(kept);

            let comp_w = max_x - min_x + 1;
            let comp_h = max_y - min_y + 1;
            let fill = area as f64 / (comp_w * comp_h).max(1) as f64;
            // Hollow rectangular frames (e.g. train/building windows) or long structural rails
            let is_hollow_frame =
                comp_w >= 12 && comp_h >= 18 && (comp_h as f64) >= 0.35 * (ch as f64) && fill <= 0.38;
            let is_long_bar = (comp_w as f64) >= 0.25 * (cw as f64) && area >= 24;
            artwork_label.push(kept && (is_hollow_frame || is_long_bar));
        }
    }

    let mut isolated_pixels = 0usize;
    let mut artwork_comp_pixels = 0usize;
    let mut total_ink_crop = 0usize;
    for y in ry0..ry1 {
        for x in rx0..rx1 {
            let idx = y * rw + x;
            if roi_gray[idx] <= thresh {
                total_ink_crop += 1;
            }
            let lbl = labels[idx] as usize;
            if lbl > 0 && keep_label[lbl] {
                isolated_pixels += 1;
                if artwork_label[lbl] {
                    artwork_comp_pixels += 1;
                }
            }
        }
    }

    let box_area = (cw * ch).max(1) as f64;
    let bright_ratio = bright_count as f64 / box_area;
    let bright_bubble = label == 1 && score >= 0.50 && bright_ratio >= 0.65;
    let min_pixels = if bright_bubble { 8 } else { 12 };
    let min_ratio = if bright_bubble { 0.006 } else { 0.010 };
    if isolated_pixels < min_pixels || (isolated_pixels as f64 / box_area) < min_ratio {
        return false;
    }

    let iso_frac = isolated_pixels as f64 / total_ink_crop.max(1) as f64;
    let artwork_comp_ratio = artwork_comp_pixels as f64 / isolated_pixels.max(1) as f64;

    // Reject wide/giant non-text artwork strips (trains, building windows, fences, rails)
    // unless PP-OCRv4 confirms genuine readable text inside the strip.
    if is_wide_strip || (is_giant_box && score < 0.85) {
        let suspicious_artwork = iso_frac < 0.48
            || artwork_comp_ratio >= 0.42
            || (is_wide_strip && score < 0.58 && bright_ratio < 0.78 && iso_frac < 0.65);
        if suspicious_artwork && !has_confirmed_ocr_text(rgb, rect) {
            return false;
        }
    }

    if label == 2 && score >= 0.78 && !is_wide_strip && !is_giant_box {
        return true;
    }

    // Reject connected artwork fragments leaking outside the box
    if label == 2 && score < 0.50 && iso_frac < 0.22 {
        return false;
    }

    // Reject bottom outer-margin page numbers in pure white margin
    if label == 2
        && score < 0.35
        && img_h >= 400
        && (rect.y as f64 / img_h as f64) >= 0.93
        && (rect.w as f64) <= 0.12 * img_w as f64
        && (rect.h as f64) <= 0.05 * img_h as f64
    {
        let mut ring_total = 0usize;
        let mut ring_white = 0usize;
        for y in ry0.saturating_sub(3)..(ry1 + 3).min(rh) {
            for x in rx0.saturating_sub(3)..(rx1 + 3).min(rw) {
                if x >= rx0 && x < rx1 && y >= ry0 && y < ry1 {
                    continue;
                }
                ring_total += 1;
                if roi_gray[y * rw + x] >= 220 {
                    ring_white += 1;
                }
            }
        }
        if ring_total > 0 && (ring_white as f64 / ring_total as f64) >= 0.95 {
            return false;
        }
    }

    // Reject parallel hatching / blush strips via Sobel structure tensor coherence
    if cw >= 3 && ch >= 3 && (rect.w as f64) >= 1.35 * (rect.h as f64) {
        let mut jxx = 0.0f64;
        let mut jyy = 0.0f64;
        let mut jxy = 0.0f64;
        for y in 1..(ch - 1) {
            for x in 1..(cw - 1) {
                let lbl = labels[(ry0 + y) * rw + (rx0 + x)] as usize;
                if lbl == 0 || !keep_label[lbl] {
                    continue;
                }
                let at = |xx: usize, yy: usize| crop_gray[yy * cw + xx] as f64;
                let gx = -at(x - 1, y - 1) + at(x + 1, y - 1)
                    - 2.0 * at(x - 1, y)
                    + 2.0 * at(x + 1, y)
                    - at(x - 1, y + 1)
                    + at(x + 1, y + 1);
                let gy = -at(x - 1, y - 1) - 2.0 * at(x, y - 1) - at(x + 1, y - 1)
                    + at(x - 1, y + 1)
                    + 2.0 * at(x, y + 1)
                    + at(x + 1, y + 1);
                jxx += gx * gx;
                jyy += gy * gy;
                jxy += gx * gy;
            }
        }
        let denom = jxx + jyy + 1e-6;
        let coherence = ((jxx - jyy).hypot(2.0 * jxy)) / denom;
        if coherence >= 0.68 && score < 0.55 {
            return false;
        }
    }

    true
}

/// Sort manga rects in natural right-to-left, top-to-bottom reading order.
pub fn manga_rtl_sort_key(rect: [i32; 4], page_height: u32) -> (i32, i32) {
    let band = ((page_height as f32) * 0.14).max(80.0) as i32;
    let cy = rect[1] + rect[3] / 2;
    let cx = rect[0] + rect[2] / 2;
    (cy / band.max(1), -cx)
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
    fn wide_train_window_strip_is_rejected_while_small_sfx_passes() {
        let mut page = RgbImage::from_pixel(1000, 1400, image::Rgb([255, 255, 255]));
        let black = image::Rgb([15, 15, 15]);

        // Draw a wide horizontal train across x=50..850, y=200..330 with hollow rectangular windows
        for x in 40..880 {
            page.put_pixel(x, 205, black);
            page.put_pixel(x, 206, black);
            page.put_pixel(x, 322, black);
            page.put_pixel(x, 323, black);
        }
        for i in 0..10u32 {
            let wx0 = 80 + i * 70;
            let wx1 = wx0 + 48;
            let wy0 = 228;
            let wy1 = 304;
            for x in wx0..=wx1 {
                page.put_pixel(x, wy0, black);
                page.put_pixel(x, wy0 + 1, black);
                page.put_pixel(x, wy1, black);
                page.put_pixel(x, wy1 - 1, black);
            }
            for y in wy0..=wy1 {
                page.put_pixel(wx0, y, black);
                page.put_pixel(wx0 + 1, y, black);
                page.put_pixel(wx1, y, black);
                page.put_pixel(wx1 - 1, y, black);
            }
        }

        let train_rect = Rect { x: 60, y: 200, w: 720, h: 130 };
        assert!(
            !is_plausible_text_box(&page, train_rect, 1, 0.80),
            "Wide train window strip should be filtered out as non-text artwork"
        );

        // Draw small genuine SFX ("pshh"-like compact strokes) inside a small box at (600, 380, 64, 44)
        for glyph in 0..4u32 {
            let gx = 608 + glyph * 13;
            for dy in 0..22u32 {
                page.put_pixel(gx, 390 + dy, black);
                page.put_pixel(gx + 1, 390 + dy, black);
            }
            for dx in 0..8u32 {
                page.put_pixel(gx + dx, 390, black);
                page.put_pixel(gx + dx, 400, black);
            }
        }
        let sfx_rect = Rect { x: 600, y: 380, w: 64, h: 44 };
        assert!(
            is_plausible_text_box(&page, sfx_rect, 2, 0.60),
            "Small compact SFX text box should be preserved"
        );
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
