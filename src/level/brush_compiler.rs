use super::map_parser::{MapBrush, MapEntity, ParsedMap};
use super::{
    Aabb, Lesson, Level, MeshVertex, Plane, SolidBrush, SpawnPoint, TeleportDest, TriggerZone, ZoneKind,
    material_to_color, prettify_level_id,
};
use glam::{DVec3, Vec3};
use std::collections::HashMap;
use std::path::Path;

const DET_EPS: f64 = 1e-5;
const INSIDE_EPS: f64 = 0.01;
const FACE_EPS: f64 = 0.02;
const VERTEX_DEDUP_EPS: f32 = 0.05;

struct CompiledFace {
    normal: Vec3,
    material: String,
    vertices: Vec<Vec3>,
}

struct CompiledBrush {
    solid: SolidBrush,
    faces: Vec<CompiledFace>,
}

pub fn compile_level(path: &Path, parsed: &ParsedMap) -> Result<Level, String> {
    let id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown")
        .to_string();

    let mut name = prettify_level_id(&id);
    let mut author = String::from("Unknown");
    let mut description = String::new();
    let mut explicit_tier: Option<u8> = None;
    let mut explicit_platinum: Option<f64> = None;
    let mut spawn: Option<SpawnPoint> = None;
    let mut solid_brushes = Vec::new();
    let mut triggers = Vec::new();
    let mut teleport_dests = HashMap::new();
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut zone_vertices = Vec::new();
    let mut zone_indices = Vec::new();

    for entity in &parsed.entities {
        let Some(classname) = entity.classname() else {
            continue;
        };

        match classname.to_ascii_lowercase().as_str() {
            "worldspawn" => {
                if let Some(msg) = entity.property("message") {
                    if !msg.is_empty() {
                        name = msg.to_string();
                    }
                }
                if let Some(a) = entity.property("author") {
                    if !a.is_empty() {
                        author = a.to_string();
                    }
                }
                if let Some(d) = entity.property("description") {
                    description = d.to_string();
                }
                if let Some(t) = entity.property("tier").and_then(|v| v.trim().parse::<u8>().ok()) {
                    explicit_tier = Some(t);
                }
                if let Some(p) = entity
                    .property("platinum_time")
                    .and_then(|v| v.trim().parse::<f64>().ok())
                {
                    explicit_platinum = Some(p);
                }
                compile_geometry(entity, Some(&mut solid_brushes), &mut vertices, &mut indices)?;
            }
            "func_detail" | "func_wall" => {
                compile_geometry(entity, Some(&mut solid_brushes), &mut vertices, &mut indices)?;
            }
            "func_illusionary" => {
                compile_geometry(entity, None, &mut vertices, &mut indices)?;
            }
            "trigger_lesson" => {
                let lesson = match entity.property("lesson") {
                    Some("coast") => Lesson::Coast,
                    Some("left") => Lesson::Left,
                    Some("right") => Lesson::Right,
                    Some("switch") => Lesson::Switch,
                    other => return Err(format!("Invalid trigger_lesson type {other:?}")),
                };
                triggers.push(compile_trigger_entity(entity, ZoneKind::Lesson(lesson))?);
            }
            "info_player_start" => {
                let origin = parse_origin(entity)?;
                let yaw = parse_yaw(entity);
                spawn = Some(SpawnPoint { origin, yaw });
            }
            "info_teleport_destination" => {
                if let Some(targetname) = entity.property("targetname") {
                    if !targetname.is_empty() {
                        let origin = parse_origin(entity)?;
                        let yaw = parse_yaw(entity);
                        teleport_dests.insert(
                            targetname.to_string(),
                            TeleportDest {
                                targetname: targetname.to_string(),
                                origin,
                                yaw,
                            },
                        );
                    }
                }
            }
            "trigger_start" => {
                let zone = compile_trigger_entity(entity, ZoneKind::Start)?;
                emit_zone_markers(&zone, [0.05, 0.72, 0.24], &mut zone_vertices, &mut zone_indices);
                triggers.push(zone);
            }
            "trigger_finish" => {
                let zone = compile_trigger_entity(entity, ZoneKind::Finish)?;
                emit_zone_markers(&zone, [0.92, 0.62, 0.04], &mut zone_vertices, &mut zone_indices);
                triggers.push(zone);
            }
            "trigger_fail" => {
                let zone = compile_trigger_entity(entity, ZoneKind::Fail)?;
                triggers.push(zone);
            }
            "trigger_teleport" => {
                let target = entity.property("target").unwrap_or_default().to_string();
                let reset_velocity = parse_bool_flag(entity.property("reset_velocity"), true);
                let zone = compile_trigger_entity(
                    entity,
                    ZoneKind::Teleport {
                        target,
                        reset_velocity,
                        targetname: None,
                        start_disabled: false,
                        filtername: None,
                        entity_id: None,
                        use_landmark_angles: false,
                    },
                )?;
                triggers.push(zone);
            }
            _ => {}
        }
    }

    let spawn = spawn.ok_or_else(|| {
        format!(
            "Map {} is missing an info_player_start entity",
            path.display()
        )
    })?;

    let mut zones = crate::level::zones::CourseZones {
        spawn_origin: spawn.origin.to_array(),
        spawn_yaw: spawn.yaw,
        ..Default::default()
    };
    for t in &triggers {
        match t.kind {
            ZoneKind::Start => zones.start_zones.push(crate::level::zones::ZoneBox::from_aabb(t.bounds)),
            ZoneKind::Finish => zones.finish_zones.push(crate::level::zones::ZoneBox::from_aabb(t.bounds)),
            _ => {}
        }
    }

    let difficulty = crate::level::catalog::resolve_course_difficulty(
        &id,
        explicit_tier,
        explicit_platinum,
        Some(&zones),
        &solid_brushes,
        zones.map_type,
        zones.stages.len() as u32,
    );

    Ok(Level {
        id,
        name,
        author,
        description,
        path: path.to_path_buf(),
        spawn,
        solid_brushes,
        brush_bvh: None,
        disp_triangles: Vec::new(),
        water_volumes: Vec::new(),
        triggers,
        teleport_dests,
        activator_filters: HashMap::new(),
        zones,
        dynamic_entities: Vec::new(),
        io_outputs: Vec::new(),
        audio_assets: HashMap::new(),
        manifest: None,
        tier: difficulty.tier,
        medal_times: difficulty.medal_times,
        medal_source: difficulty.medal_source,
        vertices,
        indices,
        zone_vertices,
        zone_indices,
        bsp_scene: None,
    })
}

