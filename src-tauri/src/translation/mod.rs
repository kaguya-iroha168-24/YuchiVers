pub(crate) mod providers;

use std::collections::{HashSet, VecDeque};
use std::sync::{Mutex, OnceLock};

pub const DEFAULT_MODEL: &str = "gemini-2.5-flash-lite";
pub const TRANSLATION_CACHE_MAX: usize = 2048;
pub const CONTEXT_HISTORY_LIMIT: usize = 16;

pub const GOOGLE_HOST: &str = "generativelanguage.googleapis.com";
pub const VERTEX_EXPRESS_HOST: &str = "aiplatform.googleapis.com";
pub const OPENAI_HOST: &str = "api.openai.com";
pub const DEEPSEEK_HOST: &str = "api.deepseek.com";

pub const OPENAI_PRIORITY_MODELS: &[&str] = &[
    "gpt-4o-mini",
    "gpt-4.1-mini",
    "gpt-4.1-nano",
    "gpt-4o",
    "gpt-4.1",
];
pub const DEEPSEEK_PRIORITY_MODELS: &[&str] = &["deepseek-chat", "deepseek-reasoner"];
pub const FLASH_LITE_PRIORITY: &[&str] = &[
    "gemini-2.5-flash-lite",
    "gemini-3.5-flash-lite",
    "gemini-3.1-flash-lite",
    "gemini-2.0-flash-lite",
];
pub const GEMINI_PRIORITY_MODELS: &[&str] = &[
    "gemini-2.5-flash-lite",
    "gemini-2.5-flash",
    "gemini-2.5-pro",
    "gemini-3.5-flash-lite",
    "gemini-3.1-flash-lite",
    "gemini-2.0-flash-lite",
    "gemini-2.0-flash",
];
const EXCLUDED_VARIANT_TOKENS: &[&str] = &[
    "-tts",
    "-image",
    "-audio",
    "-live",
    "-robotics",
    "-computer-use",
];

pub fn compact_source_text(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    let mut collapsed = String::with_capacity(trimmed.len());
    let mut prev_space = false;
    let mut newline_run = 0usize;
    for ch in trimmed.chars() {
        if ch == ' ' || ch == '\t' {
            if !prev_space {
                collapsed.push(' ');
                prev_space = true;
            }
            newline_run = 0;
        } else if ch == '\n' {
            prev_space = false;
            newline_run += 1;
            if newline_run <= 2 {
                collapsed.push('\n');
            }
        } else {
            prev_space = false;
            newline_run = 0;
            collapsed.push(ch);
        }
    }
    if collapsed.chars().count() > max_chars {
        collapsed.chars().take(max_chars).collect()
    } else {
        collapsed
    }
}

pub fn is_non_lexical_dialogue(text: &str) -> bool {
    let stripped = text.trim();
    if stripped.is_empty() {
        return false;
    }
    stripped.chars().all(|c| {
        c.is_whitespace()
            || matches!(
                c,
                '.' | '…'
                    | '!'
                    | '?'
                    | '-'
                    | '—'
                    | '–'
                    | '―'
                    | '~'
                    | '・'
                    | '。'
                    | '、'
                    | '「'
                    | '」'
                    | '『'
                    | '』'
                    | '('
                    | ')'
                    | '['
                    | ']'
                    | '！'
                    | '？'
            )
    })
}

pub fn target_language_name(lang_pair: Option<&str>) -> &'static str {
    let val = lang_pair.unwrap_or("").trim().to_ascii_uppercase();
    if val.ends_with("EN") || val == "EN" {
        "English"
    } else {
        "Indonesian"
    }
}

pub fn consistency_rules(target: &str, vision: bool) -> String {
    if vision {
        format!(
            "OCR+translate each crop #id in reading order as one connected manga scene into concise, natural {target}. \
            Rules: keep pronouns, character gender (use visual cues from the full page image when given), names, and repeated terms/jokes strictly consistent across all bubbles. \
            Avoid stiff/robotic phrasing. Put verbatim source in source and natural concise dialogue in text. \
            Leave both source and text blank if unreadable/non-text. Do not guess. Return 1 item per id."
        )
    } else {
        format!(
            "Translate manga dialogue lines in reading order as one connected scene into concise, natural {target}. \
            Rules: keep pronouns, character gender, names, honorifics, and repeated terms/jokes strictly consistent across all lines. \
            Data only; preserve meaning, tone, and line breaks without stiff/robotic phrasing. Return 1 item per id."
        )
    }
}

pub fn format_context_block(context: &[(String, String)]) -> String {
    if context.is_empty() {
        return String::new();
    }
    let start = context.len().saturating_sub(CONTEXT_HISTORY_LIMIT);
    let mut lines = Vec::new();
    for (src, tx) in &context[start..] {
        let clean_src = compact_source_text(src, 120);
        let clean_tx = compact_source_text(tx, 120);
        if !clean_src.is_empty() && !clean_tx.is_empty() {
            let src_json = serde_json::to_string(&clean_src).unwrap_or_default();
            let tx_json = serde_json::to_string(&clean_tx).unwrap_or_default();
            lines.push(format!("- {src_json} => {tx_json}"));
        }
    }
    if lines.is_empty() {
        return String::new();
    }
    format!(
        "PREVIOUS DIALOGUE CONTEXT (keep pronouns, character gender, names & recurring terms strictly consistent with these lines; do NOT re-output them):\n{}",
        lines.join("\n")
    )
}

