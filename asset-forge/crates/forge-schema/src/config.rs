use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Master data-driven configuration loaded from `recipes/config/forge.toml` (plus `materials.toml`)
/// or constructed directly by game logic. Eliminates hardcoded magic constants across geometry,
/// textures, AO, skinning, physics, and animation.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct ForgeConfig {
    pub geometry: GeometryConfig,
    pub ao: AoConfig,
    pub physics: PhysicsConfig,
    pub anim: AnimConfig,
    pub shapes: BTreeMap<String, Vec<[f32; 2]>>,
    pub textures: BTreeMap<String, TextureDef>,
}

impl Default for ForgeConfig {
    fn default() -> Self {
        Self {
            geometry: GeometryConfig::default(),
            ao: AoConfig::default(),
            physics: PhysicsConfig::default(),
            anim: AnimConfig::default(),
            shapes: default_shapes(),
            textures: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TexturePattern {
    Noise,
    Mottled,
    Weave,
    Cells,
    Links,
    Streaks,
    Bands,
    Scales,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TextureDef {
    pub base_rgb: [u8; 3],
    #[serde(default = "default_grain_amp")]
    pub grain_amp: f32,
    #[serde(default = "default_roughness")]
    pub default_roughness: f32,
    #[serde(default)]
    pub default_metallic: f32,
    #[serde(default = "default_tex_pattern")]
    pub pattern: TexturePattern,
    #[serde(default = "default_pattern_scale")]
    pub pattern_scale: [u32; 2],
    #[serde(default = "default_pattern_blend")]
    pub pattern_blend: f32,
    #[serde(default = "default_tex_size")]
    pub size: u32,
}

fn default_grain_amp() -> f32 {
    0.08
}
fn default_roughness() -> f32 {
    0.75
}
fn default_tex_pattern() -> TexturePattern {
    TexturePattern::Noise
}
fn default_pattern_scale() -> [u32; 2] {
    [2, 2]
}
fn default_pattern_blend() -> f32 {
    0.55
}
fn default_tex_size() -> u32 {
    32
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct GeometryConfig {
    pub child_base_t_threshold: f32,
    pub child_parent_weight: f32,
    pub joint_blend_zone: f32,
    pub tuck_depth_ratio: f32,
    pub tuck_scale: f32,
    pub dome_mid_height_ratio: f32,
    pub dome_tip_height_ratio: f32,
    pub dome_mid_scale: f32,
    pub point_tip_ratio: f32,
    pub default_segment_density: f32,
    pub min_segment_mass: f32,
}

impl Default for GeometryConfig {
    fn default() -> Self {
        Self {
            child_base_t_threshold: 0.15,
            child_parent_weight: 0.35,
            joint_blend_zone: 0.25,
            tuck_depth_ratio: 0.25,
            tuck_scale: 0.65,
            dome_mid_height_ratio: 0.35,
            dome_tip_height_ratio: 0.60,
            dome_mid_scale: 0.55,
            point_tip_ratio: 0.85,
            default_segment_density: 0.02,
            min_segment_mass: 0.002,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct AoConfig {
    pub min_ao: f32,
    pub ground_base: f32,
    pub underside_darken: f32,
    pub junction_radius_sq: f32,
    pub junction_darken: f32,
}

impl Default for AoConfig {
    fn default() -> Self {
        Self {
            min_ao: 0.78,
            ground_base: 0.88,
            underside_darken: 0.06,
            junction_radius_sq: 0.025,
            junction_darken: 0.06,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct PhysicsConfig {
    pub gravity: f32,
    pub pendulum_bob_ratio: f32,
    pub max_walk_bob: f32,
    pub biped_lateral_shift: f32,
    pub multipod_lateral_shift: f32,
    pub zmp_max_pitch: f32,
    pub zmp_max_roll: f32,
    pub lunge_crouch_ratio: f32,
    pub max_lunge_crouch: f32,
    pub foot_mid_ratio: f32,
}

impl Default for PhysicsConfig {
    fn default() -> Self {
        Self {
            gravity: 9.81,
            pendulum_bob_ratio: 0.048,
            max_walk_bob: 0.055,
            biped_lateral_shift: 0.025,
            multipod_lateral_shift: 0.008,
            zmp_max_pitch: 0.18,
            zmp_max_roll: 0.14,
            lunge_crouch_ratio: 0.08,
            max_lunge_crouch: 0.06,
            foot_mid_ratio: 0.40,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipMode {
    Idle,
    Walk,
    Attack,
    Hit,
    Death,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct ClipDef {
    pub name: String,
    pub mode: ClipMode,
    pub frame_count: usize,
    pub fps: f32,
}

impl Default for ClipDef {
    fn default() -> Self {
        Self {
            name: "Idle".to_string(),
            mode: ClipMode::Idle,
            frame_count: 16,
            fps: 12.0,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct StrikeStyleParams {
    pub spine_twist_scale: f32,
    pub spine_pitch_scale: f32,
    pub arc_offset: [f32; 3],
    pub wrist_windup_euler: [f32; 3],
    pub wrist_snap_euler: [f32; 3],
    pub point_align_weight: f32,
    pub contact_back_scale: f32,
    pub jaw_open_rad: f32,
    pub jaw_bite_rad: f32,
}

impl Default for StrikeStyleParams {
    fn default() -> Self {
        Self {
            spine_twist_scale: 1.0,
            spine_pitch_scale: 1.0,
            arc_offset: [0.0, 0.0, 0.0],
            wrist_windup_euler: [0.0, 0.0, 0.0],
            wrist_snap_euler: [0.0, 0.0, 0.0],
            point_align_weight: 0.65,
            contact_back_scale: 0.72,
            jaw_open_rad: 0.55,
            jaw_bite_rad: -0.10,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct AnimConfig {
    pub clips: Vec<ClipDef>,
    pub idle_breath_bob: f32,
    pub idle_breath_pitch: f32,
    pub walk_forward_pitch: f32,
    pub walk_yaw_sway: f32,
    pub walk_roll_sway: f32,
    pub walk_swing_foot_pitch: f32,
    pub attack_windup_end: f32,
    pub attack_impact_end: f32,
    pub attack_windup_recoil: f32,
    pub attack_lunge_reach_scale: f32,
    pub attack_spine_twist_windup: f32,
    pub attack_spine_twist_follow: f32,
    pub attack_spine_pitch_windup: f32,
    pub attack_spine_pitch_follow: f32,
    pub attack_lead_step_scale: f32,
    pub attack_lead_lift_scale: f32,
    pub sensory_idle_sway: f32,
    pub sensory_walk_sway: f32,
    pub sensory_attack_counter_twist: f32,
    pub sensory_idle_pitch: f32,
    pub sensory_walk_pitch: f32,
    pub sensory_attack_pitch: f32,
    pub counterbalance_wavelength_yaw: f32,
    pub counterbalance_wavelength_pitch: f32,
    pub counterbalance_base_yaw: f32,
    pub counterbalance_base_pitch: f32,
    pub counterbalance_idle_scale: f32,
    pub counterbalance_walk_scale: f32,
    pub counterbalance_attack_scale: f32,
    pub undulation_idle_amp_scale: f32,
    pub undulation_idle_head_lift: f32,
    pub undulation_anchor_split: f32,
    pub undulation_coil_amp_scale: f32,
    pub undulation_strike_elev: f32,
    pub ik_min_reach_margin: f32,
    pub ik_max_reach_ratio: f32,
    pub hit_recoil_pitch: f32,
    pub hit_recoil_z: f32,
    pub death_collapse_pitch: f32,
    pub death_drop_ratio: f32,
    pub strike_styles: BTreeMap<String, StrikeStyleParams>,
}

impl Default for AnimConfig {
    fn default() -> Self {
        let mut strike_styles = BTreeMap::new();
        strike_styles.insert(
            "slash".to_string(),
            StrikeStyleParams {
                spine_twist_scale: 1.0,
                spine_pitch_scale: 1.0,
                arc_offset: [-0.10, 0.14, 0.18],
                wrist_windup_euler: [-0.48, 0.18, -0.22],
                wrist_snap_euler: [1.15, 0.45, 0.40],
                contact_back_scale: 0.62,
                ..Default::default()
            },
        );
        strike_styles.insert(
            "smash".to_string(),
            StrikeStyleParams {
                spine_twist_scale: 0.75,
                spine_pitch_scale: 1.40,
                arc_offset: [0.0, 0.22, 0.10],
                contact_back_scale: 0.72,
                ..Default::default()
            },
        );
        strike_styles.insert(
            "thrust".to_string(),
            StrikeStyleParams {
                spine_twist_scale: 0.55,
                spine_pitch_scale: 1.0,
                arc_offset: [0.0, 0.0, 0.0],
                point_align_weight: 0.65,
                contact_back_scale: 1.0,
                ..Default::default()
            },
        );
        strike_styles.insert(
            "bite".to_string(),
            StrikeStyleParams {
                spine_twist_scale: 0.0,
                spine_pitch_scale: 0.85,
                arc_offset: [0.0, 0.0, 0.0],
                contact_back_scale: 0.50,
                jaw_open_rad: 0.55,
                jaw_bite_rad: -0.10,
                ..Default::default()
            },
        );

        Self {
            clips: vec![
                ClipDef {
                    name: "Idle".to_string(),
                    mode: ClipMode::Idle,
                    frame_count: 16,
                    fps: 12.0,
                },
                ClipDef {
                    name: "Walk".to_string(),
                    mode: ClipMode::Walk,
                    frame_count: 12,
                    fps: 12.0,
                },
                ClipDef {
                    name: "Attack".to_string(),
                    mode: ClipMode::Attack,
                    frame_count: 12,
                    fps: 12.0,
                },
                ClipDef {
                    name: "Hit".to_string(),
                    mode: ClipMode::Hit,
                    frame_count: 8,
                    fps: 12.0,
                },
                ClipDef {
                    name: "Death".to_string(),
                    mode: ClipMode::Death,
                    frame_count: 10,
                    fps: 12.0,
                },
            ],
            idle_breath_bob: 0.010,
            idle_breath_pitch: 0.022,
            walk_forward_pitch: 0.02,
            walk_yaw_sway: 0.085,
            walk_roll_sway: 0.025,
            walk_swing_foot_pitch: 0.28,
            attack_windup_end: 0.36,
            attack_impact_end: 0.54,
            attack_windup_recoil: -0.45,
            attack_lunge_reach_scale: 0.65,
            attack_spine_twist_windup: -0.32,
            attack_spine_twist_follow: 0.36,
            attack_spine_pitch_windup: -0.10,
            attack_spine_pitch_follow: 0.18,
            attack_lead_step_scale: 1.15,
            attack_lead_lift_scale: 0.45,
            sensory_idle_sway: 0.035,
            sensory_walk_sway: 0.04,
            sensory_attack_counter_twist: 0.55,
            sensory_idle_pitch: 0.025,
            sensory_walk_pitch: 0.03,
            sensory_attack_pitch: 0.06,
            counterbalance_wavelength_yaw: 0.85,
            counterbalance_wavelength_pitch: 0.60,
            counterbalance_base_yaw: 0.18,
            counterbalance_base_pitch: 0.05,
            counterbalance_idle_scale: 0.45,
            counterbalance_walk_scale: 1.0,
            counterbalance_attack_scale: 1.35,
            undulation_idle_amp_scale: 0.72,
            undulation_idle_head_lift: 0.22,
            undulation_anchor_split: 0.48,
            undulation_coil_amp_scale: 1.65,
            undulation_strike_elev: 0.28,
            ik_min_reach_margin: 0.01,
            ik_max_reach_ratio: 0.995,
            hit_recoil_pitch: -0.32,
            hit_recoil_z: -0.10,
            death_collapse_pitch: -1.42,
            death_drop_ratio: 0.85,
            strike_styles,
        }
    }
}

pub fn default_shapes() -> BTreeMap<String, Vec<[f32; 2]>> {
    let mut m = BTreeMap::new();
    m.insert(
        "oct".to_string(),
        vec![
            [1.0, 0.0],
            [0.7071, -0.7071],
            [0.0, -1.0],
            [-0.7071, -0.7071],
            [-1.0, 0.0],
            [-0.7071, 0.7071],
            [0.0, 1.0],
            [0.7071, 0.7071],
        ],
    );
    m.insert(
        "oval".to_string(),
        vec![
            [1.0, 0.0],
            [0.76, -0.76],
            [0.0, -1.0],
            [-0.76, -0.76],
            [-1.0, 0.0],
            [-0.76, 0.76],
            [0.0, 1.0],
            [0.76, 0.76],
        ],
    );
    m.insert(
        "diamond".to_string(),
        vec![
            [1.0, 0.0],
            [0.5, -0.5],
            [0.0, -1.0],
            [-0.5, -0.5],
            [-1.0, 0.0],
            [-0.5, 0.5],
            [0.0, 1.0],
            [0.5, 0.5],
        ],
    );
    m.insert(
        "trapezoid".to_string(),
        vec![
            [0.85, 0.0],
            [0.65, -0.9],
            [0.0, -1.0],
            [-0.65, -0.9],
            [-0.85, 0.0],
            [-1.0, 0.8],
            [0.0, 1.0],
            [1.0, 0.8],
        ],
    );
    m.insert(
        "shield".to_string(),
        vec![
            [1.0, 0.25],
            [0.65, -0.55],
            [0.0, -1.0],
            [-0.65, -0.55],
            [-1.0, 0.25],
            [-0.85, 0.85],
            [0.0, 0.95],
            [0.85, 0.85],
        ],
    );
    m.insert(
        "d_shape".to_string(),
        vec![
            [1.0, 0.0],
            [0.85, -0.8],
            [0.0, -0.8],
            [-0.85, -0.8],
            [-1.0, 0.0],
            [-0.75, 0.75],
            [0.0, 1.0],
            [0.75, 0.75],
        ],
    );
    m
}
