use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::ai::ogkalu::Rect;
use crate::server::bubble_fit::BubbleMaskData;

/// Minimum alpha value treated as visible ink during optical centering and safe_mask verification.
/// Ignores faint subpixel antialiasing fringes (alpha 1..31) instead of checking `alpha > 0`.
pub const INK_ALPHA_THRESHOLD: u8 = 32;

/// Default gap between rendered ink and the inner bubble wall, expressed strictly relative to
/// font size (no fixed 6–22 px clamp). Starts at `0.30` and can be adjusted per page.
pub const DEFAULT_MASK_GAP_FONT_RATIO: f32 = 0.30;

#[inline]
pub fn font_relative_gap(font_size: f32, gap_ratio: f32) -> f32 {
    let ratio = if gap_ratio.is_finite() {
        gap_ratio.clamp(0.05, 0.80)
    } else {
        DEFAULT_MASK_GAP_FONT_RATIO
    };
    (font_size * ratio).max(2.0)
}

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
    /// Optional tail-stripped bubble interior mask with exact EDT (`dist_to_wall`).
    /// Only supplied when the dialogue is bound to a bubble and NOT manually moved/resized.
    pub bubble_mask: Option<BubbleMaskData>,
    /// When `true` (mask-bound auto-layout), Auto-Fit starts at `requested_size` and only shrinks
    /// to fit rather than inflating short text past the target size.
    pub respect_requested_cap: bool,
    /// Font-relative gap ratio (`gap_px = max(2.0, font_size * gap_ratio)`). Defaults to `0.30`.
    pub gap_ratio: f32,
    /// Allow last-resort syllable hyphenation at line ends when unhyphenated layout overflows
    /// or is shrunk below 85% of target size by a long word. Defaults to `true`.
    pub allow_hyphenation: bool,
    /// True vertical manga lettering (Tategaki): upright characters stacked top-to-bottom in
    /// right-to-left columns, with automatic 90° clockwise rotation for vertical punctuation.
    pub vertical_text: bool,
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
            bubble_mask: None,
            respect_requested_cap: false,
            gap_ratio: DEFAULT_MASK_GAP_FONT_RATIO,
            allow_hyphenation: true,
            vertical_text: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TypesetRenderMetrics {
    pub effective_size: f32,
    pub lines: Vec<String>,
    pub overflow: bool,
    pub content_rect: [i32; 4],
    pub used_mask: bool,
    pub mask_source: String,
    pub gap_px: f32,
    pub pixel_check_passed: bool,
    pub optical_center: [f32; 2],
    pub used_hyphenation: bool,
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

#[derive(Debug, Clone)]
struct WrapToken {
    text: String,
    /// True when this token is a soft syllable chunk of a larger word: joins directly with the next
    /// token on the same line (no hyphen, no space), and emits a trailing `'-'` ONLY if it ends a line.
    soft_join_next: bool,
    /// True when this token already ends with an explicit hyphen (`EHEH-`): joins directly with
    /// the next token on the same line without inserting a space.
    hard_join_next: bool,
}

fn is_vowel_char(c: char) -> bool {
    matches!(c.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u')
}

/// Split an Indonesian/English word (>= 7 alphabetic chars, no digits, no existing `-`) into
/// phonetic syllable chunks following PUEBI `pemenggalan kata` rules (preserving digraphs `ng`, `ny`,
/// `kh`, `sy`, `ch`, `sh`, `th`, `ph` and diphthongs `ai`, `au`, `oi`, `ei`, keeping `>= 3` letters
/// on the leading piece and `>= 2` letters on the trailing piece). Returns `None` if no safe split exists.
pub(crate) fn split_word_into_syllables(word: &str) -> Option<Vec<String>> {
    if word.contains('-') || word.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let chars: Vec<char> = word.chars().collect();
    let first_alpha = chars.iter().position(|c| c.is_alphabetic())?;
    let last_alpha = chars.iter().rposition(|c| c.is_alphabetic())?;
    if last_alpha < first_alpha {
        return None;
    }
    let core: Vec<char> = chars[first_alpha..=last_alpha].to_vec();
    if core.len() < 7 || !core.iter().all(|c| c.is_alphabetic()) {
        return None;
    }

    // Group core characters into atomic phonetic units (digraph consonants & vowel nuclei)
    #[derive(Clone)]
    struct Unit {
        start: usize,
        end: usize,
        is_vowel: bool,
    }
    let mut units: Vec<Unit> = Vec::new();
    let mut i = 0usize;
    while i < core.len() {
        let lo = core[i].to_ascii_lowercase();
        if is_vowel_char(lo) {
            if i + 1 < core.len() {
                let nlo = core[i + 1].to_ascii_lowercase();
                let is_diphthong = matches!((lo, nlo), ('a', 'i') | ('a', 'u') | ('o', 'i') | ('e', 'i'));
                // Keep diphthong together unless followed immediately by another vowel
                let next_is_vowel = i + 2 < core.len() && is_vowel_char(core[i + 2]);
                if is_diphthong && !next_is_vowel {
                    units.push(Unit { start: i, end: i + 2, is_vowel: true });
                    i += 2;
                    continue;
                }
            }
            units.push(Unit { start: i, end: i + 1, is_vowel: true });
            i += 1;
        } else {
            if i + 1 < core.len() {
                let nlo = core[i + 1].to_ascii_lowercase();
                let is_digraph = matches!(
                    (lo, nlo),
                    ('n', 'g')
                        | ('n', 'y')
                        | ('k', 'h')
                        | ('s', 'y')
                        | ('c', 'h')
                        | ('s', 'h')
                        | ('t', 'h')
                        | ('p', 'h')
                );
                if is_digraph {
                    units.push(Unit { start: i, end: i + 2, is_vowel: false });
                    i += 2;
                    continue;
                }
            }
            units.push(Unit { start: i, end: i + 1, is_vowel: false });
            i += 1;
        }
    }

    let vowel_idxs: Vec<usize> = units
        .iter()
        .enumerate()
        .filter(|(_, u)| u.is_vowel)
        .map(|(idx, _)| idx)
        .collect();
    if vowel_idxs.len() < 2 {
        return None;
    }

    // Compute raw character split indices inside `core` between consecutive vowel nuclei
    let mut split_char_idxs: Vec<usize> = Vec::new();
    for pair in vowel_idxs.windows(2) {
        let v1 = pair[0];
        let v2 = pair[1];
        let c_count = v2 - v1 - 1;
        let split_unit = match c_count {
            0 => v2,
            1 => v1 + 1,
            2 => {
                // Keep true onset cluster (p/b/t/d/k/g/f + r/l) together ONLY if it does not split
                // a standard prefix coda (e.g. `ter-can`, `ber-pa`, `per-em` split between C1 and C2)
                let c1 = core[units[v1 + 1].start].to_ascii_lowercase();
                let c2 = core[units[v1 + 2].start].to_ascii_lowercase();
                let is_single_chars = units[v1 + 1].end - units[v1 + 1].start == 1
                    && units[v1 + 2].end - units[v1 + 2].start == 1;
                let is_onset = is_single_chars
                    && matches!(c1, 'p' | 'b' | 't' | 'd' | 'k' | 'g' | 'f')
                    && matches!(c2, 'r' | 'l')
                    && v1 > 0;
                if is_onset {
                    v1 + 1
                } else {
                    v1 + 2
                }
            }
            _ => v1 + 2,
        };
        let char_idx = units[split_unit].start;
        if char_idx > 0 && char_idx < core.len() {
            split_char_idxs.push(char_idx);
        }
    }
    if split_char_idxs.is_empty() {
        return None;
    }

    // Build raw syllable strings from `core`, then merge edge chunks so first chunk has >= 3 letters
    // and last chunk has >= 2 letters (avoiding 1-2 letter orphans like `A-` or `-N.`).
    let mut pieces: Vec<String> = Vec::new();
    let mut prev = 0usize;
    for idx in split_char_idxs {
        if idx > prev {
            pieces.push(core[prev..idx].iter().collect());
            prev = idx;
        }
    }
    if prev < core.len() {
        pieces.push(core[prev..].iter().collect());
    }
    while pieces.len() > 1 && pieces[0].chars().count() < 3 {
        let second = pieces.remove(1);
        pieces[0].push_str(&second);
    }
    while pieces.len() > 1 && pieces.last().map(|s| s.chars().count()).unwrap_or(0) < 2 {
        let last = pieces.pop().unwrap();
        if let Some(prev_p) = pieces.last_mut() {
            prev_p.push_str(&last);
        }
    }
    if pieces.len() < 2 {
        return None;
    }

    // Reattach leading & trailing punctuation to first & last syllable pieces
    let lead: String = chars[..first_alpha].iter().collect();
    let trail: String = chars[(last_alpha + 1)..].iter().collect();
    if !lead.is_empty() {
        pieces[0] = format!("{lead}{}", pieces[0]);
    }
    if !trail.is_empty() {
        if let Some(last) = pieces.last_mut() {
            last.push_str(&trail);
        }
    }
    Some(pieces)
}

fn text_has_hyphenatable_word(text: &str) -> bool {
    text.split_whitespace()
        .any(|w| split_word_into_syllables(w).is_some())
}

fn tokenize_paragraph_ex<F: Font>(
    font: &F,
    scale: PxScale,
    trimmed: &str,
    max_width: f32,
    letter_spacing: f32,
    allow_syllable_hyphenation: bool,
) -> Vec<WrapToken> {
    let mut tokens: Vec<WrapToken> = Vec::new();
    for word in trimmed.split_whitespace() {
        // Split oversized already-hyphenated words (e.g. "MAJIME-CHAN.") cleanly at explicit hyphens
        if word.contains('-')
            && word.len() > 2
            && measure_line_width_spaced(font, scale, word, letter_spacing) > max_width
        {
            let mut start = 0usize;
            let mut segs: Vec<String> = Vec::new();
            for (idx, ch) in word.char_indices() {
                if ch == '-' && idx + 1 < word.len() {
                    segs.push(word[start..=idx].to_string());
                    start = idx + 1;
                }
            }
            if start < word.len() {
                segs.push(word[start..].to_string());
            }
            if segs.len() > 1 {
                let last_idx = segs.len() - 1;
                for (si, seg) in segs.into_iter().enumerate() {
                    tokens.push(WrapToken {
                        text: seg,
                        soft_join_next: false,
                        hard_join_next: si < last_idx,
                    });
                }
                continue;
            }
        }

        // Last-resort syllable hyphenation: ONLY when explicitly enabled in Pass 2 AND the word is
        // long enough to benefit (widely exceeding narrow line widths). Soft pieces rejoin cleanly
        // with zero hyphen whenever DP keeps them on the same line.
        if allow_syllable_hyphenation {
            let word_w = measure_line_width_spaced(font, scale, word, letter_spacing);
            if word_w > max_width * 0.62 {
                if let Some(sylls) = split_word_into_syllables(word) {
                    let last_idx = sylls.len() - 1;
                    for (si, syl) in sylls.into_iter().enumerate() {
                        tokens.push(WrapToken {
                            text: syl,
                            soft_join_next: si < last_idx,
                            hard_join_next: false,
                        });
                    }
                    continue;
                }
            }
        }

        tokens.push(WrapToken {
            text: word.to_string(),
            soft_join_next: false,
            hard_join_next: false,
        });
    }
    tokens
}

fn join_wrap_tokens(tokens: &[WrapToken]) -> String {
    let mut out = String::new();
    for (idx, tok) in tokens.iter().enumerate() {
        if idx > 0 {
            let prev = &tokens[idx - 1];
            if !prev.soft_join_next && !prev.hard_join_next {
                out.push(' ');
            }
        }
        out.push_str(&tok.text);
    }
    if tokens.last().map(|t| t.soft_join_next).unwrap_or(false) {
        out.push('-');
    }
    out
}

/// Exact Dynamic-Programming balanced word-wrap for a single paragraph into `avail_widths.len()` lines
/// (each line `i` constrained to `avail_widths[i]`). Returns `(lines, avg_cost, used_soft_hyphen)`.
fn dp_wrap_paragraph_into_widths<F: Font>(
    font: &F,
    scale: PxScale,
    tokens: &[WrapToken],
    avail_widths: &[f32],
    letter_spacing: f32,
) -> Option<(Vec<String>, f32, bool)> {
    let w_cnt = tokens.len();
    let n_lines = avail_widths.len();
    if w_cnt == 0 || n_lines == 0 || n_lines > w_cnt {
        return None;
    }

    // Precompute exact width of every contiguous span tokens[j..k] (including trailing `-` on soft break)
    let mut span_w = vec![0.0f32; (w_cnt + 1) * (w_cnt + 1)];
    for j in 0..w_cnt {
        let mut built = String::new();
        for k in (j + 1)..=w_cnt {
            if k - 1 > j {
                let prev = &tokens[k - 2];
                if !prev.soft_join_next && !prev.hard_join_next {
                    built.push(' ');
                }
            }
            built.push_str(&tokens[k - 1].text);
            let w_val = if tokens[k - 1].soft_join_next {
                let mut with_hyph = built.clone();
                with_hyph.push('-');
                measure_line_width_spaced(font, scale, &with_hyph, letter_spacing)
            } else {
                measure_line_width_spaced(font, scale, &built, letter_spacing)
            };
            span_w[j * (w_cnt + 1) + k] = w_val;
        }
    }

    let stride = w_cnt + 1;
    let mut dp = vec![f32::INFINITY; (n_lines + 1) * stride];
    let mut prev = vec![0usize; (n_lines + 1) * stride];
    dp[0] = 0.0;

    for l in 0..n_lines {
        let avail = avail_widths[l];
        if avail < 6.0 {
            return None;
        }
        let max_j = w_cnt.saturating_sub(n_lines - 1 - l);
        for j in l..=max_j {
            let base_cost = dp[l * stride + j];
            if !base_cost.is_finite() {
                continue;
            }
            let min_k = if l + 1 == n_lines { w_cnt } else { j + 1 };
            let max_k = if l + 1 == n_lines {
                w_cnt
            } else {
                w_cnt - (n_lines - 1 - l)
            };
            for k in min_k..=max_k {
                let lw = span_w[j * stride + k];
                if lw > avail + 0.5 {
                    break;
                }
                let fill = (lw / avail).clamp(0.0, 1.0);
                let slack = 1.0 - fill;
                let mut pen = slack * slack;
                // Discourage tiny orphan single-word last lines & overly sparse lines
                if n_lines >= 2 && l + 1 == n_lines && (k - j) == 1 && fill < 0.36 {
                    pen += 0.45;
                }
                if n_lines >= 2 && fill < 0.25 {
                    pen += 0.25;
                }
                // Strongly discourage syllable hyphenation unless genuinely necessary
                if tokens[k - 1].soft_join_next {
                    pen += 0.28;
                }
                let cand = base_cost + pen;
                let dst = (l + 1) * stride + k;
                if cand < dp[dst] {
                    dp[dst] = cand;
                    prev[dst] = j;
                }
            }
        }
    }

    let total_cost = dp[n_lines * stride + w_cnt];
    if !total_cost.is_finite() {
        return None;
    }

    let mut lines = vec![String::new(); n_lines];
    let mut used_soft_hyphen = false;
    let mut cur_k = w_cnt;
    for l in (0..n_lines).rev() {
        let j = prev[(l + 1) * stride + cur_k];
        if tokens[cur_k - 1].soft_join_next {
            used_soft_hyphen = true;
        }
        lines[l] = join_wrap_tokens(&tokens[j..cur_k]);
        cur_k = j;
    }
    Some((lines, total_cost / n_lines as f32, used_soft_hyphen))
}

/// Balanced DP wrap for uniform rectangular width `max_width` (used in manual-box / fallback mode).
fn wrap_balanced_rect<F: Font>(
    font: &F,
    scale: PxScale,
    text: &str,
    max_width: f32,
    letter_spacing: f32,
) -> (Vec<String>, bool) {
    let (lines, ov, _) =
        wrap_balanced_rect_ex(font, scale, text, max_width, letter_spacing, false);
    (lines, ov)
}

fn wrap_balanced_rect_ex<F: Font>(
    font: &F,
    scale: PxScale,
    text: &str,
    max_width: f32,
    letter_spacing: f32,
    allow_syllable_hyphenation: bool,
) -> (Vec<String>, bool, bool) {
    let mut all_lines = Vec::new();
    let mut any_word_overflow = false;
    let mut any_hyph = false;
    for raw_para in text.replace('\r', "").split('\n') {
        let trimmed = raw_para.trim();
        if trimmed.is_empty() {
            all_lines.push(String::new());
            continue;
        }
        let tokens = tokenize_paragraph_ex(
            font,
            scale,
            trimmed,
            max_width,
            letter_spacing,
            allow_syllable_hyphenation,
        );
        let max_tok_w = tokens
            .iter()
            .map(|t| {
                let s = if t.soft_join_next {
                    format!("{}-", t.text)
                } else {
                    t.text.clone()
                };
                measure_line_width_spaced(font, scale, &s, letter_spacing)
            })
            .fold(0.0f32, f32::max);
        if max_tok_w > max_width + 0.5 {
            any_word_overflow = true;
            all_lines.extend(wrap_text_spaced(font, scale, trimmed, max_width, letter_spacing));
            continue;
        }
        let greedy = wrap_text_spaced(font, scale, trimmed, max_width, letter_spacing);
        let min_n = greedy.len().max(1);
        let max_n = (min_n + 2).min(tokens.len());
        let mut best: Option<(Vec<String>, f32, bool)> = None;
        for n in min_n..=max_n {
            let widths = vec![max_width; n];
            if let Some((lines, avg_cost, used_h)) =
                dp_wrap_paragraph_into_widths(font, scale, &tokens, &widths, letter_spacing)
            {
                let score = avg_cost + (n - min_n) as f32 * 0.08;
                if best.as_ref().map(|(_, bc, _)| score < *bc).unwrap_or(true) {
                    best = Some((lines, score, used_h));
                }
            }
        }
        if let Some((lines, _, used_h)) = best {
            any_hyph |= used_h;
            all_lines.extend(lines);
        } else {
            all_lines.extend(greedy);
        }
    }
    if all_lines.is_empty() {
        all_lines.push(String::new());
    }
    (all_lines, any_word_overflow, any_hyph)
}

/// Compute per-line available widths inside `mask`'s `safe_mask(gap_px)` for `n_lines` centered at `(cx, cy)`.
/// Samples the actual visual ink band (`ink_h ≈ 0.68 * sz`) of each line rather than empty descender/leading
/// space above line 0 and below line `n-1`, while post-centering pixel verification (`alpha >= 32`) still
/// enforces 100% ink containment strictly inside `safe_mask(gap_px)`.
fn sample_mask_line_widths(
    mask: &BubbleMaskData,
    cx: f32,
    cy: f32,
    n_lines: usize,
    sz: f32,
    line_h: f32,
    gap_px: f32,
    alignment: &str,
) -> Option<Vec<f32>> {
    if n_lines == 0 {
        return None;
    }
    let ink_h = (sz * 0.68).min(line_h).max(6.0);
    let total_ink_h = (n_lines.saturating_sub(1) as f32) * line_h + ink_h;
    let block_top = cy - total_ink_h * 0.5;
    let mut widths = Vec::with_capacity(n_lines);
    for i in 0..n_lines {
        let y0 = (block_top + i as f32 * line_h).floor() as i32;
        let y1 = (block_top + i as f32 * line_h + ink_h).ceil() as i32;
        let mut min_w = f32::INFINITY;
        let step = ((y1 - y0) / 6).max(1);
        let mut y = y0;
        loop {
            let Some((lx, rx)) = mask.row_safe_span_around(y, cx, gap_px) else {
                return None;
            };
            let w_row = if alignment == "center" {
                let half = (cx - lx).min(rx - cx);
                if half <= 2.0 {
                    return None;
                }
                half * 2.0
            } else {
                rx - lx
            };
            if w_row < min_w {
                min_w = w_row;
            }
            if y >= y1 {
                break;
            }
            y = (y + step).min(y1);
        }
        if !min_w.is_finite() || min_w < 8.0 {
            return None;
        }
        widths.push(min_w);
    }
    Some(widths)
}

/// Balanced DP wrap for multi-paragraph text directly into `safe_mask(gap_px)` per-line widths.
/// Returns up to top-3 candidate layouts ordered by balanced DP + bubble-aspect score so a single
/// aspect-scored line count never falsely rejects a valid font size when an alternate line count
/// passes strict post-centering pixel verification (`alpha >= 32`).
fn wrap_balanced_for_mask<F: Font>(
    font: &F,
    scale: PxScale,
    sz: f32,
    text: &str,
    mask: &BubbleMaskData,
    cx: f32,
    cy: f32,
    safe_w: f32,
    safe_h: f32,
    line_h: f32,
    gap_px: f32,
    alignment: &str,
    letter_spacing: f32,
    allow_syllable_hyphenation: bool,
) -> Vec<(Vec<String>, bool)> {
    let normalized = text.replace('\r', "");
    let raw_paras: Vec<&str> = normalized.split('\n').map(str::trim).collect();
    let ink_h = (sz * 0.68).min(line_h).max(6.0);
    let max_lines = (((safe_h - ink_h).max(0.0) / line_h).floor() as usize + 1).clamp(1, 24);
    let safe_aspect = (safe_w.max(8.0) / safe_h.max(8.0)).clamp(0.25, 4.0);
    if raw_paras.len() == 1 {
        let para = raw_paras[0];
        if para.is_empty() {
            return vec![(vec![String::new()], false)];
        }
        let mid_w = mask
            .row_safe_span_around(cy.round() as i32, cx, gap_px)
            .map(|(l, r)| (r - l).max(16.0))
            .unwrap_or(64.0);
        let tokens = tokenize_paragraph_ex(
            font,
            scale,
            para,
            mid_w,
            letter_spacing,
            allow_syllable_hyphenation,
        );
        let upper_n = max_lines.min(tokens.len()).max(1);
        let mut candidates: Vec<(Vec<String>, f32, bool)> = Vec::new();
        for n in 1..=upper_n {
            let Some(avail_w) =
                sample_mask_line_widths(mask, cx, cy, n, sz, line_h, gap_px, alignment)
            else {
                continue;
            };
            if let Some((lines, avg_cost, used_hyph)) =
                dp_wrap_paragraph_into_widths(font, scale, &tokens, &avail_w, letter_spacing)
            {
                let block_w = lines
                    .iter()
                    .map(|l| measure_line_width_spaced(font, scale, l, letter_spacing))
                    .fold(8.0f32, f32::max);
                let block_h = ((n.saturating_sub(1) as f32) * line_h + ink_h).max(8.0);
                let block_aspect = (block_w / block_h).clamp(0.25, 4.0);
                let aspect_diff = (block_aspect / safe_aspect).ln();
                let aspect_pen = 0.16 * aspect_diff * aspect_diff;
                let score = avg_cost + aspect_pen + (n as f32 * 0.006);
                candidates.push((lines, score, used_hyph));
            }
        }
        candidates.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut out: Vec<(Vec<String>, bool)> = Vec::with_capacity(3);
        for (lines, _, used_hyph) in candidates {
            if !out.iter().any(|(existing, _)| existing == &lines) {
                out.push((lines, used_hyph));
                if out.len() >= 3 {
                    break;
                }
            }
        }
        return out;
    }

    // Multi-paragraph text (explicit `\n` preserved): wrap each paragraph sequentially using mask widths
    let mid_w = mask
        .row_safe_span_around(cy.round() as i32, cx, gap_px)
        .map(|(l, r)| (r - l).max(16.0))
        .unwrap_or(64.0);
    let mut lines = Vec::new();
    let mut any_hyph = false;
    for para in raw_paras {
        if para.is_empty() {
            lines.push(String::new());
            continue;
        }
        let (p_lines, word_ov, used_h) = wrap_balanced_rect_ex(
            font,
            scale,
            para,
            mid_w * 0.92,
            letter_spacing,
            allow_syllable_hyphenation,
        );
        if word_ov {
            return Vec::new();
        }
        any_hyph |= used_h;
        lines.extend(p_lines);
    }
    if lines.len() > max_lines {
        return Vec::new();
    }
    vec![(lines, any_hyph)]
}

fn alpha_bounds_threshold(img: &RgbaImage, threshold: u8) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = img.dimensions();
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0u32, 0u32);
    let mut found = false;
    for y in 0..h {
        for x in 0..w {
            if img.get_pixel(x, y).0[3] >= threshold {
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

/// Render `lines` onto a clean offscreen buffer and return `(buffer, ink_bounds_at_threshold)`.
fn rasterize_lines_offscreen<F: Font>(
    font: &F,
    size: f32,
    lines: &[String],
    line_spacing: f32,
    alignment: &str,
    align_ref_w: f32,
    color: [u8; 4],
    stroke: Option<([u8; 4], i32)>,
    letter_spacing: f32,
) -> (RgbaImage, Option<(u32, u32, u32, u32)>) {
    let scale = PxScale::from(size);
    let scaled = font.as_scaled(scale);
    let line_h = (scaled.height() * line_spacing).max(size * 1.05);
    let total_h = line_h * lines.len().max(1) as f32;
    let line_widths: Vec<f32> = lines
        .iter()
        .map(|l| measure_line_width_spaced(font, scale, l, letter_spacing))
        .collect();
    let max_lw = line_widths.iter().copied().fold(0.0f32, f32::max);
    let stroke_r = stroke.map(|(_, r)| r.max(0) as u32).unwrap_or(0);
    let pad_buf = ((size * 0.65).ceil() as u32).saturating_add(stroke_r).saturating_add(12);
    let content_w = max_lw.max(align_ref_w).ceil().max(4.0) as u32;
    let off_w = content_w.saturating_add(pad_buf * 2).min(4096);
    let off_h = (total_h.ceil().max(4.0) as u32)
        .saturating_add(pad_buf * 2)
        .min(4096);

    let mut buf = RgbaImage::from_pixel(off_w, off_h, Rgba([0, 0, 0, 0]));
    let start_y = pad_buf as f32 + scaled.ascent();
    let ref_left = (off_w as f32 - content_w as f32) * 0.5;
    for (idx, (line, &lw)) in lines.iter().zip(line_widths.iter()).enumerate() {
        let ox = match alignment {
            "left" => ref_left,
            "right" => ref_left + content_w as f32 - lw,
            _ => (off_w as f32 - lw) * 0.5,
        };
        let by = start_y + idx as f32 * line_h;
        draw_line_glyphs(
            &mut buf,
            font,
            scale,
            line,
            ox,
            by,
            color,
            stroke,
            letter_spacing,
        );
    }
    let bounds = alpha_bounds_threshold(&buf, INK_ALPHA_THRESHOLD);
    (buf, bounds)
}

fn all_ink_inside_safe_mask(
    offscreen: &RgbaImage,
    bounds: (u32, u32, u32, u32),
    dx: i32,
    dy: i32,
    mask: &BubbleMaskData,
    gap_px: f32,
) -> bool {
    let (min_x, min_y, max_x, max_y) = bounds;
    for py in min_y..=max_y {
        let gy = py as i32 + dy;
        for px in min_x..=max_x {
            if offscreen.get_pixel(px, py).0[3] >= INK_ALPHA_THRESHOLD {
                if !mask.is_safe_page(px as i32 + dx, gy, gap_px) {
                    return false;
                }
            }
        }
    }
    true
}

fn composite_offscreen_onto_canvas(
    canvas: &mut RgbaImage,
    offscreen: &RgbaImage,
    dx: i32,
    dy: i32,
) {
    let (ow, oh) = offscreen.dimensions();
    let (cw, ch) = canvas.dimensions();
    for py in 0..oh {
        let cy = py as i32 + dy;
        if cy < 0 || cy >= ch as i32 {
            continue;
        }
        for px in 0..ow {
            let cx = px as i32 + dx;
            if cx < 0 || cx >= cw as i32 {
                continue;
            }
            let src = offscreen.get_pixel(px, py).0;
            if src[3] > 0 {
                blend_pixel(canvas, cx, cy, [src[0], src[1], src[2], 255], src[3] as f32 / 255.0);
            }
        }
    }
}

/// Evaluate a candidate font size `sz` against `mask` (`safe_mask(font_relative_gap(sz, opts.gap_ratio))`):
/// balanced DP wrap (top-3 candidates) -> offscreen rasterize -> optical ink centering (`alpha >= 32`) ->
/// post-centering pixel verification (`alpha >= 32`, with small micro-shift tolerance).
fn try_layout_in_mask<F: Font>(
    font: &F,
    text: &str,
    sz: f32,
    line_spacing: f32,
    color: [u8; 4],
    stroke: Option<([u8; 4], i32)>,
    opts: &TypesetOptions,
    mask: &BubbleMaskData,
    fallback_rect: Rect,
    allow_syllable_hyphenation: bool,
) -> Option<(Vec<String>, RgbaImage, (u32, u32, u32, u32), i32, i32, f32, [f32; 2], bool, bool)> {
    let gap_px = font_relative_gap(sz, opts.gap_ratio);
    let (cx, cy, safe_bounds, safe_count) = mask.safe_centroid_and_bounds(gap_px)?;
    let safe_w = safe_bounds[2] as f32;
    let safe_h = safe_bounds[3] as f32;
    let rect_area = (fallback_rect.w.max(1) as f32) * (fallback_rect.h.max(1) as f32);
    if safe_w < 16.0 || safe_h < 14.0 || (safe_count as f32) < rect_area * 0.12 {
        return None;
    }

    let scale = PxScale::from(sz);
    let scaled = font.as_scaled(scale);
    let line_h = (scaled.height() * line_spacing).max(sz * 1.05);
    let candidates = wrap_balanced_for_mask(
        font,
        scale,
        sz,
        text,
        mask,
        cx,
        cy,
        safe_w,
        safe_h,
        line_h,
        gap_px,
        opts.alignment.as_str(),
        opts.letter_spacing,
        allow_syllable_hyphenation,
    );
    if candidates.is_empty() {
        return None;
    }

    const MICRO_SHIFTS: [(i32, i32); 20] = [
        (0, -2), (0, 2), (-2, 0), (2, 0),
        (-2, -2), (2, -2), (-2, 2), (2, 2),
        (0, -4), (0, 4), (-4, 0), (4, 0),
        (-4, -4), (4, -4), (-4, 4), (4, 4),
        (0, -6), (0, 6), (-6, 0), (6, 0),
    ];

    let mut first_fail: Option<(Vec<String>, RgbaImage, (u32, u32, u32, u32), i32, i32, f32, [f32; 2], bool, bool)> = None;

    for (lines, used_hyph) in candidates {
        let (offscreen, maybe_bounds) = rasterize_lines_offscreen(
            font,
            sz,
            &lines,
            line_spacing,
            opts.alignment.as_str(),
            safe_w,
            color,
            stroke,
            opts.letter_spacing,
        );
        let bounds = maybe_bounds.unwrap_or((0, 0, 0, 0));
        let (min_x, min_y, max_x, max_y) = bounds;
        let ink_cx = (min_x + max_x) as f32 * 0.5;
        let ink_cy = (min_y + max_y) as f32 * 0.5;
        let dx0 = match opts.alignment.as_str() {
            "left" => safe_bounds[0] - min_x as i32,
            "right" => (safe_bounds[0] + safe_bounds[2]) - max_x as i32 - 1,
            _ => (cx - ink_cx).round() as i32,
        };
        let dy0 = (cy + opts.vertical_offset - ink_cy).round() as i32;

        if all_ink_inside_safe_mask(&offscreen, bounds, dx0, dy0, mask, gap_px) {
            return Some((lines, offscreen, bounds, dx0, dy0, gap_px, [cx, cy], true, used_hyph));
        }

        for (sx, sy) in MICRO_SHIFTS {
            if all_ink_inside_safe_mask(&offscreen, bounds, dx0 + sx, dy0 + sy, mask, gap_px) {
                return Some((
                    lines,
                    offscreen,
                    bounds,
                    dx0 + sx,
                    dy0 + sy,
                    gap_px,
                    [cx + sx as f32, cy + sy as f32],
                    true,
                    used_hyph,
                ));
            }
        }

        if first_fail.is_none() {
            first_fail = Some((lines, offscreen, bounds, dx0, dy0, gap_px, [cx, cy], false, used_hyph));
        }
    }

    first_fail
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
    let (sz, lines, _, _) = autofit_layout_ex(
        font,
        text,
        rect,
        start_size,
        10.0,
        line_spacing,
        0.0,
        0.0,
        false,
        true,
    );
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
    respect_requested_cap: bool,
    allow_hyphenation: bool,
) -> (f32, Vec<String>, bool, bool) {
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
    let ceil_size = if respect_requested_cap {
        start_size.clamp(floor_size, 112.0)
    } else if non_ws_chars <= 4 {
        start_size
            .max((pad_w.min(pad_h) * 0.55).clamp(24.0, 72.0))
            .clamp(floor_size, 112.0)
    } else {
        pad_h.max(start_size).clamp(floor_size, 112.0)
    };

    let run_search = |allow_hyph: bool| -> Option<(f32, Vec<String>, bool)> {
        let fits_at = |sz: f32| -> (bool, Vec<String>, bool) {
            let scale = PxScale::from(sz);
            let (lines, word_ov, used_h) = wrap_balanced_rect_ex(
                font,
                scale,
                text,
                pad_w,
                letter_spacing,
                allow_hyph,
            );
            let scaled = font.as_scaled(scale);
            let line_h = (scaled.height() * line_spacing).max(sz * 1.05);
            let total_h = line_h * lines.len() as f32;
            let max_line_w = lines
                .iter()
                .map(|l| measure_line_width_spaced(font, scale, l, letter_spacing))
                .fold(0.0f32, f32::max);
            (
                !word_ov && total_h <= pad_h + 1.0 && max_line_w <= pad_w + 1.0,
                lines,
                used_h,
            )
        };

        let mut lo = floor_size.floor() as i32;
        let mut hi = ceil_size.ceil() as i32;
        let mut best: Option<(f32, Vec<String>, bool)> = None;
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let sz = (mid as f32).clamp(floor_size, ceil_size);
            let (ok, lines, used_h) = fits_at(sz);
            if ok {
                best = Some((sz, lines, used_h));
                lo = mid + 1;
            } else {
                hi = mid - 1;
            }
        }
        best
    };

    // Pass 1: zero hyphenation (preferred)
    let pass1 = run_search(false);
    let need_last_resort = allow_hyphenation
        && text_has_hyphenatable_word(text)
        && match pass1 {
            None => true,
            Some((sz, _, _)) => sz < ceil_size * 0.85,
        };
    if need_last_resort {
        if let Some((sz2, lines2, used_h2)) = run_search(true) {
            let accept = match &pass1 {
                None => true,
                Some((sz1, _, _)) => sz2 >= *sz1 + 2.0,
            };
            if accept {
                return (sz2, lines2, false, used_h2);
            }
        }
    }

    if let Some((sz, lines, used_h)) = pass1 {
        return (sz, lines, false, used_h);
    }

    let min_scale = PxScale::from(floor_size);
    let (lines, _, used_h) = wrap_balanced_rect_ex(
        font,
        min_scale,
        text,
        pad_w,
        letter_spacing,
        allow_hyphenation,
    );
    let scaled = font.as_scaled(min_scale);
    let line_h = (scaled.height() * line_spacing).max(floor_size * 1.05);
    let total_h = line_h * lines.len() as f32;
    let max_line_w = lines
        .iter()
        .map(|l| measure_line_width_spaced(font, min_scale, l, letter_spacing))
        .fold(0.0f32, f32::max);
    let overflow = total_h > pad_h + 1.5 || max_line_w > pad_w + 1.5;
    (floor_size, lines, overflow, used_h)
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

fn should_rotate_in_tategaki(ch: char) -> bool {
    matches!(
        ch,
        '…' | '‥'
            | '—'
            | '–'
            | '―'
            | 'ー'
            | '〜'
            | '~'
            | '「'
            | '」'
            | '『'
            | '』'
            | '('
            | ')'
            | '（'
            | '）'
            | '['
            | ']'
            | '［'
            | '］'
            | '【'
            | '】'
            | '〈'
            | '〉'
            | '《'
            | '》'
            | '-'
            | '='
    )
}

fn tategaki_char_advance(ch: char, sz: f32, letter_spacing: f32) -> f32 {
    if ch.is_whitespace() {
        (sz * 0.45).max(4.0)
    } else {
        (sz * 1.02 + letter_spacing).max(sz * 0.72)
    }
}

fn wrap_tategaki_columns(text: &str, sz: f32, max_col_h: f32, letter_spacing: f32) -> Vec<String> {
    let mut columns: Vec<String> = Vec::new();
    let max_h = max_col_h.max(sz * 1.05);
    for raw_para in text.replace('\r', "").split('\n') {
        let chars: Vec<char> = raw_para.trim().chars().collect();
        if chars.is_empty() {
            columns.push(String::new());
            continue;
        }
        let mut cur = String::new();
        let mut cur_h = 0.0f32;
        for ch in chars {
            let adv = tategaki_char_advance(ch, sz, letter_spacing);
            if !cur.is_empty() && cur_h + adv > max_h + 0.5 {
                columns.push(cur);
                cur = String::new();
                cur_h = 0.0;
                if ch.is_whitespace() {
                    continue;
                }
            }
            cur.push(ch);
            cur_h += adv;
        }
        if !cur.is_empty() {
            columns.push(cur);
        }
    }
    if columns.is_empty() {
        columns.push(String::new());
    }
    columns
}

fn rasterize_tategaki_offscreen<F: Font>(
    font: &F,
    sz: f32,
    columns: &[String],
    line_spacing: f32,
    color: [u8; 4],
    stroke: Option<([u8; 4], i32)>,
    letter_spacing: f32,
) -> (RgbaImage, Option<(u32, u32, u32, u32)>) {
    let scale = PxScale::from(sz);
    let scaled = font.as_scaled(scale);
    let col_step = (sz * line_spacing.clamp(0.9, 2.0)).max(sz * 1.08);
    let max_col_h = columns
        .iter()
        .map(|col| {
            col.chars()
                .map(|ch| tategaki_char_advance(ch, sz, letter_spacing))
                .sum::<f32>()
        })
        .fold(sz, f32::max);
    let pad = (sz * 0.9).ceil() as u32 + stroke.map(|(_, r)| r.max(0) as u32 * 2).unwrap_or(0) + 12;
    let total_w = (columns.len().max(1) as f32 * col_step).ceil() as u32;
    let off_w = total_w.saturating_add(pad * 2).max(16);
    let off_h = (max_col_h.ceil() as u32).saturating_add(pad * 2).max(16);
    let mut glyph_mask = RgbaImage::from_pixel(off_w, off_h, Rgba([0, 0, 0, 0]));

    let num_cols = columns.len().max(1);
    for (col_idx, col_text) in columns.iter().enumerate() {
        // Authentic manga Tategaki: column 0 is on the RIGHT, progressing right-to-left.
        let rtl_idx = num_cols - 1 - col_idx;
        let col_cx = pad as f32 + (rtl_idx as f32 + 0.5) * col_step;
        let mut cur_y = pad as f32;

        for ch in col_text.chars() {
            let adv = tategaki_char_advance(ch, sz, letter_spacing);
            if ch.is_whitespace() {
                cur_y += adv;
                continue;
            }
            let gid = scaled.glyph_id(ch);
            let glyph = gid.with_scale_and_position(scale, ab_glyph::point(0.0, scaled.ascent()));
            if let Some(og) = font.outline_glyph(glyph) {
                let bb = og.px_bounds();
                let gw = ((bb.max.x - bb.min.x).ceil() as u32).max(1);
                let gh = ((bb.max.y - bb.min.y).ceil() as u32).max(1);
                let mut cell = RgbaImage::from_pixel(gw, gh, Rgba([0, 0, 0, 0]));
                og.draw(|gx, gy, cov| {
                    if cov > 0.01 && gx < gw && gy < gh {
                        let a = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
                        cell.put_pixel(gx, gy, Rgba([color[0], color[1], color[2], a]));
                    }
                });
                let final_cell = if should_rotate_in_tategaki(ch) {
                    image::imageops::rotate90(&cell)
                } else {
                    cell
                };
                let (fw, fh) = final_cell.dimensions();
                let dst_x0 = (col_cx - fw as f32 * 0.5).round() as i32;
                let dst_y0 = (cur_y + (adv - fh as f32) * 0.5).round() as i32;
                for py in 0..fh {
                    let cy = dst_y0 + py as i32;
                    if cy < 0 || cy >= off_h as i32 {
                        continue;
                    }
                    for px in 0..fw {
                        let cx = dst_x0 + px as i32;
                        if cx < 0 || cx >= off_w as i32 {
                            continue;
                        }
                        let sp = final_cell.get_pixel(px, py).0;
                        if sp[3] > 0 {
                            blend_pixel(
                                &mut glyph_mask,
                                cx,
                                cy,
                                [color[0], color[1], color[2], color[3]],
                                sp[3] as f32 / 255.0,
                            );
                        }
                    }
                }
            }
            cur_y += adv;
        }
    }

    // Apply clean halo/stroke underneath the vertical glyphs if requested
    let offscreen = if let Some((s_color, s_rad)) = stroke {
        if s_rad > 0 {
            let mut out = RgbaImage::from_pixel(off_w, off_h, Rgba([0, 0, 0, 0]));
            let r2 = s_rad * s_rad;
            let mut stroke_cov: std::collections::HashMap<(i32, i32), f32> =
                std::collections::HashMap::new();
            for y in 0..off_h {
                for x in 0..off_w {
                    let a = glyph_mask.get_pixel(x, y).0[3];
                    if a > 12 {
                        let cov = a as f32 / 255.0;
                        for dy in -s_rad..=s_rad {
                            for dx in -s_rad..=s_rad {
                                if dx * dx + dy * dy <= r2 {
                                    let entry = stroke_cov
                                        .entry((x as i32 + dx, y as i32 + dy))
                                        .or_insert(0.0);
                                    if cov > *entry {
                                        *entry = cov;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            for ((px, py), cov) in stroke_cov {
                blend_pixel(&mut out, px, py, s_color, cov);
            }
            for y in 0..off_h {
                for x in 0..off_w {
                    let p = glyph_mask.get_pixel(x, y).0;
                    if p[3] > 0 {
                        blend_pixel(&mut out, x as i32, y as i32, [p[0], p[1], p[2], 255], p[3] as f32 / 255.0);
                    }
                }
            }
            out
        } else {
            glyph_mask
        }
    } else {
        glyph_mask
    };

    let bounds = alpha_bounds(&offscreen);
    (offscreen, bounds)
}

fn render_tategaki_ex<F: Font>(
    canvas: &mut RgbaImage,
    font: &F,
    text: &str,
    rect: Rect,
    requested_size: Option<f32>,
    color: [u8; 4],
    stroke: Option<([u8; 4], i32)>,
    line_spacing: f32,
    opts: &TypesetOptions,
) -> TypesetRenderMetrics {
    let start_size = requested_size.unwrap_or_else(|| (rect.w as f32 * 0.28).clamp(14.0, 56.0));
    let floor_size = opts.minimum_size.clamp(6.0, 140.0);
    let pad = opts.padding.max(0.0);
    let pad_w = if pad > 0.0 {
        (rect.w as f32 - pad * 2.0).max(12.0)
    } else {
        (rect.w as f32 * 0.90).max(12.0)
    };
    let pad_h = if pad > 0.0 {
        (rect.h as f32 - pad * 2.0).max(16.0)
    } else {
        (rect.h as f32 * 0.90).max(16.0)
    };
    let mask_ref = opts.bubble_mask.as_ref().filter(|m| m.is_contour());

    let try_at_size = |sz: f32| -> (
        Vec<String>,
        RgbaImage,
        (u32, u32, u32, u32),
        i32,
        i32,
        f32,
        [f32; 2],
        bool,
        bool,
        String,
    ) {
        let gap_px = font_relative_gap(sz, opts.gap_ratio);
        let (cx, cy, max_w, max_h, used_mask, mask_source) = if let Some(mask) = mask_ref {
            if let Some((mcx, mcy, sb, cnt)) = mask.safe_centroid_and_bounds(gap_px) {
                let rect_area = (rect.w.max(1) as f32) * (rect.h.max(1) as f32);
                if sb[2] >= 16 && sb[3] >= 16 && (cnt as f32) >= rect_area * 0.12 {
                    (
                        mcx,
                        mcy,
                        sb[2] as f32,
                        sb[3] as f32,
                        true,
                        mask.mask_source.clone(),
                    )
                } else {
                    (
                        rect.x as f32 + rect.w as f32 * 0.5,
                        rect.y as f32 + rect.h as f32 * 0.5,
                        pad_w,
                        pad_h,
                        false,
                        "rect_fallback".to_string(),
                    )
                }
            } else {
                (
                    rect.x as f32 + rect.w as f32 * 0.5,
                    rect.y as f32 + rect.h as f32 * 0.5,
                    pad_w,
                    pad_h,
                    false,
                    "rect_fallback".to_string(),
                )
            }
        } else {
            (
                rect.x as f32 + rect.w as f32 * 0.5,
                rect.y as f32 + rect.h as f32 * 0.5,
                pad_w,
                pad_h,
                false,
                "manual_box".to_string(),
            )
        };

        let cols = wrap_tategaki_columns(text, sz, max_h, opts.letter_spacing);
        let (off, maybe_b) = rasterize_tategaki_offscreen(
            font,
            sz,
            &cols,
            line_spacing,
            color,
            stroke,
            opts.letter_spacing,
        );
        let bounds = maybe_b.unwrap_or((0, 0, 0, 0));
        let (min_x, min_y, max_x, max_y) = bounds;
        let iw = (max_x.saturating_sub(min_x) + 1) as f32;
        let ih = (max_y.saturating_sub(min_y) + 1) as f32;
        let dx = (cx - (min_x + max_x) as f32 * 0.5).round() as i32;
        let dy = (cy + opts.vertical_offset - (min_y + max_y) as f32 * 0.5).round() as i32;

        let fits = if used_mask {
            if let Some(mask) = mask_ref {
                all_ink_inside_safe_mask(&off, bounds, dx, dy, mask, gap_px)
            } else {
                iw <= max_w + 1.5 && ih <= max_h + 1.5
            }
        } else {
            iw <= max_w + 1.5 && ih <= max_h + 1.5
        };

        (cols, off, bounds, dx, dy, gap_px, [cx, cy], fits, used_mask, mask_source)
    };

    let (eff_sz, cols, off, bounds, dx, dy, gap_px, center, passed, used_mask, mask_source) =
        if opts.auto_fit {
            let ceil_sz = if opts.respect_requested_cap {
                start_size.clamp(floor_size, 112.0)
            } else {
                start_size.max(pad_w.min(pad_h)).clamp(floor_size, 112.0)
            };
            let mut lo = floor_size.floor() as i32;
            let mut hi = ceil_sz.ceil() as i32;
            let mut best = None;
            while lo <= hi {
                let mid = lo + (hi - lo) / 2;
                let sz = (mid as f32).clamp(floor_size, ceil_sz);
                let res = try_at_size(sz);
                if res.7 {
                    best = Some((sz, res));
                    lo = mid + 1;
                } else {
                    hi = mid - 1;
                }
            }
            if let Some((sz, res)) = best {
                (sz, res.0, res.1, res.2, res.3, res.4, res.5, res.6, true, res.8, res.9)
            } else {
                let res = try_at_size(floor_size);
                (floor_size, res.0, res.1, res.2, res.3, res.4, res.5, res.6, res.7, res.8, res.9)
            }
        } else {
            let sz = start_size.clamp(6.0, 144.0);
            let res = try_at_size(sz);
            (sz, res.0, res.1, res.2, res.3, res.4, res.5, res.6, res.7, res.8, res.9)
        };

    composite_offscreen_onto_canvas(canvas, &off, dx, dy);
    let (min_x, min_y, max_x, max_y) = bounds;
    TypesetRenderMetrics {
        effective_size: eff_sz,
        lines: cols,
        overflow: !passed,
        content_rect: [
            min_x as i32 + dx,
            min_y as i32 + dy,
            (max_x.saturating_sub(min_x) + 1) as i32,
            (max_y.saturating_sub(min_y) + 1) as i32,
        ],
        used_mask,
        mask_source,
        gap_px,
        pixel_check_passed: passed,
        optical_center: center,
        used_hyphenation: false,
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
        flat_opts.bubble_mask = None;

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
    let stroke_cfg = stroke.map(|(c, r)| (c, r.min(6) as i32));
    let floor_size = opts.minimum_size.clamp(6.0, 140.0);

    // --- PATH 0: True Vertical Manga Text (Tategaki: top-to-bottom, right-to-left columns) ---
    if opts.vertical_text {
        return Ok(render_tategaki_ex(
            canvas,
            &font,
            text,
            rect,
            requested_size,
            color,
            stroke_cfg,
            line_spacing,
            opts,
        ));
    }

    // --- PATH A: Bubble-Mask-Driven Layout (tail-stripped body_mask -> font-relative safe_mask -> balanced DP -> optical centering -> alpha>=32 pixel verification) ---
    if let Some(ref mask) = opts.bubble_mask {
        if mask.is_contour() {
            // Confirm the mask stays viable at least at floor_size before committing to mask mode
            let min_gap = font_relative_gap(floor_size, opts.gap_ratio);
            let mask_viable = mask
                .safe_centroid_and_bounds(min_gap)
                .map(|(_, _, b, cnt)| {
                    let rect_area = (rect.w.max(1) as f32) * (rect.h.max(1) as f32);
                    b[2] >= 16 && b[3] >= 14 && (cnt as f32) >= rect_area * 0.12
                })
                .unwrap_or(false);

            if mask_viable {
                if opts.auto_fit {
                    let ceil_sz = if opts.respect_requested_cap {
                        start_size.clamp(floor_size, 112.0)
                    } else {
                        start_size.max(rect.h as f32).clamp(floor_size, 112.0)
                    };

                    let run_mask_search = |allow_hyph: bool| {
                        let mut lo = floor_size.floor() as i32;
                        let mut hi = ceil_sz.ceil() as i32;
                        let mut best: Option<(
                            f32,
                            Vec<String>,
                            RgbaImage,
                            (u32, u32, u32, u32),
                            i32,
                            i32,
                            f32,
                            [f32; 2],
                            bool,
                        )> = None;
                        while lo <= hi {
                            let mid = lo + (hi - lo) / 2;
                            let sz = (mid as f32).clamp(floor_size, ceil_sz);
                            if let Some((lines, off, bounds, dx, dy, gap_px, center, ok, used_h)) =
                                try_layout_in_mask(
                                    &font,
                                    text,
                                    sz,
                                    line_spacing,
                                    color,
                                    stroke_cfg,
                                    opts,
                                    mask,
                                    rect,
                                    allow_hyph,
                                )
                            {
                                if ok {
                                    best = Some((
                                        sz, lines, off, bounds, dx, dy, gap_px, center, used_h,
                                    ));
                                    lo = mid + 1;
                                    continue;
                                }
                            }
                            hi = mid - 1;
                        }
                        best
                    };

                    // Pass 1: strictly zero syllable hyphenation (preferred)
                    let pass1 = run_mask_search(false);
                    // Pass 2 (last-resort syllable hyphenation): ONLY when Pass 1 overflowed OR
                    // was forced below 85% of target size by a long unhyphenated word, AND Pass 2
                    // either resolves overflow or yields >= +2 px improvement.
                    let need_last_resort = opts.allow_hyphenation
                        && text_has_hyphenatable_word(text)
                        && match &pass1 {
                            None => true,
                            Some((sz, ..)) => *sz < ceil_sz * 0.85,
                        };
                    let mut chosen = pass1;
                    if need_last_resort {
                        if let Some(p2) = run_mask_search(true) {
                            let accept = match &chosen {
                                None => true,
                                Some(p1) => p2.0 >= p1.0 + 2.0,
                            };
                            if accept {
                                chosen = Some(p2);
                            }
                        }
                    }

                    if let Some((sz, lines, off, bounds, dx, dy, gap_px, center, used_h)) = chosen {
                        composite_offscreen_onto_canvas(canvas, &off, dx, dy);
                        let (min_x, min_y, max_x, max_y) = bounds;
                        return Ok(TypesetRenderMetrics {
                            effective_size: sz,
                            lines,
                            overflow: false,
                            content_rect: [
                                min_x as i32 + dx,
                                min_y as i32 + dy,
                                (max_x - min_x + 1) as i32,
                                (max_y - min_y + 1) as i32,
                            ],
                            used_mask: true,
                            mask_source: mask.mask_source.clone(),
                            gap_px,
                            pixel_check_passed: true,
                            optical_center: center,
                            used_hyphenation: used_h,
                        });
                    }

                    // Did not fit inside safe_mask even at minimum_size -> render at floor_size & flag overflow
                    let gap_px = font_relative_gap(floor_size, opts.gap_ratio);
                    let (cx, cy, safe_bounds, _) = mask
                        .safe_centroid_and_bounds(gap_px)
                        .unwrap_or((
                            rect.x as f32 + rect.w as f32 * 0.5,
                            rect.y as f32 + rect.h as f32 * 0.5,
                            [rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32],
                            0,
                        ));
                    let safe_w = (safe_bounds[2] as f32).max(16.0);
                    let min_scale = PxScale::from(floor_size);
                    let (lines, _, used_h) = wrap_balanced_rect_ex(
                        &font,
                        min_scale,
                        text,
                        safe_w,
                        opts.letter_spacing,
                        opts.allow_hyphenation,
                    );
                    let (off, maybe_b) = rasterize_lines_offscreen(
                        &font,
                        floor_size,
                        &lines,
                        line_spacing,
                        opts.alignment.as_str(),
                        safe_w,
                        color,
                        stroke_cfg,
                        opts.letter_spacing,
                    );
                    let bounds = maybe_b.unwrap_or((0, 0, 0, 0));
                    let (min_x, min_y, max_x, max_y) = bounds;
                    let dx = (cx - (min_x + max_x) as f32 * 0.5).round() as i32;
                    let dy = (cy + opts.vertical_offset - (min_y + max_y) as f32 * 0.5).round() as i32;
                    let passed = all_ink_inside_safe_mask(&off, bounds, dx, dy, mask, gap_px);
                    composite_offscreen_onto_canvas(canvas, &off, dx, dy);
                    return Ok(TypesetRenderMetrics {
                        effective_size: floor_size,
                        lines,
                        overflow: !passed,
                        content_rect: [
                            min_x as i32 + dx,
                            min_y as i32 + dy,
                            (max_x - min_x + 1) as i32,
                            (max_y - min_y + 1) as i32,
                        ],
                        used_mask: true,
                        mask_source: mask.mask_source.clone(),
                        gap_px,
                        pixel_check_passed: passed,
                        optical_center: [cx, cy],
                        used_hyphenation: used_h,
                    });
                } else {
                    // Manual font size (`auto_fit = false`) while still bound to mask: wrap to safe_mask and verify pixels.
                    // Try unhyphenated first; only try syllable hyphenation if unhyphenated overflows.
                    let sz = start_size.clamp(6.0, 144.0);
                    let gap_px = font_relative_gap(sz, opts.gap_ratio);
                    let mut manual_res = try_layout_in_mask(
                        &font,
                        text,
                        sz,
                        line_spacing,
                        color,
                        stroke_cfg,
                        opts,
                        mask,
                        rect,
                        false,
                    );
                    let manual_passed = manual_res.as_ref().map(|r| r.7).unwrap_or(false);
                    if opts.allow_hyphenation && !manual_passed && text_has_hyphenatable_word(text) {
                        if let Some(p2) = try_layout_in_mask(
                            &font,
                            text,
                            sz,
                            line_spacing,
                            color,
                            stroke_cfg,
                            opts,
                            mask,
                            rect,
                            true,
                        ) {
                            if p2.7 {
                                manual_res = Some(p2);
                            }
                        }
                    }
                    if let Some((lines, off, bounds, dx, dy, gap_px, center, passed, used_h)) =
                        manual_res
                    {
                        composite_offscreen_onto_canvas(canvas, &off, dx, dy);
                        let (min_x, min_y, max_x, max_y) = bounds;
                        return Ok(TypesetRenderMetrics {
                            effective_size: sz,
                            lines,
                            overflow: !passed,
                            content_rect: [
                                min_x as i32 + dx,
                                min_y as i32 + dy,
                                (max_x - min_x + 1) as i32,
                                (max_y - min_y + 1) as i32,
                            ],
                            used_mask: true,
                            mask_source: mask.mask_source.clone(),
                            gap_px,
                            pixel_check_passed: passed,
                            optical_center: center,
                            used_hyphenation: used_h,
                        });
                    }
                    // Even if safe_mask collapsed at manual large size, render centered at body centroid and flag overflow
                    let (cx, cy, safe_bounds, _) = mask
                        .safe_centroid_and_bounds(2.0)
                        .unwrap_or((
                            rect.x as f32 + rect.w as f32 * 0.5,
                            rect.y as f32 + rect.h as f32 * 0.5,
                            [rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32],
                            0,
                        ));
                    let safe_w = (safe_bounds[2] as f32).max(16.0);
                    let (lines, _) = wrap_balanced_rect(
                        &font,
                        PxScale::from(sz),
                        text,
                        safe_w,
                        opts.letter_spacing,
                    );
                    let (off, maybe_b) = rasterize_lines_offscreen(
                        &font,
                        sz,
                        &lines,
                        line_spacing,
                        opts.alignment.as_str(),
                        safe_w,
                        color,
                        stroke_cfg,
                        opts.letter_spacing,
                    );
                    let bounds = maybe_b.unwrap_or((0, 0, 0, 0));
                    let (min_x, min_y, max_x, max_y) = bounds;
                    let dx = (cx - (min_x + max_x) as f32 * 0.5).round() as i32;
                    let dy = (cy + opts.vertical_offset - (min_y + max_y) as f32 * 0.5).round() as i32;
                    let passed = all_ink_inside_safe_mask(&off, bounds, dx, dy, mask, gap_px);
                    composite_offscreen_onto_canvas(canvas, &off, dx, dy);
                    return Ok(TypesetRenderMetrics {
                        effective_size: sz,
                        lines,
                        overflow: !passed,
                        content_rect: [
                            min_x as i32 + dx,
                            min_y as i32 + dy,
                            (max_x - min_x + 1) as i32,
                            (max_y - min_y + 1) as i32,
                        ],
                        used_mask: true,
                        mask_source: mask.mask_source.clone(),
                        gap_px,
                        pixel_check_passed: passed,
                        optical_center: [cx, cy],
                        used_hyphenation: false,
                    });
                }
            }
        }
    }

    // --- PATH B: Manual-Box / Fallback-Rect Layout (balanced DP rectangular wrap + optical ink centering at alpha>=32) ---
    let mut pad = opts.padding.max(0.0);
    if opts.bubble_mask.is_some() && opts.respect_requested_cap && pad <= 4.0 {
        // Gentle breathing room when a bubble fell back to `fallback_rect` (broken/open outline)
        pad = pad.max((font_relative_gap(start_size, opts.gap_ratio) * 0.75).min(rect.w.min(rect.h) as f32 * 0.14));
    }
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

    let (size, lines, overflow, used_hyphenation) = if opts.auto_fit {
        autofit_layout_ex(
            &font,
            text,
            rect,
            start_size,
            opts.minimum_size,
            line_spacing,
            pad,
            opts.letter_spacing,
            opts.respect_requested_cap,
            opts.allow_hyphenation,
        )
    } else {
        let sz = start_size.clamp(6.0, 144.0);
        let scale = PxScale::from(sz);
        let (mut ls, mut word_ov, mut used_h) =
            wrap_balanced_rect_ex(&font, scale, text, pad_w, opts.letter_spacing, false);
        let scaled = font.as_scaled(scale);
        let lh = (scaled.height() * line_spacing).max(sz * 1.05);
        let mut ov = word_ov
            || (lh * ls.len() as f32) > pad_h + 1.5
            || ls
                .iter()
                .map(|l| measure_line_width_spaced(&font, scale, l, opts.letter_spacing))
                .fold(0.0f32, f32::max)
                > pad_w + 1.5;
        if opts.allow_hyphenation && ov && text_has_hyphenatable_word(text) {
            let (ls2, wov2, uh2) =
                wrap_balanced_rect_ex(&font, scale, text, pad_w, opts.letter_spacing, true);
            let ov2 = wov2
                || (lh * ls2.len() as f32) > pad_h + 1.5
                || ls2
                    .iter()
                    .map(|l| measure_line_width_spaced(&font, scale, l, opts.letter_spacing))
                    .fold(0.0f32, f32::max)
                    > pad_w + 1.5;
            if !ov2 {
                ls = ls2;
                word_ov = wov2;
                used_h = uh2;
                ov = false;
            }
        }
        let _ = word_ov;
        (sz, ls, ov, used_h)
    };

    let (offscreen, maybe_bounds) = rasterize_lines_offscreen(
        &font,
        size,
        &lines,
        line_spacing,
        opts.alignment.as_str(),
        pad_w,
        color,
        stroke_cfg,
        opts.letter_spacing,
    );
    let target_cx = rect.x as f32 + rect.w as f32 * 0.5;
    let target_cy = rect.y as f32 + rect.h as f32 * 0.5;
    let (c_rect, pixel_ok) = if let Some((min_x, min_y, max_x, max_y)) = maybe_bounds {
        let ink_cx = (min_x + max_x) as f32 * 0.5;
        let ink_cy = (min_y + max_y) as f32 * 0.5;
        let dx = match opts.alignment.as_str() {
            "left" => (rect.x as f32 + pad).round() as i32 - min_x as i32,
            "right" => (rect.x as f32 + rect.w as f32 - pad).round() as i32 - max_x as i32 - 1,
            _ => (target_cx - ink_cx).round() as i32,
        };
        let dy = (target_cy + opts.vertical_offset - ink_cy).round() as i32;
        composite_offscreen_onto_canvas(canvas, &offscreen, dx, dy);
        let cx0 = min_x as i32 + dx;
        let cy0 = min_y as i32 + dy;
        let cw = (max_x - min_x + 1) as i32;
        let ch = (max_y - min_y + 1) as i32;
        let inside_box = cx0 >= rect.x as i32 - 1
            && cy0 >= rect.y as i32 - 1
            && (cx0 + cw) <= (rect.x + rect.w) as i32 + 1
            && (cy0 + ch) <= (rect.y + rect.h) as i32 + 1;
        ([cx0, cy0, cw.max(1), ch.max(1)], inside_box)
    } else {
        ([rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32], true)
    };

    let mask_src = opts
        .bubble_mask
        .as_ref()
        .map(|m| m.mask_source.clone())
        .unwrap_or_else(|| "manual_box".to_string());

    Ok(TypesetRenderMetrics {
        effective_size: size,
        lines,
        overflow: overflow || !pixel_ok,
        content_rect: c_rect,
        used_mask: false,
        mask_source: mask_src,
        gap_px: pad,
        pixel_check_passed: !overflow && pixel_ok,
        optical_center: [target_cx, target_cy],
        used_hyphenation,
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

    #[cfg(windows)]
    #[test]
    fn mask_layout_matches_preview_to_export_and_verifies_pixels_with_alpha_threshold() {
        let Ok(font_path) = resolve_default_font_path(None) else {
            return;
        };
        let font_bytes = std::fs::read(&font_path).unwrap();

        // Build a synthetic 280x320 page containing an oval speech bubble centered at (140, 150)
        let mut page = image::RgbImage::from_pixel(280, 320, image::Rgb([255, 255, 255]));
        for y in 0..320i32 {
            for x in 0..280i32 {
                let dx = (x - 140) as f32 / 78.0;
                let dy = (y - 150) as f32 / 102.0;
                let d = dx * dx + dy * dy;
                if (0.91..=1.08).contains(&d) {
                    page.put_pixel(x as u32, y as u32, image::Rgb([15, 15, 15]));
                }
            }
        }
        let bubble_rect = [64, 50, 152, 200];
        let mask = crate::server::bubble_fit::extract_bubble_mask(&page, bubble_rect, &[]);
        assert_eq!(mask.mask_source, "contour");

        let text = "NANAKI! NANTI KAMU TELAT PERGI KE SEKOLAH LHO!!!";

        // 1. Export render (page-space rect & mask)
        let mut export_canvas = RgbaImage::from_pixel(280, 320, Rgba([0, 0, 0, 0]));
        let export_opts = TypesetOptions {
            auto_fit: true,
            minimum_size: 8.0,
            alignment: "center".to_string(),
            padding: 2.0,
            bubble_mask: Some(mask.clone()),
            respect_requested_cap: true,
            ..Default::default()
        };
        let export_m = render_typeset_ex(
            &mut export_canvas,
            &font_bytes,
            text,
            Rect { x: 64, y: 50, w: 152, h: 200 },
            Some(22.0),
            [17, 18, 22, 255],
            None,
            1.08,
            &export_opts,
        )
        .unwrap();

        assert!(export_m.used_mask, "Mask mode should be active");
        assert!(export_m.pixel_check_passed && !export_m.overflow, "All ink pixels (alpha >= 32) must fit inside safe_mask");
        // Verify every single visible ink pixel (alpha >= INK_ALPHA_THRESHOLD) lies inside safe_mask(gap_px)
        for py in 0..320u32 {
            for px in 0..280u32 {
                if export_canvas.get_pixel(px, py).0[3] >= INK_ALPHA_THRESHOLD {
                    assert!(
                        mask.is_safe_page(px as i32, py as i32, export_m.gap_px),
                        "Ink pixel ({px},{py}) fell outside safe_mask(gap={})",
                        export_m.gap_px
                    );
                }
            }
        }

        // 2. Preview render (bleed canvas + shifted mask) must match Export BIT-FOR-BIT!
        let bleed = 70u32;
        let mut preview_canvas = RgbaImage::from_pixel(152 + bleed * 2, 200 + bleed * 2, Rgba([0, 0, 0, 0]));
        let shifted = mask.shifted(bleed as i32 - 64, bleed as i32 - 50);
        let preview_opts = TypesetOptions {
            bubble_mask: Some(shifted),
            ..export_opts.clone()
        };
        let preview_m = render_typeset_ex(
            &mut preview_canvas,
            &font_bytes,
            text,
            Rect { x: bleed, y: bleed, w: 152, h: 200 },
            Some(22.0),
            [17, 18, 22, 255],
            None,
            1.08,
            &preview_opts,
        )
        .unwrap();

        assert_eq!(preview_m.effective_size, export_m.effective_size);
        assert_eq!(preview_m.lines, export_m.lines);
        assert_eq!(preview_m.overflow, export_m.overflow);
        assert_eq!(preview_m.gap_px, export_m.gap_px);
        // Compare cropped bounding region pixel-for-pixel
        for dy in 0..200u32 {
            for dx in 0..152u32 {
                let ep = export_canvas.get_pixel(64 + dx, 50 + dy).0;
                let pp = preview_canvas.get_pixel(bleed + dx, bleed + dy).0;
                assert_eq!(ep, pp, "Preview vs Export pixel mismatch at ({dx},{dy})");
            }
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore]
    fn render_stage1_before_after_4_pages() {
        let out_dir = PathBuf::from(
            r"C:\Users\ASUS\.gemini\antigravity\brain\2a48f708-ba14-4ea9-9287-5444aa9c35fa",
        );
        // Clean hand-typed Indonesian dialogues (zero OCR typos, zero pre-inserted wrap hyphens)
        // matched by normalized bubble center `(nx, ny)` on each of the 4 reference pages.
        let samples: [(&str, &str, &[(f32, f32, &str)]); 4] = [
            (
                "page1",
                r"C:\Users\ASUS\.gemini\antigravity\brain\2a48f708-ba14-4ea9-9287-5444aa9c35fa\.user_uploaded\media_1797972351282_9b09d07e.jpg",
                &[
                    (0.26, 0.16, "OK, BUNDS"),
                    (0.33, 0.14, "KAU JUGA, CEPAT PERGI!"),
                    (0.45, 0.18, "KARENA EMANG BEGITU SIFATNYA."),
                    (0.13, 0.31, "SIP, KELAR!"),
                    (0.60, 0.28, "PEREMPUAN, DARI JAMAN UNTA SAMPAI TOYOTA SELALU INGIN MENJADI YANG TERCANTIK."),
                    (0.71, 0.20, "IYA, KAN?"),
                    (0.82, 0.17, "BAGUS NANAKI! KECANTIKAN ITU MEMANG NOMOR SATU!"),
                    (0.24, 0.75, "HIRO!"),
                    (0.44, 0.72, "MAAP! MUNGKIN LAIN KALI..."),
                    (0.68, 0.76, "PASTI SI COWOK ITU LAGI, KAN?!"),
                    (0.81, 0.74, "KAU TIDAK MAU IKUT KARAOKEAN SAMA KITA LAGI, NANAKI?"),
                ],
            ),
            (
                "page2",
                r"C:\Users\ASUS\.gemini\antigravity\brain\2a48f708-ba14-4ea9-9287-5444aa9c35fa\.user_uploaded\media_1797972351306_3c557683.jpg",
                &[
                    (0.16, 0.19, "HMM, YAH LUMAYAN LAMA."),
                    (0.31, 0.14, "MAAF! APA KAU SUDAH LAMA MENUNGGU?"),
                    (0.27, 0.57, "AKU SUDAH BERPACARAN DENGAN HIRO SELAMA 3 BULAN."),
                    (0.82, 0.56, "TAPI KARENA KAU CANTIK HARI INI, AKAN KUMAAFKAN KAU."),
                    (0.68, 0.62, "EHEH-EHEH..."),
                    (0.27, 0.81, "HMM, KEMANA YA..."),
                    (0.35, 0.76, "JADI, KITA MAU KEMANA SEKARANG?"),
                    (0.84, 0.80, "DIA GANTENG, BAIK PULA."),
                    (0.78, 0.86, "PACAR TERBAIK YANG BISA KAU BAYANGKAN."),
                ],
            ),
            (
                "page3",
                r"C:\Users\ASUS\.gemini\antigravity\brain\2a48f708-ba14-4ea9-9287-5444aa9c35fa\.user_uploaded\media_1797972351340_ebc7aca4.jpg",
                &[
                    (0.23, 0.17, "NANAKI! NANTI KAMU TELAT PERGI KE SEKOLAH LHO!!!"),
                    (0.81, 0.37, "BENTAR BUN!!! PONIKU MASIH LOM JADI INI!"),
                    (0.70, 0.52, "MANA MUNGKIN AKU KELUAR MASIH JELEK GINI?"),
                    (0.24, 0.60, "FUJISHIRO NANAKI (17)"),
                    (0.40, 0.85, "JADI HARUS AKU RAPIHKAN APAPUN ALASANNYA!"),
                    (0.54, 0.78, "RAMBUT CANTIKKU INI LEBIH PENTING DIBANDING APAPUN DALAM HIDUPKU!"),
                    (0.67, 0.76, "SIAPA YANG PEDULI JUGA AMA KETERLAMBATAN..."),
                    (0.84, 0.74, "DANDAN LAGI? TERUS GIMANA KALAU KAMUNYA TELAT?"),
                ],
            ),
            (
                "page4",
                r"C:\Users\ASUS\.gemini\antigravity\brain\2a48f708-ba14-4ea9-9287-5444aa9c35fa\.user_uploaded\media_1797972351353_4fd1103f.jpg",
                &[
                    (0.50, 0.20, "MAAF-"),
                    (0.50, 0.51, "EH?!"),
                    (0.13, 0.79, "AHAHAH, KAMU BENER JUGA."),
                    (0.23, 0.72, "AKU SIH GAMAU INGET NAMA ORANG SEJELEK DIA!"),
                    (0.35, 0.85, "SIAPA JUGA YANG PEDULI!"),
                    (0.43, 0.80, "SIAPA NAMANYA YA..."),
                    (0.50, 0.73, "BUKANNYA DIA TEMAN SEKELASMU?"),
                    (0.62, 0.75, "HUH?"),
                    (0.83, 0.73, "A-AKU MINTA MAAF!"),
                ],
            ),
        ];

        let (_, font_bytes, font_index, resolved_fam, _, _) =
            crate::server::typeset_export_routes::resolve_font_bytes("Komika Text Kaps", 700, false)
                .expect("font must resolve");
        eprintln!("[Stage1-v2] Using font: {resolved_fam}");

        for (tag, img_path, clean_entries) in samples {
            let p = Path::new(img_path);
            if !p.is_file() {
                eprintln!("[Stage1-v2] Missing sample: {img_path}");
                continue;
            }
            let dyn_img = image::open(p).expect("open sample");
            let source = dyn_img.to_rgb8();
            let (w, h) = source.dimensions();
            let det = crate::ai::ogkalu::detect_text_bubbles_in_image(&dyn_img, false)
                .expect("ogkalu detect");
            let raw_rects: Vec<[i32; 4]> = det
                .boxes
                .iter()
                .map(|b| [b.rect.x as i32, b.rect.y as i32, b.rect.w as i32, b.rect.h as i32])
                .collect();

            let mut fitted_rects = Vec::new();
            for (i, &r) in raw_rects.iter().enumerate() {
                let sibs: Vec<[i32; 4]> = raw_rects
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .map(|(_, &o)| o)
                    .collect();
                let (fr, _, _) =
                    crate::server::bubble_fit::fit_region_to_bubble_shape(&source, r, &sibs);
                fitted_rects.push(fr);
            }

            // Match each clean hand-typed entry to its closest detected bubble
            let mut cleaned = source.clone();
            let mut used_det = vec![false; fitted_rects.len()];
            let mut bubble_items: Vec<([i32; 4], String, BubbleMaskData)> = Vec::new();

            for &(nx, ny, clean_txt) in clean_entries {
                let mut best_idx: Option<usize> = None;
                let mut best_d = 0.14f32;
                for (i, &fr) in fitted_rects.iter().enumerate() {
                    if used_det[i] {
                        continue;
                    }
                    let cx = (fr[0] as f32 + fr[2] as f32 * 0.5) / w as f32;
                    let cy = (fr[1] as f32 + fr[3] as f32 * 0.5) / h as f32;
                    let d = (cx - nx).hypot(cy - ny);
                    if d < best_d {
                        best_d = d;
                        best_idx = Some(i);
                    }
                }
                let Some(idx) = best_idx else {
                    eprintln!("  [WARN] Unmatched clean entry on {tag}: {clean_txt}");
                    continue;
                };
                used_det[idx] = true;
                let fit_r = fitted_rects[idx];

                // Clean original text inside bubble
                let (mask, safe) =
                    crate::server::clean_routes::build_rect_text_mask(&cleaned, fit_r);
                let (med, is_solid) = crate::server::clean_routes::analyze_background_ring(
                    &cleaned,
                    &mask,
                    Some(&safe),
                );
                if is_solid {
                    crate::server::clean_routes::apply_solid_fill(&mut cleaned, &mask, med);
                } else if let Ok((inp, chg)) = crate::ai::inpaint::inpaint_lama(&cleaned, &mask) {
                    if chg > 0 {
                        cleaned = inp;
                    }
                }
                let sibs: Vec<[i32; 4]> = fitted_rects
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != idx)
                    .map(|(_, &r)| r)
                    .collect();
                let bmask = crate::server::bubble_fit::extract_bubble_mask(&source, fit_r, &sibs);
                bubble_items.push((fit_r, clean_txt.to_string(), bmask));
            }

            // Same standard size across all pages of the same resolution (default 2.4% of page width):
            // 1418w (page1 & page3) -> 34 px; 1000w (page2 & page4) -> 24 px.
            let std_sz = crate::server::typeset_export_routes::default_standard_font_size(w);
            let manual_rgba = image::DynamicImage::ImageRgb8(source.clone()).to_rgba8();
            let mut before_fix_rgba = image::DynamicImage::ImageRgb8(cleaned.clone()).to_rgba8();
            let mut after_fix_rgba = image::DynamicImage::ImageRgb8(cleaned.clone()).to_rgba8();
            let mut debug_rgba = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]));

            eprintln!(
                "\n=== {tag} ({w}x{h}) | Standar: {std_sz:.0} px ({:.2}% W) | Gap baru: {:.2} ===",
                (std_sz / w as f32) * 100.0,
                DEFAULT_MASK_GAP_FONT_RATIO
            );
            for (idx, (fit_r, txt, bmask)) in bubble_items.iter().enumerate() {
                let r = Rect {
                    x: fit_r[0].max(0) as u32,
                    y: fit_r[1].max(0) as u32,
                    w: fit_r[2].max(16) as u32,
                    h: fit_r[3].max(16) as u32,
                };
                // Col 2: Tahap 1 (gap 0.30, tanpa pemenggalan suku kata)
                let before_opts = TypesetOptions {
                    font_index,
                    auto_fit: true,
                    minimum_size: 8.0,
                    alignment: "center".to_string(),
                    padding: 2.0,
                    letter_spacing: -0.2,
                    vertical_offset: 0.0,
                    rotation: 0.0,
                    bubble_mask: Some(bmask.clone()),
                    respect_requested_cap: true,
                    gap_ratio: DEFAULT_MASK_GAP_FONT_RATIO,
                    allow_hyphenation: false,
                    vertical_text: false,
                };
                let stroke = if bmask.mask_source == "screentone_contour" {
                    Some(([255, 255, 255, 255], 3u32))
                } else {
                    None
                };
                let m_before = render_typeset_ex(
                    &mut before_fix_rgba,
                    &font_bytes,
                    txt,
                    r,
                    Some(std_sz),
                    [17, 18, 22, 255],
                    stroke,
                    1.05,
                    &before_opts,
                )
                .unwrap();

                // Col 3: Tahap 2 (gap 0.30, dengan pemenggalan suku kata opsi terakhir)
                let after_opts = TypesetOptions {
                    font_index,
                    auto_fit: true,
                    minimum_size: 8.0,
                    alignment: "center".to_string(),
                    padding: 2.0,
                    letter_spacing: -0.2,
                    vertical_offset: 0.0,
                    rotation: 0.0,
                    bubble_mask: Some(bmask.clone()),
                    respect_requested_cap: true,
                    gap_ratio: DEFAULT_MASK_GAP_FONT_RATIO,
                    allow_hyphenation: true,
                    vertical_text: false,
                };
                let m_after = render_typeset_ex(
                    &mut after_fix_rgba,
                    &font_bytes,
                    txt,
                    r,
                    Some(std_sz),
                    [17, 18, 22, 255],
                    stroke,
                    1.05,
                    &after_opts,
                )
                .unwrap();

                assert!(
                    m_after.effective_size <= std_sz + 0.01,
                    "Auto-fit dialogue exceeded standard size {std_sz}: got {}",
                    m_after.effective_size
                );

                if bmask.is_contour() {
                    let scol = if m_after.pixel_check_passed && !m_after.overflow {
                        [57, 220, 20, 230]
                    } else {
                        [255, 45, 45, 240]
                    };
                    bmask.draw_debug_contours(
                        &mut debug_rgba,
                        m_after.gap_px,
                        [0, 195, 255, 210],
                        scol,
                    );
                }
                let cx = m_after.optical_center[0].round() as i32;
                let cy = m_after.optical_center[1].round() as i32;
                for d in -6..=6 {
                    if cx + d >= 0 && cx + d < w as i32 && cy >= 0 && cy < h as i32 {
                        debug_rgba.put_pixel((cx + d) as u32, cy as u32, Rgba([255, 165, 0, 255]));
                    }
                    if cy + d >= 0 && cy + d < h as i32 && cx >= 0 && cx < w as i32 {
                        debug_rgba.put_pixel(cx as u32, (cy + d) as u32, Rgba([255, 165, 0, 255]));
                    }
                }
                let limit_note = if (m_after.effective_size - std_sz).abs() < 0.1 {
                    "batas standar"
                } else if m_after.overflow {
                    "overflow min"
                } else {
                    "lebar/tinggi mask"
                };
                eprintln!(
                    "  B{:02} | {:<32} | std={:>4.0} | t1={:>4.0} | t2={:>4.0} | hyph={:<5} | gap={:>4.1} | src={:<18} | ok={:<5} | {} | lines={:?}",
                    idx + 1,
                    txt.chars().take(32).collect::<String>(),
                    std_sz,
                    m_before.effective_size,
                    m_after.effective_size,
                    m_after.used_hyphenation,
                    m_after.gap_px,
                    m_after.mask_source,
                    m_after.pixel_check_passed && !m_after.overflow,
                    limit_note,
                    m_after.lines
                );
            }

            // Build 3-column composite: [Patokan manual | Tahap 1 (tanpa pemenggalan) | Tahap 2 (pemenggalan opsi terakhir)]
            let gap_col = 16u32;
            let comp_w = w * 3 + gap_col * 2;
            let mut comp = RgbaImage::from_pixel(comp_w, h, Rgba([24, 26, 32, 255]));
            image::imageops::overlay(&mut comp, &manual_rgba, 0, 0);
            image::imageops::overlay(&mut comp, &before_fix_rgba, (w + gap_col) as i64, 0);
            image::imageops::overlay(&mut comp, &after_fix_rgba, (w * 2 + gap_col * 2) as i64, 0);

            let out_rgb = image::DynamicImage::ImageRgba8(comp).to_rgb8();
            let scale_w = 1800u32.min(comp_w);
            let scale_h = ((h as f64 * scale_w as f64) / comp_w as f64).round() as u32;
            let resized = image::imageops::resize(
                &out_rgb,
                scale_w,
                scale_h,
                image::imageops::FilterType::Triangle,
            );
            let out_path = out_dir.join(format!("stage2_compare_{tag}.png"));
            resized.save(&out_path).expect("save comparison png");
            eprintln!("[Stage2-Compare] Saved {}", out_path.display());
        }
    }

    #[cfg(windows)]
    #[test]
    fn puebi_syllable_splitter_and_last_resort_hyphenation() {
        // Verify PUEBI Indonesian syllable splits & digraph preservation
        assert_eq!(
            split_word_into_syllables("BAYANGKAN.").unwrap(),
            vec!["BAYANG", "KAN."]
        );
        assert_eq!(
            split_word_into_syllables("TERCANTIK.").unwrap(),
            vec!["TER", "CAN", "TIK."]
        );
        assert_eq!(
            split_word_into_syllables("SEKARANG?").unwrap(),
            vec!["SEKA", "RANG?"]
        );
        assert_eq!(
            split_word_into_syllables("ALASANNYA!").unwrap(),
            vec!["ALA", "SAN", "NYA!"]
        );
        assert_eq!(
            split_word_into_syllables("KETERLAMBATAN...").unwrap(),
            vec!["KETER", "LAM", "BA", "TAN..."]
        );
        // Short words, digits, and already-hyphenated words must NOT be split
        assert!(split_word_into_syllables("NANAKI!").is_none());
        assert!(split_word_into_syllables("EHEH-EHEH...").is_none());
        assert!(split_word_into_syllables("(17)").is_none());

        let Ok(font_path) = resolve_default_font_path(None) else {
            return;
        };
        let font_bytes = std::fs::read(&font_path).unwrap();

        // 1. Wide bubble: word fits cleanly at target size -> ZERO hyphenation (strictly last resort!)
        let mut wide_page = image::RgbImage::from_pixel(360, 260, image::Rgb([255, 255, 255]));
        for y in 20..240u32 {
            for x in 20..340u32 {
                if x < 23 || x >= 337 || y < 23 || y >= 237 {
                    wide_page.put_pixel(x, y, image::Rgb([15, 15, 15]));
                }
            }
        }
        let wide_mask = crate::server::bubble_fit::extract_bubble_mask(&wide_page, [26, 26, 308, 208], &[]);
        let mut c1 = RgbaImage::from_pixel(360, 260, Rgba([0, 0, 0, 0]));
        let m_wide = render_typeset_ex(
            &mut c1,
            &font_bytes,
            "SIAPA YANG PEDULI JUGA AMA KETERLAMBATAN...",
            Rect { x: 26, y: 26, w: 308, h: 208 },
            Some(22.0),
            [17, 18, 22, 255],
            None,
            1.05,
            &TypesetOptions {
                bubble_mask: Some(wide_mask),
                respect_requested_cap: true,
                allow_hyphenation: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!m_wide.used_hyphenation, "Wide bubble must NOT hyphenate: {:?}", m_wide.lines);
        assert!(m_wide.lines.iter().all(|l| !l.ends_with('-')));

        // 2. Narrow vertical narration box with long word `BAYANGKAN.` -> last-resort hyphenation kicks in
        //    and yields a meaningfully larger readable font without overflowing!
        let mut narrow_page = image::RgbImage::from_pixel(160, 280, image::Rgb([255, 255, 255]));
        for y in 20..260u32 {
            for x in 32..128u32 {
                if x < 35 || x >= 125 || y < 23 || y >= 257 {
                    narrow_page.put_pixel(x, y, image::Rgb([15, 15, 15]));
                }
            }
        }
        let narrow_mask =
            crate::server::bubble_fit::extract_bubble_mask(&narrow_page, [38, 26, 84, 228], &[]);
        let mut c_no = RgbaImage::from_pixel(160, 280, Rgba([0, 0, 0, 0]));
        let m_no = render_typeset_ex(
            &mut c_no,
            &font_bytes,
            "PACAR TERBAIK YANG BISA KAU BAYANGKAN.",
            Rect { x: 38, y: 26, w: 84, h: 228 },
            Some(24.0),
            [17, 18, 22, 255],
            None,
            1.05,
            &TypesetOptions {
                bubble_mask: Some(narrow_mask.clone()),
                respect_requested_cap: true,
                allow_hyphenation: false,
                ..Default::default()
            },
        )
        .unwrap();
        let mut c_yes = RgbaImage::from_pixel(160, 280, Rgba([0, 0, 0, 0]));
        let m_yes = render_typeset_ex(
            &mut c_yes,
            &font_bytes,
            "PACAR TERBAIK YANG BISA KAU BAYANGKAN.",
            Rect { x: 38, y: 26, w: 84, h: 228 },
            Some(24.0),
            [17, 18, 22, 255],
            None,
            1.05,
            &TypesetOptions {
                bubble_mask: Some(narrow_mask),
                respect_requested_cap: true,
                allow_hyphenation: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(m_yes.used_hyphenation, "Narrow box should use last-resort hyphenation: {:?}", m_yes.lines);
        assert!(
            m_yes.effective_size >= m_no.effective_size + 2.0,
            "Hyphenation should improve font size: no={} yes={} lines={:?}",
            m_no.effective_size,
            m_yes.effective_size,
            m_yes.lines
        );
        assert!(!m_yes.overflow && m_yes.pixel_check_passed);
        assert!(
            m_yes.lines.iter().any(|l| l.ends_with('-')),
            "Hyphen must appear at end of a line: {:?}",
            m_yes.lines
        );
    }

    #[test]
    fn tategaki_vertical_text_renders_right_to_left_columns_and_matches_export() {
        let font_path = resolve_default_font_path(None).unwrap();
        let font_bytes = std::fs::read(&font_path).unwrap();
        let mut canvas = RgbaImage::from_pixel(160, 260, Rgba([0, 0, 0, 0]));
        let metrics = render_typeset_ex(
            &mut canvas,
            &font_bytes,
            "BRAK!\nDEG...",
            Rect { x: 20, y: 20, w: 120, h: 220 },
            Some(28.0),
            [20, 20, 24, 255],
            Some(([255, 255, 255, 255], 2)),
            1.2,
            &TypesetOptions {
                vertical_text: true,
                auto_fit: true,
                respect_requested_cap: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(metrics.lines.len(), 2, "Expected 2 vertical columns: {:?}", metrics.lines);
        assert_eq!(metrics.lines[0], "BRAK!");
        assert_eq!(metrics.lines[1], "DEG...");
        assert!(!metrics.overflow, "Tategaki text should fit cleanly without overflow");
        assert!(metrics.content_rect[2] > 20 && metrics.content_rect[3] > 60);
        // Verify rotated punctuation predicate
        assert!(should_rotate_in_tategaki('…'));
        assert!(should_rotate_in_tategaki('—'));
        assert!(should_rotate_in_tategaki('「'));
        assert!(!should_rotate_in_tategaki('A'));
    }
}
