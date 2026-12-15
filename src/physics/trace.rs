use crate::level::{Aabb, Plane, SolidBrush};
use crate::physics::constants::DIST_EPSILON;
use crate::physics::TraceResult;
use glam::Vec3;

pub fn trace_box(
    start: Vec3,
    end: Vec3,
    mins: Vec3,
    maxs: Vec3,
    brushes: &[SolidBrush],
) -> TraceResult {
    let mut best = TraceResult::clear(end);

    let pad = Vec3::splat(1.0);
    let sweep_aabb = Aabb::new(start.min(end) + mins - pad, start.max(end) + maxs + pad);

    for brush in brushes {
        if brush.planes.is_empty() || !brush.bounds.intersects(&sweep_aabb) {
            continue;
        }
        trace_against_brush(start, end, mins, maxs, brush, &mut best);
    }

    if best.all_solid {
        best.fraction = 0.0;
    }

    best.end_pos = if best.fraction == 1.0 {
        end
    } else {
        start + (end - start) * best.fraction
    };

    best
}

fn trace_against_brush(
    start: Vec3,
    end: Vec3,
    mins: Vec3,
    maxs: Vec3,
    brush: &SolidBrush,
    best: &mut TraceResult,
) {
    let mut enter_frac: f32 = -1.0;
    let mut leave_frac: f32 = 1.0;
    let mut clip_plane: Option<Plane> = None;

    let mut starts_out = false;
    let mut get_out = false;

    for &plane in &brush.planes {
        let ofs = Vec3::new(
            if plane.normal.x < 0.0 { maxs.x } else { mins.x },
            if plane.normal.y < 0.0 { maxs.y } else { mins.y },
            if plane.normal.z < 0.0 { maxs.z } else { mins.z },
        );

        let dist = plane.dist - ofs.dot(plane.normal);
        let d1 = plane.normal.dot(start) - dist;
        let d2 = plane.normal.dot(end) - dist;

        if d1 > 0.0 {
            starts_out = true;
        }
        if d2 > 0.0 {
            get_out = true;
        }

        if d1 > 0.0 && (d2 >= DIST_EPSILON || d2 >= d1) {
            return;
        }

        if d1 <= 0.0 && d2 <= 0.0 {
            continue;
        }

        if d1 > d2 {
            let f = ((d1 - DIST_EPSILON) / (d1 - d2)).max(0.0);
            if f > enter_frac {
                enter_frac = f;
                clip_plane = Some(plane);
            }
        } else {
            let f = (d1 + DIST_EPSILON) / (d1 - d2);
            if f < leave_frac {
                leave_frac = f;
            }
        }
    }

    if !starts_out {
        best.start_solid = true;
        if !get_out {
            best.all_solid = true;
        }
        return;
    }

    if enter_frac < leave_frac && enter_frac > -1.0 && enter_frac < best.fraction {
        if let Some(plane) = clip_plane {
            best.fraction = enter_frac.max(0.0);
            best.plane_normal = plane.normal;
            best.plane_dist = plane.dist;
        }
    }
}

