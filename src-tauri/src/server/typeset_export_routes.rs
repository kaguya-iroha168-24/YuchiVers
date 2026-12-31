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
use crate::server::bubble_fit::{extract_bubble_mask, BubbleMaskData};
use crate::server::routes::{apply_page_composition_rgb, require_auth};
use crate::server::state::{
    DialogueDto, DialogueStyleDto, PageRecord, QaOverflowIssueDto, QaPageSummaryDto, ServerState,
};
use crate::typeset::{render_typeset_ex, TypesetOptions, DEFAULT_MASK_GAP_FONT_RATIO};

pub(crate) fn default_standard_font_size(page_w: u32) -> f32 {
    ((page_w as f32) * 0.024).round().clamp(14.0, 64.0)
}

pub(crate) fn effective_standard_font_size(page: &PageRecord) -> f32 {
    page.composition
        .standard_font_size
        .filter(|v| v.is_finite() && *v >= 8.0)
        .unwrap_or_else(|| default_standard_font_size(page.source.width()))
        .clamp(8.0, 112.0)
}

pub(crate) fn effective_mask_gap_ratio(page: &PageRecord) -> f32 {
    page.composition
        .mask_gap_ratio
        .filter(|v| v.is_finite())
        .unwrap_or(DEFAULT_MASK_GAP_FONT_RATIO)
        .clamp(0.05, 0.80)
}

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

/// Resolve font bytes, TTC face index, resolved family name, resolved weight, and italic state.
pub(crate) fn resolve_font_bytes(
    family: &str,
    weight: u16,
    italic: bool,
) -> Option<(PathBuf, Vec<u8>, u32, String, u16, bool)> {
    let catalog = requested_faces();
    if italic {
        if let Some(weights) = catalog.italics.get(family) {
            let best_entry = weights.get_key_value(&weight).or_else(|| weights.iter().next());
            if let Some((&resolved_w, key)) = best_entry {
                if let Some(asset) = catalog.assets.get(key) {
                    let p = PathBuf::from(&asset.path);
                    if let Ok(bytes) = std::fs::read(&p) {
                        return Some((
                            p,
                            bytes,
                            asset.index,
                            family.to_string(),
                            resolved_w,
                            true,
                        ));
                    }
                }
            }
        }
    }
    if let Some(weights) = catalog.families.get(family) {
        let best_entry = weights.get_key_value(&weight).or_else(|| weights.iter().next());
        if let Some((&resolved_w, key)) = best_entry {
            if let Some(asset) = catalog.assets.get(key) {
                let p = PathBuf::from(&asset.path);
                if let Ok(bytes) = std::fs::read(&p) {
                    return Some((
                        p,
                        bytes,
                        asset.index,
                        family.to_string(),
                        resolved_w,
                        false,
                    ));
                }
            }
        }
    }

    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    let dir = PathBuf::from(windir).join("Fonts");
    let fam_low = family.trim().to_ascii_lowercase();
    let bold = weight >= 600;
    let (preferred, matched_known) = match fam_low.as_str() {
        "arial" => (
            match (bold, italic) {
                (true, true) => "arialbi.ttf",
                (true, false) => "arialbd.ttf",
                (false, true) => "ariali.ttf",
                (false, false) => "arial.ttf",
            },
            true,
        ),
        "times new roman" => (
            match (bold, italic) {
                (true, true) => "timesbi.ttf",
                (true, false) => "timesbd.ttf",
                (false, true) => "timesi.ttf",
                (false, false) => "times.ttf",
            },
            true,
        ),
        "yu gothic" => ("YuGothM.ttc", true),
        "ms gothic" => ("msgothic.ttc", true),
        "malgun gothic" => ("malgun.ttf", true),
        "microsoft yahei" => ("msyh.ttc", true),
        "segoe ui" => (
            match (bold, italic) {
                (true, true) => "segoeuiz.ttf",
                (true, false) => "segoeuib.ttf",
                (false, true) => "segoeuii.ttf",
                (false, false) => "segoeui.ttf",
            },
            true,
        ),
        _ => (
            match (bold, italic) {
                (true, true) => "segoeuiz.ttf",
                (true, false) => "segoeuib.ttf",
                (false, true) => "segoeuii.ttf",
                (false, false) => "segoeui.ttf",
            },
            false,
        ),
    };
    for cand in [preferred, "segoeui.ttf", "arial.ttf", "times.ttf"] {
        let p = dir.join(cand);
        if let Ok(bytes) = std::fs::read(&p) {
            let resolved_fam = if matched_known && cand == preferred && !family.trim().is_empty() {
                family.to_string()
            } else {
                "Segoe UI".to_string()
            };
            let resolved_italic = italic
                && matches!(
                    cand,
                    "arialbi.ttf"
                        | "ariali.ttf"
                        | "timesbi.ttf"
                        | "timesi.ttf"
                        | "segoeuiz.ttf"
                        | "segoeuii.ttf"
                );
            return Some((p, bytes, 0, resolved_fam, weight, resolved_italic));
        }
    }
    None
}

/// Render a short font sample PNG as raw base64 (for FontBrowser.tsx).
pub(crate) fn render_font_preview_b64(family: &str, sample: &str) -> Option<String> {
    let (_, font_bytes, font_index, _, _, _) = resolve_font_bytes(family, 400, false)?;
    let w = 260u32;
    let h = 44u32;
    let mut canvas = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]));
    let opts = TypesetOptions {
        font_index,
        auto_fit: true,
        minimum_size: 12.0,
        alignment: "left".to_string(),
        padding: 4.0,
        letter_spacing: 0.0,
        vertical_offset: 0.0,
        rotation: 0.0,
        ..Default::default()
    };
    render_typeset_ex(
        &mut canvas,
        &font_bytes,
        sample,
        Rect { x: 0, y: 0, w, h },
        Some(24.0),
        [235, 238, 244, 255],
        None,
        1.1,
        &opts,
    )
    .ok()?;
    let png = encode_rgba_png(&canvas).ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(png))
}

/// Resolve whether a dialogue should use its parent bubble's tail-stripped mask (`Some(mask)`)
/// or follow its own manual box (`None`). Works identically for BOTH Bubble Detection (`bubble_id`)
/// AND Text Detection (`source_region_id`), and is shared by Preview, Export, Debug Overlay, and QA
/// so preview === export is guaranteed 1:1.
pub(crate) fn resolve_dialogue_mask(page: &PageRecord, dlg: &DialogueDto) -> Option<BubbleMaskData> {
    if dlg.manual_box == Some(true) {
        return None;
    }
    if let Some(bid) = dlg.bubble_id.as_deref() {
        let bubble = page.bubbles.iter().find(|b| b.id == bid)?;
        // If the user moved/resized the dialogue box away from the parent bubble rect, follow the box (not mask).
        let drifted = (dlg.x - bubble.rect[0] as f32).abs() > 4.0
            || (dlg.y - bubble.rect[1] as f32).abs() > 4.0
            || (dlg.width - bubble.rect[2] as f32).abs() > 4.0
            || (dlg.height - bubble.rect[3] as f32).abs() > 4.0;
        if drifted {
            return None;
        }
        // Skip bubble mask for Free Text / non-bubble detections
        if bubble.kind.eq_ignore_ascii_case("Free Text") {
            return None;
        }
        if let Some(cached) = page.bubble_masks.get(bid) {
            return Some(cached.clone());
        }
        let siblings: Vec<[i32; 4]> = page
            .bubbles
            .iter()
            .filter(|b| b.id != bid && !b.excluded.unwrap_or(false))
            .map(|b| b.rect)
            .collect();
        return Some(extract_bubble_mask(&page.source, bubble.rect, &siblings));
    }

    // Text Detection (`source_region_id` without `bubble_id`, e.g. Ogkalu text boxes inside speech bubbles):
    // flood from the tight text box to recover the full enclosing speech bubble contour (`body_mask`)
    // so enlarging `EH?!` manually inside a big round bubble never falsely flags overflow against the
    // tight text detection box. Borderless text naturally falls back to `fallback_rect`.
    let rid = dlg.source_region_id.as_deref()?;
    let region = page.text_regions.iter().find(|r| r.id == rid)?;
    let drifted = (dlg.x - region.rect[0] as f32).abs() > 4.0
        || (dlg.y - region.rect[1] as f32).abs() > 4.0
        || (dlg.width - region.rect[2] as f32).abs() > 4.0
        || (dlg.height - region.rect[3] as f32).abs() > 4.0;
    if drifted {
        return None;
    }
    if region.kind.eq_ignore_ascii_case("Free Text") {
        return None;
    }
    let cache_key = format!("tr:{rid}");
    if let Some(cached) = page.bubble_masks.get(&cache_key) {
        return Some(cached.clone());
    }
    let siblings: Vec<[i32; 4]> = page
        .text_regions
        .iter()
        .filter(|r| r.id != rid)
        .map(|r| r.rect)
        .collect();
    Some(extract_bubble_mask(&page.source, region.rect, &siblings))
}

fn render_dialogue_layer_rgba(page: &PageRecord) -> RgbaImage {
    let (w, h) = page.source.dimensions();
    let mut layer = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]));
    let overlay_mode = page.composition.text_mode == "overlay";

    for dlg in &page.dialogues {
        if !dlg.visible || dlg.text.trim().is_empty() {
            continue;
        }
        let italic = dlg.style.as_ref().and_then(|s| s.italic).unwrap_or(false);
        let Some((_, font_bytes, font_index, _, _, _)) =
            resolve_font_bytes(&dlg.family, dlg.weight, italic)
        else {
            continue;
        };
        let rect = Rect {
            x: dlg.x.max(0.0).round() as u32,
            y: dlg.y.max(0.0).round() as u32,
            w: dlg.width.max(16.0).round() as u32,
            h: dlg.height.max(16.0).round() as u32,
        };
        if overlay_mode {
            let x1 = (rect.x + rect.w).min(w);
            let y1 = (rect.y + rect.h).min(h);
            for py in rect.y..y1 {
                for px in rect.x..x1 {
                    layer.put_pixel(px, py, Rgba([255, 255, 255, 255]));
                }
            }
        }
        let color = parse_hex_color(&dlg.color, [20, 20, 24, 255]);
        let stroke = dlg
            .style
            .as_ref()
            .and_then(|s| s.stroke_width)
            .filter(|&sw| sw > 0.0)
            .map(|sw| {
                let sc = dlg
                    .style
                    .as_ref()
                    .and_then(|s| s.stroke_color.as_deref())
                    .map(|c| parse_hex_color(c, [255, 255, 255, 255]))
                    .unwrap_or([255, 255, 255, 255]);
                (sc, sw.round() as u32)
            });
        let line_spacing = dlg
            .style
            .as_ref()
            .and_then(|s| s.line_height)
            .unwrap_or(1.15);
        let bubble_mask = resolve_dialogue_mask(page, dlg);
        let respect_cap = dlg.auto_fit
            && dlg.manual_box != Some(true)
            && (dlg.bubble_id.is_some() || dlg.source_region_id.is_some());
        let std_sz = effective_standard_font_size(page);
        let gap_ratio = effective_mask_gap_ratio(page);
        let req_size = if respect_cap { std_sz } else { dlg.size };
        let opts = TypesetOptions {
            font_index,
            auto_fit: dlg.auto_fit,
            minimum_size: dlg.minimum_size.max(6.0),
            alignment: dlg.alignment.clone(),
            padding: dlg.padding,
            letter_spacing: dlg
                .style
                .as_ref()
                .and_then(|s| s.letter_spacing)
                .unwrap_or(0.0),
            vertical_offset: dlg
                .style
                .as_ref()
                .and_then(|s| s.vertical_offset)
                .unwrap_or(0.0),
            rotation: dlg.style.as_ref().and_then(|s| s.rotation).unwrap_or(0.0),
            bubble_mask,
            respect_requested_cap: respect_cap,
            gap_ratio,
            allow_hyphenation: true,
            vertical_text: dlg
                .style
                .as_ref()
                .and_then(|s| s.vertical_text)
                .unwrap_or(false),
        };
        let _ = render_typeset_ex(
            &mut layer,
            &font_bytes,
            &dlg.text,
            rect,
            Some(req_size),
            color,
            stroke,
            line_spacing,
            &opts,
        );
    }
    layer
}

