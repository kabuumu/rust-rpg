use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompiledSkinMesh {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub colors: Vec<f32>,
    pub ao: Vec<f32>,
    pub joint_indices: Vec<u16>,
    pub joint_weights: Vec<f32>,
    pub indices: Vec<u32>,
    pub vertex_count: usize,
    pub triangle_count: usize,
}

#[derive(Debug, Clone)]
pub enum SdfShape {
    AnisoCapsule {
        a: [f32; 3],
        b: [f32; 3],
        right: [f32; 3],
        rx_start: f32,
        ry_start: f32,
        rx_end: f32,
        ry_end: f32,
    },
    AnisoEllipsoid {
        center: [f32; 3],
        radii: [f32; 3],
        rot_deg: [f32; 3],
    },
}

#[derive(Debug, Clone)]
pub struct SdfPrim {
    pub bone_idx: usize,
    pub rgb: [f32; 3],
    pub blend_k: f32,
    pub shape: SdfShape,
}

#[derive(Debug, Clone)]
pub struct SdfLimbGroup {
    pub attach_pos: [f32; 3],
    pub root_blend_k: f32,
    pub prims: Vec<SdfPrim>,
}

#[derive(Debug, Clone)]
pub struct EyeSocketCarve {
    pub center: [f32; 3],
    pub radius: f32,
}

#[derive(Debug, Clone)]
pub struct ParametricHeadInput {
    pub head_bone_idx: usize,
    pub jaw_bone_idx: Option<usize>,
    pub center: [f32; 3],
    pub width: f32,
    pub height: f32,
    pub depth: f32,
    pub pitch_deg: f32,
    pub brow_scale: f32,
    pub jaw_width: Option<f32>,
    pub jaw_height: Option<f32>,
    pub jaw_depth: Option<f32>,
    pub snout_enabled: bool,
    pub snout_start: [f32; 3],
    pub snout_end: [f32; 3],
    pub snout_rx0: f32,
    pub snout_ry0: f32,
    pub snout_rx1: f32,
    pub snout_ry1: f32,
    pub jaw_rest: Option<[f32; 3]>,
    pub jaw_end: Option<[f32; 3]>,
    pub eye_offset_x: f32,
    pub eye_offset_y: f32,
    pub eye_offset_z: f32,
    pub eye_radius: f32,
    pub socket_depth: f32,
    pub socket_radius_scale: f32,
    pub rgb_primary: [f32; 3],
    pub rgb_secondary: [f32; 3],
}

pub struct SdfInput {
    pub scale: f32,
    pub trunk_prims: Vec<SdfPrim>,
    pub limb_groups: Vec<SdfLimbGroup>,
    pub eye_carves: Vec<EyeSocketCarve>,
    pub parametric_head: Option<ParametricHeadInput>,
    pub bone_parents: Vec<Option<usize>>,
    pub bone_children: Vec<Vec<usize>>,
}

