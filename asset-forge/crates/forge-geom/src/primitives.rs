use crate::loft::MeshPrimitive;
use crate::skeleton::{euler_deg_to_quat, GeomError};
use forge_schema::AttachmentSpec;
use glam::{Mat4, Vec2, Vec3};
use std::f32::consts::TAU;

/// Reflect a mesh across the YZ plane (`x -> -x`) while preserving outward triangle winding.
pub fn mirror_mesh_yz(mesh: &mut MeshPrimitive) {
    for p in &mut mesh.positions {
        p[0] = -p[0];
    }
    for n in &mut mesh.normals {
        n[0] = -n[0];
    }
    for tri in mesh.indices.chunks_exact_mut(3) {
        tri.swap(1, 2);
    }
}

pub fn build_attachment(
    att: &AttachmentSpec,
    world_transform: Mat4,
    chain_id: &str,
    ground_contact: bool,
) -> Result<MeshPrimitive, GeomError> {
    let mut prim = match att {
        AttachmentSpec::ProfileExtrude {
            material_id,
            layer,
            layer_tag,
            mirrored_x,
            points,
            thickness,
            bevel,
            ..
        } => {
            let mut m = build_profile_extrude(
                points,
                *thickness,
                *bevel,
                material_id,
                chain_id,
                ground_contact,
            )?;
            m.layer = *layer;
            m.layer_tag = layer_tag.clone();
            if *mirrored_x {
                mirror_mesh_yz(&mut m);
            }
            m
        }
        AttachmentSpec::Lathe {
            material_id,
            layer,
            layer_tag,
            mirrored_x,
            profile,
            segments,
            hard_edges,
            closed,
            ..
        } => {
            let mut m = build_lathe(
                profile,
                *segments,
                *hard_edges,
                *closed,
                material_id,
                chain_id,
                ground_contact,
            )?;
            m.layer = *layer;
            m.layer_tag = layer_tag.clone();
            if *mirrored_x {
                mirror_mesh_yz(&mut m);
            }
            m
        }
    };

    transform_mesh(&mut prim, world_transform);
    Ok(prim)
}

pub fn build_item_part(att: &AttachmentSpec) -> Result<MeshPrimitive, GeomError> {
    let (offset, rotation) = match att {
        AttachmentSpec::ProfileExtrude {
            offset, rotation, ..
        } => (*offset, *rotation),
        AttachmentSpec::Lathe {
            offset, rotation, ..
        } => (*offset, *rotation),
    };
    let xform = Mat4::from_rotation_translation(euler_deg_to_quat(rotation), Vec3::from(offset));
    build_attachment(att, xform, "item", false)
}

fn transform_mesh(mesh: &mut MeshPrimitive, xform: Mat4) {
    let normal_mat = xform.inverse().transpose();
    for p in &mut mesh.positions {
        let v = xform.transform_point3(Vec3::from(*p));
        *p = v.to_array();
    }
    for n in &mut mesh.normals {
        let nv = normal_mat.transform_vector3(Vec3::from(*n)).normalize_or_zero();
        *n = nv.to_array();
    }
}

fn signed_area_2d(pts: &[Vec2]) -> f32 {
    let mut area = 0.0f32;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        area += a.x * b.y - b.x * a.y;
    }
    area * 0.5
}

fn point_in_tri_2d(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let cross = |u: Vec2, v: Vec2| u.x * v.y - u.y * v.x;
    let d1 = cross(b - a, p - a);
    let d2 = cross(c - b, p - b);
    let d3 = cross(a - c, p - c);
    d1 >= -1e-6 && d2 >= -1e-6 && d3 >= -1e-6
}