pub(crate) fn render_page_final_rgb(page: &PageRecord) -> RgbImage {
    let base = apply_page_composition_rgb(page);
    let mut canvas = DynamicImage::ImageRgb8(base).to_rgba8();
    let text_layer = render_dialogue_layer_rgba(page);
    let (w, h) = canvas.dimensions();
    for y in 0..h {
        for x in 0..w {
            let fg = text_layer.get_pixel(x, y).0;
            if fg[3] == 0 {
                continue;
            }
            let alpha = fg[3] as f32 / 255.0;
            let inv = 1.0 - alpha;
            let bg = canvas.get_pixel(x, y).0;
            let r = (fg[0] as f32 * alpha + bg[0] as f32 * inv).round().clamp(0.0, 255.0) as u8;
            let g = (fg[1] as f32 * alpha + bg[1] as f32 * inv).round().clamp(0.0, 255.0) as u8;
            let b = (fg[2] as f32 * alpha + bg[2] as f32 * inv).round().clamp(0.0, 255.0) as u8;
            canvas.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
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

pub(crate) async fn typography_preview(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(raw): Json<Value>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let started = Instant::now();

    let page_id_req = raw.get("pageId").and_then(Value::as_str).map(String::from);
    let preset = raw.get("preset").and_then(Value::as_str).map(String::from);

    // Support both frontend nested `{ pageId, dialogue: {...}, preset? }` AND legacy flat `{ text, ... }`
    let dlg_val = raw.get("dialogue").cloned().unwrap_or(raw);
    let mut dlg: DialogueDto = match serde_json::from_value(dlg_val) {
        Ok(d) => d,
        Err(e) => {
            return api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("Payload typography preview tidak valid: {e}"),
            )
        }
    };

    let (overlay_mode, page_dims, page_bubble_mask, page_std_size, page_gap_ratio) = {
        let mut guard = st.store.write().unwrap();
        if let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) {
            if let Some(ref pid) = page_id_req {
                if pid != &page.id {
                    return api_error(
                        StatusCode::CONFLICT,
                        "Page changed before typography preview completed.",
                    );
                }
            }
            let mask = resolve_dialogue_mask(page, &dlg);
            if let Some(ref m) = mask {
                if let Some(ref bid) = dlg.bubble_id {
                    page.bubble_masks
                        .entry(bid.clone())
                        .or_insert_with(|| m.clone());
                } else if let Some(ref rid) = dlg.source_region_id {
                    page.bubble_masks
                        .entry(format!("tr:{rid}"))
                        .or_insert_with(|| m.clone());
                }
            }
            (
                page.composition.text_mode == "overlay",
                Some(page.source.dimensions()),
                mask,
                Some(effective_standard_font_size(page)),
                effective_mask_gap_ratio(page),
            )
        } else {
            (false, None, None, None, DEFAULT_MASK_GAP_FONT_RATIO)
        }
    };

    let mut preset_patch: Option<Value> = None;
    if preset.as_deref() == Some("manga") {
        let manga_fam = if resolve_font_bytes("Komika Text Tight", 400, false)
            .map(|(_, _, _, rf, _, _)| rf == "Komika Text Tight")
            .unwrap_or(false)
        {
            "Komika Text Tight"
        } else {
            "Segoe UI"
        };
        dlg.family = manga_fam.to_string();
        dlg.alignment = "center".to_string();
        dlg.auto_fit = true;
        dlg.padding = 6.0;
        let st_patch = DialogueStyleDto {
            italic: Some(false),
            line_height: Some(1.12),
            letter_spacing: Some(0.0),
            vertical_offset: Some(0.0),
            rotation: Some(0.0),
            auto_width: Some(false),
            stroke_width: Some(0.0),
            stroke_color: Some("#ffffff".to_string()),
            vertical_text: Some(false),
        };
        dlg.style = Some(st_patch.clone());
        preset_patch = Some(json!({
            "family": dlg.family,
            "alignment": dlg.alignment,
            "auto_fit": dlg.auto_fit,
            "padding": dlg.padding,
            "style": st_patch
        }));
    }

    let w = dlg.width.round().clamp(16.0, 2048.0) as u32;
    let h = dlg.height.round().clamp(16.0, 2048.0) as u32;
    let respect_cap = dlg.auto_fit
        && dlg.manual_box != Some(true)
        && (dlg.bubble_id.is_some() || dlg.source_region_id.is_some());
    let req_size = if respect_cap {
        page_std_size.unwrap_or(dlg.size)
    } else {
        dlg.size
    };
    // Extra preview bleed (scales with manual font size too) so large manual fonts / overflow never clip
    let bleed = (((w.max(h) as f32 * 0.35).max(req_size * 1.6)).round() as u32).clamp(48, 240);
    let canvas_w = w.saturating_add(bleed * 2);
    let canvas_h = h.saturating_add(bleed * 2);

    let want_italic = dlg.style.as_ref().and_then(|s| s.italic).unwrap_or(false);
    let Some((_, font_bytes, font_index, resolved_family, resolved_weight, resolved_italic)) =
        resolve_font_bytes(&dlg.family, dlg.weight, want_italic)
    else {
        return api_error(StatusCode::UNPROCESSABLE_ENTITY, "Font tidak ditemukan.");
    };

    let color = parse_hex_color(&dlg.color, [20, 20, 24, 255]);
    let stroke = dlg
        .style
        .as_ref()
        .and_then(|s| s.stroke_width)
        .filter(|&sw| sw > 0.0)
        .map(|sw| {
            let sc = dlg
                .style
                .as_ref()
                .and_then(|s| s.stroke_color.as_deref())
                .map(|c| parse_hex_color(c, [255, 255, 255, 255]))
                .unwrap_or([255, 255, 255, 255]);
            (sc, sw.round() as u32)
        });
    let line_spacing = dlg
        .style
        .as_ref()
        .and_then(|s| s.line_height)
        .unwrap_or(1.15);
    let shifted_mask = page_bubble_mask.map(|m| {
        m.shifted(
            bleed as i32 - dlg.x.max(0.0).round() as i32,
            bleed as i32 - dlg.y.max(0.0).round() as i32,
        )
    });
    let opts = TypesetOptions {
        font_index,
        auto_fit: dlg.auto_fit,
        minimum_size: dlg.minimum_size.max(6.0),
        alignment: dlg.alignment.clone(),
        padding: dlg.padding,
        letter_spacing: dlg
            .style
            .as_ref()
            .and_then(|s| s.letter_spacing)
            .unwrap_or(0.0),
        vertical_offset: dlg
            .style
            .as_ref()
            .and_then(|s| s.vertical_offset)
            .unwrap_or(0.0),
        rotation: dlg.style.as_ref().and_then(|s| s.rotation).unwrap_or(0.0),
        bubble_mask: shifted_mask,
        respect_requested_cap: respect_cap,
        gap_ratio: page_gap_ratio,
        allow_hyphenation: true,
        vertical_text: dlg
            .style
            .as_ref()
            .and_then(|s| s.vertical_text)
            .unwrap_or(false),
    };

    let mut canvas = RgbaImage::from_pixel(canvas_w, canvas_h, Rgba([0, 0, 0, 0]));
    let rect = Rect { x: bleed, y: bleed, w, h };
    let metrics = match render_typeset_ex(
        &mut canvas,
        &font_bytes,
        &dlg.text,
        rect,
        Some(req_size),
        color,
        stroke,
        line_spacing,
        &opts,
    ) {
        Ok(res) => res,
        Err(e) => return api_error(StatusCode::UNPROCESSABLE_ENTITY, e),
    };
    let png_bytes = match encode_rgba_png(&canvas) {
        Ok(b) => b,
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let png_b64 = base64::engine::general_purpose::STANDARD.encode(png_bytes);

    let mut warnings = Vec::new();
    if resolved_family != dlg.family {
        warnings.push(format!(
            "Font '{}' tidak tersedia; menggunakan fallback '{}'.",
            dlg.family, resolved_family
        ));
    }
    if metrics.overflow {
        warnings.push("Teks melebihi area aman bubble/kotak; kecilkan font atau sesuaikan kotak.".to_string());
    }

    let local_content_rect = [
        metrics.content_rect[0] - bleed as i32,
        metrics.content_rect[1] - bleed as i32,
        metrics.content_rect[2],
        metrics.content_rect[3],
    ];
    let mut out = json!({
        "png": png_b64,
        "width": canvas_w,
        "height": canvas_h,
        "bleedX": bleed,
        "bleedY": bleed,
        "effectiveSize": metrics.effective_size,
        "resolvedFamily": resolved_family,
        "resolvedWeight": resolved_weight,
        "resolvedItalic": resolved_italic,
        "layoutWidth": w,
        "lines": metrics.lines,
        "overflow": metrics.overflow,
        "usedMask": metrics.used_mask,
        "maskSource": metrics.mask_source,
        "gapPx": metrics.gap_px,
        "pixelCheckPassed": metrics.pixel_check_passed,
        "usedHyphenation": metrics.used_hyphenation,
        "warnings": warnings,
        "contentRect": local_content_rect,
        "durationMs": started.elapsed().as_millis(),
        "cacheHit": false
    });

    if overlay_mode && page_dims.is_some() {
        let cover_img = RgbaImage::from_pixel(w, h, Rgba([255, 255, 255, 255]));
        if let Ok(c_bytes) = encode_rgba_png(&cover_img) {
            out["coverPng"] = json!(base64::engine::general_purpose::STANDARD.encode(c_bytes));
            out["coverRect"] = json!([dlg.x.round() as i32, dlg.y.round() as i32, w, h]);
            out["overlayOrigin"] = json!([
                dlg.x.round() as i32 - bleed as i32,
                dlg.y.round() as i32 - bleed as i32
            ]);
        }
    }
    if let Some(patch) = preset_patch {
        out["presetPatch"] = patch;
    }

    Json(out).into_response()
}

/// Stage 1 Debug Overlay endpoint (`GET /v1/typography/debug-overlay`):
/// Renders a transparent page-sized PNG showing `body_mask` (cyan), `safe_mask(gap_px)` (lime/red),
/// and optical center crosshair (amber), plus per-bubble metadata badges. Never used in exports.
pub(crate) async fn typography_debug_overlay(
    State(st): State<ServerState>,
    headers: HeaderMap,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let (w, h, overlay_png, items) = {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let (pw, ph) = page.source.dimensions();
        let mut debug_canvas = RgbaImage::from_pixel(pw, ph, Rgba([0, 0, 0, 0]));
        let mut scratch = RgbaImage::from_pixel(pw, ph, Rgba([0, 0, 0, 0]));
        let mut items = Vec::new();

        // Pre-populate bubble masks cache cleanly
        let bubble_ids_rects: Vec<(String, [i32; 4], String)> = page
            .bubbles
            .iter()
            .filter(|b| !b.excluded.unwrap_or(false))
            .map(|b| (b.id.clone(), b.rect, b.kind.clone()))
            .collect();
        for (bid, brect, bkind) in &bubble_ids_rects {
            if !bkind.eq_ignore_ascii_case("Free Text") && !page.bubble_masks.contains_key(bid) {
                let sibs: Vec<[i32; 4]> = bubble_ids_rects
                    .iter()
                    .filter(|(oid, _, _)| oid != bid)
                    .map(|(_, r, _)| *r)
                    .collect();
                let m = extract_bubble_mask(&page.source, *brect, &sibs);
                page.bubble_masks.insert(bid.clone(), m);
            }
        }

        let mut covered_bubbles = std::collections::HashSet::<String>::new();
        let std_sz_page = effective_standard_font_size(page);
        let gap_ratio_page = effective_mask_gap_ratio(page);

        for dlg in &page.dialogues {
            if !dlg.visible || dlg.text.trim().is_empty() {
                continue;
            }
            let italic = dlg.style.as_ref().and_then(|s| s.italic).unwrap_or(false);
            let Some((_, font_bytes, font_index, _, _, _)) =
                resolve_font_bytes(&dlg.family, dlg.weight, italic)
            else {
                continue;
            };
            let rect = Rect {
                x: dlg.x.max(0.0).round() as u32,
                y: dlg.y.max(0.0).round() as u32,
                w: dlg.width.max(16.0).round() as u32,
                h: dlg.height.max(16.0).round() as u32,
            };
            let mask_opt = resolve_dialogue_mask(page, dlg);
            let respect_cap = dlg.auto_fit
                && dlg.manual_box != Some(true)
                && (dlg.bubble_id.is_some() || dlg.source_region_id.is_some());
            let req_size = if respect_cap { std_sz_page } else { dlg.size };
            let line_spacing = dlg
                .style
                .as_ref()
                .and_then(|s| s.line_height)
                .unwrap_or(1.15);
            let opts = TypesetOptions {
                font_index,
                auto_fit: dlg.auto_fit,
                minimum_size: dlg.minimum_size.max(6.0),
                alignment: dlg.alignment.clone(),
                padding: dlg.padding,
                letter_spacing: dlg
                    .style
                    .as_ref()
                    .and_then(|s| s.letter_spacing)
                    .unwrap_or(0.0),
                vertical_offset: dlg
                    .style
                    .as_ref()
                    .and_then(|s| s.vertical_offset)
                    .unwrap_or(0.0),
                rotation: dlg.style.as_ref().and_then(|s| s.rotation).unwrap_or(0.0),
                bubble_mask: mask_opt.clone(),
                respect_requested_cap: respect_cap,
                gap_ratio: gap_ratio_page,
                allow_hyphenation: true,
                vertical_text: dlg
                    .style
                    .as_ref()
                    .and_then(|s| s.vertical_text)
                    .unwrap_or(false),
            };
            let Ok(metrics) = render_typeset_ex(
                &mut scratch,
                &font_bytes,
                &dlg.text,
                rect,
                Some(req_size),
                [20, 20, 24, 255],
                None,
                line_spacing,
                &opts,
            ) else {
                continue;
            };

            if let Some(ref bid) = dlg.bubble_id {
                covered_bubbles.insert(bid.clone());
            }

            if let Some(ref m) = mask_opt {
                if m.is_contour() {
                    let safe_col = if metrics.pixel_check_passed && !metrics.overflow {
                        [57, 255, 20, 220] // lime green = OK
                    } else {
                        [255, 59, 48, 235] // vermilion red = overflow
                    };
                    m.draw_debug_contours(
                        &mut debug_canvas,
                        metrics.gap_px,
                        [0, 212, 255, 190], // cyan = body_mask (tail-stripped)
                        safe_col,
                    );
                }
            }
            // Draw optical center crosshair (amber)
            let cx = metrics.optical_center[0].round() as i32;
            let cy = metrics.optical_center[1].round() as i32;
            for d in -5..=5 {
                if cx + d >= 0 && cx + d < pw as i32 && cy >= 0 && cy < ph as i32 {
                    debug_canvas.put_pixel((cx + d) as u32, cy as u32, Rgba([255, 176, 32, 235]));
                }
                if cy + d >= 0 && cy + d < ph as i32 && cx >= 0 && cx < pw as i32 {
                    debug_canvas.put_pixel(cx as u32, (cy + d) as u32, Rgba([255, 176, 32, 235]));
                }
            }

            items.push(json!({
                "id": dlg.id,
                "bubbleId": dlg.bubble_id,
                "rect": [dlg.x.round() as i32, dlg.y.round() as i32, dlg.width.round() as i32, dlg.height.round() as i32],
                "mode": if metrics.used_mask { "mask" } else { "manual_box" },
                "maskSource": metrics.mask_source,
                "effectiveSize": metrics.effective_size,
                "gapPx": (metrics.gap_px * 10.0).round() / 10.0,
                "overflow": metrics.overflow,
                "pixelCheckPassed": metrics.pixel_check_passed,
                "usedHyphenation": metrics.used_hyphenation,
                "opticalCenter": metrics.optical_center,
                "category": "normal",
                "ratio": null
            }));
        }

        // Also render debug contours & safe zones for all detected bubbles that do not yet have
        // translated text, so Debug Mode works immediately after Clean on pages with any bubble count.
        let preview_gap_px = ((std_sz_page * gap_ratio_page).max(1.0) * 10.0).round() / 10.0;
        for (bid, brect, bkind) in &bubble_ids_rects {
            if covered_bubbles.contains(bid) {
                continue;
            }
            let mask_opt = page.bubble_masks.get(bid);
            let is_contour = mask_opt.map(|m| m.is_contour()).unwrap_or(false);
            if let Some(m) = mask_opt {
                if is_contour {
                    m.draw_debug_contours(
                        &mut debug_canvas,
                        preview_gap_px,
                        [0, 212, 255, 185], // cyan = body_mask
                        [57, 255, 20, 195], // lime = safe text area
                    );
                }
            }
            let cx = brect[0] + brect[2] / 2;
            let cy = brect[1] + brect[3] / 2;
            for d in -4..=4 {
                if cx + d >= 0 && cx + d < pw as i32 && cy >= 0 && cy < ph as i32 {
                    debug_canvas.put_pixel((cx + d) as u32, cy as u32, Rgba([255, 176, 32, 210]));
                }
                if cy + d >= 0 && cy + d < ph as i32 && cx >= 0 && cx < pw as i32 {
                    debug_canvas.put_pixel(cx as u32, (cy + d) as u32, Rgba([255, 176, 32, 210]));
                }
            }
            let mask_source = if is_contour {
                mask_opt
                    .map(|m| m.mask_source.clone())
                    .unwrap_or_else(|| "contour".to_string())
            } else if bkind.eq_ignore_ascii_case("Free Text") {
                "free_text".to_string()
            } else {
                "fallback_rect".to_string()
            };
            items.push(json!({
                "id": format!("bubble-debug-{}", bid),
                "bubbleId": bid,
                "rect": brect,
                "mode": if is_contour { "mask" } else { "manual_box" },
                "maskSource": mask_source,
                "effectiveSize": std_sz_page,
                "gapPx": preview_gap_px,
                "overflow": false,
                "pixelCheckPassed": true,
                "usedHyphenation": false,
                "opticalCenter": [cx as f32, cy as f32],
                "category": "preview",
                "ratio": null
            }));
        }

        let png_bytes = match encode_rgba_png(&debug_canvas) {
            Ok(b) => b,
            Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        };
        (
            pw,
            ph,
            base64::engine::general_purpose::STANDARD.encode(png_bytes),
            items,
        )
    };

    Json(json!({
        "png": overlay_png,
        "width": w,
        "height": h,
        "items": items
    }))
    .into_response()
}

/// Evaluate real Rust layout & overflow verification across all dialogues on a single page,
/// reusing the page's revision-keyed `qa_cache` when unmodified.
pub(crate) fn evaluate_page_qa(page: &mut PageRecord, page_index: usize) -> QaPageSummaryDto {
    if let Some((cached_rev, ref cached)) = page.qa_cache {
        if cached_rev == page.revision && cached.page_index == page_index {
            return cached.clone();
        }
    }

    let (pw, ph) = page.source.dimensions();
    let active_bubbles: Vec<&crate::server::state::BubbleDto> = page
        .bubbles
        .iter()
        .filter(|b| !b.excluded.unwrap_or(false))
        .collect();
    let total_bubbles = if !active_bubbles.is_empty() {
        active_bubbles.len()
    } else {
        page.text_regions.len()
    };
    let visible_dialogues: Vec<&DialogueDto> = page
        .dialogues
        .iter()
        .filter(|d| d.visible && !d.text.trim().is_empty())
        .collect();
    let translated_count = visible_dialogues.len();

    // Count untranslated active bubbles (or text regions if bubble mode wasn't used)
    let untranslated_count = if !active_bubbles.is_empty() {
        active_bubbles
            .iter()
            .filter(|b| {
                !visible_dialogues.iter().any(|d| {
                    d.bubble_id.as_deref() == Some(b.id.as_str())
                        || d.source_region_id
                            .as_deref()
                            .and_then(|rid| page.text_regions.iter().find(|r| r.id == rid))
                            .and_then(|r| r.bubble_id.as_deref())
                            == Some(b.id.as_str())
                })
            })
            .count()
    } else if !page.text_regions.is_empty() {
        page.text_regions
            .iter()
            .filter(|r| {
                !visible_dialogues
                    .iter()
                    .any(|d| d.source_region_id.as_deref() == Some(r.id.as_str()))
            })
            .count()
    } else {
        0
    };

    let (leftover_text_scanned, leftover_text_rects) = match page.qa_leftover_cache {
        Some((rev, ref rects)) if rev == page.revision => (true, rects.clone()),
        _ => (false, Vec::new()),
    };
    let leftover_text_count = leftover_text_rects.len();

    // Check missing / fallback fonts on all visible non-empty dialogues
    let mut missing_fonts: Vec<String> = Vec::new();
    let mut missing_font_count = 0usize;
    for dlg in &visible_dialogues {
        let req_fam = dlg.family.trim();
        if req_fam.is_empty() {
            continue;
        }
        let italic = dlg.style.as_ref().and_then(|s| s.italic).unwrap_or(false);
        let missing = match resolve_font_bytes(req_fam, dlg.weight, italic) {
            Some((_, _, _, resolved_fam, _, _)) => !resolved_fam.eq_ignore_ascii_case(req_fam),
            None => true,
        };
        if missing {
            missing_font_count += 1;
            if !missing_fonts.iter().any(|f| f.eq_ignore_ascii_case(req_fam)) {
                missing_fonts.push(req_fam.to_string());
            }
        }
    }

    if translated_count == 0 {
        let summary = QaPageSummaryDto {
            page_id: page.id.clone(),
            page_index,
            page_name: page.name.clone(),
            revision: page.revision,
            total_bubbles,
            translated_count: 0,
            untranslated_count,
            overflow_count: 0,
            missing_font_count: 0,
            missing_fonts: Vec::new(),
            leftover_text_scanned,
            leftover_text_count,
            leftover_text_rects,
            approved: page.qa_approved,
            issues: Vec::new(),
        };
        page.qa_cache = Some((page.revision, summary.clone()));
        return summary;
    }

    // Ensure bubble masks are cached for any non-excluded bubbles referenced by dialogues
    let bubble_ids_rects: Vec<(String, [i32; 4], String)> = page
        .bubbles
        .iter()
        .filter(|b| !b.excluded.unwrap_or(false))
        .map(|b| (b.id.clone(), b.rect, b.kind.clone()))
        .collect();
    for (bid, brect, bkind) in &bubble_ids_rects {
        if !bkind.eq_ignore_ascii_case("Free Text") && !page.bubble_masks.contains_key(bid) {
            let sibs: Vec<[i32; 4]> = bubble_ids_rects
                .iter()
                .filter(|(oid, _, _)| oid != bid)
                .map(|(_, r, _)| *r)
                .collect();
            let m = extract_bubble_mask(&page.source, *brect, &sibs);
            page.bubble_masks.insert(bid.clone(), m);
        }
    }

    let std_sz = effective_standard_font_size(page);
    let gap_ratio = effective_mask_gap_ratio(page);
    let mut issues: Vec<QaOverflowIssueDto> = Vec::new();
    let mut scratch = RgbaImage::from_pixel(pw.min(2400).max(64), ph.min(3200).max(64), Rgba([0, 0, 0, 0]));

    for (d_idx, dlg) in page.dialogues.iter().enumerate() {
        if !dlg.visible || dlg.text.trim().is_empty() {
            continue;
        }
        let italic = dlg.style.as_ref().and_then(|s| s.italic).unwrap_or(false);
        let Some((_, font_bytes, font_index, _, _, _)) =
            resolve_font_bytes(&dlg.family, dlg.weight, italic)
        else {
            continue;
        };
        let rect = Rect {
            x: dlg.x.max(0.0).round() as u32,
            y: dlg.y.max(0.0).round() as u32,
            w: dlg.width.max(16.0).round() as u32,
            h: dlg.height.max(16.0).round() as u32,
        };
        // Only allocate page-sized scratch if dialogue extends beyond current scratch bounds
        if rect.x + rect.w > scratch.width() || rect.y + rect.h > scratch.height() {
            scratch = RgbaImage::from_pixel(pw, ph, Rgba([0, 0, 0, 0]));
        }
        let mask_opt = resolve_dialogue_mask(page, dlg);
        let respect_cap = dlg.auto_fit
            && dlg.manual_box != Some(true)
            && (dlg.bubble_id.is_some() || dlg.source_region_id.is_some());
        let req_size = if respect_cap { std_sz } else { dlg.size };
        let line_spacing = dlg
            .style
            .as_ref()
            .and_then(|s| s.line_height)
            .unwrap_or(1.15);
        let stroke = dlg
            .style
            .as_ref()
            .and_then(|s| s.stroke_width)
            .filter(|&sw| sw > 0.0)
            .map(|sw| ([255, 255, 255, 255], sw.round() as u32));
        let opts = TypesetOptions {
            font_index,
            auto_fit: dlg.auto_fit,
            minimum_size: dlg.minimum_size.max(6.0),
            alignment: dlg.alignment.clone(),
            padding: dlg.padding,
            letter_spacing: dlg
                .style
                .as_ref()
                .and_then(|s| s.letter_spacing)
                .unwrap_or(0.0),
            vertical_offset: dlg
                .style
                .as_ref()
                .and_then(|s| s.vertical_offset)
                .unwrap_or(0.0),
            rotation: dlg.style.as_ref().and_then(|s| s.rotation).unwrap_or(0.0),
            bubble_mask: mask_opt,
            respect_requested_cap: respect_cap,
            gap_ratio,
            allow_hyphenation: true,
            vertical_text: dlg
                .style
                .as_ref()
                .and_then(|s| s.vertical_text)
                .unwrap_or(false),
        };
        let Ok(metrics) = render_typeset_ex(
            &mut scratch,
            &font_bytes,
            &dlg.text,
            rect,
            Some(req_size),
            [20, 20, 24, 255],
            stroke,
            line_spacing,
            &opts,
        ) else {
            continue;
        };

        if metrics.overflow || !metrics.pixel_check_passed {
            let b_idx = dlg
                .bubble_id
                .as_deref()
                .and_then(|bid| page.bubbles.iter().position(|b| b.id == bid));
            let num = b_idx.map(|i| i + 1).unwrap_or(d_idx + 1);
            let snippet: String = dlg
                .text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(48)
                .collect();
            let reason = if dlg.auto_fit {
                format!(
                    "Teks melampaui area aman meski sudah di ukuran minimum {:.0} px",
                    metrics.effective_size
                )
            } else {
                format!(
                    "Ukuran manual {:.0} px melebihi area aman bubble/kotak",
                    metrics.effective_size
                )
            };
            issues.push(QaOverflowIssueDto {
                page_id: page.id.clone(),
                page_index,
                page_name: page.name.clone(),
                dialogue_id: dlg.id.clone(),
                bubble_id: dlg.bubble_id.clone(),
                label: format!("#{num:02}"),
                text: snippet,
                effective_size: metrics.effective_size,
                requested_size: req_size,
                mask_source: metrics.mask_source,
                used_hyphenation: metrics.used_hyphenation,
                reason,
            });
        }
    }

    let summary = QaPageSummaryDto {
        page_id: page.id.clone(),
        page_index,
        page_name: page.name.clone(),
        revision: page.revision,
        total_bubbles,
        translated_count,
        untranslated_count,
        overflow_count: issues.len(),
        missing_font_count,
        missing_fonts,
        leftover_text_scanned,
        leftover_text_count,
        leftover_text_rects,
        approved: page.qa_approved,
        issues,
    };
    page.qa_cache = Some((page.revision, summary.clone()));
    summary
}

fn build_chapter_qa_report_json(ch: &mut crate::server::state::ChapterSession) -> Value {
    let order = ch.page_order.clone();
    let mut page_summaries = Vec::with_capacity(order.len());
    let mut issues = Vec::new();
    let mut total_untranslated = 0usize;
    let mut total_missing_fonts = 0usize;
    let mut total_leftover_text = 0usize;
    let mut leftover_scanned_pages = 0usize;
    let mut approved_pages = 0usize;

    for (idx, pid) in order.iter().enumerate() {
        if let Some(page) = ch.pages.get_mut(pid) {
            let sum = evaluate_page_qa(page, idx);
            total_untranslated += sum.untranslated_count;
            total_missing_fonts += sum.missing_font_count;
            total_leftover_text += sum.leftover_text_count;
            if sum.leftover_text_scanned {
                leftover_scanned_pages += 1;
            }
            if sum.approved {
                approved_pages += 1;
            }
            issues.extend(sum.issues.clone());
            page_summaries.push(sum);
        }
    }

    let total_pages = page_summaries.len();
    let ready_for_release = total_pages > 0
        && issues.is_empty()
        && total_untranslated == 0
        && total_missing_fonts == 0
        && total_leftover_text == 0
        && approved_pages == total_pages;

    json!({
        "pages": page_summaries,
        "totalOverflow": issues.len(),
        "totalUntranslated": total_untranslated,
        "totalMissingFonts": total_missing_fonts,
        "totalLeftoverText": total_leftover_text,
        "leftoverScannedPages": leftover_scanned_pages,
        "approvedPages": approved_pages,
        "readyForRelease": ready_for_release,
        "issues": issues
    })
}

/// Cross-page QA checklist & overflow report (`GET /v1/qa/overflow`): evaluates EVERY page in the
/// chapter using the exact same Rust layout engine as preview & export.
pub(crate) async fn qa_overflow_report(
    State(st): State<ServerState>,
    headers: HeaderMap,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let body = {
        let mut guard = st.store.write().unwrap();
        let Some(ref mut ch) = guard.chapter else {
            return Json(json!({
                "pages": [],
                "totalOverflow": 0,
                "totalUntranslated": 0,
                "totalMissingFonts": 0,
                "totalLeftoverText": 0,
                "leftoverScannedPages": 0,
                "approvedPages": 0,
                "readyForRelease": false,
                "issues": []
            }))
            .into_response();
        };
        build_chapter_qa_report_json(ch)
    };
    Json(body).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct QaScanLeftoverPayload {
    #[serde(default)]
    page_id: Option<String>,
    #[serde(default)]
    force: bool,
}

fn crop_has_visible_dark_ink(img: &RgbImage, r: [i32; 4]) -> bool {
    let (w, h) = img.dimensions();
    let x0 = r[0].max(0).min(w as i32) as u32;
    let y0 = r[1].max(0).min(h as i32) as u32;
    let x1 = (r[0] + r[2]).max(0).min(w as i32) as u32;
    let y1 = (r[1] + r[3]).max(0).min(h as i32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return false;
    }
    let mut dark = 0usize;
    let mut bright = 0usize;
    let total = ((x1 - x0) as usize) * ((y1 - y0) as usize);
    for y in y0..y1 {
        for x in x0..x1 {
            let p = img.get_pixel(x, y).0;
            let lum = (p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000;
            if lum < 95 {
                dark += 1;
            } else if lum > 180 {
                bright += 1;
            }
        }
    }
    let dark_ratio = dark as f32 / total.max(1) as f32;
    let bright_ratio = bright as f32 / total.max(1) as f32;
    // Leftover text on a cleaned bubble or panel shows high-contrast dark strokes on lighter area
    dark_ratio >= 0.015 && dark_ratio <= 0.72 && bright_ratio >= 0.12
}

/// Detect leftover uncleaned raw/Japanese text on the cleaned (`working`) image across 1 or all pages.
pub(crate) async fn qa_scan_leftover(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<QaScanLeftoverPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }

    struct ScanTarget {
        page_id: String,
        revision: u64,
        working: RgbImage,
        excluded_rects: Vec<[i32; 4]>,
    }

    let targets: Vec<ScanTarget> = {
        let guard = st.store.read().unwrap();
        let Some(ref ch) = guard.chapter else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada chapter aktif.");
        };
        let ids: Vec<String> = match payload.page_id.as_deref() {
            Some(pid) if !pid.trim().is_empty() => vec![pid.trim().to_string()],
            _ => ch.page_order.clone(),
        };
        let mut out = Vec::new();
        for pid in ids {
            let Some(page) = ch.pages.get(&pid) else {
                continue;
            };
            if !payload.force {
                if let Some((rev, _)) = page.qa_leftover_cache {
                    if rev == page.revision {
                        continue;
                    }
                }
            }
            let excluded_rects: Vec<[i32; 4]> = page
                .bubbles
                .iter()
                .filter(|b| b.excluded.unwrap_or(false))
                .map(|b| b.rect)
                .collect();
            out.push(ScanTarget {
                page_id: pid,
                revision: page.revision,
                working: (*page.working).clone(),
                excluded_rects,
            });
        }
        out
    };

    let scanned = tokio::task::spawn_blocking(move || -> Result<Vec<(String, u64, Vec<[i32; 4]>)>, String> {
        let mut results = Vec::with_capacity(targets.len());
        for t in targets {
            let dyn_img = DynamicImage::ImageRgb8(t.working.clone());
            let det = crate::ai::ogkalu::detect_text_bubbles_in_image(&dyn_img, false)?;
            let mut rects = Vec::new();
            for b in det.boxes {
                if b.score < 0.30 || b.rect.w < 14 || b.rect.h < 14 || (b.rect.w * b.rect.h) < 220 {
                    continue;
                }
                let arr = [b.rect.x as i32, b.rect.y as i32, b.rect.w as i32, b.rect.h as i32];
                let cx = arr[0] + arr[2] / 2;
                let cy = arr[1] + arr[3] / 2;
                let in_excluded = t.excluded_rects.iter().any(|er| {
                    cx >= er[0] && cx <= er[0] + er[2] && cy >= er[1] && cy <= er[1] + er[3]
                });
                if in_excluded {
                    continue;
                }
                if !crop_has_visible_dark_ink(&t.working, arr) {
                    continue;
                }
                rects.push(arr);
            }
            results.push((t.page_id, t.revision, rects));
        }
        Ok(results)
    })
    .await;

    let pairs = match scanned {
        Ok(Ok(p)) => p,
        Ok(Err(msg)) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, msg),
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("QA scan worker failed: {e}")),
    };

    let body = {
        let mut guard = st.store.write().unwrap();
        let Some(ref mut ch) = guard.chapter else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada chapter aktif.");
        };
        for (pid, rev, rects) in pairs {
            if let Some(page) = ch.pages.get_mut(&pid) {
                if page.revision == rev {
                    page.qa_leftover_cache = Some((rev, rects));
                    page.qa_cache = None;
                }
            }
        }
        build_chapter_qa_report_json(ch)
    };
    Json(body).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct QaApprovePayload {
    #[serde(default)]
    page_id: Option<String>,
    #[serde(default)]
    approve_all: bool,
    approved: bool,
}

