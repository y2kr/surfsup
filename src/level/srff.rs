//! `.srff` — Versioned, self-contained SurfsUp map bundle format (ZIP-based).
//!
//! Archive layout (schema v1):
//! - `manifest.json`   — metadata, schema version, course type, asset provenance, warnings
//! - `zones.json`      — Start, Finish, Stage / Linear CP, Bonus zones & spawns (fast in-place editable)
//! - `entities.json`   — teleport destinations, activator filters, triggers, dynamic entities, Entity I/O
//! - `scene.bin`       — compact binary world/skybox vertices, index batches, PVS, lightmap atlas, fog
//! - `textures.bin`    — packed RGBA textures for materials + optional 6-face 2D skybox
//! - `collision.bin`   — solid brushes, displacement collision triangles, water volumes
//! - `audio/<key>`     — embedded map audio files (mp3/wav)
//! - `thumbnail.<ext>` — optional course preview image (from GameBanana)

use crate::level::asset_resolver::AssetProvenance;
use crate::level::bsp::lightmap::BspLightmapAtlas;
use crate::level::bsp::zip::{replace_zip_entries, PakZip, ZipWriter};
use crate::level::bsp::{
    BspDrawBatch, BspMaterial, BspScene, BspTextureData, BspTranslucentFace, BspVertex,
    BspVisData, BspVisNode, SkyCamera, WorldFog,
};
use crate::level::zones::{CourseZones, MapCourseType};
use crate::level::{
    Aabb, ActivatorFilter, CollisionTri, DynamicEntity, EntityOutput, Level, Plane, SolidBrush,
    TeleportDest, TriggerZone, ZoneKind,
};
use crate::progression::{MedalSource, MedalTimes};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

pub const SRFF_SCHEMA_VERSION: u32 = 1;
const SCENE_MAGIC: &[u8; 4] = b"SRFS";
const TEX_MAGIC: &[u8; 4] = b"SRFT";
const COLLISION_MAGIC: &[u8; 4] = b"SRFC";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SrffManifest {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    pub map_type: MapCourseType,
    pub stage_count: u32,
    pub bonus_count: u32,
    pub source_format: String,
    pub source_url: Option<String>,
    pub provenance: AssetProvenance,
    pub warnings: Vec<String>,
    pub has_thumbnail: bool,
    pub tier: Option<u8>,
    pub medal_times: Option<MedalTimes>,
    pub medal_source: MedalSource,
}

impl Default for SrffManifest {
    fn default() -> Self {
        Self {
            schema_version: SRFF_SCHEMA_VERSION,
            id: String::new(),
            name: String::new(),
            author: String::from("Unknown"),
            description: String::new(),
            map_type: MapCourseType::Linear,
            stage_count: 0,
            bonus_count: 0,
            source_format: String::from("vbsp"),
            source_url: None,
            provenance: AssetProvenance::default(),
            warnings: Vec::new(),
            has_thumbnail: false,
            tier: None,
            medal_times: None,
            medal_source: MedalSource::Estimated,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SrffEntitiesPayload {
    teleport_dests: HashMap<String, TeleportDest>,
    activator_filters: HashMap<String, ActivatorFilter>,
    triggers: Vec<TriggerZone>,
    dynamic_entities: Vec<DynamicEntity>,
    io_outputs: Vec<EntityOutput>,
    audio_keys: Vec<String>,
}

/// Fast metadata peek for Course Select discovery without unpacking geometry or textures.
pub fn peek_srff_manifest(path: &Path) -> Option<SrffManifest> {
    let bytes = std::fs::read(path).ok()?;
    let zip = PakZip::parse(&bytes).ok()?;
    let raw = zip.get("manifest.json")?;
    serde_json::from_slice::<SrffManifest>(&raw).ok()
}

/// Writes a compiled `Level` into a standalone `.srff` archive on disk.
pub fn save_srff_level(
    level: &Level,
    out_path: &Path,
    thumbnail: Option<&[u8]>,
) -> Result<(), String> {
    let scene = level
        .bsp_scene
        .as_ref()
        .ok_or_else(|| "Cannot save .srff without a compiled scene".to_string())?;

    let mut manifest = level.manifest.clone().unwrap_or_else(|| SrffManifest {
        schema_version: SRFF_SCHEMA_VERSION,
        id: level.id.clone(),
        name: level.name.clone(),
        author: level.author.clone(),
        description: level.description.clone(),
        map_type: level.zones.map_type,
        stage_count: level.zones.stages.len() as u32,
        bonus_count: level.zones.bonuses.len() as u32,
        ..Default::default()
    });
    manifest.schema_version = SRFF_SCHEMA_VERSION;
    manifest.map_type = level.zones.map_type;
    manifest.stage_count = level.zones.stages.len() as u32;
    manifest.bonus_count = level.zones.bonuses.len() as u32;
    manifest.has_thumbnail = thumbnail.is_some();
    manifest.tier = Some(level.tier);
    manifest.medal_times = Some(level.medal_times);
    manifest.medal_source = level.medal_source;

    let manifest_json = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| format!("Failed to serialize manifest.json: {e}"))?;
    let zones_json = serde_json::to_vec_pretty(&level.zones)
        .map_err(|e| format!("Failed to serialize zones.json: {e}"))?;

    // Strip synthesized zone triggers (Start/Finish/Stage/Bonus) from entities.json since
    // `zones.json` is the single source of truth for them and rebuilds them on load.
    let base_triggers: Vec<TriggerZone> = level
        .triggers
        .iter()
        .filter(|t| {
            !matches!(
                t.kind,
                ZoneKind::Start
                    | ZoneKind::Finish
                    | ZoneKind::Stage(_)
                    | ZoneKind::BonusStart(_)
                    | ZoneKind::BonusFinish(_)
            )
        })
        .cloned()
        .collect();

    let mut audio_keys: Vec<String> = level.audio_assets.keys().cloned().collect();
    audio_keys.sort();

    let entities_payload = SrffEntitiesPayload {
        teleport_dests: level.teleport_dests.clone(),
        activator_filters: level.activator_filters.clone(),
        triggers: base_triggers,
        dynamic_entities: level.dynamic_entities.clone(),
        io_outputs: level.io_outputs.clone(),
        audio_keys: audio_keys.clone(),
    };
    let entities_json = serde_json::to_vec(&entities_payload)
        .map_err(|e| format!("Failed to serialize entities.json: {e}"))?;

    let scene_bin = encode_scene(scene);
    let textures_bin = encode_textures(scene);
    let collision_bin = encode_collision(
        &level.solid_brushes,
        &level.disp_triangles,
        &level.water_volumes,
    );

    let mut writer = ZipWriter::new();
    writer.add_deflated("manifest.json", &manifest_json);
    writer.add_deflated("zones.json", &zones_json);
    writer.add_deflated("entities.json", &entities_json);
    writer.add_deflated("scene.bin", &scene_bin);
    writer.add_deflated("textures.bin", &textures_bin);
    writer.add_deflated("collision.bin", &collision_bin);

    for key in &audio_keys {
        if let Some(bytes) = level.audio_assets.get(key) {
            writer.add_stored(&format!("audio/{key}"), bytes);
        }
    }
    if let Some(thumb) = thumbnail {
        writer.add_stored("thumbnail.bin", thumb);
    }

    let archive_bytes = writer.finish();
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create directory {}: {e}", parent.display()))?;
        }
    }
    std::fs::write(out_path, &archive_bytes)
        .map_err(|e| format!("Failed to write {}: {e}", out_path.display()))
}

