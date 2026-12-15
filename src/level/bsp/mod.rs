pub mod lightmap;
pub mod vmt;
pub mod vtf;
pub mod zip;

use self::lightmap::{BspLightmapAtlas, LightmapAtlasBuilder, LightmapRect};
use self::vmt::load_vmt;
use self::vtf::{decode_vtf, solid_texture, synthesize_concretefloor039a, DecodedTexture};
use self::zip::{normalize_pak_path, PakZip};
use crate::level::{
    Aabb, ActivatorFilter, Level, Plane, SolidBrush, SpawnPoint, TeleportDest, TriggerZone,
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
const LUMP_VERTNORMALS: usize = 30;
const LUMP_VERTNORMALINDICES: usize = 31;
const LUMP_PAKFILE: usize = 40;
const LUMP_TEXDATA_STRING_DATA: usize = 43;
const LUMP_TEXDATA_STRING_TABLE: usize = 44;
const LUMP_LIGHTING_HDR: usize = 53;
const LUMP_FACES_HDR: usize = 58;

// Source Engine SURF_* flags
const SURF_SKY: i32 = 0x0004;
const SURF_NODRAW: i32 = 0x0080;
const SURF_HINT: i32 = 0x0100;
const SURF_SKIP: i32 = 0x0200;
const SURF_TRANS: i32 = 0x0010;
const SURF_BUMPLIGHT: i32 = 0x0800;

// Source Engine MASK_PLAYERSOLID contents bits
const CONTENTS_SOLID: i32 = 0x0000_0001;
const CONTENTS_WINDOW: i32 = 0x0000_0002;
const CONTENTS_GRATE: i32 = 0x0000_0008;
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
    surface_friction: f32,
    pub name: String,
    pub base_texture: BspTextureData,
    pub detail_texture: Option<BspTextureData>,
    pub normal_texture: Option<BspTextureData>,
    pub is_lightmapped: bool,
    pub has_bumplight: bool,
    pub alpha: f32,
    pub translucent: bool,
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
}

