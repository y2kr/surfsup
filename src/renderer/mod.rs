mod bsp_renderer;
pub mod camera;
pub mod ui_fx;
mod viewmodel;

pub use bsp_renderer::{EntityRenderState, ZoneOverlayBox};
pub use camera::CameraUniform;

use crate::level::{Level, MeshVertex};
use crate::ui::UiState;
use glam::Vec3;
use rune::wgpu;
use rune::wgpu::util::DeviceExt;
use std::sync::Arc;
use winit::dpi::PhysicalSize;
use winit::window::Window;

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

const SKY_CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.07,
    g: 0.09,
    b: 0.12,
    a: 1.0,
};

#[derive(Debug, Clone)]
pub struct WorldCameraParams {
    pub eye_pos: Vec3,
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub fov_y_deg: f32,
    pub entity_states: std::collections::HashMap<u32, EntityRenderState>,
    pub zone_overlays: Vec<ZoneOverlayBox>,
}

impl Default for WorldCameraParams {
    fn default() -> Self {
        Self {
            eye_pos: Vec3::ZERO,
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            fov_y_deg: 90.0,
            entity_states: std::collections::HashMap::new(),
            zone_overlays: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum Shader {
    World,
    Bsp,
    Viewmodel,
}

impl Shader {
    pub fn initial(self) -> std::borrow::Cow<'static, str> {
        // A restart may coincide with a broken shader saved on disk. Start with
        // the last validated version, then let the watcher try the current file.
        #[cfg(feature = "hot-reload")]
        if let Ok(source) = std::env::var(self.env_key()) {
            return source.into();
        }
        match self {
            Self::World => include_str!("shader.wgsl"),
            Self::Bsp => include_str!("bsp.wgsl"),
            Self::Viewmodel => include_str!("viewmodel.wgsl"),
        }.into()
    }
}

#[cfg(feature = "hot-reload")]
fn validated<T>(device: &wgpu::Device, build: impl FnOnce() -> T) -> Result<T, wgpu::Error> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let candidate = build();
    match pollster::block_on(scope.pop()) {
        Some(error) => Err(error),
        None => Ok(candidate),
    }
}

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    size: PhysicalSize<u32>,
    depth_view: wgpu::TextureView,
    world_pipeline: wgpu::RenderPipeline,
    bsp_renderer: bsp_renderer::BspRenderer,
    viewmodel: viewmodel::Viewmodel,
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    world_vb: Option<wgpu::Buffer>,
    world_ib: Option<wgpu::Buffer>,
    world_index_count: u32,
    zone_vb: Option<wgpu::Buffer>,
    zone_ib: Option<wgpu::Buffer>,
    zone_index_count: u32,
    rune_ui: rune::render::Renderer,
    ui_fx: ui_fx::UiFxCompositor,
    rune_atlas_attached: bool,
}

