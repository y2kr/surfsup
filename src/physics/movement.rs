use crate::level::SolidBrush;
use crate::physics::constants::{
    AIR_SPEED_CAP, CL_FORWARDSPEED, CL_SIDESPEED, COORD_RESOLUTION, CS_PLAYER_SPEED_DUCK_MODIFIER,
    DIST_EPSILON, DUCK_HULL_DELTA, EYE_HEIGHT_DUCK, EYE_HEIGHT_STAND, GAMEMOVEMENT_DUCK_TIME,
    HULL_DUCK_MINS, HULL_STAND_MAXS, HULL_STAND_MINS, JUMP_IMPULSE, NON_JUMP_VELOCITY,
    OPTIMIZED_GROUND_VEL_Z, OVERBOUNCE, PLAYER_MAX_SPEED, STOP_EPSILON, SV_ACCELERATE,
    SV_BOUNCE, SV_FRICTION, SV_GRAVITY, SV_MAXSPEED, SV_MAXVELOCITY, SV_STEPSIZE,
    SV_STOPSPEED, TICK_INTERVAL, TIME_TO_DUCK, TIME_TO_UNDUCK, WALKABLE_NORMAL_Z,
};
use crate::physics::bvh::BrushBvh;
#[cfg(test)]
use crate::physics::trace::trace_box;
use crate::physics::trace::WorldCollision;
use crate::physics::{angle_vectors, InputCmd, MovementRules, PlayerState, TraceResult};
use glam::Vec3;

// The normal build expands directly to the original constant or rules expression.
macro_rules! tuned {
    ($field:ident, $default:expr) => {{
        #[cfg(feature = "hot-reload")]
        {
            crate::hot_reload::PHYSICS.get().$field.unwrap_or_else(|| $default)
        }
        #[cfg(not(feature = "hot-reload"))]
        {
            $default
        }
    }};
}

const MAX_BUMPS: usize = 8;

// Retain each sweep up to the point of impact. A straight line from the start
// to the end of a slide can miss a trigger or cut across a solid corner.
#[derive(Clone, Copy, Default)]
pub(crate) struct Sweep {
    pub start: Vec3,
    pub end: Vec3,
    pub velocity: Vec3,
}

#[derive(Default)]
pub(crate) struct MovementPath {
    sweeps: [Sweep; MAX_BUMPS + 1],
    len: usize,
    landing: Option<TraceResult>,
    uphill_speed: Option<Vec3>,
}

impl MovementPath {
    fn push(&mut self, start: Vec3, end: Vec3, velocity: Vec3) {
        self.sweeps[self.len] = Sweep { start, end, velocity };
        self.len += 1;
    }

    pub fn sweeps(&self) -> &[Sweep] {
        &self.sweeps[..self.len]
    }
}

const MAX_CLIP_PLANES: usize = 5;
const RAMP_INITIAL_RETRACE_LENGTH: f32 = 0.2;

/// Per-tick movement data matching Source Engine's `CMoveData`.
#[derive(Debug, Clone, Copy)]
struct MoveData {
    rules: MovementRules,
    forward_move: f32,
    side_move: f32,
    max_speed: f32,
    speed_cropped_duck: bool,
}

/// Executes one 66-tick Counter-Strike: Source movement step (`CGameMovement::ProcessMovement`).
pub fn step_player(player: &mut PlayerState, brushes: &[SolidBrush], cmd: InputCmd) {
    step_player_with_dt(player, brushes, cmd, TICK_INTERVAL);
}

/// Executes one movement step at an explicit tick interval using an optional BVH accelerator.
pub fn step_player_with_bvh_and_dt(
    player: &mut PlayerState,
    brushes: &[SolidBrush],
    bvh: Option<&BrushBvh>,
    cmd: InputCmd,
    tick_interval: f32,
) {
    step_player_world(
        player, WorldCollision::new(brushes, bvh), cmd, tick_interval, MovementRules::Local,
    );
}

/// Executes one Source Engine movement step (`CGameMovement::ProcessMovement`) at the given
/// tick interval (`0.015` for 66-tick competitive surf, `0.010` for 100-tick surf).
pub fn step_player_with_dt(
    player: &mut PlayerState,
    brushes: &[SolidBrush],
    cmd: InputCmd,
    tick_interval: f32,
) {
    step_player_with_bvh_and_dt(player, brushes, None, cmd, tick_interval);
}

pub(crate) fn step_player_world(
    player: &mut PlayerState,
    brushes: WorldCollision<'_>,
    cmd: InputCmd,
    tick_interval: f32,
    rules: MovementRules,
) -> MovementPath {
    player.yaw = normalize_yaw(cmd.yaw);
    player.pitch = cmd.pitch.clamp(-89.0, 89.0);
    player.on_ramp = false;
    player.ramp_normal = Vec3::ZERO;

    let mut mv = MoveData {
        rules,
        forward_move: cmd.forward_move.clamp(-1.0, 1.0) * CL_FORWARDSPEED,
        side_move: cmd.side_move.clamp(-1.0, 1.0) * CL_SIDESPEED,
        max_speed: SV_MAXSPEED,
        speed_cropped_duck: false,
    };

    // CPlayerMove::CheckMovingGround (player_command.cpp):
    // Convert lingering base_velocity into permanent velocity once the player leaves a push/conveyor.
    check_moving_ground(player, tick_interval);

    // CGameMovement::PlayerMove
    check_parameters(player, &mut mv);
    reduce_timers(player, tick_interval);

    if check_stuck(player, brushes) {
        finish_move(player, &cmd);
        return MovementPath::default();
    }

    // sv_optimizedmovement = 1 (gamemovement.cpp:4604-4616):
    // Only run pre-move CategorizePosition when externally moved (spawn/teleport);
    // otherwise preserve m_surfaceFriction from previous tick's CategorizePosition.
    if player.needs_categorize {
        categorize_position(player, brushes);
        player.needs_categorize = false;
    } else if player.velocity.z > OPTIMIZED_GROUND_VEL_Z {
        player.on_ground = false;
    }

    duck(player, brushes, &mut mv, cmd.duck);

    let path = full_walk_move(player, brushes, &mv, &cmd, tick_interval);
    finish_move(player, &cmd);
    path
}

#[inline]
fn normalize_yaw(mut yaw: f32) -> f32 {
    if !yaw.is_finite() {
        return 0.0;
    }
    while yaw > 180.0 {
        yaw -= 360.0;
    }
    while yaw < -180.0 {
        yaw += 360.0;
    }
    yaw
}

/// `CPlayerMove::CheckMovingGround` (`player_command.cpp` / `prediction.cpp`).
/// Converts environmental `base_velocity` (from `trigger_push` / conveyors) into permanent
/// player velocity on the first tick `FL_BASEVELOCITY` is no longer refreshed.
fn check_moving_ground(player: &mut PlayerState, tick_interval: f32) {
    if !player.has_base_velocity && player.base_velocity != Vec3::ZERO {
        player.velocity += player.base_velocity * (1.0 + tick_interval * 0.5);
        player.base_velocity = Vec3::ZERO;
    }
    player.has_base_velocity = false;
}

/// `CGameMovement::CheckParameters` (`gamemovement.cpp:981-1086`).
fn check_parameters(player: &mut PlayerState, mv: &mut MoveData) {
    let max_speed = PLAYER_MAX_SPEED.min(mv.max_speed);
    mv.max_speed = max_speed;

    let spd = mv.forward_move * mv.forward_move + mv.side_move * mv.side_move;
    if spd != 0.0 && spd > mv.max_speed * mv.max_speed {
        let ratio = mv.max_speed / spd.sqrt();
        mv.forward_move *= ratio;
        mv.side_move *= ratio;
    }

    if player.yaw > 180.0 {
        player.yaw -= 360.0;
    }
}

/// `CGameMovement::ReduceTimers` (`gamemovement.cpp:1088-1124`).
fn reduce_timers(player: &mut PlayerState, tick_interval: f32) {
    let frame_msec = 1000.0 * tick_interval;
    if player.duck_time_ms > 0.0 {
        player.duck_time_ms = (player.duck_time_ms - frame_msec).max(0.0);
    }
}

/// `CGameMovement::FinishMove` (`gamemovement.cpp:1197-1201`).
fn finish_move(player: &mut PlayerState, cmd: &InputCmd) {
    player.old_duck_button = cmd.duck;
    player.old_jump_button = cmd.jump;
}

/// `CGameMovement::CheckVelocity` (`gamemovement.cpp:3048-3086`).
fn check_velocity(player: &mut PlayerState) {
    if !player.velocity.x.is_finite() {
        player.velocity.x = 0.0;
    }
    if !player.velocity.y.is_finite() {
        player.velocity.y = 0.0;
    }
    if !player.velocity.z.is_finite() {
        player.velocity.z = 0.0;
    }
    if !player.origin.is_finite() {
        player.origin = Vec3::ZERO;
    }

    player.velocity.x = player.velocity.x.clamp(-SV_MAXVELOCITY, SV_MAXVELOCITY);
    player.velocity.y = player.velocity.y.clamp(-SV_MAXVELOCITY, SV_MAXVELOCITY);
    player.velocity.z = player.velocity.z.clamp(-SV_MAXVELOCITY, SV_MAXVELOCITY);
}

/// Lightweight unstuck recovery (`CGameMovement::CheckStuck`, `gamemovement.cpp:3384-3470`).
fn check_stuck(player: &mut PlayerState, brushes: WorldCollision<'_>) -> bool {
    let mins = player.hull_mins();
    let maxs = player.hull_maxs();
    let tr = brushes.trace(player.origin, player.origin, mins, maxs);
    if !tr.start_solid {
        return false;
    }

    const OFFSETS: [Vec3; 12] = [
        Vec3::new(0.0, 0.0, 0.125),
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::new(0.0, 0.0, 2.0),
        Vec3::new(0.0, 0.0, -0.125),
        Vec3::new(0.125, 0.0, 0.0),
        Vec3::new(-0.125, 0.0, 0.0),
        Vec3::new(0.0, 0.125, 0.0),
        Vec3::new(0.0, -0.125, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, -1.0, 0.0),
    ];

    for offset in OFFSETS {
        let candidate = player.origin + offset;
        if !brushes.trace(candidate, candidate, mins, maxs).start_solid {
            player.origin = candidate;
            return false;
        }
    }

    player.velocity = Vec3::ZERO;
    player.base_velocity = Vec3::ZERO;
    player.has_base_velocity = false;
    true
}

