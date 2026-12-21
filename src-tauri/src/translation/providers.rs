use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

use super::{
    cache_get, cache_put, compact_source_text, consistency_rules, format_context_block,
    is_non_lexical_dialogue, is_reasoning_model, normalize_model_id, resolve_provider_cheapest,
    sort_gemini_models, sort_openai_models, target_language_name, validate_model_id,
    DEFAULT_MODEL, DEEPSEEK_HOST, GOOGLE_HOST, OPENAI_HOST, VERTEX_EXPRESS_HOST,
};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslateBatchInput {
    pub provider: String,
    pub api_key: String,
    pub model: Option<String>,
    pub lang_pair: Option<String>,
    pub style: Option<String>,
    pub texts: Vec<String>,
    #[serde(default)]
    pub context: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslateBatchOutput {
    pub provider: String,
    pub model: String,
    pub translations: Vec<String>,
    pub cached_count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDiscoveryOutput {
    pub provider: String,
    pub models: Vec<String>,
    pub recommended_cheapest: Option<String>,
}

fn build_http_client(timeout_secs: u64) -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))
}

fn is_vertex_aq_key(key: &str) -> bool {
    key.trim().starts_with("AQ.")
}

fn gemini_http_error(status: u16, raw_body: &str, model: Option<&str>) -> String {
    let detail = serde_json::from_str::<Value>(raw_body)
        .ok()
        .and_then(|v| v.get("error")?.get("message")?.as_str().map(|s| s.trim().to_string()))
        .unwrap_or_default();

    let message = if status == 400
        && !detail.is_empty()
        && (detail.to_ascii_lowercase().contains("api key")
            || detail.to_ascii_lowercase().contains("api_key"))
    {
        "Gemini rejected the API key. Paste a valid Google AI Studio key.".to_string()
    } else if status == 404 {
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            format!(
                "The selected Gemini model '{m}' is unavailable for this key. Open Settings → click Test to load available models."
            )
        } else {
            "The selected Gemini model is unavailable for this key.".to_string()
        }
    } else {
        match status {
            400 => "Gemini rejected the request. Check the API key and model in Settings.",
            401 => "Gemini rejected the API key.",
            403 => "Gemini denied access. Check the API key and its project permissions.",
            429 => "The Gemini quota or rate limit was reached. Try again later.",
            503 => "Gemini is temporarily unavailable. Try Translate again in a moment, or choose another model in Settings.",
            _ => "The Gemini service could not complete the request.",
        }
        .to_string()
    };
    format!("{message} (HTTP {status})")
}

async fn probe_vertex_express_models(client: &Client, clean_key: &str) -> Result<Vec<String>, String> {
    const PROBE_CANDIDATES: &[&str] = &[
        "gemini-2.5-flash-lite",
        "gemini-2.5-flash",
        "gemini-2.5-pro",
        "gemini-2.0-flash-lite",
        "gemini-2.0-flash",
        "gemini-3.5-flash-lite",
        "gemini-3.1-flash-lite",
    ];
    let probe_body = json!({
        "contents": [{ "role": "user", "parts": [{ "text": "hi" }] }]
    });
    let mut found = Vec::new();
    let mut last_err: Option<(u16, String)> = None;

    for &cand in PROBE_CANDIDATES {
        let url = format!(
            "https://{VERTEX_EXPRESS_HOST}/v1/publishers/google/models/{cand}:countTokens"
        );
        let Ok(resp) = client
            .post(&url)
            .header("x-goog-api-key", clean_key)
            .json(&probe_body)
            .send()
            .await
        else {
            continue;
        };
        let status = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        if status == 200 {
            found.push(cand.to_string());
        } else {
            last_err = Some((status, body));
            // 401/403 means key itself is rejected by Vertex Express; stop probing immediately
            if status == 401 || status == 403 {
                break;
            }
        }
    }

    if !found.is_empty() {
        Ok(sort_gemini_models(&found))
    } else if let Some((st, body)) = last_err {
        Err(gemini_http_error(st, &body, None))
    } else {
        Err("Could not reach Vertex AI Express Mode before the connection timeout.".to_string())
    }
}

