use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, GenericImageView, RgbImage};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::ai::ppocr::{
    is_plausible_latin_ocr, normalize_ocr_text, preprocess_ocr_crop, recognize_image,
};
use crate::server::bubble_fit::{is_non_lexical_symbol_crop, is_non_lexical_text};
use crate::server::routes::require_auth;
use crate::server::state::{
    now_epoch_ms, DialogueDto, DialogueStyleDto, JobDto, OcrProposalDto, PageRecord, ServerState,
    TextRegionDto,
};

/// Auto-detect tall narrow vertical banner/strip boxes (e.g. side-margin captions) so Auto-Fit
/// immediately rotates lettering +90° along the strip instead of cramping it horizontally.
fn should_auto_rotate_vertical_strip(w: f32, h: f32, text: &str) -> bool {
    h >= 240.0 && w > 0.0 && (h / w) >= 3.8 && text.trim().chars().count() >= 10
}

/// 1:1 port of Python `YuchiClean/core/dialogue.py::speech_lettering`.
fn make_speech_dialogue(
    text: String,
    bubble_id: Option<String>,
    source_region_id: Option<String>,
    rect: [i32; 4],
    page_w: u32,
    _page_h: u32,
) -> DialogueDto {
    let w = rect[2].max(8) as f32;
    let h = rect[3].max(8) as f32;
    let preferred_size = crate::server::typeset_export_routes::default_standard_font_size(page_w);
    let padding = (w.min(h) * 0.02).round().clamp(1.0, 3.0);
    let auto_rot = if should_auto_rotate_vertical_strip(w, h, &text) {
        90.0
    } else {
        0.0
    };
    DialogueDto {
        id: format!("dlg_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
        text,
        bubble_id,
        source_region_id,
        x: rect[0] as f32,
        y: rect[1] as f32,
        width: w,
        height: h,
        family: "Komika Text Kaps".to_string(),
        size: preferred_size,
        weight: 700,
        minimum_size: 8.0,
        color: "#111216".to_string(),
        alignment: "center".to_string(),
        visible: true,
        auto_fit: true,
        padding,
        style: Some(DialogueStyleDto {
            italic: Some(false),
            line_height: Some(0.94),
            letter_spacing: Some(-0.2),
            vertical_offset: Some(0.0),
            rotation: Some(auto_rot),
            auto_width: Some(false),
            stroke_width: Some(0.0),
            stroke_color: Some("#FFFFFF".to_string()),
            vertical_text: Some(false),
        }),
        locked: Some(false),
        manual_box: None,
    }
}
use crate::translation::providers::{
    discover_gemini_models, discover_openai_models, read_and_translate_vision_batch,
    translate_text_batch, TranslateBatchInput,
};
use crate::translation::{
    cache_clear, normalize_model_id, resolve_provider_cheapest, DEFAULT_MODEL,
};

fn api_error(status: StatusCode, detail: impl Into<String>) -> Response {
    (status, Json(json!({ "detail": detail.into() }))).into_response()
}

// Ephemeral in-memory key when user sets rememberKey = false
static EPHEMERAL_KEY: OnceLock<Mutex<Option<(String, String)>>> = OnceLock::new();

fn ephemeral_key_lock() -> &'static Mutex<Option<(String, String)>> {
    EPHEMERAL_KEY.get_or_init(|| Mutex::new(None))
}

fn set_ephemeral_key(provider: &str, key: &str) {
    if let Ok(mut g) = ephemeral_key_lock().lock() {
        if key.trim().is_empty() {
            *g = None;
        } else {
            *g = Some((provider.to_ascii_lowercase(), key.trim().to_string()));
        }
    }
}

fn get_ephemeral_key(provider: &str) -> Option<String> {
    ephemeral_key_lock()
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .filter(|(p, _)| p == &provider.to_ascii_lowercase())
        .map(|(_, k)| k)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TranslationSettings {
    #[serde(default = "default_provider", alias = "provider")]
    pub provider_name: String,
    #[serde(default = "default_model")]
    pub model: String,
    #[serde(default)]
    pub endpoint_model: String,
    #[serde(default)]
    pub key_b64: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_lang_pair")]
    pub lang_pair: String,
    #[serde(default)]
    pub style: String,
    #[serde(default = "default_prompt_preset")]
    pub prompt_preset: String,
    #[serde(default)]
    pub custom_prompt: String,
    #[serde(default)]
    pub available_models: Vec<String>,
    #[serde(default = "default_translation_mode")]
    pub translation_mode: String,
    #[serde(default = "default_true")]
    pub remember_key: bool,
    #[serde(default = "default_true")]
    pub auto_pick_cheapest: bool,
    #[serde(default = "default_model_strategy")]
    pub model_strategy: String,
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
fn default_prompt_preset() -> String {
    "natural".to_string()
}
fn default_translation_mode() -> String {
    "auto".to_string()
}
fn default_model_strategy() -> String {
    "cheapest".to_string()
}
fn default_true() -> bool {
    true
}

impl Default for TranslationSettings {
    fn default() -> Self {
        Self {
            provider_name: default_provider(),
            model: default_model(),
            endpoint_model: default_model(),
            key_b64: String::new(),
            api_key: String::new(),
            lang_pair: default_lang_pair(),
            style: String::new(),
            prompt_preset: default_prompt_preset(),
            custom_prompt: String::new(),
            available_models: Vec::new(),
            translation_mode: default_translation_mode(),
            remember_key: true,
            auto_pick_cheapest: true,
            model_strategy: default_model_strategy(),
        }
    }
}

impl TranslationSettings {
    pub fn effective_key(&self) -> String {
        if let Some(ep) = get_ephemeral_key(&self.provider_name) {
            if !ep.is_empty() {
                return ep;
            }
        }
        if !self.key_b64.trim().is_empty() {
            if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(self.key_b64.trim())
            {
                if let Ok(s) = String::from_utf8(bytes) {
                    if !s.trim().is_empty() {
                        return s.trim().to_string();
                    }
                }
            }
        }
        self.api_key.trim().to_string()
    }

    pub fn set_key(&mut self, raw_key: &str) {
        let trimmed = raw_key.trim();
        self.api_key.clear();
        if trimmed.is_empty() {
            self.key_b64.clear();
            set_ephemeral_key(&self.provider_name, "");
        } else if self.remember_key {
            self.key_b64 = base64::engine::general_purpose::STANDARD.encode(trimmed.as_bytes());
            set_ephemeral_key(&self.provider_name, "");
        } else {
            self.key_b64.clear();
            set_ephemeral_key(&self.provider_name, trimmed);
        }
    }

    pub fn key_preview(&self) -> Option<String> {
        let k = self.effective_key();
        if k.is_empty() {
            return None;
        }
        let chars: Vec<char> = k.chars().collect();
        if chars.len() <= 8 {
            return Some("••••".to_string());
        }
        let head: String = chars[..4].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        Some(format!("{head}••••{tail}"))
    }

    pub fn effective_style(&self) -> String {
        if !self.custom_prompt.trim().is_empty() {
            self.custom_prompt.trim().to_string()
        } else {
            self.style.trim().to_string()
        }
    }
}

fn settings_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("YUCHI_LABS_SETTINGS_DIR") {
        let p = PathBuf::from(dir.trim());
        if !p.as_os_str().is_empty() {
            return p;
        }
    }
    crate::backend::writable_data_dir()
}

fn settings_file_path() -> PathBuf {
    settings_dir().join("translation_config.json")
}

fn legacy_settings_file_path() -> PathBuf {
    settings_dir().join("translation.json")
}

fn default_model_for_provider(provider: &str) -> &'static str {
    match provider.trim().to_ascii_lowercase().as_str() {
        "openai" => "gpt-4o-mini",
        "deepseek" => "deepseek-chat",
        _ => DEFAULT_MODEL,
    }
}

fn load_settings() -> TranslationSettings {
    let primary = settings_file_path();
    let legacy = legacy_settings_file_path();
    let text = std::fs::read_to_string(&primary)
        .or_else(|_| std::fs::read_to_string(&legacy))
        .ok();
    let mut cfg = text
        .and_then(|s| serde_json::from_str::<TranslationSettings>(&s).ok())
        .unwrap_or_default();
    if cfg.provider_name.trim().is_empty() {
        cfg.provider_name = "gemini".to_string();
    } else {
        cfg.provider_name = cfg.provider_name.trim().to_ascii_lowercase();
    }
    if cfg.model.trim().is_empty() {
        cfg.model = default_model_for_provider(&cfg.provider_name).to_string();
    }
    if cfg.endpoint_model.trim().is_empty() {
        cfg.endpoint_model = cfg.model.clone();
    }
    cfg
}

fn save_settings(cfg: &TranslationSettings) -> Result<(), String> {
    let path = settings_file_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating settings dir: {e}"))?;
    }
    let mut persisted = cfg.clone();
    // Never write plaintext api_key to disk (keep only key_b64 when remember_key == true)
    persisted.api_key.clear();
    if !persisted.remember_key {
        persisted.key_b64.clear();
    }
    let body = serde_json::to_string_pretty(&persisted).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, &body).map_err(|e| format!("Failed writing temp settings: {e}"))?;
    if let Err(_) = std::fs::rename(&tmp, &path) {
        std::fs::write(&path, &body)
            .map_err(|e| format!("Failed saving translation settings: {e}"))?;
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(())
}

fn capabilities_json(
    cfg: &TranslationSettings,
    latency_ms: Option<u64>,
    model_adjusted: bool,
) -> Value {
    let configured = !cfg.effective_key().is_empty();
    let mut val = json!({
        "providers": ["gemini", "openai", "deepseek"],
        "provider": cfg.provider_name,
        "providerName": cfg.provider_name,
        "configured": configured,
        "hasKey": configured,
        "keyPreview": cfg.key_preview(),
        "model": cfg.model,
        "endpointModel": if cfg.endpoint_model.is_empty() { cfg.model.clone() } else { cfg.endpoint_model.clone() },
        "langPair": cfg.lang_pair,
        "style": cfg.style,
        "promptPreset": cfg.prompt_preset,
        "customPrompt": cfg.custom_prompt,
        "availableModels": cfg.available_models,
        "translationMode": cfg.translation_mode,
        "rememberKey": cfg.remember_key,
        "autoPickCheapest": cfg.auto_pick_cheapest,
        "modelStrategy": cfg.model_strategy,
        "configPath": settings_file_path().to_string_lossy(),
        "modelAdjusted": model_adjusted,
        "engine": "rust_reqwest",
        "ok": true
    });
    if let Some(ms) = latency_ms {
        val["latencyMs"] = json!(ms);
    }
    val
}

fn crop_rgb(src: &RgbImage, rect: [i32; 4]) -> RgbImage {
    let (w, h) = src.dimensions();
    let x = rect[0].max(0) as u32;
    let y = rect[1].max(0) as u32;
    let cw = (rect[2].max(1) as u32).min(w.saturating_sub(x)).max(1);
    let ch = (rect[3].max(1) as u32).min(h.saturating_sub(y)).max(1);
    src.view(x, y, cw, ch).to_image()
}

