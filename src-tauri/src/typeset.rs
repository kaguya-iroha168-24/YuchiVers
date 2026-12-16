use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::ai::ogkalu::Rect;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypesetRequest {
    pub image_path: String,
    pub output_path: String,
    pub text: String,
    pub rect: Rect,
    pub font_path: Option<String>,
    pub font_size: Option<f32>,
    pub color: Option<[u8; 4]>,
    pub stroke_color: Option<[u8; 4]>,
    pub stroke_width: Option<u32>,
    pub line_spacing: Option<f32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TypesetOutput {
    pub output_path: String,
    pub resolved_font: String,
    pub font_size: f32,
    pub lines: Vec<String>,
}

fn resolve_default_font_path(requested: Option<&str>) -> Result<PathBuf, String> {
    if let Some(raw) = requested.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(raw);
        if p.is_file() {
            return Ok(p);
        }
    }
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    let fonts_dir = PathBuf::from(windir).join("Fonts");
    for name in ["segoeui.ttf", "arial.ttf", "times.ttf", "calibri.ttf"] {
        let cand = fonts_dir.join(name);
        if cand.is_file() {
            return Ok(cand);
        }
    }
    Err("No usable TrueType font found. Provide a valid font_path.".into())
}

fn measure_line_width<F: Font>(font: &F, scale: PxScale, line: &str) -> f32 {
    let scaled = font.as_scaled(scale);
    let mut width = 0.0f32;
    let mut prev = None;
    for ch in line.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            width += scaled.kern(p, gid);
        }
        width += scaled.h_advance(gid);
        prev = Some(gid);
    }
    width
}