/// Toggle "Siap Rilis" (approved) status for a single page or all pages in the chapter.
pub(crate) async fn qa_set_approved(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<QaApprovePayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let report = {
        let mut guard = st.store.write().unwrap();
        let Some(ref mut ch) = guard.chapter else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada chapter aktif.");
        };
        if payload.approve_all {
            for pid in ch.page_order.clone() {
                if let Some(page) = ch.pages.get_mut(&pid) {
                    if page.qa_approved != payload.approved {
                        page.qa_approved = payload.approved;
                        page.dirty = true;
                        page.qa_cache = None;
                    }
                }
            }
        } else {
            let target_id = payload
                .page_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .unwrap_or_else(|| ch.active_page_id.clone());
            let Some(page) = ch.pages.get_mut(&target_id) else {
                return api_error(StatusCode::NOT_FOUND, "Halaman tidak ditemukan.");
            };
            if page.qa_approved != payload.approved {
                page.qa_approved = payload.approved;
                page.dirty = true;
                page.qa_cache = None;
            }
        }
        build_chapter_qa_report_json(ch)
    };
    Json(json!({
        "ok": true,
        "report": report,
        "state": st.public_state(false, false, false)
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
        page.push_undo_meta();
        page.dialogues.push(payload);
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, false, false)).into_response()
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
        let Some(existing_locked) = page
            .dialogues
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.locked.unwrap_or(false))
        else {
            return api_error(StatusCode::NOT_FOUND, "Dialogue tidak ditemukan.");
        };
        let unlocking = patch
            .get("locked")
            .and_then(Value::as_bool)
            .map(|l| !l)
            .unwrap_or(false);
        if existing_locked && !unlocking {
            return api_error(StatusCode::CONFLICT, "Dialogue terkunci; buka kunci terlebih dahulu.");
        }
        page.push_undo_meta();
        if let Some(dlg) = page.dialogues.iter_mut().find(|d| d.id == id) {
            if let Some(obj) = patch.as_object() {
                if let Some(v) = obj.get("text").and_then(|v| v.as_str()) {
                    dlg.text = v.to_string();
                }
                if obj.contains_key("bubble_id") {
                    dlg.bubble_id = obj.get("bubble_id").and_then(Value::as_str).map(String::from);
                }
                if obj.contains_key("source_region_id") {
                    dlg.source_region_id = obj
                        .get("source_region_id")
                        .and_then(Value::as_str)
                        .map(String::from);
                }
                if let Some(v) = obj.get("x").and_then(|v| v.as_f64()) {
                    dlg.x = v as f32;
                }
                if let Some(v) = obj.get("y").and_then(|v| v.as_f64()) {
                    dlg.y = v as f32;
                }
                if let Some(v) = obj.get("width").and_then(|v| v.as_f64()) {
                    dlg.width = v as f32;
                }
                if let Some(v) = obj.get("height").and_then(|v| v.as_f64()) {
                    dlg.height = v as f32;
                }
                if let Some(v) = obj.get("family").and_then(|v| v.as_str()) {
                    dlg.family = v.to_string();
                }
                if let Some(v) = obj.get("size").and_then(|v| v.as_f64()) {
                    dlg.size = v as f32;
                }
                if let Some(v) = obj.get("weight").and_then(|v| v.as_u64()) {
                    dlg.weight = v as u16;
                }
                if let Some(v) = obj.get("minimum_size").and_then(|v| v.as_f64()) {
                    dlg.minimum_size = v as f32;
                }
                if let Some(v) = obj.get("color").and_then(|v| v.as_str()) {
                    dlg.color = v.to_string();
                }
                if let Some(v) = obj.get("alignment").and_then(|v| v.as_str()) {
                    dlg.alignment = v.to_string();
                }
                if let Some(v) = obj.get("visible").and_then(|v| v.as_bool()) {
                    dlg.visible = v;
                }
                if let Some(v) = obj.get("auto_fit").and_then(|v| v.as_bool()) {
                    dlg.auto_fit = v;
                }
                if let Some(v) = obj.get("padding").and_then(|v| v.as_f64()) {
                    dlg.padding = v as f32;
                }
                if let Some(v) = obj.get("locked").and_then(|v| v.as_bool()) {
                    dlg.locked = Some(v);
                }
                if obj.contains_key("manual_box") {
                    dlg.manual_box = obj.get("manual_box").and_then(Value::as_bool);
                }
                if let Some(style_val) = obj.get("style") {
                    if let Ok(st_dto) = serde_json::from_value::<DialogueStyleDto>(style_val.clone())
                    {
                        dlg.style = Some(st_dto);
                    }
                }
            }
        }
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, false, false)).into_response()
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
        let Some(locked) = page
            .dialogues
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.locked.unwrap_or(false))
        else {
            return api_error(StatusCode::NOT_FOUND, "Dialogue tidak ditemukan.");
        };
        if locked {
            return api_error(StatusCode::CONFLICT, "Dialogue terkunci; buka kunci sebelum menghapus.");
        }
        page.push_undo_meta();
        page.dialogues.retain(|d| d.id != id);
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, false, false)).into_response()
}