#[inline]
fn v3_sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn v3_dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn v3_cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn v3_len(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

#[inline]
fn v3_norm(a: [f32; 3]) -> [f32; 3] {
    let l = v3_len(a);
    if l > 1e-6 {
        [a[0] / l, a[1] / l, a[2] / l]
    } else {
        [0.0, 1.0, 0.0]
    }
}

#[inline]
fn smin(a: f32, b: f32, k: f32) -> f32 {
    if k <= 1e-5 {
        return a.min(b);
    }
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    b + (a - b) * h - k * h * (1.0 - h)
}

#[inline]
fn smax(a: f32, b: f32, k: f32) -> f32 {
    if k <= 1e-5 {
        return a.max(b);
    }
    let h = (0.5 - 0.5 * (b - a) / k).clamp(0.0, 1.0);
    b + (a - b) * h + k * h * (1.0 - h)
}

#[inline]
fn ellipsoid_sdf_local(q: [f32; 3], r: [f32; 3]) -> f32 {
    let rx = r[0].max(1e-4);
    let ry = r[1].max(1e-4);
    let rz = r[2].max(1e-4);
    let k0 = ((q[0] / rx).powi(2) + (q[1] / ry).powi(2) + (q[2] / rz).powi(2)).sqrt();
    if k0 < 1e-6 {
        return -rx.min(ry).min(rz);
    }
    let k1 = ((q[0] / (rx * rx)).powi(2) + (q[1] / (ry * ry)).powi(2) + (q[2] / (rz * rz)).powi(2))
        .sqrt();
    if k1 < 1e-8 {
        return -rx.min(ry).min(rz);
    }
    k0 * (k0 - 1.0) / k1
}

fn rotate_inv_euler_deg(v: [f32; 3], rot_deg: [f32; 3]) -> [f32; 3] {
    if rot_deg[0].abs() < 1e-4 && rot_deg[1].abs() < 1e-4 && rot_deg[2].abs() < 1e-4 {
        return v;
    }
    // Inverse of Y * X * Z
    let (sx, cx) = (-rot_deg[0].to_radians()).sin_cos();
    let (sy, cy) = (-rot_deg[1].to_radians()).sin_cos();
    let (sz, cz) = (-rot_deg[2].to_radians()).sin_cos();

    // R_y(-ry)
    let x1 = v[0] * cy + v[2] * sy;
    let y1 = v[1];
    let z1 = -v[0] * sy + v[2] * cy;

    // R_x(-rx)
    let x2 = x1;
    let y2 = y1 * cx - z1 * sx;
    let z2 = y1 * sx + z1 * cx;

    // R_z(-rz)
    [x2 * cz - y2 * sz, x2 * sz + y2 * cz, z2]
}

fn eval_shape_sdf(p: [f32; 3], shape: &SdfShape) -> f32 {
    match shape {
        SdfShape::AnisoCapsule {
            a,
            b,
            right,
            rx_start,
            ry_start,
            rx_end,
            ry_end,
        } => {
            let ab = v3_sub(*b, *a);
            let ab_len = v3_len(ab);
            if ab_len < 1e-5 {
                let q = v3_sub(p, *a);
                let r_min = rx_start.min(*ry_start);
                return ellipsoid_sdf_local(q, [*rx_start, *ry_start, r_min]);
            }
            let dir = [ab[0] / ab_len, ab[1] / ab_len, ab[2] / ab_len];
            let mut r_axis = v3_sub(
                *right,
                [
                    dir[0] * v3_dot(*right, dir),
                    dir[1] * v3_dot(*right, dir),
                    dir[2] * v3_dot(*right, dir),
                ],
            );
            if v3_len(r_axis) < 1e-4 {
                let fallback = if dir[0].abs() < 0.9 {
                    [1.0, 0.0, 0.0]
                } else {
                    [0.0, 0.0, 1.0]
                };
                r_axis = v3_cross(fallback, dir);
            }
            r_axis = v3_norm(r_axis);
            let f_axis = v3_norm(v3_cross(dir, r_axis));

            let pa = v3_sub(p, *a);
            let w = v3_dot(pa, dir);
            let t = (w / ab_len).clamp(0.0, 1.0);
            let dz = w - t * ab_len;
            let dx = v3_dot(pa, r_axis);
            let dy = v3_dot(pa, f_axis);

            let rx = rx_start + (rx_end - rx_start) * t;
            let ry = ry_start + (ry_end - ry_start) * t;
            let rz = rx.min(ry);
            ellipsoid_sdf_local([dx, dy, dz], [rx, ry, rz])
        }
        SdfShape::AnisoEllipsoid {
            center,
            radii,
            rot_deg,
        } => {
            let local = rotate_inv_euler_deg(v3_sub(p, *center), *rot_deg);
            ellipsoid_sdf_local(local, *radii)
        }
    }
}

fn eval_sdf(p: [f32; 3], input: &SdfInput) -> f32 {
    let mut d_trunk = f32::INFINITY;
    for (i, prim) in input.trunk_prims.iter().enumerate() {
        let d = eval_shape_sdf(p, &prim.shape);
        if i == 0 {
            d_trunk = d;
        } else {
            d_trunk = smin(d_trunk, d, prim.blend_k);
        }
    }

    let mut d_total = d_trunk;
    let falloff_near = 0.045 * input.scale;
    let falloff_far = 0.11 * input.scale;

    for group in &input.limb_groups {
        let mut d_limb = f32::INFINITY;
        for (i, prim) in group.prims.iter().enumerate() {
            let d = eval_shape_sdf(p, &prim.shape);
            if i == 0 {
                d_limb = d;
            } else {
                d_limb = smin(d_limb, d, prim.blend_k);
            }
        }
        // Attenuate root blend away from attachment point so limbs never web into torso/each other
        let dist_attach = v3_len(v3_sub(p, group.attach_pos));
        let u =
            ((dist_attach - falloff_near) / (falloff_far - falloff_near).max(1e-4)).clamp(0.0, 1.0);
        let smooth_u = u * u * (3.0 - 2.0 * u);
        let k_eff = group.root_blend_k * (1.0 - smooth_u);
        d_total = smin(d_total, d_limb, k_eff);
    }

    // Carve recessed eye sockets into the cranium
    let socket_k = 0.014 * input.scale;
    for carve in &input.eye_carves {
        let d_eye = v3_len(v3_sub(p, carve.center)) - carve.radius;
        d_total = smax(d_total, -d_eye, socket_k);
    }

    d_total
}

fn eval_grad(p: [f32; 3], eps: f32, input: &SdfInput) -> [f32; 3] {
    let dx = eval_sdf([p[0] + eps, p[1], p[2]], input) - eval_sdf([p[0] - eps, p[1], p[2]], input);
    let dy = eval_sdf([p[0], p[1] + eps, p[2]], input) - eval_sdf([p[0], p[1] - eps, p[2]], input);
    let dz = eval_sdf([p[0], p[1], p[2] + eps], input) - eval_sdf([p[0], p[1], p[2] - eps], input);
    v3_norm([dx, dy, dz])
}

fn compute_aabb(input: &SdfInput) -> ([f32; 3], [f32; 3]) {
    let mut bmin = [f32::INFINITY; 3];
    let mut bmax = [f32::NEG_INFINITY; 3];

    let all_prims = input
        .trunk_prims
        .iter()
        .chain(input.limb_groups.iter().flat_map(|g| g.prims.iter()));

    for prim in all_prims {
        match &prim.shape {
            SdfShape::AnisoCapsule {
                a,
                b,
                rx_start,
                ry_start,
                rx_end,
                ry_end,
                ..
            } => {
                let r0 = rx_start.max(*ry_start);
                let r1 = rx_end.max(*ry_end);
                for axis in 0..3 {
                    bmin[axis] = bmin[axis].min(a[axis] - r0).min(b[axis] - r1);
                    bmax[axis] = bmax[axis].max(a[axis] + r0).max(b[axis] + r1);
                }
            }
            SdfShape::AnisoEllipsoid { center, radii, .. } => {
                let r = radii[0].max(radii[1]).max(radii[2]);
                for axis in 0..3 {
                    bmin[axis] = bmin[axis].min(center[axis] - r);
                    bmax[axis] = bmax[axis].max(center[axis] + r);
                }
            }
        }
    }

    let pad = 0.14 * input.scale;
    for axis in 0..3 {
        bmin[axis] -= pad;
        bmax[axis] += pad;
    }
    (bmin, bmax)
}

pub fn build_sdf_skin_mesh(input: &SdfInput, resolution: u32) -> CompiledSkinMesh {
    let res = resolution.clamp(24, 72);
    let (bmin, bmax) = compute_aabb(input);
    let span = [bmax[0] - bmin[0], bmax[1] - bmin[1], bmax[2] - bmin[2]];
    let max_span = span[0].max(span[1]).max(span[2]).max(0.2);
    let voxel = max_span / (res as f32);

    let nx = ((span[0] / voxel).ceil() as usize).max(4);
    let ny = ((span[1] / voxel).ceil() as usize).max(4);
    let nz = ((span[2] / voxel).ceil() as usize).max(4);

    let grid_val = |ix: usize, iy: usize, iz: usize| -> [f32; 3] {
        [
            bmin[0] + (ix as f32) * voxel,
            bmin[1] + (iy as f32) * voxel,
            bmin[2] + (iz as f32) * voxel,
        ]
    };

    let sx = nx + 1;
    let sy = ny + 1;
    let sz = nz + 1;
    let mut field = vec![0.0f32; sx * sy * sz];
    let idx3 = |ix: usize, iy: usize, iz: usize| -> usize { (iz * sy + iy) * sx + ix };

    for iz in 0..sz {
        for iy in 0..sy {
            for ix in 0..sx {
                let p = grid_val(ix, iy, iz);
                field[idx3(ix, iy, iz)] = eval_sdf(p, input);
            }
        }
    }

    // Cell-to-vertex map (nx * ny * nz)
    let mut cell_vert = vec![u32::MAX; nx * ny * nz];
    let cidx = |ix: usize, iy: usize, iz: usize| -> usize { (iz * ny + iy) * nx + ix };

    let mut positions: Vec<f32> = Vec::new();
    let mut normals: Vec<f32> = Vec::new();
    let mut colors: Vec<f32> = Vec::new();
    let mut ao: Vec<f32> = Vec::new();
    let mut joint_indices: Vec<u16> = Vec::new();
    let mut joint_weights: Vec<f32> = Vec::new();

    const EDGE_CORNERS: [(usize, usize); 12] = [
        (0, 1),
        (2, 3),
        (4, 5),
        (6, 7),
        (0, 2),
        (1, 3),
        (4, 6),
        (5, 7),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];

    let all_prims: Vec<&SdfPrim> = input
        .trunk_prims
        .iter()
        .chain(input.limb_groups.iter().flat_map(|g| g.prims.iter()))
        .collect();

    let grad_eps = (voxel * 0.35).max(0.002);
    let color_sigma = (0.024 * input.scale).max(0.008);
    let skin_sigma = (0.055 * input.scale).max(0.015);
    let ao_steps = [
        0.025 * input.scale,
        0.06 * input.scale,
        0.11 * input.scale,
        0.18 * input.scale,
    ];

    for iz in 0..nz {
        for iy in 0..ny {
            for ix in 0..nx {
                let mut corners_pos = [[0.0f32; 3]; 8];
                let mut corners_d = [0.0f32; 8];
                let mut mask = 0u8;
                for c in 0..8 {
                    let cx = ix + (c & 1);
                    let cy = iy + ((c >> 1) & 1);
                    let cz = iz + ((c >> 2) & 1);
                    let d = field[idx3(cx, cy, cz)];
                    corners_d[c] = d;
                    corners_pos[c] = grid_val(cx, cy, cz);
                    if d < 0.0 {
                        mask |= 1 << c;
                    }
                }
                if mask == 0 || mask == 255 {
                    continue;
                }

                // Surface Nets: average zero-crossings on sign-changing edges
                let mut sum_p = [0.0f32; 3];
                let mut cross_count = 0u32;
                for &(a, b) in &EDGE_CORNERS {
                    let da = corners_d[a];
                    let db = corners_d[b];
                    if (da < 0.0) != (db < 0.0) {
                        let t = (da / (da - db)).clamp(0.0, 1.0);
                        for k in 0..3 {
                            sum_p[k] +=
                                corners_pos[a][k] + (corners_pos[b][k] - corners_pos[a][k]) * t;
                        }
                        cross_count += 1;
                    }
                }
                if cross_count == 0 {
                    continue;
                }
                let mut p = [
                    sum_p[0] / (cross_count as f32),
                    sum_p[1] / (cross_count as f32),
                    sum_p[2] / (cross_count as f32),
                ];

                // 2 light surface-projection relaxation steps clamped to cell bounds
                let cmin = corners_pos[0];
                let cmax = corners_pos[7];
                for _ in 0..2 {
                    let d = eval_sdf(p, input);
                    let g = eval_grad(p, grad_eps, input);
                    for k in 0..3 {
                        p[k] = (p[k] - d * g[k]).clamp(cmin[k], cmax[k]);
                    }
                }

                let n = eval_grad(p, grad_eps, input);

                // SDF cavity AO
                let mut ao_acc = 0.0f32;
                let mut weight_acc = 0.0f32;
                for (si, &step_d) in ao_steps.iter().enumerate() {
                    let sp = [
                        p[0] + n[0] * step_d,
                        p[1] + n[1] * step_d,
                        p[2] + n[2] * step_d,
                    ];
                    let sd = eval_sdf(sp, input);
                    let w = 1.0 / ((si + 1) as f32);
                    let ratio = (sd / step_d).clamp(0.0, 1.0);
                    ao_acc += w * ratio;
                    weight_acc += w;
                }
                let vert_ao = (0.25 + 0.75 * (ao_acc / weight_acc)).clamp(0.25, 1.0);

                // Smooth color blending & nearest-bone search
                let mut col_acc = [0.0f32; 3];
                let mut col_w_sum = 0.0f32;
                let mut best_bone = 0usize;
                let mut best_dist = f32::INFINITY;

                // Track per-bone min SDF distance for locality-aware skinning
                let num_bones = input.bone_parents.len();
                let mut bone_dists = vec![f32::INFINITY; num_bones];

                for prim in &all_prims {
                    let d = eval_shape_sdf(p, &prim.shape);
                    let surf_d = d.abs();
                    if surf_d < bone_dists[prim.bone_idx] {
                        bone_dists[prim.bone_idx] = surf_d;
                    }
                    if surf_d < best_dist {
                        best_dist = surf_d;
                        best_bone = prim.bone_idx;
                    }
                    let cw = (-d.max(0.0) / color_sigma).exp();
                    col_acc[0] += prim.rgb[0] * cw;
                    col_acc[1] += prim.rgb[1] * cw;
                    col_acc[2] += prim.rgb[2] * cw;
                    col_w_sum += cw;
                }

                if col_w_sum > 1e-8 {
                    col_acc[0] /= col_w_sum;
                    col_acc[1] /= col_w_sum;
                    col_acc[2] /= col_w_sum;
                } else {
                    col_acc = [0.5, 0.5, 0.5];
                }

                // Locality-aware skinning: restrict to { best_bone, parent(best_bone), children(best_bone) }
                let mut candidates: Vec<(usize, f32)> = Vec::with_capacity(6);
                candidates.push((best_bone, bone_dists[best_bone]));
                if let Some(parent_idx) = input.bone_parents[best_bone] {
                    if bone_dists[parent_idx].is_finite() {
                        candidates.push((parent_idx, bone_dists[parent_idx]));
                    }
                }
                for &child_idx in &input.bone_children[best_bone] {
                    if bone_dists[child_idx].is_finite()
                        && !candidates.iter().any(|c| c.0 == child_idx)
                    {
                        candidates.push((child_idx, bone_dists[child_idx]));
                    }
                }
                candidates
                    .sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
                candidates.truncate(4);

                let mut j_idx = [best_bone as u16; 4];
                let mut j_w = [0.0f32; 4];
                let mut w_sum = 0.0f32;
                let d_min = candidates[0].1;
                for (ci, &(b_idx, d_val)) in candidates.iter().enumerate() {
                    let w = (-(d_val - d_min).max(0.0) / skin_sigma).exp();
                    j_idx[ci] = b_idx as u16;
                    j_w[ci] = w;
                    w_sum += w;
                }
                if w_sum > 1e-8 {
                    for w in &mut j_w {
                        *w /= w_sum;
                    }
                } else {
                    j_w = [1.0, 0.0, 0.0, 0.0];
                }

                let v_id = (positions.len() / 3) as u32;
                cell_vert[cidx(ix, iy, iz)] = v_id;
                positions.extend_from_slice(&p);
                normals.extend_from_slice(&n);
                colors.extend_from_slice(&col_acc);
                ao.push(vert_ao);
                joint_indices.extend_from_slice(&j_idx);
                joint_weights.extend_from_slice(&j_w);
            }
        }
    }

    let mut indices: Vec<u32> = Vec::new();
    let emit_quad = |indices: &mut Vec<u32>, v0: u32, v1: u32, v2: u32, v3: u32, flip: bool| {
        if flip {
            indices.extend_from_slice(&[v0, v3, v2, v0, v2, v1]);
        } else {
            indices.extend_from_slice(&[v0, v1, v2, v0, v2, v3]);
        }
    };

    // X-directed interior edges
    for iz in 1..nz {
        for iy in 1..ny {
            for ix in 0..nx {
                let d0 = field[idx3(ix, iy, iz)];
                let d1 = field[idx3(ix + 1, iy, iz)];
                if (d0 < 0.0) != (d1 < 0.0) {
                    let v0 = cell_vert[cidx(ix, iy - 1, iz - 1)];
                    let v1 = cell_vert[cidx(ix, iy, iz - 1)];
                    let v2 = cell_vert[cidx(ix, iy, iz)];
                    let v3 = cell_vert[cidx(ix, iy - 1, iz)];
                    if v0 != u32::MAX && v1 != u32::MAX && v2 != u32::MAX && v3 != u32::MAX {
                        emit_quad(&mut indices, v0, v1, v2, v3, d0 >= 0.0);
                    }
                }
            }
        }
    }

    // Y-directed interior edges
    for iz in 1..nz {
        for iy in 0..ny {
            for ix in 1..nx {
                let d0 = field[idx3(ix, iy, iz)];
                let d1 = field[idx3(ix, iy + 1, iz)];
                if (d0 < 0.0) != (d1 < 0.0) {
                    let v0 = cell_vert[cidx(ix - 1, iy, iz - 1)];
                    let v1 = cell_vert[cidx(ix - 1, iy, iz)];
                    let v2 = cell_vert[cidx(ix, iy, iz)];
                    let v3 = cell_vert[cidx(ix, iy, iz - 1)];
                    if v0 != u32::MAX && v1 != u32::MAX && v2 != u32::MAX && v3 != u32::MAX {
                        emit_quad(&mut indices, v0, v1, v2, v3, d0 >= 0.0);
                    }
                }
            }
        }
    }

    // Z-directed interior edges
    for iz in 0..nz {
        for iy in 1..ny {
            for ix in 1..nx {
                let d0 = field[idx3(ix, iy, iz)];
                let d1 = field[idx3(ix, iy, iz + 1)];
                if (d0 < 0.0) != (d1 < 0.0) {
                    let v0 = cell_vert[cidx(ix - 1, iy - 1, iz)];
                    let v1 = cell_vert[cidx(ix, iy - 1, iz)];
                    let v2 = cell_vert[cidx(ix, iy, iz)];
                    let v3 = cell_vert[cidx(ix - 1, iy, iz)];
                    if v0 != u32::MAX && v1 != u32::MAX && v2 != u32::MAX && v3 != u32::MAX {
                        emit_quad(&mut indices, v0, v1, v2, v3, d0 >= 0.0);
                    }
                }
            }
        }
    }

    if let Some(head) = &input.parametric_head {
        append_parametric_head_mesh(
            head,
            input.scale,
            &mut positions,
            &mut normals,
            &mut colors,
            &mut ao,
            &mut joint_indices,
            &mut joint_weights,
            &mut indices,
        );
    }

    let vertex_count = positions.len() / 3;
    let triangle_count = indices.len() / 3;

    CompiledSkinMesh {
        positions,
        normals,
        colors,
        ao,
        joint_indices,
        joint_weights,
        indices,
        vertex_count,
        triangle_count,
    }
}

fn rotate_euler_x_deg(v: [f32; 3], rx_deg: f32) -> [f32; 3] {
    if rx_deg.abs() < 1e-4 {
        return v;
    }
    let (s, c) = rx_deg.to_radians().sin_cos();
    [v[0], v[1] * c - v[2] * s, v[1] * s + v[2] * c]
}

#[allow(clippy::too_many_arguments)]
fn append_parametric_head_mesh(
    h: &ParametricHeadInput,
    scale: f32,
    positions: &mut Vec<f32>,
    normals: &mut Vec<f32>,
    colors: &mut Vec<f32>,
    ao: &mut Vec<f32>,
    joint_indices: &mut Vec<u16>,
    joint_weights: &mut Vec<f32>,
    indices: &mut Vec<u32>,
) {
    let lon_segs: usize = 24;
    let lat_segs: usize = 18;
    let rx = h.width * 0.5;
    let ry = h.height * 0.5;
    let rz = h.depth * 0.5;
    let socket_r = (h.eye_radius * h.socket_radius_scale).max(0.012 * scale);

    let eval_head_pt = |theta: f32, phi: f32| -> ([f32; 3], f32) {
        // theta in [0, PI] (top -> bottom), phi in [0, 2*PI] (0 = +Z front)
        let st = theta.sin();
        let ct = theta.cos();
        let sp = phi.sin();
        let cp = phi.cos();
        let ux = st * sp;
        let uy = ct;
        let uz = st * cp;

        // Base sculpted skull with jaw taper & chin mass
        let mut lx = ux * rx;
        let mut ly = uy * ry;
        let mut lz = uz * rz;

        if uy < 0.0 {
            let t = (-uy).clamp(0.0, 1.0);
            let jaw_scale = h
                .jaw_width
                .map(|jw| (jw / h.width).clamp(0.55, 1.0))
                .unwrap_or(0.72);
            let taper = 1.0 - (1.0 - jaw_scale) * t.powf(1.25);
            lx *= taper;
            // Subtle chin & jawline projection forward
            if uz > 0.0 {
                let chin_proj = h
                    .jaw_depth
                    .map(|jd| (jd - h.depth * 0.6) * 0.25)
                    .unwrap_or(0.015 * scale)
                    .max(0.0);
                let chin_bump = (-(t - 0.65).powi(2) / 0.14).exp() * uz.powf(1.4);
                lz += chin_proj * chin_bump;
                ly -= 0.012 * scale * chin_bump;
            }
        }

        // Pronounced dark-fantasy brow ridge above eyes
        let mut vert_ao = 1.0f32;
        if h.brow_scale > 1.0 && uz > 0.2 {
            let brow_y = h.eye_offset_y + h.eye_radius * 1.45;
            let dy = (ly - brow_y) / (0.020 * scale).max(1e-4);
            let dx = lx / (rx * 0.78).max(1e-4);
            let brow_g = (-(dy * dy + dx * dx * 0.55)).exp() * uz.clamp(0.0, 1.0);
            lz += (h.brow_scale - 1.0) * 0.095 * scale * brow_g;
            // Deepen shadow directly beneath brow
            let under_dy = (ly - (brow_y - 0.017 * scale)) / (0.016 * scale).max(1e-4);
            let under_g = (-(under_dy * under_dy + dx * dx * 0.75)).exp() * uz.clamp(0.0, 1.0);
            vert_ao -= 0.32 * under_g;
        }

        // Sculpted nose bridge when no animal snout is enabled
        if !h.snout_enabled && uz > 0.4 {
            let nose_w = (0.014 * scale).max(1e-4);
            let dx = lx / nose_w;
            let dy = (ly - (h.eye_offset_y - 0.026 * scale)) / (0.034 * scale).max(1e-4);
            let nose_g = (-(dx * dx + dy * dy)).exp() * uz;
            lz += 0.028 * scale * nose_g;
            // Subtle shadow under nose tip
            let under_nose = (-(dx * dx * 0.8
                + ((ly - (h.eye_offset_y - 0.052 * scale)) / (0.012 * scale)).powi(2)))
            .exp()
                * uz;
            vert_ao -= 0.24 * under_nose;
        }

        // Smoothly indented orbital eye sockets (left and right)
        if uz > 0.2 {
            for sign in [1.0f32, -1.0f32] {
                let ex = sign * h.eye_offset_x;
                let ey = h.eye_offset_y;
                let d2 = ((lx - ex) / socket_r).powi(2) + ((ly - ey) / (socket_r * 0.85)).powi(2);
                if d2 < 4.0 {
                    let g = (-d2 * 1.4).exp();
                    lz -= h.socket_depth * 1.25 * g;
                    vert_ao -= 0.62 * g;
                }
            }
        }

        // Under-jaw cavity AO
        if uy < -0.55 {
            vert_ao -= 0.28 * ((-uy - 0.55) / 0.45).clamp(0.0, 1.0);
        }

        let rotated = rotate_euler_x_deg([lx, ly, lz], h.pitch_deg);
        let wp = [
            h.center[0] + rotated[0],
            h.center[1] + rotated[1],
            h.center[2] + rotated[2],
        ];
        (wp, vert_ao.clamp(0.28, 1.0))
    };

    let base_vert = (positions.len() / 3) as u32;
    let mut grid_pts: Vec<[f32; 3]> = Vec::with_capacity((lat_segs + 1) * (lon_segs + 1));
    let mut grid_ao: Vec<f32> = Vec::with_capacity((lat_segs + 1) * (lon_segs + 1));

    for ilat in 0..=lat_segs {
        let v = (ilat as f32) / (lat_segs as f32);
        let theta = 0.002 + v * (std::f32::consts::PI - 0.004);
        for ilon in 0..=lon_segs {
            let u = (ilon as f32) / (lon_segs as f32);
            let phi = u * std::f32::consts::TAU;
            let (pt, a) = eval_head_pt(theta, phi);
            grid_pts.push(pt);
            grid_ao.push(a);
        }
    }

    let stride = lon_segs + 1;
    let hb = h.head_bone_idx as u16;
    for ilat in 0..=lat_segs {
        for ilon in 0..=lon_segs {
            let idx = ilat * stride + ilon;
            let p = grid_pts[idx];
            let ilat_prev = ilat.saturating_sub(1);
            let ilat_next = (ilat + 1).min(lat_segs);
            let ilon_prev = if ilon == 0 { lon_segs - 1 } else { ilon - 1 };
            let ilon_next = if ilon == lon_segs { 1 } else { ilon + 1 };

            let p_up = grid_pts[ilat_prev * stride + ilon];
            let p_dn = grid_pts[ilat_next * stride + ilon];
            let p_l = grid_pts[ilat * stride + ilon_prev];
            let p_r = grid_pts[ilat * stride + ilon_next];

            let d_theta = v3_sub(p_dn, p_up);
            let d_phi = v3_sub(p_r, p_l);
            let mut n = v3_cross(d_theta, d_phi);
            if v3_len(n) < 1e-6 {
                n = v3_sub(p, h.center);
            }
            n = v3_norm(n);

            positions.extend_from_slice(&p);
            normals.extend_from_slice(&n);
            colors.extend_from_slice(&h.rgb_primary);
            ao.push(grid_ao[idx]);
            joint_indices.extend_from_slice(&[hb, hb, hb, hb]);
            joint_weights.extend_from_slice(&[1.0, 0.0, 0.0, 0.0]);
        }
    }

    for ilat in 0..lat_segs {
        for ilon in 0..lon_segs {
            let a = base_vert + (ilat * stride + ilon) as u32;
            let b = base_vert + ((ilat + 1) * stride + ilon) as u32;
            let c = base_vert + ((ilat + 1) * stride + ilon + 1) as u32;
            let d = base_vert + (ilat * stride + ilon + 1) as u32;
            indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }

    // Optional parametric snout & hinged jaw for snouted creatures
    if h.snout_enabled {
        append_parametric_capsule(
            h.snout_start,
            h.snout_end,
            h.snout_rx0,
            h.snout_ry0,
            h.snout_rx1,
            h.snout_ry1,
            h.rgb_secondary,
            h.head_bone_idx as u16,
            positions,
            normals,
            colors,
            ao,
            joint_indices,
            joint_weights,
            indices,
        );
        if let (Some(j_idx), Some(j_start), Some(j_end)) = (h.jaw_bone_idx, h.jaw_rest, h.jaw_end) {
            append_parametric_capsule(
                j_start,
                j_end,
                h.snout_rx0 * 0.72,
                h.snout_ry0 * 0.65,
                h.snout_rx1 * 0.68,
                h.snout_ry1 * 0.58,
                h.rgb_secondary,
                j_idx as u16,
                positions,
                normals,
                colors,
                ao,
                joint_indices,
                joint_weights,
                indices,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn append_parametric_capsule(
    a: [f32; 3],
    b: [f32; 3],
    rx0: f32,
    ry0: f32,
    rx1: f32,
    ry1: f32,
    rgb: [f32; 3],
    bone_idx: u16,
    positions: &mut Vec<f32>,
    normals: &mut Vec<f32>,
    colors: &mut Vec<f32>,
    ao: &mut Vec<f32>,
    joint_indices: &mut Vec<u16>,
    joint_weights: &mut Vec<f32>,
    indices: &mut Vec<u32>,
) {
    let ab = v3_sub(b, a);
    let len = v3_len(ab).max(1e-4);
    let dir = [ab[0] / len, ab[1] / len, ab[2] / len];
    let right = v3_norm(v3_cross(
        if dir[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        },
        dir,
    ));
    let up = v3_norm(v3_cross(dir, right));

    let segs: usize = 14;
    let rings: usize = 6;
    let base_v = (positions.len() / 3) as u32;
    let stride = segs + 1;

    for r in 0..=rings {
        let u = (r as f32) / (rings as f32);
        let cap_scale = if r == 0 || r == rings { 0.35 } else { 1.0 };
        let rx = (rx0 + (rx1 - rx0) * u) * cap_scale;
        let ry = (ry0 + (ry1 - ry0) * u) * cap_scale;
        let center = [a[0] + ab[0] * u, a[1] + ab[1] * u, a[2] + ab[2] * u];
        for s in 0..=segs {
            let phi = ((s as f32) / (segs as f32)) * std::f32::consts::TAU;
            let (sp, cp) = phi.sin_cos();
            let offset = [
                right[0] * cp * rx + up[0] * sp * ry,
                right[1] * cp * rx + up[1] * sp * ry,
                right[2] * cp * rx + up[2] * sp * ry,
            ];
            let p = [
                center[0] + offset[0],
                center[1] + offset[1],
                center[2] + offset[2],
            ];
            let n = v3_norm(offset);
            positions.extend_from_slice(&p);
            normals.extend_from_slice(&n);
            colors.extend_from_slice(&rgb);
            ao.push(0.88);
            joint_indices.extend_from_slice(&[bone_idx, bone_idx, bone_idx, bone_idx]);
            joint_weights.extend_from_slice(&[1.0, 0.0, 0.0, 0.0]);
        }
    }

    for r in 0..rings {
        for s in 0..segs {
            let i0 = base_v + (r * stride + s) as u32;
            let i1 = base_v + ((r + 1) * stride + s) as u32;
            let i2 = base_v + ((r + 1) * stride + s + 1) as u32;
            let i3 = base_v + (r * stride + s + 1) as u32;
            indices.extend_from_slice(&[i0, i2, i1, i0, i3, i2]);
        }
    }
}
