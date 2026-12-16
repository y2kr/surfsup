//! Surf-server style 3D Noclip Zone Editor for `.srff` courses.
//!
//! Toggle with `F6` (or Pause Menu -> Zone Editor) to fly around with color-coded translucent
//! zone volumes visible, place two-corner AABBs, nudge bounds/height, set stage or bonus spawns,
//! and save straight back into `zones.json` inside `<map>.srff`.

use crate::level::zones::{BonusTrack, CourseZones, MapCourseType, StageZone, ZoneBox, ZoneSource};
use crate::physics::{angle_vectors, InputCmd, PlayerState};
use crate::renderer::ZoneOverlayBox;
use glam::Vec3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ZoneTool {
    #[default]
    Start,
    Finish,
    Stage,
    BonusStart,
    BonusFinish,
}

impl ZoneTool {
    pub fn next(self) -> Self {
        match self {
            Self::Start => Self::Finish,
            Self::Finish => Self::Stage,
            Self::Stage => Self::BonusStart,
            Self::BonusStart => Self::BonusFinish,
            Self::BonusFinish => Self::Start,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Start => "START ZONE",
            Self::Finish => "FINISH ZONE",
            Self::Stage => "STAGE / CHECKPOINT",
            Self::BonusStart => "BONUS START",
            Self::BonusFinish => "BONUS FINISH",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ZoneEditorHud {
    pub tool_label: &'static str,
    pub course_type: MapCourseType,
    pub pending_corner: bool,
    pub dirty: bool,
    pub status_msg: String,
    pub start_count: usize,
    pub finish_count: usize,
    pub stage_count: usize,
    pub bonus_count: usize,
}

#[derive(Debug, Default)]
pub struct ZoneEditor {
    pub active: bool,
    pub tool: ZoneTool,
    pub corner1: Option<Vec3>,
    pub dirty: bool,
    pub status_msg: String,
    /// Tracks which zone was most recently created so nudge keys resize it cleanly.
    last_created: Option<(ZoneTool, usize)>,
}

impl ZoneEditor {
    pub fn toggle(&mut self) {
        self.active = !self.active;
        self.corner1 = None;
        if self.active {
            self.status_msg = "Noclip active — fly and click LMB to place Corner 1".to_string();
        }
    }

    pub fn cycle_tool(&mut self) {
        self.tool = self.tool.next();
        self.corner1 = None;
        self.status_msg = format!("Selected tool: {}", self.tool.label());
    }

    pub fn set_tool(&mut self, tool: ZoneTool) {
        self.tool = tool;
        self.corner1 = None;
        self.status_msg = format!("Selected tool: {}", self.tool.label());
    }

    pub fn step_noclip(&self, player: &mut PlayerState, cmd: InputCmd, dt: f32) {
        player.yaw = cmd.yaw;
        player.pitch = cmd.pitch.clamp(-89.0, 89.0);
        let (forward, right, _) = angle_vectors(player.yaw, player.pitch);
        let speed = if cmd.duck { 320.0 } else { 960.0 };
        let mut wish = forward * cmd.forward_move + right * cmd.side_move;
        if cmd.jump {
            wish.z += 1.0;
        }
        if wish.length_squared() > 1e-4 {
            wish = wish.normalize() * speed;
        }
        player.velocity = wish;
        player.origin += wish * dt;
        player.on_ground = false;
        player.on_ramp = false;
    }

    /// Places Corner 1 on first press, completes and inserts the zone box on second press.
    pub fn place_corner(&mut self, player: &PlayerState, zones: &mut CourseZones) -> bool {
        let pt = player.origin;
        let Some(c1) = self.corner1.take() else {
            self.corner1 = Some(pt);
            self.status_msg = format!(
                "Corner 1 set ({:.0}, {:.0}, {:.0}) — fly to Corner 2 & click LMB",
                pt.x, pt.y, pt.z
            );
            return false;
        };

        let mut lo = c1.min(pt);
        let mut hi = c1.max(pt);
        // Ensure reasonable box dimensions if both corners were clicked near the same floor height
        if hi.x - lo.x < 32.0 {
            lo.x -= 32.0;
            hi.x += 32.0;
        }
        if hi.y - lo.y < 32.0 {
            lo.y -= 32.0;
            hi.y += 32.0;
        }
        if hi.z - lo.z < 64.0 {
            hi.z = lo.z + 192.0;
        }
        let zbox = ZoneBox {
            min: lo.to_array(),
            max: hi.to_array(),
        };

        zones.source = ZoneSource::UserEdited;
        match self.tool {
            ZoneTool::Start => {
                zones.start_zones.push(zbox);
                self.last_created = Some((ZoneTool::Start, zones.start_zones.len() - 1));
                self.status_msg = format!("Added Start zone #{}", zones.start_zones.len());
            }
            ZoneTool::Finish => {
                zones.finish_zones.push(zbox);
                self.last_created = Some((ZoneTool::Finish, zones.finish_zones.len() - 1));
                self.status_msg = format!("Added Finish zone #{}", zones.finish_zones.len());
            }
            ZoneTool::Stage => {
                let idx = (zones.stages.len() as u32) + 1;
                let center = zbox.center();
                let label = if zones.map_type == MapCourseType::Linear {
                    format!("CP {idx}")
                } else {
                    format!("Stage {idx}")
                };
                zones.stages.push(StageZone {
                    index: idx,
                    name: label.clone(),
                    boxes: vec![zbox],
                    teleport_dest_names: Vec::new(),
                    respawn_origin: [center.x, center.y, zbox.min[2] + 8.0],
                    respawn_yaw: player.yaw,
                    is_start: idx == 1 && zones.map_type == MapCourseType::Staged,
                });
                self.last_created = Some((ZoneTool::Stage, zones.stages.len() - 1));
                self.status_msg = format!("Added {label}");
            }
            ZoneTool::BonusStart => {
                let idx = (zones.bonuses.len() as u32) + 1;
                let center = zbox.center();
                zones.bonuses.push(BonusTrack {
                    index: idx,
                    name: format!("Bonus {idx}"),
                    start_box: zbox,
                    finish_box: ZoneBox {
                        min: [zbox.max[0] + 256.0, zbox.min[1], zbox.min[2]],
                        max: [zbox.max[0] + 512.0, zbox.max[1], zbox.max[2]],
                    },
                    respawn_origin: [center.x, center.y, zbox.min[2] + 8.0],
                    respawn_yaw: player.yaw,
                });
                self.last_created = Some((ZoneTool::BonusStart, zones.bonuses.len() - 1));
                self.status_msg = format!("Added Bonus {idx} Start (now place Bonus Finish)");
            }
            ZoneTool::BonusFinish => {
                let b_len = zones.bonuses.len();
                if let Some(last) = zones.bonuses.last_mut() {
                    last.finish_box = zbox;
                    self.last_created = Some((ZoneTool::BonusFinish, b_len - 1));
                    self.status_msg = format!("Updated {} Finish zone", last.name);
                } else {
                    self.status_msg = "Create a Bonus Start zone first".to_string();
                    return false;
                }
            }
        }
        self.dirty = true;
        true
    }

    /// Cancels a pending corner, or removes the zone volume containing `pos`.
    pub fn cancel_or_delete_at(&mut self, pos: Vec3, zones: &mut CourseZones) -> bool {
        if self.corner1.take().is_some() {
            self.status_msg = "Cancelled Corner 1".to_string();
            return false;
        }
        let contains = |zb: &ZoneBox| {
            let b = zb.to_aabb();
            pos.x >= b.min.x
                && pos.x <= b.max.x
                && pos.y >= b.min.y
                && pos.y <= b.max.y
                && pos.z >= b.min.z
                && pos.z <= b.max.z
        };

        if let Some(i) = zones.start_zones.iter().position(contains) {
            zones.start_zones.remove(i);
            zones.source = ZoneSource::UserEdited;
            self.dirty = true;
            self.status_msg = "Deleted Start zone".to_string();
            return true;
        }
        if let Some(i) = zones.finish_zones.iter().position(contains) {
            zones.finish_zones.remove(i);
            zones.source = ZoneSource::UserEdited;
            self.dirty = true;
            self.status_msg = "Deleted Finish zone".to_string();
            return true;
        }
        for s in &mut zones.stages {
            if let Some(bi) = s.boxes.iter().position(contains) {
                s.boxes.remove(bi);
                zones.source = ZoneSource::UserEdited;
                self.dirty = true;
                self.status_msg = format!("Deleted box from {}", s.name);
                return true;
            }
        }
        if let Some(i) = zones
            .bonuses
            .iter()
            .position(|b| contains(&b.start_box) || contains(&b.finish_box))
        {
            let name = zones.bonuses[i].name.clone();
            zones.bonuses.remove(i);
            zones.source = ZoneSource::UserEdited;
            self.dirty = true;
            self.status_msg = format!("Deleted {name}");
            return true;
        }
        self.status_msg = "Fly inside a zone box and press RMB to delete it".to_string();
        false
    }

    /// Sets current player position & yaw as Spawn (or last Stage/Bonus respawn).
    pub fn set_spawn_here(&mut self, player: &PlayerState, zones: &mut CourseZones) {
        zones.source = ZoneSource::UserEdited;
        match self.tool {
            ZoneTool::Stage => {
                if let Some(s) = zones.stages.last_mut() {
                    s.respawn_origin = player.origin.to_array();
                    s.respawn_yaw = player.yaw;
                    self.status_msg = format!("Updated {} respawn point", s.name);
                    self.dirty = true;
                    return;
                }
            }
            ZoneTool::BonusStart | ZoneTool::BonusFinish => {
                if let Some(b) = zones.bonuses.last_mut() {
                    b.respawn_origin = player.origin.to_array();
                    b.respawn_yaw = player.yaw;
                    self.status_msg = format!("Updated {} respawn point", b.name);
                    self.dirty = true;
                    return;
                }
            }
            _ => {}
        }
        zones.spawn_origin = player.origin.to_array();
        zones.spawn_yaw = player.yaw;
        self.dirty = true;
        self.status_msg = format!(
            "Map spawn set to ({:.0}, {:.0}, {:.0}) yaw {:.0}",
            player.origin.x, player.origin.y, player.origin.z, player.yaw
        );
    }

    /// Nudges height (`delta_z`) or horizontal size (`delta_xy`) of the most recently created zone.
    pub fn nudge_last_zone(&mut self, delta_xy: f32, delta_z: f32, zones: &mut CourseZones) -> bool {
        let Some((tool, idx)) = self.last_created else {
            return false;
        };
        let zb: Option<&mut ZoneBox> = match tool {
            ZoneTool::Start => zones.start_zones.get_mut(idx),
            ZoneTool::Finish => zones.finish_zones.get_mut(idx),
            ZoneTool::Stage => zones.stages.get_mut(idx).and_then(|s| s.boxes.last_mut()),
            ZoneTool::BonusStart => zones.bonuses.get_mut(idx).map(|b| &mut b.start_box),
            ZoneTool::BonusFinish => zones.bonuses.get_mut(idx).map(|b| &mut b.finish_box),
        };
        let Some(zb) = zb else {
            return false;
        };
        zb.min[0] -= delta_xy;
        zb.max[0] += delta_xy;
        zb.min[1] -= delta_xy;
        zb.max[1] += delta_xy;
        zb.max[2] = (zb.max[2] + delta_z).max(zb.min[2] + 32.0);
        zones.source = ZoneSource::UserEdited;
        self.dirty = true;
        self.status_msg = format!(
            "Nudged zone bounds ({:.0} x {:.0} x {:.0})",
            zb.max[0] - zb.min[0],
            zb.max[1] - zb.min[1],
            zb.max[2] - zb.min[2]
        );
        true
    }

    pub fn toggle_course_type(&mut self, zones: &mut CourseZones) {
        zones.map_type = match zones.map_type {
            MapCourseType::Staged => MapCourseType::Linear,
            MapCourseType::Linear => MapCourseType::Staged,
        };
        zones.source = ZoneSource::UserEdited;
        self.dirty = true;
        self.status_msg = format!("Course type set to {:?}", zones.map_type);
    }

    pub fn overlays(&self, player: &PlayerState, zones: &CourseZones) -> Vec<ZoneOverlayBox> {
        if !self.active {
            return Vec::new();
        }
        let mut out = Vec::new();
        for zb in &zones.start_zones {
            out.push(ZoneOverlayBox {
                min: Vec3::from_array(zb.min),
                max: Vec3::from_array(zb.max),
                color: [0.10, 0.88, 0.36, 0.28],
            });
        }
        for zb in &zones.finish_zones {
            out.push(ZoneOverlayBox {
                min: Vec3::from_array(zb.min),
                max: Vec3::from_array(zb.max),
                color: [0.96, 0.78, 0.14, 0.30],
            });
        }
        for s in &zones.stages {
            for zb in &s.boxes {
                out.push(ZoneOverlayBox {
                    min: Vec3::from_array(zb.min),
                    max: Vec3::from_array(zb.max),
                    color: [0.14, 0.78, 0.96, 0.24],
                });
            }
        }
        for b in &zones.bonuses {
            out.push(ZoneOverlayBox {
                min: Vec3::from_array(b.start_box.min),
                max: Vec3::from_array(b.start_box.max),
                color: [0.72, 0.32, 0.96, 0.26],
            });
            out.push(ZoneOverlayBox {
                min: Vec3::from_array(b.finish_box.min),
                max: Vec3::from_array(b.finish_box.max),
                color: [0.96, 0.36, 0.72, 0.26],
            });
        }
        if let Some(c1) = self.corner1 {
            let lo = c1.min(player.origin);
            let mut hi = c1.max(player.origin);
            if hi.z - lo.z < 64.0 {
                hi.z = lo.z + 192.0;
            }
            out.push(ZoneOverlayBox {
                min: lo,
                max: hi,
                color: [1.0, 0.56, 0.14, 0.36],
            });
        }
        out
    }

    pub fn hud(&self, zones: &CourseZones) -> Option<ZoneEditorHud> {
        if !self.active {
            return None;
        }
        Some(ZoneEditorHud {
            tool_label: self.tool.label(),
            course_type: zones.map_type,
            pending_corner: self.corner1.is_some(),
            dirty: self.dirty,
            status_msg: self.status_msg.clone(),
            start_count: zones.start_zones.len(),
            finish_count: zones.finish_zones.len(),
            stage_count: zones.stages.len(),
            bonus_count: zones.bonuses.len(),
        })
    }
}
