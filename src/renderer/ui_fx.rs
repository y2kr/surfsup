//! GPU effect & real-time lighting compositor for SurfSup's Rune UI themes.
//!
//! Bridges:
//! - `rune_fx::FxRenderer` at `El::effect(...)` slots (`draw_with_backdrop` / `draw_over_with_backdrop`)
//! - `rune_light::LightRenderer` for the cursor-tracked `StudioLight` theme

use crate::ui::fx_tags::{FX_COLORS, fx, lit};
use crate::ui::{UiState, theme::ThemePalette};
use rune::compose::is_glyph;
use rune::render::{
    EffectPhase, EffectSite, Instance, KIND_EFFECT, KIND_LAYER, KIND_LAYER_END, KIND_RECT,
};
use rune::wgpu;
use rune_fx::{
    AuroraParams, DitherParams, DitherPattern, ElectricParams, ElectricStyle, FillAnchor,
    FillInput, FlutedGlassParams, Fx, FxFrame, FxLayer, FxOptions, FxRenderer, FxSlot, GlowParams,
    GlowStyle, GradientKind, GrainGradientParams, GrainParams, HalftoneParams, LensParams,
    LiquidMetalParams, MeshGradientParams, MetaballParams, PlasticParams, PulseParams, PulseStyle,
    Rgb, Shape, ShimmerParams, Stops, SwirlParams, VoronoiParams, WaveParams, rgb,
};
use rune_light::{Gi, Light, LightRenderer, Prim, Scene as LightScene, Settings, TextPolicy};

const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[inline]
fn fx_color(idx: f32) -> Rgb {
    let i = (idx.max(0.0) as usize).min(FX_COLORS.len() - 1);
    rgb(FX_COLORS[i])
}

