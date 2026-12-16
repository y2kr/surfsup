//! Source Engine StudioMDL v44–v49 (`.mdl` + `.vvd` + `.dx90.vtx`) static/dynamic prop parser.
//!
//! Extracts LOD 0 geometry, normals, UVs, material names, and hull bounds for `prop_static`
//! (`GAME_LUMP` `sprp`) and `prop_dynamic` / `prop_dynamic_override` entities.

use crate::level::bsp::vmt::AssetLookup;
use crate::level::bsp::zip::normalize_pak_path;
use glam::{Mat3, Vec3};

#[derive(Debug, Clone)]
pub struct StudioVertex {
    pub position: Vec3,
    pub normal: Vec3,
    pub uv: [f32; 2],
}

#[derive(Debug, Clone)]
pub struct StudioSubmesh {
    pub material_path: String,
    pub vertices: Vec<StudioVertex>,
    pub indices: Vec<u32>,
}

#[derive(Debug, Clone)]
pub struct LoadedStudioModel {
    pub hull_min: Vec3,
    pub hull_max: Vec3,
    pub submeshes: Vec<StudioSubmesh>,
}

/// Loads a Source `.mdl` + `.vvd` + `.dx90.vtx` (falling back to `.dx80.vtx` / `.sw.vtx`)
/// from any `AssetLookup` (loose / BSP PAKFILE / CS:S & HL2 VPKs).
pub fn load_studio_model<A: AssetLookup + ?Sized>(
    assets: &A,
    model_path: &str,
) -> Option<LoadedStudioModel> {
    let norm = normalize_pak_path(model_path);
    let stem = norm.strip_suffix(".mdl").unwrap_or(&norm);
    let mdl_bytes = assets.get_bytes(&format!("{stem}.mdl"))?;
    let vvd_bytes = assets.get_bytes(&format!("{stem}.vvd"))?;
    let vtx_bytes = assets
        .get_bytes(&format!("{stem}.dx90.vtx"))
        .or_else(|| assets.get_bytes(&format!("{stem}.dx80.vtx")))
        .or_else(|| assets.get_bytes(&format!("{stem}.sw.vtx")))?;

    parse_studio_model(&mdl_bytes, &vvd_bytes, &vtx_bytes)
}

