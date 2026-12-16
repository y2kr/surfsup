//! Layered Source asset resolver:
//! 1. Loose files extracted alongside the `.bsp` (from GameBanana `.zip`/`.7z`/`.rar`)
//! 2. Embedded BSP `LUMP_PAKFILE` ZIP
//! 3. Mounted local CS:S / HL2 VPKs (`SourceMount`)
//! 4. Procedural texture synthesizer fallback (when VPKs are absent or an asset is missing)

use crate::level::bsp::vmt::AssetLookup;
use crate::level::bsp::vtf::{decode_vtf, DecodedTexture};
use crate::level::bsp::zip::{normalize_pak_path, PakZip};
use crate::level::vpk::SourceMount;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct AssetProvenance {
    pub css_mounted: bool,
    pub materials_from_pak: u32,
    pub materials_from_vpk: u32,
    pub materials_from_loose: u32,
    pub materials_procedural: u32,
    pub missing_materials: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetSource {
    Loose,
    Pak,
    Vpk,
}

pub struct LayeredAssets<'a> {
    loose: &'a HashMap<String, Vec<u8>>,
    pak: &'a PakZip<'a>,
    mount: Option<&'a SourceMount>,
    vtf_cache: RefCell<HashMap<String, Option<DecodedTexture>>>,
}

impl<'a> LayeredAssets<'a> {
    pub fn new(
        loose: &'a HashMap<String, Vec<u8>>,
        pak: &'a PakZip<'a>,
        mount: Option<&'a SourceMount>,
    ) -> Self {
        Self {
            loose,
            pak,
            mount,
            vtf_cache: RefCell::new(HashMap::new()),
        }
    }

    pub fn css_mounted(&self) -> bool {
        self.mount.is_some_and(|m| m.is_mounted())
    }

    /// Resolves raw bytes along with which layer supplied them.
    pub fn get_with_source(&self, path: &str) -> Option<(Cow<'a, [u8]>, AssetSource)> {
        let key = normalize_pak_path(path);
        if let Some(bytes) = self.loose.get(&key) {
            return Some((Cow::Borrowed(bytes.as_slice()), AssetSource::Loose));
        }
        if let Some(bytes) = self.pak.get(&key) {
            return Some((bytes, AssetSource::Pak));
        }
        if let Some(mount) = self.mount {
            if let Some(bytes) = mount.read_file(&key) {
                return Some((Cow::Owned(bytes), AssetSource::Vpk));
            }
        }
        None
    }

    pub fn decode_vtf_cached(&self, tex_rel_path: &str) -> Option<(DecodedTexture, AssetSource)> {
        let key = normalize_pak_path(tex_rel_path);
        let full = if key.starts_with("materials/") && key.ends_with(".vtf") {
            key.clone()
        } else if key.starts_with("materials/") {
            format!("{key}.vtf")
        } else {
            format!("materials/{key}.vtf")
        };

        let (_, source) = self.get_with_source(&full)?;
        if let Some(cached) = self.vtf_cache.borrow().get(&full) {
            return cached.clone().map(|t| (t, source));
        }

        let (raw, src) = self.get_with_source(&full)?;
        let decoded = match decode_vtf(&raw) {
            Ok(tex) => Some(tex),
            Err(e) => {
                log::warn!("Failed to decode VTF '{full}': {e}");
                None
            }
        };
        self.vtf_cache
            .borrow_mut()
            .insert(full, decoded.clone());
        decoded.map(|t| (t, src))
    }
}

impl<'a> AssetLookup for LayeredAssets<'a> {
    fn get_bytes(&self, path: &str) -> Option<Cow<'_, [u8]>> {
        self.get_with_source(path).map(|(b, _)| b)
    }
}