fn triangulate_ccw(pts: &[Vec2]) -> Result<Vec<[usize; 3]>, GeomError> {
    if pts.len() < 3 {
        return Err(GeomError::InvalidPrimitive(
            "profile_extrude needs >= 3 points".to_string(),
        ));
    }
    let mut remaining: Vec<usize> = (0..pts.len()).collect();
    let mut tris = Vec::with_capacity(pts.len() - 2);
    let mut guard = 0;

    while remaining.len() > 3 {
        let n = remaining.len();
        let mut ear_found = false;
        for i in 0..n {
            let i_prev = remaining[(i + n - 1) % n];
            let i_curr = remaining[i];
            let i_next = remaining[(i + 1) % n];

            let a = pts[i_prev];
            let b = pts[i_curr];
            let c = pts[i_next];

            let ab = b - a;
            let ac = c - a;
            if ab.x * ac.y - ab.y * ac.x <= 1e-6 {
                continue;
            }

            let mut contains = false;
            for &other in &remaining {
                if other == i_prev || other == i_curr || other == i_next {
                    continue;
                }
                if point_in_tri_2d(pts[other], a, b, c) {
                    contains = true;
                    break;
                }
            }
            if !contains {
                tris.push([i_prev, i_curr, i_next]);
                remaining.remove(i);
                ear_found = true;
                break;
            }
        }
        if !ear_found {
            guard += 1;
            if guard > n {
                return Err(GeomError::InvalidPrimitive(
                    "self-intersecting or degenerate profile_extrude polygon".to_string(),
                ));
            }
        }
    }
    if remaining.len() == 3 {
        tris.push([remaining[0], remaining[1], remaining[2]]);
    }
    Ok(tris)
}

