use super::DEPTH_FORMAT;
use crate::knife::mdl::{self, BONES, LAYERS, TEXTURE_SIZE, Vertex};
use glam::{Mat4, Vec3};
use rune::wgpu::{self, util::DeviceExt};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Pose {
    view_proj: Mat4,
    bones: [Mat4; BONES],
}

pub(super) struct Viewmodel {
    pipeline: wgpu::RenderPipeline,
    bindings: wgpu::BindGroup,
    pose: wgpu::Buffer,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
}

impl Viewmodel {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let (vertices, indices) = mdl::mesh();
        let index_count = indices.len() as u32;
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("viewmodel vertices"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("viewmodel indices"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let pose = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewmodel pose"),
            size: size_of::<Pose>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let skins = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("viewmodel skins"),
                size: wgpu::Extent3d {
                    width: TEXTURE_SIZE as u32,
                    height: TEXTURE_SIZE as u32,
                    depth_or_array_layers: LAYERS as u32,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            Default::default(),
            &mdl::textures(),
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let pipeline = Self::pipeline(device, format, &super::Shader::Viewmodel.initial());
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewmodel bindings"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: pose.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &skins.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        Self {
            pipeline,
            bindings,
            pose,
            vertices,
            indices,
            index_count,
        }
    }

    fn pipeline(device: &wgpu::Device, format: wgpu::TextureFormat, source: &str) -> wgpu::RenderPipeline {
        // Explicit layouts keep existing bindings compatible across pipeline swaps.
        let bindings = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewmodel layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(size_of::<Pose>() as u64),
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
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewmodel pipeline layout"),
            bind_group_layouts: &[Some(&bindings)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewmodel shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewmodel"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Uint32, 4 => Uint32
                    ],
                })],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    #[cfg(feature = "hot-reload")]
    pub(super) fn reload(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat, source: &str) -> Result<(), wgpu::Error> {
        self.pipeline = super::validated(device, || Self::pipeline(device, format, source))?;
        Ok(())
    }

    pub fn update(&self, queue: &wgpu::Queue, aspect: f32, bones: [Mat4; BONES]) {
        // Match the pack’s camera framing independently of the world FOV.
        let view = Mat4::look_to_rh(Vec3::new(-2.0, 0.0, 1.65), Vec3::X, Vec3::Z);
        let proj = Mat4::perspective_rh(73.74_f32.to_radians(), aspect, 0.1, 64.0);
        let pose = Pose {
            view_proj: proj * view,
            bones,
        };
        queue.write_buffer(&self.pose, 0, bytemuck::bytes_of(&pose));
    }

    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
    ) {
        // Keep the world color but start a new depth range so nearby ramps can't clip the hands.
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("viewmodel"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint16);
        pass.draw_indexed(0..self.index_count, 0, 0..1);
    }
}

#[test]
#[ignore = "requires a GPU adapter"]
fn render_knife_poses() {
    use rune::render::{Gpu, Offscreen, write_png};

    let gpu = Gpu::headless();
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let (w, h) = (1280, 720);
    let depth = super::create_depth_view(&gpu.device, w, h);
    let viewmodel = Viewmodel::new(&gpu.device, &gpu.queue, format);
    for (name, frame) in [
        ("idle", 0.0),
        ("draw", 13.0),
        ("inspect_1", 45.0),
        ("inspect_2", 54.0),
        ("inspect_3", 60.0),
        ("slash1", 6.0),
        ("stab", 12.0),
    ] {
        let target = Offscreen::with_format(&gpu.device, w, h, format);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let pose = mdl::Clip::load(name).pose(frame);
        viewmodel.update(&gpu.queue, w as f32 / h as f32, pose);
        viewmodel.draw(&mut encoder, &target.view, &depth);
        target.copy(&mut encoder);
        gpu.queue.submit([encoder.finish()]);
        let rgba = target.read(&gpu.device);
        let visible = rgba.chunks_exact(4).filter(|p| p[3] != 0).count();
        assert!(visible > 1000, "{name} missing");
        if let Ok(dir) = std::env::var("RUNE_PREVIEW_DIR") {
            write_png(
                &std::path::Path::new(&dir).join(format!("knife_{name}.png")),
                w,
                h,
                &rgba,
            )
            .unwrap();
        }
    }
}