fn parse_studio_model(mdl: &[u8], vvd: &[u8], vtx: &[u8]) -> Option<LoadedStudioModel> {
    if mdl.len() < 260 || &mdl[0..4] != b"IDST" {
        return None;
    }
    let version = read_i32(mdl, 4);
    if !(44..=49).contains(&version) {
        return None;
    }

    let hull_min = Vec3::new(read_f32(mdl, 104), read_f32(mdl, 108), read_f32(mdl, 112));
    let hull_max = Vec3::new(read_f32(mdl, 116), read_f32(mdl, 120), read_f32(mdl, 124));

    // Materials & texture search directories from studiohdr_t
    let texture_count = read_i32(mdl, 204).max(0) as usize;
    let texture_offset = read_i32(mdl, 208).max(0) as usize;
    let cdtex_count = read_i32(mdl, 212).max(0) as usize;
    let cdtex_offset = read_i32(mdl, 216).max(0) as usize;
    let bodypart_count = read_i32(mdl, 232).max(0) as usize;
    let bodypart_offset = read_i32(mdl, 236).max(0) as usize;

    let mut tex_dirs = Vec::new();
    for i in 0..cdtex_count {
        let p = cdtex_offset + i * 4;
        if p + 4 <= mdl.len() {
            let str_ofs = read_i32(mdl, p).max(0) as usize;
            if let Some(s) = read_cstr(mdl, str_ofs) {
                tex_dirs.push(normalize_pak_path(&s));
            }
        }
    }
    if tex_dirs.is_empty() {
        tex_dirs.push(String::new());
    }

    // mstudiotexture_t is 64 bytes; field 0 (i32) is relative offset to material name string.
    let mut material_names = Vec::with_capacity(texture_count);
    for i in 0..texture_count {
        let base = texture_offset + i * 64;
        if base + 4 > mdl.len() {
            break;
        }
        let name_rel = read_i32(mdl, base);
        let name_abs = (base as isize + name_rel as isize).max(0) as usize;
        let name = read_cstr(mdl, name_abs).unwrap_or_default();
        let norm_name = normalize_pak_path(&name);
        let full = if norm_name.contains('/') || tex_dirs[0].is_empty() {
            norm_name
        } else {
            let dir = tex_dirs[0].trim_end_matches('/');
            format!("{dir}/{norm_name}")
        };
        material_names.push(full);
    }

    // Parse VVD (vertexFileHeader_t)
    if vvd.len() < 64 || &vvd[0..4] != b"IDSV" {
        return None;
    }
    let num_lod0_verts = read_i32(vvd, 16).max(0) as usize;
    let num_fixups = read_i32(vvd, 48).max(0) as usize;
    let fixup_table_start = read_i32(vvd, 52).max(0) as usize;
    let vert_data_start = read_i32(vvd, 56).max(0) as usize;

    // mstudiovertex_t is 48 bytes:
    // boneweights (16 bytes), position (12 bytes @ +16), normal (12 bytes @ +28), uv (8 bytes @ +40)
    let read_vvd_vert = |idx: usize| -> Option<StudioVertex> {
        let ofs = vert_data_start + idx * 48;
        if ofs + 48 > vvd.len() {
            return None;
        }
        Some(StudioVertex {
            position: Vec3::new(
                read_f32(vvd, ofs + 16),
                read_f32(vvd, ofs + 20),
                read_f32(vvd, ofs + 24),
            ),
            normal: Vec3::new(
                read_f32(vvd, ofs + 28),
                read_f32(vvd, ofs + 32),
                read_f32(vvd, ofs + 36),
            )
            .normalize_or_zero(),
            uv: [read_f32(vvd, ofs + 40), read_f32(vvd, ofs + 44)],
        })
    };

    let mut lod0_verts = Vec::with_capacity(num_lod0_verts);
    if num_fixups > 0 {
        for i in 0..num_fixups {
            let fofs = fixup_table_start + i * 12;
            if fofs + 12 > vvd.len() {
                break;
            }
            let lod = read_i32(vvd, fofs);
            let src_id = read_i32(vvd, fofs + 4).max(0) as usize;
            let count = read_i32(vvd, fofs + 8).max(0) as usize;
            if lod >= 0 {
                for k in 0..count {
                    if let Some(v) = read_vvd_vert(src_id + k) {
                        lod0_verts.push(v);
                    }
                }
            }
        }
    } else {
        for i in 0..num_lod0_verts {
            if let Some(v) = read_vvd_vert(i) {
                lod0_verts.push(v);
            }
        }
    }
    if lod0_verts.is_empty() {
        return None;
    }

    // Parse VTX (OptimizedModel::FileHeader_t, 36 bytes: numBodyParts @ +28, bodyPartOffset @ +32)
    if vtx.len() < 36 {
        return None;
    }
    let vtx_bp_count = read_i32(vtx, 28).max(0) as usize;
    let vtx_bp_ofs = read_i32(vtx, 32).max(0) as usize;

    let mut submeshes = Vec::new();

    // Traverse MDL bodyparts & VTX bodyparts in lockstep (using first model of each bodypart, LOD 0)
    let bp_count = bodypart_count.min(vtx_bp_count);
    for bp_i in 0..bp_count {
        // mstudiobodyparts_t: 16 bytes -> sznameindex(0), nummodels(4), base(8), modelindex(12)
        let mdl_bp = bodypart_offset + bp_i * 16;
        if mdl_bp + 16 > mdl.len() {
            break;
        }
        let mdl_num_models = read_i32(mdl, mdl_bp + 4).max(0) as usize;
        let mdl_models_ofs = (mdl_bp as isize + read_i32(mdl, mdl_bp + 12) as isize).max(0) as usize;

        // BodyPartHeader_t (VTX): 8 bytes -> numModels(0), modelOffset(4)
        let vtx_bp = vtx_bp_ofs + bp_i * 8;
        if vtx_bp + 8 > vtx.len() {
            break;
        }
        let vtx_num_models = read_i32(vtx, vtx_bp).max(0) as usize;
        let vtx_models_ofs = (vtx_bp as isize + read_i32(vtx, vtx_bp + 4) as isize).max(0) as usize;

        if mdl_num_models == 0 || vtx_num_models == 0 {
            continue;
        }

        // Model 0 (default bodygroup)
        // mstudiomodel_t: 148 bytes -> nummeshes @ +72, meshindex @ +76, vertexindex @ +84 (in bytes / 48)
        let mdl_model = mdl_models_ofs;
        if mdl_model + 96 > mdl.len() {
            continue;
        }
        let mdl_num_meshes = read_i32(mdl, mdl_model + 72).max(0) as usize;
        let mdl_meshes_ofs =
            (mdl_model as isize + read_i32(mdl, mdl_model + 76) as isize).max(0) as usize;
        let model_vert_base = (read_i32(mdl, mdl_model + 84).max(0) as usize) / 48;

        // ModelHeader_t (VTX): 8 bytes -> numLODs(0), lodOffset(4)
        let vtx_model = vtx_models_ofs;
        if vtx_model + 8 > vtx.len() {
            continue;
        }
        let vtx_num_lods = read_i32(vtx, vtx_model).max(0) as usize;
        let vtx_lods_ofs =
            (vtx_model as isize + read_i32(vtx, vtx_model + 4) as isize).max(0) as usize;
        if vtx_num_lods == 0 || vtx_lods_ofs + 12 > vtx.len() {
            continue;
        }

        // ModelLODHeader_t (VTX): 12 bytes -> numMeshes(0), meshOffset(4), switchPoint(8)
        let vtx_lod0 = vtx_lods_ofs;
        let vtx_num_meshes = read_i32(vtx, vtx_lod0).max(0) as usize;
        let vtx_meshes_ofs =
            (vtx_lod0 as isize + read_i32(vtx, vtx_lod0 + 4) as isize).max(0) as usize;

        let mesh_count = mdl_num_meshes.min(vtx_num_meshes);
        for m_i in 0..mesh_count {
            // mstudiomesh_t: 116 bytes -> material @ +0, vertexoffset @ +16
            let mdl_mesh = mdl_meshes_ofs + m_i * 116;
            if mdl_mesh + 24 > mdl.len() {
                break;
            }
            let mat_idx = read_i32(mdl, mdl_mesh).max(0) as usize;
            let mesh_vert_offset = read_i32(mdl, mdl_mesh + 16).max(0) as usize;
            let mat_path = material_names
                .get(mat_idx)
                .cloned()
                .unwrap_or_default();

            // MeshHeader_t (VTX, packed): 9 bytes -> numStripGroups(0), stripGroupHeaderOffset(4), flags(8)
            let vtx_mesh = vtx_meshes_ofs + m_i * 9;
            if vtx_mesh + 9 > vtx.len() {
                break;
            }
            let num_sgs = read_i32(vtx, vtx_mesh).max(0) as usize;
            let sgs_ofs =
                (vtx_mesh as isize + read_i32(vtx, vtx_mesh + 4) as isize).max(0) as usize;

            let mut verts = Vec::new();
            let mut indices = Vec::new();

            // StripGroupHeader_t (VTX, packed): 25 bytes (v7)
            // numVerts(0), vertOffset(4), numIndices(8), indexOffset(12), numStrips(16), stripOffset(20), flags(24)
            for sg_i in 0..num_sgs {
                let sg = sgs_ofs + sg_i * 25;
                if sg + 25 > vtx.len() {
                    break;
                }
                let sg_num_verts = read_i32(vtx, sg).max(0) as usize;
                let sg_verts_ofs = (sg as isize + read_i32(vtx, sg + 4) as isize).max(0) as usize;
                let sg_num_indices = read_i32(vtx, sg + 8).max(0) as usize;
                let sg_indices_ofs =
                    (sg as isize + read_i32(vtx, sg + 12) as isize).max(0) as usize;
                let sg_num_strips = read_i32(vtx, sg + 16).max(0) as usize;
                let sg_strips_ofs =
                    (sg as isize + read_i32(vtx, sg + 20) as isize).max(0) as usize;

                let base_v = verts.len() as u32;
                // OptimizedModel::Vertex_t (packed): 9 bytes -> origMeshVertID @ +4 (u16)
                for vi in 0..sg_num_verts {
                    let vo = sg_verts_ofs + vi * 9;
                    if vo + 9 > vtx.len() {
                        break;
                    }
                    let orig_mesh_vert = read_u16(vtx, vo + 4) as usize;
                    let vvd_idx = model_vert_base + mesh_vert_offset + orig_mesh_vert;
                    let v = lod0_verts.get(vvd_idx).cloned().unwrap_or(StudioVertex {
                        position: Vec3::ZERO,
                        normal: Vec3::Z,
                        uv: [0.0, 0.0],
                    });
                    verts.push(v);
                }

                // StripHeader_t (packed): 27 bytes -> numIndices(0), indexOffset(4), ...
                for st_i in 0..sg_num_strips {
                    let st = sg_strips_ofs + st_i * 27;
                    if st + 27 > vtx.len() {
                        break;
                    }
                    let st_num_indices = read_i32(vtx, st).max(0) as usize;
                    let st_index_ofs = read_i32(vtx, st + 4).max(0) as usize;
                    for tri in (0..st_num_indices).step_by(3) {
                        if tri + 2 >= st_num_indices {
                            break;
                        }
                        let i0_pos = st_index_ofs + tri;
                        let i1_pos = st_index_ofs + tri + 1;
                        let i2_pos = st_index_ofs + tri + 2;
                        if i2_pos >= sg_num_indices {
                            break;
                        }
                        let idx0 = read_u16(vtx, sg_indices_ofs + i0_pos * 2) as u32;
                        let idx1 = read_u16(vtx, sg_indices_ofs + i1_pos * 2) as u32;
                        let idx2 = read_u16(vtx, sg_indices_ofs + i2_pos * 2) as u32;
                        if (idx0 as usize) < sg_num_verts
                            && (idx1 as usize) < sg_num_verts
                            && (idx2 as usize) < sg_num_verts
                        {
                            // Source VTX triangles are CW; swap 1 & 2 for CCW front-face
                            indices.push(base_v + idx0);
                            indices.push(base_v + idx2);
                            indices.push(base_v + idx1);
                        }
                    }
                }
            }

            if !indices.is_empty() {
                submeshes.push(StudioSubmesh {
                    material_path: mat_path,
                    vertices: verts,
                    indices,
                });
            }
        }
    }

    if submeshes.is_empty() {
        return None;
    }

    Some(LoadedStudioModel {
        hull_min,
        hull_max,
        submeshes,
    })
}