pub async fn discover_gemini_models(key: &str) -> Result<Vec<String>, String> {
    let clean_key = key.trim();
    if clean_key.is_empty() {
        return Ok(Vec::new());
    }
    let client = build_http_client(15)?;
    let mut discovered = Vec::new();
    let mut page_token: Option<String> = None;

    for _ in 0..5 {
        let mut url = format!("https://{GOOGLE_HOST}/v1beta/models?pageSize=100");
        if let Some(ref token) = page_token {
            url.push_str("&pageToken=");
            url.push_str(token);
        }
        let resp = client
            .get(&url)
            .header("x-goog-api-key", clean_key)
            .send()
            .await
            .map_err(|_| "Could not reach Gemini before the connection timeout.".to_string())?;
        let status = resp.status().as_u16();
        let body = resp
            .text()
            .await
            .map_err(|_| "Failed reading Gemini model list response.".to_string())?;
        if status != 200 {
            // AQ.* keys can be Vertex AI Express Mode keys, which live on aiplatform.googleapis.com
            if is_vertex_aq_key(clean_key) && matches!(status, 400 | 401 | 403 | 404) {
                if let Ok(express_models) = probe_vertex_express_models(&client, clean_key).await {
                    if !express_models.is_empty() {
                        return Ok(express_models);
                    }
                }
            }
            return Err(gemini_http_error(status, &body, None));
        }
        let payload: Value = serde_json::from_str(&body)
            .map_err(|_| "Gemini returned invalid JSON for model list.".to_string())?;
        if let Some(models) = payload.get("models").and_then(|v| v.as_array()) {
            for entry in models {
                let supports_generate = entry
                    .get("supportedGenerationMethods")
                    .and_then(|v| v.as_array())
                    .map(|arr| arr.iter().any(|m| m.as_str() == Some("generateContent")))
                    .unwrap_or(false);
                if supports_generate {
                    if let Some(name) = entry.get("name").and_then(|v| v.as_str()) {
                        discovered.push(name.to_string());
                    }
                }
            }
        }
        page_token = payload
            .get("nextPageToken")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from);
        if page_token.is_none() {
            break;
        }
    }

    Ok(sort_gemini_models(&discovered))
}

pub async fn discover_openai_models(key: &str, provider_kind: &str) -> Result<Vec<String>, String> {
    let clean_key = key.trim();
    if clean_key.is_empty() {
        return Ok(Vec::new());
    }
    let (host, label) = if provider_kind == "deepseek" {
        (DEEPSEEK_HOST, "DeepSeek")
    } else {
        (OPENAI_HOST, "OpenAI")
    };
    let client = build_http_client(15)?;
    let resp = client
        .get(format!("https://{host}/v1/models"))
        .bearer_auth(clean_key)
        .send()
        .await
        .map_err(|_| format!("Could not reach {label} before the connection timeout."))?;
    let status = resp.status().as_u16();
    let body = resp
        .text()
        .await
        .map_err(|_| format!("Failed reading {label} model list response."))?;
    if status != 200 {
        let detail = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v.get("error")?.get("message")?.as_str().map(|s| s.trim().to_string()))
            .unwrap_or_default();
        if status == 401 || status == 403 {
            return Err(format!("{label} rejected the API key. (HTTP {status})"));
        }
        let suffix = if detail.is_empty() {
            String::new()
        } else {
            format!(": {detail}")
        };
        return Err(format!("{label} model list failed{suffix}. (HTTP {status})"));
    }

    let payload: Value = serde_json::from_str(&body)
        .map_err(|_| format!("{label} returned invalid JSON for model list."))?;
    let mut ids: Vec<String> = payload
        .get("data")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("id")?.as_str().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .collect();

    if provider_kind == "openai" {
        let chat_ids: Vec<String> = ids
            .iter()
            .filter(|m| {
                let low = m.to_ascii_lowercase();
                let is_chat = ["gpt-", "o1", "o3", "o4", "chatgpt"].iter().any(|t| low.contains(t));
                let is_skip = ["audio", "realtime", "tts", "transcribe", "search", "image", "instruct"]
                    .iter()
                    .any(|t| low.contains(t));
                is_chat && !is_skip
            })
            .cloned()
            .collect();
        if !chat_ids.is_empty() {
            ids = chat_ids;
        }
    }

    Ok(sort_openai_models(&ids, provider_kind))
}

