//! 1:1 Rust port of Python `text_regions.py::fit_region_to_bubble_shape` (Chisa-style bubble snapping &
//! adaptive corner radius) plus non-lexical dot/ellipsis bubble detection so vertical `⋮⋮⋮⋮` / `......?`
//! manga art is preserved untouched instead of erased into empty bubbles.

use image::{RgbImage, Rgba, RgbaImage};
use std::collections::VecDeque;

/// Tail-stripped bubble interior mask with exact 2D Euclidean distance to the nearest bubble wall.
/// Used identically by `/v1/typography/preview`, export rendering, and the Debug Mask overlay.
#[derive(Debug, Clone)]
pub struct BubbleMaskData {
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: usize,
    pub height: usize,
    /// Exact Euclidean distance in pixels from each interior pixel to the nearest wall/outside pixel.
    /// `0.0` means outside `body_mask`.
    pub dist_to_wall: Vec<f32>,
    /// `"contour"` | `"screentone_contour"` | `"fallback_rect"`
    pub mask_source: String,
}

impl BubbleMaskData {
    pub fn fallback(rect: [i32; 4]) -> Self {
        Self {
            origin_x: rect[0],
            origin_y: rect[1],
            width: 0,
            height: 0,
            dist_to_wall: Vec::new(),
            mask_source: "fallback_rect".to_string(),
        }
    }

    pub fn is_contour(&self) -> bool {
        self.width > 0
            && self.height > 0
            && (self.mask_source == "contour" || self.mask_source == "screentone_contour")
    }

    pub fn shifted(&self, dx: i32, dy: i32) -> Self {
        Self {
            origin_x: self.origin_x + dx,
            origin_y: self.origin_y + dy,
            width: self.width,
            height: self.height,
            dist_to_wall: self.dist_to_wall.clone(),
            mask_source: self.mask_source.clone(),
        }
    }

    #[inline]
    pub fn dist_at_page(&self, px: i32, py: i32) -> f32 {
        let lx = px - self.origin_x;
        let ly = py - self.origin_y;
        if lx < 0 || ly < 0 || (lx as usize) >= self.width || (ly as usize) >= self.height {
            return 0.0;
        }
        self.dist_to_wall[ly as usize * self.width + lx as usize]
    }

    #[inline]
    pub fn is_safe_page(&self, px: i32, py: i32, gap_px: f32) -> bool {
        self.dist_at_page(px, py) >= gap_px.max(0.5)
    }

    /// Compute optical centroid `(cx, cy)`, tight bounding rect `[x, y, w, h]`, and pixel count
    /// of `safe_mask = { p | dist_to_wall[p] >= gap_px }`.
    pub fn safe_centroid_and_bounds(&self, gap_px: f32) -> Option<(f32, f32, [i32; 4], usize)> {
        if !self.is_contour() {
            return None;
        }
        let thr = gap_px.max(0.5);
        let mut sum_x = 0.0f64;
        let mut sum_y = 0.0f64;
        let mut count = 0usize;
        let mut min_x = usize::MAX;
        let mut min_y = usize::MAX;
        let mut max_x = 0usize;
        let mut max_y = 0usize;

        for y in 0..self.height {
            let row = y * self.width;
            for x in 0..self.width {
                if self.dist_to_wall[row + x] >= thr {
                    sum_x += x as f64;
                    sum_y += y as f64;
                    count += 1;
                    if x < min_x {
                        min_x = x;
                    }
                    if x > max_x {
                        max_x = x;
                    }
                    if y < min_y {
                        min_y = y;
                    }
                    if y > max_y {
                        max_y = y;
                    }
                }
            }
        }
        if count == 0 {
            return None;
        }
        let cx = self.origin_x as f32 + (sum_x / count as f64) as f32;
        let cy = self.origin_y as f32 + (sum_y / count as f64) as f32;
        let bounds = [
            self.origin_x + min_x as i32,
            self.origin_y + min_y as i32,
            (max_x - min_x + 1) as i32,
            (max_y - min_y + 1) as i32,
        ];
        Some((cx, cy, bounds, count))
    }

    /// Contiguous horizontal safe span `[left_x, right_x]` (page coordinates) at `page_y`
    /// containing `center_x` (falls back to the widest run on that row if `center_x` sits slightly outside).
    pub fn row_safe_span_around(
        &self,
        page_y: i32,
        center_x: f32,
        gap_px: f32,
    ) -> Option<(f32, f32)> {
        if !self.is_contour() {
            return None;
        }
        let ly = page_y - self.origin_y;
        if ly < 0 || (ly as usize) >= self.height {
            return None;
        }
        let row = ly as usize * self.width;
        let thr = gap_px.max(0.5);
        let cx_local = center_x - self.origin_x as f32;

        let mut best_containing: Option<(usize, usize)> = None;
        let mut best_widest: Option<(usize, usize)> = None;
        let mut x = 0usize;
        while x < self.width {
            if self.dist_to_wall[row + x] < thr {
                x += 1;
                continue;
            }
            let start = x;
            while x < self.width && self.dist_to_wall[row + x] >= thr {
                x += 1;
            }
            let end = x; // exclusive
            if (start as f32) <= cx_local && cx_local <= (end as f32) {
                best_containing = Some((start, end));
                break;
            }
            if best_widest.map(|(bs, be)| end - start > be - bs).unwrap_or(true) {
                best_widest = Some((start, end));
            }
        }
        let (s, e) = best_containing.or(best_widest)?;
        Some((self.origin_x as f32 + s as f32, self.origin_x as f32 + e as f32))
    }

    /// Render crisp 1–2px outlines of `body_mask` and `safe_mask(gap_px)` onto a transparent debug overlay.
    pub fn draw_debug_contours(
        &self,
        canvas: &mut RgbaImage,
        gap_px: f32,
        body_color: [u8; 4],
        safe_color: [u8; 4],
    ) {
        if !self.is_contour() {
            return;
        }
        let (cw, ch) = canvas.dimensions();
        let thr = gap_px.max(0.5);
        let at_body = |x: isize, y: isize| -> bool {
            if x < 0 || y < 0 || (x as usize) >= self.width || (y as usize) >= self.height {
                return false;
            }
            self.dist_to_wall[y as usize * self.width + x as usize] > 0.0
        };
        let at_safe = |x: isize, y: isize| -> bool {
            if x < 0 || y < 0 || (x as usize) >= self.width || (y as usize) >= self.height {
                return false;
            }
            self.dist_to_wall[y as usize * self.width + x as usize] >= thr
        };

        for y in 0..self.height {
            let py = self.origin_y + y as i32;
            if py < 0 || py >= ch as i32 {
                continue;
            }
            for x in 0..self.width {
                let px = self.origin_x + x as i32;
                if px < 0 || px >= cw as i32 {
                    continue;
                }
                let xi = x as isize;
                let yi = y as isize;
                let d = self.dist_to_wall[y * self.width + x];
                if d > 0.0 {
                    let body_edge = !at_body(xi - 1, yi)
                        || !at_body(xi + 1, yi)
                        || !at_body(xi, yi - 1)
                        || !at_body(xi, yi + 1);
                    if body_edge {
                        canvas.put_pixel(px as u32, py as u32, Rgba(body_color));
                    }
                }
                if d >= thr {
                    let safe_edge = !at_safe(xi - 1, yi)
                        || !at_safe(xi + 1, yi)
                        || !at_safe(xi, yi - 1)
                        || !at_safe(xi, yi + 1);
                    if safe_edge {
                        canvas.put_pixel(px as u32, py as u32, Rgba(safe_color));
                    }
                }
            }
        }
    }
}

/// Felzenszwalb & Huttenlocher exact 1D squared Euclidean distance transform.
fn edt_1d(f: &[f32], out: &mut [f32]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    let mut v = vec![0usize; n];
    let mut z = vec![0.0f32; n + 1];
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f32::NEG_INFINITY;
    z[1] = f32::INFINITY;

    for q in 1..n {
        let mut s;
        loop {
            let r = v[k];
            let fq = f[q];
            let fr = f[r];
            s = ((fq + (q * q) as f32) - (fr + (r * r) as f32)) / (2.0 * (q as f32 - r as f32));
            if s <= z[k] {
                if k == 0 {
                    break;
                }
                k -= 1;
            } else {
                break;
            }
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f32::INFINITY;
    }

    let mut idx = 0usize;
    for q in 0..n {
        let qf = q as f32;
        while z[idx + 1] < qf {
            idx += 1;
        }
        let d = qf - v[idx] as f32;
        out[q] = d * d + f[v[idx]];
    }
}

/// Exact 2D Euclidean distance transform from every `mask[i] > 0` pixel to the nearest `0` pixel
/// (including the grid outer boundary so edge-cut panel borders act as walls).
pub(crate) fn compute_edt_2d(mask: &[u8], w: usize, h: usize) -> Vec<f32> {
    if w == 0 || h == 0 {
        return Vec::new();
    }
    const INF: f32 = 1.0e12;
    // Pad by 1 pixel of `0` on all 4 sides so image/ROI edges count as distance-0 boundaries.
    let pw = w + 2;
    let ph = h + 2;
    let mut grid = vec![0.0f32; pw * ph];
    for y in 0..h {
        for x in 0..w {
            if mask[y * w + x] > 0 {
                grid[(y + 1) * pw + (x + 1)] = INF;
            }
        }
    }

    // Pass 1: columns
    let mut col_in = vec![0.0f32; ph];
    let mut col_out = vec![0.0f32; ph];
    for x in 0..pw {
        for y in 0..ph {
            col_in[y] = grid[y * pw + x];
        }
        edt_1d(&col_in, &mut col_out);
        for y in 0..ph {
            grid[y * pw + x] = col_out[y];
        }
    }

    // Pass 2: rows
    let mut row_out = vec![0.0f32; pw];
    let mut dist = vec![0.0f32; w * h];
    for y in 0..h {
        let row_slice = &grid[(y + 1) * pw..(y + 2) * pw];
        edt_1d(row_slice, &mut row_out);
        for x in 0..w {
            let sq = row_out[x + 1];
            dist[y * w + x] = if mask[y * w + x] > 0 && sq < INF * 0.5 {
                sq.sqrt()
            } else {
                0.0
            };
        }
    }
    dist
}

fn box_blur_gray(src: &[u8], w: usize, h: usize, radius: usize) -> Vec<u8> {
    if radius == 0 || w == 0 || h == 0 {
        return src.to_vec();
    }
    let mut horiz = vec![0u32; w * h];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let x0 = x.saturating_sub(radius);
            let x1 = (x + radius).min(w - 1);
            let mut sum = 0u32;
            for xx in x0..=x1 {
                sum += src[row + xx] as u32;
            }
            horiz[row + x] = sum / ((x1 - x0 + 1) as u32);
        }
    }
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        let y0 = y.saturating_sub(radius);
        let y1 = (y + radius).min(h - 1);
        let cnt = (y1 - y0 + 1) as u32;
        for x in 0..w {
            let mut sum = 0u32;
            for yy in y0..=y1 {
                sum += horiz[yy * w + x];
            }
            out[y * w + x] = (sum / cnt).min(255) as u8;
        }
    }
    out
}

