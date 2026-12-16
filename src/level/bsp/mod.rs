pub mod lightmap;
pub mod studio_mdl;
pub mod vmt;
pub mod vtf;
pub mod zip;

use self::lightmap::{BspLightmapAtlas, LightmapAtlasBuilder, LightmapRect};
use self::studio_mdl::{load_studio_model, source_angle_matrix, LoadedStudioModel};
use self::vmt::load_vmt;
use self::vtf::{solid_texture, synthesize_procedural_material, DecodedTexture};
use self::zip::{normalize_pak_path, PakZip};
use crate::level::asset_resolver::{AssetProvenance, AssetSource, LayeredAssets};
use crate::level::srff::{aabb_to_brush, append_zone_triggers, SrffManifest, SRFF_SCHEMA_VERSION};
use crate::level::vpk::SourceMount;
use crate::level::zones::{infer_zones_from_bsp, lookup_community_zones};
use crate::level::{
    Aabb, ActivatorFilter, CollisionTri, DynamicEntity, DynamicEntityKind, EntityAction,
    EntityEvent, EntityOutput, Level, Plane, SolidBrush, SpawnPoint, TeleportDest, TriggerZone,
    ZoneKind,
};
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use std::collections::{HashMap, HashSet};
use std::path::Path;

const VBSP_IDENT: &[u8; 4] = b"VBSP";

const LUMP_ENTITIES: usize = 0;
const LUMP_PLANES: usize = 1;
const LUMP_TEXDATA: usize = 2;
const LUMP_VERTEXES: usize = 3;
const LUMP_VISIBILITY: usize = 4;
const LUMP_NODES: usize = 5;
const LUMP_TEXINFO: usize = 6;
const LUMP_FACES: usize = 7;
const LUMP_LIGHTING: usize = 8;
const LUMP_LEAFS: usize = 10;
const LUMP_EDGES: usize = 12;
const LUMP_SURFEDGES: usize = 13;
const LUMP_MODELS: usize = 14;
const LUMP_LEAFFACES: usize = 16;
const LUMP_LEAFBRUSHES: usize = 17;
const LUMP_BRUSHES: usize = 18;
const LUMP_BRUSHSIDES: usize = 19;
const LUMP_DISPINFO: usize = 26;
const LUMP_VERTNORMALS: usize = 30;
const LUMP_VERTNORMALINDICES: usize = 31;
const LUMP_DISP_VERTS: usize = 33;
const LUMP_GAME_LUMP: usize = 35;
const LUMP_PAKFILE: usize = 40;
const LUMP_TEXDATA_STRING_DATA: usize = 43;
const LUMP_TEXDATA_STRING_TABLE: usize = 44;
const LUMP_LIGHTING_HDR: usize = 53;
const LUMP_FACES_HDR: usize = 58;

// Source Engine SURF_* flags
const SURF_SKY2D: i32 = 0x0002;
const SURF_SKY: i32 = 0x0004;
const SURF_NODRAW: i32 = 0x0080;
const SURF_HINT: i32 = 0x0100;
const SURF_SKIP: i32 = 0x0200;
const SURF_TRANS: i32 = 0x0010;
const SURF_BUMPLIGHT: i32 = 0x0800;

// Source Engine CONTENTS_* bits
const CONTENTS_SOLID: i32 = 0x0000_0001;
const CONTENTS_WINDOW: i32 = 0x0000_0002;
const CONTENTS_GRATE: i32 = 0x0000_0008;
const CONTENTS_WATER: i32 = 0x0000_0020;
const CONTENTS_MOVEABLE: i32 = 0x0000_4000;
const CONTENTS_PLAYERCLIP: i32 = 0x0001_0000;
const MASK_PLAYERSOLID: i32 =
    CONTENTS_SOLID | CONTENTS_WINDOW | CONTENTS_GRATE | CONTENTS_MOVEABLE | CONTENTS_PLAYERCLIP;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct BspVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub tangent: [f32; 4],
    pub uv: [f32; 2],
    pub lm_uv: [f32; 2],
    /// `.rgb` = vertex lighting/tint (used by `.mdl` props; `[1,1,1]` for brushes),
    /// `.a` = `WorldVertexTransition` blend factor (`0..1`) for displacement surfaces.
    pub color_blend: [f32; 4],
}

#[derive(Debug, Clone)]
pub struct BspTextureData {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub srgb: bool,
}

#[derive(Debug, Clone)]
pub struct BspMaterial {
    pub surface_friction: f32,
    pub name: String,
    pub base_texture: BspTextureData,
    pub base_texture2: Option<BspTextureData>,
    pub detail_texture: Option<BspTextureData>,
    pub normal_texture: Option<BspTextureData>,
    pub is_lightmapped: bool,
    pub has_bumplight: bool,
    pub alpha: f32,
    pub translucent: bool,
    pub alpha_test: bool,
    pub alpha_test_ref: f32,
    pub self_illum: bool,
    pub additive: bool,
    pub no_cull: bool,
    pub is_water: bool,
    pub color_tint: [f32; 3],
    pub detail_scale: f32,
    pub detail_blend_factor: f32,
    pub scroll_rate_uv: [f32; 2],
    pub no_fog: bool,
}

#[derive(Debug, Clone)]
pub struct BspDrawBatch {
    pub material_idx: usize,
    pub first_index: u32,
    pub index_count: u32,
    /// Optional owning dynamic entity id (for `func_wall_toggle`, `func_door`, etc.).
    pub entity_id: Option<u32>,
    /// PVS clusters that contain faces in this batch. Empty means always visible.
    pub clusters: Vec<u16>,
}

#[derive(Debug, Clone)]
pub struct BspTranslucentFace {
    pub material_idx: usize,
    pub center: Vec3,
    pub indices: Vec<u32>,
    pub entity_group: Option<String>,
    pub entity_id: Option<u32>,
    pub base_alpha: f32,
    /// PVS clusters that contain this face. Empty means always visible.
    pub clusters: Vec<u16>,
}

#[derive(Debug, Clone, Copy)]
pub struct BspVisNode {
    pub planenum: u32,
    pub children: [i32; 2],
}

/// Decompressed Source Engine BSP visibility tree + PVS bitset (`LUMP_VISIBILITY`).
#[derive(Debug, Clone)]
pub struct BspVisData {
    planes: Vec<[f32; 4]>,
    nodes: Vec<BspVisNode>,
    leaf_clusters: Vec<i16>,
    headnode: i32,
    num_clusters: usize,
    words_per_cluster: usize,
    pvs_bits: Vec<u64>,
}

impl BspVisData {
    pub fn raw_parts(
        &self,
    ) -> (
        &[[f32; 4]],
        &[BspVisNode],
        &[i16],
        i32,
        usize,
        usize,
        &[u64],
    ) {
        (
            &self.planes,
            &self.nodes,
            &self.leaf_clusters,
            self.headnode,
            self.num_clusters,
            self.words_per_cluster,
            &self.pvs_bits,
        )
    }

    pub fn from_raw_parts(
        planes: Vec<[f32; 4]>,
        nodes: Vec<BspVisNode>,
        leaf_clusters: Vec<i16>,
        headnode: i32,
        num_clusters: usize,
        words_per_cluster: usize,
        pvs_bits: Vec<u64>,
    ) -> Self {
        Self {
            planes,
            nodes,
            leaf_clusters,
            headnode,
            num_clusters,
            words_per_cluster,
            pvs_bits,
        }
    }

    pub fn num_clusters(&self) -> usize {
        self.num_clusters
    }

    /// Finds the PVS cluster index containing `pos`, or `None` if outside the world / in a solid leaf.
    pub fn cluster_at(&self, pos: Vec3) -> Option<usize> {
        let mut idx = self.headnode;
        for _ in 0..4096 {
            if idx < 0 {
                let leaf_idx = (-(idx + 1)) as usize;
                let cluster = *self.leaf_clusters.get(leaf_idx)?;
                if cluster >= 0 && (cluster as usize) < self.num_clusters {
                    return Some(cluster as usize);
                }
                return None;
            }
            let n = self.nodes.get(idx as usize)?;
            let pl = self.planes.get(n.planenum as usize)?;
            let d = pos.x * pl[0] + pos.y * pl[1] + pos.z * pl[2] - pl[3];
            idx = if d >= 0.0 {
                n.children[0]
            } else {
                n.children[1]
            };
        }
        None
    }

    #[inline]
    pub fn is_cluster_visible(&self, from_cluster: usize, target_cluster: usize) -> bool {
        if from_cluster >= self.num_clusters || target_cluster >= self.num_clusters {
            return true;
        }
        let word = self.pvs_bits[from_cluster * self.words_per_cluster + (target_cluster >> 6)];
        (word & (1u64 << (target_cluster & 63))) != 0
    }

    #[inline]
    pub fn is_any_cluster_visible(&self, from_cluster: Option<usize>, clusters: &[u16]) -> bool {
        let Some(from) = from_cluster else {
            return true;
        };
        if clusters.is_empty() {
            return true;
        }
        clusters
            .iter()
            .any(|&c| self.is_cluster_visible(from, c as usize))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SkyCamera {
    pub origin: Vec3,
    pub scale: f32,
    pub fog_enable: bool,
    pub fog_start: f32,
    pub fog_end: f32,
    pub fog_color: [f32; 3],
}

#[derive(Debug, Clone, Copy)]
pub struct WorldFog {
    pub enable: bool,
    pub start: f32,
    pub end: f32,
    pub max_density: f32,
    pub color: [f32; 3],
}

#[derive(Debug, Clone)]
pub struct BspScene {
    pub sky_clear_color: [f32; 3],
    /// Optional 6-face 2D skybox (`[bk, dn, ft, lf, rt, up]`).
    pub skybox_2d: Option<[BspTextureData; 6]>,
    pub sky_camera: Option<SkyCamera>,
    pub world_fog: Option<WorldFog>,
    pub vis: Option<BspVisData>,
    pub materials: Vec<BspMaterial>,
    pub lightmap_atlas: BspLightmapAtlas,
    pub world_vertices: Vec<BspVertex>,
    pub world_sky_mask_indices: Vec<u32>,
    pub world_sky_mask_batches: Vec<BspDrawBatch>,
    pub world_opaque_indices: Vec<u32>,
    pub world_opaque_batches: Vec<BspDrawBatch>,
    pub world_translucent_faces: Vec<BspTranslucentFace>,
    pub sky_vertices: Vec<BspVertex>,
    pub sky_opaque_indices: Vec<u32>,
    pub sky_opaque_batches: Vec<BspDrawBatch>,
    pub sky_translucent_faces: Vec<BspTranslucentFace>,
    pub secret_music_mp3: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Copy)]
struct LumpDir {
    ofs: usize,
    len: usize,
}

#[derive(Debug, Clone, Copy)]
struct RawTexData {
    reflectivity: [f32; 3],
    name_id: usize,
    width: i32,
    height: i32,
}

#[derive(Debug, Clone, Copy)]
struct RawTexInfo {
    tex_s: [f32; 4],
    tex_t: [f32; 4],
    lm_s: [f32; 4],
    lm_t: [f32; 4],
    flags: i32,
    texdata: i32,
}

#[derive(Debug, Clone, Copy)]
struct RawFace {
    planenum: u16,
    firstedge: i32,
    numedges: i16,
    texinfo: i16,
    dispinfo: i16,
    lightofs: i32,
    lm_mins: [i32; 2],
    lm_size: [i32; 2],
}

#[derive(Debug, Clone, Copy)]
struct RawDispInfo {
    start_pos: Vec3,
    disp_vert_start: i32,
    power: i32,
    contents: i32,
    map_face: u16,
}

#[derive(Debug, Clone, Copy)]
struct RawDispVert {
    vec: Vec3,
    dist: f32,
    alpha: f32,
}

#[derive(Debug, Clone, Copy)]
struct RawNode {
    planenum: i32,
    children: [i32; 2],
}

#[derive(Debug, Clone, Copy)]
struct RawLeaf {
    cluster: i16,
    area: u16,
    first_leaf_face: u16,
    num_leaf_faces: u16,
    first_leaf_brush: u16,
    num_leaf_brushes: u16,
}

#[derive(Debug, Clone, Copy)]
struct RawModel {
    mins: Vec3,
    maxs: Vec3,
    headnode: i32,
    firstface: i32,
    numfaces: i32,
}

#[derive(Debug, Clone, Copy)]
struct RawBrush {
    firstside: i32,
    numsides: i32,
    contents: i32,
}

#[derive(Debug, Clone, Copy)]
struct RawBrushSide {
    surface_friction: f32,
    planenum: u16,
}

#[derive(Debug, Clone)]
struct BspEntity {
    pairs: Vec<(String, String)>,
}

impl BspEntity {
    fn get(&self, key: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }

    fn get_all(&self, key: &str) -> Vec<&str> {
        self.pairs
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
            .collect()
    }

    fn classname(&self) -> &str {
        self.get("classname").unwrap_or("")
    }
}

/// Optional translation overrides (used by the GameBanana importer).
#[derive(Debug, Clone, Default)]
pub struct TranslateOptions<'a> {
    pub css_path: Option<&'a Path>,
    pub loose_files: Option<&'a HashMap<String, Vec<u8>>>,
    pub override_name: Option<String>,
    pub override_author: Option<String>,
    pub override_description: Option<String>,
    pub override_tier: Option<u8>,
    pub override_platinum_secs: Option<f64>,
    pub source_url: Option<String>,
    pub disable_css_mount: bool,
}

pub fn load_bsp_level(path: &Path) -> Result<Level, String> {
    load_bsp_level_with_css(path, None)
}

pub fn load_bsp_level_with_css(path: &Path, css_path: Option<&Path>) -> Result<Level, String> {
    let data = std::fs::read(path)
        .map_err(|e| format!("Failed to read BSP file {}: {e}", path.display()))?;
    let opts = TranslateOptions {
        css_path,
        ..Default::default()
    };
    parse_bsp_bytes_with_options(path, &data, &opts)
}

