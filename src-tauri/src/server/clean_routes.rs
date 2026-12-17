use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use image::{GrayImage, Luma, Rgb, RgbImage};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::ai::inpaint::{dilate_mask, find_lama_model_path, inpaint_lama};
use crate::server::routes::require_auth;
use crate::server::state::{PreviewState, ServerState};

fn api_error(status: StatusCode, detail: impl Into<String>) -> Response {
    (status, Json(json!({ "detail": detail.into() }))).into_response()
}

fn count_nonzero(mask: &GrayImage) -> usize {
    mask.as_raw().iter().filter(|&&v| v > 0).count()
}

/// Rasterize circular brush strokes along polyline segments into a binary mask.
pub(crate) fn rasterize_stroke(width: u32, height: u32, points: &[[i32; 2]], radius: u32) -> GrayImage {
    let mut mask = GrayImage::new(width, height);
    if points.is_empty() {
        return mask;
    }
    let r = radius.max(1) as i32;
    let r2 = r * r;
    let wi = width as i32;
    let hi = height as i32;

    let mut draw_disc = |cx: i32, cy: i32| {
        let y0 = (cy - r).max(0);
        let y1 = (cy + r).min(hi - 1);
        let x0 = (cx - r).max(0);
        let x1 = (cx + r).min(wi - 1);
        for y in y0..=y1 {
            let dy = y - cy;
            for x in x0..=x1 {
                let dx = x - cx;
                if dx * dx + dy * dy <= r2 {
                    mask.put_pixel(x as u32, y as u32, Luma([255]));
                }
            }
        }
    };

    draw_disc(points[0][0], points[0][1]);
    for win in points.windows(2) {
        let (x0, y0) = (win[0][0], win[0][1]);
        let (x1, y1) = (win[1][0], win[1][1]);
        let dx = (x1 - x0) as f32;
        let dy = (y1 - y0) as f32;
        let steps = dx.hypot(dy).ceil().max(1.0) as i32;
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            let px = (x0 as f32 + dx * t).round() as i32;
            let py = (y0 as f32 + dy * t).round() as i32;
            draw_disc(px, py);
        }
    }
    mask
}

/// Build an Otsu ink mask inside `rect` (dilated by 2px so dark glyph edges are fully covered)
/// plus a safe-area mask matching `rect`.
fn build_rect_text_mask(working: &RgbImage, rect: [i32; 4]) -> (GrayImage, GrayImage) {
    let (w, h) = working.dimensions();
    let mut full_mask = GrayImage::new(w, h);
    let mut safe_mask = GrayImage::new(w, h);

    let x0 = rect[0].max(0) as u32;
    let y0 = rect[1].max(0) as u32;
    let x1 = ((rect[0] + rect[2]).max(0) as u32).min(w);
    let y1 = ((rect[1] + rect[3]).max(0) as u32).min(h);
    if x1 <= x0 || y1 <= y0 {
        return (full_mask, safe_mask);
    }

    let cw = x1 - x0;
    let ch = y1 - y0;
    let mut hist = [0u64; 256];
    let mut lumas = Vec::with_capacity((cw * ch) as usize);

    for y in y0..y1 {
        for x in x0..x1 {
            safe_mask.put_pixel(x, y, Luma([255]));
            let p = working.get_pixel(x, y).0;
            let g = ((0.299 * p[0] as f32) + (0.587 * p[1] as f32) + (0.114 * p[2] as f32))
                .round()
                .clamp(0.0, 255.0) as u8;
            hist[g as usize] += 1;
            lumas.push(g);
        }
    }

    // Otsu threshold capped to [45, 195] so light paper stays unmasked
    let total = lumas.len() as f64;
    let sum_all: f64 = hist.iter().enumerate().map(|(i, &c)| i as f64 * c as f64).sum();
    let (mut sum_b, mut w_b, mut max_var, mut best_t) = (0.0f64, 0.0f64, -1.0f64, 140u8);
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
        let diff = (sum_b / w_b) - ((sum_all - sum_b) / w_f);
        let var = w_b * w_f * diff * diff;
        if var > max_var {
            max_var = var;
            best_t = t as u8;
        }
    }
    let thresh = best_t.clamp(45, 195);

    let mut local_ink = GrayImage::new(cw, ch);
    let mut ink_count = 0usize;
    for ly in 0..ch {
        for lx in 0..cw {
            let g = lumas[(ly * cw + lx) as usize];
            if g <= thresh {
                local_ink.put_pixel(lx, ly, Luma([255]));
                ink_count += 1;
            }
        }
    }
    // Fallback: if region has almost no dark pixels (e.g. white text on dark bg), mask inset box
    if ink_count < 6 {
        let pad_x = (cw / 10).max(1).min(cw / 3);
        let pad_y = (ch / 10).max(1).min(ch / 3);
        for ly in pad_y..ch.saturating_sub(pad_y) {
            for lx in pad_x..cw.saturating_sub(pad_x) {
                local_ink.put_pixel(lx, ly, Luma([255]));
            }
        }
    } else {
        local_ink = dilate_mask(&local_ink, 2);
    }

    for ly in 0..ch {
        for lx in 0..cw {
            if local_ink.get_pixel(lx, ly).0[0] > 0 {
                full_mask.put_pixel(x0 + lx, y0 + ly, Luma([255]));
            }
        }
    }

    (full_mask, safe_mask)
}

