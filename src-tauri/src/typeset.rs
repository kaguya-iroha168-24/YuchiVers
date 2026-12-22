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

#[derive(Debug, Clone)]
pub struct TypesetOptions {
    pub font_index: u32,
    pub auto_fit: bool,
    pub minimum_size: f32,
    pub alignment: String,
    pub padding: f32,
    pub letter_spacing: f32,
    pub vertical_offset: f32,
    pub rotation: f32,
}

impl Default for TypesetOptions {
    fn default() -> Self {
        Self {
            font_index: 0,
            auto_fit: true,
            minimum_size: 8.0,
            alignment: "center".to_string(),
            padding: 6.0,
            letter_spacing: 0.0,
            vertical_offset: 0.0,
            rotation: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TypesetRenderMetrics {
    pub effective_size: f32,
    pub lines: Vec<String>,
    pub overflow: bool,
    pub content_rect: [i32; 4],
}

fn measure_line_width_spaced<F: Font>(font: &F, scale: PxScale, line: &str, letter_spacing: f32) -> f32 {
    let scaled = font.as_scaled(scale);
    let mut width = 0.0f32;
    let mut prev = None;
    let mut count = 0usize;
    for ch in line.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            width += scaled.kern(p, gid) + letter_spacing;
        }
        width += scaled.h_advance(gid);
        prev = Some(gid);
        count += 1;
    }
    if count == 0 {
        0.0
    } else {
        width.max(0.0)
    }
}

/// Greedy word-wrap fitting lines inside `max_width` pixels.
#[allow(dead_code)]
pub fn wrap_text<F: Font>(font: &F, scale: PxScale, text: &str, max_width: f32) -> Vec<String> {
    wrap_text_spaced(font, scale, text, max_width, 0.0)
}

fn wrap_text_spaced<F: Font>(
    font: &F,
    scale: PxScale,
    text: &str,
    max_width: f32,
    letter_spacing: f32,
) -> Vec<String> {
    let mut lines = Vec::new();
    for raw_para in text.replace('\r', "").split('\n') {
        let trimmed = raw_para.trim();
        if trimmed.is_empty() {
            lines.push(String::new());
            continue;
        }
        // Split oversized hyphenated words (e.g. "MAJIME-CHAN.") cleanly at hyphens
        let mut tokens: Vec<String> = Vec::new();
        for word in trimmed.split_whitespace() {
            if word.contains('-')
                && word.len() > 2
                && measure_line_width_spaced(font, scale, word, letter_spacing) > max_width
            {
                let mut start = 0usize;
                let mut pushed = false;
                for (idx, ch) in word.char_indices() {
                    if ch == '-' && idx + 1 < word.len() {
                        tokens.push(word[start..=idx].to_string());
                        start = idx + 1;
                        pushed = true;
                    }
                }
                if start < word.len() {
                    tokens.push(word[start..].to_string());
                }
                if pushed {
                    continue;
                }
            }
            tokens.push(word.to_string());
        }
        let mut current = String::new();
        for word in tokens {
            let candidate = if current.is_empty() {
                word.clone()
            } else if current.ends_with('-') {
                format!("{current}{word}")
            } else {
                format!("{current} {word}")
            };
            if measure_line_width_spaced(font, scale, &candidate, letter_spacing) <= max_width
                || current.is_empty()
            {
                current = candidate;
            } else {
                lines.push(current);
                current = word;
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

/// Auto-fit font size dynamically (both growing to fill enlarged boxes and shrinking to fit narrow boxes)
/// strictly inside `rect` without overflowing.
#[allow(dead_code)]
pub fn autofit_layout<F: Font>(
    font: &F,
    text: &str,
    rect: Rect,
    start_size: f32,
    line_spacing: f32,
) -> (f32, Vec<String>) {
    let (sz, lines, _) = autofit_layout_ex(font, text, rect, start_size, 10.0, line_spacing, 0.0, 0.0);
    (sz, lines)
}

fn autofit_layout_ex<F: Font>(
    font: &F,
    text: &str,
    rect: Rect,
    start_size: f32,
    min_size: f32,
    line_spacing: f32,
    padding: f32,
    letter_spacing: f32,
) -> (f32, Vec<String>, bool) {
    let pad = padding.max(0.0);
    let pad_w = if pad > 0.0 {
        (rect.w as f32 - pad * 2.0).max(8.0)
    } else {
        (rect.w as f32 * 0.90).max(8.0)
    };
    let pad_h = if pad > 0.0 {
        (rect.h as f32 - pad * 2.0).max(8.0)
    } else {
        (rect.h as f32 * 0.90).max(8.0)
    };
    let floor_size = min_size.clamp(6.0, 140.0);
    let non_ws_chars = text.chars().filter(|c| !c.is_whitespace()).count();
    // Allow Auto-Fit to grow dynamically to fill enlarged boxes (not capped at initial start_size!),
    // while keeping tiny 1-4 char exclamations ("Hm.", "!") reasonably bounded.
    let ceil_size = if non_ws_chars <= 4 {
        start_size
            .max((pad_w.min(pad_h) * 0.55).clamp(24.0, 72.0))
            .clamp(floor_size, 112.0)
    } else {
        pad_h.max(start_size).clamp(floor_size, 112.0)
    };

    let fits_at = |sz: f32| -> (bool, Vec<String>) {
        let scale = PxScale::from(sz);
        let lines = wrap_text_spaced(font, scale, text, pad_w, letter_spacing);
        let scaled = font.as_scaled(scale);
        let line_h = (scaled.height() * line_spacing).max(sz * 1.05);
        let total_h = line_h * lines.len() as f32;
        let max_line_w = lines
            .iter()
            .map(|l| measure_line_width_spaced(font, scale, l, letter_spacing))
            .fold(0.0f32, f32::max);
        (total_h <= pad_h + 1.0 && max_line_w <= pad_w + 1.0, lines)
    };

    let mut lo = floor_size.floor() as i32;
    let mut hi = ceil_size.ceil() as i32;
    let mut best: Option<(f32, Vec<String>)> = None;

    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let sz = (mid as f32).clamp(floor_size, ceil_size);
        let (ok, lines) = fits_at(sz);
        if ok {
            best = Some((sz, lines));
            lo = mid + 1;
        } else {
            hi = mid - 1;
        }
    }

    if let Some((sz, lines)) = best {
        return (sz, lines, false);
    }

    let min_scale = PxScale::from(floor_size);
    let lines = wrap_text_spaced(font, min_scale, text, pad_w, letter_spacing);
    let scaled = font.as_scaled(min_scale);
    let line_h = (scaled.height() * line_spacing).max(floor_size * 1.05);
    let total_h = line_h * lines.len() as f32;
    let max_line_w = lines
        .iter()
        .map(|l| measure_line_width_spaced(font, min_scale, l, letter_spacing))
        .fold(0.0f32, f32::max);
    let overflow = total_h > pad_h + 1.5 || max_line_w > pad_w + 1.5;
    (floor_size, lines, overflow)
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
    let dst_a = dst[3] as f32 / 255.0;
    let out_a = alpha + dst_a * (1.0 - alpha);
    if out_a <= 0.0001 {
        return;
    }
    let inv = 1.0 - alpha;
    let r = ((color[0] as f32 * alpha + dst[0] as f32 * dst_a * inv) / out_a)
        .round()
        .clamp(0.0, 255.0) as u8;
    let g = ((color[1] as f32 * alpha + dst[1] as f32 * dst_a * inv) / out_a)
        .round()
        .clamp(0.0, 255.0) as u8;
    let b = ((color[2] as f32 * alpha + dst[2] as f32 * dst_a * inv) / out_a)
        .round()
        .clamp(0.0, 255.0) as u8;
    let a = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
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
    letter_spacing: f32,
) {
    let scaled = font.as_scaled(scale);
    let mut cursor_x = origin_x;
    let mut prev = None;
    let mut outlined = Vec::new();

    for ch in line.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            cursor_x += scaled.kern(p, gid) + letter_spacing;
        }
        let glyph = gid.with_scale_and_position(scale, ab_glyph::point(cursor_x, baseline_y));
        if let Some(og) = font.outline_glyph(glyph) {
            outlined.push(og);
        }
        cursor_x += scaled.h_advance(gid);
        prev = Some(gid);
    }

    // Composite stroke via a max-coverage map so overlapping circle passes never create dark halos
    if let Some((s_color, s_rad)) = stroke {
        if s_rad > 0 && !outlined.is_empty() {
            let r2 = s_rad * s_rad;
            let mut stroke_cov: std::collections::HashMap<(i32, i32), f32> =
                std::collections::HashMap::new();
            for og in &outlined {
                let bounds = og.px_bounds();
                og.draw(|gx, gy, cov| {
                    if cov > 0.05 {
                        let cx = bounds.min.x.floor() as i32 + gx as i32;
                        let cy = bounds.min.y.floor() as i32 + gy as i32;
                        for dy in -s_rad..=s_rad {
                            for dx in -s_rad..=s_rad {
                                if dx * dx + dy * dy <= r2 {
                                    let entry = stroke_cov.entry((cx + dx, cy + dy)).or_insert(0.0);
                                    if cov > *entry {
                                        *entry = cov;
                                    }
                                }
                            }
                        }
                    }
                });
            }
            for ((px, py), cov) in stroke_cov {
                blend_pixel(canvas, px, py, s_color, cov);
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

fn rotate_rgba_bilinear(src: &RgbaImage, angle_deg: f32) -> RgbaImage {
    let mut norm = angle_deg % 360.0;
    if norm > 180.0 {
        norm -= 360.0;
    } else if norm < -180.0 {
        norm += 360.0;
    }
    if (norm - 90.0).abs() < 0.25 {
        return image::imageops::rotate90(src);
    }
    if (norm + 90.0).abs() < 0.25 {
        return image::imageops::rotate270(src);
    }
    if (norm.abs() - 180.0).abs() < 0.25 {
        return image::imageops::rotate180(src);
    }

    let (sw, sh) = src.dimensions();
    let rad = norm.to_radians();
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let out_w = ((sw as f32 * cos_a.abs() + sh as f32 * sin_a.abs()).ceil() as u32).max(1);
    let out_h = ((sw as f32 * sin_a.abs() + sh as f32 * cos_a.abs()).ceil() as u32).max(1);
    let scx = (sw as f32 - 1.0) * 0.5;
    let scy = (sh as f32 - 1.0) * 0.5;
    let dcx = (out_w as f32 - 1.0) * 0.5;
    let dcy = (out_h as f32 - 1.0) * 0.5;

    let mut dst = RgbaImage::from_pixel(out_w, out_h, Rgba([0, 0, 0, 0]));
    for dy in 0..out_h {
        let ry = dy as f32 - dcy;
        for dx in 0..out_w {
            let rx = dx as f32 - dcx;
            // Inverse clockwise rotation mapping dst -> src
            let sx = rx * cos_a + ry * sin_a + scx;
            let sy = -rx * sin_a + ry * cos_a + scy;
            let x0 = sx.floor() as i32;
            let y0 = sy.floor() as i32;
            if x0 < -1 || y0 < -1 || x0 >= sw as i32 || y0 >= sh as i32 {
                continue;
            }
            let fx = sx - x0 as f32;
            let fy = sy - y0 as f32;
            let sample = |px: i32, py: i32| -> [f32; 4] {
                if px < 0 || py < 0 || px >= sw as i32 || py >= sh as i32 {
                    [0.0; 4]
                } else {
                    let p = src.get_pixel(px as u32, py as u32).0;
                    [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32]
                }
            };
            let p00 = sample(x0, y0);
            let p10 = sample(x0 + 1, y0);
            let p01 = sample(x0, y0 + 1);
            let p11 = sample(x0 + 1, y0 + 1);
            let w00 = (1.0 - fx) * (1.0 - fy);
            let w10 = fx * (1.0 - fy);
            let w01 = (1.0 - fx) * fy;
            let w11 = fx * fy;
            let a = p00[3] * w00 + p10[3] * w10 + p01[3] * w01 + p11[3] * w11;
            if a < 1.0 {
                continue;
            }
            // Premultiplied interpolation to avoid dark fringes around anti-aliased glyphs
            let interp_ch = |c: usize| -> u8 {
                let premul = p00[c] * p00[3] * w00
                    + p10[c] * p10[3] * w10
                    + p01[c] * p01[3] * w01
                    + p11[c] * p11[3] * w11;
                (premul / a).round().clamp(0.0, 255.0) as u8
            };
            dst.put_pixel(
                dx,
                dy,
                Rgba([
                    interp_ch(0),
                    interp_ch(1),
                    interp_ch(2),
                    a.round().clamp(0.0, 255.0) as u8,
                ]),
            );
        }
    }
    dst
}

fn alpha_bounds(img: &RgbaImage) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = img.dimensions();
    let (mut min_x, mut min_y) = (w, h);
    let (mut max_x, mut max_y) = (0u32, 0u32);
    let mut found = false;
    for y in 0..h {
        for x in 0..w {
            if img.get_pixel(x, y).0[3] > 0 {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
                found = true;
            }
        }
    }
    if found {
        Some((min_x, min_y, max_x, max_y))
    } else {
        None
    }
}

pub fn render_typeset_ex(
    canvas: &mut RgbaImage,
    font_bytes: &[u8],
    text: &str,
    rect: Rect,
    requested_size: Option<f32>,
    color: [u8; 4],
    stroke: Option<([u8; 4], u32)>,
    line_spacing: f32,
    opts: &TypesetOptions,
) -> Result<TypesetRenderMetrics, String> {
    // Rotated path (e.g. -90° / +90° vertical manga lettering or free-angle SFX)
    let mut rot_norm = opts.rotation % 360.0;
    if rot_norm > 180.0 {
        rot_norm -= 360.0;
    } else if rot_norm < -180.0 {
        rot_norm += 360.0;
    }
    if rot_norm.abs() > 0.25 {
        let near_vertical = (rot_norm.abs() - 90.0).abs() <= 45.0;
        let (lay_w, lay_h) = if near_vertical {
            (rect.h.max(16), rect.w.max(16))
        } else {
            (rect.w.max(16), rect.h.max(16))
        };
        let mut flat_opts = opts.clone();
        flat_opts.rotation = 0.0;
        flat_opts.vertical_offset = 0.0;

        // Allocate generous symmetric offscreen margin so manual font sizes (auto_fit = false)
        // never get clipped along the narrow axis BEFORE rotation.
        let req_sz = requested_size.unwrap_or_else(|| (lay_h as f32 * 0.28).clamp(14.0, 56.0));
        let margin = ((req_sz * 1.8).ceil() as u32).clamp(24, 200);
        let off_w = lay_w.saturating_add(margin * 2);
        let off_h = lay_h.saturating_add(margin * 2);
        let mut offscreen = RgbaImage::from_pixel(off_w, off_h, Rgba([0, 0, 0, 0]));
        let mut metrics = render_typeset_ex(
            &mut offscreen,
            font_bytes,
            text,
            Rect {
                x: margin,
                y: margin,
                w: lay_w,
                h: lay_h,
            },
            requested_size,
            color,
            stroke,
            line_spacing,
            &flat_opts,
        )?;
        let rotated_full = rotate_rgba_bilinear(&offscreen, rot_norm);
        if let Some((min_x, min_y, max_x, max_y)) = alpha_bounds(&rotated_full) {
            let (rw, rh) = rotated_full.dimensions();
            let iw = max_x - min_x + 1;
            let ih = max_y - min_y + 1;
            // Map rotated offscreen center directly onto target rect center (preserving alignment)
            let origin_x = rect.x as i32 + ((rect.w as i32 - rw as i32) / 2);
            let origin_y = rect.y as i32
                + ((rect.h as i32 - rh as i32) / 2)
                + opts.vertical_offset.round() as i32;
            for py in min_y..=max_y {
                let cy = origin_y + py as i32;
                if cy < 0 || cy >= canvas.height() as i32 {
                    continue;
                }
                for px in min_x..=max_x {
                    let cx = origin_x + px as i32;
                    if cx < 0 || cx >= canvas.width() as i32 {
                        continue;
                    }
                    let src_px = rotated_full.get_pixel(px, py).0;
                    if src_px[3] > 0 {
                        blend_pixel(
                            canvas,
                            cx,
                            cy,
                            [src_px[0], src_px[1], src_px[2], 255],
                            src_px[3] as f32 / 255.0,
                        );
                    }
                }
            }
            let content_x = (origin_x + min_x as i32).max(0);
            let content_y = (origin_y + min_y as i32).max(0);
            metrics.content_rect = [content_x, content_y, iw as i32, ih as i32];
            if iw > rect.w + 2 || ih > rect.h + 2 {
                metrics.overflow = true;
            }
        }
        return Ok(metrics);
    }

    let font = FontRef::try_from_slice_and_index(font_bytes, opts.font_index)
        .or_else(|_| FontRef::try_from_slice(font_bytes))
        .map_err(|e| format!("Failed parsing font data: {e}"))?;
    let start_size = requested_size.unwrap_or_else(|| (rect.h as f32 * 0.28).clamp(14.0, 56.0));
    let pad = opts.padding.max(0.0);
    let pad_w = if pad > 0.0 {
        (rect.w as f32 - pad * 2.0).max(8.0)
    } else {
        (rect.w as f32 * 0.90).max(8.0)
    };
    let pad_h = if pad > 0.0 {
        (rect.h as f32 - pad * 2.0).max(8.0)
    } else {
        (rect.h as f32 * 0.90).max(8.0)
    };

    let (size, lines, overflow) = if opts.auto_fit {
        autofit_layout_ex(
            &font,
            text,
            rect,
            start_size,
            opts.minimum_size,
            line_spacing,
            pad,
            opts.letter_spacing,
        )
    } else {
        let sz = start_size.clamp(6.0, 144.0);
        let scale = PxScale::from(sz);
        let ls = wrap_text_spaced(&font, scale, text, pad_w, opts.letter_spacing);
        let scaled = font.as_scaled(scale);
        let lh = (scaled.height() * line_spacing).max(sz * 1.05);
        let th = lh * ls.len() as f32;
        let mw = ls
            .iter()
            .map(|l| measure_line_width_spaced(&font, scale, l, opts.letter_spacing))
            .fold(0.0f32, f32::max);
        (sz, ls, th > pad_h + 1.5 || mw > pad_w + 1.5)
    };

    let scale = PxScale::from(size);
    let scaled = font.as_scaled(scale);
    let line_h = (scaled.height() * line_spacing).max(size * 1.05);
    let total_h = line_h * lines.len() as f32;
    let top_y = rect.y as f32 + ((rect.h as f32 - total_h) * 0.5) + opts.vertical_offset;
    let start_y = top_y + scaled.ascent();

    let stroke_cfg = stroke.map(|(c, r)| (c, r.min(6) as i32));
    let mut min_ox = f32::MAX;
    let mut max_ex = 0.0f32;
    for (idx, line) in lines.iter().enumerate() {
        let lw = measure_line_width_spaced(&font, scale, line, opts.letter_spacing);
        let ox = match opts.alignment.as_str() {
            "left" => rect.x as f32 + pad,
            "right" => (rect.x as f32 + rect.w as f32 - pad - lw).max(rect.x as f32),
            _ => rect.x as f32 + ((rect.w as f32 - lw) * 0.5),
        };
        if lw > 0.0 {
            min_ox = min_ox.min(ox);
            max_ex = max_ex.max(ox + lw);
        }
        let by = start_y + idx as f32 * line_h;
        draw_line_glyphs(
            canvas,
            &font,
            scale,
            line,
            ox,
            by,
            color,
            stroke_cfg,
            opts.letter_spacing,
        );
    }

    let c_x = if min_ox < f32::MAX {
        (min_ox.floor() as i32).max(0)
    } else {
        rect.x as i32
    };
    let c_y = (top_y.floor() as i32).max(0);
    let c_w = if max_ex > min_ox {
        (max_ex - min_ox).ceil() as i32
    } else {
        rect.w as i32
    };
    let c_h = total_h.ceil() as i32;

    Ok(TypesetRenderMetrics {
        effective_size: size,
        lines,
        overflow,
        content_rect: [c_x, c_y, c_w.max(1), c_h.max(1)],
    })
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
    let opts = TypesetOptions {
        padding: 0.0,
        minimum_size: 10.0,
        ..Default::default()
    };
    let m = render_typeset_ex(
        canvas,
        font_bytes,
        text,
        rect,
        requested_size,
        color,
        stroke,
        line_spacing,
        &opts,
    )?;
    Ok((m.effective_size, m.lines))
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

        // Verify -90° vertical rotation lays out along the tall axis cleanly without overflow
        let mut v_canvas = RgbaImage::from_pixel(64, 260, Rgba([0, 0, 0, 0]));
        let v_opts = TypesetOptions {
            rotation: -90.0,
            padding: 2.0,
            auto_fit: true,
            minimum_size: 8.0,
            ..Default::default()
        };
        let m = render_typeset_ex(
            &mut v_canvas,
            &font_bytes,
            "AN ABNORMAL OUTBREAK ON SHIMEJI'S HEAD!?",
            Rect { x: 4, y: 4, w: 56, h: 252 },
            Some(22.0),
            [17, 18, 22, 255],
            None,
            0.96,
            &v_opts,
        )
        .unwrap();
        assert!(!m.overflow, "Vertical -90° text should fit tall narrow strip cleanly");
        assert!(m.content_rect[3] > m.content_rect[2], "Rotated -90° ink bbox should be taller than wide");

        // Verify +90° manual scaling (auto_fit = false) stays rotated 90° cleanly across 14px, 28px, and 43px
        let mut prev_ink_w = 0;
        for sz in [14.0f32, 28.0, 43.0] {
            let mut s_canvas = RgbaImage::from_pixel(200, 320, Rgba([0, 0, 0, 0]));
            let s_opts = TypesetOptions {
                rotation: 90.0,
                padding: 2.0,
                auto_fit: false,
                minimum_size: 8.0,
                ..Default::default()
            };
            let sm = render_typeset_ex(
                &mut s_canvas,
                &font_bytes,
                "HALO DUNIA!",
                Rect { x: 80, y: 20, w: 36, h: 280 },
                Some(sz),
                [17, 18, 22, 255],
                None,
                0.94,
                &s_opts,
            )
            .unwrap();
            assert!(
                sm.content_rect[3] > sm.content_rect[2] * 2,
                "At size={sz}px, +90° rotated text must stay tall & vertical, got {:?}",
                sm.content_rect
            );
            assert!(
                sm.content_rect[2] > prev_ink_w,
                "Rotated text thickness should grow with font size (prev={prev_ink_w}, cur={})",
                sm.content_rect[2]
            );
            prev_ink_w = sm.content_rect[2];
        }

        // Verify Auto-Fit GROWS beyond initial start_size when the box is enlarged (never overflows)
        let mut grow_canvas = RgbaImage::from_pixel(300, 420, Rgba([0, 0, 0, 0]));
        let grow_opts = TypesetOptions {
            auto_fit: true,
            minimum_size: 8.0,
            padding: 3.0,
            ..Default::default()
        };
        let small_m = render_typeset_ex(
            &mut grow_canvas,
            &font_bytes,
            "ENTAR KENAPA AKU INGIN MENGHIBUR MAJIME-CHAN.",
            Rect { x: 10, y: 10, w: 120, h: 160 },
            Some(20.0),
            [17, 18, 22, 255],
            None,
            0.94,
            &grow_opts,
        )
        .unwrap();
        let big_m = render_typeset_ex(
            &mut grow_canvas,
            &font_bytes,
            "ENTAR KENAPA AKU INGIN MENGHIBUR MAJIME-CHAN.",
            Rect { x: 10, y: 10, w: 220, h: 360 },
            Some(20.0),
            [17, 18, 22, 255],
            None,
            0.94,
            &grow_opts,
        )
        .unwrap();
        assert!(!small_m.overflow && !big_m.overflow);
        assert!(
            big_m.effective_size > small_m.effective_size + 6.0 && big_m.effective_size > 26.0,
            "Auto-Fit should grow font size to fill enlarged box: small={} big={}",
            small_m.effective_size,
            big_m.effective_size
        );
    }
}