pub fn peek_bsp_metadata(path: &Path) -> Option<(String, String, String)> {
    let id = path.file_stem()?.to_str()?;
    if id.eq_ignore_ascii_case("surf_kitsune") {
        return Some((
            "Surf Kitsune".to_string(),
            "Arblarg".to_string(),
            "9-stage neon Tron surf classic (1:1 Source VBSP port with lightmaps, glass grids, 3D skybox & secret)".to_string(),
        ));
    }
    if id.eq_ignore_ascii_case("surf_rookie") {
        return Some((
            "Surf Rookie".to_string(),
            "Kiiru".to_string(),
            "18-stage classic CS:S beginner surf course with displacements, water & skybox"
                .to_string(),
        ));
    }
    Some((
        crate::level::prettify_level_id(id),
        "Source BSP".to_string(),
        "Imported Source Engine VBSP course".to_string(),
    ))
}

pub fn parse_bsp_bytes(path: &Path, data: &[u8]) -> Result<Level, String> {
    parse_bsp_bytes_with_options(path, data, &TranslateOptions::default())
}

pub fn parse_bsp_bytes_with_options(
    path: &Path,
    data: &[u8],
    opts: &TranslateOptions<'_>,
) -> Result<Level, String> {
    if data.len() < 8 + 64 * 16 || &data[0..4] != VBSP_IDENT {
        return Err(format!("Not a valid Source VBSP file: {}", path.display()));
    }
    let version = read_i32(data, 4);
    if !(19..=21).contains(&version) {
        return Err(format!("Unsupported Source VBSP version {version}"));
    }

    let mut lumps = [LumpDir { ofs: 0, len: 0 }; 64];
    for (i, lump) in lumps.iter_mut().enumerate() {
        let base = 8 + i * 16;
        let ofs = read_i32(data, base) as usize;
        let len = read_i32(data, base + 4) as usize;
        if ofs.saturating_add(len) > data.len() {
            return Err(format!("BSP lump {i} out of bounds"));
        }
        *lump = LumpDir { ofs, len };
    }

    let lump_slice = |idx: usize| -> &[u8] {
        let l = lumps[idx];
        &data[l.ofs..l.ofs + l.len]
    };

    // 1. Parse ENTITIES
    let ent_bytes = lump_slice(LUMP_ENTITIES);
    let ent_end = ent_bytes
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(ent_bytes.len());
    let entities = parse_entities(&String::from_utf8_lossy(&ent_bytes[..ent_end]));

    // 2. Parse PLANES
    let planes_raw = lump_slice(LUMP_PLANES);
    let mut planes = Vec::with_capacity(planes_raw.len() / 20);
    for chunk in planes_raw.chunks_exact(20) {
        let normal = Vec3::new(
            read_f32(chunk, 0),
            read_f32(chunk, 4),
            read_f32(chunk, 8),
        );
        let dist = read_f32(chunk, 12);
        planes.push(Plane::new(normal, dist));
    }

    // 3. Parse VERTEXES, EDGES, SURFEDGES
    let verts_raw = lump_slice(LUMP_VERTEXES);
    let mut verts = Vec::with_capacity(verts_raw.len() / 12);
    for chunk in verts_raw.chunks_exact(12) {
        verts.push(Vec3::new(
            read_f32(chunk, 0),
            read_f32(chunk, 4),
            read_f32(chunk, 8),
        ));
    }

    let edges_raw = lump_slice(LUMP_EDGES);
    let mut edges = Vec::with_capacity(edges_raw.len() / 4);
    for chunk in edges_raw.chunks_exact(4) {
        edges.push([read_u16(chunk, 0), read_u16(chunk, 2)]);
    }

    let se_raw = lump_slice(LUMP_SURFEDGES);
    let mut surfedges = Vec::with_capacity(se_raw.len() / 4);
    for chunk in se_raw.chunks_exact(4) {
        surfedges.push(read_i32(chunk, 0));
    }

    // Optional VERTNORMALS / VERTNORMALINDICES
    let vn_raw = lump_slice(LUMP_VERTNORMALS);
    let mut vert_normals = Vec::with_capacity(vn_raw.len() / 12);
    for chunk in vn_raw.chunks_exact(12) {
        vert_normals.push(Vec3::new(
            read_f32(chunk, 0),
            read_f32(chunk, 4),
            read_f32(chunk, 8),
        ));
    }
    let vni_raw = lump_slice(LUMP_VERTNORMALINDICES);
    let mut vert_normal_indices = Vec::with_capacity(vni_raw.len() / 2);
    for chunk in vni_raw.chunks_exact(2) {
        vert_normal_indices.push(read_u16(chunk, 0));
    }

    // 4. Parse TEXDATA_STRING_TABLE / DATA, TEXDATA, TEXINFO
    let str_data = lump_slice(LUMP_TEXDATA_STRING_DATA);
    let str_table = lump_slice(LUMP_TEXDATA_STRING_TABLE);
    let mut tex_strings = Vec::with_capacity(str_table.len() / 4);
    for chunk in str_table.chunks_exact(4) {
        let ofs = read_i32(chunk, 0) as usize;
        if ofs < str_data.len() {
            let end = str_data[ofs..]
                .iter()
                .position(|&b| b == 0)
                .map(|p| ofs + p)
                .unwrap_or(str_data.len());
            tex_strings.push(String::from_utf8_lossy(&str_data[ofs..end]).into_owned());
        } else {
            tex_strings.push(String::new());
        }
    }

    let td_raw = lump_slice(LUMP_TEXDATA);
    let mut texdatas = Vec::with_capacity(td_raw.len() / 32);
    for chunk in td_raw.chunks_exact(32) {
        texdatas.push(RawTexData {
            reflectivity: [read_f32(chunk, 0), read_f32(chunk, 4), read_f32(chunk, 8)],
            name_id: read_i32(chunk, 12).max(0) as usize,
            width: read_i32(chunk, 16),
            height: read_i32(chunk, 20),
        });
    }

    let ti_raw = lump_slice(LUMP_TEXINFO);
    let mut texinfos = Vec::with_capacity(ti_raw.len() / 72);
    for chunk in ti_raw.chunks_exact(72) {
        texinfos.push(RawTexInfo {
            tex_s: [
                read_f32(chunk, 0),
                read_f32(chunk, 4),
                read_f32(chunk, 8),
                read_f32(chunk, 12),
            ],
            tex_t: [
                read_f32(chunk, 16),
                read_f32(chunk, 20),
                read_f32(chunk, 24),
                read_f32(chunk, 28),
            ],
            lm_s: [
                read_f32(chunk, 32),
                read_f32(chunk, 36),
                read_f32(chunk, 40),
                read_f32(chunk, 44),
            ],
            lm_t: [
                read_f32(chunk, 48),
                read_f32(chunk, 52),
                read_f32(chunk, 56),
                read_f32(chunk, 60),
            ],
            flags: read_i32(chunk, 64),
            texdata: read_i32(chunk, 68),
        });
    }

    // 5. Parse FACES (prefer HDR if present along with LIGHTING_HDR)
    let use_hdr = lumps[LUMP_FACES_HDR].len > 0 && lumps[LUMP_LIGHTING_HDR].len > 0;
    let faces_raw = if use_hdr {
        lump_slice(LUMP_FACES_HDR)
    } else {
        lump_slice(LUMP_FACES)
    };
    let lighting_lump = if use_hdr {
        lump_slice(LUMP_LIGHTING_HDR)
    } else {
        lump_slice(LUMP_LIGHTING)
    };
    let mut faces = Vec::with_capacity(faces_raw.len() / 56);
    for chunk in faces_raw.chunks_exact(56) {
        faces.push(RawFace {
            planenum: read_u16(chunk, 0),
            firstedge: read_i32(chunk, 4),
            numedges: read_i16(chunk, 8),
            texinfo: read_i16(chunk, 10),
            dispinfo: read_i16(chunk, 12),
            lightofs: read_i32(chunk, 20),
            lm_mins: [read_i32(chunk, 28), read_i32(chunk, 32)],
            lm_size: [read_i32(chunk, 36), read_i32(chunk, 40)],
        });
    }

    // Parse DISPINFOS & DISP_VERTS
    let dispinfo_raw = lump_slice(LUMP_DISPINFO);
    let mut dispinfos = Vec::with_capacity(dispinfo_raw.len() / 176);
    for chunk in dispinfo_raw.chunks_exact(176) {
        dispinfos.push(RawDispInfo {
            start_pos: Vec3::new(read_f32(chunk, 0), read_f32(chunk, 4), read_f32(chunk, 8)),
            disp_vert_start: read_i32(chunk, 12),
            power: read_i32(chunk, 20),
            contents: read_i32(chunk, 32),
            map_face: read_u16(chunk, 36),
        });
    }
    let dispverts_raw = lump_slice(LUMP_DISP_VERTS);
    let mut dispverts = Vec::with_capacity(dispverts_raw.len() / 20);
    for chunk in dispverts_raw.chunks_exact(20) {
        dispverts.push(RawDispVert {
            vec: Vec3::new(read_f32(chunk, 0), read_f32(chunk, 4), read_f32(chunk, 8)),
            dist: read_f32(chunk, 12),
            alpha: read_f32(chunk, 16),
        });
    }

    // Precompute starting vertnormal index per face
    let mut face_vni_offsets = Vec::with_capacity(faces.len());
    let mut vni_cursor = 0usize;
    for f in &faces {
        face_vni_offsets.push(vni_cursor);
        vni_cursor = vni_cursor.saturating_add(f.numedges.max(0) as usize);
    }

    // 6. Parse NODES, LEAFS, LEAFFACES, LEAFBRUSHES, MODELS, BRUSHES, BRUSHSIDES
    let nodes_raw = lump_slice(LUMP_NODES);
    let mut nodes = Vec::with_capacity(nodes_raw.len() / 32);
    for chunk in nodes_raw.chunks_exact(32) {
        nodes.push(RawNode {
            planenum: read_i32(chunk, 0),
            children: [read_i32(chunk, 4), read_i32(chunk, 8)],
        });
    }

    let leafs_raw = lump_slice(LUMP_LEAFS);
    let leaf_stride = if version == 19 { 56 } else { 32 };
    let mut leafs = Vec::with_capacity(leafs_raw.len() / leaf_stride);
    for chunk in leafs_raw.chunks_exact(leaf_stride) {
        let cluster = read_i16(chunk, 4);
        let area_flags = read_i16(chunk, 6) as u16;
        leafs.push(RawLeaf {
            cluster,
            area: area_flags & 0x01ff,
            first_leaf_face: read_u16(chunk, 20),
            num_leaf_faces: read_u16(chunk, 22),
            first_leaf_brush: read_u16(chunk, 24),
            num_leaf_brushes: read_u16(chunk, 26),
        });
    }

    let lf_raw = lump_slice(LUMP_LEAFFACES);
    let mut leaffaces = Vec::with_capacity(lf_raw.len() / 2);
    for chunk in lf_raw.chunks_exact(2) {
        leaffaces.push(read_u16(chunk, 0));
    }

    let lb_raw = lump_slice(LUMP_LEAFBRUSHES);
    let mut leafbrushes = Vec::with_capacity(lb_raw.len() / 2);
    for chunk in lb_raw.chunks_exact(2) {
        leafbrushes.push(read_u16(chunk, 0));
    }

    let models_raw = lump_slice(LUMP_MODELS);
    let mut models = Vec::with_capacity(models_raw.len() / 48);
    for chunk in models_raw.chunks_exact(48) {
        models.push(RawModel {
            mins: Vec3::new(read_f32(chunk, 0), read_f32(chunk, 4), read_f32(chunk, 8)),
            maxs: Vec3::new(read_f32(chunk, 12), read_f32(chunk, 16), read_f32(chunk, 20)),
            headnode: read_i32(chunk, 36),
            firstface: read_i32(chunk, 40),
            numfaces: read_i32(chunk, 44),
        });
    }

    let brushes_raw = lump_slice(LUMP_BRUSHES);
    let mut raw_brushes = Vec::with_capacity(brushes_raw.len() / 12);
    for chunk in brushes_raw.chunks_exact(12) {
        raw_brushes.push(RawBrush {
            firstside: read_i32(chunk, 0),
            numsides: read_i32(chunk, 4),
            contents: read_i32(chunk, 8),
        });
    }

    // 7. Mount layered assets: loose files -> embedded PAKFILE -> local CS:S/HL2 VPKs -> procedural fallback
    let pak = PakZip::parse(lump_slice(LUMP_PAKFILE))?;
    let empty_loose = HashMap::new();
    let loose = opts.loose_files.unwrap_or(&empty_loose);
    let css_mount = if opts.disable_css_mount {
        SourceMount::default()
    } else {
        SourceMount::discover(opts.css_path)
    };
    let assets = LayeredAssets::new(loose, &pak, css_mount.is_mounted().then_some(&css_mount));

    let mut provenance = AssetProvenance {
        css_mounted: assets.css_mounted(),
        ..Default::default()
    };

    // 8. Build material table (one BspMaterial per TEXDATA entry)
    let mut materials = Vec::with_capacity(texdatas.len());
    for td in &texdatas {
        let mat_name = tex_strings.get(td.name_id).cloned().unwrap_or_default();
        let mat = build_material(&assets, &mat_name, td.reflectivity, &mut provenance);
        materials.push(mat);
    }

    let bs_raw = lump_slice(LUMP_BRUSHSIDES);
    let mut raw_brushsides = Vec::with_capacity(bs_raw.len() / 8);
    for chunk in bs_raw.chunks_exact(8) {
        let surface_friction = texinfos
            .get(read_i16(chunk, 2) as usize)
            .and_then(|ti| materials.get(ti.texdata as usize))
            .map_or(1.0, |mat| mat.surface_friction);
        raw_brushsides.push(RawBrushSide {
            planenum: read_u16(chunk, 0),
            surface_friction,
        });
    }

    // Determine which materials actually have SURF_BUMPLIGHT faces
    for ti in &texinfos {
        if (ti.flags & SURF_BUMPLIGHT) != 0 {
            if let Some(m) = materials.get_mut(ti.texdata as usize) {
                m.has_bumplight = true;
            }
        }
    }

    // 9. Identify 3D skybox camera, world fog, and light_environment sun direction
    let mut sky_camera = None;
    let mut sky_area: Option<u16> = None;
    let mut world_fog = None;
    let mut sun_dir = Vec3::new(0.4, 0.3, 0.85).normalize();

    for ent in &entities {
        let cn = ent.classname();
        if cn.eq_ignore_ascii_case("sky_camera") && sky_camera.is_none() {
            let origin = parse_vec3(ent.get("origin").unwrap_or("0 0 0"));
            let scale = ent
                .get("scale")
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(16.0)
                .max(1.0);
            let fog_enable = ent.get("fogenable").unwrap_or("0").trim() == "1";
            let fog_start = ent
                .get("fogstart")
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(1.0);
            let fog_end = ent
                .get("fogend")
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(9216.0);
            let fog_color = parse_color_255(ent.get("fogcolor").unwrap_or("0 0 0"));
            sky_camera = Some(SkyCamera {
                origin,
                scale,
                fog_enable,
                fog_start,
                fog_end,
                fog_color,
            });
            if !models.is_empty() {
                if let Some(leaf_idx) = find_leaf(&nodes, &planes, models[0].headnode, origin) {
                    if let Some(lf) = leafs.get(leaf_idx) {
                        sky_area = Some(lf.area);
                    }
                }
            }
        } else if cn.eq_ignore_ascii_case("env_fog_controller") && world_fog.is_none() {
            let enable = ent.get("fogenable").unwrap_or("0").trim() == "1";
            let start = ent
                .get("fogstart")
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(500.0);
            let end = ent
                .get("fogend")
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(10000.0);
            let max_density = ent
                .get("fogmaxdensity")
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(1.0)
                .clamp(0.0, 1.0);
            let color = parse_color_255(ent.get("fogcolor").unwrap_or("255 255 255"));
            world_fog = Some(WorldFog {
                enable,
                start,
                end,
                max_density,
                color,
            });
        } else if cn.eq_ignore_ascii_case("light_environment") {
            let pitch = ent
                .get("pitch")
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(-60.0);
            let (_, yaw, _) = parse_angles(ent.get("angles").unwrap_or("0 0 0"));
            let (fwd, _, _) = crate::physics::angle_vectors(yaw, pitch);
            sun_dir = (-fwd).normalize_or_zero();
        }
    }

    // Partition world model (*0) faces into 3D skybox faces vs main world faces,
    // and map each world face to its owning PVS cluster(s).
    let mut sky_face_set: HashSet<usize> = HashSet::new();
    let mut face_clusters: Vec<Vec<u16>> = vec![Vec::new(); faces.len()];
    for lf in &leafs {
        let start = lf.first_leaf_face as usize;
        let end = (start + lf.num_leaf_faces as usize).min(leaffaces.len());
        if sky_area.is_some_and(|sa| lf.area == sa) {
            for &fi in &leaffaces[start..end] {
                sky_face_set.insert(fi as usize);
            }
        } else if lf.cluster >= 0 {
            let cid = lf.cluster as u16;
            for &fi in &leaffaces[start..end] {
                if let Some(list) = face_clusters.get_mut(fi as usize) {
                    if !list.contains(&cid) {
                        list.push(cid);
                    }
                }
            }
        }
    }
    for list in &mut face_clusters {
        list.sort_unstable();
    }

    // Parse LUMP_VISIBILITY (PVS) for runtime cluster culling
    let vis = models.first().and_then(|m0| {
        parse_vis_data(
            lump_slice(LUMP_VISIBILITY),
            &planes,
            &nodes,
            &leafs,
            m0.headnode,
        )
    });

    // 10. Build lightmap atlas & triangulate world faces + displacements
    let mut lm_builder = LightmapAtlasBuilder::new(256);

    let mut world_vertices: Vec<BspVertex> = Vec::new();
    let mut world_sky_mask_by_clusters: HashMap<Vec<u16>, Vec<u32>> = HashMap::new();
    let mut world_opaque_by_key: HashMap<(Option<u32>, Vec<u16>, usize), Vec<u32>> = HashMap::new();
    let mut world_translucent_faces: Vec<BspTranslucentFace> = Vec::new();

    let mut sky_vertices: Vec<BspVertex> = Vec::new();
    let mut sky_opaque_by_key: HashMap<(Option<u32>, Vec<u16>, usize), Vec<u32>> = HashMap::new();
    let mut sky_translucent_faces: Vec<BspTranslucentFace> = Vec::new();

    let mut disp_triangles: Vec<CollisionTri> = Vec::new();

    {
        let geom_ctx = FaceGeomCtx {
            planes: &planes,
            verts: &verts,
            edges: &edges,
            surfedges: &surfedges,
            vert_normals: &vert_normals,
            vert_normal_indices: &vert_normal_indices,
            face_vni_offsets: &face_vni_offsets,
            texinfos: &texinfos,
            texdatas: &texdatas,
            tex_strings: &tex_strings,
            materials: &materials,
            lighting_lump,
        };

        // World model (*0) brush faces (skip faces owned by a displacement; emitted below)
        if let Some(m0) = models.first() {
            let f_start = m0.firstface.max(0) as usize;
            let f_end = (f_start + m0.numfaces.max(0) as usize).min(faces.len());
            for fi in f_start..f_end {
                let f = &faces[fi];
                if f.dispinfo >= 0 {
                    continue;
                }
                if sky_face_set.contains(&fi) {
                    emit_face(
                        &geom_ctx,
                        &mut lm_builder,
                        fi,
                        f,
                        Vec3::ZERO,
                        None,
                        None,
                        None,
                        &[],
                        &mut sky_vertices,
                        None,
                        &mut sky_opaque_by_key,
                        &mut sky_translucent_faces,
                    );
                } else {
                    emit_face(
                        &geom_ctx,
                        &mut lm_builder,
                        fi,
                        f,
                        Vec3::ZERO,
                        None,
                        None,
                        None,
                        &face_clusters[fi],
                        &mut world_vertices,
                        Some(&mut world_sky_mask_by_clusters),
                        &mut world_opaque_by_key,
                        &mut world_translucent_faces,
                    );
                }
            }
        }

        // Emit displacement surfaces (`LUMP_DISPINFO` + `LUMP_DISP_VERTS`)
        for disp in &dispinfos {
            let fi = disp.map_face as usize;
            let Some(face) = faces.get(fi) else {
                continue;
            };
            let is_sky = sky_face_set.contains(&fi);
            if is_sky {
                emit_displacement(
                    &geom_ctx,
                    &mut lm_builder,
                    disp,
                    face,
                    &dispverts,
                    &[],
                    &mut sky_vertices,
                    &mut sky_opaque_by_key,
                    &mut sky_translucent_faces,
                    None,
                );
            } else {
                // Displacements don't always get listed in LUMP_LEAFFACES for every cluster they touch,
                // so compute cluster membership from their displaced AABB!
                let mut tmp_tris = Vec::new();
                emit_displacement(
                    &geom_ctx,
                    &mut lm_builder,
                    disp,
                    face,
                    &dispverts,
                    &[],
                    &mut world_vertices,
                    &mut world_opaque_by_key,
                    &mut world_translucent_faces,
                    Some(&mut tmp_tris),
                );
                if (disp.contents & MASK_PLAYERSOLID) != 0 || disp.contents == 0 {
                    disp_triangles.extend(tmp_tris);
                }
            }
        }
    }

    // 11. Build collision brushes + water volumes for worldspawn (excluding 3D skybox leaves)
    let mut solid_brushes = Vec::new();
    let mut water_volumes = Vec::new();
    if let Some(m0) = models.first() {
        let world_brush_ids =
            collect_model_brushes(&nodes, &leafs, &leafbrushes, m0.headnode, sky_area);
        for bi in world_brush_ids {
            if let Some(rb) = raw_brushes.get(bi) {
                if (rb.contents & MASK_PLAYERSOLID) != 0 {
                    if let Some(sb) = compile_bsp_brush(rb, &raw_brushsides, &planes, Vec3::ZERO) {
                        solid_brushes.push(sb);
                    }
                } else if (rb.contents & CONTENTS_WATER) != 0 {
                    if let Some(wb) = compile_bsp_brush(rb, &raw_brushsides, &planes, Vec3::ZERO) {
                        water_volumes.push(wb);
                    }
                }
            }
        }
    }

    // 12. Parse all point & brush entities + generic Entity I/O
    let mut spawn_candidates: Vec<SpawnPoint> = Vec::new();
    let mut teleport_dests: HashMap<String, TeleportDest> = HashMap::new();
    let mut activator_filters: HashMap<String, ActivatorFilter> = HashMap::new();
    let mut triggers: Vec<TriggerZone> = Vec::new();
    let mut dynamic_entities: Vec<DynamicEntity> = Vec::new();
    let mut io_outputs: Vec<EntityOutput> = Vec::new();
    let mut audio_assets: HashMap<String, Vec<u8>> = HashMap::new();
    let mut next_entity_id: u32 = 1;

    // Static & dynamic prop requests collected for StudioMDL baking
    struct PropInstance {
        model_path: String,
        origin: Vec3,
        angles: (f32, f32, f32),
        scale: f32,
        solid: bool,
    }
    let mut prop_instances: Vec<PropInstance> = Vec::new();

    // Parse GAME_LUMP static props (`sprp`)
    parse_static_props(lump_slice(LUMP_GAME_LUMP), &mut |path, origin, angles, solid| {
        prop_instances.push(PropInstance {
            model_path: path,
            origin,
            angles,
            scale: 1.0,
            solid,
        });
    });

    for ent in &entities {
        let cn = ent.classname();
        if cn.eq_ignore_ascii_case("info_player_counterterrorist")
            || cn.eq_ignore_ascii_case("info_player_terrorist")
            || cn.eq_ignore_ascii_case("info_player_start")
        {
            let origin = parse_vec3(ent.get("origin").unwrap_or("0 0 0"));
            let yaw = parse_angles(ent.get("angles").unwrap_or("0 0 0")).1;
            spawn_candidates.push(SpawnPoint { origin, yaw });
        } else if cn.eq_ignore_ascii_case("info_teleport_destination") {
            if let Some(tn) = ent.get("targetname") {
                let key = tn.trim().to_ascii_lowercase();
                if !key.is_empty() {
                    let origin = parse_vec3(ent.get("origin").unwrap_or("0 0 0"));
                    let yaw = parse_angles(ent.get("angles").unwrap_or("0 0 0")).1;
                    teleport_dests.insert(
                        key,
                        TeleportDest {
                            targetname: tn.trim().to_string(),
                            origin,
                            yaw,
                        },
                    );
                }
            }
        } else if cn.eq_ignore_ascii_case("filter_activator_name") {
            if let Some(tn) = ent.get("targetname") {
                let key = tn.trim().to_ascii_lowercase();
                let filtername = ent.get("filtername").unwrap_or("").trim().to_string();
                let negated = ent
                    .get("Negated")
                    .is_some_and(|v| v.trim() == "1" || v.to_ascii_lowercase().contains("disallow"));
                activator_filters.insert(key, ActivatorFilter { filtername, negated });
            }
        } else if cn.eq_ignore_ascii_case("ambient_generic") {
            let msg = ent.get("message").unwrap_or("").trim();
            let sound_key = if msg.is_empty() {
                None
            } else {
                let clean = normalize_pak_path(msg.trim_start_matches(['*', '#', '!', '@', ')']));
                let full = if clean.starts_with("sound/") {
                    clean
                } else {
                    format!("sound/{clean}")
                };
                if !audio_assets.contains_key(&full) {
                    if let Some((bytes, _)) = assets.get_with_source(&full) {
                        audio_assets.insert(full.clone(), bytes.into_owned());
                    }
                }
                audio_assets.contains_key(&full).then_some(full)
            };
            let targetname = ent
                .get("targetname")
                .map(|s| s.trim().to_ascii_lowercase())
                .unwrap_or_default();
            let spawnflags = ent
                .get("spawnflags")
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            let start_silent = (spawnflags & 16) != 0;
            let not_looped = (spawnflags & 32) != 0;
            let volume = (ent
                .get("health")
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(10.0)
                / 10.0)
                .clamp(0.05, 1.0);
            let radius = ent
                .get("radius")
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(1250.0);
            let origin = parse_vec3(ent.get("origin").unwrap_or("0 0 0"));
            let eid = next_entity_id;
            next_entity_id += 1;
            dynamic_entities.push(DynamicEntity {
                id: eid,
                targetname,
                kind: DynamicEntityKind::AmbientSound,
                initial_visible: false,
                initial_solid: false,
                initial_alpha: 1.0,
                initial_enabled: !start_silent,
                brushes: Vec::new(),
                move_dir: [0.0; 3],
                move_distance: 0.0,
                move_speed: 0.0,
                wait_secs: 0.0,
                rot_speed_deg: 0.0,
                sound_asset: sound_key,
                sound_volume: volume,
                sound_loop: !not_looped,
                sound_origin: origin.to_array(),
                sound_radius: radius,
            });
        } else if cn.eq_ignore_ascii_case("prop_dynamic")
            || cn.eq_ignore_ascii_case("prop_dynamic_override")
            || cn.eq_ignore_ascii_case("prop_physics")
            || cn.eq_ignore_ascii_case("prop_physics_override")
        {
            if let Some(mpath) = ent.get("model") {
                if !mpath.starts_with('*') && mpath.to_ascii_lowercase().ends_with(".mdl") {
                    let origin = parse_vec3(ent.get("origin").unwrap_or("0 0 0"));
                    let angles = parse_angles(ent.get("angles").unwrap_or("0 0 0"));
                    let scale = ent
                        .get("modelscale")
                        .and_then(|s| s.parse::<f32>().ok())
                        .unwrap_or(1.0)
                        .clamp(0.05, 32.0);
                    let solid = ent
                        .get("solid")
                        .and_then(|s| s.parse::<i32>().ok())
                        .unwrap_or(6)
                        != 0;
                    prop_instances.push(PropInstance {
                        model_path: mpath.to_string(),
                        origin,
                        angles,
                        scale,
                        solid,
                    });
                }
            }
        }
    }

    // Brush entities (visual, dynamic, & trigger)
    {
        let geom_ctx = FaceGeomCtx {
            planes: &planes,
            verts: &verts,
            edges: &edges,
            surfedges: &surfedges,
            vert_normals: &vert_normals,
            vert_normal_indices: &vert_normal_indices,
            face_vni_offsets: &face_vni_offsets,
            texinfos: &texinfos,
            texdatas: &texdatas,
            tex_strings: &tex_strings,
            materials: &materials,
            lighting_lump,
        };

        for ent in &entities {
            let cn = ent.classname();
            let Some(model_str) = ent.get("model") else {
                continue;
            };
            let Some(mi) = model_str.strip_prefix('*').and_then(|s| s.parse::<usize>().ok()) else {
                continue;
            };
            let Some(model) = models.get(mi) else {
                continue;
            };
            let ent_origin = parse_vec3(ent.get("origin").unwrap_or("0 0 0"));

            let ent_clusters = models
                .first()
                .map(|m0| {
                    collect_aabb_clusters(
                        &nodes,
                        &planes,
                        &leafs,
                        m0.headnode,
                        model.mins + ent_origin,
                        model.maxs + ent_origin,
                        sky_area,
                    )
                })
                .unwrap_or_default();

            let targetname = ent
                .get("targetname")
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty());

            if cn.eq_ignore_ascii_case("func_illusionary") {
                let f_start = model.firstface.max(0) as usize;
                let f_end = (f_start + model.numfaces.max(0) as usize).min(faces.len());
                for fi in f_start..f_end {
                    emit_face(
                        &geom_ctx,
                        &mut lm_builder,
                        fi,
                        &faces[fi],
                        ent_origin,
                        None,
                        None,
                        None,
                        &ent_clusters,
                        &mut world_vertices,
                        None,
                        &mut world_opaque_by_key,
                        &mut world_translucent_faces,
                    );
                }
            } else if cn.eq_ignore_ascii_case("func_brush")
                || cn.eq_ignore_ascii_case("func_wall")
                || cn.eq_ignore_ascii_case("func_wall_toggle")
                || cn.eq_ignore_ascii_case("func_detail")
                || cn.eq_ignore_ascii_case("func_door")
                || cn.eq_ignore_ascii_case("func_movelinear")
                || cn.eq_ignore_ascii_case("func_rotating")
            {
                let is_toggle = cn.eq_ignore_ascii_case("func_wall_toggle");
                let is_mover = cn.eq_ignore_ascii_case("func_door")
                    || cn.eq_ignore_ascii_case("func_movelinear");
                let is_rot = cn.eq_ignore_ascii_case("func_rotating");
                let solidity = ent.get("Solidity").unwrap_or("0").trim();
                let start_disabled = ent.get("StartDisabled").unwrap_or("0").trim() == "1";
                let spawnflags = ent
                    .get("spawnflags")
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(0);
                let starts_invisible = is_toggle && (spawnflags & 1) != 0;

                let renderamt = ent
                    .get("renderamt")
                    .and_then(|s| s.parse::<f32>().ok())
                    .unwrap_or(255.0);
                let rendermode = ent.get("rendermode").unwrap_or("0").trim();
                let initial_alpha = (renderamt / 255.0).clamp(0.0, 1.0);
                let is_dynamic = targetname.is_some() || is_toggle || is_mover || is_rot;

                let ent_brushes = collect_entity_brushes(
                    &nodes,
                    &leafs,
                    &leafbrushes,
                    &raw_brushes,
                    &raw_brushsides,
                    &planes,
                    model.headnode,
                    ent_origin,
                );
                let is_solid_initially =
                    !start_disabled && !starts_invisible && solidity != "1" && solidity != "2";

                let dynamic_id = if is_dynamic {
                    let eid = next_entity_id;
                    next_entity_id += 1;
                    let (move_dir, move_distance, move_speed, wait_secs) = if is_mover {
                        let (p, y, _) = parse_angles(ent.get("movedir").unwrap_or("0 0 0"));
                        let (dir, _, _) = crate::physics::angle_vectors(y, p);
                        let sz = model.maxs - model.mins;
                        let lip = ent
                            .get("lip")
                            .and_then(|s| s.parse::<f32>().ok())
                            .unwrap_or(0.0);
                        let dist = ent
                            .get("movedistance")
                            .and_then(|s| s.parse::<f32>().ok())
                            .unwrap_or_else(|| {
                                (dir.x.abs() * sz.x + dir.y.abs() * sz.y + dir.z.abs() * sz.z
                                    - lip)
                                    .max(0.0)
                            });
                        let speed = ent
                            .get("speed")
                            .and_then(|s| s.parse::<f32>().ok())
                            .unwrap_or(100.0);
                        let wait = ent
                            .get("wait")
                            .and_then(|s| s.parse::<f32>().ok())
                            .unwrap_or(4.0);
                        (dir.normalize_or_zero().to_array(), dist, speed, wait)
                    } else {
                        ([0.0; 3], 0.0, 0.0, 0.0)
                    };
                    let rot_speed = if is_rot {
                        ent.get("maxspeed")
                            .and_then(|s| s.parse::<f32>().ok())
                            .unwrap_or(60.0)
                    } else {
                        0.0
                    };
                    dynamic_entities.push(DynamicEntity {
                        id: eid,
                        targetname: targetname.clone().unwrap_or_default(),
                        kind: if is_mover {
                            DynamicEntityKind::LinearMover
                        } else if is_rot {
                            DynamicEntityKind::Rotating
                        } else {
                            DynamicEntityKind::Brush
                        },
                        initial_visible: !start_disabled && !starts_invisible && rendermode != "10",
                        initial_solid: is_solid_initially,
                        initial_alpha,
                        initial_enabled: !start_disabled,
                        brushes: if solidity == "1" {
                            Vec::new()
                        } else {
                            ent_brushes
                        },
                        move_dir,
                        move_distance,
                        move_speed,
                        wait_secs,
                        rot_speed_deg: rot_speed,
                        sound_asset: None,
                        sound_volume: 1.0,
                        sound_loop: false,
                        sound_origin: ent_origin.to_array(),
                        sound_radius: 0.0,
                    });
                    Some(eid)
                } else {
                    if is_solid_initially {
                        solid_brushes.extend(ent_brushes);
                    }
                    None
                };

                // Source kRenderNone (10) means "Don't Render"
                if rendermode == "10" {
                    continue;
                }
                let alpha_override = if rendermode != "0" || renderamt < 254.5 {
                    Some(initial_alpha)
                } else {
                    None
                };

                let f_start = model.firstface.max(0) as usize;
                let f_end = (f_start + model.numfaces.max(0) as usize).min(faces.len());
                for fi in f_start..f_end {
                    emit_face(
                        &geom_ctx,
                        &mut lm_builder,
                        fi,
                        &faces[fi],
                        ent_origin,
                        targetname.as_deref(),
                        dynamic_id,
                        alpha_override,
                        &ent_clusters,
                        &mut world_vertices,
                        None,
                        &mut world_opaque_by_key,
                        &mut world_translucent_faces,
                    );
                }
            } else if cn.eq_ignore_ascii_case("func_button") {
                let ent_brushes = collect_entity_brushes(
                    &nodes,
                    &leafs,
                    &leafbrushes,
                    &raw_brushes,
                    &raw_brushsides,
                    &planes,
                    model.headnode,
                    ent_origin,
                );
                let bounds = combine_bounds(&ent_brushes);
                solid_brushes.extend(ent_brushes);

                let f_start = model.firstface.max(0) as usize;
                let f_end = (f_start + model.numfaces.max(0) as usize).min(faces.len());
                for fi in f_start..f_end {
                    emit_face(
                        &geom_ctx,
                        &mut lm_builder,
                        fi,
                        &faces[fi],
                        ent_origin,
                        None,
                        None,
                        None,
                        &ent_clusters,
                        &mut world_vertices,
                        None,
                        &mut world_opaque_by_key,
                        &mut world_translucent_faces,
                    );
                }

                let touch_bounds =
                    Aabb::new(bounds.min - Vec3::splat(24.0), bounds.max + Vec3::splat(24.0));
                let touch_brush = aabb_to_brush(touch_bounds);
                let wait_secs = ent
                    .get("wait")
                    .and_then(|s| s.parse::<f32>().ok())
                    .unwrap_or(3.0)
                    .max(0.2);

                let eid = next_entity_id;
                next_entity_id += 1;
                parse_entity_io_outputs(ent, eid, wait_secs, &mut io_outputs);

                triggers.push(TriggerZone {
                    kind: ZoneKind::ButtonIo {
                        entity_id: eid,
                        wait_secs,
                    },
                    brushes: vec![touch_brush],
                    bounds: touch_bounds,
                });
            } else if cn.eq_ignore_ascii_case("trigger_teleport") {
                let Some(target) = ent.get("target") else {
                    continue;
                };
                let target_lc = target.trim().to_ascii_lowercase();
                if target_lc.is_empty() {
                    continue;
                }
                let ent_brushes = collect_entity_brushes(
                    &nodes,
                    &leafs,
                    &leafbrushes,
                    &raw_brushes,
                    &raw_brushsides,
                    &planes,
                    model.headnode,
                    ent_origin,
                );
                if ent_brushes.is_empty() {
                    continue;
                }
                let bounds = combine_bounds(&ent_brushes);
                let filtername = ent
                    .get("filtername")
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty());
                let start_disabled = ent.get("StartDisabled").unwrap_or("0").trim() == "1";
                let use_landmark_angles = ent
                    .get("UseLandmarkAngles")
                    .is_some_and(|v| v.trim() == "1");

                let eid = if targetname.is_some() || start_disabled {
                    let id = next_entity_id;
                    next_entity_id += 1;
                    dynamic_entities.push(DynamicEntity {
                        id,
                        targetname: targetname.clone().unwrap_or_default(),
                        kind: DynamicEntityKind::Trigger,
                        initial_visible: false,
                        initial_solid: false,
                        initial_alpha: 1.0,
                        initial_enabled: !start_disabled,
                        brushes: Vec::new(),
                        move_dir: [0.0; 3],
                        move_distance: 0.0,
                        move_speed: 0.0,
                        wait_secs: 0.0,
                        rot_speed_deg: 0.0,
                        sound_asset: None,
                        sound_volume: 1.0,
                        sound_loop: false,
                        sound_origin: [0.0; 3],
                        sound_radius: 0.0,
                    });
                    Some(id)
                } else {
                    None
                };

                triggers.push(TriggerZone {
                    kind: ZoneKind::Teleport {
                        target: target_lc,
                        reset_velocity: false,
                        targetname,
                        start_disabled,
                        filtername,
                        entity_id: eid,
                        use_landmark_angles,
                    },
                    brushes: ent_brushes,
                    bounds,
                });
            } else if cn.eq_ignore_ascii_case("trigger_push") {
                let ent_brushes = collect_entity_brushes(
                    &nodes,
                    &leafs,
                    &leafbrushes,
                    &raw_brushes,
                    &raw_brushsides,
                    &planes,
                    model.headnode,
                    ent_origin,
                );
                if ent_brushes.is_empty() {
                    continue;
                }
                let bounds = combine_bounds(&ent_brushes);
                let speed = ent
                    .get("speed")
                    .and_then(|s| s.parse::<f32>().ok())
                    .unwrap_or(500.0);
                let (pitch, yaw, _) = parse_angles(ent.get("pushdir").unwrap_or("0 0 0"));
                let (dir, _, _) = crate::physics::angle_vectors(yaw, pitch);
                let spawnflags: u32 = ent
                    .get("spawnflags")
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(0);
                // SF_TRIG_PUSH_ONCE = 128 in Source Engine (triggers.cpp).
                let push_once = (spawnflags & 128) != 0;
                let start_disabled = ent.get("StartDisabled").unwrap_or("0").trim() == "1";
                let filtername = ent
                    .get("filtername")
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty());
                let eid = if targetname.is_some() || start_disabled {
                    let id = next_entity_id;
                    next_entity_id += 1;
                    dynamic_entities.push(DynamicEntity {
                        id,
                        targetname: targetname.clone().unwrap_or_default(),
                        kind: DynamicEntityKind::Trigger,
                        initial_visible: false,
                        initial_solid: false,
                        initial_alpha: 1.0,
                        initial_enabled: !start_disabled,
                        brushes: Vec::new(),
                        move_dir: [0.0; 3],
                        move_distance: 0.0,
                        move_speed: 0.0,
                        wait_secs: 0.0,
                        rot_speed_deg: 0.0,
                        sound_asset: None,
                        sound_volume: 1.0,
                        sound_loop: false,
                        sound_origin: [0.0; 3],
                        sound_radius: 0.0,
                    });
                    Some(id)
                } else {
                    None
                };
                triggers.push(TriggerZone {
                    kind: ZoneKind::Push {
                        dir: dir.normalize_or_zero(),
                        speed,
                        push_once,
                        start_disabled,
                        entity_id: eid,
                        filtername,
                    },
                    brushes: ent_brushes,
                    bounds,
                });
            } else if cn.eq_ignore_ascii_case("trigger_gravity") {
                let ent_brushes = collect_entity_brushes(
                    &nodes,
                    &leafs,
                    &leafbrushes,
                    &raw_brushes,
                    &raw_brushsides,
                    &planes,
                    model.headnode,
                    ent_origin,
                );
                if ent_brushes.is_empty() {
                    continue;
                }
                let bounds = combine_bounds(&ent_brushes);
                let scale = ent
                    .get("gravity")
                    .and_then(|s| s.parse::<f32>().ok())
                    .unwrap_or(1.0)
                    .clamp(0.05, 4.0);
                let start_disabled = ent.get("StartDisabled").unwrap_or("0").trim() == "1";
                let filtername = ent
                    .get("filtername")
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty());
                let eid = if targetname.is_some() || start_disabled {
                    let id = next_entity_id;
                    next_entity_id += 1;
                    dynamic_entities.push(DynamicEntity {
                        id,
                        targetname: targetname.clone().unwrap_or_default(),
                        kind: DynamicEntityKind::Trigger,
                        initial_visible: false,
                        initial_solid: false,
                        initial_alpha: 1.0,
                        initial_enabled: !start_disabled,
                        brushes: Vec::new(),
                        move_dir: [0.0; 3],
                        move_distance: 0.0,
                        move_speed: 0.0,
                        wait_secs: 0.0,
                        rot_speed_deg: 0.0,
                        sound_asset: None,
                        sound_volume: 1.0,
                        sound_loop: false,
                        sound_origin: [0.0; 3],
                        sound_radius: 0.0,
                    });
                    Some(id)
                } else {
                    None
                };
                triggers.push(TriggerZone {
                    kind: ZoneKind::Gravity {
                        scale,
                        start_disabled,
                        entity_id: eid,
                        filtername,
                    },
                    brushes: ent_brushes,
                    bounds,
                });
            } else if cn.eq_ignore_ascii_case("trigger_hurt") {
                let ent_brushes = collect_entity_brushes(
                    &nodes,
                    &leafs,
                    &leafbrushes,
                    &raw_brushes,
                    &raw_brushsides,
                    &planes,
                    model.headnode,
                    ent_origin,
                );
                if ent_brushes.is_empty() {
                    continue;
                }
                let bounds = combine_bounds(&ent_brushes);
                let damage = ent
                    .get("damage")
                    .and_then(|s| s.parse::<f32>().ok())
                    .unwrap_or(100.0);
                let start_disabled = ent.get("StartDisabled").unwrap_or("0").trim() == "1";
                let filtername = ent
                    .get("filtername")
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty());
                if damage > 0.0 {
                    let eid = if targetname.is_some() || start_disabled {
                        let id = next_entity_id;
                        next_entity_id += 1;
                        dynamic_entities.push(DynamicEntity {
                            id,
                            targetname: targetname.clone().unwrap_or_default(),
                            kind: DynamicEntityKind::Trigger,
                            initial_visible: false,
                            initial_solid: false,
                            initial_alpha: 1.0,
                            initial_enabled: !start_disabled,
                            brushes: Vec::new(),
                            move_dir: [0.0; 3],
                            move_distance: 0.0,
                            move_speed: 0.0,
                            wait_secs: 0.0,
                            rot_speed_deg: 0.0,
                            sound_asset: None,
                            sound_volume: 1.0,
                            sound_loop: false,
                            sound_origin: [0.0; 3],
                            sound_radius: 0.0,
                        });
                        Some(id)
                    } else {
                        None
                    };
                    triggers.push(TriggerZone {
                        kind: ZoneKind::Hurt {
                            damage,
                            start_disabled,
                            entity_id: eid,
                            filtername,
                        },
                        brushes: ent_brushes,
                        bounds,
                    });
                }
            } else if cn.eq_ignore_ascii_case("trigger_multiple")
                || cn.eq_ignore_ascii_case("trigger_once")
            {
                let filtername = ent
                    .get("filtername")
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty());
                let wait_secs = ent
                    .get("wait")
                    .and_then(|s| s.parse::<f32>().ok())
                    .unwrap_or(0.2);

                let eid = next_entity_id;
                let before_len = io_outputs.len();
                parse_entity_io_outputs(ent, eid, wait_secs, &mut io_outputs);
                if io_outputs.len() > before_len {
                    next_entity_id += 1;
                    let ent_brushes = collect_entity_brushes(
                        &nodes,
                        &leafs,
                        &leafbrushes,
                        &raw_brushes,
                        &raw_brushsides,
                        &planes,
                        model.headnode,
                        ent_origin,
                    );
                    if !ent_brushes.is_empty() {
                        let bounds = combine_bounds(&ent_brushes);
                        triggers.push(TriggerZone {
                            kind: ZoneKind::TriggerIo {
                                entity_id: eid,
                                filtername,
                                wait_secs,
                            },
                            brushes: ent_brushes,
                            bounds,
                        });
                    }
                }
            }
        }
    }

    // 12b. Bake static & dynamic StudioMDL props into world geometry & solid collision
    if !prop_instances.is_empty() {
        let mut mdl_cache: HashMap<String, Option<LoadedStudioModel>> = HashMap::new();
        let mut prop_mat_cache: HashMap<String, usize> = HashMap::new();

        for inst in &prop_instances {
            let key = normalize_pak_path(&inst.model_path);
            let loaded = mdl_cache
                .entry(key)
                .or_insert_with(|| load_studio_model(&assets, &inst.model_path));
            let Some(model) = loaded.as_ref() else {
                continue;
            };

            let rot = source_angle_matrix(inst.angles.0, inst.angles.1, inst.angles.2);
            let mut prop_aabb = Aabb::empty();

            for sub in &model.submeshes {
                let mat_key = normalize_pak_path(&sub.material_path);
                let mat_idx = *prop_mat_cache.entry(mat_key.clone()).or_insert_with(|| {
                    let mut m = build_material(&assets, &mat_key, [0.5, 0.5, 0.5], &mut provenance);
                    // Props use vertex lighting rather than BSP lightmap UVs
                    m.is_lightmapped = false;
                    let idx = materials.len();
                    materials.push(m);
                    idx
                });

                let first_v = world_vertices.len() as u32;
                let mut center_acc = Vec3::ZERO;
                for v in &sub.vertices {
                    let wp = inst.origin + rot * (v.position * inst.scale);
                    let wn = (rot * v.normal).normalize_or_zero();
                    prop_aabb.expand_point(wp);
                    center_acc += wp;
                    // Simple Source-like half-Lambert directional + hemisphere lighting
                    let ndotl = wn.dot(sun_dir) * 0.5 + 0.5;
                    let lit = (0.42 + 0.68 * ndotl).clamp(0.25, 1.15);
                    world_vertices.push(BspVertex {
                        position: wp.to_array(),
                        normal: wn.to_array(),
                        tangent: [1.0, 0.0, 0.0, 1.0],
                        uv: v.uv,
                        lm_uv: [0.5, 0.5],
                        color_blend: [lit, lit, lit, 0.0],
                    });
                }

                let mut sub_indices = Vec::with_capacity(sub.indices.len());
                for &idx in &sub.indices {
                    sub_indices.push(first_v + idx);
                }

                let mat = &materials[mat_idx];
                if mat.translucent {
                    let center = if sub.vertices.is_empty() {
                        inst.origin
                    } else {
                        center_acc / (sub.vertices.len() as f32)
                    };
                    world_translucent_faces.push(BspTranslucentFace {
                        material_idx: mat_idx,
                        center,
                        indices: sub_indices,
                        entity_group: None,
                        entity_id: None,
                        base_alpha: mat.alpha,
                        clusters: Vec::new(),
                    });
                } else {
                    world_opaque_by_key
                        .entry((None, Vec::new(), mat_idx))
                        .or_default()
                        .extend(sub_indices);
                }
            }

            if inst.solid && prop_aabb.min.is_finite() && prop_aabb.max.is_finite() {
                solid_brushes.push(aabb_to_brush(prop_aabb));
            }
        }
    }

    // 13. Finalize lightmap atlas & normalize all lightmap UVs from pixel space to [0, 1]
    let lightmap_atlas = lm_builder.build();
    let inv_lm_w = 1.0 / lightmap_atlas.width as f32;
    let inv_lm_h = 1.0 / lightmap_atlas.height as f32;
    for v in &mut world_vertices {
        v.lm_uv[0] *= inv_lm_w;
        v.lm_uv[1] *= inv_lm_h;
    }
    for v in &mut sky_vertices {
        v.lm_uv[0] *= inv_lm_w;
        v.lm_uv[1] *= inv_lm_h;
    }

    // Pack opaque & sky-mask index batches cleanly by entity, material & PVS cluster set
    let (world_sky_mask_indices, world_sky_mask_batches) =
        flatten_sky_mask_batches(world_sky_mask_by_clusters);
    let (world_opaque_indices, world_opaque_batches) = flatten_opaque_batches(world_opaque_by_key);
    let (sky_opaque_indices, sky_opaque_batches) = flatten_opaque_batches(sky_opaque_by_key);

    // Choose spawn point: prefer centered front spawn (closest to x=0, highest y in spawn room)
    let spawn = spawn_candidates
        .into_iter()
        .min_by(|a, b| {
            let sa = a.origin.x.abs() * 2.0 - a.origin.y;
            let sb = b.origin.x.abs() * 2.0 - b.origin.y;
            sa.total_cmp(&sb)
        })
        .unwrap_or(SpawnPoint {
            origin: Vec3::new(0.0, 0.0, 64.0),
            yaw: 90.0,
        });

    let id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("bsp_level")
        .to_string();

    // 14. Resolve Course Zones (Tier 1: Community DB -> Tier 2: BSP teleport-graph inference)
    let zones = lookup_community_zones(&id, spawn, &teleport_dests, &triggers)
        .unwrap_or_else(|| infer_zones_from_bsp(spawn, &teleport_dests, &triggers));
    append_zone_triggers(&zones, &mut triggers);

    let (default_name, default_author, default_desc) = peek_bsp_metadata(path).unwrap_or_else(|| {
        (
            crate::level::prettify_level_id(&id),
            "Source BSP".to_string(),
            String::new(),
        )
    });
    let name = opts.override_name.clone().unwrap_or(default_name);
    let author = opts.override_author.clone().unwrap_or(default_author);
    let description = opts.override_description.clone().unwrap_or(default_desc);

    // 15. Resolve 6-sided 2D skybox textures + fallback clear color
    let (skybox_2d, sky_clear_color) = load_2d_skybox(&entities, &assets);
    let secret_music_mp3 = audio_assets
        .get("sound/tronlike/rbowtylenol.mp3")
        .cloned()
        .or_else(|| {
            assets
                .get_with_source("sound/tronlike/rbowtylenol.mp3")
                .map(|(b, _)| b.into_owned())
        });

    let mut warnings = Vec::new();
    if !provenance.css_mounted && provenance.materials_procedural > 0 {
        warnings.push(format!(
            "CS:S VPKs not detected — generated {} procedural fallback material(s). Set your Counter-Strike Source path in Settings for 1:1 textures.",
            provenance.materials_procedural
        ));
    }

    let difficulty = crate::level::catalog::resolve_course_difficulty(
        &id,
        opts.override_tier,
        opts.override_platinum_secs,
        Some(&zones),
        &solid_brushes,
        zones.map_type,
        zones.stages.len() as u32,
    );

    let manifest = SrffManifest {
        schema_version: SRFF_SCHEMA_VERSION,
        id: id.clone(),
        name: name.clone(),
        author: author.clone(),
        description: description.clone(),
        map_type: zones.map_type,
        stage_count: zones.stages.len() as u32,
        bonus_count: zones.bonuses.len() as u32,
        source_format: format!("vbsp-v{version}"),
        source_url: opts.source_url.clone(),
        provenance,
        warnings,
        has_thumbnail: false,
        tier: Some(difficulty.tier),
        medal_times: Some(difficulty.medal_times),
        medal_source: difficulty.medal_source,
    };

    let bsp_scene = BspScene {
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
        secret_music_mp3,
    };

    let bvh = crate::physics::bvh::BrushBvh::build(&solid_brushes);

    Ok(Level {
        id,
        name,
        author,
        description,
        path: path.to_path_buf(),
        spawn: zones.spawn_point(),
        solid_brushes,
        brush_bvh: Some(bvh),
        disp_triangles,
        water_volumes,
        triggers,
        teleport_dests,
        activator_filters,
        zones,
        dynamic_entities,
        io_outputs,
        audio_assets,
        manifest: Some(manifest),
        tier: difficulty.tier,
        medal_times: difficulty.medal_times,
        medal_source: difficulty.medal_source,
        vertices: Vec::new(),
        indices: Vec::new(),
        zone_vertices: Vec::new(),
        zone_indices: Vec::new(),
        bsp_scene: Some(bsp_scene),
    })
}

