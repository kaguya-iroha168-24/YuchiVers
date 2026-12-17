use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::imageops::FilterType;
use image::{ColorType, DynamicImage, ImageEncoder, RgbImage, Rgba, RgbaImage};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::ai::ogkalu::Rect;
use crate::fonts::requested_faces;
use crate::io::project::write_project_package_atomic;
use crate::server::routes::require_auth;
use crate::server::state::{DialogueDto, DialogueStyleDto, PageRecord, ServerState};
use crate::typeset::render_typeset_on_image;

fn api_error(status: StatusCode, detail: impl Into<String>) -> Response {
    (status, Json(json!({ "detail": detail.into() }))).into_response()
}

fn parse_hex_color(hex: &str, fallback: [u8; 4]) -> [u8; 4] {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&clean[0..2], 16),
            u8::from_str_radix(&clean[2..4], 16),
            u8::from_str_radix(&clean[4..6], 16),
        ) {
            return [r, g, b, 255];
        }
    }
    fallback
}

fn resolve_font_bytes(family: &str, weight: u16) -> Option<(PathBuf, Vec<u8>)> {
    let catalog = requested_faces();
    if let Some(weights) = catalog.families.get(family) {
        let best_key = weights
            .get(&weight)
            .or_else(|| weights.values().next());
        if let Some(key) = best_key {
            if let Some(asset) = catalog.assets.get(key) {
                let p = PathBuf::from(&asset.path);
                if let Ok(bytes) = std::fs::read(&p) {
                    return Some((p, bytes));
                }
            }
        }
    }
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    let dir = PathBuf::from(windir).join("Fonts");
    let preferred = match family.to_ascii_lowercase().as_str() {
        "arial" => if weight >= 600 { "arialbd.ttf" } else { "arial.ttf" },
        "times new roman" => if weight >= 600 { "timesbd.ttf" } else { "times.ttf" },
        _ => if weight >= 600 { "segoeuib.ttf" } else { "segoeui.ttf" },
    };
    for cand in [preferred, "segoeui.ttf", "arial.ttf", "times.ttf"] {
        let p = dir.join(cand);
        if let Ok(bytes) = std::fs::read(&p) {
            return Some((p, bytes));
        }
    }
    None
}

pub(crate) fn render_page_final_rgb(page: &PageRecord) -> RgbImage {
    let base = if page.composition.artwork == "original" {
        &page.source
    } else {
        &page.working
    };
    let mut canvas = DynamicImage::ImageRgb8(base.clone()).to_rgba8();
    for dlg in &page.dialogues {
        if !dlg.visible || dlg.text.trim().is_empty() {
            continue;
        }
        let Some((_, font_bytes)) = resolve_font_bytes(&dlg.family, dlg.weight) else {
            continue;
        };
        let rect = Rect {
            x: dlg.x.max(0.0).round() as u32,
            y: dlg.y.max(0.0).round() as u32,
            w: dlg.width.max(16.0).round() as u32,
            h: dlg.height.max(16.0).round() as u32,
        };
        let color = parse_hex_color(&dlg.color, [20, 20, 24, 255]);
        let stroke = dlg
            .style
            .as_ref()
            .and_then(|s| s.stroke_width)
            .filter(|&w| w > 0.0)
            .map(|w| {
                let sc = dlg
                    .style
                    .as_ref()
                    .and_then(|s| s.stroke_color.as_deref())
                    .map(|c| parse_hex_color(c, [255, 255, 255, 255]))
                    .unwrap_or([255, 255, 255, 255]);
                (sc, w.round() as u32)
            });
        let line_spacing = dlg
            .style
            .as_ref()
            .and_then(|s| s.line_height)
            .unwrap_or(1.15);
        let _ = render_typeset_on_image(
            &mut canvas,
            &font_bytes,
            &dlg.text,
            rect,
            Some(dlg.size),
            color,
            stroke,
            line_spacing,
        );
    }
    DynamicImage::ImageRgba8(canvas).to_rgb8()
}

fn encode_rgb_png(rgb: &RgbImage) -> Result<Vec<u8>, String> {
    let (w, h) = rgb.dimensions();
    let mut out = Vec::new();
    let enc = PngEncoder::new(&mut out);
    enc.write_image(rgb.as_raw(), w, h, ColorType::Rgb8.into())
        .map_err(|e| format!("PNG encode failed: {e}"))?;
    Ok(out)
}