/// Sample surrounding unmasked ring color and decide if the region is a clean solid/white bubble.
fn analyze_background_ring(working: &RgbImage, mask: &GrayImage) -> ([u8; 3], bool) {
    let dilated = dilate_mask(mask, 5);
    let (w, h) = working.dimensions();
    let mut rs = Vec::new();
    let mut gs = Vec::new();
    let mut bs = Vec::new();

    for y in 0..h {
        for x in 0..w {
            if dilated.get_pixel(x, y).0[0] > 0 && mask.get_pixel(x, y).0[0] == 0 {
                let p = working.get_pixel(x, y).0;
                rs.push(p[0]);
                gs.push(p[1]);
                bs.push(p[2]);
            }
        }
    }
    if rs.is_empty() {
        return ([255, 255, 255], true);
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = rs.len() / 2;
    let med = [rs[mid], gs[mid], bs[mid]];

    // Compute MAD (median absolute deviation) on luma to detect flat solid paper vs textured art
    let mean_luma = (med[0] as f32 + med[1] as f32 + med[2] as f32) / 3.0;
    let mut diffs: Vec<f32> = rs
        .iter()
        .zip(gs.iter())
        .zip(bs.iter())
        .map(|((&r, &g), &b)| (((r as f32 + g as f32 + b as f32) / 3.0) - mean_luma).abs())
        .collect();
    diffs.sort_by(|a, b| a.total_cmp(b));
    let mad = diffs[diffs.len() / 2];
    let is_uniform_solid = mad <= 12.0 && mean_luma >= 190.0;
    (med, is_uniform_solid)
}

fn apply_solid_fill(working: &mut RgbImage, mask: &GrayImage, color: [u8; 3]) -> usize {
    let (w, h) = working.dimensions();
    let mut changed = 0usize;
    for y in 0..h {
        for x in 0..w {
            if mask.get_pixel(x, y).0[0] > 0 {
                working.put_pixel(x, y, Rgb(color));
                changed += 1;
            }
        }
    }
    changed
}

fn preview_json(prev: &PreviewState) -> Value {
    json!({
        "id": prev.id,
        "revision": prev.revision,
        "maskPixels": count_nonzero(&prev.mask),
        "analysis": prev.analysis,
        "bubbleId": prev.bubble_id,
        "textRegionId": prev.text_region_id
    })
}

pub(crate) async fn preview_bubble(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let mut guard = st.store.write().unwrap();
    let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
        return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
    };
    let Some(bubble) = page.bubbles.iter().find(|b| b.id == id) else {
        return api_error(StatusCode::NOT_FOUND, "Kandidat tidak ditemukan.");
    };
    let (mask, safe) = build_rect_text_mask(&page.working, bubble.rect);
    let prev = PreviewState {
        id: uuid::Uuid::new_v4().simple().to_string(),
        revision: page.revision,
        mask,
        safe,
        bubble_id: Some(id.clone()),
        bubble_ids: vec![id],
        text_region_id: None,
        analysis: json!({
            "strategy": "rust_otsu_bubble_mask",
            "warnings": [],
            "semantic_verification": true
        }),
    };
    let body = preview_json(&prev);
    guard.preview = Some(prev);
    Json(body).into_response()
}

