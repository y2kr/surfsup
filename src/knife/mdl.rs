//! GoldSrc Studio v10 subset for the embedded butterfly viewmodel. All offsets
//! refer to this trusted asset, which has one skin and one model per body part.
//! Layouts: https://github.com/ValveSoftware/halflife/blob/master/engine/studio.h
mod knuckles;

use bytemuck::{Pod, Zeroable};
use glam::{EulerRot, Mat4, Quat, Vec3};

const DATA: &[u8] = include_bytes!("../../assets/butterfly/v_knife.mdl");
pub const BONES: usize = 42;
pub const TEXTURE_SIZE: usize = 512;
pub const LAYERS: usize = 4;

fn short(at: usize) -> i16 {
    i16::from_le_bytes(DATA[at..at + 2].try_into().unwrap())
}

fn int(at: usize) -> usize {
    u32::from_le_bytes(DATA[at..at + 4].try_into().unwrap()) as usize
}

fn float(at: usize) -> f32 {
    f32::from_bits(int(at) as u32)
}

fn vector(at: usize) -> [f32; 3] {
    [float(at), float(at + 4), float(at + 8)]
}

fn string(at: usize) -> &'static str {
    let len = DATA[at..].iter().position(|&b| b == 0).unwrap();
    std::str::from_utf8(&DATA[at..at + len]).unwrap()
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    bone: u32,
    layer: u32,
}

pub fn mesh() -> (Vec<Vertex>, Vec<u16>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut source_ids = Vec::new();
    for part in 0..int(204) {
        let model = int(int(208) + part * 76 + 72);
        let bones = int(model + 84);
        let positions = int(model + 88);
        let normals = int(model + 100);
        for m in 0..int(model + 72) {
            let mesh = int(model + 76) + m * 20;
            let layer = short(int(200) + int(mesh + 8) * 2) as u32;
            let mut cursor = int(mesh + 4);
            loop {
                // A positive command is a triangle strip, a negative one a fan.
                let count = short(cursor);
                cursor += 2;
                if count == 0 {
                    break;
                }
                let base = u16::try_from(vertices.len()).unwrap();
                for i in 0..count.unsigned_abs() {
                    let v = short(cursor) as usize;
                    if part == 0 {
                        source_ids.push(v);
                    }
                    let n = short(cursor + 2) as usize;
                    let uv = |at| (short(at) as f32 + 0.5) / TEXTURE_SIZE as f32;
                    vertices.push(Vertex {
                        position: vector(positions + v * 12),
                        normal: vector(normals + n * 12),
                        uv: [uv(cursor + 4), uv(cursor + 6)],
                        bone: DATA[bones + v] as u32,
                        layer,
                    });
                    cursor += 8;
                    if i >= 2 {
                        let end = base + i;
                        let triangle = if count < 0 {
                            [base, end - 1, end]
                        } else if i % 2 == 0 {
                            [end - 2, end - 1, end]
                        } else {
                            [end - 1, end - 2, end]
                        };
                        indices.extend(triangle);
                    }
                }
            }
        }
        if part == 0 {
            knuckles::sculpt(&mut vertices, &mut indices, &source_ids);
        }
    }
    (vertices, indices)
}

// Each skin's indices are immediately followed by its 256-entry RGB palette.
// Preserve the original texel coordinates in the corner of each array layer.
pub fn textures() -> Vec<u8> {
    let mut rgba = vec![0; TEXTURE_SIZE * TEXTURE_SIZE * LAYERS * 4];
    for layer in 0..LAYERS {
        let texture = int(184) + layer * 80;
        let width = int(texture + 68);
        let height = int(texture + 72);
        let pixels = int(texture + 76);
        let palette = pixels + width * height;
        for (i, &color) in DATA[pixels..palette].iter().enumerate() {
            let src = palette + color as usize * 3;
            let dst = ((layer * TEXTURE_SIZE + i / width) * TEXTURE_SIZE + i % width) * 4;
            rgba[dst..dst + 3].copy_from_slice(&DATA[src..src + 3]);
            rgba[dst + 3] = 255;
        }
    }
    rgba
}

#[derive(Clone, Copy)]
pub struct Transform {
    position: Vec3,
    rotation: Quat,
}

pub type LocalPose = [Transform; BONES];

