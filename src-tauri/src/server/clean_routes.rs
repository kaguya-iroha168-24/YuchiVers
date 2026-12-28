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
use crate::server::white_halo::{expand_mask_for_white_halo, WhiteHaloConfig};

fn api_error(status: StatusCode, detail: impl Into<String>) -> Response {
    (status, Json(json!({ "detail": detail.into() }))).into_response()
}

pub(crate) fn count_nonzero(mask: &GrayImage) -> usize {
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

/// 8-connectivity connected components labeling on a binary slice (`0` = bg, `>0` = fg).
struct CcStats {
    min_x: usize,
    min_y: usize,
    max_x: usize,
    max_y: usize,
    area: usize,
}

fn connected_components_8(bin: &[u8], w: usize, h: usize) -> (Vec<u32>, Vec<CcStats>) {
    let mut labels = vec![0u32; w * h];
    let mut stats = vec![CcStats {
        min_x: 0,
        min_y: 0,
        max_x: 0,
        max_y: 0,
        area: 0,
    }];
    let mut queue: Vec<usize> = Vec::with_capacity(256);

    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if bin[idx] == 0 || labels[idx] != 0 {
                continue;
            }
            let lbl = stats.len() as u32;
            let mut st = CcStats {
                min_x: x,
                min_y: y,
                max_x: x,
                max_y: y,
                area: 0,
            };
            labels[idx] = lbl;
            queue.clear();
            queue.push(idx);
            let mut q_head = 0usize;
            while q_head < queue.len() {
                let cur = queue[q_head];
                q_head += 1;
                let cy = cur / w;
                let cx = cur % w;
                st.area += 1;
                if cx < st.min_x {
                    st.min_x = cx;
                }
                if cx > st.max_x {
                    st.max_x = cx;
                }
                if cy < st.min_y {
                    st.min_y = cy;
                }
                if cy > st.max_y {
                    st.max_y = cy;
                }
                let y0 = cy.saturating_sub(1);
                let y1 = (cy + 1).min(h - 1);
                let x0 = cx.saturating_sub(1);
                let x1 = (cx + 1).min(w - 1);
                for ny in y0..=y1 {
                    let row = ny * w;
                    for nx in x0..=x1 {
                        let nidx = row + nx;
                        if bin[nidx] > 0 && labels[nidx] == 0 {
                            labels[nidx] = lbl;
                            queue.push(nidx);
                        }
                    }
                }
            }
            stats.push(st);
        }
    }
    (labels, stats)
}

fn morph_box_dilate(bin: &[u8], w: usize, h: usize, radius: usize) -> Vec<u8> {
    if radius == 0 || w == 0 || h == 0 {
        return bin.to_vec();
    }
    // Separable horizontal then vertical max-filter — O(W*H) independent of radius
    let mut horiz = vec![0u8; w * h];
    for y in 0..h {
        let row = y * w;
        let mut count = 0usize;
        for x in 0..=radius.min(w - 1) {
            if bin[row + x] > 0 {
                count += 1;
            }
        }
        for x in 0..w {
            if count > 0 {
                horiz[row + x] = 255;
            }
            if x >= radius && bin[row + x - radius] > 0 {
                count -= 1;
            }
            if x + radius + 1 < w && bin[row + x + radius + 1] > 0 {
                count += 1;
            }
        }
    }
    let mut out = vec![0u8; w * h];
    for x in 0..w {
        let mut count = 0usize;
        for y in 0..=radius.min(h - 1) {
            if horiz[y * w + x] > 0 {
                count += 1;
            }
        }
        for y in 0..h {
            if count > 0 {
                out[y * w + x] = 255;
            }
            if y >= radius && horiz[(y - radius) * w + x] > 0 {
                count -= 1;
            }
            if y + radius + 1 < h && horiz[(y + radius + 1) * w + x] > 0 {
                count += 1;
            }
        }
    }
    out
}

fn morph_box_erode(bin: &[u8], w: usize, h: usize, radius: usize) -> Vec<u8> {
    if radius == 0 || w == 0 || h == 0 {
        return bin.to_vec();
    }
    let mut inv = vec![0u8; w * h];
    for (i, &v) in bin.iter().enumerate() {
        inv[i] = if v == 0 { 255 } else { 0 };
    }
    let dil = morph_box_dilate(&inv, w, h, radius);
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            // Border pixels cannot satisfy a full centered kernel (matches BORDER_CONSTANT=0)
            if x < radius || y < radius || x + radius >= w || y + radius >= h {
                out[idx] = 0;
            } else {
                out[idx] = if dil[idx] == 0 { 255 } else { 0 };
            }
        }
    }
    out
}

/// Fill internal holes inside a binary shape (equivalent to RETR_EXTERNAL + FILLED).
fn fill_internal_holes(bin: &[u8], w: usize, h: usize) -> Vec<u8> {
    let pw = w + 2;
    let ph = h + 2;
    let mut visited = vec![0u8; pw * ph];
    let mut queue = Vec::with_capacity(pw * ph / 4);
    visited[0] = 1;
    queue.push(0usize);
    let mut head = 0usize;
    while head < queue.len() {
        let cur = queue[head];
        head += 1;
        let py = cur / pw;
        let px = cur % pw;
        let neighbors = [
            (px.wrapping_sub(1), py),
            (px + 1, py),
            (px, py.wrapping_sub(1)),
            (px, py + 1),
        ];
        for (nx, ny) in neighbors {
            if nx >= pw || ny >= ph {
                continue;
            }
            let nidx = ny * pw + nx;
            if visited[nidx] != 0 {
                continue;
            }
            let is_fg = if nx >= 1 && nx <= w && ny >= 1 && ny <= h {
                bin[(ny - 1) * w + (nx - 1)] > 0
            } else {
                false
            };
            if !is_fg {
                visited[nidx] = 1;
                queue.push(nidx);
            }
        }
    }
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            if visited[(y + 1) * pw + (x + 1)] == 0 {
                out[y * w + x] = 255;
            }
        }
    }
    out
}