/// Parse structured JSON array `[{"id": 0, "text": "..."}]` (tolerating markdown code fences
/// or wrapper objects like `{"items": [...]}`).
pub fn parse_indexed_translations(raw_text: &str, expected_count: usize) -> Result<Vec<String>, String> {
    let trimmed = raw_text.trim();
    let stripped = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .map(|s| s.trim())
        .and_then(|s| s.strip_suffix("```"))
        .map(|s| s.trim())
        .unwrap_or(trimmed);

    let parsed: Value = serde_json::from_str(stripped)
        .map_err(|e| format!("Translator returned invalid JSON payload: {e}"))?;

    let items = if let Some(arr) = parsed.as_array() {
        arr
    } else if let Some(arr) = parsed
        .as_object()
        .and_then(|o| o.get("items").or_else(|| o.get("translations")).or_else(|| o.get("results")))
        .and_then(|v| v.as_array())
    {
        arr
    } else {
        return Err("Translator response did not contain a JSON array of translations.".into());
    };

    let mut by_id: HashMap<usize, String> = HashMap::with_capacity(expected_count);
    for (fallback_idx, entry) in items.iter().enumerate() {
        if let Some(obj) = entry.as_object() {
            let id = obj
                .get("id")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize)
                .unwrap_or(fallback_idx);
            let text = obj
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            by_id.insert(id, text);
        }
    }

    let mut out = Vec::with_capacity(expected_count);
    for idx in 0..expected_count {
        out.push(by_id.remove(&idx).unwrap_or_default());
    }
    Ok(out)
}

fn extract_gemini_candidate_text(payload: &Value) -> Option<String> {
    let parts = payload
        .get("candidates")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(|p| p.as_array())?;
    let mut joined = String::new();
    for part in parts {
        if part.get("thought").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        if let Some(t) = part.get("text").and_then(Value::as_str) {
            joined.push_str(t);
        }
    }
    if joined.trim().is_empty() {
        // Fallback: if all parts were flagged or unusual, read first text part
        parts
            .iter()
            .find_map(|p| p.get("text").and_then(Value::as_str).map(String::from))
    } else {
        Some(joined)
    }
}

fn parse_indexed_vision_pairs(raw: &str, expected_count: usize) -> Result<Vec<(String, String)>, String> {
    let trimmed = raw.trim();
    let unfenced = if trimmed.starts_with("```") {
        let without_head = trimmed.trim_start_matches("```");
        let after_lang = without_head
            .find('\n')
            .map(|i| &without_head[i + 1..])
            .unwrap_or(without_head);
        after_lang.trim_end_matches("```").trim()
    } else {
        trimmed
    };

    let parsed: Value = serde_json::from_str(unfenced).or_else(|_| {
        let start = unfenced.find('[').or_else(|| unfenced.find('{')).ok_or_else(|| {
            "Vision translation response did not contain JSON.".to_string()
        })?;
        let end = unfenced.rfind(']').or_else(|| unfenced.rfind('}')).ok_or_else(|| {
            "Vision translation response JSON was truncated.".to_string()
        })?;
        serde_json::from_str(&unfenced[start..=end])
            .map_err(|e| format!("Invalid vision translation JSON: {e}"))
    })?;

    let items = if let Some(arr) = parsed.as_array() {
        arr
    } else if let Some(arr) = parsed.get("items").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = parsed.get("translations").and_then(Value::as_array) {
        arr
    } else {
        return Err("Vision translation JSON missing items array.".into());
    };

    let mut by_id = std::collections::HashMap::<usize, (String, String)>::new();
    for (fallback_idx, item) in items.iter().enumerate() {
        let id = item
            .get("id")
            .and_then(|v| v.as_u64().map(|n| n as usize).or_else(|| v.as_str()?.parse().ok()))
            .unwrap_or(fallback_idx);
        let source = item
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let text = item
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        by_id.insert(id, (source, text));
    }

    let mut out = Vec::with_capacity(expected_count);
    for idx in 0..expected_count {
        out.push(by_id.remove(&idx).unwrap_or_default());
    }
    Ok(out)
}

