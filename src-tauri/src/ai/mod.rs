pub(crate) mod inpaint;
pub(crate) mod ogkalu;
pub(crate) mod ppocr;
pub(crate) mod yolo26;

use ort::environment::Environment;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

static ORT_ENV: OnceLock<Environment> = OnceLock::new();
static ACTIVE_PROVIDER: Mutex<Option<&'static str>> = Mutex::new(None);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EnginePrefs {
    /// `"auto"` = try DirectML GPU on Windows with automatic CPU fallback; `"cpu"` = force CPU only.
    pub execution_provider: String,
}

impl Default for EnginePrefs {
    fn default() -> Self {
        Self {
            execution_provider: "auto".to_string(),
        }
    }
}

fn normalize_execution_provider(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "cpu" => "cpu".to_string(),
        _ => "auto".to_string(),
    }
}

fn engine_prefs_path() -> PathBuf {
    crate::backend::writable_data_dir().join("engine_prefs.json")
}

pub(crate) fn load_engine_prefs() -> EnginePrefs {
    let path = engine_prefs_path();
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return EnginePrefs::default();
    };
    let mut parsed: EnginePrefs = serde_json::from_str(&raw).unwrap_or_default();
    parsed.execution_provider = normalize_execution_provider(&parsed.execution_provider);
    parsed
}

pub(crate) fn save_engine_prefs(prefs: &EnginePrefs) -> Result<EnginePrefs, String> {
    let normalized = EnginePrefs {
        execution_provider: normalize_execution_provider(&prefs.execution_provider),
    };
    let path = engine_prefs_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let body = serde_json::to_string_pretty(&normalized)
        .map_err(|e| format!("Failed serializing engine preferences: {e}"))?;
    std::fs::write(&path, body).map_err(|e| format!("Failed saving engine preferences: {e}"))?;
    reset_all_sessions();
    Ok(normalized)
}

pub(crate) fn directml_compiled() -> bool {
    cfg!(target_os = "windows")
}

pub(crate) fn record_active_provider(provider: &'static str) {
    if let Ok(mut guard) = ACTIVE_PROVIDER.lock() {
        // Prefer reporting DirectML (GPU) if any active model (e.g. LaMa) bound to GPU.
        if *guard != Some("DirectML (GPU)") || provider == "DirectML (GPU)" {
            *guard = Some(provider);
        }
    }
}

pub(crate) fn active_execution_provider() -> String {
    if let Ok(guard) = ACTIVE_PROVIDER.lock() {
        if let Some(p) = *guard {
            return p.to_string();
        }
    }
    let prefs = load_engine_prefs();
    if prefs.execution_provider == "cpu" || !directml_compiled() {
        "CPU".to_string()
    } else {
        "Auto (DirectML siap)".to_string()
    }
}

/// Clears cached ONNX sessions so the next inference picks up a changed GPU/CPU preference
/// without requiring an application restart.
pub(crate) fn reset_all_sessions() {
    if let Ok(mut guard) = ACTIVE_PROVIDER.lock() {
        *guard = None;
    }
    inpaint::reset_session();
    ogkalu::reset_session();
    ppocr::reset_session();
    yolo26::reset_sessions();
}

pub(crate) fn ort_environment() -> Result<&'static Environment, String> {
    if let Some(env) = ORT_ENV.get() {
        return Ok(env);
    }
    let env = ort::init()
        .with_name("YuchiVers")
        .build()
        .map_err(|e| format!("Failed initializing ONNX Runtime environment: {e}"))?;
    let _ = ORT_ENV.set(env);
    ORT_ENV
        .get()
        .ok_or_else(|| "Failed storing ONNX Runtime environment.".to_string())
}

/// Build an ONNX Runtime session using DirectML GPU when enabled and available on Windows,
/// with automatic safe fallback to CPU if DirectML initialization or model loading fails.
pub(crate) fn build_ort_session(
    path: &Path,
    opt_level: GraphOptimizationLevel,
    intra_threads: usize,
    prefer_gpu: bool,
    model_label: &str,
) -> Result<(Session, &'static str), String> {
    let env = ort_environment()?;
    let prefs = load_engine_prefs();
    let want_gpu = prefer_gpu && prefs.execution_provider != "cpu";

    #[cfg(target_os = "windows")]
    if want_gpu {
        let dml_ep = ort::ep::DirectML::default()
            .with_performance_preference(ort::ep::directml::PerformancePreference::HighPerformance)
            .build()
            .error_on_failure();
        let attempt: Result<Session, String> = (|| {
            let mut b = Session::builder(env)
                .map_err(|e| e.to_string())?
                .with_execution_providers([dml_ep])
                .map_err(|e| e.to_string())?
                .with_memory_pattern(false)
                .map_err(|e| e.to_string())?
                .with_parallel_execution(false)
                .map_err(|e| e.to_string())?
                .with_optimization_level(opt_level)
                .map_err(|e| e.to_string())?
                .with_intra_threads(intra_threads)
                .map_err(|e| e.to_string())?
                .with_inter_threads(1)
                .map_err(|e| e.to_string())?;
            b.commit_from_file(path).map_err(|e| e.to_string())
        })();
        match attempt {
            Ok(session) => {
                record_active_provider("DirectML (GPU)");
                return Ok((session, "DirectML (GPU)"));
            }
            Err(err) => {
                eprintln!(
                    "[YuchiVers] DirectML GPU unavailable for {model_label} ({err}); falling back to CPU."
                );
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = want_gpu;

    let session = Session::builder(env)
        .map_err(|e| format!("Failed creating {model_label} session builder: {e}"))?
        .with_optimization_level(opt_level)
        .map_err(|e| format!("Failed setting {model_label} optimization level: {e}"))?
        .with_intra_threads(intra_threads)
        .map_err(|e| format!("Failed setting {model_label} intra threads: {e}"))?
        .with_inter_threads(1)
        .map_err(|e| format!("Failed setting {model_label} inter threads: {e}"))?
        .commit_from_file(path)
        .map_err(|e| format!("Failed loading {model_label} ONNX model: {e}"))?;

    record_active_provider("CPU");
    Ok((session, "CPU"))
}
