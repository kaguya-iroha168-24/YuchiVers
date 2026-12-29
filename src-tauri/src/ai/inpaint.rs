use image::{GrayImage, Rgb, RgbImage};
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Tensor;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::ai::build_ort_session;
use crate::backend::workspace;

const LAMA_TILE: usize = 512;
const LAMA_STRIDE: usize = 384;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InpaintOutput {
    pub engine: String,
    pub output_path: String,
    pub width: u32,
    pub height: u32,
    pub masked_pixels: usize,
    pub elapsed_ms: u128,
}

struct LamaEngine {
    session: Session,
    img_input_name: String,
    mask_input_name: String,
    output_is_unit: Option<bool>,
    is_gpu: bool,
    model_path: PathBuf,
    cpu_threads: usize,
}

static LAMA_ENGINE: Mutex<Option<LamaEngine>> = Mutex::new(None);
static LAMA_LAST_USED_MS: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn reset_session() {
    if let Ok(mut guard) = LAMA_ENGINE.lock() {
        *guard = None;
    }
    LAMA_LAST_USED_MS.store(0, Ordering::Relaxed);
}

/// Drop the cached ~350 MB LaMa ONNX session if it has been idle longer than `idle_ms`.
/// Non-blocking (`try_lock`) so it never stalls an active inpaint job.
pub(crate) fn unload_if_idle(idle_ms: u64) -> bool {
    let last = LAMA_LAST_USED_MS.load(Ordering::Relaxed);
    if last == 0 || now_ms().saturating_sub(last) < idle_ms {
        return false;
    }
    if let Ok(mut guard) = LAMA_ENGINE.try_lock() {
        if guard.is_some() {
            *guard = None;
            LAMA_LAST_USED_MS.store(0, Ordering::Relaxed);
            return true;
        }
    }
    false
}

pub fn find_lama_model_path() -> Result<PathBuf, String> {
    if let Ok(env_path) = std::env::var("YUCHI_LAMA_MODEL") {
        let p = PathBuf::from(env_path.trim());
        if p.is_file() {
            return Ok(p);
        }
    }
    let root = workspace()?;
    let candidates = [
        root.join("resources/models/lama/lama_manga.onnx"),
        root.join("resources/models/lama/lama_fp32.onnx"),
        root.join("resources/models/lama/anime-lama.onnx"),
        root.join("resources/models/lama.onnx"),
    ];
    for cand in candidates {
        if cand.is_file() {
            let meta = std::fs::metadata(&cand).map_err(|e| format!("Failed stating LaMa model: {e}"))?;
            if meta.len() > 1024 {
                return Ok(cand);
            }
        }
    }
    Err("LaMa ONNX model missing or still a Git LFS pointer. Restore resources/models/lama/lama_manga.onnx.".into())
}

fn resolve_input_names(session: &Session) -> (String, String) {
    let inputs = session.inputs();
    let mut img_name = inputs
        .first()
        .map(|i| i.name().to_string())
        .unwrap_or_else(|| "image".to_string());
    let mut mask_name = inputs
        .get(1)
        .map(|i| i.name().to_string())
        .unwrap_or_else(|| "mask".to_string());

    for inp in inputs {
        let low = inp.name().to_ascii_lowercase();
        if low.contains("mask") {
            mask_name = inp.name().to_string();
        } else if low.contains("image") {
            img_name = inp.name().to_string();
        }
    }
    (img_name, mask_name)
}

fn lock_or_init_engine() -> Result<std::sync::MutexGuard<'static, Option<LamaEngine>>, String> {
    let mut guard = LAMA_ENGINE
        .lock()
        .map_err(|_| "LaMa engine lock poisoned.".to_string())?;
    LAMA_LAST_USED_MS.store(now_ms(), Ordering::Relaxed);
    if guard.is_some() {
        return Ok(guard);
    }
    let path = find_lama_model_path()?;
    let cpu_threads = std::thread::available_parallelism()
        .map(|n| ((n.get() * 3) / 4).clamp(4, 12))
        .unwrap_or(6);

    // LaMa uses RFFT/MatMul ops unsupported by DirectML on Windows; run directly on CPU with
    // Level3 graph optimization to avoid DirectML cold-start fallback stalls and maximize CPU speed.
    let (session, provider) =
        build_ort_session(&path, GraphOptimizationLevel::Level3, cpu_threads, false, "LaMa")?;

    let (img_input_name, mask_input_name) = resolve_input_names(&session);
    *guard = Some(LamaEngine {
        session,
        img_input_name,
        mask_input_name,
        output_is_unit: None,
        is_gpu: provider == "DirectML (GPU)",
        model_path: path,
        cpu_threads,
    });
    Ok(guard)
}

