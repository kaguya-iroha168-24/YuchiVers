use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use ttf_parser::{name_id, Face, Tag};

use crate::backend::workspace;

const WEIGHT_TAG: Tag = Tag::from_bytes(b"wght");
const EXTRA_KOMIKA_FILES: &[&str] = &["KOMTXTKB.ttf", "KOMTXTKI.ttf", "KOMTXKBI.ttf"];
const VARIABLE_WEIGHTS: &[u16] = &[300, 400, 500, 600, 700];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestedFontSpec {
    pub family: &'static str,
    pub filename: &'static str,
    pub sample: &'static str,
    pub notice: &'static str,
}

pub const REQUESTED: &[RequestedFontSpec] = &[
    RequestedFontSpec {
        family: "Komika Text Tight",
        filename: "KOMTXTT.ttf",
        sample: "MIMPIKU MALAM ITU",
        notice: "Local file; verify usage rights; no bundled fonts",
    },
    RequestedFontSpec {
        family: "Komika Text Kaps",
        filename: "KOMTXTK.ttf",
        sample: "SEPULUH MENIT KEMUDIAN",
        notice: "Installed font; no bundled files",
    },
    RequestedFontSpec {
        family: "Architects Daughter",
        filename: "ArchitectsDaughter-Regular.ttf",
        sample: "Mimpiku malam itu",
        notice: "SIL OFL 1.1",
    },
    RequestedFontSpec {
        family: "Shadows Into Light",
        filename: "ShadowsIntoLight-Regular.ttf",
        sample: "A little different...",
        notice: "SIL OFL 1.1",
    },
    RequestedFontSpec {
        family: "CCMeanwhile",
        filename: "ccmeanwhile-regular.ttf",
        sample: "WHAT HAPPENED?!",
        notice: "Local file; user license required; no redistribution",
    },
    RequestedFontSpec {
        family: "Cambria Math",
        filename: "cambria.ttc",
        sample: "x² + y² = r²",
        notice: "System font; no redistribution",
    },
    RequestedFontSpec {
        family: "Cormorant Garamond",
        filename: "CormorantGaramond-VariableFont_wght.ttf",
        sample: "A Different Dream",
        notice: "SIL OFL 1.1",
    },
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontAsset {
    pub path: String,
    pub index: u32,
    pub axes: Vec<f32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontCatalog {
    pub requested: &'static [RequestedFontSpec],
    pub families: BTreeMap<String, BTreeMap<u16, String>>,
    pub italics: BTreeMap<String, BTreeMap<u16, String>>,
    pub assets: BTreeMap<String, FontAsset>,
}

static CATALOG_CACHE: OnceLock<FontCatalog> = OnceLock::new();

fn system_fonts_dir() -> PathBuf {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    PathBuf::from(windir).join("Fonts")
}

fn user_fonts_dir() -> Option<PathBuf> {
    std::env::var("LOCALAPPDATA")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(|local| PathBuf::from(local).join("Microsoft").join("Windows").join("Fonts"))
}

fn app_fonts_dir() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            let direct = exe_dir.join("resources").join("fonts");
            if direct.is_dir() {
                return Some(direct);
            }
        }
    }
    workspace().ok().map(|root| root.join("resources").join("fonts"))
}

fn is_font_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc"))
        .unwrap_or(false)
}

fn read_name_string(face: &Face<'_>, id: u16) -> Option<String> {
    // Prefer English/Unicode names first, then any decodable name record matching `id`.
    let mut fallback: Option<String> = None;
    for name in face.names() {
        if name.name_id != id {
            continue;
        }
        if let Some(text) = name.to_string() {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            if name.is_unicode() && name.language_id == 0x0409 {
                return Some(trimmed.to_string());
            }
            if fallback.is_none() {
                fallback = Some(trimmed.to_string());
            }
        }
    }
    fallback
}