async fn post_gemini_with_retry(
    client: &reqwest::Client,
    key: &str,
    model: &str,
    mut body: Value,
) -> Result<Value, String> {
    let clean_key = key.trim();
    let mut active_model = model.to_string();
    let mut use_vertex_express = false;
    let mut tried_vertex_express = false;
    let mut tried_discovery = false;
    let mut tried_fallback_models: Vec<String> = vec![active_model.clone()];
    let mut stripped_thinking = false;

    for attempt in 0..6u32 {
        let url = if use_vertex_express {
            format!(
                "https://{VERTEX_EXPRESS_HOST}/v1/publishers/google/models/{active_model}:generateContent"
            )
        } else {
            format!("https://{GOOGLE_HOST}/v1beta/models/{active_model}:generateContent")
        };
        let resp = match client
            .post(&url)
            .header("x-goog-api-key", clean_key)
            .json(&body)
            .send()
            .await
        {
            Ok(r) => r,
            Err(_) if attempt < 2 => {
                tokio::time::sleep(Duration::from_millis(600 * (attempt as u64 + 1))).await;
                continue;
            }
            Err(_) => {
                return Err("Could not reach Gemini before the connection timeout.".to_string());
            }
        };

        let status = resp.status().as_u16();
        let raw = resp
            .text()
            .await
            .map_err(|_| "Failed reading Gemini translation response.".to_string())?;
        if status == 200 {
            return serde_json::from_str(&raw)
                .map_err(|_| "Gemini returned invalid JSON response.".to_string());
        }
        // Retry once without thinkingConfig if model rejects it with HTTP 400
        if status == 400 && !stripped_thinking {
            if let Some(gc) = body.get_mut("generationConfig").and_then(Value::as_object_mut) {
                if gc.remove("thinkingConfig").is_some() {
                    stripped_thinking = true;
                    continue;
                }
            }
        }
        // AQ.* keys may belong to Vertex AI Express Mode (aiplatform.googleapis.com)
        if !use_vertex_express
            && !tried_vertex_express
            && is_vertex_aq_key(clean_key)
            && matches!(status, 400 | 401 | 403 | 404)
        {
            use_vertex_express = true;
            tried_vertex_express = true;
            continue;
        }
        // Auto-recover from 404 model not found: discover real models available for this key first
        if status == 404 {
            if !tried_discovery {
                tried_discovery = true;
                if let Ok(discovered) = discover_gemini_models(clean_key).await {
                    let remaining: Vec<String> = discovered
                        .into_iter()
                        .filter(|m| !tried_fallback_models.iter().any(|t| t.eq_ignore_ascii_case(m)))
                        .collect();
                    if let Some(best) = resolve_provider_cheapest(&remaining, "gemini") {
                        active_model = best.clone();
                        tried_fallback_models.push(best);
                        continue;
                    }
                }
            }
            let static_fallbacks = ["gemini-2.5-flash-lite", "gemini-2.5-flash", "gemini-2.0-flash"];
            if let Some(&next_fb) = static_fallbacks
                .iter()
                .find(|&&m| !tried_fallback_models.iter().any(|t| t.eq_ignore_ascii_case(m)))
            {
                active_model = next_fb.to_string();
                tried_fallback_models.push(active_model.clone());
                continue;
            }
        }
        if matches!(status, 429 | 500 | 502 | 503 | 504) && attempt < 4 {
            tokio::time::sleep(Duration::from_millis(900 * (attempt as u64 + 1))).await;
            continue;
        }
        return Err(gemini_http_error(status, &raw, Some(&active_model)));
    }
    Err("Gemini request failed after retries.".into())
}

async fn call_gemini_translate(
    key: &str,
    model: &str,
    target_lang: &str,
    style: &str,
    rows: &[Value],
    context: &[(String, String)],
) -> Result<Vec<String>, String> {
    let client = build_http_client(45)?;
    let instruction = consistency_rules(target_lang, false);
    let mut parts = Vec::new();
    let ctx = format_context_block(context);
    if !ctx.is_empty() {
        parts.push(json!({ "text": ctx }));
    }
    if !style.trim().is_empty() {
        parts.push(json!({ "text": format!("STYLE: {}", style.trim()) }));
    }
    parts.push(json!({ "text": serde_json::to_string(rows).unwrap_or_default() }));

    let schema = json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "id": { "type": "integer" },
                "text": { "type": "string" }
            },
            "required": ["id", "text"]
        }
    });

    let mut gen_cfg = json!({
        "responseMimeType": "application/json",
        "responseSchema": schema,
        "temperature": 0.2
    });
    if model.starts_with("gemini-2.5-flash") {
        gen_cfg["thinkingConfig"] = json!({ "thinkingBudget": 0 });
    }

    let body = json!({
        "systemInstruction": { "parts": [{ "text": instruction }] },
        "contents": [{ "role": "user", "parts": parts }],
        "generationConfig": gen_cfg
    });

    let payload = post_gemini_with_retry(&client, key, model, body).await?;
    let text = extract_gemini_candidate_text(&payload)
        .ok_or_else(|| "Gemini returned an empty translation candidate.".to_string())?;
    parse_indexed_translations(&text, rows.len())
}