fn encode_rgb_jpeg_b64(img: &RgbImage, max_dim: u32, quality: u8) -> Option<String> {
    let (w, h) = img.dimensions();
    let resized;
    let target = if w.max(h) > max_dim {
        let scale = max_dim as f32 / w.max(h) as f32;
        let nw = ((w as f32 * scale).round() as u32).max(1);
        let nh = ((h as f32 * scale).round() as u32).max(1);
        resized = image::imageops::resize(img, nw, nh, image::imageops::FilterType::Triangle);
        &resized
    } else {
        img
    };
    let mut buf = Cursor::new(Vec::new());
    let mut enc = JpegEncoder::new_with_quality(&mut buf, quality);
    enc.encode_image(target).ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(buf.into_inner()))
}

fn normalize_ocr_bcp47(lang_hint: Option<&str>) -> String {
    match lang_hint.unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "jp" | "ja" | "ja-jp" | "japanese" => "ja".to_string(),
        "ko" | "kr" | "ko-kr" | "korean" => "ko".to_string(),
        "zh" | "cn" | "zh-cn" | "zh-hans" | "chinese" => "zh-Hans".to_string(),
        "zh-tw" | "zh-hant" => "zh-Hant".to_string(),
        "en" | "en-us" | "english" => "en-US".to_string(),
        other => other.to_string(),
    }
}

fn infer_source_lang_from_pair(lang_pair: &str) -> &'static str {
    let upper = lang_pair.to_ascii_uppercase();
    if upper.starts_with("JA") || upper.starts_with("JP") {
        "ja"
    } else if upper.starts_with("KO") || upper.starts_with("KR") {
        "ko"
    } else if upper.starts_with("ZH") || upper.starts_with("CN") {
        "zh-Hans"
    } else if upper.starts_with("EN") {
        "en"
    } else {
        "ja"
    }
}

/// Offline Windows Media OCR (WinRT) via PowerShell bridge — UTF-8 safe, preprocessed 1:1 with `ocr.py::WindowsOCRProvider`.
#[cfg(windows)]
fn run_windows_ocr(crop: &RgbImage, lang_hint: Option<&str>) -> Result<(String, f32), String> {
    use image::imageops::FilterType;
    use std::os::windows::process::CommandExt;

    let prepared_clean = preprocess_ocr_crop(crop, 14, 64, true);
    let (cw, ch) = prepared_clean.dimensions();
    let max_dim = cw.max(ch);
    let prepared = if max_dim > 2500 {
        let scale = 2500.0 / max_dim as f32;
        let nw = ((cw as f32 * scale).round() as u32).max(1);
        let nh = ((ch as f32 * scale).round() as u32).max(1);
        image::imageops::resize(&prepared_clean, nw, nh, FilterType::Triangle)
    } else {
        let scale = (2000 / max_dim.max(1)).clamp(1, 3);
        if scale > 1 {
            image::imageops::resize(&prepared_clean, cw * scale, ch * scale, FilterType::CatmullRom)
        } else {
            prepared_clean
        }
    };

    let tmp = std::env::temp_dir().join(format!("yuchi_winocr_{}.png", uuid::Uuid::new_v4()));
    prepared
        .save(&tmp)
        .map_err(|e| format!("Failed writing temp OCR crop: {e}"))?;
    let lang = normalize_ocr_bcp47(lang_hint);
    let script = format!(
        r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8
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
$stream = $null
$bitmap = $null
try {{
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
  $lines = @($res.Lines | ForEach-Object {{ $_.Text }})
  Write-Output ($lines -join "`n")
}} finally {{
  if ($null -ne $bitmap) {{ $bitmap.Dispose() }}
  if ($null -ne $stream) {{ $stream.Dispose() }}
}}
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
    let raw_text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let text = normalize_ocr_text(&raw_text);
    Ok((text, 0.85))
}

#[cfg(not(windows))]
fn run_windows_ocr(_crop: &RgbImage, _lang_hint: Option<&str>) -> Result<(String, f32), String> {
    Err("Windows OCR is only supported on Windows.".into())
}

fn friendly_ocr_engine_name(provider_key: &str) -> &'static str {
    let low = provider_key.trim().to_ascii_lowercase();
    if low.contains("ppocr") {
        "PP-OCRv4 EN"
    } else if low.contains("win") {
        "Windows OCR"
    } else if low.contains("manga") {
        "Manga OCR"
    } else {
        "OCR Lokal"
    }
}

fn target_language_name(lang_pair: &str) -> &'static str {
    let parts: Vec<&str> = lang_pair
        .split(|c| c == '→' || c == '>' || c == '-')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let target = parts.last().copied().unwrap_or("ID").to_ascii_uppercase();
    match target.as_str() {
        "ID" | "INDONESIAN" | "BAHASA INDONESIA" => "Bahasa Indonesia",
        "EN" | "ENGLISH" => "English",
        "JA" | "JP" | "JAPANESE" => "Japanese",
        "KO" | "KR" | "KOREAN" => "Korean",
        "ZH" | "CN" | "CHINESE" => "Chinese",
        _ => "Bahasa Indonesia",
    }
}

fn estimate_bridge_tokens(text: &str) -> usize {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return 0;
    }
    let mut units = 0.0f64;
    for ch in trimmed.chars() {
        units += if (ch as u32) > 0x2E7F { 0.68 } else { 0.26 };
    }
    (units.round() as usize).max(1)
}

fn execute_ppocr_crop(crop: &RgbImage) -> OcrProposalDto {
    let dyn_img = DynamicImage::ImageRgb8(crop.clone());
    match recognize_image(&dyn_img) {
        Ok(out) => OcrProposalDto {
            status: if out.text.is_empty() {
                "empty"
            } else {
                "Needs Review"
            }
            .to_string(),
            raw_text: out.text.clone(),
            edited_text: out.text,
            confidence: Some(out.confidence),
            provider: "ppocr_v4_en".to_string(),
            model_id: "PP-OCRv4-en-onnx".to_string(),
            device: "cpu".to_string(),
            warnings: Vec::new(),
        },
        Err(err) => OcrProposalDto {
            status: "error".to_string(),
            raw_text: String::new(),
            edited_text: String::new(),
            confidence: None,
            provider: "ppocr_v4_en".to_string(),
            model_id: "PP-OCRv4-en-onnx".to_string(),
            device: "cpu".to_string(),
            warnings: vec![err],
        },
    }
}

fn execute_winocr_crop(crop: &RgbImage, bcp: &str) -> OcrProposalDto {
    let lang_arg = if bcp.is_empty() { None } else { Some(bcp) };
    match run_windows_ocr(crop, lang_arg) {
        Ok((text, conf)) => OcrProposalDto {
            status: if text.is_empty() {
                "empty"
            } else {
                "Needs Review"
            }
            .to_string(),
            raw_text: text.clone(),
            edited_text: text,
            confidence: Some(conf),
            provider: "windows_ocr".to_string(),
            model_id: if bcp.is_empty() {
                "Windows.Media.Ocr/profile".to_string()
            } else {
                format!("Windows.Media.Ocr/{bcp}")
            },
            device: "cpu".to_string(),
            warnings: Vec::new(),
        },
        Err(err) => OcrProposalDto {
            status: "error".to_string(),
            raw_text: String::new(),
            edited_text: String::new(),
            confidence: None,
            provider: "windows_ocr".to_string(),
            model_id: if bcp.is_empty() {
                "Windows.Media.Ocr/profile".to_string()
            } else {
                format!("Windows.Media.Ocr/{bcp}")
            },
            device: "cpu".to_string(),
            warnings: vec![err],
        },
    }
}

/// 1:1 port of Python `AutoOCRProvider` (`ocr.py:400-433`):
/// Always tries PP-OCRv4 EN ONNX first in `auto` mode; accepts plausible Latin/English or clean
/// punctuation immediately regardless of `lang_pair`, and falls back to Windows Media OCR only
/// when the crop is CJK / non-Latin or PP-OCRv4 returns empty/ambiguous text.
fn execute_crop_ocr(crop: &RgbImage, provider: &str, language: Option<&str>) -> OcrProposalDto {
    let prov_low = provider.trim().to_ascii_lowercase();
    let bcp = normalize_ocr_bcp47(language);

    if matches!(prov_low.as_str(), "ppocr" | "ppocr_v4_en" | "ppocr_v4_en_rust") {
        return execute_ppocr_crop(crop);
    }
    if matches!(prov_low.as_str(), "windows" | "winocr" | "windows_ocr" | "windows_ocr_rust") {
        return execute_winocr_crop(crop, &bcp);
    }

    // Auto mode (matches Python `ocr_cfg['provider'] = 'auto'`):
    // 1) Try PP-OCRv4 EN ONNX first
    let light = execute_ppocr_crop(crop);
    if light.status != "error" && is_plausible_latin_ocr(&light.edited_text, light.confidence) {
        return light;
    }

    // 2) Fallback to Windows OCR with requested language (e.g. ja / ko / zh-Hans / en-US)
    let fallback = execute_winocr_crop(crop, &bcp);
    if !fallback.edited_text.trim().is_empty() {
        return fallback;
    }

    // 3) If CJK Windows OCR returned empty (e.g. language pack missing or small English glyph), try en-US
    if !bcp.is_empty() && !bcp.eq_ignore_ascii_case("en-US") {
        let en_fallback = execute_winocr_crop(crop, "en-US");
        if !en_fallback.edited_text.trim().is_empty() {
            return en_fallback;
        }
    }

    // 4) Keep any non-empty PP-OCRv4 reading if Windows OCR found nothing
    if !light.edited_text.trim().is_empty() {
        return light;
    }
    fallback
}

fn ensure_text_regions_for_bubbles(page: &mut PageRecord) {
    let mut existing_by_bubble: HashSet<String> = page
        .text_regions
        .iter()
        .filter_map(|r| r.bubble_id.clone())
        .collect();
    for b in &page.bubbles {
        if b.excluded.unwrap_or(false) || existing_by_bubble.contains(&b.id) {
            continue;
        }
        let rid = format!("tr_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        page.text_regions.push(TextRegionDto {
            id: rid.clone(),
            rect: b.rect,
            text: String::new(),
            bubble_id: Some(b.id.clone()),
            origin: Some(b.source.clone()),
            source_edited: Some(false),
            kind: b.kind.clone(),
            direction: "unspecified".to_string(),
            ocr: None,
            shape: b.shape.clone(),
            corner_radius: b.corner_radius,
        });
        page.reading_order.push(rid);
        existing_by_bubble.insert(b.id.clone());
    }
}

