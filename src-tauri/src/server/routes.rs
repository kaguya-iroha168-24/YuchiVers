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

        let majime_ready = crate::ai::yolo26::majime_model_path()
            .map(|p| p.is_file())
            .unwrap_or(false);
        let shimeji_ready = crate::ai::yolo26::shimeji_model_path()
            .map(|p| p.is_file())
            .unwrap_or(false);
        let ogkalu_ready = crate::ai::ogkalu::model_path()
            .map(|p| p.is_file())
            .unwrap_or(false);
        let lama_ready = crate::ai::inpaint::find_lama_model_path().is_ok();
        let ppocr_ready = crate::ai::ppocr::model_dir()
            .map(|d| {
                d.join("ch_PP-OCRv4_det_infer.onnx").is_file()
                    && d.join("en_PP-OCRv4_rec_infer.onnx").is_file()
            })
            .unwrap_or(false);
        let status_of = |ok: bool| if ok { "ready" } else { "standby" };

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
                "yolo": status_of(majime_ready || shimeji_ready || ogkalu_ready),
                "majime": status_of(majime_ready),
                "shimeji": status_of(shimeji_ready),
                "ogkalu": status_of(ogkalu_ready),
                "ppocr": status_of(ppocr_ready),
                "inpainter": status_of(lama_ready),
                "onnxProvider": crate::ai::active_execution_provider(),
                "executionProvider": crate::ai::load_engine_prefs().execution_provider
            }
        })
    }
    #[cfg(not(windows))]
    {
        let majime_ready = crate::ai::yolo26::majime_model_path()
            .map(|p| p.is_file())
            .unwrap_or(false);
        let shimeji_ready = crate::ai::yolo26::shimeji_model_path()
            .map(|p| p.is_file())
            .unwrap_or(false);
        let ogkalu_ready = crate::ai::ogkalu::model_path()
            .map(|p| p.is_file())
            .unwrap_or(false);
        let lama_ready = crate::ai::inpaint::find_lama_model_path().is_ok();
        let ppocr_ready = crate::ai::ppocr::model_dir()
            .map(|d| {
                d.join("ch_PP-OCRv4_det_infer.onnx").is_file()
                    && d.join("en_PP-OCRv4_rec_infer.onnx").is_file()
            })
            .unwrap_or(false);
        let status_of = |ok: bool| if ok { "ready" } else { "standby" };
        json!({
            "engines": {
                "backend": "ready",
                "yolo": status_of(majime_ready || shimeji_ready || ogkalu_ready),
                "majime": status_of(majime_ready),
                "shimeji": status_of(shimeji_ready),
                "ogkalu": status_of(ogkalu_ready),
                "ppocr": status_of(ppocr_ready),
                "inpainter": status_of(lama_ready),
                "onnxProvider": crate::ai::active_execution_provider(),
                "executionProvider": crate::ai::load_engine_prefs().execution_provider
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
        (
            "Segoe UI",
            &[("segoeui.ttf", 400u16), ("segoeuib.ttf", 700u16)][..],
            &[("segoeuii.ttf", 400u16), ("segoeuiz.ttf", 700u16)][..],
        ),
        (
            "Arial",
            &[("arial.ttf", 400), ("arialbd.ttf", 700)][..],
            &[("ariali.ttf", 400), ("arialbi.ttf", 700)][..],
        ),
        (
            "Times New Roman",
            &[("times.ttf", 400), ("timesbd.ttf", 700)][..],
            &[("timesi.ttf", 400), ("timesbi.ttf", 700)][..],
        ),
    ];
    for (family, files, italic_files) in standard {
        let weights: Vec<u16> = files
            .iter()
            .filter(|(f, _)| sys_fonts.join(f).is_file())
            .map(|(_, w)| *w)
            .collect();
        let italic_weights: Vec<u16> = italic_files
            .iter()
            .filter(|(f, _)| sys_fonts.join(f).is_file())
            .map(|(_, w)| *w)
            .collect();
        if !weights.is_empty() {
            let sample = "YuchiVers Aa 123";
            let preview = crate::server::typeset_export_routes::render_font_preview_b64(family, sample);
            entries.push(json!({
                "family": family,
                "weights": weights,
                "italicWeights": italic_weights,
                "status": "Available",
                "sample": sample,
                "preview": preview,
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
        let preview = if !weights.is_empty() {
            crate::server::typeset_export_routes::render_font_preview_b64(spec.family, spec.sample)
        } else {
            None
        };
        entries.push(json!({
            "family": spec.family,
            "weights": weights,
            "italicWeights": italic_weights,
            "status": status,
            "sample": spec.sample,
            "preview": preview,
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

pub(crate) fn load_yui_project_from_disk(path: &Path) -> Result<(Vec<PageRecord>, Option<String>), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("Gagal membuka proyek .yui: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("Arsip .yui tidak valid: {e}"))?;

    let manifest_str = {
        let mut mf = archive
            .by_name("manifest.json")
            .map_err(|_| "manifest.json tidak ditemukan di dalam paket .yui.".to_string())?;
        let mut s = String::new();
        std::io::Read::read_to_string(&mut mf, &mut s)
            .map_err(|e| format!("Gagal membaca manifest.json: {e}"))?;
        s
    };
    let manifest: Value =
        serde_json::from_str(&manifest_str).map_err(|e| format!("manifest.json rusak: {e}"))?;

    let read_zip_bytes = |arch: &mut zip::ZipArchive<std::fs::File>, name: &str| -> Option<Vec<u8>> {
        let mut entry = arch.by_name(name).ok()?;
        let mut buf = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut buf).ok()?;
        Some(buf)
    };

    let src_bytes = read_zip_bytes(&mut archive, "source.png")
        .or_else(|| read_zip_bytes(&mut archive, "original.png"))
        .ok_or_else(|| "source.png tidak ditemukan dalam paket .yui.".to_string())?;
    let source = image::load_from_memory(&src_bytes)
        .map_err(|e| format!("Gagal decode source.png: {e}"))?
        .to_rgb8();
    let working = read_zip_bytes(&mut archive, "clean.png")
        .or_else(|| read_zip_bytes(&mut archive, "working.png"))
        .and_then(|b| image::load_from_memory(&b).ok())
        .map(|i| i.to_rgb8())
        .filter(|w| w.dimensions() == source.dimensions())
        .unwrap_or_else(|| source.clone());
    let mask = read_zip_bytes(&mut archive, "mask.png")
        .and_then(|b| image::load_from_memory(&b).ok())
        .map(|i| i.to_luma8())
        .filter(|m| m.dimensions() == source.dimensions())
        .unwrap_or_else(|| image::GrayImage::new(source.width(), source.height()));

    let name = manifest
        .get("source")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(String::from)
        .or_else(|| path.file_name().and_then(|s| s.to_str()).map(String::from))
        .unwrap_or_else(|| "page.png".to_string());

    let mut page = PageRecord::from_rgb(name, source);
    if working.as_raw() != page.source.as_raw() {
        page.working = std::sync::Arc::new(working);
        page.thumbnail = crate::server::state::encode_thumbnail_data_url(&page.working);
    }
    page.mask = mask;
    page.saved_path = Some(path.to_string_lossy().to_string());

    if let Some(bubbles_val) = manifest.get("bubbles") {
        if let Ok(bubbles) = serde_json::from_value(bubbles_val.clone()) {
            page.bubbles = bubbles;
        }
    }
    if let Some(dlgs_val) = manifest.get("dialogues") {
        if let Ok(dlgs) = serde_json::from_value(dlgs_val.clone()) {
            page.dialogues = dlgs;
        }
    }
    if let Some(rg) = manifest.get("region_graph") {
        if let Some(trs) = rg.get("text_regions").or_else(|| rg.get("textRegions")) {
            if let Ok(regions) = serde_json::from_value(trs.clone()) {
                page.text_regions = regions;
            }
        }
        if let Some(ro) = rg.get("reading_order").or_else(|| rg.get("readingOrder")) {
            if let Ok(order) = serde_json::from_value(ro.clone()) {
                page.reading_order = order;
            }
        }
    }
    if let Some(comp_val) = manifest.get("composition") {
        if let Ok(comp) = serde_json::from_value(comp_val.clone()) {
            page.composition = comp;
        }
    }
    if let Some(runs_val) = manifest.get("detection_runs") {
        if let Ok(runs) = serde_json::from_value(runs_val.clone()) {
            page.detection_runs = runs;
        }
    }
    page.qa_approved = manifest
        .get("qaApproved")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if page.working.as_raw() != page.source.as_raw()
        || !page.bubbles.is_empty()
        || !page.dialogues.is_empty()
        || !page.text_regions.is_empty()
    {
        page.revision = 1;
    }
    page.dirty = false;

    let project_name = path.file_stem().and_then(|s| s.to_str()).map(String::from);
    Ok((vec![page], project_name))
}

fn is_yui_project_path(p: &Path) -> bool {
    matches!(
        p.extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "yui" | "yuchiclean" | "mangaclean"
    )
}

fn load_yuipack_from_disk(path: &Path) -> Result<(Vec<PageRecord>, Option<String>), String> {
    let file = std::fs::File::open(path)
        .map_err(|e| format!("Gagal membuka berkas .yuipack '{}': {e}", path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("Berkas .yuipack rusak atau bukan arsip ZIP valid: {e}"))?;

    let mut manifest_bytes = Vec::new();
    {
        let mut mf = archive
            .by_name("chapter.json")
            .map_err(|_| "Berkas .yuipack tidak memiliki chapter.json.".to_string())?;
        std::io::Read::read_to_end(&mut mf, &mut manifest_bytes)
            .map_err(|e| format!("Gagal membaca chapter.json: {e}"))?;
    }
    let manifest: Value = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| format!("chapter.json tidak valid: {e}"))?;
    let project_name = manifest
        .get("projectName")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| path.file_stem().and_then(|s| s.to_str()).map(String::from));

    let page_entries = manifest
        .get("pages")
        .and_then(Value::as_array)
        .ok_or_else(|| "Daftar halaman di chapter.json kosong atau tidak valid.".to_string())?;

    let mut pages = Vec::with_capacity(page_entries.len().min(MAX_ARCHIVE_PAGES));
    let tmp_dir = std::env::temp_dir().join(format!("yuchipack_open_{}", uuid::Uuid::new_v4().simple()));
    let _ = std::fs::create_dir_all(&tmp_dir);

    for (idx, item) in page_entries.iter().take(MAX_ARCHIVE_PAGES).enumerate() {
        let Some(yui_entry) = item.get("yuiFile").and_then(Value::as_str) else {
            continue;
        };
        let mut yui_bytes = Vec::new();
        {
            let mut zf = archive.by_name(yui_entry).map_err(|_| {
                format!("Halaman '{yui_entry}' tidak ditemukan di dalam .yuipack.")
            })?;
            std::io::Read::read_to_end(&mut zf, &mut yui_bytes)
                .map_err(|e| format!("Gagal mengekstrak '{yui_entry}': {e}"))?;
        }
        let tmp_yui = tmp_dir.join(format!("page_{idx:03}.yui"));
        std::fs::write(&tmp_yui, &yui_bytes)
            .map_err(|e| format!("Gagal menyiapkan halaman sementara: {e}"))?;
        let (mut restored, _) = load_yui_project_from_disk(&tmp_yui)?;
        if let Some(mut page) = restored.pop() {
            if let Some(orig_name) = item.get("name").and_then(Value::as_str) {
                if !orig_name.trim().is_empty() {
                    page.name = orig_name.to_string();
                }
            }
            page.dirty = false;
            pages.push(page);
        }
    }
    let _ = std::fs::remove_dir_all(&tmp_dir);

    if pages.is_empty() {
        return Err("Tidak ada halaman valid di dalam berkas .yuipack.".into());
    }
    Ok((pages, project_name))
}

fn load_pages_from_disk_path(path: &Path) -> Result<(Vec<PageRecord>, Option<String>), String> {
    if !path.exists() {
        return Err(format!("Path tidak ditemukan: {}", path.display()));
    }
    if path.is_dir() {
        let mut image_files: Vec<PathBuf> = Vec::new();
        let mut yui_by_stem: HashMap<String, PathBuf> = HashMap::new();
        for entry in std::fs::read_dir(path)
            .map_err(|e| format!("Gagal membaca folder: {e}"))?
            .flatten()
        {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            if is_image_path(&p) {
                image_files.push(p);
            } else if is_yui_project_path(&p) {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    let key = stem.to_ascii_lowercase();
                    // Prefer .yui over legacy extensions if both exist
                    let replace = !yui_by_stem.contains_key(&key)
                        || p.extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.eq_ignore_ascii_case("yui"))
                            .unwrap_or(false);
                    if replace {
                        yui_by_stem.insert(key, p);
                    }
                }
            }
        }

        let mut entries: Vec<(String, PathBuf, Option<PathBuf>)> = Vec::new();
        for img_path in &image_files {
            let fname = img_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            let fname_key = fname.to_ascii_lowercase();
            let stem_key = img_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            // Prefer exact `<filename>.yui` (e.g. `01.jpg.yui` when duplicate stems exist),
            // then fall back to `<stem>.yui` (`01.yui`).
            let sibling_yui = yui_by_stem
                .get(&fname_key)
                .or_else(|| yui_by_stem.get(&stem_key))
                .cloned();
            entries.push((fname, img_path.clone(), sibling_yui));
        }
        // Only load standalone `.yui` files when the folder contains NO raw image files
        // (prevents stray `.yui` files from unrelated chapters sneaking into an image chapter).
        if image_files.is_empty() {
            for (_, yui_path) in yui_by_stem {
                let fname = yui_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string();
                entries.push((fname, yui_path.clone(), Some(yui_path)));
            }
        }
        entries.sort_by(|a, b| natural_key(&a.0).cmp(&natural_key(&b.0)));

        if entries.is_empty() {
            return Err("Tidak ada gambar PNG/JPG/WebP atau berkas .yui ditemukan di dalam folder.".into());
        }
        let mut pages = Vec::with_capacity(entries.len().min(MAX_ARCHIVE_PAGES));
        for (_, img_or_yui, sibling_yui) in entries.into_iter().take(MAX_ARCHIVE_PAGES) {
            if let Some(ref yui_path) = sibling_yui {
                match load_yui_project_from_disk(yui_path) {
                    Ok((mut restored, _)) if !restored.is_empty() => {
                        pages.push(restored.remove(0));
                        continue;
                    }
                    Ok(_) | Err(_) if is_yui_project_path(&img_or_yui) => {
                        return Err(format!(
                            "Gagal membuka berkas proyek '{}'.",
                            yui_path.display()
                        ));
                    }
                    _ => {
                        // Fall back to raw image if sibling .yui is unreadable
                    }
                }
            }
            pages.push(decode_image_file(&img_or_yui)?);
        }
        let project_name = path.file_name().and_then(|s| s.to_str()).map(String::from);
        return Ok((pages, project_name));
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "yuipack" {
        return load_yuipack_from_disk(path);
    }
    if ext == "yui" || ext == "yuchiclean" || ext == "mangaclean" {
        return load_yui_project_from_disk(path);
    }
    if ext == "pdf" {
        return Err("Impor PDF langsung belum tersedia di mode offline Rust; ekstrak halaman ke PNG/JPG/CBZ terlebih dahulu.".into());
    }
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

fn dir_total_bytes(dir: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                total = total.saturating_add(dir_total_bytes(&p));
            } else if let Ok(meta) = entry.metadata() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// Prune old uploaded import batches in `recent_imports` (older than `max_age_days` or
/// oldest-first once total cache size exceeds `max_total_bytes`) so disk usage stays bounded.
pub(crate) fn cleanup_recent_imports_dir(
    root: &Path,
    max_age_days: u64,
    max_total_bytes: u64,
) -> (usize, u64) {
    if !root.is_dir() {
        return (0, 0);
    }
    let now = std::time::SystemTime::now();
    let max_age = std::time::Duration::from_secs(max_age_days.saturating_mul(86_400));
    let mut batches: Vec<(PathBuf, std::time::SystemTime, u64)> = Vec::new();
    let mut removed_count = 0usize;
    let mut removed_bytes = 0u64;

    if let Ok(rd) = std::fs::read_dir(root) {
        for entry in rd.flatten() {
            let p = entry.path();
            let modified = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(now);
            let bytes = if p.is_dir() {
                dir_total_bytes(&p)
            } else {
                entry.metadata().map(|m| m.len()).unwrap_or(0)
            };
            let expired = max_age_days > 0
                && now.duration_since(modified).map(|age| age > max_age).unwrap_or(false);
            if expired {
                let ok = if p.is_dir() {
                    std::fs::remove_dir_all(&p).is_ok()
                } else {
                    std::fs::remove_file(&p).is_ok()
                };
                if ok {
                    removed_count += 1;
                    removed_bytes = removed_bytes.saturating_add(bytes);
                }
            } else {
                batches.push((p, modified, bytes));
            }
        }
    }

    let mut total_bytes: u64 = batches.iter().map(|(_, _, b)| *b).sum();
    if total_bytes > max_total_bytes {
        // Oldest first
        batches.sort_by_key(|(_, modified, _)| *modified);
        for (p, _, bytes) in batches {
            if total_bytes <= max_total_bytes {
                break;
            }
            let ok = if p.is_dir() {
                std::fs::remove_dir_all(&p).is_ok()
            } else {
                std::fs::remove_file(&p).is_ok()
            };
            if ok {
                removed_count += 1;
                removed_bytes = removed_bytes.saturating_add(bytes);
                total_bytes = total_bytes.saturating_sub(bytes);
            }
        }
    }

    (removed_count, removed_bytes)
}

pub(crate) fn cleanup_default_recent_imports_cache() -> (usize, u64) {
    let root = crate::backend::writable_data_dir().join("recent_imports");
    cleanup_recent_imports_dir(&root, 30, 512 * 1024 * 1024)
}

fn dir_entry_count(dir: &Path) -> usize {
    if !dir.is_dir() {
        return 0;
    }
    std::fs::read_dir(dir)
        .map(|rd| rd.flatten().count())
        .unwrap_or(0)
}

pub(crate) async fn system_cache_info(
    State(st): State<ServerState>,
    headers: HeaderMap,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let data_root = crate::backend::writable_data_dir();
    let recent_dir = data_root.join("recent_imports");
    let autosave_dir = data_root.join("autosave");
    let recent_bytes = dir_total_bytes(&recent_dir);
    let recent_entries = dir_entry_count(&recent_dir);
    let autosave_bytes = dir_total_bytes(&autosave_dir);
    let autosave_entries = dir_entry_count(&autosave_dir);
    Json(json!({
        "recentImportsBytes": recent_bytes,
        "recentImportsCount": recent_entries,
        "autosaveBytes": autosave_bytes,
        "autosaveCount": autosave_entries,
        "totalBytes": recent_bytes.saturating_add(autosave_bytes),
        "cacheDir": data_root.to_string_lossy()
    }))
    .into_response()
}

pub(crate) async fn system_cache_clear(
    State(st): State<ServerState>,
    headers: HeaderMap,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let (active_saved_path, any_dirty) = {
        let guard = st.store.read().unwrap();
        let sp = guard
            .chapter
            .as_ref()
            .and_then(|c| c.saved_path.clone())
            .map(PathBuf::from);
        let dirty = guard
            .chapter
            .as_ref()
            .map(|c| c.any_dirty())
            .unwrap_or(false);
        (sp, dirty)
    };

    let data_root = crate::backend::writable_data_dir();
    let recent_dir = data_root.join("recent_imports");
    let autosave_dir = data_root.join("autosave");

    let mut freed_bytes = 0u64;
    let mut removed_entries = 0usize;

    if recent_dir.is_dir() {
        if let Ok(rd) = std::fs::read_dir(&recent_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if let Some(ref active) = active_saved_path {
                    if active == &p || active.starts_with(&p) {
                        continue;
                    }
                }
                let bytes = if p.is_dir() {
                    dir_total_bytes(&p)
                } else {
                    entry.metadata().map(|m| m.len()).unwrap_or(0)
                };
                let ok = if p.is_dir() {
                    std::fs::remove_dir_all(&p).is_ok()
                } else {
                    std::fs::remove_file(&p).is_ok()
                };
                if ok {
                    freed_bytes = freed_bytes.saturating_add(bytes);
                    removed_entries += 1;
                }
            }
        }
    }

    if !any_dirty && autosave_dir.is_dir() {
        let bytes = dir_total_bytes(&autosave_dir);
        if std::fs::remove_dir_all(&autosave_dir).is_ok() {
            freed_bytes = freed_bytes.saturating_add(bytes);
            removed_entries += 1;
        }
    }

    let recent_bytes = dir_total_bytes(&recent_dir);
    let autosave_bytes = dir_total_bytes(&autosave_dir);
    Json(json!({
        "ok": true,
        "freedBytes": freed_bytes,
        "removedEntries": removed_entries,
        "recentImportsBytes": recent_bytes,
        "autosaveBytes": autosave_bytes,
        "totalBytes": recent_bytes.saturating_add(autosave_bytes)
    }))
    .into_response()
}

pub(crate) fn autosave_latest_dir() -> PathBuf {
    crate::backend::writable_data_dir()
        .join("autosave")
        .join("latest")
}

pub(crate) fn clear_autosave_snapshot_dir() {
    let dir = autosave_latest_dir();
    if dir.exists() {
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Only clear `autosave/latest` when the permanently saved chapter matches the autosaved
/// session (prevents saving a different chapter from wiping an unrelated crash-recovery snapshot).
pub(crate) fn clear_autosave_snapshot_if_matching(
    source_path: Option<&str>,
    project_name: Option<&str>,
) {
    let dir = autosave_latest_dir();
    let meta_path = dir.join("meta.json");
    let Ok(bytes) = std::fs::read(&meta_path) else {
        return;
    };
    let Ok(meta) = serde_json::from_slice::<Value>(&bytes) else {
        return;
    };
    let meta_sp = meta.get("sourcePath").and_then(Value::as_str);
    let meta_pn = meta.get("projectName").and_then(Value::as_str);
    let matches_path = match (meta_sp, source_path) {
        (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => {
            let na = a.replace('\\', "/").trim_end_matches('/').to_ascii_lowercase();
            let nb = b.replace('\\', "/").trim_end_matches('/').to_ascii_lowercase();
            na == nb
                || nb.starts_with(&format!("{na}/"))
                || na.starts_with(&format!("{nb}/"))
        }
        _ => false,
    };
    let matches_name = match (meta_pn, project_name) {
        (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => a.eq_ignore_ascii_case(b),
        _ => false,
    };
    if matches_path || (meta_sp.is_none() && matches_name) {
        clear_autosave_snapshot_dir();
    }
}

pub(crate) async fn autosave_snapshot(
    State(st): State<ServerState>,
    headers: HeaderMap,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }

    struct SnapshotPageItem {
        page_index: usize,
        name: String,
        yui_file: String,
        yui_bytes: Vec<u8>,
    }

    let payload = {
        let guard = st.store.read().unwrap();
        let Some(ref ch) = guard.chapter else {
            return Json(json!({ "ok": true, "saved": false })).into_response();
        };
        if !ch.any_dirty() {
            return Json(json!({ "ok": true, "saved": false })).into_response();
        }
        let active_name = ch
            .active_page()
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let project_name = ch
            .project_name
            .clone()
            .unwrap_or_else(|| active_name.clone());
        let source_path = ch.saved_path.clone();
        let total_pages = ch.page_order.len();
        let mut items = Vec::new();
        for (idx, pid) in ch.page_order.iter().enumerate() {
            let Some(page) = ch.pages.get(pid) else {
                continue;
            };
            if !page.dirty && pid != &ch.active_page_id {
                continue;
            }
            match crate::server::typeset_export_routes::build_yui_package_bytes(page) {
                Ok(bytes) => {
                    items.push(SnapshotPageItem {
                        page_index: idx,
                        name: page.name.clone(),
                        yui_file: format!("page_{idx:03}.yui"),
                        yui_bytes: bytes,
                    });
                }
                Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
            }
        }
        (project_name, source_path, active_name, total_pages, items)
    };

    let (project_name, source_path, active_name, total_pages, items) = payload;
    let saved_at_ms = crate::server::state::now_epoch_ms();
    let count = items.len();

    let write_res = tokio::task::spawn_blocking(move || -> Result<(), String> {
        let dir = autosave_latest_dir();
        let staging = dir.with_file_name(format!("staging_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&staging)
            .map_err(|e| format!("Gagal membuat folder autosave: {e}"))?;
        let mut saved_meta = Vec::with_capacity(items.len());
        for item in &items {
            std::fs::write(staging.join(&item.yui_file), &item.yui_bytes)
                .map_err(|e| format!("Gagal menulis autosave '{}': {e}", item.yui_file))?;
            saved_meta.push(json!({
                "pageIndex": item.page_index,
                "name": item.name,
                "yuiFile": item.yui_file
            }));
        }
        let meta = json!({
            "projectName": project_name,
            "sourcePath": source_path,
            "activePageName": active_name,
            "totalPages": total_pages,
            "savedAtMs": saved_at_ms,
            "savedPages": saved_meta
        });
        let meta_bytes = serde_json::to_vec_pretty(&meta).unwrap_or_default();
        std::fs::write(staging.join("meta.json"), &meta_bytes)
            .map_err(|e| format!("Gagal menulis metadata autosave: {e}"))?;
        if dir.exists() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        std::fs::rename(&staging, &dir)
            .map_err(|e| format!("Gagal memfinalisasi autosave: {e}"))?;
        Ok(())
    })
    .await;

    match write_res {
        Ok(Ok(())) => Json(json!({
            "ok": true,
            "saved": true,
            "savedPages": count,
            "savedAtMs": saved_at_ms
        }))
        .into_response(),
        Ok(Err(msg)) => api_error(StatusCode::INTERNAL_SERVER_ERROR, msg),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Autosave worker failed: {e}")),
    }
}

pub(crate) async fn autosave_status(
    State(st): State<ServerState>,
    headers: HeaderMap,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let dir = autosave_latest_dir();
    let meta_path = dir.join("meta.json");
    if !meta_path.is_file() {
        return Json(json!({ "available": false })).into_response();
    }
    let Ok(bytes) = std::fs::read(&meta_path) else {
        return Json(json!({ "available": false })).into_response();
    };
    let Ok(meta) = serde_json::from_slice::<Value>(&bytes) else {
        return Json(json!({ "available": false })).into_response();
    };
    let saved_pages = meta
        .get("savedPages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let has_valid_yui = saved_pages.iter().any(|entry| {
        entry
            .get("yuiFile")
            .and_then(Value::as_str)
            .map(|f| dir.join(f).is_file())
            .unwrap_or(false)
    });
    if !has_valid_yui {
        return Json(json!({ "available": false })).into_response();
    }
    Json(json!({
        "available": true,
        "projectName": meta.get("projectName").and_then(Value::as_str).unwrap_or("Sesi sebelumnya"),
        "sourcePath": meta.get("sourcePath").and_then(Value::as_str),
        "activePageName": meta.get("activePageName").and_then(Value::as_str),
        "totalPages": meta.get("totalPages").and_then(Value::as_u64).unwrap_or(saved_pages.len() as u64),
        "savedPagesCount": saved_pages.len(),
        "savedAtMs": meta.get("savedAtMs").and_then(Value::as_u64).unwrap_or(0)
    }))
    .into_response()
}

pub(crate) async fn autosave_restore(
    State(st): State<ServerState>,
    headers: HeaderMap,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let restored = tokio::task::spawn_blocking(move || -> Result<(Vec<PageRecord>, Option<String>, Option<String>, Option<String>), String> {
        let dir = autosave_latest_dir();
        let meta_bytes = std::fs::read(dir.join("meta.json"))
            .map_err(|_| "Tidak ada snapshot autosave untuk dipulihkan.".to_string())?;
        let meta: Value = serde_json::from_slice(&meta_bytes)
            .map_err(|e| format!("Metadata autosave rusak: {e}"))?;
        let project_name = meta.get("projectName").and_then(Value::as_str).map(String::from);
        let source_path = meta.get("sourcePath").and_then(Value::as_str).map(String::from);
        let active_name = meta.get("activePageName").and_then(Value::as_str).map(String::from);
        let saved_entries = meta
            .get("savedPages")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        let mut base_pages: Vec<PageRecord> = if let Some(ref sp) = source_path {
            let p = Path::new(sp);
            if p.exists() {
                load_pages_from_disk_path(p).map(|(pages, _)| pages).unwrap_or_default()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        for entry in &saved_entries {
            let Some(yui_file) = entry.get("yuiFile").and_then(Value::as_str) else {
                continue;
            };
            let yui_path = dir.join(yui_file);
            let Ok((mut loaded, _)) = load_yui_project_from_disk(&yui_path) else {
                continue;
            };
            let Some(mut page) = loaded.pop() else {
                continue;
            };
            page.saved_path = None;
            page.dirty = true;
            let idx_opt = entry.get("pageIndex").and_then(Value::as_u64).map(|v| v as usize);
            let name_opt = entry.get("name").and_then(Value::as_str);
            if let Some(target_idx) = idx_opt.filter(|&i| i < base_pages.len()) {
                let prev_saved = base_pages[target_idx].saved_path.clone();
                page.saved_path = prev_saved;
                base_pages[target_idx] = page;
            } else if let Some(target_name) = name_opt {
                if let Some(slot) = base_pages.iter_mut().find(|p| p.name == target_name) {
                    page.saved_path = slot.saved_path.clone();
                    *slot = page;
                } else {
                    base_pages.push(page);
                }
            } else {
                base_pages.push(page);
            }
        }

        if base_pages.is_empty() {
            return Err("Snapshot autosave kosong atau tidak dapat dibaca.".into());
        }
        Ok((base_pages, project_name, source_path, active_name))
    })
    .await;

    let (pages, project_name, source_path, active_name) = match restored {
        Ok(Ok(res)) => res,
        Ok(Err(msg)) => return api_error(StatusCode::BAD_REQUEST, msg),
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Restore worker failed: {e}")),
    };

    let mut session = ChapterSession::from_pages(pages, project_name, source_path.clone());
    if let (Some(ref mut ch), Some(ref act_name)) = (&mut session, &active_name) {
        if let Some(found_id) = ch
            .page_order
            .iter()
            .find(|pid| ch.pages.get(*pid).map(|p| &p.name == act_name).unwrap_or(false))
            .cloned()
        {
            ch.active_page_id = found_id;
        }
    }
    {
        let mut guard = st.store.write().unwrap();
        guard.chapter = session;
        guard.preview = None;
        if let Some(ref sp) = source_path {
            let p = Path::new(sp);
            guard.last_open_dir = if p.is_dir() {
                Some(p.to_path_buf())
            } else {
                p.parent().map(Path::to_path_buf)
            };
        }
    }
    Json(st.public_state(false, true, true)).into_response()
}

pub(crate) async fn autosave_clear(
    State(st): State<ServerState>,
    headers: HeaderMap,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    clear_autosave_snapshot_dir();
    Json(json!({ "ok": true })).into_response()
}

fn sanitize_upload_filename(raw: &str, fallback: &str) -> String {
    let base = Path::new(raw)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(fallback);
    let cleaned: String = base
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

fn persist_uploaded_batch(files: &[(String, Vec<u8>)]) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let batch_id = uuid::Uuid::new_v4().simple().to_string();
    let batch_dir = crate::backend::writable_data_dir()
        .join("recent_imports")
        .join(&batch_id[..12]);
    std::fs::create_dir_all(&batch_dir)
        .map_err(|e| format!("Gagal membuat folder cache impor: {e}"))?;
    let mut written = Vec::with_capacity(files.len());
    for (idx, (raw_name, bytes)) in files.iter().enumerate() {
        let mut safe_name = sanitize_upload_filename(raw_name, &format!("page_{:03}.png", idx + 1));
        let mut target = batch_dir.join(&safe_name);
        if target.exists() {
            let stem = Path::new(&safe_name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("page");
            let ext = Path::new(&safe_name)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("png");
            safe_name = format!("{stem}_{}.{ext}", idx + 1);
            target = batch_dir.join(&safe_name);
        }
        std::fs::write(&target, bytes)
            .map_err(|e| format!("Gagal menyimpan berkas impor '{safe_name}': {e}"))?;
        written.push(target);
    }
    let session_path = if written.len() == 1 {
        written[0].clone()
    } else {
        batch_dir
    };
    Ok((session_path, written))
}

#[derive(Deserialize)]
pub(crate) struct OpenPathPayload {
    #[serde(default)]
    path: String,
    #[serde(default)]
    paths: Vec<String>,
    #[serde(default)]
    append: bool,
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
    if !payload.append {
        let guard = st.store.read().unwrap();
        if !payload.discard && guard.chapter.as_ref().map(|c| c.any_dirty()).unwrap_or(false) {
            return api_error(
                StatusCode::CONFLICT,
                "Perubahan belum disimpan. Konfirmasi sebelum membuka berkas lain.",
            );
        }
    }
    let mut targets: Vec<PathBuf> = payload
        .paths
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect();
    if targets.is_empty() && !payload.path.trim().is_empty() {
        targets.push(PathBuf::from(payload.path.trim()));
    }
    if targets.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "Path berkas atau folder kosong.");
    }

    let targets_for_worker = targets.clone();
    let loaded = tokio::task::spawn_blocking(move || -> Result<(Vec<PageRecord>, Option<String>), String> {
        if targets_for_worker.len() == 1 {
            return load_pages_from_disk_path(&targets_for_worker[0]);
        }
        let mut sorted = targets_for_worker;
        sorted.sort_by(|a, b| {
            let an = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let bn = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
            natural_key(an).cmp(&natural_key(bn))
        });
        let mut all_pages = Vec::new();
        let mut first_project_name: Option<String> = None;
        for t in &sorted {
            let (mut sub_pages, proj_name) = load_pages_from_disk_path(t)?;
            if first_project_name.is_none() {
                first_project_name = proj_name;
            }
            all_pages.append(&mut sub_pages);
            if all_pages.len() >= MAX_ARCHIVE_PAGES {
                all_pages.truncate(MAX_ARCHIVE_PAGES);
                break;
            }
        }
        let parent_name = sorted
            .first()
            .and_then(|p| p.parent())
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .map(String::from);
        Ok((all_pages, parent_name.or(first_project_name)))
    })
    .await;

    let (pages, project_name) = match loaded {
        Ok(Ok(res)) => res,
        Ok(Err(msg)) => return api_error(StatusCode::BAD_REQUEST, msg),
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Open worker failed: {e}")),
    };

    let primary_saved_path = if targets.len() == 1 {
        Some(targets[0].to_string_lossy().to_string())
    } else {
        targets
            .first()
            .and_then(|p| p.parent())
            .map(|p| p.to_string_lossy().to_string())
    };

    {
        let mut guard = st.store.write().unwrap();
        guard.preview = None;
        if payload.append {
            if let Some(ref mut ch) = guard.chapter {
                for p in pages {
                    ch.page_order.push(p.id.clone());
                    ch.pages.insert(p.id.clone(), p);
                }
            } else {
                guard.chapter = ChapterSession::from_pages(pages, project_name, primary_saved_path);
            }
        } else {
            guard.chapter = ChapterSession::from_pages(pages, project_name, primary_saved_path);
        }
        if let Some(first) = targets.first() {
            guard.last_open_dir = if first.is_dir() {
                Some(first.clone())
            } else {
                first.parent().map(Path::to_path_buf)
            };
        }
    }
    crate::ai::yolo26::spawn_warmup_if_needed();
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

    let decoded = tokio::task::spawn_blocking(move || -> Result<(Vec<PageRecord>, Option<String>, Option<String>), String> {
        let ext = Path::new(&filename)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "pdf" {
            return Err("Impor PDF langsung belum tersedia di mode offline Rust; ekstrak halaman ke PNG/JPG/CBZ terlebih dahulu.".into());
        }
        let (persisted_path, _) = persist_uploaded_batch(&[(filename.clone(), bytes)])?;
        let (pages, _) = load_pages_from_disk_path(&persisted_path)?;
        let proj = Path::new(&filename)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(String::from);
        Ok((pages, proj, Some(persisted_path.to_string_lossy().to_string())))
    })
    .await;

    let (pages, project_name, persisted_path) = match decoded {
        Ok(Ok(res)) => res,
        Ok(Err(msg)) => return api_error(StatusCode::BAD_REQUEST, msg),
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Upload worker failed: {e}")),
    };
    let session = ChapterSession::from_pages(pages, project_name, persisted_path);
    {
        let mut guard = st.store.write().unwrap();
        guard.chapter = session;
        guard.preview = None;
    }
    crate::ai::yolo26::spawn_warmup_if_needed();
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
    let should_persist = !q.append;

    let decoded = tokio::task::spawn_blocking(move || -> Result<(Vec<PageRecord>, Option<String>), String> {
        if should_persist {
            for (name, _) in &raw_files {
                let ext = Path::new(name)
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if ext == "pdf" {
                    return Err("Impor PDF langsung belum tersedia di mode offline Rust; ekstrak halaman ke PNG/JPG/CBZ terlebih dahulu.".into());
                }
            }
            let (session_path, written_paths) = persist_uploaded_batch(&raw_files)?;
            let mut pages = Vec::with_capacity(written_paths.len());
            for wp in &written_paths {
                let (mut sub_pages, _) = load_pages_from_disk_path(wp)?;
                pages.append(&mut sub_pages);
            }
            return Ok((pages, Some(session_path.to_string_lossy().to_string())));
        }

        let mut pages = Vec::with_capacity(raw_files.len());
        for (name, bytes) in raw_files {
            let ext = Path::new(&name)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "cbz" || ext == "zip" || ext == "yui" || ext == "yuchiclean" || ext == "mangaclean" {
                let tmp = std::env::temp_dir().join(format!("yuchi_imp_{}.{ext}", uuid::Uuid::new_v4()));
                std::fs::write(&tmp, &bytes).map_err(|e| format!("Gagal menulis temp '{name}': {e}"))?;
                let loaded = load_pages_from_disk_path(&tmp);
                let _ = std::fs::remove_file(&tmp);
                let (mut sub_pages, _) = loaded?;
                pages.append(&mut sub_pages);
                continue;
            }
            if ext == "pdf" {
                return Err("Impor PDF langsung belum tersedia di mode offline Rust; ekstrak halaman ke PNG/JPG/CBZ terlebih dahulu.".into());
            }
            let img = image::load_from_memory(&bytes)
                .map_err(|e| format!("Gagal decode '{name}': {e}"))?
                .to_rgb8();
            pages.push(PageRecord::from_rgb(name, img));
        }
        Ok((pages, None))
    })
    .await;

    let (pages, persisted_path) = match decoded {
        Ok(Ok(p)) => p,
        Ok(Err(msg)) => return api_error(StatusCode::BAD_REQUEST, msg),
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("Import worker failed: {e}")),
    };

    {
        let mut guard = st.store.write().unwrap();
        guard.preview = None;
        if q.append {
            if let Some(ref mut ch) = guard.chapter {
                for p in pages {
                    ch.page_order.push(p.id.clone());
                    ch.pages.insert(p.id.clone(), p);
                }
            } else {
                guard.chapter = ChapterSession::from_pages(pages, None, persisted_path);
            }
        } else {
            guard.chapter = ChapterSession::from_pages(pages, None, persisted_path);
        }
    }
    crate::ai::yolo26::spawn_warmup_if_needed();
    Json(st.public_state(false, true, true)).into_response()
}

#[derive(Deserialize)]
pub(crate) struct ImageQuery {
    fmt: Option<String>,
    max: Option<u32>,
}

pub(crate) fn apply_page_composition_rgb(page: &PageRecord) -> image::RgbImage {
    let comp = &page.composition;
    let (w, h) = page.source.dimensions();
    if comp.artwork == "hidden" {
        return image::RgbImage::from_pixel(w, h, image::Rgb([255, 255, 255]));
    }
    let base: &image::RgbImage = if comp.artwork == "original" {
        &page.source
    } else {
        &page.working
    };
    let b = comp.brightness.clamp(-100.0, 100.0);
    let c = comp.contrast.clamp(-100.0, 100.0);
    if b.abs() < 0.01 && c.abs() < 0.01 {
        return base.clone();
    }
    let factor = (259.0 * (c * 2.55 + 255.0)) / (255.0 * (259.0 - c * 2.55)).max(1.0);
    let shift = b * 2.55;
    let mut lut = [0u8; 256];
    for (i, slot) in lut.iter_mut().enumerate() {
        let v = factor * (i as f32 - 128.0) + 128.0 + shift;
        *slot = v.round().clamp(0.0, 255.0) as u8;
    }
    let mut out = base.clone();
    for px in out.as_mut().iter_mut() {
        *px = lut[*px as usize];
    }
    out
}

fn encode_page_image(
    page: &PageRecord,
    kind: &str,
    fmt: Option<&str>,
    max_dim: Option<u32>,
) -> Result<(Vec<u8>, &'static str), Response> {
    if kind == "mask" {
        let (w, h) = page.source.dimensions();
        let mut combined = page.mask.clone();
        if combined.dimensions() != (w, h) {
            combined = image::GrayImage::new(w, h);
        }
        if crate::server::clean_routes::count_nonzero(&combined) == 0 {
            let rects: Vec<[i32; 4]> = if !page.bubbles.is_empty() {
                page.bubbles
                    .iter()
                    .filter(|b| !b.excluded.unwrap_or(false))
                    .map(|b| b.rect)
                    .collect()
            } else {
                page.text_regions.iter().map(|r| r.rect).collect()
            };
            for rect in rects {
                let (m, _safe) = crate::server::clean_routes::build_rect_text_mask(&page.source, rect);
                for (dst, &src) in combined.as_mut().iter_mut().zip(m.as_raw().iter()) {
                    if src > 0 {
                        *dst = 255;
                    }
                }
            }
        }
        let mut out = Vec::new();
        let enc = PngEncoder::new(&mut out);
        enc.write_image(combined.as_raw(), w, h, ColorType::L8.into())
            .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("PNG encode failed: {e}")))?;
        return Ok((out, "image/png"));
    }

    let owned_rgb;
    let rgb: &image::RgbImage = match kind {
        "original" => &page.source,
        "working" => {
            owned_rgb = apply_page_composition_rgb(page);
            &owned_rgb
        }
        "final" | "composite" => {
            owned_rgb = crate::server::typeset_export_routes::render_page_final_rgb(page);
            &owned_rgb
        }
        _ => return Err(api_error(StatusCode::BAD_REQUEST, format!("Unknown image kind: {kind}"))),
    };

    let resized_rgb;
    let out_rgb = if let Some(limit) = max_dim.filter(|&m| m >= 120) {
        let (w, h) = rgb.dimensions();
        let longest = w.max(h).max(1);
        if longest > limit {
            let scale = limit as f32 / longest as f32;
            let nw = ((w as f32 * scale).round() as u32).max(1);
            let nh = ((h as f32 * scale).round() as u32).max(1);
            resized_rgb = image::imageops::resize(rgb, nw, nh, image::imageops::FilterType::Lanczos3);
            &resized_rgb
        } else {
            rgb
        }
    } else {
        rgb
    };

    if fmt == Some("jpeg") || fmt == Some("jpg") {
        let mut buf = Cursor::new(Vec::new());
        let mut enc = JpegEncoder::new_with_quality(&mut buf, 90);
        enc.encode_image(out_rgb)
            .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("JPEG encode failed: {e}")))?;
        Ok((buf.into_inner(), "image/jpeg"))
    } else {
        let (w, h) = out_rgb.dimensions();
        let mut out = Vec::new();
        let enc = PngEncoder::new(&mut out);
        enc.write_image(out_rgb.as_raw(), w, h, ColorType::Rgb8.into())
            .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("PNG encode failed: {e}")))?;
        Ok((out, "image/png"))
    }
}

async fn serve_page_image_fast(
    st: &ServerState,
    page_id_opt: Option<&str>,
    kind: &str,
    fmt: Option<&str>,
    max_dim: Option<u32>,
) -> Result<(Vec<u8>, &'static str), Response> {
    let want_jpeg = matches!(fmt, Some("jpeg") | Some("jpg"));
    if want_jpeg && max_dim.is_none() && (kind == "original" || kind == "working") {
        // Fast path: check in-memory JPEG cache under brief read lock
        let miss_payload = {
            let guard = st.store.read().unwrap();
            let page = match page_id_opt {
                Some(pid) => guard.chapter.as_ref().and_then(|c| c.pages.get(pid)),
                None => guard.chapter.as_ref().and_then(|c| c.active_page()),
            };
            let Some(page) = page else {
                return Err(api_error(
                    StatusCode::NOT_FOUND,
                    if page_id_opt.is_some() { "Halaman tidak ditemukan." } else { "Tidak ada halaman aktif." },
                ));
            };
            if kind == "original" || page.uses_source_as_working() {
                if let Some(cached) = page.get_cached_source_jpeg() {
                    return Ok(((*cached).clone(), "image/jpeg"));
                }
                let ptr = page.source.as_raw().as_ptr() as usize;
                let (w, h) = page.source.dimensions();
                (page.id.clone(), true, 0u64, ptr, w, h, 0u64, std::sync::Arc::clone(&page.source))
            } else {
                if let Some(cached) = page.get_cached_working_jpeg() {
                    return Ok(((*cached).clone(), "image/jpeg"));
                }
                let rev = page.revision;
                let ptr = page.working.as_raw().as_ptr() as usize;
                let (w, h) = page.working.dimensions();
                let ckey = crate::server::state::composition_visual_key(&page.composition);
                let img = if page.composition.artwork == "working"
                    && page.composition.brightness.abs() < 0.01
                    && page.composition.contrast.abs() < 0.01
                {
                    std::sync::Arc::clone(&page.working)
                } else {
                    std::sync::Arc::new(apply_page_composition_rgb(page))
                };
                (page.id.clone(), false, rev, ptr, w, h, ckey, img)
            }
        };

        // Encode JPEG off the async runtime & WITHOUT holding st.store lock!
        let (pid, is_source_slot, rev, ptr, w, h, ckey, img) = miss_payload;
        let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
            let mut buf = Cursor::new(Vec::with_capacity(256 * 1024));
            let mut enc = JpegEncoder::new_with_quality(&mut buf, 90);
            enc.encode_image(&*img)
                .map_err(|e| format!("JPEG encode failed: {e}"))?;
            Ok(buf.into_inner())
        })
        .await
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("JPEG worker failed: {e}")))?
        .map_err(|e| api_error(StatusCode::INTERNAL_SERVER_ERROR, e))?;

        let arc_bytes = std::sync::Arc::new(bytes.clone());
        if let Ok(guard) = st.store.read() {
            if let Some(page) = guard.chapter.as_ref().and_then(|c| c.pages.get(&pid)) {
                if is_source_slot {
                    page.store_cached_source_jpeg(ptr, w, h, arc_bytes);
                } else {
                    page.store_cached_working_jpeg(rev, ptr, ckey, arc_bytes);
                }
            }
        }
        return Ok((bytes, "image/jpeg"));
    }

    // Standard path (mask / PNG / resized / final composite)
    let guard = st.store.read().unwrap();
    let page = match page_id_opt {
        Some(pid) => guard.chapter.as_ref().and_then(|c| c.pages.get(pid)),
        None => guard.chapter.as_ref().and_then(|c| c.active_page()),
    };
    let Some(page) = page else {
        return Err(api_error(
            StatusCode::NOT_FOUND,
            if page_id_opt.is_some() { "Halaman tidak ditemukan." } else { "Tidak ada halaman aktif." },
        ));
    };
    encode_page_image(page, kind, fmt, max_dim)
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
    if kind == "preview" || kind == "preview-overlay" {
        let guard = st.store.read().unwrap();
        if let Some(ref prev) = guard.preview {
            let (w, h) = prev.mask.dimensions();
            let mut out = Vec::new();
            let enc = PngEncoder::new(&mut out);
            let ok = if kind == "preview-overlay" {
                let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
                for (i, &v) in prev.mask.as_raw().iter().enumerate() {
                    if v > 0 {
                        let off = i * 4;
                        rgba[off] = 102;
                        rgba[off + 1] = 208;
                        rgba[off + 2] = 151;
                        rgba[off + 3] = 175;
                    }
                }
                enc.write_image(&rgba, w, h, ColorType::Rgba8.into()).is_ok()
            } else {
                enc.write_image(prev.mask.as_raw(), w, h, ColorType::L8.into()).is_ok()
            };
            if ok {
                return (
                    [
                        (header::CONTENT_TYPE, "image/png"),
                        (header::CACHE_CONTROL, "no-store, no-cache, must-revalidate"),
                        (header::PRAGMA, "no-cache"),
                    ],
                    out,
                )
                    .into_response();
            }
        }
        return api_error(StatusCode::NOT_FOUND, "Tidak ada preview mask aktif.");
    }
    match serve_page_image_fast(&st, None, &kind, q.fmt.as_deref(), q.max).await {
        Ok((bytes, mime)) => (
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "no-store, no-cache, must-revalidate"),
                (header::PRAGMA, "no-cache"),
            ],
            bytes,
        )
            .into_response(),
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
    match serve_page_image_fast(&st, Some(&page_id), &kind, q.fmt.as_deref(), q.max).await {
        Ok((bytes, mime)) => (
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "no-store, no-cache, must-revalidate"),
                (header::PRAGMA, "no-cache"),
            ],
            bytes,
        )
            .into_response(),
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
    omit_thumbnails: Option<String>,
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
        guard.preview = None;
    }
    let omit = matches!(q.omit_thumbnails.as_deref(), Some("1") | Some("true") | Some("yes"));
    Json(st.public_state(omit, true, true)).into_response()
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
        let Some(ref mut ch) = guard.chapter else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada chapter aktif.");
        };
        if !ch.pages.contains_key(&page_id) {
            return api_error(StatusCode::NOT_FOUND, "Halaman tidak ditemukan.");
        }
        if ch.page_order.len() <= 1 {
            return api_error(StatusCode::CONFLICT, "Minimal harus ada 1 halaman tersisa.");
        }
        ch.pages.remove(&page_id);
        ch.page_order.retain(|id| id != &page_id);
        if ch.active_page_id == page_id {
            ch.active_page_id = ch.page_order[0].clone();
        }
        guard.preview = None;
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
        let Some(ref mut ch) = guard.chapter else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada chapter aktif.");
        };
        let remaining = ch
            .page_order
            .iter()
            .filter(|id| !payload.ids.contains(id))
            .count();
        if remaining < 1 {
            return api_error(StatusCode::CONFLICT, "Minimal harus ada 1 halaman tersisa.");
        }
        for id in &payload.ids {
            ch.pages.remove(id);
        }
        ch.page_order.retain(|id| !payload.ids.contains(id));
        if !ch.pages.contains_key(&ch.active_page_id) {
            ch.active_page_id = ch.page_order[0].clone();
        }
        guard.preview = None;
    }
    Json(st.public_state(false, true, true)).into_response()
}

