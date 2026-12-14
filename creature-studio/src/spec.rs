use serde::{Deserialize, Serialize};

fn default_scale() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

fn default_flexibility() -> f32 {
    0.5
}

fn default_brow_scale() -> f32 {
    1.0
}

fn default_taper() -> f32 {
    0.6
}

fn default_chord_scale() -> f32 {
    0.85
}

fn default_color_role_accent() -> String {
    "accent".to_string()
}

fn default_socket_depth() -> f32 {
    0.018
}

fn default_socket_radius_scale() -> f32 {
    1.55
}

/// Top-level composable creature specification.
/// Zero species, stance, or limb-type enums: all anatomy emerges from spine, head, and limb chains.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreatureSpec {
    pub id: String,
    pub name: String,
    #[serde(default = "default_scale")]
    pub scale: f32,
    pub spine: Vec<SpineNodeSpec>,
    pub head: HeadSpec,
    #[serde(default)]
    pub limb_chains: Vec<LimbChainSpec>,
    pub default_attack_id: String,
    pub palette: PaletteSpec,
}

/// One node in the ordered spine chain (rear-to-front or root-outward).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpineNodeSpec {
    /// Distance from this node to the next node along the spine.
    pub length: f32,
    /// Segment angle in the sagittal plane (0 = horizontal forward, 90 = straight up, -15 = down).
    pub pitch_deg: f32,
    /// Half-width of the body cross-section at this node.
    pub radius_x: f32,
    /// Half-height/depth of the body cross-section at this node.
    pub radius_y: f32,
    /// When true, the compiler rests this node on y = radius_y and the animator drives lateral slither.
    #[serde(default)]
    pub ground_contact: bool,
    /// Controls breathing, sway, twist, and slither bend weight (0.0..=1.0).
    #[serde(default = "default_flexibility")]
    pub flexibility: f32,
    /// Optional smooth-min blend radius with its parent spine node.
    #[serde(default)]
    pub blend_k: Option<f32>,
    /// Optional material color role ("primary" | "secondary" | "accent").
    #[serde(default)]
    pub color_role: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeadSpec {
    /// Spine node index the head attaches to (defaults to last spine node).
    #[serde(default)]
    pub attach_spine_index: Option<usize>,
    pub cranium: CraniumSpec,
    pub snout: SnoutSpec,
    pub eyes: EyeSpec,
    #[serde(default)]
    pub attachments: Vec<FeatureAttachmentSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CraniumSpec {
    pub width: f32,
    pub height: f32,
    pub depth: f32,
    #[serde(default)]
    pub pitch_deg: f32,
    #[serde(default = "default_brow_scale")]
    pub brow_scale: f32,
    #[serde(default)]
    pub jaw_width: Option<f32>,
    #[serde(default)]
    pub jaw_height: Option<f32>,
    #[serde(default)]
    pub jaw_depth: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnoutSpec {
    #[serde(default)]
    pub enabled: bool,
    pub length: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default = "default_taper")]
    pub taper: f32,
    #[serde(default)]
    pub pitch_deg: f32,
    #[serde(default)]
    pub hinged_jaw: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EyeSpec {
    pub offset_x: f32,
    pub offset_y: f32,
    pub offset_z: f32,
    pub radius: f32,
    #[serde(default = "default_socket_depth")]
    pub socket_depth: f32,
    #[serde(default = "default_socket_radius_scale")]
    pub socket_radius_scale: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentShape {
    Cone,
    Ellipsoid,
    Fin,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeatureAttachmentSpec {
    pub shape: AttachmentShape,
    pub pos: [f32; 3],
    #[serde(default)]
    pub rot_deg: [f32; 3],
    pub length: f32,
    pub base_radius: f32,
    pub tip_radius: f32,
    #[serde(default)]
    pub curve_deg: f32,
    #[serde(default = "default_true")]
    pub mirrored: bool,
}

/// The ONLY 3 limb roles in the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimbRole {
    Locomotion,
    Manipulation,
    Wing,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LimbChainSpec {
    pub spine_index: usize,
    #[serde(default = "default_true")]
    pub mirrored: bool,
    pub role: LimbRole,
    pub attach_offset: [f32; 3],
    #[serde(default)]
    pub splay_deg: f32,
    pub segments: Vec<LimbSegmentSpec>,
    pub end_effector: EndEffectorSpec,
    #[serde(default)]
    pub membrane: Option<MembraneSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LimbSegmentSpec {
    pub length: f32,
    pub radius_start: f32,
    pub radius_end: f32,
    #[serde(default)]
    pub radius_x_start: Option<f32>,
    #[serde(default)]
    pub radius_y_start: Option<f32>,
    #[serde(default)]
    pub radius_x_end: Option<f32>,
    #[serde(default)]
    pub radius_y_end: Option<f32>,
    #[serde(default)]
    pub blend_k: Option<f32>,
    #[serde(default)]
    pub color_role: Option<String>,
    pub rest_pitch_deg: f32,
    pub bend_dir: [f32; 3],
    pub min_deg: f32,
    pub max_deg: f32,
}

impl LimbSegmentSpec {
    pub fn eff_rx_start(&self) -> f32 {
        self.radius_x_start.unwrap_or(self.radius_start)
    }
    pub fn eff_ry_start(&self) -> f32 {
        self.radius_y_start.unwrap_or(self.radius_start)
    }
    pub fn eff_rx_end(&self) -> f32 {
        self.radius_x_end.unwrap_or(self.radius_end)
    }
    pub fn eff_ry_end(&self) -> f32 {
        self.radius_y_end.unwrap_or(self.radius_end)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndEffectorSpec {
    pub length: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub radius_x: Option<f32>,
    #[serde(default)]
    pub radius_y: Option<f32>,
    #[serde(default)]
    pub color_role: Option<String>,
    #[serde(default)]
    pub align_to_ground: bool,
    #[serde(default)]
    pub socket_pair: Option<[String; 2]>,
}

impl EndEffectorSpec {
    pub fn eff_rx(&self) -> f32 {
        self.radius_x.unwrap_or(self.width * 0.5)
    }
    pub fn eff_ry(&self) -> f32 {
        self.radius_y.unwrap_or(self.height * 0.5)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MembraneSpec {
    #[serde(default = "default_chord_scale")]
    pub chord_scale: f32,
    #[serde(default = "default_color_role_accent")]
    pub color_role: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaletteSpec {
    pub primary: String,
    pub secondary: String,
    pub accent: String,
    pub eye: String,
}
