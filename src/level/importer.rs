//! Unified GameBanana & Local Archive Importer -> `.srff` Bundle Translator.
//!
//! Supports:
//! - Raw `.bsp` files
//! - FastDL `.bsp.bz2` files (`bunzip2` / `bzip2`)
//! - `.zip` archives (pure Rust via `PakZip`, extracting `.bsp` + loose `materials/`/`models/`/`sound/`)
//! - `.7z` and `.rar` archives (`7z` / `unrar`)
//! - GameBanana Mod URLs (e.g. `https://gamebanana.com/mods/12345`) via GameBanana API v11
//!   for automatic title, author, description, thumbnail, and archive download.

use crate::level::bsp::zip::{normalize_pak_path, PakZip};
use crate::level::bsp::{translate_bsp_to_srff, TranslateOptions};
use crate::level::srff::SrffManifest;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone)]
pub struct ImportResult {
    pub srff_path: PathBuf,
    pub manifest: SrffManifest,
}

#[derive(Debug, Default)]
struct ExtractedSource {
    bsp_path: PathBuf,
    loose_files: HashMap<String, Vec<u8>>,
    temp_dir: Option<PathBuf>,
}

impl Drop for ExtractedSource {
    fn drop(&mut self) {
        if let Some(dir) = &self.temp_dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Imports a local `.bsp`, `.bsp.bz2`, `.zip`, `.7z`, or `.rar` into `levels_dir/<map>.srff`.
pub fn import_local_file(
    input_path: &Path,
    levels_dir: &Path,
    css_path: Option<&Path>,
) -> Result<ImportResult, String> {
    let extracted = extract_input(input_path)?;
    let stem = extracted
        .bsp_path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "Invalid BSP filename".to_string())?;
    let out_path = levels_dir.join(format!("{stem}.srff"));

    let opts = TranslateOptions {
        css_path,
        loose_files: (!extracted.loose_files.is_empty()).then_some(&extracted.loose_files),
        ..Default::default()
    };
    let manifest = translate_bsp_to_srff(&extracted.bsp_path, &out_path, &opts, None)?;
    Ok(ImportResult {
        srff_path: out_path,
        manifest,
    })
}

/// Imports a CS:S surf map directly from a GameBanana URL (`https://gamebanana.com/mods/<id>`
/// or a direct file download URL) into `levels_dir/<map>.srff`.
pub fn import_gamebanana_url(
    url: &str,
    levels_dir: &Path,
    css_path: Option<&Path>,
) -> Result<ImportResult, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("GameBanana URL is empty".to_string());
    }

    let tmp_dir = make_temp_dir("gb_import")?;
    let _cleanup = TempDirGuard(tmp_dir.clone());

    let mut override_name = None;
    let mut override_author = None;
    let mut override_desc = None;
    let mut override_tier = None;
    let mut thumbnail: Option<Vec<u8>> = None;
    let mut download_url = trimmed.to_string();
    let mut filename = "download.zip".to_string();

    if let Some(mod_id) = extract_gamebanana_mod_id(trimmed) {
        let api_url = format!("https://gamebanana.com/apiv11/Mod/{mod_id}/ProfilePage");
        let json_bytes = curl_get(&api_url)?;
        let meta: serde_json::Value = serde_json::from_slice(&json_bytes)
            .map_err(|e| format!("Failed to parse GameBanana API response: {e}"))?;

        if let Some(name) = meta.get("_sName").and_then(|v| v.as_str()) {
            if !name.trim().is_empty() {
                override_name = Some(name.trim().to_string());
            }
        }
        if let Some(author) = meta
            .get("_aSubmitter")
            .and_then(|s| s.get("_sName"))
            .and_then(|v| v.as_str())
        {
            if !author.trim().is_empty() {
                override_author = Some(author.trim().to_string());
            }
        }
        if let Some(desc) = meta.get("_sDescription").and_then(|v| v.as_str()) {
            let clean = desc.trim();
            if !clean.is_empty() {
                override_desc = Some(clean.to_string());
            }
        }
        override_tier = crate::level::catalog::parse_tier_from_gamebanana(&meta);

        // Primary file download URL
        let files = meta
            .get("_aFiles")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "GameBanana mod has no downloadable files".to_string())?;
        let chosen = files
            .iter()
            .find(|f| {
                f.get("_sFile")
                    .and_then(|v| v.as_str())
                    .is_some_and(|n| {
                        let lc = n.to_ascii_lowercase();
                        lc.ends_with(".bsp")
                            || lc.ends_with(".bz2")
                            || lc.ends_with(".zip")
                            || lc.ends_with(".7z")
                            || lc.ends_with(".rar")
                    })
            })
            .or_else(|| files.first())
            .ok_or_else(|| "GameBanana mod file list is empty".to_string())?;

        download_url = chosen
            .get("_sDownloadUrl")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "GameBanana file entry missing _sDownloadUrl".to_string())?
            .to_string();
        if let Some(f) = chosen.get("_sFile").and_then(|v| v.as_str()) {
            filename = f.to_string();
        }

        // Optional preview thumbnail
        if let Some(img) = meta
            .get("_aPreviewMedia")
            .and_then(|m| m.get("_aImages"))
            .and_then(|a| a.as_array())
            .and_then(|a| a.first())
        {
            if let (Some(base), Some(file)) = (
                img.get("_sBaseUrl").and_then(|v| v.as_str()),
                img.get("_sFile530")
                    .or_else(|| img.get("_sFile"))
                    .and_then(|v| v.as_str()),
            ) {
                let thumb_url = format!("{base}/{file}");
                if let Ok(tb) = curl_get(&thumb_url) {
                    thumbnail = Some(tb);
                }
            }
        }
    } else if let Some(last) = trimmed.rsplit('/').next() {
        if !last.is_empty() && !last.contains('?') {
            filename = last.to_string();
        }
    }

    let downloaded_path = tmp_dir.join(&filename);
    let file_bytes = curl_get(&download_url)?;
    std::fs::write(&downloaded_path, &file_bytes)
        .map_err(|e| format!("Failed to save downloaded archive: {e}"))?;

    let extracted = extract_input(&downloaded_path)?;
    let stem = extracted
        .bsp_path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "Downloaded archive did not contain a valid .bsp".to_string())?;
    let out_path = levels_dir.join(format!("{stem}.srff"));

    let opts = TranslateOptions {
        css_path,
        loose_files: (!extracted.loose_files.is_empty()).then_some(&extracted.loose_files),
        override_name,
        override_author,
        override_description: override_desc,
        override_tier,
        source_url: Some(trimmed.to_string()),
        ..Default::default()
    };
    let manifest =
        translate_bsp_to_srff(&extracted.bsp_path, &out_path, &opts, thumbnail.as_deref())?;
    Ok(ImportResult {
        srff_path: out_path,
        manifest,
    })
}