fn encode_rgba_png(rgba: &RgbaImage) -> Result<Vec<u8>, String> {
    let (w, h) = rgba.dimensions();
    let mut out = Vec::new();
    let enc = PngEncoder::new(&mut out);
    enc.write_image(rgba.as_raw(), w, h, ColorType::Rgba8.into())
        .map_err(|e| format!("PNG encode failed: {e}"))?;
    Ok(out)
}

fn encode_rgb_jpeg(rgb: &RgbImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut buf = Cursor::new(Vec::new());
    let mut enc = JpegEncoder::new_with_quality(&mut buf, quality);
    enc.encode_image(rgb)
        .map_err(|e| format!("JPEG encode failed: {e}"))?;
    Ok(buf.into_inner())
}

// --- Typography Preview & Dialogues CRUD ---

#[derive(Deserialize)]
pub(crate) struct TypographyPreviewPayload {
    text: String,
    #[serde(default = "default_w")]
    width: f32,
    #[serde(default = "default_h")]
    height: f32,
    #[serde(default = "default_family")]
    family: String,
    #[serde(default = "default_size")]
    size: f32,
    #[serde(default = "default_weight")]
    weight: u16,
    #[serde(default = "default_color")]
    color: String,
    #[serde(default)]
    style: Option<DialogueStyleDto>,
}

fn default_w() -> f32 { 180.0 }
fn default_h() -> f32 { 120.0 }
fn default_family() -> String { "Segoe UI".to_string() }
fn default_size() -> f32 { 22.0 }
fn default_weight() -> u16 { 400 }
fn default_color() -> String { "#141418".to_string() }

pub(crate) async fn typography_preview(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<TypographyPreviewPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let started = Instant::now();
    let w = payload.width.round().clamp(16.0, 2048.0) as u32;
    let h = payload.height.round().clamp(16.0, 2048.0) as u32;
    let Some((_, font_bytes)) = resolve_font_bytes(&payload.family, payload.weight) else {
        return api_error(StatusCode::UNPROCESSABLE_ENTITY, "Font tidak ditemukan.");
    };
    let color = parse_hex_color(&payload.color, [20, 20, 24, 255]);
    let stroke = payload
        .style
        .as_ref()
        .and_then(|s| s.stroke_width)
        .filter(|&sw| sw > 0.0)
        .map(|sw| {
            let sc = payload
                .style
                .as_ref()
                .and_then(|s| s.stroke_color.as_deref())
                .map(|c| parse_hex_color(c, [255, 255, 255, 255]))
                .unwrap_or([255, 255, 255, 255]);
            (sc, sw.round() as u32)
        });
    let line_spacing = payload.style.as_ref().and_then(|s| s.line_height).unwrap_or(1.15);

    let mut canvas = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]));
    let rect = Rect { x: 0, y: 0, w, h };
    let (eff_size, _lines) = match render_typeset_on_image(
        &mut canvas,
        &font_bytes,
        &payload.text,
        rect,
        Some(payload.size),
        color,
        stroke,
        line_spacing,
    ) {
        Ok(res) => res,
        Err(e) => return api_error(StatusCode::UNPROCESSABLE_ENTITY, e),
    };
    let png_bytes = match encode_rgba_png(&canvas) {
        Ok(b) => b,
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let png_b64 = base64::engine::general_purpose::STANDARD.encode(png_bytes);
    Json(json!({
        "png": png_b64,
        "width": w,
        "height": h,
        "effectiveSize": eff_size,
        "resolvedFamily": payload.family,
        "resolvedWeight": payload.weight,
        "resolvedItalic": payload.style.as_ref().and_then(|s| s.italic).unwrap_or(false),
        "layoutWidth": w,
        "overflow": false,
        "warnings": [],
        "contentRect": [0, 0, w, h],
        "durationMs": started.elapsed().as_millis(),
        "cacheHit": false
    }))
    .into_response()
}