impl Renderer {
    pub fn new(window: Arc<Window>) -> Result<Self, String> {
        let size = window.inner_size();

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });

        let surface = instance
            .create_surface(window)
            .map_err(|e| format!("Failed to create wgpu surface: {e}"))?;

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("Failed to find a suitable GPU adapter: {e}"))?;

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("surfsup_device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::default(),
            trace: wgpu::Trace::Off,
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
        }))
        .map_err(|e| format!("Failed to create wgpu device: {e}"))?;

        let caps = surface.get_capabilities(&adapter);
        if caps.formats.is_empty() {
            return Err("Surface reported no supported texture formats".to_string());
        }

        // Prefer non-sRGB BGRA8/RGBA8 when available so Rune's color-space blending matches native windows,
        // falling back cleanly to the first supported surface format.
        let surface_format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb))
            .unwrap_or(caps.formats[0]);

        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) {
            wgpu::PresentMode::Mailbox
        } else {
            wgpu::PresentMode::Fifo
        };

        let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        if caps.usages.contains(wgpu::TextureUsages::COPY_SRC) {
            usage |= wgpu::TextureUsages::COPY_SRC;
        }

        let config = wgpu::SurfaceConfiguration {
            usage,
            format: surface_format,
            color_space: Default::default(),
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let depth_view = create_depth_view(&device, config.width, config.height);

        let camera_uniform = CameraUniform::identity();
        let camera_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("camera_uniform_buffer"),
            contents: bytemuck::bytes_of(&camera_uniform),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let camera_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("camera_bind_group_layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(size_of::<CameraUniform>() as u64),
                    },
                    count: None,
                }],
            });

        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("camera_bind_group"),
            layout: &camera_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });

        let world_pipeline = Self::world_pipeline(
            &device, config.format, &camera_bind_group_layout, &Shader::World.initial(),
        );

        let bsp_renderer = bsp_renderer::BspRenderer::new(&device, &queue, config.format);
        let viewmodel = viewmodel::Viewmodel::new(&device, &queue, config.format);
        let rune_ui = rune::render::Renderer::new(&device, config.format);
        let ui_fx = ui_fx::UiFxCompositor::new(&adapter, &device, config.format);

        Ok(Self {
            surface,
            device,
            queue,
            config,
            size,
            depth_view,
            world_pipeline,
            bsp_renderer,
            viewmodel,
            camera_buffer,
            camera_bind_group,
            world_vb: None,
            world_ib: None,
            world_index_count: 0,
            zone_vb: None,
            zone_ib: None,
            zone_index_count: 0,
            rune_ui,
            ui_fx,
            rune_atlas_attached: false,
        })
    }

    fn world_pipeline(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        camera_bind_group_layout: &wgpu::BindGroupLayout,
        source: &str,
    ) -> wgpu::RenderPipeline {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("world_shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("world_pipeline_layout"),
            bind_group_layouts: &[Some(camera_bind_group_layout)],
            immediate_size: 0,
        });

        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<MeshVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x3,
                1 => Float32x3,
                2 => Float32x3,
            ],
        };

        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("world_render_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(vertex_layout)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: 1,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    #[cfg(feature = "hot-reload")]
    pub(crate) fn reload_shader(&mut self, shader: Shader, source: &str) -> Result<(), wgpu::Error> {
        let device = &self.device;
        let format = self.config.format;
        match shader {
            Shader::World => {
                self.world_pipeline = validated(device, || {
                    Self::world_pipeline(device, format, &self.world_pipeline.get_bind_group_layout(0), source)
                })?;
            }
            Shader::Bsp => self.bsp_renderer.reload(device, format, source)?,
            Shader::Viewmodel => self.viewmodel.reload(device, format, source)?,
        }
        Ok(())
    }

    pub fn resize(&mut self, new_size: PhysicalSize<u32>) {
        if new_size.width == 0 || new_size.height == 0 {
            self.size = new_size;
            return;
        }
        self.size = new_size;
        self.config.width = new_size.width;
        self.config.height = new_size.height;
        self.surface.configure(&self.device, &self.config);
        self.depth_view = create_depth_view(&self.device, self.config.width, self.config.height);
    }

    pub fn upload_level(&mut self, level: &Level) {
        if let Some(bsp_scene) = &level.bsp_scene {
            self.bsp_renderer.upload(&self.device, &self.queue, bsp_scene);
        } else {
            self.bsp_renderer.clear();
        }

        if !level.vertices.is_empty() && !level.indices.is_empty() {
            let vb = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("level_world_vb"),
                    contents: bytemuck::cast_slice(&level.vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                });
            let ib = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("level_world_ib"),
                    contents: bytemuck::cast_slice(&level.indices),
                    usage: wgpu::BufferUsages::INDEX,
                });
            self.world_vb = Some(vb);
            self.world_ib = Some(ib);
            self.world_index_count = level.indices.len() as u32;
        } else {
            self.world_vb = None;
            self.world_ib = None;
            self.world_index_count = 0;
        }

        if !level.zone_vertices.is_empty() && !level.zone_indices.is_empty() {
            let vb = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("level_zone_vb"),
                    contents: bytemuck::cast_slice(&level.zone_vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                });
            let ib = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("level_zone_ib"),
                    contents: bytemuck::cast_slice(&level.zone_indices),
                    usage: wgpu::BufferUsages::INDEX,
                });
            self.zone_vb = Some(vb);
            self.zone_ib = Some(ib);
            self.zone_index_count = level.zone_indices.len() as u32;
        } else {
            self.zone_vb = None;
            self.zone_ib = None;
            self.zone_index_count = 0;
        }
    }

    pub fn clear_level(&mut self) {
        self.bsp_renderer.clear();
        self.world_vb = None;
        self.world_ib = None;
        self.world_index_count = 0;
        self.zone_vb = None;
        self.zone_ib = None;
        self.zone_index_count = 0;
    }

    pub(crate) fn update_knife(&self, knife: &crate::knife::Knife) {
        self.viewmodel.update(&self.queue, self.aspect_ratio(), knife.pose());
    }

    pub fn aspect_ratio(&self) -> f32 {
        self.config.width.max(1) as f32 / self.config.height.max(1) as f32
    }

    pub fn surface_size(&self) -> PhysicalSize<u32> {
        self.size
    }

    /// Returns `true` if the surface needs to be reconfigured (e.g. after resize/outdated).
    #[allow(clippy::too_many_arguments)]
    pub fn render_frame(
        &mut self,
        draw_world: bool,
        camera: CameraUniform,
        world_cam: WorldCameraParams,
        ui_time: f32,
        cursor_logical: Option<(f32, f32)>,
        ui_rt: &mut rune::Runtime<UiState>,
    ) -> bool {
        if self.size.width == 0 || self.size.height == 0 {
            return false;
        }

        if !self.rune_atlas_attached {
            self.rune_ui.attach_text(&mut ui_rt.text.atlas);
            self.rune_atlas_attached = true;
        }

        let output = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(tex)
            | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                return true;
            }
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Validation => {
                return false;
            }
        };
        let frame_view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        self.queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&camera));

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame_command_encoder"),
            });

        if draw_world {
            if self.bsp_renderer.is_loaded() {
                let aspect = self.aspect_ratio();
                self.bsp_renderer.render(
                    &self.device,
                    &self.queue,
                    &mut encoder,
                    &frame_view,
                    &self.depth_view,
                    world_cam.eye_pos,
                    world_cam.yaw_deg,
                    world_cam.pitch_deg,
                    world_cam.fov_y_deg,
                    aspect,
                    ui_time,
                    &world_cam.entity_states,
                    &world_cam.zone_overlays,
                );
            } else {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("world_render_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &frame_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(SKY_CLEAR_COLOR),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }),
                    occlusion_query_set: None,
                    timestamp_writes: None,
                    multiview_mask: None,
                });

                pass.set_pipeline(&self.world_pipeline);
                pass.set_bind_group(0, &self.camera_bind_group, &[]);

                if let (Some(vb), Some(ib)) = (&self.world_vb, &self.world_ib) {
                    if self.world_index_count > 0 {
                        pass.set_vertex_buffer(0, vb.slice(..));
                        pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..self.world_index_count, 0, 0..1);
                    }
                }

                if let (Some(vb), Some(ib)) = (&self.zone_vb, &self.zone_ib) {
                    if self.zone_index_count > 0 {
                        pass.set_vertex_buffer(0, vb.slice(..));
                        pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..self.zone_index_count, 0, 0..1);
                    }
                }
            }
            self.viewmodel.draw(&mut encoder, &frame_view, &self.depth_view);
        }

        // Upload Rune glyph atlas & UI instances, run rune-fx / rune-light passes, and draw over the world (or menu)
        self.ui_fx.render_ui(
            &self.device,
            &self.queue,
            &mut encoder,
            &frame_view,
            self.config.format,
            (self.config.width, self.config.height),
            draw_world,
            ui_time,
            cursor_logical,
            &mut self.rune_ui,
            ui_rt,
        );

        self.rune_ui.submit(&self.queue, encoder);
        self.queue.present(output);

        false
    }
}