#[derive(Debug, Clone)]
pub struct BspTranslucentFace {
    pub material_idx: usize,
    pub center: Vec3,
    pub indices: Vec<u32>,
    pub entity_group: Option<String>,
    pub base_alpha: f32,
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

#[derive(Debug, Clone)]
pub struct BspScene {
    pub sky_clear_color: [f32; 3],
    pub sky_camera: Option<SkyCamera>,
    pub materials: Vec<BspMaterial>,
    pub lightmap_atlas: BspLightmapAtlas,
    pub world_vertices: Vec<BspVertex>,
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
    lightofs: i32,
    lm_mins: [i32; 2],
    lm_size: [i32; 2],
}

#[derive(Debug, Clone, Copy)]
struct RawNode {
    planenum: i32,
    children: [i32; 2],
}

#[derive(Debug, Clone, Copy)]
struct RawLeaf {
    area: u16,
    first_leaf_face: u16,
    num_leaf_faces: u16,
    first_leaf_brush: u16,
    num_leaf_brushes: u16,
}

#[derive(Debug, Clone, Copy)]
struct RawModel {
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

pub fn load_bsp_level(path: &Path) -> Result<Level, String> {
    let data = std::fs::read(path)
        .map_err(|e| format!("Failed to read BSP file {}: {e}", path.display()))?;
    parse_bsp_bytes(path, &data)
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
    Some((
        crate::level::prettify_level_id(id),
        "Source BSP".to_string(),
        "Imported Source Engine VBSP course".to_string(),
    ))
}

pub fn parse_bsp_bytes(path: &Path, data: &[u8]) -> Result<Level, String> {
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
            lightofs: read_i32(chunk, 20),
            lm_mins: [read_i32(chunk, 28), read_i32(chunk, 32)],
            lm_size: [read_i32(chunk, 36), read_i32(chunk, 40)],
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
        let area_flags = read_i16(chunk, 6) as u16;
        leafs.push(RawLeaf {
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

    // 7. Parse embedded PAKFILE ZIP
    let pak = PakZip::parse(lump_slice(LUMP_PAKFILE))?;

    // 8. Build material table (one BspMaterial per TEXDATA entry)
    let (concrete_albedo, concrete_normal) = synthesize_concretefloor039a();
    let mut vtf_cache: HashMap<String, DecodedTexture> = HashMap::new();
    let mut materials = Vec::with_capacity(texdatas.len());

    for td in &texdatas {
        let mat_name = tex_strings
            .get(td.name_id)
            .cloned()
            .unwrap_or_default();
        let mat = build_material(
            &pak,
            &mat_name,
            td.reflectivity,
            &concrete_albedo,
            &concrete_normal,
            &mut vtf_cache,
        );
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

    // 9. Identify 3D skybox camera & BSP area
    let mut sky_camera = None;
    let mut sky_area: Option<u16> = None;
    for ent in &entities {
        if ent.classname().eq_ignore_ascii_case("sky_camera") {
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
            break;
        }
    }

    // Partition world model (*0) faces into 3D skybox faces vs main world faces
    let mut sky_face_set: HashSet<usize> = HashSet::new();
    if let Some(sa) = sky_area {
        for lf in &leafs {
            if lf.area == sa {
                let start = lf.first_leaf_face as usize;
                let end = (start + lf.num_leaf_faces as usize).min(leaffaces.len());
                for &fi in &leaffaces[start..end] {
                    sky_face_set.insert(fi as usize);
                }
            }
        }
    }

    // 10. Build lightmap atlas & triangulate faces
    let mut lm_builder = LightmapAtlasBuilder::new(256);

    let mut world_vertices: Vec<BspVertex> = Vec::new();
    let mut world_opaque_by_mat: HashMap<usize, Vec<u32>> = HashMap::new();
    let mut world_translucent_faces: Vec<BspTranslucentFace> = Vec::new();

    let mut sky_vertices: Vec<BspVertex> = Vec::new();
    let mut sky_opaque_by_mat: HashMap<usize, Vec<u32>> = HashMap::new();
    let mut sky_translucent_faces: Vec<BspTranslucentFace> = Vec::new();

    // Helper closure-style function inputs bundled in a context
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

    // World model (*0) faces
    if let Some(m0) = models.first() {
        let f_start = m0.firstface.max(0) as usize;
        let f_end = (f_start + m0.numfaces.max(0) as usize).min(faces.len());
        for fi in f_start..f_end {
            let f = &faces[fi];
            if sky_face_set.contains(&fi) {
                emit_face(
                    &geom_ctx,
                    &mut lm_builder,
                    fi,
                    f,
                    Vec3::ZERO,
                    None,
                    None,
                    &mut sky_vertices,
                    &mut sky_opaque_by_mat,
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
                    &mut world_vertices,
                    &mut world_opaque_by_mat,
                    &mut world_translucent_faces,
                );
            }
        }
    }

    // 11. Build collision brushes for worldspawn (excluding 3D skybox leaves)
    let mut solid_brushes = Vec::new();
    if let Some(m0) = models.first() {
        let world_brush_ids =
            collect_model_brushes(&nodes, &leafs, &leafbrushes, m0.headnode, sky_area);
        for bi in world_brush_ids {
            if let Some(rb) = raw_brushes.get(bi) {
                if (rb.contents & MASK_PLAYERSOLID) != 0 {
                    if let Some(sb) = compile_bsp_brush(rb, &raw_brushsides, &planes, Vec3::ZERO) {
                        solid_brushes.push(sb);
                    }
                }
            }
        }
    }

    // 12. Parse all gameplay & visual entities
    let mut spawn_candidates: Vec<SpawnPoint> = Vec::new();
    let mut teleport_dests: HashMap<String, TeleportDest> = HashMap::new();
    let mut activator_filters: HashMap<String, ActivatorFilter> = HashMap::new();
    let mut triggers: Vec<TriggerZone> = Vec::new();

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
        }
    }

    // Brush entities (visual & trigger)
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
                    &mut world_vertices,
                    &mut world_opaque_by_mat,
                    &mut world_translucent_faces,
                );
            }
        } else if cn.eq_ignore_ascii_case("func_brush") {
            let solidity = ent.get("Solidity").unwrap_or("0").trim();
            let start_disabled = ent.get("StartDisabled").unwrap_or("0").trim() == "1";
            if !start_disabled && solidity != "1" && solidity != "2" {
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
                solid_brushes.extend(ent_brushes);
            }

            let targetname = ent
                .get("targetname")
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty());
            let renderamt = ent
                .get("renderamt")
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(255.0);
            let rendermode = ent.get("rendermode").unwrap_or("0").trim();
            let alpha_override = if rendermode != "0" || renderamt < 254.5 {
                Some((renderamt / 255.0).clamp(0.0, 1.0))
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
                    alpha_override,
                    &mut world_vertices,
                    &mut world_opaque_by_mat,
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
            solid_brushes.extend(ent_brushes.clone());

            // Also render the button geometry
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
                    &mut world_vertices,
                    &mut world_opaque_by_mat,
                    &mut world_translucent_faces,
                );
            }

            // Expand button touch box slightly so walking up to/touching it activates it cleanly.
            let touch_bounds = Aabb::new(bounds.min - Vec3::splat(24.0), bounds.max + Vec3::splat(24.0));
            let touch_brush = make_aabb_brush(touch_bounds);
            let wait_secs = ent
                .get("wait")
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(108.0);
            triggers.push(TriggerZone {
                kind: ZoneKind::SecretButton { wait_secs },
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
            let targetname = ent
                .get("targetname")
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty());
            let filtername = ent
                .get("filtername")
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty());
            let start_disabled = ent.get("StartDisabled").unwrap_or("0").trim() == "1";

            // Detect surf_kitsune's Stage 9 (White) end portal (*36 -> "start") as the course Finish zone!
            let is_kitsune_finish = target_lc == "start"
                && bounds.min.x < -14000.0
                && bounds.min.y > 8000.0;
            if is_kitsune_finish {
                triggers.push(TriggerZone {
                    kind: ZoneKind::Finish,
                    brushes: ent_brushes.clone(),
                    bounds,
                });
            }

            triggers.push(TriggerZone {
                kind: ZoneKind::Teleport {
                    target: target_lc,
                    reset_velocity: false,
                    targetname,
                    start_disabled,
                    filtername,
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
            triggers.push(TriggerZone {
                kind: ZoneKind::Push {
                    dir: dir.normalize_or_zero(),
                    speed,
                },
                brushes: ent_brushes,
                bounds,
            });
        } else if cn.eq_ignore_ascii_case("trigger_multiple") {
            let filtername = ent
                .get("filtername")
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty());
            for out_val in ent.get_all("OnTrigger") {
                // Source entity I/O outputs use comma or 0x1b (ESC) separators:
                // "!activator,AddOutput,targetname X,0,-1"
                let parts: Vec<&str> = out_val.split([',', '\x1b']).collect();
                if parts.len() >= 3
                    && parts[0].eq_ignore_ascii_case("!activator")
                    && parts[1].eq_ignore_ascii_case("AddOutput")
                {
                    if let Some(rest) = parts[2].strip_prefix("targetname") {
                        let new_name = rest.trim().to_string();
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
                                kind: ZoneKind::SetActivatorName {
                                    name: new_name,
                                    filtername: filtername.clone(),
                                },
                                brushes: ent_brushes,
                                bounds,
                            });
                        }
                    }
                }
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

    // Pack opaque index batches cleanly by material
    let (world_opaque_indices, world_opaque_batches) = flatten_opaque_batches(world_opaque_by_mat);
    let (sky_opaque_indices, sky_opaque_batches) = flatten_opaque_batches(sky_opaque_by_mat);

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

    // Synthesize Start Zones for surf_kitsune (Spawn Room + Stage 1 Red starting platform)
    if id.eq_ignore_ascii_case("surf_kitsune") {
        let spawn_room = Aabb::new(
            Vec3::new(-512.0, -2032.0, 80.0),
            Vec3::new(512.0, -512.0, 544.0),
        );
        triggers.push(TriggerZone {
            kind: ZoneKind::Start,
            brushes: vec![make_aabb_brush(spawn_room)],
            bounds: spawn_room,
        });

        let stage1_red_start = Aabb::new(
            Vec3::new(-15888.0, -15360.0, 800.0),
            Vec3::new(-14832.0, -14816.0, 1120.0),
        );
        triggers.push(TriggerZone {
            kind: ZoneKind::Start,
            brushes: vec![make_aabb_brush(stage1_red_start)],
            bounds: stage1_red_start,
        });
    }

    let (name, author, description) = peek_bsp_metadata(path).unwrap_or_else(|| {
        (
            crate::level::prettify_level_id(&id),
            "Source BSP".to_string(),
            String::new(),
        )
    });

    // Determine 2D skybox clear color from skyname VTF if present (blacksky -> pure black)
    let sky_clear_color = compute_sky_clear_color(&entities, &pak);
    let secret_music_mp3 = pak.get("sound/tronlike/rbowtylenol.mp3").map(|b| b.to_vec());

    let bsp_scene = BspScene {
        sky_clear_color,
        sky_camera,
        materials,
        lightmap_atlas,
        world_vertices,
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
        spawn,
        solid_brushes,
        brush_bvh: Some(bvh),
        triggers,
        teleport_dests,
        activator_filters,
        vertices: Vec::new(),
        indices: Vec::new(),
        zone_vertices: Vec::new(),
        zone_indices: Vec::new(),
        bsp_scene: Some(bsp_scene),
    })
}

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
    alpha_override: Option<f32>,
    out_verts: &mut Vec<BspVertex>,
    out_opaque: &mut HashMap<usize, Vec<u32>>,
    out_translucent: &mut Vec<BspTranslucentFace>,
) {
    let numedges = face.numedges as usize;
    if numedges < 3 {
        return;
    }
    let Some(ti) = ctx.texinfos.get(face.texinfo as usize) else {
        return;
    };
    if (ti.flags & (SURF_NODRAW | SURF_SKY | SURF_HINT | SURF_SKIP)) != 0 {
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

        // Gram-Schmidt tangent aligned with texture S axis, bitangent sign aligned with T axis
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
        });
    }

    // Source VBSP surfedges are wound CW around +plane.normal; emit CCW triangles: (0, i+1, i).
    let mut face_indices = Vec::with_capacity((numedges - 2) * 3);
    for i in 1..(numedges - 1) {
        face_indices.push(first_v);
        face_indices.push(first_v + (i as u32) + 1);
        face_indices.push(first_v + (i as u32));
    }

    let is_translucent = mat.translucent
        || (ti.flags & SURF_TRANS) != 0
        || alpha_override.is_some()
        || entity_group.is_some();

    if is_translucent {
        let base_alpha = alpha_override.unwrap_or(mat.alpha);
        out_translucent.push(BspTranslucentFace {
            material_idx: mat_idx,
            center: center_acc / (numedges as f32),
            indices: face_indices,
            entity_group: entity_group.map(str::to_string),
            base_alpha,
        });
    } else {
        out_opaque.entry(mat_idx).or_default().extend(face_indices);
    }
}