/// `SimpleSpline` ease-in/ease-out curve (`mathlib.h` / `gamemovement.cpp:4032-4041`).
#[inline]
fn simple_spline(value: f32) -> f32 {
    let v = value.clamp(0.0, 1.0);
    let v2 = v * v;
    3.0 * v2 - 2.0 * v2 * v
}

/// `CGameMovement::SetDuckedEyeOffset` (`gamemovement.cpp:4285-4298`).
fn set_ducked_eye_offset(player: &mut PlayerState, duck_fraction: f32) {
    let f_more = HULL_DUCK_MINS.z - HULL_STAND_MINS.z;
    player.view_offset_z = ((EYE_HEIGHT_DUCK - f_more) * duck_fraction)
        + (EYE_HEIGHT_STAND * (1.0 - duck_fraction));
}

/// `CCSGameMovement::HandleDuckingSpeedCrop` (`cs_gamemovement.cpp` / `gamemovement.cpp:4306-4316`).
/// In CS:S, crouching crops movement input by `0.34` (`CS_PLAYER_SPEED_DUCK_MODIFIER`)
/// whenever `FL_DUCKING` is active.
fn handle_ducking_speed_crop(player: &PlayerState, mv: &mut MoveData) {
    if !mv.speed_cropped_duck && player.ducked {
        mv.forward_move *= CS_PLAYER_SPEED_DUCK_MODIFIER;
        mv.side_move *= CS_PLAYER_SPEED_DUCK_MODIFIER;
        mv.speed_cropped_duck = true;
    }
}

/// `CGameMovement::FixPlayerCrouchStuck` (`gamemovement.cpp:4047-4072`).
fn fix_player_crouch_stuck(player: &mut PlayerState, brushes: WorldCollision<'_>, upward: bool) {
    let mins = player.hull_mins();
    let maxs = player.hull_maxs();
    if !brushes.trace(player.origin, player.origin, mins, maxs).start_solid {
        return;
    }

    let direction = if upward { 1.0 } else { 0.0 };
    let saved = player.origin;
    for _ in 0..36 {
        player.origin.z += direction;
        if !brushes.trace(player.origin, player.origin, mins, maxs).start_solid {
            return;
        }
    }
    player.origin = saved;
}

/// `CGameMovement::CanUnduck` (`gamemovement.cpp:4074-4108`) with CS:S `0.5 * hull_delta`.
fn can_unduck(player: &PlayerState, brushes: WorldCollision<'_>) -> bool {
    let mut new_origin = player.origin;
    if player.on_ground {
        new_origin += HULL_DUCK_MINS - HULL_STAND_MINS;
    } else if player.ducked {
        new_origin.z -= DUCK_HULL_DELTA;
    }

    let tr = brushes.trace(
        player.origin,
        new_origin,
        HULL_STAND_MINS,
        HULL_STAND_MAXS,
    );
    !(tr.start_solid || tr.fraction != 1.0)
}

/// `CGameMovement::FinishDuck` (`gamemovement.cpp:4215-4253`) with CS:S `0.5 * hull_delta`.
fn finish_duck(player: &mut PlayerState, brushes: WorldCollision<'_>) {
    if player.ducked {
        return;
    }

    player.ducked = true;
    player.ducking = false;
    player.view_offset_z = EYE_HEIGHT_DUCK;

    if player.on_ground {
        player.origin -= HULL_DUCK_MINS - HULL_STAND_MINS;
    } else {
        player.origin.z += DUCK_HULL_DELTA;
    }

    fix_player_crouch_stuck(player, brushes, true);
    categorize_position(player, brushes);
}

/// `CGameMovement::FinishUnDuck` (`gamemovement.cpp:4113-4152`) with CS:S `0.5 * hull_delta`.
fn finish_unduck(player: &mut PlayerState, brushes: WorldCollision<'_>) {
    let mut new_origin = player.origin;
    if player.on_ground {
        new_origin += HULL_DUCK_MINS - HULL_STAND_MINS;
    } else if player.ducked {
        new_origin.z -= DUCK_HULL_DELTA;
    }

    player.ducked = false;
    player.ducking = false;
    player.view_offset_z = EYE_HEIGHT_STAND;
    player.duck_time_ms = 0.0;
    player.origin = new_origin;

    categorize_position(player, brushes);
}

/// `CGameMovement::Duck` (`gamemovement.cpp:4348-4563`).
fn duck(player: &mut PlayerState, brushes: WorldCollision<'_>, mv: &mut MoveData, want_duck: bool) {
    let buttons_changed = player.old_duck_button ^ want_duck;
    let buttons_pressed = buttons_changed && want_duck;
    let buttons_released = buttons_changed && player.old_duck_button;

    let b_in_air = !player.on_ground;
    let b_in_duck = player.ducked;

    player.old_duck_button = want_duck;

    handle_ducking_speed_crop(player, mv);

    if want_duck || player.ducking || b_in_duck {
        if want_duck {
            if buttons_pressed && !b_in_duck {
                player.duck_time_ms = GAMEMOVEMENT_DUCK_TIME;
                player.ducking = true;
            }

            if player.ducking {
                let duck_ms = (GAMEMOVEMENT_DUCK_TIME - player.duck_time_ms).max(0.0);
                let duck_secs = duck_ms * 0.001;

                if duck_secs > TIME_TO_DUCK || b_in_duck || b_in_air {
                    finish_duck(player, brushes);
                } else {
                    let frac = simple_spline(duck_secs / TIME_TO_DUCK);
                    set_ducked_eye_offset(player, frac);
                }
            }
        } else {
            if buttons_released {
                if b_in_duck {
                    player.duck_time_ms = GAMEMOVEMENT_DUCK_TIME;
                } else if player.ducking && !player.ducked {
                    // Invert remaining time if crouch was released mid-transition.
                    let unduck_ms = 1000.0 * TIME_TO_UNDUCK;
                    let duck_ms = 1000.0 * TIME_TO_DUCK;
                    let elapsed_ms = GAMEMOVEMENT_DUCK_TIME - player.duck_time_ms;
                    let frac_ducked = elapsed_ms / duck_ms;
                    let remaining_unduck_ms = frac_ducked * unduck_ms;
                    player.duck_time_ms =
                        GAMEMOVEMENT_DUCK_TIME - unduck_ms + remaining_unduck_ms;
                }
            }

            if can_unduck(player, brushes) {
                if player.ducking || player.ducked {
                    let duck_ms = (GAMEMOVEMENT_DUCK_TIME - player.duck_time_ms).max(0.0);
                    let duck_secs = duck_ms * 0.001;

                    if duck_secs > TIME_TO_UNDUCK || b_in_air {
                        finish_unduck(player, brushes);
                    } else {
                        let frac = simple_spline(1.0 - (duck_secs / TIME_TO_UNDUCK));
                        set_ducked_eye_offset(player, frac);
                        player.ducking = true;
                    }
                }
            } else if player.duck_time_ms != GAMEMOVEMENT_DUCK_TIME {
                set_ducked_eye_offset(player, 1.0);
                player.duck_time_ms = GAMEMOVEMENT_DUCK_TIME;
                player.ducked = true;
                player.ducking = false;
            }
        }
    } else if (player.view_offset_z - EYE_HEIGHT_STAND).abs() > 0.1 {
        set_ducked_eye_offset(player, 0.0);
    }
}

/// `CGameMovement::FullWalkMove` (`gamemovement.cpp:2023-2139`).
fn full_walk_move(
    player: &mut PlayerState,
    brushes: WorldCollision<'_>,
    mv: &MoveData,
    cmd: &InputCmd,
    tick_interval: f32,
) -> MovementPath {
    if player.in_water {
        // Source-style water drag & swimming (allows holding Jump to swim up cleanly)
        let drag = (1.0 - 1.2 * tick_interval).max(0.0);
        player.velocity *= drag;
        if cmd.jump {
            player.velocity.z = player.velocity.z.max(160.0);
        }
    }

    start_gravity(player, tick_interval);

    if cmd.jump {
        check_jump_button(player, tick_interval, mv.rules);
    } else {
        player.old_jump_button = false;
    }

    if player.on_ground {
        player.velocity.z = 0.0;
        friction(player, tick_interval);
    }

    check_velocity(player);

    let airborne = !player.on_ground;
    let mut path = MovementPath::default();
    if airborne {
        air_move(player, brushes, mv, tick_interval, &mut path);
    } else {
        let start = player.origin;
        walk_move(player, brushes, mv, tick_interval);
        path.push(start, player.origin, player.velocity);
    }

    let incoming = player.velocity;
    let ground = categorize_position(player, brushes);
    if airborne && mv.rules == MovementRules::Surf {
        resolve_surf_landing(player, &mut path, ground, incoming, cmd.jump);
    }

    // A portal reached mid-sweep bypasses any later wall impact, but still
    // receives the second half of this tick's gravity.
    if airborne {
        for sweep in &mut path.sweeps[..path.len] {
            sweep.velocity.z = (sweep.velocity.z - tuned!(gravity, SV_GRAVITY) * 0.5 * tick_interval)
                .max(-SV_MAXVELOCITY);
        }
    }
    check_velocity(player);

    finish_gravity(player, tick_interval);

    if player.on_ground {
        player.velocity.z = 0.0;
    }
    path
}

// Ground categorization can happen up to two units before physical contact.
// Treat a downhill landing the same on either side of that tick boundary.
fn resolve_surf_landing(
    player: &mut PlayerState,
    path: &mut MovementPath,
    ground: Option<TraceResult>,
    incoming: Vec3,
    jump: bool,
) {
    if let Some(hit) = ground {
        if jump && let Some(uphill) = path.uphill_speed {
            player.velocity = uphill;
        }
        if path.landing.is_none() && incoming.z < 0.0 {
            let normal = hit.plane_normal;
            if incoming.dot(normal) < 0.0 {
                let slide = clip_velocity(incoming, normal, OVERBOUNCE);
                if slide.truncate().length_squared() > incoming.truncate().length_squared() {
                    player.velocity = slide.with_z(0.0);
                }
            }
            // Include the gap under the feet when checking thin floor triggers.
            path.push(player.origin, hit.end_pos, incoming);
        }
    } else if jump && incoming.z.abs() <= STOP_EPSILON {
        // Contact near a trailing edge can end outside the ground probe.
        // Keep the jump opportunity for the next command only.
        if let Some(hit) = path.landing {
            player.on_ground = true;
            player.surface_friction = hit.surface_friction;
        }
    }
}