/// Binary circular dilation matching `mask_processor.dilate_mask`.
pub fn dilate_mask(mask: &GrayImage, radius: u32) -> GrayImage {
    if radius == 0 {
        return mask.clone();
    }
    let (w, h) = mask.dimensions();
    let mut out = GrayImage::new(w, h);
    let r = radius as i32;
    let r2 = r * r;
    let mut offsets = Vec::new();
    for dy in -r..=r {
        for dx in -r..=r {
            if dx * dx + dy * dy <= r2 {
                offsets.push((dx, dy));
            }
        }
    }
    let src = mask.as_raw();
    let dst = out.as_mut();
    let wu = w as usize;
    let hi = h as i32;
    let wi = w as i32;

    for y in 0..hi {
        let row = y as usize * wu;
        for x in 0..wi {
            if src[row + x as usize] == 0 {
                continue;
            }
            for &(dx, dy) in &offsets {
                let nx = x + dx;
                let ny = y + dy;
                if nx >= 0 && ny >= 0 && nx < wi && ny < hi {
                    dst[ny as usize * wu + nx as usize] = 255;
                }
            }
        }
    }
    out
}

fn median_u8(mut vals: Vec<u8>) -> u8 {
    if vals.is_empty() {
        return 255;
    }
    vals.sort_unstable();
    vals[vals.len() / 2]
}

fn median_f32(mut vals: Vec<f32>) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    vals.sort_by(|a, b| a.total_cmp(b));
    vals[vals.len() / 2]
}

fn tile_starts(start: usize, end: usize, limit: usize, tile: usize, stride: usize) -> Vec<usize> {
    if limit <= tile {
        return vec![0];
    }
    if end.saturating_sub(start) <= tile.saturating_sub(96) {
        let center = (start + end) / 2;
        return vec![center.saturating_sub(tile / 2).min(limit - tile)];
    }
    let first = start.saturating_sub(64).min(limit - tile);
    let mut starts = vec![first];
    let target_end = (end + 64).min(limit);
    while *starts.last().unwrap() + tile < target_end {
        let nxt = (*starts.last().unwrap() + stride).min(limit - tile);
        if nxt <= *starts.last().unwrap() {
            break;
        }
        starts.push(nxt);
    }
    starts
}