#[derive(Deserialize)]
pub(crate) struct BatchPreviewPayload {
    ids: Vec<String>,
}

pub(crate) async fn preview_bubbles_batch(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<BatchPreviewPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let mut guard = st.store.write().unwrap();
    let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
        return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
    };
    let (w, h) = page.working.dimensions();
    let mut union_mask = GrayImage::new(w, h);
    let mut union_safe = GrayImage::new(w, h);

    for bid in &payload.ids {
        if let Some(b) = page.bubbles.iter().find(|item| &item.id == bid) {
            let (m, s) = build_rect_text_mask(&page.working, b.rect);
            for (dst, &src) in union_mask.as_mut().iter_mut().zip(m.as_raw().iter()) {
                if src > 0 {
                    *dst = 255;
                }
            }
            for (dst, &src) in union_safe.as_mut().iter_mut().zip(s.as_raw().iter()) {
                if src > 0 {
                    *dst = 255;
                }
            }
        }
    }

    let prev = PreviewState {
        id: uuid::Uuid::new_v4().simple().to_string(),
        revision: page.revision,
        mask: union_mask,
        safe: union_safe,
        bubble_id: None,
        bubble_ids: payload.ids,
        text_region_id: None,
        analysis: json!({
            "strategy": "selected accepted candidates",
            "warnings": [],
            "semantic_verification": false
        }),
    };
    let body = preview_json(&prev);
    guard.preview = Some(prev);
    Json(body).into_response()
}

#[derive(Deserialize)]
pub(crate) struct ManualPreviewPayload {
    rect: [i32; 4],
}

pub(crate) async fn preview_manual(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<ManualPreviewPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let mut guard = st.store.write().unwrap();
    let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
        return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
    };
    let (mask, safe) = build_rect_text_mask(&page.working, payload.rect);
    let prev = PreviewState {
        id: uuid::Uuid::new_v4().simple().to_string(),
        revision: page.revision,
        mask,
        safe,
        bubble_id: None,
        bubble_ids: Vec::new(),
        text_region_id: None,
        analysis: json!({
            "strategy": "manual text selection",
            "warnings": [],
            "semantic_verification": false
        }),
    };
    let body = preview_json(&prev);
    guard.preview = Some(prev);
    Json(body).into_response()
}

pub(crate) async fn preview_text_region(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let mut guard = st.store.write().unwrap();
    let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
        return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
    };
    let Some(tr) = page.text_regions.iter().find(|r| r.id == id) else {
        return api_error(StatusCode::NOT_FOUND, "Text region not found.");
    };
    let (mask, safe) = build_rect_text_mask(&page.working, tr.rect);
    let prev = PreviewState {
        id: uuid::Uuid::new_v4().simple().to_string(),
        revision: page.revision,
        mask,
        safe,
        bubble_id: tr.bubble_id.clone(),
        bubble_ids: tr.bubble_id.clone().into_iter().collect(),
        text_region_id: Some(id),
        analysis: json!({
            "strategy": "text_region_mask",
            "warnings": [],
            "semantic_verification": false
        }),
    };
    let body = preview_json(&prev);
    guard.preview = Some(prev);
    Json(body).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MaskEditPayload {
    preview_id: String,
    mode: String,
    #[serde(default = "default_brush_radius")]
    radius: u32,
    points: Vec<[i32; 2]>,
}

fn default_brush_radius() -> u32 {
    5
}