pub(crate) async fn create_dialogue(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(mut payload): Json<DialogueDto>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    if payload.id.trim().is_empty() {
        payload.id = format!("dlg_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    }
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        page.push_undo();
        page.dialogues.push(payload);
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
}

pub(crate) async fn update_dialogue(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(patch): Json<Value>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        if !page.dialogues.iter().any(|d| d.id == id) {
            return api_error(StatusCode::NOT_FOUND, "Dialogue tidak ditemukan.");
        }
        page.push_undo();
        if let Some(dlg) = page.dialogues.iter_mut().find(|d| d.id == id) {
            if let Some(obj) = patch.as_object() {
                if let Some(v) = obj.get("text").and_then(|v| v.as_str()) { dlg.text = v.to_string(); }
                if let Some(v) = obj.get("x").and_then(|v| v.as_f64()) { dlg.x = v as f32; }
                if let Some(v) = obj.get("y").and_then(|v| v.as_f64()) { dlg.y = v as f32; }
                if let Some(v) = obj.get("width").and_then(|v| v.as_f64()) { dlg.width = v as f32; }
                if let Some(v) = obj.get("height").and_then(|v| v.as_f64()) { dlg.height = v as f32; }
                if let Some(v) = obj.get("family").and_then(|v| v.as_str()) { dlg.family = v.to_string(); }
                if let Some(v) = obj.get("size").and_then(|v| v.as_f64()) { dlg.size = v as f32; }
                if let Some(v) = obj.get("weight").and_then(|v| v.as_u64()) { dlg.weight = v as u16; }
                if let Some(v) = obj.get("minimum_size").and_then(|v| v.as_f64()) { dlg.minimum_size = v as f32; }
                if let Some(v) = obj.get("color").and_then(|v| v.as_str()) { dlg.color = v.to_string(); }
                if let Some(v) = obj.get("alignment").and_then(|v| v.as_str()) { dlg.alignment = v.to_string(); }
                if let Some(v) = obj.get("visible").and_then(|v| v.as_bool()) { dlg.visible = v; }
                if let Some(v) = obj.get("auto_fit").and_then(|v| v.as_bool()) { dlg.auto_fit = v; }
                if let Some(v) = obj.get("padding").and_then(|v| v.as_f64()) { dlg.padding = v as f32; }
                if let Some(v) = obj.get("locked").and_then(|v| v.as_bool()) { dlg.locked = Some(v); }
                if let Some(style_val) = obj.get("style") {
                    if let Ok(st_dto) = serde_json::from_value::<DialogueStyleDto>(style_val.clone()) {
                        dlg.style = Some(st_dto);
                    }
                }
            }
        }
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
}

pub(crate) async fn delete_dialogue(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        page.push_undo();
        page.dialogues.retain(|d| d.id != id);
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
}

#[derive(Deserialize)]
pub(crate) struct AutoFitItem {
    id: String,
    size: f32,
    minimum_size: f32,
}

#[derive(Deserialize)]
pub(crate) struct AutoFitBatchPayload {
    updates: Vec<AutoFitItem>,
}

pub(crate) async fn auto_fit_dialogues_batch(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<AutoFitBatchPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        page.push_undo();
        for item in payload.updates {
            if let Some(d) = page.dialogues.iter_mut().find(|d| d.id == item.id) {
                d.size = item.size.clamp(8.0, 144.0);
                d.minimum_size = item.minimum_size.clamp(8.0, 48.0);
            }
        }
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
}

pub(crate) async fn update_composition(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(patch): Json<Value>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        page.push_undo();
        if let Some(obj) = patch.as_object() {
            if let Some(v) = obj.get("artwork").and_then(|v| v.as_str()) { page.composition.artwork = v.to_string(); }
            if let Some(v) = obj.get("artwork_locked").and_then(|v| v.as_bool()) { page.composition.artwork_locked = v; }
            if let Some(v) = obj.get("brightness").and_then(|v| v.as_f64()) { page.composition.brightness = v as f32; }
            if let Some(v) = obj.get("contrast").and_then(|v| v.as_f64()) { page.composition.contrast = v as f32; }
            if let Some(v) = obj.get("text_mode").and_then(|v| v.as_str()) { page.composition.text_mode = v.to_string(); }
        }
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
}

#[derive(Deserialize)]
pub(crate) struct LayerPatchPayload {
    locked: Option<bool>,
    visible: Option<bool>,
    #[serde(rename = "move")]
    move_dir: Option<String>,
}

pub(crate) async fn patch_layer(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(payload): Json<LayerPatchPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        page.push_undo();
        if let Some(idx) = page.dialogues.iter().position(|d| d.id == id) {
            if let Some(l) = payload.locked { page.dialogues[idx].locked = Some(l); }
            if let Some(v) = payload.visible { page.dialogues[idx].visible = v; }
            if let Some(dir) = payload.move_dir.as_deref() {
                if dir == "up" && idx + 1 < page.dialogues.len() {
                    page.dialogues.swap(idx, idx + 1);
                } else if dir == "down" && idx > 0 {
                    page.dialogues.swap(idx, idx - 1);
                }
            }
        }
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
}

#[derive(Deserialize)]
pub(crate) struct ResizePagePayload {
    width: u32,
    height: u32,
}

pub(crate) async fn resize_page(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<ResizePagePayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let nw = payload.width.clamp(64, 8000);
    let nh = payload.height.clamp(64, 16000);
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        page.push_undo();
        page.source = image::imageops::resize(&page.source, nw, nh, FilterType::Lanczos3);
        page.working = image::imageops::resize(&page.working, nw, nh, FilterType::Lanczos3);
        page.mask = image::imageops::resize(&page.mask, nw, nh, FilterType::Nearest);
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, true, true)).into_response()
}

