use super::DEPTH_FORMAT;
use crate::level::bsp::{
    BspDrawBatch, BspMaterial, BspScene, BspTextureData, BspTranslucentFace, BspVertex,
    BspVisData, SkyCamera, WorldFog,
};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use rune::wgpu::{self, util::DeviceExt};
use std::collections::HashMap;

/// Source Engine overbright multiplier for linear VRAD lightmaps.
const LIGHTMAP_SCALE: f32 = 2.0;

/// Per-frame dynamic render state for interactive entities (`func_brush`, `func_wall_toggle`, etc.).
#[derive(Debug, Clone, Copy)]
pub struct EntityRenderState {
    pub visible: bool,
    pub alpha: f32,
}

/// A colored 3D box rendered when the in-game Zone Editor is active.
#[derive(Debug, Clone, Copy)]
pub struct ZoneOverlayBox {
    pub min: Vec3,
    pub max: Vec3,
    pub color: [f32; 4],
}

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
    alpha_test_ref: f32,
    _pad: f32,
    color_tint: [f32; 4],
}

struct GpuMaterial {
    bind_group: wgpu::BindGroup,
    no_cull: bool,
    additive: bool,
    base_uniform: MaterialUniform,
    /// Dynamic per-entity alpha bind groups (`entity_id -> (uniform_buf, bind_group, last_alpha)`).
    entity_overrides: HashMap<u32, (wgpu::Buffer, wgpu::BindGroup, f32)>,
}

struct GpuMeshSet {
    vb: wgpu::Buffer,
    sky_mask_ib: Option<wgpu::Buffer>,
    sky_mask_batches: Vec<BspDrawBatch>,
    opaque_ib: Option<wgpu::Buffer>,
    opaque_batches: Vec<BspDrawBatch>,
    translucent_faces: Vec<BspTranslucentFace>,
    translucent_ib: Option<wgpu::Buffer>,
    translucent_ib_capacity: usize,
    sorted_runs: Vec<TranslucentRun>,
}

struct TranslucentRun {
    material_idx: usize,
    entity_id: Option<u32>,
    first_index: u32,
    index_count: u32,
}

struct GpuSkybox2D {
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    face_bgs: [wgpu::BindGroup; 6],
    scene_buf: wgpu::Buffer,
    scene_bg: wgpu::BindGroup,
}

struct UploadedBsp {
    sky_clear_color: [f32; 3],
    skybox_2d: Option<GpuSkybox2D>,
    sky_camera: Option<SkyCamera>,
    world_fog: Option<WorldFog>,
    vis: Option<BspVisData>,
    world_scene_buf: wgpu::Buffer,
    world_scene_bg: wgpu::BindGroup,
    sky_scene_buf: wgpu::Buffer,
    sky_scene_bg: wgpu::BindGroup,
    materials: Vec<GpuMaterial>,
    world: GpuMeshSet,
    sky: Option<GpuMeshSet>,
}

pub(super) struct BspRenderer {
    sky2d_pipeline: wgpu::RenderPipeline,
    sky_mask_pipeline: wgpu::RenderPipeline,
    opaque_pipeline: wgpu::RenderPipeline,
    opaque_nocull_pipeline: wgpu::RenderPipeline,
    translucent_pipeline: wgpu::RenderPipeline,
    additive_pipeline: wgpu::RenderPipeline,
    zone_overlay_pipeline: wgpu::RenderPipeline,
    scene_bgl: wgpu::BindGroupLayout,
    material_bgl: wgpu::BindGroupLayout,
    lightmap_sampler: wgpu::Sampler,
    material_sampler: wgpu::Sampler,
    dummy_white_view: wgpu::TextureView,
    dummy_detail_view: wgpu::TextureView,
    dummy_normal_view: wgpu::TextureView,
    uploaded: Option<UploadedBsp>,
    scratch_order: Vec<(usize, f32)>,
    scratch_indices: Vec<u32>,
    overlay_vb: Option<wgpu::Buffer>,
    overlay_vb_cap: usize,
}

