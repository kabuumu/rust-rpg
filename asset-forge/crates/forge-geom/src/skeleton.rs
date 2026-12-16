use forge_schema::{GeometryConfig, ResolvedChain, ResolvedCreature};
use glam::{EulerRot, Mat3, Mat4, Quat, Vec3};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[derive(Debug, Clone)]
pub enum GeomError {
    UnknownParent { chain: String, parent: String },
    ChainCycle(Vec<String>),
    InvalidSegmentIndex { chain: String, segment: usize, len: usize },
    InvalidLoft(String),
    InvalidPrimitive(String),
    UnknownMaterial(String),
    UnknownTexture(String),
    ValidationFailed(String),
}

impl fmt::Display for GeomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GeomError::UnknownParent { chain, parent } => {
                write!(f, "chain '{chain}' references unknown parent '{parent}'")
            }
            GeomError::ChainCycle(c) => write!(f, "chain hierarchy cycle: {}", c.join(" -> ")),
            GeomError::InvalidSegmentIndex {
                chain,
                segment,
                len,
            } => write!(
                f,
                "chain '{chain}' references segment {segment} out of bounds (len {len})"
            ),
            GeomError::InvalidLoft(m) => write!(f, "invalid loft: {m}"),
            GeomError::InvalidPrimitive(m) => write!(f, "invalid primitive: {m}"),
            GeomError::UnknownMaterial(m) => write!(f, "unknown material: {m}"),
            GeomError::UnknownTexture(t) => write!(f, "unknown texture: {t}"),
            GeomError::ValidationFailed(m) => write!(f, "geometry validation failed: {m}"),
        }
    }
}

impl std::error::Error for GeomError {}

#[derive(Debug, Clone)]
pub struct SegmentFrame {
    pub start: Vec3,
    pub end: Vec3,
    pub rot: Quat,
    pub frame_rot: Quat,
    pub tangent: Vec3,
    pub right: Vec3,
    pub forward: Vec3,
    pub length: f32,
}

#[derive(Debug, Clone)]
pub struct EvaluatedChain {
    pub id: String,
    pub parent: String,
    pub attach_segment: usize,
    pub attach_t: f32,
    pub ground_contact: bool,
    pub origin: Vec3,
    pub segments: Vec<SegmentFrame>,
    pub up_axis: Vec3,
    pub first_joint_index: usize,
    pub parent_joint: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct BoneNode {
    pub name: String,
    pub chain_id: String,
    pub segment_index: usize,
    pub joint_index: usize,
    pub parent_joint: Option<usize>,
    pub length: f32,
    pub mass: f32,
    pub world_pos: Vec3,
    pub world_rot: Quat,
    pub local_translation: Vec3,
    pub local_rotation: Quat,
    pub inverse_bind_matrix: Mat4,
}

#[derive(Debug, Clone)]
pub struct SocketNode {
    pub id: String,
    pub parent_joint: Option<usize>,
    pub translation: Vec3,
    pub rotation: Quat,
    pub local_translation: Vec3,
    pub local_rotation: Quat,
}

#[derive(Debug, Clone)]
pub struct EvaluatedSkeleton {
    pub chains: BTreeMap<String, EvaluatedChain>,
    pub chain_order: Vec<String>,
    pub bones: Vec<BoneNode>,
    pub sockets: Vec<SocketNode>,
}

pub fn euler_deg_to_quat(deg: [f32; 3]) -> Quat {
    Quat::from_euler(
        EulerRot::XYZ,
        deg[0].to_radians(),
        deg[1].to_radians(),
        deg[2].to_radians(),
    )
}

pub fn orthonormal_frame(tangent: Vec3, up_hint: Vec3) -> (Vec3, Vec3, Vec3) {
    let t = tangent.normalize_or_zero();
    let t = if t.length_squared() < 1e-6 {
        Vec3::Y
    } else {
        t
    };

    let mut hint = up_hint.normalize_or_zero();
    if hint.length_squared() < 1e-6 {
        hint = Vec3::Z;
    }

    let mut right = t.cross(hint);
    if right.length_squared() < 1e-5 {
        let fallback = if t.y.abs() < 0.9 { Vec3::Y } else { Vec3::Z };
        right = t.cross(fallback);
        if right.length_squared() < 1e-5 {
            right = t.cross(Vec3::X);
        }
    }
    right = right.normalize();
    let forward = right.cross(t).normalize();
    (right, forward, t)
}

impl EvaluatedChain {
    /// Sample position and orthonormal frame along segment `seg_idx` at `t` in `[0, 1]`.
    /// At interior segment joints, returns the mitered tangent frame.
    pub fn sample_frame(&self, seg_idx: usize, t: f32) -> Result<(Vec3, Vec3, Vec3, Vec3), GeomError> {
        let seg = self.segments.get(seg_idx).ok_or_else(|| {
            GeomError::InvalidSegmentIndex {
                chain: self.id.clone(),
                segment: seg_idx,
                len: self.segments.len(),
            }
        })?;
        let t_clamped = t.clamp(0.0, 1.0);
        let pos = seg.start.lerp(seg.end, t_clamped);

        let tangent = if t_clamped <= 1e-4 && seg_idx > 0 {
            let prev = &self.segments[seg_idx - 1];
            let avg = prev.tangent + seg.tangent;
            if avg.length_squared() > 1e-5 {
                avg.normalize()
            } else {
                seg.tangent
            }
        } else if t_clamped >= 1.0 - 1e-4 && seg_idx + 1 < self.segments.len() {
            let next = &self.segments[seg_idx + 1];
            let avg = seg.tangent + next.tangent;
            if avg.length_squared() > 1e-5 {
                avg.normalize()
            } else {
                seg.tangent
            }
        } else {
            seg.tangent
        };

        let (r, f, t_norm) = orthonormal_frame(tangent, self.up_axis);
        Ok((pos, r, f, t_norm))
    }

