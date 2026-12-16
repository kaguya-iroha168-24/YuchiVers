mod ai;
mod backend;
mod commands;
mod fonts;
mod io;
mod telemetry;
mod translation;
mod typeset;
#[cfg(windows)]
mod win32;

use backend::{check_webview_profile_available, shutdown_owned_backend, workspace, BackendState};
#[cfg(not(debug_assertions))]
use backend::{ensure_backend_process, wait_for_backend_healthy};
#[cfg(not(debug_assertions))]
use tauri::Manager;

pub fn run() {
    tauri::Builder::default()
        .manage(BackendState::default())
        .setup(|app| {
            let root = workspace().map_err(std::io::Error::other)?;
            #[cfg(windows)]
            if !win32::acquire_instance_mutex(&root) {
                let (existing_pid, focused) = win32::find_and_focus_same_exe_window();
                let msg = if focused {
                    format!(
                        "YuchiVers sudah berjalan (PID {}). Jendela yang terbuka telah difokuskan; instance baru keluar dengan aman agar perubahan yang belum disimpan tetap terlindungi.",
                        existing_pid.unwrap_or(0)
                    )
                } else {
                    format!(
                        "YuchiVers sudah berjalan atau sedang memuat dari folder ini (PID {}). Instance baru keluar dengan aman tanpa menghentikan proses yang ada.",
                        existing_pid.unwrap_or(0)
                    )
                };
                win32::record_and_notify_startup_guard(
                    &root,
                    "blocked_already_running",
                    if focused { "existing_window_focused" } else { "existing_instance_active" },
                    existing_pid,
                    focused,
                    &msg,
                );
                std::process::exit(0);
            }
            let data = root.join(".cache/webview");
            if let Err(lock_err) = check_webview_profile_available(&data) {
                #[cfg(windows)]
                {
                    let (existing_pid, focused) = win32::find_and_focus_same_exe_window();
                    let msg = format!(
                        "Profil WebView (.cache/webview) sedang digunakan atau terkunci ({lock_err}). Instance baru keluar dengan aman tanpa menghentikan proses lain agar data yang belum disimpan tetap aman."
                    );
                    win32::record_and_notify_startup_guard(
                        &root,
                        "blocked_webview_locked",
                        "webview_profile_in_use",
                        existing_pid,
                        focused,
                        &msg,
                    );
                    win32::release_instance_mutex();
                    std::process::exit(0);
                }
                #[cfg(not(windows))]
                return Err(std::io::Error::other(lock_err).into());
            }
            #[cfg(not(debug_assertions))]
            if let Some(state) = app.try_state::<BackendState>() {
                if let Ok((port, session, pid)) = ensure_backend_process(&state, None) {
                    let app_handle = app.handle().clone();
                    std::thread::spawn(move || {
                        if let Some(st) = app_handle.try_state::<BackendState>() {
                            let _ = wait_for_backend_healthy(&st, port, &session, pid);
                        }
                    });
                }
            }
            let config = app.config().app.windows[0].clone();
            if let Err(error) = tauri::WebviewWindowBuilder::from_config(app, &config)
                .and_then(|builder| builder.data_directory(data.clone()).build())
            {
                shutdown_owned_backend(app.handle());
                #[cfg(windows)]
                {
                    let (existing_pid, focused) = win32::find_and_focus_same_exe_window();
                    let msg = format!(
                        "Profil WebView (.cache/webview) sedang digunakan atau terkunci ({error}). Instance baru keluar dengan aman tanpa menghentikan proses lain agar data yang belum disimpan tetap aman."
                    );
                    win32::record_and_notify_startup_guard(
                        &root,
                        "blocked_webview_locked",
                        "webview_profile_in_use",
                        existing_pid,
                        focused,
                        &msg,
                    );
                    win32::release_instance_mutex();
                    std::process::exit(0);
                }
                #[cfg(not(windows))]
                return Err(error.into());
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            telemetry::get_system_telemetry,
            commands::reveal_path,
            commands::pick_export_directory,
            commands::open_exported_file,
            commands::open_external_url,
            io::archive::inspect_archive,
            io::project::inspect_project_package,
            fonts::discover_local_fonts,
            translation::providers::discover_translation_models,
            translation::providers::translate_text_batch,
            ai::ogkalu::detect_text_bubbles_rust,
            ai::ppocr::ocr_image_rust,
            ai::inpaint::inpaint_lama_rust,
            typeset::render_typeset_rust
        ])
        .build(tauri::generate_context!())
        .expect("Failed to build YuchiVers")
        .run(|app, event| match event {
            tauri::RunEvent::WindowEvent {
                event: tauri::WindowEvent::Destroyed,
                ..
            } => {
                shutdown_owned_backend(app);
            }
            tauri::RunEvent::Exit => {
                shutdown_owned_backend(app);
                #[cfg(windows)]
                win32::release_instance_mutex();
            }
            _ => {}
        });
}
