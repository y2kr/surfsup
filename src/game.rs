pub mod tutorial;

use crate::level::{Level, ZoneKind};
use crate::persistence::RecordsStore;
use crate::physics::constants::{START_ZONE_SPEED_CAP, SV_MAXVELOCITY};
use crate::physics::movement::step_player_world;
use crate::physics::trace::{WorldCollision, trigger_entry};
use crate::physics::trace::aabb_intersects_brushes;
use crate::physics::{InputCmd, MovementRules, PlayerState, TickRate};
use glam::Vec3;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppScreen {
    LevelSelect,
    Playing,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunPhase {
    InStartZone,
    Running,
    Finished,
}

#[derive(Debug, Clone)]
pub struct FinishSummary {
    pub time_secs: f64,
    pub is_new_pb: bool,
    pub pb_delta_secs: Option<f64>,
    pub peak_speed: f32,
    pub start_speed_xyz: Option<f32>,
    pub strafe_sync_pct: f32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct KeyVisualState {
    pub w: bool,
    pub a: bool,
    pub s: bool,
    pub d: bool,
    pub jump: bool,
    pub duck: bool,
    pub turn_left: bool,
    pub turn_right: bool,
}

#[derive(Debug, Clone)]
pub struct HudSnapshot {
    pub tutorial: Option<tutorial::Guide>,
    pub level_name: String,
    pub phase: RunPhase,
    pub elapsed_secs: f64,
    pub personal_best: Option<f64>,
    pub speed: f32,
    pub speed_delta: f32,
    pub peak_speed: f32,
    pub start_speed_xyz: Option<f32>,
    pub strafe_sync_pct: f32,
    pub on_ground: bool,
    pub on_ramp: bool,
    pub keys: KeyVisualState,
    pub finish_summary: Option<FinishSummary>,
    pub fps: f32,
    pub tick_rate: TickRate,
}

#[derive(Debug, Clone)]
pub enum UiAction {
    None,
    SelectLevel(PathBuf),
    RefreshLevels,
    ResumeGame,
    RestartRun,
    ReturnToLevelSelect,
    QuitApp,
}

pub struct GameSession {
    tutorial: Option<tutorial::Tutorial>,
    rules: MovementRules,
    record_key: String,
    pub level: Level,
    pub player: PlayerState,
    pub prev_player: PlayerState,
    pub phase: RunPhase,
    pub run_ticks: u64,
    pub elapsed_secs: f64,
    pub peak_speed: f32,
    pub start_speed_xyz: Option<f32>,
    pub prev_speed: f32,
    pub smoothed_speed_delta: f32,
    pub air_strafe_ticks: u64,
    pub synced_strafe_ticks: u64,
    pub prev_yaw: f32,
    pub finish_summary: Option<FinishSummary>,
    pub last_keys: KeyVisualState,
    pub was_in_start_zone: bool,
    pub activator_name: String,
    pub kitsune_overlay_timer: f32,
    pub secret_teleporter_timer: f32,
    pub secret_music_requested: bool,
}

impl GameSession {
    pub fn new(level: Level) -> Self {
        Self::with_rules(level, MovementRules::Local, TickRate::Tick66)
    }

    pub fn with_rules(level: Level, rules: MovementRules, rate: TickRate) -> Self {
        let player = PlayerState::spawn_at(level.spawn.origin, level.spawn.yaw);
        let prev_player = player.clone();
        let start_yaw = player.yaw;
        let mut session = Self {
            tutorial: tutorial::Tutorial::new(&level),
            rules,
            record_key: rules.record_key(&level.id, rate),
            level,
            player,
            prev_player,
            phase: RunPhase::InStartZone,
            run_ticks: 0,
            elapsed_secs: 0.0,
            peak_speed: 0.0,
            start_speed_xyz: None,
            prev_speed: 0.0,
            smoothed_speed_delta: 0.0,
            air_strafe_ticks: 0,
            synced_strafe_ticks: 0,
            prev_yaw: start_yaw,
            finish_summary: None,
            last_keys: KeyVisualState::default(),
            was_in_start_zone: true,
            activator_name: String::new(),
            kitsune_overlay_timer: 0.0,
            secret_teleporter_timer: 0.0,
            secret_music_requested: false,
        };
        session.was_in_start_zone = session.player_in_zone(&ZoneKind::Start);
        session
    }

    pub fn reset_to_start(&mut self) {
        self.tutorial = tutorial::Tutorial::new(&self.level);
        self.player = PlayerState::spawn_at(self.level.spawn.origin, self.level.spawn.yaw);
        self.prev_player = self.player.clone();
        self.phase = RunPhase::InStartZone;
        self.run_ticks = 0;
        self.elapsed_secs = 0.0;
        self.peak_speed = 0.0;
        self.start_speed_xyz = None;
        self.prev_speed = 0.0;
        self.smoothed_speed_delta = 0.0;
        self.air_strafe_ticks = 0;
        self.synced_strafe_ticks = 0;
        self.prev_yaw = self.player.yaw;
        self.finish_summary = None;
        self.activator_name.clear();
        self.was_in_start_zone = self.player_in_zone(&ZoneKind::Start);
    }

    pub fn kitsune_overlay_alpha(&self) -> f32 {
        if self.kitsune_overlay_timer > 0.0 {
            75.0 / 255.0
        } else {
            0.0
        }
    }

    pub fn take_secret_music_request(&mut self) -> bool {
        let req = self.secret_music_requested;
        self.secret_music_requested = false;
        req
    }

    fn passes_filter(&self, filtername: &Option<String>) -> bool {
        let Some(fname) = filtername else {
            return true;
        };
        let Some(filter) = self.level.activator_filters.get(fname) else {
            return true;
        };
        let matched = self.activator_name == filter.filtername;
        if filter.negated { !matched } else { matched }
    }

    pub fn step_tick(
        &mut self,
        cmd: InputCmd,
        tick_interval: f32,
        records: &mut RecordsStore,
        records_path: &Path,
    ) {
        self.prev_player = self.player.clone();
        self.prev_speed = self.player.horizontal_speed();

        self.last_keys = KeyVisualState {
            w: cmd.forward_move > 0.1,
            s: cmd.forward_move < -0.1,
            d: cmd.side_move > 0.1,
            a: cmd.side_move < -0.1,
            jump: cmd.jump,
            duck: cmd.duck,
            turn_left: cmd.turn_left,
            turn_right: cmd.turn_right,
        };

        if self.kitsune_overlay_timer > 0.0 {
            self.kitsune_overlay_timer = (self.kitsune_overlay_timer - tick_interval).max(0.0);
        }
        if self.secret_teleporter_timer > 0.0 {
            self.secret_teleporter_timer = (self.secret_teleporter_timer - tick_interval).max(0.0);
        }

        let mut world = WorldCollision::new(&self.level.solid_brushes, self.level.brush_bvh.as_ref());
        if self.rules == MovementRules::Surf && self.level.id.starts_with("surf_") {
            world.surf_triggers = Some(&self.level.triggers);
        }
        let path = step_player_world(
            &mut self.player,
            world,
            cmd,
            tick_interval,
            self.rules,
        );

        let mut delta_yaw = self.player.yaw - self.prev_yaw;
        while delta_yaw > 180.0 {
            delta_yaw -= 360.0;
        }
        while delta_yaw < -180.0 {
            delta_yaw += 360.0;
        }
        self.prev_yaw = self.player.yaw;

        let post_step_speed = self.player.horizontal_speed();

        // Count pure free-air strafe sync (excluding ramp contact where holding A/D into
        // the slope with steady aim is optimal). A tick is synced when turning in the
        // matching direction without overturning into speed loss.
        if self.phase == RunPhase::Running
            && !self.player.on_ground
            && !self.player.on_ramp
            && cmd.side_move.abs() > 0.1
        {
            self.air_strafe_ticks += 1;
            let matching_dir = (cmd.side_move > 0.1 && delta_yaw < -0.005)
                || (cmd.side_move < -0.1 && delta_yaw > 0.005);
            let gained_or_held = post_step_speed >= self.prev_speed - 0.05
                || post_step_speed >= SV_MAXVELOCITY - 1.0;
            if matching_dir && gained_or_held {
                self.synced_strafe_ticks += 1;
            }
        }

        let player_box = self.player.world_aabb();
        let mut in_start = false;
        let mut in_finish = false;
        let mut in_fail = false;
        let mut runway = None;
        let mut hit_teleport = None;
        let mut push_applied: Option<(Vec3, f32)> = None;
        let mut pending_name: Option<String> = None;
        let mut hit_secret_button: Option<f32> = None;

        let mut contacts = Vec::new();
        for trigger in &self.level.triggers {
            let at_end = player_box.intersects(&trigger.bounds)
                && aabb_intersects_brushes(player_box, &trigger.brushes);
            // Start timing depends on leaving the volume, not passing through it.
            match trigger.kind {
                ZoneKind::Start => {
                    in_start |= at_end;
                    continue;
                }
                ZoneKind::Lesson(lesson) => {
                    if at_end {
                        runway = Some((lesson, trigger.bounds));
                    }
                    continue;
                }
                _ => {}
            }
            let entry = path.sweeps().iter().enumerate().find_map(|(i, sweep)| {
                let fraction = trigger_entry(
                    sweep.start,
                    sweep.end,
                    self.player.hull_mins(),
                    self.player.hull_maxs(),
                    trigger,
                )?;
                Some((i as f32 + fraction, Some(sweep.velocity)))
            });
            if let Some((time, velocity)) = entry {
                contacts.push((time, velocity, trigger));
            } else if at_end {
                contacts.push((path.sweeps().len() as f32, None, trigger));
            }
        }

        // Resolve competing teleporters in travel order, independent of BSP order.
        contacts.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, arrival_velocity, trigger) in contacts {
            match &trigger.kind {
                ZoneKind::Lesson(_) | ZoneKind::Start => unreachable!(),
                ZoneKind::Finish => in_finish = true,
                ZoneKind::Fail => in_fail = true,
                ZoneKind::Teleport {
                    target,
                    reset_velocity,
                    targetname,
                    start_disabled,
                    filtername,
                } => {
                    let enabled = !*start_disabled
                        || (targetname.as_deref() == Some("secretteleporter")
                            && self.secret_teleporter_timer > 0.0);
                    if !enabled || !self.passes_filter(filtername) {
                        continue;
                    }
                    let destinations = &self.level.teleport_dests;
                    let dest = destinations.get(target)
                        .or_else(|| destinations.get(&target.to_ascii_lowercase()));
                    if let Some(dest) = dest {
                        if self.rules == MovementRules::Surf && let Some(velocity) = arrival_velocity {
                            self.player.velocity = velocity;
                        }
                        hit_teleport = Some((dest, *reset_velocity));
                        break;
                    }
                }
                ZoneKind::Push { dir, speed } => {
                    push_applied = Some((*dir, *speed));
                }
                ZoneKind::SetActivatorName { name, filtername } => {
                    if self.passes_filter(filtername) {
                        pending_name = Some(name.clone());
                    }
                }
                ZoneKind::SecretButton { wait_secs } => {
                    if self.kitsune_overlay_timer <= 0.0 {
                        hit_secret_button = Some(*wait_secs);
                    }
                }
            }
        }

        if let Some(new_name) = pending_name {
            self.activator_name = new_name;
        }

        if let Some(wait_secs) = hit_secret_button {
            self.kitsune_overlay_timer = wait_secs;
            self.secret_teleporter_timer = 3.0;
            self.secret_music_requested = true;
        }

        if let Some((dir, speed)) = push_applied {
            if dir.z > 0.1 && self.player.on_ground {
                self.player.on_ground = false;
                self.player.origin.z += 1.0;
            }
            let along = self.player.velocity.dot(dir);
            if along < speed {
                self.player.velocity += dir * (speed - along);
            }
        }

        if let Some(tutorial) = &mut self.tutorial
            && self.phase != RunPhase::Finished
        {
            if self.player.on_ground || in_fail {
                if let Some(origin) = tutorial.land(self.player.origin.x, runway, in_finish, in_fail) {
                    self.player = PlayerState::spawn_at(origin, 0.0);
                    self.player.old_jump_button = cmd.jump;
                    self.prev_player = self.player.clone();
                    self.prev_yaw = self.player.yaw;
                    self.prev_speed = 0.0;
                    self.smoothed_speed_delta = 0.0;
                    in_start = self.player_in_zone(&ZoneKind::Start);
                    in_finish = false;
                    in_fail = false;
                } else if in_finish {
                    self.player.velocity = Vec3::ZERO;
                }
            } else {
                tutorial.fly(&self.player, cmd, delta_yaw);
                in_finish = false;
            }
        }

        if in_fail {
            self.reset_to_start();
            return;
        }

        if in_finish && self.phase == RunPhase::Running {
            let time_secs = self.elapsed_secs + tick_interval as f64;
            let sync_pct = self.strafe_sync_pct();
            let (is_new_pb, prev_pb) =
                records.record_completion(&self.record_key, time_secs, self.peak_speed);
            records.save(records_path);

            self.phase = RunPhase::Finished;
            self.finish_summary = Some(FinishSummary {
                time_secs,
                is_new_pb,
                pb_delta_secs: prev_pb.map(|p| time_secs - p),
                peak_speed: self.peak_speed,
                start_speed_xyz: self.start_speed_xyz,
                strafe_sync_pct: sync_pct,
            });
        }

        if let Some((dest, reset_vel)) = hit_teleport {
            self.player.origin = dest.origin;
            self.player.yaw = dest.yaw;
            self.player.needs_categorize = true;
            self.prev_player.origin = dest.origin;
            self.prev_player.view_offset_z = self.player.view_offset_z;
            self.prev_yaw = dest.yaw;
            if reset_vel {
                // CS:S / KSF stage teleporters zero horizontal speed while retaining
                // vertical (Z) momentum so falling into a teleporter lands sooner.
                self.player.velocity.x = 0.0;
                self.player.velocity.y = 0.0;
            }
            if !in_finish {
                in_start = self.player_in_zone(&ZoneKind::Start);
            }
        }

        if in_start {
            if self.phase != RunPhase::InStartZone && self.phase != RunPhase::Finished {
                self.phase = RunPhase::InStartZone;
                self.run_ticks = 0;
                self.elapsed_secs = 0.0;
                self.peak_speed = 0.0;
                self.start_speed_xyz = None;
                self.air_strafe_ticks = 0;
                self.synced_strafe_ticks = 0;
                self.finish_summary = None;
            }
            self.was_in_start_zone = true;
        } else if self.was_in_start_zone && self.phase == RunPhase::InStartZone {
            let horiz = self.player.horizontal_speed();
            if self.level.bsp_scene.is_none() && horiz > START_ZONE_SPEED_CAP {
                let scale = START_ZONE_SPEED_CAP / horiz;
                self.player.velocity.x *= scale;
                self.player.velocity.y *= scale;
            }
            self.was_in_start_zone = false;
            self.phase = RunPhase::Running;
            self.run_ticks = 1;
            self.elapsed_secs = tick_interval as f64;
            self.peak_speed = self.player.horizontal_speed();
            self.start_speed_xyz = Some(self.player.speed_3d());
        } else if self.phase == RunPhase::Running {
            self.run_ticks += 1;
            self.elapsed_secs += tick_interval as f64;
        }

        let cur_speed = self.player.horizontal_speed();
        if self.phase == RunPhase::Running && cur_speed > self.peak_speed {
            self.peak_speed = cur_speed;
        }
        let instant_delta = cur_speed - self.prev_speed;
        self.smoothed_speed_delta = self.smoothed_speed_delta * 0.75 + instant_delta * 0.25;
    }

    pub(crate) fn player_in_zone(&self, kind: &ZoneKind) -> bool {
        let player_box = self.player.world_aabb();
        for trigger in &self.level.triggers {
            if &trigger.kind == kind
                && player_box.intersects(&trigger.bounds)
                && aabb_intersects_brushes(player_box, &trigger.brushes)
            {
                return true;
            }
        }
        false
    }

    pub fn strafe_sync_pct(&self) -> f32 {
        if self.air_strafe_ticks == 0 {
            100.0
        } else {
            (self.synced_strafe_ticks as f32 / self.air_strafe_ticks as f32) * 100.0
        }
    }

    pub fn interpolated_eye_pos(&self, alpha: f32) -> Vec3 {
        let a = alpha.clamp(0.0, 1.0);
        self.prev_player
            .eye_position()
            .lerp(self.player.eye_position(), a)
    }

    pub fn hud_snapshot(&self, records: &RecordsStore, fps: f32, tick_rate: TickRate) -> HudSnapshot {
        let elapsed_secs = match &self.finish_summary {
            Some(fin) if self.phase == RunPhase::Finished => fin.time_secs,
            _ => self.elapsed_secs,
        };
        HudSnapshot {
            tutorial: self.tutorial.as_ref().map(|t| t.guide),
            level_name: self.level.name.clone(),
            phase: self.phase,
            elapsed_secs,
            personal_best: records.best_time(&self.record_key),
            speed: self.player.horizontal_speed(),
            speed_delta: self.smoothed_speed_delta,
            peak_speed: self.peak_speed,
            start_speed_xyz: self.start_speed_xyz,
            strafe_sync_pct: self.strafe_sync_pct(),
            on_ground: self.player.on_ground,
            on_ramp: self.player.on_ramp,
            keys: self.last_keys,
            finish_summary: self.finish_summary.clone(),
            fps,
            tick_rate,
        }
    }
}

pub fn format_surf_time(secs: f64) -> String {
    let total_ms = (secs.max(0.0) * 1000.0).round() as u64;
    let mins = total_ms / 60_000;
    let rem_ms = total_ms % 60_000;
    let whole_secs = rem_ms / 1000;
    let ms = rem_ms % 1000;
    format!("{:02}:{:02}.{:03}", mins, whole_secs, ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::{Aabb, Plane, SolidBrush, SpawnPoint, TeleportDest, TriggerZone};
    use crate::physics::constants::TICK_INTERVAL;
    use std::collections::HashMap;

    fn make_box(min: Vec3, max: Vec3) -> SolidBrush {
        SolidBrush {
            planes: vec![
                Plane::new(Vec3::X, max.x),
                Plane::new(-Vec3::X, -min.x),
                Plane::new(Vec3::Y, max.y),
                Plane::new(-Vec3::Y, -min.y),
                Plane::new(Vec3::Z, max.z),
                Plane::new(-Vec3::Z, -min.z),
            ],
            bounds: Aabb::new(min, max),
        }
    }

    #[test]
    fn start_zone_caps_xy_at_350_and_records_xyz_start_speed_above_400() {
        let floor = make_box(Vec3::new(-256.0, -256.0, -64.0), Vec3::new(128.0, 256.0, 0.0));
        let start_brush = make_box(Vec3::new(-256.0, -256.0, 0.0), Vec3::new(128.0, 256.0, 256.0));
        let level = Level {
            id: "test_start".into(),
            name: "Test Start".into(),
            author: "test".into(),
            description: String::new(),
            path: PathBuf::from("test.map"),
            spawn: SpawnPoint {
                origin: Vec3::new(100.0, 0.0, 40.0),
                yaw: 0.0,
            },
            solid_brushes: vec![floor],
            brush_bvh: None,
            triggers: vec![TriggerZone {
                kind: ZoneKind::Start,
                bounds: start_brush.bounds,
                brushes: vec![start_brush],
            }],
            teleport_dests: HashMap::new(),
            activator_filters: HashMap::new(),
            vertices: Vec::new(),
            indices: Vec::new(),
            zone_vertices: Vec::new(),
            zone_indices: Vec::new(),
            bsp_scene: None,
        };

        let mut session = GameSession::new(level);
        assert!(session.was_in_start_zone);
        // Simulate leaving start zone while pre-strafed (420 XY > 350 cap) AND falling (-310 Z)
        session.player.origin = Vec3::new(142.0, 0.0, 20.0);
        session.player.velocity = Vec3::new(420.0, 0.0, -310.0);

        let mut records = RecordsStore::default();
        session.step_tick(
            InputCmd::default(),
            TICK_INTERVAL,
            &mut records,
            Path::new("/tmp/surfsup_test_records_unused.json"),
        );

        assert_eq!(session.phase, RunPhase::Running);
        assert!(
            (session.player.horizontal_speed() - START_ZONE_SPEED_CAP).abs() < 1e-2,
            "XY speed should cap at 350 u/s, got {}",
            session.player.horizontal_speed()
        );
        let start_xyz = session.start_speed_xyz.expect("start_speed_xyz recorded");
        assert!(
            start_xyz > 450.0,
            "XYZ start speed should include preserved falling velocity (>450 u/s), got {}",
            start_xyz
        );
    }

    fn portal_level() -> Level {
        let dest_floor = make_box(Vec3::new(900.0, -256.0, 0.0), Vec3::new(1500.0, 256.0, 64.0));
        let tp_brush = make_box(Vec3::new(-64.0, -64.0, 0.0), Vec3::new(64.0, 64.0, 128.0));
        let mut teleport_dests = HashMap::new();
        teleport_dests.insert(
            "stage2".to_string(),
            TeleportDest {
                targetname: "stage2".to_string(),
                origin: Vec3::new(1200.0, 0.0, 200.0),
                yaw: 0.0,
            },
        );
        Level {
            id: "test_tp".into(),
            name: "Test TP".into(),
            author: "test".into(),
            description: String::new(),
            path: PathBuf::from("test_tp.map"),
            spawn: SpawnPoint {
                origin: Vec3::new(0.0, 0.0, 64.0),
                yaw: 0.0,
            },
            solid_brushes: vec![dest_floor],
            brush_bvh: None,
            triggers: vec![TriggerZone {
                kind: ZoneKind::Teleport {
                    target: "stage2".to_string(),
                    reset_velocity: true,
                    targetname: None,
                    start_disabled: false,
                    filtername: None,
                },
                bounds: tp_brush.bounds,
                brushes: vec![tp_brush],
            }],
            teleport_dests,
            activator_filters: HashMap::new(),
            vertices: Vec::new(),
            indices: Vec::new(),
            zone_vertices: Vec::new(),
            zone_indices: Vec::new(),
            bsp_scene: None,
        }
    }

    #[test]
    fn fast_portal_crossings_precede_walls_and_respect_stage_velocity_reset() {
        for (wall_x, reset) in [(None, false), (Some(60.0), false), (Some(60.0), true)] {
            let mut level = portal_level();
            let thin = make_box(Vec3::new(23.0, -60.0, 0.0), Vec3::new(24.0, 60.0, 128.0));
            let portal = &mut level.triggers[0];
            portal.bounds = thin.bounds;
            portal.brushes = vec![thin];
            if let ZoneKind::Teleport { reset_velocity, .. } = &mut portal.kind {
                *reset_velocity = reset;
            }
            if let Some(x) = wall_x {
                level.solid_brushes.push(make_box(
                    Vec3::new(x, -100.0, 0.0), Vec3::new(x + 32.0, 100.0, 256.0),
                ));
            }
            let mut session = GameSession::with_rules(level, MovementRules::Surf, TickRate::Tick66);
            session.player.velocity = Vec3::new(3400.0, 0.0, -100.0);
            session.step_tick(
                InputCmd::default(), TICK_INTERVAL, &mut RecordsStore::default(), Path::new("unused"),
            );
            assert_eq!(session.player.origin, Vec3::new(1200.0, 0.0, 200.0));
            assert_eq!(session.player.velocity.x, if reset { 0.0 } else { 3400.0 });
            assert_eq!(session.player.velocity.z, -112.0);
        }
    }

    #[test]
    fn surf_jump_touches_a_thin_booster_in_the_floor_probe_gap() {
        let mut level = portal_level();
        level.spawn.origin = Vec3::new(0.0, 0.0, 4.0);
        level.solid_brushes = vec![make_box(Vec3::splat(-200.0), Vec3::new(200.0, 200.0, 0.0))];
        let thin = make_box(Vec3::new(-64.0, -64.0, 0.0), Vec3::new(64.0, 64.0, 0.5));
        level.triggers = vec![TriggerZone {
            bounds: thin.bounds,
            brushes: vec![thin],
            kind: ZoneKind::Push { dir: Vec3::Z, speed: 750.0 },
        }];
        let mut session = GameSession::with_rules(level, MovementRules::Surf, TickRate::Tick66);
        session.player.velocity.z = -180.0;
        session.step_tick(
            InputCmd { jump: true, ..Default::default() },
            TICK_INTERVAL, &mut RecordsStore::default(), Path::new("unused"),
        );
        assert_eq!(session.player.velocity.z, 750.0);
        assert!(!session.player.on_ground);
    }

    #[test]
    fn ducked_sweep_cannot_touch_a_portal_above_a_low_roof() {
        let mut level = portal_level();
        let ceiling = make_box(Vec3::new(-100.0, -100.0, 112.0), Vec3::new(100.0, 100.0, 116.0));
        level.solid_brushes.push(ceiling);
        let overhead = make_box(Vec3::new(18.0, -64.0, 116.0), Vec3::new(19.0, 64.0, 150.0));
        level.triggers[0].bounds = overhead.bounds;
        level.triggers[0].brushes = vec![overhead];
        let mut session = GameSession::with_rules(level, MovementRules::Surf, TickRate::Tick66);
        session.player.ducked = true;
        session.player.old_duck_button = true;
        session.player.velocity.x = 2800.0;
        session.step_tick(
            InputCmd { duck: true, ..Default::default() },
            TICK_INTERVAL, &mut RecordsStore::default(), Path::new("unused"),
        );
        assert_eq!(session.player.origin.x, 42.0);
    }

    #[test]
    fn stage_teleporter_retains_vertical_velocity_so_falling_lands_sooner() {
        let level = portal_level();
        let run_tp = |entry_vz: f32| -> (f32, usize) {
            let mut s = GameSession::new(level.clone());
            s.player.velocity = Vec3::new(800.0, 0.0, entry_vz);
            let mut records = RecordsStore::default();
            s.step_tick(
                InputCmd::default(),
                TICK_INTERVAL,
                &mut records,
                Path::new("/tmp/surfsup_test_records_unused.json"),
            );
            let post_tp_xy = s.player.horizontal_speed();
            assert!(post_tp_xy < 1e-3, "XY speed should reset on stage teleporter");
            let mut ticks = 0;
            while !s.player.on_ground && ticks < 120 {
                s.step_tick(
                    InputCmd::default(),
                    TICK_INTERVAL,
                    &mut records,
                    Path::new("/tmp/surfsup_test_records_unused.json"),
                );
                ticks += 1;
            }
            (s.player.velocity.z, ticks)
        };

        let (_, ticks_falling) = run_tp(-350.0);
        let (_, ticks_rising) = run_tp(250.0);
        assert!(
            ticks_falling + 20 < ticks_rising,
            "falling into teleporter should land much sooner than rising: falling={} ticks, rising={} ticks",
            ticks_falling,
            ticks_rising
        );
    }
}
