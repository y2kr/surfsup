use crate::config::GameConfig;
use crate::game::{AppScreen, GameSession, UiAction};
use crate::level::{discover_levels, load_level, LevelEntry};
use crate::persistence::RecordsStore;
use crate::physics::constants::{M_PITCH, M_YAW, TICK_INTERVAL};
use crate::physics::InputCmd;
use crate::renderer::camera::CameraUniform;
use crate::renderer::Renderer;
use crate::ui::{apply_bf1_theme, build_ui};
use glam::Vec3;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

pub struct SurfApp {
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    egui_ctx: egui::Context,
    egui_state: Option<egui_winit::State>,

    screen: AppScreen,
    levels_dir: PathBuf,
    levels: Vec<LevelEntry>,
    session: Option<GameSession>,

    config: GameConfig,
    config_path: PathBuf,
    records: RecordsStore,
    records_path: PathBuf,

    held_keys: HashSet<KeyCode>,
    scroll_jump_queued: bool,
    view_yaw: f32,
    view_pitch: f32,
    cursor_locked: bool,

    last_frame: Instant,
    accumulator: f64,
    fps_smoothed: f32,
    status_error: Option<String>,
}

impl SurfApp {
    pub fn new(levels_dir: PathBuf) -> Self {
        let config_path = GameConfig::default_path();
        let records_path = RecordsStore::default_path();
        let config = GameConfig::load(&config_path);
        let records = RecordsStore::load(&records_path);
        let levels = discover_levels(&levels_dir);

        let egui_ctx = egui::Context::default();
        apply_bf1_theme(&egui_ctx);

        Self {
            window: None,
            renderer: None,
            egui_ctx,
            egui_state: None,
            screen: AppScreen::LevelSelect,
            levels_dir,
            levels,
            session: None,
            config,
            config_path,
            records,
            records_path,
            held_keys: HashSet::new(),
            scroll_jump_queued: false,
            view_yaw: 0.0,
            view_pitch: 0.0,
            cursor_locked: false,
            last_frame: Instant::now(),
            accumulator: 0.0,
            fps_smoothed: 60.0,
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
        self.set_cursor_locked(true);
    }

    fn enter_paused(&mut self) {
        self.screen = AppScreen::Paused;
        self.held_keys.clear();
        self.scroll_jump_queued = false;
        self.set_cursor_locked(false);
    }

    fn enter_level_select(&mut self) {
        self.screen = AppScreen::LevelSelect;
        self.held_keys.clear();
        self.scroll_jump_queued = false;
        self.session = None;
        if let Some(renderer) = &mut self.renderer {
            renderer.clear_level();
        }
        self.levels = discover_levels(&self.levels_dir);
        self.set_cursor_locked(false);
    }

    fn load_and_start_level(&mut self, path: PathBuf) {
        match load_level(&path) {
            Ok(level) => {
                log::info!(
                    "Loaded level '{}' ({} brushes, {} triggers, {} verts)",
                    level.name,
                    level.solid_brushes.len(),
                    level.triggers.len(),
                    level.vertices.len()
                );
                if let Some(renderer) = &mut self.renderer {
                    renderer.upload_level(&level);
                }
                let session = GameSession::new(level);
                self.view_yaw = session.player.yaw;
                self.view_pitch = session.player.pitch;
                self.session = Some(session);
                self.status_error = None;
                self.enter_playing();
            }
            Err(err) => {
                log::error!("Failed to load level {}: {}", path.display(), err);
                self.status_error = Some(err);
            }
        }
    }

    fn toggle_fullscreen(&mut self) {
        let Some(window) = &self.window else {
            return;
        };
        if window.fullscreen().is_some() {
            window.set_fullscreen(None);
        } else {
            window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        }
    }

    fn restart_current_run(&mut self) {
        if let Some(session) = &mut self.session {
            session.reset_to_start();
            self.view_yaw = session.player.yaw;
            self.view_pitch = session.player.pitch;
            self.accumulator = 0.0;
        }
    }

    fn build_input_cmd(&mut self) -> InputCmd {
        let w = self.held_keys.contains(&KeyCode::KeyW);
        let s = self.held_keys.contains(&KeyCode::KeyS);
        let d = self.held_keys.contains(&KeyCode::KeyD);
        let a = self.held_keys.contains(&KeyCode::KeyA);
        let space = self.held_keys.contains(&KeyCode::Space);
        let duck = self.held_keys.contains(&KeyCode::ControlLeft)
            || self.held_keys.contains(&KeyCode::ControlRight);
        let turn_left = self.held_keys.contains(&KeyCode::KeyQ)
            || self.held_keys.contains(&KeyCode::ArrowLeft);
        let turn_right = self.held_keys.contains(&KeyCode::KeyE)
            || self.held_keys.contains(&KeyCode::ArrowRight);

        if turn_left && !turn_right {
            self.view_yaw = wrap_yaw(self.view_yaw + self.config.yaw_speed * TICK_INTERVAL);
        } else if turn_right && !turn_left {
            self.view_yaw = wrap_yaw(self.view_yaw - self.config.yaw_speed * TICK_INTERVAL);
        }

        let jump = space || self.scroll_jump_queued;
        self.scroll_jump_queued = false;

        InputCmd {
            forward_move: (w as i32 - s as i32) as f32,
            side_move: (d as i32 - a as i32) as f32,
            jump,
            duck,
            turn_left,
            turn_right,
            yaw: self.view_yaw,
            pitch: self.view_pitch,
        }
    }

    fn update_and_render(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f64().clamp(0.0, 0.1);
        self.last_frame = now;
        if dt > 1e-6 {
            let inst_fps = (1.0 / dt) as f32;
            self.fps_smoothed = self.fps_smoothed * 0.92 + inst_fps * 0.08;
        }

        if self.screen == AppScreen::Playing && self.session.is_some() {
            self.accumulator += dt;
            let tick_dt = TICK_INTERVAL as f64;
            let mut steps = 0;
            while self.accumulator >= tick_dt && steps < 8 {
                let cmd = self.build_input_cmd();
                if let Some(session) = &mut self.session {
                    session.step_tick(cmd, &mut self.records, &self.records_path);
                    if (session.player.yaw - cmd.yaw).abs() > 1e-3 {
                        self.view_yaw = session.player.yaw;
                        self.view_pitch = session.player.pitch;
                    }
                }
                self.accumulator -= tick_dt;
                steps += 1;
            }
        }

        let alpha = (self.accumulator / TICK_INTERVAL as f64).clamp(0.0, 1.0) as f32;

        let Some(window) = self.window.clone() else {
            return;
        };
        let Some(egui_state) = &mut self.egui_state else {
            return;
        };

        let hud_snapshot = self
            .session
            .as_ref()
            .map(|s| s.hud_snapshot(&self.records, self.fps_smoothed));

        let raw_input = egui_state.take_egui_input(&window);
        let mut ui_action = UiAction::None;
        let mut config_changed = false;

        let full_output = self.egui_ctx.run(raw_input, |ctx| {
            let (action, changed) = build_ui(
                ctx,
                self.screen,
                &self.levels,
                &self.records,
                &mut self.config,
                hud_snapshot.as_ref(),
            );
            ui_action = action;
            config_changed = changed;

            if let Some(err) = &self.status_error {
                egui::Area::new(egui::Id::new("load_error_toast"))
                    .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -24.0])
                    .show(ctx, |ui| {
                        egui::Frame::new()
                            .fill(egui::Color32::from_rgba_unmultiplied(120, 28, 28, 225))
                            .inner_margin(egui::Margin::symmetric(14, 8))
                            .show(ui, |ui| {
                                ui.colored_label(egui::Color32::WHITE, format!("ERROR: {err}"));
                            });
                    });
            }
        });

