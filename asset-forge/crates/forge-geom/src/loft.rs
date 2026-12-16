use crate::skeleton::{EvaluatedChain, GeomError};
use forge_schema::{CapStyle, GeometryConfig, LoftSpec, MeshLayer, RingSpec};
use glam::Vec3;
use std::collections::BTreeMap;
use std::f32::consts::TAU;

#[derive(Debug, Clone)]
pub struct MeshPrimitive {
    pub material_id: String,
    pub layer: MeshLayer,
    pub layer_tag: Option<String>,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub colors: Vec<[f32; 4]>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub chain_id: String,
    pub ground_contact: bool,
}

impl MeshPrimitive {
    pub fn new(material_id: String, chain_id: String, ground_contact: bool) -> Self {
        Self::new_layered(material_id, MeshLayer::Base, chain_id, ground_contact)
    }

    pub fn new_layered(
        material_id: String,
        layer: MeshLayer,
        chain_id: String,
        ground_contact: bool,
    ) -> Self {
        Self {
            material_id,
            layer,
            layer_tag: None,
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            colors: Vec::new(),
            joints: Vec::new(),
            weights: Vec::new(),
            indices: Vec::new(),
            chain_id,
            ground_contact,
        }
    }

    pub fn push_tri_skinned(
        &mut self,
        p0: Vec3,
        p1: Vec3,
        p2: Vec3,
        n0: Vec3,
        n1: Vec3,
        n2: Vec3,
        uv0: [f32; 2],
        uv1: [f32; 2],
        uv2: [f32; 2],
        j0: [u16; 4],
        w0: [f32; 4],
        j1: [u16; 4],
        w1: [f32; 4],
        j2: [u16; 4],
        w2: [f32; 4],
    ) {
        let base = self.positions.len() as u32;
        self.positions.push(p0.to_array());
        self.positions.push(p1.to_array());
        self.positions.push(p2.to_array());
        self.normals.push(n0.normalize_or_zero().to_array());
        self.normals.push(n1.normalize_or_zero().to_array());
        self.normals.push(n2.normalize_or_zero().to_array());
        self.uvs.push(uv0);
        self.uvs.push(uv1);
        self.uvs.push(uv2);
        self.colors.push([1.0, 1.0, 1.0, 1.0]);
        self.colors.push([1.0, 1.0, 1.0, 1.0]);
        self.colors.push([1.0, 1.0, 1.0, 1.0]);
        self.joints.push(j0);
        self.joints.push(j1);
        self.joints.push(j2);
        self.weights.push(w0);
        self.weights.push(w1);
        self.weights.push(w2);
        self.indices.push(base);
        self.indices.push(base + 1);
        self.indices.push(base + 2);
    }

    pub fn push_tri(
        &mut self,
        p0: Vec3,
        p1: Vec3,
        p2: Vec3,
        n0: Vec3,
        n1: Vec3,
        n2: Vec3,
        uv0: [f32; 2],
        uv1: [f32; 2],
        uv2: [f32; 2],
    ) {
        self.push_tri_skinned(
            p0,
            p1,
            p2,
            n0,
            n1,
            n2,
            uv0,
            uv1,
            uv2,
            [0, 0, 0, 0],
            [1.0, 0.0, 0.0, 0.0],
            [0, 0, 0, 0],
            [1.0, 0.0, 0.0, 0.0],
            [0, 0, 0, 0],
            [1.0, 0.0, 0.0, 0.0],
        );
    }

    pub fn push_flat_tri(
        &mut self,
        p0: Vec3,
        p1: Vec3,
        p2: Vec3,
        uv0: [f32; 2],
        uv1: [f32; 2],
        uv2: [f32; 2],
    ) {
        let n = (p1 - p0).cross(p2 - p0).normalize_or_zero();
        self.push_tri(p0, p1, p2, n, n, n, uv0, uv1, uv2);
    }

    pub fn push_flat_tri_skinned(
        &mut self,
        p0: Vec3,
        p1: Vec3,
        p2: Vec3,
        uv0: [f32; 2],
        uv1: [f32; 2],
        uv2: [f32; 2],
        j0: [u16; 4],
        w0: [f32; 4],
        j1: [u16; 4],
        w1: [f32; 4],
        j2: [u16; 4],
        w2: [f32; 4],
    ) {
        let n = (p1 - p0).cross(p2 - p0).normalize_or_zero();
        self.push_tri_skinned(p0, p1, p2, n, n, n, uv0, uv1, uv2, j0, w0, j1, w1, j2, w2);
    }

