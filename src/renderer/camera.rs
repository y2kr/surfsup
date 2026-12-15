use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct CameraUniform {
    pub view_proj: [[f32; 4]; 4],
    pub camera_pos: [f32; 4],
}

impl Default for CameraUniform {
    fn default() -> Self {
        Self::identity()
    }
}

impl CameraUniform {
    pub fn identity() -> Self {
        Self {
            view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            camera_pos: [0.0, 0.0, 0.0, 1.0],
        }
    }

    pub fn from_player(
        eye_pos: Vec3,
        yaw_deg: f32,
        pitch_deg: f32,
        fov_y_deg: f32,
        aspect: f32,
    ) -> Self {
        let (forward, _right, _up) = crate::physics::angle_vectors(yaw_deg, pitch_deg);
        let view = Mat4::look_to_rh(eye_pos, forward, Vec3::Z);
        let proj = Mat4::perspective_rh(fov_y_deg.to_radians(), aspect.max(0.01), 2.0, 20000.0);
        let view_proj = proj * view;

        Self {
            view_proj: view_proj.to_cols_array_2d(),
            camera_pos: [eye_pos.x, eye_pos.y, eye_pos.z, 1.0],
        }
    }
}
