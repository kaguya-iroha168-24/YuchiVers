pub(crate) mod inpaint;
pub(crate) mod ogkalu;
pub(crate) mod ppocr;

use ort::environment::Environment;
use std::sync::OnceLock;

static ORT_ENV: OnceLock<Environment> = OnceLock::new();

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