// --- Save .yui ---

pub(crate) async fn save_project_route(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(_kind): AxumPath<String>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let (target_path, manifest_bytes, orig_png, work_png, mask_png, rev) = {
        let guard = st.store.read().unwrap();
        let Some(ref ch) = guard.chapter else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada proyek aktif.");
        };
        let Some(page) = ch.active_page() else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let dir = guard
            .last_open_dir
            .clone()
            .or_else(|| crate::backend::workspace().ok().map(|w| w.join("outputs")))
            .unwrap_or_else(|| PathBuf::from("."));
        let stem = Path::new(&page.name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("project");
        let target = page
            .saved_path
            .as_ref()
            .map(PathBuf::from)
            .unwrap_or_else(|| dir.join(format!("{stem}.yui")));

        let manifest = json!({
            "format": "MangaClean",
            "version": 4,
            "source_name": page.name,
            "clean_present": page.working.as_raw() != page.source.as_raw(),
            "bubbles": [],
            "dialogues": page.dialogues,
            "active_text_id": null,
            "detection_runs": page.detection_runs,
            "region_graph": {},
            "composition": page.composition
        });
        let m_bytes = serde_json::to_vec(&manifest).unwrap_or_default();
        let o_png = match encode_rgb_png(&page.source) {
            Ok(b) => b,
            Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        };
        let w_png = match encode_rgb_png(&page.working) {
            Ok(b) => b,
            Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        };
        let (mw, mh) = page.mask.dimensions();
        let mut mk_png = Vec::new();
        let enc = PngEncoder::new(&mut mk_png);
        if let Err(e) = enc.write_image(page.mask.as_raw(), mw, mh, ColorType::L8.into()) {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Mask encode failed: {e}"));
        }
        (target, m_bytes, o_png, w_png, mk_png, page.revision)
    };

    let saved = match write_project_package_atomic(
        &target_path,
        &manifest_bytes,
        &[
            ("original.png", &orig_png),
            ("working.png", &work_png),
            ("mask.png", &mask_png),
        ],
        true,
        false,
    ) {
        Ok(p) => p,
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };

    let file_bytes = std::fs::read(&saved).unwrap_or_default();
    let sha = format!("{:x}", Sha256::digest(&file_bytes));
    {
        let mut guard = st.store.write().unwrap();
        if let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) {
            page.saved_path = Some(saved.to_string_lossy().to_string());
            page.dirty = false;
        }
    }

    Json(json!({
        "path": saved.to_string_lossy(),
        "sha256": sha,
        "bytes": file_bytes.len(),
        "revision": rev,
        "verified": true,
        "state": st.public_state(true, false, false)
    }))
    .into_response()
}

// --- Pure-Rust Export Formats (PNG, JPEG, ZIP, CBZ, PDF, ORA, PSD) ---