/// Read-only local font discovery matching `font_catalog.py`.
/// Never installs, copies, or serves font files.
pub fn scan_requested_faces(
    system_dir: &Path,
    user_dir: Option<&Path>,
    app_dir: Option<&Path>,
) -> FontCatalog {
    let mut families: BTreeMap<String, BTreeMap<u16, String>> = BTreeMap::new();
    let mut italics: BTreeMap<String, BTreeMap<u16, String>> = BTreeMap::new();
    let mut assets: BTreeMap<String, FontAsset> = BTreeMap::new();

    for spec in REQUESTED {
        families.insert(spec.family.to_string(), BTreeMap::new());
        italics.insert(spec.family.to_string(), BTreeMap::new());
    }

    let mut roots: Vec<&Path> = vec![system_dir];
    if let Some(u) = user_dir {
        roots.push(u);
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    for spec in REQUESTED {
        for root in &roots {
            candidates.push(root.join(spec.filename));
        }
    }
    for extra in EXTRA_KOMIKA_FILES {
        for root in &roots {
            candidates.push(root.join(extra));
        }
    }
    if let Some(app_fonts) = app_dir {
        if app_fonts.is_dir() {
            if let Ok(read_dir) = std::fs::read_dir(app_fonts) {
                let mut app_entries: Vec<PathBuf> = read_dir
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| is_font_ext(p))
                    .collect();
                app_entries.sort();
                candidates.extend(app_entries.into_iter().take(256));
            }
        }
    }

    let mut seen: HashSet<PathBuf> = HashSet::new();
    for path in candidates {
        if !seen.insert(path.clone()) || !path.is_file() {
            continue;
        }
        let Ok(data) = std::fs::read(&path) else {
            continue;
        };
        let is_ttc = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("ttc"))
            .unwrap_or(false);
        let count = if is_ttc {
            ttf_parser::fonts_in_collection(&data).unwrap_or(1)
        } else {
            1
        };

        let path_str = path.to_string_lossy().to_string();
        for index in 0..count {
            let Ok(face) = Face::parse(&data, index) else {
                continue;
            };
            let family = read_name_string(&face, name_id::TYPOGRAPHIC_FAMILY)
                .or_else(|| read_name_string(&face, name_id::FAMILY));
            let Some(family) = family else {
                continue;
            };
            if !families.contains_key(&family) {
                continue;
            }
            let style = read_name_string(&face, name_id::TYPOGRAPHIC_SUBFAMILY)
                .or_else(|| read_name_string(&face, name_id::SUBFAMILY))
                .unwrap_or_default();
            let is_italic = style.to_ascii_lowercase().contains("italic") || face.is_italic();

            let axes_meta: Vec<(Tag, f32, f32, f32)> = face
                .variation_axes()
                .into_iter()
                .map(|a| (a.tag, a.def_value, a.min_value, a.max_value))
                .collect();

            let weight_axis = axes_meta.iter().find(|a| a.0 == WEIGHT_TAG);
            let weights: Vec<u16> = if let Some(&(_, _, min_v, max_v)) = weight_axis {
                VARIABLE_WEIGHTS
                    .iter()
                    .copied()
                    .filter(|&w| (w as f32) >= min_v && (w as f32) <= max_v)
                    .collect()
            } else {
                vec![face.weight().to_number()]
            };

            for weight in weights {
                let key = format!("{path_str}|{index}|{weight}");
                let resolved_axes: Vec<f32> = axes_meta
                    .iter()
                    .map(|&(tag, def, _, _)| if tag == WEIGHT_TAG { weight as f32 } else { def })
                    .collect();
                assets.insert(
                    key.clone(),
                    FontAsset {
                        path: path_str.clone(),
                        index,
                        axes: resolved_axes,
                    },
                );
                let target_map = if is_italic { &mut italics } else { &mut families };
                if let Some(bucket) = target_map.get_mut(&family) {
                    bucket.entry(weight).or_insert(key);
                }
            }
        }
    }

    FontCatalog {
        requested: REQUESTED,
        families,
        italics,
        assets,
    }
}

pub fn requested_faces() -> &'static FontCatalog {
    CATALOG_CACHE.get_or_init(|| {
        let sys = system_fonts_dir();
        let usr = user_fonts_dir();
        let app = app_fonts_dir();
        scan_requested_faces(&sys, usr.as_deref(), app.as_deref())
    })
}

#[tauri::command]
pub(crate) async fn discover_local_fonts() -> Result<FontCatalog, String> {
    tauri::async_runtime::spawn_blocking(|| requested_faces().clone())
        .await
        .map_err(|e| format!("Font discovery worker failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requested_list_matches_seven_studio_families() {
        assert_eq!(REQUESTED.len(), 7);
        let empty = std::env::temp_dir().join(format!("yuchi_empty_fonts_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&empty).unwrap();
        // Put a corrupt .ttf file to ensure graceful skip without panic.
        std::fs::write(empty.join("KOMTXTT.ttf"), b"not a valid font").unwrap();

        let catalog = scan_requested_faces(&empty, None, Some(&empty));
        let _ = std::fs::remove_dir_all(&empty);

        assert_eq!(catalog.families.len(), 7);
        assert_eq!(catalog.italics.len(), 7);
        assert!(catalog.assets.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn discovers_windows_cambria_math_if_installed() {
        let sys = system_fonts_dir();
        if !sys.join("cambria.ttc").is_file() {
            return;
        }
        let catalog = scan_requested_faces(&sys, None, None);
        let cambria = catalog.families.get("Cambria Math").expect("Cambria Math key exists");
        assert!(!cambria.is_empty(), "Expected Cambria Math to be discovered from cambria.ttc");
    }
}