fn build_fx_layer(
    kind: u32,
    d: [f32; 4],
    shape: Shape,
    opacity: f32,
    t: f32,
    palette: &ThemePalette,
) -> Option<FxLayer> {
    let linear = |c: rune::Color| Rgb([c.r, c.g, c.b]);
    let fx_item = match kind {
        fx::LIQUID_METAL => {
            let mut p = match d[0] as u32 {
                1 => LiquidMetalParams::gold(),
                2 => LiquidMetalParams::rose(),
                3 => LiquidMetalParams::gunmetal(),
                4 => LiquidMetalParams {
                    tint: rgb(0xdde6f2),
                    light: rgb(0xe4f0ff),
                    iridescence: 0.28,
                    scale: 180.0,
                    bevel: 10.0,
                    dome: 0.45,
                    contrast: 1.22,
                    ..LiquidMetalParams::chrome()
                },
                5 => LiquidMetalParams {
                    tint: rgb(0x636c7a),
                    light: rgb(0xdbe8ff),
                    flow: 0.45,
                    scale: 210.0,
                    speed: 0.24,
                    bevel: 12.0,
                    dome: 0.35,
                    iridescence: 0.14,
                    contrast: 1.35,
                    ..LiquidMetalParams::gunmetal()
                },
                _ => LiquidMetalParams::chrome(),
            };
            p.flow = if d[2] >= 0.0 {
                d[2]
            } else {
                palette.fx.metal_flow
            };
            p.iridescence = palette.fx.metal_iridescence;
            p.dome = palette.fx.metal_dome;
            p.contrast = palette.fx.metal_contrast;
            if d[3] > 0.5 {
                p = p.anchor(FillAnchor::Element);
            }
            if d[1] > 0.0 {
                Fx::fill(p.border(d[1]))
            } else {
                Fx::fill(p)
            }
        }
        fx::MESH_GRADIENT => {
            let mut p = match d[0] as u32 {
                1 => MeshGradientParams::dusk(),
                2 => MeshGradientParams::orchid(),
                3 => MeshGradientParams::graphite(),
                4 => MeshGradientParams {
                    colors: Stops::hex(&[0x071426, 0x0f4c75, 0x1ea896, 0x3b82f6, 0x162447]),
                    sharpness: 1.35,
                    warp: 0.42,
                    ..MeshGradientParams::lagoon()
                },
                _ => MeshGradientParams {
                    colors: Stops::hex(&[0x0a1c38, 0x1d6fb8, 0x2ec4b6, 0x6c4cf0, 0x132a4c]),
                    sharpness: 1.45,
                    warp: 0.38,
                    ..MeshGradientParams::lagoon()
                },
            };
            if d[1] > 0.0 {
                p.speed = d[1];
            }
            if d[3] > 0.0 {
                p.drift = d[3];
            }
            return Some(
                Fx::fill(p)
                    .on(shape)
                    .at(t)
                    .seed(d[2] as u32 + 1)
                    .opacity(opacity),
            );
        }
        fx::LENS => Fx::lens(LensParams {
            frost: d[0].clamp(0.0, 1.0),
            bevel: if d[1] > 0.0 { d[1] } else { 14.0 },
            depth: 16.0,
            dispersion: if d[2] > 0.0 { d[2] } else { 0.16 },
            magnification: 1.03,
            shadow: 0.25,
            rim: 1.5,
            tint: linear(palette.surface),
            tint_amount: 0.24,
            veil: d[3].clamp(0.0, 1.0),
            ..Default::default()
        }),
        fx::FLUTED_GLASS => Fx::fill(FlutedGlassParams {
            rib: if d[0] > 0.0 { d[0] } else { 12.0 },
            refraction: if d[1] > 0.0 { d[1] } else { 8.0 },
            frost: d[2].clamp(0.0, 1.0),
            dispersion: if d[3] > 0.0 { d[3] } else { 0.18 },
            highlight: 0.55,
            tint: rgb(0x14243c),
            tint_amount: 0.22,
            ..FlutedGlassParams::reeded()
        }),
        fx::PLASTIC => Fx::fill(PlasticParams {
            color: match d[0] as u32 {
                6 => linear(palette.accent),
                7 => linear(palette.surface),
                _ => fx_color(d[0]),
            },
            roughness: if d[1] > 0.0 { d[1] } else { 0.45 },
            dome: d[2],
            bevel: if d[3] > 0.0 { d[3] } else { 6.0 },
            angle: -0.55,
        }),
        fx::GLOW => {
            let style = match d[0] as u32 {
                1 => GlowStyle::Neon,
                2 => GlowStyle::Aura,
                _ => GlowStyle::Soft,
            };
            let main_col = if d[1] < 0.0 {
                linear(palette.accent)
            } else if d[1] > 99.0 {
                linear(palette.accent_secondary)
            } else {
                fx_color(d[1])
            };
            Fx::glow(GlowParams {
                style,
                color: main_col,
                core: rgb(0xf8f5ff),
                third: linear(palette.accent_secondary),
                intensity: if d[2] >= 0.0 { d[2] } else { palette.fx.glow_intensity },
                radius: if d[3] > 0.0 { d[3] } else { palette.fx.glow_radius },
                aura_speed: 0.28,
                ..Default::default()
            })
        }
        fx::ELECTRIC => {
            let base = if d[2] > 0.5 {
                ElectricParams::charged()
            } else {
                ElectricParams {
                    style: ElectricStyle::Border,
                    ..ElectricParams::default()
                }
            };
            let bolt_col = if d[3] < 0.0 {
                linear(palette.accent_secondary)
            } else {
                fx_color(d[3])
            };
            Fx::electric(ElectricParams {
                intensity: if d[0] >= 0.0 { d[0] } else { palette.fx.glow_intensity },
                amplitude: if d[1] > 0.0 { d[1] } else { palette.fx.electric_amplitude },
                color: bolt_col,
                ..base
            })
        }
        fx::DITHER => {
            let mut p = match d[0] as u32 {
                1 => DitherParams {
                    pattern: DitherPattern::Bayer4,
                    input: FillInput::Linear,
                    colors: Stops::hex(&[0x0d1411, 0x163829, 0x10cc8a]),
                    angle: 0.65,
                    ..DitherParams::bayer()
                },
                2 => DitherParams::grain(),
                _ => DitherParams {
                    pattern: DitherPattern::Bayer8,
                    input: FillInput::Noise,
                    colors: Stops::hex(&[0x060b09, 0x0c1c16, 0x123828, 0x1c5c42]),
                    scale: 130.0,
                    ..DitherParams::handheld()
                },
            };
            if d[1] > 0.0 {
                p.pixel = d[1];
            }
            if d[2] > 0.0 {
                p.contrast = d[2];
            }
            if d[3] >= 0.0 {
                p.speed = d[3];
            }
            Fx::fill(p)
        }
        fx::HALFTONE => Fx::fill(HalftoneParams {
            input: FillInput::Linear,
            cell: if d[0] > 0.0 { d[0] } else { 5.0 },
            angle: d[1],
            ink: fx_color(d[2]),
            base: fx_color(d[3]),
            ramp_angle: 0.35,
            contrast: 1.15,
            ..HalftoneParams::print()
        }),
        fx::GRAIN_GRADIENT => {
            let mut p = match d[0] as u32 {
                1 => GrainGradientParams {
                    kind: GradientKind::Radial,
                    colors: Stops::hex(&[0x2a144d, 0x130d24, 0x090712]),
                    center: [0.28, 0.22],
                    mono: false,
                    ..GrainGradientParams::halo()
                },
                2 => GrainGradientParams::sweep(),
                3 => GrainGradientParams {
                    kind: GradientKind::Radial,
                    colors: Stops::hex(&[0x1d2330, 0x10131a, 0x080a0f]),
                    center: [0.5, 0.15],
                    mono: true,
                    ..GrainGradientParams::halo()
                },
                _ => GrainGradientParams {
                    kind: GradientKind::Linear,
                    colors: Stops::hex(&[0x1a0b1d, 0x45142b, 0x822a2a, 0x24101c]),
                    mono: true,
                    ..GrainGradientParams::ember()
                },
            };
            if d[1] >= 0.0 {
                p.amount = d[1];
            }
            if d[2] != 0.0 {
                p.angle = d[2];
            }
            p.fps = d[3].max(0.0);
            Fx::fill(p)
        }
        fx::METABALLS => {
            let mut p = match d[0] as u32 {
                1 => MetaballParams::mint(),
                _ => MetaballParams {
                    colors: Stops::hex(&[0xff6b35, 0xff9f43, 0xe84366]),
                    base: rgb(0x1b0e18),
                    size: 0.24,
                    ..MetaballParams::lava()
                },
            };
            if d[1] >= 1.0 {
                p.count = (d[1] as u32).clamp(1, 8);
            }
            if d[2] >= 0.0 {
                p.speed = d[2];
            }
            if d[3] > 0.0 {
                p.gloss = d[3];
            }
            Fx::fill(p)
        }
        fx::SHIMMER => Fx::shimmer(ShimmerParams {
            intensity: if d[0] > 0.0 { d[0] } else { 0.22 },
            period: if d[1] > 0.0 { d[1] } else { 2.4 },
            band: if d[2] > 0.0 { d[2] } else { 32.0 },
            angle: if d[3] != 0.0 { d[3] } else { 0.35 },
            pause: 0.45,
            ..Default::default()
        }),
        fx::PULSE => {
            let style = match d[0] as u32 {
                1 => PulseStyle::Breathe,
                2 => PulseStyle::Heartbeat,
                _ => PulseStyle::Radar,
            };
            Fx::pulse(PulseParams {
                style,
                color: fx_color(d[1]),
                period: if d[2] > 0.0 { d[2] } else { 2.4 },
                reach: if d[3] > 0.0 { d[3] } else { 18.0 },
                ..Default::default()
            })
        }
        fx::AURORA => Fx::aurora(AuroraParams {
            intensity: if d[0] > 0.0 { d[0] } else { 0.38 },
            speed: if d[1] > 0.0 { d[1] } else { 0.22 },
            scale: if d[2] > 0.0 { d[2] } else { 150.0 },
            feather: if d[3] > 0.0 { d[3] } else { 48.0 },
            ..Default::default()
        }),
        fx::WAVE => Fx::fill(if d[0] > 0.5 {
            WaveParams::dunes()
        } else {
            WaveParams::sea()
        }),
        fx::SWIRL => Fx::fill(if d[0] > 0.5 {
            SwirlParams::marble()
        } else {
            SwirlParams::ink()
        }),
        fx::VORONOI => Fx::fill(VoronoiParams {
            scale: d[1],
            ..if d[0] > 0.5 {
                VoronoiParams::stained()
            } else {
                VoronoiParams::cells()
            }
        }),
        fx::GRAIN => Fx::grain(GrainParams {
            amount: if d[0] > 0.0 { d[0] } else { 0.03 },
            fps: d[1].max(0.0),
            ..Default::default()
        }),
        _ => return None,
    };
    Some(fx_item.on(shape).at(t).opacity(opacity))
}

