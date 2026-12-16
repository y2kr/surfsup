//! Unified Surf Course Zoning Model + 3-tier Resolver:
//! 1. Bundled / imported community zone database (SurfTimer / KSF / Momentum Mod format)
//! 2. Automatic BSP teleport-graph inference (staged & linear fallback)
//! 3. Editable `zones.json` inside `.srff` (updated in-place by the 3D Zone Editor)

use crate::level::{Aabb, SpawnPoint, TeleportDest, TriggerZone, ZoneKind};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MapCourseType {
    #[default]
    Staged,
    Linear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ZoneSource {
    CommunityDb,
    #[default]
    AutoInferred,
    UserEdited,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ZoneBox {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl ZoneBox {
    pub fn from_aabb(aabb: Aabb) -> Self {
        Self {
            min: aabb.min.to_array(),
            max: aabb.max.to_array(),
        }
    }

    pub fn to_aabb(self) -> Aabb {
        let lo = Vec3::from_array(self.min).min(Vec3::from_array(self.max));
        let hi = Vec3::from_array(self.min).max(Vec3::from_array(self.max));
        Aabb::new(lo, hi)
    }

    pub fn center(self) -> Vec3 {
        self.to_aabb().center()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageZone {
    /// 1-based stage or linear checkpoint index.
    pub index: u32,
    pub name: String,
    /// Optional explicit trigger AABBs that mark reaching this stage / linear checkpoint.
    #[serde(default)]
    pub boxes: Vec<ZoneBox>,
    /// Lowercase `info_teleport_destination` targetnames that map to this stage.
    #[serde(default)]
    pub teleport_dest_names: Vec<String>,
    pub respawn_origin: [f32; 3],
    pub respawn_yaw: f32,
    /// True if retrying this stage resets the main run timer (e.g. Stage 1 / start platform).
    #[serde(default)]
    pub is_start: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BonusTrack {
    /// 1-based bonus index (Bonus 1, Bonus 2, ...).
    pub index: u32,
    pub name: String,
    pub start_box: ZoneBox,
    pub finish_box: ZoneBox,
    pub respawn_origin: [f32; 3],
    pub respawn_yaw: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CourseZones {
    pub source: ZoneSource,
    pub map_type: MapCourseType,
    pub spawn_origin: [f32; 3],
    pub spawn_yaw: f32,
    pub start_zones: Vec<ZoneBox>,
    pub finish_zones: Vec<ZoneBox>,
    pub stages: Vec<StageZone>,
    pub bonuses: Vec<BonusTrack>,
}

impl Default for CourseZones {
    fn default() -> Self {
        Self {
            source: ZoneSource::AutoInferred,
            map_type: MapCourseType::Linear,
            spawn_origin: [0.0, 0.0, 64.0],
            spawn_yaw: 0.0,
            start_zones: Vec::new(),
            finish_zones: Vec::new(),
            stages: Vec::new(),
            bonuses: Vec::new(),
        }
    }
}

impl CourseZones {
    pub fn spawn_point(&self) -> SpawnPoint {
        SpawnPoint {
            origin: Vec3::from_array(self.spawn_origin),
            yaw: self.spawn_yaw,
        }
    }

    pub fn stage_by_index(&self, index: u32) -> Option<&StageZone> {
        self.stages.iter().find(|s| s.index == index)
    }

    pub fn stage_for_teleport_dest(&self, dest_name: &str) -> Option<&StageZone> {
        let lc = dest_name.trim().to_ascii_lowercase();
        self.stages
            .iter()
            .find(|s| s.teleport_dest_names.iter().any(|n| n == &lc))
    }

    pub fn bonus_by_index(&self, index: u32) -> Option<&BonusTrack> {
        self.bonuses.iter().find(|b| b.index == index)
    }
}

/// Tier 1: Look up a map in the bundled community zone database (or an external SurfTimer/Momentum
/// JSON file if present in `levels/zones/<map_id>.json`).
pub fn lookup_community_zones(
    map_id: &str,
    spawn: SpawnPoint,
    teleport_dests: &HashMap<String, TeleportDest>,
    triggers: &[TriggerZone],
) -> Option<CourseZones> {
    let lc = map_id.trim().to_ascii_lowercase();

    // Check optional user-supplied external zone file first (`zones/<map>.json` or `levels/zones/<map>.json`)
    for dir in ["zones", "levels/zones"] {
        let path = std::path::Path::new(dir).join(format!("{lc}.json"));
        if path.is_file() {
            if let Ok(text) = std::fs::read_to_string(&path) {
                if let Some(parsed) = parse_external_zone_file(&text, spawn, teleport_dests) {
                    return Some(parsed);
                }
            }
        }
    }

    match lc.as_str() {
        "surf_kitsune" => Some(kitsune_community_zones(spawn, teleport_dests, triggers)),
        "surf_rookie" => Some(rookie_community_zones(spawn, teleport_dests, triggers)),
        _ => None,
    }
}

/// Parses external SurfTimer / Momentum Mod / SurfsUp JSON zone formats.
pub fn parse_external_zone_file(
    text: &str,
    spawn: SpawnPoint,
    teleport_dests: &HashMap<String, TeleportDest>,
) -> Option<CourseZones> {
    // 1. Native CourseZones JSON
    if let Ok(mut native) = serde_json::from_str::<CourseZones>(text) {
        if !native.start_zones.is_empty() || !native.finish_zones.is_empty() || !native.stages.is_empty() {
            native.source = ZoneSource::CommunityDb;
            return Some(native);
        }
    }

    // 2. SurfTimer / ckSurf / Shavit JSON array format:
    //    [{ "zonetype": 1|2|3|4|5, "zonegroup": 0, "pointa": [x,y,z], "pointb": [x,y,z], "zonename": "..." }]
    //    OR Momentum Mod format: { "tracks": { "main": { "zones": { "segments": [...] } } } }
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    if let Some(arr) = v.as_array() {
        return parse_surftimer_zone_array(arr, spawn, teleport_dests);
    }
    if let Some(zones_arr) = v.get("zones").and_then(|z| z.as_array()) {
        return parse_surftimer_zone_array(zones_arr, spawn, teleport_dests);
    }
    None
}

fn parse_surftimer_zone_array(
    arr: &[serde_json::Value],
    spawn: SpawnPoint,
    teleport_dests: &HashMap<String, TeleportDest>,
) -> Option<CourseZones> {
    let mut start_zones = Vec::new();
    let mut finish_zones = Vec::new();
    let mut stages = Vec::new();
    let mut bonus_starts: HashMap<u32, ZoneBox> = HashMap::new();
    let mut bonus_ends: HashMap<u32, ZoneBox> = HashMap::new();
    let mut has_stage_type = false;

    for item in arr {
        let ztype = item
            .get("zonetype")
            .or_else(|| item.get("type"))
            .and_then(|v| v.as_i64())
            .unwrap_or(-1);
        let group = item
            .get("zonegroup")
            .or_else(|| item.get("track"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;
        let a = parse_json_vec3(item.get("pointa").or_else(|| item.get("min"))?)?;
        let b = parse_json_vec3(item.get("pointb").or_else(|| item.get("max"))?)?;
        let zbox = ZoneBox::from_aabb(Aabb::new(a.min(b), a.max(b)));
        let name = item
            .get("zonename")
            .or_else(|| item.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        if group == 0 {
            match ztype {
                1 => start_zones.push(zbox),
                2 => finish_zones.push(zbox),
                3 | 4 => {
                    if ztype == 3 {
                        has_stage_type = true;
                    }
                    let idx = (stages.len() as u32) + 1;
                    let center = zbox.center();
                    let nearest_dest = find_nearest_dest(center, teleport_dests);
                    let (respawn_origin, respawn_yaw, dest_names) = if let Some((k, d)) = nearest_dest {
                        (d.origin.to_array(), d.yaw, vec![k])
                    } else {
                        ([center.x, center.y, zbox.min[2] + 8.0], spawn.yaw, Vec::new())
                    };
                    stages.push(StageZone {
                        index: idx,
                        name: if name.is_empty() {
                            if ztype == 3 {
                                format!("Stage {idx}")
                            } else {
                                format!("CP {idx}")
                            }
                        } else {
                            name
                        },
                        boxes: vec![zbox],
                        teleport_dest_names: dest_names,
                        respawn_origin,
                        respawn_yaw,
                        is_start: idx == 1 && ztype == 3,
                    });
                }
                _ => {}
            }
        } else {
            match ztype {
                1 => {
                    bonus_starts.insert(group, zbox);
                }
                2 => {
                    bonus_ends.insert(group, zbox);
                }
                _ => {}
            }
        }
    }

    if start_zones.is_empty() && finish_zones.is_empty() && stages.is_empty() {
        return None;
    }

    let mut bonuses = Vec::new();
    let mut bonus_ids: Vec<u32> = bonus_starts.keys().copied().collect();
    bonus_ids.sort_unstable();
    for bid in bonus_ids {
        if let (Some(&sb), Some(&eb)) = (bonus_starts.get(&bid), bonus_ends.get(&bid)) {
            let c = sb.center();
            bonuses.push(BonusTrack {
                index: bid,
                name: format!("Bonus {bid}"),
                start_box: sb,
                finish_box: eb,
                respawn_origin: [c.x, c.y, sb.min[2] + 8.0],
                respawn_yaw: spawn.yaw,
            });
        }
    }

    Some(CourseZones {
        source: ZoneSource::CommunityDb,
        map_type: if has_stage_type {
            MapCourseType::Staged
        } else {
            MapCourseType::Linear
        },
        spawn_origin: spawn.origin.to_array(),
        spawn_yaw: spawn.yaw,
        start_zones,
        finish_zones,
        stages,
        bonuses,
    })
}

fn parse_json_vec3(v: &serde_json::Value) -> Option<Vec3> {
    let arr = v.as_array()?;
    if arr.len() < 3 {
        return None;
    }
    Some(Vec3::new(
        arr[0].as_f64()? as f32,
        arr[1].as_f64()? as f32,
        arr[2].as_f64()? as f32,
    ))
}

fn find_nearest_dest(
    pos: Vec3,
    dests: &HashMap<String, TeleportDest>,
) -> Option<(String, &TeleportDest)> {
    dests
        .iter()
        .filter_map(|(k, d)| {
            let dist = d.origin.distance(pos);
            (dist < 512.0).then_some((dist, k.clone(), d))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, k, d)| (k, d))
}

fn kitsune_community_zones(
    spawn: SpawnPoint,
    teleport_dests: &HashMap<String, TeleportDest>,
    triggers: &[TriggerZone],
) -> CourseZones {
    let spawn_room = ZoneBox {
        min: [-512.0, -2032.0, 80.0],
        max: [512.0, -512.0, 544.0],
    };
    let stage1_red_start = ZoneBox {
        min: [-15888.0, -15360.0, 800.0],
        max: [-14832.0, -14816.0, 1120.0],
    };

    // Locate Stage 9 (White) end portal (*36 -> "start")
    let mut finish_zones = Vec::new();
    for t in triggers {
        if let ZoneKind::Teleport { target, .. } = &t.kind {
            if target == "start" && t.bounds.min.x < -14000.0 && t.bounds.min.y > 8000.0 {
                finish_zones.push(ZoneBox::from_aabb(t.bounds));
            }
        }
    }

    let stage_names = [
        ("red", "Red", &["red"][..]),
        ("orange", "Orange", &["orange", "orange1"][..]),
        ("yellow", "Yellow", &["yellow", "yellow1"][..]),
        ("green", "Green", &["green", "green1"][..]),
        ("teal", "Teal", &["teal", "teal1"][..]),
        ("blue", "Blue", &["blue"][..]),
        ("purple", "Purple", &["purple"][..]),
        ("pink", "Pink", &["pink"][..]),
        ("white", "White", &["white"][..]),
    ];

    let mut stages = Vec::new();
    for (idx, (primary, label, aliases)) in stage_names.iter().enumerate() {
        if let Some(dest) = teleport_dests.get(*primary) {
            stages.push(StageZone {
                index: (idx + 1) as u32,
                name: (*label).to_string(),
                boxes: if idx == 0 {
                    vec![stage1_red_start]
                } else {
                    Vec::new()
                },
                teleport_dest_names: aliases.iter().map(|s| (*s).to_string()).collect(),
                respawn_origin: dest.origin.to_array(),
                respawn_yaw: dest.yaw,
                is_start: idx == 0,
            });
        }
    }

    CourseZones {
        source: ZoneSource::CommunityDb,
        map_type: MapCourseType::Staged,
        spawn_origin: spawn.origin.to_array(),
        spawn_yaw: spawn.yaw,
        start_zones: vec![spawn_room, stage1_red_start],
        finish_zones,
        stages,
        bonuses: Vec::new(),
    }
}

fn rookie_community_zones(
    spawn: SpawnPoint,
    teleport_dests: &HashMap<String, TeleportDest>,
    triggers: &[TriggerZone],
) -> CourseZones {
    // surf_rookie has 18 named stages (`stage1`..`stage18`) + `end` room!
    let mut stages = Vec::new();
    for i in 1..=18u32 {
        let key = format!("stage{i}");
        if let Some(dest) = teleport_dests.get(&key) {
            let platform_box = ZoneBox {
                min: [dest.origin.x - 240.0, dest.origin.y - 240.0, dest.origin.z - 96.0],
                max: [dest.origin.x + 240.0, dest.origin.y + 240.0, dest.origin.z + 256.0],
            };
            stages.push(StageZone {
                index: i,
                name: format!("Stage {i}"),
                boxes: if i == 1 { vec![platform_box] } else { Vec::new() },
                teleport_dest_names: vec![key],
                respawn_origin: dest.origin.to_array(),
                respawn_yaw: dest.yaw,
                is_start: i == 1,
            });
        }
    }

    let spawn_box = ZoneBox {
        min: [spawn.origin.x - 420.0, spawn.origin.y - 420.0, spawn.origin.z - 96.0],
        max: [spawn.origin.x + 420.0, spawn.origin.y + 420.0, spawn.origin.z + 280.0],
    };
    let mut start_zones = vec![spawn_box];
    if let Some(s1) = stages.first() {
        if let Some(&b) = s1.boxes.first() {
            start_zones.push(b);
        }
    }

    // Finish trigger is the trigger_teleport targeting "end" (or a box around "end" destination)
    let mut finish_zones = Vec::new();
    for t in triggers {
        if let ZoneKind::Teleport { target, .. } = &t.kind {
            if target == "end" {
                finish_zones.push(ZoneBox::from_aabb(t.bounds));
            }
        }
    }
    if finish_zones.is_empty() {
        if let Some(end_dest) = teleport_dests.get("end") {
            finish_zones.push(ZoneBox {
                min: [
                    end_dest.origin.x - 256.0,
                    end_dest.origin.y - 256.0,
                    end_dest.origin.z - 64.0,
                ],
                max: [
                    end_dest.origin.x + 256.0,
                    end_dest.origin.y + 256.0,
                    end_dest.origin.z + 256.0,
                ],
            });
        }
    }

    CourseZones {
        source: ZoneSource::CommunityDb,
        map_type: MapCourseType::Staged,
        spawn_origin: spawn.origin.to_array(),
        spawn_yaw: spawn.yaw,
        start_zones,
        finish_zones,
        stages,
        bonuses: Vec::new(),
    }
}

/// Tier 2: Automatically infers Start, Finish, Stage, and Bonus zones from the BSP's
/// `info_teleport_destination` + `trigger_teleport` graph when no community zone file matches.
pub fn infer_zones_from_bsp(
    spawn: SpawnPoint,
    teleport_dests: &HashMap<String, TeleportDest>,
    triggers: &[TriggerZone],
) -> CourseZones {
    // 1. Collect all teleport destinations and classify numbered stages, bonuses, and end/finish/jail.
    let mut numbered_stages: Vec<(u32, String, &TeleportDest)> = Vec::new();
    let mut bonus_dests: Vec<(u32, String, &TeleportDest)> = Vec::new();
    let mut named_bonuses: Vec<(String, &TeleportDest)> = Vec::new();
    let mut end_dest_keys: Vec<String> = Vec::new();

    for (key, dest) in teleport_dests {
        if let Some(n) = extract_stage_number(key) {
            numbered_stages.push((n, key.clone(), dest));
        } else if let Some(b) = extract_bonus_number(key) {
            bonus_dests.push((b, key.clone(), dest));
        } else if is_named_bonus(key) {
            named_bonuses.push((key.clone(), dest));
        } else if is_end_name(key) {
            end_dest_keys.push(key.clone());
        }
    }

    numbered_stages.sort_by_key(|(n, _, _)| *n);
    bonus_dests.sort_by_key(|(n, _, _)| *n);
    named_bonuses.sort_by(|a, b| a.0.cmp(&b.0));
    let mut next_bonus_idx = bonus_dests.iter().map(|(n, _, _)| *n).max().unwrap_or(0) + 1;
    for (k, d) in named_bonuses {
        bonus_dests.push((next_bonus_idx, k, d));
        next_bonus_idx += 1;
    }

    // Count how many teleporters point to each destination (stages almost always have fall teleporters
    // pointing back to them, while end/jail usually has 1-2 incoming portals).
    let mut incoming_count: HashMap<&str, usize> = HashMap::new();
    for t in triggers {
        if let ZoneKind::Teleport { target, .. } = &t.kind {
            *incoming_count.entry(target.as_str()).or_insert(0) += 1;
        }
    }

    let mut stages: Vec<StageZone> = Vec::new();
    if numbered_stages.len() >= 2 {
        // Group aliases that share the same stage number (e.g. `stage2`, `s2`, `lvl2`)
        let mut seen_nums = HashSet::new();
        for (n, key, dest) in &numbered_stages {
            if !seen_nums.insert(*n) {
                if let Some(existing) = stages.iter_mut().find(|s| s.index == *n) {
                    existing.teleport_dest_names.push(key.clone());
                }
                continue;
            }
            let platform_box = ZoneBox {
                min: [dest.origin.x - 220.0, dest.origin.y - 220.0, dest.origin.z - 96.0],
                max: [dest.origin.x + 220.0, dest.origin.y + 220.0, dest.origin.z + 240.0],
            };
            stages.push(StageZone {
                index: *n,
                name: format!("Stage {n}"),
                boxes: if *n == 1 { vec![platform_box] } else { Vec::new() },
                teleport_dest_names: vec![key.clone()],
                respawn_origin: dest.origin.to_array(),
                respawn_yaw: dest.yaw,
                is_start: *n == 1,
            });
        }
    } else {
        // Fallback graph walk: associate each trigger_teleport with its nearest preceding destination
        // (by Euclidean proximity) and BFS from spawn to order stages!
        let ordered = infer_stage_chain_by_bfs(spawn.origin, teleport_dests, triggers, &end_dest_keys);
        for (idx, key) in ordered.into_iter().enumerate() {
            if let Some(dest) = teleport_dests.get(&key) {
                let stage_num = (idx + 1) as u32;
                let platform_box = ZoneBox {
                    min: [dest.origin.x - 220.0, dest.origin.y - 220.0, dest.origin.z - 96.0],
                    max: [dest.origin.x + 220.0, dest.origin.y + 220.0, dest.origin.z + 240.0],
                };
                stages.push(StageZone {
                    index: stage_num,
                    name: crate::level::prettify_level_id(&key),
                    boxes: if stage_num == 1 {
                        vec![platform_box]
                    } else {
                        Vec::new()
                    },
                    teleport_dest_names: vec![key],
                    respawn_origin: dest.origin.to_array(),
                    respawn_yaw: dest.yaw,
                    is_start: stage_num == 1,
                });
            }
        }
    }

    // Renumber stages contiguously 1..=N
    for (i, s) in stages.iter_mut().enumerate() {
        s.index = (i + 1) as u32;
        s.is_start = i == 0;
    }

    // Start zone: spawn platform (+ Stage 1 platform if Stage 1 is separated from spawn)
    let spawn_box = ZoneBox {
        min: [spawn.origin.x - 320.0, spawn.origin.y - 320.0, spawn.origin.z - 96.0],
        max: [spawn.origin.x + 320.0, spawn.origin.y + 320.0, spawn.origin.z + 256.0],
    };
    let mut start_zones = vec![spawn_box];
    if let Some(first) = stages.first() {
        let s1_pos = Vec3::from_array(first.respawn_origin);
        if s1_pos.distance(spawn.origin) > 512.0 {
            if let Some(&b) = first.boxes.first() {
                start_zones.push(b);
            }
        }
    }

    // Finish zone: any trigger_teleport pointing to an end/finish/win/jail destination
    let mut finish_zones = Vec::new();
    for t in triggers {
        if let ZoneKind::Teleport { target, .. } = &t.kind {
            if end_dest_keys.iter().any(|k| k == target) {
                finish_zones.push(ZoneBox::from_aabb(t.bounds));
            }
        }
    }
    if finish_zones.is_empty() {
        // Fallback: if we have an end destination directly, box around it
        if let Some(end_key) = end_dest_keys.first() {
            if let Some(dest) = teleport_dests.get(end_key) {
                finish_zones.push(ZoneBox {
                    min: [dest.origin.x - 256.0, dest.origin.y - 256.0, dest.origin.z - 64.0],
                    max: [dest.origin.x + 256.0, dest.origin.y + 256.0, dest.origin.z + 256.0],
                });
            }
        }
    }

    // Bonus tracks from detected bonus destinations
    let mut bonuses = Vec::new();
    for (b_num, key, dest) in bonus_dests {
        let sb = ZoneBox {
            min: [dest.origin.x - 200.0, dest.origin.y - 200.0, dest.origin.z - 64.0],
            max: [dest.origin.x + 200.0, dest.origin.y + 200.0, dest.origin.z + 220.0],
        };
        let end_key_candidates = [
            format!("bonus{b_num}_end"),
            format!("b{b_num}_end"),
            format!("bonus_end"),
            format!("end"),
        ];
        let eb = triggers
            .iter()
            .find_map(|t| match &t.kind {
                ZoneKind::Teleport { target, .. }
                    if end_key_candidates.iter().any(|c| c == target)
                        && t.bounds.center().distance(dest.origin) < 12000.0 =>
                {
                    Some(ZoneBox::from_aabb(t.bounds))
                }
                _ => None,
            })
            .unwrap_or(ZoneBox {
                min: [dest.origin.x + 512.0, dest.origin.y - 128.0, dest.origin.z - 64.0],
                max: [dest.origin.x + 768.0, dest.origin.y + 128.0, dest.origin.z + 192.0],
            });
        let _ = key;
        bonuses.push(BonusTrack {
            index: b_num,
            name: format!("Bonus {b_num}"),
            start_box: sb,
            finish_box: eb,
            respawn_origin: dest.origin.to_array(),
            respawn_yaw: dest.yaw,
        });
    }

    let map_type = if stages.len() >= 2 {
        MapCourseType::Staged
    } else {
        MapCourseType::Linear
    };

    CourseZones {
        source: ZoneSource::AutoInferred,
        map_type,
        spawn_origin: spawn.origin.to_array(),
        spawn_yaw: spawn.yaw,
        start_zones,
        finish_zones,
        stages,
        bonuses,
    }
}

fn infer_stage_chain_by_bfs(
    spawn_origin: Vec3,
    dests: &HashMap<String, TeleportDest>,
    triggers: &[TriggerZone],
    end_keys: &[String],
) -> Vec<String> {
    // Merge spawn-like destinations near spawn_origin into `__spawn__` so portals in the spawn room
    // aren't misattributed to an auxiliary spawn destination.
    let mut nodes: Vec<(String, Vec3)> = vec![("__spawn__".to_string(), spawn_origin)];
    let mut spawn_aliases = HashSet::new();
    for (k, d) in dests {
        if is_spawn_or_secret_name(k) && d.origin.distance(spawn_origin) < 1200.0 {
            spawn_aliases.insert(k.clone());
        } else {
            nodes.push((k.clone(), d.origin));
        }
    }

    // Build adjacency: assign each trigger_teleport to the nearest node
    let mut adj: HashMap<String, Vec<String>> = HashMap::new();
    for t in triggers {
        if let ZoneKind::Teleport { target, .. } = &t.kind {
            if !dests.contains_key(target) || spawn_aliases.contains(target) {
                continue;
            }
            let tc = t.bounds.center();
            if let Some((owner, _)) = nodes
                .iter()
                .min_by(|a, b| a.1.distance_squared(tc).total_cmp(&b.1.distance_squared(tc)))
            {
                if owner != target {
                    let list = adj.entry(owner.clone()).or_default();
                    if !list.contains(target) {
                        list.push(target.clone());
                    }
                }
            }
        }
    }

    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    let mut ordered = Vec::new();
    visited.insert("__spawn__".to_string());
    queue.push_back("__spawn__".to_string());

    while let Some(cur) = queue.pop_front() {
        if let Some(neighbors) = adj.get(&cur) {
            let mut sorted = neighbors.clone();
            sorted.sort();
            for next in sorted {
                if !visited.insert(next.clone()) {
                    continue;
                }
                if !end_keys.contains(&next) && !is_spawn_or_secret_name(&next) && !is_named_bonus(&next) {
                    ordered.push(next.clone());
                    queue.push_back(next);
                }
            }
        }
    }
    ordered
}

fn extract_stage_number(name: &str) -> Option<u32> {
    let lc = name.trim().to_ascii_lowercase();
    if is_named_bonus(&lc) || lc.contains("secret") || lc.contains("jail") || lc.contains("spawn") {
        return None;
    }

    let parse_token = |tok: &str| -> Option<u32> {
        for prefix in ["stage", "lvl", "level", "st", "s"] {
            if let Some(rest) = tok.strip_prefix(prefix) {
                if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
                    if let Ok(n) = rest.parse::<u32>() {
                        if (1..=64).contains(&n) {
                            return Some(n);
                        }
                    }
                }
            }
        }
        None
    };

    // Match whole name first (e.g. "stage1", "s2")
    if let Some(n) = parse_token(&lc) {
        return Some(n);
    }

    // Match individual tokens or `prefix` + next numeric token (e.g. "failman_s1", "map_stage_3", "s4_dest")
    let tokens: Vec<&str> = lc
        .split(['_', '-', ' ', '.'])
        .filter(|t| !t.is_empty())
        .collect();
    for (i, &tok) in tokens.iter().enumerate() {
        if let Some(n) = parse_token(tok) {
            return Some(n);
        }
        if matches!(tok, "stage" | "lvl" | "level" | "st" | "s") {
            if let Some(next) = tokens.get(i + 1) {
                if next.chars().all(|c| c.is_ascii_digit()) {
                    if let Ok(n) = next.parse::<u32>() {
                        if (1..=64).contains(&n) {
                            return Some(n);
                        }
                    }
                }
            }
        }
    }
    None
}

fn extract_bonus_number(name: &str) -> Option<u32> {
    let lc = name.trim().to_ascii_lowercase();
    if lc == "bonus" {
        return Some(1);
    }
    let parse_token = |tok: &str| -> Option<u32> {
        for prefix in ["bonus", "b"] {
            if let Some(rest) = tok.strip_prefix(prefix) {
                if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
                    if let Ok(n) = rest.parse::<u32>() {
                        if (1..=16).contains(&n) {
                            return Some(n);
                        }
                    }
                }
            }
        }
        None
    };
    if let Some(n) = parse_token(&lc) {
        return Some(n);
    }
    let tokens: Vec<&str> = lc
        .split(['_', '-', ' ', '.'])
        .filter(|t| !t.is_empty())
        .collect();
    for (i, &tok) in tokens.iter().enumerate() {
        if let Some(n) = parse_token(tok) {
            return Some(n);
        }
        if matches!(tok, "bonus" | "b") {
            if let Some(next) = tokens.get(i + 1) {
                if next.chars().all(|c| c.is_ascii_digit()) {
                    if let Ok(n) = next.parse::<u32>() {
                        if (1..=16).contains(&n) {
                            return Some(n);
                        }
                    }
                }
            }
        }
    }
    None
}

fn is_named_bonus(name: &str) -> bool {
    let lc = name.trim().to_ascii_lowercase();
    lc.contains("bonus") && !lc.contains("end") && !lc.contains("finish")
}

fn is_end_name(name: &str) -> bool {
    let lc = name.trim().to_ascii_lowercase();
    if lc.contains("spawn") || lc.contains("start") {
        return false;
    }
    matches!(
        lc.as_str(),
        "end" | "finish" | "win" | "winner" | "end_room" | "endroom" | "final" | "map_end" | "heaven"
    ) || lc.starts_with("end_")
        || lc.ends_with("_end")
        || lc.contains("finish")
        || lc.contains("heaven")
        || lc.contains("endroom")
        || lc.contains("end_room")
}

fn is_spawn_or_secret_name(name: &str) -> bool {
    let lc = name.trim().to_ascii_lowercase();
    lc.contains("spawn") || lc.contains("secret") || lc.contains("jail") || lc == "start"
}
