use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{GrayImage, RgbImage};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};
use tokio::sync::broadcast;

pub const HISTORY_LIMIT: usize = 30;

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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DialogueDto {
    pub id: String,
    pub text: String,
    pub bubble_id: Option<String>,
    pub source_region_id: Option<String>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub family: String,
    pub size: f32,
    pub weight: u16,
    pub minimum_size: f32,
    pub color: String,
    pub alignment: String,
    pub visible: bool,
    pub auto_fit: bool,
    pub padding: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<DialogueStyleDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locked: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageCompositionDto {
    pub artwork: String,
    pub artwork_locked: bool,
    pub brightness: f32,
    pub contrast: f32,
    pub text_mode: String,
}

impl Default for PageCompositionDto {
    fn default() -> Self {
        Self {
            artwork: "working".to_string(),
            artwork_locked: false,
            brightness: 1.0,
            contrast: 1.0,
            text_mode: "clean".to_string(),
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

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobDto {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub status: String,
    pub progress: f32,
    pub cancel_requested: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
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
    pub working: RgbImage,
    pub mask: GrayImage,
    pub bubbles: Vec<BubbleDto>,
    pub text_regions: Vec<TextRegionDto>,
    pub dialogues: Vec<DialogueDto>,
    pub reading_order: Vec<String>,
    pub composition: PageCompositionDto,
}

pub struct PageRecord {
    pub id: String,
    pub name: String,
    pub source: RgbImage,
    pub working: RgbImage,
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
    pub undo_stack: Vec<PageSnapshot>,
    pub redo_stack: Vec<PageSnapshot>,
}

impl PageRecord {
    pub fn from_rgb(name: String, source: RgbImage) -> Self {
        let (w, h) = source.dimensions();
        let thumbnail = encode_thumbnail_data_url(&source);
        Self {
            id: uuid::Uuid::new_v4().simple().to_string()[..12].to_string(),
            name,
            working: source.clone(),
            source,
            mask: GrayImage::new(w, h),
            revision: 1,
            dirty: false,
            saved_path: None,
            bubbles: Vec::new(),
            text_regions: Vec::new(),
            dialogues: Vec::new(),
            reading_order: Vec::new(),
            detection_runs: Vec::new(),
            composition: PageCompositionDto::default(),
            thumbnail,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    pub fn snapshot(&self) -> PageSnapshot {
        PageSnapshot {
            working: self.working.clone(),
            mask: self.mask.clone(),
            bubbles: self.bubbles.clone(),
            text_regions: self.text_regions.clone(),
            dialogues: self.dialogues.clone(),
            reading_order: self.reading_order.clone(),
            composition: self.composition.clone(),
        }
    }

    pub fn apply_snapshot(&mut self, snap: PageSnapshot) {
        self.working = snap.working;
        self.mask = snap.mask;
        self.bubbles = snap.bubbles;
        self.text_regions = snap.text_regions;
        self.dialogues = snap.dialogues;
        self.reading_order = snap.reading_order;
        self.composition = snap.composition;
        self.revision += 1;
        self.dirty = true;
    }

    #[allow(dead_code)]
    pub fn push_undo(&mut self) {
        self.undo_stack.push(self.snapshot());
        if self.undo_stack.len() > HISTORY_LIMIT {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.redo_stack.push(current);
        self.apply_snapshot(prev);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.undo_stack.push(current);
        self.apply_snapshot(next);
        true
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
        let cleaned = self.working.as_raw() != self.source.as_raw();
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
            thumbnail: if omit_thumbnail { None } else { self.thumbnail.clone() },
        }
    }

    pub fn to_preview_meta(&self) -> PagePreviewMetaDto {
        let (width, height) = self.source.dimensions();
        PagePreviewMetaDto {
            page_id: self.id.clone(),
            revision: self.revision,
            width,
            height,
            bubbles: self.bubbles.clone(),
            text_regions: self.text_regions.clone(),
            reading_order: self.reading_order.clone(),
            dialogues: self.dialogues.clone(),
            working_differs: self.working.as_raw() != self.source.as_raw(),
        }
    }
}

pub fn encode_thumbnail_data_url(img: &RgbImage) -> Option<String> {
    let (w, h) = img.dimensions();
    let max_dim = 180.0f32;
    let scale = (max_dim / w.max(h).max(1) as f32).min(1.0);
    let tw = ((w as f32 * scale).round() as u32).max(1);
    let th = ((h as f32 * scale).round() as u32).max(1);
    let thumb = image::imageops::resize(img, tw, th, FilterType::Triangle);
    let mut buf = Cursor::new(Vec::new());
    let mut enc = JpegEncoder::new_with_quality(&mut buf, 78);
    enc.encode_image(&thumb).ok()?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(buf.into_inner());
    Some(format!("data:image/jpeg;base64,{b64}"))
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
}

impl Default for AppStoreInner {
    fn default() -> Self {
        Self {
            chapter: None,
            job: None,
            preview: None,
            last_open_dir: None,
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
