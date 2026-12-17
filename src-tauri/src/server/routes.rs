use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Multipart, Path as AxumPath, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{ColorType, ImageEncoder};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use crate::fonts::{requested_faces, REQUESTED};
use crate::io::archive::{natural_key, read_zip_cbz_pages, MAX_ARCHIVE_PAGES};
use crate::server::state::{ChapterSession, PageRecord, ServerState};
#[cfg(windows)]
use crate::win32;

const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp"];

fn api_error(status: StatusCode, detail: impl Into<String>) -> Response {
    (status, Json(json!({ "detail": detail.into() }))).into_response()
}

pub(crate) fn require_auth(headers: &HeaderMap, expected_token: &str) -> Result<(), Response> {
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let expected = format!("Bearer {expected_token}");
    if auth == expected {
        Ok(())
    } else {
        Err(api_error(StatusCode::UNAUTHORIZED, "Unauthorized session token."))
    }
}

pub(crate) async fn health(State(st): State<ServerState>, headers: HeaderMap) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    Json(json!({
        "ok": true,
        "schema": 1,
        "identity": "YuchiVers",
        "engine": "rust",
        "pid": std::process::id()
    }))
    .into_response()
}

pub(crate) async fn shutdown(State(st): State<ServerState>, headers: HeaderMap) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    Json(json!({ "ok": true })).into_response()
}

pub(crate) async fn get_state(State(st): State<ServerState>, headers: HeaderMap) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    Json(st.public_state(false, false, false)).into_response()
}

pub(crate) async fn system_telemetry(State(st): State<ServerState>, headers: HeaderMap) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let val = tokio::task::spawn_blocking(collect_native_telemetry)
        .await
        .unwrap_or_else(|_| json!({}));
    Json(val).into_response()
}

pub(crate) fn collect_native_telemetry() -> Value {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut gpu_name = "Integrated / CPU".to_string();
        let mut gpu_mode = "CPU Mode";
        let mut vram_total_gb = 0.0;
        let mut vram_used_gb = 0.0;
        let mut vram_percent = 0i64;
        let mut driver_version = String::new();

        if let Ok(output) = std::process::Command::new("nvidia-smi")
            .args([
                "--query-gpu=name,memory.total,memory.used,driver_version",
                "--format=csv,noheader,nounits",
            ])
            .creation_flags(0x08000000)
            .output()
        {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout);
                if let Some(line) = text.lines().next() {
                    let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
                    if parts.len() >= 4 {
                        gpu_name = parts[0].to_string();
                        gpu_mode = "CUDA";
                        if let (Ok(total_mb), Ok(used_mb)) = (parts[1].parse::<f64>(), parts[2].parse::<f64>()) {
                            vram_total_gb = (total_mb / 1024.0 * 10.0).round() / 10.0;
                            vram_used_gb = (used_mb / 1024.0 * 10.0).round() / 10.0;
                            if total_mb > 0.0 {
                                vram_percent = ((used_mb / total_mb) * 100.0).round() as i64;
                            }
                        }
                        driver_version = parts[3].to_string();
                    }
                }
            }
        }

        let short_name = gpu_name.replace("NVIDIA GeForce ", "").replace(" Laptop GPU", "");
        let (ram_total, ram_used, ram_pct) = win32::query_system_ram_gb();
        let host = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Studio PC".into());

        json!({
            "device": {
                "manufacturer": "PC Workstation",
                "model": host,
                "displayName": host
            },
            "gpu": {
                "name": gpu_name,
                "shortName": short_name,
                "driverVersion": driver_version,
                "cudaVersion": "",
                "mode": gpu_mode,
                "vramTotalGb": vram_total_gb,
                "vramUsedGb": vram_used_gb,
                "vramPercent": vram_percent
            },
            "ram": {
                "totalGb": ram_total,
                "usedGb": ram_used,
                "percent": ram_pct
            },
            "engines": {
                "backend": "ready",
                "yolo": "standby",
                "ogkalu": "ready",
                "inpainter": "ready"
            }
        })
    }
    #[cfg(not(windows))]
    {
        json!({
            "engines": {
                "backend": "ready",
                "yolo": "standby",
                "ogkalu": "ready",
                "inpainter": "ready"
            }
        })
    }
}

