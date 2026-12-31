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

    // Screentone guard + polarity check (supports white/light text on black/dark panels & black bubbles)
    let mut has_dark_ink = false;
    let mut screentone_cnt = 0usize;
    let mut inner_min = 255u8;
    let mut inner_max = 0u8;
    let mut inner_dark_cnt = 0usize;
    let mut inner_dark_130_cnt = 0usize;
    let mut inner_midtone_cnt = 0usize;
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
            if g < 95 {
                inner_dark_cnt += 1;
            }
            if g < 130 {
                inner_dark_130_cnt += 1;
            }
            if (85..=165).contains(&g) {
                inner_midtone_cnt += 1;
            }
            if (175..=240).contains(&g) {
                screentone_cnt += 1;
            }
        }
    }
    // If inner region is already uniform/clean (solid light paper OR solid dark panel), do not invent any mask!
    if inner_max.saturating_sub(inner_min) < 24 && (inner_min >= 185 || inner_max <= 70) {
        for y in by0..by1 {
            for x in bx0..bx1 {
                safe_mask.put_pixel(x as u32, y as u32, Luma([255]));
            }
        }
        return (full_mask, safe_mask, false);
    }

    // Measure immediate outer ring (1..=5px outside box) and inner core to detect light text on dark backgrounds
    let r_pad = 5usize;
    let ox0 = rx0.saturating_sub(r_pad);
    let oy0 = ry0.saturating_sub(r_pad);
    let ox1 = (rx1 + r_pad).min(rw);
    let oy1 = (ry1 + r_pad).min(rh);
    let mut ring_total = 0usize;
    let mut ring_dark = 0usize;
    let mut ring_dark_130 = 0usize;
    let mut ring_sum = 0u64;
    for y in oy0..oy1 {
        let row = y * rw;
        for x in ox0..ox1 {
            if x >= rx0 && x < rx1 && y >= ry0 && y < ry1 {
                continue;
            }
            let g = gray[row + x];
            ring_total += 1;
            ring_sum += g as u64;
            if g < 95 {
                ring_dark += 1;
            }
            if g < 130 {
                ring_dark_130 += 1;
            }
        }
    }
    let inset_x = if bw >= 12 { (bw as f32 * 0.15) as usize } else { 0 };
    let inset_y = if bh >= 12 { (bh as f32 * 0.15) as usize } else { 0 };
    let mut core_total = 0usize;
    let mut core_dark = 0usize;
    let mut core_bright = 0usize;
    for y in (ry0 + inset_y)..(ry1.saturating_sub(inset_y).max(ry0 + inset_y + 1).min(ry1)) {
        let row = y * rw;
        for x in (rx0 + inset_x)..(rx1.saturating_sub(inset_x).max(rx0 + inset_x + 1).min(rx1)) {
            core_total += 1;
            let g = gray[row + x];
            if g < 85 {
                core_dark += 1;
            }
            if g >= 175 {
                core_bright += 1;
            }
        }
    }
    let inner_area = (bw * bh).max(1) as f32;
    let inner_dark_frac = inner_dark_cnt as f32 / inner_area;
    let inner_dark_130_frac = inner_dark_130_cnt as f32 / inner_area;
    let outer_ring_dark_frac = if ring_total > 0 {
        ring_dark as f32 / ring_total as f32
    } else {
        inner_dark_frac
    };
    let outer_ring_dark_130_frac = if ring_total > 0 {
        ring_dark_130 as f32 / ring_total as f32
    } else {
        inner_dark_130_frac
    };
    let outer_ring_mean = if ring_total > 0 {
        ring_sum as f32 / ring_total as f32
    } else {
        255.0
    };
    let core_dark_frac = core_dark as f32 / core_total.max(1) as f32;
    let core_bright_frac = core_bright as f32 / core_total.max(1) as f32;

    let is_inverted = (outer_ring_dark_frac >= 0.60
        && inner_dark_frac >= 0.45
        && inner_max >= 165
        && inner_max.saturating_sub(inner_min) >= 48)
        || (outer_ring_dark_130_frac >= 0.75
            && outer_ring_mean <= 105.0
            && inner_dark_130_frac >= 0.50
            && inner_max >= 190
            && inner_max.saturating_sub(inner_min) >= 80)
        || (core_dark_frac >= 0.62
            && core_bright_frac >= 0.015
            && core_bright_frac <= 0.42
            && inner_max >= 180
            && inner_max.saturating_sub(inner_min) >= 64);

    let (work_gray, work_thresh): (Vec<u8>, u8) = if is_inverted {
        let inv: Vec<u8> = gray.iter().map(|&g| 255u8.saturating_sub(g)).collect();
        // Midpoint Otsu on inverted ROI cleanly splits bright glyphs from dark/charcoal background
        let mut ihist = [0u64; 256];
        for &v in &inv {
            ihist[v as usize] += 1;
        }
        let itotal = inv.len() as f64;
        let isum_all: f64 = ihist.iter().enumerate().map(|(i, &c)| i as f64 * c as f64).sum();
        let (mut isum_b, mut iw_b, mut imax_var) = (0.0f64, 0.0f64, -1.0f64);
        let (mut first_t, mut last_t) = (127u8, 127u8);
        for (t, &c) in ihist.iter().enumerate() {
            iw_b += c as f64;
            if iw_b <= 0.0 {
                continue;
            }
            let iw_f = itotal - iw_b;
            if iw_f <= 0.0 {
                break;
            }
            isum_b += t as f64 * c as f64;
            let diff = (isum_b / iw_b) - ((isum_all - isum_b) / iw_f);
            let var = iw_b * iw_f * diff * diff;
            if var > imax_var + 1e-6 {
                imax_var = var;
                first_t = t as u8;
                last_t = t as u8;
            } else if (var - imax_var).abs() <= 1e-6 {
                last_t = t as u8;
            }
        }
        let mut inv_t = ((((first_t as u16) + (last_t as u16)) / 2) as u8).clamp(65, 185);
        // Dark-screentone guard: when dark mid-gray texture (85..=165) occupies >=25% of the box
        // alongside crisp bright white text, cap inverted threshold so dark halftone dots stay background!
        if inner_max >= 190 && (inner_midtone_cnt as f32 / inner_area) >= 0.25 {
            inv_t = inv_t.min(90);
        }
        (inv, inv_t)
    } else {
        if has_dark_ink && (screentone_cnt as f32 / (bw * bh).max(1) as f32) >= 0.35 {
            thresh = thresh.min(165);
        }
        (gray, thresh)
    };

    let ink: Vec<u8> = work_gray
        .iter()
        .map(|&g| if g <= work_thresh { 255 } else { 0 })
        .collect();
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

    let safe_interior = enclosed_bubble_interior(&work_gray, rw, rh, rx0, ry0, rx1, ry1, work_thresh);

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
    let mut dark_rs = Vec::new();
    let mut dark_gs = Vec::new();
    let mut dark_bs = Vec::new();
    let mut dark_lumas = Vec::new();
    let mut deep_dark_rs = Vec::new();
    let mut deep_dark_gs = Vec::new();
    let mut deep_dark_bs = Vec::new();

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
                } else if luma <= 95 {
                    dark_rs.push(p[0]);
                    dark_gs.push(p[1]);
                    dark_bs.push(p[2]);
                    dark_lumas.push(luma);
                    if p[0] <= 75 && p[1] <= 75 && p[2] <= 75 {
                        deep_dark_rs.push(p[0]);
                        deep_dark_gs.push(p[1]);
                        deep_dark_bs.push(p[2]);
                    }
                }
            }
        }
    }

    let light_fraction = rs.len() as f32 / total_vicinity.max(1) as f32;
    let dark_fraction = dark_rs.len() as f32 / total_vicinity.max(1) as f32;

    // Uniform dark/black background (e.g. white text on solid black panel, black gutter, or black speech bubble)
    if dark_fraction > light_fraction && dark_fraction >= 0.65 && dark_rs.len() >= 12 {
        let (mut dr, mut dg, mut db) = if deep_dark_rs.len() >= 12 {
            (deep_dark_rs, deep_dark_gs, deep_dark_bs)
        } else {
            (dark_rs, dark_gs, dark_bs)
        };
        dr.sort_unstable();
        dg.sort_unstable();
        db.sort_unstable();
        dark_lumas.sort_unstable();
        let mid = dr.len() / 2;
        let mut med = [dr[mid], dg[mid], db[mid]];
        let med_dark = dark_lumas[dark_lumas.len() / 2] as f32;
        let spread = if dr.len() >= 5 {
            let p5 = dr.len() * 5 / 100;
            let p95 = (dr.len() * 95 / 100).min(dr.len() - 1);
            let sr_d = dr[p95].saturating_sub(dr[p5]);
            let sg_d = dg[p95].saturating_sub(dg[p5]);
            let sb_d = db[p95].saturating_sub(db[p5]);
            sr_d.max(sg_d).max(sb_d) as f32
        } else {
            0.0
        };
        let is_uniform_dark = spread <= 45.0
            && (dark_fraction >= 0.78 || (dark_fraction >= 0.65 && med_dark <= 30.0));
        if med[0] <= 12 && med[1] <= 12 && med[2] <= 12 {
            med = [0, 0, 0];
        }
        return (med, is_uniform_dark);
    }

    if rs.is_empty() {
        return ([255, 255, 255], false);
    }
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
    let mut inner_dark_130_cnt = 0usize;
    let mut inner_midtone_cnt = 0usize;
    let mut inner_max = 0u8;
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
            if g < 130 {
                inner_dark_130_cnt += 1;
            }
            if (85..=165).contains(&g) {
                inner_midtone_cnt += 1;
            }
            if g > inner_max {
                inner_max = g;
            }
            if (175..=240).contains(&g) {
                tone_cnt += 1;
            }
            inner.push(g);
        }
    }

    // Measure outer ring brightness first so white text on dark textured artwork uses inverted ink polarity
    let mut ring_vals = Vec::new();
    let mut ring_sum = 0u64;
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
            ring_sum += g as u64;
            ring_vals.push(g);
        }
    }
    let outer_med = if !ring_vals.is_empty() {
        ring_vals.sort_unstable();
        ring_vals[ring_vals.len() / 2] as f32
    } else {
        255.0
    };
    let outer_mean = if !ring_vals.is_empty() {
        ring_sum as f32 / ring_vals.len() as f32
    } else {
        255.0
    };
    let is_inverted = (outer_med < 95.0 || outer_mean <= 105.0)
        && (inner_dark_130_cnt as f32 / (w * h).max(1) as f32) >= 0.45
        && inner_max >= 165;

    let total = (w * h) as f64;
    let sum_all: f64 = hist.iter().enumerate().map(|(i, &c)| i as f64 * c as f64).sum();
    let (mut sum_b, mut w_b, mut max_var, mut first_t, mut last_t) = (0.0f64, 0.0f64, -1.0f64, 145u8, 145u8);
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
        if var > max_var + 1e-6 {
            max_var = var;
            first_t = t as u8;
            last_t = t as u8;
        } else if (var - max_var).abs() <= 1e-6 {
            last_t = t as u8;
        }
    }
    let mut thresh = if is_inverted {
        let mut t = ((((first_t as u16) + (last_t as u16)) / 2) as u8).clamp(80, 195);
        if inner_max >= 190 && (inner_midtone_cnt as f32 / (w * h).max(1) as f32) >= 0.25 {
            t = t.max(165);
        }
        t
    } else {
        first_t.clamp(50, 195)
    };
    if !is_inverted && has_dark && (tone_cnt as f32 / (w * h).max(1) as f32) >= 0.35 {
        thresh = thresh.min(165);
    }

    let ink: Vec<u8> = if is_inverted {
        inner.iter().map(|&g| if g >= thresh { 255 } else { 0 }).collect()
    } else {
        inner.iter().map(|&g| if g <= thresh { 255 } else { 0 }).collect()
    };
    if !ink.iter().any(|&v| v > 0) {
        return full;
    }

    let mut local = morph_box_dilate(&ink, w, h, 4);

    // Detect bright white stroke outlines hugging dark SFX lettering over halftone/art
    if !is_inverted && outer_med < 238.0 {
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

fn fill_manual_fallback_mask(w: u32, h: u32, rect: [i32; 4]) -> (GrayImage, GrayImage) {
    let mut mask = GrayImage::new(w, h);
    let mut safe = GrayImage::new(w, h);
    let x0 = rect[0].max(0) as u32;
    let y0 = rect[1].max(0) as u32;
    let x1 = (rect[0] + rect[2]).min(w as i32).max(0) as u32;
    let y1 = (rect[1] + rect[3]).min(h as i32).max(0) as u32;
    let inset_x = if x1.saturating_sub(x0) > 6 { 1 } else { 0 };
    let inset_y = if y1.saturating_sub(y0) > 6 { 1 } else { 0 };
    for y in y0..y1 {
        for x in x0..x1 {
            safe.put_pixel(x, y, Luma([255]));
            if x >= x0 + inset_x && x < x1 - inset_x && y >= y0 + inset_y && y < y1 - inset_y {
                mask.put_pixel(x, y, Luma([255]));
            }
        }
    }
    (mask, safe)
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
    let (mut mask, mut safe, mut enclosed) = build_rect_text_mask_with_info(&page.working, bubble.rect);
    if bubble.manual_region.unwrap_or(false) && count_nonzero(&mask) == 0 {
        let (w, h) = page.working.dimensions();
        let (fb_mask, fb_safe) = fill_manual_fallback_mask(w, h, bubble.rect);
        mask = fb_mask;
        safe = fb_safe;
        enclosed = false;
    }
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
            let (mut m, mut s) = build_rect_text_mask(&page.working, b.rect);
            if b.manual_region.unwrap_or(false) && count_nonzero(&m) == 0 {
                let (fb_mask, fb_safe) = fill_manual_fallback_mask(w, h, b.rect);
                m = fb_mask;
                s = fb_safe;
            }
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
    let (mut mask, mut safe) = build_rect_text_mask(&page.working, tr.rect);
    let is_manual_tr = tr.origin.as_deref() == Some("manual")
        || tr
            .bubble_id
            .as_deref()
            .and_then(|bid| page.bubbles.iter().find(|b| b.id == bid))
            .and_then(|b| b.manual_region)
            .unwrap_or(false);
    if is_manual_tr && count_nonzero(&mask) == 0 {
        let (w, h) = page.working.dimensions();
        let (fb_mask, fb_safe) = fill_manual_fallback_mask(w, h, tr.rect);
        mask = fb_mask;
        safe = fb_safe;
    }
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

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CleanBubblesBatchPayload {
    #[serde(default)]
    page_id: Option<String>,
    ids: Vec<String>,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    dilation: Option<u32>,
    #[serde(default, alias = "auto_white_halo")]
    auto_white_halo: Option<bool>,
}

pub(crate) async fn clean_bubbles_batch(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<CleanBubblesBatchPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    if payload.ids.is_empty() {
        return api_error(StatusCode::UNPROCESSABLE_ENTITY, "Pilih minimal satu kotak untuk dibersihkan.");
    }

    let (working_clone, targets, page_id_snap, requested_method, extra_expand, auto_white_halo) = {
        let guard = st.store.read().unwrap();
        let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        if let Some(ref pid) = payload.page_id {
            if pid != &page.id {
                return api_error(StatusCode::CONFLICT, "Halaman berubah sebelum pembersihan selesai.");
            }
        }
        if page.composition.artwork_locked {
            return api_error(StatusCode::CONFLICT, "Unlock the working artwork before cleaning.");
        }
        let mut items: Vec<(String, [i32; 4], bool)> = Vec::new();
        for bid in &payload.ids {
            if let Some(b) = page.bubbles.iter().find(|item| &item.id == bid) {
                items.push((b.id.clone(), b.rect, b.manual_region.unwrap_or(false)));
            }
        }
        if items.is_empty() {
            return api_error(StatusCode::NOT_FOUND, "Kotak target tidak ditemukan.");
        }
        (
            (*page.working).clone(),
            items,
            page.id.clone(),
            payload.method.unwrap_or_else(|| "auto".to_string()),
            payload.dilation.unwrap_or(0).min(12),
            payload.auto_white_halo.unwrap_or(true),
        )
    };

    let worker = tokio::task::spawn_blocking(
        move || -> Result<(RgbImage, GrayImage, Vec<String>, usize, usize, usize), String> {
            let mut out_img = working_clone;
            let (w, h) = out_img.dimensions();
            let mut combined_mask = GrayImage::new(w, h);
            let mut cleaned_ids = Vec::new();
            let mut total_changed = 0usize;
            let mut solid_count = 0usize;
            let mut lama_count = 0usize;

            let method_low = requested_method.trim().to_ascii_lowercase();
            let is_auto = method_low.is_empty() || method_low.starts_with("auto");
            let is_white = method_low.contains("white") || method_low.contains("solid");

            for (bid, rect, is_manual) in targets {
                let (mut mask, mut safe, mut enclosed) = build_rect_text_mask_with_info(&out_img, rect);
                if is_manual && count_nonzero(&mask) == 0 {
                    let (fb_mask, fb_safe) = fill_manual_fallback_mask(w, h, rect);
                    mask = fb_mask;
                    safe = fb_safe;
                    enclosed = false;
                }
                if count_nonzero(&mask) == 0 {
                    continue;
                }
                let wh = expand_mask_for_white_halo(
                    &out_img,
                    &mask,
                    Some(&safe),
                    enclosed,
                    WhiteHaloConfig {
                        auto_white_halo,
                        extra_expand,
                    },
                );
                if count_nonzero(&wh.mask) == 0 {
                    continue;
                }
                let (med_color, is_solid) = analyze_background_ring(&out_img, &wh.mask, Some(&safe));
                let effective_solid = is_solid && !wh.touches_textured_art;
                let use_solid = is_white
                    || (is_auto && effective_solid)
                    || (method_low.contains("telea") && effective_solid);

                let changed = if use_solid {
                    solid_count += 1;
                    apply_solid_fill(&mut out_img, &wh.mask, med_color)
                } else {
                    lama_count += 1;
                    let (inpainted, ch) = inpaint_lama(&out_img, &wh.mask)?;
                    out_img = inpainted;
                    ch
                };
                total_changed += changed;
                for (dst, &src) in combined_mask.as_mut().iter_mut().zip(wh.mask.as_raw().iter()) {
                    if src > 0 {
                        *dst = 255;
                    }
                }
                cleaned_ids.push(bid);
            }

            if cleaned_ids.is_empty() {
                return Err("Tidak ada area teks/mask yang valid di dalam kotak yang dipilih.".to_string());
            }
            Ok((out_img, combined_mask, cleaned_ids, total_changed, solid_count, lama_count))
        },
    )
    .await;

    let (new_working, applied_mask, cleaned_ids, changed_pixels, solid_count, lama_count) = match worker {
        Ok(Ok(res)) => res,
        Ok(Err(e)) => return api_error(StatusCode::UNPROCESSABLE_ENTITY, e),
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Clean batch worker failed: {e}")),
    };

    {
        let mut guard = st.store.write().unwrap();
        if let Some(page) = guard
            .chapter
            .as_mut()
            .and_then(|c| c.pages.get_mut(&page_id_snap))
        {
            page.push_undo();
            page.working = std::sync::Arc::new(new_working);
            page.thumbnail = crate::server::state::encode_thumbnail_data_url(&page.working);
            for (dst, &src) in page.mask.as_mut().iter_mut().zip(applied_mask.as_raw().iter()) {
                if src > 0 {
                    *dst = 255;
                }
            }
            for b in &mut page.bubbles {
                if cleaned_ids.contains(&b.id) {
                    b.cleaning = "Cleaned".to_string();
                    b.has_applied_mask = Some(true);
                }
            }
            page.revision += 1;
            page.dirty = true;
        }
        guard.preview = None;
    }

    let used_method = if lama_count > 0 && solid_count > 0 {
        "hybrid_solid_lama"
    } else if lama_count > 0 {
        "lama_onnx_rust"
    } else {
        "solid_fill_rust"
    };

    Json(json!({
        "state": st.public_state(false, true, false),
        "result": {
            "method": used_method,
            "cleanedCount": cleaned_ids.len(),
            "changedPixels": changed_pixels,
            "solidCount": solid_count,
            "lamaCount": lama_count
        }
    }))
    .into_response()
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
            (*page.working).clone(),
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
            page.working = std::sync::Arc::new(new_working);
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
                let src_arc = std::sync::Arc::clone(&page.source);
                let work_mut = page.working_mut();
                for y in 0..h {
                    for x in 0..w {
                        if stroke.get_pixel(x, y).0[0] > 0 {
                            work_mut.put_pixel(x, y, *src_arc.get_pixel(x, y));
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
                apply_solid_fill(page.working_mut(), &stroke, fill);
            }
            _ => {
                // "paint"
                apply_solid_fill(page.working_mut(), &stroke, payload.color);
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
        ((*page.working).clone(), mask, page.id.clone(), roi, method)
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
            page.working = std::sync::Arc::new(new_working);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_white_text_on_solid_black_panel_near_white_border() {
        // Reproduces user screenshot: white panel above y=36, pure black panel below y=36,
        // with vertical white Japanese-like text strokes at x=50..110, y=44..140.
        let (w, h) = (180u32, 180u32);
        let mut img = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
        for y in 0..36 {
            for x in 0..w {
                img.put_pixel(x, y, Rgb([255, 255, 255]));
            }
        }
        // Draw 3 vertical columns of white glyphs inside rect [48, 42, 64, 100]
        let mut glyph_px = 0usize;
        for col in [58u32, 78, 98] {
            for row in [52u32, 72, 92, 112] {
                for dy in 0..10 {
                    for dx in 0..8 {
                        if dy < 3 || dy >= 7 || dx < 3 {
                            img.put_pixel(col + dx, row + dy, Rgb([255, 255, 255]));
                            glyph_px += 1;
                        }
                    }
                }
            }
        }
        let rect = [48, 42, 64, 100];
        let (mask, safe, _enc) = build_rect_text_mask_with_info(&img, rect);
        assert!(
            count_nonzero(&mask) >= glyph_px,
            "White text on black panel must be masked (got {} vs {} glyph px)",
            count_nonzero(&mask),
            glyph_px
        );
        // White panel above y=36 must stay 100% protected!
        for y in 0..36 {
            for x in 0..w {
                assert_eq!(mask.get_pixel(x, y).0[0], 0, "Upper white panel must not be masked at ({x},{y})");
            }
        }

        let wh = expand_mask_for_white_halo(
            &img,
            &mask,
            Some(&safe),
            false,
            WhiteHaloConfig::default(),
        );
        assert!(
            !wh.touches_textured_art,
            "Pure solid black panel should use fast solid black fill, not LaMa"
        );
        let (med, is_solid) = analyze_background_ring(&img, &wh.mask, Some(&safe));
        assert!(is_solid, "Solid black background must be recognized as uniform solid");
        assert_eq!(med, [0, 0, 0], "Sampled fill color must be pure black");

        let changed = apply_solid_fill(&mut img, &wh.mask, med);
        assert!(changed >= glyph_px);
        // Every pixel inside the text box is now cleanly wiped to pure black!
        for y in 42..142 {
            for x in 48..112 {
                assert_eq!(img.get_pixel(x, y).0, [0, 0, 0], "Remaining white pixel at ({x},{y})");
            }
        }
        // Re-running on already-cleaned pure black panel produces an empty mask (alreadyProcessed)
        let (mask2, _, _) = build_rect_text_mask_with_info(&img, rect);
        assert_eq!(count_nonzero(&mask2), 0, "Already-cleaned solid black panel must not invent a new mask");
    }

    #[test]
    fn cleans_white_text_inside_enclosed_black_bubble_on_white_page() {
        let (w, h) = (180u32, 180u32);
        let mut img = RgbImage::from_pixel(w, h, Rgb([255, 255, 255]));
        // Draw solid black oval bubble centered at (90, 90), rx=44, ry=54
        for y in 0..h {
            for x in 0..w {
                let dx = (x as f32 - 90.0) / 44.0;
                let dy = (y as f32 - 90.0) / 54.0;
                if dx * dx + dy * dy <= 1.0 {
                    img.put_pixel(x, y, Rgb([8, 8, 8]));
                }
            }
        }
        // White text inside black bubble
        for y in 65..115 {
            for x in 76..104 {
                if (y % 12 < 4) || (x >= 87 && x <= 91) {
                    img.put_pixel(x, y, Rgb([250, 250, 250]));
                }
            }
        }
        let rect = [46, 36, 88, 108];
        let (mask, safe, enc) = build_rect_text_mask_with_info(&img, rect);
        assert!(count_nonzero(&mask) > 200, "White text inside black bubble must be masked");
        assert!(enc, "Enclosed black speech bubble should be recognized as enclosed uniform bubble");
        // Exterior white page must remain untouched
        assert_eq!(mask.get_pixel(20, 90).0[0], 0);
        let (med, is_solid) = analyze_background_ring(&img, &mask, Some(&safe));
        assert!(is_solid);
        assert_eq!(med, [0, 0, 0]);
        apply_solid_fill(&mut img, &mask, med);
        assert_eq!(img.get_pixel(89, 89).0, [0, 0, 0]);
        assert_eq!(img.get_pixel(20, 90).0, [255, 255, 255]);
    }

    #[test]
    fn dark_textured_background_routes_white_text_to_lama() {
        let (w, h) = (160u32, 160u32);
        let mut img = RgbImage::from_pixel(w, h, Rgb([20, 20, 20]));
        // High-contrast dark screentone / shaded hair texture (alternating 10 and 115)
        for y in 0..h {
            for x in 0..w {
                let v = if ((x / 2) + (y / 2)) % 2 == 0 { 12u8 } else { 112u8 };
                img.put_pixel(x, y, Rgb([v, v, v]));
            }
        }
        for y in 50..110 {
            for x in 60..100 {
                if (y % 14 < 5) || (x >= 77 && x <= 82) {
                    img.put_pixel(x, y, Rgb([250, 250, 250]));
                }
            }
        }
        let rect = [54, 44, 52, 72];
        let (mask, safe, enc) = build_rect_text_mask_with_info(&img, rect);
        assert!(!enc);
        assert!(count_nonzero(&mask) > 150, "White text on dark texture must be masked");
        let (_med, is_solid) = analyze_background_ring(&img, &mask, Some(&safe));
        assert!(!is_solid, "Dark textured background must route to LaMa rather than solid fill");
        let lama_m = prepare_lama_text_mask(&img, rect, Some(&safe));
        assert!(count_nonzero(&lama_m) > 150, "LaMa mask must capture inverted white text strokes");
    }
}