/// Auto-translates any raw `.bsp` files placed in `levels_dir` into `.srff` bundles.
pub fn auto_translate_bsps_in_dir(
    levels_dir: &Path,
    css_path: Option<&Path>,
) -> Vec<(PathBuf, Result<SrffManifest, String>)> {
    let mut results = Vec::new();
    let Ok(rd) = std::fs::read_dir(levels_dir) else {
        return results;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("bsp"))
        {
            let srff_path = p.with_extension("srff");
            if srff_path.exists() {
                continue;
            }
            let opts = TranslateOptions {
                css_path,
                ..Default::default()
            };
            let res = translate_bsp_to_srff(&p, &srff_path, &opts, None);
            results.push((srff_path, res));
        }
    }
    results
}

/// Opens a native Linux file picker (`zenity` or `kdialog`) for importing a map archive or `.bsp`.
pub fn pick_map_file_dialog() -> Option<PathBuf> {
    if let Ok(out) = Command::new("zenity")
        .args([
            "--file-selection",
            "--title=Import Surf Map (.bsp, .bz2, .zip, .7z, .rar)",
            "--file-filter=Surf Maps | *.bsp *.BSP *.bz2 *.zip *.7z *.rar",
            "--file-filter=All Files | *",
        ])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(PathBuf::from(s));
            }
        }
        return None;
    }
    if let Ok(out) = Command::new("kdialog")
        .args([
            "--getopenfilename",
            ".",
            "*.bsp *.bz2 *.zip *.7z *.rar | Surf Maps",
        ])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(PathBuf::from(s));
            }
        }
    }
    None
}