fn rgb_luma(r: u8, g: u8, b: u8) -> u8 {
    ((0.299 * r as f32) + (0.587 * g as f32) + (0.114 * b as f32))
        .round()
        .clamp(0.0, 255.0) as u8
}

/// Pairwise overlap ratios `(iou, containment_of_a_in_b)` matching `suggestions.py::overlap`.
fn rect_overlap(a: [i32; 4], b: [i32; 4]) -> (f32, f32) {
    let ax1 = a[0] + a[2];
    let ay1 = a[1] + a[3];
    let bx1 = b[0] + b[2];
    let by1 = b[1] + b[3];
    let ix = (ax1.min(bx1) - a[0].max(b[0])).max(0) as f32;
    let iy = (ay1.min(by1) - a[1].max(b[1])).max(0) as f32;
    let inter = ix * iy;
    if inter <= 0.0 {
        return (0.0, 0.0);
    }
    let aa = (a[2].max(1) as f32) * (a[3].max(1) as f32);
    let ba = (b[2].max(1) as f32) * (b[3].max(1) as f32);
    let union = (aa + ba - inter).max(1.0);
    (inter / union, inter / aa.min(ba).max(1.0))
}

fn clamp_expansion_against_siblings(
    orig: [i32; 4],
    lim_local: (i32, i32, i32, i32),
    x0: i32,
    y0: i32,
    siblings: &[[i32; 4]],
) -> (i32, i32, i32, i32) {
    if siblings.is_empty() {
        return lim_local;
    }
    let [ox, oy, ow, oh] = orig;
    let (ox1, oy1) = (ox + ow, oy + oh);
    let (mut px0, mut py0, mut px1, mut py1) = (
        x0 + lim_local.0,
        y0 + lim_local.1,
        x0 + lim_local.2,
        y0 + lim_local.3,
    );
    let gap = 2;
    for &sib in siblings {
        let [sx, sy, sw, sh] = sib;
        if sw <= 0 || sh <= 0 {
            continue;
        }
        let (sx1, sy1) = (sx + sw, sy + sh);
        let o_ix = (ox1.min(sx1) - ox.max(sx)).max(0) as f32;
        let o_iy = (oy1.min(sy1) - oy.max(sy)).max(0) as f32;
        if (o_ix * o_iy) / (ow * oh).min(sw * sh).max(1) as f32 >= 0.25 {
            continue;
        }
        if px1 <= sx - gap || px0 >= sx1 + gap || py1 <= sy - gap || py0 >= sy1 + gap {
            continue;
        }
        let sep_left = sx - ox1;
        let sep_right = ox - sx1;
        let sep_top = sy - oy1;
        let sep_bottom = oy - sy1;
        let best_h = sep_left.max(sep_right);
        let best_v = sep_top.max(sep_bottom);
        if best_h >= best_v {
            if sep_left >= sep_right {
                let limit_r = if sep_left > 0 {
                    (sx - gap).min((ox1 + sx) / 2)
                } else {
                    sx - gap
                };
                px1 = px1.min(ox1.max(limit_r));
            } else {
                let limit_l = if sep_right > 0 {
                    (sx1 + gap).max((sx1 + ox) / 2)
                } else {
                    sx1 + gap
                };
                px0 = px0.max(ox.min(limit_l));
            }
        } else if sep_top >= sep_bottom {
            let limit_b = if sep_top > 0 {
                (sy - gap).min((oy1 + sy) / 2)
            } else {
                sy - gap
            };
            py1 = py1.min(oy1.max(limit_b));
        } else {
            let limit_t = if sep_bottom > 0 {
                (sy1 + gap).max((sy1 + oy) / 2)
            } else {
                sy1 + gap
            };
            py0 = py0.max(oy.min(limit_t));
        }
    }
    (px0 - x0, py0 - y0, px1 - x0, py1 - y0)
}

fn dilate_square(src: &[u8], w: usize, h: usize, radius: usize) -> Vec<u8> {
    if radius == 0 {
        return src.to_vec();
    }
    let mut tmp = vec![0u8; w * h];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let x0 = x.saturating_sub(radius);
            let x1 = (x + radius).min(w - 1);
            let mut hit = 0u8;
            for xx in x0..=x1 {
                if src[row + xx] > 0 {
                    hit = 255;
                    break;
                }
            }
            tmp[row + x] = hit;
        }
    }
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        let y0 = y.saturating_sub(radius);
        let y1 = (y + radius).min(h - 1);
        for x in 0..w {
            let mut hit = 0u8;
            for yy in y0..=y1 {
                if tmp[yy * w + x] > 0 {
                    hit = 255;
                    break;
                }
            }
            out[y * w + x] = hit;
        }
    }
    out
}

fn morph_open_ellipse(src: &[u8], w: usize, h: usize, ksize: usize) -> Vec<u8> {
    let r = ksize / 2;
    if r == 0 {
        return src.to_vec();
    }
    let r2 = (r * r) as isize;
    let mut offsets = Vec::new();
    for dy in -(r as isize)..=(r as isize) {
        for dx in -(r as isize)..=(r as isize) {
            if dx * dx + dy * dy <= r2 {
                offsets.push((dx, dy));
            }
        }
    }
    // Erode
    let mut eroded = vec![0u8; w * h];
    for y in r..h.saturating_sub(r) {
        for x in r..w.saturating_sub(r) {
            if src[y * w + x] == 0 {
                continue;
            }
            let mut all = true;
            for &(dx, dy) in &offsets {
                let nx = (x as isize + dx) as usize;
                let ny = (y as isize + dy) as usize;
                if src[ny * w + nx] == 0 {
                    all = false;
                    break;
                }
            }
            if all {
                eroded[y * w + x] = 255;
            }
        }
    }
    // Dilate
    let mut opened = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            if eroded[y * w + x] == 0 {
                continue;
            }
            for &(dx, dy) in &offsets {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                    opened[ny as usize * w + nx as usize] = 255;
                }
            }
        }
    }
    opened
}

fn connected_components_8(mask: &[u8], w: usize, h: usize) -> (Vec<i32>, Vec<(usize, usize, usize, usize, usize)>) {
    let n = w * h;
    let mut labels = vec![0i32; n];
    // index 0 is unused placeholder; real labels start at 1
    let mut stats = vec![(0usize, 0usize, 0usize, 0usize, 0usize)];
    let mut queue = VecDeque::new();
    let mut cur = 0i32;

    for sy in 0..h {
        for sx in 0..w {
            let start = sy * w + sx;
            if mask[start] == 0 || labels[start] != 0 {
                continue;
            }
            cur += 1;
            labels[start] = cur;
            queue.clear();
            queue.push_back((sx, sy));
            let (mut min_x, mut max_x) = (sx, sx);
            let (mut min_y, mut max_y) = (sy, sy);
            let mut area = 0usize;
            while let Some((cx, cy)) = queue.pop_front() {
                area += 1;
                min_x = min_x.min(cx);
                max_x = max_x.max(cx);
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);
                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = cx as isize + dx;
                        let ny = cy as isize + dy;
                        if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                            let ni = ny as usize * w + nx as usize;
                            if mask[ni] > 0 && labels[ni] == 0 {
                                labels[ni] = cur;
                                queue.push_back((nx as usize, ny as usize));
                            }
                        }
                    }
                }
            }
            stats.push((min_x, min_y, max_x - min_x + 1, max_y - min_y + 1, area));
        }
    }
    (labels, stats)
}

fn inside_rounded_rect(x: usize, y: usize, w: usize, h: usize, r: usize) -> bool {
    if r == 0 {
        return true;
    }
    let r = r.min(w / 2).min(h / 2);
    if (x >= r && x < w - r) || (y >= r && y < h - r) {
        return true;
    }
    let cx = if x < r { r } else { w - 1 - r };
    let cy = if y < r { r } else { h - 1 - r };
    let dx = x as isize - cx as isize;
    let dy = y as isize - cy as isize;
    dx * dx + dy * dy <= (r * r) as isize
}