#[derive(Deserialize)]
pub(crate) struct AutoFitItem {
    id: String,
    size: f32,
    minimum_size: f32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AutoFitBatchPayload {
    #[serde(default)]
    page_id: Option<String>,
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
        if let Some(ref pid) = payload.page_id {
            if pid != &page.id {
                return api_error(StatusCode::CONFLICT, "Page changed before auto-fit batch applied.");
            }
        }
        page.push_undo_meta();
        for item in payload.updates {
            if let Some(d) = page.dialogues.iter_mut().find(|d| d.id == item.id) {
                if d.locked.unwrap_or(false) || !d.auto_fit {
                    continue;
                }
                let next_size = item.size.clamp(8.0, 144.0);
                let next_min = item.minimum_size.clamp(6.0, next_size.min(48.0));
                d.size = next_size;
                d.minimum_size = next_min;
            }
        }
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, false, false)).into_response()
}

pub(crate) async fn update_composition(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(patch): Json<Value>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let visual_changed = {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        if let Some(pid) = patch.get("pageId").and_then(Value::as_str) {
            if pid != page.id {
                return api_error(StatusCode::CONFLICT, "Page changed before composition update.");
            }
        }
        // Frontend sends `{ pageId, settings: { ... } }`; also accept flat fields as fallback
        let settings_obj = patch
            .get("settings")
            .and_then(Value::as_object)
            .or_else(|| patch.as_object());
        let mut vis = false;
        if let Some(obj) = settings_obj {
            let next_locked = obj
                .get("artwork_locked")
                .and_then(Value::as_bool)
                .unwrap_or(page.composition.artwork_locked);
            if page.composition.artwork_locked
                && next_locked
                && (obj.contains_key("brightness") || obj.contains_key("contrast"))
            {
                return api_error(
                    StatusCode::CONFLICT,
                    "Unlock working artwork before adjusting brightness or contrast.",
                );
            }
            page.push_undo_meta();
            if let Some(v) = obj.get("artwork").and_then(Value::as_str) {
                if page.composition.artwork != v {
                    page.composition.artwork = v.to_string();
                    vis = true;
                }
            }
            if let Some(v) = obj.get("artwork_locked").and_then(Value::as_bool) {
                page.composition.artwork_locked = v;
            }
            if let Some(v) = obj.get("brightness").and_then(Value::as_f64) {
                page.composition.brightness = (v as f32).clamp(-100.0, 100.0);
                vis = true;
            }
            if let Some(v) = obj.get("contrast").and_then(Value::as_f64) {
                page.composition.contrast = (v as f32).clamp(-100.0, 100.0);
                vis = true;
            }
            if let Some(v) = obj.get("text_mode").and_then(Value::as_str) {
                if page.composition.text_mode != v {
                    page.composition.text_mode = v.to_string();
                    vis = true;
                }
            }
            if let Some(val) = obj.get("standard_font_size") {
                if val.is_null() {
                    page.composition.standard_font_size = None;
                } else if let Some(v) = val.as_f64() {
                    page.composition.standard_font_size =
                        Some((v as f32).round().clamp(8.0, 112.0));
                }
            }
            if let Some(val) = obj.get("mask_gap_ratio") {
                if val.is_null() {
                    page.composition.mask_gap_ratio = None;
                } else if let Some(v) = val.as_f64() {
                    page.composition.mask_gap_ratio =
                        Some((((v as f32) * 100.0).round() / 100.0).clamp(0.05, 0.80));
                }
            }
            if vis {
                let rendered = apply_page_composition_rgb(page);
                page.thumbnail = crate::server::state::encode_thumbnail_data_url(&rendered);
            }
            page.revision += 1;
            page.dirty = true;
        }
        vis
    };
    Json(st.public_state(false, visual_changed, false)).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LayerPatchPayload {
    #[serde(default)]
    page_id: Option<String>,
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
        if let Some(ref pid) = payload.page_id {
            if pid != &page.id {
                return api_error(StatusCode::CONFLICT, "Page changed before layer patch.");
            }
        }
        let Some(idx) = page.dialogues.iter().position(|d| d.id == id) else {
            return api_error(StatusCode::NOT_FOUND, "Layer dialog tidak ditemukan.");
        };
        if payload.move_dir.is_some() && page.dialogues[idx].locked.unwrap_or(false) {
            return api_error(StatusCode::CONFLICT, "Layer dialog terkunci; tidak dapat dipindahkan.");
        }
        page.push_undo_meta();
        if let Some(l) = payload.locked {
            page.dialogues[idx].locked = Some(l);
        }
        if let Some(v) = payload.visible {
            page.dialogues[idx].visible = v;
        }
        if let Some(dir) = payload.move_dir.as_deref() {
            if dir == "up" && idx + 1 < page.dialogues.len() {
                page.dialogues.swap(idx, idx + 1);
            } else if dir == "down" && idx > 0 {
                page.dialogues.swap(idx, idx - 1);
            }
        }
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, false, false)).into_response()
}

