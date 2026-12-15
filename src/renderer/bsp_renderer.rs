use super::DEPTH_FORMAT;
use crate::level::bsp::{
    BspDrawBatch, BspMaterial, BspScene, BspTextureData, BspTranslucentFace, BspVertex, SkyCamera,
};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use rune::wgpu::{self, util::DeviceExt};

/// Source Engine overbright multiplier for linear VRAD lightmaps.
/// VRAD stores physical linear irradiance; in CS:S DX9 HDR/LDR overbright, 2.0x matches
/// the iconic crisp lit-ramp visibility of `surf_kitsune` without washing out the neon gradients.
const LIGHTMAP_SCALE: f32 = 2.0;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct SceneUniform {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    fog_color: [f32; 4],
    fog_params: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct MaterialUniform {
    flags: u32,
    alpha: f32,
    detail_scale: f32,
    detail_blend_factor: f32,
    scroll_rate_uv: [f32; 2],
    _pad: [f32; 2],
}

struct GpuMaterial {
    bind_group: wgpu::BindGroup,
    /// Optional dynamic alpha clone (used for `kitsune` secret rainbow `func_brush` overlays).
    kitsune_uniform_buf: Option<wgpu::Buffer>,
    kitsune_bind_group: Option<wgpu::BindGroup>,
    base_uniform: MaterialUniform,
}

struct GpuMeshSet {
    vb: wgpu::Buffer,
    opaque_ib: Option<wgpu::Buffer>,
    opaque_batches: Vec<BspDrawBatch>,
    translucent_faces: Vec<BspTranslucentFace>,
    translucent_ib: Option<wgpu::Buffer>,
    translucent_ib_capacity: usize,
    sorted_runs: Vec<TranslucentRun>,
}

struct TranslucentRun {
    material_idx: usize,
    use_kitsune_group: bool,
    first_index: u32,
    index_count: u32,
}

struct UploadedBsp {
    sky_clear_color: [f32; 3],
    sky_camera: Option<SkyCamera>,
    world_scene_buf: wgpu::Buffer,
    world_scene_bg: wgpu::BindGroup,
    sky_scene_buf: wgpu::Buffer,
    sky_scene_bg: wgpu::BindGroup,
    materials: Vec<GpuMaterial>,
    world: GpuMeshSet,
    sky: Option<GpuMeshSet>,
    last_kitsune_alpha: f32,
}

pub(super) struct BspRenderer {
    opaque_pipeline: wgpu::RenderPipeline,
    translucent_pipeline: wgpu::RenderPipeline,
    scene_bgl: wgpu::BindGroupLayout,
    material_bgl: wgpu::BindGroupLayout,
    lightmap_sampler: wgpu::Sampler,
    material_sampler: wgpu::Sampler,
    dummy_detail_view: wgpu::TextureView,
    dummy_normal_view: wgpu::TextureView,
    uploaded: Option<UploadedBsp>,
    scratch_order: Vec<(usize, f32)>,
    scratch_indices: Vec<u32>,
}

impl BspRenderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let scene_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bsp_scene_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(size_of::<SceneUniform>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let material_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bsp_material_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(size_of::<MaterialUniform>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let (opaque_pipeline, translucent_pipeline) = Self::pipelines(
            device, format, &scene_bgl, &material_bgl, &super::Shader::Bsp.initial(),
        );

        let lightmap_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bsp_lightmap_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let material_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bsp_material_sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });

        let dummy_detail_view = create_mipmapped_texture_view(
            device,
            queue,
            "bsp_dummy_detail",
            &BspTextureData {
                width: 1,
                height: 1,
                rgba: vec![128, 128, 128, 255],
                srgb: false,
            },
        );
        let dummy_normal_view = create_mipmapped_texture_view(
            device,
            queue,
            "bsp_dummy_normal",
            &BspTextureData {
                width: 1,
                height: 1,
                rgba: vec![128, 128, 255, 255],
                srgb: false,
            },
        );

        Self {
            opaque_pipeline,
            translucent_pipeline,
            scene_bgl,
            material_bgl,
            lightmap_sampler,
            material_sampler,
            dummy_detail_view,
            dummy_normal_view,
            uploaded: None,
            scratch_order: Vec::new(),
            scratch_indices: Vec::new(),
        }
    }

    fn pipelines(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        scene_bgl: &wgpu::BindGroupLayout,
        material_bgl: &wgpu::BindGroupLayout,
        source: &str,
    ) -> (wgpu::RenderPipeline, wgpu::RenderPipeline) {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bsp_shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bsp_pipeline_layout"),
            bind_group_layouts: &[Some(scene_bgl), Some(material_bgl)],
            immediate_size: 0,
        });

        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<BspVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x3,
                1 => Float32x3,
                2 => Float32x4,
                3 => Float32x2,
                4 => Float32x2,
            ],
        };

        let make_pipeline = |label: &str, translucent: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[Some(vertex_layout.clone())],
                    compilation_options: Default::default(),
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    strip_index_format: None,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: if translucent {
                        None
                    } else {
                        Some(wgpu::Face::Back)
                    },
                    unclipped_depth: false,
                    polygon_mode: wgpu::PolygonMode::Fill,
                    conservative: false,
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(!translucent),
                    depth_compare: Some(if translucent {
                        wgpu::CompareFunction::LessEqual
                    } else {
                        wgpu::CompareFunction::Less
                    }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(if translucent {
                            wgpu::BlendState::ALPHA_BLENDING
                        } else {
                            wgpu::BlendState::REPLACE
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };

        let opaque_pipeline = make_pipeline("bsp_opaque_pipeline", false);
        let translucent_pipeline = make_pipeline("bsp_translucent_pipeline", true);

        (opaque_pipeline, translucent_pipeline)
    }

    #[cfg(feature = "hot-reload")]
    pub(super) fn reload(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat, source: &str) -> Result<(), wgpu::Error> {
        (self.opaque_pipeline, self.translucent_pipeline) = super::validated(device, || {
            Self::pipelines(device, format, &self.scene_bgl, &self.material_bgl, source)
        })?;
        Ok(())
    }

    pub fn is_loaded(&self) -> bool {
        self.uploaded.is_some()
    }

    pub fn clear(&mut self) {
        self.uploaded = None;
    }

    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &BspScene) {
        // 1. Upload 4-layer Rgba16Float lightmap atlas
        let lm = &scene.lightmap_atlas;
        let lm_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bsp_lightmap_atlas"),
            size: wgpu::Extent3d {
                width: lm.width,
                height: lm.height,
                depth_or_array_layers: 4,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        for layer in 0..4u32 {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &lm_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                bytemuck::cast_slice(&lm.layers_f16[layer as usize]),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(lm.width * 8),
                    rows_per_image: Some(lm.height),
                },
                wgpu::Extent3d {
                    width: lm.width,
                    height: lm.height,
                    depth_or_array_layers: 1,
                },
            );
        }

        let lm_view = lm_tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });

        let zero_scene = SceneUniform {
            view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            camera_pos: [0.0, 0.0, 0.0, 1.0],
            fog_color: [0.0, 0.0, 0.0, 0.0],
            fog_params: [1.0, 9216.0, 0.0, LIGHTMAP_SCALE],
        };

        let make_scene_bg = |label: &str| {
            let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::bytes_of(&zero_scene),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &self.scene_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&lm_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.lightmap_sampler),
                    },
                ],
            });
            (buf, bg)
        };

        let (world_scene_buf, world_scene_bg) = make_scene_bg("bsp_world_scene");
        let (sky_scene_buf, sky_scene_bg) = make_scene_bg("bsp_sky_scene");

        // Identify materials used by `kitsune` entity group so we create a dedicated dynamic alpha bind group for them.
        let mut kitsune_mats = std::collections::HashSet::new();
        for f in &scene.world_translucent_faces {
            if f.entity_group.as_deref() == Some("kitsune") {
                kitsune_mats.insert(f.material_idx);
            }
        }

        // 2. Upload all materials
        let mut gpu_materials = Vec::with_capacity(scene.materials.len());
        for (mi, mat) in scene.materials.iter().enumerate() {
            gpu_materials.push(self.upload_material(
                device,
                queue,
                mat,
                kitsune_mats.contains(&mi),
            ));
        }

        // 3. Upload world & 3D skybox mesh sets
        let world = upload_mesh_set(
            device,
            "bsp_world",
            &scene.world_vertices,
            &scene.world_opaque_indices,
            &scene.world_opaque_batches,
            &scene.world_translucent_faces,
        );

        let sky = if !scene.sky_vertices.is_empty() && scene.sky_camera.is_some() {
            Some(upload_mesh_set(
                device,
                "bsp_sky",
                &scene.sky_vertices,
                &scene.sky_opaque_indices,
                &scene.sky_opaque_batches,
                &scene.sky_translucent_faces,
            ))
        } else {
            None
        };

        self.uploaded = Some(UploadedBsp {
            sky_clear_color: scene.sky_clear_color,
            sky_camera: scene.sky_camera,
            world_scene_buf,
            world_scene_bg,
            sky_scene_buf,
            sky_scene_bg,
            materials: gpu_materials,
            world,
            sky,
            last_kitsune_alpha: -1.0,
        });
    }

    fn upload_material(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mat: &BspMaterial,
        needs_kitsune_clone: bool,
    ) -> GpuMaterial {
        let base_view =
            create_mipmapped_texture_view(device, queue, &mat.name, &mat.base_texture);
        let detail_view = mat
            .detail_texture
            .as_ref()
            .map(|t| create_mipmapped_texture_view(device, queue, "bsp_detail", t));
        let normal_view = mat
            .normal_texture
            .as_ref()
            .map(|t| create_mipmapped_texture_view(device, queue, "bsp_normal", t));

        let mut flags = 0u32;
        if mat.is_lightmapped {
            flags |= 1;
        }
        if detail_view.is_some() {
            flags |= 2;
        }
        if mat.has_bumplight && normal_view.is_some() {
            flags |= 4;
        }
        if mat.no_fog {
            flags |= 8;
        }

        let base_uniform = MaterialUniform {
            flags,
            alpha: mat.alpha,
            detail_scale: mat.detail_scale,
            detail_blend_factor: mat.detail_blend_factor,
            scroll_rate_uv: mat.scroll_rate_uv,
            _pad: [0.0, 0.0],
        };

        let make_bg = |label: &str, u: &MaterialUniform| {
            let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::bytes_of(u),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &self.material_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&base_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(
                            detail_view.as_ref().unwrap_or(&self.dummy_detail_view),
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(
                            normal_view.as_ref().unwrap_or(&self.dummy_normal_view),
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(&self.material_sampler),
                    },
                ],
            });
            (buf, bg)
        };

        let (_buf, bind_group) = make_bg(&mat.name, &base_uniform);

        let (kitsune_uniform_buf, kitsune_bind_group) = if needs_kitsune_clone {
            let mut ku = base_uniform;
            ku.alpha = 0.0;
            let (kb, kbg) = make_bg("bsp_kitsune_mat", &ku);
            (Some(kb), Some(kbg))
        } else {
            (None, None)
        };

        GpuMaterial {
            bind_group,
            kitsune_uniform_buf,
            kitsune_bind_group,
            base_uniform,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        color_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        eye_pos: Vec3,
        yaw_deg: f32,
        pitch_deg: f32,
        fov_y_deg: f32,
        aspect: f32,
        time_secs: f32,
        kitsune_alpha: f32,
    ) {
        let Some(up) = self.uploaded.as_mut() else {
            return;
        };

        // Update dynamic kitsune secret overlay alpha when changed
        if (up.last_kitsune_alpha - kitsune_alpha).abs() > 1e-4 {
            for gm in &up.materials {
                if let Some(buf) = &gm.kitsune_uniform_buf {
                    let mut u = gm.base_uniform;
                    u.alpha = kitsune_alpha;
                    queue.write_buffer(buf, 0, bytemuck::bytes_of(&u));
                }
            }
            up.last_kitsune_alpha = kitsune_alpha;
        }

        let (forward, _, _) = crate::physics::angle_vectors(yaw_deg, pitch_deg);
        let clear_col = wgpu::Color {
            r: up.sky_clear_color[0] as f64,
            g: up.sky_clear_color[1] as f64,
            b: up.sky_clear_color[2] as f64,
            a: 1.0,
        };

        // ── Pass 1: 3D Skybox (Source `sky_camera`) ───────────────────────────────
        let drew_skybox = if let (Some(sky_cam), Some(sky_mesh)) = (up.sky_camera, up.sky.as_mut()) {
            let sky_eye = sky_cam.origin + eye_pos / sky_cam.scale;
            let sky_view = Mat4::look_to_rh(sky_eye, forward, Vec3::Z);
            let sky_proj = Mat4::perspective_rh(fov_y_deg.to_radians(), aspect.max(0.01), 1.0, 20000.0);
            let sky_uniform = SceneUniform {
                view_proj: (sky_proj * sky_view).to_cols_array_2d(),
                camera_pos: [sky_eye.x, sky_eye.y, sky_eye.z, 1.0],
                fog_color: [
                    sky_cam.fog_color[0],
                    sky_cam.fog_color[1],
                    sky_cam.fog_color[2],
                    if sky_cam.fog_enable { 1.0 } else { 0.0 },
                ],
                fog_params: [sky_cam.fog_start, sky_cam.fog_end, time_secs, LIGHTMAP_SCALE],
            };
            queue.write_buffer(&up.sky_scene_buf, 0, bytemuck::bytes_of(&sky_uniform));

            prepare_translucent_sorted(
                device,
                queue,
                sky_mesh,
                sky_eye,
                0.0,
                &mut self.scratch_order,
                &mut self.scratch_indices,
            );

            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bsp_3d_skybox_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_col),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });

            draw_mesh_set(
                &mut pass,
                &self.opaque_pipeline,
                &self.translucent_pipeline,
                &up.sky_scene_bg,
                &up.materials,
                sky_mesh,
            );
            true
        } else {
            false
        };

        // ── Pass 2: Main World (Opaque + Back-to-Front Sorted Translucent) ───────
        let world_view = Mat4::look_to_rh(eye_pos, forward, Vec3::Z);
        let world_proj =
            Mat4::perspective_rh(fov_y_deg.to_radians(), aspect.max(0.01), 2.0, 48000.0);
        let world_uniform = SceneUniform {
            view_proj: (world_proj * world_view).to_cols_array_2d(),
            camera_pos: [eye_pos.x, eye_pos.y, eye_pos.z, 1.0],
            fog_color: [0.0, 0.0, 0.0, 0.0],
            fog_params: [1000.0, 48000.0, time_secs, LIGHTMAP_SCALE],
        };
        queue.write_buffer(&up.world_scene_buf, 0, bytemuck::bytes_of(&world_uniform));

        prepare_translucent_sorted(
            device,
            queue,
            &mut up.world,
            eye_pos,
            kitsune_alpha,
            &mut self.scratch_order,
            &mut self.scratch_indices,
        );

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bsp_world_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if drew_skybox {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(clear_col)
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });

        draw_mesh_set(
            &mut pass,
            &self.opaque_pipeline,
            &self.translucent_pipeline,
            &up.world_scene_bg,
            &up.materials,
            &up.world,
        );
    }
}