/// Translates a `.bsp` directly into a standalone `.srff` bundle on disk.
pub fn translate_bsp_to_srff(
    bsp_path: &Path,
    out_srff_path: &Path,
    opts: &TranslateOptions<'_>,
    thumbnail: Option<&[u8]>,
) -> Result<SrffManifest, String> {
    let data = std::fs::read(bsp_path)
        .map_err(|e| format!("Failed to read BSP '{}': {e}", bsp_path.display()))?;
    let level = parse_bsp_bytes_with_options(bsp_path, &data, opts)?;
    crate::level::srff::save_srff_level(&level, out_srff_path, thumbnail)?;
    Ok(level.manifest.unwrap_or_default())
}

// ── Entity I/O output parser ─────────────────────────────────────────────────────────────────

fn parse_entity_io_outputs(
    ent: &BspEntity,
    source_id: u32,
    button_wait_secs: f32,
    out: &mut Vec<EntityOutput>,
) {
    let event_mappings: &[(&str, EntityEvent, f32)] = &[
        ("OnStartTouch", EntityEvent::OnStartTouch, 0.0),
        ("OnStartTouchAll", EntityEvent::OnStartTouch, 0.0),
        ("OnEndTouch", EntityEvent::OnEndTouch, 0.0),
        ("OnTrigger", EntityEvent::OnTrigger, 0.0),
        ("OnPressed", EntityEvent::OnPressed, 0.0),
        ("OnIn", EntityEvent::OnPressed, 0.0),
        ("OnOut", EntityEvent::OnPressed, button_wait_secs),
    ];

    for &(key, event, extra_delay) in event_mappings {
        for raw_val in ent.get_all(key) {
            let parts: Vec<&str> = raw_val.split([',', '\x1b']).collect();
            if parts.len() < 2 {
                continue;
            }
            let target_name = parts[0].trim().to_ascii_lowercase();
            let input = parts[1].trim();
            let param = parts.get(2).map(|s| s.trim()).unwrap_or("");
            let delay = parts
                .get(3)
                .and_then(|s| s.trim().parse::<f32>().ok())
                .unwrap_or(0.0)
                + extra_delay;
            let times = parts
                .get(4)
                .and_then(|s| s.trim().parse::<i32>().ok())
                .unwrap_or(-1);
            let fire_once = times == 1;

            let action = if input.eq_ignore_ascii_case("Enable") {
                Some(EntityAction::Enable)
            } else if input.eq_ignore_ascii_case("Disable") {
                Some(EntityAction::Disable)
            } else if input.eq_ignore_ascii_case("Toggle") {
                Some(EntityAction::Toggle)
            } else if input.eq_ignore_ascii_case("Alpha") {
                let a = param.parse::<f32>().unwrap_or(255.0);
                Some(EntityAction::SetAlpha((a / 255.0).clamp(0.0, 1.0)))
            } else if input.eq_ignore_ascii_case("PlaySound") {
                Some(EntityAction::PlaySound)
            } else if input.eq_ignore_ascii_case("StopSound") {
                Some(EntityAction::StopSound)
            } else if input.eq_ignore_ascii_case("Open") {
                Some(EntityAction::Open)
            } else if input.eq_ignore_ascii_case("Close") {
                Some(EntityAction::Close)
            } else if input.eq_ignore_ascii_case("AddOutput") {
                if let Some(rest) = param.strip_prefix("targetname") {
                    Some(EntityAction::SetActivatorName(rest.trim().to_string()))
                } else if let Some(rest) = param.strip_prefix("gravity") {
                    rest.trim()
                        .parse::<f32>()
                        .ok()
                        .map(|g| EntityAction::SetGravity(g.clamp(0.05, 4.0)))
                } else if let Some(rest) = param.strip_prefix("basevelocity") {
                    let v = parse_vec3(rest.trim());
                    Some(EntityAction::AddBaseVelocity(v.to_array()))
                } else {
                    None
                }
            } else {
                None
            };

            if let Some(action) = action {
                out.push(EntityOutput {
                    source_id,
                    event,
                    target_name,
                    action,
                    delay_secs: delay.max(0.0),
                    fire_once,
                });
            }
        }
    }
}