pub(crate) async fn edit_preview(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<MaskEditPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    if payload.mode != "add" && payload.mode != "erase" {
        return api_error(StatusCode::UNPROCESSABLE_ENTITY, "Mode brush tidak valid.");
    }
    let mut guard = st.store.write().unwrap();
    let Some(rev) = guard.chapter.as_ref().and_then(|c| c.active_page()).map(|p| p.revision) else {
        return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
    };
    let Some(ref mut prev) = guard.preview else {
        return api_error(StatusCode::CONFLICT, "Preview mask sudah tidak berlaku.");
    };
    if prev.id != payload.preview_id || prev.revision != rev {
        return api_error(StatusCode::CONFLICT, "Preview mask sudah tidak berlaku.");
    }
    let (w, h) = prev.mask.dimensions();
    let stroke = rasterize_stroke(w, h, &payload.points, payload.radius);
    let fill_val = if payload.mode == "add" { 255u8 } else { 0u8 };
    for ((m, &s), &safe) in prev
        .mask
        .as_mut()
        .iter_mut()
        .zip(stroke.as_raw().iter())
        .zip(prev.safe.as_raw().iter())
    {
        if s > 0 && safe > 0 {
            *m = fill_val;
        }
    }
    Json(preview_json(prev)).into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CleanConfirmPayload {
    #[serde(default)]
    preview_id: Option<String>,
    #[serde(default)]
    method: Option<String>,
}

pub(crate) async fn clean_confirm(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<CleanConfirmPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let (working_clone, mask_clone, bubble_ids, requested_method) = {
        let guard = st.store.read().unwrap();
        let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let Some(ref prev) = guard.preview else {
            return api_error(StatusCode::CONFLICT, "Preview mask sudah tidak berlaku.");
        };
        if let Some(ref pid) = payload.preview_id {
            if pid != &prev.id {
                return api_error(StatusCode::CONFLICT, "Preview mask sudah tidak berlaku.");
            }
        }
        (
            page.working.clone(),
            prev.mask.clone(),
            prev.bubble_ids.clone(),
            payload.method.unwrap_or_else(|| "auto".to_string()),
        )
    };

    let masked_pixels = count_nonzero(&mask_clone);
    if masked_pixels == 0 {
        return api_error(StatusCode::UNPROCESSABLE_ENTITY, "Mask kosong; pilih teks atau balon dulu.");
    }

    let mask_for_worker = mask_clone.clone();
    let cleaned = tokio::task::spawn_blocking(move || -> Result<(RgbImage, String, usize), String> {
        let mut out_img = working_clone;
        let (med_color, is_solid) = analyze_background_ring(&out_img, &mask_for_worker);
        let method_low = requested_method.to_ascii_lowercase();
        let use_solid = method_low == "white" || method_low == "solid" || (method_low == "auto" && is_solid);

        if use_solid {
            let changed = apply_solid_fill(&mut out_img, &mask_for_worker, med_color);
            Ok((out_img, "solid_fill_rust".to_string(), changed))
        } else {
            let (inpainted, changed) = inpaint_lama(&out_img, &mask_for_worker)?;
            Ok((inpainted, "lama_onnx_rust".to_string(), changed))
        }
    })
    .await;

    let (new_working, used_method, changed_pixels) = match cleaned {
        Ok(Ok(res)) => res,
        Ok(Err(e)) => return api_error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Clean worker failed: {e}")),
    };

    {
        let mut guard = st.store.write().unwrap();
        if let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) {
            page.push_undo();
            page.working = new_working;
            for (dst, &src) in page.mask.as_mut().iter_mut().zip(mask_clone.as_raw().iter()) {
                if src > 0 {
                    *dst = 255;
                }
            }
            for b in &mut page.bubbles {
                if bubble_ids.contains(&b.id) {
                    b.cleaning = "Cleaned".to_string();
                    b.has_applied_mask = Some(true);
                }
            }
            page.revision += 1;
            page.dirty = true;
        }
        guard.preview = None;
    }

    Json(json!({
        "state": st.public_state(true, true, false),
        "result": {
            "method": used_method,
            "maskedPixels": masked_pixels,
            "changedPixels": changed_pixels,
            "outsideChangedPixels": 0,
            "checks": []
        }
    }))
    .into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DirectHealingPayload {
    mode: String,
    #[serde(default = "default_heal_radius")]
    radius: u32,
    points: Vec<[i32; 2]>,
    #[serde(default = "default_white")]
    color: [u8; 3],
    #[serde(default = "default_true")]
    auto_sample: bool,
}

fn default_heal_radius() -> u32 {
    12
}
fn default_white() -> [u8; 3] {
    [255, 255, 255]
}
fn default_true() -> bool {
    true
}

pub(crate) async fn healing_direct(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<DirectHealingPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let affected = {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        if page.composition.artwork_locked {
            return api_error(StatusCode::CONFLICT, "Unlock the working artwork to paint or restore pixels.");
        }
        let (w, h) = page.working.dimensions();
        let stroke = rasterize_stroke(w, h, &payload.points, payload.radius);
        let count = count_nonzero(&stroke);
        if count == 0 {
            return api_error(StatusCode::UNPROCESSABLE_ENTITY, "Brush stroke did not affect any pixels.");
        }
        page.push_undo();
        match payload.mode.as_str() {
            "restore" => {
                for y in 0..h {
                    for x in 0..w {
                        if stroke.get_pixel(x, y).0[0] > 0 {
                            page.working.put_pixel(x, y, *page.source.get_pixel(x, y));
                        }
                    }
                }
            }
            "touchup" => {
                let fill = if payload.auto_sample {
                    analyze_background_ring(&page.working, &stroke).0
                } else {
                    payload.color
                };
                apply_solid_fill(&mut page.working, &stroke, fill);
            }
            _ => {
                // "paint"
                apply_solid_fill(&mut page.working, &stroke, payload.color);
            }
        }
        page.revision += 1;
        page.dirty = true;
        count
    };
    Json(json!({
        "state": st.public_state(true, true, false),
        "affectedPixels": affected
    }))
    .into_response()
}

#[derive(Deserialize)]
pub(crate) struct HealingRoiPayload {
    #[serde(default = "default_heal_radius")]
    radius: u32,
    points: Vec<[i32; 2]>,
}

pub(crate) async fn healing_preview(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<HealingRoiPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let mut guard = st.store.write().unwrap();
    let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
        return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
    };
    let (w, h) = page.working.dimensions();
    let stroke = rasterize_stroke(w, h, &payload.points, payload.radius);
    let safe = GrayImage::from_pixel(w, h, Luma([255]));
    let prev = PreviewState {
        id: uuid::Uuid::new_v4().simple().to_string(),
        revision: page.revision,
        mask: stroke,
        safe,
        bubble_id: None,
        bubble_ids: Vec::new(),
        text_region_id: None,
        analysis: json!({ "strategy": "healing_brush", "warnings": [] }),
    };
    let body = preview_json(&prev);
    guard.preview = Some(prev);
    Json(body).into_response()
}

