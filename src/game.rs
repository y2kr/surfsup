pub mod tutorial;
pub mod zone_editor;

use crate::level::zones::MapCourseType;
use crate::level::{
    DynamicEntityKind, EntityAction, EntityEvent, Level, SolidBrush, TeleportDest, ZoneKind,
};
use crate::persistence::RecordsStore;
use crate::physics::constants::{START_ZONE_SPEED_CAP, SV_MAXVELOCITY};
use crate::physics::movement::step_player_world;
use crate::physics::trace::{aabb_intersects_brushes, trigger_entry, WorldCollision};
use crate::physics::{InputCmd, MovementRules, PlayerState, TickRate};
use crate::progression::{Medal, MedalTimes, ProgressSnapshot, XpAward};
use crate::renderer::EntityRenderState;
use glam::Vec3;
use std::collections::{BTreeMap, HashMap, HashSet};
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
    pub track_label: String,
    pub xp_award: Option<XpAward>,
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
pub struct SplitPopup {
    pub stage_label: String,
    pub split_time_secs: f64,
    pub delta_secs: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct HudSnapshot {
    pub tutorial: Option<tutorial::Guide>,
    /// Current stage/checkpoint display label (e.g. `"Stage 3 / 18"`, `"Red"`, `"CP 2 / 6"`).
    pub stage_label: Option<String>,
    /// Active bonus track name if surfing a bonus (e.g. `"Bonus 1"`).
    pub active_bonus_label: Option<String>,
    /// Recent stage/checkpoint split delta vs PB.
    pub split_popup: Option<SplitPopup>,
    pub restart_hold: Option<f32>,
    pub level_name: String,
    pub tier: u8,
    pub medal_times: MedalTimes,
    pub best_medal: Option<Medal>,
    pub player_progress: ProgressSnapshot,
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
    pub has_checkpoint: bool,
    pub used_checkpoint: bool,
    pub zone_editor_hud: Option<zone_editor::ZoneEditorHud>,
    pub fps: f32,
    pub tick_rate: TickRate,
}

#[derive(Debug, Clone)]
pub enum UiAction {
    None,
    SelectLevel(PathBuf),
    RefreshLevels,
    ImportFromFilePicker,
    ImportFromUrl(String),
    PickCssFolder,
    ToggleZoneEditor,
    JumpToBonus(u32),
    ResumeGame,
    RestartRun,
    ReturnToLevelSelect,
    QuitApp,
}

#[derive(Debug, Clone)]
pub(crate) struct Checkpoint {
    player: PlayerState,
    current_stage: Option<u32>,
    active_bonus: Option<u32>,
    last_teleport_dest: Option<TeleportDest>,
    activator_name: String,
}

#[derive(Debug, Clone)]
struct RuntimeEntityState {
    visible: bool,
    solid: bool,
    alpha: f32,
    enabled: bool,
    move_progress: f32,
    opening: bool,
    cooldown: f32,
}

#[derive(Debug, Clone)]
struct PendingIoEvent {
    fire_at: f32,
    target_name: String,
    action: EntityAction,
}

pub struct GameSession {
    tutorial: Option<tutorial::Tutorial>,
    /// 1-based stage (staged map) or checkpoint (linear map) index currently active.
    pub current_stage: Option<u32>,
    /// 1-based active bonus track index, if the player is currently running a bonus.
    pub active_bonus: Option<u32>,
    /// Fallback teleport checkpoint when entering any non-spawn teleporter (even on un-zoned
    /// maps or side/bonus portals) so tap-R always retries from the last entered stage/portal.
    pub last_teleport_dest: Option<TeleportDest>,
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
    /// Per-run cumulative split times upon reaching each stage/checkpoint index.
    pub run_splits: BTreeMap<u32, f64>,
    split_popup: Option<(SplitPopup, f32)>,
    sim_time: f32,
    entity_states: HashMap<u32, RuntimeEntityState>,
    trigger_cooldowns: HashMap<u32, f32>,
    fired_once_outputs: Vec<bool>,
    consumed_push_triggers: HashSet<usize>,
    pending_io: Vec<PendingIoEvent>,
    pending_sounds: Vec<String>,
    dynamic_solid_cache: Vec<SolidBrush>,
    pub(crate) checkpoint: Option<Checkpoint>,
    pub used_checkpoint: bool,
    respawned: bool,
    pub zone_editor: zone_editor::ZoneEditor,
}

impl GameSession {
    pub fn new(level: Level) -> Self {
        Self::with_rules(level, MovementRules::Local, TickRate::Tick66)
    }

    pub fn with_rules(level: Level, rules: MovementRules, rate: TickRate) -> Self {
        let player = PlayerState::spawn_at(level.spawn.origin, level.spawn.yaw);
        let prev_player = player.clone();
        let start_yaw = player.yaw;
        let entity_states = build_initial_entity_states(&level);
        let fired_once_outputs = vec![false; level.io_outputs.len()];
        let mut session = Self {
            tutorial: tutorial::Tutorial::new(&level),
            current_stage: None,
            active_bonus: None,
            last_teleport_dest: None,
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
            run_splits: BTreeMap::new(),
            split_popup: None,
            sim_time: 0.0,
            entity_states,
            trigger_cooldowns: HashMap::new(),
            fired_once_outputs,
            consumed_push_triggers: HashSet::new(),
            pending_io: Vec::new(),
            pending_sounds: Vec::new(),
            dynamic_solid_cache: Vec::new(),
            checkpoint: None,
            used_checkpoint: false,
            respawned: false,
            zone_editor: zone_editor::ZoneEditor::default(),
        };
        session.rebuild_dynamic_solids();
        session.was_in_start_zone = session.player_in_zone(&ZoneKind::Start);
        session
    }

    pub fn has_stage_retry(&self) -> bool {
        self.current_stage.is_some()
            || self.active_bonus.is_some()
            || self.last_teleport_dest.is_some()
    }

    pub fn current_stage_name(&self) -> Option<String> {
        if let Some(idx) = self.current_stage {
            if let Some(stage) = self.level.zones.stage_by_index(idx) {
                let total = self.level.zones.stages.len();
                return if self.level.zones.map_type == MapCourseType::Linear {
                    Some(format!("CP {idx} / {total}"))
                } else if stage.name.eq_ignore_ascii_case(&format!("stage {idx}")) {
                    Some(format!("Stage {idx} / {total}"))
                } else {
                    Some(format!("Stage {idx} / {total} • {}", stage.name))
                };
            }
        }
        self.last_teleport_dest
            .as_ref()
            .map(|d| crate::level::prettify_level_id(&d.targetname))
    }

    pub fn reset_to_start(&mut self) {
        self.current_stage = None;
        self.active_bonus = None;
        self.last_teleport_dest = None;
        self.tutorial = tutorial::Tutorial::new(&self.level);
        self.reset_entities();
        self.respawn(self.level.spawn.origin, self.level.spawn.yaw);
        self.reset_run_stats();
    }

    pub fn retry_stage(&mut self) {
        if let Some(b_idx) = self.active_bonus {
            if let Some(bonus) = self.level.zones.bonus_by_index(b_idx).cloned() {
                self.respawn(Vec3::from_array(bonus.respawn_origin), bonus.respawn_yaw);
                self.reset_run_stats();
                return;
            }
        }
        if let Some(stage) = self
            .current_stage
            .and_then(|idx| self.level.zones.stage_by_index(idx))
            .cloned()
        {
            self.respawn(Vec3::from_array(stage.respawn_origin), stage.respawn_yaw);
            if stage.is_start || self.was_in_start_zone {
                self.reset_run_stats();
            }
            return;
        }
        if let Some(dest) = self.last_teleport_dest.clone() {
            self.respawn(dest.origin, dest.yaw);
            if self.was_in_start_zone {
                self.reset_run_stats();
            }
            return;
        }
        self.reset_to_start();
    }

