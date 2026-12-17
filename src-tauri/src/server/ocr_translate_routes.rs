use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use image::{DynamicImage, GenericImageView, RgbImage};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use crate::ai::ppocr::recognize_image;
use crate::server::routes::require_auth;
use crate::server::state::{DialogueDto, JobDto, OcrProposalDto, ServerState};
use crate::translation::providers::{
    discover_gemini_models, discover_openai_models, translate_text_batch, TranslateBatchInput,
};
use crate::translation::{resolve_provider_cheapest, DEFAULT_MODEL};

fn api_error(status: StatusCode, detail: impl Into<String>) -> Response {
    (status, Json(json!({ "detail": detail.into() }))).into_response()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TranslationSettings {
    #[serde(default = "default_provider")]
    pub provider: String,
    #[serde(default = "default_model")]
    pub model: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_lang_pair")]
    pub lang_pair: String,
    #[serde(default)]
    pub style: String,
}

fn default_provider() -> String {
    "gemini".to_string()
}
fn default_model() -> String {
    DEFAULT_MODEL.to_string()
}
fn default_lang_pair() -> String {
    "JA → ID".to_string()
}

impl Default for TranslationSettings {
    fn default() -> Self {
        Self {
            provider: default_provider(),
            model: default_model(),
            api_key: String::new(),
            lang_pair: default_lang_pair(),
            style: String::new(),
        }
    }
}

fn settings_file_path() -> PathBuf {
    if let Ok(dir) = std::env::var("YUCHI_LABS_SETTINGS_DIR") {
        let p = PathBuf::from(dir.trim());
        if !p.as_os_str().is_empty() {
            return p.join("translation.json");
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local)
            .join("YuchiVersLabs")
            .join("YuchiClean")
            .join("translation.json");
    }
    std::env::temp_dir().join("yuchivers_translation.json")
}

fn load_settings() -> TranslationSettings {
    let path = settings_file_path();
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<TranslationSettings>(&s).ok())
        .unwrap_or_default()
}

fn save_settings(cfg: &TranslationSettings) -> Result<(), String> {
    let path = settings_file_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Failed creating settings dir: {e}"))?;
    }
    let body = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    std::fs::write(&path, body).map_err(|e| format!("Failed saving translation settings: {e}"))
}

fn crop_rgb(src: &RgbImage, rect: [i32; 4]) -> RgbImage {
    let (w, h) = src.dimensions();
    let x = rect[0].max(0) as u32;
    let y = rect[1].max(0) as u32;
    let cw = (rect[2].max(1) as u32).min(w.saturating_sub(x)).max(1);
    let ch = (rect[3].max(1) as u32).min(h.saturating_sub(y)).max(1);
    src.view(x, y, cw, ch).to_image()
}