/// Pure-Rust port of YuchiClean's `enclosed_bubble_interior`:
/// finds the smooth interior white cavity of an enclosed speech bubble while
/// strictly protecting the dark bubble border wall and all exterior artwork.
fn enclosed_bubble_interior(
    gray: &[u8],
    rw: usize,
    rh: usize,
    rx0: usize,
    ry0: usize,
    rx1: usize,
    ry1: usize,
    thresh: u8,
) -> Option<Vec<u8>> {
    let bw = rx1.saturating_sub(rx0);
    let bh = ry1.saturating_sub(ry0);
    if bw == 0 || bh == 0 {
        return None;
    }
    let bright_th = (thresh as i32 + 20).clamp(185, 215) as u8;
    let mut inner_bright = 0usize;
    for y in ry0..ry1 {
        let row = y * rw;
        for x in rx0..rx1 {
            if gray[row + x] >= bright_th {
                inner_bright += 1;
            }
        }
    }
    if (inner_bright as f32 / (bw * bh).max(1) as f32) < 0.40 {
        return None;
    }

    let bright: Vec<u8> = gray.iter().map(|&g| if g >= bright_th { 255 } else { 0 }).collect();
    let cx_c = (rx0 + bw / 2).min(rw - 1);
    let cy_c = (ry0 + bh / 2).min(rh - 1);

    let mut cavity: Option<Vec<u8>> = None;
    for erode_r in [0usize, 1usize] {
        let cand = if erode_r == 0 {
            bright.clone()
        } else {
            morph_box_erode(&bright, rw, rh, erode_r)
        };
        let (clabels, cstats) = connected_components_8(&cand, rw, rh);
        if cstats.len() <= 1 {
            continue;
        }
        let mut lbl = clabels[cy_c * rw + cx_c];
        if lbl == 0 {
            let mut counts: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
            for y in ry0..ry1 {
                let row = y * rw;
                for x in rx0..rx1 {
                    let l = clabels[row + x];
                    if l > 0 {
                        *counts.entry(l).or_insert(0) += 1;
                    }
                }
            }
            lbl = counts
                .into_iter()
                .max_by_key(|&(_, c)| c)
                .map(|(l, _)| l)
                .unwrap_or(0);
            if lbl == 0 {
                continue;
            }
        }
        let st = &cstats[lbl as usize];
        let edge_touches = usize::from(st.min_y == 0)
            + usize::from(st.max_y + 1 >= rh)
            + usize::from(st.min_x == 0)
            + usize::from(st.max_x + 1 >= rw);
        let mut inner_hits = 0usize;
        for y in ry0..ry1 {
            let row = y * rw;
            for x in rx0..rx1 {
                if clabels[row + x] == lbl {
                    inner_hits += 1;
                }
            }
        }
        let comp_inner_frac = inner_hits as f32 / (bw * bh).max(1) as f32;
        if edge_touches <= 2 && comp_inner_frac >= 0.25 {
            let comp: Vec<u8> = clabels.iter().map(|&l| if l == lbl { 255 } else { 0 }).collect();
            cavity = Some(comp);
            break;
        }
    }
    let cavity = cavity?;

    let mut cav_vals: Vec<u8> = gray
        .iter()
        .zip(cavity.iter())
        .filter_map(|(&g, &c)| if c > 0 { Some(g) } else { None })
        .collect();
    if cav_vals.len() < 24 {
        return None;
    }
    cav_vals.sort_unstable();
    if cav_vals[cav_vals.len() / 2] < 225 {
        return None;
    }

    // Fill internal holes (glyphs floating inside the bubble cavity)
    let filled = fill_internal_holes(&cavity, rw, rh);

    // Protect exterior non-ink space connected to the ROI border so bubble walls are never breached
    let out_th = thresh.saturating_add(10);
    let outside_seed: Vec<u8> = filled
        .iter()
        .zip(gray.iter())
        .map(|(&f, &g)| if f == 0 && g >= out_th { 255 } else { 0 })
        .collect();
    let (olabels, ostats) = connected_components_8(&outside_seed, rw, rh);
    let mut is_outer_lbl = vec![false; ostats.len()];
    for x in 0..rw {
        let l1 = olabels[x] as usize;
        let l2 = olabels[(rh - 1) * rw + x] as usize;
        if l1 > 0 {
            is_outer_lbl[l1] = true;
        }
        if l2 > 0 {
            is_outer_lbl[l2] = true;
        }
    }
    for y in 0..rh {
        let l1 = olabels[y * rw] as usize;
        let l2 = olabels[y * rw + (rw - 1)] as usize;
        if l1 > 0 {
            is_outer_lbl[l1] = true;
        }
        if l2 > 0 {
            is_outer_lbl[l2] = true;
        }
    }
    let outer_bg: Vec<u8> = olabels
        .iter()
        .map(|&l| if is_outer_lbl[l as usize] { 255 } else { 0 })
        .collect();
    let has_outer = outer_bg.iter().any(|&v| v > 0);
    let wall_guard = if has_outer {
        morph_box_dilate(&outer_bg, rw, rh, 2)
    } else {
        vec![0u8; rw * rh]
    };

    // Safely reclaim narrow glyph notches inside the bubble box that do not touch the outer wall
    let close_r = ((bw.min(bh) as f32 * 0.16).round() as usize).clamp(3, 10);
    let dilated = morph_box_dilate(&filled, rw, rh, close_r);
    let closed = morph_box_erode(&dilated, rw, rh, close_r);
    let mut result = filled.clone();
    let bx0 = rx0.saturating_sub(1);
    let by0 = ry0.saturating_sub(1);
    let bx1 = (rx1 + 1).min(rw);
    let by1 = (ry1 + 1).min(rh);
    let mut reclaimed = vec![0u8; rw * rh];
    for y in by0..by1 {
        let row = y * rw;
        for x in bx0..bx1 {
            let idx = row + x;
            if closed[idx] > 0 && filled[idx] == 0 && wall_guard[idx] == 0 {
                reclaimed[idx] = 255;
            }
        }
    }
    if reclaimed.iter().any(|&v| v > 0) {
        let (rlabels, rstats) = connected_components_8(&reclaimed, rw, rh);
        let max_glyph_area = (bw * bh / 4).max(320);
        let mut keep = vec![false; rstats.len()];
        for k in 1..rstats.len() {
            if rstats[k].area >= 6 && rstats[k].area <= max_glyph_area {
                keep[k] = true;
            }
        }
        if has_outer {
            let wg = morph_box_dilate(&outer_bg, rw, rh, 2);
            for (idx, &l) in rlabels.iter().enumerate() {
                if l > 0 && wg[idx] > 0 {
                    keep[l as usize] = false;
                }
            }
        }
        for (idx, &l) in rlabels.iter().enumerate() {
            if l > 0 && keep[l as usize] {
                result[idx] = 255;
            }
        }
    }
    Some(result)
}

/// Border-safe manga text mask builder (Pure-Rust port of YuchiClean `prepare_text_selection`).
/// Separates structural lineart (bubble walls, panel borders, hair) from internal text glyphs,
/// protects enclosed white bubble walls, and NEVER falls back to painting a solid white rectangle.
pub(crate) fn build_rect_text_mask(working: &RgbImage, rect: [i32; 4]) -> (GrayImage, GrayImage) {
    let (m, s, _enclosed) = build_rect_text_mask_with_info(working, rect);
    (m, s)
}

