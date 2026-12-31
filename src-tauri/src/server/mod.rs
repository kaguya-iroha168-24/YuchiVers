pub(crate) mod bubble_fit;
pub(crate) mod clean_routes;
pub(crate) mod detect_routes;
pub(crate) mod ocr_translate_routes;
pub(crate) mod routes;
pub(crate) mod state;
pub(crate) mod typeset_export_routes;
pub(crate) mod white_halo;

use axum::extract::DefaultBodyLimit;
use axum::routing::{get, post};
use axum::Router;
use std::sync::OnceLock;
use tokio::net::TcpListener;
use tower_http::cors::{Any, CorsLayer};

use crate::backend::Session;
use crate::server::state::ServerState;

static RUST_SERVER_SESSION: OnceLock<Session> = OnceLock::new();

pub fn build_router(state: ServerState) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any)
        .expose_headers([axum::http::header::CONTENT_DISPOSITION]);

    Router::new()
        .route("/v1/health", get(routes::health))
        .route("/v1/shutdown", post(routes::shutdown))
        .route("/v1/state", get(routes::get_state))
        .route("/v1/system/telemetry", get(routes::system_telemetry))
        .route("/v1/system/validate_paths", post(routes::validate_paths))
        .route("/v1/system/reveal_path", post(routes::reveal_path_route))
        .route("/v1/system/cover-thumb", post(routes::system_cover_thumb))
        .route("/v1/system/cache", get(routes::system_cache_info))
        .route("/v1/system/cache/clear", post(routes::system_cache_clear))
        .route(
            "/v1/system/engine-prefs",
            get(routes::system_engine_prefs_get).post(routes::system_engine_prefs_set),
        )
        .route("/v1/autosave/snapshot", post(routes::autosave_snapshot))
        .route("/v1/autosave/status", get(routes::autosave_status))
        .route("/v1/autosave/restore", post(routes::autosave_restore))
        .route("/v1/autosave/clear", post(routes::autosave_clear))
        .route("/v1/progress", get(routes::progress_ws))
        .route("/v1/typography/fonts", get(routes::typography_fonts))
        .route("/v1/open", post(routes::open_upload))
        .route("/v1/open-path", post(routes::open_path))
        .route("/v1/pages/import", post(routes::import_pages))
        .route("/v1/image/{kind}", get(routes::get_active_image))
        .route("/v1/pages/{identifier}/image/{kind}", get(routes::get_page_image))
        .route("/v1/pages/{identifier}/preview-meta", get(routes::get_page_preview_meta))
        .route("/v1/pages/{identifier}/activate", post(routes::activate_page))
        .route("/v1/pages/{identifier}/delete", post(routes::delete_page))
        .route("/v1/pages/reorder", post(routes::reorder_pages))
        .route("/v1/pages/delete-batch", post(routes::delete_pages_batch))
        .route("/v1/undo", post(routes::undo_action))
        .route("/v1/redo", post(routes::redo_action))
        .route("/v1/chapter/save-manifest", post(routes::save_chapter_manifest))
        .route("/v1/export/default-dir", get(routes::export_default_dir))
        // Langkah 2: Detection, Bubbles & Text Regions
        .route("/v1/detect", post(detect_routes::start_detect))
        .route("/v1/process", post(detect_routes::process_pages))
        .route("/v1/detect-text", post(detect_routes::detect_text_pages))
        .route("/v1/scan-detect", post(detect_routes::scan_detect_pages))
        .route("/v1/jobs/{job_id}/cancel", post(detect_routes::cancel_job))
        .route("/v1/bubbles/{identifier}/review", post(detect_routes::review_bubble))
        .route("/v1/bubbles/manual", post(detect_routes::add_manual_bubble))
        .route("/v1/bubbles/{identifier}/delete-manual", post(detect_routes::delete_manual_bubble))
        .route("/v1/bubbles/{identifier}/delete", post(detect_routes::delete_bubble))
        .route("/v1/bubbles/{identifier}/exclude", post(detect_routes::exclude_bubble))
        .route("/v1/bubbles/{identifier}/geometry", post(detect_routes::edit_bubble_geometry))
        .route("/v1/bubbles/sort-rtl", post(detect_routes::sort_bubbles_rtl))
        .route("/v1/bubbles/reorder", post(detect_routes::reorder_bubbles))
        .route("/v1/bubbles/merge", post(detect_routes::merge_bubbles))
        .route("/v1/bubbles/split", post(detect_routes::split_bubble))
        .route("/v1/bubbles/{identifier}/expand", post(detect_routes::expand_bubble))
        .route("/v1/text-regions", post(detect_routes::create_text_region))
        .route("/v1/text-regions/{identifier}", post(detect_routes::update_text_region))
        .route("/v1/text-regions/{identifier}/delete", post(detect_routes::delete_text_region))
        .route("/v1/text-regions/sort-rtl", post(detect_routes::sort_bubbles_rtl))
        .route("/v1/text-regions/merge", post(detect_routes::merge_text_regions))
        .route("/v1/text-regions/split", post(detect_routes::split_text_region))
        .route("/v1/text-regions/{identifier}/expand", post(detect_routes::expand_text_region))
        .route("/v1/reading-order", post(detect_routes::set_reading_order))
        // Langkah 3: Cleaning, Preview, Brush & LaMa Healing
        .route("/v1/bubbles/{identifier}/preview", post(clean_routes::preview_bubble))
        .route("/v1/bubbles/preview", post(clean_routes::preview_bubbles_batch))
        .route("/v1/bubbles/clean-batch", post(clean_routes::clean_bubbles_batch))
        .route("/v1/manual/preview", post(clean_routes::preview_manual))
        .route("/v1/text-regions/{identifier}/preview", post(clean_routes::preview_text_region))
        .route("/v1/preview/edit", post(clean_routes::edit_preview))
        .route("/v1/clean/confirm", post(clean_routes::clean_confirm))
        .route("/v1/healing/direct", post(clean_routes::healing_direct))
        .route("/v1/healing/preview", post(clean_routes::healing_preview))
        .route("/v1/healing/roi", post(clean_routes::healing_roi))
        .route("/v1/healing/warmup", post(clean_routes::healing_warmup))
        // Langkah 4: OCR, Translation & Manual Bridge
        .route("/v1/text-regions/{identifier}/ocr", post(ocr_translate_routes::ocr_text_region))
        .route("/v1/bubbles/{identifier}/ocr", post(ocr_translate_routes::ocr_bubble))
        .route("/v1/text-regions/{identifier}/ocr-review", post(ocr_translate_routes::ocr_review_text_region))
        .route("/v1/translation/capabilities", get(ocr_translate_routes::translation_capabilities))
        .route("/v1/translation/settings", post(ocr_translate_routes::update_translation_settings))
        .route("/v1/translation/models", post(ocr_translate_routes::translation_models))
        .route("/v1/translation/test", post(ocr_translate_routes::translation_test))
        .route("/v1/translation/preview-line", post(ocr_translate_routes::translation_preview_line))
        .route("/v1/translation/glossaries", get(ocr_translate_routes::get_glossaries).post(ocr_translate_routes::save_glossaries))
        .route("/v1/translation/start", post(ocr_translate_routes::translation_start))
        .route("/v1/translation/manual/export", post(ocr_translate_routes::manual_bridge_export))
        .route("/v1/translation/manual/ocr/start", post(ocr_translate_routes::manual_bridge_ocr_start))
        .route("/v1/translation/manual/validate", post(ocr_translate_routes::manual_bridge_validate))
        .route("/v1/translation/manual/import", post(ocr_translate_routes::manual_bridge_import))
        .route("/v1/translation/manual/undo", post(ocr_translate_routes::manual_bridge_undo))
        // Langkah 5: Typesetting, Composition, Layers, Save .yui & Export Studio
        .route("/v1/typography/preview", post(typeset_export_routes::typography_preview))
        .route("/v1/typography/debug-overlay", get(typeset_export_routes::typography_debug_overlay))
        .route("/v1/qa/overflow", get(typeset_export_routes::qa_overflow_report))
        .route("/v1/qa/scan-leftover", post(typeset_export_routes::qa_scan_leftover))
        .route("/v1/qa/approve", post(typeset_export_routes::qa_set_approved))
        .route("/v1/dialogues", post(typeset_export_routes::create_dialogue))
        .route("/v1/dialogues/auto-fit-batch", post(typeset_export_routes::auto_fit_dialogues_batch))
        .route("/v1/dialogues/{identifier}", post(typeset_export_routes::update_dialogue))
        .route("/v1/dialogues/{identifier}/delete", post(typeset_export_routes::delete_dialogue))
        .route("/v1/composition", post(typeset_export_routes::update_composition))
        .route("/v1/layers/{identifier}", post(typeset_export_routes::patch_layer))
        .route("/v1/page/resize", post(typeset_export_routes::resize_page))
        .route("/v1/save/{kind}", post(typeset_export_routes::save_project_route))
        .route("/v1/export/zip", get(typeset_export_routes::export_zip))
        .route("/v1/export/cbz", get(typeset_export_routes::export_cbz))
        .route("/v1/export/yuipack", get(typeset_export_routes::export_yuipack))
        .route("/v1/export/pdf", get(typeset_export_routes::export_pdf))
        .route("/v1/export/krita", get(typeset_export_routes::export_krita))
        .route("/v1/export/psd", get(typeset_export_routes::export_psd))
        .route("/v1/export/studio", post(typeset_export_routes::export_studio))
        .route("/v1/pages/export", post(typeset_export_routes::export_pages_folder))
        .route("/v1/export/{kind}", get(typeset_export_routes::export_single_kind))
        .layer(DefaultBodyLimit::max(300 * 1024 * 1024))
        .layer(cors)
        .with_state(state)
}

