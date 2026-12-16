use crate::config::{BindAction, GameConfig, InputBind, MouseBind};
use crate::game::zone_editor::ZoneTool;
use crate::game::{AppScreen, GameSession, UiAction};
use crate::knife::Knife;
use crate::level::importer::{
    auto_translate_bsps_in_dir, import_gamebanana_url, import_local_file, pick_css_folder_dialog,
    pick_map_file_dialog, prompt_gamebanana_url_dialog, ImportResult,
};
use crate::level::{discover_levels, load_level_with_css, LevelEntry};
use crate::persistence::RecordsStore;
use crate::physics::constants::{M_PITCH, M_YAW};
use crate::physics::InputCmd;
use crate::renderer::camera::CameraUniform;
use crate::renderer::{Renderer, WorldCameraParams};
use crate::ui::{ui_view, PauseTab, UiState};
use glam::Vec3;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{
    DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent,
};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, CursorIcon, Fullscreen, Window, WindowId};

#[cfg(feature = "hot-reload")]
mod reload;

const MAP_RESTART_HOLD: Duration = Duration::from_millis(600);

enum Restart {
    Stage,
    Map,
}

pub struct SurfApp {
    #[cfg(feature = "hot-reload")]
    hot: crate::hot_reload::HotReload,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    ui_rt: rune::Runtime<UiState>,

    screen: AppScreen,
    levels_dir: PathBuf,
    levels: Vec<LevelEntry>,
    session: Option<GameSession>,

    config: GameConfig,
    config_path: PathBuf,
    records: RecordsStore,
    records_path: PathBuf,

    held_binds: HashSet<InputBind>,
    pending_restart: Option<(InputBind, Instant)>,
    queued_impulses: HashSet<InputBind>,
    suppress_next_lmb_release: bool,
    view_yaw: f32,
    view_pitch: f32,
    last_tick_yaw: f32,
    last_tick_pitch: f32,
    cursor_locked: bool,
    cursor_pos_logical: (f32, f32),

    start_time: Instant,
    last_frame: Instant,
    accumulator: f64,
    fps_smoothed: f32,
    knife: Knife,
    secret_music: Option<(soloud::Soloud, soloud::Wav)>,
    status_error: Option<String>,
    import_status: Option<(String, Option<Instant>)>,
    import_rx: Option<mpsc::Receiver<Result<ImportResult, String>>>,
}

impl SurfApp {
    pub fn new(levels_dir: PathBuf) -> Self {
        let config_path = GameConfig::default_path();
        #[cfg(not(feature = "hot-reload"))]
        let records_path = RecordsStore::default_path();
        #[cfg(feature = "hot-reload")]
        let records_path = PathBuf::from("surfsup_dev_records.json");
        let config = GameConfig::load(&config_path);
        let records = RecordsStore::load(&records_path);
        // Auto-translate any raw `.bsp` files placed in `levels/` into `.srff` bundles.
        for (srff_path, res) in auto_translate_bsps_in_dir(&levels_dir, config.css_path.as_deref()) {
            match res {
                Ok(m) => log::info!("Auto-translated '{}' -> {}", m.name, srff_path.display()),
                Err(e) => log::warn!("Failed to auto-translate {}: {e}", srff_path.display()),
            }
        }
        let levels = discover_levels(&levels_dir);

        let initial_state = UiState::new(levels.clone(), records.clone(), config.clone());
        let env = rune::Env {
            system_dark: config.theme.is_dark(),
            scale: 1.0,
        };
        let mut ui_rt = rune::Runtime::new(initial_state, ui_view, (1280.0, 720.0), env);
        ui_rt.track_marks = true;

        Self {
            window: None,
            renderer: None,
            ui_rt,
            screen: AppScreen::LevelSelect,
            #[cfg(feature = "hot-reload")]
            hot: crate::hot_reload::HotReload::new(levels_dir.clone()),
            levels_dir,
            levels,
            session: None,
            config,
            config_path,
            records,
            records_path,
            held_binds: HashSet::new(),
            pending_restart: None,
            queued_impulses: HashSet::new(),
            suppress_next_lmb_release: false,
            view_yaw: 0.0,
            view_pitch: 0.0,
            last_tick_yaw: 0.0,
            last_tick_pitch: 0.0,
            cursor_locked: false,
            cursor_pos_logical: (0.0, 0.0),
            start_time: Instant::now(),
            last_frame: Instant::now(),
            accumulator: 0.0,
            fps_smoothed: 60.0,
            knife: Knife::new(),
            secret_music: None,
            status_error: None,
            import_status: None,
            import_rx: None,
        }
    }

    fn start_local_import(&mut self, file_path: PathBuf) {
        if self.import_rx.is_some() {
            return;
        }
        let fname = file_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("map")
            .to_string();
        self.status_error = None;
        self.import_status = Some((format!("Translating {fname} -> .srff ..."), None));
        let levels_dir = self.levels_dir.clone();
        let css_path = self.config.css_path.clone();
        let (tx, rx) = mpsc::channel();
        self.import_rx = Some(rx);
        std::thread::spawn(move || {
            let res = import_local_file(&file_path, &levels_dir, css_path.as_deref());
            let _ = tx.send(res);
        });
    }

    fn start_url_import(&mut self, url: String) {
        if self.import_rx.is_some() {
            return;
        }
        self.status_error = None;
        self.import_status = Some(("Downloading & translating from GameBanana ...".to_string(), None));
        let levels_dir = self.levels_dir.clone();
        let css_path = self.config.css_path.clone();
        let (tx, rx) = mpsc::channel();
        self.import_rx = Some(rx);
        std::thread::spawn(move || {
            let res = import_gamebanana_url(&url, &levels_dir, css_path.as_deref());
            let _ = tx.send(res);
        });
    }