async fn call_openai_compatible_translate(
    provider_kind: &str,
    key: &str,
    model: &str,
    target_lang: &str,
    style: &str,
    rows: &[Value],
    context: &[(String, String)],
) -> Result<Vec<String>, String> {
    let (host, label) = if provider_kind == "deepseek" {
        (DEEPSEEK_HOST, "DeepSeek")
    } else {
        (OPENAI_HOST, "OpenAI")
    };
    let client = build_http_client(45)?;
    let mut system_msg = consistency_rules(target_lang, false);
    system_msg.push_str(" Return a JSON object {\"items\":[{\"id\":0,\"text\":\"...\"}]}.");
    if !style.trim().is_empty() {
        system_msg.push_str(&format!(" Style: {}", style.trim()));
    }
    let mut user_msg = String::new();
    let ctx = format_context_block(context);
    if !ctx.is_empty() {
        user_msg.push_str(&ctx);
        user_msg.push('\n');
    }
    user_msg.push_str(&serde_json::to_string(rows).unwrap_or_default());

    let mut body = json!({
        "model": model,
        "messages": [
            { "role": "system", "content": system_msg },
            { "role": "user", "content": user_msg }
        ]
    });
    if !is_reasoning_model(model) {
        body["temperature"] = json!(0.2);
        body["response_format"] = json!({ "type": "json_object" });
    }

    for attempt in 0..3u32 {
        let resp = match client
            .post(format!("https://{host}/v1/chat/completions"))
            .bearer_auth(key.trim())
            .json(&body)
            .send()
            .await
        {
            Ok(r) => r,
            Err(_) if attempt < 2 => {
                tokio::time::sleep(Duration::from_millis(700 * (attempt as u64 + 1))).await;
                continue;
            }
            Err(_) => {
                return Err(format!("Could not reach {label} before the connection timeout."));
            }
        };
        let status = resp.status().as_u16();
        let raw = resp
            .text()
            .await
            .map_err(|_| format!("Failed reading {label} translation response."))?;
        if status == 200 {
            let payload: Value = serde_json::from_str(&raw)
                .map_err(|_| format!("{label} returned invalid JSON response."))?;
            let text = payload
                .get("choices")
                .and_then(|c| c.get(0))
                .and_then(|c| c.get("message"))
                .and_then(|m| m.get("content"))
                .and_then(|t| t.as_str())
                .ok_or_else(|| format!("{label} returned an empty translation choice."))?;
            return parse_indexed_translations(text, rows.len());
        }
        if matches!(status, 429 | 500 | 502 | 503 | 504) && attempt < 2 {
            tokio::time::sleep(Duration::from_millis(900 * (attempt as u64 + 1))).await;
            continue;
        }
        return Err(format!("{label} translation failed (HTTP {status})."));
    }
    Err(format!("{label} translation failed after retries."))
}