#[derive(Deserialize)]
pub(crate) struct ValidatePathsPayload {
    paths: Vec<String>,
}

pub(crate) async fn validate_paths(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<ValidatePathsPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let mut results = HashMap::new();
    for p in payload.paths {
        let exists = Path::new(&p).exists();
        results.insert(p, exists);
    }
    Json(json!({ "results": results })).into_response()
}

#[derive(Deserialize)]
pub(crate) struct RevealPayload {
    path: String,
}

pub(crate) async fn reveal_path_route(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<RevealPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let ok = crate::commands::reveal_path(payload.path).await.unwrap_or(false);
    Json(json!({ "ok": ok })).into_response()
}

pub(crate) async fn progress_ws(
    State(st): State<ServerState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    // React passes subprotocols: ['yuchi', token] -> Sec-WebSocket-Protocol: yuchi, <token>
    let proto_header = headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let tokens: Vec<&str> = proto_header.split(',').map(|s| s.trim()).collect();
    if !tokens.contains(&st.token.as_str()) {
        return api_error(StatusCode::UNAUTHORIZED, "Unauthorized WebSocket token.");
    }
    ws.protocols(["yuchi"]).on_upgrade(move |socket| handle_progress_socket(socket, st))
}

async fn handle_progress_socket(mut socket: WebSocket, st: ServerState) {
    let mut rx = st.job_tx.subscribe();
    let initial = {
        let guard = st.store.read().unwrap();
        serde_json::to_string(&guard.job).unwrap_or_else(|_| "null".to_string())
    };
    if socket.send(Message::Text(initial.into())).await.is_err() {
        return;
    }
    loop {
        tokio::select! {
            recv = rx.recv() => {
                match recv {
                    Ok(job) => {
                        let text = serde_json::to_string(&job).unwrap_or_else(|_| "null".to_string());
                        if socket.send(Message::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Close(_))) | None => break,
                    _ => {}
                }
            }
        }
    }
}

pub(crate) async fn typography_fonts(State(st): State<ServerState>, headers: HeaderMap) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let catalog = tokio::task::spawn_blocking(build_frontend_font_catalog)
        .await
        .unwrap_or_else(|_| Vec::new());
    Json(json!({ "fonts": catalog })).into_response()
}

fn build_frontend_font_catalog() -> Vec<Value> {
    let discovered = requested_faces();
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    let sys_fonts = PathBuf::from(windir).join("Fonts");

    let mut entries = Vec::new();
    let standard = [
        ("Segoe UI", &[("segoeui.ttf", 400u16), ("segoeuib.ttf", 700u16)][..]),
        ("Arial", &[("arial.ttf", 400), ("arialbd.ttf", 700)][..]),
        ("Times New Roman", &[("times.ttf", 400), ("timesbd.ttf", 700)][..]),
    ];
    for (family, files) in standard {
        let weights: Vec<u16> = files
            .iter()
            .filter(|(f, _)| sys_fonts.join(f).is_file())
            .map(|(_, w)| *w)
            .collect();
        if !weights.is_empty() {
            entries.push(json!({
                "family": family,
                "weights": weights,
                "italicWeights": [],
                "status": "Available",
                "sample": "YuchiVers Aa 123",
                "preview": null,
                "license": "System font; no redistribution"
            }));
        }
    }

    for spec in REQUESTED {
        let weights: Vec<u16> = discovered
            .families
            .get(spec.family)
            .map(|m| m.keys().copied().collect())
            .unwrap_or_default();
        let italic_weights: Vec<u16> = discovered
            .italics
            .get(spec.family)
            .map(|m| m.keys().copied().collect())
            .unwrap_or_default();
        let status = if weights.is_empty() { "Missing" } else { "Available" };
        entries.push(json!({
            "family": spec.family,
            "weights": weights,
            "italicWeights": italic_weights,
            "status": status,
            "sample": spec.sample,
            "preview": null,
            "license": spec.notice
        }));
    }
    entries
}

fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

fn decode_image_file(path: &Path) -> Result<PageRecord, String> {
    let img = image::open(path)
        .map_err(|e| format!("Gagal membuka gambar '{}': {e}", path.display()))?
        .to_rgb8();
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("page.png")
        .to_string();
    Ok(PageRecord::from_rgb(name, img))
}

fn load_pages_from_disk_path(path: &Path) -> Result<(Vec<PageRecord>, Option<String>), String> {
    if !path.exists() {
        return Err(format!("Path tidak ditemukan: {}", path.display()));
    }
    if path.is_dir() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(path)
            .map_err(|e| format!("Gagal membaca folder: {e}"))?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && is_image_path(p))
            .collect();
        files.sort_by(|a, b| {
            let an = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let bn = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
            natural_key(an).cmp(&natural_key(bn))
        });
        if files.is_empty() {
            return Err("Tidak ada gambar PNG/JPG/WebP ditemukan di dalam folder.".into());
        }
        let mut pages = Vec::with_capacity(files.len().min(MAX_ARCHIVE_PAGES));
        for f in files.into_iter().take(MAX_ARCHIVE_PAGES) {
            pages.push(decode_image_file(&f)?);
        }
        let project_name = path.file_name().and_then(|s| s.to_str()).map(String::from);
        return Ok((pages, project_name));
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "cbz" || ext == "zip" {
        let raw_pages = read_zip_cbz_pages(path, MAX_ARCHIVE_PAGES)?;
        let mut pages = Vec::with_capacity(raw_pages.len());
        for entry in raw_pages {
            let img = image::load_from_memory(&entry.bytes)
                .map_err(|e| format!("Gagal decode '{}' dari arsip: {e}", entry.name))?
                .to_rgb8();
            pages.push(PageRecord::from_rgb(entry.name, img));
        }
        let project_name = path.file_stem().and_then(|s| s.to_str()).map(String::from);
        return Ok((pages, project_name));
    }

    let page = decode_image_file(path)?;
    let project_name = path.file_stem().and_then(|s| s.to_str()).map(String::from);
    Ok((vec![page], project_name))
}

#[derive(Deserialize)]
pub(crate) struct OpenPathPayload {
    path: String,
    #[serde(default)]
    discard: bool,
}

pub(crate) async fn open_path(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<OpenPathPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let guard = st.store.read().unwrap();
        if !payload.discard && guard.chapter.as_ref().map(|c| c.any_dirty()).unwrap_or(false) {
            return api_error(
                StatusCode::CONFLICT,
                "Perubahan belum disimpan. Konfirmasi sebelum membuka berkas lain.",
            );
        }
    }
    let target = PathBuf::from(payload.path.trim());
    let loaded = tokio::task::spawn_blocking(move || load_pages_from_disk_path(&target)).await;
    let (pages, project_name) = match loaded {
        Ok(Ok(res)) => res,
        Ok(Err(msg)) => return api_error(StatusCode::BAD_REQUEST, msg),
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Open worker failed: {e}")),
    };
    let session = ChapterSession::from_pages(pages, project_name, None);
    {
        let mut guard = st.store.write().unwrap();
        guard.chapter = session;
        guard.last_open_dir = Path::new(&payload.path).parent().map(Path::to_path_buf);
    }
    Json(st.public_state(false, true, true)).into_response()
}

#[derive(Deserialize)]
pub(crate) struct OpenQuery {
    #[serde(default)]
    discard: bool,
}

