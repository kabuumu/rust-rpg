use crate::config::{AnimConfig, AoConfig, GeometryConfig, PhysicsConfig, TexturePattern};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CreatureSpec {
    pub name: String,
    #[serde(default)]
    pub root: RootSpec,
    #[serde(default)]
    pub materials: BTreeMap<String, MaterialSpec>,
    #[serde(default)]
    pub chains: Vec<ChainSpec>,
    #[serde(default)]
    pub geometry: Option<GeometryConfig>,
    #[serde(default)]
    pub ao: Option<AoConfig>,
    #[serde(default)]
    pub physics: Option<PhysicsConfig>,
    #[serde(default)]
    pub anim: Option<AnimConfig>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RootSpec {
    #[serde(default)]
    pub position: [f32; 3],
}

impl Default for RootSpec {
    fn default() -> Self {
        Self {
            position: [0.0, 0.0, 0.0],
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct MaterialSpec {
    pub texture: Option<String>,
    pub base_rgb: Option<[u8; 3]>,
    pub grain_amp: Option<f32>,
    pub pattern: Option<TexturePattern>,
    pub pattern_scale: Option<[u32; 2]>,
    pub pattern_blend: Option<f32>,
    pub size: Option<u32>,
    pub base_color: Option<[f32; 4]>,
    pub roughness: Option<f32>,
    pub metallic: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MeshLayer {
    #[default]
    Base,
    Armour,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContactKind {
    Edge,
    Point,
    Blunt,
    Jaws,
    Claws,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ContactSpec {
    pub kind: ContactKind,
    #[serde(default)]
    pub local_point: [f32; 3],
    #[serde(default = "default_axis_y")]
    pub local_axis: [f32; 3],
    #[serde(default = "default_axis_x")]
    pub strike_normal: [f32; 3],
}

fn default_axis_y() -> [f32; 3] {
    [0.0, 1.0, 0.0]
}
fn default_axis_x() -> [f32; 3] {
    [1.0, 0.0, 0.0]
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LocomotionRole {
    #[serde(default = "default_stride")]
    pub stride_length: f32,
    #[serde(default = "default_lift")]
    pub lift_height: f32,
    #[serde(default)]
    pub phase: f32,
    #[serde(default = "default_duty")]
    pub duty_factor: f32,
    #[serde(default = "default_pole_front")]
    pub pole_hint: [f32; 3],
    #[serde(default = "default_true")]
    pub foot_align_ground: bool,
    #[serde(default)]
    pub idle_stance_offset: [f32; 3],
}

fn default_stride() -> f32 {
    0.45
}
fn default_lift() -> f32 {
    0.14
}
fn default_duty() -> f32 {
    0.6
}
fn default_pole_front() -> [f32; 3] {
    [0.0, 0.0, 1.0]
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ManipulationRole {
    pub socket_id: Option<String>,
    #[serde(default)]
    pub guard_offset: [f32; 3],
    #[serde(default = "default_pole_back")]
    pub pole_hint: [f32; 3],
    #[serde(default)]
    pub swing_phase: f32,
    #[serde(default = "default_swing_amp")]
    pub swing_amplitude: f32,
}

fn default_swing_amp() -> f32 {
    0.18
}

fn default_pole_back() -> [f32; 3] {
    [0.0, 0.0, -1.0]
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CombatStrikeRole {
    #[serde(default = "default_strike_style")]
    pub style: String,
    #[serde(default)]
    pub windup_offset: [f32; 3],
    #[serde(default)]
    pub impact_offset: [f32; 3],
    #[serde(default = "default_pole_back")]
    pub pole_hint: [f32; 3],
    #[serde(default)]
    pub contact_kind: Option<ContactKind>,
    #[serde(default)]
    pub contact_offset: [f32; 3],
    #[serde(default = "default_axis_y")]
    pub contact_axis: [f32; 3],
    #[serde(default)]
    pub target_point: Option<[f32; 3]>,
    #[serde(default = "default_reach_ext")]
    pub reach_extension: f32,
}

fn default_strike_style() -> String {
    "slash".to_string()
}

fn default_reach_ext() -> f32 {
    0.25
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct UndulationRole {
    #[serde(default = "default_wavelength")]
    pub wavelength: f32,
    #[serde(default = "default_amp_rad")]
    pub amplitude_rad: f32,
    #[serde(default = "default_head_stab")]
    pub head_stabilize: f32,
    #[serde(default = "default_true")]
    pub ground_hug: bool,
    #[serde(default = "default_one")]
    pub strike_coil_gain: f32,
}

fn default_wavelength() -> f32 {
    1.25
}
fn default_amp_rad() -> f32 {
    0.38
}
fn default_head_stab() -> f32 {
    0.85
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SensoryRole {
    #[serde(default = "default_one")]
    pub bob_gain: f32,
    #[serde(default = "default_one")]
    pub forward_look_gain: f32,
}

fn default_one() -> f32 {
    1.0
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CounterbalanceRole {
    #[serde(default = "default_one")]
    pub sway_gain: f32,
    #[serde(default)]
    pub lag_phase: f32,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct ChainRoles {
    pub locomotion: Option<LocomotionRole>,
    pub manipulation: Option<ManipulationRole>,
    pub combat_strike: Option<CombatStrikeRole>,
    pub sensory: Option<SensoryRole>,
    pub counterbalance: Option<CounterbalanceRole>,
    pub undulation: Option<UndulationRole>,
    #[serde(default)]
    pub disable_combat_strike: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ChainSpec {
    pub id: String,
    pub parent: Option<String>,
    pub attach_segment: Option<usize>,
    pub attach_t: Option<f32>,
    pub attach_offset: Option<[f32; 3]>,
    pub base_rotation: Option<[f32; 3]>,
    pub up_axis: Option<[f32; 3]>,
    pub ground_contact: Option<bool>,
    pub mirror_from: Option<String>,
    pub enabled: Option<bool>,
    pub layer: Option<MeshLayer>,
    pub segments: Option<Vec<SegmentSpec>>,
    pub loft: Option<LoftSpec>,
    pub armour_loft: Option<LoftSpec>,
    pub loft_material_override: Option<String>,
    pub ring_overrides: Option<Vec<RingOverride>>,
    pub attachments: Option<Vec<AttachmentSpec>>,
    pub extra_attachments: Option<Vec<AttachmentSpec>>,
    pub sockets: Option<Vec<SocketSpec>>,
    pub roles: Option<ChainRoles>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SegmentSpec {
    pub length: f32,
    #[serde(default)]
    pub bend: [f32; 3],
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LoftSpec {
    pub material_id: String,
    #[serde(default)]
    pub layer_tag: Option<String>,
    #[serde(default)]
    pub hard_edges: bool,
    #[serde(default = "default_cap")]
    pub start_cap: CapStyle,
    #[serde(default = "default_cap")]
    pub end_cap: CapStyle,
    pub rings: Vec<RingSpec>,
}

fn default_cap() -> CapStyle {
    CapStyle::Flat
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RingSpec {
    #[serde(default)]
    pub segment: usize,
    #[serde(default)]
    pub t: f32,
    pub width: f32,
    pub depth: f32,
    #[serde(default = "default_ring_shape")]
    pub shape: String,
    #[serde(default)]
    pub custom_points: Option<Vec<[f32; 2]>>,
    #[serde(default)]
    pub offset: [f32; 2],
    pub material_id: Option<String>,
    #[serde(default)]
    pub layer_tag: Option<String>,
}

fn default_ring_shape() -> String {
    "oct".to_string()
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RingOverride {
    pub index: usize,
    pub width: Option<f32>,
    pub depth: Option<f32>,
    pub shape: Option<String>,
    pub offset: Option<[f32; 2]>,
    pub material_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CapStyle {
    Tuck,
    Flat,
    Dome,
    Point,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AttachmentSpec {
    ProfileExtrude {
        #[serde(default)]
        attach_segment: usize,
        #[serde(default)]
        attach_t: f32,
        #[serde(default)]
        offset: [f32; 3],
        #[serde(default)]
        rotation: [f32; 3],
        material_id: String,
        #[serde(default)]
        layer: MeshLayer,
        #[serde(default)]
        layer_tag: Option<String>,
        #[serde(default)]
        mirrored_x: bool,
        points: Vec<[f32; 2]>,
        thickness: f32,
        #[serde(default)]
        bevel: f32,
    },
    Lathe {
        #[serde(default)]
        attach_segment: usize,
        #[serde(default)]
        attach_t: f32,
        #[serde(default)]
        offset: [f32; 3],
        #[serde(default)]
        rotation: [f32; 3],
        material_id: String,
        #[serde(default)]
        layer: MeshLayer,
        #[serde(default)]
        layer_tag: Option<String>,
        #[serde(default)]
        mirrored_x: bool,
        profile: Vec<[f32; 2]>,
        #[serde(default = "default_lathe_segments")]
        segments: u32,
        #[serde(default)]
        hard_edges: bool,
        #[serde(default = "default_true")]
        closed: bool,
    },
}

fn default_lathe_segments() -> u32 {
    8
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SocketSpec {
    pub id: String,
    #[serde(default)]
    pub attach_segment: usize,
    #[serde(default)]
    pub attach_t: f32,
    #[serde(default)]
    pub offset: [f32; 3],
    #[serde(default)]
    pub rotation: [f32; 3],
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ItemSpec {
    pub name: String,
    #[serde(default)]
    pub materials: BTreeMap<String, MaterialSpec>,
    #[serde(default)]
    pub parts: Vec<AttachmentSpec>,
    #[serde(default)]
    pub sockets: Vec<SocketSpec>,
    #[serde(default)]
    pub contact: Option<ContactSpec>,
}

#[derive(Debug, Clone)]
pub struct ResolvedCreature {
    pub name: String,
    pub root: RootSpec,
    pub materials: BTreeMap<String, MaterialSpec>,
    pub chains: Vec<ResolvedChain>,
    pub geometry: Option<GeometryConfig>,
    pub ao: Option<AoConfig>,
    pub physics: Option<PhysicsConfig>,
    pub anim: Option<AnimConfig>,
}

#[derive(Debug, Clone)]
pub struct ResolvedChain {
    pub id: String,
    pub parent: String,
    pub attach_segment: usize,
    pub attach_t: f32,
    pub attach_offset: [f32; 3],
    pub base_rotation: [f32; 3],
    pub up_axis: [f32; 3],
    pub ground_contact: bool,
    pub layer: MeshLayer,
    pub segments: Vec<SegmentSpec>,
    pub loft: Option<LoftSpec>,
    pub armour_loft: Option<LoftSpec>,
    pub attachments: Vec<AttachmentSpec>,
    pub sockets: Vec<SocketSpec>,
    pub roles: ChainRoles,
}