/// 1:1 port of Python `text_regions.py::fit_region_to_bubble_shape`:
/// Expands tight Ogkalu text boxes to hug the enclosing speech bubble cavity (stopping cleanly
/// before sibling boxes in double bubbles) and computes adaptive Chisa-style rounded corners.
pub(crate) fn fit_region_to_bubble_shape(
    img: &RgbImage,
    rect: [i32; 4],
    sibling_rects: &[[i32; 4]],
) -> ([i32; 4], String, Option<f32>) {
    let [x, y, w, h] = rect;
    let min_dim = w.min(h);
    if min_dim < 12 {
        return (rect, "rect".to_string(), None);
    }
    let (img_w, img_h) = img.dimensions();
    let pad = ((w.max(h) as f32 * 0.85) as i32).clamp(72, 160);
    let x0 = (x - pad).max(0);
    let y0 = (y - pad).max(0);
    let x1 = (x + w + pad).min(img_w as i32);
    let y1 = (y + h + pad).min(img_h as i32);
    if x1 <= x0 || y1 <= y0 {
        return (rect, "rect".to_string(), None);
    }
    let rw = (x1 - x0) as usize;
    let rh = (y1 - y0) as usize;
    let rx0 = (x - x0) as usize;
    let ry0 = (y - y0) as usize;
    let rx1 = (rx0 + w as usize).min(rw);
    let ry1 = (ry0 + h as usize).min(rh);

    let mut gray = vec![255u8; rw * rh];
    let mut bright_inner = 0usize;
    let mut inner_total = 0usize;
    for yy in 0..rh {
        for xx in 0..rw {
            let p = img.get_pixel((x0 as usize + xx) as u32, (y0 as usize + yy) as u32);
            let l = rgb_luma(p[0], p[1], p[2]);
            gray[yy * rw + xx] = l;
            if xx >= rx0 && xx < rx1 && yy >= ry0 && yy < ry1 {
                inner_total += 1;
                if l >= 210 {
                    bright_inner += 1;
                }
            }
        }
    }
    if inner_total == 0 || (bright_inner as f32 / inner_total as f32) < 0.45 {
        return (rect, "rect".to_string(), None);
    }

    let ink: Vec<u8> = gray.iter().map(|&g| if g < 175 { 255 } else { 0 }).collect();
    let (labels, stats) = connected_components_8(&ink, rw, rh);
    let mut is_struct = vec![false; stats.len()];
    let roi_area = (rw * rh) as f32;
    for (lbl, &(cx, cy, cw, ch, area)) in stats.iter().enumerate().skip(1) {
        let touches_outer = cx == 0 || cy == 0 || cx + cw >= rw || cy + ch >= rh;
        let out_l = rx0.saturating_sub(cx);
        let out_r = (cx + cw).saturating_sub(rx1);
        let out_t = ry0.saturating_sub(cy);
        let out_b = (cy + ch).saturating_sub(ry1);
        let outside = out_l.max(out_r).max(out_t).max(out_b);
        let is_long = (cw as f32 >= 0.72 * w as f32) || (ch as f32 >= 0.72 * h as f32);
        if touches_outer
            || outside >= 8
            || (is_long && outside >= 3)
            || (area as f32 > 0.35 * roi_area)
        {
            is_struct[lbl] = true;
        }
    }
    let struct_mask: Vec<u8> = labels
        .iter()
        .map(|&l| if l > 0 && is_struct[l as usize] { 255 } else { 0 })
        .collect();

    let cy_c = (ry0 + (h as usize) / 2).min(rh - 1);
    let cx_c = (rx0 + (w as usize) / 2).min(rw - 1);
    let max_comp_area = ((7.5 * (w as f32) * (h as f32)) as usize).max(65000);

    let mut matched: Option<(Vec<u8>, Vec<u8>, usize, (usize, usize, usize, usize, usize))> = None;
    for radius in [1usize, 2usize] {
        let wall = dilate_square(&struct_mask, rw, rh, radius);
        let open_space: Vec<u8> = wall.iter().map(|&v| if v == 0 { 255 } else { 0 }).collect();
        let (clabels, cstats) = connected_components_8(&open_space, rw, rh);
        let mut center_lbl = clabels[cy_c * rw + cx_c];
        if center_lbl == 0 {
            let mut counts: std::collections::HashMap<i32, usize> = std::collections::HashMap::new();
            for yy in ry0..ry1 {
                for xx in rx0..rx1 {
                    let l = clabels[yy * rw + xx];
                    if l > 0 {
                        *counts.entry(l).or_insert(0) += 1;
                    }
                }
            }
            if let Some((&best_l, _)) = counts.iter().max_by_key(|(_, &c)| c) {
                center_lbl = best_l;
            } else {
                continue;
            }
        }
        let st = cstats[center_lbl as usize];
        let comp: Vec<u8> = clabels
            .iter()
            .map(|&l| if l == center_lbl { 255 } else { 0 })
            .collect();
        let touch_top = (0..rw).any(|xx| comp[xx] > 0) as usize;
        let touch_bot = (0..rw).any(|xx| comp[(rh - 1) * rw + xx] > 0) as usize;
        let touch_left = (0..rh).any(|yy| comp[yy * rw] > 0) as usize;
        let touch_right = (0..rh).any(|yy| comp[yy * rw + (rw - 1)] > 0) as usize;
        let edge_touches = touch_top + touch_bot + touch_left + touch_right;
        if edge_touches <= 2 && st.4 <= max_comp_area {
            matched = Some((comp, wall, edge_touches, st));
            break;
        }
    }

    let Some((matched_comp, matched_wall, matched_edge_touches, (bx_c, by_c, bw_c, bh_c, comp_area))) =
        matched
    else {
        return (rect, "rect".to_string(), None);
    };

    let rectangularity = comp_area as f32 / (bw_c * bh_c).max(1) as f32;
    let is_sharp_rect = rectangularity >= 0.89;

    let mut fx0 = rx0 as i32;
    let mut fy0 = ry0 as i32;
    let mut fx1 = rx1 as i32;
    let mut fy1 = ry1 as i32;

    if matched_edge_touches == 0 && bw_c >= 12 && bh_c >= 12 {
        let box_area = (w * h).max(1) as f32;
        let mut orig_ink_px = 0usize;
        let mut comp_ink_px = 0usize;
        for yy in ry0..ry1 {
            for xx in rx0..rx1 {
                let idx = yy * rw + xx;
                if ink[idx] > 0 && matched_wall[idx] == 0 {
                    orig_ink_px += 1;
                    if matched_comp[idx] > 0 {
                        comp_ink_px += 1;
                    }
                }
            }
        }
        let ink_enclosed = orig_ink_px == 0 || (comp_ink_px as f32 >= 0.85 * orig_ink_px as f32);

        if ink_enclosed {
            let (mut body_x, mut body_y, mut body_w, mut body_h) = (bx_c, by_c, bw_c, bh_c);
            if !is_sharp_rect {
                let tk = ((bw_c.min(bh_c) / 4) | 1).clamp(5, 15);
                let core = morph_open_ellipse(&matched_comp, rw, rh, tk);
                let (core_labels, core_stats) = connected_components_8(&core, rw, rh);
                let seed_lbl = core_labels[cy_c * rw + cx_c];
                let picked_core = if seed_lbl > 0 {
                    Some((seed_lbl as usize, core_stats[seed_lbl as usize]))
                } else {
                    core_stats
                        .iter()
                        .enumerate()
                        .skip(1)
                        .max_by_key(|(_, s)| s.4)
                        .map(|(i, &s)| (i, s))
                };
                if let Some((best_lbl, (cx2, cy2, cw2, ch2, carea))) = picked_core {
                    if carea as f32 >= 0.45 * comp_area as f32 {
                        let mut core_ink = 0usize;
                        for yy in cy2..(cy2 + ch2).min(rh) {
                            for xx in cx2..(cx2 + cw2).min(rw) {
                                let idx = yy * rw + xx;
                                if ink[idx] > 0
                                    && matched_wall[idx] == 0
                                    && core_labels[idx] == best_lbl as i32
                                {
                                    core_ink += 1;
                                }
                            }
                        }
                        if orig_ink_px == 0 || (core_ink as f32 >= 0.90 * comp_ink_px as f32) {
                            body_x = cx2;
                            body_y = cy2;
                            body_w = cw2;
                            body_h = ch2;
                        }
                    }
                }
            }

            let inset = if is_sharp_rect { 2i32 } else { 1i32 };
            let lim_x0 = (body_x as i32 + inset).min(rw as i32 - 8).max(0);
            let lim_y0 = (body_y as i32 + inset).min(rh as i32 - 8).max(0);
            let lim_x1 = (body_x as i32 + body_w as i32 - inset).max(lim_x0 + 8).min(rw as i32);
            let lim_y1 = (body_y as i32 + body_h as i32 - inset).max(lim_y0 + 8).min(rh as i32);

            // Clamp sides that leaked past black walls
            let cl_x0 = (rx0 as i32).max(lim_x0);
            let cl_y0 = (ry0 as i32).max(lim_y0);
            let cl_x1 = (rx1 as i32).min(lim_x1);
            let cl_y1 = (ry1 as i32).min(lim_y1);
            if cl_x1 - cl_x0 >= 8 && cl_y1 - cl_y0 >= 8 {
                let mut c_ink = 0usize;
                for yy in cl_y0 as usize..cl_y1 as usize {
                    for xx in cl_x0 as usize..cl_x1 as usize {
                        let idx = yy * rw + xx;
                        if ink[idx] > 0 && matched_wall[idx] == 0 {
                            c_ink += 1;
                        }
                    }
                }
                if orig_ink_px == 0 || (c_ink as f32 >= 0.92 * comp_ink_px as f32) {
                    fx0 = cl_x0;
                    fy0 = cl_y0;
                    fx1 = cl_x1;
                    fy1 = cl_y1;
                }
            }

            // Gently expand to match full bubble interior while respecting sibling text boxes
            let (mut exp_x0, mut exp_y0, mut exp_x1, mut exp_y1) = clamp_expansion_against_siblings(
                rect,
                (lim_x0, lim_y0, lim_x1, lim_y1),
                x0,
                y0,
                sibling_rects,
            );

            // Wall-barrier ray-cast guard: if flood-fill leaked through a narrow side/sibling gap
            // into white panel background behind a real bubble wall, every central ray from the text
            // box toward that expanded edge will hit `matched_wall` strictly before reaching the edge.
            // Stop the expansion right at the inner apex of that real bubble wall.
            let bx_margin = ((rx1.saturating_sub(rx0)) as f32 * 0.25).round() as usize;
            let band_x0 = (rx0 + bx_margin).min(rx1.saturating_sub(1));
            let band_x1 = rx1.saturating_sub(bx_margin).max(band_x0 + 1).min(rw);
            let by_margin = ((ry1.saturating_sub(ry0)) as f32 * 0.25).round() as usize;
            let band_y0 = (ry0 + by_margin).min(ry1.saturating_sub(1));
            let band_y1 = ry1.saturating_sub(by_margin).max(band_y0 + 1).min(rh);

            // Top barrier ray-cast (ry0 -> exp_y0)
            if exp_y0 + 2 < ry0 as i32 && band_x1 > band_x0 {
                let target_y = exp_y0.max(0) as usize;
                let mut total_rays = 0usize;
                let mut blocked_rays = 0usize;
                let mut highest_wall_y = usize::MAX;
                for xx in band_x0..band_x1 {
                    total_rays += 1;
                    for yy in (target_y..ry0).rev() {
                        if matched_wall[yy * rw + xx] > 0 {
                            blocked_rays += 1;
                            if yy < highest_wall_y {
                                highest_wall_y = yy;
                            }
                            break;
                        }
                    }
                }
                if total_rays > 0
                    && (blocked_rays as f32 / total_rays as f32) >= 0.80
                    && highest_wall_y > target_y + 1
                    && highest_wall_y < ry0
                {
                    exp_y0 = (highest_wall_y as i32 + inset).min(ry0 as i32);
                }
            }
            // Bottom barrier ray-cast (ry1 - 1 -> exp_y1 - 1)
            if exp_y1 > ry1 as i32 + 2 && band_x1 > band_x0 {
                let target_y = (exp_y1.min(rh as i32) - 1).max(0) as usize;
                let mut total_rays = 0usize;
                let mut blocked_rays = 0usize;
                let mut lowest_wall_y = 0usize;
                for xx in band_x0..band_x1 {
                    total_rays += 1;
                    for yy in ry1..=target_y {
                        if matched_wall[yy * rw + xx] > 0 {
                            blocked_rays += 1;
                            if yy > lowest_wall_y {
                                lowest_wall_y = yy;
                            }
                            break;
                        }
                    }
                }
                if total_rays > 0
                    && (blocked_rays as f32 / total_rays as f32) >= 0.80
                    && lowest_wall_y + 1 < target_y
                    && lowest_wall_y >= ry1
                {
                    exp_y1 = (lowest_wall_y as i32 - inset + 1).max(ry1 as i32);
                }
            }
            // Left barrier ray-cast (rx0 -> exp_x0)
            if exp_x0 + 2 < rx0 as i32 && band_y1 > band_y0 {
                let target_x = exp_x0.max(0) as usize;
                let mut total_rays = 0usize;
                let mut blocked_rays = 0usize;
                let mut leftmost_wall_x = usize::MAX;
                for yy in band_y0..band_y1 {
                    total_rays += 1;
                    let row = yy * rw;
                    for xx in (target_x..rx0).rev() {
                        if matched_wall[row + xx] > 0 {
                            blocked_rays += 1;
                            if xx < leftmost_wall_x {
                                leftmost_wall_x = xx;
                            }
                            break;
                        }
                    }
                }
                if total_rays > 0
                    && (blocked_rays as f32 / total_rays as f32) >= 0.80
                    && leftmost_wall_x > target_x + 1
                    && leftmost_wall_x < rx0
                {
                    exp_x0 = (leftmost_wall_x as i32 + inset).min(rx0 as i32);
                }
            }
            // Right barrier ray-cast (rx1 - 1 -> exp_x1 - 1)
            if exp_x1 > rx1 as i32 + 2 && band_y1 > band_y0 {
                let target_x = (exp_x1.min(rw as i32) - 1).max(0) as usize;
                let mut total_rays = 0usize;
                let mut blocked_rays = 0usize;
                let mut rightmost_wall_x = 0usize;
                for yy in band_y0..band_y1 {
                    total_rays += 1;
                    let row = yy * rw;
                    for xx in rx1..=target_x {
                        if matched_wall[row + xx] > 0 {
                            blocked_rays += 1;
                            if xx > rightmost_wall_x {
                                rightmost_wall_x = xx;
                            }
                            break;
                        }
                    }
                }
                if total_rays > 0
                    && (blocked_rays as f32 / total_rays as f32) >= 0.80
                    && rightmost_wall_x + 1 < target_x
                    && rightmost_wall_x >= rx1
                {
                    exp_x1 = (rightmost_wall_x as i32 - inset + 1).max(rx1 as i32);
                }
            }
            let exp_w = exp_x1 - exp_x0;
            let exp_h = exp_y1 - exp_y0;
            let body_area = (exp_w.max(1) * exp_h.max(1)) as f32;
            let max_area_mult = if is_sharp_rect { 2.8 } else { 14.0 };
            let max_dim_mult = if is_sharp_rect { 1.8 } else { 5.0 };
            if exp_w >= 8
                && exp_h >= 8
                && body_area <= (box_area * max_area_mult).min(90_000.0)
                && (exp_w as f32) <= (w as f32) * max_dim_mult
                && (exp_h as f32) <= (h as f32) * max_dim_mult
                && exp_x0 <= rx0 as i32 + 6
                && exp_x1 >= rx1 as i32 - 6
                && exp_y0 <= ry0 as i32 + 6
                && exp_y1 >= ry1 as i32 - 6
            {
                let cand_page = [x0 + exp_x0, y0 + exp_y0, exp_w, exp_h];
                let mut sib_collision = false;
                for &sib in sibling_rects {
                    if sib[2] <= 0 || sib[3] <= 0 {
                        continue;
                    }
                    if rect_overlap(rect, sib).1 >= 0.25 {
                        continue;
                    }
                    if rect_overlap(cand_page, sib).1 >= 0.05 {
                        sib_collision = true;
                        break;
                    }
                }
                if !sib_collision {
                    let mut exp_ink = 0usize;
                    for yy in (exp_y0.max(0) as usize)..(exp_y1.min(rh as i32) as usize) {
                        for xx in (exp_x0.max(0) as usize)..(exp_x1.min(rw as i32) as usize) {
                            let idx = yy * rw + xx;
                            if ink[idx] > 0 && matched_wall[idx] == 0 {
                                exp_ink += 1;
                            }
                        }
                    }
                    let max_exp_ink = (orig_ink_px + 24).max((orig_ink_px as f32 * 1.18) as usize);
                    if exp_ink <= max_exp_ink {
                        fx0 = exp_x0.max(0);
                        fy0 = exp_y0.max(0);
                        fx1 = exp_x1.min(rw as i32);
                        fy1 = exp_y1.min(rh as i32);
                    }
                }
            }
        }
    }

    let fitted = [
        (x0 + fx0).clamp(0, img_w as i32 - 8),
        (y0 + fy0).clamp(0, img_h as i32 - 8),
        (fx1 - fx0).max(8).min(img_w as i32 - (x0 + fx0).max(0)),
        (fy1 - fy0).max(8).min(img_h as i32 - (y0 + fy0).max(0)),
    ];
    if is_sharp_rect {
        return (fitted, "rect".to_string(), Some(0.0));
    }

    // Adaptive Chisa-style rounded corner radius (never clips >2 glyph pixels)
    let bw_local = (fx1 - fx0).max(1) as usize;
    let bh_local = (fy1 - fy0).max(1) as usize;
    let min_local = bw_local.min(bh_local);
    let mut total_glyph = 0usize;
    let mut comp_inside = 0usize;
    let mut any_wall = false;
    for ly in 0..bh_local {
        for lx in 0..bw_local {
            let idx = (fy0 as usize + ly) * rw + (fx0 as usize + lx);
            if matched_comp[idx] > 0 {
                comp_inside += 1;
            }
            if matched_wall[idx] > 0 {
                any_wall = true;
            } else if ink[idx] > 0 {
                total_glyph += 1;
            }
        }
    }

    let fracs = [0.08f32, 0.12, 0.16, 0.22, 0.275, 0.32, 0.375, 0.425, 0.475];
    let mut r_tiers: Vec<usize> = fracs
        .iter()
        .map(|&f| ((min_local as f32 * f).round() as usize).max(3))
        .filter(|&r| r <= min_local / 2)
        .collect();
    r_tiers.sort_unstable();
    r_tiers.dedup();
    if r_tiers.is_empty() {
        return (
            fitted,
            "rounded".to_string(),
            Some(((min_local as f32 * 0.16).round()).max(3.0)),
        );
    }

    let clipped_glyphs = |r_try: usize| -> usize {
        if total_glyph == 0 {
            return 0;
        }
        let mut clipped = 0usize;
        for ly in 0..bh_local {
            for lx in 0..bw_local {
                let idx = (fy0 as usize + ly) * rw + (fx0 as usize + lx);
                if matched_wall[idx] == 0 && ink[idx] > 0 && !inside_rounded_rect(lx, ly, bw_local, bh_local, r_try) {
                    clipped += 1;
                    if clipped > 2 {
                        return clipped;
                    }
                }
            }
        }
        clipped
    };

    let local_area = (bw_local * bh_local).max(1) as f32;
    let comp_fill = comp_inside as f32 / local_area;

    if comp_fill >= 0.96 && !any_wall {
        let target_frac = if rectangularity <= 0.81 {
            0.475
        } else if rectangularity <= 0.85 {
            0.375
        } else {
            0.275
        };
        let target_r = (min_local as f32 * target_frac).round() as usize;
        let mut best_r: Option<usize> = None;
        for &r_try in &r_tiers {
            if r_try > target_r {
                break;
            }
            if clipped_glyphs(r_try) > 2 {
                continue;
            }
            best_r = Some(r_try);
        }
        if let Some(r) = best_r {
            return (fitted, "rounded".to_string(), Some(r as f32));
        }
        return (fitted, "rect".to_string(), Some(0.0));
    }

    let mut best_r: Option<usize> = None;
    let mut best_score = f32::NEG_INFINITY;
    for &r_try in &r_tiers {
        if clipped_glyphs(r_try) > 2 {
            continue;
        }
        let mut inter = 0usize;
        let mut union = 0usize;
        let mut wall_ov = 0usize;
        for ly in 0..bh_local {
            for lx in 0..bw_local {
                let idx = (fy0 as usize + ly) * rw + (fx0 as usize + lx);
                let in_r = inside_rounded_rect(lx, ly, bw_local, bh_local, r_try);
                let in_c = matched_comp[idx] > 0;
                if in_r && in_c {
                    inter += 1;
                }
                if in_r || in_c {
                    union += 1;
                }
                if in_r && matched_wall[idx] > 0 {
                    wall_ov += 1;
                }
            }
        }
        let iou = inter as f32 / union.max(1) as f32;
        let score = iou - 2.2 * (wall_ov as f32 / local_area);
        if score > best_score {
            best_score = score;
            best_r = Some(r_try);
        }
    }

    match best_r {
        Some(r) => (fitted, "rounded".to_string(), Some(r as f32)),
        None => (fitted, "rect".to_string(), Some(0.0)),
    }
}