fn ordered_region_indices(page: &PageRecord) -> Vec<usize> {
    let mut rank: HashMap<&str, usize> = HashMap::new();
    for (idx, rid) in page.reading_order.iter().enumerate() {
        rank.insert(rid.as_str(), idx);
    }
    let mut idxs: Vec<usize> = (0..page.text_regions.len()).collect();
    idxs.sort_by_key(|&i| {
        rank.get(page.text_regions[i].id.as_str())
            .copied()
            .unwrap_or(usize::MAX - page.text_regions.len() + i)
    });
    idxs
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
    payload: Option<Json<OcrPayload>>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let (crop, prov, lang) = {
        let guard = st.store.read().unwrap();
        let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let Some(tr) = page.text_regions.iter().find(|r| r.id == id) else {
            return api_error(StatusCode::NOT_FOUND, "TextRegion tidak ditemukan.");
        };
        let p = payload
            .as_ref()
            .and_then(|j| j.provider.clone())
            .unwrap_or_else(|| "auto".to_string());
        let l = payload.as_ref().and_then(|j| j.language.clone());
        (crop_rgb(&page.source, tr.rect), p, l)
    };

    let ocr_res =
        tokio::task::spawn_blocking(move || execute_crop_ocr(&crop, &prov, lang.as_deref())).await;
    let proposal = match ocr_res {
        Ok(p) => p,
        Err(e) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("OCR worker failed: {e}"),
            )
        }
    };

    {
        let mut guard = st.store.write().unwrap();
        if let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) {
            page.push_undo_meta();
            if let Some(tr) = page.text_regions.iter_mut().find(|r| r.id == id) {
                if !proposal.edited_text.is_empty() && tr.text.trim().is_empty() {
                    tr.text = proposal.edited_text.clone();
                }
                tr.ocr = Some(proposal);
            }
            page.revision += 1;
            page.dirty = true;
        }
    }
    Json(st.public_state(false, false, false)).into_response()
}

pub(crate) async fn ocr_bubble(
    State(st): State<ServerState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    payload: Option<Json<OcrPayload>>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let (crop, prov, lang, rect) = {
        let guard = st.store.read().unwrap();
        let Some(page) = guard.chapter.as_ref().and_then(|c| c.active_page()) else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let Some(b) = page.bubbles.iter().find(|b| b.id == id) else {
            return api_error(StatusCode::NOT_FOUND, "Bubble tidak ditemukan.");
        };
        let p = payload
            .as_ref()
            .and_then(|j| j.provider.clone())
            .unwrap_or_else(|| "auto".to_string());
        let l = payload.as_ref().and_then(|j| j.language.clone());
        (crop_rgb(&page.source, b.rect), p, l, b.rect)
    };

    let ocr_res =
        tokio::task::spawn_blocking(move || execute_crop_ocr(&crop, &prov, lang.as_deref())).await;
    let proposal = match ocr_res {
        Ok(p) => p,
        Err(e) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("OCR worker failed: {e}"),
            )
        }
    };

    {
        let mut guard = st.store.write().unwrap();
        if let Some(page) = guard.chapter.as_mut().and_then(|c| c.active_page_mut()) {
            page.push_undo_meta();
            if let Some(tr) = page
                .text_regions
                .iter_mut()
                .find(|r| r.bubble_id.as_deref() == Some(id.as_str()))
            {
                if !proposal.edited_text.is_empty() && tr.text.trim().is_empty() {
                    tr.text = proposal.edited_text.clone();
                }
                tr.ocr = Some(proposal);
            } else {
                let rid = format!("tr_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
                let text = proposal.edited_text.clone();
                page.text_regions.push(TextRegionDto {
                    id: rid.clone(),
                    rect,
                    text,
                    bubble_id: Some(id),
                    origin: Some("manual".to_string()),
                    source_edited: Some(false),
                    kind: "Speech Bubble".to_string(),
                    direction: "unspecified".to_string(),
                    ocr: Some(proposal),
                    shape: Some("rect".to_string()),
                    corner_radius: None,
                });
                page.reading_order.push(rid);
            }
            page.revision += 1;
            page.dirty = true;
        }
    }
    Json(st.public_state(false, false, false)).into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OcrReviewPayload {
    #[serde(default, alias = "text")]
    edited_text: Option<String>,
    #[serde(default, alias = "status")]
    decision: Option<String>,
    #[serde(default)]
    replace_existing: Option<bool>,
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
        if !page.text_regions.iter().any(|r| r.id == id) {
            return api_error(StatusCode::NOT_FOUND, "TextRegion tidak ditemukan.");
        }
        page.push_undo_meta();
        if let Some(tr) = page.text_regions.iter_mut().find(|r| r.id == id) {
            let decision = payload.decision.unwrap_or_else(|| "Accepted".to_string());
            let is_rejected = decision.eq_ignore_ascii_case("rejected");
            if let Some(ref mut ocr) = tr.ocr {
                ocr.status = decision.clone();
                if let Some(ref t) = payload.edited_text {
                    ocr.edited_text = t.clone();
                }
            }
            if !is_rejected {
                let replace = payload.replace_existing.unwrap_or(true);
                if let Some(t) = payload.edited_text {
                    if replace || tr.text.trim().is_empty() {
                        tr.text = t;
                        tr.source_edited = Some(true);
                    }
                } else if let Some(ref ocr) = tr.ocr {
                    if replace || tr.text.trim().is_empty() {
                        tr.text = ocr.edited_text.clone();
                    }
                }
            }
        }
        page.revision += 1;
        page.dirty = true;
    }
    Json(st.public_state(false, false, false)).into_response()
}

pub(crate) async fn translation_capabilities(
    State(st): State<ServerState>,
    headers: HeaderMap,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let cfg = load_settings();
    Json(capabilities_json(&cfg, None, false)).into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TranslationSettingsPayload {
    #[serde(default, alias = "provider")]
    provider_name: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default, alias = "apiKey")]
    key: Option<String>,
    #[serde(default)]
    lang_pair: Option<String>,
    #[serde(default)]
    style: Option<String>,
    #[serde(default)]
    prompt_preset: Option<String>,
    #[serde(default)]
    custom_prompt: Option<String>,
    #[serde(default)]
    translation_mode: Option<String>,
    #[serde(default)]
    remember_key: Option<bool>,
    #[serde(default)]
    auto_pick_cheapest: Option<bool>,
    #[serde(default)]
    model_strategy: Option<String>,
    #[serde(default)]
    clear: Option<bool>,
    #[serde(default)]
    skip_verify: Option<bool>,
    #[serde(default)]
    discover_models: Option<bool>,
    #[serde(default)]
    prefer_cheapest: Option<bool>,
}