struct LightTargets {
    size: (u32, u32),
    output_format: wgpu::TextureFormat,
    base_view: wgpu::TextureView,
    text_view: wgpu::TextureView,
    renderer: LightRenderer,
}

impl LightTargets {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: (u32, u32),
        output_format: wgpu::TextureFormat,
    ) -> Self {
        let (w, h) = (size.0.max(1), size.1.max(1));
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let mk_view = |label| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: HDR_FORMAT,
                    usage,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let base_view = mk_view("rune_light_base");
        let text_view = mk_view("rune_light_text");
        let renderer = LightRenderer::new(device, queue, w, h, output_format);
        Self {
            size: (w, h),
            output_format,
            base_view,
            text_view,
            renderer,
        }
    }
}

pub struct UiFxCompositor {
    fx: Option<FxRenderer>,
    fx_format: wgpu::TextureFormat,
    light: Option<LightTargets>,
    hdr_registered: bool,
}

impl UiFxCompositor {
    pub fn new(
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
    ) -> Self {
        let fx = if FxRenderer::supported(adapter, device).is_ok() {
            Some(FxRenderer::new(
                device,
                target_format,
                FxOptions { dither: true },
            ))
        } else {
            log::warn!(
                "GPU adapter does not meet rune-fx requirements; shader themes will use fallback styling"
            );
            None
        };
        Self {
            fx,
            fx_format: target_format,
            light: None,
            hdr_registered: false,
        }
    }

