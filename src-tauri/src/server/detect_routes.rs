use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use image::DynamicImage;
use serde::Deserialize;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;

use crate::ai::ogkalu::{manga_rtl_sort_key, DETECTOR_NAME};
use crate::ai::yolo26::{
    detect_unified, resolve_detector_choice, DetectorChoice, MAJIME_DETECTOR_NAME,
};
use crate::server::bubble_fit::{
    fit_region_to_bubble_shape, is_enclosed_speech_bubble, is_non_lexical_symbol_crop,
};
use crate::server::routes::require_auth;
use crate::server::state::{BubbleDto, JobDto, PageRecord, ServerState, TextRegionDto};

/// Sync any unlocked Dialogue linked to a moved/resized bubble or text region (fixes text staying behind on drag!).
fn sync_linked_dialogues_rect(
    page: &mut PageRecord,
    bubble_id: Option<&str>,
    region_id: Option<&str>,
    rect: [i32; 4],
) {
    let mut linked_rids: Vec<String> = Vec::new();
    if let Some(rid) = region_id {
        linked_rids.push(rid.to_string());
    }
    if let Some(bid) = bubble_id {
        for r in &page.text_regions {
            if r.bubble_id.as_deref() == Some(bid) && !linked_rids.contains(&r.id) {
                linked_rids.push(r.id.clone());
            }
        }
    }
    for d in &mut page.dialogues {
        if d.locked.unwrap_or(false) {
            continue;
        }
        let by_bubble = bubble_id.is_some() && d.bubble_id.as_deref() == bubble_id;
        let by_region = d
            .source_region_id
            .as_deref()
            .map(|sr| linked_rids.iter().any(|id| id == sr))
            .unwrap_or(false);
        if by_bubble || by_region {
            d.x = rect[0] as f32;
            d.y = rect[1] as f32;
            d.width = rect[2].max(8) as f32;
            d.height = rect[3].max(8) as f32;
        }
    }
}

fn api_error(status: StatusCode, detail: impl Into<String>) -> Response {
    (status, Json(json!({ "detail": detail.into() }))).into_response()
}

fn short_id(prefix: &str) -> String {
    format!("{prefix}_{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
}

fn clamp_rect(rect: [i32; 4], w: u32, h: u32) -> Result<[i32; 4], String> {
    let [x, y, rw, rh] = rect;
    if x < 0 || y < 0 || rw < 8 || rh < 8 || x + rw > w as i32 || y + rh > h as i32 {
        return Err("Keep the region inside the page, at least 8 x 8 pixels.".into());
    }
    Ok(rect)
}

fn restore_source_rect(page: &mut PageRecord, rect: [i32; 4]) {
    let (w, h) = page.working.dimensions();
    let x0 = rect[0].max(0) as u32;
    let y0 = rect[1].max(0) as u32;
    let x1 = ((rect[0] + rect[2]).max(0) as u32).min(w);
    let y1 = ((rect[1] + rect[3]).max(0) as u32).min(h);
    let src_arc = std::sync::Arc::clone(&page.source);
    let work_mut = page.working_mut();
    for y in y0..y1 {
        for x in x0..x1 {
            work_mut.put_pixel(x, y, *src_arc.get_pixel(x, y));
        }
    }
}

fn sort_page_rtl(page: &mut PageRecord) {
    let h = page.source.height();
    page.bubbles.sort_by_key(|b| manga_rtl_sort_key(b.rect, h));
    page.text_regions.sort_by_key(|r| manga_rtl_sort_key(r.rect, h));
    page.reading_order = page.text_regions.iter().map(|r| r.id.clone()).collect();
}

#[derive(Deserialize, Default)]
pub(crate) struct DetectPayload {
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    device: Option<String>,
    #[serde(default)]
    include_free_text: Option<bool>,
}

pub(crate) async fn start_detect(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<DetectPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let (page_id, revision, source_img) = {
        let guard = st.store.read().unwrap();
        if guard
            .job
            .as_ref()
            .map(|j| matches!(j.status.as_str(), "queued" | "running"))
            .unwrap_or(false)
        {
            return api_error(StatusCode::CONFLICT, "Pekerjaan lain masih berjalan.");
        }
        let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
            return api_error(StatusCode::BAD_REQUEST, "Buka halaman manga terlebih dahulu.");
        };
        (page.id.clone(), page.revision, page.source.clone())
    };

    let job_id = uuid::Uuid::new_v4().simple().to_string();
    st.cancel_flag.store(false, Ordering::SeqCst);
    let initial_job = JobDto {
        id: job_id.clone(),
        kind: "detect".to_string(),
        status: "queued".to_string(),
        progress: 0.05,
        stage: Some("detect".to_string()),
        phase: Some("detect".to_string()),
        phase_label: Some("Detecting bubbles & text".to_string()),
        page_current: Some(1),
        page_total: Some(1),
        engine_label: Some("Ogkalu ONNX (Rust)".to_string()),
        started_at: Some(crate::server::state::now_epoch_ms()),
        current_page_id: Some(page_id.clone()),
        message: Some("Running Ogkalu Rust ONNX detector...".to_string()),
        ..Default::default()
    };
    st.publish_job(Some(initial_job.clone()));

    let st_bg = st.clone();
    let explicit_include_free = payload.include_free_text;
    let requested_provider = payload
        .provider
        .unwrap_or_else(|| MAJIME_DETECTOR_NAME.to_string());
    let requested_device = payload.device.unwrap_or_else(|| "cpu".to_string());
    let resolved_choice = resolve_detector_choice(&requested_provider);
    let detect_engine_lbl = match resolved_choice {
        DetectorChoice::MajimeV2 => "MajimeV2 YOLO26l (Rust ONNX)",
        DetectorChoice::ShimejiV1 => "ShimejiV1 YOLO26m (Rust ONNX)",
        DetectorChoice::Ogkalu => "Ogkalu ONNX (Rust)",
    };

    tokio::spawn(async move {
        let started = crate::server::state::now_epoch_ms();
        st_bg.publish_job(Some(JobDto {
            id: job_id.clone(),
            kind: "detect".to_string(),
            status: "running".to_string(),
            progress: 0.25,
            stage: Some("detect".to_string()),
            phase: Some("detect".to_string()),
            phase_label: Some(format!("Running {detect_engine_lbl}")),
            page_current: Some(1),
            page_total: Some(1),
            engine_label: Some(detect_engine_lbl.to_string()),
            started_at: Some(started),
            current_page_id: Some(page_id.clone()),
            message: Some(format!("Detecting manga bubbles & text ({detect_engine_lbl})...")),
            ..Default::default()
        }));

        let is_text_only_provider = {
            let p = requested_provider.to_ascii_lowercase();
            p.contains("ogkalu") || p.contains("text")
        };
        let include_free = explicit_include_free
            .unwrap_or(is_text_only_provider || resolved_choice == DetectorChoice::MajimeV2);
        let recover_small_bubbles =
            resolved_choice == DetectorChoice::Ogkalu && !is_text_only_provider && explicit_include_free.is_none();
        let provider_for_bg = requested_provider.clone();
        let res = tokio::task::spawn_blocking(move || {
            let dyn_img = DynamicImage::ImageRgb8((*source_img).clone());
            let mut out = detect_unified(
                &provider_for_bg,
                &dyn_img,
                is_text_only_provider,
                include_free || recover_small_bubbles,
                false,
            )?;
            if recover_small_bubbles {
                out.regions.retain(|det| {
                    det.label == 1
                        || is_enclosed_speech_bubble(
                            &source_img,
                            [
                                det.rect.x as i32,
                                det.rect.y as i32,
                                det.rect.w as i32,
                                det.rect.h as i32,
                            ],
                        )
                });
            }
            let (w, h) = source_img.dimensions();
            let mut detect_mask = image::GrayImage::new(w, h);
            let raw_rects: Vec<[i32; 4]> = out
                .regions
                .iter()
                .map(|det| [det.rect.x as i32, det.rect.y as i32, det.rect.w as i32, det.rect.h as i32])
                .collect();
            let mut fitted_meta: Vec<([i32; 4], String, Option<f32>, bool, Vec<[i32; 4]>)> =
                Vec::with_capacity(raw_rects.len());
            let mut placed_rects: Vec<[i32; 4]> = Vec::with_capacity(raw_rects.len());
            for (i, &raw_rect) in raw_rects.iter().enumerate() {
                let det = &out.regions[i];
                let (fitted, shape, rad) = if is_text_only_provider || det.label == 2 {
                    // Tight text-following boxes (do NOT inflate to full bubble!)
                    (raw_rect, "rect".to_string(), None)
                } else if det.is_bubble_bounds {
                    // MajimeV1 / ShimejiV1 already predict crisp full speech bubble contours
                    let rad = (raw_rect[2].min(raw_rect[3]) as f32 * 0.22).clamp(8.0, 36.0);
                    (raw_rect, "rounded".to_string(), Some(rad))
                } else {
                    let mut siblings = Vec::with_capacity(raw_rects.len());
                    siblings.extend_from_slice(&placed_rects);
                    if i + 1 < raw_rects.len() {
                        siblings.extend_from_slice(&raw_rects[i + 1..]);
                    }
                    fit_region_to_bubble_shape(&source_img, raw_rect, &siblings)
                };
                let inner_rects: Vec<[i32; 4]> = if det.text_rects.is_empty() {
                    vec![fitted]
                } else {
                    det.text_rects
                        .iter()
                        .map(|r| [r.x as i32, r.y as i32, r.w as i32, r.h as i32])
                        .collect()
                };
                let symbol_probe = inner_rects.first().copied().unwrap_or(raw_rect);
                let is_symbol = is_non_lexical_symbol_crop(&source_img, symbol_probe);
                placed_rects.push(fitted);
                if !is_symbol {
                    for &tr in &inner_rects {
                        let (m, _safe) = crate::server::clean_routes::build_rect_text_mask(&source_img, tr);
                        for (dst, &src) in detect_mask.as_mut().iter_mut().zip(m.as_raw().iter()) {
                            if src > 0 {
                                *dst = 255;
                            }
                        }
                    }
                }
                fitted_meta.push((fitted, shape, rad, is_symbol, inner_rects));
            }
            Ok::<_, String>((out, detect_mask, fitted_meta))
        })
        .await;

        if st_bg.cancel_flag.load(Ordering::SeqCst) {
            st_bg.publish_job(Some(JobDto {
                id: job_id,
                kind: "detect".to_string(),
                status: "cancelled".to_string(),
                progress: 1.0,
                cancel_requested: true,
                message: Some("Deteksi dibatalkan.".to_string()),
                ..Default::default()
            }));
            return;
        }

        match res {
            Ok(Ok((out, detect_mask, fitted_meta))) => {
                let effective_detector = out.detector.clone();
                let mut guard = st_bg.store.write().unwrap();
                if let Some(page) = guard
                    .chapter
                    .as_mut()
                    .and_then(|c| c.pages.get_mut(&page_id))
                {
                    if page.revision == revision {
                        page.push_undo();
                        let mut bubbles = Vec::with_capacity(out.regions.len());
                        let mut regions = Vec::with_capacity(out.regions.len());
                        for (det, (rect, shape, corner_radius, is_symbol, inner_rects)) in
                            out.regions.iter().zip(fitted_meta.into_iter())
                        {
                            let b_id = short_id("b");
                            let r_id = short_id("tr");
                            let kind = if det.label == 2 { "Free Text" } else { "Speech Bubble" };
                            bubbles.push(BubbleDto {
                                id: b_id.clone(),
                                rect,
                                excluded: Some(is_symbol),
                                manual_region: Some(false),
                                has_applied_mask: Some(false),
                                prediction_rect: Some(rect),
                                container_pixels: (rect[2].max(1) * rect[3].max(1)) as usize,
                                confidence: Some(det.score),
                                source: effective_detector.clone(),
                                review: "Accepted".to_string(),
                                kind: kind.to_string(),
                                cleaning: if is_symbol {
                                    "Skipped (Symbol)".to_string()
                                } else {
                                    "Needs Review".to_string()
                                },
                                message: if is_symbol {
                                    "Preserved non-text ellipsis/dots".to_string()
                                } else {
                                    String::new()
                                },
                                text_regions: inner_rects,
                                shape: Some(shape.clone()),
                                corner_radius,
                            });
                            regions.push(TextRegionDto {
                                id: r_id,
                                rect,
                                text: String::new(),
                                bubble_id: Some(b_id),
                                origin: Some(effective_detector.clone()),
                                source_edited: Some(false),
                                kind: kind.to_string(),
                                direction: "unspecified".to_string(),
                                ocr: None,
                                shape: Some(shape),
                                corner_radius,
                            });
                        }
                        let preserved_manual_bubbles: Vec<BubbleDto> = page
                            .bubbles
                            .iter()
                            .filter(|b| b.manual_region.unwrap_or(false))
                            .cloned()
                            .collect();
                        let preserved_manual_ids: HashSet<String> = preserved_manual_bubbles
                            .iter()
                            .map(|b| b.id.clone())
                            .collect();
                        let preserved_manual_regions: Vec<TextRegionDto> = page
                            .text_regions
                            .iter()
                            .filter(|r| {
                                r.origin.as_deref() == Some("manual")
                                    || r.bubble_id
                                        .as_deref()
                                        .map(|bid| preserved_manual_ids.contains(bid))
                                        .unwrap_or(false)
                            })
                            .cloned()
                            .collect();
                        bubbles.extend(preserved_manual_bubbles);
                        regions.extend(preserved_manual_regions);
                        page.bubbles = bubbles;
                        page.text_regions = regions;
                        page.bubble_masks.clear();
                        page.mask = detect_mask;
                        sort_page_rtl(page);
                        page.detection_runs.push(json!({
                            "provider": requested_provider,
                            "effectiveProvider": effective_detector,
                            "device": requested_device,
                            "count": page.bubbles.len()
                        }));
                        page.revision += 1;
                        page.dirty = true;
                    }
                }
                drop(guard);
                st_bg.publish_job(Some(JobDto {
                    id: job_id,
                    kind: "detect".to_string(),
                    status: "done".to_string(),
                    progress: 1.0,
                    stage: Some("done".to_string()),
                    message: Some(format!("Ditemukan {} area teks/balon.", out.regions.len())),
                    result: Some(json!({
                        "processedPages": 1,
                        "attemptedPages": 1,
                        "detectedPages": 1,
                        "textRegionsDetected": out.regions.len()
                    })),
                    ..Default::default()
                }));
            }
            Ok(Err(err)) => {
                st_bg.publish_job(Some(JobDto {
                    id: job_id,
                    kind: "detect".to_string(),
                    status: "failed".to_string(),
                    progress: 1.0,
                    error: Some(err),
                    ..Default::default()
                }));
            }
            Err(join_err) => {
                st_bg.publish_job(Some(JobDto {
                    id: job_id,
                    kind: "detect".to_string(),
                    status: "failed".to_string(),
                    progress: 1.0,
                    error: Some(format!("Detect worker panicked: {join_err}")),
                    ..Default::default()
                }));
            }
        }
    });

    Json(initial_job).into_response()
}

