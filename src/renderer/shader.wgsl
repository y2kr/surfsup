struct CameraUniform {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> camera: CameraUniform;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) color: vec3<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = camera.view_proj * vec4<f32>(in.position, 1.0);
    out.world_pos = in.position;
    out.world_normal = in.normal;
    out.color = in.color;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);

    let sun_dir = normalize(vec3<f32>(0.45, 0.35, 0.82));
    let sun_color = vec3<f32>(1.0, 0.96, 0.90);
    let sun_ndotl = max(dot(n, sun_dir), 0.0);

    let fill_dir = normalize(vec3<f32>(-0.55, -0.45, 0.35));
    let fill_color = vec3<f32>(0.26, 0.33, 0.44);
    let fill_ndotl = max(dot(n, fill_dir), 0.0);

    let sky_tint = vec3<f32>(0.34, 0.42, 0.54);
    let ground_tint = vec3<f32>(0.13, 0.14, 0.17);
    let hemi_ambient = mix(ground_tint, sky_tint, n.z * 0.5 + 0.5);

    let to_cam = camera.camera_pos.xyz - in.world_pos;
    let dist = length(to_cam);
    let view_dir = to_cam / max(dist, 0.001);
    let rim = pow(1.0 - max(dot(n, view_dir), 0.0), 3.0) * 0.07;
    let rim_tint = vec3<f32>(0.78, 0.86, 0.96) * (0.35 + 0.65 * max(n.z, 0.0));

    let lighting = hemi_ambient + sun_color * (sun_ndotl * 0.86) + fill_color * (fill_ndotl * 0.32);
    let shaded = in.color * lighting + rim_tint * rim;

    let fog_color = vec3<f32>(0.07, 0.09, 0.12);
    let fog_t = clamp((dist - 1200.0) / 14000.0, 0.0, 1.0);
    let fog_factor = fog_t * fog_t * 0.88;

    let final_color = mix(shaded, fog_color, fog_factor);
    return vec4<f32>(final_color, 1.0);
}