/// Same as `build_rect_text_mask`, also returning `true` when the region sits inside an
/// enclosed smooth white speech bubble interior.
pub(crate) fn build_rect_text_mask_with_info(
    working: &RgbImage,
    rect: [i32; 4],
) -> (GrayImage, GrayImage, bool) {
    let (img_w, img_h) = working.dimensions();
    let mut full_mask = GrayImage::new(img_w, img_h);
    let mut safe_mask = GrayImage::new(img_w, img_h);

    let bx0 = rect[0].max(0) as usize;
    let by0 = rect[1].max(0) as usize;
    let bx1 = ((rect[0] + rect[2]).max(0) as usize).min(img_w as usize);
    let by1 = ((rect[1] + rect[3]).max(0) as usize).min(img_h as usize);
    if bx1 <= bx0 || by1 <= by0 {
        return (full_mask, safe_mask, false);
    }
    let bw = bx1 - bx0;
    let bh = by1 - by0;

    // Context margin around the text box so structural bubble/panel walls are visible
    let pad = ((bw.max(bh) as f32 * 0.25) as usize).clamp(14, 36);
    let x0 = bx0.saturating_sub(pad);
    let y0 = by0.saturating_sub(pad);
    let x1 = (bx1 + pad).min(img_w as usize);
    let y1 = (by1 + pad).min(img_h as usize);
    let rw = x1 - x0;
    let rh = y1 - y0;
    let rx0 = bx0 - x0;
    let ry0 = by0 - y0;
    let rx1 = rx0 + bw;
    let ry1 = ry0 + bh;

    let mut gray = Vec::with_capacity(rw * rh);
    let mut hist = [0u64; 256];
    for y in y0..y1 {
        for x in x0..x1 {
            let p = working.get_pixel(x as u32, y as u32).0;
            let g = ((0.299 * p[0] as f32) + (0.587 * p[1] as f32) + (0.114 * p[2] as f32))
                .round()
                .clamp(0.0, 255.0) as u8;
            hist[g as usize] += 1;
            gray.push(g);
        }
    }

    // Otsu threshold on padded ROI
    let total = (rw * rh) as f64;
    let sum_all: f64 = hist.iter().enumerate().map(|(i, &c)| i as f64 * c as f64).sum();
    let (mut sum_b, mut w_b, mut max_var, mut best_t) = (0.0f64, 0.0f64, -1.0f64, 145u8);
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
    let mut thresh = best_t.clamp(40, 205);

    // Screentone guard: if dark ink exists alongside >=35% light-gray tones (175..=240), cap thresh
    let mut has_dark_ink = false;
    let mut screentone_cnt = 0usize;
    let mut inner_min = 255u8;
    let mut inner_max = 0u8;
    for y in ry0..ry1 {
        let row = y * rw;
        for x in rx0..rx1 {
            let g = gray[row + x];
            if g < inner_min {
                inner_min = g;
            }
            if g > inner_max {
                inner_max = g;
            }
            if g < 140 {
                has_dark_ink = true;
            }
            if (175..=240).contains(&g) {
                screentone_cnt += 1;
            }
        }
    }
    // If inner region is already uniform/clean (no dark contrast), do not invent any mask!
    if inner_max.saturating_sub(inner_min) < 24 && inner_min >= 185 {
        for y in by0..by1 {
            for x in bx0..bx1 {
                safe_mask.put_pixel(x as u32, y as u32, Luma([255]));
            }
        }
        return (full_mask, safe_mask, false);
    }
    if has_dark_ink && (screentone_cnt as f32 / (bw * bh).max(1) as f32) >= 0.35 {
        thresh = thresh.min(165);
    }

    let ink: Vec<u8> = gray.iter().map(|&g| if g <= thresh { 255 } else { 0 }).collect();
    let (labels, stats) = connected_components_8(&ink, rw, rh);
    if stats.len() <= 1 {
        return (full_mask, safe_mask, false);
    }

    // Separate structural lineart (bubble borders, panel borders, hair) from isolated text glyphs
    let mut structural = vec![false; stats.len()];
    let min_box_dim = bw.min(bh) as f32;
    for (k, st) in stats.iter().enumerate().skip(1) {
        let cw = st.max_x - st.min_x + 1;
        let ch = st.max_y - st.min_y + 1;
        let touches_outer = st.min_x == 0 || st.min_y == 0 || st.max_x + 1 >= rw || st.max_y + 1 >= rh;
        let is_long = (cw as f32 >= 0.65 * rw as f32) || (ch as f32 >= 0.65 * rh as f32);
        let aspect = (cw as f32 / ch.max(1) as f32).max(ch as f32 / cw.max(1) as f32);
        let is_thin_line = aspect >= 12.0 && (cw as f32 >= 0.55 * bw as f32 || ch as f32 >= 0.55 * bh as f32);
        let is_large = st.area as f32 > 0.35 * (rw * rh) as f32;

        let out_l = rx0.saturating_sub(st.min_x);
        let out_r = (st.max_x + 1).saturating_sub(rx1);
        let out_t = ry0.saturating_sub(st.min_y);
        let out_b = (st.max_y + 1).saturating_sub(ry1);
        let max_outside = out_l.max(out_r).max(out_t).max(out_b);
        let center_x = st.min_x as f32 + cw as f32 * 0.5;
        let center_y = st.min_y as f32 + ch as f32 * 0.5;
        let center_outside = center_x < rx0 as f32 - 3.0
            || center_x > rx1 as f32 + 3.0
            || center_y < ry0 as f32 - 3.0
            || center_y > ry1 as f32 + 3.0;
        let extends_outside = max_outside >= 10
            || (max_outside >= 4
                && (cw as f32 >= 0.45 * rw as f32
                    || ch as f32 >= 0.45 * rh as f32
                    || cw.max(ch) as f32 >= (0.40 * min_box_dim).max(28.0)
                    || center_outside));

        if touches_outer || is_long || is_thin_line || is_large || extends_outside {
            structural[k] = true;
        }
    }

    let struct_mask: Vec<u8> = labels
        .iter()
        .map(|&l| if l > 0 && structural[l as usize] { 255 } else { 0 })
        .collect();

    let safe_interior = enclosed_bubble_interior(&gray, rw, rh, rx0, ry0, rx1, ry1, thresh);

    let (safe_local, struct_buf) = if let Some(ref si) = safe_interior {
        let wall_struct: Vec<u8> = struct_mask
            .iter()
            .zip(si.iter())
            .map(|(&s, &i)| if s > 0 && i == 0 { 255 } else { 0 })
            .collect();
        let sbuf = morph_box_dilate(&wall_struct, rw, rh, 2);
        let mut safe = vec![255u8; rw * rh];
        for idx in 0..(rw * rh) {
            if sbuf[idx] > 0 || wall_struct[idx] > 0 {
                safe[idx] = 0;
            }
            if si[idx] > 0 && wall_struct[idx] == 0 && sbuf[idx] == 0 {
                safe[idx] = 255;
            }
        }
        (safe, sbuf)
    } else {
        let sbuf = morph_box_dilate(&struct_mask, rw, rh, 2);
        let mut safe = vec![255u8; rw * rh];
        for idx in 0..(rw * rh) {
            if sbuf[idx] > 0 || struct_mask[idx] > 0 {
                safe[idx] = 0;
            }
        }
        (safe, sbuf)
    };

    // Zero outer 1px border of safe_local
    let mut safe_local = safe_local;
    for x in 0..rw {
        safe_local[x] = 0;
        safe_local[(rh - 1) * rw + x] = 0;
    }
    for y in 0..rh {
        safe_local[y * rw] = 0;
        safe_local[y * rw + (rw - 1)] = 0;
    }

    // Build rounded box mask matching text selection geometry
    let rad = if bw.min(bh) >= 16 {
        ((bw.min(bh) as f32 * 0.08).round() as usize).clamp(1, 6)
    } else {
        0
    };
    let mut box_mask = vec![0u8; rw * rh];
    for y in ry0..ry1 {
        let row = y * rw;
        for x in rx0..rx1 {
            let mut inside = true;
            if rad >= 2 && bw >= 2 * rad + 2 && bh >= 2 * rad + 2 {
                let lx = x - rx0;
                let ly = y - ry0;
                let dx = if lx < rad {
                    rad - lx
                } else if lx >= bw - rad {
                    lx - (bw - rad - 1)
                } else {
                    0
                };
                let dy = if ly < rad {
                    rad - ly
                } else if ly >= bh - rad {
                    ly - (bh - rad - 1)
                } else {
                    0
                };
                if dx > 0 && dy > 0 && dx * dx + dy * dy > rad * rad {
                    inside = false;
                }
            }
            if inside {
                box_mask[row + x] = 255;
            }
        }
    }

    // Collect isolated non-structural glyph pixels inside box_mask (plus detached glyphs inside enclosed bubble)
    let mut glyphs = vec![0u8; rw * rh];
    let mut any_glyph = false;
    for y in ry0..ry1 {
        let row = y * rw;
        for x in rx0..rx1 {
            let idx = row + x;
            let in_eff_box = box_mask[idx] > 0
                || safe_interior.as_ref().map(|si| si[idx] > 0).unwrap_or(false);
            if !in_eff_box {
                continue;
            }
            let l = labels[idx];
            let is_non_struct = l > 0 && !structural[l as usize];
            let is_detached_inside = safe_interior
                .as_ref()
                .map(|si| ink[idx] > 0 && si[idx] > 0)
                .unwrap_or(false);
            let allowed = if safe_interior.is_some() {
                struct_buf[idx] == 0
                    || safe_interior.as_ref().map(|si| si[idx] > 0 && struct_buf[idx] == 0).unwrap_or(false)
            } else {
                struct_buf[idx] == 0
            };
            if (is_non_struct || is_detached_inside) && allowed {
                glyphs[idx] = 255;
                any_glyph = true;
            }
        }
    }

    // Dilate glyph strokes by 2px so anti-aliased letter fringes are cleanly covered, then clamp to safe_local & box
    let local_mask = if any_glyph {
        let dil = morph_box_dilate(&glyphs, rw, rh, 2);
        let mut out = vec![0u8; rw * rh];
        for y in ry0..ry1 {
            let row = y * rw;
            for x in rx0..rx1 {
                let idx = row + x;
                let in_eff_box = box_mask[idx] > 0
                    || safe_interior.as_ref().map(|si| si[idx] > 0).unwrap_or(false);
                if dil[idx] > 0 && safe_local[idx] > 0 && in_eff_box {
                    out[idx] = 255;
                }
            }
        }
        out
    } else {
        vec![0u8; rw * rh]
    };

    // Map local padded ROI back into full-page masks
    for ly in 0..rh {
        let row = ly * rw;
        let gy = (y0 + ly) as u32;
        for lx in 0..rw {
            let idx = row + lx;
            let gx = (x0 + lx) as u32;
            if safe_local[idx] > 0 && lx >= rx0 && lx < rx1 && ly >= ry0 && ly < ry1 {
                safe_mask.put_pixel(gx, gy, Luma([255]));
            }
            if local_mask[idx] > 0 {
                full_mask.put_pixel(gx, gy, Luma([255]));
            }
        }
    }

    // Distinguish a genuinely enclosed white speech bubble from free text with a white outline
    // halo straddling white margin + screentone artwork.
    let truly_enclosed_bubble = if let Some(ref si) = safe_interior {
        let mut touches_top = false;
        let mut touches_bot = false;
        let mut touches_left = false;
        let mut touches_right = false;
        for x in 0..rw {
            if si[x] > 0 {
                touches_top = true;
            }
            if si[(rh - 1) * rw + x] > 0 {
                touches_bot = true;
            }
        }
        for y in 0..rh {
            if si[y * rw] > 0 {
                touches_left = true;
            }
            if si[y * rw + (rw - 1)] > 0 {
                touches_right = true;
            }
        }
        let open_edges = usize::from(touches_top)
            + usize::from(touches_bot)
            + usize::from(touches_left)
            + usize::from(touches_right);
        let screentone_frac = screentone_cnt as f32 / (bw * bh).max(1) as f32;
        open_edges <= 1 && screentone_frac < 0.18
    } else {
        false
    };

    (full_mask, safe_mask, truly_enclosed_bubble)
}

