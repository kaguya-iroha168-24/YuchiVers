use serde::Serialize;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::Manager;

#[cfg(windows)]
use crate::win32;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Session {
    pub(crate) base_url: String,
    pub(crate) token: String,
}

#[derive(Default)]
pub(crate) struct BackendState {
    pub(crate) running: Mutex<Option<(Child, Session)>>,
    pub(crate) exiting: std::sync::atomic::AtomicBool,
}

pub(crate) fn workspace() -> Result<PathBuf, String> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            let staged = exe_dir.join("runtime/app");
            if staged.join("engine/backend/main.py").is_file() {
                return Ok(staged);
            }
            for ancestor in exe_dir.ancestors() {
                if ancestor.join("engine/backend/main.py").is_file() {
                    return Ok(ancestor.to_path_buf());
                }
            }
        }
    }
    #[cfg(debug_assertions)]
    {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .ok_or("Workspace path unavailable")?
            .to_path_buf();
        if root.join("engine/backend/main.py").is_file() {
            return Ok(root);
        }
    }
    Err("Application backend is missing. Keep the runtime folder beside the executable or run inside the workspace.".into())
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

fn health(port: u16, token: &str) -> bool {
    let mut stream = match TcpStream::connect_timeout(
        &format!("127.0.0.1:{port}").parse().unwrap(),
        Duration::from_millis(350),
    ) {
        Ok(stream) => stream,
        Err(_) => return false,
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(350)));
    let request = format!(
        "GET /v1/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut bytes = Vec::new();
    if stream.read_to_end(&mut bytes).is_err() {
        return false;
    }
    let response = String::from_utf8_lossy(&bytes);
    response.starts_with("HTTP/1.1 200") && response.contains("\"identity\":\"YuchiVers\"")
}

fn stop_backend(child: &mut Child, session: &Session) {
    let address = session.base_url.trim_start_matches("http://");
    if let Ok(addr) = address.parse() {
        if let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
            let request = format!(
                "POST /v1/shutdown HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                session.token
            );
            let _ = stream.write_all(request.as_bytes());
        }
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if child.try_wait().ok().flatten().is_none() {
        #[cfg(windows)]
        {
            // `child` still holds its open Win32 kernel process HANDLE here,
            // so the OS cannot have reassigned `child.id()` to another process.
            use std::os::windows::process::CommandExt;
            let _ = Command::new("taskkill")
                .args(["/PID", &child.id().to_string(), "/T", "/F"])
                .creation_flags(0x08000000)
                .output();
        }
        let _ = child.kill();
    }
    let _ = child.wait();
}

pub(crate) fn ensure_backend_process(state: &BackendState, origin: Option<&str>) -> Result<(u16, Session, u32), String> {
    let mut guard = state.running.lock().map_err(|_| "Backend state unavailable")?;
    if state.exiting.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("Application is shutting down.".into());
    }
    if let Some((child, session)) = guard.as_mut() {
        if child.try_wait().map_err(|error| error.to_string())?.is_none() {
            let port = tauri::Url::parse(&session.base_url)
                .ok()
                .and_then(|url| url.port())
                .ok_or("Backend address unavailable")?;
            let pid = child.id();
            return Ok((port, session.clone(), pid));
        }
        *guard = None;
    }
    let root = workspace()?;
    let mut python_candidates = Vec::new();
    if let Some(parent) = root.parent() {
        python_candidates.push(parent.join("python/python.exe"));
    }
    python_candidates.push(root.join(".venv-standalone/Scripts/python.exe"));
    python_candidates.push(root.join(".venv/Scripts/python.exe"));
    let python = python_candidates
        .into_iter()
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| "Python environment missing. Run setup first in the Tauri workspace.".to_string())?;
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
    let port = listener.local_addr().map_err(|error| error.to_string())?.port();
    drop(listener);
    let token = uuid::Uuid::new_v4().simple().to_string();
    let cache = root.join(".cache");
    let temp = cache.join("tmp");
    std::fs::create_dir_all(&temp).map_err(|error| error.to_string())?;
    let stderr_log = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(cache.join("backend-stderr.log"))
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());
    let mut command = Command::new(python);
    command
        .current_dir(&root)
        .args(["-m", "backend.main", "--port", &port.to_string()])
        .env("YUCHI_TAURI_TOKEN", &token)
        .env("YUCHI_PARENT_PID", std::process::id().to_string())
        .env("PYTHONPYCACHEPREFIX", cache.join("pycache"))
        .env("YUCHI_LABS_SETTINGS_DIR", cache.join("settings"))
        .env("TEMP", &temp)
        .env("TMP", &temp)
        .env_remove("PYTHONHOME")
        .env("PYTHONPATH", root.join("engine"))
        .stdout(Stdio::null())
        .stderr(stderr_log);
    if let Some(orig) = origin {
        command.env("YUCHI_FRONTEND_ORIGIN", orig);
    }
    #[cfg(windows)]
    {
        if let Some(ctime) = win32::current_process_creation_filetime() {
            command.env("YUCHI_PARENT_CREATION_FILETIME", ctime.to_string());
        }
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let child = command.spawn().map_err(|error| format!("Backend failed to start: {error}"))?;
    #[cfg(windows)]
    win32::assign_child_to_kill_on_close_job(&child);
    let pid = child.id();
    let session = Session {
        base_url: format!("http://127.0.0.1:{port}"),
        token,
    };
    *guard = Some((child, session.clone()));
    Ok((port, session, pid))
}