pub(crate) async fn open_upload(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Query(q): Query<OpenQuery>,
    mut multipart: Multipart,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let guard = st.store.read().unwrap();
        if !q.discard && guard.chapter.as_ref().map(|c| c.any_dirty()).unwrap_or(false) {
            return api_error(
                StatusCode::CONFLICT,
                "Perubahan belum disimpan. Konfirmasi sebelum membuka berkas lain.",
            );
        }
    }

    let mut uploaded: Option<(String, Vec<u8>)> = None;
    while let Ok(Some(field)) = multipart.next_field().await {
        let filename = field.file_name().unwrap_or("upload.png").to_string();
        if let Ok(bytes) = field.bytes().await {
            uploaded = Some((filename, bytes.to_vec()));
            break;
        }
    }
    let Some((filename, bytes)) = uploaded else {
        return api_error(StatusCode::BAD_REQUEST, "Tidak ada berkas yang diunggah.");
    };

    let decoded = tokio::task::spawn_blocking(move || -> Result<(Vec<PageRecord>, Option<String>), String> {
        let ext = Path::new(&filename)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "cbz" || ext == "zip" {
            let tmp = std::env::temp_dir().join(format!("yuchi_up_{}.cbz", uuid::Uuid::new_v4()));
            std::fs::write(&tmp, &bytes).map_err(|e| format!("Gagal menulis temp arsip: {e}"))?;
            let res = load_pages_from_disk_path(&tmp);
            let _ = std::fs::remove_file(&tmp);
            return res;
        }
        let img = image::load_from_memory(&bytes)
            .map_err(|e| format!("Gagal decode gambar '{filename}': {e}"))?
            .to_rgb8();
        let proj = Path::new(&filename).file_stem().and_then(|s| s.to_str()).map(String::from);
        Ok((vec![PageRecord::from_rgb(filename, img)], proj))
    })
    .await;

    let (pages, project_name) = match decoded {
        Ok(Ok(res)) => res,
        Ok(Err(msg)) => return api_error(StatusCode::BAD_REQUEST, msg),
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Upload worker failed: {e}")),
    };
    let session = ChapterSession::from_pages(pages, project_name, None);
    {
        let mut guard = st.store.write().unwrap();
        guard.chapter = session;
    }
    Json(st.public_state(false, true, true)).into_response()
}

#[derive(Deserialize)]
pub(crate) struct ImportPagesQuery {
    #[serde(default)]
    append: bool,
    #[serde(default)]
    discard: bool,
}

pub(crate) async fn import_pages(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Query(q): Query<ImportPagesQuery>,
    mut multipart: Multipart,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    if !q.append {
        let guard = st.store.read().unwrap();
        if !q.discard && guard.chapter.as_ref().map(|c| c.any_dirty()).unwrap_or(false) {
            return api_error(
                StatusCode::CONFLICT,
                "Perubahan belum disimpan. Konfirmasi sebelum mengganti halaman.",
            );
        }
    }

    let mut raw_files: Vec<(String, Vec<u8>)> = Vec::new();
    while let Ok(Some(field)) = multipart.next_field().await {
        let name = field.file_name().unwrap_or("page.png").to_string();
        if let Ok(bytes) = field.bytes().await {
            raw_files.push((name, bytes.to_vec()));
        }
    }
    if raw_files.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "Tidak ada halaman yang diunggah.");
    }
    raw_files.sort_by(|a, b| natural_key(&a.0).cmp(&natural_key(&b.0)));

    let decoded = tokio::task::spawn_blocking(move || -> Result<Vec<PageRecord>, String> {
        let mut pages = Vec::with_capacity(raw_files.len());
        for (name, bytes) in raw_files {
            let img = image::load_from_memory(&bytes)
                .map_err(|e| format!("Gagal decode '{name}': {e}"))?
                .to_rgb8();
            pages.push(PageRecord::from_rgb(name, img));
        }
        Ok(pages)
    })
    .await;

    let pages = match decoded {
        Ok(Ok(p)) => p,
        Ok(Err(msg)) => return api_error(StatusCode::BAD_REQUEST, msg),
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Import worker failed: {e}")),
    };

    {
        let mut guard = st.store.write().unwrap();
        if q.append {
            if let Some(ref mut ch) = guard.chapter {
                for p in pages {
                    ch.page_order.push(p.id.clone());
                    ch.pages.insert(p.id.clone(), p);
                }
            } else {
                guard.chapter = ChapterSession::from_pages(pages, None, None);
            }
        } else {
            guard.chapter = ChapterSession::from_pages(pages, None, None);
        }
    }
    Json(st.public_state(false, true, true)).into_response()
}

