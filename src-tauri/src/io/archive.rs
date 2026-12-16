use serde::Serialize;
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

pub const MAX_ARCHIVE_PAGES: usize = 200;
pub const MAX_ENTRY_BYTES: u64 = 50_000_000;
pub const MAX_ARCHIVE_UNCOMPRESSED: u64 = 600_000_000;
pub const MAX_PIXELS: u64 = 24_000_000;

const ARCHIVE_IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp"];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum NaturalPart {
    Text(String),
    Number(u128),
}

/// Natural sort key matching Python's `chapter.natural_key`:
/// splits by ASCII digit runs; text compares case-insensitively before numbers.
pub fn natural_key(name: &str) -> Vec<NaturalPart> {
    let mut parts = Vec::new();
    let bytes = name.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        if bytes[i].is_ascii_digit() {
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let slice = &name[start..i];
            if let Ok(num) = slice.parse::<u128>() {
                parts.push(NaturalPart::Number(num));
            } else {
                parts.push(NaturalPart::Text(slice.to_lowercase()));
            }
        } else {
            while i < bytes.len() && !bytes[i].is_ascii_digit() {
                i += 1;
            }
            parts.push(NaturalPart::Text(name[start..i].to_lowercase()));
        }
    }
    parts
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivePageEntry {
    pub name: String,
    pub archive_path: String,
    pub byte_size: usize,
    pub width: usize,
    pub height: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveInspection {
    pub page_count: usize,
    pub total_bytes: u64,
    pub pages: Vec<ArchivePageEntry>,
}

#[derive(Debug, Clone)]
pub struct ArchivePageBytes {
    pub name: String,
    pub archive_path: String,
    pub width: usize,
    pub height: usize,
    pub bytes: Vec<u8>,
}

fn is_supported_image_ext(filename: &str) -> bool {
    Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            let lower = e.to_ascii_lowercase();
            ARCHIVE_IMAGE_EXTS.contains(&lower.as_str())
        })
        .unwrap_or(false)
}

fn probe_image_dimensions(raw: &[u8]) -> Result<(usize, usize), String> {
    if raw.is_empty() {
        return Err("Image stream is empty.".into());
    }
    let size = imagesize::blob_size(raw)
        .map_err(|e| format!("Could not decode image header: {e}"))?;
    let w = size.width;
    let h = size.height;
    if w == 0 || h == 0 || (w as u64).saturating_mul(h as u64) > MAX_PIXELS {
        return Err(format!(
            "Gambar melebihi batas aman {MAX_PIXELS} piksel ({w}x{h})."
        ));
    }
    Ok((w, h))
}

/// Read PNG/JPG/WebP/BMP pages from a `.cbz` or `.zip` archive in natural order
/// without disk extraction, enforcing the same safety bounds as `archive_io.py`.
pub fn read_zip_cbz_pages(path: &Path, max_pages: usize) -> Result<Vec<ArchivePageBytes>, String> {
    let file = File::open(path).map_err(|e| format!("Gagal membuka arsip: {e}"))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|_| "Arsip CBZ/ZIP rusak atau tidak valid.".to_string())?;

    let mut candidate_indices: Vec<(usize, String, String)> = Vec::new();
    for idx in 0..archive.len() {
        let entry = archive
            .by_index(idx)
            .map_err(|_| "Arsip CBZ/ZIP rusak atau tidak valid.".to_string())?;
        if entry.is_dir() {
            continue;
        }
        let raw_name = entry.name().to_string();
        let norm = raw_name.replace('\\', "/");
        let norm = norm.trim_start_matches('/');
        if norm.is_empty() || norm.starts_with("__MACOSX/") || norm.contains("/__MACOSX/") {
            continue;
        }
        let Some(base) = Path::new(norm).file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if base.is_empty() || base.starts_with('.') || !is_supported_image_ext(base) {
            continue;
        }
        candidate_indices.push((idx, norm.to_string(), base.to_string()));
    }

    if candidate_indices.is_empty() {
        return Err("Tidak ada gambar PNG/JPG/WebP ditemukan di dalam arsip.".into());
    }

    candidate_indices.sort_by(|a, b| natural_key(&a.1).cmp(&natural_key(&b.1)));
    if candidate_indices.len() > max_pages {
        return Err(format!("Arsip melebihi batas {max_pages} halaman."));
    }

    let mut total_bytes: u64 = 0;
    let mut used_names: HashSet<String> = HashSet::new();
    let mut pages: Vec<ArchivePageBytes> = Vec::with_capacity(candidate_indices.len());

    for (pos, (zip_idx, norm_path, base_name_orig)) in candidate_indices.into_iter().enumerate() {
        let mut entry = archive
            .by_index(zip_idx)
            .map_err(|e| format!("Gagal membaca \"{norm_path}\" dari arsip (terenkripsi atau rusak): {e}"))?;

        if entry.size() > MAX_ENTRY_BYTES {
            return Err(format!("Halaman \"{norm_path}\" melebihi batas ukuran 50 MB."));
        }

        let mut raw = Vec::new();
        let mut limited = (&mut entry).take(MAX_ENTRY_BYTES + 1);
        limited
            .read_to_end(&mut raw)
            .map_err(|e| format!("Gagal membaca \"{norm_path}\" dari arsip (terenkripsi atau rusak): {e}"))?;

        if raw.len() as u64 > MAX_ENTRY_BYTES {
            return Err(format!("Halaman \"{norm_path}\" melebihi batas ukuran 50 MB."));
        }

        total_bytes = total_bytes.saturating_add(raw.len() as u64);
        if total_bytes > MAX_ARCHIVE_UNCOMPRESSED {
            return Err("Ukuran total isi arsip melebihi batas aman.".into());
        }

        let (width, height) = probe_image_dimensions(&raw)?;

        let mut final_name = base_name_orig;
        if used_names.contains(&final_name) {
            let p = Path::new(&final_name);
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("page");
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
            let mut counter = pos + 1;
            let mut candidate = if ext.is_empty() {
                format!("{counter:03}_{stem}")
            } else {
                format!("{counter:03}_{stem}.{ext}")
            };
            while used_names.contains(&candidate) {
                counter += 1;
                candidate = if ext.is_empty() {
                    format!("{counter:03}_{stem}")
                } else {
                    format!("{counter:03}_{stem}.{ext}")
                };
            }
            final_name = candidate;
        }
        used_names.insert(final_name.clone());

        pages.push(ArchivePageBytes {
            name: final_name,
            archive_path: norm_path,
            width,
            height,
            bytes: raw,
        });
    }

    Ok(pages)
}

