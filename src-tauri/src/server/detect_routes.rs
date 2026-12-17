use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use image::DynamicImage;
use serde::Deserialize;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;

use crate::ai::ogkalu::{detect_text_bubbles_in_image, manga_rtl_sort_key, DETECTOR_NAME};
use crate::server::routes::require_auth;
use crate::server::state::{BubbleDto, JobDto, PageRecord, ServerState, TextRegionDto};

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
    for y in y0..y1 {
        for x in x0..x1 {
            page.working.put_pixel(x, y, *page.source.get_pixel(x, y));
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
        cancel_requested: false,
        message: Some("Running Ogkalu Rust ONNX detector...".to_string()),
        error: None,
    };
    st.publish_job(Some(initial_job.clone()));

    let st_bg = st.clone();
    let include_free = payload.include_free_text.unwrap_or(true);
    let requested_provider = payload.provider.unwrap_or_else(|| DETECTOR_NAME.to_string());
    let requested_device = payload.device.unwrap_or_else(|| "cpu".to_string());

    tokio::spawn(async move {
        st_bg.publish_job(Some(JobDto {
            id: job_id.clone(),
            kind: "detect".to_string(),
            status: "running".to_string(),
            progress: 0.25,
            cancel_requested: false,
            message: Some("Detecting manga bubbles & text (Rust ONNX)...".to_string()),
            error: None,
        }));

        let res = tokio::task::spawn_blocking(move || {
            let dyn_img = DynamicImage::ImageRgb8(source_img);
            detect_text_bubbles_in_image(&dyn_img, include_free)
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
                error: None,
            }));
            return;
        }

        match res {
            Ok(Ok(out)) => {
                let mut guard = st_bg.store.write().unwrap();
                if let Some(page) = guard
                    .chapter
                    .as_mut()
                    .and_then(|c| c.pages.get_mut(&page_id))
                {
                    if page.revision == revision {
                        page.push_undo();
                        let mut bubbles = Vec::with_capacity(out.boxes.len());
                        let mut regions = Vec::with_capacity(out.boxes.len());
                        for det in &out.boxes {
                            let b_id = short_id("b");
                            let r_id = short_id("tr");
                            let rect = [
                                det.rect.x as i32,
                                det.rect.y as i32,
                                det.rect.w as i32,
                                det.rect.h as i32,
                            ];
                            let kind = if det.label == 2 { "Free Text" } else { "Speech Bubble" };
                            bubbles.push(BubbleDto {
                                id: b_id.clone(),
                                rect,
                                excluded: Some(false),
                                manual_region: Some(false),
                                has_applied_mask: Some(false),
                                prediction_rect: Some(rect),
                                container_pixels: (det.rect.w * det.rect.h) as usize,
                                confidence: Some(det.score),
                                source: DETECTOR_NAME.to_string(),
                                review: "Accepted".to_string(),
                                kind: kind.to_string(),
                                cleaning: "Needs Review".to_string(),
                                message: String::new(),
                                text_regions: vec![rect],
                                shape: Some("rect".to_string()),
                                corner_radius: None,
                            });
                            regions.push(TextRegionDto {
                                id: r_id,
                                rect,
                                text: String::new(),
                                bubble_id: Some(b_id),
                                origin: Some(DETECTOR_NAME.to_string()),
                                source_edited: Some(false),
                                kind: kind.to_string(),
                                direction: "unspecified".to_string(),
                                ocr: None,
                                shape: Some("rect".to_string()),
                                corner_radius: None,
                            });
                        }
                        page.bubbles = bubbles;
                        page.text_regions = regions;
                        sort_page_rtl(page);
                        page.detection_runs.push(json!({
                            "provider": requested_provider,
                            "effectiveProvider": DETECTOR_NAME,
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
                    cancel_requested: false,
                    message: Some(format!("Ditemukan {} area teks/balon.", out.boxes.len())),
                    error: None,
                }));
            }
            Ok(Err(err)) => {
                st_bg.publish_job(Some(JobDto {
                    id: job_id,
                    kind: "detect".to_string(),
                    status: "failed".to_string(),
                    progress: 1.0,
                    cancel_requested: false,
                    message: None,
                    error: Some(err),
                }));
            }
            Err(join_err) => {
                st_bg.publish_job(Some(JobDto {
                    id: job_id,
                    kind: "detect".to_string(),
                    status: "failed".to_string(),
                    progress: 1.0,
                    cancel_requested: false,
                    message: None,
                    error: Some(format!("Detect worker panicked: {join_err}")),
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
        page.push_undo();
        if let Some(b) = page.bubbles.iter_mut().find(|b| b.id == id) {
            b.review = payload.decision;
            b.kind = payload.kind;
        }
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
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
        page.push_undo();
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
            origin: Some("manual_region".to_string()),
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
    Json(st.public_state(true, false, false)).into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActivePagePayload {
    #[serde(default)]
    page_id: Option<String>,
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
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, true, false)).into_response()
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
        page.push_undo();
        if let Some(b) = page.bubbles.iter_mut().find(|b| b.id == id) {
            let next = payload.excluded.unwrap_or(!b.excluded.unwrap_or(false));
            b.excluded = Some(next);
        }
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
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
        page.push_undo();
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
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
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
        page.push_undo();
        sort_page_rtl(page);
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
}

#[derive(Deserialize)]
pub(crate) struct BoxListPayload {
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
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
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
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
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
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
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

        page.push_undo();
        page.bubbles.retain(|b| b.id == keep_id || !id_set.contains(b.id.as_str()));
        if let Some(keep) = page.bubbles.iter_mut().find(|b| b.id == keep_id) {
            keep.rect = merged_rect;
            keep.container_pixels = (merged_rect[2] * merged_rect[3]) as usize;
            keep.text_regions = vec![merged_rect];
        }
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
}

#[derive(Deserialize)]
pub(crate) struct BoxSplitPayload {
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
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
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
        page.push_undo();
        if let Some(first) = page.bubbles.iter_mut().find(|b| b.id == payload.id) {
            first.rect = r1;
            first.container_pixels = (r1[2] * r1[3]) as usize;
            first.text_regions = vec![r1];
        }
        let mut second = orig;
        second.id = short_id("b");
        second.rect = r2;
        second.container_pixels = (r2[2] * r2[3]) as usize;
        second.text_regions = vec![r2];
        page.bubbles.push(second);
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BoxExpandPayload {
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
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let (pw, ph) = page.source.dimensions();
        if !page.bubbles.iter().any(|b| b.id == id) {
            return api_error(StatusCode::NOT_FOUND, "Kandidat tidak ditemukan.");
        }
        page.push_undo();
        let ratio = payload.padding_ratio.clamp(0.05, 0.5);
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
        }
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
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
        page.push_undo();
        let id = short_id("tr");
        page.text_regions.push(TextRegionDto {
            id: id.clone(),
            rect,
            text: payload.text,
            bubble_id: payload.bubble_id,
            origin: Some("manual_region".to_string()),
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
    Json(st.public_state(true, false, false)).into_response()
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
        page.push_undo();
        if let Some(tr) = page.text_regions.iter_mut().find(|r| r.id == id) {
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
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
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
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        page.push_undo();
        page.text_regions.retain(|r| r.id != id);
        page.reading_order.retain(|rid| rid != &id);
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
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
    {
        let mut guard = st.store.write().unwrap();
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

        page.push_undo();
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
    }
    Json(st.public_state(true, false, false)).into_response()
}

pub(crate) async fn split_text_region(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<BoxSplitPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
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
        page.push_undo();
        if let Some(first) = page.text_regions.iter_mut().find(|r| r.id == payload.id) {
            first.rect = r1;
        }
        let mut second = orig;
        second.id = short_id("tr");
        second.rect = r2;
        page.reading_order.push(second.id.clone());
        page.text_regions.push(second);
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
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
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let (pw, ph) = page.source.dimensions();
        if !page.text_regions.iter().any(|r| r.id == id) {
            return api_error(StatusCode::NOT_FOUND, "TextRegion tidak ditemukan.");
        }
        page.push_undo();
        let ratio = payload.padding_ratio.clamp(0.05, 0.5);
        if let Some(tr) = page.text_regions.iter_mut().find(|r| r.id == id) {
            let [x, y, w, h] = tr.rect;
            let dx = ((w as f32 * ratio).round() as i32).max(2);
            let dy = ((h as f32 * ratio).round() as i32).max(2);
            let nx0 = (x - dx).max(0);
            let ny0 = (y - dy).max(0);
            let nx1 = (x + w + dx).min(pw as i32);
            let ny1 = (y + h + dy).min(ph as i32);
            tr.rect = [nx0, ny0, (nx1 - nx0).max(8), (ny1 - ny0).max(8)];
        }
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(true, false, false)).into_response()
}

#[derive(Deserialize)]
pub(crate) struct ReadingOrderPayload {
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
        page.push_undo();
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
    Json(st.public_state(true, false, false)).into_response()
}