    /// World transform matrix at `(seg_idx, t, local_offset, local_rot_deg)` using `frame_rot`
    /// so downward `-Y` chains preserve a consistent `+Z` forward axis.
    pub fn attachment_transform(
        &self,
        seg_idx: usize,
        t: f32,
        offset: [f32; 3],
        rotation_deg: [f32; 3],
    ) -> Result<Mat4, GeomError> {
        let seg = self.segments.get(seg_idx).ok_or_else(|| {
            GeomError::InvalidSegmentIndex {
                chain: self.id.clone(),
                segment: seg_idx,
                len: self.segments.len(),
            }
        })?;
        let pos = seg.start.lerp(seg.end, t.clamp(0.0, 1.0));
        let world_pos = pos + seg.frame_rot * Vec3::from(offset);
        let world_rot = seg.frame_rot * euler_deg_to_quat(rotation_deg);
        Ok(Mat4::from_rotation_translation(world_rot, world_pos))
    }
}

pub fn evaluate_skeleton(creature: &ResolvedCreature) -> Result<EvaluatedSkeleton, GeomError> {
    evaluate_skeleton_with_config(creature, &GeometryConfig::default())
}

pub fn evaluate_skeleton_with_config(
    creature: &ResolvedCreature,
    geom_cfg: &GeometryConfig,
) -> Result<EvaluatedSkeleton, GeomError> {
    let mut spec_map: BTreeMap<String, &ResolvedChain> = BTreeMap::new();
    for c in &creature.chains {
        spec_map.insert(c.id.clone(), c);
    }

    let mut evaluated: BTreeMap<String, EvaluatedChain> = BTreeMap::new();
    let mut visiting: BTreeSet<String> = BTreeSet::new();
    let mut order: Vec<String> = Vec::with_capacity(creature.chains.len());

    for c in &creature.chains {
        if !evaluated.contains_key(&c.id) {
            eval_chain_rec(
                &c.id,
                creature,
                &spec_map,
                &mut visiting,
                &mut evaluated,
                &mut order,
            )?;
        }
    }

    // Assign joint indices in topological order
    let mut next_joint = 0usize;
    for id in &order {
        let first = next_joint;
        let seg_len = evaluated[id].segments.len();
        next_joint += seg_len;
        let parent_id = evaluated[id].parent.clone();
        let attach_seg = evaluated[id].attach_segment;
        let parent_joint = if parent_id == "root" {
            None
        } else {
            Some(evaluated[&parent_id].first_joint_index + attach_seg)
        };
        let ch = evaluated.get_mut(id).unwrap();
        ch.first_joint_index = first;
        ch.parent_joint = parent_joint;
    }

    let mut bones = Vec::with_capacity(next_joint);
    let mut sockets = Vec::new();
    for id in &order {
        let spec = spec_map[id];
        let eval = &evaluated[id];
        for (i, seg) in eval.segments.iter().enumerate() {
            let joint_index = eval.first_joint_index + i;
            let parent_joint = if i == 0 {
                eval.parent_joint
            } else {
                Some(joint_index - 1)
            };
            let mass = estimate_segment_mass(spec, i, seg.length, geom_cfg);
            bones.push(BoneNode {
                name: format!("bone_{}_{}", eval.id, i),
                chain_id: eval.id.clone(),
                segment_index: i,
                joint_index,
                parent_joint,
                length: seg.length,
                mass,
                world_pos: seg.start,
                world_rot: seg.frame_rot,
                local_translation: seg.start,
                local_rotation: seg.frame_rot,
                inverse_bind_matrix: Mat4::IDENTITY,
            });
        }
        for sock in &spec.sockets {
            let seg = eval.segments.get(sock.attach_segment).ok_or_else(|| {
                GeomError::InvalidSegmentIndex {
                    chain: eval.id.clone(),
                    segment: sock.attach_segment,
                    len: eval.segments.len(),
                }
            })?;
            let base_pos = seg.start.lerp(seg.end, sock.attach_t.clamp(0.0, 1.0));
            let world_pos = base_pos + seg.frame_rot * Vec3::from(sock.offset);
            let world_rot = seg.frame_rot * euler_deg_to_quat(sock.rotation);
            let parent_joint = Some(eval.first_joint_index + sock.attach_segment);
            sockets.push(SocketNode {
                id: sock.id.clone(),
                parent_joint,
                translation: world_pos,
                rotation: world_rot,
                local_translation: world_pos,
                local_rotation: world_rot,
            });
        }
    }

    finalize_bone_hierarchy(&mut bones, &mut sockets);

    Ok(EvaluatedSkeleton {
        chains: evaluated,
        chain_order: order,
        bones,
        sockets,
    })
}

fn estimate_segment_mass(
    spec: &ResolvedChain,
    seg_idx: usize,
    length: f32,
    cfg: &GeometryConfig,
) -> f32 {
    let min_m = cfg.min_segment_mass.max(1e-5);
    if let Some(loft) = &spec.loft {
        let mut area_sum = 0.0f32;
        let mut count = 0usize;
        for r in &loft.rings {
            if r.segment == seg_idx {
                area_sum += r.width * r.depth;
                count += 1;
            }
        }
        if count > 0 {
            return (length * (area_sum / count as f32)).max(min_m);
        }
        if !loft.rings.is_empty() {
            let avg_area: f32 =
                loft.rings.iter().map(|r| r.width * r.depth).sum::<f32>() / loft.rings.len() as f32;
            return (length * avg_area).max(min_m);
        }
    }
    (length * cfg.default_segment_density).max(min_m)
}

/// Recompute local transforms and inverse bind matrices after world positions change (e.g. grounding).
pub fn finalize_bone_hierarchy(bones: &mut [BoneNode], sockets: &mut [SocketNode]) {
    let world_transforms: Vec<(Vec3, Quat)> = bones
        .iter()
        .map(|b| (b.world_pos, b.world_rot))
        .collect();

    for b in bones.iter_mut() {
        let (local_t, local_r) = if let Some(pj) = b.parent_joint {
            let (p_pos, p_rot) = world_transforms[pj];
            let inv_p = p_rot.inverse();
            (inv_p * (b.world_pos - p_pos), (inv_p * b.world_rot).normalize())
        } else {
            (b.world_pos, b.world_rot.normalize())
        };
        b.local_translation = local_t;
        b.local_rotation = local_r;
        b.inverse_bind_matrix = Mat4::from_rotation_translation(b.world_rot, b.world_pos).inverse();
    }

    for s in sockets.iter_mut() {
        if let Some(pj) = s.parent_joint {
            let (p_pos, p_rot) = world_transforms[pj];
            let inv_p = p_rot.inverse();
            s.local_translation = inv_p * (s.translation - p_pos);
            s.local_rotation = (inv_p * s.rotation).normalize();
        } else {
            s.local_translation = s.translation;
            s.local_rotation = s.rotation.normalize();
        }
    }
}

fn eval_chain_rec(
    id: &str,
    creature: &ResolvedCreature,
    spec_map: &BTreeMap<String, &ResolvedChain>,
    visiting: &mut BTreeSet<String>,
    evaluated: &mut BTreeMap<String, EvaluatedChain>,
    order: &mut Vec<String>,
) -> Result<(), GeomError> {
    if evaluated.contains_key(id) {
        return Ok(());
    }
    if !visiting.insert(id.to_string()) {
        let cycle: Vec<String> = visiting.iter().cloned().collect();
        return Err(GeomError::ChainCycle(cycle));
    }

    let spec = spec_map[id];
    let (parent_pos, parent_rot) = if spec.parent == "root" {
        (Vec3::from(creature.root.position), Quat::IDENTITY)
    } else {
        if !spec_map.contains_key(&spec.parent) {
            return Err(GeomError::UnknownParent {
                chain: spec.id.clone(),
                parent: spec.parent.clone(),
            });
        }
        eval_chain_rec(
            &spec.parent,
            creature,
            spec_map,
            visiting,
            evaluated,
            order,
        )?;
        let parent_eval = &evaluated[&spec.parent];
        let seg = parent_eval
            .segments
            .get(spec.attach_segment)
            .ok_or_else(|| GeomError::InvalidSegmentIndex {
                chain: spec.id.clone(),
                segment: spec.attach_segment,
                len: parent_eval.segments.len(),
            })?;
        let p = seg.start.lerp(seg.end, spec.attach_t.clamp(0.0, 1.0));
        (p, seg.rot)
    };

    let origin = parent_pos + parent_rot * Vec3::from(spec.attach_offset);
    let mut cur_pos = origin;
    let mut cur_rot = parent_rot * euler_deg_to_quat(spec.base_rotation);
    let up_axis = Vec3::from(spec.up_axis);

    let mut segments = Vec::with_capacity(spec.segments.len());
    for seg in &spec.segments {
        cur_rot = cur_rot * euler_deg_to_quat(seg.bend);
        let tangent = (cur_rot * Vec3::Y).normalize();
        let end = cur_pos + tangent * seg.length;
        let (right, forward, tangent) = orthonormal_frame(tangent, up_axis);
        let frame_rot = Quat::from_mat3(&Mat3::from_cols(right, tangent, forward)).normalize();
        segments.push(SegmentFrame {
            start: cur_pos,
            end,
            rot: cur_rot,
            frame_rot,
            tangent,
            right,
            forward,
            length: seg.length,
        });
        cur_pos = end;
    }

    visiting.remove(id);
    evaluated.insert(
        id.to_string(),
        EvaluatedChain {
            id: spec.id.clone(),
            parent: spec.parent.clone(),
            attach_segment: spec.attach_segment,
            attach_t: spec.attach_t,
            ground_contact: spec.ground_contact,
            origin,
            segments,
            up_axis,
            first_joint_index: 0,
            parent_joint: None,
        },
    );
    order.push(id.to_string());
    Ok(())
}
