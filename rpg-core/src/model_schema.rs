use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::de::{
    self, DeserializeOwned, DeserializeSeed, EnumAccess, IntoDeserializer, MapAccess, SeqAccess,
    VariantAccess, Visitor,
};
use serde::{Deserialize, Serialize};

use crate::items::{AccessoryKind, ArmourClass, EquipSocket, HitZone};

pub const REQUIRED_POSES: [&str; 7] = [
    "idle", "walk_a", "walk_b", "windup", "attack", "stagger", "dead",
];

fn default_roughness() -> f32 {
    0.65
}

fn default_scale() -> f32 {
    1.0
}

fn default_sides_4() -> u32 {
    4
}

fn default_segments_6() -> u32 {
    6
}

fn default_true() -> bool {
    true
}

fn default_grip_rot_deg() -> [f32; 3] {
    [77.0, 0.0, 0.0]
}

fn default_ground_rot_deg() -> [f32; 3] {
    [90.0, 0.0, 0.0]
}

fn default_ground_scale() -> f32 {
    0.75
}

fn default_phase() -> f32 {
    0.0
}

fn default_one() -> f32 {
    1.0
}

fn default_surface_class() -> String {
    "env".to_string()
}

fn default_ao_per_wall() -> f32 {
    0.09
}

fn default_min_ao() -> f32 {
    0.75
}