pub fn build_profile_extrude(
    raw_points: &[[f32; 2]],
    thickness: f32,
    bevel: f32,
    material_id: &str,
    chain_id: &str,
    ground_contact: bool,
) -> Result<MeshPrimitive, GeomError> {
    if raw_points.len() < 3 || thickness <= 0.0 {
        return Err(GeomError::InvalidPrimitive(
            "profile_extrude requires >= 3 points and thickness > 0".to_string(),
        ));
    }
    let mut pts: Vec<Vec2> = raw_points.iter().map(|p| Vec2::from(*p)).collect();
    if signed_area_2d(&pts) < 0.0 {
        pts.reverse();
    }

    let tris = triangulate_ccw(&pts)?;
    let half_t = thickness * 0.5;
    let b_z = bevel.clamp(0.0, half_t * 0.85);
    let inner_scale = if b_z > 1e-4 { 1.0 - (b_z / half_t) * 0.25 } else { 1.0 };

    let mut min_p = Vec2::splat(f32::MAX);
    let mut max_p = Vec2::splat(f32::MIN);
    let mut centroid = Vec2::ZERO;
    for p in &pts {
        min_p = min_p.min(*p);
        max_p = max_p.max(*p);
        centroid += *p;
    }
    centroid /= pts.len() as f32;
    let span = (max_p - min_p).max(Vec2::splat(1e-4));

    let uv_of = |p: Vec2| -> [f32; 2] {
        [(p.x - min_p.x) / span.x, (p.y - min_p.y) / span.y]
    };

    let mut prim = MeshPrimitive::new(
        material_id.to_string(),
        chain_id.to_string(),
        ground_contact,
    );

    let front_pts: Vec<Vec2> = pts
        .iter()
        .map(|p| centroid + (*p - centroid) * inner_scale)
        .collect();
    let back_pts = &front_pts;

    let z_front_face = half_t;
    let z_back_face = -half_t;
    let z_front_rim = half_t - b_z;
    let z_back_rim = -half_t + b_z;

    // Front face (+Z)
    for &[i0, i1, i2] in &tris {
        let p0 = Vec3::new(front_pts[i0].x, front_pts[i0].y, z_front_face);
        let p1 = Vec3::new(front_pts[i1].x, front_pts[i1].y, z_front_face);
        let p2 = Vec3::new(front_pts[i2].x, front_pts[i2].y, z_front_face);
        prim.push_flat_tri(p0, p1, p2, uv_of(front_pts[i0]), uv_of(front_pts[i1]), uv_of(front_pts[i2]));
    }

    // Back face (-Z)
    for &[i0, i1, i2] in &tris {
        let p0 = Vec3::new(back_pts[i0].x, back_pts[i0].y, z_back_face);
        let p1 = Vec3::new(back_pts[i2].x, back_pts[i2].y, z_back_face);
        let p2 = Vec3::new(back_pts[i1].x, back_pts[i1].y, z_back_face);
        prim.push_flat_tri(p0, p1, p2, uv_of(back_pts[i0]), uv_of(back_pts[i2]), uv_of(back_pts[i1]));
    }

    // Perimeter sides (+ optional bevels)
    let n = pts.len();
    for i in 0..n {
        let next = (i + 1) % n;
        let u0 = i as f32 / n as f32;
        let u1 = (i + 1) as f32 / n as f32;

        if b_z > 1e-4 {
            // Front bevel: front_pts -> pts
            let f0 = Vec3::new(front_pts[i].x, front_pts[i].y, z_front_face);
            let f1 = Vec3::new(front_pts[next].x, front_pts[next].y, z_front_face);
            let r0 = Vec3::new(pts[i].x, pts[i].y, z_front_rim);
            let r1 = Vec3::new(pts[next].x, pts[next].y, z_front_rim);
            prim.push_flat_tri(r0, r1, f1, [u0, 0.75], [u1, 0.75], [u1, 1.0]);
            prim.push_flat_tri(r0, f1, f0, [u0, 0.75], [u1, 1.0], [u0, 1.0]);

            // Center rim
            let b0 = Vec3::new(pts[i].x, pts[i].y, z_back_rim);
            let b1 = Vec3::new(pts[next].x, pts[next].y, z_back_rim);
            prim.push_flat_tri(b0, b1, r1, [u0, 0.25], [u1, 0.25], [u1, 0.75]);
            prim.push_flat_tri(b0, r1, r0, [u0, 0.25], [u1, 0.75], [u0, 0.75]);

            // Back bevel: pts -> back_pts
            let k0 = Vec3::new(back_pts[i].x, back_pts[i].y, z_back_face);
            let k1 = Vec3::new(back_pts[next].x, back_pts[next].y, z_back_face);
            prim.push_flat_tri(k0, k1, b1, [u0, 0.0], [u1, 0.0], [u1, 0.25]);
            prim.push_flat_tri(k0, b1, b0, [u0, 0.0], [u1, 0.25], [u0, 0.25]);
        } else {
            let f0 = Vec3::new(pts[i].x, pts[i].y, z_front_face);
            let f1 = Vec3::new(pts[next].x, pts[next].y, z_front_face);
            let b0 = Vec3::new(pts[i].x, pts[i].y, z_back_face);
            let b1 = Vec3::new(pts[next].x, pts[next].y, z_back_face);
            prim.push_flat_tri(b0, b1, f1, [u0, 0.0], [u1, 0.0], [u1, 1.0]);
            prim.push_flat_tri(b0, f1, f0, [u0, 0.0], [u1, 1.0], [u0, 1.0]);
        }
    }

    Ok(prim)
}