    pub fn set_uniform_skin(&mut self, joint: u16) {
        self.joints.fill([joint, 0, 0, 0]);
        self.weights.fill([1.0, 0.0, 0.0, 0.0]);
    }
}

const RING_VERTS: usize = 8;

/// Resolve 8 2D points `(x_right, z_forward)` from inline `custom_points` or the config `shapes` table.
fn shape_points_2d(
    ring: &RingSpec,
    shapes: &BTreeMap<String, Vec<[f32; 2]>>,
) -> Result<[[f32; 2]; RING_VERTS], GeomError> {
    let raw: &[[f32; 2]] = if let Some(custom) = &ring.custom_points {
        custom.as_slice()
    } else if let Some(found) = shapes.get(&ring.shape) {
        found.as_slice()
    } else {
        return Err(GeomError::InvalidLoft(format!(
            "unknown ring shape '{}' (not in ForgeConfig.shapes and no custom_points)",
            ring.shape
        )));
    };
    if raw.len() < 3 {
        return Err(GeomError::InvalidLoft(format!(
            "ring shape '{}' requires >= 3 points",
            ring.shape
        )));
    }

    let rx = ring.width * 0.5;
    let rz = ring.depth * 0.5;
    let mut pts = [[0.0f32; 2]; RING_VERTS];

    if raw.len() == RING_VERTS {
        for (i, p) in raw.iter().enumerate() {
            pts[i] = [p[0] * rx, p[1] * rz];
        }
    } else {
        // Resample arbitrary N-point profile uniformly along perimeter to RING_VERTS
        let n = raw.len();
        for i in 0..RING_VERTS {
            let f = (i as f32 / RING_VERTS as f32) * n as f32;
            let idx0 = (f.floor() as usize) % n;
            let idx1 = (idx0 + 1) % n;
            let t = f - f.floor();
            let x = raw[idx0][0] * (1.0 - t) + raw[idx1][0] * t;
            let y = raw[idx0][1] * (1.0 - t) + raw[idx1][1] * t;
            pts[i] = [x * rx, y * rz];
        }
    }
    Ok(pts)
}

struct EvaluatedRing {
    center: Vec3,
    tangent: Vec3,
    verts: [Vec3; RING_VERTS],
    v_coord: f32,
    width: f32,
    depth: f32,
    material_id: String,
    layer_tag: Option<String>,
    joints: [u16; 4],
    weights: [f32; 4],
}

fn ring_skin_weights(
    chain: &EvaluatedChain,
    segment: usize,
    t: f32,
    cfg: &GeometryConfig,
) -> ([u16; 4], [f32; 4]) {
    let first = chain.first_joint_index as u16;
    let cur = first + segment as u16;
    if segment == 0 && t <= cfg.child_base_t_threshold {
        if let Some(pj) = chain.parent_joint {
            let pw = cfg.child_parent_weight.clamp(0.0, 1.0);
            return ([pj as u16, first, 0, 0], [pw, 1.0 - pw, 0.0, 0.0]);
        }
        return ([first, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]);
    }
    let bz = cfg.joint_blend_zone.max(1e-4);
    if t <= bz && segment > 0 {
        let alpha = 0.5 + (t / bz) * 0.5;
        return ([cur - 1, cur, 0, 0], [1.0 - alpha, alpha, 0.0, 0.0]);
    }
    if t >= (1.0 - bz) && segment + 1 < chain.segments.len() {
        let beta = ((t - (1.0 - bz)) / bz) * 0.5;
        return ([cur, cur + 1, 0, 0], [1.0 - beta, beta, 0.0, 0.0]);
    }
    ([cur, 0, 0, 0], [1.0, 0.0, 0.0, 0.0])
}

pub fn build_loft(
    chain: &EvaluatedChain,
    loft: &LoftSpec,
) -> Result<Vec<MeshPrimitive>, GeomError> {
    let default_shapes = forge_schema::default_shapes();
    build_loft_layered(
        chain,
        loft,
        MeshLayer::Base,
        &GeometryConfig::default(),
        &default_shapes,
    )
}