fn scale_rect_xywh(rect: [i32; 4], sx: f32, sy: f32, nw: i32, nh: i32) -> [i32; 4] {
    let x = ((rect[0] as f32 * sx).round() as i32).clamp(0, (nw - 1).max(0));
    let y = ((rect[1] as f32 * sy).round() as i32).clamp(0, (nh - 1).max(0));
    let w = ((rect[2] as f32 * sx).round() as i32)
        .max(1)
        .min((nw - x).max(1));
    let h = ((rect[3] as f32 * sy).round() as i32)
        .max(1)
        .min((nh - y).max(1));
    [x, y, w, h]
}

fn resize_single_page(page: &mut PageRecord, nw: u32, nh: u32) {
    let (ow, oh) = page.source.dimensions();
    if ow == nw && oh == nh {
        return;
    }
    let sx = nw as f32 / ow.max(1) as f32;
    let sy = nh as f32 / oh.max(1) as f32;
    let s_font = ((sx + sy) * 0.5).clamp(0.1, 10.0);

    page.push_undo_with_source();
    let was_shared = std::sync::Arc::ptr_eq(&page.source, &page.working);
    page.source = std::sync::Arc::new(image::imageops::resize(&*page.source, nw, nh, FilterType::Lanczos3));
    page.bubble_masks.clear();
    page.working = if was_shared {
        std::sync::Arc::clone(&page.source)
    } else {
        std::sync::Arc::new(image::imageops::resize(&*page.working, nw, nh, FilterType::Lanczos3))
    };
    page.mask = image::imageops::resize(&page.mask, nw, nh, FilterType::Nearest);

    let (nwi, nhi) = (nw as i32, nh as i32);
    for b in &mut page.bubbles {
        b.rect = scale_rect_xywh(b.rect, sx, sy, nwi, nhi);
        if let Some(pr) = b.prediction_rect {
            b.prediction_rect = Some(scale_rect_xywh(pr, sx, sy, nwi, nhi));
        }
        b.container_pixels = (b.rect[2].max(0) * b.rect[3].max(0)) as usize;
        b.text_regions = b
            .text_regions
            .iter()
            .map(|&r| scale_rect_xywh(r, sx, sy, nwi, nhi))
            .collect();
    }
    for tr in &mut page.text_regions {
        tr.rect = scale_rect_xywh(tr.rect, sx, sy, nwi, nhi);
    }
    for d in &mut page.dialogues {
        d.x *= sx;
        d.y *= sy;
        d.width = (d.width * sx).max(8.0);
        d.height = (d.height * sy).max(8.0);
        d.size = (d.size * s_font).clamp(6.0, 144.0);
        d.minimum_size = (d.minimum_size * s_font).clamp(6.0, d.size);
        d.padding = (d.padding * s_font).clamp(0.0, 64.0);
    }
    page.thumbnail = crate::server::state::encode_thumbnail_data_url(&page.working);
    page.revision += 1;
    page.dirty = true;
}

#[derive(Deserialize)]
pub(crate) struct ResizePagePayload {
    width: u32,
    height: u32,
    #[serde(default)]
    scope: Option<String>,
}

pub(crate) async fn resize_page(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<ResizePagePayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let nw = payload.width.clamp(64, 12000);
    let nh = payload.height.clamp(64, 16000);
    let resize_chapter = payload.scope.as_deref() == Some("chapter");
    {
        let mut guard = st.store.write().unwrap();
        guard.preview = None;
        let Some(ref mut ch) = guard.chapter else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        if resize_chapter {
            for pid in ch.page_order.clone() {
                if let Some(page) = ch.pages.get_mut(&pid) {
                    resize_single_page(page, nw, nh);
                }
            }
        } else if let Some(page) = ch.active_page_mut() {
            resize_single_page(page, nw, nh);
        } else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        }
    }
    Json(st.public_state(false, true, true)).into_response()
}

// --- Save .yui / .png / .jpeg ---

pub(crate) fn build_yui_package_bytes(page: &PageRecord) -> Result<Vec<u8>, String> {
    let manifest = json!({
        "format": "MangaClean",
        "version": 4,
        "source": page.name,
        "source_name": page.name,
        "clean_present": page.working.as_raw() != page.source.as_raw(),
        "bubbles": page.bubbles,
        "dialogues": page.dialogues,
        "active_text_id": null,
        "detection_runs": page.detection_runs,
        "region_graph": {
            "page_id": page.id,
            "text_regions": page.text_regions,
            "reading_order": page.reading_order
        },
        "composition": page.composition,
        "qaApproved": page.qa_approved
    });
    let m_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    let o_png = encode_rgb_png(&page.source)?;
    let w_png = encode_rgb_png(&page.working)?;
    let (mw, mh) = page.mask.dimensions();
    let mut mk_png = Vec::new();
    PngEncoder::new(&mut mk_png)
        .write_image(page.mask.as_raw(), mw, mh, ColorType::L8.into())
        .map_err(|e| format!("Mask encode failed: {e}"))?;

    let tmp = std::env::temp_dir().join(format!("yuchi_pkg_{}.yui", uuid::Uuid::new_v4()));
    let saved = write_project_package_atomic(
        &tmp,
        &m_bytes,
        &[
            ("source.png", &o_png),
            ("clean.png", &w_png),
            ("mask.png", &mk_png),
        ],
        true,
        false,
    )?;
    let bytes = std::fs::read(&saved).map_err(|e| format!("Failed reading .yui bytes: {e}"))?;
    let _ = std::fs::remove_file(&saved);
    Ok(bytes)
}