/// Fast in-place update of `zones.json` (and manifest stage/bonus counts) inside an existing
/// `.srff` file without recompressing geometry, lightmaps, or textures.
pub fn update_srff_zones(path: &Path, zones: &CourseZones) -> Result<(), String> {
    let existing = std::fs::read(path)
        .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    let zip = PakZip::parse(&existing)?;
    let mut manifest = zip
        .get("manifest.json")
        .and_then(|raw| serde_json::from_slice::<SrffManifest>(&raw).ok())
        .unwrap_or_default();
    manifest.map_type = zones.map_type;
    manifest.stage_count = zones.stages.len() as u32;
    manifest.bonus_count = zones.bonuses.len() as u32;

    let manifest_json = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| format!("Failed to serialize manifest.json: {e}"))?;
    let zones_json = serde_json::to_vec_pretty(zones)
        .map_err(|e| format!("Failed to serialize zones.json: {e}"))?;

    let updated = replace_zip_entries(
        &existing,
        &[
            ("manifest.json", &manifest_json, true),
            ("zones.json", &zones_json, true),
        ],
    )?;

    let tmp_path = path.with_extension("srff.tmp");
    std::fs::write(&tmp_path, &updated)
        .map_err(|e| format!("Failed to write temp {}: {e}", tmp_path.display()))?;
    std::fs::rename(&tmp_path, path)
        .map_err(|e| format!("Failed to replace {}: {e}", path.display()))
}

/// Fast in-place update of difficulty tier and medal times inside an existing `.srff` manifest.
pub fn update_srff_difficulty(
    path: &Path,
    tier: u8,
    medal_times: MedalTimes,
    medal_source: MedalSource,
) -> Result<(), String> {
    let existing = std::fs::read(path)
        .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    let zip = PakZip::parse(&existing)?;
    let mut manifest = zip
        .get("manifest.json")
        .and_then(|raw| serde_json::from_slice::<SrffManifest>(&raw).ok())
        .unwrap_or_default();
    manifest.tier = Some(crate::progression::clamp_tier(tier));
    manifest.medal_times = Some(medal_times);
    manifest.medal_source = medal_source;

    let manifest_json = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| format!("Failed to serialize manifest.json: {e}"))?;
    let updated = replace_zip_entries(&existing, &[("manifest.json", &manifest_json, true)])?;

    let tmp_path = path.with_extension("srff.tmp");
    std::fs::write(&tmp_path, &updated)
        .map_err(|e| format!("Failed to write temp {}: {e}", tmp_path.display()))?;
    std::fs::rename(&tmp_path, path)
        .map_err(|e| format!("Failed to replace {}: {e}", path.display()))
}

/// Loads a standalone `.srff` map bundle directly into the runtime `Level`.
pub fn load_srff_level(path: &Path) -> Result<Level, String> {
    let bytes = std::fs::read(path)
        .map_err(|e| format!("Failed to read .srff file {}: {e}", path.display()))?;
    let zip = PakZip::parse(&bytes)?;

    let manifest_raw = zip
        .get("manifest.json")
        .ok_or_else(|| "Invalid .srff bundle: missing manifest.json".to_string())?;
    let manifest: SrffManifest = serde_json::from_slice(&manifest_raw)
        .map_err(|e| format!("Invalid manifest.json in {}: {e}", path.display()))?;
    if manifest.schema_version > SRFF_SCHEMA_VERSION {
        return Err(format!(
            "Unsupported .srff schema version {} (max supported: {})",
            manifest.schema_version, SRFF_SCHEMA_VERSION
        ));
    }

    let zones_raw = zip
        .get("zones.json")
        .ok_or_else(|| "Invalid .srff bundle: missing zones.json".to_string())?;
    let zones: CourseZones = serde_json::from_slice(&zones_raw)
        .map_err(|e| format!("Invalid zones.json in {}: {e}", path.display()))?;

    let entities_raw = zip
        .get("entities.json")
        .ok_or_else(|| "Invalid .srff bundle: missing entities.json".to_string())?;
    let entities: SrffEntitiesPayload = serde_json::from_slice(&entities_raw)
        .map_err(|e| format!("Invalid entities.json in {}: {e}", path.display()))?;

    let scene_raw = zip
        .get("scene.bin")
        .ok_or_else(|| "Invalid .srff bundle: missing scene.bin".to_string())?;
    let textures_raw = zip
        .get("textures.bin")
        .ok_or_else(|| "Invalid .srff bundle: missing textures.bin".to_string())?;
    let collision_raw = zip
        .get("collision.bin")
        .ok_or_else(|| "Invalid .srff bundle: missing collision.bin".to_string())?;

    let (textures, skybox_2d) = decode_textures(&textures_raw)?;
    let mut bsp_scene = decode_scene(&scene_raw, textures, skybox_2d)?;
    let (solid_brushes, disp_triangles, water_volumes) = decode_collision(&collision_raw)?;

    let mut audio_assets = HashMap::new();
    for key in &entities.audio_keys {
        if let Some(raw) = zip.get(&format!("audio/{key}")) {
            audio_assets.insert(key.clone(), raw.into_owned());
        }
    }
    // Keep legacy secret_music_mp3 populated if present
    if bsp_scene.secret_music_mp3.is_none() {
        if let Some(mp3) = audio_assets.get("sound/tronlike/rbowtylenol.mp3") {
            bsp_scene.secret_music_mp3 = Some(mp3.clone());
        }
    }

    let mut triggers = entities.triggers;
    append_zone_triggers(&zones, &mut triggers);

    let bvh = crate::physics::bvh::BrushBvh::build(&solid_brushes);

    let id = if !manifest.id.is_empty() {
        manifest.id.clone()
    } else {
        path.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("srff_level")
            .to_string()
    };

    let resolved = crate::level::catalog::resolve_course_difficulty(
        &id,
        manifest.tier,
        None,
        Some(&zones),
        &solid_brushes,
        zones.map_type,
        zones.stages.len() as u32,
    );
    let tier = resolved.tier;
    let (medal_times, medal_source) = match manifest.medal_times {
        Some(mt) => (mt, manifest.medal_source),
        None => (resolved.medal_times, resolved.medal_source),
    };

    Ok(Level {
        id,
        name: manifest.name.clone(),
        author: manifest.author.clone(),
        description: manifest.description.clone(),
        path: path.to_path_buf(),
        spawn: zones.spawn_point(),
        solid_brushes,
        brush_bvh: Some(bvh),
        disp_triangles,
        water_volumes,
        triggers,
        teleport_dests: entities.teleport_dests,
        activator_filters: entities.activator_filters,
        zones,
        dynamic_entities: entities.dynamic_entities,
        io_outputs: entities.io_outputs,
        audio_assets,
        manifest: Some(manifest),
        tier,
        medal_times,
        medal_source,
        vertices: Vec::new(),
        indices: Vec::new(),
        zone_vertices: Vec::new(),
        zone_indices: Vec::new(),
        bsp_scene: Some(bsp_scene),
    })
}