pub(crate) async fn cancel_job(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(job_id): AxumPath<String>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    st.cancel_flag.store(true, Ordering::SeqCst);
    let updated = {
        let mut guard = st.store.write().unwrap();
        let Some(ref mut job) = guard.job else {
            return api_error(StatusCode::NOT_FOUND, "Pekerjaan tidak ditemukan.");
        };
        if job.id != job_id {
            return api_error(StatusCode::NOT_FOUND, "Pekerjaan tidak ditemukan.");
        }
        job.cancel_requested = true;
        job.clone()
    };
    let _ = st.job_tx.send(Some(updated.clone()));
    Json(updated).into_response()
}

#[derive(Deserialize)]
pub(crate) struct ReviewPayload {
    decision: String,
    #[serde(default = "default_kind")]
    kind: String,
}

fn default_kind() -> String {
    "Unclassified".to_string()
}

pub(crate) async fn review_bubble(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(payload): Json<ReviewPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        if !page.bubbles.iter().any(|b| b.id == id) {
            return api_error(StatusCode::NOT_FOUND, "Kandidat tidak ditemukan.");
        }
        page.push_undo_meta();
        if let Some(b) = page.bubbles.iter_mut().find(|b| b.id == id) {
            b.review = payload.decision;
            b.kind = payload.kind;
        }
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, false, false)).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManualBubblePayload {
    rect: [i32; 4],
    #[serde(default)]
    page_id: Option<String>,
}

pub(crate) async fn add_manual_bubble(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<ManualBubblePayload>,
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
                return api_error(StatusCode::CONFLICT, "Page changed before the bubble could be added.");
            }
        }
        let (w, h) = page.source.dimensions();
        let rect = match clamp_rect(payload.rect, w, h) {
            Ok(r) => r,
            Err(e) => return api_error(StatusCode::UNPROCESSABLE_ENTITY, e),
        };
        if page.bubbles.len() >= 200 {
            return api_error(StatusCode::UNPROCESSABLE_ENTITY, "This page already has 200 bubble regions.");
        }
        page.push_undo_meta();
        let b_id = short_id("b");
        let r_id = short_id("tr");
        page.bubbles.push(BubbleDto {
            id: b_id.clone(),
            rect,
            excluded: Some(false),
            manual_region: Some(true),
            has_applied_mask: Some(false),
            prediction_rect: None,
            container_pixels: (rect[2] * rect[3]) as usize,
            confidence: None,
            source: "manual_region".to_string(),
            review: "Accepted".to_string(),
            kind: "Speech Bubble".to_string(),
            cleaning: "Needs Review".to_string(),
            message: String::new(),
            text_regions: vec![rect],
            shape: Some("rect".to_string()),
            corner_radius: None,
        });
        page.text_regions.push(TextRegionDto {
            id: r_id.clone(),
            rect,
            text: String::new(),
            bubble_id: Some(b_id),
            origin: Some("manual".to_string()),
            source_edited: Some(false),
            kind: "Speech Bubble".to_string(),
            direction: "unspecified".to_string(),
            ocr: None,
            shape: Some("rect".to_string()),
            corner_radius: None,
        });
        page.reading_order.push(r_id);
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, false, false)).into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActivePagePayload {
    #[serde(default)]
    page_id: Option<String>,
}