fn upload_mesh_set(
    device: &wgpu::Device,
    label: &str,
    vertices: &[BspVertex],
    opaque_indices: &[u32],
    opaque_batches: &[BspDrawBatch],
    translucent_faces: &[BspTranslucentFace],
) -> GpuMeshSet {
    let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(&format!("{label}_vb")),
        contents: bytemuck::cast_slice(vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let opaque_ib = if !opaque_indices.is_empty() {
        Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(&format!("{label}_opaque_ib")),
                contents: bytemuck::cast_slice(opaque_indices),
                usage: wgpu::BufferUsages::INDEX,
            }),
        )
    } else {
        None
    };

    let max_trans_indices: usize = translucent_faces.iter().map(|f| f.indices.len()).sum();
    let translucent_ib = if max_trans_indices > 0 {
        Some(device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(&format!("{label}_translucent_ib")),
            size: (max_trans_indices * std::mem::size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }))
    } else {
        None
    };

    GpuMeshSet {
        vb,
        opaque_ib,
        opaque_batches: opaque_batches.to_vec(),
        translucent_faces: translucent_faces.to_vec(),
        translucent_ib,
        translucent_ib_capacity: max_trans_indices,
        sorted_runs: Vec::new(),
    }
}

fn prepare_translucent_sorted(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mesh: &mut GpuMeshSet,
    eye_pos: Vec3,
    kitsune_alpha: f32,
    scratch_order: &mut Vec<(usize, f32)>,
    scratch_indices: &mut Vec<u32>,
) {
    mesh.sorted_runs.clear();
    if mesh.translucent_faces.is_empty() {
        return;
    }

    scratch_order.clear();
    for (idx, face) in mesh.translucent_faces.iter().enumerate() {
        let eff_alpha = if face.entity_group.as_deref() == Some("kitsune") {
            kitsune_alpha
        } else {
            face.base_alpha
        };
        if eff_alpha <= 0.001 {
            continue;
        }
        let d2 = (face.center - eye_pos).length_squared();
        scratch_order.push((idx, d2));
    }

    // Back-to-front sort (farthest face first) for exact layered glass rendering!
    scratch_order.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));

    scratch_indices.clear();
    for &(face_idx, _) in scratch_order.iter() {
        let face = &mesh.translucent_faces[face_idx];
        let use_kitsune = face.entity_group.as_deref() == Some("kitsune");
        let first_index = scratch_indices.len() as u32;
        scratch_indices.extend_from_slice(&face.indices);
        let count = face.indices.len() as u32;

        if let Some(last) = mesh.sorted_runs.last_mut() {
            if last.material_idx == face.material_idx && last.use_kitsune_group == use_kitsune {
                last.index_count += count;
                continue;
            }
        }
        mesh.sorted_runs.push(TranslucentRun {
            material_idx: face.material_idx,
            use_kitsune_group: use_kitsune,
            first_index,
            index_count: count,
        });
    }

    if scratch_indices.is_empty() {
        return;
    }

    if scratch_indices.len() > mesh.translucent_ib_capacity {
        mesh.translucent_ib = Some(device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("bsp_translucent_ib_resized"),
            contents: bytemuck::cast_slice(scratch_indices),
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        }));
        mesh.translucent_ib_capacity = scratch_indices.len();
    } else if let Some(ib) = &mesh.translucent_ib {
        queue.write_buffer(ib, 0, bytemuck::cast_slice(scratch_indices));
    }
}

