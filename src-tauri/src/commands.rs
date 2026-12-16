use tauri::Manager;

use crate::backend::{
    ensure_backend_process, frontend_origin, wait_for_backend_healthy, BackendState, Session,
};
#[cfg(windows)]
use crate::win32;

#[tauri::command]
pub(crate) async fn bootstrap(app: tauri::AppHandle, window: tauri::WebviewWindow) -> Result<Session, String> {
    // Use the actual native URL, including Tauri CLI's built-in dev server.
    // No token or caller-supplied origin is accepted from React.
    let origin = frontend_origin(&window.url().map_err(|error| error.to_string())?)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<BackendState>();
        let (port, session, pid) = ensure_backend_process(&state, Some(&origin))?;
        wait_for_backend_healthy(&state, port, &session, pid)
    })
    .await
    .map_err(|e| format!("Bootstrap worker failed: {e}"))?
}

#[tauri::command]
pub(crate) async fn reveal_path(path: String) -> Result<bool, String> {
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(move || {
            use std::os::windows::process::CommandExt;
            let p = std::path::Path::new(&path);
            if !p.exists() {
                return Ok(false);
            }
            let canon = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
            let clean = canon.to_string_lossy().trim_start_matches(r"\\?\").to_string();
            if clean.contains('"') || clean.contains('\r') || clean.contains('\n') {
                return Err("Invalid characters in target path.".into());
            }
            let mut cmd = std::process::Command::new("explorer.exe");
            if p.is_file() {
                cmd.raw_arg(format!("/select,\"{clean}\""));
            } else {
                cmd.arg(&clean);
            }
            cmd.creation_flags(0x08000000);
            let _ = cmd.spawn();
            Ok(true)
        })
        .await
        .map_err(|e| format!("Reveal failed: {e}"))?
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Ok(false)
    }
}

#[tauri::command]
pub(crate) async fn pick_export_directory(
    initial_dir: Option<String>,
    title: Option<String>,
) -> Result<Option<String>, String> {
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(move || {
            let dialog_title = title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .unwrap_or("Pilih Folder");
            win32::pick_folder_modern_win32(dialog_title, initial_dir.as_deref())
        })
        .await
        .map_err(|e| format!("Folder picker failed: {e}"))?
    }
    #[cfg(not(windows))]
    {
        let _ = (initial_dir, title);
        Ok(None)
    }
}

#[tauri::command]
pub(crate) async fn open_exported_file(path: String, prefer_krita: bool) -> Result<bool, String> {
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(move || {
            use std::os::windows::process::CommandExt;
            let p = std::path::Path::new(&path);
            if !p.is_file() {
                return Ok(false);
            }
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            let allowed = matches!(
                ext.as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "pdf" | "cbz" | "zip" | "epub" | "psd" | "ora" | "kra" | "yui" | "yuchiclean" | "mangaclean" | "json" | "txt"
            );
            if !allowed {
                return Err(format!("Opening file type '.{ext}' is not permitted."));
            }
            let canon = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
            let clean = canon.to_string_lossy().trim_start_matches(r"\\?\").to_string();
            if prefer_krita {
                let mut candidates: Vec<std::path::PathBuf> = Vec::new();
                if let Ok(pf) = std::env::var("ProgramFiles") {
                    candidates.push(std::path::Path::new(&pf).join("Krita (x64)").join("bin").join("krita.exe"));
                    candidates.push(std::path::Path::new(&pf).join("Krita").join("bin").join("krita.exe"));
                }
                if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
                    candidates.push(std::path::Path::new(&pf86).join("Krita").join("bin").join("krita.exe"));
                }
                if let Ok(local) = std::env::var("LOCALAPPDATA") {
                    candidates.push(std::path::Path::new(&local).join("Programs").join("Krita").join("bin").join("krita.exe"));
                }
                if let Some(found) = candidates.into_iter().find(|c| c.is_file()) {
                    let _ = std::process::Command::new(found).arg(&clean).spawn();
                    return Ok(true);
                }
                if let Ok(where_out) = std::process::Command::new("where")
                    .arg("krita")
                    .creation_flags(0x08000000)
                    .output()
                {
                    if where_out.status.success() {
                        let first = String::from_utf8_lossy(&where_out.stdout)
                            .lines()
                            .next()
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        if !first.is_empty() {
                            let _ = std::process::Command::new(first).arg(&clean).spawn();
                            return Ok(true);
                        }
                    }
                }
            }
            // Direct Win32 ShellExecuteW (no cmd.exe shell interpolation)
            Ok(win32::shell_execute_open(&clean))
        })
        .await
        .map_err(|e| format!("Open file failed: {e}"))?
    }
    #[cfg(not(windows))]
    {
        let _ = (path, prefer_krita);
        Ok(false)
    }
}

#[tauri::command]
pub(crate) async fn open_external_url(url: String) -> Result<bool, String> {
    let parsed = tauri::Url::parse(url.trim()).map_err(|e| format!("Invalid URL: {e}"))?;
    if parsed.scheme() != "https" {
        return Err("Only https URLs are allowed.".into());
    }
    let clean = parsed.to_string();
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(move || Ok(win32::shell_execute_open(&clean)))
            .await
            .map_err(|e| format!("Open URL failed: {e}"))?
    }
    #[cfg(not(windows))]
    {
        let _ = clean;
        Ok(false)
    }
}