pub(crate) async fn delete_manual_bubble(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(payload): Json<ActivePagePayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        guard.preview = None;
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        if let Some(ref pid) = payload.page_id {
            if pid != &page.id {
                return api_error(StatusCode::CONFLICT, "Page changed before the manual bubble could be deleted.");
            }
        }
        let Some(b) = page.bubbles.iter().find(|b| b.id == id) else {
            return api_error(StatusCode::NOT_FOUND, "Kandidat tidak ditemukan.");
        };
        if !b.manual_region.unwrap_or(false) || b.has_applied_mask.unwrap_or(false) {
            return api_error(StatusCode::CONFLICT, "Hanya balon manual yang belum dibersihkan yang dapat dihapus tanpa merestorasi gambar.");
        }
        page.push_undo_meta();
        page.bubbles.retain(|b| b.id != id);
        for r in &mut page.text_regions {
            if r.bubble_id.as_deref() == Some(id.as_str()) {
                r.bubble_id = None;
            }
        }
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, false, false)).into_response()
}

pub(crate) async fn delete_bubble(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(payload): Json<ActivePagePayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        guard.preview = None;
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        if let Some(ref pid) = payload.page_id {
            if pid != &page.id {
                return api_error(StatusCode::CONFLICT, "Page changed before the bubble could be deleted.");
            }
        }
        let Some(rect) = page.bubbles.iter().find(|b| b.id == id).map(|b| b.rect) else {
            return api_error(StatusCode::NOT_FOUND, "Kandidat tidak ditemukan.");
        };
        page.push_undo();
        page.bubbles.retain(|b| b.id != id);
        let removed_regions: HashSet<String> = page
            .text_regions
            .iter()
            .filter(|r| r.bubble_id.as_deref() == Some(id.as_str()))
            .map(|r| r.id.clone())
            .collect();
        page.text_regions.retain(|r| !removed_regions.contains(&r.id));
        page.reading_order.retain(|rid| !removed_regions.contains(rid));
        for d in &mut page.dialogues {
            if d.bubble_id.as_deref() == Some(id.as_str()) {
                d.bubble_id = None;
            }
        }
        restore_source_rect(page, rect);
        page.thumbnail = crate::server::state::encode_thumbnail_data_url(&page.working);
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, true, false)).into_response()
}

#[derive(Deserialize)]
pub(crate) struct ExcludePayload {
    excluded: Option<bool>,
}

pub(crate) async fn exclude_bubble(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(payload): Json<ExcludePayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        if !page.bubbles.iter().any(|b| b.id == id) {
            return api_error(StatusCode::NOT_FOUND, "Kandidat tidak ditemukan.");
        }
        page.push_undo_meta();
        if let Some(b) = page.bubbles.iter_mut().find(|b| b.id == id) {
            let next = payload.excluded.unwrap_or(!b.excluded.unwrap_or(false));
            b.excluded = Some(next);
        }
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, false, false)).into_response()
}

#[derive(Deserialize)]
pub(crate) struct GeometryPayload {
    rect: [i32; 4],
}

pub(crate) async fn edit_bubble_geometry(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(payload): Json<GeometryPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let (w, h) = page.source.dimensions();
        let rect = match clamp_rect(payload.rect, w, h) {
            Ok(r) => r,
            Err(e) => return api_error(StatusCode::UNPROCESSABLE_ENTITY, e),
        };
        if !page.bubbles.iter().any(|b| b.id == id) {
            return api_error(StatusCode::NOT_FOUND, "Kandidat tidak ditemukan.");
        }
        page.push_undo_meta();
        if let Some(b) = page.bubbles.iter_mut().find(|b| b.id == id) {
            b.rect = rect;
            b.container_pixels = (rect[2] * rect[3]) as usize;
            b.text_regions = vec![rect];
        }
        for r in &mut page.text_regions {
            if r.bubble_id.as_deref() == Some(id.as_str()) {
                r.rect = rect;
            }
        }
        sync_linked_dialogues_rect(page, Some(&id), None, rect);
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, false, false)).into_response()
}

pub(crate) async fn sort_bubbles_rtl(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(_payload): Json<ActivePagePayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        page.push_undo_meta();
        sort_page_rtl(page);
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, false, false)).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BoxListPayload {
    #[serde(default)]
    page_id: Option<String>,
    ids: Vec<String>,
}

pub(crate) async fn reorder_bubbles(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<BoxListPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        guard.preview = None;
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        if let Some(ref pid) = payload.page_id {
            if pid != &page.id {
                return api_error(StatusCode::CONFLICT, "Page changed before bubbles could be reordered.");
            }
        }
        page.push_undo_meta();
        let mut map: HashMap<String, BubbleDto> = page
            .bubbles
            .drain(..)
            .map(|b| (b.id.clone(), b))
            .collect();
        let mut ordered = Vec::new();
        for id in payload.ids {
            if let Some(b) = map.remove(&id) {
                ordered.push(b);
            }
        }
        ordered.extend(map.into_values());
        page.bubbles = ordered;
        // Reorder linked text_regions & reading_order to follow bubble order
        let bubble_rank: HashMap<&str, usize> = page
            .bubbles
            .iter()
            .enumerate()
            .map(|(i, b)| (b.id.as_str(), i))
            .collect();
        page.text_regions.sort_by_key(|r| {
            r.bubble_id
                .as_deref()
                .and_then(|bid| bubble_rank.get(bid).copied())
                .unwrap_or(usize::MAX)
        });
        page.reading_order = page.text_regions.iter().map(|r| r.id.clone()).collect();
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, false, false)).into_response()
}