/// Offline Windows Media OCR (WinRT) via PowerShell bridge — zero Python, supports any installed
/// Windows language pack (ja, ko, zh-Hans, en-US, etc.).
#[cfg(windows)]
fn run_windows_ocr(crop: &RgbImage, lang_hint: Option<&str>) -> Result<(String, f32), String> {
    use std::os::windows::process::CommandExt;
    let tmp = std::env::temp_dir().join(format!("yuchi_winocr_{}.png", uuid::Uuid::new_v4()));
    crop.save(&tmp)
        .map_err(|e| format!("Failed writing temp OCR crop: {e}"))?;
    let lang = lang_hint.unwrap_or("").trim();
    let script = format!(
        r#"
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Storage.StorageFile,Windows.Storage,ContentType=WindowsRuntime]
$null = [Windows.Graphics.Imaging.BitmapDecoder,Windows.Graphics.Imaging,ContentType=WindowsRuntime]
$null = [Windows.Media.Ocr.OcrEngine,Windows.Foundation,ContentType=WindowsRuntime]
function Await($op, $resType) {{
  $asTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{ $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' }})[0]
  $task = $asTask.MakeGenericMethod($resType).Invoke($null, @($op))
  $task.Wait()
  return $task.Result
}}
$file = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync('{path}')) ([Windows.Storage.StorageFile])
$stream = Await ($file.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream])
$decoder = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder])
$bitmap = Await ($decoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
$engine = $null
if ('{lang}' -ne '') {{
  try {{ $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage((New-Object Windows.Globalization.Language('{lang}'))) }} catch {{}}
}}
if ($null -eq $engine) {{ $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages() }}
if ($null -eq $engine) {{ Write-Output ''; exit 0 }}
$res = Await ($engine.RecognizeAsync($bitmap)) ([Windows.Media.Ocr.OcrResult])
Write-Output $res.Text
"#,
        path = tmp.to_string_lossy().replace('\'', "''"),
        lang = lang.replace('\'', "")
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(0x08000000)
        .output();
    let _ = std::fs::remove_file(&tmp);
    let output = out.map_err(|e| format!("Windows OCR failed: {e}"))?;
    if !output.status.success() {
        return Err("Windows OCR unavailable for requested language.".into());
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok((text, 0.85))
}

#[cfg(not(windows))]
fn run_windows_ocr(_crop: &RgbImage, _lang_hint: Option<&str>) -> Result<(String, f32), String> {
    Err("Windows OCR is only supported on Windows.".into())
}

fn execute_crop_ocr(crop: &RgbImage, provider: &str, language: Option<&str>) -> OcrProposalDto {
    let prov_low = provider.trim().to_ascii_lowercase();
    let use_win = prov_low == "windows"
        || prov_low == "winocr"
        || matches!(language.map(|s| s.to_ascii_lowercase()).as_deref(), Some("ja" | "jp" | "ko" | "zh" | "zh-hans"));

    if use_win {
        match run_windows_ocr(crop, language) {
            Ok((text, conf)) => OcrProposalDto {
                status: if text.is_empty() { "empty" } else { "ready" }.to_string(),
                raw_text: text.clone(),
                edited_text: text,
                confidence: Some(conf),
                provider: "windows_ocr_rust".to_string(),
                model_id: language.unwrap_or("profile").to_string(),
                device: "cpu".to_string(),
                warnings: Vec::new(),
            },
            Err(err) => OcrProposalDto {
                status: "error".to_string(),
                raw_text: String::new(),
                edited_text: String::new(),
                confidence: None,
                provider: "windows_ocr_rust".to_string(),
                model_id: language.unwrap_or("profile").to_string(),
                device: "cpu".to_string(),
                warnings: vec![err],
            },
        }
    } else {
        let dyn_img = DynamicImage::ImageRgb8(crop.clone());
        match recognize_image(&dyn_img) {
            Ok(out) => OcrProposalDto {
                status: if out.text.is_empty() { "empty" } else { "ready" }.to_string(),
                raw_text: out.text.clone(),
                edited_text: out.text,
                confidence: Some(out.confidence),
                provider: "ppocr_v4_en_rust".to_string(),
                model_id: "ppocr_v4_en".to_string(),
                device: "cpu".to_string(),
                warnings: Vec::new(),
            },
            Err(err) => OcrProposalDto {
                status: "error".to_string(),
                raw_text: String::new(),
                edited_text: String::new(),
                confidence: None,
                provider: "ppocr_v4_en_rust".to_string(),
                model_id: "ppocr_v4_en".to_string(),
                device: "cpu".to_string(),
                warnings: vec![err],
            },
        }
    }
}

#[derive(Deserialize, Default)]
pub(crate) struct OcrPayload {
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    language: Option<String>,
}

pub(crate) async fn ocr_text_region(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(payload): Json<OcrPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let crop = {
        let guard = st.store.read().unwrap();
        let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let Some(tr) = page.text_regions.iter().find(|r| r.id == id) else {
            return api_error(StatusCode::NOT_FOUND, "TextRegion tidak ditemukan.");
        };
        crop_rgb(&page.source, tr.rect)
    };

    let prov = payload.provider.unwrap_or_else(|| "ppocr".to_string());
    let lang = payload.language;
    let proposal = tokio::task::spawn_blocking(move || execute_crop_ocr(&crop, &prov, lang.as_deref()))
        .await
        .unwrap_or_else(|e| OcrProposalDto {
            status: "error".to_string(),
            raw_text: String::new(),
            edited_text: String::new(),
            confidence: None,
            provider: "ppocr_v4_en_rust".to_string(),
            model_id: "ppocr_v4_en".to_string(),
            device: "cpu".to_string(),
            warnings: vec![format!("OCR worker failed: {e}")],
        });

    {
        let mut guard = st.store.write().unwrap();
        if let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) {
            if let Some(tr) = page.text_regions.iter_mut().find(|r| r.id == id) {
                if !proposal.edited_text.is_empty() {
                    tr.text = proposal.edited_text.clone();
                }
                tr.ocr = Some(proposal);
            }
            page.revision += 1;
            page.dirty = true;
        }
    }
    Json(st.public_state(true, false, false)).into_response()
}

