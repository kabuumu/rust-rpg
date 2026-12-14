use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::compiler::{CompiledPrimitiveShape, CompiledRig};
use crate::spec::LimbRole;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportMaterial {
    pub rgb: [u8; 3],
    pub metalness: f32,
    pub roughness: f32,
    pub emissive: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExportJointSpec {
    Fixed,
    Hinge {
        axis: [f32; 3],
        min_deg: f32,
        max_deg: f32,
    },
    Ball {
        swing_x: [f32; 2],
        swing_z: [f32; 2],
        twist_y: [f32; 2],
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportBone {
    pub id: String,
    pub parent: Option<String>,
    pub offset: [f32; 3],
    pub rot_deg: [f32; 3],
    pub joint: ExportJointSpec,
    pub mirror_x: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub socket: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportIkChain {
    pub id: String,
    pub role: String,
    pub side: Option<String>,
    pub root: String,
    pub mid: String,
    pub tip: String,
    pub pole_hint: [f32; 3],
    pub phase: f32,
    pub stride_scale: f32,
    pub lift_scale: f32,
    pub socket_role: Option<String>,
    pub align_tip_to_ground: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExportPartShape {
    Frustum {
        bottom: [f32; 2],
        top: [f32; 2],
        height: f32,
        sides: u32,
    },
    Ellipsoid {
        radii: [f32; 3],
        segments: u32,
    },
    Cone {
        base: [f32; 2],
        height: f32,
        sides: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportPart {
    pub bone: String,
    pub material: String,
    pub offset: [f32; 3],
    pub rot_deg: [f32; 3],
    pub mirror_x: bool,
    #[serde(flatten)]
    pub shape: ExportPartShape,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ExportPose {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root_offset: Option<[f32; 3]>,
    pub bones: BTreeMap<String, [f32; 3]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportedModelBlueprint {
    pub id: String,
    pub name: String,
    pub footprint: [u32; 2],
    pub scale: f32,
    pub materials: BTreeMap<String, ExportMaterial>,
    pub bones: Vec<ExportBone>,
    pub ik_chains: Vec<ExportIkChain>,
    pub parts: Vec<ExportPart>,
    pub poses: BTreeMap<String, ExportPose>,
}

fn parse_hex_rgb(hex: &str) -> [u8; 3] {
    let trimmed = hex.trim().trim_start_matches('#');
    if trimmed.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&trimmed[0..2], 16),
            u8::from_str_radix(&trimmed[2..4], 16),
            u8::from_str_radix(&trimmed[4..6], 16),
        ) {
            return [r, g, b];
        }
    }
    [160, 160, 170]
}

fn dir_to_euler_deg(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len <= 1e-6 {
        return [0.0, 0.0, 0.0];
    }
    let nx = v[0] / len;
    let ny = (v[1] / len).clamp(-1.0, 1.0);
    let nz = v[2] / len;
    let yaw = nx.atan2(nz).to_degrees();
    let horiz = (nx * nx + nz * nz).sqrt();
    let pitch = horiz.atan2(ny).to_degrees();
    [pitch, yaw, 0.0]
}

pub fn export_model_blueprint(rig: &CompiledRig) -> ExportedModelBlueprint {
    let span_x = (rig.bounds_max[0] - rig.bounds_min[0]).max(0.5);
    let span_z = (rig.bounds_max[2] - rig.bounds_min[2]).max(0.5);
    let fp_x = (span_x / 0.5).ceil().clamp(1.0, 6.0) as u32;
    let fp_z = (span_z / 0.5).ceil().clamp(1.0, 6.0) as u32;

    let mut materials = BTreeMap::new();
    materials.insert(
        "primary".to_string(),
        ExportMaterial {
            rgb: parse_hex_rgb(&rig.palette.primary),
            metalness: 0.05,
            roughness: 0.72,
            emissive: 0.0,
        },
    );
    materials.insert(
        "secondary".to_string(),
        ExportMaterial {
            rgb: parse_hex_rgb(&rig.palette.secondary),
            metalness: 0.05,
            roughness: 0.78,
            emissive: 0.0,
        },
    );
    materials.insert(
        "accent".to_string(),
        ExportMaterial {
            rgb: parse_hex_rgb(&rig.palette.accent),
            metalness: 0.12,
            roughness: 0.55,
            emissive: 0.0,
        },
    );
    materials.insert(
        "eye".to_string(),
        ExportMaterial {
            rgb: parse_hex_rgb(&rig.palette.eye),
            metalness: 0.1,
            roughness: 0.25,
            emissive: 0.15,
        },
    );

    let mut hinge_bones: BTreeMap<String, (f32, f32)> = BTreeMap::new();
    let mut ball_bones: BTreeMap<String, bool> = BTreeMap::new();
    for chain in &rig.limb_chains {
        if let Some(first) = chain.segments.first() {
            ball_bones.insert(first.bone_id.clone(), true);
        }
        for seg in chain.segments.iter().skip(1) {
            hinge_bones.insert(seg.bone_id.clone(), (seg.min_deg, seg.max_deg));
        }
    }

    let bones: Vec<ExportBone> = rig
        .bones
        .iter()
        .map(|b| {
            let joint = if let Some(&(min_deg, max_deg)) = hinge_bones.get(&b.id) {
                ExportJointSpec::Hinge {
                    axis: [1.0, 0.0, 0.0],
                    min_deg,
                    max_deg,
                }
            } else if ball_bones.contains_key(&b.id)
                || b.role_tag == "spine"
                || b.role_tag == "head"
            {
                ExportJointSpec::Ball {
                    swing_x: [-90.0, 90.0],
                    swing_z: [-70.0, 70.0],
                    twist_y: [-60.0, 60.0],
                }
            } else {
                ExportJointSpec::Fixed
            };
            let socket = b.socket.as_deref().and_then(|s| match s {
                "MainHand" | "OffHand" => Some(s.to_string()),
                _ => None,
            });
            ExportBone {
                id: b.id.clone(),
                parent: b.parent.clone(),
                offset: b.local_offset,
                rot_deg: [0.0, 0.0, 0.0],
                joint,
                mirror_x: false,
                socket,
            }
        })
        .collect();

    let ik_chains: Vec<ExportIkChain> = rig
        .limb_chains
        .iter()
        .filter(|c| c.segments.len() >= 2 && c.role != LimbRole::Wing)
        .map(|c| {
            let root = c.segments[0].bone_id.clone();
            let mid = c.segments[1].bone_id.clone();
            let tip = if c.segments.len() >= 3 {
                c.segments[2].bone_id.clone()
            } else {
                c.tip_bone_id.clone()
            };
            let role = match c.role {
                LimbRole::Locomotion => "leg",
                LimbRole::Manipulation => "arm",
                LimbRole::Wing => "limb",
            };
            let pole_hint = c.segments[0].bend_dir;
            let pole_len = (pole_hint[0] * pole_hint[0]
                + pole_hint[1] * pole_hint[1]
                + pole_hint[2] * pole_hint[2])
                .sqrt();
            let safe_pole = if pole_len > 1e-4 {
                pole_hint
            } else {
                [0.0, 0.0, 1.0]
            };
            let socket_role = c.socket.as_deref().and_then(|s| match s {
                "MainHand" | "OffHand" => Some(s.to_string()),
                _ => None,
            });
            ExportIkChain {
                id: c.id.clone(),
                role: role.to_string(),
                side: Some(c.side.clone()),
                root,
                mid,
                tip,
                pole_hint: safe_pole,
                phase: c.phase.rem_euclid(1.0),
                stride_scale: 1.0,
                lift_scale: 1.0,
                socket_role,
                align_tip_to_ground: c.align_to_ground,
            }
        })
        .collect();

    let parts: Vec<ExportPart> = rig
        .primitives
        .iter()
        .map(|p| {
            let mat = if materials.contains_key(&p.color_role) {
                p.color_role.clone()
            } else {
                "primary".to_string()
            };
            match &p.shape {
                CompiledPrimitiveShape::TaperedCapsule {
                    start,
                    end,
                    radius_start,
                    radius_end,
                    aspect_x,
                } => {
                    let delta = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
                    let height = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2])
                        .sqrt()
                        .max(0.02);
                    let rs = radius_start.max(0.01);
                    let re = radius_end.max(0.01);
                    ExportPart {
                        bone: p.bone_id.clone(),
                        material: mat,
                        offset: *start,
                        rot_deg: dir_to_euler_deg(delta),
                        mirror_x: false,
                        shape: ExportPartShape::Frustum {
                            bottom: [rs * aspect_x.max(0.3), rs],
                            top: [re * aspect_x.max(0.3), re],
                            height,
                            sides: 6,
                        },
                    }
                }
                CompiledPrimitiveShape::Ellipsoid {
                    center,
                    radii,
                    rot_deg,
                } => ExportPart {
                    bone: p.bone_id.clone(),
                    material: mat,
                    offset: *center,
                    rot_deg: *rot_deg,
                    mirror_x: false,
                    shape: ExportPartShape::Ellipsoid {
                        radii: [radii[0].max(0.01), radii[1].max(0.01), radii[2].max(0.01)],
                        segments: 8,
                    },
                },
                CompiledPrimitiveShape::CurvedCone {
                    base,
                    rot_deg,
                    length,
                    base_radius,
                    flatten_x,
                    ..
                } => ExportPart {
                    bone: p.bone_id.clone(),
                    material: mat,
                    offset: *base,
                    rot_deg: *rot_deg,
                    mirror_x: false,
                    shape: ExportPartShape::Cone {
                        base: [
                            (base_radius * flatten_x.max(0.2)).max(0.01),
                            base_radius.max(0.01),
                        ],
                        height: length.max(0.02),
                        sides: 6,
                    },
                },
            }
        })
        .collect();

    let mut poses = BTreeMap::new();
    for pose_name in [
        "idle", "walk_a", "walk_b", "windup", "attack", "stagger", "dead",
    ] {
        let mut bones_pose = BTreeMap::new();
        if pose_name == "stagger" {
            bones_pose.insert(rig.head_bone_id.clone(), [-12.0, 0.0, 0.0]);
        } else if pose_name == "dead" {
            bones_pose.insert("root".to_string(), [85.0, 0.0, 0.0]);
        }
        poses.insert(
            pose_name.to_string(),
            ExportPose {
                root_offset: None,
                bones: bones_pose,
            },
        );
    }

    ExportedModelBlueprint {
        id: rig.id.clone(),
        name: rig.name.clone(),
        footprint: [fp_x, fp_z],
        scale: 1.0,
        materials,
        bones,
        ik_chains,
        parts,
        poses,
    }
}
