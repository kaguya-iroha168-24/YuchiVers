#[tauri::command]
pub(crate) async fn get_system_telemetry() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::server::routes::collect_native_telemetry)
        .await
        .map_err(|e| format!("Telemetry worker failed: {e}"))
}