#[derive(Deserialize)]
pub(crate) struct ImageQuery {
    fmt: Option<String>,
}

fn encode_page_image(page: &PageRecord, kind: &str, fmt: Option<&str>) -> Result<(Vec<u8>, &'static str), Response> {
    if kind == "mask" {
        let (w, h) = page.mask.dimensions();
        let mut out = Vec::new();
        let enc = PngEncoder::new(&mut out);
        enc.write_image(page.mask.as_raw(), w, h, ColorType::L8.into())
            .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("PNG encode failed: {e}")))?;
        return Ok((out, "image/png"));
    }

    let final_owned;
    let rgb = match kind {
        "original" => &page.source,
        "working" => &page.working,
        "final" => {
            final_owned = crate::server::typeset_export_routes::render_page_final_rgb(page);
            &final_owned
        }
        _ => return Err(api_error(StatusCode::BAD_REQUEST, format!("Unknown image kind: {kind}"))),
    };

    if fmt == Some("jpeg") || fmt == Some("jpg") {
        let mut buf = Cursor::new(Vec::new());
        let mut enc = JpegEncoder::new_with_quality(&mut buf, 90);
        enc.encode_image(rgb)
            .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("JPEG encode failed: {e}")))?;
        Ok((buf.into_inner(), "image/jpeg"))
    } else {
        let (w, h) = rgb.dimensions();
        let mut out = Vec::new();
        let enc = PngEncoder::new(&mut out);
        enc.write_image(rgb.as_raw(), w, h, ColorType::Rgb8.into())
            .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("PNG encode failed: {e}")))?;
        Ok((out, "image/png"))
    }
}

pub(crate) async fn get_active_image(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(kind): AxumPath<String>,
    Query(q): Query<ImageQuery>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let encoded = {
        let guard = st.store.read().unwrap();
        if kind == "preview" {
            if let Some(ref prev) = guard.preview {
                let (w, h) = prev.mask.dimensions();
                let mut out = Vec::new();
                let enc = PngEncoder::new(&mut out);
                if enc.write_image(prev.mask.as_raw(), w, h, ColorType::L8.into()).is_ok() {
                    return ([(header::CONTENT_TYPE, "image/png")], out).into_response();
                }
            }
            return api_error(StatusCode::NOT_FOUND, "Tidak ada preview mask aktif.");
        }
        let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        encode_page_image(page, &kind, q.fmt.as_deref())
    };
    match encoded {
        Ok((bytes, mime)) => ([(header::CONTENT_TYPE, mime)], bytes).into_response(),
        Err(resp) => resp,
    }
}

pub(crate) async fn get_page_image(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath((page_id, kind)): AxumPath<(String, String)>,
    Query(q): Query<ImageQuery>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let encoded = {
        let guard = st.store.read().unwrap();
        let Some(page) = guard.chapter.as_ref().and_then(|c| c.pages.get(&page_id)) else {
            return api_error(StatusCode::NOT_FOUND, "Halaman tidak ditemukan.");
        };
        encode_page_image(page, &kind, q.fmt.as_deref())
    };
    match encoded {
        Ok((bytes, mime)) => ([(header::CONTENT_TYPE, mime)], bytes).into_response(),
        Err(resp) => resp,
    }
}

pub(crate) async fn get_page_preview_meta(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(page_id): AxumPath<String>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let guard = st.store.read().unwrap();
    let Some(page) = guard.chapter.as_ref().and_then(|c| c.pages.get(&page_id)) else {
        return api_error(StatusCode::NOT_FOUND, "Halaman tidak ditemukan.");
    };
    Json(page.to_preview_meta()).into_response()
}

#[derive(Deserialize)]
pub(crate) struct ActivateQuery {
    #[serde(default)]
    omit_thumbnails: u8,
}