/// Converts `CourseZones` boxes into `TriggerZone` entries for Start, Finish, Stage, and Bonus zones.
pub fn append_zone_triggers(zones: &CourseZones, triggers: &mut Vec<TriggerZone>) {
    for zb in &zones.start_zones {
        let aabb = zb.to_aabb();
        triggers.push(TriggerZone {
            kind: ZoneKind::Start,
            brushes: vec![aabb_to_brush(aabb)],
            bounds: aabb,
        });
    }
    for zb in &zones.finish_zones {
        let aabb = zb.to_aabb();
        triggers.push(TriggerZone {
            kind: ZoneKind::Finish,
            brushes: vec![aabb_to_brush(aabb)],
            bounds: aabb,
        });
    }
    for stage in &zones.stages {
        for zb in &stage.boxes {
            let aabb = zb.to_aabb();
            triggers.push(TriggerZone {
                kind: ZoneKind::Stage(stage.index),
                brushes: vec![aabb_to_brush(aabb)],
                bounds: aabb,
            });
        }
    }
    for bonus in &zones.bonuses {
        let sb = bonus.start_box.to_aabb();
        triggers.push(TriggerZone {
            kind: ZoneKind::BonusStart(bonus.index),
            brushes: vec![aabb_to_brush(sb)],
            bounds: sb,
        });
        let fb = bonus.finish_box.to_aabb();
        triggers.push(TriggerZone {
            kind: ZoneKind::BonusFinish(bonus.index),
            brushes: vec![aabb_to_brush(fb)],
            bounds: fb,
        });
    }
}

pub fn aabb_to_brush(bounds: Aabb) -> SolidBrush {
    SolidBrush {
        planes: vec![
            Plane::new(Vec3::X, bounds.max.x),
            Plane::new(-Vec3::X, -bounds.min.x),
            Plane::new(Vec3::Y, bounds.max.y),
            Plane::new(-Vec3::Y, -bounds.min.y),
            Plane::new(Vec3::Z, bounds.max.z),
            Plane::new(-Vec3::Z, -bounds.min.z),
        ],
        bounds,
    }
}

// ── Binary encoders & decoders ───────────────────────────────────────────────────────────────

struct BinWriter(Vec<u8>);