// ── Static Props (GAME_LUMP `sprp`) ──────────────────────────────────────────────────────────

fn parse_static_props(
    game_lump: &[u8],
    emit: &mut impl FnMut(String, Vec3, (f32, f32, f32), bool),
) {
    if game_lump.len() < 4 {
        return;
    }
    let count = read_i32(game_lump, 0).max(0) as usize;
    if 4 + count * 16 > game_lump.len() {
        return;
    }

    // Note: game_lump `fileofs` in VBSP is an absolute file offset, whereas here we have the
    // slice starting at LUMP_GAME_LUMP's offset. Find the `sprp` entry and compute its relative offset.
    // Wait: in Source VBSP, the first sub-lump starts right after the header (4 + count * 16).
    let header_end = 4 + count * 16;
    let mut min_abs_ofs: Option<usize> = None;
    let mut sprp_info: Option<(u16, usize, usize)> = None;

    for i in 0..count {
        let base = 4 + i * 16;
        let id = read_i32(game_lump, base);
        let ver = read_u16(game_lump, base + 6);
        let fileofs = read_i32(game_lump, base + 8).max(0) as usize;
        let filelen = read_i32(game_lump, base + 12).max(0) as usize;
        if filelen > 0 {
            min_abs_ofs = Some(min_abs_ofs.map_or(fileofs, |m| m.min(fileofs)));
        }
        // 'sprp' = 0x73707270
        if id == 0x7370_7270 && filelen >= 12 {
            sprp_info = Some((ver, fileofs, filelen));
        }
    }

    let (Some((ver, abs_ofs, len)), Some(first_abs)) = (sprp_info, min_abs_ofs) else {
        return;
    };
    let rel_ofs = header_end.saturating_add(abs_ofs.saturating_sub(first_abs));
    if rel_ofs + len > game_lump.len() {
        return;
    }
    let buf = &game_lump[rel_ofs..rel_ofs + len];
    let mut pos = 0usize;

    // 1. Model dictionary: i32 count + count * [u8; 128]
    if pos + 4 > buf.len() {
        return;
    }
    let dict_count = read_i32(buf, pos).max(0) as usize;
    pos += 4;
    if pos + dict_count * 128 > buf.len() {
        return;
    }
    let mut dict = Vec::with_capacity(dict_count);
    for i in 0..dict_count {
        let raw = &buf[pos + i * 128..pos + (i + 1) * 128];
        let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        dict.push(String::from_utf8_lossy(&raw[..end]).into_owned());
    }
    pos += dict_count * 128;

    // 2. Leaf list: i32 count + count * u16
    if pos + 4 > buf.len() {
        return;
    }
    let leaf_count = read_i32(buf, pos).max(0) as usize;
    pos += 4 + leaf_count * 2;
    if pos + 4 > buf.len() {
        return;
    }

    // 3. StaticPropLump array
    let prop_count = read_i32(buf, pos).max(0) as usize;
    pos += 4;
    if prop_count == 0 {
        return;
    }
    let remaining = buf.len() - pos;
    let stride = remaining / prop_count;
    // Standard CS:S v4=56, v5=60, v6=64, v7=68, v8=68, v9=72, v10=76
    let _ = ver;
    if stride < 56 {
        return;
    }

    for i in 0..prop_count {
        let p = pos + i * stride;
        if p + 32 > buf.len() {
            break;
        }
        let origin = Vec3::new(read_f32(buf, p), read_f32(buf, p + 4), read_f32(buf, p + 8));
        let angles = (
            read_f32(buf, p + 12),
            read_f32(buf, p + 16),
            read_f32(buf, p + 20),
        );
        let prop_type = read_u16(buf, p + 24) as usize;
        let solid = buf[p + 31] != 0;
        if let Some(model_path) = dict.get(prop_type) {
            if !model_path.is_empty() {
                emit(model_path.clone(), origin, angles, solid);
            }
        }
    }
}