pub fn inspect_zip_cbz(path: &Path) -> Result<ArchiveInspection, String> {
    let pages = read_zip_cbz_pages(path, MAX_ARCHIVE_PAGES)?;
    let total_bytes: u64 = pages.iter().map(|p| p.bytes.len() as u64).sum();
    let entries = pages
        .into_iter()
        .map(|p| ArchivePageEntry {
            name: p.name,
            archive_path: p.archive_path,
            byte_size: p.bytes.len(),
            width: p.width,
            height: p.height,
        })
        .collect::<Vec<_>>();
    Ok(ArchiveInspection {
        page_count: entries.len(),
        total_bytes,
        pages: entries,
    })
}

#[tauri::command]
pub(crate) async fn inspect_archive(path: String) -> Result<ArchiveInspection, String> {
    tauri::async_runtime::spawn_blocking(move || inspect_zip_cbz(Path::new(&path)))
        .await
        .map_err(|e| format!("Archive worker failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    fn minimal_png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        out.extend_from_slice(&13u32.to_be_bytes());
        out.extend_from_slice(b"IHDR");
        out.extend_from_slice(&width.to_be_bytes());
        out.extend_from_slice(&height.to_be_bytes());
        out.extend_from_slice(&[8, 2, 0, 0, 0]);
        out.extend_from_slice(&[0, 0, 0, 0]);
        out
    }

    #[test]
    fn natural_key_orders_pages_like_python() {
        let mut names = vec!["page_10.png", "page_2.png", "Page_1.png", "page_20.png"];
        names.sort_by(|a, b| natural_key(a).cmp(&natural_key(b)));
        assert_eq!(names, vec!["Page_1.png", "page_2.png", "page_10.png", "page_20.png"]);
    }

    #[test]
    fn reads_cbz_skips_macosx_and_deduplicates_names() {
        let tmp = std::env::temp_dir().join(format!("yuchi_test_arch_{}.cbz", uuid::Uuid::new_v4()));
        {
            let f = File::create(&tmp).unwrap();
            let mut zw = ZipWriter::new(f);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            zw.start_file("__MACOSX/page_1.png", opts).unwrap();
            zw.write_all(&minimal_png(10, 10)).unwrap();
            zw.start_file("ch1/page_10.png", opts).unwrap();
            zw.write_all(&minimal_png(100, 200)).unwrap();
            zw.start_file("ch1/page_2.png", opts).unwrap();
            zw.write_all(&minimal_png(80, 120)).unwrap();
            zw.start_file("ch2/page_2.png", opts).unwrap();
            zw.write_all(&minimal_png(90, 130)).unwrap();
            zw.start_file(".hidden.png", opts).unwrap();
            zw.write_all(&minimal_png(10, 10)).unwrap();
            zw.start_file("notes.txt", opts).unwrap();
            zw.write_all(b"ignore").unwrap();
            zw.finish().unwrap();
        }

        let report = inspect_zip_cbz(&tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);

        assert_eq!(report.page_count, 3);
        assert_eq!(report.pages[0].archive_path, "ch1/page_2.png");
        assert_eq!(report.pages[0].name, "page_2.png");
        assert_eq!((report.pages[0].width, report.pages[0].height), (80, 120));
        assert_eq!(report.pages[1].archive_path, "ch1/page_10.png");
        assert_eq!(report.pages[2].archive_path, "ch2/page_2.png");
        assert_eq!(report.pages[2].name, "003_page_2.png");
    }

    #[test]
    fn rejects_pixel_bomb_in_archive() {
        let tmp = std::env::temp_dir().join(format!("yuchi_test_bomb_{}.cbz", uuid::Uuid::new_v4()));
        {
            let f = File::create(&tmp).unwrap();
            let mut zw = ZipWriter::new(f);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            zw.start_file("huge.png", opts).unwrap();
            zw.write_all(&minimal_png(10_000, 10_000)).unwrap();
            zw.finish().unwrap();
        }

        let err = inspect_zip_cbz(&tmp).unwrap_err();
        let _ = std::fs::remove_file(&tmp);
        assert!(err.contains("melebihi batas aman"));
    }
}