/// Extract the tail-stripped interior bubble mask (`body_mask`) and its exact 2D Euclidean
/// distance map (`dist_to_wall`) from the ORIGINAL uncleaned manga page (`page.source`).
/// Handles:
/// - Standard white speech bubbles & rectangular narration boxes (`"contour"`)
/// - Screentone / halftone-filled bubbles via 5x5 pre-blur wall extraction (`"screentone_contour"`)
/// - Double / joined bubbles via Voronoi half-plane pixel splitting against `sibling_rects`
/// - Borderless / free-text areas (`"fallback_rect"`)
pub(crate) fn extract_bubble_mask(
    img: &RgbImage,
    rect: [i32; 4],
    sibling_rects: &[[i32; 4]],
) -> BubbleMaskData {
    let [x, y, w, h] = rect;
    let min_dim = w.min(h);
    if min_dim < 12 {
        return BubbleMaskData::fallback(rect);
    }
    let (img_w, img_h) = img.dimensions();
    let pad = ((w.max(h) as f32 * 0.90) as i32).clamp(110, 185);
    let x0 = (x - pad).max(0);
    let y0 = (y - pad).max(0);
    let x1 = (x + w + pad).min(img_w as i32);
    let y1 = (y + h + pad).min(img_h as i32);
    if x1 <= x0 || y1 <= y0 {
        return BubbleMaskData::fallback(rect);
    }
    let rw = (x1 - x0) as usize;
    let rh = (y1 - y0) as usize;
    let rx0 = (x - x0).max(0) as usize;
    let ry0 = (y - y0).max(0) as usize;
    let rx1 = (rx0 + w as usize).min(rw);
    let ry1 = (ry0 + h as usize).min(rh);

    let mut gray = vec![255u8; rw * rh];
    let mut bright_inner = 0usize;
    let mut inner_total = 0usize;
    for yy in 0..rh {
        for xx in 0..rw {
            let p = img.get_pixel((x0 as usize + xx) as u32, (y0 as usize + yy) as u32);
            let l = rgb_luma(p[0], p[1], p[2]);
            gray[yy * rw + xx] = l;
            if xx >= rx0 && xx < rx1 && yy >= ry0 && yy < ry1 {
                inner_total += 1;
                if l >= 205 {
                    bright_inner += 1;
                }
            }
        }
    }
    let bright_frac = if inner_total > 0 {
        bright_inner as f32 / inner_total as f32
    } else {
        0.0
    };

    let cy_c = (ry0 + (h as usize) / 2).min(rh - 1);
    let cx_c = (rx0 + (w as usize) / 2).min(rw - 1);
    let max_comp_area = ((18.0 * (w as f32) * (h as f32)) as usize).max(160_000);
    let roi_area = (rw * rh) as f32;

    let try_extract_cavity = |work_gray: &[u8], ink_thresh: u8, dilate_radii: &[usize]| -> Option<(Vec<u8>, (usize, usize, usize, usize, usize), usize)> {
        let ink: Vec<u8> = work_gray
            .iter()
            .map(|&g| if g < ink_thresh { 255 } else { 0 })
            .collect();
        let (labels, stats) = connected_components_8(&ink, rw, rh);
        let mut is_struct = vec![false; stats.len()];
        let mut dot_centers: Vec<(usize, usize)> = Vec::new();
        for (lbl, &(cx, cy, cw, ch, area)) in stats.iter().enumerate().skip(1) {
            let touches_outer = cx == 0 || cy == 0 || cx + cw >= rw || cy + ch >= rh;
            let out_l = rx0.saturating_sub(cx);
            let out_r = (cx + cw).saturating_sub(rx1);
            let out_t = ry0.saturating_sub(cy);
            let out_b = (cy + ch).saturating_sub(ry1);
            let outside = out_l.max(out_r).max(out_t).max(out_b);
            // Tiny isolated halftone/screentone dots inside a cloud bubble (like `HIRO!`) are NOT
            // structural walls; real bubble outlines and narration borders are continuous strokes
            // far larger than 8x8 px. Skipping tiny dots lets Stage 1 flood past screentone dots
            // straight to the real cloud outline without blurring thin narration borders.
            let is_tiny_dot = !touches_outer && cw <= 8 && ch <= 8 && area <= 42;
            if is_tiny_dot {
                if outside >= 4 {
                    dot_centers.push((cx + cw / 2, cy + ch / 2));
                }
                continue;
            }
            let is_long = (cw as f32 >= 0.72 * w as f32) || (ch as f32 >= 0.72 * h as f32);
            if touches_outer
                || outside >= 8
                || (is_long && outside >= 3)
                || (area as f32 > 0.35 * roi_area)
            {
                is_struct[lbl] = true;
            }
        }
        let struct_mask: Vec<u8> = labels
            .iter()
            .map(|&l| if l > 0 && is_struct[l as usize] { 255 } else { 0 })
            .collect();

        for &radius in dilate_radii {
            let wall = dilate_square(&struct_mask, rw, rh, radius);
            let open_space: Vec<u8> = wall.iter().map(|&v| if v == 0 { 255 } else { 0 }).collect();
            let (clabels, cstats) = connected_components_8(&open_space, rw, rh);
            let mut center_lbl = clabels[cy_c * rw + cx_c];
            if center_lbl == 0 {
                let mut counts: std::collections::HashMap<i32, usize> =
                    std::collections::HashMap::new();
                for yy in ry0..ry1 {
                    for xx in rx0..rx1 {
                        let l = clabels[yy * rw + xx];
                        if l > 0 {
                            *counts.entry(l).or_insert(0) += 1;
                        }
                    }
                }
                if let Some((&best_l, _)) = counts.iter().max_by_key(|(_, &c)| c) {
                    center_lbl = best_l;
                } else {
                    continue;
                }
            }
            let st = cstats[center_lbl as usize];
            let comp: Vec<u8> = clabels
                .iter()
                .map(|&l| if l == center_lbl { 255 } else { 0 })
                .collect();
            let touch_top = (0..rw).any(|xx| comp[xx] > 0) as usize;
            let touch_bot = (0..rw).any(|xx| comp[(rh - 1) * rw + xx] > 0) as usize;
            let touch_left = (0..rh).any(|yy| comp[yy * rw] > 0) as usize;
            let touch_right = (0..rh).any(|yy| comp[yy * rw + (rw - 1)] > 0) as usize;
            let edge_touches = touch_top + touch_bot + touch_left + touch_right;
            // Allow up to 2 touching ROI edges (e.g. half-cut bubble at panel corner), reject open leaks
            if edge_touches <= 2 && st.4 <= max_comp_area && st.2 >= 16 && st.3 >= 16 {
                // Verify the cavity actually encloses a meaningful share of the text box
                let mut covered = 0usize;
                for yy in ry0..ry1 {
                    for xx in rx0..rx1 {
                        if comp[yy * rw + xx] > 0 {
                            covered += 1;
                        }
                    }
                }
                if covered as f32 >= 0.45 * inner_total.max(1) as f32 {
                    let dots_inside = dot_centers
                        .iter()
                        .filter(|&&(dx, dy)| comp[dy * rw + dx] > 0)
                        .count();
                    return Some((comp, st, dots_inside));
                }
            }
        }
        None
    };

    // Stage 1: standard bright or dot-halftone speech bubble (isolated tiny dots are ignored
    // as walls so halftone clouds with white text halos flood cleanly to the real cloud border).
    let mut source_tag = "contour";
    let mut cavity = if bright_frac >= 0.45 {
        try_extract_cavity(&gray, 175, &[1, 2, 3])
    } else {
        None
    };
    if let Some((_, _, dots_inside)) = cavity {
        if dots_inside >= 12 {
            source_tag = "screentone_contour";
        }
    }

    // Stage 2: dense/connected screentone-filled bubble fallback via 5x5 box blur wall extraction
    if cavity.is_none() {
        let blurred = box_blur_gray(&gray, rw, rh, 2);
        if let Some(found) = try_extract_cavity(&blurred, 118, &[1, 2, 3]) {
            source_tag = "screentone_contour";
            cavity = Some(found);
        }
    }

    let Some((matched_comp, (_bx_c, _by_c, bw_c, bh_c, comp_area), _dots_inside)) = cavity else {
        return BubbleMaskData::fallback(rect);
    };

    // Strip speech tail with morphological opening (keep sharp rectangles intact)
    let rectangularity = comp_area as f32 / (bw_c * bh_c).max(1) as f32;
    let mut body_mask = matched_comp;
    if rectangularity < 0.89 {
        let tk = ((bw_c.min(bh_c) / 4) | 1).clamp(5, 19);
        let core = morph_open_ellipse(&body_mask, rw, rh, tk);
        let (core_labels, core_stats) = connected_components_8(&core, rw, rh);
        let seed_lbl = core_labels[cy_c * rw + cx_c];
        let picked = if seed_lbl > 0 {
            Some((seed_lbl as usize, core_stats[seed_lbl as usize]))
        } else {
            core_stats
                .iter()
                .enumerate()
                .skip(1)
                .max_by_key(|(_, s)| s.4)
                .map(|(i, &s)| (i, s))
        };
        if let Some((best_lbl, st)) = picked {
            if st.4 as f32 >= 0.45 * comp_area as f32 {
                body_mask = core_labels
                    .iter()
                    .map(|&l| if l == best_lbl as i32 { 255 } else { 0 })
                    .collect();
            }
        }
    }

    // Pixel-level double-bubble splitting against sibling_rects (Voronoi half-plane + keep seed lobe)
    if !sibling_rects.is_empty() {
        // Detect rectilinear / stepped rectangular narration boxes (axis-aligned straight walls)
        // so merged stepped narration boxes (e.g. DIA GANTENG + PACAR TERBAIK) split cleanly along
        // a horizontal or vertical line rather than a diagonal slash across corners.
        let mut perim_px = 0usize;
        let mut straight_px = 0usize;
        for yy in 1..(rh.saturating_sub(1)) {
            let row = yy * rw;
            for xx in 1..(rw.saturating_sub(1)) {
                if body_mask[row + xx] == 0 {
                    continue;
                }
                let l = body_mask[row + xx - 1] > 0;
                let r = body_mask[row + xx + 1] > 0;
                let u = body_mask[row - rw + xx] > 0;
                let d = body_mask[row + rw + xx] > 0;
                if l && r && u && d {
                    continue;
                }
                perim_px += 1;
                // A pixel on a straight vertical wall has (u && d) && !(l && r);
                // a pixel on a straight horizontal wall has (l && r) && !(u && d).
                if (u && d && l != r) || (l && r && u != d) {
                    straight_px += 1;
                }
            }
        }
        let is_rectilinear_box =
            perim_px >= 40 && (straight_px as f32 / perim_px as f32) >= 0.80;

        let ax = x as f32 + w as f32 * 0.5;
        let ay = y as f32 + h as f32 * 0.5;
        let mut modified = false;
        for &sib in sibling_rects {
            let [sx, sy, sw, sh] = sib;
            if sw <= 0 || sh <= 0 {
                continue;
            }
            // Skip self / strongly overlapping sibling
            if rect_overlap(rect, sib).1 >= 0.35 {
                continue;
            }
            // Only split against nearby siblings intersecting the ROI
            if sx + sw < x0 - 24 || sx > x1 + 24 || sy + sh < y0 - 24 || sy > y1 + 24 {
                continue;
            }
            // Voronoi split ONLY when the sibling genuinely shares this connected `body_mask`
            // (true merged/double bubble). Adjacent separate bubbles or rectangular narration boxes
            // separated by a real black wall must NEVER be diagonally sliced.
            let sx0 = (sx - x0).max(0) as usize;
            let sy0 = (sy - y0).max(0) as usize;
            let sx1 = (sx + sw - x0).clamp(0, rw as i32) as usize;
            let sy1 = (sy + sh - y0).clamp(0, rh as i32) as usize;
            if sx1 <= sx0 || sy1 <= sy0 {
                continue;
            }
            let scx = ((sx0 + sx1) / 2).min(rw - 1);
            let scy = ((sy0 + sy1) / 2).min(rh - 1);
            let sib_area = ((sx1 - sx0) * (sy1 - sy0)).max(1);
            let mut sib_in_body = 0usize;
            for yy in sy0..sy1 {
                let row = yy * rw;
                for xx in sx0..sx1 {
                    if body_mask[row + xx] > 0 {
                        sib_in_body += 1;
                    }
                }
            }
            let shares_cavity =
                body_mask[scy * rw + scx] > 0 || (sib_in_body as f32 >= 0.15 * sib_area as f32);
            if !shares_cavity {
                continue;
            }
            let bx = sx as f32 + sw as f32 * 0.5;
            let by = sy as f32 + sh as f32 * 0.5;
            let vx = bx - ax;
            let vy = by - ay;
            let dist = vx.hypot(vy);
            if dist < 8.0 {
                continue;
            }
            let mx = (ax + bx) * 0.5;
            let my = (ay + by) * 0.5;
            let (nx, ny) = if is_rectilinear_box {
                // For merged stepped rectangular narration boxes (e.g. DIA GANTENG + PACAR TERBAIK),
                // test pure horizontal vs pure vertical split and pick whichever yields a cleaner
                // rectangular lobe (higher area / bbox_area) without clipping our own seed center.
                let eval_axis_split = |cand_nx: f32, cand_ny: f32| -> f32 {
                    let mut min_x = rw;
                    let mut max_x = 0usize;
                    let mut min_y = rh;
                    let mut max_y = 0usize;
                    let mut cnt = 0usize;
                    let mut kept_own = 0usize;
                    for yy in 0..rh {
                        let py = (y0 + yy as i32) as f32;
                        let row = yy * rw;
                        for xx in 0..rw {
                            if body_mask[row + xx] == 0 {
                                continue;
                            }
                            let px = (x0 + xx as i32) as f32;
                            let proj = (px - mx) * cand_nx + (py - my) * cand_ny;
                            if proj <= -2.0 {
                                cnt += 1;
                                min_x = min_x.min(xx);
                                max_x = max_x.max(xx);
                                min_y = min_y.min(yy);
                                max_y = max_y.max(yy);
                                if xx >= rx0 && xx < rx1 && yy >= ry0 && yy < ry1 {
                                    kept_own += 1;
                                }
                            }
                        }
                    }
                    if cnt < 100 || max_x <= min_x + 4 || max_y <= min_y + 4 {
                        return -1.0;
                    }
                    let rect_fill = cnt as f32 / ((max_x - min_x + 1) * (max_y - min_y + 1)) as f32;
                    let own_cov = kept_own as f32 / inner_total.max(1) as f32;
                    rect_fill + 0.5 * own_cov
                };
                let score_h = if vy.abs() >= 10.0 {
                    eval_axis_split(0.0, if vy >= 0.0 { 1.0 } else { -1.0 })
                } else {
                    -1.0
                };
                let score_v = if vx.abs() >= 10.0 {
                    eval_axis_split(if vx >= 0.0 { 1.0 } else { -1.0 }, 0.0)
                } else {
                    -1.0
                };
                if score_v > score_h {
                    (if vx >= 0.0 { 1.0 } else { -1.0 }, 0.0)
                } else if score_h >= 0.0 {
                    (0.0, if vy >= 0.0 { 1.0 } else { -1.0 })
                } else {
                    (vx / dist, vy / dist)
                }
            } else {
                (vx / dist, vy / dist)
            };
            for yy in 0..rh {
                let py = (y0 + yy as i32) as f32;
                let row = yy * rw;
                for xx in 0..rw {
                    if body_mask[row + xx] == 0 {
                        continue;
                    }
                    let px = (x0 + xx as i32) as f32;
                    let proj = (px - mx) * nx + (py - my) * ny;
                    if proj > -2.0 {
                        body_mask[row + xx] = 0;
                        modified = true;
                    }
                }
            }
        }
        if modified {
            let (cl, cs) = connected_components_8(&body_mask, rw, rh);
            let mut keep_lbl = cl[cy_c * rw + cx_c];
            if keep_lbl == 0 {
                keep_lbl = cs
                    .iter()
                    .enumerate()
                    .skip(1)
                    .max_by_key(|(_, s)| s.4)
                    .map(|(i, _)| i as i32)
                    .unwrap_or(0);
            }
            if keep_lbl > 0 {
                body_mask = cl
                    .iter()
                    .map(|&l| if l == keep_lbl { 255 } else { 0 })
                    .collect();
            }
        }
    }

    // Tight-crop the mask grid to the non-zero body_mask bounds (+2px margin) for compactness & speed
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (rw, rh, 0usize, 0usize);
    let mut body_px = 0usize;
    for yy in 0..rh {
        let row = yy * rw;
        for xx in 0..rw {
            if body_mask[row + xx] > 0 {
                body_px += 1;
                min_x = min_x.min(xx);
                min_y = min_y.min(yy);
                max_x = max_x.max(xx);
                max_y = max_y.max(yy);
            }
        }
    }
    if body_px < 120 || max_x <= min_x + 8 || max_y <= min_y + 8 {
        return BubbleMaskData::fallback(rect);
    }

    let cx0 = min_x.saturating_sub(2);
    let cy0 = min_y.saturating_sub(2);
    let cx1 = (max_x + 3).min(rw);
    let cy1 = (max_y + 3).min(rh);
    let cw = cx1 - cx0;
    let ch = cy1 - cy0;
    let mut cropped = vec![0u8; cw * ch];
    for yy in 0..ch {
        let src_row = (cy0 + yy) * rw + cx0;
        let dst_row = yy * cw;
        cropped[dst_row..dst_row + cw].copy_from_slice(&body_mask[src_row..src_row + cw]);
    }
    let dist_to_wall = compute_edt_2d(&cropped, cw, ch);

    BubbleMaskData {
        origin_x: x0 + cx0 as i32,
        origin_y: y0 + cy0 as i32,
        width: cw,
        height: ch,
        dist_to_wall,
        mask_source: source_tag.to_string(),
    }
}