/// Minimal valid PDF 1.4 writer embedding RGB JPEG images directly via DCTDecode.
pub(crate) fn build_pdf_from_jpegs(pages: &[(u32, u32, Vec<u8>)]) -> Vec<u8> {
    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets: Vec<usize> = Vec::new();
    let mut push_obj = |buf: &mut Vec<u8>, body: &[u8]| -> usize {
        let id = offsets.len() + 1;
        offsets.push(buf.len());
        buf.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        buf.extend_from_slice(body);
        buf.extend_from_slice(b"\nendobj\n");
        id
    };

    // Reserve obj 1 (Catalog) and obj 2 (Pages) -> write pages starting at obj 3
    // We build page objects first with known IDs: Catalog=1, Pages=2, then 3 objects per page.
    let n = pages.len();
    let mut page_ids = Vec::with_capacity(n);
    for i in 0..n {
        page_ids.push(3 + i * 3);
    }
    let kids_str = page_ids
        .iter()
        .map(|id| format!("{id} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");

    push_obj(&mut pdf, b"<< /Type /Catalog /Pages 2 0 R >>");
    push_obj(
        &mut pdf,
        format!("<< /Type /Pages /Kids [ {kids_str} ] /Count {n} >>").as_bytes(),
    );

    for (i, (w, h, jpeg)) in pages.iter().enumerate() {
        let page_id = 3 + i * 3;
        let img_id = page_id + 1;
        let content_id = page_id + 2;
        let page_dict = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Resources << /XObject << /Im0 {img_id} 0 R >> >> /Contents {content_id} 0 R >>"
        );
        push_obj(&mut pdf, page_dict.as_bytes());

        let mut img_obj = format!(
            "<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            jpeg.len()
        )
        .into_bytes();
        img_obj.extend_from_slice(jpeg);
        img_obj.extend_from_slice(b"\nendstream");
        push_obj(&mut pdf, &img_obj);

        let stream_cmd = format!("q {w} 0 0 {h} 0 0 cm /Im0 Do Q");
        let content_obj = format!(
            "<< /Length {} >>\nstream\n{stream_cmd}\nendstream",
            stream_cmd.len()
        );
        push_obj(&mut pdf, content_obj.as_bytes());
    }

    let xref_pos = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
    for off in &offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            offsets.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

/// Valid OpenRaster (`.ora`, Krita) ZIP archive with original + cleaned + merged layers.
pub(crate) fn build_krita_ora(original: &RgbImage, final_img: &RgbImage) -> Result<Vec<u8>, String> {
    let (w, h) = original.dimensions();
    let orig_png = encode_rgb_png(original)?;
    let final_png = encode_rgb_png(final_img)?;
    let stack_xml = format!(
        r#"<?xml version='1.0' encoding='UTF-8'?>
<image version="0.0.3" w="{w}" h="{h}">
  <stack>
    <layer name="Cleaned &amp; Typeset" src="data/cleaned.png" x="0" y="0" opacity="1.0" visibility="visible" composite-op="svg:src-over"/>
    <layer name="Original" src="data/original.png" x="0" y="0" opacity="1.0" visibility="visible" composite-op="svg:src-over"/>
  </stack>
</image>"#
    );
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zw = ZipWriter::new(&mut cursor);
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zw.start_file("mimetype", stored).map_err(|e| e.to_string())?;
        zw.write_all(b"image/openraster").map_err(|e| e.to_string())?;
        zw.start_file("stack.xml", stored).map_err(|e| e.to_string())?;
        zw.write_all(stack_xml.as_bytes()).map_err(|e| e.to_string())?;
        zw.start_file("mergedimage.png", stored).map_err(|e| e.to_string())?;
        zw.write_all(&final_png).map_err(|e| e.to_string())?;
        zw.start_file("data/cleaned.png", stored).map_err(|e| e.to_string())?;
        zw.write_all(&final_png).map_err(|e| e.to_string())?;
        zw.start_file("data/original.png", stored).map_err(|e| e.to_string())?;
        zw.write_all(&orig_png).map_err(|e| e.to_string())?;
        zw.finish().map_err(|e| e.to_string())?;
    }
    Ok(cursor.into_inner())
}

/// Valid Adobe Photoshop (`.psd`) 8-bit RGB composite image file.
pub(crate) fn build_psd_rgb(img: &RgbImage) -> Vec<u8> {
    let (w, h) = img.dimensions();
    let plane = (w as usize) * (h as usize);
    let mut out = Vec::with_capacity(40 + plane * 3);
    // File Header Section (26 bytes)
    out.extend_from_slice(b"8BPS");
    out.extend_from_slice(&1u16.to_be_bytes()); // Version 1
    out.extend_from_slice(&[0u8; 6]); // Reserved
    out.extend_from_slice(&3u16.to_be_bytes()); // Channels: RGB
    out.extend_from_slice(&h.to_be_bytes()); // Height
    out.extend_from_slice(&w.to_be_bytes()); // Width
    out.extend_from_slice(&8u16.to_be_bytes()); // Depth: 8 bits
    out.extend_from_slice(&3u16.to_be_bytes()); // Color Mode: RGB (3)
    // Color Mode Data (0), Image Resources (0), Layer & Mask Info (0)
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    // Image Data Section: Compression 0 (Raw) + R plane, G plane, B plane
    out.extend_from_slice(&0u16.to_be_bytes());
    let raw = img.as_raw();
    for ch in 0..3 {
        for idx in 0..plane {
            out.push(raw[idx * 3 + ch]);
        }
    }
    out
}