pub(crate) async fn merge_bubbles(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<BoxListPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    if payload.ids.len() < 2 {
        return api_error(StatusCode::UNPROCESSABLE_ENTITY, "Select at least two bubbles to merge.");
    }
    let keep_id = {
        let mut guard = st.store.write().unwrap();
        guard.preview = None;
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        if let Some(ref pid) = payload.page_id {
            if pid != &page.id {
                return api_error(StatusCode::CONFLICT, "Page changed before bubbles could be merged.");
            }
        }
        let id_set: HashSet<&str> = payload.ids.iter().map(|s| s.as_str()).collect();
        let selected: Vec<&BubbleDto> = page
            .bubbles
            .iter()
            .filter(|b| id_set.contains(b.id.as_str()))
            .collect();
        if selected.len() < 2 {
            return api_error(StatusCode::UNPROCESSABLE_ENTITY, "Selected bubbles not found.");
        }
        let x0 = selected.iter().map(|b| b.rect[0]).min().unwrap();
        let y0 = selected.iter().map(|b| b.rect[1]).min().unwrap();
        let x1 = selected.iter().map(|b| b.rect[0] + b.rect[2]).max().unwrap();
        let y1 = selected.iter().map(|b| b.rect[1] + b.rect[3]).max().unwrap();
        let merged_rect = [x0, y0, x1 - x0, y1 - y0];
        let keep_id = selected[0].id.clone();

        page.push_undo_meta();
        page.bubbles.retain(|b| b.id == keep_id || !id_set.contains(b.id.as_str()));
        if let Some(keep) = page.bubbles.iter_mut().find(|b| b.id == keep_id) {
            keep.rect = merged_rect;
            keep.container_pixels = (merged_rect[2] * merged_rect[3]) as usize;
            keep.text_regions = vec![merged_rect];
        }
        // Sync linked text_regions and dialogues
        let merged_tr_text: String = page
            .text_regions
            .iter()
            .filter(|r| r.bubble_id.as_deref().map(|b| id_set.contains(b)).unwrap_or(false))
            .map(|r| r.text.trim())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let mut kept_tr_id: Option<String> = None;
        for r in &mut page.text_regions {
            if r.bubble_id.as_deref() == Some(keep_id.as_str()) {
                r.rect = merged_rect;
                if !merged_tr_text.is_empty() {
                    r.text = merged_tr_text.clone();
                }
                kept_tr_id = Some(r.id.clone());
                break;
            }
        }
        page.text_regions.retain(|r| {
            let in_merged = r.bubble_id.as_deref().map(|b| id_set.contains(b)).unwrap_or(false);
            !in_merged || kept_tr_id.as_deref() == Some(r.id.as_str())
        });
        for d in &mut page.dialogues {
            if d.bubble_id.as_deref().map(|b| id_set.contains(b)).unwrap_or(false) {
                d.bubble_id = Some(keep_id.clone());
            }
        }
        page.reading_order = page.text_regions.iter().map(|r| r.id.clone()).collect();
        page.revision += 1;
        page.dirty = true;
        keep_id
    };
    let mut val = serde_json::to_value(st.public_state(false, false, false)).unwrap_or_else(|_| json!({}));
    if let Some(obj) = val.as_object_mut() {
        obj.insert("mergedId".to_string(), json!(keep_id));
    }
    Json(val).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BoxSplitPayload {
    #[serde(default)]
    page_id: Option<String>,
    id: String,
}

pub(crate) async fn split_bubble(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<BoxSplitPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let (first_id, second_id) = {
        let mut guard = st.store.write().unwrap();
        guard.preview = None;
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        if let Some(ref pid) = payload.page_id {
            if pid != &page.id {
                return api_error(StatusCode::CONFLICT, "Page changed before bubble could be split.");
            }
        }
        let Some(orig) = page.bubbles.iter().find(|b| b.id == payload.id).cloned() else {
            return api_error(StatusCode::NOT_FOUND, "Kandidat tidak ditemukan.");
        };
        let [x, y, w, h] = orig.rect;
        let (r1, r2) = if w >= h {
            let half = (w / 2).max(8);
            ([x, y, half, h], [x + half, y, (w - half).max(8), h])
        } else {
            let half = (h / 2).max(8);
            ([x, y, w, half], [x, y + half, w, (h - half).max(8)])
        };
        page.push_undo_meta();
        if let Some(first) = page.bubbles.iter_mut().find(|b| b.id == payload.id) {
            first.rect = r1;
            first.container_pixels = (r1[2] * r1[3]) as usize;
            first.text_regions = vec![r1];
        }
        let mut second = orig;
        let new_id = short_id("b");
        second.id = new_id.clone();
        second.rect = r2;
        second.container_pixels = (r2[2] * r2[3]) as usize;
        second.text_regions = vec![r2];
        page.bubbles.push(second);
        // Sync linked text region
        for r in &mut page.text_regions {
            if r.bubble_id.as_deref() == Some(payload.id.as_str()) {
                r.rect = r1;
            }
        }
        let tr2_id = short_id("tr");
        page.text_regions.push(TextRegionDto {
            id: tr2_id.clone(),
            rect: r2,
            text: String::new(),
            bubble_id: Some(new_id.clone()),
            origin: Some(DETECTOR_NAME.to_string()),
            source_edited: Some(false),
            kind: "Speech Bubble".to_string(),
            direction: "unspecified".to_string(),
            ocr: None,
            shape: Some("rect".to_string()),
            corner_radius: None,
        });
        page.reading_order.push(tr2_id);
        page.revision += 1;
        page.dirty = true;
        (payload.id, new_id)
    };
    let mut val = serde_json::to_value(st.public_state(false, false, false)).unwrap_or_else(|_| json!({}));
    if let Some(obj) = val.as_object_mut() {
        obj.insert("splitIds".to_string(), json!([first_id, second_id]));
        obj.insert("focusId".to_string(), json!(second_id));
    }
    Json(val).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BoxExpandPayload {
    #[serde(default)]
    page_id: Option<String>,
    #[serde(default = "default_expand_ratio")]
    padding_ratio: f32,
}

fn default_expand_ratio() -> f32 {
    0.15
}

pub(crate) async fn expand_bubble(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(payload): Json<BoxExpandPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let expanded_rect = {
        let mut guard = st.store.write().unwrap();
        guard.preview = None;
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        if let Some(ref pid) = payload.page_id {
            if pid != &page.id {
                return api_error(StatusCode::CONFLICT, "Page changed before bubble could be expanded.");
            }
        }
        let (pw, ph) = page.source.dimensions();
        if !page.bubbles.iter().any(|b| b.id == id) {
            return api_error(StatusCode::NOT_FOUND, "Kandidat tidak ditemukan.");
        }
        page.push_undo_meta();
        let ratio = payload.padding_ratio.clamp(0.05, 0.5);
        let mut out_rect = [0i32; 4];
        if let Some(b) = page.bubbles.iter_mut().find(|b| b.id == id) {
            let [x, y, w, h] = b.rect;
            let dx = ((w as f32 * ratio).round() as i32).max(2);
            let dy = ((h as f32 * ratio).round() as i32).max(2);
            let nx0 = (x - dx).max(0);
            let ny0 = (y - dy).max(0);
            let nx1 = (x + w + dx).min(pw as i32);
            let ny1 = (y + h + dy).min(ph as i32);
            let expanded = [nx0, ny0, (nx1 - nx0).max(8), (ny1 - ny0).max(8)];
            b.rect = expanded;
            b.container_pixels = (expanded[2] * expanded[3]) as usize;
            b.text_regions = vec![expanded];
            out_rect = expanded;
        }
        for r in &mut page.text_regions {
            if r.bubble_id.as_deref() == Some(id.as_str()) {
                r.rect = out_rect;
            }
        }
        sync_linked_dialogues_rect(page, Some(&id), None, out_rect);
        page.revision += 1;
        page.dirty = true;
        out_rect
    };
    let mut val = serde_json::to_value(st.public_state(false, false, false)).unwrap_or_else(|_| json!({}));
    if let Some(obj) = val.as_object_mut() {
        obj.insert("rect".to_string(), json!(expanded_rect));
    }
    Json(val).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreateTextRegionPayload {
    rect: [i32; 4],
    #[serde(default)]
    text: String,
    #[serde(default)]
    bubble_id: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    direction: Option<String>,
}

pub(crate) async fn create_text_region(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<CreateTextRegionPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let (w, h) = page.source.dimensions();
        let rect = match clamp_rect(payload.rect, w, h) {
            Ok(r) => r,
            Err(e) => return api_error(StatusCode::UNPROCESSABLE_ENTITY, e),
        };
        page.push_undo_meta();
        let id = short_id("tr");
        page.text_regions.push(TextRegionDto {
            id: id.clone(),
            rect,
            text: payload.text,
            bubble_id: payload.bubble_id,
            origin: Some("manual".to_string()),
            source_edited: Some(true),
            kind: payload.kind.unwrap_or_else(|| "Speech Bubble".to_string()),
            direction: payload.direction.unwrap_or_else(|| "unspecified".to_string()),
            ocr: None,
            shape: Some("rect".to_string()),
            corner_radius: None,
        });
        page.reading_order.push(id);
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, false, false)).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PatchTextRegionPayload {
    rect: Option<[i32; 4]>,
    text: Option<String>,
    kind: Option<String>,
    direction: Option<String>,
}

pub(crate) async fn update_text_region(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(payload): Json<PatchTextRegionPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let (w, h) = page.source.dimensions();
        if !page.text_regions.iter().any(|r| r.id == id) {
            return api_error(StatusCode::NOT_FOUND, "TextRegion tidak ditemukan.");
        }
        let validated_rect = match payload.rect {
            Some(r) => match clamp_rect(r, w, h) {
                Ok(v) => Some(v),
                Err(e) => return api_error(StatusCode::UNPROCESSABLE_ENTITY, e),
            },
            None => None,
        };
        page.push_undo_meta();
        let mut linked_bid: Option<String> = None;
        if let Some(tr) = page.text_regions.iter_mut().find(|r| r.id == id) {
            linked_bid = tr.bubble_id.clone();
            if let Some(r) = validated_rect {
                tr.rect = r;
            }
            if let Some(t) = payload.text {
                tr.text = t;
                tr.source_edited = Some(true);
            }
            if let Some(k) = payload.kind {
                tr.kind = k;
            }
            if let Some(d) = payload.direction {
                tr.direction = d;
            }
        }
        if let Some(r) = validated_rect {
            if let Some(ref bid) = linked_bid {
                if let Some(b) = page.bubbles.iter_mut().find(|b| b.id == *bid) {
                    b.rect = r;
                    b.container_pixels = (r[2].max(1) * r[3].max(1)) as usize;
                    b.text_regions = vec![r];
                }
            }
            sync_linked_dialogues_rect(page, linked_bid.as_deref(), Some(&id), r);
        }
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, false, false)).into_response()
}

pub(crate) async fn delete_text_region(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        guard.preview = None;
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let Some(rect) = page.text_regions.iter().find(|r| r.id == id).map(|r| r.rect) else {
            return api_error(StatusCode::NOT_FOUND, "TextRegion tidak ditemukan.");
        };
        page.push_undo();
        page.text_regions.retain(|r| r.id != id);
        page.reading_order.retain(|rid| rid != &id);
        for d in &mut page.dialogues {
            if d.source_region_id.as_deref() == Some(id.as_str()) {
                d.source_region_id = None;
            }
        }
        restore_source_rect(page, rect);
        page.thumbnail = crate::server::state::encode_thumbnail_data_url(&page.working);
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, true, false)).into_response()
}