/// Detect non-lexical pure-dot / vertical-ellipsis bubbles (e.g. `⋮⋮⋮⋮`, `........`, `......?`)
/// so Auto-Clean preserves the original manga dots intact and Manual Bridge skips them instead
/// of leaving empty erased bubbles or horizontal dots.
pub(crate) fn is_non_lexical_symbol_crop(img: &RgbImage, rect: [i32; 4]) -> bool {
    let (iw, ih) = img.dimensions();
    let x0 = rect[0].max(0) as u32;
    let y0 = rect[1].max(0) as u32;
    let w = (rect[2].max(1) as u32).min(iw.saturating_sub(x0)) as usize;
    let h = (rect[3].max(1) as u32).min(ih.saturating_sub(y0)) as usize;
    if w < 6 || h < 6 {
        return false;
    }

    let mut ink = vec![0u8; w * h];
    let mut bright = 0usize;
    for yy in 0..h {
        for xx in 0..w {
            let p = img.get_pixel(x0 + xx as u32, y0 + yy as u32);
            let l = rgb_luma(p[0], p[1], p[2]);
            if l >= 200 {
                bright += 1;
            }
            if l < 155 {
                ink[yy * w + xx] = 255;
            }
        }
    }
    if (bright as f32 / (w * h) as f32) < 0.55 {
        return false;
    }

    let (_labels, stats) = connected_components_8(&ink, w, h);
    // Keep only isolated interior components (ignore bubble wall edges touching crop border)
    let mut comps: Vec<(usize, usize, usize, usize, usize)> = Vec::new();
    for &(cx, cy, cw, ch, area) in stats.iter().skip(1) {
        if area < 3 {
            continue;
        }
        let touches_border = cx == 0 || cy == 0 || cx + cw >= w || cy + ch >= h;
        if touches_border && (cw >= w / 2 || ch >= h / 2 || area > (w * h) / 6) {
            continue;
        }
        comps.push((cx, cy, cw, ch, area));
    }
    if comps.len() < 3 {
        return false;
    }

    let mut dot_count = 0usize;
    let mut dot_area = 0usize;
    let mut non_dot_area = 0usize;
    let mut dot_min_y = f32::MAX;
    let mut dot_max_y = f32::MIN;
    let mut non_dot_cy = 0.0f32;
    let mut min_cx = f32::MAX;
    let mut max_cx = f32::MIN;
    let mut min_cy = f32::MAX;
    let mut max_cy = f32::MIN;

    for &(cx, cy, cw, ch, area) in &comps {
        let mid_x = cx as f32 + cw as f32 * 0.5;
        let mid_y = cy as f32 + ch as f32 * 0.5;
        min_cx = min_cx.min(mid_x);
        max_cx = max_cx.max(mid_x);
        min_cy = min_cy.min(mid_y);
        max_cy = max_cy.max(mid_y);

        let fill = area as f32 / (cw * ch).max(1) as f32;
        let aspect = cw as f32 / ch.max(1) as f32;
        if cw <= 13 && ch <= 13 && cw >= 2 && ch >= 2 && area <= 115 && fill >= 0.42 && (0.45..=2.2).contains(&aspect) {
            dot_count += 1;
            dot_area += area;
            dot_min_y = dot_min_y.min(mid_y);
            dot_max_y = dot_max_y.max(mid_y);
        } else {
            non_dot_area += area;
            non_dot_cy = mid_y;
        }
    }

    let x_spread = (max_cx - min_cx).max(0.0);
    let y_spread = (max_cy - min_cy).max(0.0);
    let col_aligned = y_spread >= 14.0 && x_spread <= (h as f32 * 0.25).clamp(12.0, 22.0);
    let row_aligned = x_spread >= 14.0 && y_spread <= (w as f32 * 0.25).clamp(12.0, 22.0);
    if !col_aligned && !row_aligned {
        return false;
    }

    let non_dots = comps.len().saturating_sub(dot_count);
    if dot_count < 3 {
        return false;
    }
    if non_dots == 0 {
        // Pure dots (`⋮⋮⋮⋮`, `........`)
        return true;
    }
    // Dots + single trailing `?` or `!` stem (`......?`, `......!`):
    // Must be vertically aligned with >= 4 dots, ONLY 1 non-dot stroke, positioned at the
    // trailing bottom end (NOT real hiragana/kanji characters like `えと…` sitting above `…`),
    // and the single punctuation stroke must not dwarf the dot ink area.
    col_aligned
        && non_dots == 1
        && dot_count >= 4
        && non_dot_cy > (dot_min_y + dot_max_y) * 0.5
        && (non_dot_area as f32) <= (dot_area.max(1) as f32) * 1.45
}

