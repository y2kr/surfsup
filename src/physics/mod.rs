pub mod bvh;
pub mod movement;
pub mod trace;

use crate::level::Aabb;
use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum TickRate {
    #[default]
    Tick66,
    Tick100,
}

impl TickRate {
    pub const ALL: [Self; 2] = [Self::Tick66, Self::Tick100];

    #[inline]
    pub const fn interval(self) -> f32 {
        match self {
            Self::Tick66 => constants::TICK_INTERVAL,
            Self::Tick100 => constants::TICK_INTERVAL_100,
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Tick66 => "66 TICK",
            Self::Tick100 => "100 TICK",
        }
    }

    #[inline]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Tick66 => "66",
            Self::Tick100 => "100",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum MovementRules {
    #[default]
    Local,
    Surf,
}

impl MovementRules {
    pub fn air_acceleration(self, interval: f32) -> f32 {
        if self == Self::Surf && interval == TickRate::Tick100.interval() {
            800.0
        } else {
            constants::SV_AIRACCELERATE
        }
    }

    pub fn record_key(self, level: &str, rate: TickRate) -> String {
        match (self, rate) {
            (Self::Local, TickRate::Tick66) => level.to_owned(),
            (Self::Local, TickRate::Tick100) => format!("{level}:local:100"),
            (Self::Surf, _) => format!("{level}:surf:{}", rate.short_label()),
        }
    }
}

pub mod constants {
    use glam::Vec3;

    // 66-tick Counter-Strike: Source interval_per_tick (66.666... Hz) and 100-tick (100 Hz)
    pub const TICK_INTERVAL: f32 = 0.015;
    pub const TICK_INTERVAL_100: f32 = 0.010;
    pub const TICK_RATE: f64 = 1.0 / 0.015;

    // Local CS:S surf_kitsune server ConVars
    pub const SV_GRAVITY: f32 = 800.0;
    pub const SV_ACCELERATE: f32 = 5.0;
    pub const SV_AIRACCELERATE: f32 = 150.0;
    pub const SV_FRICTION: f32 = 4.0;
    pub const SV_STOPSPEED: f32 = 75.0;
    pub const SV_MAXSPEED: f32 = 320.0;
    pub const SV_MAXVELOCITY: f32 = 3500.0;
    pub const SV_STEPSIZE: f32 = 18.0;
    pub const SV_BOUNCE: f32 = 0.0;

    // Client input speed scales (in_main.cpp) & CS:S local run speed (250 u/s)
    pub const CL_FORWARDSPEED: f32 = 400.0;
    pub const CL_SIDESPEED: f32 = 400.0;
    pub const PLAYER_MAX_SPEED: f32 = 250.0;
    pub const AIR_SPEED_CAP: f32 = 30.0;

    // CS:S jump impulse: sqrt(2.0 * 57.0 * 800.0) = 301.99337741 (CCSGameMovement::CheckJumpButton)
    pub const JUMP_IMPULSE: f32 = 301.99338;

    // Source Engine collision & grounding thresholds (gamemovement.cpp / cmodel.cpp)
    pub const WALKABLE_NORMAL_Z: f32 = 0.7;
    pub const NON_JUMP_VELOCITY: f32 = 140.0;
    pub const OPTIMIZED_GROUND_VEL_Z: f32 = 250.0;
    pub const DIST_EPSILON: f32 = 0.03125;
    pub const COORD_RESOLUTION: f32 = 0.03125;
    pub const STOP_EPSILON: f32 = 0.1;
    pub const OVERBOUNCE: f32 = 1.0;

    // Counter-Strike: Source g_CSViewVectors (cs_gamerules.cpp)
    // Stand hull: 32x32x62, eye height: 64
    // Duck hull:  32x32x45, eye height: 47
    pub const HULL_STAND_MINS: Vec3 = Vec3::new(-16.0, -16.0, 0.0);
    pub const HULL_STAND_MAXS: Vec3 = Vec3::new(16.0, 16.0, 62.0);
    pub const EYE_HEIGHT_STAND: f32 = 64.0;

    pub const HULL_DUCK_MINS: Vec3 = Vec3::new(-16.0, -16.0, 0.0);
    pub const HULL_DUCK_MAXS: Vec3 = Vec3::new(16.0, 16.0, 45.0);
    pub const EYE_HEIGHT_DUCK: f32 = 47.0;

    // CS:S midair duck origin shift: (62 - 45) * 0.5 = 8.5 units
    pub const DUCK_HULL_DELTA: f32 = (HULL_STAND_MAXS.z - HULL_DUCK_MAXS.z) * 0.5;

    // Ducking timers (shareddefs.h / gamemovement.h) and speed crop (cs_gamemovement.cpp)
    pub const GAMEMOVEMENT_DUCK_TIME: f32 = 1000.0; // ms
    pub const TIME_TO_DUCK: f32 = 0.4;              // s
    pub const TIME_TO_UNDUCK: f32 = 0.2;            // s
    pub const CS_PLAYER_SPEED_DUCK_MODIFIER: f32 = 0.34;

    // KSF standard start-zone pre-speed cap
    pub const START_ZONE_SPEED_CAP: f32 = 350.0;

    // Exact Source mouse sensitivity multipliers (in_mouse.cpp)
    pub const M_YAW: f32 = 0.022;
    pub const M_PITCH: f32 = 0.022;
}

#[cfg_attr(feature = "hot-reload", derive(Serialize, Deserialize))]
#[derive(Debug, Clone)]
pub struct PlayerState {
    pub origin: Vec3,
    pub velocity: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
    pub ducked: bool,
    pub ducking: bool,
    pub duck_time_ms: f32,
    pub view_offset_z: f32,
    pub surface_friction: f32,
    pub old_duck_button: bool,
    pub old_jump_button: bool,
    pub needs_categorize: bool,
    pub on_ramp: bool,
    pub ramp_normal: Vec3,
    #[cfg_attr(feature = "hot-reload", serde(default = "default_gravity_scale"))]
    pub gravity_scale: f32,
    #[cfg_attr(feature = "hot-reload", serde(default))]
    pub in_water: bool,
    #[cfg_attr(feature = "hot-reload", serde(default))]
    pub base_velocity: Vec3,
    #[cfg_attr(feature = "hot-reload", serde(default))]
    pub has_base_velocity: bool,
}

#[cfg(feature = "hot-reload")]
fn default_gravity_scale() -> f32 {
    1.0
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
            ducking: false,
            duck_time_ms: 0.0,
            view_offset_z: constants::EYE_HEIGHT_STAND,
            surface_friction: 1.0,
            old_duck_button: false,
            old_jump_button: false,
            needs_categorize: true,
            on_ramp: false,
            ramp_normal: Vec3::ZERO,
            gravity_scale: 1.0,
            in_water: false,
            base_velocity: Vec3::ZERO,
            has_base_velocity: false,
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

    #[inline]
    pub fn speed_3d(&self) -> f32 {
        self.velocity.length()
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
    pub surface_friction: f32,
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
            surface_friction: 1.0,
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