    pub fn jump_to_bonus(&mut self, bonus_index: u32) -> bool {
        let Some(bonus) = self.level.zones.bonus_by_index(bonus_index).cloned() else {
            return false;
        };
        self.current_stage = None;
        self.last_teleport_dest = None;
        self.active_bonus = Some(bonus_index);
        self.respawn(Vec3::from_array(bonus.respawn_origin), bonus.respawn_yaw);
        self.reset_run_stats();
        true
    }

    fn reset_entities(&mut self) {
        self.entity_states = build_initial_entity_states(&self.level);
        self.trigger_cooldowns.clear();
        self.fired_once_outputs.fill(false);
        self.consumed_push_triggers.clear();
        self.pending_io.clear();
        self.sim_time = 0.0;
        self.rebuild_dynamic_solids();
    }

    fn respawn(&mut self, origin: Vec3, yaw: f32) {
        self.player = PlayerState::spawn_at(origin, yaw);
        self.prev_player = self.player.clone();
        self.prev_yaw = yaw;
        self.prev_speed = 0.0;
        self.smoothed_speed_delta = 0.0;
        self.last_keys = KeyVisualState::default();
        self.activator_name.clear();
        self.was_in_start_zone = self.player_in_active_start_zone();
        self.respawned = true;
    }

    pub fn take_respawned(&mut self) -> bool {
        let respawned = self.respawned;
        self.respawned = false;
        respawned
    }

    pub fn save_checkpoint(&mut self, view_yaw: f32, view_pitch: f32) {
        let mut player = self.player.clone();
        player.yaw = view_yaw;
        player.pitch = view_pitch.clamp(-89.0, 89.0);
        self.checkpoint = Some(Checkpoint {
            player,
            current_stage: self.current_stage,
            active_bonus: self.active_bonus,
            last_teleport_dest: self.last_teleport_dest.clone(),
            activator_name: self.activator_name.clone(),
        });
    }

    pub fn load_checkpoint(&mut self) -> bool {
        let Some(cp) = self.checkpoint.clone() else {
            return false;
        };
        self.player = cp.player;
        self.player.needs_categorize = true;
        self.prev_player = self.player.clone();
        self.prev_yaw = self.player.yaw;
        self.prev_speed = self.player.horizontal_speed();
        self.smoothed_speed_delta = 0.0;
        self.current_stage = cp.current_stage;
        self.active_bonus = cp.active_bonus;
        self.last_teleport_dest = cp.last_teleport_dest;
        self.activator_name = cp.activator_name;
        self.was_in_start_zone = self.player_in_active_start_zone();
        self.phase = if self.was_in_start_zone {
            RunPhase::InStartZone
        } else {
            RunPhase::Running
        };
        self.run_ticks = 0;
        self.elapsed_secs = 0.0;
        self.finish_summary = None;
        self.used_checkpoint = true;
        true
    }

    fn reset_run_stats(&mut self) {
        self.phase = RunPhase::InStartZone;
        self.run_ticks = 0;
        self.elapsed_secs = 0.0;
        self.peak_speed = 0.0;
        self.start_speed_xyz = None;
        self.air_strafe_ticks = 0;
        self.synced_strafe_ticks = 0;
        self.finish_summary = None;
        self.run_splits.clear();
        self.split_popup = None;
        self.used_checkpoint = false;
    }

    pub fn take_pending_sounds(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending_sounds)
    }

    /// Exposes current dynamic entity visibility/alpha map for `BspRenderer`.
    pub fn render_entity_states(&self) -> HashMap<u32, EntityRenderState> {
        self.entity_states
            .iter()
            .map(|(&id, s)| {
                (
                    id,
                    EntityRenderState {
                        visible: s.visible,
                        alpha: s.alpha,
                    },
                )
            })
            .collect()
    }