pub(crate) async fn merge_text_regions(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<BoxListPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    if payload.ids.len() < 2 {
        return api_error(StatusCode::UNPROCESSABLE_ENTITY, "Select at least two text regions to merge.");
    }
    let keep_id = {
        let mut guard = st.store.write().unwrap();
        guard.preview = None;
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let id_set: HashSet<&str> = payload.ids.iter().map(|s| s.as_str()).collect();
        let selected: Vec<&TextRegionDto> = page
            .text_regions
            .iter()
            .filter(|r| id_set.contains(r.id.as_str()))
            .collect();
        if selected.len() < 2 {
            return api_error(StatusCode::UNPROCESSABLE_ENTITY, "Selected text regions not found.");
        }
        let x0 = selected.iter().map(|r| r.rect[0]).min().unwrap();
        let y0 = selected.iter().map(|r| r.rect[1]).min().unwrap();
        let x1 = selected.iter().map(|r| r.rect[0] + r.rect[2]).max().unwrap();
        let y1 = selected.iter().map(|r| r.rect[1] + r.rect[3]).max().unwrap();
        let merged_text = selected
            .iter()
            .map(|r| r.text.trim())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let keep_id = selected[0].id.clone();

        page.push_undo_meta();
        page.text_regions
            .retain(|r| r.id == keep_id || !id_set.contains(r.id.as_str()));
        page.reading_order
            .retain(|rid| rid == &keep_id || !id_set.contains(rid.as_str()));
        if let Some(keep) = page.text_regions.iter_mut().find(|r| r.id == keep_id) {
            keep.rect = [x0, y0, x1 - x0, y1 - y0];
            keep.text = merged_text;
        }
        page.revision += 1;
        page.dirty = true;
        keep_id
    };
    let mut val = serde_json::to_value(st.public_state(false, false, false)).unwrap_or_else(|_| json!({}));
    if let Some(obj) = val.as_object_mut() {
        obj.insert("mergedId".to_string(), json!(keep_id));
    }
    Json(val).into_response()
}

pub(crate) async fn split_text_region(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<BoxSplitPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let (first_id, second_id) = {
        let mut guard = st.store.write().unwrap();
        guard.preview = None;
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let Some(orig) = page.text_regions.iter().find(|r| r.id == payload.id).cloned() else {
            return api_error(StatusCode::NOT_FOUND, "TextRegion tidak ditemukan.");
        };
        let [x, y, w, h] = orig.rect;
        let (r1, r2) = if w >= h {
            let half = (w / 2).max(8);
            ([x, y, half, h], [x + half, y, (w - half).max(8), h])
        } else {
            let half = (h / 2).max(8);
            ([x, y, w, half], [x, y + half, w, (h - half).max(8)])
        };
        page.push_undo_meta();
        if let Some(first) = page.text_regions.iter_mut().find(|r| r.id == payload.id) {
            first.rect = r1;
        }
        let mut second = orig;
        let new_id = short_id("tr");
        second.id = new_id.clone();
        second.rect = r2;
        page.reading_order.push(new_id.clone());
        page.text_regions.push(second);
        page.revision += 1;
        page.dirty = true;
        (payload.id, new_id)
    };
    let mut val = serde_json::to_value(st.public_state(false, false, false)).unwrap_or_else(|_| json!({}));
    if let Some(obj) = val.as_object_mut() {
        obj.insert("splitIds".to_string(), json!([first_id, second_id]));
        obj.insert("focusId".to_string(), json!(second_id));
    }
    Json(val).into_response()
}

pub(crate) async fn expand_text_region(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(payload): Json<BoxExpandPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let expanded_rect = {
        let mut guard = st.store.write().unwrap();
        guard.preview = None;
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let (pw, ph) = page.source.dimensions();
        if !page.text_regions.iter().any(|r| r.id == id) {
            return api_error(StatusCode::NOT_FOUND, "TextRegion tidak ditemukan.");
        }
        page.push_undo_meta();
        let ratio = payload.padding_ratio.clamp(0.05, 0.5);
        let mut out_rect = [0i32; 4];
        let mut linked_bid: Option<String> = None;
        if let Some(tr) = page.text_regions.iter_mut().find(|r| r.id == id) {
            linked_bid = tr.bubble_id.clone();
            let [x, y, w, h] = tr.rect;
            let dx = ((w as f32 * ratio).round() as i32).max(2);
            let dy = ((h as f32 * ratio).round() as i32).max(2);
            let nx0 = (x - dx).max(0);
            let ny0 = (y - dy).max(0);
            let nx1 = (x + w + dx).min(pw as i32);
            let ny1 = (y + h + dy).min(ph as i32);
            let expanded = [nx0, ny0, (nx1 - nx0).max(8), (ny1 - ny0).max(8)];
            tr.rect = expanded;
            out_rect = expanded;
        }
        if let Some(ref bid) = linked_bid {
            if let Some(b) = page.bubbles.iter_mut().find(|b| b.id == *bid) {
                b.rect = out_rect;
                b.container_pixels = (out_rect[2].max(1) * out_rect[3].max(1)) as usize;
                b.text_regions = vec![out_rect];
            }
        }
        sync_linked_dialogues_rect(page, linked_bid.as_deref(), Some(&id), out_rect);
        page.revision += 1;
        page.dirty = true;
        out_rect
    };
    let mut val = serde_json::to_value(st.public_state(false, false, false)).unwrap_or_else(|_| json!({}));
    if let Some(obj) = val.as_object_mut() {
        obj.insert("rect".to_string(), json!(expanded_rect));
    }
    Json(val).into_response()
}

#[derive(Deserialize)]
pub(crate) struct ReadingOrderPayload {
    #[serde(alias = "ids")]
    order: Vec<String>,
}

pub(crate) async fn set_reading_order(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<ReadingOrderPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        page.push_undo_meta();
        let valid: HashSet<&str> = page.text_regions.iter().map(|r| r.id.as_str()).collect();
        let mut next: Vec<String> = payload
            .order
            .into_iter()
            .filter(|id| valid.contains(id.as_str()))
            .collect();
        for tr in &page.text_regions {
            if !next.contains(&tr.id) {
                next.push(tr.id.clone());
            }
        }
        page.reading_order = next;
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, false, false)).into_response()
}

#[derive(Deserialize, Default)]
pub(crate) struct ProcessScanPayload {
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    device: Option<String>,
    #[serde(default)]
    ids: Vec<String>,
    #[serde(default)]
    include_free_text: Option<bool>,
    #[serde(default)]
    output_mode: Option<String>,
    #[serde(default)]
    inpaint_method: Option<String>,
    #[serde(default)]
    automatic_clean: Option<bool>,
    #[serde(default)]
    detect_only: Option<bool>,
    #[serde(default)]
    dilation: Option<u32>,
    #[serde(default, alias = "autoWhiteHalo")]
    auto_white_halo: Option<bool>,
}

pub(crate) struct CleanedPageResult {
    pub(crate) out: crate::ai::yolo26::UnifiedDetectionOutput,
    pub(crate) working_img: image::RgbImage,
    pub(crate) thumbnail: Option<String>,
    pub(crate) page_mask: image::GrayImage,
    pub(crate) fitted_meta: Vec<([i32; 4], String, Option<f32>, Vec<[i32; 4]>)>,
    pub(crate) cleaned_flags: Vec<bool>,
    pub(crate) already_flags: Vec<bool>,
    pub(crate) symbol_flags: Vec<bool>,
    pub(crate) cleaned_count: usize,
    pub(crate) skipped_count: usize,
    pub(crate) already_count: usize,
}