pub const VALID_MATERIAL_ROLES: [&str; 4] = ["primary", "trim", "accent", "highlight"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ModelSocket {
    MainHand,
    OffHand,
    Cloak,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelMaterial {
    pub rgb: [u8; 3],
    #[serde(default)]
    pub metalness: f32,
    #[serde(default = "default_roughness")]
    pub roughness: f32,
    #[serde(default)]
    pub emissive: f32,
    #[serde(default)]
    pub flicker: f32,
    #[serde(default)]
    pub pulse_hz: f32,
    #[serde(default)]
    pub texture: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoneOscillation {
    pub axis: String,
    pub amp: f32,
    pub hz: f32,
    #[serde(default)]
    pub phase: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum JointSpec {
    #[default]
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

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IkChainDef {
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

#[derive(Deserialize)]
struct IkChainDefFields {
    id: String,
    role: String,
    #[serde(default)]
    side: Option<String>,
    root: String,
    mid: String,
    tip: String,
    pole_hint: [f32; 3],
    #[serde(default = "default_phase")]
    phase: f32,
    #[serde(default = "default_one")]
    stride_scale: f32,
    #[serde(default = "default_one")]
    lift_scale: f32,
    #[serde(default)]
    socket_role: Option<String>,
    #[serde(default)]
    align_tip_to_ground: Option<bool>,
}

impl<'de> Deserialize<'de> for IkChainDef {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: de::Deserializer<'de>,
    {
        let fields = IkChainDefFields::deserialize(deserializer)?;
        Ok(Self {
            align_tip_to_ground: fields
                .align_tip_to_ground
                .unwrap_or_else(|| fields.role == "leg"),
            id: fields.id,
            role: fields.role,
            side: fields.side,
            root: fields.root,
            mid: fields.mid,
            tip: fields.tip,
            pole_hint: fields.pole_hint,
            phase: fields.phase,
            stride_scale: fields.stride_scale,
            lift_scale: fields.lift_scale,
            socket_role: fields.socket_role,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LightEmitterSpec {
    pub radius: f32,
    pub rgb: [u8; 3],
    #[serde(default)]
    pub offset: [f32; 3],
    #[serde(default)]
    pub flicker: f32,
    #[serde(default)]
    pub pulse_hz: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelBone {
    pub id: String,
    pub parent: Option<String>,
    #[serde(default)]
    pub offset: [f32; 3],
    #[serde(default)]
    pub rot_deg: [f32; 3],
    #[serde(default)]
    pub joint: JointSpec,
    #[serde(default)]
    pub mirror_x: bool,
    #[serde(default)]
    pub oscillate: Option<BoneOscillation>,
    #[serde(default)]
    pub armour_zone: Option<HitZone>,
    #[serde(default)]
    pub armour_segment: Option<String>,
    /// Which armour parts render on this bone: `primary` body parts or `sleeve` (upper-arm) parts of a Torso piece.
    #[serde(default)]
    pub armour_attach: ArmourAttach,
    #[serde(default)]
    pub armour_bounds: Option<[f32; 3]>,
    #[serde(default)]
    pub armour_offset: [f32; 3],
    #[serde(default)]
    pub socket: Option<ModelSocket>,
    #[serde(default)]
    pub socket_offset: [f32; 3],
    #[serde(default)]
    pub socket_rot_deg: [f32; 3],
    #[serde(default)]
    pub mirror_socket: Option<ModelSocket>,
    #[serde(default)]
    pub mirror_socket_offset: Option<[f32; 3]>,
    #[serde(default)]
    pub mirror_socket_rot_deg: Option<[f32; 3]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ModelPartShape {
    Frustum {
        bottom: [f32; 2],
        top: [f32; 2],
        height: f32,
        #[serde(default = "default_sides_4")]
        sides: u32,
    },
    Ellipsoid {
        radii: [f32; 3],
        #[serde(default = "default_segments_6")]
        segments: u32,
    },
    Cone {
        base: [f32; 2],
        height: f32,
        #[serde(default = "default_sides_4")]
        sides: u32,
    },
    Chain {
        segments: u32,
        seg_length: f32,
        start_radius: f32,
        end_radius: f32,
        #[serde(default)]
        pitch_deg_per_seg: f32,
        #[serde(default)]
        yaw_deg_per_seg: f32,
        #[serde(default = "default_sides_4")]
        sides: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelPart {
    pub bone: String,
    pub material: String,
    #[serde(default)]
    pub top_material: Option<String>,
    #[serde(default)]
    pub offset: [f32; 3],
    #[serde(default)]
    pub rot_deg: [f32; 3],
    #[serde(default)]
    pub mirror_x: bool,
    #[serde(flatten)]
    pub shape: ModelPartShape,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ModelPose {
    #[serde(default)]
    pub root_offset: Option<[f32; 3]>,
    #[serde(default)]
    pub bones: BTreeMap<String, [f32; 3]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelBlueprint {
    pub id: String,
    pub name: String,
    pub footprint: [u32; 2],
    #[serde(default = "default_scale")]
    pub scale: f32,
    #[serde(default)]
    pub showcase_group: Option<String>,
    #[serde(default)]
    pub showcase_order: Option<u32>,
    pub materials: BTreeMap<String, ModelMaterial>,
    pub bones: Vec<ModelBone>,
    #[serde(default)]
    pub ik_chains: Vec<IkChainDef>,
    pub parts: Vec<ModelPart>,
    pub poses: BTreeMap<String, ModelPose>,
    #[serde(default)]
    pub pose_overrides: BTreeMap<String, ModelPose>,
    #[serde(default)]
    pub light_emitter: Option<LightEmitterSpec>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArmourAttach {
    #[default]
    Primary,
    Sleeve,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArmourShapePart {
    #[serde(default)]
    pub attach: ArmourAttach,
    #[serde(default)]
    pub armour_segment: Option<String>,
    pub material_role: String,
    #[serde(default)]
    pub offset: [f32; 3],
    #[serde(default)]
    pub rot_deg: [f32; 3],
    #[serde(default)]
    pub mirror_x: bool,
    #[serde(default)]
    pub mirror_on_right_bone: bool,
    #[serde(default = "default_true")]
    pub inflate_radial: bool,
    #[serde(flatten)]
    pub shape: ModelPartShape,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArmourShapeBlueprint {
    pub id: String,
    /// Body zone this shape dresses (exactly one of `zone` / `accessory` must be set).
    #[serde(default)]
    pub zone: Option<HitZone>,
    #[serde(default)]
    pub accessory: Option<AccessoryKind>,
    pub armour_class: ArmourClass,
    #[serde(default)]
    pub silhouettes: Vec<String>,
    #[serde(default = "default_scale")]
    pub inflate_scale: f32,
    pub parts: Vec<ArmourShapePart>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemModelPart {
    pub material_role: String,
    #[serde(default)]
    pub offset: [f32; 3],
    #[serde(default)]
    pub rot_deg: [f32; 3],
    #[serde(default)]
    pub mirror_x: bool,
    #[serde(flatten)]
    pub shape: ModelPartShape,
}

/// Dynamic bowstring drawn from `top` through the live nock to `bottom`.
/// The nock rests at `offhand_grip_anchor` and is pulled `max_draw` units away from `tip_anchor`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BowstringSpec {
    pub top: [f32; 3],
    pub bottom: [f32; 3],
    pub radius: f32,
    pub max_draw: f32,
    #[serde(default = "default_bowstring_role")]
    pub material_role: String,
}

fn default_bowstring_role() -> String {
    "trim".to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemModelBlueprint {
    pub id: String,
    pub name: String,
    #[serde(default = "default_scale")]
    pub scale: f32,
    #[serde(default)]
    pub rot_deg: [f32; 3],
    #[serde(default)]
    pub icon_rot_deg: Option<[f32; 3]>,
    #[serde(default)]
    pub grip_offset: [f32; 3],
    #[serde(default)]
    pub grip_anchor: [f32; 3],
    /// Secondary-hand grip point (the off hand on a 2H haft, or the draw hand's nock on a bow).
    #[serde(default, alias = "secondary_grip_anchor")]
    pub offhand_grip_anchor: Option<[f32; 3]>,
    /// Local-space striking point (blade tip, spear point, hammer face, axe edge, arrow rest).
    #[serde(default)]
    pub tip_anchor: Option<[f32; 3]>,
    /// Hand socket holding `grip_anchor`; `None` means `MainHand`.
    #[serde(default)]
    pub mount_socket: Option<ModelSocket>,
    #[serde(default)]
    pub bowstring: Option<BowstringSpec>,
    #[serde(default = "default_grip_rot_deg")]
    pub grip_rot_deg: [f32; 3],
    #[serde(default = "default_scale")]
    pub hand_scale: f32,
    #[serde(default = "default_ground_rot_deg")]
    pub ground_rot_deg: [f32; 3],
    #[serde(default = "default_ground_scale")]
    pub ground_scale: f32,
    #[serde(default)]
    pub materials: BTreeMap<String, ModelMaterial>,
    pub parts: Vec<ItemModelPart>,
    #[serde(default)]
    pub light_emitter: Option<LightEmitterSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TileShadeVariation {
    pub amount: u8,
    #[serde(default = "default_ao_per_wall")]
    pub ao_per_wall: f32,
    #[serde(default = "default_min_ao")]
    pub min_ao: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TileStateVariant {
    #[serde(default)]
    pub height: Option<f32>,
    #[serde(default)]
    pub material_overrides: BTreeMap<String, String>,
    #[serde(default)]
    pub pose: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TileModelBlueprint {
    pub id: String,
    pub name: String,
    pub footprint: [u32; 2],
    #[serde(default = "default_scale")]
    pub scale: f32,
    #[serde(default = "default_surface_class")]
    pub surface_class: String,
    #[serde(default)]
    pub showcase_group: Option<String>,
    #[serde(default)]
    pub showcase_order: Option<u32>,
    #[serde(default)]
    pub cull_adjacent_same_state: bool,
    #[serde(default)]
    pub shade_variation: Option<TileShadeVariation>,
    #[serde(default)]
    pub default_state: Option<String>,
    #[serde(default)]
    pub states: BTreeMap<String, TileStateVariant>,
    pub materials: BTreeMap<String, ModelMaterial>,
    pub bones: Vec<ModelBone>,
    pub parts: Vec<ModelPart>,
    #[serde(default)]
    pub poses: BTreeMap<String, ModelPose>,
    #[serde(default)]
    pub light_emitter: Option<LightEmitterSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TileVisualMapping {
    pub tile_model_id: String,
    #[serde(default)]
    pub palette_overrides: BTreeMap<String, [u8; 3]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DungeonPropPlacement {
    #[serde(default)]
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub tile_model_id: String,
    #[serde(default)]
    pub yaw_deg: f32,
    #[serde(default)]
    pub palette_overrides: BTreeMap<String, [u8; 3]>,
    #[serde(default)]
    pub building_id: Option<u16>,
    #[serde(default)]
    pub cutaway_role: Option<String>,
    #[serde(default)]
    pub light_radius: f32,
    #[serde(default)]
    pub distractible: bool,
    #[serde(default)]
    pub distraction_noise_radius: u32,
    #[serde(default)]
    pub distraction_volume: u32,
    #[serde(default)]
    pub distraction_label: Option<String>,
    #[serde(default)]
    pub extinguishable: bool,
    #[serde(default)]
    pub extinguished: bool,
    #[serde(default)]
    pub hit_count: u32,
    #[serde(default)]
    pub dialogue_id: Option<String>,
    #[serde(default)]
    pub interact_label: Option<String>,
    #[serde(default)]
    pub cursed_light_radius: Option<f32>,
}

impl DungeonPropPlacement {
    pub fn effective_light_radius(&self) -> f32 {
        if self.extinguished {
            0.0
        } else {
            self.light_radius
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TileThemeDef {
    pub theme_id: String,
    pub theme_name: String,
    pub tiles: BTreeMap<String, TileVisualMapping>,
    #[serde(default)]
    pub props: Vec<DungeonPropPlacement>,
}

fn check_vec3_finite(v: &[f32; 3], ctx: &str) -> Result<(), String> {
    for (i, val) in v.iter().enumerate() {
        if !val.is_finite() {
            return Err(format!("{ctx}[{i}] must be finite"));
        }
    }
    Ok(())
}

/// Expands `mirror_x: true` bones (`*_l` -> `*_r`) deterministically.
pub fn expand_bones_slice(id: &str, bones: &[ModelBone]) -> Result<Vec<ModelBone>, String> {
    let mut mirrored_origins = BTreeSet::new();
    for bone in bones {
        if bone.mirror_x {
            if !bone.id.ends_with("_l") {
                return Err(format!(
                    "Model '{}' bone '{}' has mirror_x=true but does not end with '_l'",
                    id, bone.id
                ));
            }
            mirrored_origins.insert(bone.id.clone());
        }
    }

    let mut expanded = Vec::with_capacity(bones.len() * 2);
    for bone in bones {
        expanded.push(bone.clone());
        if bone.mirror_x {
            let prefix = &bone.id[..bone.id.len() - 2];
            let mirror_id = format!("{prefix}_r");
            let mirror_parent = match &bone.parent {
                Some(p) if mirrored_origins.contains(p) && p.ends_with("_l") => {
                    Some(format!("{}_r", &p[..p.len() - 2]))
                }
                other => other.clone(),
            };
            expanded.push(ModelBone {
                id: mirror_id,
                parent: mirror_parent,
                offset: [-bone.offset[0], bone.offset[1], bone.offset[2]],
                rot_deg: [bone.rot_deg[0], -bone.rot_deg[1], -bone.rot_deg[2]],
                joint: bone.joint.clone(),
                mirror_x: false,
                oscillate: bone.oscillate.clone(),
                armour_zone: bone.armour_zone,
                armour_segment: bone.armour_segment.clone(),
                armour_attach: bone.armour_attach,
                armour_bounds: bone.armour_bounds,
                armour_offset: [
                    -bone.armour_offset[0],
                    bone.armour_offset[1],
                    bone.armour_offset[2],
                ],
                socket: bone.mirror_socket,
                socket_offset: bone.mirror_socket_offset.unwrap_or([
                    -bone.socket_offset[0],
                    bone.socket_offset[1],
                    bone.socket_offset[2],
                ]),
                socket_rot_deg: bone.mirror_socket_rot_deg.unwrap_or([
                    bone.socket_rot_deg[0],
                    -bone.socket_rot_deg[1],
                    -bone.socket_rot_deg[2],
                ]),
                mirror_socket: None,
                mirror_socket_offset: None,
                mirror_socket_rot_deg: None,
            });
        }
    }
    Ok(expanded)
}

/// Expands `mirror_x: true` bones (`*_l` -> `*_r`) deterministically.
pub fn expand_bones(bp: &ModelBlueprint) -> Result<Vec<ModelBone>, String> {
    expand_bones_slice(&bp.id, &bp.bones)
}

impl ModelBlueprint {
    /// Derives default supported hit zones and equipment sockets from this blueprint's bones.
    pub fn derive_anatomy(&self) -> Result<(Vec<HitZone>, Vec<EquipSocket>), String> {
        let expanded = expand_bones(self)?;
        let mut zone_set = BTreeSet::new();
        let mut socket_set = BTreeSet::new();

        for bone in &expanded {
            if let Some(z) = bone.armour_zone {
                zone_set.insert(z);
            }
            if let Some(s) = bone.socket {
                match s {
                    ModelSocket::MainHand => {
                        socket_set.insert(EquipSocket::MainHand);
                    }
                    ModelSocket::OffHand => {
                        socket_set.insert(EquipSocket::OffHand);
                    }
                    ModelSocket::Cloak => {
                        socket_set.insert(EquipSocket::Cloak);
                    }
                }
            }
        }

        if zone_set.contains(&HitZone::Head) || zone_set.contains(&HitZone::Torso) {
            socket_set.insert(EquipSocket::Neck);
        }
        if zone_set.contains(&HitZone::Torso) && zone_set.contains(&HitZone::Legs) {
            socket_set.insert(EquipSocket::Belt);
        }
        if zone_set.contains(&HitZone::Hands) || socket_set.contains(&EquipSocket::MainHand) {
            socket_set.insert(EquipSocket::RingLeft);
            socket_set.insert(EquipSocket::RingRight);
            socket_set.insert(EquipSocket::Focus);
        }

        let zones = HitZone::ALL
            .iter()
            .copied()
            .filter(|z| zone_set.contains(z))
            .collect();
        let sockets = EquipSocket::ALL
            .iter()
            .copied()
            .filter(|s| socket_set.contains(s))
            .collect();
        Ok((zones, sockets))
    }
}

fn validate_materials_map(
    ctx: &str,
    materials: &BTreeMap<String, ModelMaterial>,
) -> Result<(), String> {
    for (mat_id, mat) in materials {
        if !mat.metalness.is_finite() || !(0.0..=1.0).contains(&mat.metalness) {
            return Err(format!(
                "{ctx} material '{mat_id}' metalness must be in [0.0, 1.0]"
            ));
        }
        if !mat.roughness.is_finite() || !(0.0..=1.0).contains(&mat.roughness) {
            return Err(format!(
                "{ctx} material '{mat_id}' roughness must be in [0.0, 1.0]"
            ));
        }
        if !mat.emissive.is_finite() || !(0.0..=1.0).contains(&mat.emissive) {
            return Err(format!(
                "{ctx} material '{mat_id}' emissive must be in [0.0, 1.0]"
            ));
        }
        if !mat.flicker.is_finite() || !(0.0..=1.0).contains(&mat.flicker) {
            return Err(format!(
                "{ctx} material '{mat_id}' flicker must be in [0.0, 1.0]"
            ));
        }
        if !mat.pulse_hz.is_finite() || mat.pulse_hz < 0.0 {
            return Err(format!(
                "{ctx} material '{mat_id}' pulse_hz must be finite and >= 0"
            ));
        }
    }
    Ok(())
}

fn validate_light_emitter(ctx: &str, light: &LightEmitterSpec) -> Result<(), String> {
    if !light.radius.is_finite() || light.radius <= 0.0 {
        return Err(format!("{ctx} light_emitter radius must be finite and > 0"));
    }
    check_vec3_finite(&light.offset, &format!("{ctx} light_emitter offset"))?;
    if !light.flicker.is_finite() || !(0.0..=1.0).contains(&light.flicker) {
        return Err(format!("{ctx} light_emitter flicker must be in [0.0, 1.0]"));
    }
    if !light.pulse_hz.is_finite() || light.pulse_hz < 0.0 {
        return Err(format!(
            "{ctx} light_emitter pulse_hz must be finite and >= 0"
        ));
    }
    Ok(())
}

fn validate_oscillation(ctx: &str, osc: &BoneOscillation) -> Result<(), String> {
    if !matches!(
        osc.axis.as_str(),
        "x" | "y" | "z" | "rx" | "ry" | "rz" | "scale_y" | "scale"
    ) {
        return Err(format!("{ctx} oscillate has invalid axis '{}'", osc.axis));
    }
    if !osc.amp.is_finite() {
        return Err(format!("{ctx} oscillate amp must be finite"));
    }
    if !osc.hz.is_finite() || osc.hz < 0.0 {
        return Err(format!("{ctx} oscillate hz must be finite and >= 0"));
    }
    if !osc.phase.is_finite() {
        return Err(format!("{ctx} oscillate phase must be finite"));
    }
    Ok(())
}

fn validate_joint(ctx: &str, joint: &JointSpec) -> Result<(), String> {
    let validate_bounds = |axis: &str, bounds: &[f32; 2]| -> Result<(), String> {
        if !bounds[0].is_finite() || !bounds[1].is_finite() || bounds[0] > bounds[1] {
            return Err(format!("{ctx} {axis} bounds must be finite and ordered"));
        }
        Ok(())
    };
    match joint {
        JointSpec::Fixed => Ok(()),
        JointSpec::Hinge {
            axis,
            min_deg,
            max_deg,
        } => {
            check_vec3_finite(axis, &format!("{ctx} hinge axis"))?;
            if axis.iter().map(|v| v * v).sum::<f32>() <= f32::EPSILON {
                return Err(format!("{ctx} hinge axis must be non-zero"));
            }
            if !min_deg.is_finite() || !max_deg.is_finite() || min_deg > max_deg {
                return Err(format!("{ctx} hinge limits must be finite and ordered"));
            }
            Ok(())
        }
        JointSpec::Ball {
            swing_x,
            swing_z,
            twist_y,
        } => {
            validate_bounds("swing_x", swing_x)?;
            validate_bounds("swing_z", swing_z)?;
            validate_bounds("twist_y", twist_y)
        }
    }
}

fn validate_bones_and_hierarchy(
    ctx: &str,
    expanded: &[ModelBone],
    require_armour_bounds: bool,
) -> Result<BTreeMap<String, Option<String>>, String> {
    if expanded.is_empty() {
        return Err(format!("{ctx} must define at least one bone"));
    }
    let mut bone_map: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut root_count = 0usize;
    for bone in expanded {
        if bone.id.trim().is_empty() {
            return Err(format!("{ctx} contains an empty bone id"));
        }
        if bone_map.contains_key(&bone.id) {
            return Err(format!("{ctx} has duplicate bone id '{}'", bone.id));
        }
        if bone.parent.is_none() {
            root_count += 1;
        }
        check_vec3_finite(&bone.offset, &format!("{ctx} bone '{}' offset", bone.id))?;
        check_vec3_finite(&bone.rot_deg, &format!("{ctx} bone '{}' rot_deg", bone.id))?;
        validate_joint(&format!("{ctx} bone '{}'", bone.id), &bone.joint)?;
        if let Some(osc) = &bone.oscillate {
            validate_oscillation(&format!("{ctx} bone '{}'", bone.id), osc)?;
        }
        if let Some(segment) = &bone.armour_segment {
            validate_armour_segment(segment, &format!("{ctx} bone '{}' armour_segment", bone.id))?;
        }
        check_vec3_finite(
            &bone.armour_offset,
            &format!("{ctx} bone '{}' armour_offset", bone.id),
        )?;
        check_vec3_finite(
            &bone.socket_offset,
            &format!("{ctx} bone '{}' socket_offset", bone.id),
        )?;
        check_vec3_finite(
            &bone.socket_rot_deg,
            &format!("{ctx} bone '{}' socket_rot_deg", bone.id),
        )?;
        if let Some(mso) = &bone.mirror_socket_offset {
            check_vec3_finite(
                mso,
                &format!("{ctx} bone '{}' mirror_socket_offset", bone.id),
            )?;
        }
        if let Some(msr) = &bone.mirror_socket_rot_deg {
            check_vec3_finite(
                msr,
                &format!("{ctx} bone '{}' mirror_socket_rot_deg", bone.id),
            )?;
        }
        if require_armour_bounds && bone.armour_zone.is_some() {
            let bounds = bone.armour_bounds.ok_or_else(|| {
                format!(
                    "{ctx} bone '{}' sets armour_zone without armour_bounds",
                    bone.id
                )
            })?;
            for (i, b) in bounds.iter().enumerate() {
                if !b.is_finite() || *b <= 0.0 {
                    return Err(format!(
                        "{ctx} bone '{}' armour_bounds[{i}] must be finite and > 0",
                        bone.id
                    ));
                }
            }
        }
        bone_map.insert(bone.id.clone(), bone.parent.clone());
    }

    if root_count == 0 {
        return Err(format!(
            "{ctx} must have at least one root bone (parent: null)"
        ));
    }

    for (id, parent) in &bone_map {
        if let Some(p) = parent {
            if !bone_map.contains_key(p) {
                return Err(format!("{ctx} bone '{id}' references unknown parent '{p}'"));
            }
        }
    }

    let mut visit_state: BTreeMap<String, u8> = BTreeMap::new();
    for id in bone_map.keys() {
        if visit_state.get(id).copied().unwrap_or(0) != 0 {
            continue;
        }
        let mut cur: Option<String> = Some(id.clone());
        let mut chain: Vec<String> = Vec::new();
        while let Some(node) = cur {
            let st = visit_state.get(&node).copied().unwrap_or(0);
            if st == 1 {
                return Err(format!(
                    "{ctx} contains a bone hierarchy cycle involving '{node}'"
                ));
            }
            if st == 2 {
                break;
            }
            visit_state.insert(node.clone(), 1);
            chain.push(node.clone());
            cur = bone_map.get(&node).and_then(|p| p.clone());
        }
        for node in chain {
            visit_state.insert(node, 2);
        }
    }

    Ok(bone_map)
}

/// Validates a `ModelBlueprint` for acyclic hierarchy, valid references, and positive dimensions.
pub fn validate_blueprint(bp: &ModelBlueprint) -> Result<(), String> {
    if bp.id.trim().is_empty() {
        return Err("Model blueprint id cannot be empty".to_string());
    }
    if bp.name.trim().is_empty() {
        return Err(format!("Model '{}' name cannot be empty", bp.id));
    }
    if bp.footprint[0] == 0 || bp.footprint[1] == 0 {
        return Err(format!(
            "Model '{}' footprint {:?} must be >= [1, 1]",
            bp.id, bp.footprint
        ));
    }
    if !bp.scale.is_finite() || bp.scale <= 0.0 {
        return Err(format!("Model '{}' scale must be finite and > 0", bp.id));
    }
    if bp.materials.is_empty() {
        return Err(format!(
            "Model '{}' must define at least one material",
            bp.id
        ));
    }
    let ctx = format!("Model '{}'", bp.id);
    validate_materials_map(&ctx, &bp.materials)?;
    if let Some(light) = &bp.light_emitter {
        validate_light_emitter(&ctx, light)?;
    }

    let expanded = expand_bones(bp)?;
    let bone_map = validate_bones_and_hierarchy(&ctx, &expanded, true)?;
    let bones_by_id: BTreeMap<&str, &ModelBone> = expanded
        .iter()
        .map(|bone| (bone.id.as_str(), bone))
        .collect();
    for chain in &bp.ik_chains {
        if chain.id.trim().is_empty() {
            return Err(format!("{ctx} contains an IK chain with an empty id"));
        }
        if !matches!(chain.role.as_str(), "leg" | "arm" | "limb") {
            return Err(format!("{ctx} IK chain '{}' has invalid role", chain.id));
        }
        if let Some(side) = &chain.side {
            if !matches!(side.as_str(), "left" | "right" | "center") {
                return Err(format!("{ctx} IK chain '{}' has invalid side", chain.id));
            }
        }
        let root = bones_by_id.get(chain.root.as_str()).ok_or_else(|| {
            format!(
                "{ctx} IK chain '{}' references unknown root '{}'",
                chain.id, chain.root
            )
        })?;
        let mid = bones_by_id.get(chain.mid.as_str()).ok_or_else(|| {
            format!(
                "{ctx} IK chain '{}' references unknown mid '{}'",
                chain.id, chain.mid
            )
        })?;
        let tip = bones_by_id.get(chain.tip.as_str()).ok_or_else(|| {
            format!(
                "{ctx} IK chain '{}' references unknown tip '{}'",
                chain.id, chain.tip
            )
        })?;
        if mid.parent.as_deref() != Some(chain.root.as_str())
            || tip.parent.as_deref() != Some(chain.mid.as_str())
        {
            return Err(format!(
                "{ctx} IK chain '{}' must follow direct root-mid-tip parent links",
                chain.id
            ));
        }
        if matches!(root.joint, JointSpec::Fixed) || !matches!(mid.joint, JointSpec::Hinge { .. }) {
            return Err(format!(
                "{ctx} IK chain '{}' requires a rotatable root and a hinge mid",
                chain.id
            ));
        }
        check_vec3_finite(
            &chain.pole_hint,
            &format!("{ctx} IK chain '{}' pole_hint", chain.id),
        )?;
        if chain.pole_hint.iter().map(|v| v * v).sum::<f32>() <= f32::EPSILON {
            return Err(format!(
                "{ctx} IK chain '{}' pole_hint must be non-zero",
                chain.id
            ));
        }
        if !chain.phase.is_finite() || !(0.0..1.0).contains(&chain.phase) {
            return Err(format!(
                "{ctx} IK chain '{}' phase must be in [0, 1)",
                chain.id
            ));
        }
        if !chain.stride_scale.is_finite() || chain.stride_scale < 0.0 {
            return Err(format!(
                "{ctx} IK chain '{}' stride_scale must be finite and >= 0",
                chain.id
            ));
        }
        if !chain.lift_scale.is_finite() || chain.lift_scale < 0.0 {
            return Err(format!(
                "{ctx} IK chain '{}' lift_scale must be finite and >= 0",
                chain.id
            ));
        }
        if let Some(role) = &chain.socket_role {
            if !matches!(role.as_str(), "MainHand" | "OffHand") {
                return Err(format!(
                    "{ctx} IK chain '{}' has invalid socket_role",
                    chain.id
                ));
            }
        }
    }

    if bp.parts.is_empty() {
        return Err(format!("Model '{}' must define at least one part", bp.id));
    }
    for (idx, part) in bp.parts.iter().enumerate() {
        if !bone_map.contains_key(&part.bone) {
            return Err(format!(
                "Model '{}' part[{idx}] references unknown bone '{}'",
                bp.id, part.bone
            ));
        }
        if part.mirror_x && !part.bone.ends_with("_l") {
            let has_r = bone_map.contains_key(&part.bone);
            if !has_r {
                return Err(format!(
                    "Model '{}' part[{idx}] mirror_x references invalid bone '{}'",
                    bp.id, part.bone
                ));
            }
        }
        if !bp.materials.contains_key(&part.material) {
            return Err(format!(
                "Model '{}' part[{idx}] references unknown material '{}'",
                bp.id, part.material
            ));
        }
        if let Some(tm) = &part.top_material {
            if !bp.materials.contains_key(tm) {
                return Err(format!(
                    "Model '{}' part[{idx}] references unknown top_material '{tm}'",
                    bp.id
                ));
            }
        }
        check_vec3_finite(
            &part.offset,
            &format!("Model '{}' part[{idx}] offset", bp.id),
        )?;
        check_vec3_finite(
            &part.rot_deg,
            &format!("Model '{}' part[{idx}] rot_deg", bp.id),
        )?;
        validate_part_shape(&part.shape, &format!("Model '{}' part[{idx}]", bp.id))?;
    }

    for req in REQUIRED_POSES {
        if !bp.poses.contains_key(req) {
            return Err(format!(
                "Model '{}' is missing required pose '{req}'",
                bp.id
            ));
        }
    }

    for (pose_name, pose) in bp.poses.iter().chain(bp.pose_overrides.iter()) {
        if let Some(ro) = &pose.root_offset {
            check_vec3_finite(
                ro,
                &format!("Model '{}' pose '{}' root_offset", bp.id, pose_name),
            )?;
        }
        for (bone_id, rot) in &pose.bones {
            if !bone_map.contains_key(bone_id) {
                return Err(format!(
                    "Model '{}' pose '{}' references unknown bone '{}'",
                    bp.id, pose_name, bone_id
                ));
            }
            check_vec3_finite(
                rot,
                &format!("Model '{}' pose '{}' bone '{}'", bp.id, pose_name, bone_id),
            )?;
        }
    }

    Ok(())
}

fn validate_part_shape(shape: &ModelPartShape, ctx: &str) -> Result<(), String> {
    match shape {
        ModelPartShape::Frustum {
            bottom,
            top,
            height,
            sides,
        } => {
            if !bottom[0].is_finite()
                || !bottom[1].is_finite()
                || bottom[0] <= 0.0
                || bottom[1] <= 0.0
            {
                return Err(format!("{ctx} frustum bottom must be > 0"));
            }
            if !top[0].is_finite() || !top[1].is_finite() || top[0] <= 0.0 || top[1] <= 0.0 {
                return Err(format!("{ctx} frustum top must be > 0"));
            }
            if !height.is_finite() || *height <= 0.0 {
                return Err(format!("{ctx} frustum height must be > 0"));
            }
            if *sides != 4 && *sides != 6 {
                return Err(format!("{ctx} frustum sides must be 4 or 6"));
            }
        }
        ModelPartShape::Ellipsoid { radii, segments } => {
            for (i, r) in radii.iter().enumerate() {
                if !r.is_finite() || *r <= 0.0 {
                    return Err(format!("{ctx} ellipsoid radii[{i}] must be > 0"));
                }
            }
            if !(4..=12).contains(segments) {
                return Err(format!("{ctx} ellipsoid segments must be in 4..=12"));
            }
        }
        ModelPartShape::Cone {
            base,
            height,
            sides,
        } => {
            if !base[0].is_finite() || !base[1].is_finite() || base[0] <= 0.0 || base[1] <= 0.0 {
                return Err(format!("{ctx} cone base must be > 0"));
            }
            if !height.is_finite() || *height <= 0.0 {
                return Err(format!("{ctx} cone height must be > 0"));
            }
            if *sides != 4 && *sides != 6 {
                return Err(format!("{ctx} cone sides must be 4 or 6"));
            }
        }
        ModelPartShape::Chain {
            segments,
            seg_length,
            start_radius,
            end_radius,
            pitch_deg_per_seg,
            yaw_deg_per_seg,
            sides,
        } => {
            if *segments == 0 {
                return Err(format!("{ctx} chain segments must be >= 1"));
            }
            if !seg_length.is_finite() || *seg_length <= 0.0 {
                return Err(format!("{ctx} chain seg_length must be > 0"));
            }
            if !start_radius.is_finite() || *start_radius <= 0.0 {
                return Err(format!("{ctx} chain start_radius must be > 0"));
            }
            if !end_radius.is_finite() || *end_radius < 0.0 {
                return Err(format!("{ctx} chain end_radius must be >= 0"));
            }
            if !pitch_deg_per_seg.is_finite() || !yaw_deg_per_seg.is_finite() {
                return Err(format!("{ctx} chain angles must be finite"));
            }
            if *sides != 4 && *sides != 6 {
                return Err(format!("{ctx} chain sides must be 4 or 6"));
            }
        }
    }
    Ok(())
}

fn validate_armour_segment(segment: &str, ctx: &str) -> Result<(), String> {
    if !matches!(segment, "core" | "upper" | "lower" | "tip") {
        return Err(format!(
            "{ctx} has invalid value '{segment}'; expected core, upper, lower, or tip"
        ));
    }
    Ok(())
}

/// Validates an `ArmourShapeBlueprint` for valid material roles and positive dimensions.
pub fn validate_armour_shape(shape: &ArmourShapeBlueprint) -> Result<(), String> {
    if shape.id.trim().is_empty() {
        return Err("Armour shape id cannot be empty".to_string());
    }
    if !shape.inflate_scale.is_finite() || shape.inflate_scale < 0.0 {
        return Err(format!(
            "Armour shape '{}' inflate_scale must be finite and >= 0",
            shape.id
        ));
    }
    if shape.zone.is_some() == shape.accessory.is_some() {
        return Err(format!(
            "Armour shape '{}' must set exactly one of zone or accessory",
            shape.id
        ));
    }
    if let Some(kind) = shape.accessory {
        if kind != AccessoryKind::Cloak {
            return Err(format!(
                "Armour shape '{}' accessory shapes are only supported for Cloak",
                shape.id
            ));
        }
    }
    if shape.parts.is_empty() {
        return Err(format!(
            "Armour shape '{}' must define at least one part",
            shape.id
        ));
    }
    for (idx, part) in shape.parts.iter().enumerate() {
        if let Some(segment) = &part.armour_segment {
            validate_armour_segment(
                segment,
                &format!("Armour shape '{}' part[{idx}] armour_segment", shape.id),
            )?;
        }
        if !VALID_MATERIAL_ROLES.contains(&part.material_role.as_str()) {
            return Err(format!(
                "Armour shape '{}' part[{idx}] has invalid material_role '{}'",
                shape.id, part.material_role
            ));
        }

        check_vec3_finite(
            &part.offset,
            &format!("Armour shape '{}' part[{idx}] offset", shape.id),
        )?;
        check_vec3_finite(
            &part.rot_deg,
            &format!("Armour shape '{}' part[{idx}] rot_deg", shape.id),
        )?;
        validate_part_shape(
            &part.shape,
            &format!("Armour shape '{}' part[{idx}]", shape.id),
        )?;
    }
    Ok(())
}

pub fn validate_item_model(item: &ItemModelBlueprint) -> Result<(), String> {
    if item.id.trim().is_empty() {
        return Err("Item model id cannot be empty".to_string());
    }
    if item.name.trim().is_empty() {
        return Err(format!("Item model '{}' name cannot be empty", item.id));
    }
    if !item.scale.is_finite() || item.scale <= 0.0 {
        return Err(format!("Item model '{}' scale must be > 0", item.id));
    }
    if !item.hand_scale.is_finite() || item.hand_scale <= 0.0 {
        return Err(format!("Item model '{}' hand_scale must be > 0", item.id));
    }
    if !item.ground_scale.is_finite() || item.ground_scale <= 0.0 {
        return Err(format!("Item model '{}' ground_scale must be > 0", item.id));
    }
    check_vec3_finite(&item.rot_deg, &format!("Item model '{}' rot_deg", item.id))?;
    if let Some(ir) = &item.icon_rot_deg {
        check_vec3_finite(ir, &format!("Item model '{}' icon_rot_deg", item.id))?;
    }
    check_vec3_finite(
        &item.grip_offset,
        &format!("Item model '{}' grip_offset", item.id),
    )?;
    check_vec3_finite(
        &item.grip_anchor,
        &format!("Item model '{}' grip_anchor", item.id),
    )?;
    if let Some(anchor) = &item.offhand_grip_anchor {
        check_vec3_finite(
            anchor,
            &format!("Item model '{}' offhand_grip_anchor", item.id),
        )?;
    }
    if let Some(tip) = &item.tip_anchor {
        check_vec3_finite(tip, &format!("Item model '{}' tip_anchor", item.id))?;
        let reach = (0..3)
            .map(|i| (tip[i] - item.grip_anchor[i]).powi(2))
            .sum::<f32>()
            .sqrt();
        if reach < 0.02 {
            return Err(format!(
                "Item model '{}' tip_anchor must be distinct from grip_anchor",
                item.id
            ));
        }
    }
    match item.mount_socket {
        None | Some(ModelSocket::MainHand) => {}
        Some(ModelSocket::OffHand) => {
            if item.offhand_grip_anchor.is_none() {
                return Err(format!(
                    "Item model '{}' mount_socket OffHand requires a secondary grip anchor for the MainHand",
                    item.id
                ));
            }
        }
        Some(other) => {
            return Err(format!(
                "Item model '{}' mount_socket must be MainHand or OffHand, got {other:?}",
                item.id
            ));
        }
    }
    if let Some(string) = &item.bowstring {
        let ctx = format!("Item model '{}' bowstring", item.id);
        check_vec3_finite(&string.top, &format!("{ctx} top"))?;
        check_vec3_finite(&string.bottom, &format!("{ctx} bottom"))?;
        if !string.radius.is_finite() || string.radius <= 0.0 {
            return Err(format!("{ctx} radius must be > 0"));
        }
        if !string.max_draw.is_finite() || string.max_draw < 0.0 {
            return Err(format!("{ctx} max_draw must be >= 0"));
        }
        if item.offhand_grip_anchor.is_none() || item.tip_anchor.is_none() {
            return Err(format!(
                "{ctx} requires offhand_grip_anchor (nock) and tip_anchor (arrow rest)"
            ));
        }
        let role_ok = VALID_MATERIAL_ROLES.contains(&string.material_role.as_str())
            || item.materials.contains_key(&string.material_role);
        if !role_ok {
            return Err(format!(
                "{ctx} references unknown material_role '{}'",
                string.material_role
            ));
        }
    }
    check_vec3_finite(
        &item.grip_rot_deg,
        &format!("Item model '{}' grip_rot_deg", item.id),
    )?;
    check_vec3_finite(
        &item.ground_rot_deg,
        &format!("Item model '{}' ground_rot_deg", item.id),
    )?;
    let ctx = format!("Item model '{}'", item.id);
    validate_materials_map(&ctx, &item.materials)?;
    if let Some(light) = &item.light_emitter {
        validate_light_emitter(&ctx, light)?;
    }
    if item.parts.is_empty() {
        return Err(format!(
            "Item model '{}' must define at least one part",
            item.id
        ));
    }
    for (idx, part) in item.parts.iter().enumerate() {
        let valid_role = VALID_MATERIAL_ROLES.contains(&part.material_role.as_str())
            || item.materials.contains_key(&part.material_role)
            || matches!(
                part.material_role.as_str(),
                "grip" | "blade" | "liquid" | "metal"
            );
        if !valid_role {
            return Err(format!(
                "Item model '{}' part[{idx}] references unknown material_role '{}'",
                item.id, part.material_role
            ));
        }
        check_vec3_finite(
            &part.offset,
            &format!("Item model '{}' part[{idx}] offset", item.id),
        )?;
        check_vec3_finite(
            &part.rot_deg,
            &format!("Item model '{}' part[{idx}] rot_deg", item.id),
        )?;
        validate_part_shape(
            &part.shape,
            &format!("Item model '{}' part[{idx}]", item.id),
        )?;
    }
    Ok(())
}

pub fn validate_tile_model(tile: &TileModelBlueprint) -> Result<(), String> {
    if tile.id.trim().is_empty() {
        return Err("Tile model id cannot be empty".to_string());
    }
    if tile.name.trim().is_empty() {
        return Err(format!("Tile model '{}' name cannot be empty", tile.id));
    }
    if tile.footprint[0] == 0 || tile.footprint[1] == 0 {
        return Err(format!(
            "Tile model '{}' footprint {:?} must be >= [1, 1]",
            tile.id, tile.footprint
        ));
    }
    if !tile.scale.is_finite() || tile.scale <= 0.0 {
        return Err(format!(
            "Tile model '{}' scale must be finite and > 0",
            tile.id
        ));
    }
    if !matches!(tile.surface_class.as_str(), "env" | "prop") {
        return Err(format!(
            "Tile model '{}' surface_class '{}' must be 'env' or 'prop'",
            tile.id, tile.surface_class
        ));
    }
    if tile.materials.is_empty() {
        return Err(format!(
            "Tile model '{}' must define at least one material",
            tile.id
        ));
    }
    let ctx = format!("Tile model '{}'", tile.id);
    validate_materials_map(&ctx, &tile.materials)?;
    if let Some(sv) = &tile.shade_variation {
        if !sv.ao_per_wall.is_finite() || sv.ao_per_wall < 0.0 {
            return Err(format!("{ctx} shade_variation ao_per_wall must be >= 0"));
        }
        if !sv.min_ao.is_finite() || !(0.0..=1.0).contains(&sv.min_ao) {
            return Err(format!(
                "{ctx} shade_variation min_ao must be in [0.0, 1.0]"
            ));
        }
    }
    if let Some(light) = &tile.light_emitter {
        validate_light_emitter(&ctx, light)?;
    }

    let expanded = expand_bones_slice(&tile.id, &tile.bones)?;
    let bone_map = validate_bones_and_hierarchy(&ctx, &expanded, false)?;

    if tile.parts.is_empty() {
        return Err(format!(
            "Tile model '{}' must define at least one part",
            tile.id
        ));
    }
    for (idx, part) in tile.parts.iter().enumerate() {
        if !bone_map.contains_key(&part.bone) {
            return Err(format!(
                "Tile model '{}' part[{idx}] references unknown bone '{}'",
                tile.id, part.bone
            ));
        }
        if !tile.materials.contains_key(&part.material) {
            return Err(format!(
                "Tile model '{}' part[{idx}] references unknown material '{}'",
                tile.id, part.material
            ));
        }
        if let Some(tm) = &part.top_material {
            if !tile.materials.contains_key(tm) {
                return Err(format!(
                    "Tile model '{}' part[{idx}] references unknown top_material '{tm}'",
                    tile.id
                ));
            }
        }
        check_vec3_finite(&part.offset, &format!("{ctx} part[{idx}] offset"))?;
        check_vec3_finite(&part.rot_deg, &format!("{ctx} part[{idx}] rot_deg"))?;
        validate_part_shape(&part.shape, &format!("{ctx} part[{idx}]"))?;
    }

    for (pose_name, pose) in &tile.poses {
        if let Some(ro) = &pose.root_offset {
            check_vec3_finite(ro, &format!("{ctx} pose '{pose_name}' root_offset"))?;
        }
        for (bone_id, rot) in &pose.bones {
            if !bone_map.contains_key(bone_id) {
                return Err(format!(
                    "{ctx} pose '{pose_name}' references unknown bone '{bone_id}'"
                ));
            }
            check_vec3_finite(rot, &format!("{ctx} pose '{pose_name}' bone '{bone_id}'"))?;
            if let Some(bone) = expanded.iter().find(|b| &b.id == bone_id) {
                let rotates = (0..3).any(|i| (rot[i] - bone.rot_deg[i]).abs() > 1e-3);
                if rotates && bone.joint == JointSpec::Fixed {
                    return Err(format!(
                        "{ctx} pose '{pose_name}' rotates bone '{bone_id}' but its joint is fixed; declare a hinge or ball joint"
                    ));
                }
            }
        }
    }

    if let Some(def_state) = &tile.default_state {
        if !tile.states.is_empty() && !tile.states.contains_key(def_state) {
            return Err(format!(
                "{ctx} default_state '{def_state}' not found in states"
            ));
        }
    }
    for (state_name, st) in &tile.states {
        if let Some(h) = st.height {
            if !h.is_finite() || h <= 0.0 {
                return Err(format!("{ctx} state '{state_name}' height must be > 0"));
            }
        }
        for (from_mat, to_mat) in &st.material_overrides {
            if !tile.materials.contains_key(from_mat) {
                return Err(format!(
                    "{ctx} state '{state_name}' override source material '{from_mat}' not found"
                ));
            }
            if !tile.materials.contains_key(to_mat) {
                return Err(format!(
                    "{ctx} state '{state_name}' override target material '{to_mat}' not found"
                ));
            }
        }
        if let Some(pose_ref) = &st.pose {
            if !tile.poses.contains_key(pose_ref) {
                return Err(format!(
                    "{ctx} state '{state_name}' references unknown pose '{pose_ref}'"
                ));
            }
        }
    }

    Ok(())
}

// --- Deterministic Pure-Rust JSON Parser & Serde Deserializer (zero extra crates) ---

#[derive(Debug, Clone, PartialEq)]
enum JsonValue {
    Null,
    Bool(bool),
    Number(f64, bool), // (value, is_integer_syntax)
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

#[derive(Debug)]
struct JsonError(String);

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for JsonError {}

impl de::Error for JsonError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b' ' | b'\t' | b'\r' | b'\n' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    fn next_byte(&mut self) -> Result<u8, String> {
        if self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            self.pos += 1;
            Ok(b)
        } else {
            Err("Unexpected end of JSON input".to_string())
        }
    }

    fn parse_value(&mut self) -> Result<JsonValue, String> {
        match self.peek() {
            Some(b'n') => self.parse_literal(b"null", JsonValue::Null),
            Some(b't') => self.parse_literal(b"true", JsonValue::Bool(true)),
            Some(b'f') => self.parse_literal(b"false", JsonValue::Bool(false)),
            Some(b'"') => self.parse_string().map(JsonValue::String),
            Some(b'[') => self.parse_array(),
            Some(b'{') => self.parse_object(),
            Some(b'-') | Some(b'0'..=b'9') => self.parse_number(),
            Some(b) => Err(format!(
                "Unexpected character '{}' at byte {}",
                b as char, self.pos
            )),
            None => Err("Unexpected end of JSON input".to_string()),
        }
    }

    fn parse_literal(&mut self, expected: &[u8], val: JsonValue) -> Result<JsonValue, String> {
        if self.bytes[self.pos..].starts_with(expected) {
            self.pos += expected.len();
            Ok(val)
        } else {
            Err(format!("Invalid JSON literal at byte {}", self.pos))
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.next_byte()? != b'"' {
            return Err("Expected '\"'".to_string());
        }
        let mut out = String::new();
        loop {
            let b = self.next_byte()?;
            if b == b'"' {
                return Ok(out);
            }
            if b == b'\\' {
                let esc = self.next_byte()?;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\x08'),
                    b'f' => out.push('\x0c'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let mut code: u32 = 0;
                        for _ in 0..4 {
                            let h = self.next_byte()?;
                            let d = match h {
                                b'0'..=b'9' => (h - b'0') as u32,
                                b'a'..=b'f' => (h - b'a' + 10) as u32,
                                b'A'..=b'F' => (h - b'A' + 10) as u32,
                                _ => return Err("Invalid unicode escape".to_string()),
                            };
                            code = (code << 4) | d;
                        }
                        let ch = char::from_u32(code).ok_or("Invalid unicode scalar")?;
                        out.push(ch);
                    }
                    _ => return Err(format!("Invalid JSON escape '\\{}'", esc as char)),
                }
            } else if b < 0x80 {
                out.push(b as char);
            } else {
                // Decode multi-byte UTF-8 sequence starting at pos - 1
                let start = self.pos - 1;
                while self.pos < self.bytes.len() && (self.bytes[self.pos] & 0xC0) == 0x80 {
                    self.pos += 1;
                }
                let s = std::str::from_utf8(&self.bytes[start..self.pos])
                    .map_err(|_| "Invalid UTF-8 in JSON string".to_string())?;
                out.push_str(s);
            }
        }
    }

    fn parse_number(&mut self) -> Result<JsonValue, String> {
        let start = self.pos;
        if self.bytes[self.pos] == b'-' {
            self.pos += 1;
        }
        let mut is_int = true;
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
            self.pos += 1;
        }
        if self.pos < self.bytes.len() && self.bytes[self.pos] == b'.' {
            is_int = false;
            self.pos += 1;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
        }
        if self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b'e' | b'E') {
            is_int = false;
            self.pos += 1;
            if self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b'+' | b'-') {
                self.pos += 1;
            }
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "Invalid UTF-8 in number".to_string())?;
        let val: f64 = s
            .parse()
            .map_err(|e| format!("Invalid JSON number '{s}': {e}"))?;
        Ok(JsonValue::Number(val, is_int))
    }

    fn parse_array(&mut self) -> Result<JsonValue, String> {
        self.next_byte()?; // '['
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value()?);
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => return Err(format!("Expected ',' or ']' at byte {}", self.pos)),
            }
        }
    }

    fn parse_object(&mut self) -> Result<JsonValue, String> {
        self.next_byte()?; // '{'
        let mut map = BTreeMap::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(map));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            if self.peek() != Some(b':') {
                return Err(format!(
                    "Expected ':' after key '{key}' at byte {}",
                    self.pos
                ));
            }
            self.pos += 1;
            let val = self.parse_value()?;
            map.insert(key, val);
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Object(map));
                }
                _ => return Err(format!("Expected ',' or '}}' at byte {}", self.pos)),
            }
        }
    }
}

/// Deserializes a JSON string into any `serde::Deserialize` type deterministically without `serde_json`.
pub fn from_json_str<T: DeserializeOwned>(input: &str) -> Result<T, String> {
    let mut parser = JsonParser::new(input);
    let val = parser.parse_value()?;
    if parser.peek().is_some() {
        return Err(format!("Trailing characters at byte {}", parser.pos));
    }
    T::deserialize(val).map_err(|e| e.0)
}

impl<'de> de::Deserializer<'de> for JsonValue {
    type Error = JsonError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self {
            JsonValue::Null => visitor.visit_unit(),
            JsonValue::Bool(b) => visitor.visit_bool(b),
            JsonValue::Number(n, is_int) => {
                if is_int && n >= 0.0 && n <= u64::MAX as f64 && n.fract() == 0.0 {
                    visitor.visit_u64(n as u64)
                } else if is_int && n >= i64::MIN as f64 && n <= i64::MAX as f64 && n.fract() == 0.0
                {
                    visitor.visit_i64(n as i64)
                } else {
                    visitor.visit_f64(n)
                }
            }
            JsonValue::String(s) => visitor.visit_string(s),
            JsonValue::Array(arr) => visitor.visit_seq(JsonSeqAccess {
                iter: arr.into_iter(),
            }),
            JsonValue::Object(map) => visitor.visit_map(JsonMapAccess {
                iter: map.into_iter(),
                pending_val: None,
            }),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self {
            JsonValue::Null => visitor.visit_none(),
            other => visitor.visit_some(other),
        }
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        match self {
            JsonValue::String(s) => visitor.visit_enum(s.into_deserializer()),
            JsonValue::Object(map) => visitor.visit_enum(JsonMapEnumAccess {
                iter: map.into_iter(),
            }),
            other => Err(JsonError(format!(
                "Expected string or object for enum, got {other:?}"
            ))),
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        visitor.visit_newtype_struct(self)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf unit unit_struct seq tuple tuple_struct map struct identifier
        ignored_any
    }
}

struct JsonSeqAccess {
    iter: std::vec::IntoIter<JsonValue>,
}

impl<'de> SeqAccess<'de> for JsonSeqAccess {
    type Error = JsonError;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Self::Error> {
        match self.iter.next() {
            Some(v) => seed.deserialize(v).map(Some),
            None => Ok(None),
        }
    }
}

struct JsonMapAccess {
    iter: std::collections::btree_map::IntoIter<String, JsonValue>,
    pending_val: Option<JsonValue>,
}

impl<'de> MapAccess<'de> for JsonMapAccess {
    type Error = JsonError;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Self::Error> {
        match self.iter.next() {
            Some((k, v)) => {
                self.pending_val = Some(v);
                seed.deserialize(k.into_deserializer()).map(Some)
            }
            None => Ok(None),
        }
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, Self::Error> {
        let v = self
            .pending_val
            .take()
            .ok_or_else(|| JsonError("Missing map value".to_string()))?;
        seed.deserialize(v)
    }
}

struct JsonMapEnumAccess {
    iter: std::collections::btree_map::IntoIter<String, JsonValue>,
}

impl<'de> EnumAccess<'de> for JsonMapEnumAccess {
    type Error = JsonError;
    type Variant = JsonVariantAccess;

    fn variant_seed<V: DeserializeSeed<'de>>(
        mut self,
        seed: V,
    ) -> Result<(V::Value, Self::Variant), Self::Error> {
        let (k, v) = self
            .iter
            .next()
            .ok_or_else(|| JsonError("Empty map for enum".to_string()))?;
        let val = seed.deserialize(k.into_deserializer())?;
        Ok((val, JsonVariantAccess { val: v }))
    }
}

struct JsonVariantAccess {
    val: JsonValue,
}

impl<'de> VariantAccess<'de> for JsonVariantAccess {
    type Error = JsonError;

    fn unit_variant(self) -> Result<(), Self::Error> {
        match self.val {
            JsonValue::Null => Ok(()),
            _ => Err(JsonError("Expected null for unit variant".to_string())),
        }
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(
        self,
        seed: T,
    ) -> Result<T::Value, Self::Error> {
        seed.deserialize(self.val)
    }

    fn tuple_variant<V: Visitor<'de>>(
        self,
        _len: usize,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        de::Deserializer::deserialize_seq(self.val, visitor)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        de::Deserializer::deserialize_map(self.val, visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_blueprint() -> ModelBlueprint {
        let mut materials = BTreeMap::new();
        materials.insert(
            "skin".to_string(),
            ModelMaterial {
                rgb: [200, 150, 120],
                metalness: 0.0,
                roughness: 0.7,
                emissive: 0.0,
                flicker: 0.0,
                pulse_hz: 0.0,
                texture: None,
            },
        );
        let bones = vec![
            ModelBone {
                id: "root".to_string(),
                parent: None,
                offset: [0.0, 0.0, 0.0],
                rot_deg: [0.0, 0.0, 0.0],
                joint: JointSpec::Fixed,
                mirror_x: false,
                oscillate: None,
                armour_zone: None,
                armour_segment: None,
                armour_attach: ArmourAttach::Primary,
                armour_bounds: None,
                armour_offset: [0.0, 0.0, 0.0],
                socket: None,
                socket_offset: [0.0, 0.0, 0.0],
                socket_rot_deg: [0.0, 0.0, 0.0],
                mirror_socket: None,
                mirror_socket_offset: None,
                mirror_socket_rot_deg: None,
            },
            ModelBone {
                id: "arm_l".to_string(),
                parent: Some("root".to_string()),
                offset: [0.25, 1.0, 0.0],
                rot_deg: [0.0, 0.0, 0.0],
                joint: JointSpec::Fixed,
                mirror_x: true,
                oscillate: None,
                armour_zone: Some(HitZone::Hands),
                armour_segment: Some("upper".to_string()),
                armour_attach: ArmourAttach::Primary,
                armour_bounds: Some([0.14, 0.40, 0.14]),
                armour_offset: [0.0, -0.20, 0.0],
                socket: Some(ModelSocket::OffHand),
                socket_offset: [0.0, 0.0, 0.0],
                socket_rot_deg: [0.0, 0.0, 0.0],
                mirror_socket: Some(ModelSocket::MainHand),
                mirror_socket_offset: None,
                mirror_socket_rot_deg: None,
            },
        ];
        let parts = vec![ModelPart {
            bone: "arm_l".to_string(),
            material: "skin".to_string(),
            top_material: None,
            offset: [0.0, 0.0, 0.0],
            rot_deg: [0.0, 0.0, 0.0],
            mirror_x: true,
            shape: ModelPartShape::Frustum {
                bottom: [0.12, 0.12],
                top: [0.14, 0.14],
                height: 0.4,
                sides: 4,
            },
        }];
        let mut poses = BTreeMap::new();
        for p in REQUIRED_POSES {
            poses.insert(p.to_string(), ModelPose::default());
        }
        ModelBlueprint {
            id: "test_biped".to_string(),
            name: "Test Biped".to_string(),
            footprint: [2, 2],
            scale: 1.0,
            showcase_group: Some("core".to_string()),
            showcase_order: Some(1),
            materials,
            bones,
            ik_chains: Vec::new(),
            parts,
            poses,
            pose_overrides: BTreeMap::new(),
            light_emitter: None,
        }
    }

    #[test]
    fn test_valid_blueprint_and_mirror_expansion() {
        let bp = sample_blueprint();
        validate_blueprint(&bp).expect("sample blueprint should validate");
        let expanded = expand_bones(&bp).unwrap();
        assert_eq!(expanded.len(), 3);
        let right = expanded.iter().find(|b| b.id == "arm_r").unwrap();
        assert!((right.offset[0] + 0.25).abs() < 1e-6);
        assert_eq!(right.socket, Some(ModelSocket::MainHand));
        assert_eq!(right.armour_segment.as_deref(), Some("upper"));
    }

    #[test]
    fn test_cycle_detection_rejects_invalid_hierarchy() {
        let mut bp = sample_blueprint();
        bp.bones[0].parent = Some("arm_l".to_string());
        let err = validate_blueprint(&bp).unwrap_err();
        assert!(err.contains("cycle") || err.contains("root"));
    }

    #[test]
    fn test_unknown_parent_material_and_missing_pose_rejected() {
        let mut bp = sample_blueprint();
        bp.bones[1].parent = Some("ghost_bone".to_string());
        assert!(validate_blueprint(&bp)
            .unwrap_err()
            .contains("unknown parent"));

        let mut bp2 = sample_blueprint();
        bp2.parts[0].material = "missing_mat".to_string();
        assert!(validate_blueprint(&bp2)
            .unwrap_err()
            .contains("unknown material"));

        let mut bp3 = sample_blueprint();
        bp3.poses.remove("attack");
        assert!(validate_blueprint(&bp3)
            .unwrap_err()
            .contains("missing required pose"));
    }

    #[test]
    fn test_non_positive_dimension_rejected() {
        let mut bp = sample_blueprint();
        bp.parts[0].shape = ModelPartShape::Ellipsoid {
            radii: [0.2, 0.0, 0.2],
            segments: 6,
        };
        assert!(validate_blueprint(&bp).unwrap_err().contains("radii[1]"));
    }

    #[test]
    fn test_armour_shape_validation() {
        let mut shape = ArmourShapeBlueprint {
            id: "test_cuirass".to_string(),
            zone: Some(HitZone::Torso),
            accessory: None,
            armour_class: ArmourClass::Plate,
            silhouettes: vec!["beveled_plate".to_string()],
            inflate_scale: 1.0,
            parts: vec![ArmourShapePart {
                attach: ArmourAttach::Primary,
                armour_segment: None,
                material_role: "primary".to_string(),
                offset: [0.0, -0.4, 0.0],
                rot_deg: [0.0, 0.0, 0.0],
                mirror_x: false,
                mirror_on_right_bone: false,
                inflate_radial: true,
                shape: ModelPartShape::Frustum {
                    bottom: [0.85, 0.85],
                    top: [1.05, 1.05],
                    height: 0.7,
                    sides: 6,
                },
            }],
        };
        validate_armour_shape(&shape).expect("valid armour shape");

        shape.parts[0].material_role = "invalid_role".to_string();
        assert!(validate_armour_shape(&shape)
            .unwrap_err()
            .contains("material_role"));

        shape.parts[0].material_role = "primary".to_string();
        shape.parts[0].armour_segment = Some("middle".to_string());
        assert!(validate_armour_shape(&shape)
            .unwrap_err()
            .contains("armour_segment"));

        let legacy: ArmourShapeBlueprint = from_json_str(
            r#"{"id":"legacy","zone":"Torso","armour_class":"plate","parts":[{"material_role":"primary","kind":"frustum","bottom":[1.0,1.0],"top":[1.0,1.0],"height":1.0}]}"#,
        )
        .expect("deserialize legacy unsegmented shape");
        assert_eq!(legacy.parts[0].armour_segment, None);
        validate_armour_shape(&legacy).expect("legacy shape remains valid");
    }

    #[test]
    fn test_pure_rust_json_parser_and_derive_anatomy() {
        let bp = sample_blueprint();
        let (zones, sockets) = bp.derive_anatomy().unwrap();
        assert_eq!(zones, vec![HitZone::Hands]);
        assert!(sockets.contains(&EquipSocket::MainHand));
        assert!(sockets.contains(&EquipSocket::OffHand));
        assert!(sockets.contains(&EquipSocket::RingLeft));

        let json = r#"{
            "id": "test_tile",
            "name": "Test Tile",
            "footprint": [1, 1],
            "surface_class": "prop",
            "materials": {
                "core": { "rgb": [100, 220, 255], "emissive": 0.9, "pulse_hz": 1.5 }
            },
            "bones": [
                { "id": "root", "parent": null, "oscillate": { "axis": "y", "amp": 0.1, "hz": 1.0 } }
            ],
            "parts": [
                { "bone": "root", "material": "core", "kind": "cone", "base": [0.4, 0.4], "height": 1.0, "sides": 6 }
            ],
            "light_emitter": { "radius": 6.0, "rgb": [100, 220, 255], "offset": [0.0, 1.0, 0.0] }
        }"#;
        let tile: TileModelBlueprint = from_json_str(json).expect("parse tile json");
        assert_eq!(tile.bones[0].armour_segment, None);
        validate_tile_model(&tile).expect("validate tile json");
    }

    #[test]
    fn test_joint_limits_and_ik_chain_contract() {
        assert!(validate_joint(
            "hinge",
            &JointSpec::Hinge {
                axis: [0.0, 0.0, 0.0],
                min_deg: -10.0,
                max_deg: 10.0,
            }
        )
        .unwrap_err()
        .contains("non-zero"));
        assert!(validate_joint(
            "hinge",
            &JointSpec::Hinge {
                axis: [1.0, 0.0, 0.0],
                min_deg: 10.0,
                max_deg: -10.0,
            }
        )
        .is_err());
        assert!(validate_joint(
            "ball",
            &JointSpec::Ball {
                swing_x: [1.0, f32::NAN],
                swing_z: [-1.0, 1.0],
                twist_y: [-1.0, 1.0],
            }
        )
        .is_err());

        let mut bp = sample_blueprint();
        bp.bones[0].joint = JointSpec::Ball {
            swing_x: [-90.0, 90.0],
            swing_z: [-90.0, 90.0],
            twist_y: [-90.0, 90.0],
        };
        bp.bones[1].joint = JointSpec::Hinge {
            axis: [1.0, 0.0, 0.0],
            min_deg: -135.0,
            max_deg: 0.0,
        };
        let mut tip = bp.bones[1].clone();
        tip.id = "hand_tip".to_string();
        tip.parent = Some("arm_l".to_string());
        tip.mirror_x = false;
        tip.joint = JointSpec::Fixed;
        tip.socket = None;
        bp.bones.push(tip);
        bp.ik_chains.push(IkChainDef {
            id: "test_arm".to_string(),
            role: "arm".to_string(),
            side: Some("left".to_string()),
            root: "root".to_string(),
            mid: "arm_l".to_string(),
            tip: "hand_tip".to_string(),
            pole_hint: [0.0, 0.0, 1.0],
            phase: 0.0,
            stride_scale: 1.0,
            lift_scale: 1.0,
            socket_role: Some("MainHand".to_string()),
            align_tip_to_ground: false,
        });
        validate_blueprint(&bp).expect("valid IK chain");
        bp.ik_chains[0].pole_hint = [0.0, 0.0, 0.0];
        assert!(validate_blueprint(&bp).unwrap_err().contains("pole_hint"));
        bp.ik_chains[0].pole_hint = [0.0, 0.0, 1.0];
        bp.bones.last_mut().unwrap().parent = Some("root".to_string());
        assert!(validate_blueprint(&bp)
            .unwrap_err()
            .contains("direct root-mid-tip"));
    }

    #[test]
    fn test_ik_tip_ground_alignment_defaults_by_role() {
        let arm: IkChainDef = from_json_str(
            r#"{"id":"arm","role":"arm","root":"r","mid":"m","tip":"t","pole_hint":[0.0,1.0,0.0]}"#,
        )
        .expect("deserialize arm chain");
        let leg: IkChainDef = from_json_str(
            r#"{"id":"leg","role":"leg","root":"r","mid":"m","tip":"t","pole_hint":[0.0,1.0,0.0]}"#,
        )
        .expect("deserialize leg chain");
        let explicit_leg: IkChainDef = from_json_str(
            r#"{"id":"leg","role":"leg","root":"r","mid":"m","tip":"t","pole_hint":[0.0,1.0,0.0],"align_tip_to_ground":false}"#,
        )
        .expect("deserialize explicit leg chain");

        assert!(!arm.align_tip_to_ground);
        assert!(leg.align_tip_to_ground);
        assert!(!explicit_leg.align_tip_to_ground);
    }

    #[test]
    fn test_invalid_bone_armour_segment_rejected() {
        let mut bp = sample_blueprint();
        bp.bones[1].armour_segment = Some("middle".to_string());
        assert!(validate_blueprint(&bp)
            .unwrap_err()
            .contains("armour_segment"));
    }

    #[test]
    fn test_all_creature_and_item_json_blueprints_validate() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../data");
        let mut model_paths: Vec<_> = std::fs::read_dir(data_dir.join("models"))
            .expect("models directory")
            .map(|entry| entry.expect("model directory entry").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            .collect();
        model_paths.sort();
        assert!(!model_paths.is_empty());
        for path in model_paths {
            let text = std::fs::read_to_string(&path).expect("read model blueprint");
            let bp: ModelBlueprint =
                from_json_str(&text).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
            validate_blueprint(&bp).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
            let (zones, sockets) = bp.derive_anatomy().expect("derive model anatomy");
            assert!(zones.len() <= HitZone::ALL.len(), "{} zones", bp.id);
            assert!(sockets.len() <= EquipSocket::ALL.len(), "{} sockets", bp.id);
            assert!(!bp.ik_chains.is_empty(), "{} IK chains", bp.id);
            if bp.id == "human" {
                assert_eq!(zones.len(), 5);
                let accessory_sockets = sockets
                    .iter()
                    .filter(|socket| {
                        matches!(
                            socket,
                            EquipSocket::Cloak
                                | EquipSocket::Neck
                                | EquipSocket::Belt
                                | EquipSocket::RingLeft
                                | EquipSocket::RingRight
                                | EquipSocket::Focus
                        )
                    })
                    .count();
                assert_eq!(accessory_sockets, 6);
            }
        }

        let mut item_paths: Vec<_> = std::fs::read_dir(data_dir.join("item_models"))
            .expect("item models directory")
            .map(|entry| entry.expect("item model directory entry").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            .collect();
        item_paths.sort();
        assert!(!item_paths.is_empty());
        for path in item_paths {
            let text = std::fs::read_to_string(&path).expect("read item blueprint");
            let bp: ItemModelBlueprint =
                from_json_str(&text).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
            validate_item_model(&bp).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        }
    }

    #[test]
    fn test_item_grip_anchors_must_be_finite() {
        let mut bp: ItemModelBlueprint = from_json_str(
            r#"{
                "id":"anchor_test","name":"Anchor Test","materials":{"primary":{"rgb":[1,2,3]}},
                "parts":[{"material_role":"primary","kind":"ellipsoid","radii":[1,1,1]}]
            }"#,
        )
        .expect("parse item");
        bp.grip_anchor = [0.0, f32::INFINITY, 0.0];
        assert!(validate_item_model(&bp)
            .unwrap_err()
            .contains("grip_anchor"));
        bp.grip_anchor = [0.0, 0.0, 0.0];
        bp.offhand_grip_anchor = Some([0.0, f32::NAN, 0.0]);
        assert!(validate_item_model(&bp)
            .unwrap_err()
            .contains("offhand_grip_anchor"));
    }

    #[test]
    fn test_item_tip_anchor_and_mount_socket_validation() {
        let mut bp: ItemModelBlueprint = from_json_str(
            r#"{
                "id":"tip_test","name":"Tip Test","materials":{"primary":{"rgb":[1,2,3]}},
                "grip_anchor":[0,-0.2,0],"tip_anchor":[0,0.6,0],"mount_socket":"OffHand",
                "secondary_grip_anchor":[0,-0.4,0],
                "parts":[{"material_role":"primary","kind":"ellipsoid","radii":[1,1,1]}]
            }"#,
        )
        .expect("parse item");
        assert_eq!(bp.mount_socket, Some(ModelSocket::OffHand));
        assert_eq!(bp.offhand_grip_anchor, Some([0.0, -0.4, 0.0]));
        validate_item_model(&bp).expect("valid tip/mount");
        bp.tip_anchor = Some([0.0, f32::NAN, 0.0]);
        assert!(validate_item_model(&bp).unwrap_err().contains("tip_anchor"));
        bp.tip_anchor = Some([0.0, -0.2, 0.0]);
        assert!(validate_item_model(&bp).unwrap_err().contains("distinct"));
        bp.tip_anchor = Some([0.0, 0.6, 0.0]);
        bp.mount_socket = Some(ModelSocket::Cloak);
        assert!(validate_item_model(&bp)
            .unwrap_err()
            .contains("mount_socket"));
        bp.mount_socket = Some(ModelSocket::OffHand);
        bp.offhand_grip_anchor = None;
        assert!(validate_item_model(&bp)
            .unwrap_err()
            .contains("mount_socket"));
    }
}