fn compile_geometry(
    entity: &MapEntity,
    mut solid_brushes: Option<&mut Vec<SolidBrush>>,
    vertices: &mut Vec<MeshVertex>,
    indices: &mut Vec<u32>,
) -> Result<(), String> {
    for brush in &entity.brushes {
        let compiled = compile_brush(brush)?;
        for face in &compiled.faces {
            if is_invisible_material(&face.material) {
                continue;
            }
            let color = material_to_color(&face.material);
            emit_face_polygon(&face.vertices, face.normal, color, vertices, indices);
        }
        if let Some(solids) = &mut solid_brushes {
            solids.push(compiled.solid);
        }
    }
    Ok(())
}

fn compile_trigger_entity(entity: &MapEntity, kind: ZoneKind) -> Result<TriggerZone, String> {
    let mut brushes = Vec::with_capacity(entity.brushes.len());
    let mut bounds = Aabb::empty();

    for brush in &entity.brushes {
        let compiled = compile_brush(brush)?;
        bounds.expand_point(compiled.solid.bounds.min);
        bounds.expand_point(compiled.solid.bounds.max);
        brushes.push(compiled.solid);
    }

    if brushes.is_empty() {
        return Err(format!(
            "Trigger entity {:?} contains no brushes",
            entity.classname()
        ));
    }

    Ok(TriggerZone {
        kind,
        brushes,
        bounds,
    })
}