pub(crate) async fn ocr_bubble(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(bubble_id): AxumPath<String>,
    Json(payload): Json<OcrPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let crop = {
        let guard = st.store.read().unwrap();
        let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let Some(b) = page.bubbles.iter().find(|b| b.id == bubble_id) else {
            return api_error(StatusCode::NOT_FOUND, "Bubble tidak ditemukan.");
        };
        crop_rgb(&page.source, b.rect)
    };

    let prov = payload.provider.unwrap_or_else(|| "ppocr".to_string());
    let lang = payload.language;
    let proposal = tokio::task::spawn_blocking(move || execute_crop_ocr(&crop, &prov, lang.as_deref()))
        .await
        .unwrap_or_else(|e| OcrProposalDto {
            status: "error".to_string(),
            raw_text: String::new(),
            edited_text: String::new(),
            confidence: None,
            provider: "ppocr_v4_en_rust".to_string(),
            model_id: "ppocr_v4_en".to_string(),
            device: "cpu".to_string(),
            warnings: vec![format!("OCR worker failed: {e}")],
        });

    {
        let mut guard = st.store.write().unwrap();
        if let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) {
            for tr in &mut page.text_regions {
                if tr.bubble_id.as_deref() == Some(bubble_id.as_str()) {
                    if !proposal.edited_text.is_empty() {
                        tr.text = proposal.edited_text.clone();
                    }
                    tr.ocr = Some(proposal.clone());
                }
            }
            page.revision += 1;
            page.dirty = true;
        }
    }
    Json(st.public_state(true, false, false)).into_response()
}

#[derive(Deserialize)]
pub(crate) struct OcrReviewPayload {
    text: String,
    #[serde(default)]
    status: Option<String>,
}

pub(crate) async fn ocr_review_text_region(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(payload): Json<OcrReviewPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    {
        let mut guard = st.store.write().unwrap();
        let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        if let Some(tr) = page.text_regions.iter_mut().find(|r| r.id == id) {
            tr.text = payload.text.clone();
            tr.source_edited = Some(true);
            if let Some(ref mut ocr) = tr.ocr {
                ocr.edited_text = payload.text;
                if let Some(s) = payload.status {
                    ocr.status = s;
                }
            }
            page.revision += 1;
            page.dirty = true;
        }
    }
    Json(st.public_state(true, false, false)).into_response()
}

// --- Translation routes ---