pub(crate) async fn activate_page(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(page_id): AxumPath<String>,
    Query(q): Query<ActivateQuery>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        let Some(ref mut ch) = guard.chapter else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada chapter aktif.");
        };
        if !ch.pages.contains_key(&page_id) {
            return api_error(StatusCode::NOT_FOUND, "Halaman tidak ditemukan.");
        }
        ch.active_page_id = page_id;
    }
    Json(st.public_state(q.omit_thumbnails == 1, true, true)).into_response()
}

pub(crate) async fn delete_page(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(page_id): AxumPath<String>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        if let Some(ref mut ch) = guard.chapter {
            ch.pages.remove(&page_id);
            ch.page_order.retain(|id| id != &page_id);
            if ch.page_order.is_empty() {
                guard.chapter = None;
            } else if ch.active_page_id == page_id {
                ch.active_page_id = ch.page_order[0].clone();
            }
        }
    }
    Json(st.public_state(false, true, true)).into_response()
}

#[derive(Deserialize)]
pub(crate) struct IdsPayload {
    ids: Vec<String>,
}

pub(crate) async fn reorder_pages(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<IdsPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        if let Some(ref mut ch) = guard.chapter {
            let mut new_order: Vec<String> = payload
                .ids
                .into_iter()
                .filter(|id| ch.pages.contains_key(id))
                .collect();
            for existing in &ch.page_order {
                if !new_order.contains(existing) {
                    new_order.push(existing.clone());
                }
            }
            ch.page_order = new_order;
        }
    }
    Json(st.public_state(false, false, false)).into_response()
}

pub(crate) async fn delete_pages_batch(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<IdsPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        if let Some(ref mut ch) = guard.chapter {
            for id in &payload.ids {
                ch.pages.remove(id);
            }
            ch.page_order.retain(|id| !payload.ids.contains(id));
            if ch.page_order.is_empty() {
                guard.chapter = None;
            } else if !ch.pages.contains_key(&ch.active_page_id) {
                ch.active_page_id = ch.page_order[0].clone();
            }
        }
    }
    Json(st.public_state(false, true, true)).into_response()
}

pub(crate) async fn undo_action(State(st): State<ServerState>, headers: HeaderMap) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let changed = {
        let mut guard = st.store.write().unwrap();
        guard
            .chapter
            .as_mut()
            .and_then(|c| c.active_page_mut())
            .map(|p| p.undo())
            .unwrap_or(false)
    };
    Json(st.public_state(true, changed, false)).into_response()
}

pub(crate) async fn redo_action(State(st): State<ServerState>, headers: HeaderMap) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let changed = {
        let mut guard = st.store.write().unwrap();
        guard
            .chapter
            .as_mut()
            .and_then(|c| c.active_page_mut())
            .map(|p| p.redo())
            .unwrap_or(false)
    };
    Json(st.public_state(true, changed, false)).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SaveManifestPayload {
    folder_path: String,
    manifest: Value,
}

pub(crate) async fn save_chapter_manifest(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<SaveManifestPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let folder = PathBuf::from(payload.folder_path.trim());
    if !folder.is_dir() {
        return api_error(StatusCode::BAD_REQUEST, "Folder tujuan manifest tidak ditemukan.");
    }
    let target = folder.join(".yuchivers-manifest.json");
    match serde_json::to_string_pretty(&payload.manifest)
        .map_err(|e| e.to_string())
        .and_then(|s| std::fs::write(&target, s).map_err(|e| e.to_string()))
    {
        Ok(_) => Json(json!({ "ok": true, "path": target.to_string_lossy() })).into_response(),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Gagal menyimpan manifest: {e}")),
    }
}

pub(crate) async fn export_default_dir(State(st): State<ServerState>, headers: HeaderMap) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let dir = {
        let guard = st.store.read().unwrap();
        guard
            .last_open_dir
            .clone()
            .or_else(|| crate::backend::workspace().ok().map(|w| w.join("outputs")))
            .unwrap_or_else(|| PathBuf::from("."))
    };
    Json(json!({ "path": dir.to_string_lossy() })).into_response()
}