/// `CGameMovement::StartGravity` (`gamemovement.cpp:1246-1265`).
fn start_gravity(player: &mut PlayerState, tick_interval: f32) {
    let g_scale = if player.in_water {
        player.gravity_scale * 0.25
    } else {
        player.gravity_scale
    };
    player.velocity.z -= tuned!(gravity, SV_GRAVITY) * g_scale * 0.5 * tick_interval;
    player.velocity.z += player.base_velocity.z * tick_interval;
    player.base_velocity.z = 0.0;
    check_velocity(player);
}

/// `CGameMovement::FinishGravity` (`gamemovement.cpp:1682-1698`).
fn finish_gravity(player: &mut PlayerState, tick_interval: f32) {
    let g_scale = if player.in_water {
        player.gravity_scale * 0.25
    } else {
        player.gravity_scale
    };
    player.velocity.z -= tuned!(gravity, SV_GRAVITY) * g_scale * tick_interval * 0.5;
    check_velocity(player);
}

/// `CCSGameMovement::CheckJumpButton` (`gamemovement.cpp:2352-2528`).
fn check_jump_button(player: &mut PlayerState, tick_interval: f32, rules: MovementRules) -> bool {
    if !player.on_ground {
        player.old_jump_button = true;
        return false;
    }

    if rules == MovementRules::Local && player.old_jump_button {
        return false;
    }

    // Cannot jump during unduck transition on ground (gamemovement.cpp:2409).
    if player.ducking && player.ducked {
        return false;
    }

    // sv_enablebunnyhopping 0 limits takeoff speed to 1.2 times max speed.
    let limit = PLAYER_MAX_SPEED * 1.2;
    let speed = player.velocity.length();
    if rules == MovementRules::Local && speed > limit {
        player.velocity *= limit / speed;
    }
    player.on_ground = false;

    // Exact Source/CS:S jump velocity:
    // - Ducking/ducked jump overwrites velocity.z (gives the +6 u/s crouch-jump boost at 66-tick).
    // - Standing jump adds to velocity.z (which already has -0.5*g*dt from StartGravity).
    // - Followed immediately by FinishGravity (-0.5*g*dt), exact Source jump behavior.
    if player.ducking || player.ducked {
        player.velocity.z = tuned!(jump_impulse, JUMP_IMPULSE);
    } else {
        player.velocity.z += tuned!(jump_impulse, JUMP_IMPULSE);
    }

    finish_gravity(player, tick_interval);

    player.old_jump_button = true;
    true
}

/// `CGameMovement::TryTouchGroundInQuadrants` (`gamemovement.cpp:3731-3788`).
fn try_touch_ground_in_quadrants(
    start: Vec3,
    end: Vec3,
    mins_src: Vec3,
    maxs_src: Vec3,
    brushes: WorldCollision<'_>,
    pm: &mut TraceResult,
) {
    let orig_fraction = pm.fraction;
    let orig_end_pos = pm.end_pos;

    let quadrants = [
        // -x, -y
        (
            mins_src,
            Vec3::new(maxs_src.x.min(0.0), maxs_src.y.min(0.0), maxs_src.z),
        ),
        // +x, +y
        (
            Vec3::new(mins_src.x.max(0.0), mins_src.y.max(0.0), mins_src.z),
            maxs_src,
        ),
        // -x, +y
        (
            Vec3::new(mins_src.x, mins_src.y.max(0.0), mins_src.z),
            Vec3::new(maxs_src.x.min(0.0), maxs_src.y, maxs_src.z),
        ),
        // +x, -y
        (
            Vec3::new(mins_src.x.max(0.0), mins_src.y, mins_src.z),
            Vec3::new(maxs_src.x, maxs_src.y.min(0.0), maxs_src.z),
        ),
    ];

    for (q_mins, q_maxs) in quadrants {
        let tr = brushes.trace(start, end, q_mins, q_maxs);
        *pm = tr;
        if tr.fraction < 1.0 && !tr.all_solid && tr.plane_normal.z >= WALKABLE_NORMAL_Z {
            pm.fraction = orig_fraction;
            pm.end_pos = orig_end_pos;
            return;
        }
    }

    pm.fraction = orig_fraction;
    pm.end_pos = orig_end_pos;
}

/// `CGameMovement::CategorizePosition` (`gamemovement.cpp:3794-3913`).
fn categorize_position(player: &mut PlayerState, brushes: WorldCollision<'_>) -> Option<TraceResult> {
    player.surface_friction = 1.0;

    if player.velocity.z > NON_JUMP_VELOCITY {
        player.on_ground = false;
        return None;
    }

    let mins = player.hull_mins();
    let maxs = player.hull_maxs();
    let start = player.origin;
    let end = player.origin - Vec3::new(0.0, 0.0, 2.0);
    let mut pm = brushes.trace(start, end, mins, maxs);

    let full_hit_walkable =
        pm.fraction < 1.0 && !pm.all_solid && pm.plane_normal.z >= WALKABLE_NORMAL_Z;

    if !full_hit_walkable {
        if pm.fraction < 1.0
            && !pm.all_solid
            && pm.plane_normal.z > 0.01
            && pm.plane_normal.z < WALKABLE_NORMAL_Z
            && !player.on_ramp
        {
            player.on_ramp = true;
            player.ramp_normal = pm.plane_normal;
        }

        try_touch_ground_in_quadrants(start, end, mins, maxs, brushes, &mut pm);

        let quad_hit_walkable =
            pm.fraction < 1.0 && !pm.all_solid && pm.plane_normal.z >= WALKABLE_NORMAL_Z;

        if !quad_hit_walkable {
            player.on_ground = false;
            // Exact Source Engine surface friction drop when airborne with 0 < vz <= 140.
            if player.velocity.z > 0.0 {
                player.surface_friction = 0.25;
            }
        } else {
            player.on_ground = true;
            player.velocity.z = 0.0;
        }
    } else {
        player.on_ground = true;
        player.velocity.z = 0.0;
    }
    if player.on_ground {
        player.surface_friction = pm.surface_friction;
        Some(pm)
    } else {
        None
    }
}

fn horizontal_axes(yaw: f32, pitch: f32) -> (Vec3, Vec3) {
    let (forward, right, _) = angle_vectors(yaw, pitch);
    let mut forward_xy = Vec3::new(forward.x, forward.y, 0.0);
    let mut right_xy = Vec3::new(right.x, right.y, 0.0);
    if forward_xy.length_squared() > 1e-8 {
        forward_xy = forward_xy.normalize();
    }
    if right_xy.length_squared() > 1e-8 {
        right_xy = right_xy.normalize();
    }
    (forward_xy, right_xy)
}

fn compute_wish(yaw: f32, pitch: f32, mv: &MoveData) -> (Vec3, f32) {
    let (forward_xy, right_xy) = horizontal_axes(yaw, pitch);
    let wishvel = Vec3::new(
        forward_xy.x * mv.forward_move + right_xy.x * mv.side_move,
        forward_xy.y * mv.forward_move + right_xy.y * mv.side_move,
        0.0,
    );
    let mut wishspeed = wishvel.length();
    let wishdir = if wishspeed > 1e-6 {
        wishvel / wishspeed
    } else {
        Vec3::ZERO
    };
    if wishspeed != 0.0 && wishspeed > mv.max_speed {
        wishspeed = mv.max_speed;
    }
    (wishdir, wishspeed)
}

/// `CGameMovement::Friction` (`gamemovement.cpp:1610-1677`).
fn friction(player: &mut PlayerState, tick_interval: f32) {
    let speed = player.velocity.length();
    if speed < STOP_EPSILON {
        return;
    }

    let mut drop = 0.0;
    if player.on_ground {
        let surface_friction = tuned!(friction, SV_FRICTION) * player.surface_friction;
        let control = if speed < SV_STOPSPEED {
            SV_STOPSPEED
        } else {
            speed
        };
        drop += control * surface_friction * tick_interval;
    }

    let mut new_speed = speed - drop;
    if new_speed < 0.0 {
        new_speed = 0.0;
    }

    if new_speed != speed {
        new_speed /= speed;
        player.velocity *= new_speed;
    }
}

/// `CGameMovement::Accelerate` (`gamemovement.cpp:1820-1852`).
fn accelerate(
    player: &mut PlayerState,
    wishdir: Vec3,
    wishspeed: f32,
    accel: f32,
    tick_interval: f32,
) {
    let current_speed = player.velocity.dot(wishdir);
    let add_speed = wishspeed - current_speed;
    if add_speed <= 0.0 {
        return;
    }
    let mut accel_speed = accel * tick_interval * wishspeed * player.surface_friction;
    if accel_speed > add_speed {
        accel_speed = add_speed;
    }
    player.velocity += wishdir * accel_speed;
}

/// `CGameMovement::AirAccelerate` (`gamemovement.cpp:1705-1746`).
fn air_accelerate(
    player: &mut PlayerState,
    wishdir: Vec3,
    wishspeed: f32,
    accel: f32,
    tick_interval: f32,
) {
    let wishspd = wishspeed.min(tuned!(air_speed_cap, AIR_SPEED_CAP));
    let current_speed = player.velocity.dot(wishdir);
    let add_speed = wishspd - current_speed;
    if add_speed <= 0.0 {
        return;
    }
    let mut accel_speed = accel * wishspeed * tick_interval * player.surface_friction;
    if accel_speed > add_speed {
        accel_speed = add_speed;
    }
    player.velocity += wishdir * accel_speed;
}