    fn poll_import_task(&mut self) {
        if let Some((_, Some(expires))) = &self.import_status {
            if Instant::now() >= *expires {
                self.import_status = None;
            }
        }
        let Some(rx) = &self.import_rx else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(res)) => {
                self.import_rx = None;
                let prov = &res.manifest.provenance;
                let tex_note = if prov.css_mounted {
                    format!("1:1 CS:S ({} VPK + {} PAK)", prov.materials_from_vpk, prov.materials_from_pak)
                } else if prov.materials_procedural > 0 {
                    format!("{} procedural fallback(s)", prov.materials_procedural)
                } else {
                    format!("{} PAK materials", prov.materials_from_pak)
                };
                let tier_tag = crate::progression::tier_short_label(res.manifest.tier.unwrap_or(1));
                self.import_status = Some((
                    format!(
                        "Imported {} ({tier_tag} • {} stages) • {tex_note}",
                        res.manifest.name, res.manifest.stage_count
                    ),
                    Some(Instant::now() + Duration::from_secs(6)),
                ));
                self.levels = discover_levels(&self.levels_dir);
                let levels = self.levels.clone();
                self.ui_rt.update(|s, _| s.levels = levels);
            }
            Ok(Err(err)) => {
                self.import_rx = None;
                self.import_status = None;
                self.status_error = Some(err);
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                self.import_rx = None;
                self.import_status = None;
            }
        }
    }

    fn save_zone_editor_changes(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.apply_updated_zones();
        let is_srff = session
            .level
            .path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("srff"));
        if is_srff {
            match crate::level::srff::update_srff_zones(&session.level.path, &session.level.zones) {
                Ok(()) => {
                    session.zone_editor.dirty = false;
                    session.zone_editor.status_msg =
                        format!("Saved zones.json into {}", session.level.path.display());
                    self.levels = discover_levels(&self.levels_dir);
                }
                Err(e) => {
                    session.zone_editor.status_msg = format!("Save failed: {e}");
                }
            }
        } else {
            session.zone_editor.dirty = false;
            session.zone_editor.status_msg =
                "Applied zones in memory (convert map to .srff to persist)".to_string();
        }
    }

    fn set_cursor_locked(&mut self, locked: bool) {
        let Some(window) = &self.window else {
            return;
        };
        if locked {
            window.set_cursor_visible(false);
            let grab = window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined));
            if let Err(e) = grab {
                log::warn!("Could not lock cursor: {e}");
                self.cursor_locked = false;
            } else {
                self.cursor_locked = true;
            }
        } else {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
            window.set_cursor_visible(true);
            self.cursor_locked = false;
        }
    }

    fn enter_playing(&mut self) {
        self.pending_restart = None;
        self.screen = AppScreen::Playing;
        self.last_frame = Instant::now();
        self.accumulator = 0.0;
        self.last_tick_yaw = self.view_yaw;
        self.last_tick_pitch = self.view_pitch;
        self.held_binds.clear();
        self.queued_impulses.clear();
        self.ui_rt.update(|s, _| {
            s.admin_open = false;
            s.listening_bind = None;
        });
        self.ui_rt.cancel_pointer();
        self.knife.set_inspect_held(false);
        self.knife.pause(false);
        self.set_cursor_locked(true);
    }

    fn enter_paused(&mut self) {
        self.pending_restart = None;
        self.screen = AppScreen::Paused;
        self.held_binds.clear();
        self.queued_impulses.clear();
        self.ui_rt.update(|s, _| {
            s.pause_tab = PauseTab::Overview;
            s.listening_bind = None;
        });
        self.knife.set_inspect_held(false);
        self.knife.pause(true);
        self.secret_music = None;
        self.set_cursor_locked(false);
    }

    fn enter_level_select(&mut self) {
        self.pending_restart = None;
        self.screen = AppScreen::LevelSelect;
        self.session = None;
        #[cfg(feature = "hot-reload")]
        self.hot.watch_level(None);
        self.held_binds.clear();
        self.queued_impulses.clear();
        if let Some(renderer) = &mut self.renderer {
            renderer.clear_level();
        }
        self.levels = discover_levels(&self.levels_dir);
        let levels = self.levels.clone();
        let records = self.records.clone();
        self.ui_rt.update(|s, _| {
            s.levels = levels;
            s.records = records;
            s.hud = None;
            s.listening_bind = None;
        });
        self.knife.set_inspect_held(false);
        self.knife.pause(true);
        self.secret_music = None;
        self.set_cursor_locked(false);
    }

    fn toggle_fullscreen(&self) {
        if let Some(window) = &self.window {
            if window.fullscreen().is_some() {
                window.set_fullscreen(None);
            } else {
                window.set_fullscreen(Some(Fullscreen::Borderless(None)));
            }
        }
    }

    fn load_and_start_level(&mut self, path: PathBuf) {
        match load_level_with_css(&path, self.config.css_path.as_deref()) {
            Ok(level) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.upload_level(&level);
                }
                let session = GameSession::with_rules(
                    level,
                    self.config.movement_rules,
                    self.config.tick_rate,
                );
                self.view_yaw = session.player.yaw;
                self.view_pitch = session.player.pitch;
                self.last_tick_yaw = self.view_yaw;
                self.last_tick_pitch = self.view_pitch;
                #[cfg(feature = "hot-reload")]
                self.hot.watch_level(Some(path));
                self.session = Some(session);
                self.knife.reset_draw();
                self.status_error = None;
                self.enter_playing();
            }
            Err(err) => {
                log::error!("{err}");
                self.status_error = Some(err);
                self.screen = AppScreen::LevelSelect;
                self.set_cursor_locked(false);
            }
        }
    }

    fn restart_current_run(&mut self, restart: Restart) {
        self.pending_restart = None;
        if let Some(session) = &mut self.session {
            match restart {
                Restart::Stage => session.retry_stage(),
                Restart::Map => session.reset_to_start(),
            }
            let _ = session.take_respawned();
            self.secret_music = None;
            self.queued_impulses.clear();
            self.view_yaw = session.player.yaw;
            self.view_pitch = session.player.pitch;
            self.last_tick_yaw = self.view_yaw;
            self.last_tick_pitch = self.view_pitch;
            self.accumulator = 0.0;
            self.knife.reset_draw();
        }
    }

    fn release_bind(&mut self, bind: InputBind) {
        self.held_binds.remove(&bind);
        if self.config.keybinds.get(BindAction::KnifeInspect) == Some(bind) {
            self.knife.set_inspect_held(false);
        }
        if self.pending_restart.is_some_and(|(key, _)| key == bind) {
            self.resolve_restart(Instant::now(), true);
        }
    }

    // Check on release too, in case the hold threshold passed between frames.
    fn resolve_restart(&mut self, now: Instant, released: bool) {
        let Some((_, pressed)) = self.pending_restart else {
            return;
        };
        if now.duration_since(pressed) >= MAP_RESTART_HOLD {
            self.restart_current_run(Restart::Map);
        } else if released {
            self.restart_current_run(Restart::Stage);
        }
    }

    #[inline]
    fn is_action_active(&self, action: BindAction) -> bool {
        let Some(bind) = self.config.keybinds.get(action) else {
            return false;
        };
        self.held_binds.contains(&bind) || self.queued_impulses.contains(&bind)
    }

    /// Captures a keyboard, mouse button, or scroll input while the Rebind UI is listening.
    /// Returns `true` if the input was consumed by rebinding.
    fn try_capture_rebind(&mut self, bind: InputBind) -> bool {
        let Some(target_action) = self.ui_rt.state.listening_bind else {
            return false;
        };

        if bind == InputBind::Key(KeyCode::Escape) {
            self.ui_rt.update(|s, _| s.listening_bind = None);
            return true;
        }

        if matches!(bind, InputBind::Key(KeyCode::Delete | KeyCode::Backspace)) {
            self.config.keybinds.clear(target_action);
            self.config.save(&self.config_path);
            let kb = self.config.keybinds.clone();
            self.ui_rt.update(|s, _| {
                s.config.keybinds = kb;
                s.listening_bind = None;
            });
            return true;
        }

        self.config.keybinds.assign(target_action, bind);
        self.config.save(&self.config_path);
        let kb = self.config.keybinds.clone();
        self.ui_rt.update(|s, _| {
            s.config.keybinds = kb;
            s.listening_bind = None;
        });
        if bind == InputBind::Mouse(MouseBind::Left) {
            self.suppress_next_lmb_release = true;
        }
        true
    }

    /// Handles one-shot gameplay & menu shortcut actions for any pressed key, mouse button, or scroll.
    /// Returns `true` if a shortcut triggered.
    fn handle_trigger_bind(&mut self, bind: InputBind) -> bool {
        let kb = &self.config.keybinds;

        // Pause toggle (always keep Escape working as a fallback if Pause is unbound)
        let is_pause = kb.get(BindAction::Pause) == Some(bind)
            || (kb.get(BindAction::Pause).is_none() && bind == InputBind::Key(KeyCode::Escape));
        if is_pause {
            match self.screen {
                AppScreen::Playing => {
                    self.enter_paused();
                    return true;
                }
                AppScreen::Paused => {
                    self.enter_playing();
                    return true;
                }
                AppScreen::LevelSelect => {}
            }
        }

        // Instant return to Select Course menu (default `M`) from Playing or Paused!
        if kb.get(BindAction::CourseSelect) == Some(bind)
            && matches!(self.screen, AppScreen::Playing | AppScreen::Paused)
        {
            self.enter_level_select();
            return true;
        }

        if kb.get(BindAction::Restart) == Some(bind) && self.screen == AppScreen::Playing {
            if self.session.as_ref().is_some_and(|s| s.has_stage_retry()) {
                if bind.is_scroll() {
                    self.restart_current_run(Restart::Stage);
                } else {
                    self.pending_restart.get_or_insert((bind, Instant::now()));
                }
            } else {
                self.restart_current_run(Restart::Map);
            }
            return true;
        }

        // Toggle 3D Noclip Zone Editor (`F6`)
        if bind == InputBind::Key(KeyCode::F6) && self.screen == AppScreen::Playing {
            if let Some(session) = &mut self.session {
                session.zone_editor.toggle();
            }
            return true;
        }

        // Intercept Zone Editor controls while active in Playing screen
        if self.screen == AppScreen::Playing
            && self.session.as_ref().is_some_and(|s| s.zone_editor.active)
        {
            let mut should_save = false;
            let mut handled = false;
            if let Some(session) = &mut self.session {
                let (player, zones, editor) = (
                    &session.player,
                    &mut session.level.zones,
                    &mut session.zone_editor,
                );
                match bind {
                    InputBind::Mouse(MouseBind::Left) | InputBind::Key(KeyCode::BracketLeft) => {
                        if editor.place_corner(player, zones) {
                            session.apply_updated_zones();
                        }
                        handled = true;
                    }
                    InputBind::Mouse(MouseBind::Right) | InputBind::Key(KeyCode::BracketRight) => {
                        if editor.cancel_or_delete_at(player.origin, zones) {
                            session.apply_updated_zones();
                        }
                        handled = true;
                    }
                    InputBind::Key(KeyCode::Tab) => {
                        editor.cycle_tool();
                        handled = true;
                    }
                    InputBind::Key(KeyCode::Digit1) => {
                        editor.set_tool(ZoneTool::Start);
                        handled = true;
                    }
                    InputBind::Key(KeyCode::Digit2) => {
                        editor.set_tool(ZoneTool::Finish);
                        handled = true;
                    }
                    InputBind::Key(KeyCode::Digit3) => {
                        editor.set_tool(ZoneTool::Stage);
                        handled = true;
                    }
                    InputBind::Key(KeyCode::Digit4) => {
                        editor.set_tool(ZoneTool::BonusStart);
                        handled = true;
                    }
                    InputBind::Key(KeyCode::Digit5) => {
                        editor.set_tool(ZoneTool::BonusFinish);
                        handled = true;
                    }
                    InputBind::Key(KeyCode::ArrowUp) => {
                        if editor.nudge_last_zone(0.0, 32.0, zones) {
                            session.apply_updated_zones();
                        }
                        handled = true;
                    }
                    InputBind::Key(KeyCode::ArrowDown) => {
                        if editor.nudge_last_zone(0.0, -32.0, zones) {
                            session.apply_updated_zones();
                        }
                        handled = true;
                    }
                    InputBind::Key(KeyCode::ArrowRight) => {
                        if editor.nudge_last_zone(32.0, 0.0, zones) {
                            session.apply_updated_zones();
                        }
                        handled = true;
                    }
                    InputBind::Key(KeyCode::ArrowLeft) => {
                        if editor.nudge_last_zone(-32.0, 0.0, zones) {
                            session.apply_updated_zones();
                        }
                        handled = true;
                    }
                    InputBind::Key(KeyCode::KeyG) => {
                        editor.set_spawn_here(player, zones);
                        session.apply_updated_zones();
                        handled = true;
                    }
                    InputBind::Key(KeyCode::KeyT) => {
                        editor.toggle_course_type(zones);
                        handled = true;
                    }
                    InputBind::Key(KeyCode::Enter) | InputBind::Key(KeyCode::F5) => {
                        should_save = true;
                        handled = true;
                    }
                    _ => {}
                }
            }
            if should_save {
                self.save_zone_editor_changes();
            }
            if handled {
                return true;
            }
        }

        let kb = &self.config.keybinds;
        if self.screen == AppScreen::Playing {
            if kb.get(BindAction::SaveCheckpoint) == Some(bind) {
                if let Some(session) = &mut self.session {
                    session.save_checkpoint(self.view_yaw, self.view_pitch);
                }
                return true;
            }
            if kb.get(BindAction::LoadCheckpoint) == Some(bind) {
                if let Some(session) = &mut self.session
                    && session.load_checkpoint()
                {
                    self.queued_impulses.clear();
                    self.view_yaw = session.player.yaw;
                    self.view_pitch = session.player.pitch;
                    self.last_tick_yaw = self.view_yaw;
                    self.last_tick_pitch = self.view_pitch;
                    self.accumulator = 0.0;
                }
                return true;
            }
        }

        // Knife cosmetic actions while Playing
        if self.screen == AppScreen::Playing {
            if kb.get(BindAction::KnifeInspect) == Some(bind) {
                if !bind.is_scroll() {
                    self.knife.set_inspect_held(true);
                }
                self.knife.inspect();
                return true;
            }
            if kb.get(BindAction::KnifeReload) == Some(bind) {
                self.knife.reload();
                return true;
            }
            if kb.get(BindAction::KnifeDraw) == Some(bind) {
                self.knife.draw();
                return true;
            }
            if kb.get(BindAction::KnifeSlash) == Some(bind) {
                self.knife.slash();
                return true;
            }
            if kb.get(BindAction::KnifeStab) == Some(bind) {
                self.knife.stab();
                return true;
            }
        }

        // Fullscreen toggle (default `F11`)
        if kb.get(BindAction::Fullscreen) == Some(bind) {
            self.toggle_fullscreen();
            return true;
        }

        false
    }

    fn build_input_cmd(&mut self, tick_yaw: f32, tick_pitch: f32) -> InputCmd {
        let w = self.is_action_active(BindAction::MoveForward);
        let s = self.is_action_active(BindAction::MoveBack);
        let d = self.is_action_active(BindAction::MoveRight);
        let a = self.is_action_active(BindAction::MoveLeft);
        let jump = self.is_action_active(BindAction::Jump)
            || self.is_action_active(BindAction::JumpAlt);
        let duck = self.is_action_active(BindAction::Crouch);
        let turn_left = self.is_action_active(BindAction::TurnLeft);
        let turn_right = self.is_action_active(BindAction::TurnRight);

        // Consume one-tick scroll wheel impulses after reading them into this tick's command
        self.queued_impulses.clear();

        InputCmd {
            forward_move: (w as i32 - s as i32) as f32,
            side_move: (d as i32 - a as i32) as f32,
            jump,
            duck,
            turn_left,
            turn_right,
            yaw: tick_yaw,
            pitch: tick_pitch,
        }
    }

    fn step_and_render(&mut self, event_loop: &ActiveEventLoop) {
        self.poll_import_task();
        #[cfg(feature = "hot-reload")]
        self.apply_edits();
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f64().clamp(0.0, 0.1);
        self.last_frame = now;

        if dt > 0.0001 {
            let inst_fps = (1.0 / dt) as f32;
            self.fps_smoothed = self.fps_smoothed * 0.9 + inst_fps * 0.1;
        }

        let tick_interval = self.config.tick_rate.interval();
        let tick_dt = tick_interval as f64;

        if self.screen == AppScreen::Playing && self.session.is_some() {
            self.resolve_restart(now, false);
            // Smooth per-frame turnbind rotation matching Source `CInput::AdjustAngles` (in_main.cpp).
            let turn_left = self.is_action_active(BindAction::TurnLeft);
            let turn_right = self.is_action_active(BindAction::TurnRight);
            let turn_dir = (turn_left as i32 - turn_right as i32) as f32;
            let frame_turn_delta = turn_dir * self.config.yaw_speed * (dt as f32);
            if frame_turn_delta != 0.0 {
                self.view_yaw = wrap_yaw(self.view_yaw + frame_turn_delta);
            }

            self.accumulator += dt;
            let planned_steps = ((self.accumulator / tick_dt).floor() as usize).min(10);
            if planned_steps > 0 {
                // Evenly subdivide BOTH raw mouse motion and turnbind rotation across
                // sub-ticks so multi-tick frames never produce a double-turn speed-loss spike.
                let total_yaw_delta = shortest_yaw_delta(self.view_yaw, self.last_tick_yaw);
                let total_pitch_delta = self.view_pitch - self.last_tick_pitch;
                let base_yaw = self.last_tick_yaw;
                let base_pitch = self.last_tick_pitch;

                let mut view_reset = false;
                for step_idx in 0..planned_steps {
                    let frac = (step_idx + 1) as f32 / planned_steps as f32;
                    let tick_yaw = if planned_steps > 1 && !view_reset {
                        wrap_yaw(base_yaw + total_yaw_delta * frac)
                    } else {
                        self.view_yaw
                    };
                    let tick_pitch = if planned_steps > 1 && !view_reset {
                        (base_pitch + total_pitch_delta * frac).clamp(-89.0, 89.0)
                    } else {
                        self.view_pitch
                    };
                    let cmd = self.build_input_cmd(tick_yaw, tick_pitch);
                    if let Some(session) = &mut self.session {
                        session.step_tick(cmd, tick_interval, &mut self.records, &self.records_path);
                        if session.take_respawned() {
                            self.queued_impulses.clear();
                            self.view_yaw = session.player.yaw;
                            self.view_pitch = session.player.pitch;
                            self.last_tick_yaw = self.view_yaw;
                            self.last_tick_pitch = self.view_pitch;
                            self.accumulator = 0.0;
                            break;
                        }
                        if shortest_yaw_delta(session.player.yaw, cmd.yaw).abs() > 1e-3
                            || (session.player.pitch - cmd.pitch).abs() > 1e-3
                        {
                            // A checkpoint can reset the view halfway through a multi-tick frame.
                            view_reset = true;
                            self.view_yaw = session.player.yaw;
                            self.view_pitch = session.player.pitch;
                            self.last_tick_yaw = self.view_yaw;
                            self.last_tick_pitch = self.view_pitch;
                        }
                        for sound_key in session.take_pending_sounds() {
                            if let Some(raw) = session.level.audio_assets.get(&sound_key) {
                                use soloud::{FromExt, Soloud, Wav};
                                if let Ok(mut sl) = Soloud::default() {
                                    sl.set_global_volume(0.35);
                                    if let Ok(wav) = Wav::from_mem(raw) {
                                        sl.play(&wav);
                                        self.secret_music = Some((sl, wav));
                                    }
                                }
                            }
                        }
                    }
                    self.accumulator -= tick_dt;
                }
                self.last_tick_yaw = self.view_yaw;
                self.last_tick_pitch = self.view_pitch;
            }
            self.knife.advance(dt as f32);
        }

        let alpha = (self.accumulator / tick_dt).clamp(0.0, 1.0) as f32;

        let Some(window) = self.window.clone() else {
            return;
        };

        let hud_snapshot = self
            .session
            .as_ref()
            .map(|s| {
                let mut hud = s.hud_snapshot(&self.records, self.fps_smoothed, self.config.tick_rate);
                hud.restart_hold = self.pending_restart.map(|(_, pressed)| {
                    now.duration_since(pressed).as_secs_f32() / MAP_RESTART_HOLD.as_secs_f32()
                });
                hud
            });

        let screen = self.screen;
        let err_clone = self.status_error.clone();
        let imp_clone = self.import_status.as_ref().map(|(m, _)| m.clone());
        self.ui_rt.update(|s, _| {
            s.screen = screen;
            s.hud = hud_snapshot;
            s.status_error = err_clone;
            s.import_status = imp_clone;
        });

        self.ui_rt.frame(dt);

        let mut ui_action = UiAction::None;
        let mut config_changed = false;
        let mut new_config = None;
        self.ui_rt.update(|s, _| {
            ui_action = s.take_action();
            if s.take_config_dirty() {
                config_changed = true;
                new_config = Some(s.config.clone());
            }
        });

        if config_changed {
            if let Some(cfg) = new_config {
                if self.config.theme != cfg.theme {
                    self.ui_rt.set_system_dark(cfg.theme.is_dark());
                }
                self.config = cfg;
                self.config.save(&self.config_path);
            }
        }

        if self.screen != AppScreen::Playing {
            let icon = match self.ui_rt.cursor() {
                rune::Cursor::Pointer => CursorIcon::Pointer,
                rune::Cursor::Text => CursorIcon::Text,
                rune::Cursor::Grab => CursorIcon::Grab,
                rune::Cursor::Grabbing => CursorIcon::Grabbing,
                _ => CursorIcon::Default,
            };
            window.set_cursor(icon);
        }

        let aspect = self
            .renderer
            .as_ref()
            .map(|r| r.aspect_ratio())
            .unwrap_or(16.0 / 9.0);
        let (draw_world, camera_uniform, world_cam) = if let Some(session) = &self.session {
            let eye = if self.screen == AppScreen::Playing {
                session.interpolated_eye_pos(alpha)
            } else {
                session.player.eye_position()
            };
            (
                true,
                CameraUniform::from_player(
                    eye,
                    self.view_yaw,
                    self.view_pitch,
                    self.config.fov_y,
                    aspect,
                ),
                WorldCameraParams {
                    eye_pos: eye,
                    yaw_deg: self.view_yaw,
                    pitch_deg: self.view_pitch,
                    fov_y_deg: self.config.fov_y,
                    entity_states: session.render_entity_states(),
                    zone_overlays: session
                        .zone_editor
                        .overlays(&session.player, &session.level.zones),
                },
            )
        } else {
            (
                false,
                CameraUniform::from_player(Vec3::ZERO, 0.0, 0.0, self.config.fov_y, aspect),
                WorldCameraParams::default(),
            )
        };

        if let Some(renderer) = &mut self.renderer {
            if draw_world {
                renderer.update_knife(&self.knife);
            }
            let ui_time = self.start_time.elapsed().as_secs_f32();
            let cursor_for_ui = if self.screen == AppScreen::Playing {
                None
            } else {
                Some(self.cursor_pos_logical)
            };
            let needs_reconfigure = renderer.render_frame(
                draw_world,
                camera_uniform,
                world_cam,
                ui_time,
                cursor_for_ui,
                &mut self.ui_rt,
            );
            if needs_reconfigure {
                let size = window.inner_size();
                renderer.resize(size);
                let scale = window.scale_factor() as f32;
                self.ui_rt.set_viewport(
                    (size.width as f32 / scale, size.height as f32 / scale),
                    scale,
                );
            }
        }

        match ui_action {
            UiAction::None => {}
            UiAction::SelectLevel(path) => self.load_and_start_level(path),
            UiAction::RefreshLevels => {
                let _ = auto_translate_bsps_in_dir(&self.levels_dir, self.config.css_path.as_deref());
                self.levels = discover_levels(&self.levels_dir);
                let levels = self.levels.clone();
                self.ui_rt.update(|s, _| s.levels = levels);
                self.status_error = None;
            }
            UiAction::ImportFromFilePicker => {
                if let Some(path) = pick_map_file_dialog() {
                    self.start_local_import(path);
                }
            }
            UiAction::ImportFromUrl(url) => {
                let chosen = if url.is_empty() {
                    prompt_gamebanana_url_dialog()
                } else {
                    Some(url)
                };
                if let Some(u) = chosen {
                    self.start_url_import(u);
                }
            }
            UiAction::PickCssFolder => {
                if let Some(dir) = pick_css_folder_dialog() {
                    let mount = crate::level::vpk::SourceMount::from_root(&dir);
                    if mount.is_mounted() {
                        self.config.css_path = mount.root.clone();
                        self.config.save(&self.config_path);
                        self.import_status = Some((
                            format!(
                                "Mounted CS:S VPKs ({} entries) from {}",
                                mount.total_entries(),
                                dir.display()
                            ),
                            Some(Instant::now() + Duration::from_secs(5)),
                        ));
                        self.status_error = None;
                    } else {
                        self.status_error = Some(format!(
                            "No CS:S/HL2 VPK files found in {}",
                            dir.display()
                        ));
                    }
                }
            }
            UiAction::ToggleZoneEditor => {
                if let Some(session) = &mut self.session {
                    session.zone_editor.toggle();
                }
                self.enter_playing();
            }
            UiAction::JumpToBonus(b_idx) => {
                if let Some(session) = &mut self.session {
                    if session.jump_to_bonus(b_idx) {
                        let _ = session.take_respawned();
                        self.view_yaw = session.player.yaw;
                        self.view_pitch = session.player.pitch;
                        self.last_tick_yaw = self.view_yaw;
                        self.last_tick_pitch = self.view_pitch;
                    }
                }
                self.enter_playing();
            }
            UiAction::ResumeGame => self.enter_playing(),
            UiAction::RestartRun => {
                self.restart_current_run(Restart::Map);
                self.enter_playing();
            }
            UiAction::ReturnToLevelSelect => self.enter_level_select(),
            UiAction::QuitApp => event_loop.exit(),
        }
    }
}

