use crate::level::{Aabb, CollisionTri, Plane, SolidBrush, TriggerZone};
use crate::physics::bvh::BrushBvh;
use crate::physics::constants::DIST_EPSILON;
use crate::physics::TraceResult;
use glam::Vec3;

#[derive(Clone, Copy)]
pub struct WorldCollision<'a> {
    pub brushes: &'a [SolidBrush],
    pub bvh: Option<&'a BrushBvh>,
    pub disp_tris: &'a [CollisionTri],
    pub dynamic_brushes: &'a [SolidBrush],
    pub surf_triggers: Option<&'a [TriggerZone]>,
}

impl<'a> WorldCollision<'a> {
    #[inline]
    pub fn new(brushes: &'a [SolidBrush], bvh: Option<&'a BrushBvh>) -> Self {
        Self {
            brushes,
            bvh,
            disp_tris: &[],
            dynamic_brushes: &[],
            surf_triggers: None,
        }
    }

    #[inline]
    pub fn trace(self, start: Vec3, end: Vec3, mins: Vec3, maxs: Vec3) -> TraceResult {
        trace_world(
            start,
            end,
            mins,
            maxs,
            self.brushes,
            self.bvh,
            self.disp_tris,
            self.dynamic_brushes,
        )
    }
}

pub fn trace_box(
    start: Vec3,
    end: Vec3,
    mins: Vec3,
    maxs: Vec3,
    brushes: &[SolidBrush],
) -> TraceResult {
    trace_box_with_bvh(start, end, mins, maxs, brushes, None)
}

pub fn trace_box_with_bvh(
    start: Vec3,
    end: Vec3,
    mins: Vec3,
    maxs: Vec3,
    brushes: &[SolidBrush],
    bvh: Option<&BrushBvh>,
) -> TraceResult {
    trace_world(start, end, mins, maxs, brushes, bvh, &[], &[])
}