/// `CGameMovement::WalkMove` (`gamemovement.cpp:1893-2018`).
fn walk_move(player: &mut PlayerState, brushes: WorldCollision<'_>, mv: &MoveData, tick_interval: f32) {
    let old_ground = player.on_ground;
    let (wishdir, wishspeed) = compute_wish(player.yaw, player.pitch, mv);

    player.velocity.z = 0.0;
    accelerate(player, wishdir, wishspeed, tuned!(acceleration, SV_ACCELERATE), tick_interval);
    player.velocity.z = 0.0;

    // Add in any base velocity to the current velocity (gamemovement.cpp:1933).
    let base_vel = player.base_velocity;
    player.velocity += base_vel;

    let spd = player.velocity.length();
    if spd < 1.0 {
        player.velocity = -base_vel;
        return;
    }

    let dest = Vec3::new(
        player.origin.x + player.velocity.x * tick_interval,
        player.origin.y + player.velocity.y * tick_interval,
        player.origin.z,
    );

    let mins = player.hull_mins();
    let maxs = player.hull_maxs();
    let pm = brushes.trace(player.origin, dest, mins, maxs);

    if pm.fraction == 1.0 {
        player.origin = pm.end_pos;
        stay_on_ground(player, brushes);
        player.velocity -= base_vel;
        return;
    }

    if !old_ground {
        player.velocity -= base_vel;
        return;
    }

    step_move(player, brushes, dest, pm, tick_interval);
    stay_on_ground(player, brushes);
    player.velocity -= base_vel;
}

/// `CGameMovement::StepMove` (`gamemovement.cpp:1515-1605`).
fn step_move(
    player: &mut PlayerState,
    brushes: WorldCollision<'_>,
    vec_destination: Vec3,
    first_trace: TraceResult,
    tick_interval: f32,
) {
    let mins = player.hull_mins();
    let maxs = player.hull_maxs();

    let vec_pos = player.origin;
    let vec_vel = player.velocity;

    // Slide move down (reuse first horizontal trace from WalkMove).
    try_player_move(
        player,
        brushes,
        Some((vec_destination, first_trace)),
        tick_interval,
        None,
    );
    let vec_down_pos = player.origin;
    let vec_down_vel = player.velocity;

    // Reset to original state.
    player.origin = vec_pos;
    player.velocity = vec_vel;

    // Step up by sv_stepsize + DIST_EPSILON (gamemovement.cpp:1542).
    let up_dest = Vec3::new(
        player.origin.x,
        player.origin.y,
        player.origin.z + SV_STEPSIZE + DIST_EPSILON,
    );
    let tr_up = brushes.trace(player.origin, up_dest, mins, maxs);
    if !tr_up.start_solid && !tr_up.all_solid {
        player.origin = tr_up.end_pos;
    }

    // Slide move up.
    try_player_move(player, brushes, None, tick_interval, None);

    // Step back down by sv_stepsize + DIST_EPSILON (gamemovement.cpp:1558).
    let down_dest = Vec3::new(
        player.origin.x,
        player.origin.y,
        player.origin.z - (SV_STEPSIZE + DIST_EPSILON),
    );
    let tr_down = brushes.trace(player.origin, down_dest, mins, maxs);

    // If not on walkable ground after stepping, revert to ground slide.
    if tr_down.plane_normal.z < WALKABLE_NORMAL_Z {
        player.origin = vec_down_pos;
        player.velocity = vec_down_vel;
        return;
    }

    if !tr_down.start_solid && !tr_down.all_solid {
        player.origin = tr_down.end_pos;
    }

    let vec_up_pos = player.origin;
    let down_dist = (vec_down_pos.x - vec_pos.x).powi(2) + (vec_down_pos.y - vec_pos.y).powi(2);
    let up_dist = (vec_up_pos.x - vec_pos.x).powi(2) + (vec_up_pos.y - vec_pos.y).powi(2);

    if down_dist > up_dist {
        player.origin = vec_down_pos;
        player.velocity = vec_down_vel;
    } else {
        player.velocity.z = vec_down_vel.z;
    }
}

/// `CGameMovement::StayOnGround` (`gamemovement.cpp:1857-1888`).
fn stay_on_ground(player: &mut PlayerState, brushes: WorldCollision<'_>) {
    let mins = player.hull_mins();
    let maxs = player.hull_maxs();

    let up_end = Vec3::new(player.origin.x, player.origin.y, player.origin.z + 2.0);
    let tr_up = brushes.trace(player.origin, up_end, mins, maxs);
    let start = tr_up.end_pos;

    let down_end = Vec3::new(
        player.origin.x,
        player.origin.y,
        player.origin.z - SV_STEPSIZE,
    );
    let tr_down = brushes.trace(start, down_end, mins, maxs);

    if tr_down.fraction > 0.0
        && tr_down.fraction < 1.0
        && !tr_down.start_solid
        && tr_down.plane_normal.z >= WALKABLE_NORMAL_Z
    {
        let delta = (player.origin.z - tr_down.end_pos.z).abs();
        if delta > 0.5 * COORD_RESOLUTION {
            player.origin = tr_down.end_pos;
        }
    }
}

/// `CGameMovement::AirMove` (`gamemovement.cpp:1751-1797`).
fn air_move(
    player: &mut PlayerState,
    brushes: WorldCollision<'_>,
    mv: &MoveData,
    tick_interval: f32,
    path: &mut MovementPath,
) {
    let (wishdir, wishspeed) = compute_wish(player.yaw, player.pitch, mv);
    let accel = tuned!(air_acceleration, mv.rules.air_acceleration(tick_interval));
    air_accelerate(player, wishdir, wishspeed, accel, tick_interval);

    // Add in any base velocity for the movement sweep, then pull it back out (gamemovement.cpp:1765-1796).
    let base_vel = player.base_velocity;
    player.velocity += base_vel;

    let first = if brushes.surf_triggers.is_some() && player.velocity.z < 0.0 {
        let end = player.origin + player.velocity * tick_interval;
        let hit = brushes.trace(player.origin, end, player.hull_mins(), player.hull_maxs());
        if hit.fraction < 1.0 && !hit.start_solid && hit.plane_normal.z == 0.0
            && let Some(top) = stair_landing(player, brushes, hit)
        {
            // Trace to the riser before lifting onto the tread. Do not lose
            // horizontal speed to the vertical face, or skip a floor trigger.
            let stored_vel = player.velocity - base_vel;
            path.push(player.origin, hit.end_pos, stored_vel);
            path.push(hit.end_pos, top.end_pos, stored_vel);
            path.landing = Some(top);
            player.origin = top.end_pos;
            player.velocity -= base_vel;
            player.velocity.z = 0.0;
            return;
        }
        Some((end, hit))
    } else {
        None
    };
    let start_sweep_len = path.len;
    try_player_move(player, brushes, first, tick_interval, Some(path));
    player.velocity -= base_vel;
    if base_vel != Vec3::ZERO {
        for sweep in &mut path.sweeps[start_sweep_len..path.len] {
            sweep.velocity -= base_vel;
        }
    }
}

fn stair_landing(
    player: &PlayerState,
    world: WorldCollision<'_>,
    wall: TraceResult,
) -> Option<TraceResult> {
    let mins = player.hull_mins();
    let maxs = player.hull_maxs();
    let step = Vec3::Z * (SV_STEPSIZE + DIST_EPSILON);
    let floor = world.trace(wall.end_pos, wall.end_pos - step, mins, maxs);
    if floor.start_solid || floor.fraction >= 1.0 || floor.plane_normal.z < WALKABLE_NORMAL_Z {
        return None;
    }
    if world.surf_triggers?.iter().any(|zone| {
        crate::physics::trace::trigger_entry(wall.end_pos, floor.end_pos, mins, maxs, zone).is_some()
    }) {
        return None;
    }
    let raised = floor.end_pos + step;
    let above = raised - wall.plane_normal * (2.0 * DIST_EPSILON);
    if world.trace(wall.end_pos, raised, mins, maxs).did_hit()
        || world.trace(raised, above, mins, maxs).did_hit()
    {
        return None;
    }
    let top = world.trace(above, above - step, mins, maxs);
    (!top.start_solid && top.fraction < 1.0 && top.plane_normal.z >= WALKABLE_NORMAL_Z
        && top.end_pos.z > floor.end_pos.z + DIST_EPSILON).then_some(top)
}

/// `CGameMovement::ClipVelocity` (`gamemovement.cpp:3144-3187`).
fn clip_velocity(in_vel: Vec3, normal: Vec3, overbounce: f32) -> Vec3 {
    let backoff = in_vel.dot(normal) * overbounce;
    let mut out = in_vel - normal * backoff;

    // Iterate once to guarantee we aren't still moving into the plane.
    let adjust = out.dot(normal);
    if adjust < 0.0 {
        out -= normal * adjust;
    }
    out
}

// A failed trace can report no plane at a brush seam. Probe from nearby
// positions, keeping only sloped faces that actually oppose the movement.
// This is an exceptional path, never part of a normal slide.
fn recover_ramp_normal(
    world: WorldCollision<'_>,
    origin: Vec3,
    delta: Vec3,
    mins: Vec3,
    maxs: Vec3,
    radius: f32,
) -> Option<Vec3> {
    let offsets = [-radius, 0.0, radius];
    let mut sum = Vec3::ZERO;
    for x in offsets {
        for y in offsets {
            for z in offsets {
                let offset = Vec3::new(x, y, z);
                if offset == Vec3::ZERO {
                    continue;
                }
                let hit = world.trace(origin + offset, origin + delta - offset, mins, maxs);
                let normal = hit.plane_normal;
                if !hit.start_solid && hit.fraction > 0.0 && hit.fraction < 1.0
                    && (0.01..WALKABLE_NORMAL_Z).contains(&normal.z.abs())
                    && normal.dot(delta) <= DIST_EPSILON
                {
                    sum += normal;
                }
            }
        }
    }
    sum.try_normalize()
}

