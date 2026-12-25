use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const MAX_PROJECT_ENTRIES: usize = 1012;
pub const MAX_PROJECT_TOTAL_BYTES: u64 = 300_000_000;
pub const MAX_MANIFEST_BYTES: u64 = 2_000_000;
pub const MAX_ASSET_BYTES: u64 = 100_000_000;
pub const MAX_PROJECT_PIXELS: u64 = 24_000_000;
pub const MAX_PROJECT_OBJECTS: usize = 200;

const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPackageInspection {
    pub format: String,
    pub version: u64,
    pub source_name: String,
    pub clean_present: bool,
    pub width: u32,
    pub height: u32,
    pub bubble_count: usize,
    pub dialogue_count: usize,
    pub asset_count: usize,
    pub has_manual_mask: bool,
    pub has_healed_mask: bool,
    pub has_text_clean_mask: bool,
}

fn read_bounded_entry(
    archive: &mut ZipArchive<File>,
    name: &str,
    limit: u64,
    total_bytes_read: &mut u64,
) -> Result<Vec<u8>, String> {
    let mut entry = archive
        .by_name(name)
        .map_err(|_| format!("Missing project asset: {name}"))?;
    if entry.size() > limit {
        return Err("Project asset exceeds the size limit.".into());
    }
    let mut out = Vec::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = entry
            .read(&mut buf)
            .map_err(|e| format!("Failed reading project asset '{name}': {e}"))?;
        if n == 0 {
            break;
        }
        *total_bytes_read = total_bytes_read.saturating_add(n as u64);
        if (out.len() + n) as u64 > limit || *total_bytes_read > MAX_PROJECT_TOTAL_BYTES {
            return Err("Project asset exceeds the size limit.".into());
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

fn validate_png_header(data: &[u8]) -> Result<(u32, u32), String> {
    if data.len() < 24 || &data[..8] != PNG_SIGNATURE {
        return Err("Project images must be PNG assets.".into());
    }
    let width = u32::from_be_bytes([data[16], data[17], data[18], data[19]]);
    let height = u32::from_be_bytes([data[20], data[21], data[22], data[23]]);
    if width == 0 || height == 0 || (width as u64).saturating_mul(height as u64) > MAX_PROJECT_PIXELS {
        return Err("Project PNG exceeds the image size limit.".into());
    }
    Ok((width, height))
}

/// Inspect and strictly validate a `.yui` / `.mangaclean` package against the
/// `MangaClean` v1–v4 specification from `project_io.py`.
pub fn inspect_project_file(path: &Path) -> Result<ProjectPackageInspection, String> {
    let file = File::open(path).map_err(|e| format!("Could not open project package: {e}"))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| format!("Invalid or corrupted project archive: {e}"))?;

    if archive.len() > MAX_PROJECT_ENTRIES {
        return Err("Project package is too large.".into());
    }

    let mut seen_names: HashSet<String> = HashSet::with_capacity(archive.len());
    let mut declared_total: u64 = 0;
    let mut non_dir_names: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("Invalid project zip entry: {e}"))?;
        let name = entry.name().to_string();
        if !seen_names.insert(name.clone()) {
            return Err("Duplicate project assets; refusing an ambiguous migration.".into());
        }
        declared_total = declared_total.saturating_add(entry.size());
        if declared_total > MAX_PROJECT_TOTAL_BYTES {
            return Err("Project package is too large.".into());
        }
        if !entry.is_dir() {
            non_dir_names.push(name);
        }
    }

    let mut total_bytes_read: u64 = 0;
    let manifest_bytes = read_bounded_entry(
        &mut archive,
        "manifest.json",
        MAX_MANIFEST_BYTES,
        &mut total_bytes_read,
    )?;
    let manifest: Value = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| format!("Invalid project manifest JSON: {e}"))?;
    let obj = manifest
        .as_object()
        .ok_or_else(|| "Project manifest must be an object.".to_string())?;

    let format = obj
        .get("format")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let version = obj.get("version").and_then(|v| v.as_u64()).unwrap_or(0);
    if format != "MangaClean" || !(1..=4).contains(&version) {
        return Err("Unsupported MangaClean project format/version.".into());
    }

    let mut allowed: HashSet<&str> = [
        "format",
        "version",
        "source",
        "source_name",
        "clean_present",
        "bubbles",
        "dialogues",
        "active_text_id",
        "detection_runs",
        "region_graph",
    ]
    .into_iter()
    .collect();
    if version == 4 {
        allowed.insert("composition");
        allowed.insert("qaApproved");
    }
    if obj.keys().any(|k| !allowed.contains(k.as_str())) {
        return Err("Unknown project metadata; refusing a potentially lossy migration.".into());
    }

    let bubbles = obj
        .get("bubbles")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Missing project bubbles array.".to_string())?;
    let dialogues = obj
        .get("dialogues")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Missing project dialogues array.".to_string())?;
    if bubbles.len() > MAX_PROJECT_OBJECTS || dialogues.len() > MAX_PROJECT_OBJECTS {
        return Err("Project supports at most 200 bubbles and 200 text objects.".into());
    }

    let mut known_assets: HashSet<String> = [
        "manifest.json",
        "original.png",
        "working.png",
        "source.png",
        "clean.png",
        "mask.png",
        "manual.png",
        "healed.png",
        "text_clean.png",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    for n in 0..bubbles.len() {
        for key in ["interior", "text", "shape", "last_applied_mask", "last_before"] {
            known_assets.insert(format!("bubbles/{n}/{key}.png"));
        }
    }
    if non_dir_names.iter().any(|name| !known_assets.contains(name)) {
        return Err("Unknown project assets; refusing a potentially lossy migration.".into());
    }

    let orig_name = if seen_names.contains("original.png") { "original.png" } else { "source.png" };
    let work_name = if seen_names.contains("working.png") { "working.png" } else { "clean.png" };
    let orig_bytes = read_bounded_entry(&mut archive, orig_name, MAX_ASSET_BYTES, &mut total_bytes_read)?;
    let (orig_w, orig_h) = validate_png_header(&orig_bytes)?;
    let work_bytes = read_bounded_entry(&mut archive, work_name, MAX_ASSET_BYTES, &mut total_bytes_read)?;
    let (work_w, work_h) = validate_png_header(&work_bytes)?;
    if (work_w, work_h) != (orig_w, orig_h) {
        return Err("Working image dimensions do not match original.".into());
    }
    let mask_bytes = read_bounded_entry(&mut archive, "mask.png", MAX_ASSET_BYTES, &mut total_bytes_read)?;
    let (mask_w, mask_h) = validate_png_header(&mask_bytes)?;
    if (mask_w, mask_h) != (orig_w, orig_h) {
        return Err("Mask dimensions do not match original.".into());
    }

    let source_name = obj
        .get("source_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let clean_present = obj
        .get("clean_present")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    Ok(ProjectPackageInspection {
        format: format.to_string(),
        version,
        source_name,
        clean_present,
        width: orig_w,
        height: orig_h,
        bubble_count: bubbles.len(),
        dialogue_count: dialogues.len(),
        asset_count: non_dir_names.len(),
        has_manual_mask: seen_names.contains("manual.png"),
        has_healed_mask: seen_names.contains("healed.png"),
        has_text_clean_mask: seen_names.contains("text_clean.png"),
    })
}

/// Atomically write a `.yui` / `.mangaclean` ZIP package from pre-encoded assets
/// (`manifest.json` + PNG entries) using temp file + fsync + replace/hardlink.
#[allow(dead_code)]
pub fn write_project_package_atomic(
    target: &Path,
    manifest_json: &[u8],
    assets: &[(&str, &[u8])],
    overwrite: bool,
    fast_raster: bool,
) -> Result<PathBuf, String> {
    if target.exists() && !overwrite {
        return Err("Project exists; choose a new name or confirm replacement.".into());
    }
    if manifest_json.len() as u64 > MAX_MANIFEST_BYTES {
        return Err("Project metadata exceeds the supported manifest size.".into());
    }
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| format!("Could not prepare target directory: {e}"))?;

    let temp_path = parent.join(format!(".mangaclean-{}.tmp", uuid::Uuid::new_v4().simple()));
    let write_res = (|| -> Result<(), String> {
        let file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp_path)
            .map_err(|e| format!("Could not create temp project file: {e}"))?;
        let mut zip = ZipWriter::new(file);
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for (name, bytes) in assets {
            zip.start_file(*name, stored)
                .map_err(|e| format!("Failed starting asset '{name}': {e}"))?;
            zip.write_all(bytes)
                .map_err(|e| format!("Failed writing asset '{name}': {e}"))?;
        }
        let manifest_method = if fast_raster {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        let manifest_opts = SimpleFileOptions::default().compression_method(manifest_method);
        zip.start_file("manifest.json", manifest_opts)
            .map_err(|e| format!("Failed starting manifest.json: {e}"))?;
        zip.write_all(manifest_json)
            .map_err(|e| format!("Failed writing manifest.json: {e}"))?;
        let finished_file = zip
            .finish()
            .map_err(|e| format!("Failed finalizing project package: {e}"))?;
        if !fast_raster {
            finished_file
                .sync_all()
                .map_err(|e| format!("Failed syncing project package to disk: {e}"))?;
        }
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&temp_path);
        return Err(err);
    }

    if overwrite {
        if let Err(err) = std::fs::rename(&temp_path, target) {
            // Windows rename may fail if target exists; remove-then-rename fallback after fsync.
            if target.exists() {
                let _ = std::fs::remove_file(target);
                std::fs::rename(&temp_path, target)
                    .map_err(|e2| {
                        let _ = std::fs::remove_file(&temp_path);
                        format!("Could not replace project file: {e2}")
                    })?;
            } else {
                let _ = std::fs::remove_file(&temp_path);
                return Err(format!("Could not commit project file: {err}"));
            }
        }
    } else if let Err(_) = std::fs::hard_link(&temp_path, target) {
        if target.exists() {
            let _ = std::fs::remove_file(&temp_path);
            return Err("Project exists; choose a new name or confirm replacement.".into());
        }
        std::fs::rename(&temp_path, target).map_err(|e| {
            let _ = std::fs::remove_file(&temp_path);
            format!("Could not commit project file: {e}")
        })?;
    } else {
        let _ = std::fs::remove_file(&temp_path);
    }

    Ok(target.to_path_buf())
}

