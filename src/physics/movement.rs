use crate::level::SolidBrush;
use crate::physics::constants::{
    AIR_SPEED_CAP, DIST_EPSILON, DUCK_HULL_DELTA, EYE_HEIGHT_DUCK, EYE_HEIGHT_STAND,
    HULL_STAND_MAXS, HULL_STAND_MINS, JUMP_IMPULSE, OVERBOUNCE, PLAYER_MAX_SPEED, SV_ACCELERATE,
    SV_AIRACCELERATE, SV_FRICTION, SV_GRAVITY, SV_MAXSPEED, SV_MAXVELOCITY, SV_STEPSIZE,
    SV_STOPSPEED, TICK_INTERVAL, WALKABLE_NORMAL_Z,
};
use crate::physics::trace::trace_box;
use crate::physics::{angle_vectors, InputCmd, PlayerState};
use glam::Vec3;

const MAX_BUMPS: usize = 4;
const MAX_CLIP_PLANES: usize = 5;
const DUCK_VIEW_SPEED: f32 = 180.0;
const GROUND_VELOCITY_Z_THRESHOLD: f32 = 140.0;
const CROUCH_SPEED_SCALE: f32 = 0.34;

pub fn step_player(player: &mut PlayerState, brushes: &[SolidBrush], cmd: InputCmd) {
    player.yaw = cmd.yaw;
    player.pitch = cmd.pitch.clamp(-89.0, 89.0);

    clamp_velocity(&mut player.velocity);

    handle_duck(player, brushes, cmd.duck);

    categorize_position(player, brushes);

    start_gravity(player);

    check_jump(player, &cmd);

    player.on_ramp = false;
    player.ramp_normal = Vec3::ZERO;

    if player.on_ground {
        walk_move(player, brushes, &cmd);
    } else {
        air_move(player, brushes, &cmd);
    }

    finish_gravity(player);

    categorize_position(player, brushes);
    if player.on_ground && player.velocity.z < 0.0 {
        player.velocity.z = 0.0;
    }

    clamp_velocity(&mut player.velocity);
}

fn clamp_velocity(vel: &mut Vec3) {
    if !vel.is_finite() {
        *vel = Vec3::ZERO;
        return;
    }
    vel.x = vel.x.clamp(-SV_MAXVELOCITY, SV_MAXVELOCITY);
    vel.y = vel.y.clamp(-SV_MAXVELOCITY, SV_MAXVELOCITY);
    vel.z = vel.z.clamp(-SV_MAXVELOCITY, SV_MAXVELOCITY);
}

fn can_stand_at(pos: Vec3, brushes: &[SolidBrush]) -> bool {
    !trace_box(pos, pos, HULL_STAND_MINS, HULL_STAND_MAXS, brushes).start_solid
}

fn handle_duck(player: &mut PlayerState, brushes: &[SolidBrush], want_duck: bool) {
    if want_duck && !player.ducked {
        if !player.on_ground {
            player.origin.z += DUCK_HULL_DELTA;
            player.view_offset_z = (player.view_offset_z - DUCK_HULL_DELTA).max(EYE_HEIGHT_DUCK);
        }
        player.ducked = true;
    } else if !want_duck && player.ducked {
        if player.on_ground {
            if can_stand_at(player.origin, brushes) {
                player.ducked = false;
            } else if can_stand_at(player.origin + Vec3::Z * DIST_EPSILON, brushes) {
                player.origin.z += DIST_EPSILON;
                player.ducked = false;
            }
        } else {
            let lowered = player.origin - Vec3::Z * DUCK_HULL_DELTA;
            if can_stand_at(lowered, brushes) {
                player.origin = lowered;
                player.ducked = false;
                player.view_offset_z =
                    (player.view_offset_z + DUCK_HULL_DELTA).min(EYE_HEIGHT_STAND);
            } else if can_stand_at(player.origin, brushes) {
                player.ducked = false;
            }
        }
    }

    let target_eye = if player.ducked {
        EYE_HEIGHT_DUCK
    } else {
        EYE_HEIGHT_STAND
    };
    let max_delta = DUCK_VIEW_SPEED * TICK_INTERVAL;
    let diff = target_eye - player.view_offset_z;
    if diff.abs() <= max_delta {
        player.view_offset_z = target_eye;
    } else {
        player.view_offset_z += diff.signum() * max_delta;
    }
}