/// Multimodal Vision OCR + Translation in a single pass for Gemini & OpenAI (1:1 with Python `translation.py`).
/// Each crop is passed as `(id_index, jpeg_base64)` and returns `(verbatim_source, translated_text)`.
pub(crate) async fn read_and_translate_vision_batch(
    provider_kind: &str,
    key: &str,
    model: &str,
    lang_pair: Option<&str>,
    style: &str,
    crops_b64: &[(usize, String)],
    page_b64: Option<&str>,
    context: &[(String, String)],
) -> Result<Vec<(String, String)>, String> {
    if crops_b64.is_empty() {
        return Ok(Vec::new());
    }
    if key.trim().is_empty() {
        return Err("API key is required for vision OCR + translation.".into());
    }
    let kind = provider_kind.trim().to_ascii_lowercase();
    let target_lang = target_language_name(lang_pair);
    let instruction = consistency_rules(target_lang, true);
    let client = build_http_client(60)?;

    if kind == "gemini" {
        let mut parts = Vec::new();
        let ctx = format_context_block(context);
        if !ctx.is_empty() {
            parts.push(json!({ "text": ctx }));
        }
        if !style.trim().is_empty() {
            parts.push(json!({ "text": format!("STYLE: {}", style.trim()) }));
        }
        if let Some(pg) = page_b64 {
            parts.push(json!({ "text": "FULL PAGE VISUAL CONTEXT (use for character gender/speaker context only):" }));
            parts.push(json!({ "inline_data": { "mime_type": "image/jpeg", "data": pg } }));
        }
        for (id, b64) in crops_b64 {
            parts.push(json!({ "text": format!("Crop #{id}:") }));
            parts.push(json!({ "inline_data": { "mime_type": "image/jpeg", "data": b64 } }));
        }

        let schema = json!({
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "source": { "type": "string" },
                    "text": { "type": "string" }
                },
                "required": ["id", "source", "text"]
            }
        });
        let mut gen_cfg = json!({
            "responseMimeType": "application/json",
            "responseSchema": schema,
            "temperature": 0.2
        });
        if model.starts_with("gemini-2.5-flash") {
            gen_cfg["thinkingConfig"] = json!({ "thinkingBudget": 0 });
        }
        let body = json!({
            "systemInstruction": { "parts": [{ "text": instruction }] },
            "contents": [{ "role": "user", "parts": parts }],
            "generationConfig": gen_cfg
        });

        let payload = post_gemini_with_retry(&client, key, model, body).await?;
        let text = extract_gemini_candidate_text(&payload)
            .ok_or_else(|| "Gemini returned an empty vision translation candidate.".to_string())?;
        return parse_indexed_vision_pairs(&text, crops_b64.len());
    }

    if kind == "openai" {
        let mut sys = instruction;
        sys.push_str(" Return a JSON object {\"items\":[{\"id\":0,\"source\":\"...\",\"text\":\"...\"}]}.");
        if !style.trim().is_empty() {
            sys.push_str(&format!(" Style: {}", style.trim()));
        }
        let mut content = Vec::new();
        let ctx = format_context_block(context);
        if !ctx.is_empty() {
            content.push(json!({ "type": "text", "text": ctx }));
        }
        if let Some(pg) = page_b64 {
            content.push(json!({ "type": "text", "text": "Full page visual context:" }));
            content.push(json!({
                "type": "image_url",
                "image_url": { "url": format!("data:image/jpeg;base64,{pg}"), "detail": "low" }
            }));
        }
        for (id, b64) in crops_b64 {
            content.push(json!({ "type": "text", "text": format!("Crop #{id}:") }));
            content.push(json!({
                "type": "image_url",
                "image_url": { "url": format!("data:image/jpeg;base64,{b64}"), "detail": "high" }
            }));
        }
        let mut body = json!({
            "model": model,
            "messages": [
                { "role": "system", "content": sys },
                { "role": "user", "content": content }
            ]
        });
        if !is_reasoning_model(model) {
            body["temperature"] = json!(0.2);
            body["response_format"] = json!({ "type": "json_object" });
        }
        let resp = client
            .post(format!("https://{OPENAI_HOST}/v1/chat/completions"))
            .bearer_auth(key.trim())
            .json(&body)
            .send()
            .await
            .map_err(|_| "Could not reach OpenAI before the connection timeout.".to_string())?;
        let status = resp.status().as_u16();
        let raw = resp
            .text()
            .await
            .map_err(|_| "Failed reading OpenAI vision response.".to_string())?;
        if status != 200 {
            return Err(format!("OpenAI vision translation failed (HTTP {status})."));
        }
        let payload: Value = serde_json::from_str(&raw)
            .map_err(|_| "OpenAI returned invalid JSON response.".to_string())?;
        let text = payload
            .get("choices")
            .and_then(|c| c.get(0))
            .and_then(|c| c.get("message"))
            .and_then(|m| m.get("content"))
            .and_then(|t| t.as_str())
            .ok_or_else(|| "OpenAI returned an empty vision choice.".to_string())?;
        return parse_indexed_vision_pairs(text, crops_b64.len());
    }

    Err(format!("Provider '{kind}' does not support vision OCR+translation."))
}

