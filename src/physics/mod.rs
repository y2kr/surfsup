pub mod movement;
pub mod trace;

use crate::level::Aabb;
use glam::Vec3;

pub mod constants {
    use glam::Vec3;

    pub const TICK_INTERVAL: f32 = 0.015;
    pub const TICK_RATE: f64 = 1.0 / 0.015;

    pub const SV_GRAVITY: f32 = 800.0;
    pub const SV_ACCELERATE: f32 = 10.0;
    pub const SV_AIRACCELERATE: f32 = 150.0;
    pub const SV_FRICTION: f32 = 4.0;
    pub const SV_STOPSPEED: f32 = 100.0;
    pub const SV_MAXSPEED: f32 = 320.0;
    pub const SV_MAXVELOCITY: f32 = 3500.0;
    pub const SV_STEPSIZE: f32 = 18.0;

    pub const PLAYER_MAX_SPEED: f32 = 250.0;
    pub const AIR_SPEED_CAP: f32 = 30.0;
    pub const JUMP_IMPULSE: f32 = 268.32816;

    pub const WALKABLE_NORMAL_Z: f32 = 0.7;
    pub const DIST_EPSILON: f32 = 0.03125;
    pub const OVERBOUNCE: f32 = 1.0;

    pub const HULL_STAND_MINS: Vec3 = Vec3::new(-16.0, -16.0, 0.0);
    pub const HULL_STAND_MAXS: Vec3 = Vec3::new(16.0, 16.0, 72.0);
    pub const EYE_HEIGHT_STAND: f32 = 64.0;

    pub const HULL_DUCK_MINS: Vec3 = Vec3::new(-16.0, -16.0, 0.0);
    pub const HULL_DUCK_MAXS: Vec3 = Vec3::new(16.0, 16.0, 54.0);
    pub const EYE_HEIGHT_DUCK: f32 = 46.0;

    pub const DUCK_HULL_DELTA: f32 = 18.0;

    pub const START_ZONE_SPEED_CAP: f32 = 350.0;

    pub const M_YAW: f32 = 0.022;
    pub const M_PITCH: f32 = 0.022;
}

#[derive(Debug, Clone)]
pub struct PlayerState {
    pub origin: Vec3,
    pub velocity: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
    pub ducked: bool,
    pub view_offset_z: f32,
    pub on_ramp: bool,
    pub ramp_normal: Vec3,
}

impl PlayerState {
    pub fn spawn_at(origin: Vec3, yaw: f32) -> Self {
        Self {
            origin,
            velocity: Vec3::ZERO,
            yaw,
            pitch: 0.0,
            on_ground: false,
            ducked: false,
            view_offset_z: constants::EYE_HEIGHT_STAND,
            on_ramp: false,
            ramp_normal: Vec3::ZERO,
        }
    }

    #[inline]
    pub fn hull_mins(&self) -> Vec3 {
        if self.ducked {
            constants::HULL_DUCK_MINS
        } else {
            constants::HULL_STAND_MINS
        }
    }

    #[inline]
    pub fn hull_maxs(&self) -> Vec3 {
        if self.ducked {
            constants::HULL_DUCK_MAXS
        } else {
            constants::HULL_STAND_MAXS
        }
    }

    #[inline]
    pub fn world_aabb(&self) -> Aabb {
        Aabb::new(self.origin + self.hull_mins(), self.origin + self.hull_maxs())
    }

    #[inline]
    pub fn eye_position(&self) -> Vec3 {
        self.origin + Vec3::new(0.0, 0.0, self.view_offset_z)
    }

    #[inline]
    pub fn horizontal_speed(&self) -> f32 {
        (self.velocity.x * self.velocity.x + self.velocity.y * self.velocity.y).sqrt()
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct InputCmd {
    pub forward_move: f32,
    pub side_move: f32,
    pub jump: bool,
    pub duck: bool,
    pub turn_left: bool,
    pub turn_right: bool,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct TraceResult {
    pub fraction: f32,
    pub end_pos: Vec3,
    pub plane_normal: Vec3,
    pub plane_dist: f32,
    pub start_solid: bool,
    pub all_solid: bool,
}

impl TraceResult {
    pub fn clear(end_pos: Vec3) -> Self {
        Self {
            fraction: 1.0,
            end_pos,
            plane_normal: Vec3::ZERO,
            plane_dist: 0.0,
            start_solid: false,
            all_solid: false,
        }
    }

    #[inline]
    pub fn did_hit(&self) -> bool {
        self.fraction < 1.0 || self.start_solid
    }
}

pub fn angle_vectors(yaw_deg: f32, pitch_deg: f32) -> (Vec3, Vec3, Vec3) {
    let yaw = yaw_deg.to_radians();
    let pitch = pitch_deg.to_radians();

    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();

    let forward = Vec3::new(cp * cy, cp * sy, -sp);
    let right = Vec3::new(sy, -cy, 0.0);
    let up = Vec3::new(sp * cy, sp * sy, cp);

    (forward, right, up)
}