pub(crate) async fn save_project_route(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(kind): AxumPath<String>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let kind_low = kind.trim().to_ascii_lowercase();
    if !matches!(kind_low.as_str(), "project" | "yui" | "png" | "jpeg" | "jpg") {
        return api_error(StatusCode::NOT_FOUND, format!("Unsupported save kind: {kind}"));
    }

    if kind_low == "png" || kind_low == "jpeg" || kind_low == "jpg" {
        let (target_path, bytes, rev) = {
            let guard = st.store.read().unwrap();
            let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
                return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
            };
            let dir = guard
                .last_open_dir
                .clone()
                .unwrap_or_else(|| crate::backend::writable_data_dir().join("outputs/exports"));
            let _ = std::fs::create_dir_all(&dir);
            let stem = Path::new(&page.name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("page");
            let final_rgb = render_page_final_rgb(page);
            let (ext, data) = if kind_low == "png" {
                match encode_rgb_png(&final_rgb) {
                    Ok(b) => ("png", b),
                    Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
                }
            } else {
                match encode_rgb_jpeg(&final_rgb, 94) {
                    Ok(b) => ("jpg", b),
                    Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
                }
            };
            (dir.join(format!("{stem}_final.{ext}")), data, page.revision)
        };
        if let Err(e) = std::fs::write(&target_path, &bytes) {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Gagal menyimpan gambar: {e}"),
            );
        }
        let sha = format!("{:x}", Sha256::digest(&bytes));
        return Json(json!({
            "path": target_path.to_string_lossy(),
            "sha256": sha,
            "bytes": bytes.len(),
            "revision": rev,
            "verified": true,
            "state": st.public_state(false, false, false)
        }))
        .into_response();
    }

    // kind == "project" | "yui"
    // Save the active page AND any other dirty pages in the chapter into the chapter folder
    // so reopening the folder restores every cleaned/translated page automatically.
    struct PendingPageSave {
        page_id: String,
        is_active: bool,
        target_path: PathBuf,
        manifest_bytes: Vec<u8>,
        orig_png: Vec<u8>,
        work_png: Vec<u8>,
        mask_png: Vec<u8>,
        rev: u64,
    }

    let pending_saves: Vec<PendingPageSave> = {
        let guard = st.store.read().unwrap();
        let Some(ref ch) = guard.chapter else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada proyek aktif.");
        };
        let active_id = ch.active_page_id.clone();
        if !ch.pages.contains_key(&active_id) {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        }
        let chapter_dir = ch.saved_path.as_deref().and_then(|sp| {
            let p = Path::new(sp);
            if p.is_dir() {
                Some(p.to_path_buf())
            } else {
                p.parent().map(Path::to_path_buf)
            }
        });
        let dir = chapter_dir
            .or_else(|| guard.last_open_dir.clone())
            .unwrap_or_else(|| crate::backend::writable_data_dir().join("outputs/projects"));
        let _ = std::fs::create_dir_all(&dir);

        let mut stem_counts: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for pid in &ch.page_order {
            if let Some(p) = ch.pages.get(pid) {
                let stem_key = Path::new(&p.name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("project")
                    .to_ascii_lowercase();
                *stem_counts.entry(stem_key).or_insert(0) += 1;
            }
        }

        let mut list = Vec::new();
        for pid in &ch.page_order {
            let Some(page) = ch.pages.get(pid) else {
                continue;
            };
            let is_active = pid == &active_id;
            if !is_active && !page.dirty {
                continue;
            }
            let stem = Path::new(&page.name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("project");
            let duplicate_stem = stem_counts
                .get(&stem.to_ascii_lowercase())
                .copied()
                .unwrap_or(0)
                > 1;
            let default_yui_name = if duplicate_stem {
                let safe_name = Path::new(&page.name)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(stem);
                format!("{safe_name}.yui")
            } else {
                format!("{stem}.yui")
            };
            let target = page
                .saved_path
                .as_ref()
                .map(PathBuf::from)
                .unwrap_or_else(|| dir.join(default_yui_name));

            let manifest = json!({
                "format": "MangaClean",
                "version": 4,
                "source": page.name,
                "source_name": page.name,
                "clean_present": page.working.as_raw() != page.source.as_raw(),
                "bubbles": page.bubbles,
                "dialogues": page.dialogues,
                "active_text_id": null,
                "detection_runs": page.detection_runs,
                "region_graph": {
                    "page_id": page.id,
                    "text_regions": page.text_regions,
                    "reading_order": page.reading_order
                },
                "composition": page.composition,
                "qaApproved": page.qa_approved
            });
            let m_bytes = serde_json::to_vec_pretty(&manifest).unwrap_or_default();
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
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Mask encode failed: {e}"),
                );
            }
            list.push(PendingPageSave {
                page_id: pid.clone(),
                is_active,
                target_path: target,
                manifest_bytes: m_bytes,
                orig_png: o_png,
                work_png: w_png,
                mask_png: mk_png,
                rev: page.revision,
            });
        }
        list
    };

    let mut saved_results: Vec<(String, bool, PathBuf, u64)> = Vec::with_capacity(pending_saves.len());
    for item in pending_saves {
        let saved = match write_project_package_atomic(
            &item.target_path,
            &item.manifest_bytes,
            &[
                ("source.png", &item.orig_png),
                ("clean.png", &item.work_png),
                ("mask.png", &item.mask_png),
            ],
            true,
            false,
        ) {
            Ok(p) => p,
            Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        };
        saved_results.push((item.page_id, item.is_active, saved, item.rev));
    }

    let saved_pages_count = saved_results.len();
    let (_, _, active_saved_path, active_rev) = saved_results
        .iter()
        .find(|(_, is_active, _, _)| *is_active)
        .or_else(|| saved_results.first())
        .cloned()
        .unwrap();

    let file_bytes = std::fs::read(&active_saved_path).unwrap_or_default();
    let sha = format!("{:x}", Sha256::digest(&file_bytes));
    {
        let mut guard = st.store.write().unwrap();
        if let Some(ch) = guard.chapter.as_mut() {
            let single_page = ch.page_order.len() <= 1;
            for (pid, is_active, saved_path, _) in &saved_results {
                let saved_str = saved_path.to_string_lossy().to_string();
                if let Some(page) = ch.pages.get_mut(pid) {
                    page.saved_path = Some(saved_str.clone());
                    page.dirty = false;
                }
                if *is_active && (single_page || ch.saved_path.is_none()) {
                    ch.saved_path = Some(saved_str);
                }
            }
            if !ch.any_dirty() {
                crate::server::routes::clear_autosave_snapshot_if_matching(
                    ch.saved_path.as_deref(),
                    ch.project_name.as_deref(),
                );
            }
        }
    }

    let recent_imports_root = crate::backend::writable_data_dir().join("recent_imports");
    let saved_in_cache = active_saved_path.starts_with(&recent_imports_root);

    Json(json!({
        "path": active_saved_path.to_string_lossy(),
        "sha256": sha,
        "bytes": file_bytes.len(),
        "revision": active_rev,
        "verified": true,
        "savedPagesCount": saved_pages_count,
        "savedInCache": saved_in_cache,
        "state": st.public_state(false, false, false)
    }))
    .into_response()
}

// --- Pure-Rust Export Formats (PNG, JPEG, ZIP, CBZ, PDF, ORA, PSD, EPUB) ---

pub(crate) fn build_pdf_from_jpegs(pages: &[(u32, u32, Vec<u8>)]) -> Vec<u8> {
    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets: Vec<usize> = vec![0];

    let total_pages = pages.len();
    let kids: Vec<String> = (0..total_pages)
        .map(|i| format!("{} 0 R", 3 + i * 3))
        .collect();

    offsets.push(pdf.len());
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

    offsets.push(pdf.len());
    pdf.extend_from_slice(
        format!(
            "2 0 obj\n<< /Type /Pages /Kids [{}] /Count {} >>\nendobj\n",
            kids.join(" "),
            total_pages
        )
        .as_bytes(),
    );

    for (idx, (w, h, jpeg)) in pages.iter().enumerate() {
        let page_id = 3 + idx * 3;
        let img_id = page_id + 1;
        let content_id = page_id + 2;
        let pt_w = (*w as f32) * 0.75;
        let pt_h = (*h as f32) * 0.75;

        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "{page_id} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pt_w:.2} {pt_h:.2}] \
                /Resources << /XObject << /Im0 {img_id} 0 R >> >> /Contents {content_id} 0 R >>\nendobj\n"
            )
            .as_bytes(),
        );

        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "{img_id} 0 obj\n<< /Type /XObject /Subtype /Image /Width {w} /Height {h} \
                /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
                jpeg.len()
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(jpeg);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");

        let stream_cmd = format!("q {pt_w:.2} 0 0 {pt_h:.2} 0 0 cm /Im0 Do Q\n");
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "{content_id} 0 obj\n<< /Length {} >>\nstream\n{stream_cmd}endstream\nendobj\n",
                stream_cmd.len()
            )
            .as_bytes(),
        );
    }

    let xref_pos = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).as_bytes());
    for off in &offsets[1..] {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            offsets.len()
        )
        .as_bytes(),
    );
    pdf
}

/// Build OpenRaster (.ora) Krita layered file with separate Original, Cleaned, and Typeset layers + thumbnail.
fn build_krita_ora_layered(
    orig: &RgbImage,
    cleaned: &RgbImage,
    typeset_rgba: &RgbaImage,
    merged: &RgbImage,
) -> Result<Vec<u8>, String> {
    let (w, h) = orig.dimensions();
    let orig_png = encode_rgb_png(orig)?;
    let clean_png = encode_rgb_png(cleaned)?;
    let text_png = encode_rgba_png(typeset_rgba)?;
    let merged_png = encode_rgb_png(merged)?;

    let thumb_scale = (256.0f32 / w.max(h).max(1) as f32).min(1.0);
    let tw = ((w as f32 * thumb_scale).round() as u32).max(1);
    let th = ((h as f32 * thumb_scale).round() as u32).max(1);
    let thumb_rgb = image::imageops::resize(merged, tw, th, FilterType::Triangle);
    let thumb_png = encode_rgb_png(&thumb_rgb)?;

    let stack_xml = format!(
        r#"<?xml version='1.0' encoding='UTF-8'?>
<image version="0.0.3" w="{w}" h="{h}">
  <stack>
    <layer name="03_Typeset_Text" src="data/typeset.png" x="0" y="0" opacity="1.0" visibility="visible" composite-op="svg:src-over"/>
    <layer name="02_Cleaned_Inpaint" src="data/cleaned.png" x="0" y="0" opacity="1.0" visibility="visible" composite-op="svg:src-over"/>
    <layer name="01_Original_Raw" src="data/original.png" x="0" y="0" opacity="1.0" visibility="visible" edit-locked="true" composite-op="svg:src-over"/>
  </stack>
</image>
"#
    );

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zw = ZipWriter::new(&mut cursor);
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        zw.start_file("mimetype", stored).map_err(|e| e.to_string())?;
        zw.write_all(b"image/openraster").map_err(|e| e.to_string())?;

        zw.start_file("stack.xml", deflated).map_err(|e| e.to_string())?;
        zw.write_all(stack_xml.as_bytes()).map_err(|e| e.to_string())?;

        zw.start_file("mergedimage.png", stored).map_err(|e| e.to_string())?;
        zw.write_all(&merged_png).map_err(|e| e.to_string())?;

        zw.start_file("Thumbnails/thumbnail.png", stored).map_err(|e| e.to_string())?;
        zw.write_all(&thumb_png).map_err(|e| e.to_string())?;

        zw.start_file("data/typeset.png", stored).map_err(|e| e.to_string())?;
        zw.write_all(&text_png).map_err(|e| e.to_string())?;

        zw.start_file("data/cleaned.png", stored).map_err(|e| e.to_string())?;
        zw.write_all(&clean_png).map_err(|e| e.to_string())?;

        zw.start_file("data/original.png", stored).map_err(|e| e.to_string())?;
        zw.write_all(&orig_png).map_err(|e| e.to_string())?;

        zw.finish().map_err(|e| e.to_string())?;
    }
    Ok(cursor.into_inner())
}

/// Build an uncompressed RGB PSD (8BPS v1).
fn build_psd_rgb(img: &RgbImage) -> Vec<u8> {
    let (w, h) = img.dimensions();
    let pixels = (w as usize) * (h as usize);
    let mut out = Vec::with_capacity(64 + pixels * 3);
    out.extend_from_slice(b"8BPS");
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&[0u8; 6]);
    out.extend_from_slice(&3u16.to_be_bytes());
    out.extend_from_slice(&h.to_be_bytes());
    out.extend_from_slice(&w.to_be_bytes());
    out.extend_from_slice(&8u16.to_be_bytes());
    out.extend_from_slice(&3u16.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes()); // Color Mode Data
    out.extend_from_slice(&0u32.to_be_bytes()); // Image Resources
    out.extend_from_slice(&0u32.to_be_bytes()); // Layer & Mask Info
    out.extend_from_slice(&0u16.to_be_bytes()); // Raw compression
    let raw = img.as_raw();
    for ch in 0..3 {
        for i in 0..pixels {
            out.push(raw[i * 3 + ch]);
        }
    }
    out
}