#[tauri::command]
pub(crate) async fn inspect_project_package(path: String) -> Result<ProjectPackageInspection, String> {
    tauri::async_runtime::spawn_blocking(move || inspect_project_file(Path::new(&path)))
        .await
        .map_err(|e| format!("Project inspection worker failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(PNG_SIGNATURE);
        out.extend_from_slice(&13u32.to_be_bytes());
        out.extend_from_slice(b"IHDR");
        out.extend_from_slice(&width.to_be_bytes());
        out.extend_from_slice(&height.to_be_bytes());
        out.extend_from_slice(&[8, 2, 0, 0, 0]);
        out.extend_from_slice(&[0, 0, 0, 0]);
        out
    }

    #[test]
    fn atomic_write_and_inspect_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("yuchi_test_proj_{}.yui", uuid::Uuid::new_v4()));
        let png = fake_png(800, 1200);
        let manifest = serde_json::json!({
            "format": "MangaClean",
            "version": 4,
            "source_name": "001.png",
            "clean_present": true,
            "bubbles": [],
            "dialogues": [],
            "active_text_id": null,
            "detection_runs": [],
            "region_graph": {},
            "composition": {}
        });
        let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
        write_project_package_atomic(
            &tmp,
            &manifest_bytes,
            &[
                ("original.png", &png),
                ("working.png", &png),
                ("mask.png", &png),
                ("manual.png", &png),
            ],
            false,
            false,
        )
        .unwrap();

        let info = inspect_project_file(&tmp).unwrap();
        assert_eq!(info.format, "MangaClean");
        assert_eq!(info.version, 4);
        assert_eq!(info.source_name, "001.png");
        assert_eq!((info.width, info.height), (800, 1200));
        assert!(info.clean_present);
        assert!(info.has_manual_mask);
        assert!(!info.has_healed_mask);

        // No-clobber guard when overwrite=false
        let dup_err = write_project_package_atomic(
            &tmp,
            &manifest_bytes,
            &[("original.png", &png), ("working.png", &png), ("mask.png", &png)],
            false,
            true,
        )
        .unwrap_err();
        assert!(dup_err.contains("Project exists"));

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn rejects_unknown_metadata_and_unknown_assets() {
        let tmp = std::env::temp_dir().join(format!("yuchi_test_bad_{}.yui", uuid::Uuid::new_v4()));
        let png = fake_png(200, 200);
        let bad_manifest = serde_json::json!({
            "format": "MangaClean",
            "version": 3,
            "source_name": "001.png",
            "clean_present": false,
            "bubbles": [],
            "dialogues": [],
            "unexpected_key": 123
        });
        write_project_package_atomic(
            &tmp,
            &serde_json::to_vec(&bad_manifest).unwrap(),
            &[("original.png", &png), ("working.png", &png), ("mask.png", &png)],
            true,
            true,
        )
        .unwrap();

        let err = inspect_project_file(&tmp).unwrap_err();
        assert!(err.contains("Unknown project metadata"));

        let ok_manifest = serde_json::json!({
            "format": "MangaClean",
            "version": 3,
            "source_name": "001.png",
            "clean_present": false,
            "bubbles": [],
            "dialogues": []
        });
        write_project_package_atomic(
            &tmp,
            &serde_json::to_vec(&ok_manifest).unwrap(),
            &[
                ("original.png", &png),
                ("working.png", &png),
                ("mask.png", &png),
                ("evil.exe", b"nope"),
            ],
            true,
            true,
        )
        .unwrap();

        let err2 = inspect_project_file(&tmp).unwrap_err();
        assert!(err2.contains("Unknown project assets"));
        let _ = std::fs::remove_file(&tmp);
    }
}