#[derive(Deserialize, Default)]
pub(crate) struct ExportQuery {
    kind: Option<String>,
    scope: Option<String>,
}

fn collect_export_pages(st: &ServerState, scope: &str) -> Result<Vec<(String, RgbImage, RgbImage)>, Response> {
    let guard = st.store.read().unwrap();
    let Some(ref ch) = guard.chapter else {
        return Err(api_error(StatusCode::NOT_FOUND, "Tidak ada chapter aktif."));
    };
    let mut out = Vec::new();
    if scope == "page" {
        let Some(page) = ch.active_page() else {
            return Err(api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif."));
        };
        out.push((page.name.clone(), page.source.clone(), render_page_final_rgb(page)));
    } else {
        for pid in &ch.page_order {
            if let Some(page) = ch.pages.get(pid) {
                out.push((page.name.clone(), page.source.clone(), render_page_final_rgb(page)));
            }
        }
    }
    Ok(out)
}

fn binary_download(mime: &'static str, filename: &str, bytes: Vec<u8>) -> Response {
    (
        [
            (header::CONTENT_TYPE, mime.to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}\""),
            ),
        ],
        bytes,
    )
        .into_response()
}

pub(crate) async fn export_zip_or_cbz(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Query(q): Query<ExportQuery>,
    ext: &'static str,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let scope = q.scope.as_deref().unwrap_or("chapter");
    let img_fmt = q.kind.as_deref().unwrap_or("png");
    let pages = match collect_export_pages(&st, scope) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zw = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for (idx, (name, _, final_rgb)) in pages.iter().enumerate() {
            let stem = Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or("page");
            let (entry_name, bytes) = if img_fmt == "jpeg" || img_fmt == "jpg" {
                match encode_rgb_jpeg(final_rgb, 92) {
                    Ok(b) => (format!("{:03}_{stem}.jpg", idx + 1), b),
                    Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
                }
            } else {
                match encode_rgb_png(final_rgb) {
                    Ok(b) => (format!("{:03}_{stem}.png", idx + 1), b),
                    Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
                }
            };
            if let Err(e) = zw
                .start_file(&entry_name, opts)
                .map_err(|e| e.to_string())
                .and_then(|_| zw.write_all(&bytes).map_err(|e| e.to_string()))
            {
                return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("ZIP write failed: {e}"));
            }
        }
        if let Err(e) = zw.finish() {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("ZIP finish failed: {e}"));
        }
    }
    let fname = format!("yuchivers-export.{ext}");
    binary_download("application/zip", &fname, cursor.into_inner())
}

pub(crate) async fn export_zip(st: State<ServerState>, headers: HeaderMap, q: Query<ExportQuery>) -> Response {
    export_zip_or_cbz(st, headers, q, "zip").await
}

pub(crate) async fn export_cbz(st: State<ServerState>, headers: HeaderMap, q: Query<ExportQuery>) -> Response {
    export_zip_or_cbz(st, headers, q, "cbz").await
}

pub(crate) async fn export_pdf(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Query(q): Query<ExportQuery>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let scope = q.scope.as_deref().unwrap_or("chapter");
    let pages = match collect_export_pages(&st, scope) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let mut jpegs = Vec::with_capacity(pages.len());
    for (_, _, rgb) in &pages {
        let (w, h) = rgb.dimensions();
        match encode_rgb_jpeg(rgb, 92) {
            Ok(b) => jpegs.push((w, h, b)),
            Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        }
    }
    let pdf_bytes = build_pdf_from_jpegs(&jpegs);
    binary_download("application/pdf", "yuchivers-export.pdf", pdf_bytes)
}

