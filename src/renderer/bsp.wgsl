struct SceneUniform {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    fog_color: vec4<f32>,   // rgb = fog color (linear), w = fog_enable (0 or 1)
    fog_params: vec4<f32>,  // x = fog_start, y = fog_end, z = time_secs, w = lightmap_scale
};

struct MaterialUniform {
    flags: u32,             // bit 0: lightmapped, bit 1: has_detail, bit 2: has_bumplight, bit 3: no_fog
    alpha: f32,
    detail_scale: f32,
    detail_blend_factor: f32,
    scroll_rate_uv: vec2<f32>,
    _pad: vec2<f32>,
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

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) lm_uv: vec2<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) lm_uv: vec2<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = scene.view_proj * vec4<f32>(in.position, 1.0);
    out.world_pos = in.position;
    out.uv = in.uv;
    out.lm_uv = in.lm_uv;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let uv = in.uv + mat.scroll_rate_uv * scene.fog_params.z;
    let base_sample = textureSample(base_tex, mat_sampler, uv);
    var albedo = base_sample.rgb;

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
        color = albedo * lm * scene.fog_params.w;
    }

    if (scene.fog_color.w > 0.5 && (mat.flags & 8u) == 0u) {
        let dist = length(in.world_pos - scene.camera_pos.xyz);
        let fog_t = clamp(
            (dist - scene.fog_params.x) / max(scene.fog_params.y - scene.fog_params.x, 1.0),
            0.0,
            1.0,
        );
        color = mix(color, scene.fog_color.rgb, fog_t);
    }

    return vec4<f32>(color, base_sample.a * mat.alpha);
}