// ── Displacement emission ────────────────────────────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
fn emit_displacement(
    ctx: &FaceGeomCtx<'_>,
    lm_builder: &mut LightmapAtlasBuilder,
    disp: &RawDispInfo,
    face: &RawFace,
    dispverts: &[RawDispVert],
    clusters: &[u16],
    out_verts: &mut Vec<BspVertex>,
    out_opaque: &mut HashMap<(Option<u32>, Vec<u16>, usize), Vec<u32>>,
    out_translucent: &mut Vec<BspTranslucentFace>,
    mut out_collision: Option<&mut Vec<CollisionTri>>,
) {
    if face.numedges != 4 || !(2..=4).contains(&disp.power) {
        return;
    }
    let Some(ti) = ctx.texinfos.get(face.texinfo as usize) else {
        return;
    };
    if (ti.flags & (SURF_NODRAW | SURF_HINT | SURF_SKIP)) != 0 {
        return;
    }
    let mat_idx = ti.texdata as usize;
    let Some(td) = ctx.texdatas.get(mat_idx) else {
        return;
    };
    let Some(mat) = ctx.materials.get(mat_idx) else {
        return;
    };

    // Extract the 4 base quad corners of the face
    let mut corners = [Vec3::ZERO; 4];
    for k in 0..4 {
        let se_idx = (face.firstedge as usize) + k;
        let Some(&se) = ctx.surfedges.get(se_idx) else {
            return;
        };
        let v_idx = if se >= 0 {
            ctx.edges[se as usize][0] as usize
        } else {
            ctx.edges[(-se) as usize][1] as usize
        };
        let Some(&pos) = ctx.verts.get(v_idx) else {
            return;
        };
        corners[k] = pos;
    }

    // Rotate corners so corner[0] matches `disp.start_pos`
    let mut start_idx = 0usize;
    let mut best_d = f32::INFINITY;
    for (i, &c) in corners.iter().enumerate() {
        let d = c.distance_squared(disp.start_pos);
        if d < best_d {
            best_d = d;
            start_idx = i;
        }
    }
    let c0 = corners[start_idx];
    let c1 = corners[(start_idx + 1) & 3];
    let c2 = corners[(start_idx + 2) & 3];
    let c3 = corners[(start_idx + 3) & 3];

    let side = (1usize << (disp.power as usize)) + 1;
    let vert_count = side * side;
    let dv_start = disp.disp_vert_start.max(0) as usize;
    if dv_start + vert_count > dispverts.len() {
        return;
    }

    // Allocate lightmap rectangle for the displacement face
    let lm_rect: Option<LightmapRect> = if mat.is_lightmapped && face.lightofs >= 0 {
        let lw = (face.lm_size[0] + 1).max(1) as u32;
        let lh = (face.lm_size[1] + 1).max(1) as u32;
        let is_bump = (ti.flags & SURF_BUMPLIGHT) != 0;
        lm_builder.add_face(ctx.lighting_lump, face.lightofs, lw, lh, is_bump)
    } else {
        None
    };

    let tex_w = td.width.max(1) as f32;
    let tex_h = td.height.max(1) as f32;
    let s_vec = Vec3::new(ti.tex_s[0], ti.tex_s[1], ti.tex_s[2]);
    let t_vec = Vec3::new(ti.tex_t[0], ti.tex_t[1], ti.tex_t[2]);
    let lm_s_vec = Vec3::new(ti.lm_s[0], ti.lm_s[1], ti.lm_s[2]);
    let lm_t_vec = Vec3::new(ti.lm_t[0], ti.lm_t[1], ti.lm_t[2]);

    let inv_segs = 1.0 / ((side - 1) as f32);
    let mut positions = Vec::with_capacity(vert_count);
    let mut base_positions = Vec::with_capacity(vert_count);
    let mut alphas = Vec::with_capacity(vert_count);

    for r in 0..side {
        let v_frac = r as f32 * inv_segs;
        let edge_l = c0.lerp(c1, v_frac);
        let edge_r = c3.lerp(c2, v_frac);
        for c in 0..side {
            let u_frac = c as f32 * inv_segs;
            let base_p = edge_l.lerp(edge_r, u_frac);
            let dv = dispverts[dv_start + r * side + c];
            let disp_p = base_p + dv.vec * dv.dist;
            base_positions.push(base_p);
            positions.push(disp_p);
            alphas.push((dv.alpha / 255.0).clamp(0.0, 1.0));
        }
    }

    // Compute smooth per-vertex normals from adjacent displaced grid quads
    let mut normals = vec![Vec3::ZERO; vert_count];
    let mut tri_indices = Vec::with_capacity((side - 1) * (side - 1) * 6);
    for r in 0..(side - 1) {
        for c in 0..(side - 1) {
            let i00 = r * side + c;
            let i10 = (r + 1) * side + c;
            let i01 = r * side + (c + 1);
            let i11 = (r + 1) * side + (c + 1);

            // Source checkerboard triangulation ensures consistent fold diagonals across patches
            let tris = if (r + c) % 2 == 0 {
                [[i00, i01, i10], [i01, i11, i10]]
            } else {
                [[i00, i01, i11], [i00, i11, i10]]
            };

            for [a, b, d] in tris {
                let p0 = positions[a];
                let p1 = positions[b];
                let p2 = positions[d];
                let n = (p1 - p0).cross(p2 - p0);
                normals[a] += n;
                normals[b] += n;
                normals[d] += n;
                tri_indices.push(a as u32);
                tri_indices.push(b as u32);
                tri_indices.push(d as u32);

                if let Some(col_out) = out_collision.as_deref_mut() {
                    if let Some(ct) = CollisionTri::new(p0, p1, p2, mat.surface_friction) {
                        col_out.push(ct);
                    }
                }
            }
        }
    }

    let first_v = out_verts.len() as u32;
    let mut center_acc = Vec3::ZERO;
    for i in 0..vert_count {
        let wp = positions[i];
        let bp = base_positions[i];
        center_acc += wp;
        let n = normals[i].normalize_or_zero();
        let n = if n.length_squared() < 0.25 { Vec3::Z } else { n };

        let mut tangent_dir = s_vec - n * n.dot(s_vec);
        if tangent_dir.length_squared() > 1e-8 {
            tangent_dir = tangent_dir.normalize();
        } else {
            let ref_axis = if n.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
            tangent_dir = ref_axis.cross(n).normalize();
        }
        let bitangent_ref = t_vec - n * n.dot(t_vec);
        let handedness = if n.cross(tangent_dir).dot(bitangent_ref) < 0.0 {
            -1.0
        } else {
            1.0
        };

        let u = (bp.dot(s_vec) + ti.tex_s[3]) / tex_w;
        let v = (bp.dot(t_vec) + ti.tex_t[3]) / tex_h;

        let (lm_u, lm_v) = if let Some(rect) = lm_rect {
            let ls = bp.dot(lm_s_vec) + ti.lm_s[3] - face.lm_mins[0] as f32;
            let lt = bp.dot(lm_t_vec) + ti.lm_t[3] - face.lm_mins[1] as f32;
            (
                rect.x as f32 + ls.clamp(0.0, rect.w as f32 - 1.0) + 0.5,
                rect.y as f32 + lt.clamp(0.0, rect.h as f32 - 1.0) + 0.5,
            )
        } else {
            (0.5, 0.5)
        };

        out_verts.push(BspVertex {
            position: wp.to_array(),
            normal: n.to_array(),
            tangent: [tangent_dir.x, tangent_dir.y, tangent_dir.z, handedness],
            uv: [u, v],
            lm_uv: [lm_u, lm_v],
            color_blend: [1.0, 1.0, 1.0, alphas[i]],
        });
    }

    let shifted: Vec<u32> = tri_indices.into_iter().map(|i| first_v + i).collect();
    if mat.translucent {
        out_translucent.push(BspTranslucentFace {
            material_idx: mat_idx,
            center: center_acc / (vert_count as f32),
            indices: shifted,
            entity_group: None,
            entity_id: None,
            base_alpha: mat.alpha,
            clusters: clusters.to_vec(),
        });
    } else {
        out_opaque
            .entry((None, clusters.to_vec(), mat_idx))
            .or_default()
            .extend(shifted);
    }
}