pub(crate) async fn update_translation_settings(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<TranslationSettingsPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let started = Instant::now();
    let mut cfg = load_settings();

    if payload.clear == Some(true) {
        cfg.set_key("");
        cfg.available_models.clear();
        cache_clear();
        if let Err(e) = save_settings(&cfg) {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, e);
        }
        return Json(capabilities_json(&cfg, Some(started.elapsed().as_millis() as u64), false))
            .into_response();
    }

    let prev_provider = cfg.provider_name.clone();
    if let Some(p) = payload.provider_name {
        let low = p.trim().to_ascii_lowercase();
        if !low.is_empty() {
            cfg.provider_name = low;
        }
    }
    let provider_changed = cfg.provider_name != prev_provider;
    if provider_changed {
        cfg.available_models.clear();
        if payload.model.as_deref().unwrap_or("").trim().is_empty() {
            cfg.model = default_model_for_provider(&cfg.provider_name).to_string();
        }
    }
    if let Some(rem) = payload.remember_key {
        cfg.remember_key = rem;
    }
    let mut user_specified_model = false;
    if let Some(m) = payload.model {
        let t = m.trim();
        if !t.is_empty() {
            cfg.model = normalize_model_id(Some(t), default_model_for_provider(&cfg.provider_name));
            user_specified_model = true;
        }
    }
    if let Some(lp) = payload.lang_pair {
        if !lp.trim().is_empty() {
            cfg.lang_pair = lp.trim().to_string();
        }
    }
    if let Some(s) = payload.style {
        cfg.style = s;
    }
    if let Some(pp) = payload.prompt_preset {
        cfg.prompt_preset = pp;
    }
    if let Some(cp) = payload.custom_prompt {
        cfg.custom_prompt = cp;
    }
    if let Some(tm) = payload.translation_mode {
        cfg.translation_mode = tm;
    }
    if let Some(ac) = payload.auto_pick_cheapest {
        cfg.auto_pick_cheapest = ac;
    } else if user_specified_model {
        cfg.auto_pick_cheapest = false;
    }
    if let Some(ms) = payload.model_strategy {
        cfg.model_strategy = ms;
    } else if user_specified_model {
        cfg.model_strategy = "manual".to_string();
    }
    if let Some(k) = payload.key {
        if !k.trim().is_empty() {
            cfg.set_key(&k);
        }
    }

    let mut model_adjusted = false;
    let should_discover = payload.discover_models.unwrap_or(false)
        || (!payload.skip_verify.unwrap_or(true) && !cfg.effective_key().is_empty());
    if should_discover {
        let key = cfg.effective_key();
        if !key.is_empty() {
            let discovered = match cfg.provider_name.as_str() {
                "gemini" => discover_gemini_models(&key).await,
                "openai" | "deepseek" => discover_openai_models(&key, &cfg.provider_name).await,
                _ => Ok(Vec::new()),
            };
            match discovered {
                Ok(models) if !models.is_empty() => {
                    cfg.available_models = models.clone();
                    let explicit_prefer_cheap = payload.prefer_cheapest == Some(true);
                    let prefer_cheap = if user_specified_model {
                        explicit_prefer_cheap
                    } else {
                        payload.prefer_cheapest.unwrap_or(cfg.auto_pick_cheapest)
                    };
                    if prefer_cheap || !models.contains(&cfg.model) {
                        if let Some(best) = resolve_provider_cheapest(&models, &cfg.provider_name) {
                            if best != cfg.model {
                                cfg.model = best;
                                model_adjusted = true;
                            }
                        }
                    }
                }
                Ok(_) => {}
                Err(err) if !payload.skip_verify.unwrap_or(true) => {
                    return api_error(StatusCode::BAD_GATEWAY, err);
                }
                Err(_) => {}
            }
        }
    }

    cfg.endpoint_model = cfg.model.clone();
    if let Err(e) = save_settings(&cfg) {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, e);
    }

    Json(capabilities_json(
        &cfg,
        Some(started.elapsed().as_millis() as u64),
        model_adjusted,
    ))
    .into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelsPayload {
    #[serde(default, alias = "provider")]
    provider_name: Option<String>,
    #[serde(default, alias = "apiKey")]
    key: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    lang_pair: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    style: Option<String>,
    #[serde(default)]
    prefer_cheapest: Option<bool>,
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
        .provider_name
        .unwrap_or_else(|| cfg.provider_name.clone())
        .trim()
        .to_ascii_lowercase();
    let key = payload
        .key
        .filter(|k| !k.trim().is_empty())
        .unwrap_or_else(|| {
            if provider == cfg.provider_name {
                cfg.effective_key()
            } else {
                String::new()
            }
        });
    if key.trim().is_empty() {
        return api_error(StatusCode::CONFLICT, "API key belum diisi.");
    }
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
                "providerName": provider,
                "models": models,
                "availableModels": models,
                "recommendedCheapest": recommended
            }))
            .into_response()
        }
        Err(e) => api_error(StatusCode::BAD_GATEWAY, e),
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
    let started = Instant::now();
    let mut cfg = load_settings();
    let provider = payload
        .provider_name
        .unwrap_or_else(|| cfg.provider_name.clone())
        .trim()
        .to_ascii_lowercase();
    let key = payload
        .key
        .filter(|k| !k.trim().is_empty())
        .unwrap_or_else(|| {
            if provider == cfg.provider_name {
                cfg.effective_key()
            } else {
                String::new()
            }
        });
    if key.trim().is_empty() {
        return api_error(StatusCode::CONFLICT, "Masukkan API key terlebih dahulu sebelum menguji koneksi.");
    }

    let res = match provider.as_str() {
        "gemini" => discover_gemini_models(&key).await,
        "openai" | "deepseek" => discover_openai_models(&key, &provider).await,
        other => Err(format!("Unsupported translation provider: {other}")),
    };
    match res {
        Ok(models) => {
            let requested_model = payload
                .model
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| {
                    if provider == cfg.provider_name {
                        cfg.model.clone()
                    } else {
                        default_model_for_provider(&provider).to_string()
                    }
                });
            let mut resolved = normalize_model_id(
                Some(&requested_model),
                default_model_for_provider(&provider),
            );
            let mut model_adjusted = false;
            if !models.is_empty() {
                let prefer_cheap = payload.prefer_cheapest.unwrap_or(false);
                if prefer_cheap || !models.contains(&resolved) {
                    if let Some(best) = resolve_provider_cheapest(&models, &provider) {
                        if best != resolved {
                            resolved = best;
                            model_adjusted = true;
                        }
                    }
                }
            }
            if provider == cfg.provider_name && !models.is_empty() {
                cfg.available_models = models.clone();
                cfg.endpoint_model = resolved.clone();
                let _ = save_settings(&cfg);
            }
            let latency_ms = started.elapsed().as_millis() as u64;
            Json(json!({
                "ok": true,
                "provider": provider,
                "providerName": provider,
                "model": resolved,
                "endpointModel": resolved,
                "availableModels": models,
                "modelCount": models.len(),
                "modelAdjusted": model_adjusted,
                "latencyMs": latency_ms
            }))
            .into_response()
        }
        Err(e) => api_error(StatusCode::BAD_GATEWAY, e),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PreviewLinePayload {
    text: String,
    #[serde(default, alias = "provider")]
    provider_name: Option<String>,
    #[serde(default, alias = "apiKey")]
    key: Option<String>,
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
    let started = Instant::now();
    let cfg = load_settings();
    let provider = payload
        .provider_name
        .unwrap_or_else(|| cfg.provider_name.clone())
        .trim()
        .to_ascii_lowercase();
    let api_key = payload
        .key
        .filter(|k| !k.trim().is_empty())
        .unwrap_or_else(|| {
            if provider == cfg.provider_name {
                cfg.effective_key()
            } else {
                String::new()
            }
        });
    if api_key.trim().is_empty() {
        return api_error(StatusCode::CONFLICT, "API key belum diisi.");
    }
    let res = translate_text_batch(TranslateBatchInput {
        provider: provider.clone(),
        api_key,
        model: payload.model.or_else(|| {
            Some(if provider == cfg.provider_name {
                cfg.model.clone()
            } else {
                default_model_for_provider(&provider).to_string()
            })
        }),
        lang_pair: payload.lang_pair.or(Some(cfg.lang_pair.clone())),
        style: payload.style.or(Some(cfg.effective_style())),
        texts: vec![payload.text],
        context: Vec::new(),
    })
    .await;
    match res {
        Ok(out) => Json(json!({
            "ok": true,
            "translated": out.translations.into_iter().next().unwrap_or_default(),
            "model": out.model,
            "cached": out.cached_count > 0,
            "latencyMs": started.elapsed().as_millis() as u64
        }))
        .into_response(),
        Err(e) => api_error(StatusCode::BAD_GATEWAY, e),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GlossaryTermDto {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub target: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SeriesGlossaryDto {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub pronouns_note: String,
    #[serde(default)]
    pub terms: Vec<GlossaryTermDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GlossaryStoreDto {
    #[serde(default)]
    pub active_id: Option<String>,
    #[serde(default)]
    pub series: Vec<SeriesGlossaryDto>,
}

fn glossaries_file_path() -> PathBuf {
    crate::backend::writable_data_dir().join("glossaries.json")
}

pub(crate) fn load_glossary_store() -> GlossaryStoreDto {
    let path = glossaries_file_path();
    std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<GlossaryStoreDto>(&b).ok())
        .unwrap_or_default()
}

pub(crate) fn save_glossary_store(store: &GlossaryStoreDto) -> Result<(), String> {
    let path = glossaries_file_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Gagal membuat folder glosarium: {e}"))?;
    }
    let bytes = serde_json::to_vec_pretty(store)
        .map_err(|e| format!("Gagal serialisasi glosarium: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, &bytes).map_err(|e| format!("Gagal menulis glosarium: {e}"))?;
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }
    std::fs::rename(&tmp, &path).map_err(|e| format!("Gagal menyimpan glosarium: {e}"))?;
    Ok(())
}

pub(crate) fn match_active_glossary<'a>(
    store: &'a GlossaryStoreDto,
    chapter_hint: Option<&str>,
) -> Option<&'a SeriesGlossaryDto> {
    if store.active_id.as_deref() == Some("__none__") {
        return None;
    }
    if let Some(ref aid) = store.active_id {
        if !aid.trim().is_empty() && aid != "__auto__" {
            if let Some(found) = store.series.iter().find(|s| s.id == *aid) {
                return Some(found);
            }
        }
    }
    let hint = chapter_hint.unwrap_or("").trim().to_ascii_lowercase();
    if hint.is_empty() {
        return None;
    }
    store.series.iter().find(|s| {
        let name_low = s.name.trim().to_ascii_lowercase();
        if name_low.len() >= 2 && hint.contains(&name_low) {
            return true;
        }
        s.keywords.iter().any(|kw| {
            let k = kw.trim().to_ascii_lowercase();
            k.len() >= 2 && hint.contains(&k)
        })
    })
}

pub(crate) fn format_glossary_prompt_block(series: &SeriesGlossaryDto) -> Option<String> {
    let mut lines = Vec::new();
    let pnote = series.pronouns_note.trim();
    if !pnote.is_empty() {
        lines.push(format!("- Aturan panggilan/gaya: {pnote}"));
    }
    for t in &series.terms {
        let src = t.source.trim();
        let dst = t.target.trim();
        if src.is_empty() || dst.is_empty() {
            continue;
        }
        let note = t.note.trim();
        if note.is_empty() {
            lines.push(format!("- \"{src}\" => \"{dst}\""));
        } else {
            lines.push(format!("- \"{src}\" => \"{dst}\" ({note})"));
        }
    }
    if lines.is_empty() {
        return None;
    }
    Some(format!(
        "GLOSARIUM WAJIB ({}):\n{}",
        series.name.trim(),
        lines.join("\n")
    ))
}

fn active_chapter_glossary_hint(st: &ServerState) -> (Option<String>, Option<String>) {
    let guard = st.store.read().unwrap();
    let Some(ref ch) = guard.chapter else {
        return (None, None);
    };
    let name = ch.project_name.clone().or_else(|| {
        ch.active_page().map(|p| p.name.clone())
    });
    let combined = match (&name, &ch.saved_path) {
        (Some(n), Some(p)) => Some(format!("{n} {p}")),
        (Some(n), None) => Some(n.clone()),
        (None, Some(p)) => Some(p.clone()),
        (None, None) => None,
    };
    (name, combined)
}

pub(crate) async fn get_glossaries(
    State(st): State<ServerState>,
    headers: HeaderMap,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let store = load_glossary_store();
    let (chapter_name, hint) = active_chapter_glossary_hint(&st);
    let matched_id = match_active_glossary(&store, hint.as_deref()).map(|s| s.id.clone());
    Json(json!({
        "activeId": store.active_id,
        "series": store.series,
        "matchedSeriesId": matched_id,
        "activeChapterName": chapter_name
    }))
    .into_response()
}

pub(crate) async fn save_glossaries(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(mut store): Json<GlossaryStoreDto>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    for s in &mut store.series {
        if s.id.trim().is_empty() {
            s.id = format!("gl_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        }
        s.name = s.name.trim().to_string();
        s.pronouns_note = s.pronouns_note.trim().to_string();
        s.keywords = s
            .keywords
            .iter()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())
            .collect();
        s.terms.retain(|t| !t.source.trim().is_empty() || !t.target.trim().is_empty());
    }
    if let Err(e) = save_glossary_store(&store) {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    let (chapter_name, hint) = active_chapter_glossary_hint(&st);
    let matched_id = match_active_glossary(&store, hint.as_deref()).map(|s| s.id.clone());
    Json(json!({
        "ok": true,
        "activeId": store.active_id,
        "series": store.series,
        "matchedSeriesId": matched_id,
        "activeChapterName": chapter_name
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TranslateStartPayload {
    #[serde(default)]
    page_id: Option<String>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    bubble_id: Option<String>,
    #[serde(default)]
    region_id: Option<String>,
    #[serde(default)]
    text_only: Option<bool>,
    #[serde(default)]
    only_empty_or_changed: Option<bool>,
}

struct TranslateTargetRow {
    region_id: String,
    bubble_id: Option<String>,
    rect: [i32; 4],
    existing_text: String,
    crop: RgbImage,
}

pub(crate) async fn translation_start(
    State(st): State<ServerState>,
    headers: HeaderMap,
    payload: Option<Json<TranslateStartPayload>>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let req = payload.map(|Json(p)| p).unwrap_or_default();
    let cfg = load_settings();
    let api_key = cfg.effective_key();
    if api_key.trim().is_empty() {
        return api_error(
            StatusCode::CONFLICT,
            "Konfigurasi API key terjemahan terlebih dahulu di Pengaturan.",
        );
    }

    let scope = req.scope.unwrap_or_else(|| "page".to_string());
    let text_only = req.text_only.unwrap_or(false);
    let only_empty_or_changed = req.only_empty_or_changed.unwrap_or(true);

    // Collect pages & target regions across scope ('bubble' | 'text' | 'page' | 'chapter')
    let (page_targets, page_contexts) = {
        let mut guard = st.store.write().unwrap();
        if guard
            .job
            .as_ref()
            .map(|j| matches!(j.status.as_str(), "queued" | "running"))
            .unwrap_or(false)
        {
            return api_error(StatusCode::CONFLICT, "Pekerjaan lain masih berjalan.");
        }
        let Some(ref mut ch) = guard.chapter else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada chapter aktif.");
        };
        if let Some(ref pid) = req.page_id {
            if scope != "chapter" && pid != &ch.active_page_id {
                return api_error(StatusCode::CONFLICT, "Halaman aktif berubah sebelum terjemahan dimulai.");
            }
        }
        let page_ids: Vec<String> = if scope == "chapter" {
            ch.page_order.clone()
        } else {
            vec![ch.active_page_id.clone()]
        };

        let mut rows_by_page: Vec<(String, Option<String>, Vec<TranslateTargetRow>)> = Vec::new();
        let mut initial_ctx: Vec<(String, String)> = Vec::new();

        for pid in page_ids {
            let Some(page) = ch.pages.get_mut(&pid) else {
                continue;
            };
            if !text_only {
                ensure_text_regions_for_bubbles(page);
            }
            let excluded_bubbles: HashSet<String> = page
                .bubbles
                .iter()
                .filter(|b| b.excluded.unwrap_or(false))
                .map(|b| b.id.clone())
                .collect();
            let locked_regions: HashSet<String> = page
                .dialogues
                .iter()
                .filter(|d| d.locked.unwrap_or(false))
                .filter_map(|d| d.source_region_id.clone())
                .collect();
            let already_translated: HashSet<String> = page
                .dialogues
                .iter()
                .filter(|d| !d.text.trim().is_empty())
                .filter_map(|d| d.source_region_id.clone())
                .collect();

            // Gather existing translations for rolling context
            for r in &page.text_regions {
                if !r.text.trim().is_empty() {
                    if let Some(d) = page
                        .dialogues
                        .iter()
                        .find(|d| d.source_region_id.as_deref() == Some(r.id.as_str()) && !d.text.trim().is_empty())
                    {
                        initial_ctx.push((r.text.clone(), d.text.clone()));
                    }
                }
            }

            let ordered = ordered_region_indices(page);
            let mut page_rows = Vec::new();
            for idx in ordered {
                let r = &page.text_regions[idx];
                if let Some(ref bid) = r.bubble_id {
                    if excluded_bubbles.contains(bid) {
                        continue;
                    }
                }
                if locked_regions.contains(&r.id) {
                    continue;
                }
                match scope.as_str() {
                    "bubble" => {
                        if req.bubble_id.as_deref() != r.bubble_id.as_deref() {
                            continue;
                        }
                    }
                    "text" => {
                        if req.region_id.as_deref() != Some(r.id.as_str()) {
                            continue;
                        }
                    }
                    _ => {
                        if text_only && r.bubble_id.is_some() {
                            continue;
                        }
                        let source_changed = r.source_edited.unwrap_or(false);
                        if only_empty_or_changed && !source_changed && already_translated.contains(&r.id) {
                            continue;
                        }
                    }
                }
                page_rows.push(TranslateTargetRow {
                    region_id: r.id.clone(),
                    bubble_id: r.bubble_id.clone(),
                    rect: r.rect,
                    existing_text: r.text.trim().to_string(),
                    crop: crop_rgb(&page.source, r.rect),
                });
            }
            if !page_rows.is_empty() {
                let page_b64 = encode_rgb_jpeg_b64(&page.source, 1024, 72);
                rows_by_page.push((pid, page_b64, page_rows));
            }
        }
        (rows_by_page, initial_ctx)
    };

    let total_regions: usize = page_targets.iter().map(|(_, _, r)| r.len()).sum();
    let total_pages = page_targets.len().max(1);
    let job_id = uuid::Uuid::new_v4().simple().to_string();
    let started_ms = now_epoch_ms();
    st.cancel_flag.store(false, Ordering::SeqCst);

    if total_regions == 0 {
        let done_job = JobDto {
            id: job_id,
            kind: "translate".to_string(),
            status: "done".to_string(),
            progress: 1.0,
            stage: Some("done".to_string()),
            started_at: Some(started_ms),
            message: Some("Tidak ada balon baru untuk diterjemahkan.".to_string()),
            result: Some(json!({
                "translatedRegions": 0,
                "unreadableRegions": 0
            })),
            ..Default::default()
        };
        st.publish_job(Some(done_job.clone()));
        return Json(done_job).into_response();
    }

    let engine_lbl = format!("{} · {}", cfg.provider_name, cfg.model);
    let initial = JobDto {
        id: job_id.clone(),
        kind: "translate".to_string(),
        status: "running".to_string(),
        progress: 0.05,
        stage: Some("translate".to_string()),
        phase: Some("translate".to_string()),
        phase_label: Some("Preparing translation".to_string()),
        item_current: Some(0),
        item_total: Some(total_regions),
        item_unit: Some("region".to_string()),
        page_current: Some(1),
        page_total: Some(total_pages),
        engine_label: Some(engine_lbl.clone()),
        started_at: Some(started_ms),
        editing_allowed: Some(false),
        current_page_id: page_targets.first().map(|(pid, _, _)| pid.clone()),
        message: Some(format!(
            "Translating {total_regions} region(s) via {}...",
            cfg.provider_name
        )),
        ..Default::default()
    };
    st.publish_job(Some(initial.clone()));

    let st_bg = st.clone();
    let (_, chapter_hint_for_glossary) = active_chapter_glossary_hint(&st);
    let active_glossary_block = {
        let gstore = load_glossary_store();
        match_active_glossary(&gstore, chapter_hint_for_glossary.as_deref())
            .and_then(format_glossary_prompt_block)
    };
    tokio::spawn(async move {
        let mut translated_total = 0usize;
        let mut unreadable_total = 0usize;
        let mut done_items = 0usize;
        let mut rolling_ctx = page_contexts;
        let mut first_error: Option<String> = None;
        let supports_vision = matches!(cfg.provider_name.as_str(), "gemini" | "openai");
        let ocr_lang = infer_source_lang_from_pair(&cfg.lang_pair);
        let mut eff_style = cfg.effective_style();
        if let Some(ref gblock) = active_glossary_block {
            if eff_style.trim().is_empty() {
                eff_style = gblock.clone();
            } else {
                eff_style = format!("{eff_style}\n\n{gblock}");
            }
        }

        for (p_idx, (pid, page_b64, rows)) in page_targets.into_iter().enumerate() {
            if st_bg.cancel_flag.load(Ordering::SeqCst) {
                st_bg.publish_job(Some(JobDto {
                    id: job_id,
                    kind: "translate".to_string(),
                    status: "cancelled".to_string(),
                    progress: 1.0,
                    cancel_requested: true,
                    stage: Some("done".to_string()),
                    started_at: Some(started_ms),
                    message: Some("Terjemahan dibatalkan.".to_string()),
                    result: Some(json!({
                        "translatedRegions": translated_total,
                        "unreadableRegions": unreadable_total
                    })),
                    ..Default::default()
                }));
                return;
            }

            st_bg.publish_job(Some(JobDto {
                id: job_id.clone(),
                kind: "translate".to_string(),
                status: "running".to_string(),
                progress: (0.08 + 0.85 * (done_items as f32 / total_regions.max(1) as f32)).min(0.95),
                stage: Some("translate".to_string()),
                phase: Some("translate".to_string()),
                phase_label: Some(format!("Page {}/{}", p_idx + 1, total_pages)),
                item_current: Some(done_items),
                item_total: Some(total_regions),
                item_unit: Some("region".to_string()),
                page_current: Some(p_idx + 1),
                page_total: Some(total_pages),
                engine_label: Some(engine_lbl.clone()),
                started_at: Some(started_ms),
                editing_allowed: Some(false),
                current_page_id: Some(pid.clone()),
                message: Some(format!(
                    "Translating page {}/{} ({} regions)...",
                    p_idx + 1,
                    total_pages,
                    rows.len()
                )),
                ..Default::default()
            }));

            let mut text_rows: Vec<TranslateTargetRow> = Vec::new();
            let mut crop_rows: Vec<TranslateTargetRow> = Vec::new();
            for row in rows {
                if row.existing_text.is_empty() {
                    crop_rows.push(row);
                } else {
                    text_rows.push(row);
                }
            }

            // Output tuples: (region_id, bubble_id, rect, recognized_source_opt, translated_text)
            let mut page_updates: Vec<(String, Option<String>, [i32; 4], Option<String>, String)> =
                Vec::new();

            // 1. Handle regions that already have source text (batched by 32)
            for chunk in text_rows.chunks(32) {
                if st_bg.cancel_flag.load(Ordering::SeqCst) {
                    break;
                }
                let texts: Vec<String> = chunk.iter().map(|r| r.existing_text.clone()).collect();
                match translate_text_batch(TranslateBatchInput {
                    provider: cfg.provider_name.clone(),
                    api_key: api_key.clone(),
                    model: Some(cfg.model.clone()),
                    lang_pair: Some(cfg.lang_pair.clone()),
                    style: Some(eff_style.clone()),
                    texts,
                    context: rolling_ctx.clone(),
                })
                .await
                {
                    Ok(out) => {
                        for (row, tx) in chunk.iter().zip(out.translations.into_iter()) {
                            let trimmed = tx.trim().to_string();
                            if !trimmed.is_empty() {
                                rolling_ctx.push((row.existing_text.clone(), trimmed.clone()));
                                page_updates.push((
                                    row.region_id.clone(),
                                    row.bubble_id.clone(),
                                    row.rect,
                                    None,
                                    trimmed,
                                ));
                                translated_total += 1;
                            } else {
                                unreadable_total += 1;
                            }
                        }
                    }
                    Err(err) => {
                        if first_error.is_none() {
                            first_error = Some(err);
                        }
                    }
                }
                done_items += chunk.len();
            }

            // 2. Handle empty-text regions via Vision OCR+Translate (Gemini/OpenAI) or Local OCR + Translate (DeepSeek)
            if !crop_rows.is_empty() && !st_bg.cancel_flag.load(Ordering::SeqCst) {
                if supports_vision {
                    for chunk in crop_rows.chunks(20) {
                        if st_bg.cancel_flag.load(Ordering::SeqCst) {
                            break;
                        }
                        let mut encoded: Vec<(usize, String)> = Vec::with_capacity(chunk.len());
                        for (i, row) in chunk.iter().enumerate() {
                            let b64 = encode_rgb_jpeg_b64(&row.crop, 640, 86).unwrap_or_default();
                            encoded.push((i, b64));
                        }
                        match read_and_translate_vision_batch(
                            &cfg.provider_name,
                            &api_key,
                            &cfg.model,
                            Some(&cfg.lang_pair),
                            &eff_style,
                            &encoded,
                            page_b64.as_deref(),
                            &rolling_ctx,
                        )
                        .await
                        {
                            Ok(pairs) => {
                                for (row, (src, tx)) in chunk.iter().zip(pairs.into_iter()) {
                                    let clean_src = src.trim().to_string();
                                    let clean_tx = tx.trim().to_string();
                                    if !clean_tx.is_empty() {
                                        if !clean_src.is_empty() {
                                            rolling_ctx.push((clean_src.clone(), clean_tx.clone()));
                                        }
                                        page_updates.push((
                                            row.region_id.clone(),
                                            row.bubble_id.clone(),
                                            row.rect,
                                            if clean_src.is_empty() {
                                                None
                                            } else {
                                                Some(clean_src)
                                            },
                                            clean_tx,
                                        ));
                                        translated_total += 1;
                                    } else {
                                        unreadable_total += 1;
                                    }
                                }
                            }
                            Err(err) => {
                                if first_error.is_none() {
                                    first_error = Some(err);
                                }
                            }
                        }
                        done_items += chunk.len();
                    }
                } else {
                    // Non-vision provider (DeepSeek): local OCR first, then translate recognized texts
                    let mut recognized_rows: Vec<(TranslateTargetRow, String)> = Vec::new();
                    for row in crop_rows {
                        if st_bg.cancel_flag.load(Ordering::SeqCst) {
                            break;
                        }
                        let crop_clone = row.crop.clone();
                        let lang_str = ocr_lang.to_string();
                        let prov_str = "auto";
                        let prop = tokio::task::spawn_blocking(move || {
                            execute_crop_ocr(&crop_clone, prov_str, Some(&lang_str))
                        })
                        .await
                        .ok();
                        let txt = prop
                            .map(|p| p.edited_text.trim().to_string())
                            .unwrap_or_default();
                        if txt.is_empty() {
                            unreadable_total += 1;
                            done_items += 1;
                        } else {
                            recognized_rows.push((row, txt));
                        }
                    }
                    for chunk in recognized_rows.chunks(32) {
                        let texts: Vec<String> = chunk.iter().map(|(_, t)| t.clone()).collect();
                        match translate_text_batch(TranslateBatchInput {
                            provider: cfg.provider_name.clone(),
                            api_key: api_key.clone(),
                            model: Some(cfg.model.clone()),
                            lang_pair: Some(cfg.lang_pair.clone()),
                            style: Some(eff_style.clone()),
                            texts,
                            context: rolling_ctx.clone(),
                        })
                        .await
                        {
                            Ok(out) => {
                                for ((row, src), tx) in chunk.iter().zip(out.translations.into_iter())
                                {
                                    let clean_tx = tx.trim().to_string();
                                    if !clean_tx.is_empty() {
                                        rolling_ctx.push((src.clone(), clean_tx.clone()));
                                        page_updates.push((
                                            row.region_id.clone(),
                                            row.bubble_id.clone(),
                                            row.rect,
                                            Some(src.clone()),
                                            clean_tx,
                                        ));
                                        translated_total += 1;
                                    } else {
                                        unreadable_total += 1;
                                    }
                                }
                            }
                            Err(err) => {
                                if first_error.is_none() {
                                    first_error = Some(err);
                                }
                            }
                        }
                        done_items += chunk.len();
                    }
                }
            }

            if !page_updates.is_empty() {
                let mut guard = st_bg.store.write().unwrap();
                if let Some(page) = guard
                    .chapter
                    .as_mut()
                    .and_then(|c| c.pages.get_mut(&pid))
                {
                    page.push_undo_meta();
                    for (rid, bid, rect, opt_src, translated) in page_updates {
                        if let Some(tr) = page.text_regions.iter_mut().find(|r| r.id == rid) {
                            tr.source_edited = Some(false);
                            if let Some(src_txt) = opt_src {
                                if tr.text.trim().is_empty() {
                                    tr.text = src_txt.clone();
                                }
                                tr.ocr = Some(OcrProposalDto {
                                    status: "Accepted".to_string(),
                                    raw_text: src_txt.clone(),
                                    edited_text: src_txt,
                                    confidence: Some(0.92),
                                    provider: cfg.provider_name.clone(),
                                    model_id: cfg.model.clone(),
                                    device: "cloud".to_string(),
                                    warnings: Vec::new(),
                                });
                            }
                        }
                        if let Some(existing) = page
                            .dialogues
                            .iter_mut()
                            .find(|d| d.source_region_id.as_deref() == Some(rid.as_str()))
                        {
                            if !existing.locked.unwrap_or(false) {
                                existing.text = translated;
                            }
                        } else {
                            let (pw, ph) = page.source.dimensions();
                            page.dialogues.push(make_speech_dialogue(
                                translated,
                                bid,
                                Some(rid),
                                rect,
                                pw,
                                ph,
                            ));
                        }
                    }
                    page.revision += 1;
                    page.dirty = true;
                }
            }
        }

        if let Some(err) = first_error {
            if translated_total == 0 {
                st_bg.publish_job(Some(JobDto {
                    id: job_id,
                    kind: "translate".to_string(),
                    status: "failed".to_string(),
                    progress: 1.0,
                    stage: Some("done".to_string()),
                    started_at: Some(started_ms),
                    error: Some(err),
                    result: Some(json!({
                        "translatedRegions": 0,
                        "unreadableRegions": unreadable_total
                    })),
                    ..Default::default()
                }));
                return;
            }
        }

        st_bg.publish_job(Some(JobDto {
            id: job_id,
            kind: "translate".to_string(),
            status: "done".to_string(),
            progress: 1.0,
            stage: Some("done".to_string()),
            phase: Some("done".to_string()),
            item_current: Some(total_regions),
            item_total: Some(total_regions),
            page_current: Some(total_pages),
            page_total: Some(total_pages),
            engine_label: Some(engine_lbl),
            started_at: Some(started_ms),
            editing_allowed: Some(false),
            message: Some(format!("Terjemahan selesai ({translated_total} dialog).")),
            result: Some(json!({
                "translatedRegions": translated_total,
                "unreadableRegions": unreadable_total
            })),
            ..Default::default()
        }));
    });

    Json(initial).into_response()
}

// --- Manual Bridge ([P01-B01]) — 1:1 with engine/backend/manual_bridge.py & ManualBridgeModal.tsx ---

#[derive(Clone)]
struct ManualSlot {
    tag: String,
    page_id: String,
    page_number: usize,
    bubble_number: usize,
    region_id: String,
    bubble_id: Option<String>,
    rect: [i32; 4],
    source_text: String,
    existing_translation: String,
    locked: bool,
}

fn collect_manual_slots(
    ch: &mut crate::server::state::ChapterSession,
    scope: &str,
    include_free_text: bool,
) -> (Vec<ManualSlot>, usize, usize) {
    let active_num = ch
        .page_order
        .iter()
        .position(|id| id == &ch.active_page_id)
        .map(|i| i + 1)
        .unwrap_or(1);
    let page_entries: Vec<(usize, String)> = if scope == "chapter" {
        ch.page_order
            .iter()
            .enumerate()
            .map(|(i, id)| (i + 1, id.clone()))
            .collect()
    } else {
        vec![(active_num, ch.active_page_id.clone())]
    };
    let page_count = page_entries.len();
    let mut slots = Vec::new();

    for (page_num, pid) in page_entries {
        let Some(page) = ch.pages.get_mut(&pid) else {
            continue;
        };
        ensure_text_regions_for_bubbles(page);
        let excluded: HashSet<String> = page
            .bubbles
            .iter()
            .filter(|b| b.excluded.unwrap_or(false))
            .map(|b| b.id.clone())
            .collect();
        let ordered = ordered_region_indices(page);
        let mut b_num = 0usize;
        for idx in ordered {
            let r = &page.text_regions[idx];
            if let Some(ref bid) = r.bubble_id {
                if excluded.contains(bid) {
                    continue;
                }
            }
            if !include_free_text && r.kind.eq_ignore_ascii_case("Free Text") {
                continue;
            }
            // Skip pure ellipsis/symbol-only bubbles (e.g. `⋮⋮⋮⋮`, `......?`, `♪`) so they don't become empty/hallucinated tags
            let trimmed_src = r.text.trim();
            if is_non_lexical_text(trimmed_src)
                || (trimmed_src.is_empty() && is_non_lexical_symbol_crop(&page.source, r.rect))
            {
                continue;
            }
            b_num += 1;
            let tag = format!("P{page_num:02}-B{b_num:02}");
            let dlg = page
                .dialogues
                .iter()
                .find(|d| d.source_region_id.as_deref() == Some(r.id.as_str()));
            slots.push(ManualSlot {
                tag,
                page_id: pid.clone(),
                page_number: page_num,
                bubble_number: b_num,
                region_id: r.id.clone(),
                bubble_id: r.bubble_id.clone(),
                rect: r.rect,
                source_text: r.text.trim().to_string(),
                existing_translation: dlg.map(|d| d.text.trim().to_string()).unwrap_or_default(),
                locked: dlg.and_then(|d| d.locked).unwrap_or(false),
            });
        }
    }
    (slots, page_count, active_num)
}

fn parse_tag_header(line: &str) -> Option<(String, String)> {
    // Strip markdown list bullets / quotes / bold markers before checking [P01-B01]
    let trimmed = line
        .trim()
        .trim_start_matches(|c: char| matches!(c, '-' | '*' | '>' | '•' | '#'))
        .trim()
        .trim_start_matches("**")
        .trim();
    if !trimmed.starts_with('[') {
        return None;
    }
    let close = trimmed.find(']')?;
    let inside = trimmed[1..close].trim().to_ascii_uppercase();
    let rest = trimmed[close + 1..]
        .trim()
        .trim_start_matches("**")
        .trim();
    // Parse P<num>-B<num> (accepts P1-B1, P01-B02, P01_B01, etc.)
    let sep = inside.find(|c| c == '-' || c == '_' || c == ' ')?;
    let p_part = inside[..sep].trim().strip_prefix('P')?;
    let b_part = inside[sep + 1..].trim().strip_prefix('B')?;
    let p_num: usize = p_part.parse().ok()?;
    let b_num: usize = b_part.parse().ok()?;
    let canonical = format!("P{p_num:02}-B{b_num:02}");
    // Strip optional trailing (x:..., y:...) coordinate prefix from inline rest
    let rest_no_coord = if rest.starts_with("(x:") || rest.starts_with("(X:") {
        rest.find(')').map(|i| rest[i + 1..].trim()).unwrap_or(rest)
    } else {
        rest
    };
    let rest_clean = rest_no_coord
        .trim_start_matches(':')
        .trim_start_matches('-')
        .trim()
        .to_string();
    Some((canonical, rest_clean))
}

struct ParsedManualBridge {
    entries: Vec<(String, String)>,
    duplicate_tags: Vec<String>,
    empty_tags: Vec<String>,
}

fn parse_manual_bridge_blocks(raw: &str) -> ParsedManualBridge {
    let mut entries: Vec<(String, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut duplicate_tags: Vec<String> = Vec::new();
    let mut empty_tags: Vec<String> = Vec::new();

    let mut current_tag: Option<String> = None;
    let mut current_lines: Vec<String> = Vec::new();

    let flush = |tag_opt: &mut Option<String>,
                 lines: &mut Vec<String>,
                 entries: &mut Vec<(String, String)>,
                 seen: &mut HashSet<String>,
                 dups: &mut Vec<String>,
                 empties: &mut Vec<String>| {
        if let Some(tag) = tag_opt.take() {
            let body = lines
                .iter()
                .map(|l| l.trim_end())
                .collect::<Vec<_>>()
                .join("\n")
                .trim()
                .to_string();
            lines.clear();
            if !seen.insert(tag.clone()) {
                dups.push(tag.clone());
            }
            if body.is_empty() {
                empties.push(tag.clone());
            }
            entries.push((tag, body));
        }
    };

    for raw_line in raw.lines() {
        let t = raw_line.trim();
        // Skip markdown code fences and section divider footers
        if t.starts_with("```")
            || (t.len() >= 3 && (t.chars().all(|c| c == '=') || t.chars().all(|c| c == '-')))
        {
            continue;
        }
        if let Some((tag, inline_rest)) = parse_tag_header(raw_line) {
            flush(
                &mut current_tag,
                &mut current_lines,
                &mut entries,
                &mut seen,
                &mut duplicate_tags,
                &mut empty_tags,
            );
            current_tag = Some(tag);
            if !inline_rest.is_empty() {
                current_lines.push(inline_rest);
            }
        } else if current_tag.is_some() {
            current_lines.push(raw_line.to_string());
        }
    }
    flush(
        &mut current_tag,
        &mut current_lines,
        &mut entries,
        &mut seen,
        &mut duplicate_tags,
        &mut empty_tags,
    );

    ParsedManualBridge {
        entries,
        duplicate_tags,
        empty_tags,
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManualBridgeExportPayload {
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    include_coords: Option<bool>,
    #[serde(default = "default_true")]
    include_free_text: bool,
    #[serde(default)]
    prompt_preset_name: Option<String>,
    #[serde(default)]
    prompt_style: Option<String>,
    #[serde(default)]
    lang_pair: Option<String>,
}

pub(crate) async fn manual_bridge_export(
    State(st): State<ServerState>,
    headers: HeaderMap,
    payload: Option<Json<ManualBridgeExportPayload>>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let req = payload.map(|Json(p)| p).unwrap_or_default();
    let scope = req.scope.unwrap_or_else(|| "page".to_string());
    let include_coords = req.include_coords.unwrap_or(false);
    let cfg = load_settings();
    let lang_pair = req.lang_pair.unwrap_or(cfg.lang_pair);
    let preset_name = req.prompt_preset_name.unwrap_or_else(|| "Natural Manga".to_string());
    let prompt_style = req.prompt_style.unwrap_or_default();

    let (slots, page_count, active_page_num) = {
        let mut guard = st.store.write().unwrap();
        let Some(ref mut ch) = guard.chapter else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        collect_manual_slots(ch, &scope, req.include_free_text)
    };

    let mut missing_ocr_count = 0usize;
    let mut items_json = Vec::with_capacity(slots.len());
    let mut formatted_lines = Vec::with_capacity(slots.len());

    for slot in &slots {
        let needs_ocr = slot.source_text.is_empty();
        if needs_ocr {
            missing_ocr_count += 1;
        }
        let coord = if include_coords {
            format!(" (x:{}, y:{})", slot.rect[0], slot.rect[1])
        } else {
            String::new()
        };
        let clean_text = slot
            .source_text
            .replace("\r\n", "\n")
            .replace('\n', " ")
            .trim()
            .to_string();
        // Never emit empty/un-OCRed tags into the LLM prompt so Gemini/ChatGPT never hallucinates
        // fake dialogue for empty bubbles.
        if !clean_text.is_empty() {
            formatted_lines.push(format!("[{}]{coord} {clean_text}", slot.tag));
        }
        items_json.push(json!({
            "tag": slot.tag,
            "pageId": slot.page_id,
            "pageNumber": slot.page_number,
            "bubbleNumber": slot.bubble_number,
            "regionId": slot.region_id,
            "bubbleId": slot.bubble_id,
            "x": slot.rect[0],
            "y": slot.rect[1],
            "rect": slot.rect,
            "text": slot.source_text,
            "sourceText": slot.source_text,
            "hasTranslation": !slot.existing_translation.is_empty(),
            "existingTranslation": slot.existing_translation,
            "needsOcr": needs_ocr,
            "locked": slot.locked
        }));
    }

    let target_lang = target_language_name(&lang_pair);
    let mut inst_lines = vec![format!(
        "Terjemahkan daftar dialog manga berikut ke {target_lang}."
    )];
    let clean_style = prompt_style.trim();
    if !clean_style.is_empty() {
        let preset_label = if preset_name.trim().is_empty() {
            "Default"
        } else {
            preset_name.trim()
        };
        inst_lines.push(format!("Gaya ({preset_label}): {clean_style}"));
    }
    let (_, mb_chapter_hint) = active_chapter_glossary_hint(&st);
    let mb_gstore = load_glossary_store();
    if let Some(gblock) = match_active_glossary(&mb_gstore, mb_chapter_hint.as_deref())
        .and_then(format_glossary_prompt_block)
    {
        inst_lines.push(gblock);
    }
    inst_lines.push(
        "ATURAN WAJIB: Pertahankan tag [Pxx-Bxx] di awal setiap baris persis seperti aslinya. \
        Jangan hapus, ubah nomor, gabungkan tag, atau mengarang dialog untuk tag yang kosong \
        (biarkan tag tetap kosong jika tidak ada teks sumber). Balas hanya daftar hasil terjemahan."
            .to_string(),
    );
    let instruction_block = inst_lines.join("\n");
    let body_text = formatted_lines.join("\n");
    let full_text = if body_text.is_empty() {
        instruction_block.clone()
    } else {
        format!("{instruction_block}\n\n{body_text}")
    };
    let estimated_tokens = estimate_bridge_tokens(&full_text);

    Json(json!({
        "scope": scope,
        "pageCount": page_count,
        "activePageNumber": active_page_num,
        "totalBubbles": slots.len(),
        "missingOcrCount": missing_ocr_count,
        "ocrEngineLabel": "PP-OCRv4 EN / Windows OCR",
        "promptPresetName": preset_name,
        "instructionBlock": instruction_block,
        "fullText": full_text,
        "estimatedTokens": estimated_tokens,
        "items": items_json,
        "text": body_text,
        "count": slots.len()
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManualBridgeTextPayload {
    #[serde(default)]
    scope: Option<String>,
    #[serde(alias = "text")]
    raw_text: String,
    #[serde(default = "default_true")]
    overwrite_existing: bool,
    #[serde(default = "default_true")]
    include_free_text: bool,
}

pub(crate) async fn manual_bridge_validate(
    State(st): State<ServerState>,
    headers: HeaderMap,
    Json(payload): Json<ManualBridgeTextPayload>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let scope = payload.scope.unwrap_or_else(|| "page".to_string());
    let parsed = parse_manual_bridge_blocks(&payload.raw_text);

    let (slots, page_count, active_page_num) = {
        let mut guard = st.store.write().unwrap();
        let Some(ref mut ch) = guard.chapter else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        collect_manual_slots(ch, &scope, payload.include_free_text)
    };

    let slot_by_tag: HashMap<&str, &ManualSlot> =
        slots.iter().map(|s| (s.tag.as_str(), s)).collect();
    let mut matched_tags: HashSet<String> = HashSet::new();
    let mut matched_count = 0usize;
    let mut will_apply_count = 0usize;
    let mut skipped_existing_count = 0usize;
    let mut unknown_count = 0usize;
    let mut locked_count = 0usize;
    let mut issues: Vec<Value> = Vec::new();

    for dup in &parsed.duplicate_tags {
        let msg = "Duplikat — baris terakhir yang dipakai";
        issues.push(json!({ "kind": "duplicate", "tag": dup, "reason": msg, "message": msg }));
    }
    for emp in &parsed.empty_tags {
        let msg = "Teks kosong";
        issues.push(json!({ "kind": "empty", "tag": emp, "reason": msg, "message": msg }));
    }

    let mut latest_by_tag: HashMap<String, String> = HashMap::new();
    for (tag, body) in &parsed.entries {
        latest_by_tag.insert(tag.clone(), body.clone());
    }

    for (tag, body) in &latest_by_tag {
        if let Some(slot) = slot_by_tag.get(tag.as_str()) {
            matched_tags.insert(tag.clone());
            matched_count += 1;
            if body.trim().is_empty() {
                continue;
            }
            if slot.locked {
                locked_count += 1;
                let msg = "Layer terkunci — dilewati";
                issues.push(json!({ "kind": "locked", "tag": tag, "reason": msg, "message": msg }));
            } else if !payload.overwrite_existing && !slot.existing_translation.is_empty() {
                skipped_existing_count += 1;
            } else {
                will_apply_count += 1;
            }
        } else {
            unknown_count += 1;
            let msg = if scope == "page" {
                "ID tidak ada di halaman aktif"
            } else {
                "ID tidak ditemukan di chapter"
            };
            issues.push(json!({ "kind": "unknown", "tag": tag, "reason": msg, "message": msg }));
        }
    }

    let mut missing_count = 0usize;
    for slot in &slots {
        if slot.source_text.trim().is_empty() {
            continue;
        }
        if !matched_tags.contains(&slot.tag) {
            missing_count += 1;
            let msg = "Terlewat — belum ada di hasil terjemahan";
            issues.push(json!({ "kind": "missing", "tag": slot.tag, "reason": msg, "message": msg }));
        }
    }

    let duplicate_count = parsed.duplicate_tags.len();
    let empty_count = parsed.empty_tags.len();
    let issues_count = issues.len();
    let all_matched = missing_count == 0 && unknown_count == 0 && duplicate_count == 0 && empty_count == 0;

    Json(json!({
        "ok": will_apply_count > 0,
        "scope": scope,
        "pageCount": page_count,
        "activePageNumber": active_page_num,
        "totalScopeBubbles": slots.len(),
        "parsedCount": parsed.entries.len(),
        "totalParsed": parsed.entries.len(),
        "matchedCount": matched_count,
        "matched": matched_count,
        "willApplyCount": will_apply_count,
        "skippedExistingCount": skipped_existing_count,
        "missingCount": missing_count,
        "unknownCount": unknown_count,
        "unknownTags": issues.iter().filter(|i| i["kind"] == "unknown").filter_map(|i| i["tag"].as_str()).collect::<Vec<_>>(),
        "duplicateCount": duplicate_count,
        "emptyCount": empty_count,
        "lockedCount": locked_count,
        "issuesCount": issues_count,
        "issues": issues,
        "allMatched": all_matched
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
    let scope = payload.scope.unwrap_or_else(|| "page".to_string());
    let parsed = parse_manual_bridge_blocks(&payload.raw_text);
    let mut latest_by_tag: HashMap<String, String> = HashMap::new();
    for (tag, body) in parsed.entries {
        if !body.trim().is_empty() {
            latest_by_tag.insert(tag, body);
        }
    }

    let batch_id = format!("mb_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]);
    let (applied_count, skipped_existing_count, affected_pages) = {
        let mut guard = st.store.write().unwrap();
        let Some(ref mut ch) = guard.chapter else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let (slots, _, _) = collect_manual_slots(ch, &scope, payload.include_free_text);

        // Group updates by page_id
        let mut updates_by_page: HashMap<String, Vec<(ManualSlot, String)>> = HashMap::new();
        let mut skipped = 0usize;
        for slot in slots {
            let Some(translated) = latest_by_tag.get(&slot.tag) else {
                continue;
            };
            if slot.locked {
                continue;
            }
            if !payload.overwrite_existing && !slot.existing_translation.is_empty() {
                skipped += 1;
                continue;
            }
            updates_by_page
                .entry(slot.page_id.clone())
                .or_default()
                .push((slot, translated.clone()));
        }

        let mut applied = 0usize;
        let mut affected: Vec<String> = Vec::new();
        for (pid, items) in updates_by_page {
            if let Some(page) = ch.pages.get_mut(&pid) {
                page.push_undo_meta();
                for (slot, translated) in items {
                    if let Some(existing) = page
                        .dialogues
                        .iter_mut()
                        .find(|d| d.source_region_id.as_deref() == Some(slot.region_id.as_str()))
                    {
                        existing.text = translated;
                    } else {
                        let (pw, ph) = page.source.dimensions();
                        page.dialogues.push(make_speech_dialogue(
                            translated,
                            slot.bubble_id,
                            Some(slot.region_id),
                            slot.rect,
                            pw,
                            ph,
                        ));
                    }
                    applied += 1;
                }
                page.revision += 1;
                page.dirty = true;
                affected.push(pid);
            }
        }
        if !affected.is_empty() {
            guard
                .recent_manual_batches
                .push_back((batch_id.clone(), affected.clone()));
            while guard.recent_manual_batches.len() > 16 {
                guard.recent_manual_batches.pop_front();
            }
        }
        (applied, skipped, affected)
    };

    Json(json!({
        "ok": true,
        "batchId": batch_id,
        "appliedCount": applied_count,
        "applied": applied_count,
        "skippedExistingCount": skipped_existing_count,
        "affectedPages": affected_pages.len(),
        "state": st.public_state(false, false, false)
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManualBridgeUndoPayload {
    #[serde(default)]
    batch_id: Option<String>,
}

pub(crate) async fn manual_bridge_undo(
    State(st): State<ServerState>,
    headers: HeaderMap,
    payload: Option<Json<ManualBridgeUndoPayload>>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let req_batch = payload.and_then(|Json(p)| p.batch_id);
    let undone_any = {
        let mut guard = st.store.write().unwrap();
        let target_pages = if let Some(ref bid) = req_batch {
            let pos = guard
                .recent_manual_batches
                .iter()
                .position(|(id, _)| id == bid);
            pos.and_then(|i| guard.recent_manual_batches.remove(i))
                .map(|(_, pages)| pages)
        } else {
            guard
                .recent_manual_batches
                .pop_back()
                .map(|(_, pages)| pages)
        };

        let mut any = false;
        if let Some(ref mut ch) = guard.chapter {
            if let Some(pids) = target_pages {
                for pid in pids {
                    if let Some(page) = ch.pages.get_mut(&pid) {
                        if page.undo().0 {
                            any = true;
                        }
                    }
                }
            } else if let Some(page) = ch.active_page_mut() {
                any = page.undo().0;
            }
        }
        any
    };
    if !undone_any {
        return api_error(StatusCode::CONFLICT, "Tidak ada impor manual yang dapat diurungkan.");
    }
    Json(st.public_state(false, false, false)).into_response()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManualOcrStartPayload {
    #[serde(default)]
    scope: Option<String>,
    #[serde(default = "default_true")]
    include_free_text: bool,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    language: Option<String>,
}

pub(crate) async fn manual_bridge_ocr_start(
    State(st): State<ServerState>,
    headers: HeaderMap,
    payload: Option<Json<ManualOcrStartPayload>>,
) -> Response {
    if let Err(err) = require_auth(&headers, &st.token) {
        return err;
    }
    let req = payload.map(|Json(p)| p).unwrap_or_default();
    let scope = req.scope.unwrap_or_else(|| "page".to_string());
    let cfg = load_settings();
    let default_lang = infer_source_lang_from_pair(&cfg.lang_pair);
    let lang = req.language.unwrap_or_else(|| default_lang.to_string());
    // 1:1 with manual_bridge.py:447 (`ocr_cfg['provider'] = 'auto'`) — always tries PP-OCRv4 EN first!
    let prov = req.provider.unwrap_or_else(|| "auto".to_string());

    let targets: Vec<(String, String, RgbImage)> = {
        let mut guard = st.store.write().unwrap();
        let Some(ref mut ch) = guard.chapter else {
            return api_error(StatusCode::NOT_FOUND, "Tidak ada halaman aktif.");
        };
        let (slots, _, _) = collect_manual_slots(ch, &scope, req.include_free_text);
        let mut list = Vec::new();
        for slot in slots {
            if !slot.source_text.is_empty() {
                continue;
            }
            if let Some(page) = ch.pages.get(&slot.page_id) {
                list.push((
                    slot.page_id.clone(),
                    slot.region_id.clone(),
                    crop_rgb(&page.source, slot.rect),
                ));
            }
        }
        list
    };

    let job_id = uuid::Uuid::new_v4().simple().to_string();
    let started_ms = now_epoch_ms();
    st.cancel_flag.store(false, Ordering::SeqCst);
    let total = targets.len();
    let initial_engine_lbl = if prov == "windows" || prov == "winocr" {
        "Windows OCR".to_string()
    } else {
        "PP-OCRv4 EN".to_string()
    };

    if total == 0 {
        let done_job = JobDto {
            id: job_id,
            kind: "manual-ocr".to_string(),
            status: "done".to_string(),
            progress: 1.0,
            stage: Some("done".to_string()),
            started_at: Some(started_ms),
            message: Some("Semua balon sudah memiliki teks OCR.".to_string()),
            result: Some(json!({ "recognized": 0, "total": 0 })),
            ..Default::default()
        };
        st.publish_job(Some(done_job.clone()));
        return Json(done_job).into_response();
    }

    let initial = JobDto {
        id: job_id.clone(),
        kind: "manual-ocr".to_string(),
        status: "running".to_string(),
        progress: 0.05,
        stage: Some("ocr".to_string()),
        phase: Some("ocr".to_string()),
        phase_label: Some("OCR lokal".to_string()),
        item_current: Some(0),
        item_total: Some(total),
        item_unit: Some("bubble".to_string()),
        engine_label: Some(initial_engine_lbl.clone()),
        started_at: Some(started_ms),
        editing_allowed: Some(false),
        message: Some(format!("OCR 0/{total} · {initial_engine_lbl}")),
        ..Default::default()
    };
    st.publish_job(Some(initial.clone()));

    let st_bg = st.clone();
    tokio::spawn(async move {
        let mut results_by_page: HashMap<String, Vec<(String, OcrProposalDto)>> = HashMap::new();
        let mut recognized_count = 0usize;
        let mut last_engine = initial_engine_lbl;

        for (idx, (pid, rid, crop)) in targets.into_iter().enumerate() {
            if st_bg.cancel_flag.load(Ordering::SeqCst) {
                st_bg.publish_job(Some(JobDto {
                    id: job_id,
                    kind: "manual-ocr".to_string(),
                    status: "cancelled".to_string(),
                    progress: 1.0,
                    cancel_requested: true,
                    stage: Some("done".to_string()),
                    started_at: Some(started_ms),
                    message: Some("Batch OCR dibatalkan.".to_string()),
                    ..Default::default()
                }));
                return;
            }
            let p = prov.clone();
            let l = lang.clone();
            let prop =
                tokio::task::spawn_blocking(move || execute_crop_ocr(&crop, &p, Some(&l)))
                    .await
                    .ok();
            if let Some(pr) = prop {
                if !pr.edited_text.trim().is_empty() {
                    recognized_count += 1;
                    last_engine = friendly_ocr_engine_name(&pr.provider).to_string();
                }
                results_by_page.entry(pid.clone()).or_default().push((rid, pr));
            }
            st_bg.publish_job(Some(JobDto {
                id: job_id.clone(),
                kind: "manual-ocr".to_string(),
                status: "running".to_string(),
                progress: ((idx + 1) as f32 / total.max(1) as f32).min(0.95),
                stage: Some("ocr".to_string()),
                phase: Some("ocr".to_string()),
                phase_label: Some("OCR lokal".to_string()),
                item_current: Some(idx + 1),
                item_total: Some(total),
                item_unit: Some("bubble".to_string()),
                engine_label: Some(last_engine.clone()),
                started_at: Some(started_ms),
                editing_allowed: Some(false),
                current_page_id: Some(pid),
                message: Some(format!("OCR {}/{total} · {last_engine}", idx + 1)),
                ..Default::default()
            }));
        }

        {
            let mut guard = st_bg.store.write().unwrap();
            if let Some(ref mut ch) = guard.chapter {
                for (pid, items) in results_by_page {
                    if let Some(page) = ch.pages.get_mut(&pid) {
                        for (rid, pr) in items {
                            if let Some(tr) = page.text_regions.iter_mut().find(|r| r.id == rid) {
                                if !pr.edited_text.trim().is_empty() && tr.text.trim().is_empty() {
                                    tr.text = pr.edited_text.clone();
                                }
                                tr.ocr = Some(pr);
                            }
                        }
                        page.revision += 1;
                        page.dirty = true;
                    }
                }
            }
        }

        st_bg.publish_job(Some(JobDto {
            id: job_id,
            kind: "manual-ocr".to_string(),
            status: "done".to_string(),
            progress: 1.0,
            stage: Some("done".to_string()),
            phase: Some("done".to_string()),
            item_current: Some(total),
            item_total: Some(total),
            engine_label: Some(last_engine),
            started_at: Some(started_ms),
            editing_allowed: Some(false),
            message: Some(format!("Batch OCR selesai ({recognized_count}/{total} terbaca).")),
            result: Some(json!({
                "recognized": recognized_count,
                "total": total,
                "ocrCompleted": recognized_count
            })),
            ..Default::default()
        }));
    });

    Json(initial).into_response()
}