pub(crate) async fn undo_action(State(st): State<ServerState>, headers: HeaderMap) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let (changed, source_changed) = {
        let mut guard = st.store.write().unwrap();
        guard.preview = None;
        guard
            .chapter
            .as_mut()
            .and_then(|c| c.active_page_mut())
            .map(|p| p.undo())
            .unwrap_or((false, false))
    };
    Json(st.public_state(false, changed, source_changed)).into_response()
}

pub(crate) async fn redo_action(State(st): State<ServerState>, headers: HeaderMap) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let (changed, source_changed) = {
        let mut guard = st.store.write().unwrap();
        guard.preview = None;
        guard
            .chapter
            .as_mut()
            .and_then(|c| c.active_page_mut())
            .map(|p| p.redo())
            .unwrap_or((false, false))
    };
    Json(st.public_state(false, changed, source_changed)).into_response()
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
    let raw_folder = PathBuf::from(payload.folder_path.trim());
    let folder = if raw_folder.is_dir() {
        raw_folder
    } else {
        let fb = crate::backend::writable_data_dir().join("outputs/projects");
        let _ = std::fs::create_dir_all(&fb);
        fb
    };
    let target = folder.join("project.yui.json");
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
            .unwrap_or_else(|| crate::backend::writable_data_dir().join("outputs/exports"))
    };
    let dir_str = dir.to_string_lossy().to_string();
    Json(json!({ "directory": dir_str, "path": dir_str })).into_response()
}