pub(crate) async fn translation_capabilities(
    State(st): State<ServerState>,
    headers: HeaderMap,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let cfg = load_settings();
    Json(json!({
        "providers": ["gemini", "openai", "deepseek"],
        "provider": cfg.provider,
        "model": cfg.model,
        "langPair": cfg.lang_pair,
        "style": cfg.style,
        "hasKey": !cfg.api_key.trim().is_empty(),
        "engine": "rust_reqwest"
    }))
    .into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TranslationSettingsPayload {
    provider: Option<String>,
    model: Option<String>,
    api_key: Option<String>,
    lang_pair: Option<String>,
    style: Option<String>,
}

pub(crate) async fn update_translation_settings(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<TranslationSettingsPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let mut cfg = load_settings();
    if let Some(p) = payload.provider {
        cfg.provider = p.trim().to_ascii_lowercase();
    }
    if let Some(m) = payload.model {
        cfg.model = m.trim().to_string();
    }
    if let Some(k) = payload.api_key {
        if !k.trim().is_empty() {
            cfg.api_key = k.trim().to_string();
        }
    }
    if let Some(lp) = payload.lang_pair {
        cfg.lang_pair = lp;
    }
    if let Some(s) = payload.style {
        cfg.style = s;
    }
    if let Err(e) = save_settings(&cfg) {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    Json(json!({
        "ok": true,
        "provider": cfg.provider,
        "model": cfg.model,
        "langPair": cfg.lang_pair,
        "style": cfg.style,
        "hasKey": !cfg.api_key.trim().is_empty()
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelsPayload {
    provider: Option<String>,
    api_key: Option<String>,
}

pub(crate) async fn translation_models(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<ModelsPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let cfg = load_settings();
    let provider = payload
        .provider
        .unwrap_or(cfg.provider)
        .trim()
        .to_ascii_lowercase();
    let key = payload
        .api_key
        .filter(|k| !k.trim().is_empty())
        .unwrap_or(cfg.api_key);

    let res = match provider.as_str() {
        "gemini" => discover_gemini_models(&key).await,
        "openai" | "deepseek" => discover_openai_models(&key, &provider).await,
        other => Err(format!("Unsupported translation provider: {other}")),
    };
    match res {
        Ok(models) => {
            let recommended = resolve_provider_cheapest(&models, &provider);
            Json(json!({
                "provider": provider,
                "models": models,
                "recommendedCheapest": recommended
            }))
            .into_response()
        }
        Err(e) => api_error(StatusCode::BAD_REQUEST, e),
    }
}

pub(crate) async fn translation_test(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<ModelsPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let cfg = load_settings();
    let provider = payload
        .provider
        .unwrap_or(cfg.provider)
        .trim()
        .to_ascii_lowercase();
    let key = payload
        .api_key
        .filter(|k| !k.trim().is_empty())
        .unwrap_or(cfg.api_key);
    let res = match provider.as_str() {
        "gemini" => discover_gemini_models(&key).await,
        "openai" | "deepseek" => discover_openai_models(&key, &provider).await,
        other => Err(format!("Unsupported provider: {other}")),
    };
    match res {
        Ok(models) => Json(json!({ "ok": true, "provider": provider, "modelCount": models.len() })).into_response(),
        Err(e) => api_error(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PreviewLinePayload {
    text: String,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    lang_pair: Option<String>,
    #[serde(default)]
    style: Option<String>,
}

pub(crate) async fn translation_preview_line(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<PreviewLinePayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let cfg = load_settings();
    let input = TranslateBatchInput {
        provider: payload.provider.unwrap_or(cfg.provider),
        api_key: cfg.api_key,
        model: payload.model.or(Some(cfg.model)),
        lang_pair: payload.lang_pair.or(Some(cfg.lang_pair)),
        style: payload.style.or(Some(cfg.style)),
        texts: vec![payload.text],
        context: Vec::new(),
    };
    match translate_text_batch(input).await {
        Ok(out) => Json(json!({
            "translated": out.translations.first().cloned().unwrap_or_default(),
            "model": out.model,
            "cached": out.cached_count > 0
        }))
        .into_response(),
        Err(e) => api_error(StatusCode::BAD_REQUEST, e),
    }
}

pub(crate) async fn translation_start(State(st): State<ServerState>, headers: HeaderMap) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let (page_id, region_items) = {
        let guard = st.store.read().unwrap();
        let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
            return api_error(StatusCode::BAD_REQUEST, "Tidak ada halaman aktif.");
        };
        let items: Vec<(String, Option<String>, [i32; 4], String)> = page
            .text_regions
            .iter()
            .filter(|r| !r.text.trim().is_empty())
            .map(|r| (r.id.clone(), r.bubble_id.clone(), r.rect, r.text.clone()))
            .collect();
        (page.id.clone(), items)
    };
    if region_items.is_empty() {
        return api_error(StatusCode::UNPROCESSABLE_ENTITY, "Belum ada teks OCR untuk diterjemahkan.");
    }

    let cfg = load_settings();
    let job_id = uuid::Uuid::new_v4().simple().to_string();
    st.cancel_flag.store(false, Ordering::SeqCst);
    let initial = JobDto {
        id: job_id.clone(),
        kind: "translate".to_string(),
        status: "running".to_string(),
        progress: 0.15,
        cancel_requested: false,
        message: Some(format!("Translating {} lines via {} (Rust)...", region_items.len(), cfg.provider)),
        error: None,
    };
    st.publish_job(Some(initial.clone()));

    let st_bg = st.clone();
    tokio::spawn(async move {
        let texts: Vec<String> = region_items.iter().map(|i| i.3.clone()).collect();
        let res = translate_text_batch(TranslateBatchInput {
            provider: cfg.provider,
            api_key: cfg.api_key,
            model: Some(cfg.model),
            lang_pair: Some(cfg.lang_pair),
            style: Some(cfg.style),
            texts,
            context: Vec::new(),
        })
        .await;

        match res {
            Ok(out) => {
                let mut guard = st_bg.store.write().unwrap();
                if let Some(page) = guard.chapter.as_mut().and_then(|c| c.pages.get_mut(&page_id)) {
                    page.push_undo();
                    for ((rid, bid, rect, _), translated) in
                        region_items.into_iter().zip(out.translations.into_iter())
                    {
                        if let Some(existing) = page
                            .dialogues
                            .iter_mut()
                            .find(|d| d.source_region_id.as_deref() == Some(rid.as_str()))
                        {
                            existing.text = translated;
                        } else {
                            page.dialogues.push(DialogueDto {
                                id: format!("dlg_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
                                text: translated,
                                bubble_id: bid,
                                source_region_id: Some(rid),
                                x: rect[0] as f32,
                                y: rect[1] as f32,
                                width: rect[2] as f32,
                                height: rect[3] as f32,
                                family: "Komika Text Tight".to_string(),
                                size: 22.0,
                                weight: 400,
                                minimum_size: 11.0,
                                color: "#141418".to_string(),
                                alignment: "center".to_string(),
                                visible: true,
                                auto_fit: true,
                                padding: 6.0,
                                style: None,
                                locked: Some(false),
                            });
                        }
                    }
                    page.revision += 1;
                    page.dirty = true;
                }
                drop(guard);
                st_bg.publish_job(Some(JobDto {
                    id: job_id,
                    kind: "translate".to_string(),
                    status: "done".to_string(),
                    progress: 1.0,
                    cancel_requested: false,
                    message: Some("Terjemahan selesai.".to_string()),
                    error: None,
                }));
            }
            Err(err) => {
                st_bg.publish_job(Some(JobDto {
                    id: job_id,
                    kind: "translate".to_string(),
                    status: "failed".to_string(),
                    progress: 1.0,
                    cancel_requested: false,
                    message: None,
                    error: Some(err),
                }));
            }
        }
    });

    Json(initial).into_response()
}

// --- Manual Bridge ([P01-B01]) ---

pub(crate) fn parse_manual_bridge_blocks(raw: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut current_tag: Option<String> = None;
    let mut buf: Vec<&str> = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            if let Some(close_idx) = trimmed.find(']') {
                let tag = trimmed[1..close_idx].trim();
                if tag.starts_with('P') && tag.contains("-B") {
                    if let Some(prev) = current_tag.take() {
                        map.insert(prev, buf.join("\n").trim().to_string());
                        buf.clear();
                    }
                    current_tag = Some(tag.to_string());
                    let rest = trimmed[close_idx + 1..].trim();
                    if !rest.is_empty() {
                        buf.push(rest);
                    }
                    continue;
                }
            }
        }
        if current_tag.is_some() {
            buf.push(line);
        }
    }
    if let Some(prev) = current_tag {
        map.insert(prev, buf.join("\n").trim().to_string());
    }
    map
}

pub(crate) async fn manual_bridge_export(
    State(st): State<ServerState>,
    headers: HeaderMap,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let guard = st.store.read().unwrap();
    let Some(ref ch) = guard.chapter else {
        return api_error(StatusCode::NOT_FOUND, "Tidak ada chapter aktif.");
    };
    let mut lines = Vec::new();
    let mut count = 0usize;
    for (p_idx, pid) in ch.page_order.iter().enumerate() {
        if let Some(page) = ch.pages.get(pid) {
            for (b_idx, tr) in page.text_regions.iter().enumerate() {
                let tag = format!("P{:02}-B{:02}", p_idx + 1, b_idx + 1);
                lines.push(format!("[{tag}]\n{}", tr.text.trim()));
                count += 1;
            }
        }
    }
    let text = lines.join("\n\n");
    Json(json!({ "text": text, "count": count })).into_response()
}

#[derive(Deserialize)]
pub(crate) struct ManualBridgeTextPayload {
    text: String,
}

pub(crate) async fn manual_bridge_validate(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<ManualBridgeTextPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let parsed = parse_manual_bridge_blocks(&payload.text);
    let guard = st.store.read().unwrap();
    let mut valid_tags = Vec::new();
    if let Some(ref ch) = guard.chapter {
        for (p_idx, pid) in ch.page_order.iter().enumerate() {
            if let Some(page) = ch.pages.get(pid) {
                for b_idx in 0..page.text_regions.len() {
                    valid_tags.push(format!("P{:02}-B{:02}", p_idx + 1, b_idx + 1));
                }
            }
        }
    }
    let matched = parsed.keys().filter(|k| valid_tags.contains(k)).count();
    let unknown: Vec<String> = parsed
        .keys()
        .filter(|k| !valid_tags.contains(k))
        .cloned()
        .collect();
    Json(json!({
        "ok": matched > 0,
        "totalParsed": parsed.len(),
        "matched": matched,
        "unknownTags": unknown
    }))
    .into_response()
}

pub(crate) async fn manual_bridge_import(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<ManualBridgeTextPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let parsed = parse_manual_bridge_blocks(&payload.text);
    let mut applied = 0usize;
    {
        let mut guard = st.store.write().unwrap();
        let Some(ref mut ch) = guard.chapter else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada chapter aktif.");
        };
        let order = ch.page_order.clone();
        for (p_idx, pid) in order.iter().enumerate() {
            if let Some(page) = ch.pages.get_mut(pid) {
                let mut page_changed = false;
                let regions_snap: Vec<(String, Option<String>, [i32; 4])> = page
                    .text_regions
                    .iter()
                    .map(|r| (r.id.clone(), r.bubble_id.clone(), r.rect))
                    .collect();
                for (b_idx, (rid, bid, rect)) in regions_snap.into_iter().enumerate() {
                    let tag = format!("P{:02}-B{:02}", p_idx + 1, b_idx + 1);
                    if let Some(tx) = parsed.get(&tag) {
                        if !page_changed {
                            page.push_undo();
                            page_changed = true;
                        }
                        if let Some(existing) = page
                            .dialogues
                            .iter_mut()
                            .find(|d| d.source_region_id.as_deref() == Some(rid.as_str()))
                        {
                            existing.text = tx.clone();
                        } else {
                            page.dialogues.push(DialogueDto {
                                id: format!("dlg_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
                                text: tx.clone(),
                                bubble_id: bid,
                                source_region_id: Some(rid),
                                x: rect[0] as f32,
                                y: rect[1] as f32,
                                width: rect[2] as f32,
                                height: rect[3] as f32,
                                family: "Komika Text Tight".to_string(),
                                size: 22.0,
                                weight: 400,
                                minimum_size: 11.0,
                                color: "#141418".to_string(),
                                alignment: "center".to_string(),
                                visible: true,
                                auto_fit: true,
                                padding: 6.0,
                                style: None,
                                locked: Some(false),
                            });
                        }
                        applied += 1;
                    }
                }
                if page_changed {
                    page.revision += 1;
                    page.dirty = true;
                }
            }
        }
    }
    Json(json!({
        "ok": true,
        "applied": applied,
        "state": st.public_state(true, false, false)
    }))
    .into_response()
}

pub(crate) async fn manual_bridge_ocr_start(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<OcrPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let (page_id, crops) = {
        let guard = st.store.read().unwrap();
        let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
            return api_error(StatusCode::BAD_REQUEST, "Tidak ada halaman aktif.");
        };
        let list: Vec<(String, RgbImage)> = page
            .text_regions
            .iter()
            .map(|r| (r.id.clone(), crop_rgb(&page.source, r.rect)))
            .collect();
        (page.id.clone(), list)
    };

    let job_id = uuid::Uuid::new_v4().simple().to_string();
    let initial = JobDto {
        id: job_id.clone(),
        kind: "manual_ocr".to_string(),
        status: "running".to_string(),
        progress: 0.1,
        cancel_requested: false,
        message: Some(format!("Running batch OCR on {} regions...", crops.len())),
        error: None,
    };
    st.publish_job(Some(initial.clone()));

    let prov = payload.provider.unwrap_or_else(|| "ppocr".to_string());
    let lang = payload.language;
    let st_bg = st.clone();

    tokio::spawn(async move {
        let total = crops.len().max(1);
        let mut results = Vec::with_capacity(crops.len());
        for (idx, (rid, crop)) in crops.into_iter().enumerate() {
            let p = prov.clone();
            let l = lang.clone();
            let prop = tokio::task::spawn_blocking(move || execute_crop_ocr(&crop, &p, l.as_deref()))
                .await
                .ok();
            if let Some(pr) = prop {
                results.push((rid, pr));
            }
            st_bg.publish_job(Some(JobDto {
                id: job_id.clone(),
                kind: "manual_ocr".to_string(),
                status: "running".to_string(),
                progress: ((idx + 1) as f32 / total as f32).min(0.95),
                cancel_requested: false,
                message: Some(format!("OCR {}/{}...", idx + 1, total)),
                error: None,
            }));
        }
        {
            let mut guard = st_bg.store.write().unwrap();
            if let Some(page) = guard.chapter.as_mut().and_then(|c| c.pages.get_mut(&page_id)) {
                for (rid, pr) in results {
                    if let Some(tr) = page.text_regions.iter_mut().find(|r| r.id == rid) {
                        if !pr.edited_text.is_empty() {
                            tr.text = pr.edited_text.clone();
                        }
                        tr.ocr = Some(pr);
                    }
                }
                page.revision += 1;
                page.dirty = true;
            }
        }
        st_bg.publish_job(Some(JobDto {
            id: job_id,
            kind: "manual_ocr".to_string(),
            status: "done".to_string(),
            progress: 1.0,
            cancel_requested: false,
            message: Some("Batch OCR selesai.".to_string()),
            error: None,
        }));
    });

    Json(initial).into_response()
}
