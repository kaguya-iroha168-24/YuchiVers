use image::{DynamicImage, GenericImageView, RgbImage};
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Tensor;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::ai::build_ort_session;
use crate::ai::ogkalu::{box_iou, DetectedBox, OgkaluDetectionOutput, Rect};
use crate::backend::workspace;

pub const YOLO26_IMGSZ: u32 = 1024;
pub const DEFAULT_IOU_THRESHOLD: f32 = 0.50;

pub const MAJIME_DETECTOR_NAME: &str = "majime_v2";
pub const SHIMEJI_DETECTOR_NAME: &str = "shimeji_v1";

/// Recommended per-class thresholds for MajimeV2 (`text_free` boosted to 90.12% mAP@50):
/// `{0: "bubble" = 0.45, 1: "text_bubble" = 0.30, 2: "text_free" = 0.32}` (adaptive candidate
/// threshold paired with PP-OCRv4 DBNet++ anti-FP & margin page-number post-filter).
pub const MAJIME_DEFAULT_CONFS: [f32; 3] = [0.45, 0.30, 0.32];
pub const MAJIME_FALLBACK_TEXT_FREE_CONF: f32 = 0.45;
pub const MAJIME_CLASS_NAMES: [&str; 3] = ["bubble", "text_bubble", "text_free"];