pub(crate) async fn system_engine_prefs_get(
    State(st): State<ServerState>,
    headers: HeaderMap,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let prefs = crate::ai::load_engine_prefs();
    Json(json!({
        "executionProvider": prefs.execution_provider,
        "directmlAvailable": crate::ai::directml_compiled(),
        "activeProvider": crate::ai::active_execution_provider(),
    }))
    .into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EnginePrefsPayload {
    execution_provider: String,
}

/// Look 1 directory level above a chapter folder for a Volume Cover image (e.g. `Vol 1/Poster Vol 1.jpg`
/// or a single cover illustration directly inside `Vol 4/`). Never scans drive roots or generic user folders.
pub(crate) fn find_parent_volume_cover(chapter_path: &Path) -> Option<PathBuf> {
    let chapter_dir = if chapter_path.is_dir() {
        chapter_path
    } else {
        chapter_path.parent()?
    };
    let parent_dir = chapter_dir.parent()?;
    // Guard: never scan drive roots (e.g. `C:\`) or generic user folders
    parent_dir.parent()?;
    let parent_name = parent_dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        parent_name.as_str(),
        "" | "downloads"
            | "desktop"
            | "pictures"
            | "documents"
            | "videos"
            | "music"
            | "temp"
            | "tmp"
            | "users"
            | "recent_imports"
            | "projects"
            | "exports"
    ) {
        return None;
    }

    let mut candidates: Vec<(String, PathBuf)> = std::fs::read_dir(parent_dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            if !p.is_file() || !is_image_path(p) {
                return false;
            }
            let fname = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if fname.starts_with('.') {
                return false;
            }
            // Skip outro / credit / recruitment / logo sheets sitting in the volume folder
            let excluded = [
                "outro",
                "credit",
                "banner",
                "recruit",
                "promo",
                "logo",
                "watermark",
            ]
            .iter()
            .any(|kw| fname.contains(kw));
            !excluded
        })
        .map(|p| {
            let n = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            (n, p)
        })
        .collect();

    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by(|a, b| natural_key(&a.0).cmp(&natural_key(&b.0)));

    // Priority 1: explicitly named cover/poster/folder/vol/front image
    if let Some((_, p)) = candidates.iter().find(|(name, _)| {
        let low = name.to_ascii_lowercase();
        ["cover", "poster", "folder", "vol", "front"]
            .iter()
            .any(|kw| low.contains(kw))
    }) {
        return Some(p.clone());
    }

    // Priority 2: exactly 1 image directly inside the parent volume folder (e.g. artwork file in `Vol 2/`..`Vol 5/`)
    if candidates.len() == 1 {
        return Some(candidates.remove(0).1);
    }

    None
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CoverThumbPayload {
    path: String,
}