pub fn build_loft_layered(
    chain: &EvaluatedChain,
    loft: &LoftSpec,
    layer: MeshLayer,
    geom_cfg: &GeometryConfig,
    shapes: &BTreeMap<String, Vec<[f32; 2]>>,
) -> Result<Vec<MeshPrimitive>, GeomError> {
    if loft.rings.len() < 2 {
        return Err(GeomError::InvalidLoft(format!(
            "chain '{}' loft requires at least 2 rings",
            chain.id
        )));
    }

    let mut eval_rings = Vec::with_capacity(loft.rings.len());
    let mut arc_len = 0.0f32;
    let mut prev_center: Option<Vec3> = None;

    for ring in &loft.rings {
        let (frame_pos, right, forward, tangent) = chain.sample_frame(ring.segment, ring.t)?;
        let center = frame_pos + right * ring.offset[0] + forward * ring.offset[1];
        if let Some(pc) = prev_center {
            arc_len += (center - pc).length();
        }
        prev_center = Some(center);

        let pts2d = shape_points_2d(ring, shapes)?;
        let mut verts = [Vec3::ZERO; RING_VERTS];
        for (i, p) in pts2d.iter().enumerate() {
            verts[i] = center + right * p[0] + forward * p[1];
        }

        let (joints, weights) = ring_skin_weights(chain, ring.segment, ring.t, geom_cfg);

        eval_rings.push(EvaluatedRing {
            center,
            tangent,
            verts,
            v_coord: arc_len,
            width: ring.width,
            depth: ring.depth,
            material_id: ring
                .material_id
                .clone()
                .unwrap_or_else(|| loft.material_id.clone()),
            layer_tag: ring.layer_tag.clone().or_else(|| loft.layer_tag.clone()),
            joints,
            weights,
        });
    }

    let mut out: Vec<MeshPrimitive> = Vec::new();
    let get_or_create = |out: &mut Vec<MeshPrimitive>, mat_id: &str, tag: &Option<String>| -> usize {
        if let Some(idx) = out
            .iter()
            .position(|m| m.material_id == mat_id && &m.layer_tag == tag)
        {
            idx
        } else {
            let mut m = MeshPrimitive::new_layered(
                mat_id.to_string(),
                layer,
                chain.id.clone(),
                chain.ground_contact,
            );
            m.layer_tag = tag.clone();
            out.push(m);
            out.len() - 1
        }
    };

    if loft.hard_edges {
        // Faceted quad strips
        for r_idx in 0..eval_rings.len() - 1 {
            let a = &eval_rings[r_idx];
            let b = &eval_rings[r_idx + 1];
            let prim_idx = get_or_create(&mut out, &a.material_id, &a.layer_tag);
            let prim = &mut out[prim_idx];

            for i in 0..RING_VERTS {
                let next = (i + 1) % RING_VERTS;
                let u0 = i as f32 / RING_VERTS as f32;
                let u1 = (i + 1) as f32 / RING_VERTS as f32;

                let a0 = a.verts[i];
                let a1 = a.verts[next];
                let b0 = b.verts[i];
                let b1 = b.verts[next];

                prim.push_flat_tri_skinned(
                    a0,
                    a1,
                    b1,
                    [u0, a.v_coord],
                    [u1, a.v_coord],
                    [u1, b.v_coord],
                    a.joints,
                    a.weights,
                    a.joints,
                    a.weights,
                    b.joints,
                    b.weights,
                );
                prim.push_flat_tri_skinned(
                    a0,
                    b1,
                    b0,
                    [u0, a.v_coord],
                    [u1, b.v_coord],
                    [u0, b.v_coord],
                    a.joints,
                    a.weights,
                    b.joints,
                    b.weights,
                    b.joints,
                    b.weights,
                );
            }
        }
    } else {
        // Smooth normals across organic loft rings (keeping seam UVs clean)
        // Compute radial smooth vertex normals per ring
        let mut ring_normals: Vec<[Vec3; RING_VERTS]> = Vec::with_capacity(eval_rings.len());
        for r in &eval_rings {
            let mut norms = [Vec3::ZERO; RING_VERTS];
            for i in 0..RING_VERTS {
                norms[i] = (r.verts[i] - r.center).normalize_or_zero();
            }
            ring_normals.push(norms);
        }

        // Blend with adjacent ring face normals for accurate organic slope
        let mut smooth_normals = vec![[Vec3::ZERO; RING_VERTS]; eval_rings.len()];
        for r_idx in 0..eval_rings.len() - 1 {
            let a = &eval_rings[r_idx];
            let b = &eval_rings[r_idx + 1];
            for i in 0..RING_VERTS {
                let next = (i + 1) % RING_VERTS;
                let n1 = (a.verts[next] - a.verts[i])
                    .cross(b.verts[next] - a.verts[i])
                    .normalize_or_zero();
                let n2 = (b.verts[next] - a.verts[i])
                    .cross(b.verts[i] - a.verts[i])
                    .normalize_or_zero();
                let avg = (n1 + n2).normalize_or_zero();
                smooth_normals[r_idx][i] += avg;
                smooth_normals[r_idx][next] += avg;
                smooth_normals[r_idx + 1][i] += avg;
                smooth_normals[r_idx + 1][next] += avg;
            }
        }
        for (r_idx, norms) in smooth_normals.iter_mut().enumerate() {
            for i in 0..RING_VERTS {
                if norms[i].length_squared() < 1e-6 {
                    norms[i] = ring_normals[r_idx][i];
                } else {
                    norms[i] = norms[i].normalize();
                }
            }
        }

        for r_idx in 0..eval_rings.len() - 1 {
            let a = &eval_rings[r_idx];
            let b = &eval_rings[r_idx + 1];
            let na = &smooth_normals[r_idx];
            let nb = &smooth_normals[r_idx + 1];
            let prim_idx = get_or_create(&mut out, &a.material_id, &a.layer_tag);
            let prim = &mut out[prim_idx];

            for i in 0..RING_VERTS {
                let next = (i + 1) % RING_VERTS;
                let u0 = i as f32 / RING_VERTS as f32;
                let u1 = (i + 1) as f32 / RING_VERTS as f32;

                prim.push_tri_skinned(
                    a.verts[i],
                    a.verts[next],
                    b.verts[next],
                    na[i],
                    na[next],
                    nb[next],
                    [u0, a.v_coord],
                    [u1, a.v_coord],
                    [u1, b.v_coord],
                    a.joints,
                    a.weights,
                    a.joints,
                    a.weights,
                    b.joints,
                    b.weights,
                );
                prim.push_tri_skinned(
                    a.verts[i],
                    b.verts[next],
                    b.verts[i],
                    na[i],
                    nb[next],
                    nb[i],
                    [u0, a.v_coord],
                    [u1, b.v_coord],
                    [u0, b.v_coord],
                    a.joints,
                    a.weights,
                    b.joints,
                    b.weights,
                    b.joints,
                    b.weights,
                );
            }
        }
    }

    // Start cap (faces -tangent)
    {
        let first = &eval_rings[0];
        let prim_idx = get_or_create(&mut out, &first.material_id, &first.layer_tag);
        let prim = &mut out[prim_idx];
        let start_v = prim.positions.len();
        emit_cap(prim, first, true, loft.start_cap, geom_cfg);
        for k in start_v..prim.positions.len() {
            prim.joints[k] = first.joints;
            prim.weights[k] = first.weights;
        }
    }

    // End cap (faces +tangent)
    {
        let last = &eval_rings[eval_rings.len() - 1];
        let prim_idx = get_or_create(&mut out, &last.material_id, &last.layer_tag);
        let prim = &mut out[prim_idx];
        let start_v = prim.positions.len();
        emit_cap(prim, last, false, loft.end_cap, geom_cfg);
        for k in start_v..prim.positions.len() {
            prim.joints[k] = last.joints;
            prim.weights[k] = last.weights;
        }
    }

    let _ = TAU;
    Ok(out)
}