/// Sample surrounding unmasked light pixels (filtered to exclude dark border lineart)
/// and decide whether the background is uniform light paper (Solid Fill) or textured/dark (LaMa ONNX).
pub(crate) fn analyze_background_ring(
    working: &RgbImage,
    mask: &GrayImage,
    safe: Option<&GrayImage>,
) -> ([u8; 3], bool) {
    let (w, h) = working.dimensions();
    let (wu, hu) = (w as usize, h as usize);
    let m_raw = mask.as_raw();

    // Tight bbox of mask so we never scan or dilate the entire 1.8MP page per bubble (~50x faster!)
    let (mut bx0, mut by0, mut bx1, mut by1) = (wu, hu, 0usize, 0usize);
    for y in 0..hu {
        let row = y * wu;
        for x in 0..wu {
            if m_raw[row + x] > 0 {
                if x < bx0 { bx0 = x; }
                if x + 1 > bx1 { bx1 = x + 1; }
                if y < by0 { by0 = y; }
                if y + 1 > by1 { by1 = y + 1; }
            }
        }
    }
    if bx1 <= bx0 || by1 <= by0 {
        return ([255, 255, 255], true);
    }

    // Use tight 3px immediate ring around masked glyphs (avoids hitting bubble walls or character lines 6-7px away)
    let ring_r = 3usize;
    let x0 = bx0.saturating_sub(ring_r + 1);
    let y0 = by0.saturating_sub(ring_r + 1);
    let x1 = (bx1 + ring_r + 1).min(wu);
    let y1 = (by1 + ring_r + 1).min(hu);
    let rw = x1 - x0;
    let rh = y1 - y0;

    let mut local_m = vec![0u8; rw * rh];
    for ly in 0..rh {
        let g_row = (y0 + ly) * wu;
        let l_row = ly * rw;
        for lx in 0..rw {
            if m_raw[g_row + x0 + lx] > 0 {
                local_m[l_row + lx] = 255;
            }
        }
    }
    let dilated = morph_box_dilate(&local_m, rw, rh, ring_r);

    let mut total_vicinity = 0usize;
    let mut rs = Vec::new();
    let mut gs = Vec::new();
    let mut bs = Vec::new();
    let mut bright_rs = Vec::new();
    let mut bright_gs = Vec::new();
    let mut bright_bs = Vec::new();
    let mut bright_lumas = Vec::new();

    for ly in 0..rh {
        let gy = (y0 + ly) as u32;
        let l_row = ly * rw;
        for lx in 0..rw {
            let idx = l_row + lx;
            if dilated[idx] > 0 && local_m[idx] == 0 {
                let gx = (x0 + lx) as u32;
                if let Some(sf) = safe {
                    if sf.get_pixel(gx, gy).0[0] == 0 {
                        continue;
                    }
                }
                total_vicinity += 1;
                let p = working.get_pixel(gx, gy).0;
                let luma = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) as u8;
                if luma >= 160 {
                    rs.push(p[0]);
                    gs.push(p[1]);
                    bs.push(p[2]);
                    if p[0] >= 180 && p[1] >= 180 && p[2] >= 180 {
                        bright_rs.push(p[0]);
                        bright_gs.push(p[1]);
                        bright_bs.push(p[2]);
                        bright_lumas.push(luma);
                    }
                }
            }
        }
    }
    if rs.is_empty() {
        return ([255, 255, 255], false);
    }

    let light_fraction = rs.len() as f32 / total_vicinity.max(1) as f32;
    let (mut sr, mut sg, mut sb) = if !bright_rs.is_empty() {
        (bright_rs, bright_gs, bright_bs)
    } else {
        (rs.clone(), gs.clone(), bs.clone())
    };
    sr.sort_unstable();
    sg.sort_unstable();
    sb.sort_unstable();
    let mid = sr.len() / 2;
    let mut med = [sr[mid], sg[mid], sb[mid]];

    let med_bright = if !bright_lumas.is_empty() {
        bright_lumas.sort_unstable();
        bright_lumas[bright_lumas.len() / 2] as f32
    } else {
        0.0
    };
    let spread = if sr.len() >= 5 {
        let p5 = sr.len() * 5 / 100;
        let p95 = (sr.len() * 95 / 100).min(sr.len() - 1);
        let dr = sr[p95].saturating_sub(sr[p5]);
        let dg = sg[p95].saturating_sub(sg[p5]);
        let db = sb[p95].saturating_sub(sb[p5]);
        dr.max(dg).max(db) as f32
    } else {
        0.0
    };

    let bright_ratio = bright_lumas.len() as f32 / rs.len().max(1) as f32;
    // Allow slightly lower light_fraction (0.65) when background is clearly bright white paper
    // (med_bright >= 235) crossed only by thin 1-2px rain/outline strokes rather than screentone.
    let is_uniform_solid = bright_lumas.len() >= 12
        && spread <= 60.0
        && ((light_fraction >= 0.78 && (med_bright >= 210.0 || bright_ratio >= 0.65))
            || (light_fraction >= 0.62 && med_bright >= 235.0));

    if med[0] >= 246 && med[1] >= 246 && med[2] >= 246 {
        med = [255, 255, 255];
    }
    (med, is_uniform_solid)
}