        egui_state.handle_platform_output(&window, full_output.platform_output.clone());

        if config_changed {
            self.config.save(&self.config_path);
        }

        let aspect = self
            .renderer
            .as_ref()
            .map(|r| r.aspect_ratio())
            .unwrap_or(16.0 / 9.0);
        let (draw_world, camera_uniform) = if let Some(session) = &self.session {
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
            )
        } else {
            (
                false,
                CameraUniform::from_player(Vec3::ZERO, 0.0, 0.0, self.config.fov_y, aspect),
            )
        };

        let scale_factor = window.scale_factor() as f32;
        if let Some(renderer) = &mut self.renderer {
            match renderer.render_frame(
                draw_world,
                camera_uniform,
                &self.egui_ctx,
                full_output,
                scale_factor,
            ) {
                Ok(()) => {}
                Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                    let size = window.inner_size();
                    renderer.resize(size);
                }
                Err(wgpu::SurfaceError::OutOfMemory) => {
                    log::error!("GPU out of memory; exiting.");
                    event_loop.exit();
                }
                Err(e) => {
                    log::warn!("Surface render error: {e:?}");
                }
            }
        }

        match ui_action {
            UiAction::None => {}
            UiAction::SelectLevel(path) => self.load_and_start_level(path),
            UiAction::RefreshLevels => {
                self.levels = discover_levels(&self.levels_dir);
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

        let egui_state = egui_winit::State::new(
            self.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );

        let renderer = Renderer::new(window.clone()).expect("Failed to initialize wgpu renderer");

        self.window = Some(window);
        self.egui_state = Some(egui_state);
        self.renderer = Some(renderer);
        self.last_frame = Instant::now();
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        let mut egui_consumed = false;
        if self.screen != AppScreen::Playing {
            if let (Some(window), Some(egui_state)) = (&self.window, &mut self.egui_state) {
                let resp = egui_state.on_window_event(window, &event);
                egui_consumed = resp.consumed;
            }
        }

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
            }
            WindowEvent::Focused(false) => {
                if self.screen == AppScreen::Playing {
                    self.enter_paused();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if self.screen == AppScreen::Playing && !self.cursor_locked {
                    self.set_cursor_locked(true);
                }
            }
            WindowEvent::MouseWheel { .. } => {
                if self.screen == AppScreen::Playing {
                    self.scroll_jump_queued = true;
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
                if state == ElementState::Pressed {
                    if !repeat {
                        match code {
                            KeyCode::Escape => match self.screen {
                                AppScreen::Playing => {
                                    self.enter_paused();
                                    return;
                                }
                                AppScreen::Paused => {
                                    self.enter_playing();
                                    return;
                                }
                                AppScreen::LevelSelect => {}
                            },
                            KeyCode::KeyR if self.screen == AppScreen::Playing => {
                                self.restart_current_run();
                                return;
                            }
                            KeyCode::KeyF if !self.egui_ctx.wants_keyboard_input() => {
                                self.toggle_fullscreen();
                                return;
                            }
                            _ => {}
                        }
                    }
                    if self.screen == AppScreen::Playing && !egui_consumed {
                        self.held_keys.insert(code);
                    }
                } else {
                    self.held_keys.remove(&code);
                }
            }
            WindowEvent::RedrawRequested => {
                self.update_and_render(event_loop);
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
        if self.screen != AppScreen::Playing {
            return;
        }
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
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