pub(crate) async fn system_cover_thumb(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<CoverThumbPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let path = PathBuf::from(payload.path.trim());
    if !path.exists() {
        return Json(json!({ "coverImage": null, "isVolumeCover": false })).into_response();
    }
    let res = tokio::task::spawn_blocking(move || -> Option<(String, bool)> {
        if let Some(vol_cover) = find_parent_volume_cover(&path) {
            if let Ok(page) = decode_image_file(&vol_cover) {
                if let Some(b64) = crate::server::state::encode_thumbnail_data_url(&page.source) {
                    return Some((format!("data:image/jpeg;base64,{b64}"), true));
                }
            }
        }
        let img = if path.is_dir() {
            let mut entries: Vec<(String, PathBuf)> = std::fs::read_dir(&path)
                .ok()?
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && (is_image_path(p) || is_yui_project_path(p)))
                .map(|p| {
                    let n = p
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_string();
                    (n, p)
                })
                .collect();
            entries.sort_by(|a, b| natural_key(&a.0).cmp(&natural_key(&b.0)));
            let first = entries
                .iter()
                .find(|(_, p)| is_image_path(p))
                .or_else(|| entries.first())
                .map(|(_, p)| p.clone())?;
            if is_yui_project_path(&first) {
                load_yui_project_from_disk(&first).ok()?.0.into_iter().next()?.working
            } else {
                decode_image_file(&first).ok()?.source
            }
        } else {
            let (pages, _) = load_pages_from_disk_path(&path).ok()?;
            pages.into_iter().next()?.working
        };
        let b64 = crate::server::state::encode_thumbnail_data_url(&img)?;
        Some((format!("data:image/jpeg;base64,{b64}"), false))
    })
    .await
    .ok()
    .flatten();
    match res {
        Some((cover, is_vol)) => {
            Json(json!({ "coverImage": cover, "isVolumeCover": is_vol })).into_response()
        }
        None => Json(json!({ "coverImage": null, "isVolumeCover": false })).into_response(),
    }
}

pub(crate) async fn system_engine_prefs_set(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<EnginePrefsPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let desired = crate::ai::EnginePrefs {
        execution_provider: payload.execution_provider,
    };
    match crate::ai::save_engine_prefs(&desired) {
        Ok(saved) => Json(json!({
            "executionProvider": saved.execution_provider,
            "directmlAvailable": crate::ai::directml_compiled(),
            "activeProvider": crate::ai::active_execution_provider(),
        }))
        .into_response(),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}