/// Start (or reuse) the embedded pure-Rust `axum` HTTP + WebSocket server on `127.0.0.1:0`.
/// Zero child processes, zero Python runtime — ready in ~2 ms.
pub(crate) async fn ensure_rust_server() -> Result<Session, String> {
    if let Some(existing) = RUST_SERVER_SESSION.get() {
        return Ok(existing.clone());
    }

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("Failed binding embedded Rust server: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Failed reading Rust server address: {e}"))?
        .port();
    let token = uuid::Uuid::new_v4().simple().to_string();
    let state = ServerState::new(token.clone());
    let router = build_router(state);

    tauri::async_runtime::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    // Background lifecycle helper:
    // Keep Home Hub lean (MajimeV2 pre-warms lazily when a chapter is opened) and periodically
    // release idle AI sessions (LaMa after 3 min, detectors after 5 min) so RAM stays low.
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
        interval.tick().await;
        loop {
            interval.tick().await;
            let _ = crate::ai::inpaint::unload_if_idle(180_000);
            let _ = crate::ai::yolo26::unload_if_idle(300_000);
            let _ = crate::ai::ogkalu::unload_if_idle(300_000);
        }
    });

    let session = Session {
        base_url: format!("http://127.0.0.1:{port}"),
        token,
    };
    let _ = RUST_SERVER_SESSION.set(session.clone());
    Ok(RUST_SERVER_SESSION.get().cloned().unwrap_or(session))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};
    use serde_json::Value;

    #[tokio::test]
    async fn embedded_axum_server_handles_auth_state_open_image_and_undo() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let token = "test-secret-token".to_string();
        let state = ServerState::new(token.clone());
        let router = build_router(state);

        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });

        let client = reqwest::Client::new();
        let base = format!("http://127.0.0.1:{port}");

        // 1. Rejects missing Bearer token
        let unauth = client.get(format!("{base}/v1/health")).send().await.unwrap();
        assert_eq!(unauth.status(), 401);

        // 2. Accepts valid Bearer token & identifies pure Rust engine
        let health: Value = client
            .get(format!("{base}/v1/health"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(health["ok"], true);
        assert_eq!(health["identity"], "YuchiVers");
        assert_eq!(health["engine"], "rust");

        // 3. Open a real temporary PNG (with dark glyph strokes inside [10,20,80,60]) via /v1/open-path
        let tmp_png = std::env::temp_dir().join(format!("yuchi_srv_test_{}.png", uuid::Uuid::new_v4()));
        let mut test_img = RgbImage::from_pixel(120, 180, Rgb([250, 250, 250]));
        for y in 36..52 {
            for x in 22..34 {
                test_img.put_pixel(x, y, Rgb([15, 15, 15]));
            }
        }
        test_img.save(&tmp_png).unwrap();

        let opened: Value = client
            .post(format!("{base}/v1/open-path"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "path": tmp_png.to_string_lossy(), "discard": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let _ = std::fs::remove_file(&tmp_png);

        assert_eq!(opened["document"]["width"], 120);
        assert_eq!(opened["document"]["height"], 180);
        assert_eq!(opened["chapter"]["pages"].as_array().unwrap().len(), 1);

        // 4. Fetch working image as JPEG
        let img_resp = client
            .get(format!("{base}/v1/image/working?fmt=jpeg"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(img_resp.status(), 200);
        assert_eq!(img_resp.headers()["content-type"], "image/jpeg");
        assert!(!img_resp.bytes().await.unwrap().is_empty());

        // 5. Font catalog endpoint works without Python
        let fonts: Value = client
            .get(format!("{base}/v1/typography/fonts"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(!fonts["fonts"].as_array().unwrap().is_empty());

        // 6. Manual bubble add -> split -> merge -> expand -> undo
        let page_id = opened["document"]["pageId"].as_str().unwrap().to_string();
        let added: Value = client
            .post(format!("{base}/v1/bubbles/manual"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "pageId": page_id, "rect": [10, 10, 80, 60] }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(added["document"]["bubbles"].as_array().unwrap().len(), 1);
        let b_id = added["document"]["bubbles"][0]["id"].as_str().unwrap().to_string();

        let split: Value = client
            .post(format!("{base}/v1/bubbles/split"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "id": b_id }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(split["document"]["bubbles"].as_array().unwrap().len(), 2);

        let ids: Vec<String> = split["document"]["bubbles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["id"].as_str().unwrap().to_string())
            .collect();
        let merged: Value = client
            .post(format!("{base}/v1/bubbles/merge"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "ids": ids }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(merged["document"]["bubbles"].as_array().unwrap().len(), 1);

        let undone: Value = client
            .post(format!("{base}/v1/undo"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(undone["document"]["bubbles"].as_array().unwrap().len(), 2);

        // 7. Preview -> Clean Confirm (Smart Solid Fill) -> Direct Healing
        let b0 = undone["document"]["bubbles"][0]["id"].as_str().unwrap().to_string();
        let prev: Value = client
            .post(format!("{base}/v1/bubbles/{b0}/preview"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(prev["maskPixels"].as_u64().unwrap() > 0);
        let prev_id = prev["id"].as_str().unwrap().to_string();

        let cleaned: Value = client
            .post(format!("{base}/v1/clean/confirm"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "previewId": prev_id, "method": "auto" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(cleaned["result"]["method"], "solid_fill_rust");
        assert!(cleaned["result"]["changedPixels"].as_u64().unwrap() > 0);

        let healed: Value = client
            .post(format!("{base}/v1/healing/direct"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "mode": "touchup", "radius": 6, "points": [[20, 20], [30, 20]] }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(healed["affectedPixels"].as_u64().unwrap() > 0);

        // 8. Manual Bridge export -> validate -> import -> translation capabilities
        let caps: Value = client
            .get(format!("{base}/v1/translation/capabilities"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(caps["engine"], "rust_reqwest");

        let exported: Value = client
            .post(format!("{base}/v1/translation/manual/export"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(exported["count"].as_u64().unwrap() >= 1);
        assert!(exported["items"][0].get("text").is_some(), "Manual Bridge items must include `text` field for modal preview");
        assert!(
            !exported["fullText"].as_str().unwrap_or("").contains("(kosong —"),
            "Manual Bridge fullText must never inject fake Indonesian placeholder text"
        );

        let imported: Value = client
            .post(format!("{base}/v1/translation/manual/import"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "text": "[P01-B01] Halo dari Rust!" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(imported["applied"], 1);
        assert_eq!(imported["affectedPages"], 1);
        assert_eq!(imported["state"]["document"]["dialogues"][0]["text"], "Halo dari Rust!");
        assert!(
            imported["state"]["chapter"]["pages"][0]["thumbnail"].as_str().map(|s| !s.is_empty()).unwrap_or(false),
            "Manual import state must keep sidebar thumbnails intact"
        );

        // 8b. Dragging/moving a bubble via /v1/bubbles/{id}/geometry MUST sync linked dialogue (x,y,width,height)!
        let moved_bid = imported["state"]["document"]["dialogues"][0]["bubble_id"]
            .as_str()
            .unwrap()
            .to_string();
        let moved_state: Value = client
            .post(format!("{base}/v1/bubbles/{moved_bid}/geometry"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "rect": [12, 18, 52, 64] }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let synced_dlg = &moved_state["document"]["dialogues"][0];
        assert_eq!(synced_dlg["x"].as_f64().unwrap().round() as i32, 12);
        assert_eq!(synced_dlg["y"].as_f64().unwrap().round() as i32, 18);
        assert_eq!(synced_dlg["width"].as_f64().unwrap().round() as i32, 52);
        assert_eq!(synced_dlg["height"].as_f64().unwrap().round() as i32, 64);

        // 9. Typography preview + Export PDF, ORA, PSD, CBZ
        let preview: Value = client
            .post(format!("{base}/v1/typography/preview"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "text": "Halo Rust!", "width": 160, "height": 80 }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(!preview["png"].as_str().unwrap().is_empty());

        let pdf_bytes = client
            .get(format!("{base}/v1/export/pdf?scope=page"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert!(pdf_bytes.starts_with(b"%PDF-1.4"));

        let psd_bytes = client
            .get(format!("{base}/v1/export/psd?scope=page"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert!(psd_bytes.starts_with(b"8BPS"));

        let ora_resp = client
            .get(format!("{base}/v1/export/krita?scope=page"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(ora_resp.status(), 200);
        assert!(ora_resp.bytes().await.unwrap().starts_with(b"PK"));

        // Verify thumbnail is raw base64 PNG (no data: prefix) so React's `data:image/png;base64,${thumb}` renders cleanly
        let state_after: Value = client
            .get(format!("{base}/v1/state"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let thumb = state_after["chapter"]["pages"][0]["thumbnail"]
            .as_str()
            .expect("thumbnail should be present");
        assert!(!thumb.starts_with("data:"), "thumbnail must be raw base64 without data: prefix");
        assert!(
            thumb.starts_with("/9j/") || thumb.starts_with("iVBORw0KGgo"),
            "thumbnail should be base64-encoded JPEG or PNG"
        );

        // Verify /v1/process & /v1/detect-text are registered (no HTTP 404)
        let proc_resp = client
            .post(format!("{base}/v1/process"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "output_mode": "clean", "inpaint_method": "lama" }))
            .send()
            .await
            .unwrap();
        assert_eq!(proc_resp.status(), 200);
        let proc_job: Value = proc_resp.json().await.unwrap();
        assert_eq!(proc_job["type"], "process");

        // Verify /v1/image/working returns Cache-Control: no-store so WebView2 never serves stale uncleaned pages
        let img_resp = client
            .get(format!("{base}/v1/image/working?fmt=jpeg"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(img_resp.status(), 200);
        let cc = img_resp
            .headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(cc.contains("no-store"), "expected Cache-Control: no-store, got: {cc}");

        // Verify /v1/image/mask returns a valid PNG
        let mask_resp = client
            .get(format!("{base}/v1/image/mask"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(mask_resp.status(), 200);
        assert!(mask_resp.bytes().await.unwrap().starts_with(b"\x89PNG"));

        // Verify ALL React P0/P1 contracts (no 400/422 mismatches!)
        let active_pid = state_after["document"]["pageId"].as_str().unwrap().to_string();

        // Healing preview with `{ pageId, rect }` + preview-overlay RGBA PNG
        let hprev = client
            .post(format!("{base}/v1/healing/preview"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "pageId": active_pid, "rect": [10, 10, 40, 40] }))
            .send()
            .await
            .unwrap();
        assert_eq!(hprev.status(), 200);
        let ov = client
            .get(format!("{base}/v1/image/preview-overlay"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(ov.status(), 200);
        assert!(ov.bytes().await.unwrap().starts_with(b"\x89PNG"));

        // Healing ROI with `{ pageId, strokes: [...] }` (Spot Brush payload)
        let hroi = client
            .post(format!("{base}/v1/healing/roi"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "pageId": active_pid,
                "strokes": [{ "points": [[20, 20], [30, 30]], "radius": 6, "mode": "add" }],
                "method": "solid"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(hroi.status(), 200);
        let hroi_json: Value = hroi.json().await.unwrap();
        assert!(hroi_json["result"]["reason"].is_string());

        // Translation capabilities has frontend keys (`configured`, `providerName`)
        let caps: Value = client
            .get(format!("{base}/v1/translation/capabilities"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(caps.get("configured").is_some());
        assert!(caps.get("providerName").is_some());

        // Manual Bridge export/validate/import/undo with frontend `rawText` schema
        let mb_exp: Value = client
            .post(format!("{base}/v1/translation/manual/export"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "scope": "page", "includeCoords": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(mb_exp["items"].is_array());
        assert!(mb_exp["fullText"].is_string());

        let mb_val = client
            .post(format!("{base}/v1/translation/manual/validate"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "scope": "page",
                "rawText": "[P01-B01]\nHalo dunia!",
                "overwriteExisting": true
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(mb_val.status(), 200);
        let mb_val_json: Value = mb_val.json().await.unwrap();
        assert!(mb_val_json["willApplyCount"].as_u64().unwrap() >= 1);

        let mb_imp: Value = client
            .post(format!("{base}/v1/translation/manual/import"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "scope": "page",
                "rawText": "[P01-B01]\nHalo dunia!",
                "overwriteExisting": true
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(mb_imp["appliedCount"].as_u64().unwrap() >= 1);
        let batch_id = mb_imp["batchId"].as_str().unwrap().to_string();

        let mb_undo = client
            .post(format!("{base}/v1/translation/manual/undo"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "batchId": batch_id }))
            .send()
            .await
            .unwrap();
        assert_eq!(mb_undo.status(), 200);

        // Typography preview with nested `{ pageId, dialogue, preset }`
        let tprev = client
            .post(format!("{base}/v1/typography/preview"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "pageId": active_pid,
                "dialogue": { "text": "Halo!", "x": 10, "y": 10, "width": 100, "height": 60 },
                "preset": "manga"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(tprev.status(), 200);
        let tprev_json: Value = tprev.json().await.unwrap();
        assert!(!tprev_json["png"].as_str().unwrap().is_empty());
        assert!(tprev_json["presetPatch"].is_object());

        // Create dialogue omitting `id` and `visible` (exact React payload)
        let cdlg = client
            .post(format!("{base}/v1/dialogues"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "text": "Tes dialog",
                "x": 12.0,
                "y": 12.0,
                "width": 90.0,
                "height": 40.0
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(cdlg.status(), 200);

        // Composition with nested `{ pageId, settings: { ... } }`
        let comp = client
            .post(format!("{base}/v1/composition"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "pageId": active_pid,
                "settings": { "brightness": 12.0, "text_mode": "overlay" }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(comp.status(), 200);
        let comp_json: Value = comp.json().await.unwrap();
        assert_eq!(comp_json["imagesChanged"], true);
        assert_eq!(comp_json["document"]["composition"]["text_mode"], "overlay");

        // Export default-dir (`directory`) & `/v1/pages/export` & `/v1/export/studio` (EPUB)
        let def_dir: Value = client
            .get(format!("{base}/v1/export/default-dir"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(def_dir["directory"].is_string());

        let tmp_exp = std::env::temp_dir().join(format!("yuchi_studio_exp_{}", uuid::Uuid::new_v4()));
        let studio = client
            .post(format!("{base}/v1/export/studio"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "format": "epub",
                "scope": "current",
                "destinationDir": tmp_exp.to_string_lossy()
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(studio.status(), 200);
        let studio_json: Value = studio.json().await.unwrap();
        assert_eq!(studio_json["format"], "epub");
        assert!(studio_json["primaryPath"].as_str().unwrap().ends_with(".epub"));
        let _ = std::fs::remove_dir_all(&tmp_exp);

        // Resize page + Undo restores original dimensions safely
        let resized: Value = client
            .post(format!("{base}/v1/page/resize"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "width": 240, "height": 360, "scope": "page" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(resized["document"]["width"], 240);
        let undo_resize: Value = client
            .post(format!("{base}/v1/undo"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(undo_resize["document"]["width"], 120);
        assert_eq!(undo_resize["sourceChanged"], true);

        // Opening a directory via /v1/open-path and saving .yui must keep .yui INSIDE that folder & preserve thumbnails
        let tmp_chapter_dir = std::env::temp_dir().join(format!("yuchi_test_ch_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&tmp_chapter_dir).unwrap();
        let page1_file = tmp_chapter_dir.join("page_001.png");
        image::RgbImage::from_pixel(120, 120, image::Rgb([255, 255, 255]))
            .save(&page1_file)
            .unwrap();
        let opened_dir: Value = client
            .post(format!("{base}/v1/open-path"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "path": tmp_chapter_dir.to_string_lossy(), "discard": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(opened_dir["chapter"]["pages"].as_array().unwrap().len(), 1);
        let saved_yui: Value = client
            .post(format!("{base}/v1/save/project"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let saved_path = std::path::PathBuf::from(saved_yui["path"].as_str().unwrap());
        assert_eq!(
            saved_path.parent().unwrap(),
            tmp_chapter_dir.as_path(),
            "Saved .yui must stay INSIDE the opened chapter folder, not one level up!"
        );
        assert!(
            saved_yui["state"]["chapter"]["pages"][0]["thumbnail"].as_str().map(|s| !s.is_empty()).unwrap_or(false),
            "Save response state must preserve sidebar thumbnails!"
        );
        let _ = std::fs::remove_dir_all(&tmp_chapter_dir);
    }

    #[test]
    fn bubble_border_is_never_clipped_when_text_box_overlaps_bubble_wall() {
        // Synthetic white page with a dark enclosed bubble (wall at x=40..120, y=30..130, 3px thick)
        // and an isolated dark glyph block at x=72..88, y=70..90 inside the bubble.
        let mut img = RgbImage::from_pixel(180, 180, Rgb([255, 255, 255]));
        // Draw 3px dark bubble border wall
        for y in 30..=130 {
            for x in 40..=120 {
                let on_wall = x < 43 || x > 117 || y < 33 || y > 127;
                if on_wall {
                    img.put_pixel(x, y, Rgb([15, 15, 15]));
                }
            }
        }
        // Draw isolated dark glyph inside the bubble
        for y in 70..88 {
            for x in 72..86 {
                img.put_pixel(x, y, Rgb([10, 10, 10]));
            }
        }

        // Detector box intentionally overlaps the left & right dark bubble walls (x=38..122)!
        let overlapping_rect = [38, 60, 84, 42];
        let (mask, safe) = clean_routes::build_rect_text_mask(&img, overlapping_rect);

        // 1. Center of the glyph MUST be masked
        assert_eq!(mask.get_pixel(78, 78).0[0], 255, "glyph pixels must be masked");

        // 2. Dark bubble border wall pixels MUST NOT be masked (zero border clipping!)
        for y in 60..102 {
            assert_eq!(
                mask.get_pixel(41, y).0[0],
                0,
                "left bubble wall at (41,{y}) must stay protected"
            );
            assert_eq!(
                mask.get_pixel(119, y).0[0],
                0,
                "right bubble wall at (119,{y}) must stay protected"
            );
        }

        // 3. Background analysis must detect uniform white paper and clean cleanly
        let (med, is_solid) = clean_routes::analyze_background_ring(&img, &mask, Some(&safe));
        assert!(is_solid, "white bubble cavity should be classified as uniform solid paper");
        assert_eq!(med, [255, 255, 255]);

        // 4. After cleaning, re-running build_rect_text_mask on the cleaned bubble MUST return 0 pixels (never a white box!)
        let mut cleaned = img.clone();
        clean_routes::apply_solid_fill(&mut cleaned, &mask, med);
        let (mask_again, _) = clean_routes::build_rect_text_mask(&cleaned, overlapping_rect);
        assert_eq!(
            clean_routes::count_nonzero(&mask_again),
            0,
            "already-clean bubble must produce 0 mask pixels, never an inset white box"
        );
    }

    #[tokio::test]
    async fn gemini_model_selection_persists_without_reverting_to_25_flash_lite() {
        let tmp = std::env::temp_dir().join(format!(
            "yuchi_settings_test_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp).unwrap();
        let prev_env = std::env::var("YUCHI_LABS_SETTINGS_DIR").ok();
        std::env::set_var("YUCHI_LABS_SETTINGS_DIR", &tmp);

        let token = "test_model_token".to_string();
        let state = ServerState::new(token.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = build_router(state);
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let base = format!("http://{addr}");

        for target_model in ["gemini-3.5-flash-lite", "gemini-2.5-flash", "gemini-2.5-pro"] {
            let saved: Value = client
                .post(format!("{base}/v1/translation/settings"))
                .bearer_auth(&token)
                .json(&serde_json::json!({
                    "providerName": "gemini",
                    "model": target_model,
                    "skipVerify": true,
                    "discoverModels": false,
                    "preferCheapest": false,
                }))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            assert_eq!(
                saved["model"].as_str(),
                Some(target_model),
                "POST /v1/translation/settings must return chosen model {target_model}"
            );

            let reloaded: Value = client
                .get(format!("{base}/v1/translation/capabilities"))
                .bearer_auth(&token)
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            assert_eq!(
                reloaded["model"].as_str(),
                Some(target_model),
                "GET /v1/translation/capabilities must persist {target_model} without reverting"
            );
            assert_eq!(reloaded["autoPickCheapest"].as_bool(), Some(false));
            assert_eq!(reloaded["modelStrategy"].as_str(), Some("manual"));
        }

        match prev_env {
            Some(v) => std::env::set_var("YUCHI_LABS_SETTINGS_DIR", v),
            None => std::env::remove_var("YUCHI_LABS_SETTINGS_DIR"),
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn manual_font_size_above_standard_stays_centered_persists_yui_and_matches_export() {
        use base64::Engine;
        use image::{Rgb, RgbImage};
        use reqwest::Client;
        use serde_json::Value;

        // Build a synthetic 360x360 page with a clean oval bubble centered at (180, 180)
        let mut img = RgbImage::from_pixel(360, 360, Rgb([255, 255, 255]));
        for y in 0..360i32 {
            for x in 0..360i32 {
                let dx = (x - 180) as f32 / 115.0;
                let dy = (y - 180) as f32 / 115.0;
                let d = dx * dx + dy * dy;
                if (0.90..=1.08).contains(&d) {
                    img.put_pixel(x as u32, y as u32, Rgb([15, 15, 15]));
                }
            }
        }
        let mut page = state::PageRecord::from_rgb("manual_override.png".to_string(), img);
        page.composition.standard_font_size = Some(26.0);
        page.composition.mask_gap_ratio = Some(0.30);
        page.bubbles.push(state::BubbleDto {
            id: "b_1".to_string(),
            rect: [72, 72, 216, 216],
            excluded: None,
            manual_region: None,
            has_applied_mask: None,
            prediction_rect: None,
            container_pixels: 32000,
            confidence: Some(0.95),
            source: "ogkalu".to_string(),
            review: "approved".to_string(),
            kind: "Speech Bubble".to_string(),
            cleaning: "Cleaned".to_string(),
            message: String::new(),
            text_regions: vec![],
            shape: Some("rounded".to_string()),
            corner_radius: Some(60.0),
        });
        // Single bubble manually enlarged to 52 px (> standard 26 px) with auto_fit = false
        page.dialogues.push(state::DialogueDto {
            id: "dlg_1".to_string(),
            text: "HIRO!".to_string(),
            bubble_id: Some("b_1".to_string()),
            source_region_id: None,
            x: 72.0,
            y: 72.0,
            width: 216.0,
            height: 216.0,
            family: "Komika Text Kaps".to_string(),
            size: 52.0,
            weight: 700,
            minimum_size: 8.0,
            color: "#111216".to_string(),
            alignment: "center".to_string(),
            visible: true,
            auto_fit: false,
            padding: 2.0,
            style: Some(state::DialogueStyleDto {
                italic: Some(false),
                line_height: Some(1.05),
                letter_spacing: Some(0.0),
                vertical_offset: Some(0.0),
                rotation: Some(0.0),
                auto_width: Some(false),
                stroke_width: Some(0.0),
                stroke_color: Some("#FFFFFF".to_string()),
                vertical_text: Some(false),
            }),
            locked: Some(false),
            manual_box: None,
        });

        // 1. Save to .yui and reload from disk to verify persistence across reopen
        let yui_bytes = typeset_export_routes::build_yui_package_bytes(&page).unwrap();
        let tmp_yui =
            std::env::temp_dir().join(format!("yuchi_manual_sz_{}.yui", uuid::Uuid::new_v4()));
        std::fs::write(&tmp_yui, &yui_bytes).unwrap();
        // Also verify strict project package inspection passes
        let insp = crate::io::project::inspect_project_file(&tmp_yui).unwrap();
        assert_eq!(insp.dialogue_count, 1);

        let (mut loaded_pages, _) = routes::load_yui_project_from_disk(&tmp_yui).unwrap();
        let _ = std::fs::remove_file(&tmp_yui);
        let loaded = loaded_pages.pop().unwrap();
        assert_eq!(loaded.composition.standard_font_size, Some(26.0));
        assert_eq!(loaded.composition.mask_gap_ratio, Some(0.30));
        assert_eq!(loaded.dialogues.len(), 1);
        assert_eq!(loaded.dialogues[0].size, 52.0);
        assert!(!loaded.dialogues[0].auto_fit);

        // 2. Serve the reopened page and compare Preview API vs Export render BIT-FOR-BIT!
        let token = "manual_override_token".to_string();
        let st = crate::server::state::ServerState::new(token.clone());
        {
            let mut g = st.store.write().unwrap();
            let ch = state::ChapterSession::from_pages(vec![loaded], None, None).unwrap();
            g.chapter = Some(ch);
        }
        let app = build_router(st.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let test_base = format!("http://{addr}");

        let dlg_for_req = {
            let g = st.store.read().unwrap();
            let p = g.chapter.as_ref().unwrap().active_page().unwrap();
            (p.id.clone(), p.dialogues[0].clone())
        };
        let client = Client::new();
        let prev_resp: Value = client
            .post(format!("{test_base}/v1/typography/preview"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "pageId": dlg_for_req.0,
                "dialogue": dlg_for_req.1
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();

        assert_eq!(
            prev_resp["effectiveSize"].as_f64(),
            Some(52.0),
            "Manual font size (52 px) must exceed standard size (26 px): {prev_resp}"
        );
        assert_eq!(prev_resp["usedMask"].as_bool(), Some(true));
        let bleed_x = prev_resp["bleedX"].as_u64().unwrap() as u32;
        let bleed_y = prev_resp["bleedY"].as_u64().unwrap() as u32;
        let prev_png_bytes = base64::engine::general_purpose::STANDARD
            .decode(prev_resp["png"].as_str().unwrap())
            .unwrap();
        let prev_rgba = image::load_from_memory(&prev_png_bytes).unwrap().to_rgba8();

        // Check optical ink center stays centered on the oval (180, 180)
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (u32::MAX, u32::MAX, 0u32, 0u32);
        for py in 0..prev_rgba.height() {
            for px in 0..prev_rgba.width() {
                if prev_rgba.get_pixel(px, py).0[3] >= crate::typeset::INK_ALPHA_THRESHOLD {
                    min_x = min_x.min(px);
                    max_x = max_x.max(px);
                    min_y = min_y.min(py);
                    max_y = max_y.max(py);
                }
            }
        }
        let page_ink_cx = (min_x + max_x) as f32 * 0.5 + 72.0 - bleed_x as f32;
        let page_ink_cy = (min_y + max_y) as f32 * 0.5 + 72.0 - bleed_y as f32;
        assert!(
            (page_ink_cx - 180.0).abs() <= 2.5 && (page_ink_cy - 180.0).abs() <= 2.5,
            "Enlarged manual text must remain centered at (180, 180), got ({page_ink_cx}, {page_ink_cy})"
        );

        // Compare Export pixels vs Preview pixels BIT-FOR-BIT across the entire bubble region
        let export_rgb = {
            let g = st.store.read().unwrap();
            let p = g.chapter.as_ref().unwrap().active_page().unwrap();
            typeset_export_routes::render_page_final_rgb(p)
        };
        let mut mismatch = 0usize;
        for dy in 0..216u32 {
            for dx in 0..216u32 {
                let px_prev = prev_rgba.get_pixel(bleed_x + dx, bleed_y + dy).0;
                // Only inspect inside white bubble interior where bg is [255,255,255]
                let gx = 72 + dx;
                let gy = 72 + dy;
                let dist2 = (gx as i32 - 180).pow(2) + (gy as i32 - 180).pow(2);
                if dist2 >= 100 * 100 {
                    continue;
                }
                let a = px_prev[3] as f32 / 255.0;
                let inv = 1.0 - a;
                let exp_r = (px_prev[0] as f32 * a + 255.0 * inv).round().clamp(0.0, 255.0) as u8;
                let exp_g = (px_prev[1] as f32 * a + 255.0 * inv).round().clamp(0.0, 255.0) as u8;
                let exp_b = (px_prev[2] as f32 * a + 255.0 * inv).round().clamp(0.0, 255.0) as u8;
                let actual = export_rgb.get_pixel(gx, gy).0;
                if actual != [exp_r, exp_g, exp_b] {
                    mismatch += 1;
                }
            }
        }
        assert_eq!(mismatch, 0, "Preview and Export must match pixel-for-pixel");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn qa_overflow_endpoint_checks_all_pages_not_only_active_page() {
        use image::{Rgb, RgbImage};
        use reqwest::Client;
        use serde_json::Value;

        // Page 1 (ACTIVE): clean fit, 0 overflows
        let mut img1 = RgbImage::from_pixel(300, 300, Rgb([255, 255, 255]));
        for y in 40..260u32 {
            for x in 40..260u32 {
                if x < 43 || x >= 257 || y < 43 || y >= 257 {
                    img1.put_pixel(x, y, Rgb([15, 15, 15]));
                }
            }
        }
        let mut p1 = state::PageRecord::from_rgb("01.png".to_string(), img1);
        p1.bubbles.push(state::BubbleDto {
            id: "b1".to_string(),
            rect: [46, 46, 208, 208],
            excluded: None,
            manual_region: None,
            has_applied_mask: None,
            prediction_rect: None,
            container_pixels: 40000,
            confidence: Some(0.95),
            source: "ogkalu".to_string(),
            review: "approved".to_string(),
            kind: "Speech Bubble".to_string(),
            cleaning: "Cleaned".to_string(),
            message: String::new(),
            text_regions: vec![],
            shape: Some("rect".to_string()),
            corner_radius: Some(0.0),
        });
        p1.dialogues.push(state::DialogueDto {
            id: "d_ok".to_string(),
            text: "HALO!".to_string(),
            bubble_id: Some("b1".to_string()),
            source_region_id: None,
            x: 46.0,
            y: 46.0,
            width: 208.0,
            height: 208.0,
            family: "Komika Text Kaps".to_string(),
            size: 20.0,
            weight: 700,
            minimum_size: 8.0,
            color: "#111216".to_string(),
            alignment: "center".to_string(),
            visible: true,
            auto_fit: true,
            padding: 2.0,
            style: None,
            locked: Some(false),
            manual_box: None,
        });

        // Page 2 (INACTIVE): tiny bubble crammed with huge text -> guaranteed overflow!
        let mut img2 = RgbImage::from_pixel(300, 300, Rgb([255, 255, 255]));
        for y in 110..180u32 {
            for x in 110..170u32 {
                if x < 113 || x >= 167 || y < 113 || y >= 177 {
                    img2.put_pixel(x, y, Rgb([15, 15, 15]));
                }
            }
        }
        let mut p2 = state::PageRecord::from_rgb("02.png".to_string(), img2);
        let p2_id = p2.id.clone();
        p2.bubbles.push(state::BubbleDto {
            id: "b2".to_string(),
            rect: [115, 115, 50, 60],
            excluded: None,
            manual_region: None,
            has_applied_mask: None,
            prediction_rect: None,
            container_pixels: 3000,
            confidence: Some(0.95),
            source: "ogkalu".to_string(),
            review: "approved".to_string(),
            kind: "Speech Bubble".to_string(),
            cleaning: "Cleaned".to_string(),
            message: String::new(),
            text_regions: vec![],
            shape: Some("rect".to_string()),
            corner_radius: Some(0.0),
        });
        p2.dialogues.push(state::DialogueDto {
            id: "d_overflow".to_string(),
            text: "INI ADALAH DIALOG YANG SANGAT PANJANG SEKALI DAN TIDAK MUNGKIN MUAT DI DALAM BUBBLE YANG SANGAT KECIL INI MESKIPUN SUDAH DIKECILKAN SAMPAI BATAS MINIMUM".to_string(),
            bubble_id: Some("b2".to_string()),
            source_region_id: None,
            x: 115.0,
            y: 115.0,
            width: 50.0,
            height: 60.0,
            family: "Komika Text Kaps".to_string(),
            size: 20.0,
            weight: 700,
            minimum_size: 10.0,
            color: "#111216".to_string(),
            alignment: "center".to_string(),
            visible: true,
            auto_fit: true,
            padding: 2.0,
            style: None,
            locked: Some(false),
            manual_box: None,
        });

        let token = "qa_test_token".to_string();
        let st = state::ServerState::new(token.clone());
        {
            let mut g = st.store.write().unwrap();
            let p1_id = p1.id.clone();
            let mut ch = state::ChapterSession::from_pages(vec![p1, p2], None, None).unwrap();
            // Keep Page 1 as the active page! Page 2 is INACTIVE.
            ch.active_page_id = p1_id;
            g.chapter = Some(ch);
        }
        let app = build_router(st);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let resp: Value = Client::new()
            .get(format!("http://{addr}/v1/qa/overflow"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();

        assert_eq!(resp["totalOverflow"].as_u64(), Some(1), "resp={resp}");
        assert_eq!(resp["pages"].as_array().unwrap().len(), 2);
        assert_eq!(resp["pages"][0]["overflowCount"].as_u64(), Some(0));
        assert_eq!(resp["pages"][1]["overflowCount"].as_u64(), Some(1));
        assert_eq!(resp["issues"][0]["pageId"].as_str(), Some(p2_id.as_str()));
        assert_eq!(resp["issues"][0]["dialogueId"].as_str(), Some("d_overflow"));
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn text_detection_region_enlarged_inside_round_bubble_uses_full_mask_without_false_overflow() {
        use image::{Rgb, RgbImage};
        use reqwest::Client;
        use serde_json::Value;

        // Big 220x220 round white speech bubble centered at (180, 180)
        let mut img = RgbImage::from_pixel(360, 360, Rgb([255, 255, 255]));
        for y in 0..360i32 {
            for x in 0..360i32 {
                let d = ((x - 180) as f32 / 110.0).powi(2) + ((y - 180) as f32 / 110.0).powi(2);
                if (0.90..=1.08).contains(&d) {
                    img.put_pixel(x as u32, y as u32, Rgb([15, 15, 15]));
                }
            }
        }
        let mut page = state::PageRecord::from_rgb("eh_text_detect.png".to_string(), img);
        page.composition.standard_font_size = Some(24.0);
        // Text Detection only (page.bubbles is EMPTY; tight 90x44 text box around "EH?!")
        page.text_regions.push(state::TextRegionDto {
            id: "tr_eh".to_string(),
            rect: [135, 158, 90, 44],
            text: "EH?!".to_string(),
            bubble_id: None,
            origin: Some("ogkalu".to_string()),
            source_edited: None,
            kind: "Dialogue".to_string(),
            direction: "unspecified".to_string(),
            ocr: None,
            shape: None,
            corner_radius: None,
        });
        page.dialogues.push(state::DialogueDto {
            id: "dlg_eh".to_string(),
            text: "EH?!".to_string(),
            bubble_id: None,
            source_region_id: Some("tr_eh".to_string()),
            x: 135.0,
            y: 158.0,
            width: 90.0,
            height: 44.0,
            family: "Komika Text Kaps".to_string(),
            size: 48.0,
            weight: 700,
            minimum_size: 8.0,
            color: "#111216".to_string(),
            alignment: "center".to_string(),
            visible: true,
            auto_fit: false,
            padding: 2.0,
            style: None,
            locked: Some(false),
            manual_box: None,
        });

        let token = "tr_mask_token".to_string();
        let st = state::ServerState::new(token.clone());
        let (pid, dlg_req) = (page.id.clone(), page.dialogues[0].clone());
        {
            let mut g = st.store.write().unwrap();
            g.chapter = Some(state::ChapterSession::from_pages(vec![page], None, None).unwrap());
        }
        let app = build_router(st);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let prev: Value = Client::new()
            .post(format!("http://{addr}/v1/typography/preview"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "pageId": pid, "dialogue": dlg_req }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(prev["usedMask"].as_bool(), Some(true), "prev={prev}");
        assert_eq!(prev["maskSource"].as_str(), Some("contour"));
        assert_eq!(prev["effectiveSize"].as_f64(), Some(48.0));
        assert_eq!(
            prev["overflow"].as_bool(),
            Some(false),
            "48px EH?! inside 220px round bubble must NOT falsely overflow against tight 90x44 text box"
        );
    }

    #[tokio::test]
    async fn recent_open_path_multi_file_upload_persist_and_save_yui_reopen() {
        let token = "recent_open_token".to_string();
        let st = state::ServerState::new(token.clone());
        let app = build_router(st);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let base = format!("http://{addr}");
        let client = reqwest::Client::new();

        // Create two temporary PNG images on disk
        let tmp_dir = std::env::temp_dir().join(format!("yuchi_recent_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let img1_path = tmp_dir.join("page_01.png");
        let img2_path = tmp_dir.join("page_02.png");
        let img = image::RgbImage::from_pixel(120, 160, image::Rgb([240, 240, 240]));
        img.save(&img1_path).unwrap();
        img.save(&img2_path).unwrap();

        // 1. Open single file via /v1/open-path -> chapter.savedPath MUST equal that exact disk file
        let s1: Value = client
            .post(format!("{base}/v1/open-path"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "path": img1_path.to_string_lossy(), "discard": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            s1["chapter"]["savedPath"].as_str(),
            Some(img1_path.to_string_lossy().as_ref())
        );
        assert_eq!(s1["chapter"]["pages"].as_array().map(|a| a.len()), Some(1));

        // 2. Open multiple files via /v1/open-path { paths: [...] } -> loads both pages in natural order
        let s2: Value = client
            .post(format!("{base}/v1/open-path"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "paths": [img2_path.to_string_lossy(), img1_path.to_string_lossy()],
                "discard": true
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let pages2 = s2["chapter"]["pages"].as_array().unwrap();
        assert_eq!(pages2.len(), 2);
        assert_eq!(pages2[0]["name"].as_str(), Some("page_01.png"));
        assert_eq!(pages2[1]["name"].as_str(), Some("page_02.png"));

        // 3. Save single page as .yui -> chapter.savedPath updates to the .yui file and reopens cleanly
        let _ = client
            .post(format!("{base}/v1/open-path"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "path": img1_path.to_string_lossy(), "discard": true }))
            .send()
            .await
            .unwrap();
        let save_res: Value = client
            .post(format!("{base}/v1/save/project"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let yui_path = save_res["path"].as_str().expect("save must return .yui path");
        assert!(yui_path.ends_with(".yui"));
        assert_eq!(save_res["state"]["chapter"]["savedPath"].as_str(), Some(yui_path));

        let reopened: Value = client
            .post(format!("{base}/v1/open-path"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "path": yui_path, "discard": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(reopened["chapter"]["pages"].as_array().map(|a| a.len()), Some(1));
        assert_eq!(reopened["chapter"]["savedPath"].as_str(), Some(yui_path));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn folder_open_restores_sibling_yui_cleaned_pages_and_save_persists_all_dirty_pages() {
        let token = "folder_yui_token".to_string();
        let st = state::ServerState::new(token.clone());
        let app = build_router(st.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let base = format!("http://{addr}");
        let client = reqwest::Client::new();

        let chapter_dir =
            std::env::temp_dir().join(format!("yuchi_chapter_yui_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&chapter_dir).unwrap();
        let raw1 = image::RgbImage::from_pixel(100, 120, image::Rgb([30, 30, 30]));
        let raw2 = image::RgbImage::from_pixel(100, 120, image::Rgb([50, 50, 50]));
        raw1.save(chapter_dir.join("page_001.png")).unwrap();
        raw2.save(chapter_dir.join("page_002.png")).unwrap();

        // 1. Open chapter folder
        let opened: Value = client
            .post(format!("{base}/v1/open-path"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "path": chapter_dir.to_string_lossy(), "discard": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(opened["chapter"]["pages"].as_array().map(|a| a.len()), Some(2));

        // 2. Clean BOTH pages (working differs from raw), add a bubble + dialogue on Page 1,
        //    and switch active page to Page 2 before pressing Save once.
        {
            let mut g = st.store.write().unwrap();
            let ch = g.chapter.as_mut().unwrap();
            let p1_id = ch.page_order[0].clone();
            let p2_id = ch.page_order[1].clone();
            if let Some(p1) = ch.pages.get_mut(&p1_id) {
                p1.working = std::sync::Arc::new(image::RgbImage::from_pixel(100, 120, image::Rgb([255, 255, 255])));
                p1.bubbles.push(state::BubbleDto {
                    id: "b_1".to_string(),
                    rect: [10, 10, 60, 60],
                    excluded: None,
                    manual_region: None,
                    has_applied_mask: Some(true),
                    prediction_rect: None,
                    container_pixels: 2500,
                    confidence: Some(0.95),
                    source: "ogkalu".to_string(),
                    review: "approved".to_string(),
                    kind: "Speech Bubble".to_string(),
                    cleaning: "Cleaned".to_string(),
                    message: String::new(),
                    text_regions: vec![],
                    shape: None,
                    corner_radius: None,
                });
                p1.dialogues.push(state::DialogueDto {
                    id: "dlg_1".to_string(),
                    text: "Halo dunia!".to_string(),
                    bubble_id: Some("b_1".to_string()),
                    source_region_id: None,
                    x: 10.0,
                    y: 10.0,
                    width: 60.0,
                    height: 60.0,
                    family: "Komika Text Tight".to_string(),
                    size: 22.0,
                    weight: 400,
                    minimum_size: 8.0,
                    color: "#111216".to_string(),
                    alignment: "center".to_string(),
                    visible: true,
                    auto_fit: true,
                    padding: 6.0,
                    style: None,
                    locked: Some(false),
                    manual_box: None,
                });
                p1.dirty = true;
            }
            if let Some(p2) = ch.pages.get_mut(&p2_id) {
                p2.working = std::sync::Arc::new(image::RgbImage::from_pixel(100, 120, image::Rgb([245, 245, 245])));
                p2.dirty = true;
            }
            ch.active_page_id = p2_id;
        }

        // 3. Save once -> MUST save BOTH page_001.yui and page_002.yui inside chapter_dir
        let save_res: Value = client
            .post(format!("{base}/v1/save/project"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(save_res["savedPagesCount"].as_u64(), Some(2));
        assert!(chapter_dir.join("page_001.yui").is_file());
        assert!(chapter_dir.join("page_002.yui").is_file());

        // 4. Simulate app restart by reopening the same chapter folder -> MUST restore both .yui files!
        let reopened: Value = client
            .post(format!("{base}/v1/open-path"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "path": chapter_dir.to_string_lossy(), "discard": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let pages = reopened["chapter"]["pages"].as_array().unwrap();
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0]["cleaned"].as_bool(), Some(true), "Page 1 cleaned state must restore from page_001.yui");
        assert_eq!(pages[0]["translated"].as_bool(), Some(true));
        assert_eq!(pages[0]["bubbles"].as_u64(), Some(1));
        assert_eq!(pages[0]["saved"].as_bool(), Some(true));
        assert_eq!(pages[1]["cleaned"].as_bool(), Some(true), "Page 2 cleaned state must restore from page_002.yui");
        assert_eq!(pages[1]["saved"].as_bool(), Some(true));
        assert_eq!(
            reopened["document"]["dialogues"][0]["text"].as_str(),
            Some("Halo dunia!")
        );

        let _ = std::fs::remove_dir_all(&chapter_dir);
    }

    #[tokio::test]
    async fn duplicate_stems_disambiguate_yui_stray_yui_ignored_cache_pruned_and_manual_bridge_skips_empty() {
        let token = "batch1_audit_token".to_string();
        let st = state::ServerState::new(token.clone());
        let app = build_router(st.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let base = format!("http://{addr}");
        let client = reqwest::Client::new();

        // 1. Folder with duplicate stems (`01.png` and `01.jpg`) PLUS a stray `stray_other_chapter.yui`
        let chapter_dir =
            std::env::temp_dir().join(format!("yuchi_batch1_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&chapter_dir).unwrap();
        let img_a = image::RgbImage::from_pixel(80, 100, image::Rgb([40, 40, 40]));
        let img_b = image::RgbImage::from_pixel(80, 100, image::Rgb([70, 70, 70]));
        img_a.save(chapter_dir.join("01.jpg")).unwrap();
        img_b.save(chapter_dir.join("01.png")).unwrap();

        // Write a valid stray .yui from another chapter into the folder
        let stray_page = state::PageRecord::from_rgb("other_ch_99.png".to_string(), img_a.clone());
        let stray_bytes = typeset_export_routes::build_yui_package_bytes(&stray_page).unwrap();
        std::fs::write(chapter_dir.join("stray_other_chapter.yui"), &stray_bytes).unwrap();

        let opened: Value = client
            .post(format!("{base}/v1/open-path"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "path": chapter_dir.to_string_lossy(), "discard": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let pages = opened["chapter"]["pages"].as_array().unwrap();
        assert_eq!(
            pages.len(),
            2,
            "Stray unrelated .yui must NOT sneak into an image folder"
        );

        // Clean both duplicate-stem pages and save once -> must create 01.jpg.yui and 01.png.yui
        {
            let mut g = st.store.write().unwrap();
            let ch = g.chapter.as_mut().unwrap();
            for pid in ch.page_order.clone() {
                if let Some(p) = ch.pages.get_mut(&pid) {
                    p.working = std::sync::Arc::new(image::RgbImage::from_pixel(80, 100, image::Rgb([255, 255, 255])));
                    p.dirty = true;
                }
            }
            // Add 1 filled and 1 empty text_region on active page to test Manual Bridge empty-tag guard
            if let Some(active) = ch.active_page_mut() {
                active.text_regions.push(state::TextRegionDto {
                    id: "tr_1".to_string(),
                    rect: [10, 10, 30, 20],
                    text: "こんにちは".to_string(),
                    bubble_id: None,
                    origin: Some("ogkalu".to_string()),
                    source_edited: None,
                    kind: "Speech Bubble".to_string(),
                    direction: "vertical".to_string(),
                    ocr: None,
                    shape: None,
                    corner_radius: None,
                });
                active.text_regions.push(state::TextRegionDto {
                    id: "tr_2".to_string(),
                    rect: [10, 40, 30, 20],
                    text: String::new(),
                    bubble_id: None,
                    origin: Some("ogkalu".to_string()),
                    source_edited: None,
                    kind: "Speech Bubble".to_string(),
                    direction: "vertical".to_string(),
                    ocr: None,
                    shape: None,
                    corner_radius: None,
                });
            }
        }

        // 2. Manual Bridge export omits empty [P01-B02] from prompt, and validate accepts only [P01-B01]
        let mb_exp: Value = client
            .post(format!("{base}/v1/translation/manual/export"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "scope": "page" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let full_text = mb_exp["fullText"].as_str().unwrap_or("");
        assert!(full_text.contains("[P01-B01] こんにちは"), "fullText={full_text}");
        assert!(
            !full_text.contains("[P01-B02]"),
            "Empty OCR bubble must NOT appear in LLM prompt: {full_text}"
        );
        assert_eq!(mb_exp["missingOcrCount"].as_u64(), Some(1));

        let mb_val: Value = client
            .post(format!("{base}/v1/translation/manual/validate"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "scope": "page", "text": "[P01-B01] Halo" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(mb_val["missingCount"].as_u64(), Some(0));
        assert_eq!(mb_val["allMatched"].as_bool(), Some(true));

        // 3. Save duplicate stems -> creates distinct 01.jpg.yui and 01.png.yui and both restore cleanly
        let save_res: Value = client
            .post(format!("{base}/v1/save/project"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(save_res["savedPagesCount"].as_u64(), Some(2));
        assert!(chapter_dir.join("01.jpg.yui").is_file());
        assert!(chapter_dir.join("01.png.yui").is_file());

        let reopened: Value = client
            .post(format!("{base}/v1/open-path"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "path": chapter_dir.to_string_lossy(), "discard": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let rpages = reopened["chapter"]["pages"].as_array().unwrap();
        assert_eq!(rpages.len(), 2);
        assert_eq!(rpages[0]["cleaned"].as_bool(), Some(true));
        assert_eq!(rpages[1]["cleaned"].as_bool(), Some(true));

        // 4. Recent imports cache pruning enforces byte budget oldest-first
        let cache_dir =
            std::env::temp_dir().join(format!("yuchi_cache_prune_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(cache_dir.join("old_batch")).unwrap();
        std::fs::write(cache_dir.join("old_batch/a.bin"), vec![1u8; 2000]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::create_dir_all(cache_dir.join("new_batch")).unwrap();
        std::fs::write(cache_dir.join("new_batch/b.bin"), vec![2u8; 2000]).unwrap();
        let (removed, _) = routes::cleanup_recent_imports_dir(&cache_dir, 30, 2500);
        assert_eq!(removed, 1);
        assert!(!cache_dir.join("old_batch").exists());
        assert!(cache_dir.join("new_batch").exists());

        let _ = std::fs::remove_dir_all(&chapter_dir);
        let _ = std::fs::remove_dir_all(&cache_dir);
    }

    #[tokio::test]
    async fn autosave_snapshot_restore_and_system_cache_routes_work_end_to_end() {
        let token = "batch2_autosave_token".to_string();
        let st = state::ServerState::new(token.clone());
        let app = build_router(st.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let base = format!("http://{addr}");
        let client = reqwest::Client::new();

        // Start clean
        let _ = client
            .post(format!("{base}/v1/autosave/clear"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();

        let chapter_dir =
            std::env::temp_dir().join(format!("yuchi_autosave_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&chapter_dir).unwrap();
        let raw1 = image::RgbImage::from_pixel(90, 110, image::Rgb([30, 30, 30]));
        raw1.save(chapter_dir.join("page_001.png")).unwrap();

        let _ = client
            .post(format!("{base}/v1/open-path"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "path": chapter_dir.to_string_lossy(), "discard": true }))
            .send()
            .await
            .unwrap();

        // Make unsaved edit in memory
        {
            let mut g = st.store.write().unwrap();
            let p = g.chapter.as_mut().unwrap().active_page_mut().unwrap();
            p.working = std::sync::Arc::new(image::RgbImage::from_pixel(90, 110, image::Rgb([255, 255, 255])));
            p.dialogues.push(state::DialogueDto {
                id: "dlg_auto".to_string(),
                text: "Pulih dari autosave!".to_string(),
                bubble_id: None,
                source_region_id: None,
                x: 10.0,
                y: 10.0,
                width: 60.0,
                height: 40.0,
                family: "Komika Text Tight".to_string(),
                size: 20.0,
                weight: 400,
                minimum_size: 8.0,
                color: "#111216".to_string(),
                alignment: "center".to_string(),
                visible: true,
                auto_fit: true,
                padding: 4.0,
                style: None,
                locked: Some(false),
                manual_box: None,
            });
            p.dirty = true;
        }

        // 1. Trigger autosave snapshot
        let snap: Value = client
            .post(format!("{base}/v1/autosave/snapshot"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(snap["saved"].as_bool(), Some(true));
        assert_eq!(snap["savedPages"].as_u64(), Some(1));

        // 2. Cache info sees non-zero autosave bytes
        let cache_info: Value = client
            .get(format!("{base}/v1/system/cache"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(cache_info["autosaveBytes"].as_u64().unwrap_or(0) > 0);

        // 3. Simulate crash (drop in-memory chapter) and check autosave status
        {
            let mut g = st.store.write().unwrap();
            g.chapter = None;
        }
        let status: Value = client
            .get(format!("{base}/v1/autosave/status"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(status["available"].as_bool(), Some(true));
        assert_eq!(status["savedPagesCount"].as_u64(), Some(1));

        // 4. Restore from autosave -> cleaned pixels & dialogue are back!
        let restored: Value = client
            .post(format!("{base}/v1/autosave/restore"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            restored["document"]["dialogues"][0]["text"].as_str(),
            Some("Pulih dari autosave!")
        );
        assert_eq!(restored["chapter"]["pages"][0]["cleaned"].as_bool(), Some(true));

        // 5. Clean permanent save automatically clears autosave snapshot
        let _ = client
            .post(format!("{base}/v1/save/project"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        let after_save: Value = client
            .get(format!("{base}/v1/autosave/status"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(after_save["available"].as_bool(), Some(false));

        let _ = std::fs::remove_dir_all(&chapter_dir);
    }

    #[tokio::test]
    async fn series_glossary_auto_matches_chapter_and_injects_into_manual_bridge_prompt() {
        let store = ocr_translate_routes::GlossaryStoreDto {
            active_id: None,
            series: vec![ocr_translate_routes::SeriesGlossaryDto {
                id: "gl_shimeji".to_string(),
                name: "Shimeji Simulation".to_string(),
                keywords: vec!["exvacation".to_string(), "shimeji".to_string()],
                pronouns_note: "aku/kamu santai, pertahankan -chan".to_string(),
                terms: vec![ocr_translate_routes::GlossaryTermDto {
                    source: "しめじ".to_string(),
                    target: "Shimeji".to_string(),
                    note: "nama karakter".to_string(),
                }],
            }],
        };
        let matched = ocr_translate_routes::match_active_glossary(
            &store,
            Some("Vol 4 Ch 38 - Exvacation"),
        );
        assert_eq!(matched.map(|s| s.id.as_str()), Some("gl_shimeji"));
        let block = ocr_translate_routes::format_glossary_prompt_block(matched.unwrap())
            .expect("glossary prompt block should be generated");
        assert!(block.contains("GLOSARIUM WAJIB (Shimeji Simulation)"));
        assert!(block.contains("aku/kamu santai"));
        assert!(block.contains("\"しめじ\" => \"Shimeji\" (nama karakter)"));

        // Explicit __none__ disables injection even if chapter name matches
        let mut disabled_store = store.clone();
        disabled_store.active_id = Some("__none__".to_string());
        assert!(
            ocr_translate_routes::match_active_glossary(&disabled_store, Some("Shimeji Ch 1"))
                .is_none()
        );
    }

    #[tokio::test]
    async fn yuipack_export_and_reopen_restores_all_chapter_pages_and_edits() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let token = "yuipack-test-token".to_string();
        let state = ServerState::new(token.clone());
        let router = build_router(state);
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });

        let client = reqwest::Client::new();
        let base = format!("http://127.0.0.1:{port}");

        // 1. Create a 2-page chapter on disk
        let work_dir = std::env::temp_dir().join(format!("yuchipack_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&work_dir).unwrap();
        let p1 = work_dir.join("01.png");
        let p2 = work_dir.join("02.png");
        RgbImage::from_pixel(120, 160, Rgb([245, 245, 245])).save(&p1).unwrap();
        RgbImage::from_pixel(120, 160, Rgb([235, 235, 235])).save(&p2).unwrap();

        let opened: Value = client
            .post(format!("{base}/v1/open-path"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "path": work_dir.to_string_lossy(), "discard": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(opened["chapter"]["pages"].as_array().unwrap().len(), 2);

        // 2. Add a vertical Tategaki dialogue on page 1
        let created: Value = client
            .post(format!("{base}/v1/dialogues"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "text": "BRAK!",
                "x": 20, "y": 20, "width": 60, "height": 110,
                "style": { "vertical_text": true }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(created["document"]["dialogues"].as_array().unwrap().len(), 1);

        // 3. Export entire chapter as single-file .yuipack
        let resp = client
            .get(format!("{base}/v1/export/yuipack"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 200);
        let pack_bytes = resp.bytes().await.unwrap();
        let pack_path = work_dir.join("chapter_bundle.yuipack");
        std::fs::write(&pack_path, &pack_bytes).unwrap();

        // 4. Reopen .yuipack in a fresh server instance and verify all 2 pages + dialogue + vertical_text
        let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port2 = listener2.local_addr().unwrap().port();
        let router2 = build_router(ServerState::new(token.clone()));
        tokio::spawn(async move {
            let _ = axum::serve(listener2, router2).await;
        });
        let base2 = format!("http://127.0.0.1:{port2}");

        let reopened: Value = client
            .post(format!("{base2}/v1/open-path"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "path": pack_path.to_string_lossy(), "discard": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let pages = reopened["chapter"]["pages"].as_array().unwrap();
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0]["name"].as_str(), Some("01.png"));
        assert_eq!(pages[1]["name"].as_str(), Some("02.png"));
        let dlgs = reopened["document"]["dialogues"].as_array().unwrap();
        assert_eq!(dlgs.len(), 1);
        assert_eq!(dlgs[0]["text"].as_str(), Some("BRAK!"));
        assert_eq!(dlgs[0]["style"]["vertical_text"].as_bool(), Some(true));

        let _ = std::fs::remove_dir_all(&work_dir);
    }

    #[test]
    fn parent_volume_cover_detects_named_and_single_image_and_ignores_outro() {
        let root = std::env::temp_dir().join(format!("yuchi_volcover_{}", uuid::Uuid::new_v4()));
        let series = root.join("Shimeji Simulation");
        let vol1 = series.join("Vol 1");
        let ch1 = vol1.join("Vol 1 Ch 1 - Friend");
        let vol4 = series.join("Vol 4");
        let ch38 = vol4.join("Vol 4 Ch 38 - Exvacation");
        let vol_multi = series.join("Vol Multi");
        let ch_multi = vol_multi.join("Ch 1");
        std::fs::create_dir_all(&ch1).unwrap();
        std::fs::create_dir_all(&ch38).unwrap();
        std::fs::create_dir_all(&ch_multi).unwrap();

        // Vol 1: named Poster Vol 1.jpg + another random image -> picks Poster Vol 1.jpg
        let poster1 = vol1.join("Poster Vol 1.jpg");
        RgbImage::from_pixel(32, 48, Rgb([200, 120, 80])).save(&poster1).unwrap();
        RgbImage::from_pixel(32, 48, Rgb([100, 100, 100])).save(vol1.join("extra_sketch.jpg")).unwrap();
        assert_eq!(routes::find_parent_volume_cover(&ch1), Some(poster1));

        // Vol 4: single Danbooru artwork + Outro.......png~ backup -> picks artwork
        let art4 = vol4.join("__tsukishima_shijima_142bf1af.jpg");
        RgbImage::from_pixel(32, 48, Rgb([140, 180, 210])).save(&art4).unwrap();
        std::fs::write(vol4.join("Outro.......png~"), b"backup").unwrap();
        RgbImage::from_pixel(16, 16, Rgb([0, 0, 0])).save(vol4.join("Outro_credits.png")).unwrap();
        assert_eq!(routes::find_parent_volume_cover(&ch38), Some(art4));

        // Multiple unrelated non-cover images -> returns None (safe fallback to Page 1)
        RgbImage::from_pixel(16, 16, Rgb([10, 10, 10])).save(vol_multi.join("img_a.jpg")).unwrap();
        RgbImage::from_pixel(16, 16, Rgb([20, 20, 20])).save(vol_multi.join("img_b.jpg")).unwrap();
        assert_eq!(routes::find_parent_volume_cover(&ch_multi), None);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn qa_checklist_reports_untranslated_missing_fonts_and_persists_siap_rilis() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let token = "qa-checklist-token".to_string();
        let state = ServerState::new(token.clone());
        let router = build_router(state);
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });

        let client = reqwest::Client::new();
        let base = format!("http://127.0.0.1:{port}");
        let work_dir = std::env::temp_dir().join(format!("yuchi_qa_c7_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&work_dir).unwrap();
        let p1 = work_dir.join("01.png");
        RgbImage::from_pixel(300, 420, Rgb([250, 250, 250])).save(&p1).unwrap();

        let opened: Value = client
            .post(format!("{base}/v1/open-path"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "path": p1.to_string_lossy(), "discard": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let page_id = opened["document"]["pageId"].as_str().unwrap().to_string();

        // Add 2 manual bubbles, only translate 1 with a nonexistent font family
        let b1: Value = client
            .post(format!("{base}/v1/bubbles/manual"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "rect": [30, 30, 100, 80] }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let bid1 = b1["document"]["bubbles"][0]["id"].as_str().unwrap().to_string();
        let _ = client
            .post(format!("{base}/v1/bubbles/manual"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "rect": [150, 180, 100, 80] }))
            .send()
            .await
            .unwrap();
        let _ = client
            .post(format!("{base}/v1/dialogues"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "text": "Halo!",
                "bubble_id": bid1,
                "x": 30, "y": 30, "width": 100, "height": 80,
                "family": "NonExistentMangaFontXYZ"
            }))
            .send()
            .await
            .unwrap();

        // 1. Checklist reports 1 untranslated bubble + 1 missing font
        let report: Value = client
            .get(format!("{base}/v1/qa/overflow"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(report["totalUntranslated"].as_u64(), Some(1));
        assert_eq!(report["totalMissingFonts"].as_u64(), Some(1));
        assert_eq!(report["approvedPages"].as_u64(), Some(0));
        assert_eq!(report["pages"][0]["missingFonts"][0].as_str(), Some("NonExistentMangaFontXYZ"));

        // 2. Toggle Siap Rilis on page 1 -> approvedPages becomes 1
        let approved_res: Value = client
            .post(format!("{base}/v1/qa/approve"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "pageId": page_id, "approved": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(approved_res["ok"].as_bool(), Some(true));
        assert_eq!(approved_res["report"]["approvedPages"].as_u64(), Some(1));
        assert_eq!(approved_res["state"]["chapter"]["pages"][0]["approved"].as_bool(), Some(true));

        // 3. Save .yui and reopen -> qaApproved persists cleanly
        let saved: Value = client
            .post(format!("{base}/v1/save/project"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let saved_yui = saved["path"].as_str().unwrap().to_string();

        let reopened: Value = client
            .post(format!("{base}/v1/open-path"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "path": saved_yui, "discard": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(reopened["chapter"]["pages"][0]["approved"].as_bool(), Some(true));

        let _ = std::fs::remove_dir_all(&work_dir);
    }
}