struct BspPipelines {
    sky2d: wgpu::RenderPipeline,
    sky_mask: wgpu::RenderPipeline,
    opaque: wgpu::RenderPipeline,
    opaque_nocull: wgpu::RenderPipeline,
    translucent: wgpu::RenderPipeline,
    additive: wgpu::RenderPipeline,
    zone_overlay: wgpu::RenderPipeline,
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

        let tex_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };

        let material_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bsp_material_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            size_of::<MaterialUniform>() as u64
                        ),
                    },
                    count: None,
                },
                tex_entry(1), // base_tex
                tex_entry(2), // detail_tex
                tex_entry(3), // normal_tex
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex_entry(5), // base_tex2 (WorldVertexTransition)
            ],
        });

        let pipes = Self::pipelines(
            device,
            format,
            &scene_bgl,
            &material_bgl,
            &super::Shader::Bsp.initial(),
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

        let dummy_white_view = create_mipmapped_texture_view(
            device,
            queue,
            "bsp_dummy_white",
            &BspTextureData {
                width: 1,
                height: 1,
                rgba: vec![255, 255, 255, 255],
                srgb: true,
            },
        );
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
            sky2d_pipeline: pipes.sky2d,
            sky_mask_pipeline: pipes.sky_mask,
            opaque_pipeline: pipes.opaque,
            opaque_nocull_pipeline: pipes.opaque_nocull,
            translucent_pipeline: pipes.translucent,
            additive_pipeline: pipes.additive,
            zone_overlay_pipeline: pipes.zone_overlay,
            scene_bgl,
            material_bgl,
            lightmap_sampler,
            material_sampler,
            dummy_white_view,
            dummy_detail_view,
            dummy_normal_view,
            uploaded: None,
            scratch_order: Vec::new(),
            scratch_indices: Vec::new(),
            overlay_vb: None,
            overlay_vb_cap: 0,
        }
    }

    fn pipelines(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        scene_bgl: &wgpu::BindGroupLayout,
        material_bgl: &wgpu::BindGroupLayout,
        source: &str,
    ) -> BspPipelines {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bsp_shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });

        let scene_only_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bsp_scene_only_layout"),
            bind_group_layouts: &[Some(scene_bgl)],
            immediate_size: 0,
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
                5 => Float32x4,
            ],
        };

        let sky2d = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("bsp_sky2d_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_sky2d"),
                buffers: &[Some(vertex_layout.clone())],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_sky2d"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let sky_mask = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("bsp_sky_mask_pipeline"),
            layout: Some(&scene_only_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(vertex_layout.clone())],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 1.0,
                    clamp: 0.0,
                },
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_sky_mask"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::empty(),
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let make_pipeline =
            |label: &str, cull: Option<wgpu::Face>, depth_write: bool, blend: wgpu::BlendState| {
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
                        front_face: wgpu::FrontFace::Ccw,
                        cull_mode: cull,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH_FORMAT,
                        depth_write_enabled: Some(depth_write),
                        depth_compare: Some(if depth_write {
                            wgpu::CompareFunction::Less
                        } else {
                            wgpu::CompareFunction::LessEqual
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
                            blend: Some(blend),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    multiview_mask: None,
                    cache: None,
                })
            };

        let additive_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        };

        let opaque = make_pipeline(
            "bsp_opaque_pipeline",
            Some(wgpu::Face::Back),
            true,
            wgpu::BlendState::REPLACE,
        );
        let opaque_nocull = make_pipeline(
            "bsp_opaque_nocull_pipeline",
            None,
            true,
            wgpu::BlendState::REPLACE,
        );
        let translucent = make_pipeline(
            "bsp_translucent_pipeline",
            None,
            false,
            wgpu::BlendState::ALPHA_BLENDING,
        );
        let additive = make_pipeline("bsp_additive_pipeline", None, false, additive_blend);

        let zone_overlay = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("bsp_zone_overlay_pipeline"),
            layout: Some(&scene_only_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_zone_overlay"),
                buffers: &[Some(vertex_layout)],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_zone_overlay"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        BspPipelines {
            sky2d,
            sky_mask,
            opaque,
            opaque_nocull,
            translucent,
            additive,
            zone_overlay,
        }
    }

    #[cfg(feature = "hot-reload")]
    pub(super) fn reload(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        source: &str,
    ) -> Result<(), wgpu::Error> {
        let pipes = super::validated(device, || {
            Self::pipelines(device, format, &self.scene_bgl, &self.material_bgl, source)
        })?;
        self.sky2d_pipeline = pipes.sky2d;
        self.sky_mask_pipeline = pipes.sky_mask;
        self.opaque_pipeline = pipes.opaque;
        self.opaque_nocull_pipeline = pipes.opaque_nocull;
        self.translucent_pipeline = pipes.translucent;
        self.additive_pipeline = pipes.additive;
        self.zone_overlay_pipeline = pipes.zone_overlay;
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

        // 1b. Upload 6-sided 2D skybox if present
        let skybox_2d = scene.skybox_2d.as_ref().map(|faces| {
            let (s_verts, s_indices) = build_skybox_2d_cube();
            let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("bsp_sky2d_vb"),
                contents: bytemuck::cast_slice(&s_verts),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("bsp_sky2d_ib"),
                contents: bytemuck::cast_slice(&s_indices),
                usage: wgpu::BufferUsages::INDEX,
            });
            let dummy_mat_u = MaterialUniform {
                flags: 0,
                alpha: 1.0,
                detail_scale: 1.0,
                detail_blend_factor: 0.0,
                scroll_rate_uv: [0.0, 0.0],
                alpha_test_ref: 0.5,
                _pad: 0.0,
                color_tint: [1.0, 1.0, 1.0, 1.0],
            };
            let mat_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("bsp_sky2d_mat_u"),
                contents: bytemuck::bytes_of(&dummy_mat_u),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let face_bgs: [wgpu::BindGroup; 6] = std::array::from_fn(|i| {
                let view = create_mipmapped_texture_view(
                    device,
                    queue,
                    &format!("bsp_sky2d_face_{i}"),
                    &faces[i],
                );
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(&format!("bsp_sky2d_bg_{i}")),
                    layout: &self.material_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: mat_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&self.dummy_detail_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(&self.dummy_normal_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::Sampler(&self.lightmap_sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: wgpu::BindingResource::TextureView(&self.dummy_white_view),
                        },
                    ],
                })
            });
            let (scene_buf, scene_bg) = make_scene_bg("bsp_sky2d_scene");
            GpuSkybox2D {
                vb,
                ib,
                face_bgs,
                scene_buf,
                scene_bg,
            }
        });

        // Collect all (material_idx -> set of dynamic entity_ids) used on translucent faces
        let mut mat_dynamic_entities: HashMap<usize, Vec<u32>> = HashMap::new();
        for f in &scene.world_translucent_faces {
            if let Some(eid) = f.entity_id {
                let list = mat_dynamic_entities.entry(f.material_idx).or_default();
                if !list.contains(&eid) {
                    list.push(eid);
                }
            }
        }

        // 2. Upload all materials
        let mut gpu_materials = Vec::with_capacity(scene.materials.len());
        for (mi, mat) in scene.materials.iter().enumerate() {
            let dyn_ids = mat_dynamic_entities
                .get(&mi)
                .map(|v| v.as_slice())
                .unwrap_or(&[]);
            gpu_materials.push(self.upload_material(device, queue, mat, dyn_ids));
        }

        // 3. Upload world & 3D skybox mesh sets
        let world = upload_mesh_set(
            device,
            "bsp_world",
            &scene.world_vertices,
            &scene.world_sky_mask_indices,
            &scene.world_sky_mask_batches,
            &scene.world_opaque_indices,
            &scene.world_opaque_batches,
            &scene.world_translucent_faces,
        );

        let sky = if !scene.sky_vertices.is_empty() && scene.sky_camera.is_some() {
            Some(upload_mesh_set(
                device,
                "bsp_sky",
                &scene.sky_vertices,
                &[],
                &[],
                &scene.sky_opaque_indices,
                &scene.sky_opaque_batches,
                &scene.sky_translucent_faces,
            ))
        } else {
            None
        };

        self.uploaded = Some(UploadedBsp {
            sky_clear_color: scene.sky_clear_color,
            skybox_2d,
            sky_camera: scene.sky_camera,
            world_fog: scene.world_fog,
            vis: scene.vis.clone(),
            world_scene_buf,
            world_scene_bg,
            sky_scene_buf,
            sky_scene_bg,
            materials: gpu_materials,
            world,
            sky,
        });
    }

    fn upload_material(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mat: &BspMaterial,
        dynamic_entity_ids: &[u32],
    ) -> GpuMaterial {
        let base_view = create_mipmapped_texture_view(device, queue, &mat.name, &mat.base_texture);
        let base2_view = mat
            .base_texture2
            .as_ref()
            .map(|t| create_mipmapped_texture_view(device, queue, "bsp_base2", t));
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
        if mat.alpha_test {
            flags |= 16;
        }
        if base2_view.is_some() {
            flags |= 32;
        }
        if mat.self_illum {
            flags |= 64;
        }
        if mat.is_water {
            flags |= 128;
        }

        let base_uniform = MaterialUniform {
            flags,
            alpha: mat.alpha,
            detail_scale: mat.detail_scale,
            detail_blend_factor: mat.detail_blend_factor,
            scroll_rate_uv: mat.scroll_rate_uv,
            alpha_test_ref: mat.alpha_test_ref,
            _pad: 0.0,
            color_tint: [
                mat.color_tint[0],
                mat.color_tint[1],
                mat.color_tint[2],
                1.0,
            ],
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
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(
                            base2_view.as_ref().unwrap_or(&self.dummy_white_view),
                        ),
                    },
                ],
            });
            (buf, bg)
        };

        let (_buf, bind_group) = make_bg(&mat.name, &base_uniform);

        let mut entity_overrides = HashMap::new();
        for &eid in dynamic_entity_ids {
            let (ebuf, ebg) = make_bg(&format!("bsp_ent_{eid}"), &base_uniform);
            entity_overrides.insert(eid, (ebuf, ebg, -1.0));
        }

        GpuMaterial {
            bind_group,
            no_cull: mat.no_cull,
            additive: mat.additive,
            base_uniform,
            entity_overrides,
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
        entity_states: &HashMap<u32, EntityRenderState>,
        zone_overlays: &[ZoneOverlayBox],
    ) {
        let Some(up) = self.uploaded.as_mut() else {
            return;
        };

        // Sync dynamic entity alpha overrides
        for gm in &mut up.materials {
            for (&eid, (buf, _bg, last_alpha)) in &mut gm.entity_overrides {
                let target_alpha = entity_states
                    .get(&eid)
                    .map(|s| if s.visible { s.alpha } else { 0.0 })
                    .unwrap_or(gm.base_uniform.alpha);
                if (*last_alpha - target_alpha).abs() > 1e-4 {
                    let mut u = gm.base_uniform;
                    u.alpha = target_alpha;
                    queue.write_buffer(buf, 0, bytemuck::bytes_of(&u));
                    *last_alpha = target_alpha;
                }
            }
        }

        let (forward, _, _) = crate::physics::angle_vectors(yaw_deg, pitch_deg);
        let clear_col = wgpu::Color {
            r: up.sky_clear_color[0] as f64,
            g: up.sky_clear_color[1] as f64,
            b: up.sky_clear_color[2] as f64,
            a: 1.0,
        };

        let mut drew_bg = false;

        // ── Pass 0: 6-sided 2D Skybox (e.g. sky38 in surf_rookie) ─────────────────
        if let Some(sky2d) = &up.skybox_2d {
            let sky_view = Mat4::look_to_rh(Vec3::ZERO, forward, Vec3::Z);
            let sky_proj = Mat4::perspective_rh(fov_y_deg.to_radians(), aspect.max(0.01), 0.1, 100.0);
            let sky_uniform = SceneUniform {
                view_proj: (sky_proj * sky_view).to_cols_array_2d(),
                camera_pos: [0.0, 0.0, 0.0, 1.0],
                fog_color: [0.0; 4],
                fog_params: [1.0, 100.0, time_secs, 1.0],
            };
            queue.write_buffer(&sky2d.scene_buf, 0, bytemuck::bytes_of(&sky_uniform));

            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bsp_2d_skybox_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_col),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.sky2d_pipeline);
            pass.set_bind_group(0, &sky2d.scene_bg, &[]);
            pass.set_vertex_buffer(0, sky2d.vb.slice(..));
            pass.set_index_buffer(sky2d.ib.slice(..), wgpu::IndexFormat::Uint32);
            for (face_i, bg) in sky2d.face_bgs.iter().enumerate() {
                pass.set_bind_group(1, bg, &[]);
                let start = (face_i * 6) as u32;
                pass.draw_indexed(start..start + 6, 0, 0..1);
            }
            drew_bg = true;
        }

        // ── Pass 1: 3D Skybox (Source `sky_camera`) ───────────────────────────────
        if let (Some(sky_cam), Some(sky_mesh)) = (up.sky_camera, up.sky.as_mut()) {
            let sky_eye = sky_cam.origin + eye_pos / sky_cam.scale;
            let sky_view = Mat4::look_to_rh(sky_eye, forward, Vec3::Z);
            let sky_proj =
                Mat4::perspective_rh(fov_y_deg.to_radians(), aspect.max(0.01), 1.0, 20000.0);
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
                entity_states,
                None,
                None,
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
                        load: if drew_bg {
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
                &self.sky_mask_pipeline,
                &self.opaque_pipeline,
                &self.opaque_nocull_pipeline,
                &self.translucent_pipeline,
                &self.additive_pipeline,
                &up.sky_scene_bg,
                &up.materials,
                sky_mesh,
                None,
                None,
                entity_states,
            );
            drew_bg = true;
        }

        // ── Pass 2: Main World (PVS-culled Sky Mask + Opaque + Back-to-Front Translucent) ──
        let world_view = Mat4::look_to_rh(eye_pos, forward, Vec3::Z);
        let world_proj =
            Mat4::perspective_rh(fov_y_deg.to_radians(), aspect.max(0.01), 2.0, 48000.0);
        let (fog_color, fog_start, fog_end) = match up.world_fog {
            Some(wf) if wf.enable => (
                [wf.color[0], wf.color[1], wf.color[2], wf.max_density],
                wf.start,
                wf.end,
            ),
            _ => ([0.0, 0.0, 0.0, 0.0], 1000.0, 48000.0),
        };
        let world_uniform = SceneUniform {
            view_proj: (world_proj * world_view).to_cols_array_2d(),
            camera_pos: [eye_pos.x, eye_pos.y, eye_pos.z, 1.0],
            fog_color,
            fog_params: [fog_start, fog_end, time_secs, LIGHTMAP_SCALE],
        };
        queue.write_buffer(&up.world_scene_buf, 0, bytemuck::bytes_of(&world_uniform));

        let cam_cluster = up.vis.as_ref().and_then(|v| v.cluster_at(eye_pos));

        prepare_translucent_sorted(
            device,
            queue,
            &mut up.world,
            eye_pos,
            entity_states,
            up.vis.as_ref(),
            cam_cluster,
            &mut self.scratch_order,
            &mut self.scratch_indices,
        );

        // Prepare zone editor overlay vertices if any
        let overlay_verts = if !zone_overlays.is_empty() {
            let v = build_zone_overlay_vertices(zone_overlays);
            if v.len() > self.overlay_vb_cap {
                self.overlay_vb = Some(device.create_buffer_init(
                    &wgpu::util::BufferInitDescriptor {
                        label: Some("zone_overlay_vb"),
                        contents: bytemuck::cast_slice(&v),
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    },
                ));
                self.overlay_vb_cap = v.len();
            } else if let Some(vb) = &self.overlay_vb {
                queue.write_buffer(vb, 0, bytemuck::cast_slice(&v));
            }
            v.len() as u32
        } else {
            0
        };

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bsp_world_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if drew_bg {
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
            &self.sky_mask_pipeline,
            &self.opaque_pipeline,
            &self.opaque_nocull_pipeline,
            &self.translucent_pipeline,
            &self.additive_pipeline,
            &up.world_scene_bg,
            &up.materials,
            &up.world,
            up.vis.as_ref(),
            cam_cluster,
            entity_states,
        );

        if overlay_verts > 0 {
            if let Some(ov_vb) = &self.overlay_vb {
                pass.set_pipeline(&self.zone_overlay_pipeline);
                pass.set_bind_group(0, &up.world_scene_bg, &[]);
                pass.set_vertex_buffer(0, ov_vb.slice(..));
                pass.draw(0..overlay_verts, 0..1);
            }
        }
    }
}