/// Pure-Rust 1:1 port of YuchiClean's `prepare_lama_text_mask`:
/// builds an ink + white-halo dilation mask for textured/illustrated areas processed by LaMa ONNX.
pub(crate) fn prepare_lama_text_mask(
    working: &RgbImage,
    rect: [i32; 4],
    safe: Option<&GrayImage>,
) -> GrayImage {
    let (img_w, img_h) = working.dimensions();
    let mut full = GrayImage::new(img_w, img_h);

    let x0 = rect[0].max(0) as usize;
    let y0 = rect[1].max(0) as usize;
    let x1 = ((rect[0] + rect[2]).max(0) as usize).min(img_w as usize);
    let y1 = ((rect[1] + rect[3]).max(0) as usize).min(img_h as usize);
    if x1 <= x0 || y1 <= y0 {
        return full;
    }
    let w = x1 - x0;
    let h = y1 - y0;

    let mut inner = Vec::with_capacity(w * h);
    let mut hist = [0u64; 256];
    let mut has_dark = false;
    let mut tone_cnt = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let p = working.get_pixel(x as u32, y as u32).0;
            let g = ((0.299 * p[0] as f32) + (0.587 * p[1] as f32) + (0.114 * p[2] as f32))
                .round()
                .clamp(0.0, 255.0) as u8;
            hist[g as usize] += 1;
            if g < 140 {
                has_dark = true;
            }
            if (175..=240).contains(&g) {
                tone_cnt += 1;
            }
            inner.push(g);
        }
    }

    let total = (w * h) as f64;
    let sum_all: f64 = hist.iter().enumerate().map(|(i, &c)| i as f64 * c as f64).sum();
    let (mut sum_b, mut w_b, mut max_var, mut best_t) = (0.0f64, 0.0f64, -1.0f64, 145u8);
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
    let mut thresh = best_t.clamp(50, 195);
    if has_dark && (tone_cnt as f32 / (w * h).max(1) as f32) >= 0.35 {
        thresh = thresh.min(165);
    }

    let ink: Vec<u8> = inner.iter().map(|&g| if g <= thresh { 255 } else { 0 }).collect();
    if !ink.iter().any(|&v| v > 0) {
        return full;
    }

    let mut local = morph_box_dilate(&ink, w, h, 4);

    // Detect bright white stroke outlines hugging dark SFX lettering over halftone/art
    let mut ring_vals = Vec::new();
    let rx0 = x0.saturating_sub(12);
    let ry0 = y0.saturating_sub(12);
    let rx1 = (x1 + 12).min(img_w as usize);
    let ry1 = (y1 + 12).min(img_h as usize);
    for y in ry0..ry1 {
        for x in rx0..rx1 {
            if x >= x0 && x < x1 && y >= y0 && y < y1 {
                continue;
            }
            let p = working.get_pixel(x as u32, y as u32).0;
            let g = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) as u8;
            ring_vals.push(g);
        }
    }
    let outer_med = if !ring_vals.is_empty() {
        ring_vals.sort_unstable();
        ring_vals[ring_vals.len() / 2] as f32
    } else {
        255.0
    };
    if outer_med < 238.0 {
        let near_ink = morph_box_dilate(&ink, w, h, 9);
        let white_halo: Vec<u8> = inner
            .iter()
            .zip(near_ink.iter())
            .map(|(&g, &n)| if g >= 242 && n > 0 { 255 } else { 0 })
            .collect();
        if white_halo.iter().any(|&v| v > 0) {
            let halo_dil = morph_box_dilate(&white_halo, w, h, 2);
            for (dst, &src) in local.iter_mut().zip(halo_dil.iter()) {
                if src > 0 {
                    *dst = 255;
                }
            }
        }
    }

    for ly in 0..h {
        let row = ly * w;
        let gy = (y0 + ly) as u32;
        for lx in 0..w {
            if local[row + lx] > 0 {
                let gx = (x0 + lx) as u32;
                if let Some(sf) = safe {
                    if sf.get_pixel(gx, gy).0[0] == 0 {
                        continue;
                    }
                }
                full.put_pixel(gx, gy, Luma([255]));
            }
        }
    }
    full
}