/// Checks whether a small `label == 2` Ogkalu detection (e.g. a narrow oval `えと…` speech bubble
/// misclassified as free text) genuinely sits inside a compact, fully enclosed white speech bubble
/// cavity so Bubble Mode (`Shima`) recovers it without flooding unenclosed background SFX.
pub(crate) fn is_enclosed_speech_bubble(img: &RgbImage, rect: [i32; 4]) -> bool {
    let [x, y, w, h] = rect;
    if w < 8 || h < 8 {
        return false;
    }
    let (img_w, img_h) = img.dimensions();
    let pad = ((w.max(h) as f32 * 0.85) as i32).clamp(64, 140);
    let x0 = (x - pad).max(0);
    let y0 = (y - pad).max(0);
    let x1 = (x + w + pad).min(img_w as i32);
    let y1 = (y + h + pad).min(img_h as i32);
    if x1 <= x0 || y1 <= y0 {
        return false;
    }
    let rw = (x1 - x0) as usize;
    let rh = (y1 - y0) as usize;
    let rx0 = (x - x0).max(0) as usize;
    let ry0 = (y - y0).max(0) as usize;
    let rx1 = (rx0 + w as usize).min(rw);
    let ry1 = (ry0 + h as usize).min(rh);
    let inner_total = ((rx1 - rx0) * (ry1 - ry0)).max(1);

    let mut gray = vec![255u8; rw * rh];
    let mut bright_inner = 0usize;
    for yy in 0..rh {
        for xx in 0..rw {
            let p = img.get_pixel((x0 as usize + xx) as u32, (y0 as usize + yy) as u32);
            let l = rgb_luma(p[0], p[1], p[2]);
            gray[yy * rw + xx] = l;
            if xx >= rx0 && xx < rx1 && yy >= ry0 && yy < ry1 && l >= 205 {
                bright_inner += 1;
            }
        }
    }
    if (bright_inner as f32 / inner_total as f32) < 0.50 {
        return false;
    }

    let ink: Vec<u8> = gray.iter().map(|&g| if g < 175 { 255 } else { 0 }).collect();
    let (labels, stats) = connected_components_8(&ink, rw, rh);
    let roi_area = (rw * rh) as f32;
    let mut is_struct = vec![false; stats.len()];
    for (lbl, &(cx, cy, cw, ch, area)) in stats.iter().enumerate().skip(1) {
        let touches_outer = cx == 0 || cy == 0 || cx + cw >= rw || cy + ch >= rh;
        let out_l = rx0.saturating_sub(cx);
        let out_r = (cx + cw).saturating_sub(rx1);
        let out_t = ry0.saturating_sub(cy);
        let out_b = (cy + ch).saturating_sub(ry1);
        let outside = out_l.max(out_r).max(out_t).max(out_b);
        let is_long = (cw as f32 >= 0.72 * w as f32) || (ch as f32 >= 0.72 * h as f32);
        if touches_outer || outside >= 8 || (is_long && outside >= 3) || (area as f32 > 0.35 * roi_area) {
            is_struct[lbl] = true;
        }
    }
    let struct_mask: Vec<u8> = labels
        .iter()
        .map(|&l| if l > 0 && is_struct[l as usize] { 255 } else { 0 })
        .collect();

    let cy_c = (ry0 + (h as usize) / 2).min(rh - 1);
    let cx_c = (rx0 + (w as usize) / 2).min(rw - 1);
    let max_comp_area = ((14.0 * (w as f32) * (h as f32)) as usize).clamp(3_000, 42_000);

    for radius in [1usize, 2usize] {
        let wall = dilate_square(&struct_mask, rw, rh, radius);
        let open_space: Vec<u8> = wall.iter().map(|&v| if v == 0 { 255 } else { 0 }).collect();
        let (clabels, cstats) = connected_components_8(&open_space, rw, rh);
        let mut center_lbl = clabels[cy_c * rw + cx_c];
        if center_lbl == 0 {
            let mut counts: std::collections::HashMap<i32, usize> = std::collections::HashMap::new();
            for yy in ry0..ry1 {
                for xx in rx0..rx1 {
                    let l = clabels[yy * rw + xx];
                    if l > 0 {
                        *counts.entry(l).or_insert(0) += 1;
                    }
                }
            }
            if let Some((&best_l, _)) = counts.iter().max_by_key(|(_, &c)| c) {
                center_lbl = best_l;
            } else {
                continue;
            }
        }
        let st = cstats[center_lbl as usize];
        let comp: Vec<u8> = clabels
            .iter()
            .map(|&l| if l == center_lbl { 255 } else { 0 })
            .collect();
        let touch_top = (0..rw).any(|xx| comp[xx] > 0) as usize;
        let touch_bot = (0..rw).any(|xx| comp[(rh - 1) * rw + xx] > 0) as usize;
        let touch_left = (0..rh).any(|yy| comp[yy * rw] > 0) as usize;
        let touch_right = (0..rh).any(|yy| comp[yy * rw + (rw - 1)] > 0) as usize;
        if touch_top + touch_bot + touch_left + touch_right == 0
            && st.4 <= max_comp_area
            && st.2 >= 14
            && st.3 >= 14
        {
            let mut covered = 0usize;
            for yy in ry0..ry1 {
                for xx in rx0..rx1 {
                    if comp[yy * rw + xx] > 0 {
                        covered += 1;
                    }
                }
            }
            if covered as f32 >= 0.55 * inner_total as f32 {
                return true;
            }
        }
    }
    false
}

