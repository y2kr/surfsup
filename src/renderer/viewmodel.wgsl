struct Pose {
    view_proj: mat4x4<f32>,
    bones: array<mat4x4<f32>, 42>,
}

@group(0) @binding(0) var<uniform> pose: Pose;
@group(0) @binding(1) var skins: texture_2d_array<f32>;
@group(0) @binding(2) var filtering: sampler;

const HAND = 0u;
const FINGERS = 1u;
const FOREARM = 2u;
const KNIFE = 3u;

struct Vertex {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) bone: u32,
    @location(4) layer: u32,
}

struct Fragment {
    @builtin(position) clip: vec4<f32>,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) @interpolate(flat) layer: u32,
}

@vertex
fn vs_main(v: Vertex) -> Fragment {
    let bone = pose.bones[v.bone];
    let position = bone * vec4(v.position, 1.0);
    var out: Fragment;
    out.clip = pose.view_proj * position;
    out.position = position.xyz;
    out.normal = (bone * vec4(v.normal, 0.0)).xyz;
    out.uv = v.uv;
    out.layer = v.layer;
    return out;
}

// A narrow piping highlight and a recessed stitch line, in glove texels.
fn seam(distance: f32) -> f32 {
    let light = 1.0 - smoothstep(0.0, 1.15, abs(distance - 1.1));
    let shadow = 1.0 - smoothstep(0.0, 1.4, abs(distance + 0.35));
    return 0.72 * light - 0.66 * shadow;
}

fn glove_back(p: vec2<f32>) -> f32 {
    // The thumb-side overlay sweeps around a ribbed stretch insert.
    let curve = 71.0 - 0.09 * p.y + 3.0 * cos(p.y * 0.063);
    let panel = p.x - curve;
    let gusset = panel + 5.5 * (1.0 - smoothstep(12.0, 58.0, p.y));
    let ribbing = 0.20 * cos(2.4 * p.y + 0.55 * p.x);
    var fabric = 1.0 + 0.62 * smoothstep(-1.0, 2.0, panel);
    if panel < 0.0 && gusset > 0.0 {
        fabric = 0.77 + ribbing;
    }
    fabric += seam(panel) + 0.6 * seam(-gusset);

    // Three tapered channels follow the spaces between the finger joints.
    let across = p.x + 0.035 * p.y;
    let channel = min(abs(across - 22.0), min(abs(across - 40.0), abs(across - 57.0)));
    let band = p.y - 78.0 - 0.006 * (p.x - 35.0) * (p.x - 35.0);
    if panel < -1.5 {
        let run = smoothstep(8.0, 24.0, p.y) * smoothstep(2.5, 9.0, abs(band));
        let piping = 1.0 - smoothstep(0.1, 1.2, channel);
        fabric += run * (0.56 * piping + 0.8 * seam(channel - 1.5));
        fabric += 0.18 * smoothstep(2.0, 8.0, channel);
        fabric += seam(band) + 0.47 * seam(band - 3.8);
    }

    // Ribbed thumb wrap and a small, tapered reflective tab by the wrist.
    let wrap = p.x - 87.0 + 0.08 * (p.y - 70.0);
    fabric = mix(fabric, 1.12 + ribbing, smoothstep(-1.5, 1.5, wrap));
    fabric += seam(wrap);
    let tab = max(abs(p.x - 75.0) - 5.8 + 0.12 * (p.y - 83.0), abs(p.y - 92.0) - 11.0);
    let trim = 1.0 - smoothstep(0.0, 1.6, abs(tab));
    fabric += 4.8 * trim + 1.2 * (1.0 - smoothstep(-1.0, 1.0, tab));
    return max(0.25, fabric);
}

// Use the original skin's texel coordinates to keep the seams fixed to the mesh.
fn glove_fabric(layer: u32, p: vec2<f32>) -> f32 {
    var fabric = 1.0;
    if layer == HAND {
        // The back and palm occupy opposite halves of the hand texture.
        if p.x < 128.0 {
            fabric = glove_back(p);
        } else {
            let thumb = length((p - vec2(132.0, 96.0)) * vec2(1.0, 0.84));
            fabric -= 0.25 * smoothstep(50.0, 54.0, thumb);
            fabric -= 0.3 * (1.0 - smoothstep(0.0, 2.0, abs(thumb - 52.0)));
        }
        fabric *= 1.0 - 0.28 * smoothstep(101.0, 110.0, p.y);
    } else if layer == FINGERS {
        let joint = min(abs(p.y - 42.0), abs(p.y - 77.0));
        fabric -= 0.45 * (1.0 - smoothstep(0.0, 4.0, joint));
        fabric *= 1.0 - 0.22 * smoothstep(86.0, 94.0, p.y);
    } else {
        // The wrist continues onto the last strip of the forearm skin.
        fabric = 0.72 + 0.18 * smoothstep(226.0, 230.0, p.y);
        fabric -= 0.36 * (1.0 - smoothstep(0.0, 1.5, abs(p.y - 230.0)));
    }
    return fabric;
}

@fragment
fn fs_main(f: Fragment) -> @location(0) vec4<f32> {
    let n = normalize(f.normal);
    let light = normalize(vec3(-0.4, 0.35, 0.85));
    let view = normalize(-f.position);
    let p = f.uv * vec2<f32>(textureDimensions(skins));
    let ndotl = max(dot(n, light), 0.0);
    let grazing = 1.0 - clamp(abs(dot(n, view)), 0.0, 1.0);
    if f.layer == HAND || f.layer == FINGERS || (f.layer == FOREARM && p.y >= 224.0) {
        let fabric = glove_fabric(f.layer, p);
        let grain = fract(52.982 * fract(dot(floor(p * 1.5), vec2(0.06711, 0.00584))));
        let matte = vec3(0.016, 0.017, 0.020) * fabric * (0.40 + 0.92 * ndotl) * (0.9 + 0.2 * grain);
        let sheen = vec3(0.028, 0.031, 0.035) * pow(grazing, 2.5);
        return vec4(matte + sheen, 1.0);
    }

    let color = textureSampleLevel(skins, filtering, f.uv, i32(f.layer), 0.0).rgb;
    let diffuse = 0.65 + 0.65 * ndotl;
    var lit = color * diffuse;
    if f.layer == KNIFE {
        let highlight = pow(max(dot(n, normalize(light + view)), 0.0), 40.0);
        let rim = pow(grazing, 4.0);
        lit += vec3(0.82, 0.9, 1.0) * (0.25 * highlight + 0.06 * rim);
    }
    return vec4(lit, 1.0);
}