// ── Face emission ────────────────────────────────────────────────────────────────────────────

struct FaceGeomCtx<'a> {
    planes: &'a [Plane],
    verts: &'a [Vec3],
    edges: &'a [[u16; 2]],
    surfedges: &'a [i32],
    vert_normals: &'a [Vec3],
    vert_normal_indices: &'a [u16],
    face_vni_offsets: &'a [usize],
    texinfos: &'a [RawTexInfo],
    texdatas: &'a [RawTexData],
    tex_strings: &'a [String],
    materials: &'a [BspMaterial],
    lighting_lump: &'a [u8],
}

#[allow(clippy::too_many_arguments)]
fn emit_face(
    ctx: &FaceGeomCtx<'_>,
    lm_builder: &mut LightmapAtlasBuilder,
    face_idx: usize,
    face: &RawFace,
    origin_offset: Vec3,
    entity_group: Option<&str>,
    entity_id: Option<u32>,
    alpha_override: Option<f32>,
    clusters: &[u16],
    out_verts: &mut Vec<BspVertex>,
    out_sky_mask: Option<&mut HashMap<Vec<u16>, Vec<u32>>>,
    out_opaque: &mut HashMap<(Option<u32>, Vec<u16>, usize), Vec<u32>>,
    out_translucent: &mut Vec<BspTranslucentFace>,
) {
    let numedges = face.numedges as usize;
    if numedges < 3 {
        return;
    }
    let Some(ti) = ctx.texinfos.get(face.texinfo as usize) else {
        return;
    };
    if (ti.flags & (SURF_NODRAW | SURF_HINT | SURF_SKIP)) != 0 {
        return;
    }
    let mat_idx = ti.texdata as usize;
    let Some(td) = ctx.texdatas.get(mat_idx) else {
        return;
    };
    let mat_name = ctx
        .tex_strings
        .get(td.name_id)
        .map(|s| s.as_str())
        .unwrap_or("");

    let is_sky_face = (ti.flags & (SURF_SKY | SURF_SKY2D)) != 0
        || mat_name.eq_ignore_ascii_case("tools/toolsskybox")
        || mat_name.eq_ignore_ascii_case("tools/toolsskybox2d");
    if is_sky_face {
        let Some(sky_mask_map) = out_sky_mask else {
            return;
        };
        let first_v = out_verts.len() as u32;
        for k in 0..numedges {
            let se_idx = (face.firstedge as usize) + k;
            let Some(&se) = ctx.surfedges.get(se_idx) else {
                out_verts.truncate(first_v as usize);
                return;
            };
            let v_idx = if se >= 0 {
                ctx.edges[se as usize][0] as usize
            } else {
                ctx.edges[(-se) as usize][1] as usize
            };
            let Some(&local_pos) = ctx.verts.get(v_idx) else {
                out_verts.truncate(first_v as usize);
                return;
            };
            let world_pos = local_pos + origin_offset;
            out_verts.push(BspVertex {
                position: world_pos.to_array(),
                normal: [0.0, 0.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
                uv: [0.0, 0.0],
                lm_uv: [0.0, 0.0],
                color_blend: [1.0, 1.0, 1.0, 0.0],
            });
        }
        let dst = sky_mask_map.entry(clusters.to_vec()).or_default();
        for i in 1..(numedges - 1) {
            dst.push(first_v);
            dst.push(first_v + (i as u32) + 1);
            dst.push(first_v + (i as u32));
        }
        return;
    }

    if is_invisible_tool_material(mat_name) {
        return;
    }
    let Some(mat) = ctx.materials.get(mat_idx) else {
        return;
    };

    let face_plane = ctx
        .planes
        .get(face.planenum as usize)
        .copied()
        .unwrap_or(Plane::new(Vec3::Z, 0.0));
    let default_normal = face_plane.normal.normalize_or_zero();

    // Allocate lightmap rectangle for lightmapped faces
    let lm_rect: Option<LightmapRect> = if mat.is_lightmapped && face.lightofs >= 0 {
        let lw = (face.lm_size[0] + 1).max(1) as u32;
        let lh = (face.lm_size[1] + 1).max(1) as u32;
        let is_bump = (ti.flags & SURF_BUMPLIGHT) != 0;
        lm_builder.add_face(ctx.lighting_lump, face.lightofs, lw, lh, is_bump)
    } else {
        None
    };

    let tex_w = td.width.max(1) as f32;
    let tex_h = td.height.max(1) as f32;
    let s_vec = Vec3::new(ti.tex_s[0], ti.tex_s[1], ti.tex_s[2]);
    let t_vec = Vec3::new(ti.tex_t[0], ti.tex_t[1], ti.tex_t[2]);
    let lm_s_vec = Vec3::new(ti.lm_s[0], ti.lm_s[1], ti.lm_s[2]);
    let lm_t_vec = Vec3::new(ti.lm_t[0], ti.lm_t[1], ti.lm_t[2]);

    let first_v = out_verts.len() as u32;
    let mut center_acc = Vec3::ZERO;
    let vni_base = ctx.face_vni_offsets.get(face_idx).copied().unwrap_or(0);

    for k in 0..numedges {
        let se_idx = (face.firstedge as usize) + k;
        let Some(&se) = ctx.surfedges.get(se_idx) else {
            return;
        };
        let v_idx = if se >= 0 {
            ctx.edges[se as usize][0] as usize
        } else {
            ctx.edges[(-se) as usize][1] as usize
        };
        let Some(&local_pos) = ctx.verts.get(v_idx) else {
            return;
        };
        let world_pos = local_pos + origin_offset;
        center_acc += world_pos;

        let n = ctx
            .vert_normal_indices
            .get(vni_base + k)
            .and_then(|&ni| ctx.vert_normals.get(ni as usize))
            .copied()
            .filter(|v| v.length_squared() > 0.5)
            .map(|v| v.normalize())
            .unwrap_or(default_normal);

        let mut tangent_dir = s_vec - n * n.dot(s_vec);
        if tangent_dir.length_squared() > 1e-8 {
            tangent_dir = tangent_dir.normalize();
        } else {
            let ref_axis = if n.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
            tangent_dir = ref_axis.cross(n).normalize();
        }
        let bitangent_ref = t_vec - n * n.dot(t_vec);
        let handedness = if n.cross(tangent_dir).dot(bitangent_ref) < 0.0 {
            -1.0
        } else {
            1.0
        };

        let u = (local_pos.dot(s_vec) + ti.tex_s[3]) / tex_w;
        let v = (local_pos.dot(t_vec) + ti.tex_t[3]) / tex_h;

        let (lm_u, lm_v) = if let Some(rect) = lm_rect {
            let ls = local_pos.dot(lm_s_vec) + ti.lm_s[3] - face.lm_mins[0] as f32;
            let lt = local_pos.dot(lm_t_vec) + ti.lm_t[3] - face.lm_mins[1] as f32;
            (
                rect.x as f32 + ls.clamp(0.0, rect.w as f32 - 1.0) + 0.5,
                rect.y as f32 + lt.clamp(0.0, rect.h as f32 - 1.0) + 0.5,
            )
        } else {
            (0.5, 0.5)
        };

        out_verts.push(BspVertex {
            position: world_pos.to_array(),
            normal: n.to_array(),
            tangent: [tangent_dir.x, tangent_dir.y, tangent_dir.z, handedness],
            uv: [u, v],
            lm_uv: [lm_u, lm_v],
            color_blend: [1.0, 1.0, 1.0, 0.0],
        });
    }

    // Source VBSP surfedges are wound CW around +plane.normal; emit CCW triangles: (0, i+1, i).
    let mut face_indices = Vec::with_capacity((numedges - 2) * 3);
    for i in 1..(numedges - 1) {
        face_indices.push(first_v);
        face_indices.push(first_v + (i as u32) + 1);
        face_indices.push(first_v + (i as u32));
    }

    let is_translucent = !mat.alpha_test
        && (mat.translucent
            || (ti.flags & SURF_TRANS) != 0
            || alpha_override.is_some()
            || entity_group.is_some());

    if is_translucent {
        let base_alpha = alpha_override.unwrap_or(mat.alpha);
        out_translucent.push(BspTranslucentFace {
            material_idx: mat_idx,
            center: center_acc / (numedges as f32),
            indices: face_indices,
            entity_group: entity_group.map(str::to_string),
            entity_id,
            base_alpha,
            clusters: clusters.to_vec(),
        });
    } else {
        out_opaque
            .entry((entity_id, clusters.to_vec(), mat_idx))
            .or_default()
            .extend(face_indices);
    }
}

// ── Materials & 2D Skybox ────────────────────────────────────────────────────────────────────

fn player_friction(prop: Option<&str>) -> f32 {
    let friction: f32 = match prop {
        Some("metal_bouncy") => 0.0,
        Some("ice" | "slipperymetal" | "slipperyslime") => 0.1,
        Some("snow") => 0.35,
        Some("gravel" | "pottery" | "glassbottle") => 0.4,
        Some("glass") => 0.5,
        Some("mud") => 0.6,
        _ => 0.8,
    };
    (1.25 * friction).min(1.0)
}

fn build_material(
    assets: &LayeredAssets<'_>,
    mat_name: &str,
    reflectivity: [f32; 3],
    provenance: &mut AssetProvenance,
) -> BspMaterial {
    let norm = normalize_pak_path(mat_name);
    let is_tool = is_invisible_tool_material(&norm) || norm.starts_with("tools/");
    let parsed = load_vmt(assets, mat_name);

    let is_white_light = norm == "lights/white001" || norm.starts_with("lights/");
    let is_water_name = norm.contains("water");

    let mut is_lightmapped = parsed.as_ref().map_or(!is_white_light && norm != "tools/toolsblack", |v| {
        matches!(
            v.shader.as_str(),
            "lightmappedgeneric" | "worldvertextransition" | "lightmappedreflective"
        )
    });
    if norm == "tools/toolsblack" || is_white_light {
        is_lightmapped = false;
    }

    let mut alpha = parsed.as_ref().map(|v| v.alpha).unwrap_or(1.0);
    let mut translucent = parsed.as_ref().is_some_and(|v| v.translucent);
    let mut alpha_test = parsed.as_ref().is_some_and(|v| v.alpha_test);
    let alpha_test_ref = parsed.as_ref().map(|v| v.alpha_test_ref).unwrap_or(0.5);
    let self_illum = parsed.as_ref().is_some_and(|v| v.self_illum) || is_white_light;
    let additive = parsed.as_ref().is_some_and(|v| v.additive);
    let no_cull = parsed.as_ref().is_some_and(|v| v.no_cull) || alpha_test;
    let is_water = parsed.as_ref().is_some_and(|v| v.is_water) || is_water_name;
    let color_tint = parsed
        .as_ref()
        .map(|v| v.color_tint)
        .unwrap_or([1.0, 1.0, 1.0]);
    let detail_scale = parsed.as_ref().map(|v| v.detail_scale).unwrap_or(7.345);
    let detail_blend_factor = parsed
        .as_ref()
        .map(|v| v.detail_blend_factor)
        .unwrap_or(0.6);
    let mut scroll_rate_uv = parsed
        .as_ref()
        .map(|v| v.scroll_rate_uv)
        .unwrap_or([0.0, 0.0]);
    let no_fog = parsed.as_ref().is_some_and(|v| v.no_fog);
    let surface_prop = parsed
        .as_ref()
        .map(|v| v.surface_prop.as_str())
        .unwrap_or("");

    if is_water {
        translucent = true;
        if alpha >= 0.999 {
            alpha = 0.78;
        }
        if scroll_rate_uv == [0.0, 0.0] {
            scroll_rate_uv = [0.04, 0.03];
        }
    }

    let base_tex_path = parsed
        .as_ref()
        .and_then(|v| v.base_texture.clone())
        .unwrap_or_else(|| norm.clone());

    let mut proc_normal: Option<DecodedTexture> = None;
    let base_decoded = if let Some((tex, src)) = assets.decode_vtf_cached(&base_tex_path) {
        if !is_tool {
            match src {
                AssetSource::Loose => provenance.materials_from_loose += 1,
                AssetSource::Pak => provenance.materials_from_pak += 1,
                AssetSource::Vpk => provenance.materials_from_vpk += 1,
            }
        }
        tex
    } else if is_water {
        // Water VMTs often omit $basetexture (relying on $normalmap + $fogcolor); generate clean tinted water
        if !is_tool && parsed.is_some() {
            provenance.materials_from_vpk += 1;
        }
        let tint = parsed
            .as_ref()
            .and_then(|v| v.water_fog_color)
            .unwrap_or([0.12, 0.30, 0.38]);
        let (tex, _, _) = synthesize_procedural_material(mat_name, "water", tint);
        tex
    } else if is_white_light {
        solid_texture([255, 255, 255, 255])
    } else {
        if !is_tool {
            provenance.materials_procedural += 1;
            if provenance.missing_materials.len() < 40 {
                provenance.missing_materials.push(norm.clone());
            }
        }
        let (tex, norm_opt, is_grate) =
            synthesize_procedural_material(mat_name, surface_prop, reflectivity);
        proc_normal = norm_opt;
        if is_grate {
            alpha_test = true;
            translucent = false;
        }
        tex
    };

    // Secondary texture for WorldVertexTransition displacements (`$basetexture2`)
    let base_texture2 = parsed
        .as_ref()
        .and_then(|v| v.base_texture2.as_deref())
        .map(|p2| {
            let decoded = assets
                .decode_vtf_cached(p2)
                .map(|(t, _)| t)
                .unwrap_or_else(|| {
                    synthesize_procedural_material(p2, "", reflectivity).0
                });
            BspTextureData {
                width: decoded.width,
                height: decoded.height,
                rgba: decoded.rgba,
                srgb: true,
            }
        });

    let detail_texture = parsed
        .as_ref()
        .and_then(|v| v.detail_texture.as_deref())
        .and_then(|p| assets.decode_vtf_cached(p))
        .map(|(t, _)| BspTextureData {
            width: t.width,
            height: t.height,
            rgba: t.rgba,
            srgb: false,
        });

    // Normal map from `$bumpmap` VMT or procedural fallback
    let normal_texture = parsed
        .as_ref()
        .and_then(|v| v.bump_map.as_deref())
        .and_then(|p| assets.decode_vtf_cached(p))
        .map(|(t, _)| BspTextureData {
            width: t.width,
            height: t.height,
            rgba: t.rgba,
            srgb: false,
        })
        .or_else(|| {
            proc_normal.map(|t| BspTextureData {
                width: t.width,
                height: t.height,
                rgba: t.rgba,
                srgb: false,
            })
        });

    BspMaterial {
        surface_friction: player_friction(parsed.as_ref().map(|v| v.surface_prop.as_str())),
        name: mat_name.to_string(),
        base_texture: BspTextureData {
            width: base_decoded.width,
            height: base_decoded.height,
            rgba: base_decoded.rgba,
            srgb: true,
        },
        base_texture2,
        detail_texture,
        normal_texture,
        is_lightmapped,
        has_bumplight: false,
        alpha,
        translucent,
        alpha_test,
        alpha_test_ref,
        self_illum,
        additive,
        no_cull,
        is_water,
        color_tint,
        detail_scale,
        detail_blend_factor,
        scroll_rate_uv,
        no_fog,
    }
}

/// Loads a 6-sided Source 2D skybox (`[bk, dn, ft, lf, rt, up]`) + fallback clear color.
fn load_2d_skybox(
    entities: &[BspEntity],
    assets: &LayeredAssets<'_>,
) -> (Option<[BspTextureData; 6]>, [f32; 3]) {
    let skyname = entities
        .iter()
        .find(|e| e.classname().eq_ignore_ascii_case("worldspawn"))
        .and_then(|ws| ws.get("skyname"))
        .unwrap_or("blacksky")
        .trim();

    let suffixes = ["bk", "dn", "ft", "lf", "rt", "up"];
    let mut loaded: Vec<BspTextureData> = Vec::with_capacity(6);

    for suf in suffixes {
        let vmt_name = format!("skybox/{skyname}{suf}");
        let tex_path = load_vmt(assets, &vmt_name)
            .and_then(|v| v.base_texture)
            .unwrap_or_else(|| vmt_name.clone());
        if let Some((tex, _)) = assets.decode_vtf_cached(&tex_path) {
            loaded.push(BspTextureData {
                width: tex.width,
                height: tex.height,
                rgba: tex.rgba,
                srgb: true,
            });
        } else {
            break;
        }
    }

    if loaded.len() == 6 {
        let up = &loaded[5];
        let clear = if up.rgba.len() >= 4 {
            [
                (up.rgba[0] as f32 / 255.0).powf(2.2),
                (up.rgba[1] as f32 / 255.0).powf(2.2),
                (up.rgba[2] as f32 / 255.0).powf(2.2),
            ]
        } else {
            [0.0, 0.0, 0.0]
        };
        let arr: [BspTextureData; 6] = loaded.try_into().ok().unwrap();
        return (Some(arr), clear);
    }

    (None, [0.0, 0.0, 0.0])
}

fn is_invisible_tool_material(name: &str) -> bool {
    let lc = name.trim().to_ascii_lowercase();
    matches!(
        lc.as_str(),
        "tools/toolsnodraw"
            | "tools/toolstrigger"
            | "tools/toolsinvisible"
            | "tools/toolsclip"
            | "tools/toolsplayerclip"
            | "tools/toolsskybox"
            | "tools/toolsskybox2d"
            | "tools/toolshint"
            | "tools/toolsskip"
            | "tools/toolsareaportal"
            | "tools/toolsoccluder"
    )
}

fn flatten_opaque_batches(
    by_key: HashMap<(Option<u32>, Vec<u16>, usize), Vec<u32>>,
) -> (Vec<u32>, Vec<BspDrawBatch>) {
    let mut entries: Vec<((Option<u32>, Vec<u16>, usize), Vec<u32>)> =
        by_key.into_iter().collect();
    entries.sort_by(|a, b| {
        a.0 .0
            .cmp(&b.0 .0)
            .then_with(|| a.0 .2.cmp(&b.0 .2))
            .then_with(|| a.0 .1.cmp(&b.0 .1))
    });
    let mut all_indices = Vec::new();
    let mut batches = Vec::with_capacity(entries.len());
    for ((entity_id, clusters, mat_idx), indices) in entries {
        if indices.is_empty() {
            continue;
        }
        let first_index = all_indices.len() as u32;
        all_indices.extend_from_slice(&indices);
        batches.push(BspDrawBatch {
            material_idx: mat_idx,
            first_index,
            index_count: indices.len() as u32,
            entity_id,
            clusters,
        });
    }
    (all_indices, batches)
}

fn flatten_sky_mask_batches(
    by_clusters: HashMap<Vec<u16>, Vec<u32>>,
) -> (Vec<u32>, Vec<BspDrawBatch>) {
    let mut entries: Vec<(Vec<u16>, Vec<u32>)> = by_clusters.into_iter().collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut all_indices = Vec::new();
    let mut batches = Vec::with_capacity(entries.len());
    for (clusters, indices) in entries {
        if indices.is_empty() {
            continue;
        }
        let first_index = all_indices.len() as u32;
        all_indices.extend_from_slice(&indices);
        batches.push(BspDrawBatch {
            material_idx: 0,
            first_index,
            index_count: indices.len() as u32,
            entity_id: None,
            clusters,
        });
    }
    (all_indices, batches)
}

fn parse_vis_data(
    vis_lump: &[u8],
    planes: &[Plane],
    nodes: &[RawNode],
    leafs: &[RawLeaf],
    headnode: i32,
) -> Option<BspVisData> {
    if vis_lump.len() < 4 {
        return None;
    }
    let num_clusters = read_i32(vis_lump, 0);
    if num_clusters <= 0 {
        return None;
    }
    let num_clusters = num_clusters as usize;
    let header_len = 4usize.checked_add(num_clusters.checked_mul(8)?)?;
    if header_len > vis_lump.len() {
        return None;
    }

    let words_per_cluster = num_clusters.div_ceil(64).max(1);
    let mut pvs_bits = vec![0u64; num_clusters * words_per_cluster];

    for c in 0..num_clusters {
        let pvs_ofs = read_i32(vis_lump, 4 + c * 8);
        let row_base = c * words_per_cluster;
        pvs_bits[row_base + (c >> 6)] |= 1u64 << (c & 63);
        if pvs_ofs < 0 || (pvs_ofs as usize) >= vis_lump.len() {
            continue;
        }
        let mut cursor = pvs_ofs as usize;
        let mut bit_idx = 0usize;
        while bit_idx < num_clusters && cursor < vis_lump.len() {
            let b = vis_lump[cursor];
            cursor += 1;
            if b == 0 {
                if cursor >= vis_lump.len() {
                    break;
                }
                let run = vis_lump[cursor] as usize;
                cursor += 1;
                bit_idx = bit_idx.saturating_add(run * 8);
            } else {
                for bit in 0..8 {
                    if (b & (1u8 << bit)) != 0 {
                        let target = bit_idx + bit;
                        if target < num_clusters {
                            pvs_bits[row_base + (target >> 6)] |= 1u64 << (target & 63);
                        }
                    }
                }
                bit_idx += 8;
            }
        }
    }

    Some(BspVisData {
        planes: planes
            .iter()
            .map(|p| [p.normal.x, p.normal.y, p.normal.z, p.dist])
            .collect(),
        nodes: nodes
            .iter()
            .map(|n| BspVisNode {
                planenum: n.planenum.max(0) as u32,
                children: n.children,
            })
            .collect(),
        leaf_clusters: leafs.iter().map(|l| l.cluster).collect(),
        headnode,
        num_clusters,
        words_per_cluster,
        pvs_bits,
    })
}

fn collect_aabb_clusters(
    nodes: &[RawNode],
    planes: &[Plane],
    leafs: &[RawLeaf],
    headnode: i32,
    mins: Vec3,
    maxs: Vec3,
    exclude_area: Option<u16>,
) -> Vec<u16> {
    let mut clusters = Vec::new();
    let mut stack = vec![headnode];
    while let Some(idx) = stack.pop() {
        if idx < 0 {
            let leaf_idx = (-(idx + 1)) as usize;
            if let Some(lf) = leafs.get(leaf_idx) {
                if exclude_area.is_some_and(|ea| lf.area == ea) {
                    continue;
                }
                if lf.cluster >= 0 {
                    let cid = lf.cluster as u16;
                    if !clusters.contains(&cid) {
                        clusters.push(cid);
                    }
                }
            }
            continue;
        }
        let Some(n) = nodes.get(idx as usize) else {
            continue;
        };
        let Some(pl) = planes.get(n.planenum as usize) else {
            continue;
        };
        let max_pt = Vec3::new(
            if pl.normal.x >= 0.0 { maxs.x } else { mins.x },
            if pl.normal.y >= 0.0 { maxs.y } else { mins.y },
            if pl.normal.z >= 0.0 { maxs.z } else { mins.z },
        );
        let min_pt = Vec3::new(
            if pl.normal.x >= 0.0 { mins.x } else { maxs.x },
            if pl.normal.y >= 0.0 { mins.y } else { maxs.y },
            if pl.normal.z >= 0.0 { mins.z } else { maxs.z },
        );
        if pl.distance_to(max_pt) >= -1.0 {
            stack.push(n.children[0]);
        }
        if pl.distance_to(min_pt) <= 1.0 {
            stack.push(n.children[1]);
        }
    }
    clusters.sort_unstable();
    clusters
}

fn find_leaf(nodes: &[RawNode], planes: &[Plane], headnode: i32, pt: Vec3) -> Option<usize> {
    let mut idx = headnode;
    for _ in 0..4096 {
        if idx < 0 {
            return Some((-(idx + 1)) as usize);
        }
        let n = nodes.get(idx as usize)?;
        let pl = planes.get(n.planenum as usize)?;
        idx = if pl.distance_to(pt) >= 0.0 {
            n.children[0]
        } else {
            n.children[1]
        };
    }
    None
}

fn collect_model_brushes(
    nodes: &[RawNode],
    leafs: &[RawLeaf],
    leafbrushes: &[u16],
    headnode: i32,
    exclude_area: Option<u16>,
) -> Vec<usize> {
    let mut seen = HashSet::new();
    let mut stack = vec![headnode];
    while let Some(idx) = stack.pop() {
        if idx >= 0 {
            if let Some(n) = nodes.get(idx as usize) {
                stack.push(n.children[0]);
                stack.push(n.children[1]);
            }
        } else {
            let leaf_idx = (-(idx + 1)) as usize;
            if let Some(lf) = leafs.get(leaf_idx) {
                if exclude_area.is_some_and(|ea| lf.area == ea) {
                    continue;
                }
                let start = lf.first_leaf_brush as usize;
                let end = (start + lf.num_leaf_brushes as usize).min(leafbrushes.len());
                for &bi in &leafbrushes[start..end] {
                    seen.insert(bi as usize);
                }
            }
        }
    }
    let mut out: Vec<usize> = seen.into_iter().collect();
    out.sort_unstable();
    out
}

#[allow(clippy::too_many_arguments)]
fn collect_entity_brushes(
    nodes: &[RawNode],
    leafs: &[RawLeaf],
    leafbrushes: &[u16],
    raw_brushes: &[RawBrush],
    raw_brushsides: &[RawBrushSide],
    planes: &[Plane],
    headnode: i32,
    origin: Vec3,
) -> Vec<SolidBrush> {
    let ids = collect_model_brushes(nodes, leafs, leafbrushes, headnode, None);
    let mut out = Vec::with_capacity(ids.len());
    for bi in ids {
        if let Some(rb) = raw_brushes.get(bi) {
            if let Some(sb) = compile_bsp_brush(rb, raw_brushsides, planes, origin) {
                out.push(sb);
            }
        }
    }
    out
}

fn compile_bsp_brush(
    rb: &RawBrush,
    brushsides: &[RawBrushSide],
    planes: &[Plane],
    origin_offset: Vec3,
) -> Option<SolidBrush> {
    let fs = rb.firstside.max(0) as usize;
    let ns = rb.numsides.max(0) as usize;
    if ns < 4 || fs + ns > brushsides.len() {
        return None;
    }

    let mut brush_planes = Vec::with_capacity(ns);
    let mut min = Vec3::splat(f32::NEG_INFINITY);
    let mut max = Vec3::splat(f32::INFINITY);

    for side in &brushsides[fs..fs + ns] {
        let Some(&pl) = planes.get(side.planenum as usize) else {
            continue;
        };
        let mut shifted = Plane::new(pl.normal, pl.dist + pl.normal.dot(origin_offset));
        shifted.surface_friction = side.surface_friction;
        if shifted.normal.x > 0.9999 {
            max.x = max.x.min(shifted.dist);
        } else if shifted.normal.x < -0.9999 {
            min.x = min.x.max(-shifted.dist);
        } else if shifted.normal.y > 0.9999 {
            max.y = max.y.min(shifted.dist);
        } else if shifted.normal.y < -0.9999 {
            min.y = min.y.max(-shifted.dist);
        } else if shifted.normal.z > 0.9999 {
            max.z = max.z.min(shifted.dist);
        } else if shifted.normal.z < -0.9999 {
            min.z = min.z.max(-shifted.dist);
        }
        brush_planes.push(shifted);
    }

    if !min.is_finite()
        || !max.is_finite()
        || min.x > max.x + 0.1
        || min.y > max.y + 0.1
        || min.z > max.z + 0.1
    {
        return None;
    }

    Some(SolidBrush {
        planes: brush_planes,
        bounds: Aabb::new(min, max),
    })
}

fn combine_bounds(brushes: &[SolidBrush]) -> Aabb {
    let mut acc = Aabb::empty();
    for b in brushes {
        acc.expand_point(b.bounds.min);
        acc.expand_point(b.bounds.max);
    }
    acc
}

fn parse_entities(text: &str) -> Vec<BspEntity> {
    let mut entities = Vec::new();
    let mut current: Option<Vec<(String, String)>> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line == "{" {
            current = Some(Vec::new());
        } else if line == "}" {
            if let Some(pairs) = current.take() {
                entities.push(BspEntity { pairs });
            }
        } else if let Some(pairs) = current.as_mut() {
            if let Some((k, v)) = parse_quoted_pair(line) {
                pairs.push((k, v));
            }
        }
    }

    entities
}