fn read_backend_stderr_tail(cache: &Path) -> String {
    std::fs::read_to_string(cache.join("backend-stderr.log"))
        .ok()
        .map(|s| {
            let trimmed = s.trim();
            if trimmed.len() > 600 {
                trimmed[trimmed.len() - 600..].to_string()
            } else {
                trimmed.to_string()
            }
        })
        .unwrap_or_default()
}

pub(crate) fn wait_for_backend_healthy(
    state: &BackendState,
    port: u16,
    session: &Session,
    pid: u32,
) -> Result<Session, String> {
    let cache = workspace()?.join(".cache");
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if state.exiting.load(std::sync::atomic::Ordering::SeqCst) {
            if let Ok(mut guard) = state.running.lock() {
                if guard.as_ref().map(|(c, _)| c.id()) == Some(pid) {
                    if let Some((mut child, s)) = guard.take() {
                        stop_backend(&mut child, &s);
                    }
                }
            }
            return Err("Application is shutting down.".into());
        }
        if health(port, &session.token) {
            // Safe measurement marker: no session token or request headers.
            let _ = std::fs::write(
                cache.join("backend-ready.json"),
                format!("{{\"backendPid\":{},\"phase\":\"authenticated_backend_healthy\"}}", pid),
            );
            return Ok(session.clone());
        }
        if let Ok(mut guard) = state.running.lock() {
            match guard.as_mut() {
                Some((child, _)) if child.id() == pid => {
                    if child.try_wait().map_err(|error| error.to_string())?.is_some() {
                        *guard = None;
                        let detail = read_backend_stderr_tail(&cache);
                        if detail.is_empty() {
                            return Err("Python backend exited during startup. Check the local runtime and dependencies.".into());
                        }
                        return Err(format!("Python backend exited during startup: {detail}"));
                    }
                }
                _ => return Err("Backend session was replaced or stopped.".into()),
            }
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    if let Ok(mut guard) = state.running.lock() {
        if guard.as_ref().map(|(c, _)| c.id()) == Some(pid) {
            if let Some((mut child, s)) = guard.take() {
                stop_backend(&mut child, &s);
            }
        }
    }
    let detail = read_backend_stderr_tail(&cache);
    if detail.is_empty() {
        Err("Python backend did not pass its health check in 20 seconds.".into())
    } else {
        Err(format!("Python backend did not pass its health check in 20 seconds. Log: {detail}"))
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

pub(crate) fn shutdown_owned_backend(app: &tauri::AppHandle) {
    if let Some(state) = app.try_state::<BackendState>() {
        state.exiting.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Ok(mut guard) = state.running.lock() {
            if let Some((mut child, session)) = guard.take() {
                stop_backend(&mut child, &session);
            }
        }
    }
    if let Ok(root) = workspace() {
        let _ = std::fs::remove_file(root.join(".cache/backend-ready.json"));
    }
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