impl ApplicationHandler for SurfApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("SURFSUP — 66-Tick Source Surf Engine")
            .with_inner_size(LogicalSize::new(1280.0, 720.0));
        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("Failed to create Linux window"),
        );

        let renderer = Renderer::new(window.clone()).expect("Failed to initialize wgpu renderer");
        let phys = window.inner_size();
        let scale = window.scale_factor() as f32;
        self.ui_rt.set_viewport(
            (phys.width as f32 / scale, phys.height as f32 / scale),
            scale,
        );

        self.window = Some(window);
        self.renderer = Some(renderer);
        #[cfg(feature = "hot-reload")]
        self.restore_after_build();
        self.last_frame = Instant::now();
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        let scale = self
            .window
            .as_ref()
            .map(|w| w.scale_factor() as f32)
            .unwrap_or(1.0);

        match event {
            WindowEvent::DroppedFile(path) => {
                if self.screen == AppScreen::LevelSelect {
                    self.start_local_import(path);
                }
            }
            WindowEvent::CloseRequested => {
                // In development the file may contain an external edit still in
                // progress. In-game changes are already saved when made.
                #[cfg(not(feature = "hot-reload"))]
                self.config.save(&self.config_path);
                self.records.save(&self.records_path);
                event_loop.exit();
            }
            WindowEvent::Resized(new_size) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(new_size);
                }
                self.ui_rt.set_viewport(
                    (
                        (new_size.width as f32 / scale).max(1.0),
                        (new_size.height as f32 / scale).max(1.0),
                    ),
                    scale,
                );
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(window) = &self.window {
                    let phys = window.inner_size();
                    let s = scale_factor as f32;
                    self.ui_rt.set_viewport(
                        (
                            (phys.width as f32 / s).max(1.0),
                            (phys.height as f32 / s).max(1.0),
                        ),
                        s,
                    );
                }
            }
            WindowEvent::Focused(false) => {
                self.ui_rt.window_focus(false);
                self.held_binds.clear();
                self.knife.set_inspect_held(false);
                if self.screen == AppScreen::Playing {
                    self.enter_paused();
                }
            }
            WindowEvent::Focused(true) => {
                self.ui_rt.window_focus(true);
            }
            WindowEvent::CursorMoved { position, .. } => {
                let lx = position.x as f32 / scale;
                let ly = position.y as f32 / scale;
                self.cursor_pos_logical = (lx, ly);
                if self.screen != AppScreen::Playing {
                    self.ui_rt.pointer_move(lx, ly);
                }
            }
            WindowEvent::CursorLeft { .. } => {
                if self.screen != AppScreen::Playing {
                    self.ui_rt.pointer_leave();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let bind = InputBind::Mouse(MouseBind::from_winit(button));

                if self.screen == AppScreen::Playing {
                    if !self.cursor_locked {
                        if state == ElementState::Pressed && button == MouseButton::Left {
                            self.set_cursor_locked(true);
                        }
                        return;
                    }
                    match state {
                        ElementState::Pressed => {
                            let newly_pressed = self.held_binds.insert(bind);
                            if newly_pressed {
                                self.handle_trigger_bind(bind);
                            }
                        }
                        ElementState::Released => {
                            self.release_bind(bind);
                        }
                    }
                } else {
                    // Menu screen: intercept ANY mouse button press while rebinding!
                    if state == ElementState::Pressed && self.try_capture_rebind(bind) {
                        return;
                    }
                    if state == ElementState::Released
                        && button == MouseButton::Left
                        && self.suppress_next_lmb_release
                    {
                        self.suppress_next_lmb_release = false;
                        return;
                    }

                    // Non-LMB mouse shortcuts (e.g. CourseSelect / Pause bound to side mouse button)
                    if state == ElementState::Pressed && button != MouseButton::Left {
                        if self.handle_trigger_bind(bind) {
                            return;
                        }
                    }

                    if button == MouseButton::Left {
                        let (lx, ly) = self.cursor_pos_logical;
                        match state {
                            ElementState::Pressed => self.ui_rt.pointer_down(lx, ly),
                            ElementState::Released => self.ui_rt.pointer_up(lx, ly),
                        }
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let scroll_y = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(pos) => pos.y as f32 / scale,
                };
                if scroll_y.abs() < 1e-4 {
                    return;
                }
                let wheel_bind = if scroll_y > 0.0 {
                    InputBind::Mouse(MouseBind::WheelUp)
                } else {
                    InputBind::Mouse(MouseBind::WheelDown)
                };

                if self.screen != AppScreen::Playing {
                    if self.try_capture_rebind(wheel_bind) {
                        return;
                    }
                    let (lx, ly) = self.cursor_pos_logical;
                    let dy = match delta {
                        MouseScrollDelta::LineDelta(_, y) => y * 36.0,
                        MouseScrollDelta::PixelDelta(pos) => pos.y as f32 / scale,
                    };
                    self.ui_rt.wheel(lx, ly, dy);
                } else {
                    self.queued_impulses.insert(wheel_bind);
                    self.handle_trigger_bind(wheel_bind);
                }
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(code),
                        state,
                        repeat,
                        ..
                    },
                ..
            } => {
                if self.screen == AppScreen::LevelSelect && state == ElementState::Pressed {
                    let close = code == KeyCode::Escape
                        && self.ui_rt.state.admin_open
                        && self.ui_rt.state.listening_bind.is_none();
                    if code == KeyCode::F9 || close {
                        if !repeat {
                            self.ui_rt.cancel_pointer();
                            self.ui_rt.update(|s, _| s.toggle_admin());
                        }
                        return;
                    }
                }
                let bind = InputBind::Key(code);
                if state == ElementState::Pressed {
                    if self.screen != AppScreen::Playing && !repeat && self.try_capture_rebind(bind)
                    {
                        return;
                    }
                    self.held_binds.insert(bind);
                    if !repeat {
                        let _ = self.handle_trigger_bind(bind);
                    }
                } else {
                    self.release_bind(bind);
                }
            }
            WindowEvent::RedrawRequested => {
                self.step_and_render(event_loop);
            }
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if self.screen != AppScreen::Playing || !self.cursor_locked {
            return;
        }
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
            // Source mouse convention: +dx turns right (decreases yaw), +dy looks down (increases pitch).
            self.view_yaw = wrap_yaw(self.view_yaw - (dx as f32) * self.config.sensitivity * M_YAW);
            self.view_pitch =
                (self.view_pitch + (dy as f32) * self.config.sensitivity * M_PITCH).clamp(-89.0, 89.0);
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

#[inline]
fn wrap_yaw(mut yaw: f32) -> f32 {
    while yaw > 180.0 {
        yaw -= 360.0;
    }
    while yaw < -180.0 {
        yaw += 360.0;
    }
    yaw
}

#[inline]
fn shortest_yaw_delta(a: f32, b: f32) -> f32 {
    wrap_yaw(a - b)
}

#[cfg(test)]
mod restart_tests {
    use super::*;
    use crate::game::RunPhase;
    use crate::level::ZoneKind;
    use crate::physics::constants::TICK_INTERVAL;
    use std::path::Path;

    #[test]
    fn kitsune_tap_retries_stage_and_hold_resets_map_once() {
        let mut app = SurfApp::new("levels".into());
        app.config = GameConfig::default();
        app.load_and_start_level("levels/surf_kitsune.bsp".into());
        let key = InputBind::Key(KeyCode::KeyR);
        let session = app.session.as_mut().unwrap();
        let spawn = session.level.spawn.origin;
        let orange = session.level.teleport_dests["orange"].clone();
        let portal = session.level.triggers.iter().find(|zone| {
            matches!(&zone.kind, ZoneKind::Teleport { target, .. } if target == "orange")
        }).unwrap();
        session.player.origin = portal.bounds.center();
        session.phase = RunPhase::Running;
        session.was_in_start_zone = false;
        session.elapsed_secs = 12.0;
        session.step_tick(InputCmd::default(), TICK_INTERVAL, &mut app.records, Path::new("/dev/null"));
        assert_eq!(session.current_stage, Some(2));
        let time = session.elapsed_secs;
        session.player.origin = Vec3::ZERO;
        session.player.velocity = Vec3::splat(500.0);
        app.handle_trigger_bind(key);
        app.release_bind(InputBind::Key(KeyCode::KeyW));
        assert_eq!(app.session.as_ref().unwrap().player.origin, Vec3::ZERO);
        app.release_bind(key);
        let session = app.session.as_ref().unwrap();
        assert_eq!(session.player.origin, orange.origin);
        assert_eq!(session.prev_player.origin, orange.origin);
        assert_eq!(session.player.velocity, Vec3::ZERO);
        assert_eq!(session.elapsed_secs, time);
        assert_eq!(app.view_yaw, orange.yaw);

        let mut hud = session.hud_snapshot(&app.records, 60.0, app.config.tick_rate);
        hud.restart_hold = Some(0.5);
        app.ui_rt.update(|s, _| {
            s.screen = AppScreen::Playing;
            s.hud = Some(hud);
        });
        app.ui_rt.frame(0.0);
        let track = app.ui_rt.presented("restart-track").unwrap().0;
        let fill = app.ui_rt.presented("restart-fill").unwrap().0;
        assert!(track[2] > 100.0 && (fill[2] - track[2] * 0.5).abs() <= 1.0);

        app.handle_trigger_bind(key);
        app.enter_paused();
        app.enter_playing();
        assert!(app.pending_restart.is_none());
        app.handle_trigger_bind(key);
        let deadline = app.pending_restart.unwrap().1 + MAP_RESTART_HOLD;
        app.resolve_restart(deadline - Duration::from_millis(1), false);
        assert_eq!(app.session.as_ref().unwrap().player.origin, orange.origin);
        app.resolve_restart(deadline, false);
        let session = app.session.as_mut().unwrap();
        assert_eq!(session.player.origin, spawn);
        assert_eq!(session.phase, RunPhase::InStartZone);
        assert_eq!(session.elapsed_secs, 0.0);
        assert_eq!(session.current_stage, None);
        session.player.origin.x += 5.0;
        app.release_bind(key);
        assert_eq!(app.session.as_ref().unwrap().player.origin.x, spawn.x + 5.0);

        app.load_and_start_level("levels/03_airstrafe_tutorial.map".into());
        app.session.as_mut().unwrap().player.origin = Vec3::ZERO;
        app.handle_trigger_bind(key);
        let session = app.session.as_ref().unwrap();
        assert_eq!(session.player.origin, session.level.spawn.origin);
        assert!(app.pending_restart.is_none());

        // Restarting clears momentum and queued impulses while keeping any
        // currently pressed movement keys immediately responsive (no input gap).
        app.load_and_start_level("levels/01_single_ramp.map".into());
        app.queued_impulses.insert(InputBind::Mouse(MouseBind::WheelDown));
        app.view_yaw = 135.0;
        app.view_pitch = 42.0;
        {
            let session = app.session.as_mut().unwrap();
            session.player.velocity = Vec3::new(900.0, -450.0, -320.0);
            session.player.ducked = true;
            session.player.pitch = 42.0;
        }
        app.handle_trigger_bind(key);
        assert!(app.queued_impulses.is_empty());
        let spawn = app.session.as_ref().unwrap().level.spawn.clone();
        assert_eq!(app.view_yaw, spawn.yaw);
        assert_eq!(app.view_pitch, 0.0);
        let session = app.session.as_ref().unwrap();
        assert_eq!(session.player.origin, spawn.origin);
        assert_eq!(session.player.velocity, Vec3::ZERO);
        assert_eq!(session.player.pitch, 0.0);
        assert!(!session.player.ducked);
        for _ in 0..10 {
            let cmd = app.build_input_cmd(app.view_yaw, app.view_pitch);
            let session = app.session.as_mut().unwrap();
            session.step_tick(cmd, TICK_INTERVAL, &mut app.records, Path::new("/dev/null"));
            assert_eq!(session.player.horizontal_speed(), 0.0);
        }

        // Pressing W immediately (even overlapping with R release) must act on the first tick.
        app.held_binds.insert(InputBind::Key(KeyCode::KeyW));
        app.handle_trigger_bind(key);
        let cmd = app.build_input_cmd(app.view_yaw, app.view_pitch);
        assert_eq!(cmd.forward_move, 1.0);
        let session = app.session.as_mut().unwrap();
        session.step_tick(cmd, TICK_INTERVAL, &mut app.records, Path::new("/dev/null"));
        assert!(session.player.horizontal_speed() > 0.0);

        // Save checkpoint (Z) and restore (X) preserves position, momentum, direction, and crouch.
        app.held_binds.clear();
        let saved_origin = Vec3::new(120.0, -48.0, 310.0);
        let saved_vel = Vec3::new(780.0, -240.0, -195.0);
        let saved_yaw = -37.5;
        let saved_pitch = 14.25;
        app.view_yaw = saved_yaw;
        app.view_pitch = saved_pitch;
        {
            let session = app.session.as_mut().unwrap();
            session.player.origin = saved_origin;
            session.player.velocity = saved_vel;
            session.player.ducked = true;
            session.player.view_offset_z = crate::physics::constants::EYE_HEIGHT_DUCK;
        }
        assert!(app.handle_trigger_bind(InputBind::Key(KeyCode::KeyZ)));
        assert!(app.session.as_ref().unwrap().checkpoint.is_some());

        // Move somewhere else with completely different velocity and aim.
        app.view_yaw = 120.0;
        app.view_pitch = -40.0;
        {
            let session = app.session.as_mut().unwrap();
            session.player.origin = Vec3::new(-50.0, 90.0, 450.0);
            session.player.velocity = Vec3::ZERO;
            session.player.ducked = false;
        }
        assert!(app.handle_trigger_bind(InputBind::Key(KeyCode::KeyX)));
        assert_eq!(app.view_yaw, saved_yaw);
        assert_eq!(app.view_pitch, saved_pitch);
        let session = app.session.as_ref().unwrap();
        assert_eq!(session.player.origin, saved_origin);
        assert_eq!(session.player.velocity, saved_vel);
        assert_eq!(session.player.yaw, saved_yaw);
        assert_eq!(session.player.pitch, saved_pitch);
        assert!(session.player.ducked);
        assert!(session.used_checkpoint);

        // Restarting clears used_checkpoint for a legit run while retaining the saved checkpoint.
        app.handle_trigger_bind(key);
        let session = app.session.as_ref().unwrap();
        assert!(!session.used_checkpoint);
        assert!(session.checkpoint.is_some());
    }

    #[test]
    fn custom_knife_keybinds_drive_flip_spam_and_keep_restart_separate() {
        let mut app = SurfApp::new("levels".into());
        app.config = GameConfig::default();
        app.config.keybinds.assign(BindAction::KnifeInspect, InputBind::Mouse(MouseBind::Back));
        app.config.keybinds.assign(BindAction::KnifeReload, InputBind::Key(KeyCode::KeyQ));
        app.config.keybinds.assign(BindAction::KnifeDraw, InputBind::Key(KeyCode::Digit1));
        app.load_and_start_level("levels/01_single_ramp.map".into());

        // Let the initial draw settle to idle.
        app.knife.advance(1.5);

        let inspect = InputBind::Mouse(MouseBind::Back);
        let reload = InputBind::Key(KeyCode::KeyQ);
        let draw = InputBind::Key(KeyCode::Digit1);
        let slash = InputBind::Mouse(MouseBind::Left);
        let stab = InputBind::Mouse(MouseBind::Right);

        // Hold MOUSE 4 + tap Q (CS:GO flip spam) works via custom mouse/key binds.
        app.held_binds.insert(inspect);
        assert!(app.handle_trigger_bind(inspect));
        app.knife.advance(0.20);
        assert!(app.handle_trigger_bind(reload));
        app.knife.advance(0.12);
        app.release_bind(inspect);

        // Slash-cancel flip (LMB -> MOUSE 4) and stab-cancel flick (RMB -> 1).
        assert!(app.handle_trigger_bind(slash));
        app.knife.advance(0.05);
        assert!(app.handle_trigger_bind(inspect));
        app.knife.advance(0.25);

        assert!(app.handle_trigger_bind(stab));
        app.knife.advance(0.05);
        assert!(app.handle_trigger_bind(draw));
        app.knife.advance(0.20);

        // Knife reload (Q) never restarts the player's run, while R still restarts.
        app.session.as_mut().unwrap().player.origin = Vec3::new(99.0, 99.0, 99.0);
        assert!(app.handle_trigger_bind(reload));
        assert_eq!(app.session.as_ref().unwrap().player.origin, Vec3::new(99.0, 99.0, 99.0));
        assert!(app.handle_trigger_bind(InputBind::Key(KeyCode::KeyR)));
        assert_eq!(
            app.session.as_ref().unwrap().player.origin,
            app.session.as_ref().unwrap().level.spawn.origin
        );
    }
}