impl BinWriter {
    fn new() -> Self {
        Self(Vec::new())
    }
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn bool(&mut self, v: bool) {
        self.u8(v as u8);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i16(&mut self, v: i16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn vec3(&mut self, v: Vec3) {
        self.f32(v.x);
        self.f32(v.y);
        self.f32(v.z);
    }
    fn bytes(&mut self, b: &[u8]) {
        self.u32(b.len() as u32);
        self.0.extend_from_slice(b);
    }
    fn string(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
    fn opt_u32(&mut self, v: Option<u32>) {
        match v {
            Some(x) => {
                self.u8(1);
                self.u32(x);
            }
            None => self.u8(0),
        }
    }
    fn opt_string(&mut self, s: Option<&str>) {
        match s {
            Some(x) => {
                self.u8(1);
                self.string(x);
            }
            None => self.u8(0),
        }
    }
}

struct BinReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> BinReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.pos + n > self.data.len() {
            return Err("Unexpected EOF decoding .srff binary payload".to_string());
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn bool(&mut self) -> Result<bool, String> {
        Ok(self.u8()? != 0)
    }
    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn i16(&mut self) -> Result<i16, String> {
        let b = self.take(2)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i32(&mut self) -> Result<i32, String> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Result<u64, String> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }
    fn f32(&mut self) -> Result<f32, String> {
        let b = self.take(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn vec3(&mut self) -> Result<Vec3, String> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }
    fn bytes(&mut self) -> Result<&'a [u8], String> {
        let len = self.u32()? as usize;
        self.take(len)
    }
    fn string(&mut self) -> Result<String, String> {
        Ok(String::from_utf8_lossy(self.bytes()?).into_owned())
    }
    fn opt_u32(&mut self) -> Result<Option<u32>, String> {
        Ok(if self.bool()? { Some(self.u32()?) } else { None })
    }
    fn opt_string(&mut self) -> Result<Option<String>, String> {
        Ok(if self.bool()? { Some(self.string()?) } else { None })
    }
}

fn write_texture_data(w: &mut BinWriter, t: &BspTextureData) {
    w.u32(t.width);
    w.u32(t.height);
    w.bool(t.srgb);
    w.bytes(&t.rgba);
}

fn read_texture_data(r: &mut BinReader<'_>) -> Result<BspTextureData, String> {
    let width = r.u32()?;
    let height = r.u32()?;
    let srgb = r.bool()?;
    let rgba = r.bytes()?.to_vec();
    Ok(BspTextureData {
        width,
        height,
        rgba,
        srgb,
    })
}

struct DecodedMaterialTextures {
    base: BspTextureData,
    base2: Option<BspTextureData>,
    detail: Option<BspTextureData>,
    normal: Option<BspTextureData>,
}

fn encode_textures(scene: &BspScene) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.0.extend_from_slice(TEX_MAGIC);
    w.u32(SRFF_SCHEMA_VERSION);
    w.u32(scene.materials.len() as u32);
    for m in &scene.materials {
        write_texture_data(&mut w, &m.base_texture);
        match &m.base_texture2 {
            Some(t) => {
                w.bool(true);
                write_texture_data(&mut w, t);
            }
            None => w.bool(false),
        }
        match &m.detail_texture {
            Some(t) => {
                w.bool(true);
                write_texture_data(&mut w, t);
            }
            None => w.bool(false),
        }
        match &m.normal_texture {
            Some(t) => {
                w.bool(true);
                write_texture_data(&mut w, t);
            }
            None => w.bool(false),
        }
    }
    match &scene.skybox_2d {
        Some(faces) => {
            w.bool(true);
            for f in faces {
                write_texture_data(&mut w, f);
            }
        }
        None => w.bool(false),
    }
    w.0
}

fn decode_textures(
    data: &[u8],
) -> Result<(Vec<DecodedMaterialTextures>, Option<[BspTextureData; 6]>), String> {
    let mut r = BinReader::new(data);
    if r.take(4)? != TEX_MAGIC {
        return Err("Invalid textures.bin magic".to_string());
    }
    let _ver = r.u32()?;
    let count = r.u32()? as usize;
    let mut mats = Vec::with_capacity(count);
    for _ in 0..count {
        let base = read_texture_data(&mut r)?;
        let base2 = if r.bool()? {
            Some(read_texture_data(&mut r)?)
        } else {
            None
        };
        let detail = if r.bool()? {
            Some(read_texture_data(&mut r)?)
        } else {
            None
        };
        let normal = if r.bool()? {
            Some(read_texture_data(&mut r)?)
        } else {
            None
        };
        mats.push(DecodedMaterialTextures {
            base,
            base2,
            detail,
            normal,
        });
    }
    let skybox_2d = if r.bool()? {
        let f0 = read_texture_data(&mut r)?;
        let f1 = read_texture_data(&mut r)?;
        let f2 = read_texture_data(&mut r)?;
        let f3 = read_texture_data(&mut r)?;
        let f4 = read_texture_data(&mut r)?;
        let f5 = read_texture_data(&mut r)?;
        Some([f0, f1, f2, f3, f4, f5])
    } else {
        None
    };
    Ok((mats, skybox_2d))
}

fn write_vertices(w: &mut BinWriter, verts: &[BspVertex]) {
    w.u32(verts.len() as u32);
    w.0.extend_from_slice(bytemuck::cast_slice(verts));
}

fn read_vertices(r: &mut BinReader<'_>) -> Result<Vec<BspVertex>, String> {
    let len = r.u32()? as usize;
    let byte_len = len * std::mem::size_of::<BspVertex>();
    let raw = r.take(byte_len)?;
    let mut out = vec![bytemuck::Zeroable::zeroed(); len];
    bytemuck::cast_slice_mut(&mut out).copy_from_slice(raw);
    Ok(out)
}

fn write_u32_vec(w: &mut BinWriter, vals: &[u32]) {
    w.u32(vals.len() as u32);
    w.0.extend_from_slice(bytemuck::cast_slice(vals));
}

fn read_u32_vec(r: &mut BinReader<'_>) -> Result<Vec<u32>, String> {
    let len = r.u32()? as usize;
    let raw = r.take(len * 4)?;
    let mut out = vec![0u32; len];
    bytemuck::cast_slice_mut(&mut out).copy_from_slice(raw);
    Ok(out)
}

fn write_batches(w: &mut BinWriter, batches: &[BspDrawBatch]) {
    w.u32(batches.len() as u32);
    for b in batches {
        w.u32(b.material_idx as u32);
        w.u32(b.first_index);
        w.u32(b.index_count);
        w.opt_u32(b.entity_id);
        w.u32(b.clusters.len() as u32);
        for &c in &b.clusters {
            w.u16(c);
        }
    }
}

fn read_batches(r: &mut BinReader<'_>) -> Result<Vec<BspDrawBatch>, String> {
    let len = r.u32()? as usize;
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        let material_idx = r.u32()? as usize;
        let first_index = r.u32()?;
        let index_count = r.u32()?;
        let entity_id = r.opt_u32()?;
        let clen = r.u32()? as usize;
        let mut clusters = Vec::with_capacity(clen);
        for _ in 0..clen {
            clusters.push(r.u16()?);
        }
        out.push(BspDrawBatch {
            material_idx,
            first_index,
            index_count,
            entity_id,
            clusters,
        });
    }
    Ok(out)
}

fn write_translucent(w: &mut BinWriter, faces: &[BspTranslucentFace]) {
    w.u32(faces.len() as u32);
    for f in faces {
        w.u32(f.material_idx as u32);
        w.vec3(f.center);
        write_u32_vec(w, &f.indices);
        w.opt_string(f.entity_group.as_deref());
        w.opt_u32(f.entity_id);
        w.f32(f.base_alpha);
        w.u32(f.clusters.len() as u32);
        for &c in &f.clusters {
            w.u16(c);
        }
    }
}

fn read_translucent(r: &mut BinReader<'_>) -> Result<Vec<BspTranslucentFace>, String> {
    let len = r.u32()? as usize;
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        let material_idx = r.u32()? as usize;
        let center = r.vec3()?;
        let indices = read_u32_vec(r)?;
        let entity_group = r.opt_string()?;
        let entity_id = r.opt_u32()?;
        let base_alpha = r.f32()?;
        let clen = r.u32()? as usize;
        let mut clusters = Vec::with_capacity(clen);
        for _ in 0..clen {
            clusters.push(r.u16()?);
        }
        out.push(BspTranslucentFace {
            material_idx,
            center,
            indices,
            entity_group,
            entity_id,
            base_alpha,
            clusters,
        });
    }
    Ok(out)
}

