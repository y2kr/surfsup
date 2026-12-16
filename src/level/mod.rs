pub mod asset_resolver;
pub mod brush_compiler;
pub mod bsp;
pub mod catalog;
pub mod importer;
pub mod map_parser;
pub mod srff;
pub mod vpk;
pub mod zones;

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Plane {
    pub normal: Vec3,
    pub dist: f32,
    pub surface_friction: f32,
}

impl Plane {
    pub fn new(normal: Vec3, dist: f32) -> Self {
        Self {
            normal,
            dist,
            surface_friction: 1.0,
        }
    }

    #[inline]
    pub fn distance_to(&self, p: Vec3) -> f32 {
        self.normal.dot(p) - self.dist
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SolidBrush {
    pub planes: Vec<Plane>,
    pub bounds: Aabb,
}

/// A collision triangle (used for Source displacement surfaces and detailed prop collision).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct CollisionTri {
    pub v0: Vec3,
    pub v1: Vec3,
    pub v2: Vec3,
    pub normal: Vec3,
    pub bounds: Aabb,
    pub surface_friction: f32,
}

impl CollisionTri {
    pub fn new(v0: Vec3, v1: Vec3, v2: Vec3, surface_friction: f32) -> Option<Self> {
        let e1 = v1 - v0;
        let e2 = v2 - v0;
        let cross = e1.cross(e2);
        let len_sq = cross.length_squared();
        if len_sq < 1e-6 {
            return None;
        }
        let normal = cross / len_sq.sqrt();
        let min = v0.min(v1).min(v2);
        let max = v0.max(v1).max(v2);
        Some(Self {
            v0,
            v1,
            v2,
            normal,
            bounds: Aabb::new(min, max),
            surface_friction,
        })
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct MeshVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SpawnPoint {
    pub origin: Vec3,
    pub yaw: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeleportDest {
    pub targetname: String,
    pub origin: Vec3,
    pub yaw: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivatorFilter {
    pub filtername: String,
    pub negated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lesson {
    Coast,
    Left,
    Right,
    Switch,
}

/// Entity I/O trigger events supported by the `.srff` runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntityEvent {
    OnStartTouch,
    OnEndTouch,
    OnTrigger,
    OnPressed,
}

/// Compiled Source Entity I/O action baked into `.srff`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum EntityAction {
    Enable,
    Disable,
    Toggle,
    SetAlpha(f32),
    SetActivatorName(String),
    SetGravity(f32),
    AddBaseVelocity([f32; 3]),
    PlaySound,
    StopSound,
    Open,
    Close,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityOutput {
    pub source_id: u32,
    pub event: EntityEvent,
    pub target_name: String,
    pub action: EntityAction,
    pub delay_secs: f32,
    pub fire_once: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DynamicEntityKind {
    /// Static/toggleable brush (`func_brush`, `func_wall_toggle`)
    Brush,
    /// Linear sliding door/platform (`func_door`, `func_movelinear`)
    LinearMover,
    /// Rotating brush (`func_rotating`)
    Rotating,
    /// Ambient / triggered sound (`ambient_generic`)
    AmbientSound,
    /// Trigger / button source entity
    Trigger,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DynamicEntity {
    pub id: u32,
    pub targetname: String,
    pub kind: DynamicEntityKind,
    pub initial_visible: bool,
    pub initial_solid: bool,
    pub initial_alpha: f32,
    pub initial_enabled: bool,
    /// Collision brushes for dynamic solid entities (doors, toggled walls, movers).
    #[serde(default)]
    pub brushes: Vec<SolidBrush>,
    /// Linear motion parameters (`func_door` / `func_movelinear`).
    pub move_dir: [f32; 3],
    pub move_distance: f32,
    pub move_speed: f32,
    pub wait_secs: f32,
    /// Rotation speed (deg/sec around Z or axis) for `func_rotating`.
    pub rot_speed_deg: f32,
    /// Sound asset key (inside `audio_assets`) for `ambient_generic`.
    pub sound_asset: Option<String>,
    pub sound_volume: f32,
    pub sound_loop: bool,
    pub sound_origin: [f32; 3],
    pub sound_radius: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ZoneKind {
    Lesson(Lesson),
    Start,
    Finish,
    Fail,
    Stage(u32),
    BonusStart(u32),
    BonusFinish(u32),
    Teleport {
        target: String,
        reset_velocity: bool,
        targetname: Option<String>,
        start_disabled: bool,
        filtername: Option<String>,
        #[serde(default)]
        entity_id: Option<u32>,
        #[serde(default)]
        use_landmark_angles: bool,
    },
    Push {
        dir: Vec3,
        speed: f32,
        #[serde(default)]
        push_once: bool,
        #[serde(default)]
        start_disabled: bool,
        #[serde(default)]
        entity_id: Option<u32>,
        #[serde(default)]
        filtername: Option<String>,
    },
    Gravity {
        scale: f32,
        #[serde(default)]
        start_disabled: bool,
        #[serde(default)]
        entity_id: Option<u32>,
        #[serde(default)]
        filtername: Option<String>,
    },
    Hurt {
        damage: f32,
        #[serde(default)]
        start_disabled: bool,
        #[serde(default)]
        entity_id: Option<u32>,
        #[serde(default)]
        filtername: Option<String>,
    },
    SetActivatorName {
        name: String,
        filtername: Option<String>,
    },
    /// Generic trigger (`trigger_multiple`) wired into `Level::io_outputs` via `entity_id`.
    TriggerIo {
        entity_id: u32,
        filtername: Option<String>,
        wait_secs: f32,
    },
    /// Generic touch/press button (`func_button`) wired into `Level::io_outputs` via `entity_id`.
    ButtonIo {
        entity_id: u32,
        wait_secs: f32,
    },
    SecretButton {
        wait_secs: f32,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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
    pub disp_triangles: Vec<CollisionTri>,
    pub water_volumes: Vec<SolidBrush>,
    pub triggers: Vec<TriggerZone>,
    pub teleport_dests: HashMap<String, TeleportDest>,
    pub activator_filters: HashMap<String, ActivatorFilter>,
    pub zones: zones::CourseZones,
    pub dynamic_entities: Vec<DynamicEntity>,
    pub io_outputs: Vec<EntityOutput>,
    pub audio_assets: HashMap<String, Vec<u8>>,
    pub manifest: Option<srff::SrffManifest>,
    pub tier: u8,
    pub medal_times: crate::progression::MedalTimes,
    pub medal_source: crate::progression::MedalSource,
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
    pub format_badge: String,
    pub stage_count: u32,
    pub bonus_count: u32,
    pub tier: u8,
    pub medal_times: crate::progression::MedalTimes,
    pub medal_source: crate::progression::MedalSource,
}

pub fn load_level(path: &Path) -> Result<Level, String> {
    load_level_with_css(path, None)
}

pub fn load_level_with_css(path: &Path, css_path: Option<&Path>) -> Result<Level, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "srff" {
        return srff::load_srff_level(path);
    }
    if ext == "bsp" {
        return bsp::load_bsp_level_with_css(path, css_path);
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
                        ext.eq_ignore_ascii_case("map")
                            || ext.eq_ignore_ascii_case("bsp")
                            || ext.eq_ignore_ascii_case("srff")
                    })
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    paths.sort();

    // If both `<id>.srff` and `<id>.bsp` exist in `levels/`, prefer `<id>.srff` so the course
    // isn't shown twice.
    let srff_stems: std::collections::HashSet<String> = paths
        .iter()
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("srff"))
        })
        .filter_map(|p| p.file_stem().and_then(|s| s.to_str()))
        .map(|s| s.to_ascii_lowercase())
        .collect();

    paths.retain(|p| {
        let is_bsp = p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("bsp"));
        if is_bsp {
            let stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            !srff_stems.contains(&stem)
        } else {
            true
        }
    });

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
            let mut format_badge = String::from("MAP");
            let mut stage_count = 0u32;
            let mut bonus_count = 0u32;
            let mut map_type = zones::MapCourseType::Linear;
            let mut explicit_tier: Option<u8> = None;
            let mut explicit_platinum: Option<f64> = None;
            let mut manifest_medals: Option<(
                crate::progression::MedalTimes,
                crate::progression::MedalSource,
            )> = None;

            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();

            if ext == "srff" {
                format_badge = "SRFF".to_string();
                if let Some(m) = srff::peek_srff_manifest(&path) {
                    name = m.name;
                    author = m.author;
                    description = m.description;
                    map_type = m.map_type;
                    stage_count = m.stage_count;
                    bonus_count = m.bonus_count;
                    explicit_tier = m.tier;
                    if let Some(mt) = m.medal_times {
                        manifest_medals = Some((mt, m.medal_source));
                    }
                }
            } else if ext == "bsp" {
                format_badge = "BSP".to_string();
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
                        if let Some(t) = ws.properties.get("tier").and_then(|v| v.trim().parse::<u8>().ok()) {
                            explicit_tier = Some(t);
                        }
                        if let Some(p) = ws
                            .properties
                            .get("platinum_time")
                            .and_then(|v| v.trim().parse::<f64>().ok())
                        {
                            explicit_platinum = Some(p);
                        }
                    }
                }
            }

            let resolved = catalog::resolve_course_difficulty(
                &id,
                explicit_tier,
                explicit_platinum,
                None,
                &[],
                map_type,
                stage_count,
            );
            let (medal_times, medal_source) = manifest_medals.unwrap_or((
                resolved.medal_times,
                resolved.medal_source,
            ));

            LevelEntry {
                id,
                name,
                author,
                description,
                path,
                format_badge,
                stage_count,
                bonus_count,
                tier: resolved.tier,
                medal_times,
                medal_source,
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