/// Returns true for pure punctuation / ellipsis / musical-note non-translatable text.
pub(crate) fn is_non_lexical_text(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    trimmed.chars().all(|c| {
        c.is_whitespace()
            || matches!(
                c,
                '.' | '…'
                    | '!'
                    | '?'
                    | '-'
                    | '—'
                    | '–'
                    | '―'
                    | '~'
                    | '・'
                    | '。'
                    | '、'
                    | '「'
                    | '」'
                    | '『'
                    | '』'
                    | '('
                    | ')'
                    | '['
                    | ']'
                    | '！'
                    | '？'
                    | '♪'
                    | '♫'
                    | '♩'
                    | '♬'
                    | '♡'
                    | '♥'
                    | '★'
                    | '☆'
            )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn detects_vertical_ellipsis_dots_but_not_real_text() {
        // Synthetic vertical bubble with 8 round dots stacked in a column (like Screenshot 5/6)
        let mut img = RgbImage::from_pixel(60, 180, Rgb([255, 255, 255]));
        for i in 0..8 {
            let cy = 20 + i * 18;
            for dy in -2i32..=2 {
                for dx in -2i32..=2 {
                    if dx * dx + dy * dy <= 5 {
                        img.put_pixel((30 + dx) as u32, (cy + dy) as u32, Rgb([15, 15, 15]));
                    }
                }
            }
        }
        assert!(is_non_lexical_symbol_crop(&img, [4, 4, 52, 172]));

        // Synthetic wide block of regular letter strokes (not tiny round dots) must NOT trigger
        let mut text_img = RgbImage::from_pixel(120, 80, Rgb([255, 255, 255]));
        for x in [18u32, 42, 66, 90] {
            for y in 20..44 {
                text_img.put_pixel(x, y, Rgb([15, 15, 15]));
                text_img.put_pixel(x + 1, y, Rgb([15, 15, 15]));
            }
            for xx in x..x + 14 {
                text_img.put_pixel(xx, 32, Rgb([15, 15, 15]));
            }
        }
        assert!(!is_non_lexical_symbol_crop(&text_img, [4, 4, 112, 72]));

        // Vertical hiragana + ellipsis (`えと…`): top dot of `え` + 2 hiragana strokes + 3 ellipsis dots.
        // MUST return false so real dialogue like `えと…` is NEVER skipped from cleaning!
        let mut eto_img = RgbImage::from_pixel(56, 160, Rgb([255, 255, 255]));
        // Small top stroke of `え` (dot-like)
        for dy in 0..4u32 {
            for dx in 0..6u32 {
                eto_img.put_pixel(25 + dx, 14 + dy, Rgb([15, 15, 15]));
            }
        }
        // Main body of `え` (non-dot stroke ~18x18)
        for y in 22..40u32 {
            eto_img.put_pixel(28, y, Rgb([15, 15, 15]));
            eto_img.put_pixel(29, y, Rgb([15, 15, 15]));
        }
        for x in 19..38u32 {
            eto_img.put_pixel(x, 23, Rgb([15, 15, 15]));
            eto_img.put_pixel(x, 38, Rgb([15, 15, 15]));
        }
        // Character `と` (non-dot stroke ~16x18)
        for y in 52..70u32 {
            eto_img.put_pixel(26, y, Rgb([15, 15, 15]));
            eto_img.put_pixel(27, y, Rgb([15, 15, 15]));
        }
        for x in 22..36u32 {
            eto_img.put_pixel(x, 68, Rgb([15, 15, 15]));
            eto_img.put_pixel(x, 69, Rgb([15, 15, 15]));
        }
        // 3 vertical ellipsis dots (`…`) below `えと`
        for i in 0..3u32 {
            let cy = 92 + i * 16;
            for dy in 0..5u32 {
                for dx in 0..5u32 {
                    eto_img.put_pixel(26 + dx, cy + dy, Rgb([15, 15, 15]));
                }
            }
        }
        assert!(
            !is_non_lexical_symbol_crop(&eto_img, [4, 4, 48, 152]),
            "Vertical Japanese dialogue `えと…` must NOT be mistaken for pure ellipsis dots"
        );

        // Genuine `......?` (5 vertical dots + compact `?` stem at bottom) MUST still be preserved
        let mut qdots_img = RgbImage::from_pixel(56, 170, Rgb([255, 255, 255]));
        for i in 0..5u32 {
            let cy = 16 + i * 18;
            for dy in 0..5u32 {
                for dx in 0..5u32 {
                    qdots_img.put_pixel(26 + dx, cy + dy, Rgb([15, 15, 15]));
                }
            }
        }
        // Compact `?` upper curve at bottom (1 non-dot component, below the dots)
        for x in 24..33u32 {
            qdots_img.put_pixel(x, 114, Rgb([15, 15, 15]));
            qdots_img.put_pixel(x, 115, Rgb([15, 15, 15]));
        }
        for y in 115..128u32 {
            qdots_img.put_pixel(31, y, Rgb([15, 15, 15]));
            qdots_img.put_pixel(32, y, Rgb([15, 15, 15]));
        }
        // Bottom dot of `?`
        for dy in 0..5u32 {
            for dx in 0..5u32 {
                qdots_img.put_pixel(29 + dx, 134 + dy, Rgb([15, 15, 15]));
            }
        }
        assert!(
            is_non_lexical_symbol_crop(&qdots_img, [4, 4, 48, 162]),
            "Genuine vertical `......?` should still be preserved"
        );
    }

    #[test]
    fn bubble_fit_never_leaks_past_top_wall_through_side_gap_into_white_panel() {
        // Reproduces Screenshot 4 (boxes 05 & 12): an enclosed white panel region sits above
        // an oval speech bubble, connected via a small side gap where an adjacent bubble joins.
        let mut img = RgbImage::from_pixel(320, 340, Rgb([255, 255, 255]));
        // Outer panel border box (x=20..300, y=20..320)
        for x in 20..=300u32 {
            img.put_pixel(x, 20, Rgb([15, 15, 15]));
            img.put_pixel(x, 21, Rgb([15, 15, 15]));
            img.put_pixel(x, 319, Rgb([15, 15, 15]));
            img.put_pixel(x, 320, Rgb([15, 15, 15]));
        }
        for y in 20..=320u32 {
            img.put_pixel(20, y, Rgb([15, 15, 15]));
            img.put_pixel(21, y, Rgb([15, 15, 15]));
            img.put_pixel(299, y, Rgb([15, 15, 15]));
            img.put_pixel(300, y, Rgb([15, 15, 15]));
        }
        // Speech bubble centered at (140, 200), rx=68, ry=88 (top wall apex at y=112)
        // Leave a 10px open gap on the upper-right side (around x=195..210, y=135..152) where
        // a sibling bubble attaches so flood-fill leaks upward into the white panel space (y=22..111).
        for y in 95..305i32 {
            for x in 55..225i32 {
                let dx = (x - 140) as f32 / 68.0;
                let dy = (y - 200) as f32 / 88.0;
                let d = dx * dx + dy * dy;
                let side_gap = x > 190 && y > 132 && y < 158;
                if (0.91..=1.07).contains(&d) && !side_gap {
                    img.put_pixel(x as u32, y as u32, Rgb([15, 15, 15]));
                }
            }
        }
        // Text inside bubble center
        for y in 155..245u32 {
            for x in 105..175u32 {
                if (x % 9 == 0) && (y % 11 < 6) {
                    img.put_pixel(x, y, Rgb([20, 20, 20]));
                }
            }
        }

        let tight = [100, 150, 80, 100];
        let (fitted, _, _) = fit_region_to_bubble_shape(&img, tight, &[]);
        assert!(
            fitted[1] >= 108,
            "Fitted box must NOT leak past bubble top wall (y≈112) into white panel above, got fitted={fitted:?}"
        );
    }

    #[test]
    fn small_enclosed_bubble_is_recognized_while_loose_sfx_is_rejected() {
        // 1. Small enclosed vertical oval bubble (`えと…`-sized)
        let mut enclosed = RgbImage::from_pixel(220, 240, Rgb([255, 255, 255]));
        for y in 40..200i32 {
            for x in 60..160i32 {
                let dx = (x - 110) as f32 / 24.0;
                let dy = (y - 120) as f32 / 52.0;
                let d = dx * dx + dy * dy;
                if (0.86..=1.14).contains(&d) {
                    enclosed.put_pixel(x as u32, y as u32, Rgb([15, 15, 15]));
                }
            }
        }
        // Vertical glyph inside
        for y in 95..145u32 {
            enclosed.put_pixel(110, y, Rgb([20, 20, 20]));
            enclosed.put_pixel(111, y, Rgb([20, 20, 20]));
        }
        assert!(
            is_enclosed_speech_bubble(&enclosed, [98, 90, 24, 60]),
            "Small enclosed speech bubble must be recognized in Shima/Bubble Mode"
        );

        // 2. Open unenclosed SFX floating on plain white page (no surrounding oval wall)
        let mut open_sfx = RgbImage::from_pixel(300, 300, Rgb([255, 255, 255]));
        for y in 120..170u32 {
            open_sfx.put_pixel(150, y, Rgb([20, 20, 20]));
            open_sfx.put_pixel(151, y, Rgb([20, 20, 20]));
        }
        assert!(
            !is_enclosed_speech_bubble(&open_sfx, [138, 118, 26, 56]),
            "Loose unenclosed SFX must NOT be treated as an enclosed speech bubble"
        );
    }

    #[test]
    fn fits_tight_box_to_enclosed_oval_bubble_with_rounded_corners() {
        let mut img = RgbImage::from_pixel(220, 220, Rgb([255, 255, 255]));
        // Draw dark oval bubble wall centered at (110,110), rx=65, ry=80
        for y in 0..220i32 {
            for x in 0..220i32 {
                let dx = (x - 110) as f32 / 65.0;
                let dy = (y - 110) as f32 / 80.0;
                let d = dx * dx + dy * dy;
                if (0.88..=1.08).contains(&d) {
                    img.put_pixel(x as u32, y as u32, Rgb([15, 15, 15]));
                }
            }
        }
        // Small glyph block inside center
        for y in 95..125 {
            for x in 90..130 {
                if (x + y) % 4 == 0 {
                    img.put_pixel(x, y, Rgb([20, 20, 20]));
                }
            }
        }
        let tight = [88, 92, 44, 36];
        let (fitted, shape, rad) = fit_region_to_bubble_shape(&img, tight, &[]);
        assert_eq!(shape, "rounded");
        assert!(rad.unwrap_or(0.0) >= 8.0, "oval bubble should get rounded corner radius, got {rad:?}");
        assert!(
            fitted[2] > tight[2] + 30 && fitted[3] > tight[3] + 40,
            "tight text box should expand to hug oval bubble interior, got {fitted:?}"
        );
    }

    #[test]
    fn extract_bubble_mask_strips_tail_and_handles_screentone() {
        // 1. Oval bubble with a protruding narrow tail at bottom-right
        let mut img = RgbImage::from_pixel(240, 260, Rgb([255, 255, 255]));
        for y in 0..260i32 {
            for x in 0..240i32 {
                let dx = (x - 110) as f32 / 60.0;
                let dy = (y - 110) as f32 / 75.0;
                let d = dx * dx + dy * dy;
                // Oval outline (leaving small opening for tail at bottom-right)
                let in_tail_mouth = x > 142 && x < 156 && y > 162 && y < 178;
                if (0.90..=1.10).contains(&d) && !in_tail_mouth {
                    img.put_pixel(x as u32, y as u32, Rgb([15, 15, 15]));
                }
            }
        }
        // Draw narrow tail walls extending to (185, 215)
        for t in 0..50i32 {
            let x_top = 152 + t * 33 / 50;
            let y_top = 166 + t * 48 / 50;
            let x_bot = 142 + t * 43 / 50;
            let y_bot = 176 + t * 38 / 50;
            for d in -1..=1 {
                img.put_pixel((x_top + d).clamp(0, 239) as u32, y_top.clamp(0, 259) as u32, Rgb([15, 15, 15]));
                img.put_pixel((x_bot + d).clamp(0, 239) as u32, y_bot.clamp(0, 259) as u32, Rgb([15, 15, 15]));
            }
        }
        let mask = extract_bubble_mask(&img, [65, 55, 90, 110], &[]);
        assert_eq!(mask.mask_source, "contour");
        // Center should have high distance to wall (> 45px), tail tip (180, 208) should be stripped (0.0)
        assert!(mask.dist_at_page(110, 110) >= 45.0, "center dist={}", mask.dist_at_page(110, 110));
        assert_eq!(mask.dist_at_page(180, 208), 0.0, "tail tip must be excluded from body_mask");

        // 2. Screentone-filled bubble (halftone dots inside dark oval wall)
        let mut st_img = RgbImage::from_pixel(220, 220, Rgb([255, 255, 255]));
        for y in 0..220i32 {
            for x in 0..220i32 {
                let dx = (x - 110) as f32 / 60.0;
                let dy = (y - 110) as f32 / 70.0;
                let d = dx * dx + dy * dy;
                if (0.88..=1.10).contains(&d) {
                    st_img.put_pixel(x as u32, y as u32, Rgb([10, 10, 10]));
                } else if d < 0.88 {
                    // Dense halftone dot pattern (period 3px -> bright_frac < 0.45)
                    let is_dot = (x % 3 == 0) || (y % 3 == 0);
                    let v = if is_dot { 145u8 } else { 245u8 };
                    st_img.put_pixel(x as u32, y as u32, Rgb([v, v, v]));
                }
            }
        }
        let st_mask = extract_bubble_mask(&st_img, [70, 60, 80, 100], &[]);
        assert_eq!(st_mask.mask_source, "screentone_contour");
        assert!(st_mask.dist_at_page(110, 110) >= 40.0);
    }

    #[test]
    fn screentone_with_white_halo_upgrades_without_breaking_narration_boxes_or_voronoi() {
        // 1. HIRO!-style cloud bubble: thick dark wall + halftone dot interior + white halo around text
        let mut hiro_img = RgbImage::from_pixel(260, 260, Rgb([255, 255, 255]));
        for y in 0..260i32 {
            for x in 0..260i32 {
                let dx = (x - 130) as f32 / 82.0;
                let dy = (y - 130) as f32 / 90.0;
                let d = dx * dx + dy * dy;
                if (0.86..=1.08).contains(&d) {
                    hiro_img.put_pixel(x as u32, y as u32, Rgb([10, 10, 10]));
                } else if d < 0.86 {
                    // Sparse halftone dot pattern (2x2 dots every 6px)
                    let is_dot = (x % 6) < 2 && (y % 6) < 2;
                    let v = if is_dot { 35u8 } else { 250u8 };
                    hiro_img.put_pixel(x as u32, y as u32, Rgb([v, v, v]));
                }
            }
        }
        // White text halo right in the center (no black border between halo and dots)
        for y in 110..150u32 {
            for x in 86..174u32 {
                hiro_img.put_pixel(x, y, Rgb([255, 255, 255]));
            }
        }
        let hiro_mask = extract_bubble_mask(&hiro_img, [86, 110, 88, 40], &[]);
        assert_eq!(
            hiro_mask.mask_source, "screentone_contour",
            "HIRO!-style white halo inside halftone cloud must upgrade to full screentone_contour"
        );
        assert!(
            hiro_mask.dist_at_page(130, 130) >= 60.0,
            "Full cloud interior should be recovered, got center dist={}",
            hiro_mask.dist_at_page(130, 130)
        );

        // 2. White rectangular narration box sitting ON TOP of dense halftone screentone panel
        // (like PEREMPUAN / AKU SUDAH BERPACARAN) must stay `contour` and NOT leak into screentone
        let mut narr_img = RgbImage::from_pixel(280, 300, Rgb([255, 255, 255]));
        // Fill panel background with halftone dots inside an outer dark frame
        for y in 10..290i32 {
            for x in 10..270i32 {
                let on_frame = x <= 14 || x >= 265 || y <= 14 || y >= 285;
                if on_frame {
                    narr_img.put_pixel(x as u32, y as u32, Rgb([10, 10, 10]));
                } else {
                    let is_dot = (x % 6) < 2 && (y % 6) < 2;
                    let v = if is_dot { 40u8 } else { 250u8 };
                    narr_img.put_pixel(x as u32, y as u32, Rgb([v, v, v]));
                }
            }
        }
        // Draw solid-bordered white narration box at [50, 50, 100, 180]
        for y in 50..230u32 {
            for x in 50..150u32 {
                let on_border = x < 52 || x >= 148 || y < 52 || y >= 228;
                let v = if on_border { 12u8 } else { 255u8 };
                narr_img.put_pixel(x, y, Rgb([v, v, v]));
            }
        }
        // Adjacent separate narration box at [152, 80, 90, 140] (separated by black wall)
        for y in 80..220u32 {
            for x in 152..242u32 {
                let on_border = x < 154 || x >= 240 || y < 82 || y >= 218;
                let v = if on_border { 12u8 } else { 255u8 };
                narr_img.put_pixel(x, y, Rgb([v, v, v]));
            }
        }
        let narr_mask = extract_bubble_mask(&narr_img, [54, 54, 92, 172], &[[156, 84, 82, 132]]);
        assert_eq!(
            narr_mask.mask_source, "contour",
            "White narration box on screentone panel must remain contour"
        );
        // Must NOT be diagonally cut at top-right or bottom-right corners near the sibling box!
        assert!(
            narr_mask.dist_at_page(135, 65) > 0.0 && narr_mask.dist_at_page(135, 215) > 0.0,
            "Adjacent separate narration box must NOT trigger diagonal Voronoi slicing"
        );
        // Must stay bounded inside narration box (not expanded into outer panel)
        assert_eq!(narr_mask.dist_at_page(165, 140), 0.0);

        // 3. True merged double speech bubble (no dividing black wall) MUST still split cleanly
        let mut dbl_img = RgbImage::from_pixel(300, 220, Rgb([255, 255, 255]));
        for y in 0..220i32 {
            for x in 0..300i32 {
                let d1 = ((x - 95) as f32 / 65.0).powi(2) + ((y - 110) as f32 / 70.0).powi(2);
                let d2 = ((x - 205) as f32 / 65.0).powi(2) + ((y - 110) as f32 / 70.0).powi(2);
                let inside = d1 < 0.90 || d2 < 0.90;
                let border = (d1 <= 1.08 || d2 <= 1.08) && !inside;
                if border {
                    dbl_img.put_pixel(x as u32, y as u32, Rgb([12, 12, 12]));
                }
            }
        }
        let left_mask = extract_bubble_mask(&dbl_img, [45, 60, 90, 100], &[[165, 60, 90, 100]]);
        assert_eq!(left_mask.mask_source, "contour");
        assert!(left_mask.dist_at_page(95, 110) >= 35.0);
        assert_eq!(
            left_mask.dist_at_page(205, 110),
            0.0,
            "True merged double bubble must be cleanly split by Voronoi half-plane"
        );
    }
}