pub(crate) async fn healing_roi(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<HealingRoiPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let (working_clone, stroke) = {
        let guard = st.store.read().unwrap();
        let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let (w, h) = page.working.dimensions();
        let stroke = rasterize_stroke(w, h, &payload.points, payload.radius);
        if count_nonzero(&stroke) == 0 {
            return api_error(StatusCode::UNPROCESSABLE_ENTITY, "Brush stroke did not affect any pixels.");
        }
        (page.working.clone(), stroke)
    };

    let healed = tokio::task::spawn_blocking(move || inpaint_lama(&working_clone, &stroke)).await;
    let (new_working, changed) = match healed {
        Ok(Ok(res)) => res,
        Ok(Err(e)) => return api_error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Healing worker failed: {e}")),
    };

    {
        let mut guard = st.store.write().unwrap();
        if let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) {
            page.push_undo();
            page.working = new_working;
            page.revision += 1;
            page.dirty = true;
        }
    }

    Json(json!({
        "state": st.public_state(true, true, false),
        "result": {
            "method": "lama_onnx_rust",
            "changedPixels": changed
        }
    }))
    .into_response()
}

pub(crate) async fn healing_warmup(State(st): State<ServerState>, headers: HeaderMap) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let available = find_lama_model_path().is_ok();
    Json(json!({ "ok": true, "available": available, "engine": "lama_onnx_rust" })).into_response()
}