/// Build a valid fixed-layout EPUB 3 manga archive with embedded JPEG pages.
fn build_epub_manga(title: &str, pages: &[(String, RgbImage)]) -> Result<Vec<u8>, String> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zw = ZipWriter::new(&mut cursor);
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        zw.start_file("mimetype", stored).map_err(|e| e.to_string())?;
        zw.write_all(b"application/epub+zip").map_err(|e| e.to_string())?;

        zw.start_file("META-INF/container.xml", deflated)
            .map_err(|e| e.to_string())?;
        zw.write_all(
            br#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>"#,
        )
        .map_err(|e| e.to_string())?;

        let mut manifest_items = String::new();
        let mut spine_items = String::new();
        for (idx, (_, rgb)) in pages.iter().enumerate() {
            let num = idx + 1;
            let (w, h) = rgb.dimensions();
            let jpg = encode_rgb_jpeg(rgb, 90)?;
            let img_rel = format!("images/page_{num:03}.jpg");
            let xhtml_rel = format!("text/page_{num:03}.xhtml");

            zw.start_file(format!("OEBPS/{img_rel}"), stored)
                .map_err(|e| e.to_string())?;
            zw.write_all(&jpg).map_err(|e| e.to_string())?;

            let xhtml = format!(
                r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml">
<head><title>Page {num}</title><meta name="viewport" content="width={w}, height={h}"/></head>
<body style="margin:0;padding:0;background:#000;"><img src="../{img_rel}" style="width:100%;height:auto;display:block;"/></body>
</html>"#
            );
            zw.start_file(format!("OEBPS/{xhtml_rel}"), deflated)
                .map_err(|e| e.to_string())?;
            zw.write_all(xhtml.as_bytes()).map_err(|e| e.to_string())?;

            manifest_items.push_str(&format!(
                "    <item id=\"img_{num}\" href=\"{img_rel}\" media-type=\"image/jpeg\"/>\n\
                 <item id=\"p_{num}\" href=\"{xhtml_rel}\" media-type=\"application/xhtml+xml\"/>\n"
            ));
            spine_items.push_str(&format!("    <itemref idref=\"p_{num}\"/>\n"));
        }

        let opf = format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="uid">urn:uuid:{}</dc:identifier>
    <dc:title>{title}</dc:title>
    <dc:language>id</dc:language>
  </metadata>
  <manifest>
{manifest_items}  </manifest>
  <spine page-progression-direction="rtl">
{spine_items}  </spine>
</package>"#,
            uuid::Uuid::new_v4()
        );
        zw.start_file("OEBPS/content.opf", deflated)
            .map_err(|e| e.to_string())?;
        zw.write_all(opf.as_bytes()).map_err(|e| e.to_string())?;
        zw.finish().map_err(|e| e.to_string())?;
    }
    Ok(cursor.into_inner())
}

struct ExportPageBundle {
    page_id: String,
    name: String,
    orig: RgbImage,
    cleaned: RgbImage,
    typeset_rgba: RgbaImage,
    final_rgb: RgbImage,
}

fn parse_range_indices(expr: &str, total: usize) -> Vec<usize> {
    let mut set = std::collections::BTreeSet::new();
    for part in expr.split(',') {
        let t = part.trim();
        if t.is_empty() {
            continue;
        }
        if let Some((a, b)) = t.split_once('-') {
            if let (Ok(s), Ok(e)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>()) {
                let lo = s.min(e).max(1);
                let hi = s.max(e).min(total);
                for n in lo..=hi {
                    set.insert(n - 1);
                }
            }
        } else if let Ok(n) = t.parse::<usize>() {
            if n >= 1 && n <= total {
                set.insert(n - 1);
            }
        }
    }
    set.into_iter().collect()
}

fn collect_export_bundles(
    st: &ServerState,
    scope: &str,
    range_expr: Option<&str>,
    approved_ids: Option<&[String]>,
) -> Result<(Vec<ExportPageBundle>, String), Response> {
    let guard = st.store.read().unwrap();
    let Some(ref ch) = guard.chapter else {
        return Err(api_error(StatusCode::NOT_FOUND, "Tidak ada chapter aktif."));
    };
    let proj_title = ch
        .project_name
        .clone()
        .unwrap_or_else(|| "YuchiVers Chapter".to_string());

    let selected_ids: Vec<String> = match scope {
        "page" | "current" => vec![ch.active_page_id.clone()],
        "approved" => {
            if let Some(app) = approved_ids {
                ch.page_order
                    .iter()
                    .filter(|id| app.contains(id))
                    .cloned()
                    .collect()
            } else {
                ch.page_order.clone()
            }
        }
        "range" => {
            let idxs = parse_range_indices(range_expr.unwrap_or(""), ch.page_order.len());
            if idxs.is_empty() {
                vec![ch.active_page_id.clone()]
            } else {
                idxs.into_iter().map(|i| ch.page_order[i].clone()).collect()
            }
        }
        _ => ch.page_order.clone(),
    };

    let mut out = Vec::with_capacity(selected_ids.len());
    for pid in selected_ids {
        if let Some(page) = ch.pages.get(&pid) {
            out.push(ExportPageBundle {
                page_id: page.id.clone(),
                name: page.name.clone(),
                orig: (*page.source).clone(),
                cleaned: apply_page_composition_rgb(page),
                typeset_rgba: render_dialogue_layer_rgba(page),
                final_rgb: render_page_final_rgb(page),
            });
        }
    }
    if out.is_empty() {
        return Err(api_error(StatusCode::NOT_FOUND, "Tidak ada halaman yang dipilih untuk ekspor."));
    }
    Ok((out, proj_title))
}

#[derive(Deserialize, Default)]
pub(crate) struct ExportQuery {
    kind: Option<String>,
    scope: Option<String>,
    #[serde(default)]
    range: Option<String>,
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

fn build_zip_cbz_bytes(
    bundles: &[ExportPageBundle],
    img_fmt: &str,
    quality: u8,
    include_comic_info: bool,
    title: &str,
) -> Result<Vec<u8>, String> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zw = ZipWriter::new(&mut cursor);
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        if include_comic_info {
            let xml = format!(
                r#"<?xml version="1.0" encoding="utf-8"?>
<ComicInfo xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
  <Title>{title}</Title>
  <PageCount>{}</PageCount>
  <Manga>YesAndRightToLeft</Manga>
</ComicInfo>"#,
                bundles.len()
            );
            zw.start_file("ComicInfo.xml", deflated)
                .map_err(|e| e.to_string())?;
            zw.write_all(xml.as_bytes()).map_err(|e| e.to_string())?;
        }

        for (idx, b) in bundles.iter().enumerate() {
            let stem = Path::new(&b.name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("page");
            let (entry_name, bytes) = if img_fmt == "jpeg" || img_fmt == "jpg" {
                (
                    format!("{:03}_{stem}.jpg", idx + 1),
                    encode_rgb_jpeg(&b.final_rgb, quality)?,
                )
            } else {
                (
                    format!("{:03}_{stem}.png", idx + 1),
                    encode_rgb_png(&b.final_rgb)?,
                )
            };
            zw.start_file(&entry_name, stored).map_err(|e| e.to_string())?;
            zw.write_all(&bytes).map_err(|e| e.to_string())?;
        }
        zw.finish().map_err(|e| e.to_string())?;
    }
    Ok(cursor.into_inner())
}

pub(crate) async fn export_zip(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Query(q): Query<ExportQuery>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let range_opt = q.range.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let scope = if range_opt.is_some() {
        "range"
    } else {
        q.scope.as_deref().unwrap_or("chapter")
    };
    let img_fmt = q.kind.as_deref().unwrap_or("png");
    let (bundles, title) = match collect_export_bundles(&st, scope, range_opt, None) {
        Ok(p) => p,
        Err(r) => return r,
    };
    match build_zip_cbz_bytes(&bundles, img_fmt, 92, false, &title) {
        Ok(bytes) => binary_download("application/zip", "yuchivers-export.zip", bytes),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub(crate) async fn export_yuipack(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Query(q): Query<ExportQuery>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let range_opt = q.range.as_deref().map(str::trim).filter(|s| !s.is_empty());

    struct PackPage {
        index: usize,
        name: String,
        yui_file: String,
        yui_bytes: Vec<u8>,
    }

    let (project_name, active_page_index, pack_pages) = {
        let guard = st.store.read().unwrap();
        let Some(ref ch) = guard.chapter else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada chapter aktif.");
        };
        let selected_ids: Vec<String> = if let Some(expr) = range_opt {
            let idxs = parse_range_indices(expr, ch.page_order.len());
            if idxs.is_empty() {
                ch.page_order.clone()
            } else {
                idxs.into_iter().map(|i| ch.page_order[i].clone()).collect()
            }
        } else {
            ch.page_order.clone()
        };
        let proj = ch
            .project_name
            .clone()
            .unwrap_or_else(|| "yuchivers-chapter".to_string());
        let active_idx = selected_ids
            .iter()
            .position(|id| id == &ch.active_page_id)
            .unwrap_or(0);
        let mut items = Vec::with_capacity(selected_ids.len());
        for (idx, pid) in selected_ids.iter().enumerate() {
            let Some(page) = ch.pages.get(pid) else {
                continue;
            };
            match build_yui_package_bytes(page) {
                Ok(bytes) => items.push(PackPage {
                    index: idx,
                    name: page.name.clone(),
                    yui_file: format!("pages/page_{idx:03}.yui"),
                    yui_bytes: bytes,
                }),
                Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
            }
        }
        (proj, active_idx, items)
    };

    if pack_pages.is_empty() {
        return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman untuk dikemas.");
    }

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zw = ZipWriter::new(&mut cursor);
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        let page_entries: Vec<Value> = pack_pages
            .iter()
            .map(|p| {
                json!({
                    "index": p.index,
                    "name": p.name,
                    "yuiFile": p.yui_file
                })
            })
            .collect();
        let chapter_manifest = json!({
            "format": "YuchiPack",
            "version": 1,
            "projectName": project_name,
            "activePageIndex": active_page_index,
            "pageCount": pack_pages.len(),
            "pages": page_entries
        });
        let manifest_bytes = serde_json::to_vec_pretty(&chapter_manifest).unwrap_or_default();
        if let Err(e) = zw
            .start_file("chapter.json", deflated)
            .and_then(|_| zw.write_all(&manifest_bytes).map_err(zip::result::ZipError::Io))
        {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Gagal menulis chapter.json ke .yuipack: {e}"),
            );
        }
        for p in &pack_pages {
            if let Err(e) = zw
                .start_file(&p.yui_file, stored)
                .and_then(|_| zw.write_all(&p.yui_bytes).map_err(zip::result::ZipError::Io))
            {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Gagal mengemas '{}' ke .yuipack: {e}", p.name),
                );
            }
        }
        if let Err(e) = zw.finish() {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Gagal menyelesaikan arsip .yuipack: {e}"),
            );
        }
    }

    let safe_stem: String = project_name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            _ => c,
        })
        .collect::<String>()
        .trim()
        .to_string();
    let filename = if safe_stem.is_empty() {
        "yuchivers-chapter.yuipack".to_string()
    } else {
        format!("{safe_stem}.yuipack")
    };
    binary_download("application/octet-stream", &filename, cursor.into_inner())
}

