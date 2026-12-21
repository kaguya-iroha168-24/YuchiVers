use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Session {
    pub(crate) base_url: String,
    pub(crate) token: String,
}

pub(crate) fn workspace() -> Result<PathBuf, String> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            if exe_dir.join("resources/models").is_dir() {
                return Ok(exe_dir.to_path_buf());
            }
            if exe_dir.join("_up_/resources/models").is_dir() {
                return Ok(exe_dir.join("_up_"));
            }
            for ancestor in exe_dir.ancestors() {
                if ancestor.join("resources/models").is_dir() {
                    return Ok(ancestor.to_path_buf());
                }
                if ancestor.join("_up_/resources/models").is_dir() {
                    return Ok(ancestor.join("_up_"));
                }
            }
            return Ok(exe_dir.to_path_buf());
        }
    }
    #[cfg(debug_assertions)]
    {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .ok_or("Workspace path unavailable")?
            .to_path_buf();
        return Ok(root);
    }
    #[cfg(not(debug_assertions))]
    Err("Application workspace directory unavailable.".into())
}

/// Return a guaranteed-writable per-user directory for caches and default outputs
/// (avoids Access Denied under MSI installs in `C:\Program Files\YuchiVers`).
pub(crate) fn writable_data_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let trimmed = local.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("YuchiVersLabs").join("YuchiClean");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let trimmed = home.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join(".yuchivers");
        }
    }
    workspace().unwrap_or_else(|_| std::env::temp_dir().join("YuchiVers"))
}

pub(crate) fn frontend_origin(url: &tauri::Url) -> Result<String, String> {
    let origin = url.origin().ascii_serialization();
    let local_dev = url.scheme() == "http" && url.host_str() == Some("127.0.0.1") && url.port().is_some();
    if local_dev || matches!(origin.as_str(), "http://tauri.localhost" | "https://tauri.localhost") {
        Ok(origin)
    } else if url.scheme() == "tauri" && url.host_str() == Some("localhost") {
        Ok("tauri://localhost".into())
    } else {
        Err("Backend access requires the application's local WebView origin.".into())
    }
}

pub(crate) fn check_webview_profile_available(data: &Path) -> Result<(), String> {
    std::fs::create_dir_all(data).map_err(|e| e.to_string())?;
    let lock_file = data.join("EBWebView/Default/LOCK");
    if lock_file.is_file() {
        let mut last_err = None;
        for _ in 0..5 {
            match std::fs::OpenOptions::new().read(true).write(true).open(&lock_file) {
                Ok(_handle) => return Ok(()),
                Err(err) => {
                    last_err = Some(err.to_string());
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
        if let Some(err) = last_err {
            return Err(format!("EBWebView/Default/LOCK is in use: {err}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::frontend_origin;

    #[test]
    fn actual_native_origins_only() {
        for (url, expected) in [
            ("http://127.0.0.1:49173/index.html", "http://127.0.0.1:49173"),
            ("http://tauri.localhost/", "http://tauri.localhost"),
            ("https://tauri.localhost/", "https://tauri.localhost"),
            ("tauri://localhost/", "tauri://localhost"),
        ] {
            assert_eq!(frontend_origin(&tauri::Url::parse(url).unwrap()).unwrap(), expected);
        }
        for url in [
            "https://example.com/",
            "http://127.0.0.1/",
            "http://localhost:49173/",
            "http://192.168.1.2:49173/",
        ] {
            assert!(frontend_origin(&tauri::Url::parse(url).unwrap()).is_err());
        }
    }
}