fn compile_brush(brush: &MapBrush) -> Result<CompiledBrush, String> {
    if brush.faces.len() < 4 {
        return Err(format!(
            "Brush has fewer than 4 faces ({})",
            brush.faces.len()
        ));
    }

    let mut raw_planes: Vec<(DVec3, f64, String)> = Vec::with_capacity(brush.faces.len());
    for face in &brush.faces {
        let p1 = face.p1.as_dvec3();
        let p2 = face.p2.as_dvec3();
        let p3 = face.p3.as_dvec3();
        let cross = (p3 - p1).cross(p2 - p1);
        let len = cross.length();
        if len < 1e-6 {
            return Err("Brush contains degenerate collinear face points".to_string());
        }
        let normal = cross / len;
        let dist = normal.dot(p1);
        raw_planes.push((normal, dist, face.material.clone()));
    }

    let mut unique_verts = intersect_brush_planes(&raw_planes);
    if unique_verts.len() < 4 {
        let flipped_planes: Vec<(DVec3, f64, String)> = raw_planes
            .iter()
            .map(|(n, d, mat)| (-*n, -*d, mat.clone()))
            .collect();
        let flipped_verts = intersect_brush_planes(&flipped_planes);
        if flipped_verts.len() >= 4 {
            raw_planes = flipped_planes;
            unique_verts = flipped_verts;
        }
    }

    if unique_verts.len() < 4 {
        return Err(format!(
            "Brush produced fewer than 4 valid intersection vertices ({})",
            unique_verts.len()
        ));
    }

    let centroid = unique_verts.iter().copied().sum::<DVec3>() / (unique_verts.len() as f64);
    for (normal, dist, _) in &raw_planes {
        if normal.dot(centroid) - dist > INSIDE_EPS {
            return Err("Brush centroid lies outside one or more brush planes".to_string());
        }
    }

    let mut bounds = Aabb::empty();
    for v in &unique_verts {
        bounds.expand_point(v.as_vec3());
    }

    let mut compiled_faces = Vec::with_capacity(raw_planes.len());
    let mut solid_planes: Vec<Plane> = Vec::with_capacity(raw_planes.len() + 6);

    for (n64, d64, material) in &raw_planes {
        let plane = Plane::new(n64.as_vec3(), *d64 as f32);
        push_unique_plane(&mut solid_planes, plane);

        let mut face_verts: Vec<Vec3> = Vec::new();
        for v64 in &unique_verts {
            if (n64.dot(*v64) - d64).abs() <= FACE_EPS {
                let v = v64.as_vec3();
                if !face_verts
                    .iter()
                    .any(|existing| existing.distance_squared(v) < VERTEX_DEDUP_EPS * VERTEX_DEDUP_EPS)
                {
                    face_verts.push(v);
                }
            }
        }

        if face_verts.len() >= 3 {
            sort_polygon_ccw(&mut face_verts, plane.normal);
            compiled_faces.push(CompiledFace {
                normal: plane.normal,
                material: material.clone(),
                vertices: face_verts,
            });
        }
    }

    add_brush_bevels(&mut solid_planes, &compiled_faces, &unique_verts, bounds);

    Ok(CompiledBrush {
        solid: SolidBrush {
            planes: solid_planes,
            bounds,
        },
        faces: compiled_faces,
    })
}

fn intersect_brush_planes(planes: &[(DVec3, f64, String)]) -> Vec<DVec3> {
    let n = planes.len();
    let mut unique_verts: Vec<DVec3> = Vec::new();
    let dedup_sq = (VERTEX_DEDUP_EPS as f64) * (VERTEX_DEDUP_EPS as f64);

    for i in 0..n {
        let (ni, di, _) = &planes[i];
        for j in (i + 1)..n {
            let (nj, dj, _) = &planes[j];
            let c_ij = ni.cross(*nj);
            for k in (j + 1)..n {
                let (nk, dk, _) = &planes[k];
                let c_jk = nj.cross(*nk);
                let det = ni.dot(c_jk);
                if det.abs() < DET_EPS {
                    continue;
                }
                let c_ki = nk.cross(*ni);
                let p = (c_jk * *di + c_ki * *dj + c_ij * *dk) / det;
                if !p.is_finite() {
                    continue;
                }

                let inside_all = planes
                    .iter()
                    .all(|(nm, dm, _)| nm.dot(p) - dm <= INSIDE_EPS);
                if !inside_all {
                    continue;
                }

                if !unique_verts
                    .iter()
                    .any(|existing| existing.distance_squared(p) < dedup_sq)
                {
                    unique_verts.push(p);
                }
            }
        }
    }

    unique_verts
}