pub(crate) fn apply_solid_fill(working: &mut RgbImage, mask: &GrayImage, color: [u8; 3]) -> usize {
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
    if page.composition.artwork_locked {
        return api_error(StatusCode::CONFLICT, "Unlock the working artwork before creating a clean preview.");
    }
    let Some(bubble) = page.bubbles.iter().find(|b| b.id == id) else {
        return api_error(StatusCode::NOT_FOUND, "Kandidat tidak ditemukan.");
    };
    let (mask, safe, enclosed) = build_rect_text_mask_with_info(&page.working, bubble.rect);
    let prev = PreviewState {
        id: uuid::Uuid::new_v4().simple().to_string(),
        page_id: page.id.clone(),
        revision: page.revision,
        mask,
        safe,
        bubble_id: Some(id.clone()),
        bubble_ids: vec![id],
        text_region_id: None,
        analysis: json!({
            "strategy": "rust_enclosed_bubble_mask",
            "enclosedBubble": enclosed,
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
    if page.composition.artwork_locked {
        return api_error(StatusCode::CONFLICT, "Unlock the working artwork before creating a clean preview.");
    }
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
        page_id: page.id.clone(),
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
    if page.composition.artwork_locked {
        return api_error(StatusCode::CONFLICT, "Unlock the working artwork before creating a clean preview.");
    }
    let (mask, safe) = build_rect_text_mask(&page.working, payload.rect);
    let prev = PreviewState {
        id: uuid::Uuid::new_v4().simple().to_string(),
        page_id: page.id.clone(),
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

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TextRegionPreviewPayload {
    #[serde(default)]
    page_id: Option<String>,
}

pub(crate) async fn preview_text_region(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    payload: Option<Json<TextRegionPreviewPayload>>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let mut guard = st.store.write().unwrap();
    let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
        return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
    };
    if let Some(Json(ref p)) = payload {
        if let Some(ref pid) = p.page_id {
            if pid != &page.id {
                return api_error(StatusCode::CONFLICT, "Page changed before preview could be created.");
            }
        }
    }
    if page.composition.artwork_locked {
        return api_error(StatusCode::CONFLICT, "Unlock the working artwork before creating a clean preview.");
    }
    let Some(tr) = page.text_regions.iter().find(|r| r.id == id) else {
        return api_error(StatusCode::NOT_FOUND, "Text region not found.");
    };
    let (mask, safe) = build_rect_text_mask(&page.working, tr.rect);
    let prev = PreviewState {
        id: uuid::Uuid::new_v4().simple().to_string(),
        page_id: page.id.clone(),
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
    let Some((page_id, rev)) = guard
        .chapter
        .as_ref()
        .and_then(|c| c.active_page())
        .map(|p| (p.id.clone(), p.revision))
    else {
        return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
    };
    let Some(ref mut prev) = guard.preview else {
        return api_error(StatusCode::CONFLICT, "Preview mask sudah tidak berlaku.");
    };
    if prev.id != payload.preview_id || prev.page_id != page_id || prev.revision != rev {
        return api_error(StatusCode::CONFLICT, "Preview mask sudah tidak berlaku.");
    }
    if payload.mode == "add" && prev.text_region_id.is_some() {
        return api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Mask brush add is restricted for text-region previews; use erase or Spot Brush.",
        );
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
        if s > 0 && (payload.mode == "erase" || safe > 0) {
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
    #[serde(default)]
    dilation: Option<u32>,
    #[serde(default, alias = "auto_white_halo")]
    auto_white_halo: Option<bool>,
    #[serde(default)]
    #[allow(dead_code)]
    radius: Option<f32>,
    #[serde(default)]
    #[allow(dead_code)]
    context_padding: Option<u32>,
}

pub(crate) async fn clean_confirm(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<CleanConfirmPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let (
        working_clone,
        mask_clone,
        safe_clone,
        bubble_ids,
        requested_method,
        page_id_snap,
        touches_textured_art,
    ) = {
        let guard = st.store.read().unwrap();
        let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        if page.composition.artwork_locked {
            return api_error(StatusCode::CONFLICT, "Unlock the working artwork before cleaning.");
        }
        let Some(ref prev) = guard.preview else {
            return api_error(StatusCode::CONFLICT, "Preview mask sudah tidak berlaku.");
        };
        if let Some(ref pid) = payload.preview_id {
            if pid != &prev.id {
                return api_error(StatusCode::CONFLICT, "Preview mask sudah tidak berlaku.");
            }
        }
        if prev.page_id != page.id || prev.revision != page.revision || prev.mask.dimensions() != page.working.dimensions() {
            return api_error(StatusCode::CONFLICT, "Preview mask sudah tidak berlaku.");
        }
        let enclosed_bubble = prev
            .analysis
            .get("enclosedBubble")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let wh = expand_mask_for_white_halo(
            &page.working,
            &prev.mask,
            Some(&prev.safe),
            enclosed_bubble,
            WhiteHaloConfig {
                auto_white_halo: payload.auto_white_halo.unwrap_or(true),
                extra_expand: payload.dilation.unwrap_or(0).min(12),
            },
        );
        (
            page.working.clone(),
            wh.mask,
            prev.safe.clone(),
            prev.bubble_ids.clone(),
            payload.method.unwrap_or_else(|| "auto".to_string()),
            page.id.clone(),
            wh.touches_textured_art,
        )
    };

    let masked_pixels = count_nonzero(&mask_clone);
    if masked_pixels == 0 {
        return api_error(StatusCode::UNPROCESSABLE_ENTITY, "Mask kosong; pilih teks atau balon dulu.");
    }

    let mask_for_worker = mask_clone.clone();
    let cleaned = tokio::task::spawn_blocking(move || -> Result<(RgbImage, String, usize), String> {
        let mut out_img = working_clone;
        let (med_color, is_solid) =
            analyze_background_ring(&out_img, &mask_for_worker, Some(&safe_clone));
        let method_low = requested_method.trim().to_ascii_lowercase();
        let is_auto = method_low.is_empty() || method_low.starts_with("auto");
        let is_white = method_low.contains("white") || method_low.contains("solid");
        let effective_solid = is_solid && !touches_textured_art;
        let use_solid = is_white
            || (is_auto && effective_solid)
            || (method_low.contains("telea") && effective_solid);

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
        if let Some(page) = guard
            .chapter
            .as_mut()
            .and_then(|c| c.pages.get_mut(&page_id_snap))
        {
            page.push_undo();
            page.working = new_working;
            page.thumbnail = crate::server::state::encode_thumbnail_data_url(&page.working);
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
        "state": st.public_state(false, true, false),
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

fn sample_ring_any_brightness(working: &RgbImage, mask: &GrayImage) -> [u8; 3] {
    let dilated = dilate_mask(mask, 6);
    let (w, h) = working.dimensions();
    let (mut rs, mut gs, mut bs) = (Vec::new(), Vec::new(), Vec::new());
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
        return [255, 255, 255];
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = rs.len() / 2;
    [rs[mid], gs[mid], bs[mid]]
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DirectHealingPayload {
    #[serde(default)]
    page_id: Option<String>,
    mode: String,
    #[serde(default = "default_heal_radius")]
    radius: u32,
    points: Vec<[i32; 2]>,
    #[serde(default = "default_white")]
    color: [u8; 3],
    #[serde(default = "default_true")]
    auto_sample: bool,
    #[serde(default)]
    protect_border: bool,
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
        guard.preview = None;
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        if let Some(ref pid) = payload.page_id {
            if pid != &page.id {
                return api_error(StatusCode::CONFLICT, "Page changed before brush stroke could be applied.");
            }
        }
        if page.composition.artwork_locked {
            return api_error(StatusCode::CONFLICT, "Unlock the working artwork to paint or restore pixels.");
        }
        let (w, h) = page.working.dimensions();
        let mut stroke = rasterize_stroke(w, h, &payload.points, payload.radius);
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
                let raw_med = sample_ring_any_brightness(&page.working, &stroke);
                let ring_luma = (0.299 * raw_med[0] as f32
                    + 0.587 * raw_med[1] as f32
                    + 0.114 * raw_med[2] as f32) as u8;
                let fill = if payload.auto_sample {
                    if ring_luma < 90 {
                        raw_med
                    } else {
                        analyze_background_ring(&page.working, &stroke, None).0
                    }
                } else {
                    payload.color
                };
                // Protect dark bubble outlines when protectBorder is enabled on light bubbles
                if payload.protect_border && ring_luma >= 140 {
                    for y in 0..h {
                        for x in 0..w {
                            if stroke.get_pixel(x, y).0[0] > 0 {
                                let p = page.working.get_pixel(x, y).0;
                                let g = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) as u8;
                                if g < 55 {
                                    // Preserve solid structural border edges if adjacent pixels outside stroke are also dark
                                    let mut dark_neighbors = 0u8;
                                    for dy in [-2i32, 2] {
                                        for dx in [-2i32, 2] {
                                            let nx = (x as i32 + dx).clamp(0, w as i32 - 1) as u32;
                                            let ny = (y as i32 + dy).clamp(0, h as i32 - 1) as u32;
                                            if stroke.get_pixel(nx, ny).0[0] == 0 {
                                                let np = page.working.get_pixel(nx, ny).0;
                                                let ng = (0.299 * np[0] as f32 + 0.587 * np[1] as f32 + 0.114 * np[2] as f32) as u8;
                                                if ng < 65 {
                                                    dark_neighbors += 1;
                                                }
                                            }
                                        }
                                    }
                                    if dark_neighbors >= 2 {
                                        stroke.put_pixel(x, y, Luma([0]));
                                    }
                                }
                            }
                        }
                    }
                }
                apply_solid_fill(&mut page.working, &stroke, fill);
            }
            _ => {
                // "paint"
                apply_solid_fill(&mut page.working, &stroke, payload.color);
            }
        }
        page.thumbnail = crate::server::state::encode_thumbnail_data_url(&page.working);
        page.revision += 1;
        page.dirty = true;
        count
    };
    Json(json!({
        "state": st.public_state(false, true, false),
        "changedPixels": affected,
        "affectedPixels": affected
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HealingPreviewPayload {
    #[serde(default)]
    page_id: Option<String>,
    #[serde(default)]
    rect: Option<[i32; 4]>,
    #[serde(default)]
    bubble_id: Option<String>,
    #[serde(default)]
    points: Option<Vec<[i32; 2]>>,
    #[serde(default = "default_heal_radius")]
    radius: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HealingStrokeItem {
    points: Vec<[i32; 2]>,
    #[serde(default = "default_heal_radius")]
    radius: u32,
    #[serde(default)]
    mode: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HealingRoiPayload {
    #[serde(default)]
    page_id: Option<String>,
    #[serde(default)]
    rect: Option<[i32; 4]>,
    #[serde(default)]
    points: Option<Vec<[i32; 2]>>,
    #[serde(default)]
    strokes: Option<Vec<HealingStrokeItem>>,
    #[serde(default = "default_heal_radius")]
    radius: u32,
    #[serde(default)]
    dilation: Option<u32>,
    #[serde(default, alias = "auto_white_halo")]
    auto_white_halo: Option<bool>,
    #[serde(default)]
    #[allow(dead_code)]
    context_padding: Option<u32>,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    engine: Option<String>,
}

pub(crate) async fn healing_preview(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<HealingPreviewPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let mut guard = st.store.write().unwrap();
    let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
        return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
    };
    if let Some(ref pid) = payload.page_id {
        if pid != &page.id {
            return api_error(StatusCode::CONFLICT, "Page changed before healing preview could be created.");
        }
    }
    if page.composition.artwork_locked {
        return api_error(StatusCode::CONFLICT, "Unlock the working artwork before healing.");
    }
    let (w, h) = page.working.dimensions();

    let (mask, safe) = if let Some(ref pts) = payload.points {
        let stroke = rasterize_stroke(w, h, pts, payload.radius);
        (stroke, GrayImage::from_pixel(w, h, Luma([255])))
    } else if let Some(rect) = payload.rect {
        let mut s = GrayImage::new(w, h);
        let x0 = rect[0].max(0) as u32;
        let y0 = rect[1].max(0) as u32;
        let x1 = ((rect[0] + rect[2]).max(0) as u32).min(w);
        let y1 = ((rect[1] + rect[3]).max(0) as u32).min(h);
        for y in y0..y1 {
            for x in x0..x1 {
                s.put_pixel(x, y, Luma([255]));
            }
        }
        (GrayImage::new(w, h), s)
    } else if let Some(ref bid) = payload.bubble_id {
        let Some(b) = page.bubbles.iter().find(|b| &b.id == bid) else {
            return api_error(StatusCode::NOT_FOUND, "Kandidat tidak ditemukan.");
        };
        let (_m, s) = build_rect_text_mask(&page.working, b.rect);
        (GrayImage::new(w, h), s)
    } else {
        (GrayImage::new(w, h), GrayImage::from_pixel(w, h, Luma([255])))
    };

    let prev = PreviewState {
        id: uuid::Uuid::new_v4().simple().to_string(),
        page_id: page.id.clone(),
        revision: page.revision,
        mask,
        safe,
        bubble_id: payload.bubble_id,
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
    let (working_clone, mask, page_id_snap, roi_rect, requested_method) = {
        let guard = st.store.read().unwrap();
        let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        if let Some(ref pid) = payload.page_id {
            if pid != &page.id {
                return api_error(StatusCode::CONFLICT, "Page changed before healing could run.");
            }
        }
        if page.composition.artwork_locked {
            return api_error(StatusCode::CONFLICT, "Unlock the working artwork before healing.");
        }
        let (w, h) = page.working.dimensions();
        let mut mask = GrayImage::new(w, h);
        let mut rect_safe: Option<GrayImage> = None;
        let mut enclosed_bubble = false;

        if let Some(ref strokes) = payload.strokes {
            for s in strokes {
                let rad = s.radius.max(1);
                let raster = rasterize_stroke(w, h, &s.points, rad);
                let is_erase = s.mode.as_deref() == Some("erase");
                for (dst, &src) in mask.as_mut().iter_mut().zip(raster.as_raw().iter()) {
                    if src > 0 {
                        *dst = if is_erase { 0 } else { 255 };
                    }
                }
            }
        } else if let Some(ref pts) = payload.points {
            mask = rasterize_stroke(w, h, pts, payload.radius);
        } else if let Some(rect) = payload.rect {
            let (m, s, enc) = build_rect_text_mask_with_info(&page.working, rect);
            if count_nonzero(&m) > 0 {
                mask = m;
                rect_safe = Some(s);
                enclosed_bubble = enc;
            } else {
                // Explicit user ROI box healing on non-text artwork/SFX
                let x0 = rect[0].max(0) as u32;
                let y0 = rect[1].max(0) as u32;
                let x1 = ((rect[0] + rect[2]).max(0) as u32).min(w);
                let y1 = ((rect[1] + rect[3]).max(0) as u32).min(h);
                for y in y0..y1 {
                    for x in x0..x1 {
                        mask.put_pixel(x, y, Luma([255]));
                    }
                }
            }
        }

        let method = payload
            .engine
            .or(payload.method)
            .unwrap_or_else(|| "lama".to_string());
        let m_low = method.to_ascii_lowercase();
        let extra_expand = payload.dilation.unwrap_or(0).min(12);
        if m_low == "white" || m_low == "solid" {
            if extra_expand > 0 {
                mask = dilate_mask(&mask, extra_expand);
            }
        } else {
            let wh = expand_mask_for_white_halo(
                &page.working,
                &mask,
                rect_safe.as_ref(),
                enclosed_bubble,
                WhiteHaloConfig {
                    auto_white_halo: payload.auto_white_halo.unwrap_or(true),
                    extra_expand,
                },
            );
            mask = wh.mask;
        }

        if count_nonzero(&mask) == 0 {
            return api_error(StatusCode::UNPROCESSABLE_ENTITY, "Healing mask kosong; gambar goresan atau pilih area dulu.");
        }

        // Compute tight ROI bounding box
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0u32, 0u32);
        for y in 0..h {
            for x in 0..w {
                if mask.get_pixel(x, y).0[0] > 0 {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        let roi = [
            min_x as i32,
            min_y as i32,
            (max_x.saturating_sub(min_x) + 1) as i32,
            (max_y.saturating_sub(min_y) + 1) as i32,
        ];
        (page.working.clone(), mask, page.id.clone(), roi, method)
    };

    let mask_for_worker = mask.clone();
    let healed = tokio::task::spawn_blocking(move || -> Result<(RgbImage, String, usize, String), String> {
        let m_low = requested_method.to_ascii_lowercase();
        if m_low == "white" || m_low == "solid" {
            let mut out = working_clone;
            let (med, _) = analyze_background_ring(&out, &mask_for_worker, None);
            let changed = apply_solid_fill(&mut out, &mask_for_worker, med);
            return Ok((out, "solid_fill_rust".to_string(), changed, "Solid paper fill".to_string()));
        }
        match inpaint_lama(&working_clone, &mask_for_worker) {
            Ok((inpainted, changed)) => Ok((
                inpainted,
                "lama_onnx_rust".to_string(),
                changed,
                "Inpainted with local LaMa ONNX".to_string(),
            )),
            Err(err) => {
                // Safe fallback to ring median fill if LaMa model unavailable
                let mut out = working_clone;
                let med = sample_ring_any_brightness(&out, &mask_for_worker);
                let changed = apply_solid_fill(&mut out, &mask_for_worker, med);
                Ok((out, "solid_fallback".to_string(), changed, format!("LaMa fallback ({err})")))
            }
        }
    })
    .await;

    let (new_working, used_method, changed, reason) = match healed {
        Ok(Ok(res)) => res,
        Ok(Err(e)) => return api_error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Healing worker failed: {e}")),
    };

    {
        let mut guard = st.store.write().unwrap();
        guard.preview = None;
        if let Some(page) = guard
            .chapter
            .as_mut()
            .and_then(|c| c.pages.get_mut(&page_id_snap))
        {
            page.push_undo();
            page.working = new_working;
            page.thumbnail = crate::server::state::encode_thumbnail_data_url(&page.working);
            for (dst, &src) in page.mask.as_mut().iter_mut().zip(mask.as_raw().iter()) {
                if src > 0 {
                    *dst = 255;
                }
            }
            page.revision += 1;
            page.dirty = true;
        }
    }

    Json(json!({
        "state": st.public_state(false, true, false),
        "result": {
            "method": used_method,
            "changedPixels": changed,
            "reason": reason,
            "roi": roi_rect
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