fn run_lama_patch(
    engine: &mut LamaEngine,
    patch_img: &RgbImage,
    patch_mask: &GrayImage,
) -> Result<RgbImage, String> {
    let (sw, sh) = (patch_img.width() as usize, patch_img.height() as usize);
    let pad_t = (LAMA_TILE - sh) / 2;
    let pad_l = (LAMA_TILE - sw) / 2;

    // Border-median fill prevents dark halo artifacts on patches smaller than 512x512
    let fill_rgb = if sh < LAMA_TILE || sw < LAMA_TILE {
        let mut rs = Vec::with_capacity(2 * (sw + sh));
        let mut gs = Vec::with_capacity(2 * (sw + sh));
        let mut bs = Vec::with_capacity(2 * (sw + sh));
        for x in 0..sw {
            for &y in &[0, sh - 1] {
                let p = patch_img.get_pixel(x as u32, y as u32).0;
                rs.push(p[0]);
                gs.push(p[1]);
                bs.push(p[2]);
            }
        }
        for y in 0..sh {
            for &x in &[0, sw - 1] {
                let p = patch_img.get_pixel(x as u32, y as u32).0;
                rs.push(p[0]);
                gs.push(p[1]);
                bs.push(p[2]);
            }
        }
        [median_u8(rs), median_u8(gs), median_u8(bs)]
    } else {
        [255, 255, 255]
    };

    let plane = LAMA_TILE * LAMA_TILE;
    let mut img_t = vec![0.0f32; 3 * plane];
    let mut msk_t = vec![0.0f32; plane];

    let fill_f = [
        fill_rgb[0] as f32 / 255.0,
        fill_rgb[1] as f32 / 255.0,
        fill_rgb[2] as f32 / 255.0,
    ];
    for idx in 0..plane {
        img_t[idx] = fill_f[0];
        img_t[plane + idx] = fill_f[1];
        img_t[2 * plane + idx] = fill_f[2];
    }

    let src_raw = patch_img.as_raw();
    let msk_raw = patch_mask.as_raw();
    for y in 0..sh {
        let dst_row = (pad_t + y) * LAMA_TILE + pad_l;
        let src_row = y * sw;
        for x in 0..sw {
            let m = if msk_raw[src_row + x] > 0 { 1.0f32 } else { 0.0f32 };
            let keep = 1.0 - m;
            let sbase = (src_row + x) * 3;
            let didx = dst_row + x;
            msk_t[didx] = m;
            img_t[didx] = (src_raw[sbase] as f32 / 255.0) * keep;
            img_t[plane + didx] = (src_raw[sbase + 1] as f32 / 255.0) * keep;
            img_t[2 * plane + didx] = (src_raw[sbase + 2] as f32 / 255.0) * keep;
        }
    }

    let img_tensor = Tensor::from_array(([1usize, 3, LAMA_TILE, LAMA_TILE], img_t.clone()))
        .map_err(|e| format!("Failed creating LaMa image tensor: {e}"))?;
    let msk_tensor = Tensor::from_array(([1usize, 1, LAMA_TILE, LAMA_TILE], msk_t.clone()))
        .map_err(|e| format!("Failed creating LaMa mask tensor: {e}"))?;

    let outputs = engine
        .session
        .run(ort::inputs![
            engine.img_input_name.as_str() => img_tensor,
            engine.mask_input_name.as_str() => msk_tensor,
        ])
        .map_err(|e| format!("LaMa ONNX inference failed: {e}"))?;

    let (_shape, out_t) = outputs[0]
        .try_extract_tensor::<f32>()
        .map_err(|e| format!("Failed extracting LaMa output tensor: {e}"))?;

    if out_t.len() < 3 * plane {
        return Err("LaMa output tensor has unexpected size.".into());
    }

    // Calibrate [0,1] vs [0,255] output scale once per model
    let is_unit = match engine.output_is_unit {
        Some(v) => v,
        None => {
            let mut ref_in = Vec::new();
            let mut ref_out = Vec::new();
            let mut out_max = 0.0f32;
            let mut in_max = 0.0f32;
            for idx in (0..plane).step_by(4) {
                let r_in = img_t[idx];
                let g_in = img_t[plane + idx];
                let b_in = img_t[2 * plane + idx];
                let r_out = out_t[idx];
                let g_out = out_t[plane + idx];
                let b_out = out_t[2 * plane + idx];
                let cmax = r_in.max(g_in).max(b_in);
                in_max = in_max.max(cmax);
                out_max = out_max.max(r_out).max(g_out).max(b_out);
                if msk_t[idx] == 0.0 && cmax >= 0.25 {
                    ref_in.push(r_in);
                    ref_out.push(r_out);
                }
            }
            let calibrated = if !ref_in.is_empty() {
                let mi = median_f32(ref_in);
                let mo = median_f32(ref_out);
                if mi > 0.15 {
                    Some((mo / mi) < 10.0)
                } else {
                    None
                }
            } else {
                None
            };
            let resolved = calibrated.unwrap_or_else(|| out_max <= 1.5 && in_max >= 0.2);
            if calibrated.is_some() || out_max > 2.0 {
                engine.output_is_unit = Some(resolved);
            }
            resolved
        }
    };

    // Detect monochrome/B&W manga patches so LaMa cannot hallucinate neon green/magenta chroma noise
    let mut unmasked_cnt = 0usize;
    let mut color_cnt = 0usize;
    for y in 0..sh {
        let src_row = y * sw;
        for x in 0..sw {
            if msk_raw[src_row + x] == 0 {
                unmasked_cnt += 1;
                let sbase = (src_row + x) * 3;
                let r = src_raw[sbase] as i16;
                let g = src_raw[sbase + 1] as i16;
                let b = src_raw[sbase + 2] as i16;
                if (r - g).abs().max((g - b).abs()).max((r - b).abs()) > 14 {
                    color_cnt += 1;
                }
            }
        }
    }
    let is_monochrome_patch = unmasked_cnt > 0 && (color_cnt * 100 <= unmasked_cnt * 2);

    let scale = if is_unit { 255.0f32 } else { 1.0f32 };
    let mut out_img = RgbImage::new(sw as u32, sh as u32);
    for y in 0..sh {
        let src_row = (pad_t + y) * LAMA_TILE + pad_l;
        for x in 0..sw {
            let didx = src_row + x;
            let r = (out_t[didx] * scale).clamp(0.0, 255.0);
            let g = (out_t[plane + didx] * scale).clamp(0.0, 255.0);
            let b = (out_t[2 * plane + didx] * scale).clamp(0.0, 255.0);
            if is_monochrome_patch {
                let y_luma = (0.299 * r + 0.587 * g + 0.114 * b).round().clamp(0.0, 255.0) as u8;
                out_img.put_pixel(x as u32, y as u32, Rgb([y_luma, y_luma, y_luma]));
            } else {
                out_img.put_pixel(x as u32, y as u32, Rgb([r.round() as u8, g.round() as u8, b.round() as u8]));
            }
        }
    }
    Ok(out_img)
}

