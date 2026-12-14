use std::collections::BTreeMap;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::mesher::{
    build_sdf_skin_mesh, CompiledSkinMesh, EyeSocketCarve, ParametricHeadInput, SdfInput,
    SdfLimbGroup, SdfPrim, SdfShape,
};
use crate::spec::{AttachmentShape, CreatureSpec, LimbRole};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompiledJointLimit {
    pub bend_dir: [f32; 3],
    pub min_deg: f32,
    pub max_deg: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompiledBone {
    pub id: String,
    pub parent: Option<String>,
    pub local_offset: [f32; 3],
    pub rest_pos: [f32; 3],
    pub length: f32,
    pub rest_dir: [f32; 3],
    pub role_tag: String,
    pub flexibility: f32,
    pub ground_contact: bool,
    pub radius_x: f32,
    pub radius_y: f32,
    pub socket: Option<String>,
    pub align_to_ground: bool,
    pub joint_limits: Option<CompiledJointLimit>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CompiledPrimitiveShape {
    TaperedCapsule {
        start: [f32; 3],
        end: [f32; 3],
        radius_start: f32,
        radius_end: f32,
        aspect_x: f32,
    },
    Ellipsoid {
        center: [f32; 3],
        radii: [f32; 3],
        rot_deg: [f32; 3],
    },
    CurvedCone {
        base: [f32; 3],
        rot_deg: [f32; 3],
        length: f32,
        base_radius: f32,
        tip_radius: f32,
        curve_deg: f32,
        flatten_x: f32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompiledPrimitive {
    pub bone_id: String,
    pub color_role: String,
    #[serde(flatten)]
    pub shape: CompiledPrimitiveShape,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompiledMembrane {
    pub bone_ids: Vec<String>,
    pub anchor_bone_id: String,
    pub chord_scale: f32,
    pub color_role: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompiledLimbSegment {
    pub bone_id: String,
    pub length: f32,
    pub bend_dir: [f32; 3],
    pub min_deg: f32,
    pub max_deg: f32,
    pub rest_dir: [f32; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompiledLimbChain {
    pub id: String,
    pub chain_index: usize,
    pub role: LimbRole,
    pub side: String,
    pub side_idx: usize,
    pub spine_bone_id: String,
    pub spine_index: usize,
    pub tip_bone_id: String,
    pub segments: Vec<CompiledLimbSegment>,
    pub rest_foothold: [f32; 3],
    pub rest_tip_pos: [f32; 3],
    pub end_effector_height: f32,
    pub align_to_ground: bool,
    pub socket: Option<String>,
    pub pair_idx: usize,
    pub phase: f32,
    pub stride_length: f32,
    pub step_lift: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompiledRig {
    pub id: String,
    pub name: String,
    pub scale: f32,
    pub default_attack_id: String,
    pub palette: crate::spec::PaletteSpec,
    pub bones: Vec<CompiledBone>,
    pub primitives: Vec<CompiledPrimitive>,
    pub hard_parts: Vec<CompiledPrimitive>,
    pub skin_mesh: CompiledSkinMesh,
    pub membranes: Vec<CompiledMembrane>,
    pub limb_chains: Vec<CompiledLimbChain>,
    pub spine_bone_ids: Vec<String>,
    pub ground_contact_runs: Vec<[usize; 2]>,
    pub head_bone_id: String,
    pub jaw_bone_id: Option<String>,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub root_y_offset: f32,
    pub compile_ms: f32,
}

fn parse_hex_rgb01(hex: &str) -> [f32; 3] {
    let trimmed = hex.trim().trim_start_matches('#');
    if trimmed.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&trimmed[0..2], 16),
            u8::from_str_radix(&trimmed[2..4], 16),
            u8::from_str_radix(&trimmed[4..6], 16),
        ) {
            return [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0];
        }
    }
    [0.55, 0.55, 0.58]
}

fn role_rgb(palette: &crate::spec::PaletteSpec, role: &str) -> [f32; 3] {
    match role {
        "secondary" => parse_hex_rgb01(&palette.secondary),
        "accent" => parse_hex_rgb01(&palette.accent),
        "eye" => parse_hex_rgb01(&palette.eye),
        _ => parse_hex_rgb01(&palette.primary),
    }
}

fn check_finite(v: f32, ctx: &str) -> Result<(), String> {
    if !v.is_finite() {
        return Err(format!("{ctx} must be finite"));
    }
    Ok(())
}

fn check_vec3_finite(v: &[f32; 3], ctx: &str) -> Result<(), String> {
    for (i, val) in v.iter().enumerate() {
        if !val.is_finite() {
            return Err(format!("{ctx}[{i}] must be finite"));
        }
    }
    Ok(())
}

fn vec3_len(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn vec3_norm(v: [f32; 3]) -> [f32; 3] {
    let l = vec3_len(v);
    if l > 1e-6 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn vec3_add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn vec3_sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn vec3_scale(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn validate_spec(spec: &CreatureSpec) -> Result<(), String> {
    if spec.id.trim().is_empty() {
        return Err("CreatureSpec id cannot be empty".to_string());
    }
    if spec.name.trim().is_empty() {
        return Err("CreatureSpec name cannot be empty".to_string());
    }
    if spec.default_attack_id.trim().is_empty() {
        return Err("CreatureSpec default_attack_id cannot be empty".to_string());
    }
    check_finite(spec.scale, "scale")?;
    if !(0.2..=5.0).contains(&spec.scale) {
        return Err(format!("scale {} must be in [0.2, 5.0]", spec.scale));
    }
    if spec.spine.len() < 2 {
        return Err("spine must contain at least 2 nodes".to_string());
    }
    for (i, node) in spec.spine.iter().enumerate() {
        check_finite(node.length, &format!("spine[{i}].length"))?;
        check_finite(node.pitch_deg, &format!("spine[{i}].pitch_deg"))?;
        check_finite(node.radius_x, &format!("spine[{i}].radius_x"))?;
        check_finite(node.radius_y, &format!("spine[{i}].radius_y"))?;
        check_finite(node.flexibility, &format!("spine[{i}].flexibility"))?;
        if node.length <= 0.0 || node.radius_x <= 0.0 || node.radius_y <= 0.0 {
            return Err(format!("spine[{i}] length, radius_x, radius_y must be > 0"));
        }
        if !(0.0..=1.0).contains(&node.flexibility) {
            return Err(format!("spine[{i}].flexibility must be in [0.0, 1.0]"));
        }
    }

    if let Some(idx) = spec.head.attach_spine_index {
        if idx >= spec.spine.len() {
            return Err(format!(
                "head.attach_spine_index {idx} out of range ({})",
                spec.spine.len()
            ));
        }
    }
    let cr = &spec.head.cranium;
    for (val, label) in [
        (cr.width, "cranium.width"),
        (cr.height, "cranium.height"),
        (cr.depth, "cranium.depth"),
        (cr.pitch_deg, "cranium.pitch_deg"),
        (cr.brow_scale, "cranium.brow_scale"),
    ] {
        check_finite(val, label)?;
    }
    if cr.width <= 0.0 || cr.height <= 0.0 || cr.depth <= 0.0 {
        return Err("head.cranium dimensions must be > 0".to_string());
    }
    let sn = &spec.head.snout;
    for (val, label) in [
        (sn.length, "snout.length"),
        (sn.width, "snout.width"),
        (sn.height, "snout.height"),
        (sn.taper, "snout.taper"),
        (sn.pitch_deg, "snout.pitch_deg"),
    ] {
        check_finite(val, label)?;
    }
    if sn.enabled && (sn.length <= 0.0 || sn.width <= 0.0 || sn.height <= 0.0) {
        return Err("enabled snout dimensions must be > 0".to_string());
    }
    let ey = &spec.head.eyes;
    for (val, label) in [
        (ey.offset_x, "eyes.offset_x"),
        (ey.offset_y, "eyes.offset_y"),
        (ey.offset_z, "eyes.offset_z"),
        (ey.radius, "eyes.radius"),
    ] {
        check_finite(val, label)?;
    }
    if ey.radius <= 0.0 {
        return Err("head.eyes.radius must be > 0".to_string());
    }
    for (ai, att) in spec.head.attachments.iter().enumerate() {
        check_vec3_finite(&att.pos, &format!("head.attachments[{ai}].pos"))?;
        check_vec3_finite(&att.rot_deg, &format!("head.attachments[{ai}].rot_deg"))?;
        check_finite(att.length, &format!("head.attachments[{ai}].length"))?;
        check_finite(
            att.base_radius,
            &format!("head.attachments[{ai}].base_radius"),
        )?;
        check_finite(
            att.tip_radius,
            &format!("head.attachments[{ai}].tip_radius"),
        )?;
        check_finite(att.curve_deg, &format!("head.attachments[{ai}].curve_deg"))?;
        if att.length <= 0.0 || att.base_radius <= 0.0 || att.tip_radius < 0.0 {
            return Err(format!(
                "head.attachments[{ai}] must have length > 0, base_radius > 0, tip_radius >= 0"
            ));
        }
    }

    for (ci, chain) in spec.limb_chains.iter().enumerate() {
        if chain.spine_index >= spec.spine.len() {
            return Err(format!(
                "limb_chains[{ci}].spine_index {} out of range ({})",
                chain.spine_index,
                spec.spine.len()
            ));
        }
        check_vec3_finite(
            &chain.attach_offset,
            &format!("limb_chains[{ci}].attach_offset"),
        )?;
        check_finite(chain.splay_deg, &format!("limb_chains[{ci}].splay_deg"))?;
        if chain.segments.is_empty() || chain.segments.len() > 4 {
            return Err(format!(
                "limb_chains[{ci}] must have between 1 and 4 segments"
            ));
        }
        for (si, seg) in chain.segments.iter().enumerate() {
            check_finite(
                seg.length,
                &format!("limb_chains[{ci}].segments[{si}].length"),
            )?;
            check_finite(
                seg.radius_start,
                &format!("limb_chains[{ci}].segments[{si}].radius_start"),
            )?;
            check_finite(
                seg.radius_end,
                &format!("limb_chains[{ci}].segments[{si}].radius_end"),
            )?;
            check_finite(
                seg.rest_pitch_deg,
                &format!("limb_chains[{ci}].segments[{si}].rest_pitch_deg"),
            )?;
            check_vec3_finite(
                &seg.bend_dir,
                &format!("limb_chains[{ci}].segments[{si}].bend_dir"),
            )?;
            check_finite(
                seg.min_deg,
                &format!("limb_chains[{ci}].segments[{si}].min_deg"),
            )?;
            check_finite(
                seg.max_deg,
                &format!("limb_chains[{ci}].segments[{si}].max_deg"),
            )?;
            if seg.length <= 0.0 || seg.radius_start <= 0.0 || seg.radius_end <= 0.0 {
                return Err(format!(
                    "limb_chains[{ci}].segments[{si}] length and radii must be > 0"
                ));
            }
            if vec3_len(seg.bend_dir) <= 1e-5 {
                return Err(format!(
                    "limb_chains[{ci}].segments[{si}].bend_dir must be non-zero"
                ));
            }
            if seg.min_deg > seg.max_deg {
                return Err(format!(
                    "limb_chains[{ci}].segments[{si}] min_deg must be <= max_deg"
                ));
            }
        }
        let ee = &chain.end_effector;
        check_finite(ee.length, &format!("limb_chains[{ci}].end_effector.length"))?;
        check_finite(ee.width, &format!("limb_chains[{ci}].end_effector.width"))?;
        check_finite(ee.height, &format!("limb_chains[{ci}].end_effector.height"))?;
        if ee.length <= 0.0 || ee.width <= 0.0 || ee.height <= 0.0 {
            return Err(format!(
                "limb_chains[{ci}].end_effector dimensions must be > 0"
            ));
        }
    }

    Ok(())
}

struct TempLimbSide {
    chain_index: usize,
    role: LimbRole,
    side: String,
    side_idx: usize,
    spine_index: usize,
    joints: Vec<[f32; 3]>,
    bend_dirs_world: Vec<[f32; 3]>,
    rest_dirs: Vec<[f32; 3]>,
    socket: Option<String>,
    align_to_ground: bool,
    ee_height: f32,
    ee_length: f32,
}

pub fn compile_creature(spec: &CreatureSpec) -> Result<CompiledRig, String> {
    compile_creature_with_options(spec, 48)
}

pub fn compile_creature_with_options(
    spec: &CreatureSpec,
    mesh_resolution: u32,
) -> Result<CompiledRig, String> {
    let t_start = Instant::now();
    validate_spec(spec)?;
    let s = spec.scale;

    // 1. Build spine positions from node 0 outward, then center Z around mean Z.
    let n_spine = spec.spine.len();
    let mut spine_pos: Vec<[f32; 3]> = Vec::with_capacity(n_spine);
    spine_pos.push([0.0, 0.0, 0.0]);
    for i in 0..(n_spine - 1) {
        let node = &spec.spine[i];
        let pitch = node.pitch_deg.to_radians();
        let step = [
            0.0,
            node.length * s * pitch.sin(),
            node.length * s * pitch.cos(),
        ];
        spine_pos.push(vec3_add(spine_pos[i], step));
    }
    let mean_z: f32 = spine_pos.iter().map(|p| p[2]).sum::<f32>() / (n_spine as f32);
    for p in &mut spine_pos {
        p[2] -= mean_z;
    }

    // 2. Evaluate limb chains in un-grounded rest space.
    let mut temp_limbs: Vec<TempLimbSide> = Vec::new();
    for (ci, chain) in spec.limb_chains.iter().enumerate() {
        let sides: Vec<(usize, &str, f32)> = if chain.mirrored {
            vec![(0, "left", 1.0), (1, "right", -1.0)]
        } else {
            vec![(0, "center", 0.0)]
        };

        for (side_idx, side_name, sign) in sides {
            let lateral_sign = if chain.mirrored { sign } else { 1.0 };
            let attach = vec3_add(
                spine_pos[chain.spine_index],
                [
                    lateral_sign * chain.attach_offset[0] * s,
                    chain.attach_offset[1] * s,
                    chain.attach_offset[2] * s,
                ],
            );

            let splay = chain.splay_deg.to_radians();
            let u_fwd = [sign * splay.sin(), 0.0, splay.cos()];
            let u_up = [0.0, 1.0, 0.0];

            let mut joints = Vec::with_capacity(chain.segments.len() + 1);
            let mut bend_dirs_world = Vec::with_capacity(chain.segments.len());
            let mut rest_dirs = Vec::with_capacity(chain.segments.len());
            joints.push(attach);

            for seg in &chain.segments {
                let pitch = seg.rest_pitch_deg.to_radians();
                let dir = vec3_norm([
                    u_fwd[0] * pitch.cos() + u_up[0] * pitch.sin(),
                    u_fwd[1] * pitch.cos() + u_up[1] * pitch.sin(),
                    u_fwd[2] * pitch.cos() + u_up[2] * pitch.sin(),
                ]);
                let next_pos = vec3_add(*joints.last().unwrap(), vec3_scale(dir, seg.length * s));
                joints.push(next_pos);
                rest_dirs.push(dir);

                let bd = vec3_norm([
                    lateral_sign * seg.bend_dir[0],
                    seg.bend_dir[1],
                    seg.bend_dir[2],
                ]);
                bend_dirs_world.push(bd);
            }

            let socket = chain
                .end_effector
                .socket_pair
                .as_ref()
                .map(|pair| pair[side_idx.min(1)].clone());

            temp_limbs.push(TempLimbSide {
                chain_index: ci,
                role: chain.role,
                side: side_name.to_string(),
                side_idx,
                spine_index: chain.spine_index,
                joints,
                bend_dirs_world,
                rest_dirs,
                socket,
                align_to_ground: chain.end_effector.align_to_ground,
                ee_height: chain.end_effector.height * s,
                ee_length: chain.end_effector.length * s,
            });
        }
    }

    // 3. Auto-grounding: lowest locomotion tip bottom (or ground_contact spine bottom) rests on y = 0.
    let mut min_support_y: Option<f32> = None;
    for limb in &temp_limbs {
        if limb.role == LimbRole::Locomotion {
            let tip_y = limb.joints.last().unwrap()[1];
            let bottom = tip_y - limb.ee_height * 0.5;
            min_support_y = Some(match min_support_y {
                Some(cur) => cur.min(bottom),
                None => bottom,
            });
        }
    }
    if min_support_y.is_none() {
        for (i, node) in spec.spine.iter().enumerate() {
            if node.ground_contact {
                let bottom = spine_pos[i][1] - node.radius_y * s;
                min_support_y = Some(match min_support_y {
                    Some(cur) => cur.min(bottom),
                    None => bottom,
                });
            }
        }
    }
    if min_support_y.is_none() {
        for (i, node) in spec.spine.iter().enumerate() {
            let bottom = spine_pos[i][1] - node.radius_y * s;
            min_support_y = Some(match min_support_y {
                Some(cur) => cur.min(bottom),
                None => bottom,
            });
        }
    }

    let root_y_offset = -min_support_y.unwrap_or(0.0);
    for (i, p) in spine_pos.iter_mut().enumerate() {
        p[1] += root_y_offset;
        if spec.spine[i].ground_contact {
            let min_y = spec.spine[i].radius_y * s;
            if p[1] < min_y {
                p[1] = min_y;
            }
        }
    }
    for limb in &mut temp_limbs {
        for j in &mut limb.joints {
            j[1] += root_y_offset;
        }
    }

    // 4. Compute contiguous ground_contact runs.
    let mut ground_contact_runs = Vec::new();
    let mut run_start: Option<usize> = None;
    for (i, node) in spec.spine.iter().enumerate() {
        if node.ground_contact {
            if run_start.is_none() {
                run_start = Some(i);
            }
        } else if let Some(start) = run_start.take() {
            ground_contact_runs.push([start, i - 1]);
        }
    }
    if let Some(start) = run_start {
        ground_contact_runs.push([start, n_spine - 1]);
    }

    // 5. Emit parent-before-child bones and smooth primitives.
    let mut bones: Vec<CompiledBone> = Vec::new();
    let mut primitives: Vec<CompiledPrimitive> = Vec::new();
    let mut hard_parts: Vec<CompiledPrimitive> = Vec::new();
    let mut membranes: Vec<CompiledMembrane> = Vec::new();
    let mut trunk_prims: Vec<SdfPrim> = Vec::new();
    let mut limb_groups: Vec<SdfLimbGroup> = Vec::new();
    let eye_carves: Vec<EyeSocketCarve> = Vec::new();

    let root_pos = spine_pos[0];
    bones.push(CompiledBone {
        id: "root".to_string(),
        parent: None,
        local_offset: root_pos,
        rest_pos: root_pos,
        length: 0.0,
        rest_dir: [0.0, 1.0, 0.0],
        role_tag: "root".to_string(),
        flexibility: 0.0,
        ground_contact: false,
        radius_x: 0.0,
        radius_y: 0.0,
        socket: None,
        align_to_ground: false,
        joint_limits: None,
    });

    let mut spine_bone_ids = Vec::with_capacity(n_spine);
    for i in 0..n_spine {
        let bone_id = format!("spine_{i}");
        let parent = if i == 0 {
            "root".to_string()
        } else {
            format!("spine_{}", i - 1)
        };
        let local_offset = if i == 0 {
            [0.0, 0.0, 0.0]
        } else {
            vec3_sub(spine_pos[i], spine_pos[i - 1])
        };
        let seg_vec = if i + 1 < n_spine {
            vec3_sub(spine_pos[i + 1], spine_pos[i])
        } else {
            [0.0, 1.0, 0.0]
        };
        let seg_len = if i + 1 < n_spine {
            vec3_len(seg_vec)
        } else {
            0.0
        };
        let rest_dir = vec3_norm(seg_vec);
        bones.push(CompiledBone {
            id: bone_id.clone(),
            parent: Some(parent),
            local_offset,
            rest_pos: spine_pos[i],
            length: seg_len,
            rest_dir,
            role_tag: "spine".to_string(),
            flexibility: spec.spine[i].flexibility,
            ground_contact: spec.spine[i].ground_contact,
            radius_x: spec.spine[i].radius_x * s,
            radius_y: spec.spine[i].radius_y * s,
            socket: None,
            align_to_ground: false,
            joint_limits: None,
        });
        spine_bone_ids.push(bone_id.clone());

        if i + 1 < n_spine {
            let n0 = &spec.spine[i];
            let n1 = &spec.spine[i + 1];
            let r0 = n0.radius_y * s;
            let r1 = n1.radius_y * s;
            let aspect =
                (0.5 * (n0.radius_x / n0.radius_y + n1.radius_x / n1.radius_y)).clamp(0.4, 2.5);
            let col_role =
                n0.color_role
                    .as_deref()
                    .unwrap_or(if i == 0 { "secondary" } else { "primary" });
            primitives.push(CompiledPrimitive {
                bone_id: bone_id.clone(),
                color_role: col_role.to_string(),
                shape: CompiledPrimitiveShape::TaperedCapsule {
                    start: [0.0, 0.0, 0.0],
                    end: seg_vec,
                    radius_start: r0,
                    radius_end: r1,
                    aspect_x: aspect,
                },
            });
            let bone_idx = bones.len() - 1;
            trunk_prims.push(SdfPrim {
                bone_idx,
                rgb: role_rgb(&spec.palette, col_role),
                blend_k: n0.blend_k.unwrap_or(0.055) * s,
                shape: SdfShape::AnisoCapsule {
                    a: spine_pos[i],
                    b: spine_pos[i + 1],
                    right: [1.0, 0.0, 0.0],
                    rx_start: n0.radius_x * s,
                    ry_start: n0.radius_y * s,
                    rx_end: n1.radius_x * s,
                    ry_end: n1.radius_y * s,
                },
            });
        } else {
            let n_last = &spec.spine[i];
            let col_role = n_last.color_role.as_deref().unwrap_or("primary");
            primitives.push(CompiledPrimitive {
                bone_id: bone_id.clone(),
                color_role: col_role.to_string(),
                shape: CompiledPrimitiveShape::Ellipsoid {
                    center: [0.0, 0.0, 0.0],
                    radii: [
                        n_last.radius_x * s,
                        n_last.radius_y * s,
                        n_last.radius_y * s,
                    ],
                    rot_deg: [0.0, 0.0, 0.0],
                },
            });
            let bone_idx = bones.len() - 1;
            trunk_prims.push(SdfPrim {
                bone_idx,
                rgb: role_rgb(&spec.palette, col_role),
                blend_k: n_last.blend_k.unwrap_or(0.03) * s,
                shape: SdfShape::AnisoCapsule {
                    a: spine_pos[i],
                    b: vec3_add(spine_pos[i], [0.0, 0.035 * s, 0.0]),
                    right: [1.0, 0.0, 0.0],
                    rx_start: n_last.radius_x * s,
                    ry_start: n_last.radius_y * s,
                    rx_end: n_last.radius_x * 0.9 * s,
                    ry_end: n_last.radius_y * 0.9 * s,
                },
            });
        }
    }

    // 6. Head & optional hinged jaw + attachments.
    let attach_idx = spec.head.attach_spine_index.unwrap_or(n_spine - 1);
    let head_parent = spine_bone_ids[attach_idx].clone();
    let cr = &spec.head.cranium;
    let head_local_offset = [
        0.0,
        (spec.spine[attach_idx].radius_y * 0.35 + cr.height * 0.45) * s,
        cr.depth * 0.1 * s,
    ];
    let head_rest_pos = vec3_add(spine_pos[attach_idx], head_local_offset);
    let head_bone_id = "head".to_string();
    bones.push(CompiledBone {
        id: head_bone_id.clone(),
        parent: Some(head_parent),
        local_offset: head_local_offset,
        rest_pos: head_rest_pos,
        length: cr.height * s,
        rest_dir: [0.0, 1.0, 0.0],
        role_tag: "head".to_string(),
        flexibility: 0.4,
        ground_contact: false,
        radius_x: cr.width * 0.5 * s,
        radius_y: cr.height * 0.5 * s,
        socket: None,
        align_to_ground: false,
        joint_limits: None,
    });
    let head_bone_idx = bones.len() - 1;

    primitives.push(CompiledPrimitive {
        bone_id: head_bone_id.clone(),
        color_role: "primary".to_string(),
        shape: CompiledPrimitiveShape::Ellipsoid {
            center: [0.0, 0.0, 0.0],
            radii: [cr.width * 0.5 * s, cr.height * 0.5 * s, cr.depth * 0.5 * s],
            rot_deg: [cr.pitch_deg, 0.0, 0.0],
        },
    });
    if cr.brow_scale > 1.02 {
        let brow_c = [0.0, cr.height * 0.14 * s, cr.depth * 0.36 * s];
        let brow_r = [
            cr.width * 0.38 * cr.brow_scale * s,
            cr.height * 0.12 * cr.brow_scale * s,
            cr.depth * 0.16 * s,
        ];
        primitives.push(CompiledPrimitive {
            bone_id: head_bone_id.clone(),
            color_role: "secondary".to_string(),
            shape: CompiledPrimitiveShape::Ellipsoid {
                center: brow_c,
                radii: brow_r,
                rot_deg: [cr.pitch_deg, 0.0, 0.0],
            },
        });
    }

    let ey = &spec.head.eyes;
    for side_sign in [1.0f32, -1.0f32] {
        let eye_local = [
            side_sign * ey.offset_x * s,
            ey.offset_y * s,
            (ey.offset_z - ey.socket_depth * 1.15) * s,
        ];
        let eye_prim = CompiledPrimitive {
            bone_id: head_bone_id.clone(),
            color_role: "eye".to_string(),
            shape: CompiledPrimitiveShape::Ellipsoid {
                center: eye_local,
                radii: [ey.radius * s, ey.radius * s, ey.radius * s],
                rot_deg: [0.0, 0.0, 0.0],
            },
        };
        primitives.push(eye_prim.clone());
        hard_parts.push(eye_prim);
    }

    let mut jaw_bone_id: Option<String> = None;
    let mut jaw_bone_idx_opt: Option<usize> = None;
    let mut jaw_rest_opt: Option<[f32; 3]> = None;
    let mut jaw_end_world_opt: Option<[f32; 3]> = None;
    let mut snout_start_world = [0.0; 3];
    let mut snout_end_world = [0.0; 3];
    let sn = &spec.head.snout;
    if sn.enabled {
        let sn_pitch = sn.pitch_deg.to_radians();
        let sn_start = [0.0, -cr.height * 0.08 * s, cr.depth * 0.32 * s];
        let sn_end = [
            0.0,
            sn_start[1] + sn.length * s * sn_pitch.sin(),
            sn_start[2] + sn.length * s * sn_pitch.cos(),
        ];
        snout_start_world = vec3_add(head_rest_pos, sn_start);
        snout_end_world = vec3_add(head_rest_pos, sn_end);
        primitives.push(CompiledPrimitive {
            bone_id: head_bone_id.clone(),
            color_role: "secondary".to_string(),
            shape: CompiledPrimitiveShape::TaperedCapsule {
                start: sn_start,
                end: sn_end,
                radius_start: sn.height * 0.42 * s,
                radius_end: sn.height * 0.42 * sn.taper.max(0.2) * s,
                aspect_x: (sn.width / sn.height).clamp(0.4, 2.5),
            },
        });

        if sn.hinged_jaw {
            let jaw_id = "jaw".to_string();
            let jaw_local = [0.0, -cr.height * 0.22 * s, cr.depth * 0.18 * s];
            let jaw_rest = vec3_add(head_rest_pos, jaw_local);
            let jaw_end = [
                0.0,
                sn.length * 0.85 * s * sn_pitch.sin(),
                sn.length * 0.85 * s * sn_pitch.cos(),
            ];
            bones.push(CompiledBone {
                id: jaw_id.clone(),
                parent: Some(head_bone_id.clone()),
                local_offset: jaw_local,
                rest_pos: jaw_rest,
                length: sn.length * 0.85 * s,
                rest_dir: vec3_norm(jaw_end),
                role_tag: "jaw".to_string(),
                flexibility: 0.0,
                ground_contact: false,
                radius_x: sn.width * 0.25 * s,
                radius_y: sn.height * 0.25 * s,
                socket: None,
                align_to_ground: false,
                joint_limits: Some(CompiledJointLimit {
                    bend_dir: [0.0, -1.0, 0.0],
                    min_deg: -5.0,
                    max_deg: 55.0,
                }),
            });
            let jaw_bone_idx = bones.len() - 1;
            jaw_bone_idx_opt = Some(jaw_bone_idx);
            jaw_rest_opt = Some(jaw_rest);
            jaw_end_world_opt = Some(vec3_add(jaw_rest, jaw_end));
            primitives.push(CompiledPrimitive {
                bone_id: jaw_id.clone(),
                color_role: "secondary".to_string(),
                shape: CompiledPrimitiveShape::TaperedCapsule {
                    start: [0.0, 0.0, 0.0],
                    end: jaw_end,
                    radius_start: sn.height * 0.28 * s,
                    radius_end: sn.height * 0.24 * sn.taper.max(0.2) * s,
                    aspect_x: (sn.width / sn.height).clamp(0.4, 2.5),
                },
            });
            jaw_bone_id = Some(jaw_id);
        }
    }

    let parametric_head = Some(ParametricHeadInput {
        head_bone_idx,
        jaw_bone_idx: jaw_bone_idx_opt,
        center: head_rest_pos,
        width: cr.width * s,
        height: cr.height * s,
        depth: cr.depth * s,
        pitch_deg: cr.pitch_deg,
        brow_scale: cr.brow_scale,
        jaw_width: cr.jaw_width.map(|v| v * s),
        jaw_height: cr.jaw_height.map(|v| v * s),
        jaw_depth: cr.jaw_depth.map(|v| v * s),
        snout_enabled: sn.enabled,
        snout_start: snout_start_world,
        snout_end: snout_end_world,
        snout_rx0: sn.width * 0.42 * s,
        snout_ry0: sn.height * 0.42 * s,
        snout_rx1: sn.width * 0.42 * sn.taper.max(0.2) * s,
        snout_ry1: sn.height * 0.42 * sn.taper.max(0.2) * s,
        jaw_rest: jaw_rest_opt,
        jaw_end: jaw_end_world_opt,
        eye_offset_x: ey.offset_x * s,
        eye_offset_y: ey.offset_y * s,
        eye_offset_z: ey.offset_z * s,
        eye_radius: ey.radius * s,
        socket_depth: ey.socket_depth * s,
        socket_radius_scale: ey.socket_radius_scale,
        rgb_primary: role_rgb(&spec.palette, "primary"),
        rgb_secondary: role_rgb(&spec.palette, "secondary"),
    });

    for att in &spec.head.attachments {
        let signs: &[f32] = if att.mirrored { &[1.0, -1.0] } else { &[1.0] };
        for &sign in signs {
            let pos = [sign * att.pos[0] * s, att.pos[1] * s, att.pos[2] * s];
            let rot = [att.rot_deg[0], sign * att.rot_deg[1], sign * att.rot_deg[2]];
            let shape = match att.shape {
                AttachmentShape::Cone => CompiledPrimitiveShape::CurvedCone {
                    base: pos,
                    rot_deg: rot,
                    length: att.length * s,
                    base_radius: att.base_radius * s,
                    tip_radius: att.tip_radius * s,
                    curve_deg: att.curve_deg,
                    flatten_x: 1.0,
                },
                AttachmentShape::Fin => CompiledPrimitiveShape::CurvedCone {
                    base: pos,
                    rot_deg: rot,
                    length: att.length * s,
                    base_radius: att.base_radius * s,
                    tip_radius: att.tip_radius * s,
                    curve_deg: att.curve_deg,
                    flatten_x: 0.28,
                },
                AttachmentShape::Ellipsoid => CompiledPrimitiveShape::Ellipsoid {
                    center: pos,
                    radii: [
                        att.base_radius * s,
                        att.length * 0.5 * s,
                        att.base_radius * s,
                    ],
                    rot_deg: rot,
                },
            };
            let att_prim = CompiledPrimitive {
                bone_id: head_bone_id.clone(),
                color_role: if att.shape == AttachmentShape::Ellipsoid {
                    "primary".to_string()
                } else {
                    "accent".to_string()
                },
                shape,
            };
            primitives.push(att_prim.clone());
            hard_parts.push(att_prim);
        }
    }

    // 7. Emergent gait pairing: sort locomotion chain indices front-to-back by attachment Z descending.
    let mut loco_chain_z: Vec<(usize, f32)> = Vec::new();
    for (ci, chain) in spec.limb_chains.iter().enumerate() {
        if chain.role == LimbRole::Locomotion {
            let z = spine_pos[chain.spine_index][2] + chain.attach_offset[2] * s;
            loco_chain_z.push((ci, z));
        }
    }
    loco_chain_z.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
    let mut chain_pair_idx: BTreeMap<usize, usize> = BTreeMap::new();
    for (pair_idx, (ci, _)) in loco_chain_z.into_iter().enumerate() {
        chain_pair_idx.insert(ci, pair_idx);
    }

    // 8. Emit limb bones, primitives, membranes, and CompiledLimbChain descriptors.
    let mut compiled_chains = Vec::with_capacity(temp_limbs.len());
    for limb in &temp_limbs {
        let spec_chain = &spec.limb_chains[limb.chain_index];
        let spine_bone_id = spine_bone_ids[limb.spine_index].clone();
        let mut prev_bone = spine_bone_id.clone();
        let mut prev_pos = spine_pos[limb.spine_index];
        let mut compiled_segs = Vec::with_capacity(spec_chain.segments.len());
        let mut seg_bone_ids = Vec::with_capacity(spec_chain.segments.len());
        let mut sdf_limb_prims: Vec<SdfPrim> = Vec::new();
        let mut root_blend_k = 0.045 * s;

        for (si, seg) in spec_chain.segments.iter().enumerate() {
            let bone_id = format!("limb_{}_{}_seg_{si}", limb.chain_index, limb.side);
            let cur_pos = limb.joints[si];
            let next_pos = limb.joints[si + 1];
            let seg_vec = vec3_sub(next_pos, cur_pos);
            let seg_len = seg.length * s;
            let rx0 = seg.eff_rx_start() * s;
            let ry0 = seg.eff_ry_start() * s;
            let rx1 = seg.eff_rx_end() * s;
            let ry1 = seg.eff_ry_end() * s;
            let col_role =
                seg.color_role
                    .as_deref()
                    .unwrap_or(if si == 0 { "primary" } else { "secondary" });
            let bk = seg.blend_k.unwrap_or(0.035) * s;
            if si == 0 {
                root_blend_k = seg.blend_k.unwrap_or(0.05) * s;
            }

            bones.push(CompiledBone {
                id: bone_id.clone(),
                parent: Some(prev_bone.clone()),
                local_offset: vec3_sub(cur_pos, prev_pos),
                rest_pos: cur_pos,
                length: seg_len,
                rest_dir: limb.rest_dirs[si],
                role_tag: "limb_seg".to_string(),
                flexibility: 0.0,
                ground_contact: false,
                radius_x: rx0,
                radius_y: ry0,
                socket: None,
                align_to_ground: false,
                joint_limits: Some(CompiledJointLimit {
                    bend_dir: limb.bend_dirs_world[si],
                    min_deg: seg.min_deg,
                    max_deg: seg.max_deg,
                }),
            });
            let seg_bone_idx = bones.len() - 1;

            primitives.push(CompiledPrimitive {
                bone_id: bone_id.clone(),
                color_role: col_role.to_string(),
                shape: CompiledPrimitiveShape::TaperedCapsule {
                    start: [0.0, 0.0, 0.0],
                    end: seg_vec,
                    radius_start: ry0,
                    radius_end: ry1,
                    aspect_x: (rx0 / ry0.max(1e-4)).clamp(0.4, 2.5),
                },
            });
            sdf_limb_prims.push(SdfPrim {
                bone_idx: seg_bone_idx,
                rgb: role_rgb(&spec.palette, col_role),
                blend_k: bk,
                shape: SdfShape::AnisoCapsule {
                    a: cur_pos,
                    b: next_pos,
                    right: [1.0, 0.0, 0.0],
                    rx_start: rx0,
                    ry_start: ry0,
                    rx_end: rx1,
                    ry_end: ry1,
                },
            });

            compiled_segs.push(CompiledLimbSegment {
                bone_id: bone_id.clone(),
                length: seg_len,
                bend_dir: limb.bend_dirs_world[si],
                min_deg: seg.min_deg,
                max_deg: seg.max_deg,
                rest_dir: limb.rest_dirs[si],
            });
            seg_bone_ids.push(bone_id.clone());
            prev_bone = bone_id;
            prev_pos = cur_pos;
        }

        let tip_bone_id = format!("limb_{}_{}_tip", limb.chain_index, limb.side);
        let tip_pos = *limb.joints.last().unwrap();
        let ee_rx = spec_chain.end_effector.eff_rx() * s;
        let ee_ry = spec_chain.end_effector.eff_ry() * s;
        let ee_col = spec_chain
            .end_effector
            .color_role
            .as_deref()
            .unwrap_or("secondary");

        bones.push(CompiledBone {
            id: tip_bone_id.clone(),
            parent: Some(prev_bone),
            local_offset: vec3_sub(tip_pos, prev_pos),
            rest_pos: tip_pos,
            length: limb.ee_length,
            rest_dir: [0.0, 0.0, 1.0],
            role_tag: "limb_tip".to_string(),
            flexibility: 0.0,
            ground_contact: limb.role == LimbRole::Locomotion,
            radius_x: ee_rx,
            radius_y: ee_ry,
            socket: limb.socket.clone(),
            align_to_ground: limb.align_to_ground,
            joint_limits: None,
        });
        let tip_bone_idx = bones.len() - 1;

        let ee_center = if limb.align_to_ground {
            [0.0, 0.0, limb.ee_length * 0.25]
        } else {
            [0.0, 0.0, 0.0]
        };
        primitives.push(CompiledPrimitive {
            bone_id: tip_bone_id.clone(),
            color_role: ee_col.to_string(),
            shape: CompiledPrimitiveShape::Ellipsoid {
                center: ee_center,
                radii: [ee_rx, ee_ry, limb.ee_length * 0.5],
                rot_deg: [0.0, 0.0, 0.0],
            },
        });
        sdf_limb_prims.push(SdfPrim {
            bone_idx: tip_bone_idx,
            rgb: role_rgb(&spec.palette, ee_col),
            blend_k: 0.025 * s,
            shape: SdfShape::AnisoEllipsoid {
                center: vec3_add(tip_pos, ee_center),
                radii: [ee_rx, ee_ry, limb.ee_length * 0.5],
                rot_deg: [0.0, 0.0, 0.0],
            },
        });
        limb_groups.push(SdfLimbGroup {
            attach_pos: limb.joints[0],
            root_blend_k,
            prims: sdf_limb_prims,
        });

        if let Some(mem) = &spec_chain.membrane {
            let mut mem_bones = seg_bone_ids;
            mem_bones.push(tip_bone_id.clone());
            let anchor_idx = limb.spine_index.saturating_sub(1);
            membranes.push(CompiledMembrane {
                bone_ids: mem_bones,
                anchor_bone_id: spine_bone_ids[anchor_idx].clone(),
                chord_scale: mem.chord_scale,
                color_role: mem.color_role.clone(),
            });
        }

        let total_len: f32 = compiled_segs.iter().map(|seg| seg.length).sum();
        let pair_idx = chain_pair_idx.get(&limb.chain_index).copied().unwrap_or(0);
        let phase = ((pair_idx + limb.side_idx) % 2) as f32 * 0.5;
        let rest_foothold = [tip_pos[0], limb.ee_height * 0.5, tip_pos[2]];

        compiled_chains.push(CompiledLimbChain {
            id: format!("limb_{}_{}", limb.chain_index, limb.side),
            chain_index: limb.chain_index,
            role: limb.role,
            side: limb.side.clone(),
            side_idx: limb.side_idx,
            spine_bone_id,
            spine_index: limb.spine_index,
            tip_bone_id,
            segments: compiled_segs,
            rest_foothold,
            rest_tip_pos: tip_pos,
            end_effector_height: limb.ee_height,
            align_to_ground: limb.align_to_ground,
            socket: limb.socket.clone(),
            pair_idx,
            phase,
            stride_length: total_len * 0.55,
            step_lift: total_len * 0.22,
        });
    }

    // 9. Build seamless SDF Surface Nets skin mesh with locality-aware 4-bone weights.
    let mut bone_idx_by_id: BTreeMap<String, usize> = BTreeMap::new();
    for (idx, b) in bones.iter().enumerate() {
        bone_idx_by_id.insert(b.id.clone(), idx);
    }
    let mut bone_parents = vec![None; bones.len()];
    let mut bone_children = vec![Vec::new(); bones.len()];
    for (idx, b) in bones.iter().enumerate() {
        if let Some(pid) = &b.parent {
            if let Some(&p_idx) = bone_idx_by_id.get(pid) {
                bone_parents[idx] = Some(p_idx);
                bone_children[p_idx].push(idx);
            }
        }
    }

    let sdf_input = SdfInput {
        scale: s,
        trunk_prims,
        limb_groups,
        eye_carves,
        parametric_head,
        bone_parents,
        bone_children,
    };
    let mut skin_mesh = build_sdf_skin_mesh(&sdf_input, mesh_resolution);

    // 10. True mesh floor grounding: shift entire rig & skin mesh so the lowest mesh surface sits squarely on y = 0.
    let mut actual_min_y = f32::INFINITY;
    for v in 0..skin_mesh.vertex_count {
        actual_min_y = actual_min_y.min(skin_mesh.positions[v * 3 + 1]);
    }
    if !actual_min_y.is_finite() {
        actual_min_y = 0.0;
    }
    let ground_shift = -actual_min_y;
    for v in 0..skin_mesh.vertex_count {
        skin_mesh.positions[v * 3 + 1] += ground_shift;
    }
    for b in &mut bones {
        b.rest_pos[1] += ground_shift;
    }
    if !bones.is_empty() {
        bones[0].local_offset[1] += ground_shift;
    }
    for c in &mut compiled_chains {
        c.rest_tip_pos[1] += ground_shift;
        c.rest_foothold[1] = c.end_effector_height * 0.5;
    }

    // 11. Compute actual bounding box from grounded skin_mesh.
    let mut bmin = [f32::INFINITY; 3];
    let mut bmax = [f32::NEG_INFINITY; 3];
    for v in 0..skin_mesh.vertex_count {
        for axis in 0..3 {
            let val = skin_mesh.positions[v * 3 + axis];
            bmin[axis] = bmin[axis].min(val);
            bmax[axis] = bmax[axis].max(val);
        }
    }
    if !bmin[0].is_finite() {
        bmin = [0.0, 0.0, 0.0];
        bmax = [0.5, 1.0, 0.5];
    }

    let compile_ms = t_start.elapsed().as_secs_f32() * 1000.0;

    Ok(CompiledRig {
        id: spec.id.clone(),
        name: spec.name.clone(),
        scale: spec.scale,
        default_attack_id: spec.default_attack_id.clone(),
        palette: spec.palette.clone(),
        bones,
        primitives,
        hard_parts,
        skin_mesh,
        membranes,
        limb_chains: compiled_chains,
        spine_bone_ids,
        ground_contact_runs,
        head_bone_id,
        jaw_bone_id,
        bounds_min: bmin,
        bounds_max: bmax,
        root_y_offset: root_y_offset + ground_shift,
        compile_ms,
    })
}