fn encode_scene(scene: &BspScene) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.0.extend_from_slice(SCENE_MAGIC);
    w.u32(SRFF_SCHEMA_VERSION);

    for c in scene.sky_clear_color {
        w.f32(c);
    }
    match scene.sky_camera {
        Some(sc) => {
            w.bool(true);
            w.vec3(sc.origin);
            w.f32(sc.scale);
            w.bool(sc.fog_enable);
            w.f32(sc.fog_start);
            w.f32(sc.fog_end);
            for c in sc.fog_color {
                w.f32(c);
            }
        }
        None => w.bool(false),
    }
    match scene.world_fog {
        Some(wf) => {
            w.bool(true);
            w.bool(wf.enable);
            w.f32(wf.start);
            w.f32(wf.end);
            w.f32(wf.max_density);
            for c in wf.color {
                w.f32(c);
            }
        }
        None => w.bool(false),
    }

    // PVS visibility data
    match &scene.vis {
        Some(vis) => {
            w.bool(true);
            let (planes, nodes, leaf_clusters, headnode, num_clusters, words_per_cluster, pvs_bits) =
                vis.raw_parts();
            w.u32(planes.len() as u32);
            for p in planes {
                for v in p {
                    w.f32(*v);
                }
            }
            w.u32(nodes.len() as u32);
            for n in nodes {
                w.u32(n.planenum);
                w.i32(n.children[0]);
                w.i32(n.children[1]);
            }
            w.u32(leaf_clusters.len() as u32);
            for &c in leaf_clusters {
                w.i16(c);
            }
            w.i32(headnode);
            w.u32(num_clusters as u32);
            w.u32(words_per_cluster as u32);
            w.u32(pvs_bits.len() as u32);
            for &word in pvs_bits {
                w.u64(word);
            }
        }
        None => w.bool(false),
    }

    // Material metadata (textures live in textures.bin)
    w.u32(scene.materials.len() as u32);
    for m in &scene.materials {
        w.string(&m.name);
        w.f32(m.surface_friction);
        w.bool(m.is_lightmapped);
        w.bool(m.has_bumplight);
        w.f32(m.alpha);
        w.bool(m.translucent);
        w.bool(m.alpha_test);
        w.f32(m.alpha_test_ref);
        w.bool(m.self_illum);
        w.bool(m.additive);
        w.bool(m.no_cull);
        w.bool(m.is_water);
        for c in m.color_tint {
            w.f32(c);
        }
        w.f32(m.detail_scale);
        w.f32(m.detail_blend_factor);
        w.f32(m.scroll_rate_uv[0]);
        w.f32(m.scroll_rate_uv[1]);
        w.bool(m.no_fog);
    }

    // Lightmap atlas
    w.u32(scene.lightmap_atlas.width);
    w.u32(scene.lightmap_atlas.height);
    for layer in &scene.lightmap_atlas.layers_f16 {
        w.u32(layer.len() as u32);
        w.0.extend_from_slice(bytemuck::cast_slice(layer));
    }

    // World & skybox meshes
    write_vertices(&mut w, &scene.world_vertices);
    write_u32_vec(&mut w, &scene.world_sky_mask_indices);
    write_batches(&mut w, &scene.world_sky_mask_batches);
    write_u32_vec(&mut w, &scene.world_opaque_indices);
    write_batches(&mut w, &scene.world_opaque_batches);
    write_translucent(&mut w, &scene.world_translucent_faces);

    write_vertices(&mut w, &scene.sky_vertices);
    write_u32_vec(&mut w, &scene.sky_opaque_indices);
    write_batches(&mut w, &scene.sky_opaque_batches);
    write_translucent(&mut w, &scene.sky_translucent_faces);

    w.0
}