// Common surfaceproperties.txt values. Source converts physical material
// friction to player friction with a 1.25 multiplier, capped at one.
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
    pak: &PakZip<'_>,
    mat_name: &str,
    reflectivity: [f32; 3],
    concrete_albedo: &DecodedTexture,
    concrete_normal: &DecodedTexture,
    vtf_cache: &mut HashMap<String, DecodedTexture>,
) -> BspMaterial {
    let norm = normalize_pak_path(mat_name);
    let parsed = load_vmt(pak, mat_name);

    let is_concrete_ramp = norm.contains("concretefloor039a");
    let is_white_light = norm == "lights/white001";

    let mut is_lightmapped = parsed
        .as_ref()
        .is_some_and(|v| v.shader == "lightmappedgeneric")
        || is_concrete_ramp;
    if norm == "tools/toolsblack" || is_white_light {
        is_lightmapped = false;
    }

    let alpha = parsed.as_ref().map(|v| v.alpha).unwrap_or(1.0);
    let translucent = parsed.as_ref().is_some_and(|v| v.translucent);
    let detail_scale = parsed.as_ref().map(|v| v.detail_scale).unwrap_or(7.345);
    let detail_blend_factor = parsed
        .as_ref()
        .map(|v| v.detail_blend_factor)
        .unwrap_or(0.6);
    let scroll_rate_uv = parsed
        .as_ref()
        .map(|v| v.scroll_rate_uv)
        .unwrap_or([0.0, 0.0]);
    let no_fog = parsed.as_ref().is_some_and(|v| v.no_fog);

    let base_tex_path = parsed
        .as_ref()
        .and_then(|v| v.base_texture.clone())
        .unwrap_or_else(|| norm.clone());

    let base_decoded = if let Some(tex) = load_vtf_cached(pak, &base_tex_path, vtf_cache) {
        tex
    } else if is_concrete_ramp {
        concrete_albedo.clone()
    } else if is_white_light {
        solid_texture([255, 255, 255, 255])
    } else {
        // Fallback solid from BSP texdata reflectivity (linear -> sRGB)
        let to_srgb = |c: f32| -> u8 {
            (c.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8
        };
        solid_texture([
            to_srgb(reflectivity[0]),
            to_srgb(reflectivity[1]),
            to_srgb(reflectivity[2]),
            255,
        ])
    };

    let detail_texture = parsed
        .as_ref()
        .and_then(|v| v.detail_texture.as_deref())
        .or(if is_concrete_ramp {
            Some("detail/noise_detail_01")
        } else {
            None
        })
        .and_then(|p| load_vtf_cached(pak, p, vtf_cache))
        .map(|t| BspTextureData {
            width: t.width,
            height: t.height,
            rgba: t.rgba,
            // Source DX9 samples $detail in linear/raw space so 0.5 * 2.0 == 1.0 neutral!
            srgb: false,
        });

    let normal_texture = if is_concrete_ramp {
        Some(BspTextureData {
            width: concrete_normal.width,
            height: concrete_normal.height,
            rgba: concrete_normal.rgba.clone(),
            srgb: false,
        })
    } else {
        None
    };

    BspMaterial {
        surface_friction: player_friction(parsed.as_ref().map(|v| v.surface_prop.as_str())),
        name: mat_name.to_string(),
        base_texture: BspTextureData {
            width: base_decoded.width,
            height: base_decoded.height,
            rgba: base_decoded.rgba,
            srgb: true,
        },
        detail_texture,
        normal_texture,
        is_lightmapped,
        has_bumplight: false,
        alpha,
        translucent,
        detail_scale,
        detail_blend_factor,
        scroll_rate_uv,
        no_fog,
    }
}

fn load_vtf_cached(
    pak: &PakZip<'_>,
    tex_rel_path: &str,
    cache: &mut HashMap<String, DecodedTexture>,
) -> Option<DecodedTexture> {
    let key = normalize_pak_path(tex_rel_path);
    if let Some(existing) = cache.get(&key) {
        return Some(existing.clone());
    }
    let full = format!("materials/{key}.vtf");
    let raw = pak.get(&full)?;
    match decode_vtf(raw) {
        Ok(decoded) => {
            cache.insert(key, decoded.clone());
            Some(decoded)
        }
        Err(e) => {
            log::warn!("Failed to decode VTF '{full}': {e}");
            None
        }
    }
}

fn compute_sky_clear_color(entities: &[BspEntity], pak: &PakZip<'_>) -> [f32; 3] {
    let skyname = entities
        .iter()
        .find(|e| e.classname().eq_ignore_ascii_case("worldspawn"))
        .and_then(|ws| ws.get("skyname"))
        .unwrap_or("blacksky");
    let vmt_name = format!("skybox/{skyname}up");
    if let Some(vmt) = load_vmt(pak, &vmt_name) {
        if let Some(bt) = vmt.base_texture {
            let full = format!("materials/{bt}.vtf");
            if let Some(raw) = pak.get(&full) {
                if let Ok(tex) = decode_vtf(raw) {
                    if tex.rgba.len() >= 4 {
                        let px = &tex.rgba[0..4];
                        return [
                            (px[0] as f32 / 255.0).powf(2.2),
                            (px[1] as f32 / 255.0).powf(2.2),
                            (px[2] as f32 / 255.0).powf(2.2),
                        ];
                    }
                }
            }
        }
    }
    [0.0, 0.0, 0.0]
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
    by_mat: HashMap<usize, Vec<u32>>,
) -> (Vec<u32>, Vec<BspDrawBatch>) {
    let mut keys: Vec<usize> = by_mat.keys().copied().collect();
    keys.sort_unstable();
    let mut all_indices = Vec::new();
    let mut batches = Vec::with_capacity(keys.len());
    for mat_idx in keys {
        let Some(indices) = by_mat.get(&mat_idx) else {
            continue;
        };
        if indices.is_empty() {
            continue;
        }
        let first_index = all_indices.len() as u32;
        all_indices.extend_from_slice(indices);
        batches.push(BspDrawBatch {
            material_idx: mat_idx,
            first_index,
            index_count: indices.len() as u32,
        });
    }
    (all_indices, batches)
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

    if !min.is_finite() || !max.is_finite() || min.x > max.x + 0.1 || min.y > max.y + 0.1 || min.z > max.z + 0.1 {
        return None;
    }

    Some(SolidBrush {
        planes: brush_planes,
        bounds: Aabb::new(min, max),
    })
}

fn make_aabb_brush(bounds: Aabb) -> SolidBrush {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{GameSession, RunPhase};
    use crate::level::{discover_levels, load_level};
    use crate::persistence::RecordsStore;
    use crate::physics::constants::{HULL_STAND_MAXS, HULL_STAND_MINS, TICK_INTERVAL};
    use crate::physics::trace::{trace_box, trace_box_with_bvh};
    use crate::physics::InputCmd;

    #[test]
    fn loads_surf_kitsune_bsp_with_full_graphics_and_entities() {
        let levels = discover_levels(Path::new("levels"));
        assert!(
            levels.iter().any(|l| l.id == "surf_kitsune"),
            "surf_kitsune.bsp should be discovered in levels/"
        );

        let level = load_level(Path::new("levels/surf_kitsune.bsp"))
            .expect("surf_kitsune.bsp should load cleanly");
        assert_eq!(level.id, "surf_kitsune");
        assert!(level.solid_brushes.len() > 2500);
        assert!(level.brush_bvh.is_some());

        // All 9 stages + spawn + secret destinations must exist
        for dest in [
            "red", "orange", "yellow", "green", "teal", "blue", "purple", "pink", "white",
            "spawn", "start", "kitsecret",
        ] {
            assert!(
                level.teleport_dests.contains_key(dest),
                "missing teleport destination '{dest}'"
            );
        }

        let scene = level.bsp_scene.as_ref().expect("BspScene should be populated");
        assert!(scene.sky_camera.is_some(), "3D skybox sky_camera missing");
        assert!(!scene.sky_vertices.is_empty(), "3D skybox geometry missing");
        assert!(scene.world_vertices.len() > 10_000);
        assert!(!scene.world_opaque_batches.is_empty());
        assert!(scene.world_translucent_faces.len() > 500);
        assert!(scene.secret_music_mp3.is_some(), "embedded secret mp3 missing");
        assert!(scene.lightmap_atlas.width >= 256);
    }

    #[test]
    fn kitsune_live_movement_samples() {
        use crate::physics::{movement::step_player_with_bvh_and_dt, PlayerState};

        let level = load_level(Path::new("levels/surf_kitsune.bsp")).unwrap();
        let step = |player: &mut PlayerState, cmd| {
            step_player_with_bvh_and_dt(
                player,
                &level.solid_brushes,
                level.brush_bvh.as_ref(),
                cmd,
                TICK_INTERVAL,
            );
        };

        // CS:S getpos on the glass platform, looking along +Y. Consecutive
        // samples at full speed were 7.5 units apart over two ticks.
        let mut runner = PlayerState::spawn_at(Vec3::new(-13312.0, -15145.54, -463.96875), 90.0);
        let forward = InputCmd { forward_move: 1.0, yaw: 90.0, ..Default::default() };
        // Below stopspeed the second difference cancels the command's
        // initial key press fraction and the client's interpolation delay.
        let mut positions = [0.0; 4];
        for y in &mut positions {
            step(&mut runner, forward);
            step(&mut runner, forward);
            *y = runner.origin.y;
        }
        let live = [-15145.207, -15144.331, -15142.918, -15140.973];
        for (sim, observed) in positions.windows(3).zip(live.windows(3)) {
            let second_diff = |v: &[f32]| v[2] - 2.0 * v[1] + v[0];
            assert!((second_diff(sim) - second_diff(observed)).abs() < 0.006);
        }
        for _ in 8..50 {
            step(&mut runner, forward);
        }
        assert_eq!(runner.surface_friction, 0.625);
        let start = runner.origin.y;
        for _ in 0..2 {
            step(&mut runner, forward);
        }
        assert!((runner.origin.y - start - 7.5).abs() < 0.01);
        // Compare successive two-tick coast distances, independent of render phase.
        let mut distances = Vec::new();
        for _ in 0..4 {
            let y = runner.origin.y;
            step(&mut runner, InputCmd::default());
            step(&mut runner, InputCmd::default());
            distances.push(runner.origin.y - y);
        }
        let measured = [7.1660156, 6.638672, 6.139649, 5.691406];
        for (sim, live) in distances.windows(2).zip(measured.windows(2)) {
            assert!((sim[1] / sim[0] - live[1] / live[0]).abs() < 0.002);
        }

        // Drop from rest onto the first ramp. getpos reports interpolated eye
        // positions. Align the last freefall sample using z = z0 - g*t*t/2.
        let mut drop = PlayerState::spawn_at(Vec3::new(-13200.0, -13800.0, -400.0), 0.0);
        let samples = [
            Vec3::new(-13200.0, -13800.0, -559.711),
            Vec3::new(-13192.689, -13799.453, -571.77246),
            Vec3::new(-13183.294, -13798.752, -582.79156),
            Vec3::new(-13173.573, -13798.025, -594.23096),
            Vec3::new(-13163.497, -13797.272, -606.0893),
            Vec3::new(-13153.065, -13796.491, -618.36505),
        ];
        let phase = ((drop.eye_position().z - samples[0].z) / 0.09).sqrt().fract();
        for tick in 1..=60 {
            let prev = drop.eye_position();
            step(&mut drop, InputCmd::default());
            if tick >= 50 && tick % 2 == 0 {
                let actual = prev.lerp(drop.eye_position(), phase);
                let expected = samples[(tick - 50) / 2];
                assert!(
                    actual.distance(expected) < 0.03125,
                    "tick {tick}: simulated {actual:?}, CS:S {expected:?}"
                );
            }
        }
    }

    #[test]
    fn bvh_trace_matches_linear_trace_across_surf_kitsune() {
        let level = load_level(Path::new("levels/surf_kitsune.bsp")).unwrap();
        let bvh = level.brush_bvh.as_ref().unwrap();

        let probes = [
            (Vec3::new(0.0, -1240.0, 140.0), Vec3::new(0.0, -1240.0, 60.0)),
            (Vec3::new(-15360.0, -15088.0, 900.0), Vec3::new(-15360.0, -15088.0, 750.0)),
            (Vec3::new(-15250.0, -13500.0, 600.0), Vec3::new(-15250.0, -13500.0, 0.0)),
            (Vec3::new(-13312.0, -15216.0, -350.0), Vec3::new(-13312.0, -15216.0, -600.0)),
            (Vec3::new(-11264.0, -15216.0, -1650.0), Vec3::new(-11264.0, -15216.0, -1900.0)),
            (Vec3::new(-8192.0, -15216.0, -2800.0), Vec3::new(-8192.0, -15216.0, -3100.0)),
            (Vec3::new(8192.0, -368.0, 6700.0), Vec3::new(8192.0, -368.0, 6300.0)),
            (Vec3::new(-15104.0, 15072.0, 10900.0), Vec3::new(-15104.0, 15072.0, 10600.0)),
        ];

        for (start, end) in probes {
            let lin = trace_box(start, end, HULL_STAND_MINS, HULL_STAND_MAXS, &level.solid_brushes);
            let acc = trace_box_with_bvh(
                start,
                end,
                HULL_STAND_MINS,
                HULL_STAND_MAXS,
                &level.solid_brushes,
                Some(bvh),
            );
            assert_eq!(lin.start_solid, acc.start_solid);
            assert_eq!(lin.all_solid, acc.all_solid);
            assert!((lin.fraction - acc.fraction).abs() < 1e-6);
            assert!((lin.plane_normal - acc.plane_normal).length() < 1e-5);
        }
    }

    #[test]
    fn surf_kitsune_spawn_portal_and_rainbow_booster_gameplay_works() {
        let level = load_level(Path::new("levels/surf_kitsune.bsp")).unwrap();
        let mut session = GameSession::new(level);
        let mut records = RecordsStore::default();
        let rec_path = Path::new("/tmp/surfsup_kitsune_test_records.json");

        // 1. Spawn cleanly on floor in Start Zone
        for _ in 0..10 {
            session.step_tick(
                InputCmd {
                    yaw: session.player.yaw,
                    ..Default::default()
                },
                TICK_INTERVAL,
                &mut records,
                rec_path,
            );
        }
        assert!(session.player.on_ground, "player should stand on spawn glass floor");
        assert_eq!(session.phase, RunPhase::InStartZone);

        // 2. Walk forward (+Y) into Red portal (*10 -> red)
        let mut reached_red = false;
        for _ in 0..260 {
            session.step_tick(
                InputCmd {
                    forward_move: 1.0,
                    yaw: 90.0,
                    ..Default::default()
                },
                TICK_INTERVAL,
                &mut records,
                rec_path,
            );
            if session.player.origin.x < -14000.0 {
                reached_red = true;
                break;
            }
        }
        assert!(reached_red, "walking forward in spawn should teleport to Stage 1 Red");
        assert_eq!(
            session.phase,
            RunPhase::InStartZone,
            "Stage 1 Red platform should remain in Start Zone until jumping off"
        );

        // 3. Test secret rainbow booster behind spawn (*9 -> spawn -> *11 trigger_push)
        session.reset_to_start();
        session.player.yaw = -90.0;
        let mut hit_boost = false;
        for _ in 0..350 {
            let yaw = session.player.yaw;
            session.step_tick(
                InputCmd {
                    forward_move: 1.0,
                    yaw,
                    ..Default::default()
                },
                TICK_INTERVAL,
                &mut records,
                rec_path,
            );
            if session.player.horizontal_speed() > 1500.0 {
                hit_boost = true;
                break;
            }
        }
        assert!(
            hit_boost,
            "walking through black illusionary wall behind spawn should trigger rainbow booster (>1500 u/s)"
        );
    }
}