/// Fast ROI-scoped page cleaning: crops a compact padded ROI around each bubble/text region
/// instead of allocating and scanning full-page (~1.8 MB) masks 20x per page, producing identical
/// results at ~3-6x lower CPU & memory overhead, then batches any textured regions into 1 LaMa call.
#[allow(clippy::too_many_arguments)]
pub(crate) fn clean_detected_page_roi_fast(
    source_img: &image::RgbImage,
    mut working_img: image::RgbImage,
    out: crate::ai::yolo26::UnifiedDetectionOutput,
    text_only: bool,
    auto_clean: bool,
    method_low: &str,
    auto_white_halo: bool,
    extra_expand: u32,
) -> CleanedPageResult {
    let (w, h) = source_img.dimensions();
    let mut cleaned_flags = vec![false; out.regions.len()];
    let mut already_flags = vec![false; out.regions.len()];
    let mut symbol_flags = vec![false; out.regions.len()];
    let mut fitted_meta: Vec<([i32; 4], String, Option<f32>, Vec<[i32; 4]>)> =
        Vec::with_capacity(out.regions.len());
    let mut cleaned_count = 0usize;
    let mut skipped_count = 0usize;
    let mut already_count = 0usize;
    let mut page_mask = image::GrayImage::new(w, h);

    let raw_rects: Vec<[i32; 4]> = out
        .regions
        .iter()
        .map(|det| {
            [
                det.rect.x as i32,
                det.rect.y as i32,
                det.rect.w as i32,
                det.rect.h as i32,
            ]
        })
        .collect();
    let mut placed_rects: Vec<[i32; 4]> = Vec::with_capacity(raw_rects.len());
    for (i, &raw_rect) in raw_rects.iter().enumerate() {
        let det = &out.regions[i];
        let (fitted, shape, rad) = if text_only || det.label == 2 {
            (raw_rect, "rect".to_string(), None)
        } else if det.is_bubble_bounds {
            let rad = (raw_rect[2].min(raw_rect[3]) as f32 * 0.22).clamp(8.0, 36.0);
            (raw_rect, "rounded".to_string(), Some(rad))
        } else {
            let mut siblings = Vec::with_capacity(raw_rects.len());
            siblings.extend_from_slice(&placed_rects);
            if i + 1 < raw_rects.len() {
                siblings.extend_from_slice(&raw_rects[i + 1..]);
            }
            fit_region_to_bubble_shape(source_img, raw_rect, &siblings)
        };
        let inner_rects: Vec<[i32; 4]> = if det.text_rects.is_empty() {
            vec![fitted]
        } else {
            det.text_rects
                .iter()
                .map(|r| [r.x as i32, r.y as i32, r.w as i32, r.h as i32])
                .collect()
        };
        placed_rects.push(fitted);
        fitted_meta.push((fitted, shape, rad, inner_rects));
    }

    let roi_pad = (48 + extra_expand as i32).min(64);
    let mut lama_batch_mask: Option<image::GrayImage> = None;
    let mut lama_pending: Vec<(usize, [i32; 4])> = Vec::new();

    for (bi, &raw_rect) in raw_rects.iter().enumerate() {
        let rect = fitted_meta[bi].0;
        let clean_targets = &fitted_meta[bi].3;
        let symbol_probe = clean_targets.first().copied().unwrap_or(raw_rect);
        if is_non_lexical_symbol_crop(source_img, symbol_probe) {
            symbol_flags[bi] = true;
            if auto_clean {
                skipped_count += 1;
            }
            continue;
        }

        // Compute tight padded ROI covering `rect` and all `clean_targets` (~20-40x smaller than full page)
        let mut ux0 = rect[0];
        let mut uy0 = rect[1];
        let mut ux1 = rect[0] + rect[2];
        let mut uy1 = rect[1] + rect[3];
        for &tr in clean_targets {
            ux0 = ux0.min(tr[0]);
            uy0 = uy0.min(tr[1]);
            ux1 = ux1.max(tr[0] + tr[2]);
            uy1 = uy1.max(tr[1] + tr[3]);
        }
        let rx0 = (ux0 - roi_pad).max(0) as u32;
        let ry0 = (uy0 - roi_pad).max(0) as u32;
        let rx1 = (ux1 + roi_pad).clamp(0, w as i32) as u32;
        let ry1 = (uy1 + roi_pad).clamp(0, h as i32) as u32;
        if rx1 <= rx0 || ry1 <= ry0 {
            if auto_clean {
                skipped_count += 1;
            }
            continue;
        }
        let rw = rx1 - rx0;
        let rh = ry1 - ry0;
        let mut roi_working = image::imageops::crop_imm(&working_img, rx0, ry0, rw, rh).to_image();

        let mut combined_mask = image::GrayImage::new(rw, rh);
        let mut combined_safe = image::GrayImage::new(rw, rh);
        let mut enclosed_bubble = true;
        for &trect in clean_targets {
            let local_trect = [trect[0] - rx0 as i32, trect[1] - ry0 as i32, trect[2], trect[3]];
            let (m, s, enc) =
                crate::server::clean_routes::build_rect_text_mask_with_info(&roi_working, local_trect);
            enclosed_bubble = enclosed_bubble && enc;
            for (dst, &src) in combined_mask.as_mut().iter_mut().zip(m.as_raw().iter()) {
                if src > 0 {
                    *dst = 255;
                }
            }
            for (dst, &src) in combined_safe.as_mut().iter_mut().zip(s.as_raw().iter()) {
                if src > 0 {
                    *dst = 255;
                }
            }
        }
        let mask_px = crate::server::clean_routes::count_nonzero(&combined_mask);

        if mask_px > 0 {
            let m_raw = combined_mask.as_raw();
            let rw_u = rw as usize;
            for ly in 0..(rh as usize) {
                let row = ly * rw_u;
                let gy = ry0 + ly as u32;
                for lx in 0..rw_u {
                    if m_raw[row + lx] > 0 {
                        page_mask.put_pixel(rx0 + lx as u32, gy, image::Luma([255]));
                    }
                }
            }
        } else {
            let roi_source = image::imageops::crop_imm(source_img, rx0, ry0, rw, rh).to_image();
            let local_rect = [rect[0] - rx0 as i32, rect[1] - ry0 as i32, rect[2], rect[3]];
            let (src_mask, _) =
                crate::server::clean_routes::build_rect_text_mask(&roi_source, local_rect);
            let src_px = crate::server::clean_routes::count_nonzero(&src_mask);
            if src_px > 0 {
                let sm_raw = src_mask.as_raw();
                let rw_u = rw as usize;
                for ly in 0..(rh as usize) {
                    let row = ly * rw_u;
                    let gy = ry0 + ly as u32;
                    for lx in 0..rw_u {
                        if sm_raw[row + lx] > 0 {
                            page_mask.put_pixel(rx0 + lx as u32, gy, image::Luma([255]));
                        }
                    }
                }
                if auto_clean {
                    already_flags[bi] = true;
                    already_count += 1;
                }
            } else if auto_clean {
                skipped_count += 1;
            }
            continue;
        }

        if !auto_clean {
            continue;
        }

        let wh = crate::server::white_halo::expand_mask_for_white_halo(
            &roi_working,
            &combined_mask,
            Some(&combined_safe),
            enclosed_bubble,
            crate::server::white_halo::WhiteHaloConfig {
                auto_white_halo,
                extra_expand,
            },
        );
        let (med_color, is_solid) = crate::server::clean_routes::analyze_background_ring(
            &roi_working,
            &wh.mask,
            Some(&combined_safe),
        );
        let effective_solid = enclosed_bubble || (is_solid && !wh.touches_textured_art);
        let use_solid = method_low == "white"
            || method_low == "solid"
            || (method_low == "telea" && effective_solid)
            || effective_solid;

        if use_solid {
            let changed = crate::server::clean_routes::apply_solid_fill(
                &mut roi_working,
                &wh.mask,
                med_color,
            );
            if changed > 0 {
                let wm_raw = wh.mask.as_raw();
                let rw_u = rw as usize;
                for ly in 0..(rh as usize) {
                    let row = ly * rw_u;
                    let gy = ry0 + ly as u32;
                    for lx in 0..rw_u {
                        if wm_raw[row + lx] > 0 {
                            let gx = rx0 + lx as u32;
                            working_img.put_pixel(gx, gy, image::Rgb(med_color));
                            if extra_expand > 0 {
                                page_mask.put_pixel(gx, gy, image::Luma([255]));
                            }
                        }
                    }
                }
                cleaned_flags[bi] = true;
                cleaned_count += 1;
            } else {
                skipped_count += 1;
            }
        } else {
            let use_mask = if wh.halo_pixels > 0 || extra_expand > 0 {
                wh.mask
            } else {
                let local_rect = [rect[0] - rx0 as i32, rect[1] - ry0 as i32, rect[2], rect[3]];
                let lama_mask = crate::server::clean_routes::prepare_lama_text_mask(
                    &roi_working,
                    local_rect,
                    Some(&combined_safe),
                );
                if crate::server::clean_routes::count_nonzero(&lama_mask) > 0 {
                    lama_mask
                } else {
                    wh.mask
                }
            };
            let batch_mask = lama_batch_mask.get_or_insert_with(|| image::GrayImage::new(w, h));
            let um_raw = use_mask.as_raw();
            let rw_u = rw as usize;
            for ly in 0..(rh as usize) {
                let row = ly * rw_u;
                let gy = ry0 + ly as u32;
                for lx in 0..rw_u {
                    if um_raw[row + lx] > 0 {
                        let gx = rx0 + lx as u32;
                        page_mask.put_pixel(gx, gy, image::Luma([255]));
                        batch_mask.put_pixel(gx, gy, image::Luma([255]));
                    }
                }
            }
            lama_pending.push((bi, rect));
        }
    }

    if !lama_pending.is_empty() {
        if let Some(ref batch_mask) = lama_batch_mask {
            let lama_rects: Vec<[i32; 4]> = lama_pending.iter().map(|&(_, r)| r).collect();
            match crate::ai::inpaint::inpaint_lama_clusters(&working_img, batch_mask, &lama_rects) {
                Ok((inpainted, changed, _patches)) if changed > 0 => {
                    working_img = inpainted;
                    for (bi, _) in lama_pending {
                        cleaned_flags[bi] = true;
                        cleaned_count += 1;
                    }
                }
                _ => {
                    skipped_count += lama_pending.len();
                }
            }
        }
    }

    let thumbnail = if auto_clean && cleaned_count > 0 {
        crate::server::state::encode_thumbnail_data_url(&working_img)
    } else {
        None
    };

    CleanedPageResult {
        out,
        working_img,
        thumbnail,
        page_mask,
        fitted_meta,
        cleaned_flags,
        already_flags,
        symbol_flags,
        cleaned_count,
        skipped_count,
        already_count,
    }
}