/// Source Engine `AngleMatrix(QAngle(pitch, yaw, roll))` rotation matrix.
pub fn source_angle_matrix(pitch_deg: f32, yaw_deg: f32, roll_deg: f32) -> Mat3 {
    let (sp, cp) = pitch_deg.to_radians().sin_cos();
    let (sy, cy) = yaw_deg.to_radians().sin_cos();
    let (sr, cr) = roll_deg.to_radians().sin_cos();

    let col_x = Vec3::new(cp * cy, cp * sy, -sp);
    let col_y = Vec3::new(sr * sp * cy - cr * sy, sr * sp * sy + cr * cy, sr * cp);
    let col_z = Vec3::new(cr * sp * cy + sr * sy, cr * sp * sy - sr * cy, cr * cp);
    Mat3::from_cols(col_x, col_y, col_z)
}

fn read_cstr(buf: &[u8], ofs: usize) -> Option<String> {
    if ofs >= buf.len() {
        return None;
    }
    let end = buf[ofs..].iter().position(|&b| b == 0)?;
    Some(String::from_utf8_lossy(&buf[ofs..ofs + end]).into_owned())
}

#[inline]
fn read_u16(buf: &[u8], ofs: usize) -> u16 {
    u16::from_le_bytes([buf[ofs], buf[ofs + 1]])
}

#[inline]
fn read_i32(buf: &[u8], ofs: usize) -> i32 {
    i32::from_le_bytes([buf[ofs], buf[ofs + 1], buf[ofs + 2], buf[ofs + 3]])
}

#[inline]
fn read_f32(buf: &[u8], ofs: usize) -> f32 {
    f32::from_le_bytes([buf[ofs], buf[ofs + 1], buf[ofs + 2], buf[ofs + 3]])
}