fn sort_polygon_ccw(verts: &mut [Vec3], normal: Vec3) {
    let center = verts.iter().copied().sum::<Vec3>() / (verts.len() as f32);
    let ref_axis = if normal.z.abs() < 0.9 {
        Vec3::Z
    } else {
        Vec3::X
    };
    let u = ref_axis.cross(normal).normalize();
    let w = normal.cross(u).normalize();

    verts.sort_by(|a, b| {
        let da = *a - center;
        let db = *b - center;
        let angle_a = da.dot(w).atan2(da.dot(u));
        let angle_b = db.dot(w).atan2(db.dot(u));
        angle_a.total_cmp(&angle_b)
    });
}

fn push_unique_plane(planes: &mut Vec<Plane>, candidate: Plane) {
    // Reject duplicates and near-identical normals (prevents Valve vbsp #1903
    // duplicate-normal ramp-bump corruption on near-axial edges).
    let exists = planes.iter().any(|p| {
        let dot = p.normal.dot(candidate.normal);
        (dot > 0.999 && (p.dist - candidate.dist).abs() < 0.05) || dot > 0.9999
    });
    if !exists {
        planes.push(candidate);
    }
}

/// Port of Valve `CMapFile::AddBrushBevels` (`utils/vbsp/map.cpp`).
/// Adds axial bounding planes plus non-axial edge bevels so Minkowski-expanded
/// AABB sweeps against angled/sloped surf ramps are exact without corner spikes.
fn add_brush_bevels(
    planes: &mut Vec<Plane>,
    faces: &[CompiledFace],
    unique_verts: &[DVec3],
    bounds: Aabb,
) {
    let axial_bevels = [
        Plane::new(Vec3::NEG_X, -bounds.min.x),
        Plane::new(Vec3::X, bounds.max.x),
        Plane::new(Vec3::NEG_Y, -bounds.min.y),
        Plane::new(Vec3::Y, bounds.max.y),
        Plane::new(Vec3::NEG_Z, -bounds.min.z),
        Plane::new(Vec3::Z, bounds.max.z),
    ];
    for bevel in axial_bevels {
        push_unique_plane(planes, bevel);
    }

    // Pure axial box needs no edge bevels.
    if planes.len() == 6
        && planes
            .iter()
            .all(|p| p.normal.x.abs() > 0.9999 || p.normal.y.abs() > 0.9999 || p.normal.z.abs() > 0.9999)
    {
        return;
    }

    let cardinal_axes = [
        Vec3::NEG_X,
        Vec3::X,
        Vec3::NEG_Y,
        Vec3::Y,
        Vec3::NEG_Z,
        Vec3::Z,
    ];

    let verts_f32: Vec<Vec3> = unique_verts.iter().map(|v| v.as_vec3()).collect();

    for face in faces {
        let n_verts = face.vertices.len();
        if n_verts < 2 {
            continue;
        }
        for j in 0..n_verts {
            let k = (j + 1) % n_verts;
            let edge = face.vertices[j] - face.vertices[k];
            let edge_len = edge.length();
            if edge_len < 0.5 {
                continue;
            }
            let vec = edge / edge_len;

            // Only test non-axial edges.
            if vec.x.abs() > 0.9999 || vec.y.abs() > 0.9999 || vec.z.abs() > 0.9999 {
                continue;
            }

            for &axis_dir in &cardinal_axes {
                let cross = vec.cross(axis_dir);
                let cross_len = cross.length();
                if cross_len < 0.5 {
                    continue;
                }
                let normal = cross / cross_len;
                let dist = face.vertices[j].dot(normal);

                // Proper outer-hull bevel iff every vertex of the brush is behind this plane.
                let all_behind = verts_f32
                    .iter()
                    .all(|&v| normal.dot(v) - dist <= 0.1);
                if !all_behind {
                    continue;
                }

                push_unique_plane(planes, Plane::new(normal, dist));
            }
        }
    }
}