pub fn normalize_model_id(model: Option<&str>, fallback: &str) -> String {
    let Some(raw) = model else {
        return fallback.to_string();
    };
    let trimmed = raw.trim();
    let stripped = if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("models/") {
        trimmed[7..].trim()
    } else {
        trimmed
    };
    if stripped.is_empty() {
        fallback.to_string()
    } else {
        stripped.to_string()
    }
}

pub fn validate_model_id(model: &str) -> Result<String, String> {
    let clean = normalize_model_id(Some(model), "");
    let valid_chars = clean
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'));
    if clean.is_empty() || clean.len() > 100 || !valid_chars {
        return Err("Enter a valid model ID.".into());
    }
    Ok(clean)
}

pub fn is_reasoning_model(model: &str) -> bool {
    let low = model.trim().to_ascii_lowercase();
    low == "deepseek-reasoner" || low.starts_with("o1") || low.starts_with("o3") || low.starts_with("o4")
}

fn gemini_model_sort_key(name: &str) -> (u8, usize, String) {
    let lower = name.to_ascii_lowercase();
    let is_niche = EXCLUDED_VARIANT_TOKENS.iter().any(|t| lower.contains(t));
    if let Some(pos) = GEMINI_PRIORITY_MODELS.iter().position(|&m| m == lower) {
        return (0, pos * 2, lower);
    }
    if !is_niche {
        for (idx, prefix) in GEMINI_PRIORITY_MODELS.iter().enumerate() {
            if lower.starts_with(prefix) {
                return (0, idx * 2 + 1, lower);
            }
        }
    }
    if lower.starts_with("gemini-") && lower.contains("flash") && !is_niche {
        return (1, usize::from(lower.contains("lite")), lower);
    }
    if lower.starts_with("gemini-") && lower.contains("pro") && !is_niche {
        return (2, 0, lower);
    }
    if lower.starts_with("gemini-") && !is_niche {
        return (3, 0, lower);
    }
    (4, usize::from(is_niche), lower)
}

pub fn sort_gemini_models(models: &[String]) -> Vec<String> {
    let mut unique = Vec::new();
    let mut seen = HashSet::new();
    for item in models {
        let clean = normalize_model_id(Some(item), "");
        if !clean.is_empty() && seen.insert(clean.clone()) {
            unique.push(clean);
        }
    }
    unique.sort_by_key(|m| gemini_model_sort_key(m));
    unique
}

pub fn sort_openai_models(models: &[String], provider_kind: &str) -> Vec<String> {
    let priority = if provider_kind == "deepseek" {
        DEEPSEEK_PRIORITY_MODELS
    } else {
        OPENAI_PRIORITY_MODELS
    };
    let mut unique = Vec::new();
    let mut seen = HashSet::new();
    for item in models {
        let clean = item.trim().to_string();
        if !clean.is_empty() && seen.insert(clean.clone()) {
            unique.push(clean);
        }
    }
    unique.sort_by_key(|name| {
        let lower = name.to_ascii_lowercase();
        if let Some(pos) = priority.iter().position(|&m| m == lower) {
            return (0u8, pos, lower);
        }
        if lower.contains("mini") || lower.contains("chat") {
            return (1u8, 0, lower);
        }
        (2u8, 0, lower)
    });
    unique
}

pub fn resolve_cheapest_flash_lite(available: &[String]) -> Option<String> {
    if available.is_empty() {
        return None;
    }
    for pref in FLASH_LITE_PRIORITY {
        if let Some(found) = available.iter().find(|m| m.eq_ignore_ascii_case(pref)) {
            return Some(found.clone());
        }
    }
    if let Some(found) = available.iter().find(|m| {
        let low = m.to_ascii_lowercase();
        low.contains("flash-lite") && !EXCLUDED_VARIANT_TOKENS.iter().any(|t| low.contains(t))
    }) {
        return Some(found.clone());
    }
    if let Some(found) = available.iter().find(|m| {
        let low = m.to_ascii_lowercase();
        low.contains("flash") && !EXCLUDED_VARIANT_TOKENS.iter().any(|t| low.contains(t))
    }) {
        return Some(found.clone());
    }
    available.first().cloned()
}

