use crate::config::{BindAction, GameConfig, InputBind, MouseBind};
use crate::game::{AppScreen, GameSession, UiAction};
use crate::knife::Knife;
use crate::level::{discover_levels, load_level, LevelEntry};
use crate::persistence::RecordsStore;
use crate::physics::constants::{M_PITCH, M_YAW};
use crate::physics::InputCmd;
use crate::renderer::camera::CameraUniform;
use crate::renderer::{Renderer, WorldCameraParams};
use crate::ui::{ui_view, PauseTab, UiState};
use glam::Vec3;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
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
        self.knife.pause(false);
        self.set_cursor_locked(true);
    }

    fn enter_paused(&mut self) {
        self.screen = AppScreen::Paused;
        self.held_binds.clear();
        self.queued_impulses.clear();
        self.ui_rt.update(|s, _| {
            s.pause_tab = PauseTab::Overview;
            s.listening_bind = None;
        });
        self.knife.pause(true);
        self.secret_music = None;
        self.set_cursor_locked(false);
    }

    fn enter_level_select(&mut self) {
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
        match load_level(&path) {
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
                self.knife.draw();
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

    fn restart_current_run(&mut self) {
        if let Some(session) = &mut self.session {
            session.reset_to_start();
            self.view_yaw = session.player.yaw;
            self.view_pitch = session.player.pitch;
            self.last_tick_yaw = self.view_yaw;
            self.last_tick_pitch = self.view_pitch;
            self.accumulator = 0.0;
            self.knife.draw();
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

        // Instant Restart (default `R`) while Playing
        if kb.get(BindAction::Restart) == Some(bind) && self.screen == AppScreen::Playing {
            self.restart_current_run();
            return true;
        }

        // Knife cosmetic actions while Playing
        if self.screen == AppScreen::Playing {
            if kb.get(BindAction::KnifeInspect) == Some(bind) {
                self.knife.inspect();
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
                        if session.take_secret_music_request() {
                            if let Some(mp3) = session
                                .level
                                .bsp_scene
                                .as_ref()
                                .and_then(|s| s.secret_music_mp3.as_deref())
                            {
                                use soloud::{FromExt, Soloud, Wav};
                                if let Ok(mut sl) = Soloud::default() {
                                    sl.set_global_volume(0.35);
                                    if let Ok(wav) = Wav::from_mem(mp3) {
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
            .map(|s| s.hud_snapshot(&self.records, self.fps_smoothed, self.config.tick_rate));

        let screen = self.screen;
        let err_clone = self.status_error.clone();
        self.ui_rt.update(|s, _| {
            s.screen = screen;
            s.hud = hud_snapshot;
            s.status_error = err_clone;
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
                    kitsune_alpha: session.kitsune_overlay_alpha(),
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
                self.levels = discover_levels(&self.levels_dir);
                let levels = self.levels.clone();
                self.ui_rt.update(|s, _| s.levels = levels);
                self.status_error = None;
            }
            UiAction::ResumeGame => self.enter_playing(),
            UiAction::RestartRun => {
                self.restart_current_run();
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
            WindowEvent::CloseRequested => {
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
                            self.held_binds.remove(&bind);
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
                    self.held_binds.remove(&bind);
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