fn emit_cap(
    prim: &mut MeshPrimitive,
    ring: &EvaluatedRing,
    is_start: bool,
    style: CapStyle,
    cfg: &GeometryConfig,
) {
    let dir = if is_start { -ring.tangent } else { ring.tangent };
    let avg_r = 0.25 * (ring.width + ring.depth);
    let min_d = ring.width.min(ring.depth);

    match style {
        CapStyle::Flat => {
            for i in 0..RING_VERTS {
                let next = (i + 1) % RING_VERTS;
                if is_start {
                    prim.push_flat_tri(
                        ring.center,
                        ring.verts[next],
                        ring.verts[i],
                        [0.5, 0.5],
                        [0.8, 0.5],
                        [0.5, 0.8],
                    );
                } else {
                    prim.push_flat_tri(
                        ring.center,
                        ring.verts[i],
                        ring.verts[next],
                        [0.5, 0.5],
                        [0.8, 0.5],
                        [0.5, 0.8],
                    );
                }
            }
        }
        CapStyle::Tuck => {
            // Recessed start/end cap so limbs seat cleanly into parent without gaps
            let shift = dir * (cfg.tuck_depth_ratio * min_d);
            let inner_center = ring.center + shift;
            let mut inner = [Vec3::ZERO; RING_VERTS];
            for i in 0..RING_VERTS {
                inner[i] = inner_center + (ring.verts[i] - ring.center) * cfg.tuck_scale;
            }
            for i in 0..RING_VERTS {
                let next = (i + 1) % RING_VERTS;
                if is_start {
                    prim.push_flat_tri(
                        inner[i],
                        inner[next],
                        ring.verts[next],
                        [0.0, 0.0],
                        [0.5, 0.5],
                        [0.5, 0.0],
                    );
                    prim.push_flat_tri(
                        inner[i],
                        ring.verts[next],
                        ring.verts[i],
                        [0.0, 0.0],
                        [0.5, 0.0],
                        [0.0, 0.5],
                    );
                    prim.push_flat_tri(
                        inner_center,
                        inner[next],
                        inner[i],
                        [0.5, 0.5],
                        [0.8, 0.5],
                        [0.5, 0.8],
                    );
                } else {
                    prim.push_flat_tri(
                        ring.verts[i],
                        ring.verts[next],
                        inner[next],
                        [0.0, 0.0],
                        [0.5, 0.5],
                        [0.5, 0.0],
                    );
                    prim.push_flat_tri(
                        ring.verts[i],
                        inner[next],
                        inner[i],
                        [0.0, 0.0],
                        [0.5, 0.0],
                        [0.0, 0.5],
                    );
                    prim.push_flat_tri(
                        inner_center,
                        inner[i],
                        inner[next],
                        [0.5, 0.5],
                        [0.8, 0.5],
                        [0.5, 0.8],
                    );
                }
            }
        }
        CapStyle::Dome => {
            let mid_center = ring.center + dir * (cfg.dome_mid_height_ratio * avg_r);
            let tip = ring.center + dir * (cfg.dome_tip_height_ratio * avg_r);
            let mut mid = [Vec3::ZERO; RING_VERTS];
            for i in 0..RING_VERTS {
                mid[i] = mid_center + (ring.verts[i] - ring.center) * cfg.dome_mid_scale;
            }
            for i in 0..RING_VERTS {
                let next = (i + 1) % RING_VERTS;
                if is_start {
                    prim.push_flat_tri(
                        mid[i],
                        mid[next],
                        ring.verts[next],
                        [0.0, 0.0],
                        [0.5, 0.5],
                        [0.5, 0.0],
                    );
                    prim.push_flat_tri(
                        mid[i],
                        ring.verts[next],
                        ring.verts[i],
                        [0.0, 0.0],
                        [0.5, 0.0],
                        [0.0, 0.5],
                    );
                    prim.push_flat_tri(
                        tip,
                        mid[next],
                        mid[i],
                        [0.5, 0.5],
                        [0.8, 0.5],
                        [0.5, 0.8],
                    );
                } else {
                    prim.push_flat_tri(
                        ring.verts[i],
                        ring.verts[next],
                        mid[next],
                        [0.0, 0.0],
                        [0.5, 0.5],
                        [0.5, 0.0],
                    );
                    prim.push_flat_tri(
                        ring.verts[i],
                        mid[next],
                        mid[i],
                        [0.0, 0.0],
                        [0.5, 0.0],
                        [0.0, 0.5],
                    );
                    prim.push_flat_tri(
                        tip,
                        mid[i],
                        mid[next],
                        [0.5, 0.5],
                        [0.8, 0.5],
                        [0.5, 0.8],
                    );
                }
            }
        }
        CapStyle::Point => {
            let tip = ring.center + dir * (cfg.point_tip_ratio * avg_r);
            for i in 0..RING_VERTS {
                let next = (i + 1) % RING_VERTS;
                if is_start {
                    prim.push_flat_tri(
                        tip,
                        ring.verts[next],
                        ring.verts[i],
                        [0.5, 1.0],
                        [0.0, 0.0],
                        [1.0, 0.0],
                    );
                } else {
                    prim.push_flat_tri(
                        tip,
                        ring.verts[i],
                        ring.verts[next],
                        [0.5, 1.0],
                        [0.0, 0.0],
                        [1.0, 0.0],
                    );
                }
            }
        }
    }
}