pub fn resolve_provider_cheapest(models: &[String], provider_kind: &str) -> Option<String> {
    if models.is_empty() {
        return None;
    }
    if provider_kind == "gemini" {
        return resolve_cheapest_flash_lite(models);
    }
    if provider_kind == "deepseek" {
        for cand in DEEPSEEK_PRIORITY_MODELS {
            if let Some(found) = models.iter().find(|m| m.as_str() == *cand) {
                return Some(found.clone());
            }
        }
        return models.first().cloned();
    }
    for cand in ["gpt-4o-mini", "gpt-4.1-mini", "gpt-4.1-nano"] {
        if let Some(found) = models.iter().find(|m| m.as_str() == cand) {
            return Some(found.clone());
        }
    }
    if let Some(found) = models.iter().find(|m| {
        let low = m.to_ascii_lowercase();
        low.contains("mini") || low.contains("nano")
    }) {
        return Some(found.clone());
    }
    models.first().cloned()
}

type CacheKey = (String, String, String, String);

struct LruCache {
    capacity: usize,
    entries: VecDeque<(CacheKey, String)>,
}

impl LruCache {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: VecDeque::with_capacity(capacity.min(256)),
        }
    }

    fn get(&mut self, key: &CacheKey) -> Option<String> {
        let pos = self.entries.iter().position(|(k, _)| k == key)?;
        let item = self.entries.remove(pos)?;
        let val = item.1.clone();
        self.entries.push_back(item);
        Some(val)
    }

    fn put(&mut self, key: CacheKey, value: String) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key) {
            self.entries.remove(pos);
        }
        self.entries.push_back((key, value));
        while self.entries.len() > self.capacity {
            self.entries.pop_front();
        }
    }
}

static GLOBAL_CACHE: OnceLock<Mutex<LruCache>> = OnceLock::new();

fn cache_lock() -> &'static Mutex<LruCache> {
    GLOBAL_CACHE.get_or_init(|| Mutex::new(LruCache::new(TRANSLATION_CACHE_MAX)))
}

pub fn cache_get(provider_kind: &str, target_lang: &str, style: &str, source_text: &str) -> Option<String> {
    let key = (
        provider_kind.to_string(),
        target_lang.to_string(),
        style.to_string(),
        source_text.to_string(),
    );
    cache_lock().lock().ok()?.get(&key)
}

pub fn cache_put(provider_kind: &str, target_lang: &str, style: &str, source_text: &str, translated: &str) {
    if source_text.is_empty() || translated.is_empty() {
        return;
    }
    let key = (
        provider_kind.to_string(),
        target_lang.to_string(),
        style.to_string(),
        source_text.to_string(),
    );
    if let Ok(mut guard) = cache_lock().lock() {
        guard.put(key, translated.to_string());
    }
}

pub fn cache_clear() {
    if let Ok(mut guard) = cache_lock().lock() {
        guard.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_lexical_and_compaction_match_python() {
        assert!(is_non_lexical_dialogue("...?!"));
        assert!(is_non_lexical_dialogue("！？…"));
        assert!(!is_non_lexical_dialogue("Hello!"));
        assert!(!is_non_lexical_dialogue("   "));
        assert_eq!(compact_source_text("  foo   bar\n\n\n\nbaz  ", 50), "foo bar\n\nbaz");
    }

    #[test]
    fn model_normalization_and_sorting_prioritize_flash_lite() {
        assert_eq!(normalize_model_id(Some("models/gemini-2.5-flash"), DEFAULT_MODEL), "gemini-2.5-flash");
        assert!(validate_model_id("gemini-2.5-flash").is_ok());
        assert!(validate_model_id("bad model/id!").is_err());

        let models = vec![
            "gemini-2.0-pro".into(),
            "models/gemini-2.5-flash-tts".into(),
            "models/gemini-2.5-flash-lite".into(),
            "gemini-2.5-flash".into(),
        ];
        let sorted = sort_gemini_models(&models);
        assert_eq!(sorted[0], "gemini-2.5-flash-lite");
        assert_eq!(sorted[1], "gemini-2.5-flash");
        assert_eq!(resolve_provider_cheapest(&sorted, "gemini").as_deref(), Some("gemini-2.5-flash-lite"));
    }

    #[test]
    fn lru_cache_evicts_oldest_entry() {
        let mut cache = LruCache::new(2);
        let k1 = ("g".into(), "id".into(), "".into(), "a".into());
        let k2 = ("g".into(), "id".into(), "".into(), "b".into());
        let k3 = ("g".into(), "id".into(), "".into(), "c".into());
        cache.put(k1.clone(), "1".into());
        cache.put(k2.clone(), "2".into());
        assert_eq!(cache.get(&k1).as_deref(), Some("1"));
        cache.put(k3.clone(), "3".into());
        assert!(cache.get(&k2).is_none());
        assert_eq!(cache.get(&k1).as_deref(), Some("1"));
        assert_eq!(cache.get(&k3).as_deref(), Some("3"));
    }

    #[test]
    fn context_block_formats_and_caps_history() {
        let ctx = vec![("こんにちは".to_string(), "Halo".to_string())];
        let block = format_context_block(&ctx);
        assert!(block.contains("PREVIOUS DIALOGUE CONTEXT"));
        assert!(block.contains("\"こんにちは\" => \"Halo\""));
    }
}