fn emit_face_polygon(
    verts: &[Vec3],
    normal: Vec3,
    color: [f32; 3],
    out_vertices: &mut Vec<MeshVertex>,
    out_indices: &mut Vec<u32>,
) {
    if verts.len() < 3 {
        return;
    }

    let base = out_vertices.len() as u32;
    let n_arr = normal.to_array();
    for v in verts {
        out_vertices.push(MeshVertex {
            position: v.to_array(),
            normal: n_arr,
            color,
        });
    }

    for i in 1..(verts.len() - 1) {
        out_indices.push(base);
        out_indices.push(base + i as u32);
        out_indices.push(base + i as u32 + 1);
    }
}

fn emit_zone_markers(
    zone: &TriggerZone,
    color: [f32; 3],
    out_vertices: &mut Vec<MeshVertex>,
    out_indices: &mut Vec<u32>,
) {
    for brush in &zone.brushes {
        let min = brush.bounds.min;
        let max = brush.bounds.max;
        let dx = max.x - min.x;
        let dy = max.y - min.y;
        if dx <= 0.1 || dy <= 0.1 {
            continue;
        }

        let z_floor = min.z + 0.5;
        let z_top = z_floor + 4.0;
        let w = 8.0_f32.min(dx * 0.25).min(dy * 0.25);

        emit_quad(
            Vec3::new(min.x, min.y, z_floor),
            Vec3::new(max.x, min.y, z_floor),
            Vec3::new(max.x, min.y + w, z_floor),
            Vec3::new(min.x, min.y + w, z_floor),
            color,
            out_vertices,
            out_indices,
        );
        emit_quad(
            Vec3::new(min.x, max.y - w, z_floor),
            Vec3::new(max.x, max.y - w, z_floor),
            Vec3::new(max.x, max.y, z_floor),
            Vec3::new(min.x, max.y, z_floor),
            color,
            out_vertices,
            out_indices,
        );
        emit_quad(
            Vec3::new(min.x, min.y + w, z_floor),
            Vec3::new(min.x + w, min.y + w, z_floor),
            Vec3::new(min.x + w, max.y - w, z_floor),
            Vec3::new(min.x, max.y - w, z_floor),
            color,
            out_vertices,
            out_indices,
        );
        emit_quad(
            Vec3::new(max.x - w, min.y + w, z_floor),
            Vec3::new(max.x, min.y + w, z_floor),
            Vec3::new(max.x, max.y - w, z_floor),
            Vec3::new(max.x - w, max.y - w, z_floor),
            color,
            out_vertices,
            out_indices,
        );

        let edges = [
            (Vec3::new(min.x, min.y, z_floor), Vec3::new(max.x, min.y, z_floor)),
            (Vec3::new(max.x, min.y, z_floor), Vec3::new(max.x, max.y, z_floor)),
            (Vec3::new(max.x, max.y, z_floor), Vec3::new(min.x, max.y, z_floor)),
            (Vec3::new(min.x, max.y, z_floor), Vec3::new(min.x, min.y, z_floor)),
        ];

        for (a, b) in edges {
            let a_top = Vec3::new(a.x, a.y, z_top);
            let b_top = Vec3::new(b.x, b.y, z_top);
            emit_quad(a, b, b_top, a_top, color, out_vertices, out_indices);
            emit_quad(b, a, a_top, b_top, color, out_vertices, out_indices);
        }
    }
}