fn draw_mesh_set<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    opaque_pipeline: &'a wgpu::RenderPipeline,
    translucent_pipeline: &'a wgpu::RenderPipeline,
    scene_bg: &'a wgpu::BindGroup,
    materials: &'a [GpuMaterial],
    mesh: &'a GpuMeshSet,
) {
    pass.set_vertex_buffer(0, mesh.vb.slice(..));

    // Opaque pass
    if let Some(opaque_ib) = &mesh.opaque_ib {
        pass.set_pipeline(opaque_pipeline);
        pass.set_bind_group(0, scene_bg, &[]);
        pass.set_index_buffer(opaque_ib.slice(..), wgpu::IndexFormat::Uint32);
        for batch in &mesh.opaque_batches {
            if batch.index_count == 0 {
                continue;
            }
            if let Some(gm) = materials.get(batch.material_idx) {
                pass.set_bind_group(1, &gm.bind_group, &[]);
                pass.draw_indexed(batch.first_index..batch.first_index + batch.index_count, 0, 0..1);
            }
        }
    }

    // Translucent pass (back-to-front sorted)
    if let Some(trans_ib) = &mesh.translucent_ib {
        if !mesh.sorted_runs.is_empty() {
            pass.set_pipeline(translucent_pipeline);
            pass.set_bind_group(0, scene_bg, &[]);
            pass.set_index_buffer(trans_ib.slice(..), wgpu::IndexFormat::Uint32);
            for run in &mesh.sorted_runs {
                if let Some(gm) = materials.get(run.material_idx) {
                    let bg = if run.use_kitsune_group {
                        gm.kitsune_bind_group.as_ref().unwrap_or(&gm.bind_group)
                    } else {
                        &gm.bind_group
                    };
                    pass.set_bind_group(1, bg, &[]);
                    pass.draw_indexed(run.first_index..run.first_index + run.index_count, 0, 0..1);
                }
            }
        }
    }
}