    /// Renders Rune UI + any active `rune-fx` effect slots or `rune-light` cursor lighting.
    #[allow(clippy::too_many_arguments)]
    pub fn render_ui(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        frame_view: &wgpu::TextureView,
        target_format: wgpu::TextureFormat,
        size: (u32, u32),
        draw_world: bool,
        time: f32,
        cursor_logical: Option<(f32, f32)>,
        rune_ui: &mut rune::render::Renderer,
        ui_rt: &mut rune::Runtime<UiState>,
    ) {
        let palette = ui_rt.state.config.palette();
        let time = time * palette.fx_speed;

        // Real-time raytraced studio lighting path (`rune-light`) for Level Select
        if !draw_world && palette.studio_lighting() {
            self.render_studio_lit(
                device,
                queue,
                encoder,
                frame_view,
                target_format,
                size,
                time,
                cursor_logical,
                rune_ui,
                ui_rt,
            );
            return;
        }

        // Standard Rune UI + `rune-fx` effect slots (Liquid Metal, Liquid Glass, Plastic, Neon, Dither, Ember)
        let mut slot_indices: Vec<u32> = Vec::new();
        let mut layers: Vec<FxLayer> = Vec::new();
        let mut placements: Vec<FxSlot> = Vec::new();

        {
            let paint = ui_rt.paint_buffers_mut();
            for (n, inst) in paint.instances.iter().enumerate() {
                if inst.params[1] != KIND_EFFECT {
                    continue;
                }
                let mark = (inst.border[0] as u32) | ((inst.border[1] as u32) << 16);
                let kind = mark & 0xff;
                let k = inst.params[3].max(0.001);
                let [x, y, w, h] = inst.rect.map(|v| v / k);
                let r = inst.radii.iter().fold(0.0f32, |a, v| a.max(v.abs())) / k;
                let opacity = if inst.fill[3] > 0.001 && inst.fill[3].is_finite() {
                    inst.fill[3].clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let Some(layer) = build_fx_layer(
                    kind,
                    inst.uv,
                    Shape::rounded(x, y, w, h, r),
                    opacity,
                    time,
                    &palette,
                ) else {
                    continue;
                };
                slot_indices.push(n as u32);
                layers.push(layer);
                placements.push(FxSlot::default().scale(k).clip(inst.clip, inst.fade));
            }
        }

        if let Some(fx) = &mut self.fx {
            if self.fx_format != target_format {
                fx.add_format(device, target_format);
                self.fx_format = target_format;
            }
            fx.add_format(device, rune_ui.layer_format());
            fx.set_srgb_blend(rune_ui.srgb_blend());
            if !layers.is_empty() {
                fx.prepare_with_encoder(
                    device,
                    queue,
                    encoder,
                    &FxFrame {
                        viewport: [size.0, size.1],
                        scale: 1.0,
                        layers: &layers,
                        backdrop: None,
                        sources: &[],
                    },
                    &placements,
                );
            }
        }

        rune_ui.set_fade_stops(ui_rt.fade_stops());
        {
            let paint = ui_rt.paint_buffers_mut();
            rune_ui.prepare(device, queue, paint.atlas, paint.instances, size);
        }

        let fx_opt = &mut self.fx;
        let mut hook = |phase: EffectPhase<'_, '_>, site: &EffectSite<'_>| {
            let Some(fx) = fx_opt.as_mut() else {
                return;
            };
            let Ok(k) = slot_indices.binary_search(&site.index) else {
                return;
            };
            match phase {
                EffectPhase::Backdrop(enc) => {
                    if let Some(bd) = site.backdrop {
                        fx.blur_backdrop(device, queue, enc, bd, k);
                    }
                }
                EffectPhase::Draw(pass) => {
                    fx.draw_layer_in(pass, site.format, site.origin, k);
                }
            }
        };

        if draw_world {
            rune_ui.draw_over_with_backdrop(encoder, frame_view, &mut hook);
        } else {
            let bg = palette.bg;
            rune_ui.draw_with_backdrop(encoder, frame_view, [bg.r, bg.g, bg.b, 1.0], &mut hook);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_studio_lit(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        frame_view: &wgpu::TextureView,
        target_format: wgpu::TextureFormat,
        size: (u32, u32),
        time: f32,
        cursor_logical: Option<(f32, f32)>,
        rune_ui: &mut rune::render::Renderer,
        ui_rt: &mut rune::Runtime<UiState>,
    ) {
        if !self.hdr_registered {
            rune_ui.add_format(device, HDR_FORMAT);
            self.hdr_registered = true;
        }
        if self
            .light
            .as_ref()
            .is_none_or(|lt| lt.size != size || lt.output_format != target_format)
        {
            self.light = Some(LightTargets::new(device, queue, size, target_format));
        }
        let lt = self.light.as_mut().unwrap();
        let scale = ui_rt.env().scale.max(0.5);
        let palette = ui_rt.state.config.palette();
        let bg = palette.bg;
        let elev = palette.fx.card_elevation;

        let mut base_insts: Vec<Instance> = Vec::new();
        let mut text_insts: Vec<Instance> = Vec::new();
        let mut prims: Vec<Prim> = Vec::new();

        rune_ui.set_fade_stops(ui_rt.fade_stops());
        let ranges = {
            let paint = ui_rt.paint_buffers_mut();
            let mut opacity = 1.0f32;
            let mut opacity_stack: Vec<f32> = Vec::new();

            for (i, raw) in paint.instances.iter().enumerate() {
                if raw.params[1] == KIND_LAYER {
                    opacity_stack.push(opacity);
                    let layer_op = if raw.fill[3].is_finite() {
                        raw.fill[3].clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    opacity *= layer_op;
                    continue;
                }
                if raw.params[1] == KIND_LAYER_END {
                    opacity = opacity_stack.pop().unwrap_or(1.0);
                    continue;
                }
                if raw.params[1] == KIND_EFFECT {
                    continue;
                }
                let mut ins = *raw;
                if opacity < 0.999 {
                    ins.scale_opacity(opacity);
                }
                if is_glyph(&ins) {
                    text_insts.push(ins);
                } else {
                    base_insts.push(ins);
                    if ins.params[1] == KIND_RECT {
                        let m = paint.marks.get(i).copied().unwrap_or(0);
                        if let Some(p) = lit_prim(&ins, m, scale, elev) {
                            prims.push(p);
                        }
                    }
                }
            }

            rune_ui.prepare_lists(
                device,
                queue,
                paint.atlas,
                &[&base_insts, &text_insts],
                size,
            )
        };

        // Pass 1: Base UI shapes (no glyphs) into linear Rgba16Float
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("studio_light_base_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &lt.base_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: bg.r as f64,
                            g: bg.g as f64,
                            b: bg.b as f64,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            rune_ui.draw_range(&mut pass, HDR_FORMAT, ranges[0].clone());
        }

        // Pass 2: Glyphs only into transparent linear Rgba16Float
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("studio_light_text_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &lt.text_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            rune_ui.draw_range(&mut pass, HDR_FORMAT, ranges[1].clone());
        }

        // Place the primary warm lamp at the live mouse cursor (or gently orbit when cursor lamp is off/idle)
        let (w_f, h_f) = (size.0 as f32, size.1 as f32);
        let (lamp_x, lamp_y) = match cursor_logical {
            Some((lx, ly)) if palette.fx.cursor_lamp && (lx > 2.0 || ly > 2.0) => {
                (lx * scale, ly * scale)
            }
            _ => (
                w_f * (0.58 + 0.06 * (time * 0.6).cos()),
                h_f * (0.39 + 0.05 * (time * 0.45).sin()),
            ),
        };

        let cursor_lamp = Light::point(lamp_x, lamp_y, palette.fx.lamp_height * scale)
            .color([1.0, 0.70, 0.36])
            .intensity(palette.fx.lamp_intensity)
            .radius(palette.fx.lamp_radius * scale)
            .range(860.0 * scale)
            .bulb(if palette.fx.lamp_intensity > 0.05 { 0.60 } else { 0.0 })
            .specular(1.85);

        let cool_fill = Light::point(w_f * 0.14, h_f * 0.16, 260.0 * scale)
            .color([0.52, 0.76, 1.0])
            .intensity(0.55)
            .radius(110.0 * scale)
            .range(2000.0 * scale)
            .specular(0.85);

        let amb = palette.fx.light_ambient;
        let settings = Settings {
            ambient: [amb * 0.94, amb, amb * 1.15],
            exposure: 1.0,
            text: TextPolicy {
                floor: 0.82,
                ceiling: 1.12,
                lit: 0.40,
                specular: 0.08,
            },
            gi: palette.fx.gi_enabled.then_some(Gi {
                strength: 0.85,
                air: 0.09,
                bounce: 0.20,
                absorption: 0.38,
                emission: 0.65,
            }),
            background_gloss: 0.34,
            background_roughness: 0.56,
            contact_ao: 0.62,
            rim: palette.fx.light_rim,
            albedo_floor: 0.026,
            time,
            ..Default::default()
        };

        let lights = [cursor_lamp, cool_fill];
        let scene = LightScene {
            prims: &prims,
            lights: &lights,
            settings,
            emission: None,
        };

        let _ = lt.renderer.render(
            device,
            queue,
            encoder,
            &scene,
            &lt.base_view,
            &lt.text_view,
            frame_view,
        );
    }
}

fn lit_prim(ins: &Instance, mark: u32, s: f32, elev: f32) -> Option<Prim> {
    if ins.fill[3] < 0.04 {
        return None;
    }
    let a = ins.fill[3].max(1e-4);
    let albedo = [ins.fill[0] / a, ins.fill[1] / a, ins.fill[2] / a];
    let p = Prim::from_rune(ins.rect, ins.radii).albedo(albedo);
    let bevel_w = (elev * 0.8).clamp(3.0, 12.0) * s;
    let bevel_h = (elev * 0.26).clamp(1.0, 4.0) * s;
    match mark {
        lit::CARD => Some(p.raised(elev * s).bevel(bevel_w, bevel_h).gloss(0.55, 0.40)),
        lit::PANEL => Some(
            p.raised((elev * 1.3).min(22.0) * s)
                .bevel(bevel_w, bevel_h)
                .gloss(0.50, 0.44),
        ),
        lit::CONTROL => Some(
            p.on(elev * s)
                .raised(3.0 * s)
                .bevel(4.0 * s, 1.2 * s)
                .gloss(0.65, 0.34),
        ),
        lit::EMISSIVE => Some(
            p.on(elev * s)
                .raised(4.0 * s)
                .bevel(4.0 * s, 1.3 * s)
                .gloss(0.55, 0.35)
                .emissive([albedo[0] * 0.55, albedo[1] * 0.55, albedo[2] * 0.55]),
        ),
        lit::HEADER => Some(p.raised((elev * 0.55).max(2.0) * s).bevel(4.0 * s, 1.2 * s).gloss(0.42, 0.48)),
        _ => None,
    }
}