fn parse_quoted_pair(line: &str) -> Option<(String, String)> {
    let mut parts = Vec::with_capacity(2);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '"' {
            let mut s = String::new();
            for ch in chars.by_ref() {
                if ch == '"' {
                    break;
                }
                s.push(ch);
            }
            parts.push(s);
            if parts.len() == 2 {
                break;
            }
        }
    }
    if parts.len() == 2 {
        Some((parts.remove(0), parts.remove(0)))
    } else {
        None
    }
}

fn parse_vec3(s: &str) -> Vec3 {
    let mut it = s
        .split_whitespace()
        .filter_map(|t| t.parse::<f32>().ok());
    Vec3::new(
        it.next().unwrap_or(0.0),
        it.next().unwrap_or(0.0),
        it.next().unwrap_or(0.0),
    )
}

fn parse_angles(s: &str) -> (f32, f32, f32) {
    let v = parse_vec3(s);
    (v.x, v.y, v.z)
}

fn parse_color_255(s: &str) -> [f32; 3] {
    let v = parse_vec3(s);
    [
        (v.x / 255.0).clamp(0.0, 1.0),
        (v.y / 255.0).clamp(0.0, 1.0),
        (v.z / 255.0).clamp(0.0, 1.0),
    ]
}

#[inline]
fn read_u16(buf: &[u8], ofs: usize) -> u16 {
    u16::from_le_bytes([buf[ofs], buf[ofs + 1]])
}

#[inline]
fn read_i16(buf: &[u8], ofs: usize) -> i16 {
    i16::from_le_bytes([buf[ofs], buf[ofs + 1]])
}

#[inline]
fn read_i32(buf: &[u8], ofs: usize) -> i32 {
    i32::from_le_bytes([buf[ofs], buf[ofs + 1], buf[ofs + 2], buf[ofs + 3]])
}

#[inline]
fn read_f32(buf: &[u8], ofs: usize) -> f32 {
    f32::from_le_bytes([buf[ofs], buf[ofs + 1], buf[ofs + 2], buf[ofs + 3]])
}