    /// Reloads synthesized Start/Finish/Stage/Bonus trigger volumes after a Zone Editor edit.
    pub fn apply_updated_zones(&mut self) {
        self.level.triggers.retain(|t| {
            !matches!(
                t.kind,
                ZoneKind::Start
                    | ZoneKind::Finish
                    | ZoneKind::Stage(_)
                    | ZoneKind::BonusStart(_)
                    | ZoneKind::BonusFinish(_)
            )
        });
        crate::level::srff::append_zone_triggers(&self.level.zones, &mut self.level.triggers);
        self.level.spawn = self.level.zones.spawn_point();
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

    fn fire_entity_event(&mut self, source_id: u32, event: EntityEvent) {
        let now = self.sim_time;
        for (idx, out) in self.level.io_outputs.iter().enumerate() {
            if out.source_id != source_id || out.event != event {
                continue;
            }
            if out.fire_once && self.fired_once_outputs.get(idx).copied().unwrap_or(false) {
                continue;
            }
            if out.fire_once {
                if let Some(flag) = self.fired_once_outputs.get_mut(idx) {
                    *flag = true;
                }
            }
            self.pending_io.push(PendingIoEvent {
                fire_at: now + out.delay_secs,
                target_name: out.target_name.clone(),
                action: out.action.clone(),
            });
        }
    }

    fn process_pending_io(&mut self, tick_interval: f32) {
        self.sim_time += tick_interval;
        for cd in self.trigger_cooldowns.values_mut() {
            *cd = (*cd - tick_interval).max(0.0);
        }

        let mut due = Vec::new();
        let mut remaining = Vec::with_capacity(self.pending_io.len());
        for ev in self.pending_io.drain(..) {
            if ev.fire_at <= self.sim_time + 1e-4 {
                due.push(ev);
            } else {
                remaining.push(ev);
            }
        }
        self.pending_io = remaining;

        let mut solids_dirty = false;
        for ev in due {
            if ev.target_name == "!activator" {
                match ev.action {
                    EntityAction::SetActivatorName(name) => self.activator_name = name,
                    EntityAction::SetGravity(g) => self.player.gravity_scale = g,
                    EntityAction::AddBaseVelocity(v) => {
                        self.player.velocity += Vec3::from_array(v);
                    }
                    _ => {}
                }
                continue;
            }

            // Match all dynamic entities with this targetname
            for ent in &self.level.dynamic_entities {
                if !ent.targetname.eq_ignore_ascii_case(&ev.target_name) {
                    continue;
                }
                let Some(state) = self.entity_states.get_mut(&ent.id) else {
                    continue;
                };
                match &ev.action {
                    EntityAction::Enable => {
                        state.enabled = true;
                        if ent.kind == DynamicEntityKind::Brush {
                            state.visible = true;
                            state.solid = !ent.brushes.is_empty();
                            solids_dirty = true;
                        }
                    }
                    EntityAction::Disable => {
                        state.enabled = false;
                        if ent.kind == DynamicEntityKind::Brush {
                            state.visible = false;
                            state.solid = false;
                            solids_dirty = true;
                        }
                    }
                    EntityAction::Toggle => {
                        state.enabled = !state.enabled;
                        if ent.kind == DynamicEntityKind::Brush {
                            state.visible = !state.visible;
                            state.solid = state.visible && !ent.brushes.is_empty();
                            solids_dirty = true;
                        } else if ent.kind == DynamicEntityKind::LinearMover {
                            state.opening = !state.opening;
                        }
                    }
                    EntityAction::SetAlpha(a) => {
                        state.alpha = *a;
                        state.visible = *a > 0.001;
                    }
                    EntityAction::PlaySound => {
                        if let Some(asset) = &ent.sound_asset {
                            self.pending_sounds.push(asset.clone());
                        }
                    }
                    EntityAction::StopSound => {}
                    EntityAction::Open => {
                        if ent.kind == DynamicEntityKind::LinearMover {
                            state.opening = true;
                        }
                    }
                    EntityAction::Close => {
                        if ent.kind == DynamicEntityKind::LinearMover {
                            state.opening = false;
                        }
                    }
                    _ => {}
                }
            }
        }

        // Advance linear movers (`func_door` / `func_movelinear`)
        for ent in &self.level.dynamic_entities {
            if ent.kind != DynamicEntityKind::LinearMover || ent.move_distance <= 0.1 {
                continue;
            }
            if let Some(state) = self.entity_states.get_mut(&ent.id) {
                let step = (ent.move_speed / ent.move_distance) * tick_interval;
                let prev = state.move_progress;
                if state.opening {
                    state.move_progress = (state.move_progress + step).min(1.0);
                    if state.move_progress >= 1.0 && ent.wait_secs > 0.0 {
                        state.cooldown += tick_interval;
                        if state.cooldown >= ent.wait_secs {
                            state.opening = false;
                            state.cooldown = 0.0;
                        }
                    }
                } else {
                    state.move_progress = (state.move_progress - step).max(0.0);
                }
                if (state.move_progress - prev).abs() > 1e-5 {
                    solids_dirty = true;
                }
            }
        }

        if solids_dirty {
            self.rebuild_dynamic_solids();
        }
    }

    fn rebuild_dynamic_solids(&mut self) {
        self.dynamic_solid_cache.clear();
        for ent in &self.level.dynamic_entities {
            if ent.brushes.is_empty() {
                continue;
            }
            let Some(state) = self.entity_states.get(&ent.id) else {
                continue;
            };
            if !state.solid {
                continue;
            }
            let offset = Vec3::from_array(ent.move_dir) * (ent.move_distance * state.move_progress);
            if offset.length_squared() < 1e-6 {
                self.dynamic_solid_cache.extend(ent.brushes.iter().cloned());
            } else {
                for b in &ent.brushes {
                    let mut shifted = b.clone();
                    shifted.bounds.min += offset;
                    shifted.bounds.max += offset;
                    for p in &mut shifted.planes {
                        p.dist += p.normal.dot(offset);
                    }
                    self.dynamic_solid_cache.push(shifted);
                }
            }
        }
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

        // In 3D Zone Editor mode, fly freely with noclip instead of normal surf physics!
        // Entering noclip invalidates the current run for records/medals/XP until restart.
        if self.zone_editor.active {
            self.used_checkpoint = true;
            self.zone_editor
                .step_noclip(&mut self.player, cmd, tick_interval);
            self.prev_yaw = self.player.yaw;
            return;
        }

        if let Some((_, timer)) = &mut self.split_popup {
            *timer -= tick_interval;
            if *timer <= 0.0 {
                self.split_popup = None;
            }
        }

        self.process_pending_io(tick_interval);

        // Update water immersion state from world water volumes
        let pre_box = self.player.world_aabb();
        self.player.in_water = !self.level.water_volumes.is_empty()
            && aabb_intersects_brushes(pre_box, &self.level.water_volumes);

        let mut world = WorldCollision::new(&self.level.solid_brushes, self.level.brush_bvh.as_ref());
        world.disp_tris = &self.level.disp_triangles;
        world.dynamic_brushes = &self.dynamic_solid_cache;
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
        let mut in_hurt = false;
        let mut hit_stage_box: Option<u32> = None;
        let mut in_bonus_start: Option<u32> = None;
        let mut in_bonus_finish: Option<u32> = None;
        let mut runway = None;
        let mut hit_teleport = None;
        let mut push_accum = Vec3::ZERO;
        let mut any_push = false;
        let mut push_once_impulse = Vec3::ZERO;
        let mut gravity_override: Option<f32> = None;
        let mut pending_name: Option<String> = None;
        let mut triggered_io_sources: Vec<(u32, EntityEvent, f32)> = Vec::new();

        let mut contacts = Vec::new();
        for (trigger_idx, trigger) in self.level.triggers.iter().enumerate() {
            let at_end = player_box.intersects(&trigger.bounds)
                && aabb_intersects_brushes(player_box, &trigger.brushes);
            match trigger.kind {
                ZoneKind::Start => {
                    if self.active_bonus.is_none() {
                        in_start |= at_end;
                    }
                    continue;
                }
                ZoneKind::BonusStart(b_idx) => {
                    if at_end {
                        in_bonus_start = Some(b_idx);
                    }
                    continue;
                }
                ZoneKind::Lesson(lesson) => {
                    if at_end {
                        runway = Some((lesson, trigger.bounds));
                    }
                    continue;
                }
                ZoneKind::Gravity {
                    scale,
                    start_disabled,
                    entity_id,
                    ref filtername,
                } => {
                    let enabled = if let Some(eid) = entity_id {
                        self.entity_states
                            .get(&eid)
                            .map(|s| s.enabled)
                            .unwrap_or(!start_disabled)
                    } else {
                        !start_disabled
                    };
                    if at_end && enabled && self.passes_filter(filtername) {
                        gravity_override = Some(scale);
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
                contacts.push((time, velocity, trigger_idx, trigger));
            } else if at_end {
                contacts.push((path.sweeps().len() as f32, None, trigger_idx, trigger));
            }
        }

        contacts.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, arrival_velocity, trigger_idx, trigger) in contacts {
            match &trigger.kind {
                ZoneKind::Lesson(_)
                | ZoneKind::Start
                | ZoneKind::BonusStart(_)
                | ZoneKind::Gravity { .. } => unreachable!(),
                ZoneKind::Finish => {
                    if self.active_bonus.is_none() {
                        in_finish = true;
                    }
                }
                ZoneKind::BonusFinish(b_idx) => {
                    if self.active_bonus == Some(*b_idx) {
                        in_bonus_finish = Some(*b_idx);
                    }
                }
                ZoneKind::Stage(s_idx) => {
                    hit_stage_box = Some(*s_idx);
                }
                ZoneKind::Fail => in_fail = true,
                ZoneKind::Hurt {
                    damage,
                    start_disabled,
                    entity_id,
                    filtername,
                } => {
                    let enabled = if let Some(eid) = entity_id {
                        self.entity_states
                            .get(eid)
                            .map(|s| s.enabled)
                            .unwrap_or(!*start_disabled)
                    } else {
                        !*start_disabled
                    };
                    // Safety guard: a map-wide combat-surf nuke trigger covering the spawn point
                    // must never soft-lock the player in an infinite spawn-reset loop.
                    let sp = self.level.spawn.origin;
                    let engulfs_spawn = sp.x >= trigger.bounds.min.x
                        && sp.x <= trigger.bounds.max.x
                        && sp.y >= trigger.bounds.min.y
                        && sp.y <= trigger.bounds.max.y
                        && sp.z >= trigger.bounds.min.z
                        && sp.z <= trigger.bounds.max.z;
                    if enabled && !engulfs_spawn && self.passes_filter(filtername) && *damage >= 50.0
                    {
                        in_hurt = true;
                    }
                }
                ZoneKind::Teleport {
                    target,
                    reset_velocity,
                    start_disabled,
                    filtername,
                    entity_id,
                    ..
                } => {
                    let enabled = if let Some(eid) = entity_id {
                        self.entity_states
                            .get(eid)
                            .map(|s| s.enabled)
                            .unwrap_or(!*start_disabled)
                    } else {
                        !*start_disabled
                    };
                    if !enabled || !self.passes_filter(filtername) {
                        continue;
                    }
                    if hit_teleport.is_none() {
                        let destinations = &self.level.teleport_dests;
                        let dest = destinations
                            .get(target)
                            .or_else(|| destinations.get(&target.to_ascii_lowercase()));
                        if let Some(dest) = dest {
                            if self.rules == MovementRules::Surf
                                && let Some(velocity) = arrival_velocity
                            {
                                self.player.velocity = velocity;
                            }
                            hit_teleport = Some((dest.clone(), *reset_velocity));
                        }
                    }
                }
                ZoneKind::Push {
                    dir,
                    speed,
                    push_once,
                    start_disabled,
                    entity_id,
                    filtername,
                } => {
                    let enabled = if let Some(eid) = entity_id {
                        self.entity_states
                            .get(eid)
                            .map(|s| s.enabled)
                            .unwrap_or(!*start_disabled)
                    } else {
                        !*start_disabled
                    };
                    if !enabled || !self.passes_filter(filtername) {
                        continue;
                    }
                    if *push_once {
                        if self.consumed_push_triggers.insert(trigger_idx) {
                            push_once_impulse += *dir * *speed;
                        }
                    } else {
                        push_accum += *dir * *speed;
                        any_push = true;
                    }
                }
                ZoneKind::SetActivatorName { name, filtername } => {
                    if self.passes_filter(filtername) {
                        pending_name = Some(name.clone());
                    }
                }
                ZoneKind::TriggerIo {
                    entity_id,
                    filtername,
                    wait_secs,
                } => {
                    if self.passes_filter(filtername) {
                        let ready = self
                            .trigger_cooldowns
                            .get(entity_id)
                            .copied()
                            .unwrap_or(0.0)
                            <= 0.0;
                        if ready {
                            triggered_io_sources.push((*entity_id, EntityEvent::OnStartTouch, *wait_secs));
                            triggered_io_sources.push((*entity_id, EntityEvent::OnTrigger, *wait_secs));
                        }
                    }
                }
                ZoneKind::ButtonIo {
                    entity_id,
                    wait_secs,
                } => {
                    let ready = self
                        .trigger_cooldowns
                        .get(entity_id)
                        .copied()
                        .unwrap_or(0.0)
                        <= 0.0;
                    if ready {
                        triggered_io_sources.push((*entity_id, EntityEvent::OnPressed, *wait_secs));
                    }
                }
                ZoneKind::SecretButton { .. } => {}
            }
        }

        if let Some(g) = gravity_override {
            self.player.gravity_scale = g;
        }
        if let Some(new_name) = pending_name {
            self.activator_name = new_name;
        }
        for (eid, ev, wait) in triggered_io_sources {
            self.trigger_cooldowns.insert(eid, wait.max(0.05));
            self.fire_entity_event(eid, ev);
        }
        // Flush any zero-delay outputs triggered this tick (e.g. !activator targetname or alpha)
        if !self.pending_io.is_empty() {
            self.process_pending_io(0.0);
        }

        // Source Engine CTriggerPush::Touch (triggers.cpp):
        // - SF_TRIG_PUSH_ONCE applies an immediate additive velocity impulse once.
        // - Continuous push triggers accumulate into base_velocity with FL_BASEVELOCITY;
        //   CheckMovingGround converts lingering base_velocity into permanent velocity on exit,
        //   while StartGravity integrates vertical base_velocity.z * dt each tick inside.
        if push_once_impulse != Vec3::ZERO {
            if push_once_impulse.z > 0.0 && self.player.on_ground {
                self.player.on_ground = false;
                self.player.origin.z += 1.0;
            }
            self.player.velocity += push_once_impulse;
        }
        if any_push {
            let mut vec_push = push_accum;
            if self.player.has_base_velocity {
                vec_push += self.player.base_velocity;
            }
            if vec_push.z > 0.0 && self.player.on_ground {
                self.player.on_ground = false;
                self.player.origin.z += 1.0;
            }
            self.player.base_velocity = vec_push;
            self.player.has_base_velocity = true;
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
                    self.last_keys = KeyVisualState::default();
                    self.respawned = true;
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
        if in_hurt {
            self.retry_stage();
            return;
        }

        // Handle bonus start entry
        if let Some(b_idx) = in_bonus_start {
            if self.active_bonus != Some(b_idx) {
                self.active_bonus = Some(b_idx);
                self.current_stage = None;
                self.reset_run_stats();
            }
            in_start = true;
        }

        // Handle bonus completion
        if let Some(b_idx) = in_bonus_finish
            && self.phase == RunPhase::Running
            && !self.used_checkpoint
        {
            let time_secs = self.elapsed_secs + tick_interval as f64;
            let sync_pct = self.strafe_sync_pct();
            let (is_new_pb, prev_pb) =
                records.record_bonus_completion(&self.record_key, b_idx, time_secs, self.peak_speed);
            let xp_award =
                records.apply_bonus_completion_xp(self.level.tier, is_new_pb, prev_pb.is_some());
            records.save(records_path);
            let label = self
                .level
                .zones
                .bonus_by_index(b_idx)
                .map(|b| b.name.clone())
                .unwrap_or_else(|| format!("Bonus {b_idx}"));
            self.phase = RunPhase::Finished;
            self.finish_summary = Some(FinishSummary {
                time_secs,
                is_new_pb,
                pb_delta_secs: prev_pb.map(|p| time_secs - p),
                peak_speed: self.peak_speed,
                start_speed_xyz: self.start_speed_xyz,
                strafe_sync_pct: sync_pct,
                track_label: label,
                xp_award: Some(xp_award),
            });
        }

        // Handle main course completion
        if in_finish && self.phase == RunPhase::Running && !self.used_checkpoint {
            let time_secs = self.elapsed_secs + tick_interval as f64;
            let sync_pct = self.strafe_sync_pct();
            let (is_new_pb, prev_pb) = records.record_completion_with_splits(
                &self.record_key,
                time_secs,
                self.peak_speed,
                &self.run_splits,
            );
            let xp_award = records.apply_course_completion_xp(
                &self.level.id,
                &self.record_key,
                self.level.tier,
                self.level.medal_times,
                time_secs,
                is_new_pb,
                prev_pb.is_some(),
            );
            records.save(records_path);

            self.phase = RunPhase::Finished;
            self.current_stage = None;
            self.last_teleport_dest = None;
            self.finish_summary = Some(FinishSummary {
                time_secs,
                is_new_pb,
                pb_delta_secs: prev_pb.map(|p| time_secs - p),
                peak_speed: self.peak_speed,
                start_speed_xyz: self.start_speed_xyz,
                strafe_sync_pct: sync_pct,
                track_label: "Main Course".to_string(),
                xp_award: Some(xp_award),
            });
        }

        // Handle linear checkpoint / explicit stage zone touch
        if let Some(s_idx) = hit_stage_box
            && self.phase != RunPhase::Finished
            && self.active_bonus.is_none()
        {
            if self.current_stage.map_or(true, |cur| s_idx > cur) {
                self.record_stage_advance(s_idx, records);
            }
        }

        // Handle teleporter arrival + generic staged/teleport checkpoint progression / fall-reset
        if let Some((dest, reset_vel)) = hit_teleport {
            let dest_lc = dest.targetname.trim().to_ascii_lowercase();
            let dest_stage = self
                .level
                .zones
                .stage_for_teleport_dest(&dest.targetname)
                .map(|s| (s.index, s.is_start));
            let is_spawn_return = dest_stage.is_none()
                && (dest_lc == "start" || dest_lc == "spawn" || dest_lc.contains("spawn"));
            let same_fallback_dest = dest_stage.is_none()
                && !is_spawn_return
                && self
                    .last_teleport_dest
                    .as_ref()
                    .is_some_and(|prev| prev.targetname.eq_ignore_ascii_case(&dest.targetname));
            let is_fall_reset = (dest_stage.is_some()
                && dest_stage.map(|(idx, _)| idx) == self.current_stage)
                || same_fallback_dest
                || (!in_finish && self.level.bsp_scene.is_some() && dest_lc == "start");
            if is_fall_reset {
                if dest_lc == "start" {
                    self.current_stage = None;
                    self.last_teleport_dest = None;
                }
                self.respawn(dest.origin, dest.yaw);
                if !in_finish {
                    in_start = self.was_in_start_zone;
                }
            } else {
                if self.phase != RunPhase::Finished {
                    if let Some((stage_idx, _)) = dest_stage {
                        self.record_stage_advance(stage_idx, records);
                        self.last_teleport_dest = Some(dest.clone());
                    } else if is_spawn_return {
                        self.current_stage = None;
                        self.last_teleport_dest = None;
                    } else {
                        // Any other non-spawn portal (e.g. main/stage on an un-zoned map or bonus)
                        // becomes the active tap-R checkpoint so pressing R retries here!
                        self.current_stage = None;
                        self.last_teleport_dest = Some(dest.clone());
                    }
                }
                self.player.origin = dest.origin;
                self.player.yaw = dest.yaw;
                self.player.needs_categorize = true;
                self.prev_player.origin = dest.origin;
                self.prev_player.view_offset_z = self.player.view_offset_z;
                self.prev_yaw = dest.yaw;
                if reset_vel {
                    self.player.velocity.x = 0.0;
                    self.player.velocity.y = 0.0;
                    self.player.base_velocity.x = 0.0;
                    self.player.base_velocity.y = 0.0;
                }
                if !in_finish {
                    in_start = self.player_in_active_start_zone();
                }
            }
        }

        if in_start {
            if self.phase == RunPhase::Running && !self.used_checkpoint {
                self.reset_run_stats();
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
            if !self.used_checkpoint {
                self.run_ticks = 1;
                self.elapsed_secs = tick_interval as f64;
                self.peak_speed = self.player.horizontal_speed();
                self.start_speed_xyz = Some(self.player.speed_3d());
            }
        } else if self.phase == RunPhase::Running && !self.used_checkpoint {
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

    fn record_stage_advance(&mut self, stage_idx: u32, records: &RecordsStore) {
        let prev = self.current_stage;
        self.current_stage = Some(stage_idx);
        if self.phase == RunPhase::Running && !self.used_checkpoint && prev != Some(stage_idx) {
            let is_start = self
                .level
                .zones
                .stage_by_index(stage_idx)
                .is_some_and(|s| s.is_start);
            if !is_start && !self.run_splits.contains_key(&stage_idx) {
                let split = self.elapsed_secs;
                self.run_splits.insert(stage_idx, split);
                let delta = records
                    .best_stage_split(&self.record_key, stage_idx)
                    .map(|pb| split - pb);
                let label = self
                    .level
                    .zones
                    .stage_by_index(stage_idx)
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| format!("Stage {stage_idx}"));
                self.split_popup = Some((
                    SplitPopup {
                        stage_label: label,
                        split_time_secs: split,
                        delta_secs: delta,
                    },
                    3.0,
                ));
            }
        }
    }

    fn player_in_active_start_zone(&self) -> bool {
        if let Some(b_idx) = self.active_bonus {
            self.player_in_zone(&ZoneKind::BonusStart(b_idx))
        } else {
            self.player_in_zone(&ZoneKind::Start)
        }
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

    pub fn hud_snapshot(
        &self,
        records: &RecordsStore,
        fps: f32,
        tick_rate: TickRate,
    ) -> HudSnapshot {
        let elapsed_secs = match &self.finish_summary {
            Some(fin) if self.phase == RunPhase::Finished => fin.time_secs,
            _ => self.elapsed_secs,
        };
        let personal_best = if let Some(b_idx) = self.active_bonus {
            records.best_bonus_time(&self.record_key, b_idx)
        } else {
            records.best_time(&self.record_key)
        };
        let active_bonus_label = self.active_bonus.map(|b_idx| {
            self.level
                .zones
                .bonus_by_index(b_idx)
                .map(|b| b.name.clone())
                .unwrap_or_else(|| format!("Bonus {b_idx}"))
        });
        HudSnapshot {
            tutorial: self.tutorial.as_ref().map(|t| t.guide),
            stage_label: self.current_stage_name(),
            active_bonus_label,
            split_popup: self.split_popup.as_ref().map(|(p, _)| p.clone()),
            restart_hold: None,
            level_name: self.level.name.clone(),
            tier: self.level.tier,
            medal_times: self.level.medal_times,
            best_medal: records.best_medal_for_record(&self.level.id, &self.record_key),
            player_progress: records.progress_snapshot(),
            phase: self.phase,
            elapsed_secs,
            personal_best,
            speed: self.player.horizontal_speed(),
            speed_delta: self.smoothed_speed_delta,
            peak_speed: self.peak_speed,
            start_speed_xyz: self.start_speed_xyz,
            strafe_sync_pct: self.strafe_sync_pct(),
            on_ground: self.player.on_ground,
            on_ramp: self.player.on_ramp,
            keys: self.last_keys,
            finish_summary: self.finish_summary.clone(),
            has_checkpoint: self.checkpoint.is_some(),
            used_checkpoint: self.used_checkpoint,
            zone_editor_hud: self.zone_editor.hud(&self.level.zones),
            fps,
            tick_rate,
        }
    }
}

fn build_initial_entity_states(level: &Level) -> HashMap<u32, RuntimeEntityState> {
    let mut map = HashMap::new();
    for ent in &level.dynamic_entities {
        map.insert(
            ent.id,
            RuntimeEntityState {
                visible: ent.initial_visible,
                solid: ent.initial_solid,
                alpha: ent.initial_alpha,
                enabled: ent.initial_enabled,
                move_progress: 0.0,
                opening: false,
                cooldown: 0.0,
            },
        );
    }
    map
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
    use crate::level::zones::CourseZones;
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

    fn empty_level(id: &str, spawn: SpawnPoint) -> Level {
        Level {
            id: id.into(),
            name: id.into(),
            author: "test".into(),
            description: String::new(),
            path: PathBuf::from(format!("{id}.map")),
            spawn,
            solid_brushes: Vec::new(),
            brush_bvh: None,
            disp_triangles: Vec::new(),
            water_volumes: Vec::new(),
            triggers: Vec::new(),
            teleport_dests: HashMap::new(),
            activator_filters: HashMap::new(),
            zones: CourseZones {
                spawn_origin: spawn.origin.to_array(),
                spawn_yaw: spawn.yaw,
                ..Default::default()
            },
            dynamic_entities: Vec::new(),
            io_outputs: Vec::new(),
            audio_assets: HashMap::new(),
            manifest: None,
            tier: 1,
            medal_times: MedalTimes::from_platinum(10.0),
            medal_source: crate::progression::MedalSource::Curated,
            vertices: Vec::new(),
            indices: Vec::new(),
            zone_vertices: Vec::new(),
            zone_indices: Vec::new(),
            bsp_scene: None,
        }
    }

    #[test]
    fn start_zone_caps_xy_at_350_and_records_xyz_start_speed_above_400() {
        let floor = make_box(Vec3::new(-256.0, -256.0, -64.0), Vec3::new(128.0, 256.0, 0.0));
        let start_brush = make_box(Vec3::new(-256.0, -256.0, 0.0), Vec3::new(128.0, 256.0, 256.0));
        let mut level = empty_level(
            "test_start",
            SpawnPoint {
                origin: Vec3::new(100.0, 0.0, 40.0),
                yaw: 0.0,
            },
        );
        level.solid_brushes = vec![floor];
        level.triggers = vec![TriggerZone {
            kind: ZoneKind::Start,
            bounds: start_brush.bounds,
            brushes: vec![start_brush],
        }];

        let mut session = GameSession::new(level);
        assert!(session.was_in_start_zone);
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
        let mut level = empty_level(
            "test_tp",
            SpawnPoint {
                origin: Vec3::new(0.0, 0.0, 64.0),
                yaw: 0.0,
            },
        );
        level.solid_brushes = vec![dest_floor];
        level.teleport_dests.insert(
            "stage2".to_string(),
            TeleportDest {
                targetname: "stage2".to_string(),
                origin: Vec3::new(1200.0, 0.0, 200.0),
                yaw: 0.0,
            },
        );
        level.triggers = vec![TriggerZone {
            kind: ZoneKind::Teleport {
                target: "stage2".to_string(),
                reset_velocity: true,
                targetname: None,
                start_disabled: false,
                filtername: None,
                entity_id: None,
                use_landmark_angles: false,
            },
            bounds: tp_brush.bounds,
            brushes: vec![tp_brush],
        }];
        level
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
                    Vec3::new(x, -100.0, 0.0),
                    Vec3::new(x + 32.0, 100.0, 256.0),
                ));
            }
            let mut session = GameSession::with_rules(level, MovementRules::Surf, TickRate::Tick66);
            session.player.velocity = Vec3::new(3400.0, 0.0, -100.0);
            session.step_tick(
                InputCmd::default(),
                TICK_INTERVAL,
                &mut RecordsStore::default(),
                Path::new("unused"),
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
            kind: ZoneKind::Push {
                dir: Vec3::Z,
                speed: 750.0,
                push_once: false,
                start_disabled: false,
                entity_id: None,
                filtername: None,
            },
        }];
        let mut session = GameSession::with_rules(level, MovementRules::Surf, TickRate::Tick66);
        session.player.velocity.z = -180.0;
        session.step_tick(
            InputCmd {
                jump: true,
                ..Default::default()
            },
            TICK_INTERVAL,
            &mut RecordsStore::default(),
            Path::new("unused"),
        );
        assert_eq!(session.player.base_velocity.z, 750.0);
        assert!(session.player.has_base_velocity);
        assert!(!session.player.on_ground);
    }

    #[test]
    fn horizontal_trigger_push_adds_base_velocity_even_when_faster_than_push_speed() {
        for rate in [TickRate::Tick66, TickRate::Tick100] {
            let dt = rate.interval();
            let mut level = empty_level(
                "test_push_horiz",
                SpawnPoint {
                    origin: Vec3::new(-200.0, 0.0, 500.0),
                    yaw: 0.0,
                },
            );
            let push_box = make_box(Vec3::new(0.0, -256.0, 0.0), Vec3::new(208.0, 256.0, 1000.0));
            level.triggers = vec![TriggerZone {
                bounds: push_box.bounds,
                brushes: vec![push_box],
                kind: ZoneKind::Push {
                    dir: Vec3::X,
                    speed: 500.0,
                    push_once: false,
                    start_disabled: false,
                    entity_id: None,
                    filtername: None,
                },
            }];

            let mut session = GameSession::with_rules(level, MovementRules::Surf, rate);
            session.player.velocity = Vec3::new(1400.0, 0.0, 0.0);
            let mut records = RecordsStore::default();

            // Fly completely through the 208-unit booster and a couple ticks past exit
            for _ in 0..40 {
                session.step_tick(InputCmd::default(), dt, &mut records, Path::new("unused"));
            }

            let expected = 1400.0 + 500.0 * (1.0 + 0.5 * dt);
            assert!(
                (session.player.velocity.x - expected).abs() < 0.1,
                "rate={rate:?}: expected additive push vx≈{expected:.2}, got {:.2}",
                session.player.velocity.x
            );
            assert_eq!(session.player.base_velocity, Vec3::ZERO);
            assert!(!session.player.has_base_velocity);
        }
    }

    #[test]
    fn overlapping_and_push_once_triggers_match_source_semantics() {
        let mut level = empty_level(
            "test_push_stack",
            SpawnPoint {
                origin: Vec3::new(0.0, 0.0, 500.0),
                yaw: 0.0,
            },
        );
        let box_a = make_box(Vec3::new(-64.0, -64.0, 400.0), Vec3::new(64.0, 64.0, 600.0));
        let box_b = box_a.clone();
        let box_once = make_box(Vec3::new(200.0, -64.0, 0.0), Vec3::new(400.0, 64.0, 1000.0));
        level.triggers = vec![
            TriggerZone {
                bounds: box_a.bounds,
                brushes: vec![box_a],
                kind: ZoneKind::Push {
                    dir: Vec3::X,
                    speed: 300.0,
                    push_once: false,
                    start_disabled: false,
                    entity_id: None,
                    filtername: None,
                },
            },
            TriggerZone {
                bounds: box_b.bounds,
                brushes: vec![box_b],
                kind: ZoneKind::Push {
                    dir: Vec3::X,
                    speed: 200.0,
                    push_once: false,
                    start_disabled: false,
                    entity_id: None,
                    filtername: None,
                },
            },
            TriggerZone {
                bounds: box_once.bounds,
                brushes: vec![box_once],
                kind: ZoneKind::Push {
                    dir: Vec3::X,
                    speed: 400.0,
                    push_once: true,
                    start_disabled: false,
                    entity_id: None,
                    filtername: None,
                },
            },
        ];

        let mut session = GameSession::with_rules(level, MovementRules::Surf, TickRate::Tick66);
        session.player.velocity = Vec3::new(1000.0, 0.0, 0.0);
        let mut records = RecordsStore::default();

        // First tick touches both overlapping continuous pushes (300 + 200 = 500)
        session.step_tick(InputCmd::default(), TICK_INTERVAL, &mut records, Path::new("unused"));
        assert!((session.player.base_velocity.x - 500.0).abs() < 1e-3);

        // Continue past both continuous pushes and through the push_once volume
        for _ in 0..30 {
            session.step_tick(InputCmd::default(), TICK_INTERVAL, &mut records, Path::new("unused"));
        }
        let expected = 1000.0 + 500.0 * (1.0 + 0.5 * TICK_INTERVAL) + 400.0;
        assert!(
            (session.player.velocity.x - expected).abs() < 0.1,
            "expected overlapping + push_once vx≈{expected:.2}, got {:.2}",
            session.player.velocity.x
        );
    }

    #[test]
    fn vertical_trigger_push_accelerates_smoothly_against_gravity() {
        let mut level = empty_level(
            "test_push_elev",
            SpawnPoint {
                origin: Vec3::new(0.0, 0.0, 1.0),
                yaw: 0.0,
            },
        );
        level.solid_brushes = vec![make_box(Vec3::splat(-200.0), Vec3::new(200.0, 200.0, 0.0))];
        let shaft = make_box(Vec3::new(-64.0, -64.0, 0.0), Vec3::new(64.0, 64.0, 600.0));
        level.triggers = vec![TriggerZone {
            bounds: shaft.bounds,
            brushes: vec![shaft],
            kind: ZoneKind::Push {
                dir: Vec3::Z,
                speed: 1200.0,
                push_once: false,
                start_disabled: false,
                entity_id: None,
                filtername: None,
            },
        }];

        let mut session = GameSession::with_rules(level, MovementRules::Surf, TickRate::Tick66);
        let mut records = RecordsStore::default();
        // Net upward acceleration = (1200 - 800) = 400 u/s^2 -> +6 u/s per 66-tick step
        for _ in 0..20 {
            session.step_tick(InputCmd::default(), TICK_INTERVAL, &mut records, Path::new("unused"));
        }
        assert!(!session.player.on_ground);
        assert!(
            (100.0..=130.0).contains(&session.player.velocity.z),
            "expected smooth ~114 u/s upward velocity after 20 ticks, got {}",
            session.player.velocity.z
        );
        assert!(session.player.origin.z > 15.0);
    }

    #[test]
    fn surf_rookie_stage10_and_stage11_boosters_clear_gaps() {
        let rookie_path = Path::new("levels/surf_rookie.srff");
        if !rookie_path.is_file() {
            return;
        }
        let level = crate::level::load_level(rookie_path).expect("load surf_rookie.srff");
        let trace_down = |x: f32, y: f32, z_start: f32| -> f32 {
            crate::physics::trace::trace_world(
                Vec3::new(x, y, z_start),
                Vec3::new(x, y, z_start - 2000.0),
                Vec3::new(-16.0, -16.0, 0.0),
                Vec3::new(16.0, 16.0, 62.0),
                &level.solid_brushes,
                level.brush_bvh.as_ref(),
                &level.disp_triangles,
                &[],
            )
            .end_pos
            .z
        };

        // Stage 10: board Ramp 1 cleanly at walk-off energy (250 u/s), hit the +500 booster,
        // flick 15° up into the left clear lane (y=-5312), and land cleanly on Ramp 2!
        for rate in [TickRate::Tick66, TickRate::Tick100] {
            let dt = rate.interval();
            let mut session = GameSession::with_rules(level.clone(), MovementRules::Surf, rate);
            let mut records = RecordsStore::default();
            let sz = trace_down(-7050.0, -5655.0, -9650.0);
            let drop = (-9632.0 - sz).max(0.0);
            let speed = (250.0_f32.powi(2) + 2.0 * 800.0 * drop).sqrt();
            session.player = PlayerState::spawn_at(Vec3::new(-7050.0, -5655.0, sz + 1.0), 0.0);
            session.player.velocity = Vec3::new(0.766, 0.0, -0.643).normalize() * speed;
            session.current_stage = Some(10);

            let mut launched = false;
            let mut launch_3d = 0.0_f32;
            let mut landed_ramp2 = false;
            let mut air_ticks = 0usize;

            for _ in 0..800 {
                let p = session.player.origin;
                let v = session.player.velocity;
                if !launched && p.x > -3708.9 {
                    launched = true;
                    launch_3d = v.length();
                }
                let cmd = if !launched {
                    let yaw = if p.x > -4350.0 {
                        ((p.x + 4350.0) / 641.0).clamp(0.0, 1.0) * 15.0
                    } else {
                        0.0
                    };
                    InputCmd {
                        side_move: -1.0,
                        yaw,
                        ..Default::default()
                    }
                } else {
                    air_ticks += 1;
                    let horiz = v.truncate().length();
                    let vel_yaw = v.y.atan2(v.x).to_degrees();
                    let target_y = if p.x < -1250.0 { -5312.0 } else { -5340.0 };
                    let err_y = target_y - p.y;
                    let desired_vy = (err_y * 4.5).clamp(-450.0, 450.0);
                    let vy_err = desired_vy - v.y;
                    let steer_left = if err_y.abs() > 10.0 || vy_err.abs() > 35.0 {
                        vy_err > 0.0
                    } else {
                        (air_ticks / ((0.08 / dt) as usize).max(1)) % 2 == 0
                    };
                    let opt_deg = (15.0_f32 / horiz.max(200.0))
                        .clamp(-0.9, 0.9)
                        .asin()
                        .to_degrees();
                    let (yaw, side) = if steer_left {
                        (vel_yaw - opt_deg, -1.0)
                    } else {
                        (vel_yaw + opt_deg, 1.0)
                    };
                    InputCmd {
                        side_move: side,
                        yaw,
                        ..Default::default()
                    }
                };
                let prev_x = session.player.origin.x;
                session.step_tick(cmd, dt, &mut records, Path::new("unused"));
                if session.player.origin.x < prev_x - 500.0 {
                    break;
                }
                if launched && session.player.origin.x >= -768.0 && session.player.on_ramp {
                    landed_ramp2 = true;
                    break;
                }
            }
            assert!(
                launch_3d > 1600.0,
                "Stage 10 ({rate:?}): expected boosted launch > 1600 u/s, got {launch_3d:.1}"
            );
            assert!(
                landed_ramp2,
                "Stage 10 ({rate:?}): expected clean landing on Ramp 2 (launch={launch_3d:.1})"
            );
        }

        // Stage 11: +550 booster clears the gap past x = -8704 above z = 13049 at both tick rates.
        for rate in [TickRate::Tick66, TickRate::Tick100] {
            let dt = rate.interval();
            let mut session = GameSession::with_rules(level.clone(), MovementRules::Surf, rate);
            let mut records = RecordsStore::default();
            let sz = trace_down(-14700.0, 355.0, 14350.0);
            let drop = (14168.0 - sz).max(0.0);
            let speed = (300.0_f32.powi(2) + 2.0 * 800.0 * drop).sqrt();
            session.player = PlayerState::spawn_at(Vec3::new(-14700.0, 355.0, sz + 1.0), 0.0);
            session.player.velocity = Vec3::new(0.766, 0.0, -0.643).normalize() * speed;
            session.current_stage = Some(11);

            let mut launched = false;
            let mut cleared = false;
            for _ in 0..800 {
                let p = session.player.origin;
                if !launched && p.x > -11356.9 {
                    launched = true;
                }
                let cmd = if !launched {
                    // Slight turn left near exit so we launch cleanly through the center opening (y = 520)
                    let yaw = if p.x > -12000.0 {
                        ((p.x + 12000.0) / 643.0).clamp(0.0, 1.0) * 10.0
                    } else {
                        0.0
                    };
                    InputCmd {
                        side_move: -1.0,
                        yaw,
                        ..Default::default()
                    }
                } else {
                    let v = session.player.velocity;
                    let vel_yaw = v.y.atan2(v.x).to_degrees();
                    let err_y = 520.0 - p.y;
                    let desired_vy = (err_y * 4.0).clamp(-350.0, 350.0);
                    let side = if v.y < desired_vy - 20.0 {
                        -1.0
                    } else if v.y > desired_vy + 20.0 {
                        1.0
                    } else {
                        0.0
                    };
                    InputCmd {
                        side_move: side,
                        yaw: vel_yaw,
                        ..Default::default()
                    }
                };
                let prev_x = session.player.origin.x;
                session.step_tick(cmd, dt, &mut records, Path::new("unused"));
                if session.player.origin.x < prev_x - 500.0 {
                    break;
                }
                if launched && session.player.origin.x > -8704.0 && session.player.origin.z > 13049.0
                {
                    cleared = true;
                    break;
                }
            }
            assert!(
                cleared,
                "Stage 11 ({rate:?}): expected +550 booster to clear gap past x = -8704"
            );
        }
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
            InputCmd {
                duck: true,
                ..Default::default()
            },
            TICK_INTERVAL,
            &mut RecordsStore::default(),
            Path::new("unused"),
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

    #[test]
    fn fail_zone_triggers_respawn_with_zero_velocity() {
        let level = crate::level::load_level(Path::new("levels/01_single_ramp.map")).unwrap();
        let mut session = GameSession::new(level);
        let mut records = RecordsStore::default();
        let fail_center = session
            .level
            .triggers
            .iter()
            .find(|z| z.kind == ZoneKind::Fail)
            .unwrap()
            .bounds
            .center();
        session.player.origin = fail_center;
        session.player.velocity = Vec3::new(1100.0, -200.0, -600.0);
        session.player.ducked = true;
        session.step_tick(
            InputCmd::default(),
            TICK_INTERVAL,
            &mut records,
            Path::new("/dev/null"),
        );
        assert!(session.take_respawned());
        assert_eq!(session.player.origin, session.level.spawn.origin);
        assert_eq!(session.player.velocity, Vec3::ZERO);
        assert_eq!(session.player.pitch, 0.0);
        assert!(!session.player.ducked);
    }

    #[test]
    fn checkpoint_invalidates_timer_and_prevents_saving_record() {
        let level = crate::level::load_level(Path::new("levels/01_single_ramp.map")).unwrap();
        let finish_center = level
            .triggers
            .iter()
            .find(|z| z.kind == ZoneKind::Finish)
            .unwrap()
            .bounds
            .center();
        let mut session = GameSession::new(level);
        let mut records = RecordsStore::default();
        let rec_path = Path::new("/tmp/surfsup_cp_timer_test_unused.json");

        session.save_checkpoint(0.0, 0.0);
        assert!(session.load_checkpoint());
        assert!(session.used_checkpoint);
        assert_eq!(session.elapsed_secs, 0.0);
        assert_eq!(session.run_ticks, 0);

        session.player.origin = Vec3::new(300.0, 0.0, 450.0);
        for _ in 0..5 {
            session.step_tick(InputCmd::default(), TICK_INTERVAL, &mut records, rec_path);
        }
        assert!(session.used_checkpoint);
        assert_eq!(session.elapsed_secs, 0.0);
        assert_eq!(session.run_ticks, 0);

        session.player.origin = finish_center;
        session.step_tick(InputCmd::default(), TICK_INTERVAL, &mut records, rec_path);
        assert!(records.best_time(&session.record_key).is_none());
        assert!(session.finish_summary.is_none());
        assert_ne!(session.phase, RunPhase::Finished);

        session.reset_to_start();
        assert!(!session.used_checkpoint);
        session.player.origin = Vec3::new(300.0, 0.0, 450.0);
        session.step_tick(InputCmd::default(), TICK_INTERVAL, &mut records, rec_path);
        assert!(session.elapsed_secs > 0.0);
    }

    #[test]
    fn course_completion_awards_medals_hidden_platinum_and_xp_progression() {
        let level = crate::level::load_level(Path::new("levels/01_single_ramp.map")).unwrap();
        assert_eq!(level.tier, 1);
        assert!((level.medal_times.platinum_secs - 3.30).abs() < 1e-6);

        let finish_center = level
            .triggers
            .iter()
            .find(|z| z.kind == ZoneKind::Finish)
            .unwrap()
            .bounds
            .center();
        let mut session = GameSession::new(level);
        let mut records = RecordsStore::default();
        let rec_path = Path::new("/dev/null");

        // 1. Slow Gold run (~4.0s <= 4.29s Gold threshold, > 3.30s Platinum)
        session.phase = RunPhase::Running;
        session.was_in_start_zone = false;
        session.elapsed_secs = 4.0;
        session.player.origin = finish_center;
        session.step_tick(InputCmd::default(), TICK_INTERVAL, &mut records, rec_path);

        let fin1 = session
            .finish_summary
            .as_ref()
            .expect("finish summary created");
        let award1 = fin1.xp_award.as_ref().expect("xp award created");
        assert_eq!(award1.medal, Some(Medal::Gold));
        assert!(!award1.platinum_just_unlocked);
        assert_eq!(
            award1.newly_unlocked_medals,
            vec![Medal::Bronze, Medal::Silver, Medal::Gold]
        );
        assert!(award1.total_xp_gained > 200);
        assert!(award1.level_after >= 1);
        assert_eq!(
            records.unlocked_medal("01_single_ramp"),
            Some(Medal::Gold)
        );
        let xp_after_first = records.progression.total_xp;

        // 2. Faster run unlocking hidden Platinum (~3.0s <= 3.30s)
        session.reset_to_start();
        session.phase = RunPhase::Running;
        session.was_in_start_zone = false;
        session.elapsed_secs = 3.0;
        session.player.origin = finish_center;
        session.step_tick(InputCmd::default(), TICK_INTERVAL, &mut records, rec_path);

        let award2 = session
            .finish_summary
            .as_ref()
            .unwrap()
            .xp_award
            .as_ref()
            .unwrap();
        assert_eq!(award2.medal, Some(Medal::Platinum));
        assert!(award2.platinum_just_unlocked);
        assert_eq!(award2.newly_unlocked_medals, vec![Medal::Platinum]);
        assert!(award2.pb_bonus_xp > 0);
        assert!(records.progression.total_xp > xp_after_first);
        assert_eq!(
            records.unlocked_medal("01_single_ramp"),
            Some(Medal::Platinum)
        );

        // 3. Switching rules/tick-rate on same map does not re-claim one-time medal bounties
        let mut session_100 = GameSession::with_rules(
            session.level.clone(),
            MovementRules::Surf,
            TickRate::Tick100,
        );
        session_100.phase = RunPhase::Running;
        session_100.was_in_start_zone = false;
        session_100.elapsed_secs = 3.0;
        session_100.player.origin = finish_center;
        session_100.step_tick(InputCmd::default(), TICK_INTERVAL, &mut records, rec_path);
        let award3 = session_100
            .finish_summary
            .as_ref()
            .unwrap()
            .xp_award
            .as_ref()
            .unwrap();
        assert_eq!(award3.medal_bounty_xp, 0);
        assert!(award3.newly_unlocked_medals.is_empty());
        assert!(award3.run_xp > 0);
    }

    #[test]
    fn zone_editor_noclip_invalidates_run_medals_and_xp() {
        let level = crate::level::load_level(Path::new("levels/01_single_ramp.map")).unwrap();
        let finish_center = level
            .triggers
            .iter()
            .find(|z| z.kind == ZoneKind::Finish)
            .unwrap()
            .bounds
            .center();
        let mut session = GameSession::new(level);
        let mut records = RecordsStore::default();

        session.phase = RunPhase::Running;
        session.was_in_start_zone = false;
        session.elapsed_secs = 2.0;
        session.zone_editor.toggle();
        session.step_tick(
            InputCmd::default(),
            TICK_INTERVAL,
            &mut records,
            Path::new("/dev/null"),
        );
        session.zone_editor.toggle();
        assert!(session.used_checkpoint);

        session.player.origin = finish_center;
        session.step_tick(
            InputCmd::default(),
            TICK_INTERVAL,
            &mut records,
            Path::new("/dev/null"),
        );
        assert!(session.finish_summary.is_none());
        assert_eq!(records.progression.total_xp, 0);
    }

    #[test]
    fn discover_levels_resolves_tiers_and_medals_for_existing_maps() {
        let entries = crate::level::discover_levels(Path::new("levels"));
        let by_id = |id: &str| entries.iter().find(|e| e.id == id);

        if let Some(ramp) = by_id("01_single_ramp") {
            assert_eq!(ramp.tier, 1);
            assert!((ramp.medal_times.platinum_secs - 3.30).abs() < 1e-6);
        }
        if let Some(kitsune) = by_id("surf_kitsune") {
            assert_eq!(kitsune.tier, 1);
            assert!((kitsune.medal_times.platinum_secs - 62.0).abs() < 1e-6);
        }
        if let Some(rookie) = by_id("surf_rookie") {
            assert_eq!(rookie.tier, 2);
            assert!((rookie.medal_times.platinum_secs - 115.0).abs() < 1e-6);
        }
        if let Some(gr) = by_id("surf_greatriver_2015_v1_1") {
            assert_eq!(gr.tier, 1);
            assert!((gr.medal_times.platinum_secs - 36.0).abs() < 1e-6);
        }

        // Legacy RecordsStore JSON without `progression` / `best_medal` loads cleanly
        let legacy = r#"{"levels":{"01_single_ramp":{"best_time_secs":3.4,"best_peak_speed":900.0,"completions":2}}}"#;
        let parsed: RecordsStore = serde_json::from_str(legacy).expect("legacy records parse");
        assert_eq!(parsed.progression.total_xp, 0);
        assert_eq!(parsed.progress_snapshot().level, 0);
        assert_eq!(parsed.levels["01_single_ramp"].best_medal, None);
    }
}