pub(crate) async fn export_cbz(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Query(q): Query<ExportQuery>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let range_opt = q.range.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let scope = if range_opt.is_some() {
        "range"
    } else {
        q.scope.as_deref().unwrap_or("chapter")
    };
    let img_fmt = q.kind.as_deref().unwrap_or("png");
    let (bundles, title) = match collect_export_bundles(&st, scope, range_opt, None) {
        Ok(p) => p,
        Err(r) => return r,
    };
    match build_zip_cbz_bytes(&bundles, img_fmt, 92, true, &title) {
        Ok(bytes) => binary_download("application/vnd.comicbook+zip", "yuchivers-export.cbz", bytes),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub(crate) async fn export_pdf(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Query(q): Query<ExportQuery>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let range_opt = q.range.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let scope = if range_opt.is_some() {
        "range"
    } else {
        q.scope.as_deref().unwrap_or("chapter")
    };
    let (bundles, _) = match collect_export_bundles(&st, scope, range_opt, None) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let mut jpegs = Vec::with_capacity(bundles.len());
    for b in &bundles {
        let (w, h) = b.final_rgb.dimensions();
        match encode_rgb_jpeg(&b.final_rgb, 92) {
            Ok(data) => jpegs.push((w, h, data)),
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
    let range_opt = q.range.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let scope = if range_opt.is_some() {
        "range"
    } else {
        q.scope.as_deref().unwrap_or("page")
    };
    let (bundles, _) = match collect_export_bundles(&st, scope, range_opt, None) {
        Ok(p) => p,
        Err(r) => return r,
    };
    if bundles.len() == 1 {
        let b = &bundles[0];
        match build_krita_ora_layered(&b.orig, &b.cleaned, &b.typeset_rgba, &b.final_rgb) {
            Ok(data) => binary_download("image/openraster", "yuchivers-krita.ora", data),
            Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        }
    } else {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zw = ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            for (idx, b) in bundles.iter().enumerate() {
                let stem = Path::new(&b.name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("page");
                let ora = match build_krita_ora_layered(
                    &b.orig,
                    &b.cleaned,
                    &b.typeset_rgba,
                    &b.final_rgb,
                ) {
                    Ok(data) => data,
                    Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
                };
                if let Err(e) = zw
                    .start_file(format!("{:03}_{stem}.ora", idx + 1), opts)
                    .map_err(|e| e.to_string())
                    .and_then(|_| zw.write_all(&ora).map_err(|e| e.to_string()))
                {
                    return api_error(StatusCode::INTERNAL_SERVER_ERROR, e);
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
    let range_opt = q.range.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let scope = if range_opt.is_some() {
        "range"
    } else {
        q.scope.as_deref().unwrap_or("page")
    };
    let (bundles, _) = match collect_export_bundles(&st, scope, range_opt, None) {
        Ok(p) => p,
        Err(r) => return r,
    };
    if bundles.len() == 1 {
        let psd = build_psd_rgb(&bundles[0].final_rgb);
        binary_download("application/octet-stream", "yuchivers-layered.psd", psd)
    } else {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zw = ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            for (idx, b) in bundles.iter().enumerate() {
                let stem = Path::new(&b.name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("page");
                let psd = build_psd_rgb(&b.final_rgb);
                if let Err(e) = zw
                    .start_file(format!("{:03}_{stem}.psd", idx + 1), opts)
                    .map_err(|e| e.to_string())
                    .and_then(|_| zw.write_all(&psd).map_err(|e| e.to_string()))
                {
                    return api_error(StatusCode::INTERNAL_SERVER_ERROR, e);
                }
            }
            let _ = zw.finish();
        }
        binary_download(
            "application/zip",
            "yuchivers-layered-psd.zip",
            cursor.into_inner(),
        )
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
    let kind_low = kind.trim().to_ascii_lowercase();
    if kind_low == "project" || kind_low == "yui" {
        let res = {
            let guard = st.store.read().unwrap();
            let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
                return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
            };
            let stem = Path::new(&page.name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("yuchi")
                .to_string();
            build_yui_package_bytes(page).map(|bytes| (stem, bytes))
        };
        return match res {
            Ok((stem, bytes)) => {
                binary_download("application/octet-stream", &format!("{stem}.yui"), bytes)
            }
            Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        };
    }

    let (bundles, _) = match collect_export_bundles(&st, "page", None, None) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let b = &bundles[0];
    let stem = Path::new(&b.name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("page");
    match kind_low.as_str() {
        "jpeg" | "jpg" => match encode_rgb_jpeg(&b.final_rgb, 92) {
            Ok(data) => binary_download("image/jpeg", &format!("{stem}.jpg"), data),
            Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        },
        "png" => match encode_rgb_png(&b.final_rgb) {
            Ok(data) => binary_download("image/png", &format!("{stem}.png"), data),
            Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        },
        _ => api_error(StatusCode::NOT_FOUND, format!("Unsupported export kind: {kind}")),
    }
}

// --- Dedicated POST /v1/pages/export (Export to Folder) ---

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PagesExportPayload {
    #[serde(default = "default_fmt")]
    kind: String,
    #[serde(default)]
    ids: Option<Vec<String>>,
    #[serde(default)]
    range: Option<String>,
}

pub(crate) async fn export_pages_folder(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<PagesExportPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let dir = {
        let guard = st.store.read().unwrap();
        guard
            .last_open_dir
            .clone()
            .map(|d| d.join("exports"))
            .unwrap_or_else(|| crate::backend::writable_data_dir().join("outputs/exports"))
    };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Gagal membuat folder ekspor: {e}"),
        );
    }

    let range_opt = payload.range.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let scope = if range_opt.is_some() { "range" } else { "chapter" };
    let (bundles, _) = match collect_export_bundles(&st, scope, range_opt, None) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let is_jpg = matches!(payload.kind.to_ascii_lowercase().as_str(), "jpeg" | "jpg");
    let mut files = Vec::new();
    let mut errors = Vec::new();

    for (idx, b) in bundles.iter().enumerate() {
        if let Some(ref only_ids) = payload.ids {
            if !only_ids.is_empty() && !only_ids.contains(&b.page_id) {
                continue;
            }
        }
        let stem = Path::new(&b.name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("page");
        let (target, encoded) = if is_jpg {
            (
                dir.join(format!("{:03}_{stem}.jpg", idx + 1)),
                encode_rgb_jpeg(&b.final_rgb, 94),
            )
        } else {
            (
                dir.join(format!("{:03}_{stem}.png", idx + 1)),
                encode_rgb_png(&b.final_rgb),
            )
        };
        match encoded.and_then(|bytes| {
            std::fs::write(&target, &bytes)
                .map_err(|e| e.to_string())
                .map(|_| bytes)
        }) {
            Ok(bytes) => {
                let sha = format!("{:x}", Sha256::digest(&bytes));
                files.push(json!({
                    "pageId": b.page_id,
                    "path": target.to_string_lossy(),
                    "sha256": sha,
                    "bytes": bytes.len()
                }));
            }
            Err(msg) => {
                errors.push(json!({ "pageId": b.page_id, "message": msg }));
            }
        }
    }

    Json(json!({
        "directory": dir.to_string_lossy(),
        "files": files,
        "errors": errors,
        "verified": errors.is_empty(),
        "state": st.public_state(false, false, false)
    }))
    .into_response()
}

// --- POST /v1/export/studio (Full ExportStudioModal.tsx Schema) ---

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FlatExportOptions {
    #[serde(default)]
    image_format: Option<String>,
    #[serde(default)]
    quality: Option<u8>,
    #[serde(default)]
    target: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StudioExportPayload {
    #[serde(default, alias = "outputDir")]
    destination_dir: Option<String>,
    #[serde(default = "default_fmt")]
    format: String,
    #[serde(default = "default_scope")]
    scope: String,
    #[serde(default)]
    range_expr: Option<String>,
    #[serde(default)]
    approved_page_ids: Option<Vec<String>>,
    #[serde(default)]
    flat: Option<FlatExportOptions>,
    #[serde(default)]
    metadata: Option<Value>,
}

fn default_fmt() -> String {
    "flat".to_string()
}
fn default_scope() -> String {
    "all".to_string()
}

pub(crate) async fn export_studio(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<StudioExportPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let dir = payload
        .destination_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::backend::writable_data_dir().join("outputs/exports"));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return api_error(
            StatusCode::BAD_REQUEST,
            format!("Gagal membuat folder ekspor: {e}"),
        );
    }

    let (bundles, default_title) = match collect_export_bundles(
        &st,
        &payload.scope,
        payload.range_expr.as_deref(),
        payload.approved_page_ids.as_deref(),
    ) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let title = payload
        .metadata
        .as_ref()
        .and_then(|m| m.get("title").and_then(Value::as_str))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&default_title)
        .to_string();

    let fmt = payload.format.trim().to_ascii_lowercase();
    let flat_opts = payload.flat.unwrap_or_default();
    let flat_img_fmt = flat_opts
        .image_format
        .unwrap_or_else(|| {
            if fmt == "jpeg" || fmt == "jpg" {
                "jpg".to_string()
            } else {
                "png".to_string()
            }
        })
        .to_ascii_lowercase();
    let quality = flat_opts.quality.unwrap_or(92).clamp(50, 100);
    let target_layer = flat_opts
        .target
        .unwrap_or_else(|| "final".to_string())
        .to_ascii_lowercase();

    let mut written_files: Vec<Value> = Vec::new();
    let warnings: Vec<String> = Vec::new();

    match fmt.as_str() {
        "cbz" => {
            let bytes = match build_zip_cbz_bytes(&bundles, &flat_img_fmt, quality, true, &title) {
                Ok(b) => b,
                Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
            };
            let target = dir.join("yuchivers-chapter.cbz");
            if let Err(e) = std::fs::write(&target, &bytes) {
                return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Gagal menulis CBZ: {e}"));
            }
            let sha = format!("{:x}", Sha256::digest(&bytes));
            written_files.push(json!({
                "path": target.to_string_lossy(),
                "bytes": bytes.len(),
                "sha256": sha
            }));
        }
        "epub" => {
            let pages: Vec<(String, RgbImage)> = bundles
                .iter()
                .map(|b| (b.name.clone(), b.final_rgb.clone()))
                .collect();
            let bytes = match build_epub_manga(&title, &pages) {
                Ok(b) => b,
                Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
            };
            let target = dir.join("yuchivers-chapter.epub");
            if let Err(e) = std::fs::write(&target, &bytes) {
                return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Gagal menulis EPUB: {e}"));
            }
            let sha = format!("{:x}", Sha256::digest(&bytes));
            written_files.push(json!({
                "path": target.to_string_lossy(),
                "bytes": bytes.len(),
                "sha256": sha
            }));
        }
        "pdf" => {
            let mut jpegs = Vec::with_capacity(bundles.len());
            for b in &bundles {
                let (w, h) = b.final_rgb.dimensions();
                match encode_rgb_jpeg(&b.final_rgb, quality) {
                    Ok(data) => jpegs.push((w, h, data)),
                    Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
                }
            }
            let bytes = build_pdf_from_jpegs(&jpegs);
            let target = dir.join("yuchivers-chapter.pdf");
            if let Err(e) = std::fs::write(&target, &bytes) {
                return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Gagal menulis PDF: {e}"));
            }
            let sha = format!("{:x}", Sha256::digest(&bytes));
            written_files.push(json!({
                "path": target.to_string_lossy(),
                "bytes": bytes.len(),
                "sha256": sha
            }));
        }
        _ => {
            for (idx, b) in bundles.iter().enumerate() {
                let stem = Path::new(&b.name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("page");
                let rgb_ref = if target_layer == "cleaned" {
                    &b.cleaned
                } else {
                    &b.final_rgb
                };
                let (target, bytes) = match fmt.as_str() {
                    "ora" | "krita" => match build_krita_ora_layered(
                        &b.orig,
                        &b.cleaned,
                        &b.typeset_rgba,
                        &b.final_rgb,
                    ) {
                        Ok(data) => (dir.join(format!("{:03}_{stem}.ora", idx + 1)), data),
                        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
                    },
                    "psd" => (
                        dir.join(format!("{:03}_{stem}.psd", idx + 1)),
                        build_psd_rgb(rgb_ref),
                    ),
                    _ => {
                        if flat_img_fmt == "jpeg" || flat_img_fmt == "jpg" {
                            match encode_rgb_jpeg(rgb_ref, quality) {
                                Ok(data) => (dir.join(format!("{:03}_{stem}.jpg", idx + 1)), data),
                                Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
                            }
                        } else {
                            match encode_rgb_png(rgb_ref) {
                                Ok(data) => (dir.join(format!("{:03}_{stem}.png", idx + 1)), data),
                                Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
                            }
                        }
                    }
                };
                if let Err(e) = std::fs::write(&target, &bytes) {
                    return api_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("Gagal menulis file: {e}"),
                    );
                }
                let sha = format!("{:x}", Sha256::digest(&bytes));
                written_files.push(json!({
                    "pageId": b.page_id,
                    "path": target.to_string_lossy(),
                    "bytes": bytes.len(),
                    "sha256": sha
                }));
            }
        }
    }

    let primary_path = written_files
        .first()
        .and_then(|v| v.get("path"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    Json(json!({
        "ok": true,
        "format": fmt,
        "directory": dir.to_string_lossy(),
        "outputDir": dir.to_string_lossy(),
        "primaryPath": primary_path,
        "files": written_files,
        "count": written_files.len(),
        "warnings": warnings
    }))
    .into_response()
}
