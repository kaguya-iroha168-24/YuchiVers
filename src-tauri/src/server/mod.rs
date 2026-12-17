pub(crate) mod clean_routes;
pub(crate) mod detect_routes;
pub(crate) mod ocr_translate_routes;
pub(crate) mod routes;
pub(crate) mod state;
pub(crate) mod typeset_export_routes;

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
        .allow_headers(Any);

    Router::new()
        .route("/v1/health", get(routes::health))
        .route("/v1/shutdown", post(routes::shutdown))
        .route("/v1/state", get(routes::get_state))
        .route("/v1/system/telemetry", get(routes::system_telemetry))
        .route("/v1/system/validate_paths", post(routes::validate_paths))
        .route("/v1/system/reveal_path", post(routes::reveal_path_route))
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
        .route("/v1/jobs/{job_id}/cancel", post(detect_routes::cancel_job))
        .route("/v1/bubbles/{identifier}/review", post(detect_routes::review_bubble))
        .route("/v1/bubbles/manual", post(detect_routes::add_manual_bubble))
        .route("/v1/bubbles/{identifier}/delete-manual", post(detect_routes::delete_bubble))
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
        .route("/v1/translation/start", post(ocr_translate_routes::translation_start))
        .route("/v1/translation/manual/export", post(ocr_translate_routes::manual_bridge_export))
        .route("/v1/translation/manual/ocr/start", post(ocr_translate_routes::manual_bridge_ocr_start))
        .route("/v1/translation/manual/validate", post(ocr_translate_routes::manual_bridge_validate))
        .route("/v1/translation/manual/import", post(ocr_translate_routes::manual_bridge_import))
        .route("/v1/translation/manual/undo", post(routes::undo_action))
        // Langkah 5: Typesetting, Composition, Layers, Save .yui & Export Studio
        .route("/v1/typography/preview", post(typeset_export_routes::typography_preview))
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
        .route("/v1/export/pdf", get(typeset_export_routes::export_pdf))
        .route("/v1/export/krita", get(typeset_export_routes::export_krita))
        .route("/v1/export/psd", get(typeset_export_routes::export_psd))
        .route("/v1/export/studio", post(typeset_export_routes::export_studio))
        .route("/v1/pages/export", post(typeset_export_routes::export_studio))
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

        // 3. Open a real temporary PNG via /v1/open-path
        let tmp_png = std::env::temp_dir().join(format!("yuchi_srv_test_{}.png", uuid::Uuid::new_v4()));
        RgbImage::from_pixel(120, 180, Rgb([250, 250, 250]))
            .save(&tmp_png)
            .unwrap();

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

        let imported: Value = client
            .post(format!("{base}/v1/translation/manual/import"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "text": "[P01-B01]\nHalo dari Rust!" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(imported["applied"], 1);
        assert_eq!(imported["state"]["document"]["dialogues"][0]["text"], "Halo dari Rust!");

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
    }
}
