//! Valve Pack (VPK v1 & v2) reader and Counter-Strike: Source / Half-Life 2 mount discovery.
//!
//! Mounts `cstrike_pak_dir.vpk`, `hl2_textures_dir.vpk`, `hl2_misc_dir.vpk`,
//! `hl2_sound_misc_dir.vpk` (plus any loose files under `cstrike/` / `hl2/`) so imported
//! GameBanana CS:S surf maps resolve stock Valve textures, materials, skyboxes, models,
//! and sounds 1:1.

use crate::level::bsp::zip::normalize_pak_path;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const VPK_SIGNATURE: u32 = 0x55AA_1234;

#[derive(Debug, Clone)]
struct VpkEntry {
    archive_index: u16,
    entry_offset: u32,
    entry_length: u32,
    preload: Vec<u8>,
}

/// An indexed Valve VPK archive (`*_dir.vpk` + sibling `*_NNN.vpk` data packs).
#[derive(Debug)]
pub struct VpkArchive {
    dir_path: PathBuf,
    prefix_path: PathBuf,
    header_plus_tree_size: u64,
    entries: HashMap<String, VpkEntry>,
}

impl VpkArchive {
    pub fn open(dir_vpk_path: &Path) -> Result<Self, String> {
        let data = std::fs::read(dir_vpk_path)
            .map_err(|e| format!("Failed to read VPK '{}': {e}", dir_vpk_path.display()))?;
        if data.len() < 12 {
            return Err(format!("VPK '{}' too small", dir_vpk_path.display()));
        }
        let sig = read_u32(&data, 0);
        if sig != VPK_SIGNATURE {
            return Err(format!(
                "Invalid VPK signature {sig:#x} in '{}'",
                dir_vpk_path.display()
            ));
        }
        let version = read_u32(&data, 4);
        let tree_size = read_u32(&data, 8) as usize;
        let header_size = match version {
            1 => 12usize,
            2 => 28usize,
            _ => {
                return Err(format!(
                    "Unsupported VPK version {version} in '{}'",
                    dir_vpk_path.display()
                ));
            }
        };
        if header_size + tree_size > data.len() {
            return Err(format!(
                "VPK directory tree out of bounds in '{}'",
                dir_vpk_path.display()
            ));
        }

        let mut entries = HashMap::new();
        let mut pos = header_size;
        let tree_end = header_size + tree_size;

        while pos < tree_end {
            let ext = read_cstr(&data, &mut pos, tree_end)?;
            if ext.is_empty() {
                break;
            }
            loop {
                let dir = read_cstr(&data, &mut pos, tree_end)?;
                if dir.is_empty() {
                    break;
                }
                loop {
                    let name = read_cstr(&data, &mut pos, tree_end)?;
                    if name.is_empty() {
                        break;
                    }
                    if pos + 18 > tree_end {
                        return Err("Truncated VPK entry metadata".to_string());
                    }
                    let _crc = read_u32(&data, pos);
                    let preload_bytes = read_u16(&data, pos + 4) as usize;
                    let archive_index = read_u16(&data, pos + 6);
                    let entry_offset = read_u32(&data, pos + 8);
                    let entry_length = read_u32(&data, pos + 12);
                    let terminator = read_u16(&data, pos + 16);
                    pos += 18;
                    if terminator != 0xFFFF || pos + preload_bytes > tree_end {
                        return Err("Malformed VPK entry terminator or preload".to_string());
                    }
                    let preload = data[pos..pos + preload_bytes].to_vec();
                    pos += preload_bytes;

                    let full_path = if dir == " " {
                        format!("{name}.{ext}")
                    } else {
                        format!("{dir}/{name}.{ext}")
                    };
                    entries.insert(
                        normalize_pak_path(&full_path),
                        VpkEntry {
                            archive_index,
                            entry_offset,
                            entry_length,
                            preload,
                        },
                    );
                }
            }
        }

        let file_name = dir_vpk_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let prefix_name = file_name
            .strip_suffix("_dir.vpk")
            .or_else(|| file_name.strip_suffix(".vpk"))
            .unwrap_or(file_name);
        let prefix_path = dir_vpk_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(prefix_name);

        Ok(Self {
            dir_path: dir_vpk_path.to_path_buf(),
            prefix_path,
            header_plus_tree_size: (header_size + tree_size) as u64,
            entries,
        })
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, path: &str) -> bool {
        self.entries.contains_key(&normalize_pak_path(path))
    }

