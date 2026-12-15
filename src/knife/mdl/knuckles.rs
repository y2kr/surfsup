//! Sculpt the four shared edges between the back of each glove and its fingers.
//! The MDL splits those edges at the material boundary, so both sides need
//! identical positions and bone assignments but independent UVs.
use super::Vertex;
use glam::{Vec2, Vec3};

const RIGHT: [usize; 5] = [28, 29, 31, 33, 25];
const LEFT: [usize; 5] = [11, 9, 7, 5, 3];

// The two outside corners roll down toward the palm. The other three points
// are the valleys between fingers, each in its original bone's local space.
const CORNERS: [[f32; 3]; 5] = [
    [-0.20, -0.22, 0.44],
    [-0.15, -0.78, -0.56],
    [-0.16, -0.67, -0.55],
    [-0.22, -0.51, -0.62],
    [-0.29, -0.12, -0.70],
];

// Cross sections in the YZ plane of each proximal finger, index to pinky.
// X runs along the finger. Mirror Z for the opposite glove.
#[rustfmt::skip]
const RIDGES: [[[f32; 2]; 5]; 4] = [
    [[-0.54,  0.41], [-0.71,  0.30], [-0.82,  0.10], [-0.85, -0.15], [-0.84, -0.38]],
    [[-0.82,  0.22], [-0.91,  0.06], [-0.94, -0.12], [-0.91, -0.31], [-0.81, -0.46]],
    [[-0.85,  0.03], [-0.86, -0.13], [-0.83, -0.30], [-0.78, -0.46], [-0.67, -0.57]],
    [[-0.77, -0.06], [-0.74, -0.23], [-0.67, -0.41], [-0.55, -0.56], [-0.37, -0.65]],
];

pub(super) fn sculpt(vertices: &mut Vec<Vertex>, indices: &mut Vec<u16>, source_ids: &[usize]) {
    for (v, id) in vertices.iter_mut().zip(source_ids) {
        for (edge, mirror) in [(RIGHT, 1.0), (LEFT, -1.0)] {
            if let Some(i) = edge.iter().position(|k| k == id) {
                let [x, y, z] = CORNERS[i];
                v.position = [x, y, z * mirror];
                let side = [1.0, 0.0, 0.0, 0.0, -1.0][i];
                v.normal = Vec3::new(-0.15, -0.75, side * mirror).normalize().into();
            }
        }
    }

    // Only visit the original faces. Each affected face becomes a fan with
    // the same winding and the same vertex opposite the sculpted edge.
    for start in (0..indices.len()).step_by(3) {
        let tri = [0, 1, 2].map(|i| indices[start + i]);
        let ids = tri.map(|v| source_ids[v as usize]);
        for (edge, mirror) in [(RIGHT, 1.0), (LEFT, -1.0)] {
            for (finger, pair) in edge.windows(2).enumerate() {
                let Some(a) = ids.iter().position(|&id| id == pair[0]) else {
                    continue;
                };
                let Some(b) = ids.iter().position(|&id| id == pair[1]) else {
                    continue;
                };
                let left = vertices[tri[a] as usize];
                let right = vertices[tri[b] as usize];
                let profile = RIDGES[finger];
                let mut face = tri;
                for (i, [y, z]) in profile.into_iter().enumerate() {
                    let t = (i + 1) as f32 / (profile.len() + 1) as f32;
                    let side = (0.5 - t) * 1.45;
                    let normal = Vec3::new(-0.45, -1.0, side * mirror).normalize();
                    let next = u16::try_from(vertices.len()).unwrap();
                    vertices.push(Vertex {
                        position: [CORNERS[finger + 1][0], y, z * mirror],
                        normal: normal.into(),
                        uv: Vec2::from(left.uv).lerp(right.uv.into(), t).into(),
                        ..right
                    });
                    face[b] = next;
                    indices.extend(face);
                    face[a] = next;
                }
                indices[start + a] = face[a];
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knuckles_share_the_same_rig_on_both_sides_of_each_seam() {
        let (vertices, _) = super::super::mesh();
        for (first_bone, mirror) in [(6, 1.0), (24, -1.0)] {
            for (finger, ridge) in RIDGES.iter().enumerate() {
                for &[y, z] in ridge {
                    let point = [CORNERS[finger + 1][0], y, z * mirror];
                    let mut layers = [false; 2];
                    for v in vertices.iter().filter(|v| v.position == point) {
                        assert_eq!(v.bone, first_bone + 3 * finger as u32);
                        layers[v.layer as usize] = true;
                    }
                    assert_eq!(layers, [true, true]);
                }
            }
        }
    }
}
