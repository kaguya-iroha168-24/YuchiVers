use base64::Engine;
use image::imageops::FilterType;
use image::{GrayImage, RgbImage};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use tokio::sync::broadcast;

pub const HISTORY_LIMIT: usize = 30;
/// Cap pixel-bearing undo snapshots per page so heavy brushing doesn't blow RAM across 20+ pages,
/// while lightweight metadata-only undo steps keep the full `HISTORY_LIMIT` (30).
pub const PIXEL_HISTORY_LIMIT: usize = 12;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BubbleDto {
    pub id: String,
    pub rect: [i32; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manual_region: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_applied_mask: Option<bool>,
    pub prediction_rect: Option<[i32; 4]>,
    pub container_pixels: usize,
    pub confidence: Option<f32>,
    pub source: String,
    pub review: String,
    pub kind: String,
    pub cleaning: String,
    pub message: String,
    pub text_regions: Vec<[i32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrProposalDto {
    pub status: String,
    pub raw_text: String,
    pub edited_text: String,
    pub confidence: Option<f32>,
    pub provider: String,
    pub model_id: String,
    pub device: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextRegionDto {
    pub id: String,
    pub rect: [i32; 4],
    pub text: String,
    pub bubble_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_edited: Option<bool>,
    pub kind: String,
    pub direction: String,
    pub ocr: Option<OcrProposalDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<f32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DialogueStyleDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_height: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub letter_spacing: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertical_offset: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_width: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stroke_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stroke_color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertical_text: Option<bool>,
}

fn default_true_bool() -> bool {
    true
}
fn default_font_family() -> String {
    "Komika Text Tight".to_string()
}
fn default_font_size() -> f32 {
    22.0
}
fn default_font_weight() -> u16 {
    400
}
fn default_min_font_size() -> f32 {
    8.0
}
fn default_text_color() -> String {
    "#141418".to_string()
}
fn default_alignment() -> String {
    "center".to_string()
}
fn default_padding() -> f32 {
    6.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DialogueDto {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub bubble_id: Option<String>,
    #[serde(default)]
    pub source_region_id: Option<String>,
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default)]
    pub width: f32,
    #[serde(default)]
    pub height: f32,
    #[serde(default = "default_font_family")]
    pub family: String,
    #[serde(default = "default_font_size")]
    pub size: f32,
    #[serde(default = "default_font_weight")]
    pub weight: u16,
    #[serde(default = "default_min_font_size")]
    pub minimum_size: f32,
    #[serde(default = "default_text_color")]
    pub color: String,
    #[serde(default = "default_alignment")]
    pub alignment: String,
    #[serde(default = "default_true_bool")]
    pub visible: bool,
    #[serde(default = "default_true_bool")]
    pub auto_fit: bool,
    #[serde(default = "default_padding")]
    pub padding: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<DialogueStyleDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_box: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageCompositionDto {
    pub artwork: String,
    pub artwork_locked: bool,
    pub brightness: f32,
    pub contrast: f32,
    pub text_mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard_font_size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask_gap_ratio: Option<f32>,
}

impl Default for PageCompositionDto {
    fn default() -> Self {
        Self {
            artwork: "working".to_string(),
            artwork_locked: false,
            brightness: 0.0,
            contrast: 0.0,
            text_mode: "clean".to_string(),
            standard_font_size: None,
            mask_gap_ratio: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentStateDto {
    pub source_name: String,
    pub project_name: Option<String>,
    pub page_id: String,
    pub width: u32,
    pub height: u32,
    pub revision: u64,
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub undo_count: usize,
    pub redo_count: usize,
    pub history_limit: usize,
    pub saved_path: Option<String>,
    pub bubbles: Vec<BubbleDto>,
    pub text_regions: Vec<TextRegionDto>,
    pub dialogues: Vec<DialogueDto>,
    pub reading_order: Vec<String>,
    pub detection_runs: Vec<Value>,
    pub composition: PageCompositionDto,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterPageDto {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub revision: u64,
    pub dirty: bool,
    pub saved: bool,
    pub bubbles: usize,
    pub cleaned: bool,
    pub translated: bool,
    pub approved: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterStateDto {
    pub id: String,
    pub active_page_id: String,
    pub dirty: bool,
    pub saved_path: Option<String>,
    pub pages: Vec<ChapterPageDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PagePreviewMetaDto {
    pub page_id: String,
    pub revision: u64,
    pub width: u32,
    pub height: u32,
    pub bubbles: Vec<BubbleDto>,
    pub text_regions: Vec<TextRegionDto>,
    pub reading_order: Vec<String>,
    pub dialogues: Vec<DialogueDto>,
    pub working_differs: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobDto {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub status: String,
    pub progress: f32,
    pub cancel_requested: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_current: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_total: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_current: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_total: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editing_allowed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_page_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
}

pub fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiStateDto {
    pub schema: u32,
    pub document: Option<DocumentStateDto>,
    pub job: Option<JobDto>,
    pub chapter: Option<ChapterStateDto>,
    pub images_changed: bool,
    pub source_changed: bool,
}

#[derive(Clone)]
pub struct PageSnapshot {
    pub source: Option<Arc<RgbImage>>,
    /// `None` for metadata-only edits (text, translation, typesetting, box geometry) — zero image clone!
    pub working: Option<Arc<RgbImage>>,
    pub mask: Option<Arc<GrayImage>>,
    pub bubbles: Vec<BubbleDto>,
    pub text_regions: Vec<TextRegionDto>,
    pub dialogues: Vec<DialogueDto>,
    pub reading_order: Vec<String>,
    pub composition: PageCompositionDto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QaOverflowIssueDto {
    pub page_id: String,
    pub page_index: usize,
    pub page_name: String,
    pub dialogue_id: String,
    pub bubble_id: Option<String>,
    pub label: String,
    pub text: String,
    pub effective_size: f32,
    pub requested_size: f32,
    pub mask_source: String,
    pub used_hyphenation: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QaPageSummaryDto {
    pub page_id: String,
    pub page_index: usize,
    pub page_name: String,
    pub revision: u64,
    pub total_bubbles: usize,
    pub translated_count: usize,
    pub untranslated_count: usize,
    pub overflow_count: usize,
    pub missing_font_count: usize,
    #[serde(default)]
    pub missing_fonts: Vec<String>,
    #[serde(default)]
    pub leftover_text_scanned: bool,
    #[serde(default)]
    pub leftover_text_count: usize,
    #[serde(default)]
    pub leftover_text_rects: Vec<[i32; 4]>,
    #[serde(default)]
    pub approved: bool,
    pub issues: Vec<QaOverflowIssueDto>,
}

pub struct PageRecord {
    pub id: String,
    pub name: String,
    pub source: Arc<RgbImage>,
    pub working: Arc<RgbImage>,
    pub mask: GrayImage,
    pub revision: u64,
    pub dirty: bool,
    pub saved_path: Option<String>,
    pub bubbles: Vec<BubbleDto>,
    pub text_regions: Vec<TextRegionDto>,
    pub dialogues: Vec<DialogueDto>,
    pub reading_order: Vec<String>,
    pub detection_runs: Vec<Value>,
    pub composition: PageCompositionDto,
    pub thumbnail: Option<String>,
    pub bubble_masks: HashMap<String, crate::server::bubble_fit::BubbleMaskData>,
    pub qa_approved: bool,
    pub qa_leftover_cache: Option<(u64, Vec<[i32; 4]>)>,
    pub qa_cache: Option<(u64, QaPageSummaryDto)>,
    pub undo_stack: Vec<PageSnapshot>,
    pub redo_stack: Vec<PageSnapshot>,
    working_diff_rev: AtomicU64,
    working_diff_ptr: AtomicUsize,
    working_diff_val: AtomicBool,
    source_jpeg_cache: std::sync::RwLock<Option<(usize, u32, u32, Arc<Vec<u8>>)>>,
    working_jpeg_cache: std::sync::RwLock<Option<(u64, usize, u64, Arc<Vec<u8>>)>>,
}

pub fn composition_visual_key(comp: &PageCompositionDto) -> u64 {
    let art_tag: u64 = match comp.artwork.as_str() {
        "hidden" => 2,
        "original" => 1,
        _ => 0,
    };
    let b = comp.brightness.clamp(-100.0, 100.0).to_bits() as u64;
    let c = comp.contrast.clamp(-100.0, 100.0).to_bits() as u64;
    (art_tag << 62) ^ (b << 31) ^ c
}

impl PageRecord {
    pub fn from_rgb(name: String, source: RgbImage) -> Self {
        let (w, h) = source.dimensions();
        let thumbnail = encode_thumbnail_data_url(&source);
        let source = Arc::new(source);
        let working = Arc::clone(&source);
        let working_ptr = working.as_raw().as_ptr() as usize;
        Self {
            id: uuid::Uuid::new_v4().simple().to_string()[..12].to_string(),
            name,
            working,
            source,
            mask: GrayImage::new(w, h),
            revision: 0,
            dirty: false,
            saved_path: None,
            bubbles: Vec::new(),
            text_regions: Vec::new(),
            dialogues: Vec::new(),
            reading_order: Vec::new(),
            detection_runs: Vec::new(),
            composition: PageCompositionDto::default(),
            thumbnail,
            bubble_masks: HashMap::new(),
            qa_approved: false,
            qa_leftover_cache: None,
            qa_cache: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            working_diff_rev: AtomicU64::new(0),
            working_diff_ptr: AtomicUsize::new(working_ptr),
            working_diff_val: AtomicBool::new(false),
            source_jpeg_cache: std::sync::RwLock::new(None),
            working_jpeg_cache: std::sync::RwLock::new(None),
        }
    }

    /// Copy-on-Write mutable access to `working` pixels.
    /// Zero-cost when uniquely owned; clones lazily only on first mutation while shared with `source`/undo.
    #[inline]
    pub fn working_mut(&mut self) -> &mut RgbImage {
        Arc::make_mut(&mut self.working)
    }

    pub fn uses_source_as_working(&self) -> bool {
        let comp = &self.composition;
        if comp.artwork == "hidden" {
            return false;
        }
        if comp.brightness.abs() >= 0.01 || comp.contrast.abs() >= 0.01 {
            return false;
        }
        comp.artwork == "original" || !self.is_working_modified()
    }

    pub fn get_cached_source_jpeg(&self) -> Option<Arc<Vec<u8>>> {
        let ptr = self.source.as_raw().as_ptr() as usize;
        let (w, h) = self.source.dimensions();
        let guard = self.source_jpeg_cache.read().ok()?;
        let (cp, cw, ch, ref bytes) = *guard.as_ref()?;
        if cp == ptr && cw == w && ch == h {
            Some(Arc::clone(bytes))
        } else {
            None
        }
    }

    pub fn store_cached_source_jpeg(&self, ptr: usize, w: u32, h: u32, bytes: Arc<Vec<u8>>) {
        let cur_ptr = self.source.as_raw().as_ptr() as usize;
        let (cur_w, cur_h) = self.source.dimensions();
        if cur_ptr == ptr && cur_w == w && cur_h == h {
            if let Ok(mut guard) = self.source_jpeg_cache.write() {
                *guard = Some((ptr, w, h, bytes));
            }
        }
    }

    pub fn get_cached_working_jpeg(&self) -> Option<Arc<Vec<u8>>> {
        if self.uses_source_as_working() {
            return self.get_cached_source_jpeg();
        }
        let rev = self.revision;
        let ptr = self.working.as_raw().as_ptr() as usize;
        let ckey = composition_visual_key(&self.composition);
        let guard = self.working_jpeg_cache.read().ok()?;
        let (cr, cp, cc, ref bytes) = *guard.as_ref()?;
        if cr == rev && cp == ptr && cc == ckey {
            Some(Arc::clone(bytes))
        } else {
            None
        }
    }

    pub fn store_cached_working_jpeg(&self, rev: u64, ptr: usize, ckey: u64, bytes: Arc<Vec<u8>>) {
        let cur_ptr = self.working.as_raw().as_ptr() as usize;
        let cur_ckey = composition_visual_key(&self.composition);
        if self.revision == rev && cur_ptr == ptr && cur_ckey == ckey {
            if let Ok(mut guard) = self.working_jpeg_cache.write() {
                *guard = Some((rev, ptr, ckey, bytes));
            }
        }
    }

    /// Cached O(1) check whether `working` differs from `source` (instant `Arc::ptr_eq` fast path
    /// for unmodified CoW pages, plus cached fallback when buffers diverge).
    pub fn is_working_modified(&self) -> bool {
        if Arc::ptr_eq(&self.working, &self.source) {
            return false;
        }
        let ptr = self.working.as_raw().as_ptr() as usize;
        if self.working_diff_rev.load(Ordering::Relaxed) == self.revision
            && self.working_diff_ptr.load(Ordering::Relaxed) == ptr
        {
            return self.working_diff_val.load(Ordering::Relaxed);
        }
        let differs = self.working.as_raw() != self.source.as_raw();
        self.working_diff_val.store(differs, Ordering::Relaxed);
        self.working_diff_ptr.store(ptr, Ordering::Relaxed);
        self.working_diff_rev.store(self.revision, Ordering::Relaxed);
        differs
    }

    pub fn snapshot(&self) -> PageSnapshot {
        PageSnapshot {
            source: None,
            working: Some(Arc::clone(&self.working)),
            mask: Some(Arc::new(self.mask.clone())),
            bubbles: self.bubbles.clone(),
            text_regions: self.text_regions.clone(),
            dialogues: self.dialogues.clone(),
            reading_order: self.reading_order.clone(),
            composition: self.composition.clone(),
        }
    }

    pub fn snapshot_meta(&self) -> PageSnapshot {
        PageSnapshot {
            source: None,
            working: None,
            mask: None,
            bubbles: self.bubbles.clone(),
            text_regions: self.text_regions.clone(),
            dialogues: self.dialogues.clone(),
            reading_order: self.reading_order.clone(),
            composition: self.composition.clone(),
        }
    }

    pub fn snapshot_with_source(&self) -> PageSnapshot {
        let mut s = self.snapshot();
        s.source = Some(Arc::clone(&self.source));
        s
    }

    pub fn apply_snapshot(&mut self, snap: PageSnapshot) -> bool {
        let mut source_changed = false;
        let mut pixels_changed = false;
        if let Some(src) = snap.source {
            self.source = src;
            source_changed = true;
            pixels_changed = true;
        }
        if let Some(w) = snap.working {
            self.working = w;
            pixels_changed = true;
        }
        if let Some(m) = snap.mask {
            self.mask = Arc::try_unwrap(m).unwrap_or_else(|a| (*a).clone());
        }
        self.bubbles = snap.bubbles;
        self.text_regions = snap.text_regions;
        self.dialogues = snap.dialogues;
        self.reading_order = snap.reading_order;
        self.composition = snap.composition;
        if pixels_changed {
            self.thumbnail = encode_thumbnail_data_url(&self.working);
        }
        self.revision += 1;
        self.dirty = true;
        source_changed
    }

    fn trim_undo_stack(&mut self) {
        while self.undo_stack.len() > HISTORY_LIMIT {
            self.undo_stack.remove(0);
        }
        // Keep pixel-bearing undo entries bounded so multi-page RAM stays lean
        let mut pixel_count = self
            .undo_stack
            .iter()
            .filter(|s| s.working.is_some() || s.source.is_some())
            .count();
        if pixel_count > PIXEL_HISTORY_LIMIT {
            for snap in &mut self.undo_stack {
                if pixel_count <= PIXEL_HISTORY_LIMIT {
                    break;
                }
                if snap.working.is_some() || snap.source.is_some() {
                    snap.working = None;
                    snap.mask = None;
                    snap.source = None;
                    pixel_count -= 1;
                }
            }
        }
    }

    /// Push a full pixel + metadata undo snapshot (use for operations that mutate `working`/`mask`).
    #[allow(dead_code)]
    pub fn push_undo(&mut self) {
        self.undo_stack.push(self.snapshot());
        self.trim_undo_stack();
        self.redo_stack.clear();
    }

    /// Push a lightweight metadata-only undo snapshot (zero image clone — saves ~8 MB per edit!).
    pub fn push_undo_meta(&mut self) {
        self.undo_stack.push(self.snapshot_meta());
        self.trim_undo_stack();
        self.redo_stack.clear();
    }

    pub fn push_undo_with_source(&mut self) {
        self.undo_stack.push(self.snapshot_with_source());
        self.trim_undo_stack();
        self.redo_stack.clear();
    }

    pub fn undo(&mut self) -> (bool, bool) {
        let Some(prev) = self.undo_stack.pop() else {
            return (false, false);
        };
        let current = if prev.source.is_some() {
            self.snapshot_with_source()
        } else if prev.working.is_some() || prev.mask.is_some() {
            self.snapshot()
        } else {
            self.snapshot_meta()
        };
        self.redo_stack.push(current);
        let source_changed = self.apply_snapshot(prev);
        (true, source_changed)
    }

    pub fn redo(&mut self) -> (bool, bool) {
        let Some(next) = self.redo_stack.pop() else {
            return (false, false);
        };
        let current = if next.source.is_some() {
            self.snapshot_with_source()
        } else if next.working.is_some() || next.mask.is_some() {
            self.snapshot()
        } else {
            self.snapshot_meta()
        };
        self.undo_stack.push(current);
        let source_changed = self.apply_snapshot(next);
        (true, source_changed)
    }

    pub fn to_document_dto(&self, project_name: Option<String>) -> DocumentStateDto {
        let (width, height) = self.source.dimensions();
        DocumentStateDto {
            source_name: self.name.clone(),
            project_name,
            page_id: self.id.clone(),
            width,
            height,
            revision: self.revision,
            dirty: self.dirty,
            can_undo: !self.undo_stack.is_empty(),
            can_redo: !self.redo_stack.is_empty(),
            undo_count: self.undo_stack.len(),
            redo_count: self.redo_stack.len(),
            history_limit: HISTORY_LIMIT,
            saved_path: self.saved_path.clone(),
            bubbles: self.bubbles.clone(),
            text_regions: self.text_regions.clone(),
            dialogues: self.dialogues.clone(),
            reading_order: self.reading_order.clone(),
            detection_runs: self.detection_runs.clone(),
            composition: self.composition.clone(),
        }
    }

    pub fn to_chapter_page_dto(&self, omit_thumbnail: bool) -> ChapterPageDto {
        let (width, height) = self.source.dimensions();
        let cleaned = self.is_working_modified();
        let translated = self.dialogues.iter().any(|d| !d.text.trim().is_empty());
        ChapterPageDto {
            id: self.id.clone(),
            name: self.name.clone(),
            width,
            height,
            revision: self.revision,
            dirty: self.dirty,
            saved: self.saved_path.is_some() && !self.dirty,
            bubbles: self.bubbles.len(),
            cleaned,
            translated,
            approved: self.qa_approved,
            thumbnail: if omit_thumbnail { None } else { self.thumbnail.clone() },
        }
    }

    pub fn to_preview_meta(&self) -> PagePreviewMetaDto {
        let (width, height) = self.source.dimensions();
        let active_bubbles: Vec<BubbleDto> = self
            .bubbles
            .iter()
            .filter(|b| !b.excluded.unwrap_or(false))
            .cloned()
            .collect();
        PagePreviewMetaDto {
            page_id: self.id.clone(),
            revision: self.revision,
            width,
            height,
            bubbles: active_bubbles,
            text_regions: self.text_regions.clone(),
            reading_order: self.reading_order.clone(),
            dialogues: self.dialogues.clone(),
            working_differs: self.is_working_modified(),
        }
    }
}

pub fn encode_thumbnail_data_url(img: &RgbImage) -> Option<String> {
    let (w, h) = img.dimensions();
    // 600px max dimension with CatmullRom (~3x faster than Lanczos3) + JPEG q=86 yields
    // crisp manga covers & rail thumbnails with significantly lower CPU cost during batch cleaning.
    let max_dim = 600.0f32;
    let scale = (max_dim / w.max(h).max(1) as f32).min(1.0);
    let tw = ((w as f32 * scale).round() as u32).max(1);
    let th = ((h as f32 * scale).round() as u32).max(1);
    let thumb = if tw == w && th == h {
        img.clone()
    } else {
        image::imageops::resize(img, tw, th, FilterType::CatmullRom)
    };
    let mut buf = Cursor::new(Vec::new());
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 86);
    enc.encode_image(&thumb).ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(buf.into_inner()))
}

pub struct ChapterSession {
    pub id: String,
    pub project_name: Option<String>,
    pub saved_path: Option<String>,
    pub page_order: Vec<String>,
    pub pages: HashMap<String, PageRecord>,
    pub active_page_id: String,
}

impl ChapterSession {
    pub fn from_pages(pages: Vec<PageRecord>, project_name: Option<String>, saved_path: Option<String>) -> Option<Self> {
        if pages.is_empty() {
            return None;
        }
        let active_page_id = pages[0].id.clone();
        let mut page_order = Vec::with_capacity(pages.len());
        let mut map = HashMap::with_capacity(pages.len());
        for p in pages {
            page_order.push(p.id.clone());
            map.insert(p.id.clone(), p);
        }
        Some(Self {
            id: uuid::Uuid::new_v4().simple().to_string()[..12].to_string(),
            project_name,
            saved_path,
            page_order,
            pages: map,
            active_page_id,
        })
    }

    pub fn active_page(&self) -> Option<&PageRecord> {
        self.pages.get(&self.active_page_id)
    }

    pub fn active_page_mut(&mut self) -> Option<&mut PageRecord> {
        self.pages.get_mut(&self.active_page_id)
    }

    pub fn any_dirty(&self) -> bool {
        self.pages.values().any(|p| p.dirty)
    }
}

pub struct PreviewState {
    pub id: String,
    pub page_id: String,
    pub revision: u64,
    pub mask: GrayImage,
    pub safe: GrayImage,
    pub bubble_id: Option<String>,
    pub bubble_ids: Vec<String>,
    pub text_region_id: Option<String>,
    pub analysis: Value,
}

pub struct AppStoreInner {
    pub chapter: Option<ChapterSession>,
    pub job: Option<JobDto>,
    pub preview: Option<PreviewState>,
    pub last_open_dir: Option<PathBuf>,
    pub recent_manual_batches: std::collections::VecDeque<(String, Vec<String>)>,
}

impl Default for AppStoreInner {
    fn default() -> Self {
        Self {
            chapter: None,
            job: None,
            preview: None,
            last_open_dir: None,
            recent_manual_batches: std::collections::VecDeque::new(),
        }
    }
}

#[derive(Clone)]
pub struct ServerState {
    pub token: String,
    pub store: Arc<RwLock<AppStoreInner>>,
    pub job_tx: broadcast::Sender<Option<JobDto>>,
    pub cancel_flag: Arc<AtomicBool>,
}

impl ServerState {
    pub fn new(token: String) -> Self {
        let (job_tx, _) = broadcast::channel(32);
        Self {
            token,
            store: Arc::new(RwLock::new(AppStoreInner::default())),
            job_tx,
            cancel_flag: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn publish_job(&self, job: Option<JobDto>) {
        if let Ok(mut guard) = self.store.write() {
            guard.job = job.clone();
        }
        let _ = self.job_tx.send(job);
    }

    pub fn public_state(
        &self,
        omit_thumbnails: bool,
        images_changed: bool,
        source_changed: bool,
    ) -> ApiStateDto {
        let guard = self.store.read().unwrap();
        let (document, chapter) = if let Some(ref ch) = guard.chapter {
            let doc = ch
                .active_page()
                .map(|p| p.to_document_dto(ch.project_name.clone()));
            let page_dtos: Vec<ChapterPageDto> = ch
                .page_order
                .iter()
                .filter_map(|id| ch.pages.get(id))
                .map(|p| p.to_chapter_page_dto(omit_thumbnails))
                .collect();
            let ch_dto = ChapterStateDto {
                id: ch.id.clone(),
                active_page_id: ch.active_page_id.clone(),
                dirty: ch.any_dirty(),
                saved_path: ch.saved_path.clone(),
                pages: page_dtos,
            };
            (doc, Some(ch_dto))
        } else {
            (None, None)
        };

        ApiStateDto {
            schema: 1,
            document,
            job: guard.job.clone(),
            chapter,
            images_changed,
            source_changed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn metadata_undo_skips_image_clone_and_tracks_working_modified_cache() {
        let src = RgbImage::from_pixel(64, 64, Rgb([255, 255, 255]));
        let mut page = PageRecord::from_rgb("01.png".to_string(), src);
        assert!(!page.is_working_modified());

        // Metadata-only undo stores None for working/mask (zero image clone!)
        page.push_undo_meta();
        assert_eq!(page.undo_stack.len(), 1);
        assert!(page.undo_stack[0].working.is_none());
        assert!(page.undo_stack[0].mask.is_none());
        page.reading_order.push("tr_1".to_string());
        page.revision += 1;
        assert!(!page.is_working_modified());

        // Pixel undo stores working/mask via Arc (zero copy) and CoW splits on first pixel mutation
        assert!(Arc::ptr_eq(&page.source, &page.working));
        page.push_undo();
        assert!(page.undo_stack[1].working.is_some());
        page.working_mut().put_pixel(10, 10, Rgb([0, 0, 0]));
        assert!(!Arc::ptr_eq(&page.source, &page.working));
        page.revision += 1;
        assert!(page.is_working_modified());

        // Undo pixel edit -> working restored to shared Arc with source
        let (ok, _) = page.undo();
        assert!(ok);
        assert!(Arc::ptr_eq(&page.source, &page.working));
        assert!(!page.is_working_modified());
        assert_eq!(page.working.get_pixel(10, 10).0, [255, 255, 255]);

        // Undo metadata edit -> reading_order restored without touching working
        let (ok2, _) = page.undo();
        assert!(ok2);
        assert!(page.reading_order.is_empty());
        assert!(!page.is_working_modified());
    }

    #[test]
    fn jpeg_cache_shares_unmodified_source_and_invalidates_on_edit_and_undo() {
        let src = RgbImage::from_pixel(32, 32, Rgb([240, 240, 240]));
        let mut page = PageRecord::from_rgb("01.jpg".to_string(), src);
        assert!(page.uses_source_as_working());
        assert!(page.get_cached_source_jpeg().is_none());

        let src_ptr = page.source.as_raw().as_ptr() as usize;
        let fake_src_jpg = Arc::new(vec![0xFF, 0xD8, 0xAA, 0xFF, 0xD9]);
        page.store_cached_source_jpeg(src_ptr, 32, 32, Arc::clone(&fake_src_jpg));
        assert_eq!(page.get_cached_source_jpeg().as_deref().map(|v| v.as_slice()), Some(&[0xFF, 0xD8, 0xAA, 0xFF, 0xD9][..]));
        // Unmodified working directly reuses cached source JPEG (zero extra encode/RAM)
        assert_eq!(page.get_cached_working_jpeg().as_deref().map(|v| v.as_slice()), Some(&[0xFF, 0xD8, 0xAA, 0xFF, 0xD9][..]));

        // Pixel edit invalidates working sharing and uses revision-keyed working cache
        page.push_undo();
        page.working_mut().put_pixel(5, 5, Rgb([10, 10, 10]));
        page.revision += 1;
        assert!(!page.uses_source_as_working());
        assert!(page.get_cached_working_jpeg().is_none());

        let work_ptr = page.working.as_raw().as_ptr() as usize;
        let ckey = composition_visual_key(&page.composition);
        let fake_work_jpg = Arc::new(vec![0xFF, 0xD8, 0xBB, 0xFF, 0xD9]);
        page.store_cached_working_jpeg(page.revision, work_ptr, ckey, fake_work_jpg);
        assert_eq!(page.get_cached_working_jpeg().as_deref().map(|v| v.as_slice()), Some(&[0xFF, 0xD8, 0xBB, 0xFF, 0xD9][..]));

        // Next revision edit invalidates working cache immediately
        page.revision += 1;
        assert!(page.get_cached_working_jpeg().is_none());

        // Undo restores unmodified working -> back to instant shared source cache
        let (ok, _) = page.undo();
        assert!(ok);
        assert!(page.uses_source_as_working());
        assert_eq!(page.get_cached_working_jpeg().as_deref().map(|v| v.as_slice()), Some(&[0xFF, 0xD8, 0xAA, 0xFF, 0xD9][..]));
    }
}