fn categorize_position(player: &mut PlayerState, brushes: &[SolidBrush]) {
    if player.velocity.z > GROUND_VELOCITY_Z_THRESHOLD {
        player.on_ground = false;
        return;
    }

    let mins = player.hull_mins();
    let maxs = player.hull_maxs();
    let end = player.origin - Vec3::new(0.0, 0.0, 2.0);
    let tr = trace_box(player.origin, end, mins, maxs, brushes);

    if tr.fraction < 1.0 && !tr.all_solid && tr.plane_normal.z >= WALKABLE_NORMAL_Z {
        player.on_ground = true;
    } else {
        player.on_ground = false;
    }
}

fn start_gravity(player: &mut PlayerState) {
    player.velocity.z -= SV_GRAVITY * 0.5 * TICK_INTERVAL;
    clamp_velocity(&mut player.velocity);
}

fn finish_gravity(player: &mut PlayerState) {
    if !player.on_ground {
        player.velocity.z -= SV_GRAVITY * 0.5 * TICK_INTERVAL;
    }
}

fn check_jump(player: &mut PlayerState, cmd: &InputCmd) -> bool {
    if !player.on_ground || !cmd.jump {
        return false;
    }

    player.on_ground = false;
    player.velocity.z = JUMP_IMPULSE - SV_GRAVITY * 0.5 * TICK_INTERVAL;
    true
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

fn compute_wish(yaw: f32, pitch: f32, cmd: &InputCmd, max_speed: f32) -> (Vec3, f32) {
    let (forward_xy, right_xy) = horizontal_axes(yaw, pitch);
    let fmove = cmd.forward_move.clamp(-1.0, 1.0) * max_speed;
    let smove = cmd.side_move.clamp(-1.0, 1.0) * max_speed;
    let wishvel = forward_xy * fmove + right_xy * smove;
    let mut wishspeed = wishvel.length();
    let wishdir = if wishspeed > 1e-6 {
        wishvel / wishspeed
    } else {
        Vec3::ZERO
    };
    if wishspeed > max_speed {
        wishspeed = max_speed;
    }
    (wishdir, wishspeed)
}

fn apply_friction(player: &mut PlayerState) {
    let speed = player.velocity.length();
    if speed < 0.1 {
        return;
    }

    let control = if speed < SV_STOPSPEED {
        SV_STOPSPEED
    } else {
        speed
    };
    let drop = control * SV_FRICTION * TICK_INTERVAL;
    let new_speed = (speed - drop).max(0.0);
    if new_speed != speed {
        player.velocity *= new_speed / speed;
    }
}

fn accelerate(player: &mut PlayerState, wishdir: Vec3, wishspeed: f32, accel: f32) {
    if wishspeed <= 0.0 {
        return;
    }
    let current_speed = player.velocity.dot(wishdir);
    let add_speed = wishspeed - current_speed;
    if add_speed <= 0.0 {
        return;
    }
    let mut accel_speed = accel * TICK_INTERVAL * wishspeed;
    if accel_speed > add_speed {
        accel_speed = add_speed;
    }
    player.velocity += wishdir * accel_speed;
}

fn air_accelerate(player: &mut PlayerState, wishdir: Vec3, wishspeed: f32, accel: f32) {
    if wishspeed <= 0.0 {
        return;
    }
    let wishspd = wishspeed.min(AIR_SPEED_CAP);
    let current_speed = player.velocity.dot(wishdir);
    let add_speed = wishspd - current_speed;
    if add_speed <= 0.0 {
        return;
    }
    let mut accel_speed = accel * wishspeed * TICK_INTERVAL;
    if accel_speed > add_speed {
        accel_speed = add_speed;
    }
    player.velocity += wishdir * accel_speed;
}

fn walk_move(player: &mut PlayerState, brushes: &[SolidBrush], cmd: &InputCmd) {
    player.velocity.z = 0.0;
    apply_friction(player);

    let duck_scale = if player.ducked {
        CROUCH_SPEED_SCALE
    } else {
        1.0
    };
    let max_speed = (PLAYER_MAX_SPEED * duck_scale).min(SV_MAXSPEED);
    let (wishdir, wishspeed) = compute_wish(player.yaw, player.pitch, cmd, max_speed);

    accelerate(player, wishdir, wishspeed, SV_ACCELERATE);
    player.velocity.z = 0.0;

    if player.velocity.length_squared() >= 1e-6 {
        step_slide_move(player, brushes);
    }

    stay_on_ground(player, brushes);
    categorize_position(player, brushes);
}

fn step_slide_move(player: &mut PlayerState, brushes: &[SolidBrush]) {
    let mins = player.hull_mins();
    let maxs = player.hull_maxs();

    let dest = player.origin + Vec3::new(player.velocity.x, player.velocity.y, 0.0) * TICK_INTERVAL;
    let direct_tr = trace_box(player.origin, dest, mins, maxs, brushes);
    if direct_tr.fraction == 1.0 {
        player.origin = direct_tr.end_pos;
        return;
    }

    let orig_pos = player.origin;
    let orig_vel = player.velocity;

    try_player_move(player, brushes);
    let down_pos = player.origin;
    let down_vel = player.velocity;

    player.origin = orig_pos;
    player.velocity = orig_vel;

    let up_dest = orig_pos + Vec3::Z * SV_STEPSIZE;
    let tr_up = trace_box(orig_pos, up_dest, mins, maxs, brushes);
    if !tr_up.start_solid && !tr_up.all_solid {
        player.origin = tr_up.end_pos;
    }

    try_player_move(player, brushes);

    let down_dest = player.origin - Vec3::Z * SV_STEPSIZE;
    let tr_down = trace_box(player.origin, down_dest, mins, maxs, brushes);
    if !tr_down.start_solid && !tr_down.all_solid {
        player.origin = tr_down.end_pos;
    }

    if tr_down.fraction < 1.0 && tr_down.plane_normal.z < WALKABLE_NORMAL_Z {
        player.origin = down_pos;
        player.velocity = down_vel;
        return;
    }

    let up_pos = player.origin;
    let down_dist_sq = (down_pos.x - orig_pos.x).powi(2) + (down_pos.y - orig_pos.y).powi(2);
    let up_dist_sq = (up_pos.x - orig_pos.x).powi(2) + (up_pos.y - orig_pos.y).powi(2);

    if down_dist_sq > up_dist_sq {
        player.origin = down_pos;
        player.velocity = down_vel;
    } else {
        player.velocity.z = down_vel.z;
    }
}

fn stay_on_ground(player: &mut PlayerState, brushes: &[SolidBrush]) {
    let mins = player.hull_mins();
    let maxs = player.hull_maxs();

    let up_end = player.origin + Vec3::new(0.0, 0.0, 2.0);
    let tr_up = trace_box(player.origin, up_end, mins, maxs, brushes);
    let trace_start = tr_up.end_pos;

    let down_end = player.origin - Vec3::new(0.0, 0.0, SV_STEPSIZE);
    let tr_down = trace_box(trace_start, down_end, mins, maxs, brushes);

    if tr_down.fraction > 0.0
        && tr_down.fraction < 1.0
        && !tr_down.start_solid
        && tr_down.plane_normal.z >= WALKABLE_NORMAL_Z
    {
        player.origin = tr_down.end_pos;
    }
}

fn air_move(player: &mut PlayerState, brushes: &[SolidBrush], cmd: &InputCmd) {
    let max_speed = PLAYER_MAX_SPEED.min(SV_MAXSPEED);
    let (wishdir, wishspeed) = compute_wish(player.yaw, player.pitch, cmd, max_speed);

    air_accelerate(player, wishdir, wishspeed, SV_AIRACCELERATE);
    try_player_move(player, brushes);
}

fn clip_velocity(in_vel: Vec3, normal: Vec3, overbounce: f32) -> Vec3 {
    let backoff = in_vel.dot(normal) * overbounce;
    let mut out = in_vel - normal * backoff;
    let adjust = out.dot(normal);
    if adjust < 0.0 {
        out -= normal * adjust;
    }
    out
}

fn try_player_move(player: &mut PlayerState, brushes: &[SolidBrush]) {
    let mins = player.hull_mins();
    let maxs = player.hull_maxs();

    let primal_velocity = player.velocity;
    let mut original_velocity = player.velocity;
    let mut time_left = TICK_INTERVAL;

    let mut planes = [Vec3::ZERO; MAX_CLIP_PLANES];
    let mut num_planes: usize = 0;

    for _ in 0..MAX_BUMPS {
        if player.velocity.length_squared() == 0.0 {
            break;
        }

        let end = player.origin + player.velocity * time_left;
        let tr = trace_box(player.origin, end, mins, maxs, brushes);

        if tr.all_solid {
            player.velocity = Vec3::ZERO;
            return;
        }

        if tr.fraction > 0.0 {
            player.origin = tr.end_pos;
            original_velocity = player.velocity;
            num_planes = 0;
        }

        if tr.fraction == 1.0 {
            break;
        }

        if tr.plane_normal.z > 0.01 && tr.plane_normal.z < WALKABLE_NORMAL_Z {
            player.on_ramp = true;
            player.ramp_normal = tr.plane_normal;
        }

        time_left -= time_left * tr.fraction;

        if num_planes >= MAX_CLIP_PLANES {
            player.velocity = Vec3::ZERO;
            break;
        }

        let mut duplicate = false;
        for plane in &planes[..num_planes] {
            if tr.plane_normal.dot(*plane) > 0.99 {
                player.velocity += tr.plane_normal;
                duplicate = true;
                break;
            }
        }
        if duplicate {
            continue;
        }

        planes[num_planes] = tr.plane_normal;
        num_planes += 1;

        let mut found_valid = false;
        for i in 0..num_planes {
            let clipped = clip_velocity(original_velocity, planes[i], OVERBOUNCE);
            let mut ok = true;
            for j in 0..num_planes {
                if j != i && clipped.dot(planes[j]) < 0.0 {
                    ok = false;
                    break;
                }
            }
            if ok {
                player.velocity = clipped;
                found_valid = true;
                break;
            }
        }

        if !found_valid {
            if num_planes != 2 {
                player.velocity = Vec3::ZERO;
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

        if player.velocity.dot(primal_velocity) <= 0.0 {
            player.velocity = Vec3::ZERO;
            break;
        }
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
    fn auto_bhop_launches_without_friction_loss() {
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

        let mut bounced = false;
        for _ in 0..60 {
            let was_on_ground = player.on_ground;
            step_player(&mut player, &brushes, cmd);
            if was_on_ground && !player.on_ground && player.velocity.z > 200.0 {
                bounced = true;
                assert!(
                    player.horizontal_speed() >= 349.9,
                    "expected zero friction loss on bhop, got speed {}",
                    player.horizontal_speed()
                );
                break;
            }
        }

        assert!(bounced, "expected auto-bhop launch upon landing");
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
        assert!((stand_height - 72.0).abs() < 1e-5);

        let duck_cmd = InputCmd {
            duck: true,
            ..Default::default()
        };
        step_player(&mut player, &[], duck_cmd);

        assert!(player.ducked);
        let duck_height = player.hull_maxs().z - player.hull_mins().z;
        assert!((duck_height - 54.0).abs() < 1e-5);

        let expected_z = start_z + DUCK_HULL_DELTA + (100.0 - SV_GRAVITY * 0.5 * TICK_INTERVAL) * TICK_INTERVAL;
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
        let expected_unduck_z =
            z_before_unduck - DUCK_HULL_DELTA + (vz_before_unduck - SV_GRAVITY * 0.5 * TICK_INTERVAL) * TICK_INTERVAL;
        assert!(
            (player.origin.z - expected_unduck_z).abs() < 1e-3,
            "expected unduck origin.z {}, got {}",
            expected_unduck_z,
            player.origin.z
        );
    }
}