/// Uploads an RGBA8 texture with a full box-filtered mipmap chain so high-contrast 1024x1024
/// neon grid textures filter crisply at grazing surf angles without shimmering.
fn create_mipmapped_texture_view(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    tex: &BspTextureData,
) -> wgpu::TextureView {
    let mips = generate_mip_chain(tex.width, tex.height, &tex.rgba, tex.srgb);
    let mip_level_count = mips.len() as u32;
    let format = if tex.srgb {
        wgpu::TextureFormat::Rgba8UnormSrgb
    } else {
        wgpu::TextureFormat::Rgba8Unorm
    };

    let gpu_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: tex.width.max(1),
            height: tex.height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });

    for (level, (mw, mh, data)) in mips.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &gpu_tex,
                mip_level: level as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(mw * 4),
                rows_per_image: Some(*mh),
            },
            wgpu::Extent3d {
                width: *mw,
                height: *mh,
                depth_or_array_layers: 1,
            },
        );
    }

    gpu_tex.create_view(&wgpu::TextureViewDescriptor::default())
}

fn generate_mip_chain(
    width: u32,
    height: u32,
    base_rgba: &[u8],
    srgb: bool,
) -> Vec<(u32, u32, Vec<u8>)> {
    let mut chain = vec![(width.max(1), height.max(1), base_rgba.to_vec())];
    let mut cw = width.max(1);
    let mut ch = height.max(1);

    while cw > 1 || ch > 1 {
        let nw = (cw / 2).max(1);
        let nh = (ch / 2).max(1);
        let prev = &chain.last().unwrap().2;
        let mut next = vec![0u8; (nw * nh * 4) as usize];

        for y in 0..nh {
            let sy0 = (y * 2).min(ch - 1);
            let sy1 = (y * 2 + 1).min(ch - 1);
            for x in 0..nw {
                let sx0 = (x * 2).min(cw - 1);
                let sx1 = (x * 2 + 1).min(cw - 1);

                let idx = |sx: u32, sy: u32| ((sy * cw + sx) * 4) as usize;
                let p = [
                    &prev[idx(sx0, sy0)..idx(sx0, sy0) + 4],
                    &prev[idx(sx1, sy0)..idx(sx1, sy0) + 4],
                    &prev[idx(sx0, sy1)..idx(sx0, sy1) + 4],
                    &prev[idx(sx1, sy1)..idx(sx1, sy1) + 4],
                ];

                let dst = ((y * nw + x) * 4) as usize;
                if srgb {
                    for ch_i in 0..3 {
                        let sum: f32 = p
                            .iter()
                            .map(|px| (px[ch_i] as f32 / 255.0).powf(2.2))
                            .sum();
                        let lin = (sum * 0.25).clamp(0.0, 1.0);
                        next[dst + ch_i] = (lin.powf(1.0 / 2.2) * 255.0).round().clamp(0.0, 255.0) as u8;
                    }
                    let a_sum: u32 = p.iter().map(|px| px[3] as u32).sum();
                    next[dst + 3] = ((a_sum + 2) / 4) as u8;
                } else {
                    for ch_i in 0..4 {
                        let sum: u32 = p.iter().map(|px| px[ch_i] as u32).sum();
                        next[dst + ch_i] = ((sum + 2) / 4) as u8;
                    }
                }
            }
        }

        chain.push((nw, nh, next));
        cw = nw;
        ch = nh;
    }

    chain
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::load_level;
    use rune::render::{write_png, Gpu, Offscreen};
    use std::path::Path;

    #[test]
    #[ignore = "requires a GPU adapter"]
    fn render_kitsune_previews() {
        let out_dir =
            std::env::var("KITSUNE_PREVIEW_DIR").unwrap_or_else(|_| "/tmp".to_string());
        let level = load_level(Path::new("levels/surf_kitsune.bsp"))
            .expect("surf_kitsune.bsp should load");
        let bsp_scene = level.bsp_scene.as_ref().expect("BspScene missing");

        let gpu = Gpu::headless();
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let (w, h) = (1280u32, 720u32);
        let depth = super::super::create_depth_view(&gpu.device, w, h);
        let mut bsp_ren = BspRenderer::new(&gpu.device, &gpu.queue, format);
        bsp_ren.upload(&gpu.device, &gpu.queue, bsp_scene);

        let views: &[(&str, Vec3, f32, f32, f32)] = &[
            ("kitsune_spawn", Vec3::new(0.0, -1240.0, 161.0), 90.0, 2.0, 0.0),
            ("kitsune_rainbow", Vec3::new(0.0, -1964.0, 460.0), 90.0, 8.0, 0.0),
            ("kitsune_stage1_red", Vec3::new(-15360.0, -14900.0, 885.0), 90.0, 18.0, 0.0),
            ("kitsune_stage1_ramp_closeup", Vec3::new(-15220.0, -13800.0, 360.0), 100.0, 14.0, 0.0),
            ("kitsune_stage2_orange", Vec3::new(-13312.0, -14900.0, -380.0), 90.0, 16.0, 0.0),
            ("kitsune_stage4_green", Vec3::new(-8192.0, -14850.0, -2860.0), 90.0, 15.0, 0.0),
            ("kitsune_stage6_blue", Vec3::new(-2048.0, -14850.0, -7820.0), 90.0, 18.0, 0.0),
            ("kitsune_stage9_white", Vec3::new(-15104.0, 14800.0, 10860.0), -90.0, 20.0, 0.0),
            ("kitsune_stage1_secret", Vec3::new(-15360.0, -14900.0, 885.0), 90.0, 18.0, 75.0 / 255.0),
        ];

        for &(name, eye, yaw, pitch, kitsune_alpha) in views {
            let target = Offscreen::with_format(&gpu.device, w, h, format);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            bsp_ren.render(
                &gpu.device,
                &gpu.queue,
                &mut encoder,
                &target.view,
                &depth,
                eye,
                yaw,
                pitch,
                90.0,
                w as f32 / h as f32,
                1.25,
                kitsune_alpha,
            );
            target.copy(&mut encoder);
            gpu.queue.submit([encoder.finish()]);
            let rgba = target.read(&gpu.device);
            let non_black = rgba
                .chunks_exact(4)
                .filter(|p| p[0] > 5 || p[1] > 5 || p[2] > 5)
                .count();
            assert!(
                non_black > 5000,
                "{name} rendered mostly black ({non_black} non-black pixels)"
            );
            let out_path = Path::new(&out_dir).join(format!("{name}.png"));
            write_png(&out_path, w, h, &rgba).expect("write_png failed");
            println!("Rendered {} ({non_black} lit pixels)", out_path.display());
        }
    }
}