/// Greedy word-wrap fitting lines inside `max_width` pixels.
pub fn wrap_text<F: Font>(font: &F, scale: PxScale, text: &str, max_width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for raw_para in text.replace('\r', "").split('\n') {
        let trimmed = raw_para.trim();
        if trimmed.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        for word in trimmed.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            if measure_line_width(font, scale, &candidate) <= max_width || current.is_empty() {
                current = candidate;
            } else {
                lines.push(current);
                current = word.to_string();
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Auto-fit font size descending from `start_size` until wrapped text fits inside `rect`.
pub fn autofit_layout<F: Font>(
    font: &F,
    text: &str,
    rect: Rect,
    start_size: f32,
    line_spacing: f32,
) -> (f32, Vec<String>) {
    let pad_w = (rect.w as f32 * 0.90).max(8.0);
    let pad_h = (rect.h as f32 * 0.90).max(8.0);
    let mut size = start_size.clamp(10.0, 140.0);

    while size >= 10.0 {
        let scale = PxScale::from(size);
        let lines = wrap_text(font, scale, text, pad_w);
        let scaled = font.as_scaled(scale);
        let line_h = (scaled.height() * line_spacing).max(size * 1.05);
        let total_h = line_h * lines.len() as f32;
        let max_line_w = lines
            .iter()
            .map(|l| measure_line_width(font, scale, l))
            .fold(0.0f32, f32::max);
        if total_h <= pad_h && max_line_w <= pad_w + 1.0 {
            return (size, lines);
        }
        size -= 1.5;
    }

    let min_scale = PxScale::from(10.0);
    (10.0, wrap_text(font, min_scale, text, pad_w))
}

fn blend_pixel(canvas: &mut RgbaImage, x: i32, y: i32, color: [u8; 4], coverage: f32) {
    if x < 0 || y < 0 || x >= canvas.width() as i32 || y >= canvas.height() as i32 {
        return;
    }
    let alpha = (coverage.clamp(0.0, 1.0)) * (color[3] as f32 / 255.0);
    if alpha <= 0.001 {
        return;
    }
    let dst = canvas.get_pixel(x as u32, y as u32).0;
    let inv = 1.0 - alpha;
    let r = (color[0] as f32 * alpha + dst[0] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    let g = (color[1] as f32 * alpha + dst[1] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    let b = (color[2] as f32 * alpha + dst[2] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    let a = ((alpha + (dst[3] as f32 / 255.0) * inv) * 255.0).round().clamp(0.0, 255.0) as u8;
    canvas.put_pixel(x as u32, y as u32, Rgba([r, g, b, a]));
}

fn draw_line_glyphs<F: Font>(
    canvas: &mut RgbaImage,
    font: &F,
    scale: PxScale,
    line: &str,
    origin_x: f32,
    baseline_y: f32,
    color: [u8; 4],
    stroke: Option<([u8; 4], i32)>,
) {
    let scaled = font.as_scaled(scale);
    let mut cursor_x = origin_x;
    let mut prev = None;
    let mut outlined = Vec::new();

    for ch in line.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            cursor_x += scaled.kern(p, gid);
        }
        let glyph = gid.with_scale_and_position(scale, ab_glyph::point(cursor_x, baseline_y));
        if let Some(og) = font.outline_glyph(glyph) {
            outlined.push(og);
        }
        cursor_x += scaled.h_advance(gid);
        prev = Some(gid);
    }

    if let Some((s_color, s_rad)) = stroke {
        if s_rad > 0 {
            let r2 = s_rad * s_rad;
            for og in &outlined {
                let bounds = og.px_bounds();
                og.draw(|gx, gy, cov| {
                    if cov > 0.05 {
                        let cx = bounds.min.x.floor() as i32 + gx as i32;
                        let cy = bounds.min.y.floor() as i32 + gy as i32;
                        for dy in -s_rad..=s_rad {
                            for dx in -s_rad..=s_rad {
                                if dx * dx + dy * dy <= r2 {
                                    blend_pixel(canvas, cx + dx, cy + dy, s_color, cov);
                                }
                            }
                        }
                    }
                });
            }
        }
    }

    for og in &outlined {
        let bounds = og.px_bounds();
        og.draw(|gx, gy, cov| {
            let cx = bounds.min.x.floor() as i32 + gx as i32;
            let cy = bounds.min.y.floor() as i32 + gy as i32;
            blend_pixel(canvas, cx, cy, color, cov);
        });
    }
}

pub fn render_typeset_on_image(
    canvas: &mut RgbaImage,
    font_bytes: &[u8],
    text: &str,
    rect: Rect,
    requested_size: Option<f32>,
    color: [u8; 4],
    stroke: Option<([u8; 4], u32)>,
    line_spacing: f32,
) -> Result<(f32, Vec<String>), String> {
    let font = FontRef::try_from_slice(font_bytes)
        .map_err(|e| format!("Failed parsing font data: {e}"))?;
    let start_size = requested_size.unwrap_or_else(|| (rect.h as f32 * 0.28).clamp(14.0, 56.0));
    let (size, lines) = autofit_layout(&font, text, rect, start_size, line_spacing);

    let scale = PxScale::from(size);
    let scaled = font.as_scaled(scale);
    let line_h = (scaled.height() * line_spacing).max(size * 1.05);
    let total_h = line_h * lines.len() as f32;
    let start_y = rect.y as f32 + ((rect.h as f32 - total_h) * 0.5).max(0.0) + scaled.ascent();

    let stroke_cfg = stroke.map(|(c, r)| (c, r.min(6) as i32));
    for (idx, line) in lines.iter().enumerate() {
        let lw = measure_line_width(&font, scale, line);
        let ox = rect.x as f32 + ((rect.w as f32 - lw) * 0.5).max(0.0);
        let by = start_y + idx as f32 * line_h;
        draw_line_glyphs(canvas, &font, scale, line, ox, by, color, stroke_cfg);
    }

    Ok((size, lines))
}

#[tauri::command]
pub(crate) async fn render_typeset_rust(req: TypesetRequest) -> Result<TypesetOutput, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let font_path = resolve_default_font_path(req.font_path.as_deref())?;
        let font_bytes = std::fs::read(&font_path)
            .map_err(|e| format!("Failed reading font '{}': {e}", font_path.display()))?;
        let mut canvas = image::open(Path::new(&req.image_path))
            .map_err(|e| format!("Failed opening image '{}': {e}", req.image_path))?
            .to_rgba8();

        let color = req.color.unwrap_or([18, 18, 22, 255]);
        let stroke = req
            .stroke_width
            .filter(|&w| w > 0)
            .map(|w| (req.stroke_color.unwrap_or([255, 255, 255, 255]), w));
        let line_spacing = req.line_spacing.unwrap_or(1.15).clamp(0.85, 2.0);

        let (font_size, lines) = render_typeset_on_image(
            &mut canvas,
            &font_bytes,
            &req.text,
            req.rect,
            req.font_size,
            color,
            stroke,
            line_spacing,
        )?;

        canvas
            .save(Path::new(&req.output_path))
            .map_err(|e| format!("Failed saving typeset output: {e}"))?;

        Ok(TypesetOutput {
            output_path: req.output_path,
            resolved_font: font_path.to_string_lossy().to_string(),
            font_size,
            lines,
        })
    })
    .await
    .map_err(|e| format!("Typeset worker failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn renders_wrapped_text_into_bubble_rect_with_windows_font() {
        let Ok(font_path) = resolve_default_font_path(None) else {
            return;
        };
        let font_bytes = std::fs::read(&font_path).unwrap();
        let mut canvas = RgbaImage::from_pixel(240, 160, Rgba([255, 255, 255, 255]));
        let rect = Rect { x: 20, y: 20, w: 200, h: 120 };
        let (size, lines) = render_typeset_on_image(
            &mut canvas,
            &font_bytes,
            "Halo YuchiVers Rust Engine!",
            rect,
            Some(28.0),
            [0, 0, 0, 255],
            Some(([255, 255, 255, 255], 1)),
            1.15,
        )
        .unwrap();

        assert!(size >= 10.0);
        assert!(!lines.is_empty());
        // Verify dark ink pixels were actually drawn inside the canvas
        let dark_pixels = canvas.pixels().filter(|p| p.0[0] < 100).count();
        assert!(dark_pixels > 20, "Expected rendered glyphs on canvas");
    }
}