/// Opens a native Linux folder picker (`zenity` or `kdialog`) for locating Counter-Strike: Source.
pub fn pick_css_folder_dialog() -> Option<PathBuf> {
    if let Ok(out) = Command::new("zenity")
        .args([
            "--file-selection",
            "--directory",
            "--title=Select Counter-Strike: Source Folder (containing cstrike/ and hl2/)",
        ])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(PathBuf::from(s));
            }
        }
        return None;
    }
    if let Ok(out) = Command::new("kdialog")
        .args(["--getexistingdirectory", "."])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(PathBuf::from(s));
            }
        }
    }
    None
}

/// Prompts for a GameBanana URL via `zenity` or `kdialog` (fast, zero-boilerplate desktop modal).
pub fn prompt_gamebanana_url_dialog() -> Option<String> {
    if let Ok(out) = Command::new("zenity")
        .args([
            "--entry",
            "--title=Import from GameBanana",
            "--text=Paste a GameBanana CS:S surf map URL (e.g. https://gamebanana.com/mods/12345):",
        ])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
        return None;
    }
    if let Ok(out) = Command::new("kdialog")
        .args([
            "--inputbox",
            "Paste a GameBanana CS:S surf map URL (e.g. https://gamebanana.com/mods/12345):",
        ])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

fn extract_input(path: &Path) -> Result<ExtractedSource, String> {
    if !path.is_file() {
        return Err(format!("File not found: {}", path.display()));
    }
    let name_lc = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if name_lc.ends_with(".bsp") {
        return Ok(ExtractedSource {
            bsp_path: path.to_path_buf(),
            loose_files: HashMap::new(),
            temp_dir: None,
        });
    }

    if name_lc.ends_with(".bz2") {
        let tmp = make_temp_dir("bz2_extract")?;
        let out_name = name_lc.trim_end_matches(".bz2");
        let out_file = tmp.join(if out_name.ends_with(".bsp") {
            out_name.to_string()
        } else {
            format!("{out_name}.bsp")
        });
        let output = Command::new("bzip2")
            .args(["-dc", &path.to_string_lossy()])
            .output()
            .map_err(|e| format!("Failed to invoke bzip2: {e}"))?;
        if !output.status.success() {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(format!(
                "bzip2 decompression failed: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        std::fs::write(&out_file, &output.stdout)
            .map_err(|e| format!("Failed to write decompressed BSP: {e}"))?;
        return Ok(ExtractedSource {
            bsp_path: out_file,
            loose_files: HashMap::new(),
            temp_dir: Some(tmp),
        });
    }

    if name_lc.ends_with(".zip") {
        let bytes =
            std::fs::read(path).map_err(|e| format!("Failed to read zip {}: {e}", path.display()))?;
        let zip = PakZip::parse(&bytes)?;
        let tmp = make_temp_dir("zip_extract")?;
        let mut bsp_path: Option<PathBuf> = None;
        let mut bz2_path: Option<PathBuf> = None;
        let mut loose_files = HashMap::new();

        for entry_name in zip.names() {
            if entry_name.ends_with('/') {
                continue;
            }
            let Some(raw) = zip.get(entry_name) else {
                continue;
            };
            if entry_name.ends_with(".bsp") && bsp_path.is_none() {
                let fname = Path::new(entry_name)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("imported.bsp");
                let dst = tmp.join(fname);
                std::fs::write(&dst, &raw)
                    .map_err(|e| format!("Failed to extract {entry_name}: {e}"))?;
                bsp_path = Some(dst);
            } else if entry_name.ends_with(".bsp.bz2") && bz2_path.is_none() {
                let fname = Path::new(entry_name)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("imported.bsp.bz2");
                let dst = tmp.join(fname);
                std::fs::write(&dst, &raw)
                    .map_err(|e| format!("Failed to extract {entry_name}: {e}"))?;
                bz2_path = Some(dst);
            } else if let Some(rel) = strip_to_source_asset_root(entry_name) {
                loose_files.insert(rel, raw.into_owned());
            }
        }

        if let Some(bsp) = bsp_path {
            return Ok(ExtractedSource {
                bsp_path: bsp,
                loose_files,
                temp_dir: Some(tmp),
            });
        }
        if let Some(bz2) = bz2_path {
            let mut inner = extract_input(&bz2)?;
            inner.loose_files.extend(loose_files);
            let _ = std::fs::remove_dir_all(&tmp);
            return Ok(inner);
        }
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(format!("No .bsp found inside {}", path.display()));
    }

    if name_lc.ends_with(".7z") || name_lc.ends_with(".rar") {
        let tmp = make_temp_dir("archive_extract")?;
        let ok = if name_lc.ends_with(".rar") {
            Command::new("unrar")
                .args(["x", "-o+", "-y", &path.to_string_lossy(), &tmp.to_string_lossy()])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
                || Command::new("7z")
                    .args([
                        "x",
                        "-y",
                        &format!("-o{}", tmp.display()),
                        &path.to_string_lossy(),
                    ])
                    .output()
                    .map(|o| o.status.success())
                    .unwrap_or(false)
        } else {
            Command::new("7z")
                .args([
                    "x",
                    "-y",
                    &format!("-o{}", tmp.display()),
                    &path.to_string_lossy(),
                ])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        };
        if !ok {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(format!(
                "Failed to extract {} (requires `7z` or `unrar` installed)",
                path.display()
            ));
        }
        let mut bsp_path: Option<PathBuf> = None;
        let mut bz2_path: Option<PathBuf> = None;
        let mut loose_files = HashMap::new();
        walk_extracted_dir(&tmp, &tmp, &mut bsp_path, &mut bz2_path, &mut loose_files);
        if let Some(bsp) = bsp_path {
            return Ok(ExtractedSource {
                bsp_path: bsp,
                loose_files,
                temp_dir: Some(tmp),
            });
        }
        if let Some(bz2) = bz2_path {
            let mut inner = extract_input(&bz2)?;
            inner.loose_files.extend(loose_files);
            let _ = std::fs::remove_dir_all(&tmp);
            return Ok(inner);
        }
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(format!("No .bsp found inside {}", path.display()));
    }

    Err(format!(
        "Unsupported file format '{}'. Supported: .bsp, .bsp.bz2, .zip, .7z, .rar",
        path.display()
    ))
}

fn walk_extracted_dir(
    root: &Path,
    cur: &Path,
    bsp_path: &mut Option<PathBuf>,
    bz2_path: &mut Option<PathBuf>,
    loose_files: &mut HashMap<String, Vec<u8>>,
) {
    let Ok(rd) = std::fs::read_dir(cur) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            walk_extracted_dir(root, &p, bsp_path, bz2_path, loose_files);
        } else if p.is_file() {
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .to_string_lossy()
                .to_string();
            let norm = normalize_pak_path(&rel);
            if norm.ends_with(".bsp") && bsp_path.is_none() {
                *bsp_path = Some(p);
            } else if norm.ends_with(".bsp.bz2") && bz2_path.is_none() {
                *bz2_path = Some(p);
            } else if let Some(asset_rel) = strip_to_source_asset_root(&norm) {
                if let Ok(bytes) = std::fs::read(&p) {
                    loose_files.insert(asset_rel, bytes);
                }
            }
        }
    }
}

fn strip_to_source_asset_root(path: &str) -> Option<String> {
    let norm = normalize_pak_path(path);
    for prefix in ["materials/", "models/", "sound/"] {
        if let Some(pos) = norm.find(prefix) {
            return Some(norm[pos..].to_string());
        }
    }
    None
}

fn extract_gamebanana_mod_id(url: &str) -> Option<String> {
    // Matches https://gamebanana.com/mods/12345 or .../maps/12345
    let lc = url.to_ascii_lowercase();
    for marker in ["/mods/", "/maps/"] {
        if let Some(idx) = lc.find(marker) {
            let after = &url[idx + marker.len()..];
            let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !digits.is_empty() {
                return Some(digits);
            }
        }
    }
    None
}

fn curl_get(url: &str) -> Result<Vec<u8>, String> {
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", "120", url])
        .output()
        .map_err(|e| format!("Failed to invoke curl: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Download failed ({}): {}",
            url,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

fn make_temp_dir(tag: &str) -> Result<PathBuf, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("surfsup_{tag}_{stamp}"));
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create temp dir {}: {e}", dir.display()))?;
    Ok(dir)
}

struct TempDirGuard(PathBuf);
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