fn decode_scene(
    data: &[u8],
    mat_textures: Vec<DecodedMaterialTextures>,
    skybox_2d: Option<[BspTextureData; 6]>,
) -> Result<BspScene, String> {
    let mut r = BinReader::new(data);
    if r.take(4)? != SCENE_MAGIC {
        return Err("Invalid scene.bin magic".to_string());
    }
    let _ver = r.u32()?;
    let sky_clear_color = [r.f32()?, r.f32()?, r.f32()?];
    let sky_camera = if r.bool()? {
        Some(SkyCamera {
            origin: r.vec3()?,
            scale: r.f32()?,
            fog_enable: r.bool()?,
            fog_start: r.f32()?,
            fog_end: r.f32()?,
            fog_color: [r.f32()?, r.f32()?, r.f32()?],
        })
    } else {
        None
    };
    let world_fog = if r.bool()? {
        Some(WorldFog {
            enable: r.bool()?,
            start: r.f32()?,
            end: r.f32()?,
            max_density: r.f32()?,
            color: [r.f32()?, r.f32()?, r.f32()?],
        })
    } else {
        None
    };

    let vis = if r.bool()? {
        let plen = r.u32()? as usize;
        let mut planes = Vec::with_capacity(plen);
        for _ in 0..plen {
            planes.push([r.f32()?, r.f32()?, r.f32()?, r.f32()?]);
        }
        let nlen = r.u32()? as usize;
        let mut nodes = Vec::with_capacity(nlen);
        for _ in 0..nlen {
            nodes.push(BspVisNode {
                planenum: r.u32()?,
                children: [r.i32()?, r.i32()?],
            });
        }
        let llen = r.u32()? as usize;
        let mut leaf_clusters = Vec::with_capacity(llen);
        for _ in 0..llen {
            leaf_clusters.push(r.i16()?);
        }
        let headnode = r.i32()?;
        let num_clusters = r.u32()? as usize;
        let words_per_cluster = r.u32()? as usize;
        let wlen = r.u32()? as usize;
        let mut pvs_bits = Vec::with_capacity(wlen);
        for _ in 0..wlen {
            pvs_bits.push(r.u64()?);
        }
        Some(BspVisData::from_raw_parts(
            planes,
            nodes,
            leaf_clusters,
            headnode,
            num_clusters,
            words_per_cluster,
            pvs_bits,
        ))
    } else {
        None
    };

    let mlen = r.u32()? as usize;
    if mlen != mat_textures.len() {
        return Err(format!(
            "Material count mismatch between scene.bin ({mlen}) and textures.bin ({})",
            mat_textures.len()
        ));
    }
    let mut materials = Vec::with_capacity(mlen);
    for tex in mat_textures {
        materials.push(BspMaterial {
            name: r.string()?,
            surface_friction: r.f32()?,
            base_texture: tex.base,
            base_texture2: tex.base2,
            detail_texture: tex.detail,
            normal_texture: tex.normal,
            is_lightmapped: r.bool()?,
            has_bumplight: r.bool()?,
            alpha: r.f32()?,
            translucent: r.bool()?,
            alpha_test: r.bool()?,
            alpha_test_ref: r.f32()?,
            self_illum: r.bool()?,
            additive: r.bool()?,
            no_cull: r.bool()?,
            is_water: r.bool()?,
            color_tint: [r.f32()?, r.f32()?, r.f32()?],
            detail_scale: r.f32()?,
            detail_blend_factor: r.f32()?,
            scroll_rate_uv: [r.f32()?, r.f32()?],
            no_fog: r.bool()?,
        });
    }

    let lm_w = r.u32()?;
    let lm_h = r.u32()?;
    let mut layers_f16: [Vec<u16>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for layer in &mut layers_f16 {
        let len = r.u32()? as usize;
        let raw = r.take(len * 2)?;
        let mut out = vec![0u16; len];
        bytemuck::cast_slice_mut(&mut out).copy_from_slice(raw);
        *layer = out;
    }
    let lightmap_atlas = BspLightmapAtlas {
        width: lm_w,
        height: lm_h,
        layers_f16,
    };

    let world_vertices = read_vertices(&mut r)?;
    let world_sky_mask_indices = read_u32_vec(&mut r)?;
    let world_sky_mask_batches = read_batches(&mut r)?;
    let world_opaque_indices = read_u32_vec(&mut r)?;
    let world_opaque_batches = read_batches(&mut r)?;
    let world_translucent_faces = read_translucent(&mut r)?;

    let sky_vertices = read_vertices(&mut r)?;
    let sky_opaque_indices = read_u32_vec(&mut r)?;
    let sky_opaque_batches = read_batches(&mut r)?;
    let sky_translucent_faces = read_translucent(&mut r)?;

    Ok(BspScene {
        sky_clear_color,
        skybox_2d,
        sky_camera,
        world_fog,
        vis,
        materials,
        lightmap_atlas,
        world_vertices,
        world_sky_mask_indices,
        world_sky_mask_batches,
        world_opaque_indices,
        world_opaque_batches,
        world_translucent_faces,
        sky_vertices,
        sky_opaque_indices,
        sky_opaque_batches,
        sky_translucent_faces,
        secret_music_mp3: None,
    })
}

fn write_brushes(w: &mut BinWriter, brushes: &[SolidBrush]) {
    w.u32(brushes.len() as u32);
    for b in brushes {
        w.vec3(b.bounds.min);
        w.vec3(b.bounds.max);
        w.u32(b.planes.len() as u32);
        for p in &b.planes {
            w.vec3(p.normal);
            w.f32(p.dist);
            w.f32(p.surface_friction);
        }
    }
}

fn read_brushes(r: &mut BinReader<'_>) -> Result<Vec<SolidBrush>, String> {
    let len = r.u32()? as usize;
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        let min = r.vec3()?;
        let max = r.vec3()?;
        let plen = r.u32()? as usize;
        let mut planes = Vec::with_capacity(plen);
        for _ in 0..plen {
            let normal = r.vec3()?;
            let dist = r.f32()?;
            let surface_friction = r.f32()?;
            planes.push(Plane {
                normal,
                dist,
                surface_friction,
            });
        }
        out.push(SolidBrush {
            planes,
            bounds: Aabb::new(min, max),
        });
    }
    Ok(out)
}

fn encode_collision(
    solid_brushes: &[SolidBrush],
    disp_triangles: &[CollisionTri],
    water_volumes: &[SolidBrush],
) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.0.extend_from_slice(COLLISION_MAGIC);
    w.u32(SRFF_SCHEMA_VERSION);
    write_brushes(&mut w, solid_brushes);
    w.u32(disp_triangles.len() as u32);
    for t in disp_triangles {
        w.vec3(t.v0);
        w.vec3(t.v1);
        w.vec3(t.v2);
        w.vec3(t.normal);
        w.vec3(t.bounds.min);
        w.vec3(t.bounds.max);
        w.f32(t.surface_friction);
    }
    write_brushes(&mut w, water_volumes);
    w.0
}

