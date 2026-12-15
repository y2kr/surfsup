pub mod brush_compiler;
pub mod bsp;
pub mod map_parser;

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy)]
pub struct Plane {
    pub normal: Vec3,
    pub dist: f32,
    pub surface_friction: f32,
}

impl Plane {
    pub fn new(normal: Vec3, dist: f32) -> Self {
        Self { normal, dist, surface_friction: 1.0 }
    }

    #[inline]
    pub fn distance_to(&self, p: Vec3) -> f32 {
        self.normal.dot(p) - self.dist
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub fn new(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }

    pub fn empty() -> Self {
        Self {
            min: Vec3::splat(f32::INFINITY),
            max: Vec3::splat(f32::NEG_INFINITY),
        }
    }

    pub fn expand_point(&mut self, p: Vec3) {
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }

    pub fn intersects(&self, other: &Aabb) -> bool {
        self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
            && self.min.z <= other.max.z
            && self.max.z >= other.min.z
    }

    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
}

#[derive(Debug, Clone)]
pub struct SolidBrush {
    pub planes: Vec<Plane>,
    pub bounds: Aabb,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct MeshVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
}

#[derive(Debug, Clone, Copy)]
pub struct SpawnPoint {
    pub origin: Vec3,
    pub yaw: f32,
}

#[derive(Debug, Clone)]
pub struct TeleportDest {
    pub targetname: String,
    pub origin: Vec3,
    pub yaw: f32,
}

#[derive(Debug, Clone)]
pub struct ActivatorFilter {
    pub filtername: String,
    pub negated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lesson {
    Coast,
    Left,
    Right,
    Switch,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ZoneKind {
    Lesson(Lesson),
    Start,
    Finish,
    Fail,
    Teleport {
        target: String,
        reset_velocity: bool,
        targetname: Option<String>,
        start_disabled: bool,
        filtername: Option<String>,
    },
    Push {
        dir: Vec3,
        speed: f32,
    },
    SetActivatorName {
        name: String,
        filtername: Option<String>,
    },
    SecretButton {
        wait_secs: f32,
    },
}

#[derive(Debug, Clone)]
pub struct TriggerZone {
    pub kind: ZoneKind,
    pub brushes: Vec<SolidBrush>,
    pub bounds: Aabb,
}

#[derive(Debug, Clone)]
pub struct Level {
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    pub path: PathBuf,
    pub spawn: SpawnPoint,
    pub solid_brushes: Vec<SolidBrush>,
    pub brush_bvh: Option<crate::physics::bvh::BrushBvh>,
    pub triggers: Vec<TriggerZone>,
    pub teleport_dests: HashMap<String, TeleportDest>,
    pub activator_filters: HashMap<String, ActivatorFilter>,
    pub vertices: Vec<MeshVertex>,
    pub indices: Vec<u32>,
    pub zone_vertices: Vec<MeshVertex>,
    pub zone_indices: Vec<u32>,
    pub bsp_scene: Option<bsp::BspScene>,
}

#[derive(Debug, Clone)]
pub struct LevelEntry {
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    pub path: PathBuf,
}

pub fn load_level(path: &Path) -> Result<Level, String> {
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("bsp"))
    {
        return bsp::load_bsp_level(path);
    }
    let source = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed to read map file {}: {}", path.display(), e))?;
    let parsed = map_parser::parse_map(&source)?;
    brush_compiler::compile_level(path, &parsed)
}

pub fn discover_levels(dir: &Path) -> Vec<LevelEntry> {
    let mut paths: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| {
                        ext.eq_ignore_ascii_case("map") || ext.eq_ignore_ascii_case("bsp")
                    })
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    paths.sort();

    paths
        .into_iter()
        .map(|path| {
            let id = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown")
                .to_string();
            let mut name = prettify_level_id(&id);
            let mut author = String::from("Unknown");
            let mut description = String::new();

            if path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("bsp"))
            {
                if let Some((bn, ba, bd)) = bsp::peek_bsp_metadata(&path) {
                    name = bn;
                    author = ba;
                    description = bd;
                }
            } else if let Ok(src) = std::fs::read_to_string(&path) {
                if let Ok(parsed) = map_parser::parse_map(&src) {
                    if let Some(ws) = parsed.worldspawn() {
                        if let Some(msg) = ws.properties.get("message") {
                            if !msg.is_empty() {
                                name = msg.clone();
                            }
                        }
                        if let Some(a) = ws.properties.get("author") {
                            if !a.is_empty() {
                                author = a.clone();
                            }
                        }
                        if let Some(d) = ws.properties.get("description") {
                            description = d.clone();
                        }
                    }
                }
            }

            LevelEntry {
                id,
                name,
                author,
                description,
                path,
            }
        })
        .collect()
}

pub fn prettify_level_id(id: &str) -> String {
    id.split(['_', '-'])
        .filter(|s| !s.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn material_to_color(material: &str) -> [f32; 3] {
    let mat = material.trim().to_ascii_lowercase();
    let base = mat.rsplit('/').next().unwrap_or(&mat);

    if let Some(hex) = base.strip_prefix('#').or_else(|| base.strip_prefix("hex_")) {
        if hex.len() == 6 {
            if let (Ok(r), Ok(g), Ok(b)) = (
                u8::from_str_radix(&hex[0..2], 16),
                u8::from_str_radix(&hex[2..4], 16),
                u8::from_str_radix(&hex[4..6], 16),
            ) {
                return [
                    srgb_to_linear(r as f32 / 255.0),
                    srgb_to_linear(g as f32 / 255.0),
                    srgb_to_linear(b as f32 / 255.0),
                ];
            }
        }
    }

    let srgb = match base {
        "ramp" | "ramp_blue" | "surf_ramp" => [0.22, 0.48, 0.74],
        "ramp_dark" | "ramp_slate" => [0.16, 0.25, 0.36],
        "ramp_orange" | "ramp_amber" => [0.85, 0.52, 0.16],
        "ramp_red" => [0.76, 0.24, 0.24],
        "ramp_teal" => [0.16, 0.58, 0.56],
        "platform" | "platform_gray" | "floor" | "concrete" => [0.36, 0.38, 0.42],
        "platform_dark" | "wall_dark" | "trim" => [0.20, 0.22, 0.26],
        "platform_light" | "wall_light" => [0.62, 0.65, 0.70],
        "start" | "start_green" | "platform_start" => [0.22, 0.66, 0.42],
        "finish" | "finish_gold" | "platform_finish" => [0.90, 0.72, 0.22],
        "accent" | "accent_white" => [0.88, 0.90, 0.92],
        "danger" | "fail" | "lava" => [0.80, 0.20, 0.20],
        "trigger" | "clip" | "nodraw" => [0.75, 0.55, 0.15],
        _ => [0.52, 0.55, 0.60],
    };

    [
        srgb_to_linear(srgb[0]),
        srgb_to_linear(srgb[1]),
        srgb_to_linear(srgb[2]),
    ]
}

#[inline]
fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