async fn run_pipeline_job(
    st: ServerState,
    headers: HeaderMap,
    payload: ProcessScanPayload,
    job_kind: &'static str,
    auto_clean: bool,
    text_only: bool,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }

    let targets: Vec<(String, u64, image::RgbImage, image::RgbImage)> = {
        let guard = st.store.read().unwrap();
        if guard
            .job
            .as_ref()
            .map(|j| matches!(j.status.as_str(), "queued" | "running"))
            .unwrap_or(false)
        {
            return api_error(StatusCode::CONFLICT, "Pekerjaan lain masih berjalan.");
        }
        let Some(ref ch) = guard.chapter else {
            return api_error(StatusCode::BAD_REQUEST, "Buka halaman manga terlebih dahulu.");
        };
        let requested_ids: Vec<String> = if payload.ids.is_empty() {
            vec![ch.active_page_id.clone()]
        } else {
            payload.ids.clone()
        };
        let mut list = Vec::new();
        for pid in requested_ids {
            if let Some(p) = ch.pages.get(&pid) {
                list.push((p.id.clone(), p.revision, (*p.source).clone(), (*p.working).clone()));
            }
        }
        if list.is_empty() {
            return api_error(StatusCode::BAD_REQUEST, "Halaman tidak ditemukan.");
        }
        list
    };

    let job_id = uuid::Uuid::new_v4().simple().to_string();
    st.cancel_flag.store(false, Ordering::SeqCst);
    let total_pages = targets.len();
    let started_ms = crate::server::state::now_epoch_ms();
    let requested_provider = payload
        .provider
        .unwrap_or_else(|| MAJIME_DETECTOR_NAME.to_string());
    let resolved_choice = resolve_detector_choice(&requested_provider);
    let engine_lbl = match (resolved_choice, text_only) {
        (DetectorChoice::MajimeV2, true) => "MajimeV2 Text (Rust ONNX)".to_string(),
        (DetectorChoice::MajimeV2, false) => "MajimeV2 + LaMa (Rust ONNX)".to_string(),
        (DetectorChoice::ShimejiV1, _) => "ShimejiV1 + LaMa (Rust ONNX)".to_string(),
        (DetectorChoice::Ogkalu, true) => "Ogkalu Text (Rust ONNX)".to_string(),
        (DetectorChoice::Ogkalu, false) => "Ogkalu + LaMa (Rust ONNX)".to_string(),
    };
    let initial_job = JobDto {
        id: job_id.clone(),
        kind: job_kind.to_string(),
        status: "running".to_string(),
        progress: 0.05,
        stage: Some("detect".to_string()),
        phase: Some("detect".to_string()),
        phase_label: Some(if auto_clean {
            "Detecting & cleaning".to_string()
        } else {
            "Detecting regions".to_string()
        }),
        item_current: Some(0),
        item_total: Some(0),
        item_unit: Some(if text_only { "region" } else { "bubble" }.to_string()),
        page_current: Some(1),
        page_total: Some(total_pages),
        engine_label: Some(engine_lbl.clone()),
        started_at: Some(started_ms),
        editing_allowed: Some(false),
        current_page_id: targets.first().map(|t| t.0.clone()),
        message: Some(if auto_clean {
            format!("Auto-cleaning {total_pages} page(s) ({engine_lbl})...")
        } else {
            format!("Detecting {total_pages} page(s) ({engine_lbl})...")
        }),
        ..Default::default()
    };
    st.publish_job(Some(initial_job.clone()));

    let st_bg = st.clone();
    let explicit_include_free = payload.include_free_text;
    let include_free =
        explicit_include_free.unwrap_or(text_only || resolved_choice == DetectorChoice::MajimeV2);
    let recover_small_bubbles =
        resolved_choice == DetectorChoice::Ogkalu && !text_only && explicit_include_free.is_none();
    let requested_device = payload.device.unwrap_or_else(|| "cpu".to_string());
    let inpaint_method = payload.inpaint_method.unwrap_or_else(|| "auto".to_string());
    let extra_expand = payload.dilation.unwrap_or(0).min(12);
    let auto_white_halo = payload.auto_white_halo.unwrap_or(true);
    let output_mode_str = payload.output_mode.clone().unwrap_or_else(|| {
        if auto_clean { "clean".to_string() } else { "overlay".to_string() }
    });

    tokio::spawn(async move {
        let mut total_detected = 0usize;
        let mut total_cleaned = 0usize;
        let mut total_skipped = 0usize;
        let mut total_already = 0usize;
        let mut processed_pages = 0usize;
        let mut failures: Vec<serde_json::Value> = Vec::new();
        let mut first_error: Option<String> = None;

        // 2-Stage Pipeline for multi-page Auto-Clean: Stage 1 detects page N+1 on GPU while
        // Stage 2 cleans + runs LaMa + encodes thumbnails for page N on CPU (bounded capacity 2).
        type Stage1Msg = (
            usize,
            String,
            image::RgbImage,
            image::RgbImage,
            Result<crate::ai::yolo26::UnifiedDetectionOutput, String>,
        );
        let (det_tx, mut det_rx) = tokio::sync::mpsc::channel::<Stage1Msg>(2);
        let use_pipeline = auto_clean && total_pages > 1;

        if use_pipeline {
            let cancel_prod = st_bg.cancel_flag.clone();
            let provider_prod = requested_provider.clone();
            std::thread::spawn(move || {
                for (idx, (page_id, _rev, source_img, working_img)) in targets.into_iter().enumerate() {
                    if cancel_prod.load(Ordering::SeqCst) {
                        break;
                    }
                    let dyn_img = DynamicImage::ImageRgb8(source_img);
                    let mut det_res = detect_unified(
                        &provider_prod,
                        &dyn_img,
                        text_only,
                        include_free || recover_small_bubbles,
                        false,
                    );
                    let source_img = dyn_img.into_rgb8();
                    if recover_small_bubbles {
                        if let Ok(ref mut out) = det_res {
                            out.regions.retain(|det| {
                                det.label == 1
                                    || is_enclosed_speech_bubble(
                                        &source_img,
                                        [
                                            det.rect.x as i32,
                                            det.rect.y as i32,
                                            det.rect.w as i32,
                                            det.rect.h as i32,
                                        ],
                                    )
                            });
                        }
                    }
                    if det_tx
                        .blocking_send((idx, page_id, source_img, working_img, det_res))
                        .is_err()
                    {
                        break;
                    }
                }
            });
        } else {
            // Single-page or detect-only: feed sequentially without extra producer thread overhead
            let provider_seq = requested_provider.clone();
            let cancel_seq = st_bg.cancel_flag.clone();
            tokio::spawn(async move {
                for (idx, (page_id, _rev, source_img, working_img)) in targets.into_iter().enumerate() {
                    if cancel_seq.load(Ordering::SeqCst) {
                        break;
                    }
                    let prov = provider_seq.clone();
                    let res = tokio::task::spawn_blocking(move || {
                        let dyn_img = DynamicImage::ImageRgb8(source_img);
                        let mut det_res = detect_unified(
                            &prov,
                            &dyn_img,
                            text_only,
                            include_free || recover_small_bubbles,
                            false,
                        );
                        let source_img = dyn_img.into_rgb8();
                        if recover_small_bubbles {
                            if let Ok(ref mut out) = det_res {
                                out.regions.retain(|det| {
                                    det.label == 1
                                        || is_enclosed_speech_bubble(
                                            &source_img,
                                            [
                                                det.rect.x as i32,
                                                det.rect.y as i32,
                                                det.rect.w as i32,
                                                det.rect.h as i32,
                                            ],
                                        )
                                });
                            }
                        }
                        (source_img, det_res)
                    })
                    .await;
                    match res {
                        Ok((src_back, det_res)) => {
                            if det_tx
                                .send((idx, page_id, src_back, working_img, det_res))
                                .await
                                .is_err()
                            {
                                break;
                            }
                        }
                        Err(e) => {
                            let _ = det_tx
                                .send((
                                    idx,
                                    page_id,
                                    image::RgbImage::new(1, 1),
                                    working_img,
                                    Err(format!("Detect worker error: {e}")),
                                ))
                                .await;
                        }
                    }
                }
            });
        }

        while let Some((idx, page_id, source_img, working_img, det_res)) = det_rx.recv().await {
            if st_bg.cancel_flag.load(Ordering::SeqCst) {
                st_bg.publish_job(Some(JobDto {
                    id: job_id,
                    kind: job_kind.to_string(),
                    status: "cancelled".to_string(),
                    progress: 1.0,
                    cancel_requested: true,
                    stage: Some("done".to_string()),
                    started_at: Some(started_ms),
                    message: Some("Proses dibatalkan.".to_string()),
                    result: Some(json!({
                        "processedPages": processed_pages,
                        "attemptedPages": total_pages,
                        "cleanedRegions": total_cleaned,
                        "skippedRegions": total_skipped,
                        "alreadyProcessedRegions": total_already,
                        "failures": failures,
                        "outputMode": output_mode_str,
                    })),
                    ..Default::default()
                }));
                return;
            }

            let base_prog = idx as f32 / total_pages.max(1) as f32;
            let page_span = 1.0 / total_pages.max(1) as f32;

            let det_out = match det_res {
                Ok(out) => out,
                Err(err) => {
                    failures.push(json!({ "pageId": page_id, "error": err }));
                    if first_error.is_none() {
                        first_error = Some(err);
                    }
                    continue;
                }
            };

            st_bg.publish_job(Some(JobDto {
                id: job_id.clone(),
                kind: job_kind.to_string(),
                status: "running".to_string(),
                progress: (base_prog + page_span * 0.55).clamp(0.05, 0.96),
                stage: Some(if auto_clean { "clean" } else { "detect" }.to_string()),
                phase: Some(if auto_clean { "inpaint" } else { "detect" }.to_string()),
                phase_label: Some(format!("Page {}/{}", idx + 1, total_pages)),
                page_current: Some(idx + 1),
                page_total: Some(total_pages),
                item_unit: Some(if text_only { "region" } else { "bubble" }.to_string()),
                engine_label: Some(engine_lbl.clone()),
                started_at: Some(started_ms),
                editing_allowed: Some(false),
                current_page_id: Some(page_id.clone()),
                message: Some(if auto_clean {
                    format!(
                        "Page {}/{}: Cleaning & inpainting {} regions...",
                        idx + 1,
                        total_pages,
                        det_out.regions.len()
                    )
                } else {
                    format!(
                        "Page {}/{}: Detected {} regions...",
                        idx + 1,
                        total_pages,
                        det_out.regions.len()
                    )
                }),
                ..Default::default()
            }));

            let method_low = inpaint_method.to_ascii_lowercase();
            let step_res = tokio::task::spawn_blocking(move || {
                clean_detected_page_roi_fast(
                    &source_img,
                    working_img,
                    det_out,
                    text_only,
                    auto_clean,
                    &method_low,
                    auto_white_halo,
                    extra_expand,
                )
            })
            .await;

            match step_res {
                Ok(res) => {
                    let CleanedPageResult {
                        out,
                        working_img: new_working,
                        thumbnail: new_thumb,
                        page_mask: new_mask,
                        fitted_meta,
                        cleaned_flags,
                        already_flags,
                        symbol_flags,
                        cleaned_count,
                        skipped_count,
                        already_count,
                    } = res;
                    processed_pages += 1;
                    total_detected += out.regions.len();
                    total_cleaned += cleaned_count;
                    total_skipped += skipped_count;
                    total_already += already_count;
                    let effective_detector = out.detector.clone();

                    let mut guard = st_bg.store.write().unwrap();
                    if let Some(page) = guard
                        .chapter
                        .as_mut()
                        .and_then(|c| c.pages.get_mut(&page_id))
                    {
                        page.push_undo();
                        let mut bubbles = Vec::with_capacity(out.regions.len());
                        let mut regions = Vec::with_capacity(out.regions.len());
                        for (bi, (det, (rect, shape, corner_radius, inner_rects))) in
                            out.regions.iter().zip(fitted_meta.into_iter()).enumerate()
                        {
                            let b_id = short_id("b");
                            let r_id = short_id("tr");
                            let kind = if det.label == 2 {
                                "Free Text"
                            } else {
                                "Speech Bubble"
                            };
                            let is_symbol = symbol_flags.get(bi).copied().unwrap_or(false);
                            let was_cleaned = cleaned_flags.get(bi).copied().unwrap_or(false)
                                || already_flags.get(bi).copied().unwrap_or(false);
                            bubbles.push(BubbleDto {
                                id: b_id.clone(),
                                rect,
                                excluded: Some(is_symbol),
                                manual_region: Some(false),
                                has_applied_mask: Some(was_cleaned),
                                prediction_rect: Some(rect),
                                container_pixels: (rect[2].max(1) * rect[3].max(1)) as usize,
                                confidence: Some(det.score),
                                source: effective_detector.clone(),
                                review: "Accepted".to_string(),
                                kind: kind.to_string(),
                                cleaning: if is_symbol {
                                    "Skipped (Symbol)".to_string()
                                } else if was_cleaned {
                                    "Cleaned".to_string()
                                } else {
                                    "Needs Review".to_string()
                                },
                                message: if is_symbol {
                                    "Preserved non-text ellipsis/dots".to_string()
                                } else {
                                    String::new()
                                },
                                text_regions: inner_rects,
                                shape: Some(shape.clone()),
                                corner_radius,
                            });
                            regions.push(TextRegionDto {
                                id: r_id,
                                rect,
                                text: String::new(),
                                bubble_id: if text_only { None } else { Some(b_id) },
                                origin: Some(if text_only {
                                    "automatic_text_detection".to_string()
                                } else {
                                    effective_detector.clone()
                                }),
                                source_edited: Some(false),
                                kind: kind.to_string(),
                                direction: "unspecified".to_string(),
                                ocr: None,
                                shape: Some(shape),
                                corner_radius,
                            });
                        }
                        if output_mode_str == "overlay" {
                            page.composition.text_mode = "overlay".to_string();
                        }
                        if auto_clean && cleaned_count > 0 {
                            page.working = std::sync::Arc::new(new_working);
                            page.thumbnail = new_thumb;
                        }
                        for (dst, &src) in page.mask.as_mut().iter_mut().zip(new_mask.as_raw().iter()) {
                            if src > 0 {
                                *dst = 255;
                            }
                        }
                        let preserved_manual_bubbles: Vec<BubbleDto> = page
                            .bubbles
                            .iter()
                            .filter(|b| b.manual_region.unwrap_or(false))
                            .cloned()
                            .collect();
                        let preserved_manual_ids: HashSet<String> = preserved_manual_bubbles
                            .iter()
                            .map(|b| b.id.clone())
                            .collect();
                        let preserved_manual_regions: Vec<TextRegionDto> = page
                            .text_regions
                            .iter()
                            .filter(|r| {
                                r.origin.as_deref() == Some("manual")
                                    || r.bubble_id
                                        .as_deref()
                                        .map(|bid| preserved_manual_ids.contains(bid))
                                        .unwrap_or(false)
                            })
                            .cloned()
                            .collect();
                        if !text_only {
                            bubbles.extend(preserved_manual_bubbles);
                            page.bubbles = bubbles;
                        }
                        regions.extend(preserved_manual_regions);
                        page.text_regions = regions;
                        sort_page_rtl(page);
                        page.detection_runs.push(json!({
                            "provider": requested_provider,
                            "effectiveProvider": effective_detector,
                            "device": requested_device,
                            "count": page.bubbles.len(),
                            "cleaned": cleaned_count
                        }));
                        page.revision += 1;
                        page.dirty = true;
                    }
                }
                Err(err) => {
                    let msg = format!("Worker error: {err}");
                    failures.push(json!({ "pageId": page_id, "error": msg }));
                    if first_error.is_none() {
                        first_error = Some(msg);
                    }
                }
            }
        }

        let result_obj = json!({
            "processedPages": processed_pages,
            "attemptedPages": total_pages,
            "detectedPages": processed_pages,
            "cleanedRegions": total_cleaned,
            "skippedRegions": total_skipped,
            "alreadyProcessedRegions": total_already,
            "textRegionsDetected": total_detected,
            "failures": failures,
            "outputMode": output_mode_str,
        });

        if let Some(err) = first_error {
            if processed_pages == 0 {
                st_bg.publish_job(Some(JobDto {
                    id: job_id,
                    kind: job_kind.to_string(),
                    status: "failed".to_string(),
                    progress: 1.0,
                    stage: Some("done".to_string()),
                    started_at: Some(started_ms),
                    error: Some(err),
                    result: Some(result_obj),
                    ..Default::default()
                }));
                return;
            }
        }

        st_bg.publish_job(Some(JobDto {
            id: job_id,
            kind: job_kind.to_string(),
            status: "done".to_string(),
            progress: 1.0,
            stage: Some("done".to_string()),
            phase: Some("done".to_string()),
            page_current: Some(total_pages),
            page_total: Some(total_pages),
            engine_label: Some(engine_lbl),
            started_at: Some(started_ms),
            editing_allowed: Some(false),
            message: Some(if auto_clean {
                format!(
                    "{processed_pages} page(s) processed · {total_cleaned} cleaned · {total_skipped} skipped."
                )
            } else {
                format!("Detected {total_detected} region(s) across {processed_pages} page(s).")
            }),
            result: Some(result_obj),
            ..Default::default()
        }));
    });

    Json(initial_job).into_response()
}

pub(crate) async fn process_pages(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<ProcessScanPayload>,
) -> Response {
    let auto_clean = payload
        .automatic_clean
        .unwrap_or_else(|| payload.output_mode.as_deref().unwrap_or("clean") == "clean");
    run_pipeline_job(st, headers, payload, "process", auto_clean, false).await
}

pub(crate) async fn detect_text_pages(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<ProcessScanPayload>,
) -> Response {
    run_pipeline_job(st, headers, payload, "detect-text", true, true).await
}

pub(crate) async fn scan_detect_pages(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<ProcessScanPayload>,
) -> Response {
    let detect_only = payload.detect_only.unwrap_or(false);
    let auto_clean = !detect_only && payload.automatic_clean.unwrap_or(false);
    let kind = if detect_only { "detect-bubbles" } else { "scan-detect" };
    run_pipeline_job(st, headers, payload, kind, auto_clean, false).await
}