pub fn aabb_intersects_brushes(box_aabb: Aabb, brushes: &[SolidBrush]) -> bool {
    for brush in brushes {
        if brush.planes.is_empty() || !brush.bounds.intersects(&box_aabb) {
            continue;
        }

        let mut overlaps = true;
        for &plane in &brush.planes {
            let closest = Vec3::new(
                if plane.normal.x < 0.0 {
                    box_aabb.max.x
                } else {
                    box_aabb.min.x
                },
                if plane.normal.y < 0.0 {
                    box_aabb.max.y
                } else {
                    box_aabb.min.y
                },
                if plane.normal.z < 0.0 {
                    box_aabb.max.z
                } else {
                    box_aabb.min.z
                },
            );
            if plane.normal.dot(closest) > plane.dist {
                overlaps = false;
                break;
            }
        }

        if overlaps {
            return true;
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::constants::{HULL_STAND_MAXS, HULL_STAND_MINS};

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
    fn trace_hits_flat_floor_at_exact_fraction() {
        let floor = make_box_brush(Vec3::new(-512.0, -512.0, -64.0), Vec3::new(512.0, 512.0, 0.0));
        let start = Vec3::new(0.0, 0.0, 100.0);
        let end = Vec3::new(0.0, 0.0, -100.0);

        let tr = trace_box(start, end, HULL_STAND_MINS, HULL_STAND_MAXS, &[floor]);
        let expected_frac = (100.0 - DIST_EPSILON) / 200.0;

        assert!(tr.did_hit());
        assert!(!tr.start_solid);
        assert!(!tr.all_solid);
        assert!(
            (tr.fraction - expected_frac).abs() < 1e-5,
            "expected frac {}, got {}",
            expected_frac,
            tr.fraction
        );
        assert!((tr.end_pos.z - DIST_EPSILON).abs() < 1e-4);
        assert!((tr.plane_normal - Vec3::Z).length() < 1e-5);
    }

    #[test]
    fn trace_hits_52_deg_surf_ramp_with_exact_normal() {
        let ramp = make_surf_ramp_brush(-512.0, 512.0, 0.0, 0.0, 256.0, 52.0);
        let rad = 52.0_f32.to_radians();
        let expected_normal = Vec3::new(0.0, rad.sin(), rad.cos()).normalize();

        let start = Vec3::new(0.0, 128.0, 400.0);
        let end = Vec3::new(0.0, 128.0, 0.0);
        let tr = trace_box(start, end, HULL_STAND_MINS, HULL_STAND_MAXS, &[ramp]);

        assert!(tr.did_hit());
        assert!(!tr.start_solid);
        assert!(tr.fraction > 0.0 && tr.fraction < 1.0);
        assert!(
            (tr.plane_normal - expected_normal).length() < 1e-5,
            "expected normal {:?}, got {:?}",
            expected_normal,
            tr.plane_normal
        );
        assert!(tr.plane_normal.z < 0.7 && tr.plane_normal.z > 0.6);
    }

    #[test]
    fn trace_detects_start_solid_and_all_solid() {
        let block = make_box_brush(Vec3::new(-64.0, -64.0, 0.0), Vec3::new(64.0, 64.0, 128.0));

        let tr_all = trace_box(
            Vec3::new(0.0, 0.0, 10.0),
            Vec3::new(5.0, 0.0, 10.0),
            HULL_STAND_MINS,
            HULL_STAND_MAXS,
            &[block.clone()],
        );
        assert!(tr_all.start_solid);
        assert!(tr_all.all_solid);
        assert_eq!(tr_all.fraction, 0.0);

        let tr_exit = trace_box(
            Vec3::new(0.0, 0.0, 10.0),
            Vec3::new(200.0, 0.0, 10.0),
            HULL_STAND_MINS,
            HULL_STAND_MAXS,
            &[block],
        );
        assert!(tr_exit.start_solid);
        assert!(!tr_exit.all_solid);
    }

    #[test]
    fn aabb_intersects_brushes_for_trigger_boxes_and_sloped_brushes() {
        let trigger = make_box_brush(Vec3::new(100.0, -50.0, 0.0), Vec3::new(200.0, 50.0, 128.0));

        let inside_box = Aabb::new(Vec3::new(120.0, -16.0, 10.0), Vec3::new(152.0, 16.0, 82.0));
        assert!(aabb_intersects_brushes(inside_box, &[trigger.clone()]));

        let partial_box = Aabb::new(Vec3::new(90.0, -16.0, 10.0), Vec3::new(122.0, 16.0, 82.0));
        assert!(aabb_intersects_brushes(partial_box, &[trigger.clone()]));

        let outside_box = Aabb::new(Vec3::new(0.0, -16.0, 10.0), Vec3::new(32.0, 16.0, 82.0));
        assert!(!aabb_intersects_brushes(outside_box, &[trigger]));

        let ramp = make_surf_ramp_brush(0.0, 256.0, 0.0, 0.0, 256.0, 52.0);
        let above_slope = Aabb::new(Vec3::new(50.0, 200.0, 250.0), Vec3::new(82.0, 232.0, 322.0));
        assert!(ramp.bounds.intersects(&above_slope));
        assert!(!aabb_intersects_brushes(above_slope, &[ramp.clone()]));

        let inside_ramp = Aabb::new(Vec3::new(50.0, 20.0, 10.0), Vec3::new(82.0, 52.0, 82.0));
        assert!(aabb_intersects_brushes(inside_ramp, &[ramp]));
    }
}