fn emit_quad(
    v0: Vec3,
    v1: Vec3,
    v2: Vec3,
    v3: Vec3,
    color: [f32; 3],
    out_vertices: &mut Vec<MeshVertex>,
    out_indices: &mut Vec<u32>,
) {
    let normal = (v1 - v0).cross(v2 - v0);
    let len = normal.length();
    if len < 1e-6 {
        return;
    }
    let normal = normal / len;
    emit_face_polygon(&[v0, v1, v2, v3], normal, color, out_vertices, out_indices);
}

fn is_invisible_material(material: &str) -> bool {
    let mat = material.trim().to_ascii_lowercase();
    let base = mat.rsplit('/').next().unwrap_or(&mat);
    matches!(
        base,
        "nodraw" | "clip" | "toolsnodraw" | "toolsclip" | "playerclip" | "skip"
    )
}

fn parse_origin(entity: &MapEntity) -> Result<Vec3, String> {
    let raw = entity.property("origin").ok_or_else(|| {
        format!(
            "Entity {:?} is missing required 'origin' property",
            entity.classname()
        )
    })?;
    let parts: Vec<f32> = raw
        .split_whitespace()
        .map(|s| s.parse::<f32>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| format!("Invalid origin '{}'", raw))?;
    if parts.len() != 3 || !parts.iter().all(|v| v.is_finite()) {
        return Err(format!("Origin '{}' must contain 3 finite numbers", raw));
    }
    Ok(Vec3::new(parts[0], parts[1], parts[2]))
}

fn parse_yaw(entity: &MapEntity) -> f32 {
    if let Some(angle) = entity.property("angle") {
        if let Ok(yaw) = angle.trim().parse::<f32>() {
            if yaw.is_finite() {
                return yaw;
            }
        }
    }
    if let Some(angles) = entity.property("angles") {
        let mut iter = angles.split_whitespace();
        let _pitch = iter.next();
        if let Some(yaw_str) = iter.next() {
            if let Ok(yaw) = yaw_str.parse::<f32>() {
                if yaw.is_finite() {
                    return yaw;
                }
            }
        }
    }
    0.0
}