fn decode_collision(
    data: &[u8],
) -> Result<(Vec<SolidBrush>, Vec<CollisionTri>, Vec<SolidBrush>), String> {
    let mut r = BinReader::new(data);
    if r.take(4)? != COLLISION_MAGIC {
        return Err("Invalid collision.bin magic".to_string());
    }
    let _ver = r.u32()?;
    let solid_brushes = read_brushes(&mut r)?;
    let tlen = r.u32()? as usize;
    let mut disp_triangles = Vec::with_capacity(tlen);
    for _ in 0..tlen {
        let v0 = r.vec3()?;
        let v1 = r.vec3()?;
        let v2 = r.vec3()?;
        let normal = r.vec3()?;
        let min = r.vec3()?;
        let max = r.vec3()?;
        let surface_friction = r.f32()?;
        disp_triangles.push(CollisionTri {
            v0,
            v1,
            v2,
            normal,
            bounds: Aabb::new(min, max),
            surface_friction,
        });
    }
    let water_volumes = read_brushes(&mut r)?;
    Ok((solid_brushes, disp_triangles, water_volumes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{GameSession, RunPhase};
    use crate::level::bsp::{translate_bsp_to_srff, TranslateOptions};
    use crate::level::zones::{BonusTrack, ZoneBox, ZoneSource};
    use crate::persistence::RecordsStore;
    use crate::physics::constants::TICK_INTERVAL;
    use crate::physics::{InputCmd, MovementRules, TickRate};

    #[test]
    fn kitsune_translates_to_srff_with_generic_io_stages_and_exact_physics() {
        let bsp_path = Path::new("/home/nshr/Downloads/surfsup_assets/surf_kitsune.bsp");
        let fallback_bsp = Path::new("levels/surf_kitsune.bsp");
        let src = if bsp_path.is_file() {
            bsp_path
        } else if fallback_bsp.is_file() {
            fallback_bsp
        } else {
            return;
        };

        let out_srff = std::env::temp_dir().join("surfsup_test_kitsune.srff");
        let manifest = translate_bsp_to_srff(src, &out_srff, &TranslateOptions::default(), None)
            .expect("translate surf_kitsune.bsp -> .srff");
        assert_eq!(manifest.schema_version, SRFF_SCHEMA_VERSION);
        assert_eq!(manifest.stage_count, 9);

        let peek = peek_srff_manifest(&out_srff).expect("peek_srff_manifest");
        assert_eq!(peek.name, "Surf Kitsune");
        assert_eq!(peek.stage_count, 9);

        let level = load_srff_level(&out_srff).expect("load surf_kitsune.srff");
        let scene = level.bsp_scene.as_ref().expect("scene present");
        assert!(scene.sky_camera.is_some());
        assert!(scene.vis.is_some());
        assert!(level.solid_brushes.len() > 2500);
        assert!(level.audio_assets.contains_key("sound/tronlike/rbowtylenol.mp3"));

        // Verify all 9 stages work generically (progression, retry, fall-reset, finish)
        let mut session = GameSession::with_rules(level, MovementRules::Surf, TickRate::Tick66);
        let mut records = RecordsStore::default();
        let rec_path = Path::new("/dev/null");

        for (idx, dest_name) in [
            "red", "orange", "yellow", "green", "teal", "blue", "purple", "pink", "white",
        ]
        .iter()
        .enumerate()
        {
            let portal = session
                .level
                .triggers
                .iter()
                .find(|z| matches!(&z.kind, ZoneKind::Teleport { target, .. } if target == dest_name))
                .expect("stage portal missing");
            session.player = crate::physics::PlayerState::spawn_at(portal.bounds.center(), 0.0);
            session.step_tick(InputCmd::default(), TICK_INTERVAL, &mut records, rec_path);
            assert_eq!(session.current_stage, Some((idx + 1) as u32));

            // Retry stage returns to that stage's normal destination
            session.player.origin = Vec3::ZERO;
            session.retry_stage();
            let dest = &session.level.teleport_dests[*dest_name];
            assert_eq!(session.player.origin, dest.origin);
            assert_eq!(session.player.yaw, dest.yaw);
        }

        // Verify generic Entity I/O powers Kitsune's secret button (rainbow overlay + teleporter + mp3)
        let btn_bounds = session
            .level
            .triggers
            .iter()
            .find(|z| matches!(z.kind, ZoneKind::ButtonIo { .. }))
            .expect("secret ButtonIo trigger missing")
            .bounds;
        session.player = crate::physics::PlayerState::spawn_at(btn_bounds.center(), 0.0);
        session.step_tick(InputCmd::default(), TICK_INTERVAL, &mut records, rec_path);
        let sounds = session.take_pending_sounds();
        assert!(
            sounds.iter().any(|s| s.contains("rbowtylenol.mp3")),
            "expected generic Entity I/O to trigger secret music, got {sounds:?}"
        );
        let states = session.render_entity_states();
        let kitsune_ent_id = session
            .level
            .dynamic_entities
            .iter()
            .find(|e| e.targetname == "kitsune")
            .expect("kitsune dynamic entity")
            .id;
        assert!(
            states[&kitsune_ent_id].alpha > 0.25,
            "expected generic Entity I/O Alpha 75 on kitsune overlay"
        );

        // Verify finish zone completes the run
        session.phase = RunPhase::Running;
        session.was_in_start_zone = false;
        let finish = session
            .level
            .triggers
            .iter()
            .find(|z| z.kind == ZoneKind::Finish)
            .expect("finish trigger missing")
            .bounds
            .center();
        session.player = crate::physics::PlayerState::spawn_at(finish, 0.0);
        session.step_tick(InputCmd::default(), TICK_INTERVAL, &mut records, rec_path);
        assert_eq!(session.phase, RunPhase::Finished);

        // Verify fast in-place zones.json update (Zone Editor save)
        let mut edited_zones = session.level.zones.clone();
        edited_zones.source = ZoneSource::UserEdited;
        edited_zones.bonuses.push(BonusTrack {
            index: 1,
            name: "Bonus 1".to_string(),
            start_box: ZoneBox {
                min: [0.0, 0.0, 0.0],
                max: [128.0, 128.0, 128.0],
            },
            finish_box: ZoneBox {
                min: [512.0, 0.0, 0.0],
                max: [640.0, 128.0, 128.0],
            },
            respawn_origin: [64.0, 64.0, 8.0],
            respawn_yaw: 0.0,
        });
        update_srff_zones(&out_srff, &edited_zones).expect("update_srff_zones");
        let reloaded = load_srff_level(&out_srff).expect("reload updated .srff");
        assert_eq!(reloaded.zones.source, ZoneSource::UserEdited);
        assert_eq!(reloaded.zones.bonuses.len(), 1);
        assert_eq!(reloaded.manifest.as_ref().unwrap().bonus_count, 1);

        let _ = std::fs::remove_file(&out_srff);
    }

    #[test]
    fn rookie_translates_to_srff_with_vpk_and_procedural_fallback() {
        let rookie_bsp = Path::new("/home/nshr/Downloads/surfsup_assets/surf_rookie.bsp");
        if !rookie_bsp.is_file() {
            return;
        }

        // 1. With local CS:S VPKs mounted -> 1:1 textures, 2D skybox, displacements, cake prop, water, 18 stages!
        let out_vpk = std::env::temp_dir().join("surfsup_test_rookie_vpk.srff");
        let manifest = translate_bsp_to_srff(rookie_bsp, &out_vpk, &TranslateOptions::default(), None)
            .expect("translate surf_rookie.bsp -> .srff");
        assert_eq!(manifest.stage_count, 18);
        if Path::new("/home/nshr/Downloads/Counter-Strike-Source").is_dir() {
            assert!(manifest.provenance.css_mounted);
            assert!(
                manifest.provenance.materials_from_vpk >= 10,
                "expected stock CS:S/HL2 materials from VPK, got {:?}",
                manifest.provenance
            );
            assert_eq!(
                manifest.provenance.materials_procedural, 0,
                "expected 0 missing procedural materials with CS:S VPKs mounted, missing: {:?}",
                manifest.provenance.missing_materials
            );
        }

        let level = load_srff_level(&out_vpk).expect("load surf_rookie.srff");
        let scene = level.bsp_scene.as_ref().expect("scene present");
        assert!(scene.skybox_2d.is_some(), "expected 6-sided 2D skybox sky38");
        assert!(
            level.disp_triangles.len() > 10_000,
            "expected displacement collision triangles from 284 patches, got {}",
            level.disp_triangles.len()
        );
        assert!(
            !level.water_volumes.is_empty(),
            "expected water volumes in surf_rookie"
        );
        assert!(
            scene
                .materials
                .iter()
                .any(|m| m.name.to_ascii_lowercase().contains("cake")),
            "expected StudioMDL prop cake.mdl material baked into world"
        );
        assert_eq!(level.zones.stages.len(), 18);
        assert!(!level.zones.finish_zones.is_empty());

        // Verify Rookie's func_button toggles func_wall_toggle `jail` and plays `hpain6.wav`
        let mut session = GameSession::with_rules(level, MovementRules::Surf, TickRate::Tick66);
        let mut records = RecordsStore::default();
        let jail_id = session
            .level
            .dynamic_entities
            .iter()
            .find(|e| e.targetname == "jail")
            .expect("jail func_wall_toggle entity")
            .id;
        let initial_vis = session.render_entity_states()[&jail_id].visible;
        let btn_center = session
            .level
            .triggers
            .iter()
            .find(|z| matches!(z.kind, ZoneKind::ButtonIo { .. }))
            .expect("rookie func_button")
            .bounds
            .center();
        session.player = crate::physics::PlayerState::spawn_at(btn_center, 0.0);
        for _ in 0..3 {
            session.step_tick(InputCmd::default(), TICK_INTERVAL, &mut records, Path::new("/dev/null"));
        }
        assert_ne!(
            session.render_entity_states()[&jail_id].visible,
            initial_vis,
            "expected jail wall to toggle visibility after pressing rookie button"
        );

        // 2. With CS:S mounting disabled -> procedural texture generator fallback works cleanly!
        let out_proc = std::env::temp_dir().join("surfsup_test_rookie_proc.srff");
        let proc_opts = TranslateOptions {
            disable_css_mount: true,
            ..Default::default()
        };
        let proc_manifest = translate_bsp_to_srff(rookie_bsp, &out_proc, &proc_opts, None)
            .expect("translate surf_rookie with procedural fallback");
        assert!(!proc_manifest.provenance.css_mounted);
        assert!(
            proc_manifest.provenance.materials_procedural >= 10,
            "expected procedural fallback materials when CS:S is unmounted"
        );
        assert!(!proc_manifest.warnings.is_empty());
        let proc_level = load_srff_level(&out_proc).expect("load procedural surf_rookie.srff");
        assert_eq!(proc_level.zones.stages.len(), 18);

        let _ = std::fs::remove_file(&out_vpk);
        let _ = std::fs::remove_file(&out_proc);
    }

    #[test]
    fn great_river_spawn_movement_not_blocked_by_mapwide_hurt_and_beginner2_checkpoints_work() {
        // 1. Regression test for Surf Great River 2015: map-wide StartDisabled nuke trigger_hurt
        //    must not snap the player back to spawn when walking.
        let gr_path = Path::new("levels/surf_greatriver_2015_v1_1.srff");
        if gr_path.is_file() {
            let level = load_srff_level(gr_path).expect("load surf_greatriver_2015_v1_1.srff");
            let spawn_origin = level.spawn.origin;
            let yaw = level.spawn.yaw;
            let mut session = GameSession::with_rules(level, MovementRules::Surf, TickRate::Tick66);
            let mut records = RecordsStore::default();
            for _ in 0..30 {
                session.step_tick(
                    InputCmd {
                        forward_move: 1.0,
                        yaw,
                        ..Default::default()
                    },
                    TICK_INTERVAL,
                    &mut records,
                    Path::new("/dev/null"),
                );
            }
            assert!(
                session.player.origin.distance(spawn_origin) > 40.0,
                "player should move freely from Great River spawn, stayed at {:?} vs {:?}",
                session.player.origin,
                spawn_origin
            );
        }

        // 2. Regression test for Surf Beginner 2: author-prefixed stages (`failman_s1..s7`),
        //    bonuses (`bonus_koga`, `spybonus`, `failman_bonus_frag`), finish (`failman_heaven`),
        //    and tap-R retry returning to the active stage OR last entered teleporter!
        let b2_path = Path::new("levels/surf_beginner2.srff");
        if b2_path.is_file() {
            let level = load_srff_level(b2_path).expect("load surf_beginner2.srff");
            let inferred = crate::level::zones::infer_zones_from_bsp(
                level.spawn,
                &level.teleport_dests,
                &level.triggers,
            );
            assert_eq!(inferred.stages.len(), 7, "expected failman_s1..s7 -> 7 stages");
            assert_eq!(inferred.bonuses.len(), 3, "expected 3 named bonuses");
            assert!(!inferred.finish_zones.is_empty(), "expected heaven finish zone");

            // Test tap-R checkpoint works even BEFORE re-importing (via last_teleport_dest fallback)
            let mut session = GameSession::with_rules(level, MovementRules::Surf, TickRate::Tick66);
            let mut records = RecordsStore::default();
            let s1_portal = session
                .level
                .triggers
                .iter()
                .find(|t| matches!(&t.kind, ZoneKind::Teleport { target, .. } if target == "failman_s1"))
                .expect("failman_s1 portal")
                .bounds
                .center();
            session.player.origin = s1_portal;
            session.step_tick(InputCmd::default(), TICK_INTERVAL, &mut records, Path::new("/dev/null"));
            assert!(session.has_stage_retry());
            session.player.origin = Vec3::ZERO;
            session.retry_stage();
            assert_eq!(
                session.player.origin,
                session.level.teleport_dests["failman_s1"].origin
            );

            // Advance to Stage 2 -> tap-R must retry Stage 2, not spawn!
            let s2_portal = session
                .level
                .triggers
                .iter()
                .find(|t| matches!(&t.kind, ZoneKind::Teleport { target, .. } if target == "failman_s2"))
                .expect("failman_s2 portal")
                .bounds
                .center();
            session.player.origin = s2_portal;
            session.step_tick(InputCmd::default(), TICK_INTERVAL, &mut records, Path::new("/dev/null"));
            session.player.origin = Vec3::ZERO;
            session.retry_stage();
            assert_eq!(
                session.player.origin,
                session.level.teleport_dests["failman_s2"].origin
            );
        }
    }
}
