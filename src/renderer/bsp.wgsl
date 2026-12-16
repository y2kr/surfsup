struct SceneUniform {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    fog_color: vec4<f32>,   // rgb = fog color (linear), w = fog_max_density (0 = disabled)
    fog_params: vec4<f32>,  // x = fog_start, y = fog_end, z = time_secs, w = lightmap_scale
};

struct MaterialUniform {
    flags: u32,             // bit 0: lightmapped, bit 1: has_detail, bit 2: has_bumplight, bit 3: no_fog,
                            // bit 4: alpha_test, bit 5: has_base2 (WVT), bit 6: self_illum, bit 7: is_water
    alpha: f32,
    detail_scale: f32,
    detail_blend_factor: f32,
    scroll_rate_uv: vec2<f32>,
    alpha_test_ref: f32,
    _pad: f32,
    color_tint: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> scene: SceneUniform;
@group(0) @binding(1)
var lightmap_tex: texture_2d_array<f32>;
@group(0) @binding(2)
var lightmap_sampler: sampler;

@group(1) @binding(0)
var<uniform> mat: MaterialUniform;
@group(1) @binding(1)
var base_tex: texture_2d<f32>;
@group(1) @binding(2)
var detail_tex: texture_2d<f32>;
@group(1) @binding(3)
var normal_tex: texture_2d<f32>;
@group(1) @binding(4)
var mat_sampler: sampler;
@group(1) @binding(5)
var base_tex2: texture_2d<f32>;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) lm_uv: vec2<f32>,
    @location(5) color_blend: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) lm_uv: vec2<f32>,
    @location(3) color_blend: vec4<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = scene.view_proj * vec4<f32>(in.position, 1.0);
    out.world_pos = in.position;
    out.uv = in.uv;
    out.lm_uv = in.lm_uv;
    out.color_blend = in.color_blend;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let uv = in.uv + mat.scroll_rate_uv * scene.fog_params.z;
    let base_sample = textureSample(base_tex, mat_sampler, uv);

    // Source $alphatest (grates, fences, foliage)
    if ((mat.flags & 16u) != 0u && base_sample.a < mat.alpha_test_ref) {
        discard;
    }

    var albedo = base_sample.rgb;

    // Source WorldVertexTransition 2-texture displacement blending
    if ((mat.flags & 32u) != 0u) {
        let base2_sample = textureSample(base_tex2, mat_sampler, uv);
        albedo = mix(albedo, base2_sample.rgb, clamp(in.color_blend.a, 0.0, 1.0));
    }

    albedo = albedo * mat.color_tint.rgb * in.color_blend.rgb;

    // Source DX9 $detail blendmode 0: BASE * lerp(1, detail * 2, blendFactor)
    if ((mat.flags & 2u) != 0u) {
        let det = textureSample(detail_tex, mat_sampler, uv * mat.detail_scale).rgb;
        albedo = albedo * mix(vec3<f32>(1.0), det * 2.0, mat.detail_blend_factor);
    }

    var color = albedo;
    if ((mat.flags & 1u) != 0u) {
        var lm: vec3<f32>;
        if ((mat.flags & 4u) != 0u) {
            // Exact Half-Life 2 / Source 3-basis Radiosity Normal Mapping (SURF_BUMPLIGHT)
            let tn = normalize(textureSample(normal_tex, mat_sampler, uv).xyz * 2.0 - vec3<f32>(1.0));
            let b0 = vec3<f32>(0.81649658, 0.0, 0.57735027);
            let b1 = vec3<f32>(-0.40824829, 0.70710678, 0.57735027);
            let b2 = vec3<f32>(-0.40824829, -0.70710678, 0.57735027);
            let dp = max(vec3<f32>(dot(tn, b0), dot(tn, b1), dot(tn, b2)), vec3<f32>(0.0));
            let dp2 = dp * dp;
            let wsum = max(dp2.x + dp2.y + dp2.z, 0.0001);
            let lm1 = textureSample(lightmap_tex, lightmap_sampler, in.lm_uv, 1).rgb;
            let lm2 = textureSample(lightmap_tex, lightmap_sampler, in.lm_uv, 2).rgb;
            let lm3 = textureSample(lightmap_tex, lightmap_sampler, in.lm_uv, 3).rgb;
            lm = (lm1 * dp2.x + lm2 * dp2.y + lm3 * dp2.z) / wsum;
        } else {
            lm = textureSample(lightmap_tex, lightmap_sampler, in.lm_uv, 0).rgb;
        }
        let lit = albedo * lm * scene.fog_params.w;
        if ((mat.flags & 64u) != 0u) {
            // $selfillum blends unlit self-emissive pixels using base alpha
            color = mix(lit, albedo, base_sample.a);
        } else {
            color = lit;
        }
    }

    // Subtle water Fresnel shimmer
    if ((mat.flags & 128u) != 0u) {
        let wave = 0.92 + 0.08 * sin(in.world_pos.x * 0.03 + scene.fog_params.z * 2.2)
                          * cos(in.world_pos.y * 0.03 - scene.fog_params.z * 1.7);
        color = color * wave;
    }

    if (scene.fog_color.w > 0.001 && (mat.flags & 8u) == 0u) {
        let dist = length(in.world_pos - scene.camera_pos.xyz);
        let fog_t = clamp(
            (dist - scene.fog_params.x) / max(scene.fog_params.y - scene.fog_params.x, 1.0),
            0.0,
            1.0,
        ) * scene.fog_color.w;
        color = mix(color, scene.fog_color.rgb, fog_t);
    }

    let out_alpha = select(base_sample.a * mat.alpha, mat.alpha, (mat.flags & 64u) != 0u);
    return vec4<f32>(color, out_alpha);
}

@fragment
fn fs_sky_mask() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0);
}

// ── 6-sided 2D Skybox pass ───────────────────────────────────────────────────────────────────
@vertex
fn vs_sky2d(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = scene.view_proj * vec4<f32>(in.position, 1.0);
    out.world_pos = in.position;
    out.uv = in.uv;
    out.lm_uv = in.lm_uv;
    out.color_blend = in.color_blend;
    return out;
}

@fragment
fn fs_sky2d(in: VertexOutput) -> @location(0) vec4<f32> {
    let s = textureSample(base_tex, lightmap_sampler, in.uv);
    return vec4<f32>(s.rgb, 1.0);
}

// ── 3D Zone Editor translucent overlay pass ──────────────────────────────────────────────────
@vertex
fn vs_zone_overlay(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = scene.view_proj * vec4<f32>(in.position, 1.0);
    out.world_pos = in.position;
    out.uv = in.uv;
    out.lm_uv = in.lm_uv;
    out.color_blend = in.color_blend;
    return out;
}

@fragment
fn fs_zone_overlay(in: VertexOutput) -> @location(0) vec4<f32> {
    return in.color_blend;
}
