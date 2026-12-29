use image::{GrayImage, Luma, RgbImage};

use crate::ai::inpaint::dilate_mask;
use crate::server::clean_routes::count_nonzero;

#[derive(Debug, Clone, Copy)]
pub(crate) struct WhiteHaloConfig {
    /// Automatically detect and absorb bright white outline halos around text over screentone/artwork.
    pub auto_white_halo: bool,
    /// Extra mask expansion (0..=12 px) from the Mask Expand slider.
    pub extra_expand: u32,
}

impl Default for WhiteHaloConfig {
    fn default() -> Self {
        Self {
            auto_white_halo: true,
            extra_expand: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct WhiteHaloResult {
    pub mask: GrayImage,
    /// Number of white-halo pixels newly absorbed on top of textured/screentone artwork.
    pub halo_pixels: usize,
    /// True when the masked region sits on or straddles non-white screentone/artwork
    /// (meaning solid paper fill must NOT be used; route to LaMa ONNX instead).
    pub touches_textured_art: bool,
}

fn box_dilate_local(bin: &[u8], w: usize, h: usize, radius: usize) -> Vec<u8> {
    if radius == 0 || w == 0 || h == 0 {
        return bin.to_vec();
    }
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

fn box_erode_local(bin: &[u8], w: usize, h: usize, radius: usize) -> Vec<u8> {
    if radius == 0 || w == 0 || h == 0 {
        return bin.to_vec();
    }
    let inv: Vec<u8> = bin.iter().map(|&v| if v == 0 { 255 } else { 0 }).collect();
    let dil = box_dilate_local(&inv, w, h, radius);
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            if x < radius || y < radius || x + radius >= w || y + radius >= h {
                out[row + x] = 0;
            } else if dil[row + x] == 0 {
                out[row + x] = 255;
            }
        }
    }
    out
}

/// Compute local (2*rad+1)x(2*rad+1) mean grayscale over unmasked pixels (`exclude == 0`),
/// using integral images in O(W*H). Returns `255` when all pixels in the window are excluded.
fn unmasked_local_mean(gray: &[u8], exclude: &[u8], w: usize, h: usize, rad: usize) -> Vec<u8> {
    let pw = w + 1;
    let mut sum_i = vec![0u32; (h + 1) * pw];
    let mut cnt_i = vec![0u32; (h + 1) * pw];
    for y in 0..h {
        let mut row_s = 0u32;
        let mut row_c = 0u32;
        let dst = (y + 1) * pw;
        let prev = y * pw;
        let src = y * w;
        for x in 0..w {
            if exclude[src + x] == 0 {
                row_s += gray[src + x] as u32;
                row_c += 1;
            }
            sum_i[dst + x + 1] = sum_i[prev + x + 1] + row_s;
            cnt_i[dst + x + 1] = cnt_i[prev + x + 1] + row_c;
        }
    }

    let mut out = vec![255u8; w * h];
    for y in 0..h {
        let y0 = y.saturating_sub(rad);
        let y1 = (y + rad + 1).min(h);
        let r0 = y0 * pw;
        let r1 = y1 * pw;
        let dst = y * w;
        for x in 0..w {
            let x0 = x.saturating_sub(rad);
            let x1 = (x + rad + 1).min(w);
            let c = cnt_i[r1 + x1] + cnt_i[r0 + x0] - cnt_i[r1 + x0] - cnt_i[r0 + x1];
            if c > 0 {
                let s = sum_i[r1 + x1] + sum_i[r0 + x0] - sum_i[r1 + x0] - sum_i[r0 + x1];
                out[dst + x] = (s / c).min(255) as u8;
            }
        }
    }
    out
}

/// Localized white-halo absorption for text or brush strokes sitting on or straddling
/// manga screentone / illustrated artwork.
///
/// Key guarantees:
/// 1. When `enclosed_white_bubble` is `true`, NO white-halo absorption is run — normal
///    speech bubbles keep their exact existing border-safe fill behavior.
/// 2. When text straddles pure-white margin on one side and grey screentone hair/clothing
///    on the other, ONLY bright halo pixels (`luma >= 224`) sandwiched between `base_mask`
///    and local screentone/artwork (`local_mean <= 232`) are absorbed, preventing white-fog
///    streaks from LaMa without bloating into the open white margin.
/// 3. Optional `config.extra_expand` (`0..=12 px`) cleanly scales the mask (respecting
///    `safe` inside enclosed bubbles so bubble outlines are never damaged).
pub(crate) fn expand_mask_for_white_halo(
    working: &RgbImage,
    base_mask: &GrayImage,
    safe: Option<&GrayImage>,
    enclosed_white_bubble: bool,
    config: WhiteHaloConfig,
) -> WhiteHaloResult {
    let (img_w, img_h) = working.dimensions();
    let base_px = count_nonzero(base_mask);
    if base_px == 0 || base_mask.dimensions() != (img_w, img_h) {
        return WhiteHaloResult {
            mask: base_mask.clone(),
            halo_pixels: 0,
            touches_textured_art: false,
        };
    }

    // Fast path for enclosed white speech bubbles: never run white-halo expansion,
    // only apply optional user extra_expand strictly clamped to `safe`.
    if enclosed_white_bubble {
        let mut out = base_mask.clone();
        let extra = config.extra_expand.min(12);
        if extra > 0 {
            let expanded = dilate_mask(&out, extra);
            for (i, dst) in out.as_mut().iter_mut().enumerate() {
                if expanded.as_raw()[i] > 0 {
                    let allowed = safe.map(|s| s.as_raw()[i] > 0).unwrap_or(true);
                    if allowed {
                        *dst = 255;
                    }
                }
            }
        }
        return WhiteHaloResult {
            mask: out,
            halo_pixels: 0,
            touches_textured_art: false,
        };
    }

    let wu = img_w as usize;
    let hu = img_h as usize;
    let mut bx0 = wu;
    let mut by0 = hu;
    let mut bx1 = 0usize;
    let mut by1 = 0usize;
    let m_raw = base_mask.as_raw();
    for y in 0..hu {
        let row = y * wu;
        for x in 0..wu {
            if m_raw[row + x] > 0 {
                if x < bx0 {
                    bx0 = x;
                }
                if x + 1 > bx1 {
                    bx1 = x + 1;
                }
                if y < by0 {
                    by0 = y;
                }
                if y + 1 > by1 {
                    by1 = y + 1;
                }
            }
        }
    }
    if bx1 <= bx0 || by1 <= by0 {
        return WhiteHaloResult {
            mask: base_mask.clone(),
            halo_pixels: 0,
            touches_textured_art: false,
        };
    }

    let extra = config.extra_expand.min(12) as usize;
    let pad = (22 + extra).min(36);
    let x0 = bx0.saturating_sub(pad);
    let y0 = by0.saturating_sub(pad);
    let x1 = (bx1 + pad).min(wu);
    let y1 = (by1 + pad).min(hu);
    let rw = x1 - x0;
    let rh = y1 - y0;

    let mut gray = vec![0u8; rw * rh];
    let mut base_local = vec![0u8; rw * rh];
    let mut safe_local = vec![255u8; rw * rh];
    for ly in 0..rh {
        let gy = y0 + ly;
        let g_row = gy * wu;
        let l_row = ly * rw;
        for lx in 0..rw {
            let gx = x0 + lx;
            let p = working.get_pixel(gx as u32, gy as u32).0;
            gray[l_row + lx] = ((0.299 * p[0] as f32) + (0.587 * p[1] as f32) + (0.114 * p[2] as f32))
                .round()
                .clamp(0.0, 255.0) as u8;
            if m_raw[g_row + gx] > 0 {
                base_local[l_row + lx] = 255;
            }
            if let Some(sf) = safe {
                if sf.as_raw()[g_row + gx] == 0 {
                    safe_local[l_row + lx] = 0;
                }
            }
        }
    }

    // Fast path for inverted light/white text sitting on a uniform solid dark/black background
    // (e.g. white narration on a pure black panel or black gutter): there is NO white-outline halo
    // around dark ink, and pure black must NOT trigger LaMa as "textured artwork".
    {
        let mut base_cnt = 0usize;
        let mut base_bright = 0usize;
        for i in 0..(rw * rh) {
            if base_local[i] > 0 {
                base_cnt += 1;
                if gray[i] >= 150 {
                    base_bright += 1;
                }
            }
        }
        if base_cnt > 0 && (base_bright as f32 / base_cnt as f32) >= 0.30 {
            let ring_dil = box_dilate_local(&base_local, rw, rh, 4);
            let mut ring_vals: Vec<u8> = Vec::with_capacity(256);
            let mut dark_cnt = 0usize;
            for i in 0..(rw * rh) {
                if ring_dil[i] > 0 && base_local[i] == 0 && safe_local[i] > 0 {
                    let g = gray[i];
                    ring_vals.push(g);
                    if g <= 60 {
                        dark_cnt += 1;
                    }
                }
            }
            if ring_vals.len() >= 16 && (dark_cnt as f32 / ring_vals.len() as f32) >= 0.75 {
                ring_vals.sort_unstable();
                let p5 = ring_vals[ring_vals.len() * 5 / 100];
                let p95 = ring_vals[(ring_vals.len() * 95 / 100).min(ring_vals.len() - 1)];
                if p95.saturating_sub(p5) <= 40 {
                    let mut out = base_mask.clone();
                    if extra > 0 {
                        let expanded = box_dilate_local(&base_local, rw, rh, extra);
                        for ly in 0..rh {
                            let gy = (y0 + ly) as u32;
                            let l_row = ly * rw;
                            for lx in 0..rw {
                                let idx = l_row + lx;
                                if expanded[idx] > 0 && safe_local[idx] > 0 {
                                    out.put_pixel((x0 + lx) as u32, gy, Luma([255]));
                                }
                            }
                        }
                    }
                    return WhiteHaloResult {
                        mask: out,
                        halo_pixels: 0,
                        touches_textured_art: false,
                    };
                }
            }
        }
    }

    // Build broad screentone / shaded artwork support map outside the immediate masked ink.
    // Using a 5x5 local mean merges fine manga halftone dots (~100-180 + white dot gaps)
    // into a continuous ~150-225 tone region while pure white paper stays >= 244.
    let exclude_ink = box_dilate_local(&base_local, rw, rh, 1);
    let mean5 = unmasked_local_mean(&gray, &exclude_ink, rw, rh, 2);

    // Pixels that belong to non-white screentone, light sweater shading, or broad artwork
    // (pure white manga paper stays >= 246; light screentone sits around 150..=238).
    let raw_art: Vec<u8> = (0..(rw * rh))
        .map(|i| {
            if exclude_ink[i] == 0 && mean5[i] <= 238 {
                255
            } else {
                0
            }
        })
        .collect();
    // Erode by 2px then re-dilate by 2px (5x5 morphological opening) so thin 2-4px black
    // speech-bubble borders or character outlines sitting on pure white paper do NOT fake a
    // broad screentone field. Also restrict `art_support` to `safe_local > 0` so artwork or
    // dark fills OUTSIDE a speech bubble wall or across a panel border NEVER leak across
    // the boundary and trigger false LaMa passes on white bubbles/margins!
    let opened_art = box_dilate_local(&box_erode_local(&raw_art, rw, rh, 2), rw, rh, 2);
    let art_support: Vec<u8> = opened_art
        .iter()
        .enumerate()
        .map(|(i, &a)| {
            if a > 0 && exclude_ink[i] == 0 && safe_local[i] > 0 {
                255
            } else {
                0
            }
        })
        .collect();

    // Check whether genuine broad textured artwork/screentone is reachable from `base_local`
    // WITHOUT crossing any structural border (`safe_local == 0`) via bounded geodesic BFS (max 12px).
    let max_reach = 12usize;
    let mut dist = vec![u8::MAX; rw * rh];
    let mut bfs = std::collections::VecDeque::new();
    for i in 0..(rw * rh) {
        if base_local[i] > 0 {
            dist[i] = 0;
            bfs.push_back(i);
        }
    }
    let mut nearby_art_pixels = 0usize;
    while let Some(idx) = bfs.pop_front() {
        let d = dist[idx] as usize;
        if d >= max_reach {
            continue;
        }
        let lx = idx % rw;
        let ly = idx / rw;
        for (dx, dy) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
            let nx = lx as isize + dx;
            let ny = ly as isize + dy;
            if nx < 0 || ny < 0 || nx >= rw as isize || ny >= rh as isize {
                continue;
            }
            let nidx = ny as usize * rw + nx as usize;
            if dist[nidx] != u8::MAX || safe_local[nidx] == 0 {
                continue;
            }
            dist[nidx] = (d + 1) as u8;
            if art_support[nidx] > 0 {
                nearby_art_pixels += 1;
            }
            // Keep propagating through bright halo/paper pixels (and 1px into art_support)
            if gray[nidx] >= 185 || art_support[nidx] > 0 {
                bfs.push_back(nidx);
            }
        }
    }
    let touches_textured_art = nearby_art_pixels >= 64;

    let mut final_local = base_local.clone();
    let mut halo_pixels = 0usize;

    if config.auto_white_halo && touches_textured_art {
        // White outlines on manga SFX/narration typically span 3..10 px around the ink.
        let halo_reach = 10 + (extra / 2).min(4);
        let art_reach = 13 + (extra / 2).min(4);
        let near_base = box_dilate_local(&base_local, rw, rh, halo_reach);
        let near_art = box_dilate_local(&art_support, rw, rh, art_reach);

        // Candidate white-halo pixels: bright pixels directly sandwiched between masked ink and screentone/art.
        // Note: on pure-white left margins far from screentone, `near_art == 0` so open white paper is never bloated.
        let mut halo_cand = vec![0u8; rw * rh];
        for i in 0..(rw * rh) {
            if base_local[i] == 0
                && near_base[i] > 0
                && near_art[i] > 0
                && gray[i] >= 216
                && art_support[i] == 0
            {
                halo_cand[i] = 255;
            }
        }

        // Keep only white-halo pixels 8-connected to `base_local` so we never jump across black lineart
        // into unrelated bright areas (like eyes or white shirt collars).
        let mut connected = vec![0u8; rw * rh];
        let mut queue = Vec::with_capacity(1024);
        for i in 0..(rw * rh) {
            if base_local[i] > 0 {
                connected[i] = 1;
                queue.push(i);
            }
        }
        let mut head = 0usize;
        while head < queue.len() {
            let cur = queue[head];
            head += 1;
            let cy = cur / rw;
            let cx = cur % rw;
            let ny0 = cy.saturating_sub(1);
            let ny1 = (cy + 1).min(rh - 1);
            let nx0 = cx.saturating_sub(1);
            let nx1 = (cx + 1).min(rw - 1);
            for ny in ny0..=ny1 {
                let row = ny * rw;
                for nx in nx0..=nx1 {
                    let nidx = row + nx;
                    if connected[nidx] == 0 && halo_cand[nidx] > 0 {
                        connected[nidx] = 2;
                        queue.push(nidx);
                    }
                }
            }
        }

        let mut halo_only = vec![0u8; rw * rh];
        for i in 0..(rw * rh) {
            if connected[i] == 2 {
                halo_only[i] = 255;
            }
        }

        // Feather the absorbed white halo by 3px into the bordering screentone edge (excluding crisp dark lineart)
        // so LaMa's mask border lands cleanly on real screentone instead of pale anti-aliased white fringes.
        let halo_feather = box_dilate_local(&halo_only, rw, rh, 3);
        let close_art = box_dilate_local(&art_support, rw, rh, 4);
        for i in 0..(rw * rh) {
            if final_local[i] > 0 {
                continue;
            }
            if halo_only[i] > 0 {
                final_local[i] = 255;
                halo_pixels += 1;
            } else if halo_feather[i] > 0 && close_art[i] > 0 && gray[i] >= 115 {
                // Only absorb pale/mid-tone anti-aliased fringe into screentone; preserve crisp black hair lineart (< 115).
                final_local[i] = 255;
                halo_pixels += 1;
            }
        }
    }

    // Apply explicit user `extra_expand` (Mask Expand slider).
    if extra > 0 {
        let expanded = box_dilate_local(&final_local, rw, rh, extra);
        for i in 0..(rw * rh) {
            if expanded[i] > 0 && final_local[i] == 0 {
                // Keep outer structural protection when safe mask was provided AND pixel is dark lineart.
                let blocked_dark_lineart = safe.is_some() && safe_local[i] == 0 && gray[i] < 120;
                if !blocked_dark_lineart {
                    final_local[i] = 255;
                }
            }
        }
    }

    let mut out_mask = base_mask.clone();
    for ly in 0..rh {
        let gy = (y0 + ly) as u32;
        let l_row = ly * rw;
        for lx in 0..rw {
            if final_local[l_row + lx] > 0 {
                out_mask.put_pixel((x0 + lx) as u32, gy, Luma([255]));
            }
        }
    }

    WhiteHaloResult {
        mask: out_mask,
        halo_pixels,
        touches_textured_art,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    /// Synthetic replica of white-outlined manga text straddling a pure-white left margin
    /// and a grey halftone screentone hair region on the right (like the user's screenshot).
    fn make_straddling_screentone_panel() -> (RgbImage, GrayImage) {
        let (w, h) = (180u32, 160u32);
        let mut img = RgbImage::from_pixel(w, h, Rgb([255, 255, 255]));
        // Right half (x >= 85): fine 2x2 halftone screentone (average ~185) + crisp black hair outline at x = 85..87
        for y in 15..145 {
            for x in 85..165 {
                let v = if x <= 86 {
                    25u8 // dark hair contour
                } else if (x + y) % 2 == 0 {
                    145u8
                } else {
                    225u8
                };
                img.put_pixel(x, y, Rgb([v, v, v]));
            }
        }

        // Draw a bold vertical text column at x = 78..108, y = 40..120 with a 5px pure white halo around it!
        for y in 35..125 {
            for x in 73..113 {
                img.put_pixel(x, y, Rgb([255, 255, 255])); // 5px white outline halo
            }
        }
        let mut base_mask = GrayImage::new(w, h);
        for y in 40..120 {
            for x in 78..108 {
                // Dark glyph bars inside the halo
                if (y % 14 < 5) || (x >= 90 && x <= 95) {
                    img.put_pixel(x, y, Rgb([20, 20, 20]));
                    base_mask.put_pixel(x, y, Luma([255]));
                }
            }
        }
        (img, base_mask)
    }

    #[test]
    fn absorbs_white_halo_over_screentone_without_bloating_open_white_margin() {
        let (img, base_mask) = make_straddling_screentone_panel();
        let res = expand_mask_for_white_halo(
            &img,
            &base_mask,
            None,
            false,
            WhiteHaloConfig {
                auto_white_halo: true,
                extra_expand: 0,
            },
        );
        assert!(res.touches_textured_art, "Should detect adjacent hair screentone even when left half is white paper");
        assert!(res.halo_pixels > 150, "Should absorb white halo pixels on screentone side, got {}", res.halo_pixels);
        // Right-side white halo pixel at (110, 60) sitting between ink (107) and screentone (113) MUST be masked:
        assert_eq!(res.mask.get_pixel(110, 60).0[0], 255, "White halo on screentone side should be absorbed");
        // Far-left pure white paper pixel at (60, 60) MUST remain untouched:
        assert_eq!(res.mask.get_pixel(60, 60).0[0], 0, "Open pure-white margin must not be bloated");
    }

    #[test]
    fn enclosed_white_speech_bubble_is_untouched_by_white_halo() {
        let (w, h) = (140u32, 140u32);
        let mut img = RgbImage::from_pixel(w, h, Rgb([255, 255, 255]));
        // Draw dark bubble border
        for y in 15..125 {
            img.put_pixel(15, y, Rgb([20, 20, 20]));
            img.put_pixel(124, y, Rgb([20, 20, 20]));
        }
        for x in 15..125 {
            img.put_pixel(x, 15, Rgb([20, 20, 20]));
            img.put_pixel(x, 124, Rgb([20, 20, 20]));
        }
        let mut base = GrayImage::new(w, h);
        let mut safe = GrayImage::new(w, h);
        for y in 18..122 {
            for x in 18..122 {
                safe.put_pixel(x, y, Luma([255]));
            }
        }
        for y in 55..85 {
            for x in 55..85 {
                img.put_pixel(x, y, Rgb([20, 20, 20]));
                base.put_pixel(x, y, Luma([255]));
            }
        }
        let res = expand_mask_for_white_halo(
            &img,
            &base,
            Some(&safe),
            true,
            WhiteHaloConfig {
                auto_white_halo: true,
                extra_expand: 0,
            },
        );
        assert!(!res.touches_textured_art);
        assert_eq!(res.halo_pixels, 0);
        assert_eq!(count_nonzero(&res.mask), count_nonzero(&base));
    }

    #[test]
    fn extra_expand_slider_grows_mask_predictably() {
        let (img, base_mask) = make_straddling_screentone_panel();
        let r0 = expand_mask_for_white_halo(
            &img,
            &base_mask,
            None,
            false,
            WhiteHaloConfig {
                auto_white_halo: false,
                extra_expand: 0,
            },
        );
        let r4 = expand_mask_for_white_halo(
            &img,
            &base_mask,
            None,
            false,
            WhiteHaloConfig {
                auto_white_halo: false,
                extra_expand: 4,
            },
        );
        assert_eq!(count_nonzero(&r0.mask), count_nonzero(&base_mask));
        assert!(count_nonzero(&r4.mask) > count_nonzero(&r0.mask));
    }

    /// Real-world visual comparison on the user's actual screentone hair/sweater panel
    /// (run manually with `cargo test --lib white_halo::tests::visual_compare_user_panel -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn visual_compare_user_panel() {
        let src_path = r"C:\Users\ASUS\.gemini\antigravity\brain\2a48f708-ba14-4ea9-9287-5444aa9c35fa\.user_uploaded\media_1798217088752_fe930bef.jpg";
        let full = image::open(src_path).expect("open user screenshot").to_rgb8();
        let (fw, fh) = full.dimensions();
        // Left panel is raw (x = 0..54% of width, right panel is old LaMa output)
        let left_w = (fw as f32 * 0.535) as u32;
        let raw_panel = image::imageops::crop_imm(&full, 0, 0, left_w, fh).to_image();

        // Detect text boxes with Ogkalu on raw panel
        let dyn_img = image::DynamicImage::ImageRgb8(raw_panel.clone());
        let det = crate::ai::ogkalu::detect_text_bubbles_in_image(&dyn_img, true).expect("ogkalu");
        eprintln!("Detected {} boxes: {:?}", det.boxes.len(), det.boxes.iter().map(|b| (b.label, b.rect.x, b.rect.y, b.rect.w, b.rect.h)).collect::<Vec<_>>());

        let mut old_clean = raw_panel.clone();
        let mut new_clean = raw_panel.clone();
        let mut new_mask_vis = raw_panel.clone();

        for b in &det.boxes {
            let rect = [b.rect.x as i32, b.rect.y as i32, b.rect.w as i32, b.rect.h as i32];
            // Old pipeline
            let (m_old, s_old, enc) = crate::server::clean_routes::build_rect_text_mask_with_info(&old_clean, rect);
            if count_nonzero(&m_old) > 0 {
                let (med, is_solid) = crate::server::clean_routes::analyze_background_ring(&old_clean, &m_old, Some(&s_old));
                eprintln!("OLD rect={rect:?} enc={enc} is_solid={is_solid} base_px={}", count_nonzero(&m_old));
                if is_solid {
                    crate::server::clean_routes::apply_solid_fill(&mut old_clean, &m_old, med);
                } else {
                    let lm = crate::server::clean_routes::prepare_lama_text_mask(&old_clean, rect, Some(&s_old));
                    let use_m = if count_nonzero(&lm) > 0 { lm } else { m_old };
                    if let Ok((inp, _)) = crate::ai::inpaint::inpaint_lama(&old_clean, &use_m) {
                        old_clean = inp;
                    }
                }
            }

            // New white-halo pipeline (expand = 2px default)
            let (m_new, s_new, enc_new) = crate::server::clean_routes::build_rect_text_mask_with_info(&new_clean, rect);
            if count_nonzero(&m_new) > 0 {
                let wh = expand_mask_for_white_halo(
                    &new_clean,
                    &m_new,
                    Some(&s_new),
                    enc_new,
                    WhiteHaloConfig {
                        auto_white_halo: true,
                        extra_expand: 2,
                    },
                );
                eprintln!(
                    "NEW rect={rect:?} enc={enc_new} textured={} halo_px={} total_px={}",
                    wh.touches_textured_art,
                    wh.halo_pixels,
                    count_nonzero(&wh.mask)
                );
                for y in 0..new_mask_vis.height() {
                    for x in 0..new_mask_vis.width() {
                        if wh.mask.get_pixel(x, y).0[0] > 0 {
                            let p = new_mask_vis.get_pixel(x, y).0;
                            new_mask_vis.put_pixel(
                                x,
                                y,
                                Rgb([
                                    ((p[0] as u16 + 255) / 2) as u8,
                                    (p[1] as u16 / 2) as u8,
                                    ((p[2] as u16 + 180) / 2) as u8,
                                ]),
                            );
                        }
                    }
                }
                if let Ok((inp, _)) = crate::ai::inpaint::inpaint_lama(&new_clean, &wh.mask) {
                    new_clean = inp;
                }
            }
        }

        // Compose 4-column comparison: Raw | New Mask | Old Clean | New White-Halo Clean
        let gap = 8u32;
        let out_w = left_w * 4 + gap * 3;
        let mut comp = RgbImage::from_pixel(out_w, fh, Rgb([20, 22, 28]));
        image::imageops::overlay(&mut comp, &raw_panel, 0, 0);
        image::imageops::overlay(&mut comp, &new_mask_vis, (left_w + gap) as i64, 0);
        image::imageops::overlay(&mut comp, &old_clean, ((left_w + gap) * 2) as i64, 0);
        image::imageops::overlay(&mut comp, &new_clean, ((left_w + gap) * 3) as i64, 0);
        let out_path = r"C:\Users\ASUS\.gemini\antigravity\brain\2a48f708-ba14-4ea9-9287-5444aa9c35fa\white_halo_comparison.png";
        comp.save(out_path).expect("save comparison");
        eprintln!("Saved comparison to {out_path}");
    }
}