    pub fn read_file(&self, path: &str) -> Option<Vec<u8>> {
        let key = normalize_pak_path(path);
        let entry = self.entries.get(&key)?;
        let mut out = Vec::with_capacity(entry.preload.len() + entry.entry_length as usize);
        out.extend_from_slice(&entry.preload);
        if entry.entry_length == 0 {
            return Some(out);
        }

        let (pack_path, seek_ofs) = if entry.archive_index == 0x7FFF {
            (
                self.dir_path.clone(),
                self.header_plus_tree_size + entry.entry_offset as u64,
            )
        } else {
            let sibling = PathBuf::from(format!(
                "{}_{:03}.vpk",
                self.prefix_path.display(),
                entry.archive_index
            ));
            (sibling, entry.entry_offset as u64)
        };

        let mut file = File::open(&pack_path).ok()?;
        file.seek(SeekFrom::Start(seek_ofs)).ok()?;
        let start_len = out.len();
        out.resize(start_len + entry.entry_length as usize, 0);
        file.read_exact(&mut out[start_len..]).ok()?;
        Some(out)
    }
}

/// A mounted CS:S + HL2 game installation containing ordered VPKs and loose game directories.
#[derive(Debug, Default)]
pub struct SourceMount {
    pub root: Option<PathBuf>,
    /// Ordered highest priority first (`cstrike` overrides `hl2`).
    vpks: Vec<VpkArchive>,
    /// Loose search directories (highest priority first: `cstrike/custom/*`, `cstrike/`, `hl2/`).
    loose_dirs: Vec<PathBuf>,
}

impl SourceMount {
    /// Auto-detects a Counter-Strike: Source installation. Checks `configured_path` first,
    /// then common local / Steam Linux paths.
    pub fn discover(configured_path: Option<&Path>) -> Self {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(p) = configured_path {
            candidates.push(p.to_path_buf());
        }
        if let Ok(env_p) = std::env::var("SURFSUP_CSS_PATH") {
            if !env_p.trim().is_empty() {
                candidates.push(PathBuf::from(env_p));
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            let h = PathBuf::from(home);
            candidates.push(h.join("Downloads/Counter-Strike-Source"));
            candidates.push(h.join("Downloads/Counter-Strike-Source/Counter-Strike Source"));
            candidates.push(h.join(".local/share/Steam/steamapps/common/Counter-Strike Source"));
            candidates.push(h.join(".steam/steam/steamapps/common/Counter-Strike Source"));
            candidates.push(h.join(".steam/debian-installation/steamapps/common/Counter-Strike Source"));
            candidates.push(
                h.join(".var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps/common/Counter-Strike Source"),
            );
        }

        for cand in candidates {
            if let Some(root) = resolve_css_root(&cand) {
                let mount = Self::from_root(&root);
                if mount.is_mounted() {
                    return mount;
                }
            }
        }
        Self::default()
    }

    pub fn from_root(root: &Path) -> Self {
        let resolved = resolve_css_root(root).unwrap_or_else(|| root.to_path_buf());
        let mut vpks = Vec::new();
        let mut loose_dirs = Vec::new();

        // Priority order matching Source gameinfo.txt: cstrike overrides hl2
        let cstrike = resolved.join("cstrike");
        let hl2 = resolved.join("hl2");

        if cstrike.is_dir() {
            loose_dirs.push(cstrike.clone());
            // Mount cstrike/custom/* loose dirs & vpks if present
            let custom = cstrike.join("custom");
            if let Ok(rd) = std::fs::read_dir(&custom) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        loose_dirs.push(p);
                    } else if p.extension().and_then(|e| e.to_str()) == Some("vpk") {
                        if let Ok(v) = VpkArchive::open(&p) {
                            vpks.push(v);
                        }
                    }
                }
            }
            for vpk_name in ["cstrike_pak_dir.vpk"] {
                let vp = cstrike.join(vpk_name);
                if vp.is_file() {
                    if let Ok(v) = VpkArchive::open(&vp) {
                        log::info!("Mounted {} ({} entries)", vp.display(), v.len());
                        vpks.push(v);
                    }
                }
            }
        }

        if hl2.is_dir() {
            loose_dirs.push(hl2.clone());
            for vpk_name in [
                "hl2_textures_dir.vpk",
                "hl2_misc_dir.vpk",
                "hl2_sound_misc_dir.vpk",
            ] {
                let vp = hl2.join(vpk_name);
                if vp.is_file() {
                    if let Ok(v) = VpkArchive::open(&vp) {
                        log::info!("Mounted {} ({} entries)", vp.display(), v.len());
                        vpks.push(v);
                    }
                }
            }
        }

        let mounted = !vpks.is_empty() || !loose_dirs.is_empty();
        Self {
            root: mounted.then_some(resolved),
            vpks,
            loose_dirs,
        }
    }

    pub fn is_mounted(&self) -> bool {
        !self.vpks.is_empty()
    }

    pub fn vpk_count(&self) -> usize {
        self.vpks.len()
    }

    pub fn total_entries(&self) -> usize {
        self.vpks.iter().map(|v| v.len()).sum()
    }

    pub fn read_file(&self, rel_path: &str) -> Option<Vec<u8>> {
        let norm = normalize_pak_path(rel_path);
        for dir in &self.loose_dirs {
            let candidate = dir.join(&norm);
            if candidate.is_file() {
                if let Ok(bytes) = std::fs::read(&candidate) {
                    return Some(bytes);
                }
            }
        }
        for vpk in &self.vpks {
            if let Some(bytes) = vpk.read_file(&norm) {
                return Some(bytes);
            }
        }
        None
    }
}