/// Run tiled LaMa ONNX inpainting on `image` using binary `mask`, preserving
/// 100% of pixels outside `mask`.
pub fn inpaint_lama(image: &RgbImage, mask: &GrayImage) -> Result<(RgbImage, usize), String> {
    let (w, h) = image.dimensions();
    if mask.dimensions() != (w, h) {
        return Err("Mask dimensions do not match image dimensions.".into());
    }
    let (wu, hu) = (w as usize, h as usize);
    let mut min_x = wu;
    let mut max_x = 0usize;
    let mut min_y = hu;
    let mut max_y = 0usize;
    let mut masked_pixels = 0usize;

    let m_raw = mask.as_raw();
    for y in 0..hu {
        let row = y * wu;
        for x in 0..wu {
            if m_raw[row + x] > 0 {
                masked_pixels += 1;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    if masked_pixels == 0 {
        return Err("The mask is empty. Detect text or add a mask stroke first.".into());
    }

    let y_starts = tile_starts(min_y, max_y + 1, hu, LAMA_TILE, LAMA_STRIDE);
    let x_starts = tile_starts(min_x, max_x + 1, wu, LAMA_TILE, LAMA_STRIDE);

    let mut engine_guard = lock_or_init_engine()?;
    let engine = engine_guard
        .as_mut()
        .ok_or_else(|| "LaMa engine failed to initialize.".to_string())?;

    let mut acc = vec![0.0f32; wu * hu * 3];
    let mut wgt = vec![0.0f32; wu * hu];
    let ramp: Vec<f32> = (0..LAMA_TILE)
        .map(|i| {
            let d = ((i + 1).min(LAMA_TILE - i)) as f32 / 64.0;
            d.clamp(0.05, 1.0)
        })
        .collect();

    for &ty0 in &y_starts {
        let ty1 = (ty0 + LAMA_TILE).min(hu);
        let th = ty1 - ty0;
        for &tx0 in &x_starts {
            let tx1 = (tx0 + LAMA_TILE).min(wu);
            let tw = tx1 - tx0;

            // Fast skip: do NOT run LaMa inference on tiles containing zero masked pixels!
            let mut tile_has_mask = false;
            'check_tile: for py in 0..th {
                let row = (ty0 + py) * wu + tx0;
                for px in 0..tw {
                    if m_raw[row + px] > 0 {
                        tile_has_mask = true;
                        break 'check_tile;
                    }
                }
            }
            if !tile_has_mask {
                continue;
            }

            let mut patch_img = RgbImage::new(tw as u32, th as u32);
            let mut patch_mask = GrayImage::new(tw as u32, th as u32);
            for py in 0..th {
                for px in 0..tw {
                    patch_img.put_pixel(px as u32, py as u32, *image.get_pixel((tx0 + px) as u32, (ty0 + py) as u32));
                    patch_mask.put_pixel(px as u32, py as u32, *mask.get_pixel((tx0 + px) as u32, (ty0 + py) as u32));
                }
            }

            let out_patch = match run_lama_patch(engine, &patch_img, &patch_mask) {
                Ok(p) => p,
                Err(err) if engine.is_gpu => {
                    eprintln!(
                        "[YuchiVers] LaMa DirectML runtime op unsupported ({err}); switching LaMa cleanly to CPU."
                    );
                    let (cpu_session, _) = build_ort_session(
                        &engine.model_path,
                        GraphOptimizationLevel::Level1,
                        engine.cpu_threads,
                        false,
                        "LaMa",
                    )?;
                    let (img_n, mask_n) = resolve_input_names(&cpu_session);
                    engine.session = cpu_session;
                    engine.img_input_name = img_n;
                    engine.mask_input_name = mask_n;
                    engine.output_is_unit = None;
                    engine.is_gpu = false;
                    run_lama_patch(engine, &patch_img, &patch_mask)?
                }
                Err(err) => return Err(err),
            };
            for py in 0..th {
                let ry = ramp[py];
                let dst_row = (ty0 + py) * wu + tx0;
                for px in 0..tw {
                    let wt = ry * ramp[px];
                    let p = out_patch.get_pixel(px as u32, py as u32).0;
                    let idx = dst_row + px;
                    wgt[idx] += wt;
                    let base = idx * 3;
                    acc[base] += p[0] as f32 * wt;
                    acc[base + 1] += p[1] as f32 * wt;
                    acc[base + 2] += p[2] as f32 * wt;
                }
            }
        }
    }

    let mut result = image.clone();
    for y in 0..hu {
        let row = y * wu;
        for x in 0..wu {
            let idx = row + x;
            if m_raw[idx] > 0 && wgt[idx] > 0.0 {
                let inv = 1.0 / wgt[idx];
                let base = idx * 3;
                result.put_pixel(
                    x as u32,
                    y as u32,
                    Rgb([
                        (acc[base] * inv).clamp(0.0, 255.0).round() as u8,
                        (acc[base + 1] * inv).clamp(0.0, 255.0).round() as u8,
                        (acc[base + 2] * inv).clamp(0.0, 255.0).round() as u8,
                    ]),
                );
            }
        }
    }

    Ok((result, masked_pixels))
}

/// Groups nearby masked region rectangles into minimal 512x512 LaMa patches (core <= 416x416,
/// >= 48px context margin) so a page with many scattered `text_free` regions runs only 1-3 LaMa
/// passes instead of N separate full-page passes. Falls back cleanly to tiled `inpaint_lama` for
/// oversized regions (> 448px).
pub fn inpaint_lama_clusters(
    image: &RgbImage,
    mask: &GrayImage,
    region_rects: &[[i32; 4]],
) -> Result<(RgbImage, usize, usize), String> {
    let (w, h) = image.dimensions();
    if mask.dimensions() != (w, h) {
        return Err("Mask dimensions do not match image dimensions.".into());
    }
    if region_rects.is_empty() {
        return Ok((image.clone(), 0, 0));
    }

    let (wu, hu) = (w as usize, h as usize);
    let m_raw = mask.as_raw();

    // Compute tight actual mask bbox per region (skipping any region with 0 mask pixels)
    let mut boxes: Vec<(usize, usize, usize, usize)> = Vec::with_capacity(region_rects.len());
    for &[rx, ry, rw, rh] in region_rects {
        let pad = 24usize;
        let sx0 = (rx.max(0) as usize).saturating_sub(pad);
        let sy0 = (ry.max(0) as usize).saturating_sub(pad);
        let sx1 = ((rx + rw).max(0) as usize + pad).min(wu);
        let sy1 = ((ry + rh).max(0) as usize + pad).min(hu);
        let (mut mx0, mut my0, mut mx1, mut my1) = (wu, hu, 0usize, 0usize);
        for y in sy0..sy1 {
            let row = y * wu;
            for x in sx0..sx1 {
                if m_raw[row + x] > 0 {
                    mx0 = mx0.min(x);
                    my0 = my0.min(y);
                    mx1 = mx1.max(x + 1);
                    my1 = my1.max(y + 1);
                }
            }
        }
        if mx1 > mx0 && my1 > my0 {
            boxes.push((mx0, my0, mx1, my1));
        }
    }
    if boxes.is_empty() {
        return Ok((image.clone(), 0, 0));
    }

    // Greedy spatial clustering: merge nearby boxes whose union fits within 416x416
    const MAX_CLUSTER_CORE: usize = 416;
    boxes.sort_by_key(|b| (b.1 / 256, b.0));
    let mut clusters: Vec<(usize, usize, usize, usize)> = Vec::new();
    for b in boxes {
        let mut merged = false;
        for c in &mut clusters {
            let nx0 = c.0.min(b.0);
            let ny0 = c.1.min(b.1);
            let nx1 = c.2.max(b.2);
            let ny1 = c.3.max(b.3);
            if nx1 - nx0 <= MAX_CLUSTER_CORE && ny1 - ny0 <= MAX_CLUSTER_CORE {
                *c = (nx0, ny0, nx1, ny1);
                merged = true;
                break;
            }
        }
        if !merged {
            clusters.push(b);
        }
    }

    let mut result = image.clone();
    let mut total_masked = 0usize;
    let mut total_patches = 0usize;

    let mut engine_guard = lock_or_init_engine()?;
    let engine = engine_guard
        .as_mut()
        .ok_or_else(|| "LaMa engine failed to initialize.".to_string())?;

    let mut fallback_oversized: Vec<(usize, usize, usize, usize)> = Vec::new();

    for (cx0, cy0, cx1, cy1) in clusters {
        let cw = cx1 - cx0;
        let ch = cy1 - cy0;
        if cw > LAMA_TILE - 64 || ch > LAMA_TILE - 64 {
            fallback_oversized.push((cx0, cy0, cx1, cy1));
            continue;
        }
        let tile_w = LAMA_TILE.min(wu);
        let tile_h = LAMA_TILE.min(hu);
        let tx0 = ((cx0 + cx1) / 2)
            .saturating_sub(tile_w / 2)
            .min(wu.saturating_sub(tile_w));
        let ty0 = ((cy0 + cy1) / 2)
            .saturating_sub(tile_h / 2)
            .min(hu.saturating_sub(tile_h));

        let mut patch_img = RgbImage::new(tile_w as u32, tile_h as u32);
        let mut patch_mask = GrayImage::new(tile_w as u32, tile_h as u32);
        for py in 0..tile_h {
            let src_y = (ty0 + py) as u32;
            for px in 0..tile_w {
                let src_x = (tx0 + px) as u32;
                patch_img.put_pixel(px as u32, py as u32, *result.get_pixel(src_x, src_y));
                patch_mask.put_pixel(px as u32, py as u32, *mask.get_pixel(src_x, src_y));
            }
        }

        let out_patch = run_lama_patch(engine, &patch_img, &patch_mask)?;
        total_patches += 1;

        // Write back ONLY masked pixels inside this cluster's core bbox (preserves 100% outside mask)
        for y in cy0..cy1 {
            let py = (y - ty0) as u32;
            let row = y * wu;
            for x in cx0..cx1 {
                if m_raw[row + x] > 0 {
                    let px = (x - tx0) as u32;
                    result.put_pixel(x as u32, y as u32, *out_patch.get_pixel(px, py));
                    total_masked += 1;
                }
            }
        }
    }

    drop(engine_guard);

    if !fallback_oversized.is_empty() {
        let mut sub_mask = GrayImage::new(w, h);
        for (cx0, cy0, cx1, cy1) in fallback_oversized {
            for y in cy0..cy1 {
                let row = y * wu;
                for x in cx0..cx1 {
                    if m_raw[row + x] > 0 {
                        sub_mask.as_mut()[row + x] = 255;
                    }
                }
            }
        }
        let (tiled_out, cnt) = inpaint_lama(&result, &sub_mask)?;
        result = tiled_out;
        total_masked += cnt;
        total_patches += 1;
    }

    Ok((result, total_masked, total_patches))
}

#[tauri::command]
pub(crate) async fn inpaint_lama_rust(
    image_path: String,
    mask_path: String,
    output_path: String,
    dilate_radius: Option<u32>,
) -> Result<InpaintOutput, String> {
    let radius = dilate_radius.unwrap_or(0);
    tauri::async_runtime::spawn_blocking(move || {
        let started = Instant::now();
        let img = image::open(Path::new(&image_path))
            .map_err(|e| format!("Failed opening source image: {e}"))?
            .to_rgb8();
        let mut mask = image::open(Path::new(&mask_path))
            .map_err(|e| format!("Failed opening mask image: {e}"))?
            .to_luma8();
        if radius > 0 {
            mask = dilate_mask(&mask, radius);
        }
        let (result, masked_pixels) = inpaint_lama(&img, &mask)?;
        let (width, height) = result.dimensions();
        result
            .save(Path::new(&output_path))
            .map_err(|e| format!("Failed saving inpainted output: {e}"))?;
        Ok(InpaintOutput {
            engine: "lama_onnx_rust".to_string(),
            output_path,
            width,
            height,
            masked_pixels,
            elapsed_ms: started.elapsed().as_millis(),
        })
    })
    .await
    .map_err(|e| format!("LaMa inpaint worker failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;

    #[test]
    fn dilate_mask_expands_single_pixel_by_radius() {
        let mut m = GrayImage::new(11, 11);
        m.put_pixel(5, 5, Luma([255]));
        let dilated = dilate_mask(&m, 2);
        assert_eq!(dilated.get_pixel(5, 5).0[0], 255);
        assert_eq!(dilated.get_pixel(7, 5).0[0], 255);
        assert_eq!(dilated.get_pixel(8, 5).0[0], 0);
        // Corner at (7, 7) has distance^2 = 8 > 4, so outside circular radius 2
        assert_eq!(dilated.get_pixel(7, 7).0[0], 0);
    }

    #[test]
    fn tile_starts_covers_large_span_with_stride() {
        let starts = tile_starts(100, 1100, 1400, 512, 384);
        assert!(starts.len() >= 2);
        assert_eq!(starts[0], 36);
        assert!(*starts.last().unwrap() + 512 >= 1164);
    }

    #[test]
    fn real_lama_onnx_inpaints_masked_region_and_preserves_outside() {
        let Ok(_) = find_lama_model_path() else {
            return;
        };
        let mut img = RgbImage::from_pixel(128, 128, Rgb([240, 240, 240]));
        // Draw a black text-like bar in the center
        for y in 56..72 {
            for x in 40..88 {
                img.put_pixel(x, y, Rgb([10, 10, 10]));
            }
        }
        // Distinctive pixel outside mask to verify 100% preservation
        img.put_pixel(5, 5, Rgb([12, 34, 56]));

        let mut mask = GrayImage::new(128, 128);
        for y in 54..74 {
            for x in 38..90 {
                mask.put_pixel(x, y, Luma([255]));
            }
        }

        let (out, count) = inpaint_lama(&img, &mask).expect("LaMa ONNX inpaint should succeed");
        assert_eq!(count, 20 * 52);
        // Outside mask must be byte-for-byte unchanged
        assert_eq!(out.get_pixel(5, 5).0, [12, 34, 56]);
        // Center masked pixel should be restored toward bright background (> 150)
        assert!(out.get_pixel(64, 64).0[0] > 150);
    }
}