fn create_depth_view(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("depth_texture"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

#[cfg(test)]
mod rune_preview_tests {
    use crate::config::{GameConfig, MenuTheme};
    use crate::game::AppScreen;
    use crate::level::discover_levels;
    use crate::persistence::{LevelRecord, RecordsStore};
    use crate::ui::{ui_view, UiState};
    use rune::render::{Gpu, Offscreen, Renderer, OFFSCREEN_FORMAT};
    use rune::{Env, Runtime};
    use std::path::Path;

    #[test]
    #[ignore]
    fn render_rune_theme_previews() {
        let out_dir = std::env::var("RUNE_PREVIEW_DIR").unwrap_or_else(|_| "/tmp".to_string());
        let gpu = Gpu::headless();
        let (w, h) = (1280u32, 720u32);
        let levels = discover_levels(Path::new("levels"));
        let mut records = RecordsStore::default();
        records.levels.insert(
            "01_single_ramp".to_string(),
            LevelRecord {
                best_time_secs: 3.390,
                best_peak_speed: 908.0,
                completions: 10,
                best_medal: Some(crate::progression::Medal::Gold),
                stage_splits: Default::default(),
                bonus_records: Default::default(),
            },
        );
        records.levels.insert(
            "02_switchback".to_string(),
            LevelRecord {
                best_time_secs: 7.530,
                best_peak_speed: 1115.0,
                completions: 4,
                best_medal: Some(crate::progression::Medal::Silver),
                stage_splits: Default::default(),
                bonus_records: Default::default(),
            },
        );

        let mut ui = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let mut ui_fx = super::ui_fx::UiFxCompositor::new(&gpu.adapter, &gpu.device, OFFSCREEN_FORMAT);
        let off = Offscreen::new(&gpu.device, w, h);

        use crate::ui::{SidebarTab, admin::Preview};
        let previews = MenuTheme::ALL.into_iter().map(|theme| (theme, None, Preview::Courses)).chain([
            (MenuTheme::Pacific, Some(SidebarTab::Presets), Preview::Courses),
            (MenuTheme::Pacific, Some(SidebarTab::Tune), Preview::Courses),
            (MenuTheme::Porcelain, Some(SidebarTab::Tune), Preview::Pause),
            (MenuTheme::LiquidGlass, Some(SidebarTab::Tune), Preview::Hud),
            (MenuTheme::MidnightAmber, Some(SidebarTab::Settings), Preview::Courses),
        ]);
        for (theme, tab, preview) in previews {
            let mut cfg = GameConfig::default();
            cfg.theme = theme;
            let mut state = UiState::new(levels.clone(), records.clone(), cfg);
            if let Some(tab) = tab {
                state.admin_open = true;
                state.sidebar_tab = tab;
                state.preview = preview;
            }
            let mut rt = Runtime::new(
                state,
                ui_view,
                (w as f32, h as f32),
                Env {
                    system_dark: theme.is_dark(),
                    scale: 1.0,
                },
            );
            rt.track_marks = true;
            ui.attach_text(&mut rt.text.atlas);
            rt.frame(0.0);
            rt.frame(0.5);

            let mut enc = gpu.device.create_command_encoder(&Default::default());
            ui_fx.render_ui(
                &gpu.device,
                &gpu.queue,
                &mut enc,
                &off.view,
                OFFSCREEN_FORMAT,
                (w, h),
                false,
                1.4,
                Some((895.0, 315.0)),
                &mut ui,
                &mut rt,
            );
            off.copy(&mut enc);
            ui.submit(&gpu.queue, enc);
            let rgba = off.read(&gpu.device);
            let name = match tab {
                Some(tab) => format!("admin_{tab:?}_{preview:?}"),
                None => theme.name().to_ascii_lowercase().replace(' ', "_"),
            };
            let path = format!("{out_dir}/menu_{name}.png");
            let _ = rune::render::write_png(Path::new(&path), w, h, &rgba);
            println!("Rendered {path}");
        }

        // Also render Liquid Glass Pause Menu preview over dark backdrop
        let mut cfg = GameConfig::default();
        cfg.theme = MenuTheme::LiquidGlass;
        let mut state = UiState::new(levels, records, cfg);
        state.screen = AppScreen::Paused;
        state.hud = Some(crate::ui::admin::sample_run(state.config.tick_rate));
        let mut rt = Runtime::new(
            state,
            ui_view,
            (w as f32, h as f32),
            Env { system_dark: true, scale: 1.0 },
        );
        rt.track_marks = true;
        ui.attach_text(&mut rt.text.atlas);
        rt.frame(0.0);
        rt.frame(0.5);
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        ui_fx.render_ui(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            &off.view,
            OFFSCREEN_FORMAT,
            (w, h),
            false,
            1.4,
            Some((640.0, 360.0)),
            &mut ui,
            &mut rt,
        );
        off.copy(&mut enc);
        ui.submit(&gpu.queue, enc);
        let rgba = off.read(&gpu.device);
        let path = format!("{out_dir}/menu_pause.png");
        let _ = rune::render::write_png(Path::new(&path), w, h, &rgba);
        println!("Rendered {path}");

        // Also render Level Select (Liquid Metal) with the Keybinds rebind tab open
        let mut kb_cfg = GameConfig::default();
        kb_cfg.theme = MenuTheme::LiquidMetal;
        kb_cfg.keybinds.assign(
            crate::config::BindAction::TurnLeft,
            crate::config::InputBind::Mouse(crate::config::MouseBind::Back),
        );
        kb_cfg.keybinds.assign(
            crate::config::BindAction::TurnRight,
            crate::config::InputBind::Mouse(crate::config::MouseBind::Forward),
        );
        let mut kb_state = UiState::new(
            discover_levels(Path::new("levels")),
            RecordsStore::default(),
            kb_cfg,
        );
        kb_state.admin_open = true;
        kb_state.sidebar_tab = crate::ui::SidebarTab::Keybinds;
        kb_state.listening_bind = Some(crate::config::BindAction::CourseSelect);
        let mut rt = Runtime::new(
            kb_state,
            ui_view,
            (w as f32, h as f32),
            Env { system_dark: true, scale: 1.0 },
        );
        rt.track_marks = true;
        ui.attach_text(&mut rt.text.atlas);
        rt.frame(0.0);
        rt.frame(0.5);
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        ui_fx.render_ui(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            &off.view,
            OFFSCREEN_FORMAT,
            (w, h),
            false,
            1.4,
            Some((640.0, 360.0)),
            &mut ui,
            &mut rt,
        );
        off.copy(&mut enc);
        ui.submit(&gpu.queue, enc);
        let rgba = off.read(&gpu.device);
        let path = format!("{out_dir}/menu_keybinds.png");
        let _ = rune::render::write_png(Path::new(&path), w, h, &rgba);
        println!("Rendered {path}");
    }

    #[test]
    #[ignore]
    fn render_ui_lab_previews() {
        let out_dir = std::env::var("RUNE_PREVIEW_DIR").unwrap_or_else(|_| "/tmp".to_string());
        let gpu = Gpu::headless();
        let (w, h) = (1280u32, 720u32);
        let levels = discover_levels(Path::new("levels"));
        let mut records = RecordsStore::default();
        records.levels.insert(
            "01_single_ramp".to_string(),
            LevelRecord {
                best_time_secs: 3.390,
                best_peak_speed: 908.0,
                completions: 10,
                best_medal: Some(crate::progression::Medal::Gold),
                stage_splits: Default::default(),
                bonus_records: Default::default(),
            },
        );
        let mut ui = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let mut ui_fx =
            super::ui_fx::UiFxCompositor::new(&gpu.adapter, &gpu.device, OFFSCREEN_FORMAT);
        let off = Offscreen::new(&gpu.device, w, h);

        // 1. UI Lab -> FX section with custom mix-and-match: Aurora backdrop + Gold Liquid Metal tubes + Molten Gold CTAs!
        let mut cfg = GameConfig::default();
        cfg.theme = MenuTheme::LiquidMetal;
        cfg.theme_tuning.insert(
            MenuTheme::LiquidMetal,
            crate::config::ThemeTuning {
                backdrop: Some(crate::config::Backdrop::Aurora),
                card_fx: Some(crate::config::CardFx::MetalTube),
                button_fx: Some(crate::config::ButtonFx::MetalFill),
                metal_alloy: Some(crate::config::MetalAlloy::Gold),
                metal_tube_width: Some(4.25),
                metal_iridescence: Some(0.45),
                card_radius: Some(20.0),
                surface_opacity: Some(0.72),
                card_blur: Some(12.0),
                ..Default::default()
            },
        );
        let mut state = UiState::new(levels.clone(), records.clone(), cfg);
        state.admin_open = true;
        state.sidebar_tab = crate::ui::SidebarTab::Tune;
        let mut rt = Runtime::new(
            state,
            ui_view,
            (w as f32, h as f32),
            Env {
                system_dark: true,
                scale: 1.0,
            },
        );
        rt.track_marks = true;
        ui.attach_text(&mut rt.text.atlas);
        rt.frame(0.0);
        rt.click("sec-FX");
        rt.frame(0.5);
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        ui_fx.render_ui(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            &off.view,
            OFFSCREEN_FORMAT,
            (w, h),
            false,
            1.4,
            Some((640.0, 360.0)),
            &mut ui,
            &mut rt,
        );
        off.copy(&mut enc);
        ui.submit(&gpu.queue, enc);
        let rgba = off.read(&gpu.device);
        let path = format!("{out_dir}/ui_lab_fx.png");
        let _ = rune::render::write_png(Path::new(&path), w, h, &rgba);
        println!("Rendered {path}");

        // 2. UI Lab -> Light section with live StudioLight controls!
        let mut cfg = GameConfig::default();
        cfg.theme = MenuTheme::StudioLight;
        cfg.theme_tuning.insert(
            MenuTheme::StudioLight,
            crate::config::ThemeTuning {
                card_elevation: Some(12.0),
                lamp_intensity: Some(1.95),
                lamp_height: Some(58.0),
                light_rim: Some(1.75),
                ..Default::default()
            },
        );
        let mut state = UiState::new(levels, records, cfg);
        state.admin_open = true;
        state.sidebar_tab = crate::ui::SidebarTab::Tune;
        let mut rt = Runtime::new(
            state,
            ui_view,
            (w as f32, h as f32),
            Env {
                system_dark: true,
                scale: 1.0,
            },
        );
        rt.track_marks = true;
        ui.attach_text(&mut rt.text.atlas);
        rt.frame(0.0);
        rt.click("sec-Light");
        rt.frame(0.5);
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        ui_fx.render_ui(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            &off.view,
            OFFSCREEN_FORMAT,
            (w, h),
            false,
            1.4,
            Some((760.0, 320.0)),
            &mut ui,
            &mut rt,
        );
        off.copy(&mut enc);
        ui.submit(&gpu.queue, enc);
        let rgba = off.read(&gpu.device);
        let path = format!("{out_dir}/ui_lab_light.png");
        let _ = rune::render::write_png(Path::new(&path), w, h, &rgba);
        println!("Rendered {path}");
    }
}
