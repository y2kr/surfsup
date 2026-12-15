use crate::level::{Level, ZoneKind};
use crate::persistence::RecordsStore;
use crate::physics::constants::{START_ZONE_SPEED_CAP, TICK_INTERVAL};
use crate::physics::movement::step_player;
use crate::physics::trace::aabb_intersects_brushes;
use crate::physics::{InputCmd, PlayerState};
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
    pub level_name: String,
    pub phase: RunPhase,
    pub elapsed_secs: f64,
    pub personal_best: Option<f64>,
    pub speed: f32,
    pub speed_delta: f32,
    pub peak_speed: f32,
    pub strafe_sync_pct: f32,
    pub on_ground: bool,
    pub on_ramp: bool,
    pub keys: KeyVisualState,
    pub finish_summary: Option<FinishSummary>,
    pub fps: f32,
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
    pub level: Level,
    pub player: PlayerState,
    pub prev_player: PlayerState,
    pub phase: RunPhase,
    pub run_ticks: u64,
    pub peak_speed: f32,
    pub prev_speed: f32,
    pub smoothed_speed_delta: f32,
    pub air_strafe_ticks: u64,
    pub synced_strafe_ticks: u64,
    pub prev_yaw: f32,
    pub finish_summary: Option<FinishSummary>,
    pub last_keys: KeyVisualState,
    pub was_in_start_zone: bool,
}

impl GameSession {
    pub fn new(level: Level) -> Self {
        let player = PlayerState::spawn_at(level.spawn.origin, level.spawn.yaw);
        let prev_player = player.clone();
        let start_yaw = player.yaw;
        let mut session = Self {
            level,
            player,
            prev_player,
            phase: RunPhase::InStartZone,
            run_ticks: 0,
            peak_speed: 0.0,
            prev_speed: 0.0,
            smoothed_speed_delta: 0.0,
            air_strafe_ticks: 0,
            synced_strafe_ticks: 0,
            prev_yaw: start_yaw,
            finish_summary: None,
            last_keys: KeyVisualState::default(),
            was_in_start_zone: true,
        };
        session.was_in_start_zone = session.player_in_zone(&ZoneKind::Start);
        session
    }

    pub fn reset_to_start(&mut self) {
        self.player = PlayerState::spawn_at(self.level.spawn.origin, self.level.spawn.yaw);
        self.prev_player = self.player.clone();
        self.phase = RunPhase::InStartZone;
        self.run_ticks = 0;
        self.peak_speed = 0.0;
        self.prev_speed = 0.0;
        self.smoothed_speed_delta = 0.0;
        self.air_strafe_ticks = 0;
        self.synced_strafe_ticks = 0;
        self.prev_yaw = self.player.yaw;
        self.finish_summary = None;
        self.was_in_start_zone = self.player_in_zone(&ZoneKind::Start);
    }