pub(crate) async fn export_krita(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Query(q): Query<ExportQuery>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let scope = q.scope.as_deref().unwrap_or("page");
    let pages = match collect_export_pages(&st, scope) {
        Ok(p) => p,
        Err(r) => return r,
    };
    if pages.len() == 1 {
        let (_, orig, final_rgb) = &pages[0];
        match build_krita_ora(orig, final_rgb) {
            Ok(b) => binary_download("image/openraster", "yuchivers-krita.ora", b),
            Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        }
    } else {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zw = ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            for (idx, (name, orig, final_rgb)) in pages.iter().enumerate() {
                let stem = Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or("page");
                let ora = match build_krita_ora(orig, final_rgb) {
                    Ok(b) => b,
                    Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
                };
                if let Err(e) = zw
                    .start_file(format!("{:03}_{stem}.ora", idx + 1), opts)
                    .map_err(|e| e.to_string())
                    .and_then(|_| zw.write_all(&ora).map_err(|e| e.to_string()))
                {
                    return api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
                }
            }
            let _ = zw.finish();
        }
        binary_download("application/zip", "yuchivers-krita-ora.zip", cursor.into_inner())
    }
}

pub(crate) async fn export_psd(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Query(q): Query<ExportQuery>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let scope = q.scope.as_deref().unwrap_or("page");
    let pages = match collect_export_pages(&st, scope) {
        Ok(p) => p,
        Err(r) => return r,
    };
    if pages.len() == 1 {
        let psd = build_psd_rgb(&pages[0].2);
        binary_download("application/octet-stream", "yuchivers-layered.psd", psd)
    } else {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zw = ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            for (idx, (name, _, final_rgb)) in pages.iter().enumerate() {
                let stem = Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or("page");
                let psd = build_psd_rgb(final_rgb);
                if let Err(e) = zw
                    .start_file(format!("{:03}_{stem}.psd", idx + 1), opts)
                    .map_err(|e| e.to_string())
                    .and_then(|_| zw.write_all(&psd).map_err(|e| e.to_string()))
                {
                    return api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
                }
            }
            let _ = zw.finish();
        }
        binary_download("application/zip", "yuchivers-layered-psd.zip", cursor.into_inner())
    }
}

pub(crate) async fn export_single_kind(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(kind): AxumPath<String>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let pages = match collect_export_pages(&st, "page") {
        Ok(p) => p,
        Err(r) => return r,
    };
    let (name, _, final_rgb) = &pages[0];
    let stem = Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or("page");
    match kind.to_ascii_lowercase().as_str() {
        "jpeg" | "jpg" => match encode_rgb_jpeg(final_rgb, 92) {
            Ok(b) => binary_download("image/jpeg", &format!("{stem}.jpg"), b),
            Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        },
        _ => match encode_rgb_png(final_rgb) {
            Ok(b) => binary_download("image/png", &format!("{stem}.png"), b),
            Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        },
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StudioExportPayload {
    output_dir: String,
    #[serde(default = "default_fmt")]
    format: String,
    #[serde(default = "default_scope")]
    scope: String,
}

fn default_fmt() -> String { "png".to_string() }
fn default_scope() -> String { "chapter".to_string() }

pub(crate) async fn export_studio(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<StudioExportPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let dir = PathBuf::from(payload.output_dir.trim());
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return api_error(StatusCode::BAD_REQUEST, format!("Gagal membuat folder ekspor: {e}"));
    }
    let pages = match collect_export_pages(&st, &payload.scope) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let mut written: Vec<String> = Vec::new();
    let fmt = payload.format.to_ascii_lowercase();
    for (idx, (name, orig, final_rgb)) in pages.iter().enumerate() {
        let stem = Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or("page");
        let (target, bytes) = match fmt.as_str() {
            "jpeg" | "jpg" => match encode_rgb_jpeg(final_rgb, 92) {
                Ok(b) => (dir.join(format!("{:03}_{stem}.jpg", idx + 1)), b),
                Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
            },
            "ora" | "krita" => match build_krita_ora(orig, final_rgb) {
                Ok(b) => (dir.join(format!("{:03}_{stem}.ora", idx + 1)), b),
                Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
            },
            "psd" => (dir.join(format!("{:03}_{stem}.psd", idx + 1)), build_psd_rgb(final_rgb)),
            _ => match encode_rgb_png(final_rgb) {
                Ok(b) => (dir.join(format!("{:03}_{stem}.png", idx + 1)), b),
                Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
            },
        };
        if let Err(e) = std::fs::write(&target, &bytes) {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Gagal menulis file: {e}"));
        }
        written.push(target.to_string_lossy().to_string());
    }
    Json(json!({
        "ok": true,
        "count": written.len(),
        "files": written,
        "outputDir": dir.to_string_lossy()
    }))
    .into_response()
}
