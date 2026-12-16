use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;
use tauri::State;

use crate::backend::BackendState;
#[cfg(windows)]
use crate::win32;

#[tauri::command]
pub(crate) async fn get_system_telemetry(state: State<'_, BackendState>) -> Result<serde_json::Value, String> {
    let session = {
        let guard = state.running.lock().map_err(|_| "Backend state unavailable")?;
        guard.as_ref().map(|(_, s)| s.clone())
    };
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(session) = &session {
            let address = session.base_url.trim_start_matches("http://");
            if let Ok(addr) = address.parse() {
                if let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) {
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                    let request = format!(
                        "GET /v1/system/telemetry HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n",
                        session.token
                    );
                    if stream.write_all(request.as_bytes()).is_ok() {
                        let mut bytes = Vec::new();
                        if stream.read_to_end(&mut bytes).is_ok() {
                            let response = String::from_utf8_lossy(&bytes);
                            if (response.starts_with("HTTP/1.1 200") || response.starts_with("HTTP/1.0 200"))
                                && !response.to_ascii_lowercase().contains("transfer-encoding: chunked")
                            {
                                if let Some(body_start) = response.find("\r\n\r\n") {
                                    let body = &response[body_start + 4..];
                                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(body) {
                                        return Ok(val);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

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
                .args(["--query-gpu=name,memory.total,memory.used,driver_version", "--format=csv,noheader,nounits"])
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

            return Ok(serde_json::json!({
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
                    "backend": if session.is_some() { "ready" } else { "standby" },
                    "yolo": "standby",
                    "ogkalu": "standby",
                    "inpainter": "standby"
                }
            }));
        }

        #[cfg(not(windows))]
        Ok(serde_json::json!({}))
    })
    .await
    .map_err(|e| format!("Telemetry worker failed: {e}"))?
}