    pub fn step_tick(
        &mut self,
        cmd: InputCmd,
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

        step_player(&mut self.player, &self.level.solid_brushes, cmd);

        let mut delta_yaw = self.player.yaw - self.prev_yaw;
        while delta_yaw > 180.0 {
            delta_yaw -= 360.0;
        }
        while delta_yaw < -180.0 {
            delta_yaw += 360.0;
        }
        self.prev_yaw = self.player.yaw;

        if self.phase == RunPhase::Running && !self.player.on_ground && cmd.side_move.abs() > 0.1 {
            self.air_strafe_ticks += 1;
            let synced = (cmd.side_move > 0.1 && delta_yaw < -0.005)
                || (cmd.side_move < -0.1 && delta_yaw > 0.005);
            if synced {
                self.synced_strafe_ticks += 1;
            }
        }

        let player_box = self.player.world_aabb();
        let mut in_start = false;
        let mut in_finish = false;
        let mut in_fail = false;
        let mut hit_teleport: Option<(String, bool)> = None;

        for trigger in &self.level.triggers {
            if !player_box.intersects(&trigger.bounds) {
                continue;
            }
            if !aabb_intersects_brushes(player_box, &trigger.brushes) {
                continue;
            }
            match &trigger.kind {
                ZoneKind::Start => in_start = true,
                ZoneKind::Finish => in_finish = true,
                ZoneKind::Fail => in_fail = true,
                ZoneKind::Teleport {
                    target,
                    reset_velocity,
                } => {
                    hit_teleport = Some((target.clone(), *reset_velocity));
                }
            }
        }

        if in_fail {
            self.reset_to_start();
            return;
        }

        if let Some((target_name, reset_vel)) = hit_teleport {
            if let Some(dest) = self.level.teleport_dests.get(&target_name) {
                self.player.origin = dest.origin;
                self.player.yaw = dest.yaw;
                self.prev_player.origin = dest.origin;
                self.prev_yaw = dest.yaw;
                if reset_vel {
                    self.player.velocity = Vec3::ZERO;
                }
            }
        }

        if in_start {
            if self.phase != RunPhase::InStartZone {
                self.phase = RunPhase::InStartZone;
                self.run_ticks = 0;
                self.peak_speed = 0.0;
                self.air_strafe_ticks = 0;
                self.synced_strafe_ticks = 0;
                self.finish_summary = None;
            }
            self.was_in_start_zone = true;
        } else if self.was_in_start_zone && self.phase == RunPhase::InStartZone {
            let horiz = self.player.horizontal_speed();
            if horiz > START_ZONE_SPEED_CAP {
                let scale = START_ZONE_SPEED_CAP / horiz;
                self.player.velocity.x *= scale;
                self.player.velocity.y *= scale;
            }
            self.was_in_start_zone = false;
            self.phase = RunPhase::Running;
            self.run_ticks = 1;
            self.peak_speed = self.player.horizontal_speed();
        } else if self.phase == RunPhase::Running {
            self.run_ticks += 1;
        }

        let cur_speed = self.player.horizontal_speed();
        if self.phase == RunPhase::Running && cur_speed > self.peak_speed {
            self.peak_speed = cur_speed;
        }
        let instant_delta = cur_speed - self.prev_speed;
        self.smoothed_speed_delta = self.smoothed_speed_delta * 0.75 + instant_delta * 0.25;

        if in_finish && self.phase == RunPhase::Running {
            let time_secs = self.run_ticks as f64 * TICK_INTERVAL as f64;
            let sync_pct = self.strafe_sync_pct();
            let (is_new_pb, prev_pb) =
                records.record_completion(&self.level.id, time_secs, self.peak_speed);
            records.save(records_path);

            self.phase = RunPhase::Finished;
            self.finish_summary = Some(FinishSummary {
                time_secs,
                is_new_pb,
                pb_delta_secs: prev_pb.map(|p| time_secs - p),
                peak_speed: self.peak_speed,
                strafe_sync_pct: sync_pct,
            });
        }
    }

    fn player_in_zone(&self, kind: &ZoneKind) -> bool {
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

    pub fn hud_snapshot(&self, records: &RecordsStore, fps: f32) -> HudSnapshot {
        let elapsed_secs = match &self.finish_summary {
            Some(fin) if self.phase == RunPhase::Finished => fin.time_secs,
            _ => self.run_ticks as f64 * TICK_INTERVAL as f64,
        };
        HudSnapshot {
            level_name: self.level.name.clone(),
            phase: self.phase,
            elapsed_secs,
            personal_best: records.best_time(&self.level.id),
            speed: self.player.horizontal_speed(),
            speed_delta: self.smoothed_speed_delta,
            peak_speed: self.peak_speed,
            strafe_sync_pct: self.strafe_sync_pct(),
            on_ground: self.player.on_ground,
            on_ramp: self.player.on_ramp,
            keys: self.last_keys,
            finish_summary: self.finish_summary.clone(),
            fps,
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