fn parse_bool_flag(raw: Option<&str>, default: bool) -> bool {
    let Some(val) = raw else {
        return default;
    };
    match val.trim().to_ascii_lowercase().as_str() {
        "0" | "false" | "no" => false,
        "1" | "true" | "yes" => true,
        _ => default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::load_level;
    use crate::level::map_parser::{MapFace, parse_map};

    fn make_box_brush(min: Vec3, max: Vec3, mat: &str) -> MapBrush {
        let (x0, y0, z0) = (min.x, min.y, min.z);
        let (x1, y1, z1) = (max.x, max.y, max.z);
        MapBrush {
            faces: vec![
                MapFace {
                    p1: Vec3::new(x0, y0, z1),
                    p2: Vec3::new(x0, y1, z1),
                    p3: Vec3::new(x1, y1, z1),
                    material: mat.to_string(),
                },
                MapFace {
                    p1: Vec3::new(x0, y0, z0),
                    p2: Vec3::new(x1, y0, z0),
                    p3: Vec3::new(x1, y1, z0),
                    material: mat.to_string(),
                },
                MapFace {
                    p1: Vec3::new(x1, y0, z0),
                    p2: Vec3::new(x1, y0, z1),
                    p3: Vec3::new(x1, y1, z1),
                    material: mat.to_string(),
                },
                MapFace {
                    p1: Vec3::new(x0, y1, z0),
                    p2: Vec3::new(x0, y1, z1),
                    p3: Vec3::new(x0, y0, z1),
                    material: mat.to_string(),
                },
                MapFace {
                    p1: Vec3::new(x1, y1, z0),
                    p2: Vec3::new(x1, y1, z1),
                    p3: Vec3::new(x0, y1, z1),
                    material: mat.to_string(),
                },
                MapFace {
                    p1: Vec3::new(x0, y0, z0),
                    p2: Vec3::new(x0, y0, z1),
                    p3: Vec3::new(x1, y0, z1),
                    material: mat.to_string(),
                },
            ],
        }
    }

    fn verify_mesh_ccw(vertices: &[MeshVertex], indices: &[u32]) {
        assert_eq!(indices.len() % 3, 0);
        for tri in indices.chunks_exact(3) {
            let v0 = Vec3::from_array(vertices[tri[0] as usize].position);
            let v1 = Vec3::from_array(vertices[tri[1] as usize].position);
            let v2 = Vec3::from_array(vertices[tri[2] as usize].position);
            let n = Vec3::from_array(vertices[tri[0] as usize].normal);
            let cross = (v1 - v0).cross(v2 - v0);
            assert!(
                cross.dot(n) > 0.0,
                "triangle winding does not match outward normal: cross={:?}, n={:?}",
                cross,
                n
            );
        }
    }

    #[test]
    fn box_brush_produces_6_planes_8_corners_12_triangles_ccw() {
        let brush = make_box_brush(Vec3::new(0.0, 0.0, 0.0), Vec3::new(64.0, 128.0, 32.0), "ramp_blue");
        let compiled = compile_brush(&brush).expect("box brush should compile");

        assert_eq!(compiled.solid.planes.len(), 6);
        assert_eq!(compiled.faces.len(), 6);

        let mut unique_corners: Vec<Vec3> = Vec::new();
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let center = compiled.solid.bounds.center();

        for face in &compiled.faces {
            assert_eq!(face.vertices.len(), 4);
            let face_center = face.vertices.iter().copied().sum::<Vec3>() / 4.0;
            assert!((face_center - center).dot(face.normal) > 0.0);

            for v in &face.vertices {
                if !unique_corners.iter().any(|c| c.distance(*v) < 0.05) {
                    unique_corners.push(*v);
                }
            }
            emit_face_polygon(
                &face.vertices,
                face.normal,
                [1.0, 1.0, 1.0],
                &mut vertices,
                &mut indices,
            );
        }

        assert_eq!(unique_corners.len(), 8);
        assert_eq!(indices.len(), 36);
        verify_mesh_ccw(&vertices, &indices);
    }

    #[test]
    fn inverted_box_brush_is_handled_cleanly() {
        let mut brush = make_box_brush(Vec3::ZERO, Vec3::splat(64.0), "platform");
        for face in &mut brush.faces {
            std::mem::swap(&mut face.p2, &mut face.p3);
        }
        let compiled = compile_brush(&brush).expect("inverted brush should recover");
        assert_eq!(compiled.solid.planes.len(), 6);
        let center = compiled.solid.bounds.center();
        for plane in &compiled.solid.planes {
            assert!(plane.distance_to(center) < 0.0);
        }
    }

    #[test]
    fn triangular_surf_ramp_wedge_has_valid_slope_normals_and_bevels() {
        let brush = MapBrush {
            faces: vec![
                MapFace {
                    p1: Vec3::new(160.0, 0.0, 420.0),
                    p2: Vec3::new(160.0, 260.0, 80.0),
                    p3: Vec3::new(2000.0, 0.0, 320.0),
                    material: "ramp_blue".to_string(),
                },
                MapFace {
                    p1: Vec3::new(160.0, 0.0, 420.0),
                    p2: Vec3::new(2000.0, 0.0, 320.0),
                    p3: Vec3::new(160.0, -260.0, 80.0),
                    material: "ramp_blue".to_string(),
                },
                MapFace {
                    p1: Vec3::new(160.0, -260.0, 80.0),
                    p2: Vec3::new(2000.0, -260.0, -20.0),
                    p3: Vec3::new(160.0, 260.0, 80.0),
                    material: "ramp_dark".to_string(),
                },
                MapFace {
                    p1: Vec3::new(160.0, 260.0, 80.0),
                    p2: Vec3::new(160.0, 0.0, 420.0),
                    p3: Vec3::new(160.0, -260.0, 80.0),
                    material: "ramp_dark".to_string(),
                },
                MapFace {
                    p1: Vec3::new(2000.0, -260.0, -20.0),
                    p2: Vec3::new(2000.0, 0.0, 320.0),
                    p3: Vec3::new(2000.0, 260.0, -20.0),
                    material: "ramp_dark".to_string(),
                },
            ],
        };

        let compiled = compile_brush(&brush).expect("ramp wedge should compile");
        assert_eq!(compiled.faces.len(), 5);
        assert!(compiled.solid.planes.len() > 5);

        let sloped_faces: Vec<&CompiledFace> = compiled
            .faces
            .iter()
            .filter(|f| f.normal.z > 0.5 && f.normal.z < 0.65)
            .collect();
        assert_eq!(sloped_faces.len(), 2);
        assert!(sloped_faces.iter().any(|f| f.normal.y > 0.7));
        assert!(sloped_faces.iter().any(|f| f.normal.y < -0.7));

        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for face in &compiled.faces {
            emit_face_polygon(
                &face.vertices,
                face.normal,
                [1.0, 1.0, 1.0],
                &mut vertices,
                &mut indices,
            );
        }
        verify_mesh_ccw(&vertices, &indices);
    }

    #[test]
    fn nodraw_and_clip_skip_visuals_but_keep_collision() {
        let src = r#"
{
"classname" "worldspawn"
{
( 0 0 64 ) ( 0 64 64 ) ( 64 64 64 ) nodraw [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1
( 0 0 0 ) ( 64 0 0 ) ( 64 64 0 ) clip [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1
( 64 0 0 ) ( 64 0 64 ) ( 64 64 64 ) ramp_blue [ 0 1 0 0 ] [ 0 0 -1 0 ] 0 1 1
( 0 64 0 ) ( 0 64 64 ) ( 0 0 64 ) ramp_blue [ 0 1 0 0 ] [ 0 0 -1 0 ] 0 1 1
( 64 64 0 ) ( 64 64 64 ) ( 0 64 64 ) ramp_blue [ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1
( 0 0 0 ) ( 0 0 64 ) ( 64 0 64 ) ramp_blue [ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1
}
}
{
"classname" "info_player_start"
"origin" "32 32 66"
"angles" "0 45 0"
}
"#;
        let parsed = parse_map(src).expect("map should parse");
        let level = compile_level(Path::new("test.map"), &parsed).expect("level should compile");
        assert_eq!(level.solid_brushes.len(), 1);
        assert_eq!(level.solid_brushes[0].planes.len(), 6);
        assert_eq!(level.indices.len(), 24);
        assert_eq!(level.spawn.yaw, 45.0);
    }

    #[test]
    fn compiles_01_single_ramp_map() {
        let map_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("levels/01_single_ramp.map");
        let level = load_level(&map_path).expect("01_single_ramp.map should load and compile");

        assert_eq!(level.id, "01_single_ramp");
        assert_eq!(level.name, "01 - First Wave");
        assert_eq!(level.author, "surfsup");
        assert_eq!(level.spawn.origin, Vec3::new(-128.0, 0.0, 450.0));
        assert_eq!(level.spawn.yaw, 0.0);

        assert!(!level.solid_brushes.is_empty());
        assert!(!level.vertices.is_empty());
        assert!(!level.indices.is_empty());
        assert!(!level.zone_vertices.is_empty());
        assert!(!level.zone_indices.is_empty());

        assert!(level.triggers.iter().any(|t| t.kind == ZoneKind::Start));
        assert!(level.triggers.iter().any(|t| t.kind == ZoneKind::Finish));
        assert!(level.triggers.iter().any(|t| t.kind == ZoneKind::Fail));

        let has_surf_ramp = level.solid_brushes.iter().any(|b| {
            let sloped = b
                .planes
                .iter()
                .filter(|p| p.normal.z > 0.5 && p.normal.z < 0.65)
                .count();
            sloped >= 2
        });
        assert!(has_surf_ramp, "level should contain a 2-sided surf ramp with bevels");

        verify_mesh_ccw(&level.vertices, &level.indices);
        verify_mesh_ccw(&level.zone_vertices, &level.zone_indices);
    }
}