/// Recommended threshold for ShimejiV1 (`{0: "speech_bubble"}`):
/// `0.50` balanced default (`0.55` strict anti-FP mode).
pub const SHIMEJI_DEFAULT_CONF: f32 = 0.50;
pub const SHIMEJI_STRICT_CONF: f32 = 0.55;
pub const SHIMEJI_CLASS_NAMES: [&str; 1] = ["speech_bubble"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Yolo26Variant {
    MajimeV2,
    ShimejiV1,
}

impl Yolo26Variant {
    pub fn detector_name(self) -> &'static str {
        match self {
            Self::MajimeV2 => MAJIME_DETECTOR_NAME,
            Self::ShimejiV1 => SHIMEJI_DETECTOR_NAME,
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::MajimeV2 => "MajimeV2 (YOLO26l · 1024px)",
            Self::ShimejiV1 => "ShimejiV1 (YOLO26m · 1024px)",
        }
    }

    pub fn class_name(self, class_id: u32) -> &'static str {
        match self {
            Self::MajimeV2 => MAJIME_CLASS_NAMES
                .get(class_id as usize)
                .copied()
                .unwrap_or("unknown"),
            Self::ShimejiV1 => SHIMEJI_CLASS_NAMES
                .get(class_id as usize)
                .copied()
                .unwrap_or("unknown"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Yolo26Detection {
    /// `[x1, y1, x2, y2]` in original image pixel coordinates.
    pub bbox: [f32; 4],
    pub rect: Rect,
    pub conf: f32,
    pub class_id: u32,
    pub class_name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Yolo26Output {
    pub detector: String,
    pub width: u32,
    pub height: u32,
    pub tiles_run: usize,
    pub detections: Vec<Yolo26Detection>,
}

struct CachedSession {
    session: Session,
    using_gpu: bool,
}

static MAJIME_SESSION: Mutex<Option<CachedSession>> = Mutex::new(None);
static SHIMEJI_SESSION: Mutex<Option<CachedSession>> = Mutex::new(None);
static DETECTOR_LAST_USED_MS: AtomicU64 = AtomicU64::new(0);
static WARMUP_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn reset_sessions() {
    if let Ok(mut g) = MAJIME_SESSION.lock() {
        *g = None;
    }
    if let Ok(mut g) = SHIMEJI_SESSION.lock() {
        *g = None;
    }
    DETECTOR_LAST_USED_MS.store(0, Ordering::Relaxed);
}

/// Drop cached MajimeV2 / ShimejiV1 ONNX sessions (~250 MB RAM) after `idle_ms` of non-use.
/// Non-blocking (`try_lock`) so an active detection job is never interrupted.
pub(crate) fn unload_if_idle(idle_ms: u64) -> bool {
    let last = DETECTOR_LAST_USED_MS.load(Ordering::Relaxed);
    if last == 0 || now_ms().saturating_sub(last) < idle_ms {
        return false;
    }
    let mut unloaded = false;
    if let Ok(mut g) = MAJIME_SESSION.try_lock() {
        if g.is_some() {
            *g = None;
            unloaded = true;
        }
    }
    if let Ok(mut g) = SHIMEJI_SESSION.try_lock() {
        if g.is_some() {
            *g = None;
            unloaded = true;
        }
    }
    if unloaded {
        DETECTOR_LAST_USED_MS.store(0, Ordering::Relaxed);
    }
    unloaded
}

/// Unload inactive detector sessions so switching between MajimeV2 / ShimejiV1 / Ogkalu
/// never keeps multiple large ONNX graphs pinned in RAM/VRAM simultaneously.
fn release_other_detectors(active: Yolo26Variant) {
    match active {
        Yolo26Variant::MajimeV2 => {
            if let Ok(mut g) = SHIMEJI_SESSION.lock() {
                *g = None;
            }
        }
        Yolo26Variant::ShimejiV1 => {
            if let Ok(mut g) = MAJIME_SESSION.lock() {
                *g = None;
            }
        }
    }
    crate::ai::ogkalu::reset_session();
}

/// Pre-load the default MajimeV2 detector session in the background once a chapter is opened
/// to eliminate cold-start on the user's first Detect click while keeping Home Hub RAM minimal.
pub(crate) fn warmup_default_detector() {
    let Ok(path) = majime_model_path() else {
        return;
    };
    if !path.is_file() || std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) <= 1024 {
        return;
    }
    let Ok(mut guard) = MAJIME_SESSION.lock() else {
        return;
    };
    if guard.is_some() {
        DETECTOR_LAST_USED_MS.store(now_ms(), Ordering::Relaxed);
        return;
    }
    if let Ok(sess) = load_session(Yolo26Variant::MajimeV2, true) {
        *guard = Some(sess);
        DETECTOR_LAST_USED_MS.store(now_ms(), Ordering::Relaxed);
    }
}

/// Non-blocking trigger called when a chapter/file is opened in the workspace.
pub(crate) fn spawn_warmup_if_needed() {
    if let Ok(g) = MAJIME_SESSION.try_lock() {
        if g.is_some() {
            DETECTOR_LAST_USED_MS.store(now_ms(), Ordering::Relaxed);
            return;
        }
    }
    if let Ok(g) = SHIMEJI_SESSION.try_lock() {
        if g.is_some() {
            return;
        }
    }
    if WARMUP_IN_FLIGHT
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    tokio::task::spawn_blocking(|| {
        warmup_default_detector();
        WARMUP_IN_FLIGHT.store(false, Ordering::SeqCst);
    });
}

pub fn majime_model_path() -> Result<PathBuf, String> {
    Ok(workspace()?.join("resources/models/majime/MajimeV2.onnx"))
}

pub fn shimeji_model_path() -> Result<PathBuf, String> {
    Ok(workspace()?.join("resources/models/shimeji/ShimejiV1.onnx"))
}

pub fn model_path(variant: Yolo26Variant) -> Result<PathBuf, String> {
    match variant {
        Yolo26Variant::MajimeV2 => majime_model_path(),
        Yolo26Variant::ShimejiV1 => shimeji_model_path(),
    }
}

fn session_mutex(variant: Yolo26Variant) -> &'static Mutex<Option<CachedSession>> {
    match variant {
        Yolo26Variant::MajimeV2 => &MAJIME_SESSION,
        Yolo26Variant::ShimejiV1 => &SHIMEJI_SESSION,
    }
}

fn load_session(variant: Yolo26Variant, prefer_gpu: bool) -> Result<CachedSession, String> {
    let path = model_path(variant)?;
    if !path.is_file() {
        return Err(format!(
            "{} model missing at {}.",
            variant.display_label(),
            path.display()
        ));
    }
    let cpu_threads = std::thread::available_parallelism()
        .map(|n| (n.get() / 2).clamp(4, 8))
        .unwrap_or(4);
    let (session, provider) = build_ort_session(
        &path,
        GraphOptimizationLevel::Level3,
        cpu_threads,
        prefer_gpu,
        variant.display_label(),
    )?;
    Ok(CachedSession {
        session,
        using_gpu: provider == "DirectML (GPU)",
    })
}

/// Smart comic tiling matching MajimeV1 & ShimejiV1 official inference specs (`imgsz=1024`):
/// - Long Webtoon/Manhwa strip (`h / w > 2.2`): vertical sliding window `tile_h = int(w * 1.45)`,
///   `stride = int(tile_h * 0.75)` (25% overlap).
/// - Double-page manga spread (`w / h > 1.25`): left/right center split with 3% overlap each side.
/// - Standard portrait page: single direct tile.
pub fn compute_inference_tiles(width: u32, height: u32) -> Vec<(u32, u32, u32, u32)> {
    let w = width.max(1);
    let h = height.max(1);
    let hw_ratio = h as f32 / w as f32;
    let wh_ratio = w as f32 / h as f32;

    if hw_ratio > 2.2 {
        let tile_h = ((w as f32) * 1.45) as u32;
        let tile_h = tile_h.max(64).min(h);
        let stride = (((tile_h as f32) * 0.75) as u32).max(1);
        let mut tiles = Vec::new();
        let mut y = 0u32;
        while y < h {
            let y2 = (y + tile_h).min(h);
            let y1 = y2.saturating_sub(tile_h);
            tiles.push((0, y1, w, y2));
            if y2 >= h {
                break;
            }
            y = y.saturating_add(stride);
        }
        tiles
    } else if wh_ratio > 1.25 {
        let mid = w / 2;
        let ov = ((w as f32) * 0.03) as u32;
        vec![
            (0, 0, (mid + ov).min(w), h),
            (mid.saturating_sub(ov), 0, w, h),
        ]
    } else {
        vec![(0, 0, w, h)]
    }
}

struct LetterboxMeta {
    scale: f32,
    pad_left: f32,
    pad_top: f32,
}

/// Exact `cv2.resize(..., interpolation=cv2.INTER_LINEAR)` 2x2 bilinear sampler matching
/// Ultralytics training & inference preprocessing (avoids anti-aliased kernel widening that
/// shifts fine manga halftone / edge statistics vs `cv2.INTER_LINEAR`).
fn resize_bilinear_cv2(src: &RgbImage, dst_w: u32, dst_h: u32) -> Vec<u8> {
    let (sw, sh) = src.dimensions();
    let sw_i = sw as i32;
    let sh_i = sh as i32;
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let raw = src.as_raw();
    let sw_u = sw as usize;
    let scale_x = sw as f32 / dst_w.max(1) as f32;
    let scale_y = sh as f32 / dst_h.max(1) as f32;

    // Precompute x interpolation coordinates & weights
    let mut x0_lut = Vec::with_capacity(dw);
    let mut x1_lut = Vec::with_capacity(dw);
    let mut fx_lut = Vec::with_capacity(dw);
    for x in 0..dw {
        let sx = ((x as f32 + 0.5) * scale_x - 0.5).clamp(0.0, (sw_i - 1).max(0) as f32);
        let x0 = sx.floor() as i32;
        let x1 = (x0 + 1).min(sw_i - 1);
        x0_lut.push(x0.max(0) as usize);
        x1_lut.push(x1.max(0) as usize);
        fx_lut.push(sx - x0 as f32);
    }

    let mut out = vec![0u8; dw * dh * 3];
    for y in 0..dh {
        let sy = ((y as f32 + 0.5) * scale_y - 0.5).clamp(0.0, (sh_i - 1).max(0) as f32);
        let y0 = (sy.floor() as i32).max(0) as usize;
        let y1 = ((y0 as i32 + 1).min(sh_i - 1)).max(0) as usize;
        let fy = sy - y0 as f32;
        let wy0 = 1.0 - fy;
        let wy1 = fy;
        let row0 = y0 * sw_u * 3;
        let row1 = y1 * sw_u * 3;
        let dst_row = y * dw * 3;
        for x in 0..dw {
            let x0 = x0_lut[x] * 3;
            let x1 = x1_lut[x] * 3;
            let fx = fx_lut[x];
            let wx0 = 1.0 - fx;
            let wx1 = fx;
            let w00 = wy0 * wx0;
            let w01 = wy0 * wx1;
            let w10 = wy1 * wx0;
            let w11 = wy1 * wx1;
            let d = dst_row + x * 3;
            for c in 0..3 {
                let v = raw[row0 + x0 + c] as f32 * w00
                    + raw[row0 + x1 + c] as f32 * w01
                    + raw[row1 + x0 + c] as f32 * w10
                    + raw[row1 + x1 + c] as f32 * w11;
                out[d + c] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// Exact Ultralytics `LetterBox` (`1024x1024`, RGB `/ 255.0`, constant fill `114/255`).
fn letterbox_rgb_nchw(tile: &RgbImage, target: u32) -> (Vec<f32>, LetterboxMeta) {
    let (tw, th) = tile.dimensions();
    let t = target as usize;
    let t_f = target as f32;
    let scale = (t_f / tw.max(1) as f32).min(t_f / th.max(1) as f32);
    let new_w = ((tw as f32 * scale).round() as u32).clamp(1, target);
    let new_h = ((th as f32 * scale).round() as u32).clamp(1, target);

    let pad_w = (t_f - new_w as f32) * 0.5;
    let pad_h = (t_f - new_h as f32) * 0.5;
    let pad_left = (pad_w - 0.1).round().max(0.0) as usize;
    let pad_top = (pad_h - 0.1).round().max(0.0) as usize;

    let resized_raw: Vec<u8> = if new_w == tw && new_h == th {
        tile.as_raw().to_vec()
    } else {
        resize_bilinear_cv2(tile, new_w, new_h)
    };

    let plane = t * t;
    let fill = 114.0f32 / 255.0f32;
    let mut tensor = vec![fill; 3 * plane];
    let raw = resized_raw.as_slice();
    let nw = new_w as usize;
    let nh = new_h as usize;

    for y in 0..nh {
        let dst_y = pad_top + y;
        if dst_y >= t {
            break;
        }
        let dst_row = dst_y * t;
        let src_row = y * nw * 3;
        for x in 0..nw {
            let dst_x = pad_left + x;
            if dst_x >= t {
                break;
            }
            let s = src_row + x * 3;
            let d = dst_row + dst_x;
            tensor[d] = raw[s] as f32 * (1.0 / 255.0);
            tensor[plane + d] = raw[s + 1] as f32 * (1.0 / 255.0);
            tensor[2 * plane + d] = raw[s + 2] as f32 * (1.0 / 255.0);
        }
    }

    (
        tensor,
        LetterboxMeta {
            scale,
            pad_left: pad_left as f32,
            pad_top: pad_top as f32,
        },
    )
}

fn clamp_xyxy_to_rect(x1: f32, y1: f32, x2: f32, y2: f32, max_w: u32, max_h: u32) -> Option<([f32; 4], Rect)> {
    let cx1 = x1.clamp(0.0, max_w as f32);
    let cy1 = y1.clamp(0.0, max_h as f32);
    let cx2 = x2.clamp(0.0, max_w as f32);
    let cy2 = y2.clamp(0.0, max_h as f32);
    if cx2 - cx1 < 2.0 || cy2 - cy1 < 2.0 {
        return None;
    }
    let rx = cx1.floor().max(0.0) as u32;
    let ry = cy1.floor().max(0.0) as u32;
    let rx2 = cx2.ceil().min(max_w as f32) as u32;
    let ry2 = cy2.ceil().min(max_h as f32) as u32;
    let rw = rx2.saturating_sub(rx);
    let rh = ry2.saturating_sub(ry);
    if rw < 2 || rh < 2 {
        return None;
    }
    Some(([cx1, cy1, cx2, cy2], Rect { x: rx, y: ry, w: rw, h: rh }))
}

fn run_single_tile(
    session: &mut Session,
    variant: Yolo26Variant,
    tile: &RgbImage,
    tile_x1: u32,
    tile_y1: u32,
    orig_w: u32,
    orig_h: u32,
    conf_per_class: &[f32],
) -> Result<Vec<Yolo26Detection>, String> {
    let (tensor_data, meta) = letterbox_rgb_nchw(tile, YOLO26_IMGSZ);
    let input_tensor = Tensor::from_array((
        [1usize, 3, YOLO26_IMGSZ as usize, YOLO26_IMGSZ as usize],
        tensor_data,
    ))
    .map_err(|e| format!("Failed creating {} input tensor: {e}", variant.display_label()))?;

    let outputs = session
        .run(ort::inputs!["images" => input_tensor])
        .map_err(|e| format!("{} ONNX inference failed: {e}", variant.display_label()))?;

    let (shape, data) = outputs[0]
        .try_extract_tensor::<f32>()
        .map_err(|e| format!("Failed extracting {} output tensor: {e}", variant.display_label()))?;

    let dims: Vec<usize> = shape.iter().map(|&d| d.max(0) as usize).collect();
    if dims.len() != 3 || dims[0] != 1 {
        return Err(format!(
            "Unexpected {} output tensor shape: {:?}",
            variant.display_label(),
            dims
        ));
    }

    let min_conf = conf_per_class
        .iter()
        .copied()
        .fold(f32::INFINITY, f32::min)
        .clamp(0.01, 0.99);

    let mut out = Vec::new();
    let d1 = dims[1];
    let d2 = dims[2];

    // Standard Ultralytics YOLO ONNX layout: [1, 4 + nc, num_anchors] (e.g. [1, 7, 21504] or [1, 5, 21504])
    if d2 > d1 && d1 >= 5 {
        let num_classes = d1 - 4;
        let num_anchors = d2;
        for a in 0..num_anchors {
            // Find best class score first (fast reject >99% of anchors)
            let mut best_cls = 0usize;
            let mut best_score = 0.0f32;
            for c in 0..num_classes {
                let s = data[(4 + c) * num_anchors + a];
                if s > best_score {
                    best_score = s;
                    best_cls = c;
                }
            }
            if best_score < min_conf {
                continue;
            }
            let thresh = conf_per_class.get(best_cls).copied().unwrap_or(0.50);
            if best_score < thresh {
                continue;
            }

            let cx = data[a];
            let cy = data[num_anchors + a];
            let bw = data[2 * num_anchors + a];
            let bh = data[3 * num_anchors + a];

            let lx1 = (cx - bw * 0.5 - meta.pad_left) / meta.scale + tile_x1 as f32;
            let ly1 = (cy - bh * 0.5 - meta.pad_top) / meta.scale + tile_y1 as f32;
            let lx2 = (cx + bw * 0.5 - meta.pad_left) / meta.scale + tile_x1 as f32;
            let ly2 = (cy + bh * 0.5 - meta.pad_top) / meta.scale + tile_y1 as f32;

            if let Some((bbox, rect)) = clamp_xyxy_to_rect(lx1, ly1, lx2, ly2, orig_w, orig_h) {
                out.push(Yolo26Detection {
                    bbox,
                    rect,
                    conf: best_score,
                    class_id: best_cls as u32,
                    class_name: variant.class_name(best_cls as u32).to_string(),
                });
            }
        }
    } else if d2 == 6 {
        // Optional end2end NMS layout: [1, max_det, 6] => [x1, y1, x2, y2, score, class_id]
        for i in 0..d1 {
            let base = i * 6;
            let score = data[base + 4];
            if score < min_conf {
                continue;
            }
            let cls_id = data[base + 5].round().max(0.0) as u32;
            let thresh = conf_per_class.get(cls_id as usize).copied().unwrap_or(0.50);
            if score < thresh {
                continue;
            }
            let lx1 = (data[base] - meta.pad_left) / meta.scale + tile_x1 as f32;
            let ly1 = (data[base + 1] - meta.pad_top) / meta.scale + tile_y1 as f32;
            let lx2 = (data[base + 2] - meta.pad_left) / meta.scale + tile_x1 as f32;
            let ly2 = (data[base + 3] - meta.pad_top) / meta.scale + tile_y1 as f32;
            if let Some((bbox, rect)) = clamp_xyxy_to_rect(lx1, ly1, lx2, ly2, orig_w, orig_h) {
                out.push(Yolo26Detection {
                    bbox,
                    rect,
                    conf: score,
                    class_id: cls_id,
                    class_name: variant.class_name(cls_id).to_string(),
                });
            }
        }
    } else {
        return Err(format!(
            "Unsupported {} output tensor shape: {:?}",
            variant.display_label(),
            dims
        ));
    }

    Ok(out)
}

fn xyxy_iou(a: [f32; 4], b: [f32; 4]) -> f32 {
    let ix1 = a[0].max(b[0]);
    let iy1 = a[1].max(b[1]);
    let ix2 = a[2].min(b[2]);
    let iy2 = a[3].min(b[3]);
    let iw = (ix2 - ix1).max(0.0);
    let ih = (iy2 - iy1).max(0.0);
    let inter = iw * ih;
    if inter <= 0.0 {
        return 0.0;
    }
    let area_a = (a[2] - a[0]).max(0.0) * (a[3] - a[1]).max(0.0);
    let area_b = (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
    let union = area_a + area_b - inter;
    if union > 0.0 {
        inter / union
    } else {
        0.0
    }
}

/// Standard per-class NMS (`iou = 0.50`) matching `torchvision.ops.nms` per class.
pub fn per_class_nms(detections: Vec<Yolo26Detection>, iou_threshold: f32) -> Vec<Yolo26Detection> {
    let max_cls = detections.iter().map(|d| d.class_id).max().unwrap_or(0);
    let mut kept_all = Vec::with_capacity(detections.len());

    for cid in 0..=max_cls {
        let mut group: Vec<Yolo26Detection> = detections
            .iter()
            .filter(|d| d.class_id == cid)
            .cloned()
            .collect();
        group.sort_by(|a, b| b.conf.total_cmp(&a.conf));

        let mut kept: Vec<Yolo26Detection> = Vec::with_capacity(group.len());
        for cand in group {
            let suppressed = kept
                .iter()
                .any(|k| xyxy_iou(cand.bbox, k.bbox) > iou_threshold);
            if !suppressed {
                kept.push(cand);
            }
        }
        kept_all.extend(kept);
    }

    kept_all.sort_by(|a, b| b.conf.total_cmp(&a.conf));
    kept_all
}

pub fn detect_yolo26_in_image(
    variant: Yolo26Variant,
    img: &DynamicImage,
    conf_per_class: &[f32],
    iou_threshold: f32,
) -> Result<Yolo26Output, String> {
    let (w, h) = img.dimensions();
    let rgb_cow: Cow<'_, RgbImage> = match img.as_rgb8() {
        Some(r) => Cow::Borrowed(r),
        None => Cow::Owned(img.to_rgb8()),
    };
    let rgb: &RgbImage = rgb_cow.as_ref();
    let tiles = compute_inference_tiles(w, h);

    // Free any other detector session before allocating this one (single active detector slot)
    release_other_detectors(variant);

    let mut guard = session_mutex(variant)
        .lock()
        .map_err(|_| format!("{} session lock poisoned.", variant.display_label()))?;
    if guard.is_none() {
        *guard = Some(load_session(variant, true)?);
    }
    DETECTOR_LAST_USED_MS.store(now_ms(), Ordering::Relaxed);

    let run_tiles_with_session = |sess: &mut Session| -> Result<Vec<Yolo26Detection>, String> {
        let mut all = Vec::new();
        for &(x1, y1, x2, y2) in &tiles {
            let dets = if x1 == 0 && y1 == 0 && x2 == w && y2 == h {
                run_single_tile(sess, variant, rgb, x1, y1, w, h, conf_per_class)?
            } else {
                let tile_img = image::imageops::crop_imm(rgb, x1, y1, x2 - x1, y2 - y1).to_image();
                run_single_tile(sess, variant, &tile_img, x1, y1, w, h, conf_per_class)?
            };
            all.extend(dets);
        }
        Ok(all)
    };

    let raw_detections = {
        let cached = guard.as_mut().unwrap();
        match run_tiles_with_session(&mut cached.session) {
            Ok(dets) => dets,
            Err(err) if cached.using_gpu => {
                eprintln!(
                    "[YuchiVers] {} DirectML runtime op unsupported ({err}); switching cleanly to CPU.",
                    variant.display_label()
                );
                let mut cpu_cached = load_session(variant, false)?;
                let dets = run_tiles_with_session(&mut cpu_cached.session)?;
                *guard = Some(cpu_cached);
                dets
            }
            Err(err) => return Err(err),
        }
    };

    let detections = per_class_nms(raw_detections, iou_threshold);
    Ok(Yolo26Output {
        detector: variant.detector_name().to_string(),
        width: w,
        height: h,
        tiles_run: tiles.len(),
        detections,
    })
}

fn is_pure_page_number_text(text: &str) -> bool {
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '.' && *c != '-')
        .collect();
    !cleaned.is_empty() && cleaned.len() <= 4 && cleaned.chars().all(|c| c.is_ascii_digit())
}

fn has_plausible_word_chars(text: &str) -> bool {
    let alnum = text.chars().filter(|c| c.is_alphanumeric()).count();
    let alpha = text.chars().filter(|c| c.is_alphabetic()).count();
    alpha >= 2 || alnum >= 3
}

/// Post-filters `MajimeV2` `text_free` candidates (`class_id == 2`) while leaving `bubble` (0)
/// and `text_bubble` (1) completely untouched:
/// 1. Suppresses nested duplicate `text_free` boxes (`containment >= 0.78`), keeping the tighter/stronger box.
/// 2. Drops tiny margin page numbers (`01`, `03`, `35`, `106`) verified as pure digits.
/// 3. Verifies uncertain/art-prone `text_free` candidates with multilingual `ch_PP-OCRv4_det` (DBNet++)
///    and `en_PP-OCRv4_rec` to reject bookshelves, window hatching, and background line noise while
///    preserving faint handwritten whispers (`conf 0.32..0.45`) and Japanese SFX.
pub fn filter_majime_v2_text_free(
    img: &DynamicImage,
    detections: Vec<Yolo26Detection>,
) -> Vec<Yolo26Detection> {
    let (img_w, img_h) = img.dimensions();
    let ppocr_ready = crate::ai::ppocr::model_dir()
        .map(|d| {
            d.join("ch_PP-OCRv4_det_infer.onnx").is_file()
                && d.join("en_PP-OCRv4_rec_infer.onnx").is_file()
        })
        .unwrap_or(false);

    let mut non_tf = Vec::with_capacity(detections.len());
    let mut tf_cands: Vec<Yolo26Detection> = Vec::new();
    for d in detections {
        if d.class_id == 2 {
            tf_cands.push(d);
        } else {
            non_tf.push(d);
        }
    }

    if tf_cands.is_empty() {
        return non_tf;
    }

    // 1) Deduplicate heavily nested text_free boxes (e.g. tight word box inside rain-elongated box)
    tf_cands.sort_by(|a, b| b.conf.total_cmp(&a.conf));
    let mut deduped_tf: Vec<Yolo26Detection> = Vec::with_capacity(tf_cands.len());
    for cand in tf_cands {
        let nested_dup = deduped_tf.iter().any(|k| {
            let c_in_k = containment_ratio(cand.rect, k.rect);
            let k_in_c = containment_ratio(k.rect, cand.rect);
            c_in_k >= 0.78 || k_in_c >= 0.78
        });
        if !nested_dup {
            deduped_tf.push(cand);
        }
    }

    if !ppocr_ready {
        non_tf.extend(
            deduped_tf
                .into_iter()
                .filter(|d| d.conf >= MAJIME_FALLBACK_TEXT_FREE_CONF),
        );
        non_tf.sort_by(|a, b| b.conf.total_cmp(&a.conf));
        return non_tf;
    }

    let rgb_cow: Cow<'_, RgbImage> = match img.as_rgb8() {
        Some(r) => Cow::Borrowed(r),
        None => Cow::Owned(img.to_rgb8()),
    };
    let rgb: &RgbImage = rgb_cow.as_ref();

    for cand in deduped_tf {
        let r = cand.rect;
        let is_tiny_badge = r.w <= ((img_w as f32) * 0.060).max(48.0) as u32
            && r.h <= ((img_h as f32) * 0.032).max(36.0) as u32;
        let near_edge = r.x < ((img_w as f32) * 0.08) as u32
            || (r.x + r.w) > ((img_w as f32) * 0.92) as u32
            || r.y < ((img_h as f32) * 0.06) as u32
            || (r.y + r.h) > ((img_h as f32) * 0.92) as u32;

        // Fast-path: high-confidence non-margin text blocks skip OCR probing
        if cand.conf >= 0.82 && !(is_tiny_badge && near_edge) {
            non_tf.push(cand);
            continue;
        }

        let pad = 3u32;
        let cx0 = r.x.saturating_sub(pad);
        let cy0 = r.y.saturating_sub(pad);
        let cx1 = (r.x + r.w + pad).min(img_w);
        let cy1 = (r.y + r.h + pad).min(img_h);
        let cw = cx1.saturating_sub(cx0).max(1);
        let ch = cy1.saturating_sub(cy0).max(1);
        let crop = image::imageops::crop_imm(rgb, cx0, cy0, cw, ch).to_image();

        let probe = match crate::ai::ppocr::probe_text_crop(&crop) {
            Ok(p) => p,
            Err(_) => {
                if cand.conf >= MAJIME_FALLBACK_TEXT_FREE_CONF {
                    non_tf.push(cand);
                }
                continue;
            }
        };

        // Rule A: Tiny margin page numbers (e.g. "01", "03", "35", "106")
        if is_tiny_badge
            && near_edge
            && is_pure_page_number_text(&probe.rec_text)
            && probe.rec_conf >= 0.55
        {
            continue;
        }

        // Rule B: Verify text presence via DBNet++ (multilingual) + stroke/OCR confirmation
        let dbnet_present = probe.det_box_count > 0 && probe.det_max_prob >= 0.50;
        let has_any_rec_stroke = !probe.rec_text.trim().is_empty() && probe.rec_conf >= 0.35;
        let ocr_plausible = has_plausible_word_chars(&probe.rec_text) && probe.rec_conf >= 0.62;

        let keep = if cand.conf >= 0.45 {
            (dbnet_present && has_any_rec_stroke) || ocr_plausible
        } else {
            (dbnet_present && ocr_plausible)
                || (has_plausible_word_chars(&probe.rec_text) && probe.rec_conf >= 0.78)
        };

        if keep {
            non_tf.push(cand);
        }
    }

    non_tf.sort_by(|a, b| b.conf.total_cmp(&a.conf));
    non_tf
}

pub fn detect_majime_v2(
    img: &DynamicImage,
    conf_per_class: Option<[f32; 3]>,
    iou_threshold: Option<f32>,
) -> Result<Yolo26Output, String> {
    let confs = conf_per_class.unwrap_or(MAJIME_DEFAULT_CONFS);
    let iou = iou_threshold.unwrap_or(DEFAULT_IOU_THRESHOLD);
    let mut out = detect_yolo26_in_image(Yolo26Variant::MajimeV2, img, &confs, iou)?;
    if conf_per_class.is_none() {
        out.detections = filter_majime_v2_text_free(img, out.detections);
    }
    Ok(out)
}

pub fn detect_shimeji_v1(
    img: &DynamicImage,
    conf: Option<f32>,
    iou_threshold: Option<f32>,
) -> Result<Yolo26Output, String> {
    let c = conf.unwrap_or(SHIMEJI_DEFAULT_CONF);
    let iou = iou_threshold.unwrap_or(DEFAULT_IOU_THRESHOLD);
    detect_yolo26_in_image(Yolo26Variant::ShimejiV1, img, &[c], iou)
}

fn containment_ratio(inner: Rect, outer: Rect) -> f32 {
    let ix0 = inner.x.max(outer.x);
    let iy0 = inner.y.max(outer.y);
    let ix1 = (inner.x + inner.w).min(outer.x + outer.w);
    let iy1 = (inner.y + inner.h).min(outer.y + outer.h);
    if ix1 <= ix0 || iy1 <= iy0 {
        return 0.0;
    }
    let inter = (ix1 - ix0) as f32 * (iy1 - iy0) as f32;
    let inner_area = (inner.w as f32 * inner.h as f32).max(1.0);
    inter / inner_area
}

/// Pipeline-ready unified detection box that carries both the display/typeset container rect
/// and the tight text cleaning/OCR rect(s) when predicted by 3-class `MajimeV1`.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct UnifiedDetectedRegion {
    pub rect: Rect,
    pub text_rects: Vec<Rect>,
    /// Pipeline label convention: `1` = Speech Bubble / Bubble Text, `2` = Free Text / SFX.
    pub label: i64,
    pub score: f32,
    pub class_name: String,
    /// True when `rect` is already a full speech bubble boundary (e.g. `MajimeV1` class 0 or `ShimejiV1`),
    /// so downstream does not need to blindly inflate a tight text box.
    pub is_bubble_bounds: bool,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct UnifiedDetectionOutput {
    pub detector: String,
    pub width: u32,
    pub height: u32,
    pub regions: Vec<UnifiedDetectedRegion>,
}

/// Resolves a provider string (`"majime_v2"`, legacy `"majime_v1"`, `"shimeji_v1"`, `"ogkalu"`, `"yolo_shima"`, etc.)
/// into a canonical detector choice with safe fallback if an optional `.onnx` file is absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectorChoice {
    MajimeV2,
    ShimejiV1,
    Ogkalu,
}

pub fn resolve_detector_choice(provider: &str) -> DetectorChoice {
    let p = provider.trim().to_ascii_lowercase();
    if p.contains("shimeji") {
        if shimeji_model_path().map(|f| f.is_file()).unwrap_or(false) {
            return DetectorChoice::ShimejiV1;
        }
    }
    if p.contains("majime") {
        if majime_model_path().map(|f| f.is_file()).unwrap_or(false) {
            return DetectorChoice::MajimeV2;
        }
    }
    if p.contains("ogkalu") || p.contains("yolo_shima") || p == "shima" {
        return DetectorChoice::Ogkalu;
    }
    // Default preference when unspecified: MajimeV2 -> ShimejiV1 -> Ogkalu
    if majime_model_path().map(|f| f.is_file()).unwrap_or(false) {
        DetectorChoice::MajimeV2
    } else if shimeji_model_path().map(|f| f.is_file()).unwrap_or(false) {
        DetectorChoice::ShimejiV1
    } else {
        DetectorChoice::Ogkalu
    }
}

/// Runs the selected detector (`MajimeV2`, `ShimejiV1`, or `Ogkalu`) and normalizes its output
/// into the unified pipeline structure expected by Clean, OCR, and Typesetting routes.
pub fn detect_unified(
    provider: &str,
    img: &DynamicImage,
    text_only: bool,
    include_free_text: bool,
    strict_shimeji: bool,
) -> Result<UnifiedDetectionOutput, String> {
    match resolve_detector_choice(provider) {
        DetectorChoice::MajimeV2 => {
            let out = detect_majime_v2(img, None, None)?;
            let mut bubbles: Vec<&Yolo26Detection> = Vec::new();
            let mut text_bubbles: Vec<&Yolo26Detection> = Vec::new();
            let mut text_frees: Vec<&Yolo26Detection> = Vec::new();
            for d in &out.detections {
                match d.class_id {
                    0 => bubbles.push(d),
                    1 => text_bubbles.push(d),
                    2 => text_frees.push(d),
                    _ => {}
                }
            }

            let mut regions = Vec::new();
            if text_only {
                // Text-tight mode: prefer tight `text_bubble` (class 1) + `text_free` (class 2).
                for tb in &text_bubbles {
                    regions.push(UnifiedDetectedRegion {
                        rect: tb.rect,
                        text_rects: vec![tb.rect],
                        label: 1,
                        score: tb.conf,
                        class_name: tb.class_name.clone(),
                        is_bubble_bounds: false,
                    });
                }
                // Recover any bubble whose inner text_bubble wasn't emitted separately
                for b in &bubbles {
                    let covered = text_bubbles
                        .iter()
                        .any(|tb| containment_ratio(tb.rect, b.rect) >= 0.45 || box_iou(tb.rect, b.rect) >= 0.25);
                    if !covered {
                        regions.push(UnifiedDetectedRegion {
                            rect: b.rect,
                            text_rects: vec![b.rect],
                            label: 1,
                            score: b.conf,
                            class_name: b.class_name.clone(),
                            is_bubble_bounds: true,
                        });
                    }
                }
                if include_free_text {
                    for tf in &text_frees {
                        let dup = regions.iter().any(|r| box_iou(tf.rect, r.rect) >= 0.55);
                        if !dup {
                            regions.push(UnifiedDetectedRegion {
                                rect: tf.rect,
                                text_rects: vec![tf.rect],
                                label: 2,
                                score: tf.conf,
                                class_name: tf.class_name.clone(),
                                is_bubble_bounds: false,
                            });
                        }
                    }
                }
            } else {
                // All-in-One Bubble + Text mode: use crisp `bubble` contour paired with matched `text_bubble`s!
                let mut matched_tb = vec![false; text_bubbles.len()];
                for b in &bubbles {
                    let mut inner_texts = Vec::new();
                    for (ti, tb) in text_bubbles.iter().enumerate() {
                        if containment_ratio(tb.rect, b.rect) >= 0.50 || box_iou(tb.rect, b.rect) >= 0.35 {
                            matched_tb[ti] = true;
                            inner_texts.push(tb.rect);
                        }
                    }
                    let text_rects = if inner_texts.is_empty() {
                        vec![b.rect]
                    } else {
                        inner_texts
                    };
                    regions.push(UnifiedDetectedRegion {
                        rect: b.rect,
                        text_rects,
                        label: 1,
                        score: b.conf,
                        class_name: b.class_name.clone(),
                        is_bubble_bounds: true,
                    });
                }
                // Include any unenclosed/orphan `text_bubble` so no dialogue is missed
                for (ti, tb) in text_bubbles.iter().enumerate() {
                    if !matched_tb[ti] {
                        regions.push(UnifiedDetectedRegion {
                            rect: tb.rect,
                            text_rects: vec![tb.rect],
                            label: 1,
                            score: tb.conf,
                            class_name: tb.class_name.clone(),
                            is_bubble_bounds: false,
                        });
                    }
                }
                if include_free_text {
                    for tf in &text_frees {
                        let dup = regions
                            .iter()
                            .any(|r| containment_ratio(tf.rect, r.rect) >= 0.65 || box_iou(tf.rect, r.rect) >= 0.50);
                        if !dup {
                            regions.push(UnifiedDetectedRegion {
                                rect: tf.rect,
                                text_rects: vec![tf.rect],
                                label: 2,
                                score: tf.conf,
                                class_name: tf.class_name.clone(),
                                is_bubble_bounds: false,
                            });
                        }
                    }
                }
            }

            Ok(UnifiedDetectionOutput {
                detector: out.detector,
                width: out.width,
                height: out.height,
                regions,
            })
        }
        DetectorChoice::ShimejiV1 => {
            let conf = if strict_shimeji {
                SHIMEJI_STRICT_CONF
            } else {
                SHIMEJI_DEFAULT_CONF
            };
            let out = detect_shimeji_v1(img, Some(conf), None)?;
            let regions = out
                .detections
                .into_iter()
                .map(|d| UnifiedDetectedRegion {
                    rect: d.rect,
                    text_rects: vec![d.rect],
                    label: 1,
                    score: d.conf,
                    class_name: d.class_name,
                    is_bubble_bounds: true,
                })
                .collect();
            Ok(UnifiedDetectionOutput {
                detector: out.detector,
                width: out.width,
                height: out.height,
                regions,
            })
        }
        DetectorChoice::Ogkalu => {
            let OgkaluDetectionOutput {
                detector,
                width,
                height,
                boxes,
            } = crate::ai::ogkalu::detect_text_bubbles_in_image(img, include_free_text)?;
            let regions = boxes
                .into_iter()
                .map(|b: DetectedBox| UnifiedDetectedRegion {
                    rect: b.rect,
                    text_rects: vec![b.rect],
                    label: b.label,
                    score: b.score,
                    class_name: if b.label == 2 {
                        "text_free".to_string()
                    } else {
                        "text_bubble".to_string()
                    },
                    is_bubble_bounds: false,
                })
                .collect();
            Ok(UnifiedDetectionOutput {
                detector,
                width,
                height,
                regions,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_tiles_handles_portrait_spread_and_long_webtoon() {
        // Standard manga portrait (1114x1600 -> h/w = 1.44, w/h = 0.70): 1 tile
        let portrait = compute_inference_tiles(1114, 1600);
        assert_eq!(portrait, vec![(0, 0, 1114, 1600)]);

        // Double-page spread (2200x1500 -> w/h = 1.47 > 1.25): 2 tiles with 3% overlap each side
        let spread = compute_inference_tiles(2200, 1500);
        assert_eq!(spread.len(), 2);
        assert_eq!(spread[0], (0, 0, 1166, 1500));
        assert_eq!(spread[1], (1034, 0, 2200, 1500));

        // Long Webtoon strip (800x4000 -> h/w = 5.0 > 2.2): tile_h = 1160, stride = 870 (25% overlap)
        let webtoon = compute_inference_tiles(800, 4000);
        assert!(webtoon.len() >= 4, "Expected >=4 tiles for 800x4000 strip, got {}", webtoon.len());
        assert_eq!(webtoon.first().unwrap().1, 0);
        assert_eq!(webtoon.last().unwrap().3, 4000);
        for pair in webtoon.windows(2) {
            assert!(pair[0].3 > pair[1].1, "Adjacent webtoon tiles must overlap");
        }
    }

    #[test]
    fn per_class_nms_suppresses_same_class_duplicates_but_keeps_different_classes() {
        let dets = vec![
            Yolo26Detection {
                bbox: [100.0, 100.0, 200.0, 200.0],
                rect: Rect { x: 100, y: 100, w: 100, h: 100 },
                conf: 0.95,
                class_id: 0,
                class_name: "bubble".into(),
            },
            Yolo26Detection {
                bbox: [104.0, 102.0, 198.0, 198.0],
                rect: Rect { x: 104, y: 102, w: 94, h: 96 },
                conf: 0.72,
                class_id: 0,
                class_name: "bubble".into(),
            },
            Yolo26Detection {
                bbox: [105.0, 105.0, 195.0, 195.0],
                rect: Rect { x: 105, y: 105, w: 90, h: 90 },
                conf: 0.88,
                class_id: 1,
                class_name: "text_bubble".into(),
            },
        ];
        let kept = per_class_nms(dets, 0.50);
        assert_eq!(kept.len(), 2, "Duplicate class 0 should be suppressed while class 1 is preserved");
        assert!(kept.iter().any(|d| d.class_id == 0 && (d.conf - 0.95).abs() < 1e-4));
        assert!(kept.iter().any(|d| d.class_id == 1 && (d.conf - 0.88).abs() < 1e-4));
    }

    #[test]
    fn page_number_and_word_helpers_behave_accurately() {
        assert!(is_pure_page_number_text("01"));
        assert!(is_pure_page_number_text("35"));
        assert!(is_pure_page_number_text("106"));
        assert!(!is_pure_page_number_text("wood"));
        assert!(!is_pure_page_number_text("soy flour"));
        assert!(!is_pure_page_number_text(""));
        assert!(has_plausible_word_chars("soy flour"));
        assert!(has_plausible_word_chars("hi"));
        assert!(!has_plausible_word_chars("."));
        assert!(!has_plausible_word_chars("1"));
    }

    #[test]
    fn real_majime_and_shimeji_onnx_models_run_and_match_python_pt_parity() {
        let maj_path = majime_model_path().expect("workspace");
        let shi_path = shimeji_model_path().expect("workspace");
        if !maj_path.is_file() || !shi_path.is_file() {
            eprintln!("Skipping YOLO26 real inference test (ONNX files not present).");
            return;
        }

        // Legacy "majime_v1" provider string must auto-upgrade cleanly to MajimeV2
        assert_eq!(resolve_detector_choice("majime_v1"), DetectorChoice::MajimeV2);
        assert_eq!(resolve_detector_choice("majime_v2"), DetectorChoice::MajimeV2);

        // Verify clean 0-FP run on blank white canvas
        let blank = DynamicImage::ImageRgb8(RgbImage::from_pixel(640, 896, image::Rgb([255, 255, 255])));
        let maj_blank = detect_majime_v2(&blank, None, None).expect("MajimeV2 inference on blank");
        let shi_blank = detect_shimeji_v1(&blank, None, None).expect("ShimejiV1 inference on blank");
        assert_eq!(maj_blank.detections.len(), 0, "MajimeV2 should produce 0 FP on blank white page");
        assert_eq!(shi_blank.detections.len(), 0, "ShimejiV1 should produce 0 FP on blank white page");

        // Verify ShimejiV1 parity + MajimeV2 bubbles on Ch 10 Page 02
        let sample_page = std::path::Path::new(r"D:\Users\ASUS\Downloads\Shimeji Simulation\Vol 1\Vol 1 Ch 10 - Dream\page_002.png");
        if sample_page.is_file() {
            let img = image::open(sample_page).expect("open sample page");
            let maj = detect_majime_v2(&img, None, None).expect("MajimeV2 real page");
            let shi = detect_shimeji_v1(&img, Some(0.30), Some(0.50)).expect("ShimejiV1 real page");
            let maj_bubbles = maj.detections.iter().filter(|d| d.class_id == 0).count();
            assert_eq!(maj_bubbles, 4, "MajimeV2 should detect all 4 bubbles on Ch10 Page02");
            assert_eq!(shi.detections.len(), 4, "ShimejiV1 Rust ONNX count must match Python .pt (4)");
        }

        // Verify MajimeV2 + Anti-FP captures all 15 bubbles + >=12 tiny handwritten whispers on Ch 6 Page 06
        let ch6_p6 = std::path::Path::new(r"D:\Users\ASUS\Downloads\Shimeji Simulation\Vol 1\Vol 1 Ch 6 - Rain\page_006.png");
        if ch6_p6.is_file() {
            let img = image::open(ch6_p6).expect("open ch6 page 6");
            let out = detect_unified("majime_v2", &img, false, true, false).expect("MajimeV2 Ch6 Page06");
            let bubbles = out.regions.iter().filter(|r| r.label == 1).count();
            let free_txts = out.regions.iter().filter(|r| r.label == 2).count();
            assert!(bubbles >= 15, "Should preserve all 15 bubbles, got {bubbles}");
            assert!(free_txts >= 12, "MajimeV2 + Anti-FP should capture >=12 handwritten whispers, got {free_txts}");
        }

        // Verify Anti-FP removes bookshelf & page-number FPs on Vol 3 Ch 24 Page 03
        let ch24_p3 = std::path::Path::new(r"D:\Users\ASUS\Downloads\Shimeji Simulation\Vol 3\Vol 3 Ch 24 - Writing Lyrics\page_003.png");
        if ch24_p3.is_file() {
            let img = image::open(ch24_p3).expect("open ch24 page 3");
            let out = detect_unified("majime_v2", &img, false, true, false).expect("MajimeV2 Ch24 Page03");
            let bubbles = out.regions.iter().filter(|r| r.label == 1).count();
            let free_txts = out.regions.iter().filter(|r| r.label == 2).count();
            assert_eq!(bubbles, 16, "Should preserve all 16 bubbles on Ch24 Page03");
            assert_eq!(free_txts, 0, "Anti-FP should eliminate bookshelf & page-number FPs on Ch24 Page03");
        }
    }

    #[test]
    #[ignore = "Manual 11-page end-to-end Auto-Clean speed benchmark on Shimeji Simulation"]
    fn benchmark_11pages_autoclean_speed() {
        let dir = std::path::Path::new(r"D:\Users\ASUS\Downloads\Shimeji Simulation\Vol 1\Vol 1 Ch 6 - Rain");
        if !dir.is_dir() {
            eprintln!("Skipping benchmark: folder missing");
            return;
        }
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension()
                    .and_then(|s| s.to_str())
                    .map(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp"))
                    .unwrap_or(false)
            })
            .collect();
        files.sort();
        let total_pages = files.len();
        let pages: Vec<RgbImage> = files
            .iter()
            .map(|p| image::open(p).expect("open page").to_rgb8())
            .collect();

        // Warmup MajimeV2 (simulates background pre-warm after app launch)
        let tw = std::time::Instant::now();
        warmup_default_detector();
        eprintln!("Pre-warm MajimeV2: {:.2}s", tw.elapsed().as_secs_f64());

        eprintln!("=== 11-PAGE PIPELINED ROI AUTO-CLEAN BENCHMARK (GPU Detect || CPU ROI Clean + Clustered LaMa + CatmullRom Thumb) ===");
        let t_all = std::time::Instant::now();
        let (tx, rx) = std::sync::mpsc::sync_channel::<(usize, RgbImage, UnifiedDetectionOutput, u128)>(2);
        let pages_prod = pages.clone();
        let prod = std::thread::spawn(move || {
            for (i, img) in pages_prod.into_iter().enumerate() {
                let td = std::time::Instant::now();
                let dyn_img = DynamicImage::ImageRgb8(img);
                let out = detect_unified("majime_v2", &dyn_img, false, true, false).expect("detect_unified");
                let dt_det = td.elapsed().as_millis();
                tx.send((i, dyn_img.into_rgb8(), out, dt_det)).unwrap();
            }
        });

        let mut sum_detect_ms = 0u128;
        let mut sum_clean_ms = 0u128;
        let mut sum_cleaned = 0usize;
        for (i, src, out, dt_det) in rx {
            sum_detect_ms += dt_det;
            let tc = std::time::Instant::now();
            let res = crate::server::detect_routes::clean_detected_page_roi_fast(
                &src,
                src.clone(),
                out,
                false,
                true,
                "auto",
                true,
                0,
            );
            let dt_clean = tc.elapsed().as_millis();
            sum_clean_ms += dt_clean;
            sum_cleaned += res.cleaned_count;
            eprintln!(
                "  Page {:2}/{}: det={:4}ms | roi_clean+lama+thumb={:4}ms | regions={:2} cleaned={:2} skipped={:2}",
                i + 1,
                total_pages,
                dt_det,
                dt_clean,
                res.out.regions.len(),
                res.cleaned_count,
                res.skipped_count
            );
        }
        prod.join().unwrap();
        eprintln!(
            "=== TOTAL WALL-CLOCK ({total_pages} pages, pipelined warm): {:.2}s (sum_det={:.2}s + sum_clean={:.2}s overlapped, cleaned={sum_cleaned}) ===",
            t_all.elapsed().as_secs_f64(),
            sum_detect_ms as f64 / 1000.0,
            sum_clean_ms as f64 / 1000.0
        );
    }
}