/// Clip each sweep and retry invalid airborne traces from outside the ramp.
fn try_player_move(
    player: &mut PlayerState,
    brushes: WorldCollision<'_>,
    first_move: Option<(Vec3, TraceResult)>,
    tick_interval: f32,
    mut path: Option<&mut MovementPath>,
) {
    let mins = player.hull_mins();
    let maxs = player.hull_maxs();

    let primal_velocity = player.velocity;
    let mut original_velocity = player.velocity;
    let mut fixed_origin = player.origin;
    let mut time_left = tick_interval;
    let mut all_fraction: f32 = 0.0;

    let mut planes = [Vec3::ZERO; MAX_CLIP_PLANES];
    let mut num_planes: usize = 0;

    for bumpcount in 0..MAX_BUMPS {
        if player.velocity == Vec3::ZERO {
            break;
        }

        let delta = player.velocity * time_left;
        let end = fixed_origin + delta;
        let pm = match first_move {
            Some((dest, tr)) if bumpcount == 0 && end == dest => tr,
            _ => brushes.trace(fixed_origin, end, mins, maxs),
        };

        let blocked_end = pm.fraction > 0.0
            && (pm.fraction == 1.0 || bumpcount > 0)
            && brushes.trace(pm.end_pos, pm.end_pos, mins, maxs).start_solid;
        let invalid = pm.start_solid || pm.all_solid || blocked_end;
        let stalled = bumpcount > 0 && pm.fraction <= f32::EPSILON;
        let seam = stalled && (pm.plane_normal == Vec3::ZERO
            || pm.plane_normal.z.abs() > 0.01 && pm.plane_normal.z.abs() < 1.0);
        if !player.on_ground && (invalid || seam) {
            // A real corner must still clip against both walls. Only retry
            // an actual ramp normal, or search for one if no plane was given.
            let normal = std::iter::once(pm.plane_normal)
                .chain(planes[..num_planes].iter().rev().copied())
                .find(|n| (0.01..1.0).contains(&n.z.abs()))
                .or_else(|| {
                    if !invalid {
                        return None;
                    }
                    let radius = (bumpcount + 1) as f32 * 2.0 * RAMP_INITIAL_RETRACE_LENGTH;
                    recover_ramp_normal(brushes, fixed_origin, delta, mins, maxs, radius)
                });
            if let Some(normal) = normal {
                let target = fixed_origin + normal * RAMP_INITIAL_RETRACE_LENGTH;
                let nudge = brushes.trace(fixed_origin, target, mins, maxs);
                if !nudge.all_solid && nudge.fraction == 1.0
                    && !brushes.trace(target, target, mins, maxs).start_solid
                {
                    if player.velocity.dot(normal) < 0.0 {
                        player.velocity = clip_velocity(player.velocity, normal, OVERBOUNCE);
                    }
                    original_velocity = player.velocity;
                    fixed_origin = target;
                    num_planes = 0;
                    continue;
                }
            }
        }
        if invalid {
            player.velocity = Vec3::ZERO;
            return;
        }

        if pm.fraction > 0.0 {
            if let Some(path) = path.as_deref_mut() {
                path.push(fixed_origin, pm.end_pos, player.velocity);
            }
            player.origin = pm.end_pos;
            fixed_origin = pm.end_pos;
            original_velocity = player.velocity;
            all_fraction += pm.fraction;
            num_planes = 0;
        }

        if pm.fraction == 1.0 {
            break;
        }

        if let Some(path) = path.as_deref_mut() {
            path.uphill_speed = None;
        }
        if pm.plane_normal.z >= WALKABLE_NORMAL_Z && player.velocity.z <= 0.0 {
            if let Some(path) = path.as_deref_mut() {
                path.landing = Some(pm);
            }
        }

        // Detect both standard surf ramps (0.01 < normal.z < 0.7) and inverted
        // headsurf ramps (-0.7 < normal.z < -0.01).
        let abs_nz = pm.plane_normal.z.abs();
        if abs_nz > 0.01 && abs_nz < WALKABLE_NORMAL_Z {
            player.on_ramp = true;
            player.ramp_normal = pm.plane_normal;
        }

        time_left -= time_left * pm.fraction;

        if num_planes >= MAX_CLIP_PLANES {
            player.velocity = Vec3::ZERO;
            break;
        }

        planes[num_planes] = pm.plane_normal;
        num_planes += 1;

        // Exact Source single-plane airborne reflection/slide branch (gamemovement.cpp:2716-2737):
        // Crucially updates BOTH velocity and original_velocity, and does NOT apply the
        // `velocity.dot(primal_velocity) <= 0` stop check on first airborne ramp hit.
        if num_planes == 1 && !player.on_ground {
            let new_velocity = if planes[0].z > WALKABLE_NORMAL_Z {
                clip_velocity(original_velocity, planes[0], OVERBOUNCE)
            } else {
                let bounce = OVERBOUNCE + SV_BOUNCE * (1.0 - player.surface_friction);
                clip_velocity(original_velocity, planes[0], bounce)
            };

            // Preserve an uphill bhop when a walkable slope catches the
            // player just before the ground probe. Keep genuine launches.
            let uphill_jump = planes[0].z >= WALKABLE_NORMAL_Z
                && original_velocity.z <= 0.0
                && new_velocity.z <= NON_JUMP_VELOCITY
                && original_velocity.truncate().dot(planes[0].truncate()) < 0.0
                && new_velocity.truncate().length_squared() < original_velocity.truncate().length_squared();
            if let Some(path) = path.as_deref_mut() {
                path.uphill_speed = uphill_jump.then_some(original_velocity.with_z(0.0));
            }
            player.velocity = new_velocity;
            original_velocity = player.velocity;
        } else {
            let mut valid_idx = num_planes;
            for i in 0..num_planes {
                player.velocity = clip_velocity(original_velocity, planes[i], OVERBOUNCE);
                let mut ok = true;
                for j in 0..num_planes {
                    if j != i && player.velocity.dot(planes[j]) < 0.0 {
                        ok = false;
                        break;
                    }
                }
                if ok {
                    valid_idx = i;
                    break;
                }
            }

            if valid_idx == num_planes {
                if num_planes != 2 {
                    player.velocity = Vec3::ZERO;
                    break;
                }

                // MomSurfFix safeguard for identical coplanar seam normals (momsurffix2.sp:571-578).
                if (planes[0] - planes[1]).abs().max_element() <= 1e-5 {
                    let pushed = original_velocity + planes[0] * 20.0;
                    player.velocity.x = pushed.x;
                    player.velocity.y = pushed.y;
                    break;
                }

                let dir = planes[0].cross(planes[1]);
                let dir_len = dir.length();
                if dir_len > 1e-6 {
                    let dir_unit = dir / dir_len;
                    let d = dir_unit.dot(player.velocity);
                    player.velocity = dir_unit * d;
                } else {
                    player.velocity = Vec3::ZERO;
                    break;
                }
            }

            // Avoid tiny oscillations in sloping corners (gamemovement.cpp:2782-2788).
            if player.velocity.dot(primal_velocity) <= 0.0 {
                player.velocity = Vec3::ZERO;
                break;
            }
        }
    }

    if all_fraction == 0.0 {
        player.velocity = Vec3::ZERO;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::{Aabb, Plane};

    fn make_box_brush(min: Vec3, max: Vec3) -> SolidBrush {
        SolidBrush {
            planes: vec![
                Plane::new(Vec3::X, max.x),
                Plane::new(-Vec3::X, -min.x),
                Plane::new(Vec3::Y, max.y),
                Plane::new(-Vec3::Y, -min.y),
                Plane::new(Vec3::Z, max.z),
                Plane::new(-Vec3::Z, -min.z),
            ],
            bounds: Aabb::new(min, max),
        }
    }

    fn make_surf_ramp_brush(
        x_min: f32,
        x_max: f32,
        y_base: f32,
        z_base: f32,
        width: f32,
        angle_deg: f32,
    ) -> SolidBrush {
        let rad = angle_deg.to_radians();
        let height = width * rad.tan();
        let slope_normal = Vec3::new(0.0, rad.sin(), rad.cos()).normalize();
        let slope_dist = slope_normal.dot(Vec3::new(0.0, y_base + width, z_base));

        SolidBrush {
            planes: vec![
                Plane::new(Vec3::X, x_max),
                Plane::new(-Vec3::X, -x_min),
                Plane::new(-Vec3::Y, -y_base),
                Plane::new(-Vec3::Z, -z_base),
                Plane::new(slope_normal, slope_dist),
            ],
            bounds: Aabb::new(
                Vec3::new(x_min, y_base, z_base),
                Vec3::new(x_max, y_base + width, z_base + height),
            ),
        }
    }

    fn surf_tick(player: &mut PlayerState, brushes: &[SolidBrush], cmd: InputCmd) -> MovementPath {
        step_player_world(
            player,
            WorldCollision::new(brushes, None),
            cmd,
            TICK_INTERVAL,
            MovementRules::Surf,
        )
    }

    #[test]
    fn held_surf_jump_preserves_speed_on_each_landing() {
        let floor = make_box_brush(Vec3::splat(-4096.0), Vec3::new(4096.0, 4096.0, 0.0));
        let mut player = PlayerState::spawn_at(Vec3::Z, 0.0);
        player.velocity = Vec3::X * 720.0;
        let cmd = InputCmd { jump: true, ..Default::default() };
        let mut jumps = 0;
        for _ in 0..110 {
            surf_tick(&mut player, std::slice::from_ref(&floor), cmd);
            if player.velocity.z > 280.0 {
                jumps += 1;
            }
            assert_eq!(player.velocity.x, 720.0);
        }
        assert_eq!(jumps, 3);
    }

    #[test]
    fn high_air_acceleration_changes_reversal_but_keeps_wish_cap() {
        use crate::physics::TickRate;
        let run = |rules, rate: TickRate| {
            let mut player = PlayerState::spawn_at(Vec3::ZERO, 0.0);
            player.velocity.x = -1000.0;
            let cmd = InputCmd { forward_move: 1.0, ..Default::default() };
            step_player_world(&mut player, WorldCollision::new(&[], None), cmd, rate.interval(), rules);
            player.velocity.x
        };
        assert_eq!(run(MovementRules::Local, TickRate::Tick100), -625.0);
        assert_eq!(run(MovementRules::Surf, TickRate::Tick100), 30.0);
        assert_eq!(run(MovementRules::Surf, TickRate::Tick66), -437.5);
    }

    #[test]
    fn slope_boost_matches_whether_the_ground_probe_or_the_sweep_lands_first() {
        let mut slope = make_box_brush(Vec3::splat(-1024.0), Vec3::splat(1024.0));
        let n = Vec3::new(0.5, 0.0, 0.75_f32.sqrt());
        slope.planes.push(Plane::new(n, 0.0));
        let run = |gap: f32, vx: f32, jump: bool| {
            let z = 16.0 * n.x / n.z + gap;
            let mut p = PlayerState::spawn_at(Vec3::Z * z, 0.0);
            p.velocity = Vec3::new(vx, 0.0, -400.0);
            surf_tick(&mut p, std::slice::from_ref(&slope), InputCmd { jump, ..Default::default() });
            assert!(p.on_ground);
            p.velocity.x
        };
        let direct = run(3.0, 100.0, false);
        assert!(direct > 240.0);
        assert!((direct - run(6.0, 100.0, false)).abs() < 0.001);
        assert_eq!(run(3.0, -200.0, true), -200.0);
    }

    #[test]
    fn held_surf_jump_survives_sliding_off_the_last_pixel_of_a_ledge() {
        let floor = make_box_brush(Vec3::splat(-512.0), Vec3::new(0.0, 512.0, 0.0));
        let mut player = PlayerState::spawn_at(Vec3::new(12.0, 0.0, 3.0), 0.0);
        player.velocity = Vec3::new(500.0, 0.0, -500.0);
        let cmd = InputCmd { jump: true, ..Default::default() };
        surf_tick(&mut player, std::slice::from_ref(&floor), cmd);
        assert!(player.origin.x > 16.0 && player.on_ground);
        surf_tick(&mut player, &[floor], cmd);
        assert!(player.velocity.z > 280.0);
        assert_eq!(player.velocity.x, 500.0);
    }

    #[test]
    fn ramp_probes_recover_a_missing_normal_and_ignore_vertical_walls() {
        let ramp = make_surf_ramp_brush(-512.0, 512.0, 0.0, 0.0, 512.0, 52.0);
        let pos = Vec3::new(0.0, 120.0, 408.0 * 52_f32.to_radians().tan());
        let probe = |brushes: &[SolidBrush]| {
            recover_ramp_normal(
                WorldCollision::new(brushes, None),
                pos, Vec3::X * 15.0, HULL_STAND_MINS, HULL_STAND_MAXS, 0.4,
            )
        };
        let expected = ramp.planes.last().unwrap().normal;
        assert!(probe(&[ramp]).unwrap().dot(expected) > 0.99999);
        let wall = make_box_brush(Vec3::new(20.0, 0.0, 0.0), Vec3::splat(2048.0));
        assert!(probe(&[wall]).is_none());
    }

    #[test]
    fn high_speed_slide_crosses_brush_seams_without_losing_tangential_speed() {
        let ramps: Vec<_> = (0..20).map(|i| {
            let x = i as f32 * 64.0;
            make_surf_ramp_brush(x, x + 64.0, 0.0, 0.0, 512.0, 52.0)
        }).collect();
        let bvh = BrushBvh::build(&ramps);
        let mut player = PlayerState::spawn_at(
            Vec3::new(32.0, 120.0, 408.0 * 52_f32.to_radians().tan() + 0.1), 0.0,
        );
        player.velocity.x = 2800.0;
        for _ in 0..28 {
            step_player_with_bvh_and_dt(&mut player, &ramps, Some(&bvh), InputCmd::default(), TICK_INTERVAL);
            assert!(player.on_ramp && !player.on_ground);
            assert_eq!(player.velocity.x, 2800.0);
        }
        assert!((player.origin.x - 1208.0).abs() < 0.01);
    }

    #[test]
    fn stair_slide_requires_walkable_clearance_and_no_trigger_underfoot() {
        use crate::level::{TriggerZone, ZoneKind};
        let run = |height, triggers: &[TriggerZone]| {
            let brushes = [
                make_box_brush(Vec3::splat(-512.0), Vec3::new(512.0, 512.0, 0.0)),
                make_box_brush(Vec3::new(22.0, -64.0, 0.0), Vec3::new(100.0, 64.0, height)),
            ];
            let mut world = WorldCollision::new(&brushes, None);
            world.surf_triggers = Some(triggers);
            let mut player = PlayerState::spawn_at(Vec3::Z * 8.0, 0.0);
            player.velocity = Vec3::new(800.0, 0.0, -100.0);
            step_player_world(&mut player, world, InputCmd::default(), TICK_INTERVAL, MovementRules::Surf);
            player
        };
        let landed = run(16.0, &[]);
        assert!(landed.on_ground && landed.origin.z > 16.0);
        assert_eq!(landed.velocity.x, 800.0);
        assert_eq!(run(20.0, &[]).velocity.x, 0.0);
        let zone = make_box_brush(Vec3::new(-16.0, -16.0, 0.0), Vec3::new(16.0, 16.0, 1.0));
        let trigger = TriggerZone { kind: ZoneKind::Fail, bounds: zone.bounds, brushes: vec![zone] };
        assert_eq!(run(16.0, &[trigger]).velocity.x, 0.0);
    }

    #[test]
    fn cancelling_partial_duck_in_air_does_not_move_the_standing_hull() {
        let mut p = PlayerState::spawn_at(Vec3::Z * 128.0, 0.0);
        p.ducking = true;
        p.old_duck_button = true;
        p.duck_time_ms = 900.0;
        surf_tick(&mut p, &[], InputCmd::default());
        assert!(!p.ducked && !p.ducking);
        assert!((p.origin.z - 127.91).abs() < 0.001);
    }

    #[test]
    fn gravity_and_standing_on_flat_floor() {
        let floor = make_box_brush(
            Vec3::new(-512.0, -512.0, -64.0),
            Vec3::new(512.0, 512.0, 0.0),
        );
        let brushes = [floor];

        let mut player = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 128.0), 0.0);
        let cmd = InputCmd::default();

        for _ in 0..120 {
            step_player(&mut player, &brushes, cmd);
        }

        assert!(player.on_ground);
        assert!(
            (player.origin.z - DIST_EPSILON).abs() < 1e-3,
            "expected landing near floor z=0 (+epsilon), got {}",
            player.origin.z
        );
        assert!(player.velocity.z.abs() < 1e-3);
    }

    #[test]
    fn css_standing_and_crouch_jump_heights_match_source() {
        let floor = make_box_brush(
            Vec3::new(-512.0, -512.0, -64.0),
            Vec3::new(512.0, 512.0, 0.0),
        );
        let brushes = [floor];

        // Stand jump from flat floor
        let mut p_stand = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 1.0), 0.0);
        for _ in 0..10 {
            step_player(&mut p_stand, &brushes, InputCmd::default());
        }
        assert!(p_stand.on_ground);
        let base_z = p_stand.origin.z;

        let mut max_stand_gain = 0.0_f32;
        for tick in 0..60 {
            let cmd = InputCmd {
                jump: tick == 0,
                ..Default::default()
            };
            step_player(&mut p_stand, &brushes, cmd);
            max_stand_gain = max_stand_gain.max(p_stand.origin.z - base_z);
        }
        // CS:S 66-tick standing jump reaches ~54.5-55.0 units (impulse 301.99338, -1.5 ticks g)
        assert!(
            (54.0..=56.0).contains(&max_stand_gain),
            "expected CS:S standing jump height ~54.7 u, got {}",
            max_stand_gain
        );

        // Crouch-jump (hold duck while jumping in air) clears a 64-unit CS:S crate
        let mut p_crouch = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 1.0), 0.0);
        for _ in 0..10 {
            step_player(&mut p_crouch, &brushes, InputCmd::default());
        }
        // Fully crouch on ground first (> TIME_TO_DUCK = 0.4s => 30 ticks)
        for _ in 0..35 {
            step_player(
                &mut p_crouch,
                &brushes,
                InputCmd {
                    duck: true,
                    ..Default::default()
                },
            );
        }
        assert!(p_crouch.ducked);
        let mut max_crouch_jump_gain = 0.0_f32;
        for tick in 0..60 {
            let cmd = InputCmd {
                jump: tick == 0,
                duck: true,
                ..Default::default()
            };
            step_player(&mut p_crouch, &brushes, cmd);
            max_crouch_jump_gain = max_crouch_jump_gain.max(p_crouch.origin.z - base_z);
        }
        // Ducked jump gets the exact Source +6 u/s impulse bonus (~57 units before midair tuck)
        assert!(
            max_crouch_jump_gain > max_stand_gain + 1.5,
            "expected ducked jump ({}) to exceed standing jump ({})",
            max_crouch_jump_gain,
            max_stand_gain
        );

        // Stand jump + midair crouch tuck clears 64 units (54.7 + 8.5 = 63.2+; duck-jump + tuck > 64)
        let mut p_tuck = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 1.0), 0.0);
        for _ in 0..10 {
            step_player(&mut p_tuck, &brushes, InputCmd::default());
        }
        let mut max_tuck_gain = 0.0_f32;
        for tick in 0..60 {
            let cmd = InputCmd {
                jump: tick == 0,
                duck: tick >= 1,
                ..Default::default()
            };
            step_player(&mut p_tuck, &brushes, cmd);
            max_tuck_gain = max_tuck_gain.max(p_tuck.origin.z - base_z);
        }
        assert!(
            (62.5..=65.0).contains(&max_tuck_gain),
            "expected CS:S stand-jump + midair crouch tuck ~63.2 u, got {}",
            max_tuck_gain
        );
    }

    #[test]
    fn held_jump_requires_release_and_fresh_jump_caps_takeoff_speed() {
        let floor = make_box_brush(
            Vec3::new(-2048.0, -2048.0, -64.0),
            Vec3::new(2048.0, 2048.0, 0.0),
        );
        let brushes = [floor];

        let mut player = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 16.0), 0.0);
        player.velocity = Vec3::new(350.0, 0.0, -40.0);

        let cmd = InputCmd {
            jump: true,
            ..Default::default()
        };

        for _ in 0..60 {
            step_player(&mut player, &brushes, cmd);
            assert!(player.velocity.z <= 0.0);
        }
        assert!(player.on_ground);
        step_player(&mut player, &brushes, InputCmd::default());
        player.velocity = Vec3::X * 500.0;
        step_player(&mut player, &brushes, cmd);
        assert!(!player.on_ground);
        assert!(player.velocity.z > 280.0);
        assert!((player.horizontal_speed() - 300.0).abs() < 0.1);
    }

    #[test]
    fn airstrafing_gains_horizontal_speed() {
        let mut player = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 2000.0), 0.0);
        player.velocity = Vec3::new(250.0, 0.0, 0.0);

        let mut yaw = 0.0_f32;
        for _ in 0..80 {
            yaw -= 3.0;
            let cmd = InputCmd {
                forward_move: 0.0,
                side_move: 1.0,
                yaw,
                pitch: 0.0,
                ..Default::default()
            };
            step_player(&mut player, &[], cmd);
        }

        let speed = player.horizontal_speed();
        assert!(
            speed > 300.0,
            "expected airstrafing to accelerate above 300 u/s, got {}",
            speed
        );
    }

    #[test]
    fn surfing_52_deg_ramp_accelerates_without_snagging() {
        let ramp = make_surf_ramp_brush(-100.0, 4000.0, 0.0, 0.0, 512.0, 52.0);
        let brushes = [ramp];

        let rad = 52.0_f32.to_radians();
        let ramp_z_at_start = (512.0 - 104.0) * rad.tan();
        let mut player = PlayerState::spawn_at(Vec3::new(100.0, 120.0, ramp_z_at_start + 36.0), 20.0);
        player.velocity = Vec3::new(250.0, 0.0, 0.0);

        let cmd = InputCmd {
            forward_move: 0.0,
            side_move: 1.0,
            yaw: 20.0,
            pitch: 0.0,
            ..Default::default()
        };

        let mut ramp_ticks = 0;
        let mut max_horizontal_speed = 0.0_f32;

        for _ in 0..90 {
            step_player(&mut player, &brushes, cmd);
            assert!(
                !player.on_ground,
                "player must stay airborne on a 52-deg surf ramp"
            );
            if player.on_ramp {
                ramp_ticks += 1;
                assert!(player.ramp_normal.z > 0.01 && player.ramp_normal.z < WALKABLE_NORMAL_Z);
            }
            max_horizontal_speed = max_horizontal_speed.max(player.horizontal_speed());
        }

        assert!(
            ramp_ticks >= 40,
            "expected sustained surf ramp contact, got {} ticks",
            ramp_ticks
        );
        assert!(
            max_horizontal_speed > 450.0,
            "expected surfing horizontal speed > 450 u/s, got {}",
            max_horizontal_speed
        );
    }

    #[test]
    fn midair_crouch_jump_shrinks_hull_and_raises_origin() {
        let mut player = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 200.0), 0.0);
        player.velocity = Vec3::new(0.0, 0.0, 100.0);

        let start_z = player.origin.z;
        let stand_height = player.hull_maxs().z - player.hull_mins().z;
        assert!((stand_height - 62.0).abs() < 1e-5);

        let duck_cmd = InputCmd {
            duck: true,
            ..Default::default()
        };
        step_player(&mut player, &[], duck_cmd);

        assert!(player.ducked);
        let duck_height = player.hull_maxs().z - player.hull_mins().z;
        assert!((duck_height - 45.0).abs() < 1e-5);

        let expected_z =
            start_z + DUCK_HULL_DELTA + (100.0 - SV_GRAVITY * 0.5 * TICK_INTERVAL) * TICK_INTERVAL;
        assert!(
            (player.origin.z - expected_z).abs() < 1e-3,
            "expected origin.z {}, got {}",
            expected_z,
            player.origin.z
        );

        let z_before_unduck = player.origin.z;
        let vz_before_unduck = player.velocity.z;
        let unduck_cmd = InputCmd {
            duck: false,
            ..Default::default()
        };
        step_player(&mut player, &[], unduck_cmd);

        assert!(!player.ducked);
        let expected_unduck_z = z_before_unduck - DUCK_HULL_DELTA
            + (vz_before_unduck - SV_GRAVITY * 0.5 * TICK_INTERVAL) * TICK_INTERVAL;
        assert!(
            (player.origin.z - expected_unduck_z).abs() < 1e-3,
            "expected unduck origin.z {}, got {}",
            expected_unduck_z,
            player.origin.z
        );
    }

    #[test]
    fn surface_friction_drops_to_quarter_when_airborne_rising_below_140() {
        let mut player = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 500.0), 0.0);
        player.velocity = Vec3::new(300.0, 0.0, 80.0);

        step_player(&mut player, &[], InputCmd::default());
        assert!(
            (player.surface_friction - 0.25).abs() < 1e-6,
            "expected Source surface_friction = 0.25 when 0 < vz <= 140 in air, got {}",
            player.surface_friction
        );

        // When falling (vz < 0), surface_friction resets to 1.0
        player.velocity.z = -50.0;
        step_player(&mut player, &[], InputCmd::default());
        assert!((player.surface_friction - 1.0).abs() < 1e-6);
    }

    #[test]
    fn ground_quadrant_trace_keeps_player_grounded_on_ledge_next_to_ramp() {
        // Exact Valve TryTouchGroundInQuadrants scenario (gamemovement.cpp:3654-3659):
        // Flat floor on x <= 0 at z = 0; steep 60-deg ramp rising on x > 0 from (0, *, 0).
        // Player at x = -8 has hull x in [-24, +8], so the full-hull downward trace hits
        // the steep slope on the +X side first, while the -X quadrant sits on the flat floor.
        let floor = make_box_brush(Vec3::new(-256.0, -256.0, -64.0), Vec3::new(0.0, 256.0, 0.0));
        let rad = 60.0_f32.to_radians();
        let slope_normal = Vec3::new(-rad.sin(), 0.0, rad.cos()).normalize();
        // Plane passes through (8.0, 0.0, 0.25) so player at x=-8 (hull max x=+8) sits just above it
        // while the full hull downward trace hits this steep plane before hitting z=0.
        let slope_dist = slope_normal.dot(Vec3::new(8.0, 0.0, 0.25));
        let steep_ramp = SolidBrush {
            planes: vec![
                Plane::new(Vec3::X, 256.0),
                Plane::new(-Vec3::X, 0.0),
                Plane::new(Vec3::Y, 256.0),
                Plane::new(-Vec3::Y, 256.0),
                Plane::new(-Vec3::Z, 64.0),
                Plane::new(slope_normal, slope_dist),
            ],
            bounds: Aabb::new(Vec3::new(0.0, -256.0, -64.0), Vec3::new(256.0, 256.0, 512.0)),
        };
        let brushes = [floor, steep_ramp];

        let mut player = PlayerState::spawn_at(Vec3::new(-8.0, 0.0, 0.5), 0.0);
        // Verify full-hull trace hits the steep slope first (< 0.7), proving quadrants are needed.
        let full_tr = trace_box(
            player.origin,
            player.origin - Vec3::new(0.0, 0.0, 2.0),
            player.hull_mins(),
            player.hull_maxs(),
            &brushes,
        );
        assert!(full_tr.fraction < 1.0 && full_tr.plane_normal.z < WALKABLE_NORMAL_Z);

        step_player(&mut player, &brushes, InputCmd::default());
        assert!(
            player.on_ground,
            "TryTouchGroundInQuadrants should detect walkable floor under -X quadrant"
        );
    }

    #[test]
    fn ground_duck_uses_spline_transition_over_time_to_duck() {
        let floor = make_box_brush(
            Vec3::new(-256.0, -256.0, -64.0),
            Vec3::new(256.0, 256.0, 0.0),
        );
        let brushes = [floor];

        let mut player = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 1.0), 0.0);
        for _ in 0..5 {
            step_player(&mut player, &brushes, InputCmd::default());
        }
        assert!(player.on_ground);

        // Hold duck for 10 ticks (0.15s < TIME_TO_DUCK = 0.4s): should be ducking, not yet fully ducked
        for _ in 0..10 {
            step_player(
                &mut player,
                &brushes,
                InputCmd {
                    duck: true,
                    ..Default::default()
                },
            );
        }
        assert!(player.ducking);
        assert!(!player.ducked);
        assert!(
            player.view_offset_z < EYE_HEIGHT_STAND && player.view_offset_z > EYE_HEIGHT_DUCK,
            "eye offset should smoothly spline between 64 and 47, got {}",
            player.view_offset_z
        );

        // Hold duck past 0.4s (another 20 ticks = 0.45s total): should now be fully ducked
        for _ in 0..20 {
            step_player(
                &mut player,
                &brushes,
                InputCmd {
                    duck: true,
                    ..Default::default()
                },
            );
        }
        assert!(player.ducked);
        assert!(!player.ducking);
        assert!((player.view_offset_z - EYE_HEIGHT_DUCK).abs() < 1e-5);
    }

    #[test]
    fn single_plane_air_collision_does_not_dead_stop_against_primal_velocity() {
        // Steep 65-degree ramp where a downward fall clips tangentially without dead-stopping.
        let ramp = make_surf_ramp_brush(-512.0, 512.0, 0.0, 0.0, 512.0, 65.0);
        let brushes = [ramp];

        let rad = 65.0_f32.to_radians();
        // Account for player's -16 Y hull corner when placing above the ramp face.
        let z_at_corner = (512.0 - (128.0 - 16.0)) * rad.tan();
        let mut player = PlayerState::spawn_at(Vec3::new(0.0, 128.0, z_at_corner + 4.0), 0.0);
        player.velocity = Vec3::new(0.0, -50.0, -400.0);

        step_player(&mut player, &brushes, InputCmd::default());
        assert!(
            player.velocity.length() > 100.0,
            "single-plane air clip should preserve tangential slide velocity, got {:?}",
            player.velocity
        );
    }

    #[test]
    fn base_walk_is_250_and_ground_wa_prestrafe_exceeds_250() {
        let floor = make_box_brush(
            Vec3::new(-4096.0, -4096.0, -64.0),
            Vec3::new(4096.0, 4096.0, 0.0),
        );
        let brushes = [floor];

        // Straight W walk reaches exact CS:S local 250 u/s cap.
        let mut p_walk = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 1.0), 0.0);
        for _ in 0..80 {
            step_player(
                &mut p_walk,
                &brushes,
                InputCmd {
                    forward_move: 1.0,
                    yaw: 0.0,
                    ..Default::default()
                },
            );
        }
        assert!(p_walk.on_ground);
        assert!(
            (p_walk.horizontal_speed() - 250.0).abs() < 0.2,
            "expected straight walk speed 250.0 u/s, got {}",
            p_walk.horizontal_speed()
        );

        // Smooth W+A ground prestrafe (turning left) exceeds 250 u/s before jumping.
        let mut p_pre = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 1.0), -90.0);
        step_player(&mut p_pre, &brushes, InputCmd::default());
        let mut yaw = -90.0_f32;
        for _ in 0..45 {
            yaw += 2.0;
            step_player(
                &mut p_pre,
                &brushes,
                InputCmd {
                    forward_move: 1.0,
                    side_move: -1.0,
                    yaw,
                    ..Default::default()
                },
            );
        }
        assert!(
            p_pre.horizontal_speed() > p_walk.horizontal_speed() + 20.0,
            "expected W+A ground prestrafe > 270 u/s, got {}",
            p_pre.horizontal_speed()
        );
    }

    #[test]
    fn airstrafe_turn_rate_law_and_66_vs_100_tick_scaling() {
        use crate::physics::TickRate;

        // At 1000 u/s, max lossless turn rate at 66-tick (~229 deg/s) is lower than at 100-tick (~344 deg/s).
        // Turning at 280 deg/s MUST lose speed on 66-tick and GAIN speed on 100-tick.
        let turn_deg_per_sec = 280.0_f32;

        let run_turn = |tick_rate: TickRate, duration_secs: f32| -> f32 {
            let dt = tick_rate.interval();
            let steps = (duration_secs / dt).round() as usize;
            let mut p = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 4000.0), 0.0);
            p.velocity = Vec3::new(1000.0, 0.0, 0.0);
            let mut yaw = 0.0_f32;
            for _ in 0..steps {
                yaw -= turn_deg_per_sec * dt;
                step_player_with_dt(
                    &mut p,
                    &[],
                    InputCmd {
                        side_move: 1.0,
                        yaw,
                        ..Default::default()
                    },
                    dt,
                );
            }
            p.horizontal_speed()
        };

        let speed_66 = run_turn(TickRate::Tick66, 0.30);
        let speed_100 = run_turn(TickRate::Tick100, 0.30);

        assert!(
            speed_66 < 995.0,
            "280 deg/s at 1000 u/s should lose speed on 66-tick, got {}",
            speed_66
        );
        assert!(
            speed_100 > 1005.0,
            "280 deg/s at 1000 u/s should still gain speed on 100-tick, got {}",
            speed_100
        );

        // On 66-tick, turning smoothly (~110 deg/s at 1000 u/s) gains speed cleanly.
        let mut p_smooth = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 4000.0), 0.0);
        p_smooth.velocity = Vec3::new(1000.0, 0.0, 0.0);
        let mut yaw = 0.0_f32;
        for _ in 0..20 {
            yaw -= 110.0 * TICK_INTERVAL;
            step_player(
                &mut p_smooth,
                &[],
                InputCmd {
                    side_move: 1.0,
                    yaw,
                    ..Default::default()
                },
            );
        }
        assert!(
            p_smooth.horizontal_speed() > 1005.0,
            "smooth 110 deg/s turn at 1000 u/s should gain speed on 66-tick, got {}",
            p_smooth.horizontal_speed()
        );
    }

    #[test]
    fn ducking_while_turning_in_air_reduces_air_accel_and_loses_speed() {
        // Rising airborne (0 < vz <= 140 => surface_friction = 0.25):
        // Standing wishspeed = 250 => max accel_speed = 140.625.
        // Ducked wishspeed = 85 => max accel_speed = 47.8125 (< 60 needed for lossless turn!).
        let mut p_stand = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 2000.0), 0.0);
        p_stand.velocity = Vec3::new(1000.0, 0.0, 90.0);
        p_stand.surface_friction = 0.25;

        let mut p_duck = p_stand.clone();
        p_duck.ducked = true;
        p_duck.old_duck_button = true;

        // Sharp right turn where wishdir has dot(v, wishdir) ≈ -30 (lossless standing, lossy ducked).
        let yaw = -1.72_f32; // -1000 * sin(1.72°) ≈ -30 u/s along right vector
        step_player(
            &mut p_stand,
            &[],
            InputCmd {
                side_move: 1.0,
                duck: false,
                yaw,
                ..Default::default()
            },
        );
        step_player(
            &mut p_duck,
            &[],
            InputCmd {
                side_move: 1.0,
                duck: true,
                yaw,
                ..Default::default()
            },
        );

        assert!(
            p_stand.horizontal_speed() > p_duck.horizontal_speed() + 0.1,
            "ducking while turning should bleed more speed than standing: stand={}, duck={}",
            p_stand.horizontal_speed(),
            p_duck.horizontal_speed()
        );
    }

    #[test]
    fn flat_ceiling_head_hit_and_inverted_ramp_headsurf_redirect_downward() {
        // 1) Flat ceiling head hit immediately stops upward velocity and starts downward motion.
        let ceiling = make_box_brush(
            Vec3::new(-512.0, -512.0, 300.0),
            Vec3::new(512.0, 512.0, 364.0),
        );
        let mut p_ceil = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 236.0), 0.0);
        p_ceil.velocity = Vec3::new(600.0, 0.0, 250.0);
        step_player(&mut p_ceil, &[ceiling], InputCmd::default());
        assert!(
            p_ceil.velocity.z < 0.0,
            "hitting flat ceiling should kill upward speed and initiate fall, got vz={}",
            p_ceil.velocity.z
        );

        // 2) Inverted 52-degree ramp (headsurf): normal points (+Y, -Z) so strafing left (-Y) into it
        // redirects velocity strongly downward while preserving tangential speed.
        let rad = 52.0_f32.to_radians();
        let inv_normal = Vec3::new(0.0, rad.sin(), -rad.cos()).normalize();
        // Plane passes through (0, 0, 500) -> sloping DOWN-AND-OUT as Y increases? Wait:
        // dot(inv_normal, (0, y, z)) = y*sin(52) - z*cos(52) = d.
        // At (0, 0, 500): d = -500*cos(52). Solid is behind normal (dot <= d => z >= 500 + y*tan(52)).
        let inv_dist = inv_normal.dot(Vec3::new(0.0, 0.0, 500.0));
        let inv_ramp = SolidBrush {
            planes: vec![
                Plane::new(Vec3::X, 2000.0),
                Plane::new(-Vec3::X, 500.0),
                Plane::new(-Vec3::Y, 0.0),
                Plane::new(Vec3::Z, 1200.0),
                Plane::new(inv_normal, inv_dist),
            ],
            bounds: Aabb::new(Vec3::new(-500.0, 0.0, 500.0), Vec3::new(2000.0, 512.0, 1200.0)),
        };

        // Player top of stand hull is origin.z + 62; place just under inverted face at y=100:
        // face z at y=100-16=84 is 500 + 84*tan(52) ≈ 607.5.
        let face_z = 500.0 + 84.0 * rad.tan();
        let mut p_head = PlayerState::spawn_at(Vec3::new(0.0, 100.0, face_z - 64.0), 0.0);
        p_head.velocity = Vec3::new(1000.0, -300.0, 120.0);
        let speed_before = p_head.speed_3d();

        step_player(&mut p_head, &[inv_ramp], InputCmd::default());
        assert!(
            p_head.on_ramp && p_head.ramp_normal.z < -0.5,
            "should register inverted headsurf ramp contact, got on_ramp={}, normal={:?}",
            p_head.on_ramp,
            p_head.ramp_normal
        );
        // Pushing into the 52-deg inverted ramp redirects +120 vz sharply downward (~-80 vz)
        // while leaving tangential X speed intact (1000 u/s).
        assert!(
            p_head.velocity.z < -60.0,
            "headsurfing inverted ramp should push velocity strongly downward, got {:?}",
            p_head.velocity
        );
        assert!(
            p_head.horizontal_speed() > 980.0 && p_head.speed_3d() > speed_before * 0.9,
            "smooth headsurf should retain tangential speed, got {:?}",
            p_head.velocity
        );
    }

    #[test]
    fn slanted_bhops_boost_speed_downward_and_height_upward() {
        // Walkable 30-degree slope (normal.z = cos(30°) = 0.866 >= 0.7).
        let rad = 30.0_f32.to_radians();
        let normal = Vec3::new(rad.sin(), 0.0, rad.cos()).normalize(); // Slopes DOWN in +X, UP in -X
        let dist = normal.dot(Vec3::new(0.0, 0.0, 200.0));
        let slope = SolidBrush {
            planes: vec![
                Plane::new(Vec3::X, 1000.0),
                Plane::new(-Vec3::X, 1000.0),
                Plane::new(Vec3::Y, 1000.0),
                Plane::new(-Vec3::Y, 1000.0),
                Plane::new(-Vec3::Z, 0.0),
                Plane::new(normal, dist),
            ],
            bounds: Aabb::new(Vec3::new(-1000.0, -1000.0, 0.0), Vec3::new(1000.0, 1000.0, 800.0)),
        };

        // 1) Downward-slanted bhop (+X into downward slope while falling): boosts horizontal speed!
        let mut p_down = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 212.0), 0.0);
        p_down.velocity = Vec3::new(400.0, 0.0, -550.0);
        let mut boosted_speed = 0.0_f32;
        for _ in 0..10 {
            step_player(
                &mut p_down,
                &[slope.clone()],
                InputCmd {
                    jump: true,
                    yaw: 0.0,
                    ..Default::default()
                },
            );
            boosted_speed = boosted_speed.max(p_down.horizontal_speed());
        }
        assert!(
            boosted_speed > 500.0,
            "downward-slanted bhop should convert fall speed into horizontal boost (>500 u/s), got {}",
            boosted_speed
        );

        // 2) Upward-slanted bhop (-X into upward slope): gives huge upward height boost (>140 vz glide)!
        let mut p_up = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 212.0), 180.0);
        p_up.velocity = Vec3::new(-900.0, 0.0, -150.0);
        let mut max_vz = 0.0_f32;
        for _ in 0..5 {
            step_player(
                &mut p_up,
                &[slope.clone()],
                InputCmd {
                    jump: true,
                    yaw: 180.0,
                    ..Default::default()
                },
            );
            max_vz = max_vz.max(p_up.velocity.z);
        }
        assert!(
            max_vz > 300.0,
            "upward-slanted bhop should produce strong height boost (vz > 300), got {}",
            max_vz
        );
    }

    #[test]
    fn speed_cap_3500_clamps_axis_velocity() {
        let mut player = PlayerState::spawn_at(Vec3::new(0.0, 0.0, 5000.0), 0.0);
        player.velocity = Vec3::new(4200.0, 0.0, -4000.0);
        step_player(&mut player, &[], InputCmd::default());
        assert!(
            (player.velocity.x - SV_MAXVELOCITY).abs() < 1e-3,
            "velocity.x should clamp at SV_MAXVELOCITY (3500), got {}",
            player.velocity.x
        );
        assert!(
            (player.velocity.z + SV_MAXVELOCITY).abs() < 1e-3,
            "velocity.z should clamp at -SV_MAXVELOCITY (-3500), got {}",
            player.velocity.z
        );
    }
}