pub fn build_lathe(
    profile: &[[f32; 2]],
    segments: u32,
    hard_edges: bool,
    closed: bool,
    material_id: &str,
    chain_id: &str,
    ground_contact: bool,
) -> Result<MeshPrimitive, GeomError> {
    if profile.len() < 2 || segments < 3 {
        return Err(GeomError::InvalidPrimitive(
            "lathe requires >= 2 profile points and >= 3 segments".to_string(),
        ));
    }

    let segs = segments as usize;
    let mut prim = MeshPrimitive::new(
        material_id.to_string(),
        chain_id.to_string(),
        ground_contact,
    );

    // Ensure profile runs bottom-to-top in Y for consistent outward winding.
    let mut prof: Vec<[f32; 2]> = profile.to_vec();
    if prof.last().unwrap()[1] < prof.first().unwrap()[1] {
        prof.reverse();
    }

    let ring_point = |r: f32, y: f32, s: usize| -> Vec3 {
        let theta = (s as f32 / segs as f32) * TAU;
        // CCW in XZ when viewed from +Y is (cos theta, y, -sin theta)
        Vec3::new(r * theta.cos(), y, -r * theta.sin())
    };

    for p_idx in 0..prof.len() - 1 {
        let [r0, y0] = prof[p_idx];
        let [r1, y1] = prof[p_idx + 1];
        let v0 = p_idx as f32 / (prof.len() - 1) as f32;
        let v1 = (p_idx + 1) as f32 / (prof.len() - 1) as f32;

        for s in 0..segs {
            let s_next = (s + 1) % segs;
            let u0 = s as f32 / segs as f32;
            let u1 = (s + 1) as f32 / segs as f32;

            let a0 = ring_point(r0, y0, s);
            let a1 = ring_point(r0, y0, s_next);
            let b0 = ring_point(r1, y1, s);
            let b1 = ring_point(r1, y1, s_next);

            if hard_edges {
                if r0 > 1e-4 || r1 > 1e-4 {
                    if r0 <= 1e-4 {
                        prim.push_flat_tri(a0, b1, b0, [u0, v0], [u1, v1], [u0, v1]);
                    } else if r1 <= 1e-4 {
                        prim.push_flat_tri(a0, a1, b0, [u0, v0], [u1, v0], [u0, v1]);
                    } else {
                        prim.push_flat_tri(a0, a1, b1, [u0, v0], [u1, v0], [u1, v1]);
                        prim.push_flat_tri(a0, b1, b0, [u0, v0], [u1, v1], [u0, v1]);
                    }
                }
            } else {
                // Smooth radial normals blended with profile slope
                let dy = y1 - y0;
                let dr = r1 - r0;
                let slope_len = (dy * dy + dr * dr).sqrt().max(1e-5);
                let nr = dy / slope_len;
                let ny = -dr / slope_len;

                let norm_at = |s_idx: usize| -> Vec3 {
                    let theta = (s_idx as f32 / segs as f32) * TAU;
                    Vec3::new(nr * theta.cos(), ny, -nr * theta.sin()).normalize_or_zero()
                };
                let n_s = norm_at(s);
                let n_sn = norm_at(s_next);

                if r0 <= 1e-4 && r1 > 1e-4 {
                    prim.push_tri(a0, b1, b0, n_s, n_sn, n_s, [u0, v0], [u1, v1], [u0, v1]);
                } else if r1 <= 1e-4 && r0 > 1e-4 {
                    prim.push_tri(a0, a1, b0, n_s, n_sn, n_s, [u0, v0], [u1, v0], [u0, v1]);
                } else if r0 > 1e-4 && r1 > 1e-4 {
                    prim.push_tri(a0, a1, b1, n_s, n_sn, n_sn, [u0, v0], [u1, v0], [u1, v1]);
                    prim.push_tri(a0, b1, b0, n_s, n_sn, n_s, [u0, v0], [u1, v1], [u0, v1]);
                }
            }
        }
    }

    if closed {
        let [r_start, y_start] = prof[0];
        if r_start > 1e-4 {
            let center = Vec3::new(0.0, y_start, 0.0);
            for s in 0..segs {
                let s_next = (s + 1) % segs;
                let p0 = ring_point(r_start, y_start, s);
                let p1 = ring_point(r_start, y_start, s_next);
                prim.push_flat_tri(center, p1, p0, [0.5, 0.5], [0.8, 0.5], [0.5, 0.8]);
            }
        }
        let [r_end, y_end] = prof[prof.len() - 1];
        if r_end > 1e-4 {
            let center = Vec3::new(0.0, y_end, 0.0);
            for s in 0..segs {
                let s_next = (s + 1) % segs;
                let p0 = ring_point(r_end, y_end, s);
                let p1 = ring_point(r_end, y_end, s_next);
                prim.push_flat_tri(center, p0, p1, [0.5, 0.5], [0.8, 0.5], [0.5, 0.8]);
            }
        }
    }

    Ok(prim)
}