/// Accepts either the CS:S root (`.../Counter-Strike Source`), a parent folder containing
/// `Counter-Strike Source`, or the `cstrike` folder itself.
pub fn resolve_css_root(path: &Path) -> Option<PathBuf> {
    if !path.is_dir() {
        return None;
    }
    if path.join("cstrike").is_dir() || path.join("hl2").is_dir() {
        return Some(path.to_path_buf());
    }
    let nested = path.join("Counter-Strike Source");
    if nested.join("cstrike").is_dir() || nested.join("hl2").is_dir() {
        return Some(nested);
    }
    if path
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("cstrike"))
    {
        if let Some(parent) = path.parent() {
            if parent.join("cstrike").is_dir() {
                return Some(parent.to_path_buf());
            }
        }
    }
    None
}

fn read_cstr(data: &[u8], pos: &mut usize, end: usize) -> Result<String, String> {
    let start = *pos;
    let nul = data[start..end]
        .iter()
        .position(|&b| b == 0)
        .ok_or_else(|| "Unterminated string in VPK directory".to_string())?;
    *pos = start + nul + 1;
    Ok(String::from_utf8_lossy(&data[start..start + nul]).into_owned())
}

#[inline]
fn read_u16(buf: &[u8], ofs: usize) -> u16 {
    u16::from_le_bytes([buf[ofs], buf[ofs + 1]])
}

#[inline]
fn read_u32(buf: &[u8], ofs: usize) -> u32 {
    u32::from_le_bytes([buf[ofs], buf[ofs + 1], buf[ofs + 2], buf[ofs + 3]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounts_local_css_vpks_when_present() {
        let mount = SourceMount::discover(None);
        let expected_path = Path::new("/home/nshr/Downloads/Counter-Strike-Source");
        if expected_path.is_dir() {
            assert!(mount.is_mounted(), "expected local CS:S VPKs to mount");
            assert!(mount.vpk_count() >= 2);
            let vmt = mount
                .read_file("materials/concrete/concretefloor039a.vmt")
                .expect("should resolve stock concretefloor039a.vmt");
            assert!(!vmt.is_empty());
            let grate = mount
                .read_file("materials/de_nuke/nuke_metalgrate_01.vmt")
                .expect("should resolve stock de_nuke/nuke_metalgrate_01.vmt");
            assert!(!grate.is_empty());
        }
    }
}