#[tauri::command]
pub(crate) async fn discover_translation_models(
    provider: String,
    api_key: String,
) -> Result<ModelDiscoveryOutput, String> {
    let kind = provider.trim().to_ascii_lowercase();
    let models = match kind.as_str() {
        "gemini" => discover_gemini_models(&api_key).await?,
        "openai" | "deepseek" => discover_openai_models(&api_key, &kind).await?,
        other => return Err(format!("Unsupported translation provider: {other}")),
    };
    let recommended_cheapest = resolve_provider_cheapest(&models, &kind);
    Ok(ModelDiscoveryOutput {
        provider: kind,
        models,
        recommended_cheapest,
    })
}

#[tauri::command]
pub(crate) async fn translate_text_batch(input: TranslateBatchInput) -> Result<TranslateBatchOutput, String> {
    let kind = input.provider.trim().to_ascii_lowercase();
    let target_lang = target_language_name(input.lang_pair.as_deref());
    let style = input.style.as_deref().unwrap_or("").trim();
    let default_model = match kind.as_str() {
        "gemini" => DEFAULT_MODEL,
        "deepseek" => "deepseek-chat",
        "openai" => "gpt-4o-mini",
        other => return Err(format!("Unsupported translation provider: {other}")),
    };
    let model = validate_model_id(&normalize_model_id(input.model.as_deref(), default_model))?;
    let cache_ns = format!("{kind}:{model}");

    let mut results = vec![String::new(); input.texts.len()];
    let mut pending_indices = Vec::new();
    let mut pending_rows = Vec::new();
    let mut cached_count = 0usize;

    for (idx, raw_text) in input.texts.iter().enumerate() {
        let compacted = compact_source_text(raw_text, 1200);
        if compacted.is_empty() || is_non_lexical_dialogue(&compacted) {
            results[idx] = compacted;
            continue;
        }
        if let Some(hit) = cache_get(&cache_ns, target_lang, style, &compacted) {
            results[idx] = hit;
            cached_count += 1;
            continue;
        }
        let batch_id = pending_indices.len();
        pending_indices.push((idx, compacted.clone()));
        pending_rows.push(json!({ "id": batch_id, "text": compacted }));
    }

    if !pending_rows.is_empty() {
        if input.api_key.trim().is_empty() {
            return Err("API key is required to translate uncached lines.".into());
        }
        let translated = match kind.as_str() {
            "gemini" => {
                call_gemini_translate(&input.api_key, &model, target_lang, style, &pending_rows, &input.context).await?
            }
            "openai" | "deepseek" => {
                call_openai_compatible_translate(
                    &kind,
                    &input.api_key,
                    &model,
                    target_lang,
                    style,
                    &pending_rows,
                    &input.context,
                )
                .await?
            }
            _ => unreachable!(),
        };

        for ((orig_idx, src), tx) in pending_indices.into_iter().zip(translated.into_iter()) {
            cache_put(&cache_ns, target_lang, style, &src, &tx);
            results[orig_idx] = tx;
        }
    }

    Ok(TranslateBatchOutput {
        provider: kind,
        model,
        translations: results,
        cached_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_fenced_and_wrapped_translation_json() {
        let plain = r#"[{"id":1,"text":"Halo"},{"id":0,"text":"Hei"}]"#;
        assert_eq!(parse_indexed_translations(plain, 2).unwrap(), vec!["Hei", "Halo"]);

        let fenced = "```json\n{\"items\":[{\"id\":0,\"text\":\"Mantap\"}]}\n```";
        assert_eq!(parse_indexed_translations(fenced, 1).unwrap(), vec!["Mantap"]);
    }

    #[test]
    fn maps_gemini_api_key_400_error_cleanly() {
        let err = gemini_http_error(400, r#"{"error":{"message":"API key not valid."}}"#, None);
        assert!(err.contains("Google AI Studio"));
        assert!(err.contains("HTTP 400"));

        let err_404 = gemini_http_error(404, r#"{"error":{"message":"Not found"}}"#, Some("gemini-3.5-flash-lite"));
        assert!(err_404.contains("gemini-3.5-flash-lite"));
        assert!(err_404.contains("HTTP 404"));
    }
}
