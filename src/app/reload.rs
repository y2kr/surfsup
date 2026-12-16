use super::*;
use crate::game::RunPhase;
use crate::hot_reload::{Event, PHYSICS};
use crate::level::ZoneKind;
use crate::physics::PlayerState;
use crate::physics::trace::WorldCollision;
use serde::{Deserialize, Serialize};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::Command;

const RESUME: &str = "SURFSUP_RESUME";

#[derive(Serialize, Deserialize)]
struct Checkpoint {
    path: PathBuf,
    player: PlayerState,
    paused: bool,
    #[serde(default)]
    current_stage: Option<u32>,
}

impl Checkpoint {
    fn apply(self, session: &mut GameSession) -> bool {
        let mut p = self.player;
        let world = WorldCollision::new(
            &session.level.solid_brushes,
            session.level.brush_bvh.as_ref(),
        );
        if self.path != session.level.path
            || !p.origin.is_finite()
            || !p.velocity.is_finite()
            || !p.yaw.is_finite()
            || !(-89.0..=89.0).contains(&p.pitch)
            || world
                .trace(p.origin, p.origin, p.hull_mins(), p.hull_maxs())
                .start_solid
        {
            return false;
        }
        if !(-180.0..=180.0).contains(&p.yaw) {
            p.yaw = (p.yaw + 180.0).rem_euclid(360.0) - 180.0;
        }
        session.current_stage = self.current_stage;
        session.player = p;
        session.player.needs_categorize = true;
        session.prev_player = session.player.clone();
        session.prev_yaw = session.player.yaw;
        session.prev_speed = session.player.horizontal_speed();
        session.was_in_start_zone = session.player_in_zone(&ZoneKind::Start);
        if !session.was_in_start_zone {
            session.phase = RunPhase::Running;
        }
        true
    }
}

impl SurfApp {
    fn checkpoint(&self) -> Option<Checkpoint> {
        let session = self.session.as_ref()?;
        let mut player = session.player.clone();
        // The camera can be newer than the last simulation tick.
        player.yaw = self.view_yaw;
        player.pitch = self.view_pitch;
        Some(Checkpoint {
            path: session.level.path.clone(),
            player,
            paused: self.screen == AppScreen::Paused,
            current_stage: session.current_stage,
        })
    }