pub fn blend_local(from: &LocalPose, to: &LocalPose, alpha: f32) -> LocalPose {
    let t = alpha.clamp(0.0, 1.0);
    std::array::from_fn(|i| Transform {
        position: from[i].position.lerp(to[i].position, t),
        rotation: from[i].rotation.slerp(to[i].rotation, t),
    })
}

pub fn compose_pose(local: &LocalPose) -> [Mat4; BONES] {
    let mut matrices = [Mat4::IDENTITY; BONES];
    for i in 0..BONES {
        let local_mat = Mat4::from_rotation_translation(local[i].rotation, local[i].position);
        let parent = int(int(144) + i * 112 + 32) as i32;
        matrices[i] = if parent < 0 {
            local_mat
        } else {
            matrices[parent as usize] * local_mat
        };
    }
    matrices
}

pub struct Clip {
    frames: Vec<[Transform; BONES]>,
    pub fps: f32,
    pub events: Vec<(f32, &'static str)>,
}

// Studio stores each motion channel as runs. The last explicit value
// repeats for the remaining frames in the run.
fn channel(anim: usize, axis: usize, mut frame: usize) -> f32 {
    let offset = short(anim + 2 * axis) as u16;
    if offset == 0 {
        return 0.0;
    }
    let mut run = anim + offset as usize;
    loop {
        let valid = DATA[run] as usize;
        let total = DATA[run + 1] as usize;
        if frame < total {
            return short(run + 2 * (frame + 1).min(valid)) as f32;
        }
        frame -= total;
        run += 2 * (valid + 1);
    }
}

impl Clip {
    pub fn load(name: &str) -> Self {
        let seq = (0..int(164))
            .map(|i| int(168) + i * 176)
            .find(|&at| string(at) == name)
            .expect("missing butterfly sequence");
        let frames = (0..int(seq + 56))
            .map(|frame| {
                std::array::from_fn(|i| {
                    let bone = int(144) + i * 112;
                    let anim = int(seq + 124) + i * 12;
                    let [x, y, z, rx, ry, rz] = std::array::from_fn(|axis| {
                        float(bone + 64 + axis * 4)
                            + float(bone + 88 + axis * 4) * channel(anim, axis, frame)
                    });
                    Transform {
                        position: Vec3::new(x, y, z),
                        rotation: Quat::from_euler(EulerRot::ZYX, rz, ry, rx),
                    }
                })
            })
            .collect();
        let events = (0..int(seq + 48))
            .map(|i| int(seq + 52) + i * 76)
            .filter(|&event| int(event + 4) == 5004)
            .map(|event| {
                (
                    int(event) as f32,
                    string(event + 12).rsplit('/').next().unwrap(),
                )
            })
            .collect();
        Self {
            frames,
            fps: float(seq + 32),
            events,
        }
    }

    pub fn end(&self) -> f32 {
        (self.frames.len() - 1) as f32
    }

    pub fn sample(&self, frame: f32) -> LocalPose {
        let clamped = frame.clamp(0.0, self.end());
        let lo = clamped.floor() as usize;
        let hi = clamped.ceil() as usize;
        let frac = clamped.fract();
        std::array::from_fn(|i| {
            let a = self.frames[lo][i];
            let b = self.frames[hi][i];
            Transform {
                position: a.position.lerp(b.position, frac),
                rotation: a.rotation.slerp(b.rotation, frac),
            }
        })
    }

    #[cfg(test)]
    pub fn pose(&self, frame: f32) -> [Mat4; BONES] {
        compose_pose(&self.sample(frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_mesh_matches_the_rig_and_texture_array() {
        assert_eq!(&DATA[..4], b"IDST");
        assert_eq!(int(4), 10);
        assert_eq!(int(140), BONES);
        assert_eq!(int(180), LAYERS);
        let (vertices, indices) = mesh();
        // Five extra triangles on each side of the eight knuckle edges.
        assert_eq!(indices.len(), (11222 + 80) * 3);
        assert!(indices.iter().all(|&i| (i as usize) < vertices.len()));
        let pixels = textures();
        for v in vertices {
            assert!((v.bone as usize) < BONES);
            let [x, y] = v.uv.map(|uv| (uv * TEXTURE_SIZE as f32) as usize);
            let pixel = ((v.layer as usize * TEXTURE_SIZE + y) * TEXTURE_SIZE + x) * 4;
            assert_eq!(pixels[pixel + 3], 255);
        }
    }
}