/// Builds a unit cube matching Source Engine's 6-face skybox convention (`[bk, dn, ft, lf, rt, up]`).
fn build_skybox_2d_cube() -> (Vec<BspVertex>, Vec<u32>) {
    let s = 10.0_f32;
    let mk = |p: [f32; 3], uv: [f32; 2]| BspVertex {
        position: p,
        normal: [0.0, 0.0, 1.0],
        tangent: [1.0, 0.0, 0.0, 1.0],
        uv,
        lm_uv: [0.0, 0.0],
        color_blend: [1.0, 1.0, 1.0, 0.0],
    };

    // Source world axes: +X = forward/east, +Y = left/north, +Z = up
    // Skybox faces order: 0=bk (-X), 1=dn (-Z), 2=ft (+X), 3=lf (+Y), 4=rt (-Y), 5=up (+Z)
    let faces: [([f32; 3], [f32; 3], [f32; 3], [f32; 3]); 6] = [
        // 0: bk (-X wall, looking toward -X: left is -Y, right is +Y, top is +Z)
        ([-s, -s, s], [-s, s, s], [-s, s, -s], [-s, -s, -s]),
        // 1: dn (-Z floor)
        ([-s, s, -s], [s, s, -s], [s, -s, -s], [-s, -s, -s]),
        // 2: ft (+X wall, looking toward +X: left is +Y, right is -Y, top is +Z)
        ([s, s, s], [s, -s, s], [s, -s, -s], [s, s, -s]),
        // 3: lf (+Y wall, looking toward +Y: left is -X, right is +X, top is +Z)
        ([-s, s, s], [s, s, s], [s, s, -s], [-s, s, -s]),
        // 4: rt (-Y wall, looking toward -Y: left is +X, right is -X, top is +Z)
        ([s, -s, s], [-s, -s, s], [-s, -s, -s], [s, -s, -s]),
        // 5: up (+Z ceiling)
        ([s, s, s], [-s, s, s], [-s, -s, s], [s, -s, s]),
    ];

    let mut verts = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (i, (tl, tr, br, bl)) in faces.into_iter().enumerate() {
        let base = (i * 4) as u32;
        verts.push(mk(tl, [0.0, 0.0]));
        verts.push(mk(tr, [1.0, 0.0]));
        verts.push(mk(br, [1.0, 1.0]));
        verts.push(mk(bl, [0.0, 1.0]));
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (verts, indices)
}

fn build_zone_overlay_vertices(boxes: &[ZoneOverlayBox]) -> Vec<BspVertex> {
    let mut out = Vec::with_capacity(boxes.len() * 36);
    let mk = |p: Vec3, c: [f32; 4]| BspVertex {
        position: p.to_array(),
        normal: [0.0, 0.0, 1.0],
        tangent: [1.0, 0.0, 0.0, 1.0],
        uv: [0.0, 0.0],
        lm_uv: [0.0, 0.0],
        color_blend: c,
    };
    for b in boxes {
        let lo = b.min.min(b.max);
        let hi = b.min.max(b.max);
        let c = [
            Vec3::new(lo.x, lo.y, lo.z),
            Vec3::new(hi.x, lo.y, lo.z),
            Vec3::new(hi.x, hi.y, lo.z),
            Vec3::new(lo.x, hi.y, lo.z),
            Vec3::new(lo.x, lo.y, hi.z),
            Vec3::new(hi.x, lo.y, hi.z),
            Vec3::new(hi.x, hi.y, hi.z),
            Vec3::new(lo.x, hi.y, hi.z),
        ];
        let quads = [
            [0, 1, 2, 3], // bottom
            [4, 5, 6, 7], // top
            [0, 1, 5, 4], // -Y
            [2, 3, 7, 6], // +Y
            [0, 3, 7, 4], // -X
            [1, 2, 6, 5], // +X
        ];
        for [i0, i1, i2, i3] in quads {
            out.push(mk(c[i0], b.color));
            out.push(mk(c[i1], b.color));
            out.push(mk(c[i2], b.color));
            out.push(mk(c[i0], b.color));
            out.push(mk(c[i2], b.color));
            out.push(mk(c[i3], b.color));
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn upload_mesh_set(
    device: &wgpu::Device,
    label: &str,
    vertices: &[BspVertex],
    sky_mask_indices: &[u32],
    sky_mask_batches: &[BspDrawBatch],
    opaque_indices: &[u32],
    opaque_batches: &[BspDrawBatch],
    translucent_faces: &[BspTranslucentFace],
) -> GpuMeshSet {
    let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(&format!("{label}_vb")),
        contents: bytemuck::cast_slice(vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let sky_mask_ib = if !sky_mask_indices.is_empty() {
        Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(&format!("{label}_sky_mask_ib")),
                contents: bytemuck::cast_slice(sky_mask_indices),
                usage: wgpu::BufferUsages::INDEX,
            }),
        )
    } else {
        None
    };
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
        sky_mask_ib,
        sky_mask_batches: sky_mask_batches.to_vec(),
        opaque_ib,
        opaque_batches: opaque_batches.to_vec(),
        translucent_faces: translucent_faces.to_vec(),
        translucent_ib,
        translucent_ib_capacity: max_trans_indices,
        sorted_runs: Vec::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare_translucent_sorted(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mesh: &mut GpuMeshSet,
    eye_pos: Vec3,
    entity_states: &HashMap<u32, EntityRenderState>,
    vis: Option<&BspVisData>,
    cam_cluster: Option<usize>,
    scratch_order: &mut Vec<(usize, f32)>,
    scratch_indices: &mut Vec<u32>,
) {
    mesh.sorted_runs.clear();
    if mesh.translucent_faces.is_empty() {
        return;
    }

    scratch_order.clear();
    for (idx, face) in mesh.translucent_faces.iter().enumerate() {
        if let Some(v) = vis {
            if !v.is_any_cluster_visible(cam_cluster, &face.clusters) {
                continue;
            }
        }
        let eff_alpha = if let Some(eid) = face.entity_id {
            entity_states
                .get(&eid)
                .map(|s| if s.visible { s.alpha } else { 0.0 })
                .unwrap_or(face.base_alpha)
        } else {
            face.base_alpha
        };
        if eff_alpha <= 0.001 {
            continue;
        }
        let d2 = (face.center - eye_pos).length_squared();
        scratch_order.push((idx, d2));
    }

    scratch_order.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));

    scratch_indices.clear();
    for &(face_idx, _) in scratch_order.iter() {
        let face = &mesh.translucent_faces[face_idx];
        let first_index = scratch_indices.len() as u32;
        scratch_indices.extend_from_slice(&face.indices);
        let count = face.indices.len() as u32;

        if let Some(last) = mesh.sorted_runs.last_mut() {
            if last.material_idx == face.material_idx && last.entity_id == face.entity_id {
                last.index_count += count;
                continue;
            }
        }
        mesh.sorted_runs.push(TranslucentRun {
            material_idx: face.material_idx,
            entity_id: face.entity_id,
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

#[allow(clippy::too_many_arguments)]
fn draw_mesh_set<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    sky_mask_pipeline: &'a wgpu::RenderPipeline,
    opaque_pipeline: &'a wgpu::RenderPipeline,
    opaque_nocull_pipeline: &'a wgpu::RenderPipeline,
    translucent_pipeline: &'a wgpu::RenderPipeline,
    additive_pipeline: &'a wgpu::RenderPipeline,
    scene_bg: &'a wgpu::BindGroup,
    materials: &'a [GpuMaterial],
    mesh: &'a GpuMeshSet,
    vis: Option<&BspVisData>,
    cam_cluster: Option<usize>,
    entity_states: &HashMap<u32, EntityRenderState>,
) {
    pass.set_vertex_buffer(0, mesh.vb.slice(..));

    // Sky depth-mask pass
    if let Some(sky_mask_ib) = &mesh.sky_mask_ib {
        if !mesh.sky_mask_batches.is_empty() {
            pass.set_pipeline(sky_mask_pipeline);
            pass.set_bind_group(0, scene_bg, &[]);
            pass.set_index_buffer(sky_mask_ib.slice(..), wgpu::IndexFormat::Uint32);
            for batch in &mesh.sky_mask_batches {
                if batch.index_count == 0 {
                    continue;
                }
                if let Some(v) = vis {
                    if !v.is_any_cluster_visible(cam_cluster, &batch.clusters) {
                        continue;
                    }
                }
                pass.draw_indexed(
                    batch.first_index..batch.first_index + batch.index_count,
                    0,
                    0..1,
                );
            }
        }
    }

    // Opaque pass (culled & double-sided/$alphatest)
    if let Some(opaque_ib) = &mesh.opaque_ib {
        pass.set_index_buffer(opaque_ib.slice(..), wgpu::IndexFormat::Uint32);
        let mut cur_nocull: Option<bool> = None;
        let mut last_mat: Option<usize> = None;
        for batch in &mesh.opaque_batches {
            if batch.index_count == 0 {
                continue;
            }
            if let Some(eid) = batch.entity_id {
                if entity_states.get(&eid).is_some_and(|s| !s.visible) {
                    continue;
                }
            }
            if let Some(v) = vis {
                if !v.is_any_cluster_visible(cam_cluster, &batch.clusters) {
                    continue;
                }
            }
            if let Some(gm) = materials.get(batch.material_idx) {
                if cur_nocull != Some(gm.no_cull) {
                    pass.set_pipeline(if gm.no_cull {
                        opaque_nocull_pipeline
                    } else {
                        opaque_pipeline
                    });
                    pass.set_bind_group(0, scene_bg, &[]);
                    cur_nocull = Some(gm.no_cull);
                }
                if last_mat != Some(batch.material_idx) {
                    pass.set_bind_group(1, &gm.bind_group, &[]);
                    last_mat = Some(batch.material_idx);
                }
                pass.draw_indexed(
                    batch.first_index..batch.first_index + batch.index_count,
                    0,
                    0..1,
                );
            }
        }
    }

    // Translucent pass (back-to-front sorted, supports alpha & additive blending)
    if let Some(trans_ib) = &mesh.translucent_ib {
        if !mesh.sorted_runs.is_empty() {
            pass.set_index_buffer(trans_ib.slice(..), wgpu::IndexFormat::Uint32);
            let mut cur_add: Option<bool> = None;
            for run in &mesh.sorted_runs {
                if let Some(gm) = materials.get(run.material_idx) {
                    if cur_add != Some(gm.additive) {
                        pass.set_pipeline(if gm.additive {
                            additive_pipeline
                        } else {
                            translucent_pipeline
                        });
                        pass.set_bind_group(0, scene_bg, &[]);
                        cur_add = Some(gm.additive);
                    }
                    let bg = run
                        .entity_id
                        .and_then(|eid| gm.entity_overrides.get(&eid).map(|(_, b, _)| b))
                        .unwrap_or(&gm.bind_group);
                    pass.set_bind_group(1, bg, &[]);
                    pass.draw_indexed(run.first_index..run.first_index + run.index_count, 0, 0..1);
                }
            }
        }
    }
}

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
                        next[dst + ch_i] =
                            (lin.powf(1.0 / 2.2) * 255.0).round().clamp(0.0, 255.0) as u8;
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