    fn restore_player(&mut self, point: Checkpoint) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        self.pending_restart = None;
        if !point.apply(session) {
            log::warn!("Saved position unavailable, using course spawn");
        }
        self.view_yaw = session.player.yaw;
        self.view_pitch = session.player.pitch;
        self.last_tick_yaw = self.view_yaw;
        self.last_tick_pitch = self.view_pitch;
        self.accumulator = 0.0;
        self.last_frame = Instant::now();
    }

    pub(super) fn restore_after_build(&mut self) {
        let Ok(json) = std::env::var(RESUME) else {
            return;
        };
        let Ok(point) = serde_json::from_str::<Checkpoint>(&json) else {
            log::warn!("Incompatible checkpoint, returning to course select");
            return;
        };
        let paused = point.paused;
        self.load_and_start_level(point.path.clone());
        self.restore_player(point);
        if paused && self.session.is_some() {
            self.enter_paused();
        }
    }

    fn restart(&self, file: std::fs::File) {
        // Linux exec keeps the launcher's PID and terminal. If exec fails the old game survives.
        let mut cmd = Command::new(format!("/proc/self/fd/{}", file.as_raw_fd()));
        cmd.env_remove(RESUME);
        if let Some(point) = self.checkpoint()
            && let Ok(json) = serde_json::to_string(&point)
        {
            cmd.env(RESUME, json);
        }
        for (&shader, source) in &self.hot.shaders {
            cmd.env(shader.env_key(), source);
        }
        log::info!("Build succeeded, restarting surfsup");
        let err = cmd.exec();
        log::error!("Could not restart: {err}");
    }

    pub(super) fn apply_edits(&mut self) {
        while let Ok(event) = self.hot.events.try_recv() {
            match event {
                Event::Restart(file) => self.restart(file),
                Event::Physics(p) => {
                    PHYSICS.set(p);
                    log::info!("Applied physics overrides: {p:?}");
                }
                Event::Config(cfg) => {
                    if *cfg == self.config {
                        continue;
                    }
                    if self.session.is_some()
                        && (cfg.movement_rules != self.config.movement_rules
                            || cfg.tick_rate != self.config.tick_rate)
                    {
                        log::warn!("Change tick rate and movement rules in Course Select");
                        continue;
                    }
                    self.ui_rt.set_system_dark(cfg.theme.is_dark());
                    self.ui_rt.update(|s, _| s.config = (*cfg).clone());
                    self.config = *cfg;
                    log::info!("Reloaded game settings");
                }
                Event::Shader(shader, source) => {
                    let Some(renderer) = &mut self.renderer else {
                        continue;
                    };
                    if self.hot.shaders.get(&shader) == Some(&source) {
                        continue;
                    }
                    match renderer.reload_shader(shader, &source) {
                        Ok(()) => {
                            self.hot.shaders.insert(shader, source);
                            log::info!("Reloaded {shader:?} shader");
                        }
                        Err(e) => log::error!("Keeping previous {shader:?} shader: {e}"),
                    }
                }
                Event::Courses(levels) => {
                    self.ui_rt.update(|s, _| s.levels = levels.clone());
                    self.levels = levels;
                }
                Event::Level(level) => {
                    let Some(point) = self.checkpoint() else {
                        continue;
                    };
                    if point.path != level.path {
                        continue;
                    }
                    log::info!("Reloading {}", level.path.display());
                    if let Some(renderer) = &mut self.renderer {
                        renderer.upload_level(&level);
                    }
                    self.secret_music = None;
                    self.session = Some(GameSession::with_rules(
                        *level,
                        self.config.movement_rules,
                        self.config.tick_rate,
                    ));
                    self.restore_player(point);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn compatible_checkpoint_restores_camera_and_motion_without_interpolation_jump() {
        let path = Path::new("levels/01_single_ramp.map");
        let mut session = GameSession::new(load_level(path).unwrap());
        let mut player = session.player.clone();
        // Move east of the start trigger, which reaches x = 128 and z = 640.
        player.origin = Vec3::new(192.0, 0.0, 546.0);
        player.velocity = Vec3::new(243.0, -30.0, 61.0);
        player.yaw = 58.25;
        player.pitch = -12.0;
        player.ducked = true;
        let json = serde_json::to_string(&Checkpoint {
            path: path.into(),
            player: player.clone(),
            paused: true,
            kitsune_stage: None,
        })
        .unwrap();
        let point: Checkpoint = serde_json::from_str(&json).unwrap();
        assert!(point.paused && point.apply(&mut session));
        assert_eq!(session.player.origin, player.origin);
        assert_eq!(session.prev_player.origin, player.origin);
        assert_eq!(session.player.velocity, player.velocity);
        assert_eq!(session.prev_yaw, player.yaw);
        assert_eq!(session.player.pitch, player.pitch);
        assert!(session.player.ducked);
        assert_eq!(session.phase, RunPhase::Running);
    }

    #[test]
    fn checkpoint_in_start_zone_keeps_timer_stopped() {
        let path = Path::new("levels/01_single_ramp.map");
        let mut session = GameSession::new(load_level(path).unwrap());
        let mut player = session.player.clone();
        player.origin.z += 96.0;
        let point = Checkpoint {
            path: path.into(),
            player,
            paused: false,
            kitsune_stage: None,
        };
        assert!(point.apply(&mut session));
        assert!(session.was_in_start_zone);
        assert_eq!(session.phase, RunPhase::InStartZone);
        assert_eq!(session.elapsed_secs, 0.0);
    }

    #[test]
    fn changed_geometry_cannot_restore_player_inside_a_wall() {
        let path = Path::new("levels/01_single_ramp.map");
        let mut session = GameSession::new(load_level(path).unwrap());
        let spawn = session.player.origin;
        let bounds = session.level.solid_brushes[0].bounds;
        let mut player = session.player.clone();
        player.origin = (bounds.min + bounds.max) * 0.5;
        let point = Checkpoint {
            path: path.into(),
            player,
            paused: false,
            kitsune_stage: None,
        };
        assert!(!point.apply(&mut session));
        assert_eq!(session.player.origin, spawn);
    }
}