#[allow(clippy::too_many_arguments)]
pub fn trace_world(
    start: Vec3,
    end: Vec3,
    mins: Vec3,
    maxs: Vec3,
    brushes: &[SolidBrush],
    bvh: Option<&BrushBvh>,
    disp_tris: &[CollisionTri],
    dynamic_brushes: &[SolidBrush],
) -> TraceResult {
    let mut best = TraceResult::clear(end);

    let pad = Vec3::splat(1.0);
    let sweep_aabb = Aabb::new(start.min(end) + mins - pad, start.max(end) + maxs + pad);

    if let Some(bvh) = bvh {
        bvh.query_aabb(&sweep_aabb, |bi| {
            let brush = &brushes[bi];
            if !brush.planes.is_empty() && brush.bounds.intersects(&sweep_aabb) {
                trace_against_brush(start, end, mins, maxs, brush, &mut best, DIST_EPSILON);
            }
        });
    } else {
        for brush in brushes {
            if brush.planes.is_empty() || !brush.bounds.intersects(&sweep_aabb) {
                continue;
            }
            trace_against_brush(start, end, mins, maxs, brush, &mut best, DIST_EPSILON);
        }
    }

    for brush in dynamic_brushes {
        if !brush.planes.is_empty() && brush.bounds.intersects(&sweep_aabb) {
            trace_against_brush(start, end, mins, maxs, brush, &mut best, DIST_EPSILON);
        }
    }

    for tri in disp_tris {
        if tri.bounds.intersects(&sweep_aabb) {
            trace_against_triangle(start, end, mins, maxs, tri, &mut best, DIST_EPSILON);
        }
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

/// Sweeps an AABB against a single displacement triangle using Source-style slab clipping
/// (extruded thin convex prism with face normal, back cap, 3 edge bevels, and axial bounds).
fn trace_against_triangle(
    start: Vec3,
    end: Vec3,
    mins: Vec3,
    maxs: Vec3,
    tri: &CollisionTri,
    best: &mut TraceResult,
    epsilon: f32,
) {
    let n = tri.normal;
    let d_face = n.dot(tri.v0);
    let thickness = 4.0_f32;
    let mut planes = [Plane::new(Vec3::Z, 0.0); 11];
    let mut count = 0usize;

    let mut push = |normal: Vec3, dist: f32| {
        if count < planes.len() && normal.length_squared() > 1e-6 {
            let mut p = Plane::new(normal.normalize(), dist);
            p.surface_friction = tri.surface_friction;
            planes[count] = p;
            count += 1;
        }
    };

    // Front face & thin back slab (prevents high-speed tunneling through displacement surfaces)
    push(n, d_face);
    push(-n, -(d_face - thickness));

    // Three outward edge planes perpendicular to the face normal
    let edges = [(tri.v0, tri.v1), (tri.v1, tri.v2), (tri.v2, tri.v0)];
    for (a, b) in edges {
        let edge_n = (b - a).cross(n);
        if edge_n.length_squared() > 1e-6 {
            let en = edge_n.normalize();
            push(en, en.dot(a));
        }
    }

    // Axial bevel planes so AABB corners never catch on sharp triangle silhouettes
    let bmin = tri.bounds.min - n.abs() * thickness;
    let bmax = tri.bounds.max + n.abs() * thickness;
    push(Vec3::X, bmax.x);
    push(-Vec3::X, -bmin.x);
    push(Vec3::Y, bmax.y);
    push(-Vec3::Y, -bmin.y);
    push(Vec3::Z, bmax.z);
    push(-Vec3::Z, -bmin.z);

    let mut enter_frac: f32 = -1.0;
    let mut leave_frac: f32 = 1.0;
    let mut clip_plane: Option<Plane> = None;
    let mut starts_out = false;
    let mut get_out = false;

    for &plane in &planes[..count] {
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
        if d1 > 0.0 && (d2 >= epsilon || d2 >= d1) {
            return;
        }
        if d1 <= 0.0 && d2 <= 0.0 {
            continue;
        }
        if d1 > d2 {
            let f = (d1 - epsilon) / (d1 - d2);
            if f > enter_frac {
                enter_frac = f;
                clip_plane = Some(plane);
            }
        } else {
            let f = (d1 + epsilon) / (d1 - d2);
            if f < leave_frac {
                leave_frac = f;
            }
        }
    }

    if !starts_out {
        // Ignore thin-backface start_solid inside displacement underside unless trapped
        if !get_out {
            best.start_solid = true;
        }
        return;
    }

    if enter_frac < leave_frac && enter_frac > -1.0 {
        let clamped_enter = enter_frac.max(0.0);
        if clamped_enter < best.fraction {
            if let Some(plane) = clip_plane {
                best.fraction = clamped_enter;
                best.plane_normal = plane.normal;
                best.plane_dist = plane.dist;
                best.surface_friction = plane.surface_friction;
            }
        }
    }
}

fn trace_against_brush(
    start: Vec3,
    end: Vec3,
    mins: Vec3,
    maxs: Vec3,
    brush: &SolidBrush,
    best: &mut TraceResult,
    epsilon: f32,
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

        if d1 > 0.0 && (d2 >= epsilon || d2 >= d1) {
            return;
        }

        if d1 <= 0.0 && d2 <= 0.0 {
            continue;
        }

        if d1 > d2 {
            // Exact CM_ClipBoxToBrush: keep signed enter fraction so the true latest
            // entering plane wins even when multiple planes have 0 < d1 < DIST_EPSILON.
            let f = (d1 - epsilon) / (d1 - d2);
            if f > enter_frac {
                enter_frac = f;
                clip_plane = Some(plane);
            }
        } else {
            let f = (d1 + epsilon) / (d1 - d2);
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

    if enter_frac < leave_frac && enter_frac > -1.0 {
        let clamped_enter = enter_frac.max(0.0);
        if clamped_enter < best.fraction {
            if let Some(plane) = clip_plane {
                best.fraction = clamped_enter;
                best.plane_normal = plane.normal;
                best.plane_dist = plane.dist;
                best.surface_friction = plane.surface_friction;
            }
        }
    }
}

// Trigger volumes have no collision skin. In particular, a trigger just
// behind a solid wall must not fire when the hull stops short of it.
pub(crate) fn trigger_entry(
    start: Vec3,
    end: Vec3,
    mins: Vec3,
    maxs: Vec3,
    trigger: &TriggerZone,
) -> Option<f32> {
    let bounds = Aabb::new(start.min(end) + mins, start.max(end) + maxs);
    if !bounds.intersects(&trigger.bounds) {
        return None;
    }
    let mut hit = TraceResult::clear(end);
    for brush in &trigger.brushes {
        if bounds.intersects(&brush.bounds) && !brush.planes.is_empty() {
            trace_against_brush(start, end, mins, maxs, brush, &mut hit, 0.0);
            if hit.start_solid {
                return Some(0.0);
            }
        }
    }
    (hit.fraction < 1.0).then_some(hit.fraction)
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

    #[test]
    fn trace_signed_enter_frac_selects_latest_entering_plane_within_epsilon() {
        // Box at x <= 0, z <= 0. Hull starts with both X and Z within DIST_EPSILON (0.03125):
        //   d1_x = 0.005, d2_x = -0.995 => f_x = (0.005 - 0.03125) / 1.0 = -0.02625
        //   d1_z = 0.025, d2_z = -0.975 => f_z = (0.025 - 0.03125) / 1.0 = -0.00625
        // Since f_z > f_x, the +Z plane is the true latest entering plane even though
        // the +X plane appears earlier in the brush plane list.
        let b = make_box_brush(Vec3::new(-128.0, -128.0, -128.0), Vec3::new(0.0, 128.0, 0.0));
        let start = Vec3::new(16.0 + 0.005, 0.0, 0.025);
        let end = start + Vec3::new(-1.0, 0.0, -1.0);
        let tr = trace_box(start, end, HULL_STAND_MINS, HULL_STAND_MAXS, &[b]);

        assert!(tr.did_hit());
        assert_eq!(tr.fraction, 0.0);
        assert!(
            (tr.plane_normal - Vec3::Z).length() < 1e-5,
            "expected latest entering plane +Z, got {:?}",
            tr.plane_normal
        );
    }
}
