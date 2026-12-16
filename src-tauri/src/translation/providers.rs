use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

use super::{
    cache_get, cache_put, compact_source_text, consistency_rules, format_context_block,
    is_non_lexical_dialogue, is_reasoning_model, normalize_model_id, resolve_provider_cheapest,
    sort_gemini_models, sort_openai_models, target_language_name, validate_model_id,
    DEFAULT_MODEL, DEEPSEEK_HOST, GOOGLE_HOST, OPENAI_HOST,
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

fn gemini_http_error(status: u16, raw_body: &str) -> String {
    let detail = serde_json::from_str::<Value>(raw_body)
        .ok()
        .and_then(|v| v.get("error")?.get("message")?.as_str().map(|s| s.trim().to_string()))
        .unwrap_or_default();

    let message = if status == 400
        && !detail.is_empty()
        && (detail.to_ascii_lowercase().contains("api key")
            || detail.to_ascii_lowercase().contains("api_key"))
    {
        "Gemini rejected the API key. Paste a valid Google AI Studio key."
    } else {
        match status {
            400 => "Gemini rejected the request. Check the API key and model in Settings.",
            401 => "Gemini rejected the API key.",
            403 => "Gemini denied access. Check the API key and its project permissions.",
            404 => "The selected Gemini model is unavailable for this key.",
            429 => "The Gemini quota or rate limit was reached. Try again later.",
            503 => "Gemini is temporarily unavailable. Try Translate again in a moment, or choose another model in Settings.",
            _ => "The Gemini service could not complete the request.",
        }
    };
    format!("{message} (HTTP {status})")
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
            return Err(gemini_http_error(status, &body));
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

async fn call_gemini_translate(
    key: &str,
    model: &str,
    target_lang: &str,
    style: &str,
    rows: &[Value],
    context: &[(String, String)],
) -> Result<Vec<String>, String> {
    let client = build_http_client(30)?;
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

    let body = json!({
        "systemInstruction": { "parts": [{ "text": instruction }] },
        "contents": [{ "role": "user", "parts": parts }],
        "generationConfig": {
            "responseMimeType": "application/json",
            "responseSchema": schema,
            "temperature": 0.2
        }
    });

    let url = format!("https://{GOOGLE_HOST}/v1beta/models/{model}:generateContent");
    let resp = client
        .post(&url)
        .header("x-goog-api-key", key.trim())
        .json(&body)
        .send()
        .await
        .map_err(|_| "Could not reach Gemini before the connection timeout.".to_string())?;
    let status = resp.status().as_u16();
    let raw = resp
        .text()
        .await
        .map_err(|_| "Failed reading Gemini translation response.".to_string())?;
    if status != 200 {
        return Err(gemini_http_error(status, &raw));
    }
    let payload: Value = serde_json::from_str(&raw)
        .map_err(|_| "Gemini returned invalid JSON response.".to_string())?;
    let text = payload
        .get("candidates")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(|p| p.get(0))
        .and_then(|p| p.get("text"))
        .and_then(|t| t.as_str())
        .ok_or_else(|| "Gemini returned an empty translation candidate.".to_string())?;

    parse_indexed_translations(text, rows.len())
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
    let client = build_http_client(30)?;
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
        ],
        "response_format": { "type": "json_object" }
    });
    if !is_reasoning_model(model) {
        body["temperature"] = json!(0.2);
    }

    let resp = client
        .post(format!("https://{host}/v1/chat/completions"))
        .bearer_auth(key.trim())
        .json(&body)
        .send()
        .await
        .map_err(|_| format!("Could not reach {label} before the connection timeout."))?;
    let status = resp.status().as_u16();
    let raw = resp
        .text()
        .await
        .map_err(|_| format!("Failed reading {label} translation response."))?;
    if status != 200 {
        return Err(format!("{label} translation failed (HTTP {status})."));
    }
    let payload: Value = serde_json::from_str(&raw)
        .map_err(|_| format!("{label} returned invalid JSON response."))?;
    let text = payload
        .get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|t| t.as_str())
        .ok_or_else(|| format!("{label} returned an empty translation choice."))?;

    parse_indexed_translations(text, rows.len())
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
        if let Some(hit) = cache_get(&kind, target_lang, style, &compacted) {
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
            cache_put(&kind, target_lang, style, &src, &tx);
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
        let err = gemini_http_error(400, r#"{"error":{"message":"API key not valid."}}"#);
        assert!(err.contains("Google AI Studio"));
        assert!(err.contains("HTTP 400"));
    }
}
