use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::grid::{Footprint, TileGrid, TileSurface};
use crate::items::{PowerSource, SkillKind};

fn default_true() -> bool {
    true
}

fn default_one_f32() -> f32 {
    1.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SpellShape {
    ShapedRift,
    Cone,
    Burst,
    SelfNova,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContainmentConfig {
    pub max_tier: u8,
    pub safe_tier_skill_thresholds: Vec<u32>,
    #[serde(default)]
    pub arcane_interference_skill_penalty: f32,
    #[serde(default)]
    pub distance_strain_start_tiles: u32,
    #[serde(default)]
    pub distance_strain_per_tile: f32,
    #[serde(default)]
    pub hand_force_strain_cost: u32,
    #[serde(default)]
    pub force_strain_skill_cost: u32,
    pub backlash_damage_per_excess_tier: i32,
    pub backlash_stamina_per_excess_tier: i32,
    #[serde(default = "default_true")]
    pub backlash_ignite_caster_feet: bool,
    #[serde(default)]
    pub backlash_hazard_id: Option<String>,
    #[serde(default)]
    pub backlash_hazard_duration_ticks: u64,
    #[serde(default)]
    pub backlash_hazard_intensity: u8,
    #[serde(default = "default_true")]
    pub interrupt_detonate_on_overchannel: bool,
    #[serde(default = "default_one_f32")]
    pub interrupt_detonation_self_mult: f32,
    #[serde(default = "default_one_f32")]
    pub rupture_detonation_self_mult: f32,
}

impl Default for ContainmentConfig {
    fn default() -> Self {
        Self {
            max_tier: 4,
            safe_tier_skill_thresholds: vec![1, 25, 50, 75],
            arcane_interference_skill_penalty: 20.0,
            distance_strain_start_tiles: 1,
            distance_strain_per_tile: 3.0,
            hand_force_strain_cost: 0,
            force_strain_skill_cost: 8,
            backlash_damage_per_excess_tier: 6,
            backlash_stamina_per_excess_tier: 8,
            backlash_ignite_caster_feet: true,
            backlash_hazard_id: Some("fire".to_string()),
            backlash_hazard_duration_ticks: 220,
            backlash_hazard_intensity: 1,
            interrupt_detonate_on_overchannel: true,
            interrupt_detonation_self_mult: 0.85,
            rupture_detonation_self_mult: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttenuationConfig {
    pub base_reach_tiles: u32,
    pub reach_skill_divisor: u32,
    pub max_reach_cap: u32,
    pub hand_origin_max_dist: u32,
    pub damage_drop_per_tile: f32,
    pub spread_drop_per_tile: f32,
    pub skill_attenuation_softening_divisor: f32,
    pub max_skill_attenuation_softening: f32,
    pub min_damage_mult: f32,
    pub min_spread_mult: f32,
    pub breakthrough_free_dist_base: u32,
    pub breakthrough_skill_per_tile: u32,
    pub breakthrough_tiles_per_tier: u32,
}

impl Default for AttenuationConfig {
    fn default() -> Self {
        Self {
            base_reach_tiles: 3,
            reach_skill_divisor: 10,
            max_reach_cap: 12,
            hand_origin_max_dist: 1,
            damage_drop_per_tile: 0.08,
            spread_drop_per_tile: 0.10,
            skill_attenuation_softening_divisor: 150.0,
            max_skill_attenuation_softening: 0.50,
            min_damage_mult: 0.45,
            min_spread_mult: 0.55,
            breakthrough_free_dist_base: 1,
            breakthrough_skill_per_tile: 25,
            breakthrough_tiles_per_tier: 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MagicXpConfig {
    pub xp_spell_hostile_hit: u32,
    pub xp_spell_hostile_kill_bonus: u32,
    pub xp_hazard_hostile_burn_tick: u32,
    pub xp_hazard_obstacle_destroyed: u32,
    pub xp_high_tier_cast_bonus: u32,
    pub xp_overchannel_survive_bonus: u32,
    #[serde(default = "default_xp_force_push")]
    pub xp_force_hostile_push: u32,
    #[serde(default = "default_xp_force_slam")]
    pub xp_force_slam_bonus: u32,
    #[serde(default = "default_xp_force_hazard")]
    pub xp_force_hazard_shove_bonus: u32,
    #[serde(default = "default_xp_force_flame")]
    pub xp_force_flame_wave_hit: u32,
    #[serde(default = "default_xp_force_smoke")]
    pub xp_force_smoke_cover_hostile: u32,
    #[serde(default = "default_xp_force_door")]
    pub xp_force_door_forced: u32,
}

fn default_xp_force_push() -> u32 {
    14
}
fn default_xp_force_slam() -> u32 {
    16
}
fn default_xp_force_hazard() -> u32 {
    18
}
fn default_xp_force_flame() -> u32 {
    16
}
fn default_xp_force_smoke() -> u32 {
    14
}
fn default_xp_force_door() -> u32 {
    16
}

impl Default for MagicXpConfig {
    fn default() -> Self {
        Self {
            xp_spell_hostile_hit: 16,
            xp_spell_hostile_kill_bonus: 20,
            xp_hazard_hostile_burn_tick: 6,
            xp_hazard_obstacle_destroyed: 22,
            xp_high_tier_cast_bonus: 18,
            xp_overchannel_survive_bonus: 14,
            xp_force_hostile_push: 14,
            xp_force_slam_bonus: 16,
            xp_force_hazard_shove_bonus: 18,
            xp_force_flame_wave_hit: 16,
            xp_force_smoke_cover_hostile: 14,
            xp_force_door_forced: 16,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KineticConfig {
    pub wall_slam_base_damage: i32,
    pub wall_slam_per_tier_damage: i32,
    pub wall_slam_stagger_ticks: u64,
    pub actor_collision_damage: i32,
    pub actor_collision_per_tier_damage: i32,
    pub actor_collision_stagger_ticks: u64,
    pub light_actor_push_bonus: i32,
    pub large_actor_push_penalty: i32,
    pub armour_weight_per_resist_g: u32,
    pub max_armour_push_resist: i32,
    pub brazier_flame_damage: i32,
    pub brazier_flame_damage_per_tier: i32,
    pub brazier_flame_duration_ticks: u64,
    pub brazier_flame_duration_per_tier_ticks: u64,
    pub swept_fire_hazard_id: String,
}

impl Default for KineticConfig {
    fn default() -> Self {
        Self {
            wall_slam_base_damage: 8,
            wall_slam_per_tier_damage: 4,
            wall_slam_stagger_ticks: 90,
            actor_collision_damage: 10,
            actor_collision_per_tier_damage: 3,
            actor_collision_stagger_ticks: 80,
            light_actor_push_bonus: 1,
            large_actor_push_penalty: 2,
            armour_weight_per_resist_g: 6000,
            max_armour_push_resist: 2,
            brazier_flame_damage: 12,
            brazier_flame_damage_per_tier: 4,
            brazier_flame_duration_ticks: 240,
            brazier_flame_duration_per_tier_ticks: 60,
            swept_fire_hazard_id: "fire".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MagicSchoolDef {
    pub id: String,
    pub name: String,
    pub power_source: PowerSource,
    pub skill: SkillKind,
    pub color_hex: String,
    pub glow_color_hex: String,
    #[serde(default)]
    pub channel_light_radius_base: f32,
    #[serde(default)]
    pub channel_light_radius_per_tier: f32,
    #[serde(default)]
    pub channel_noise_radius: u32,
    #[serde(default)]
    pub channel_noise_volume: u32,
    #[serde(default = "default_true")]
    pub backlash_ignite_feet: bool,
    #[serde(default)]
    pub backlash_stagger_ticks: u64,
    #[serde(default = "default_one_f32")]
    pub backlash_stamina_mult: f32,
    #[serde(default = "default_one_f32")]
    pub backlash_damage_mult: f32,
    #[serde(default)]
    pub detonation_is_kinetic: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpellTierDef {
    pub tier: u8,
    pub range: u32,
    pub radius: f32,
    #[serde(default)]
    pub cone_length: u32,
    pub base_damage: i32,
    #[serde(default)]
    pub skill_damage_scale: f32,
    #[serde(default)]
    pub hazard_duration_ticks: u64,
    #[serde(default)]
    pub hazard_intensity: u8,
    #[serde(default)]
    pub noise_radius: u32,
    #[serde(default)]
    pub noise_volume: u32,
    #[serde(default)]
    pub stagger_power: i32,
    #[serde(default)]
    pub push_tiles: u32,
    #[serde(default)]
    pub flame_sweep_range: u32,
    #[serde(default)]
    pub flame_sweep_width: u32,
    #[serde(default)]
    pub smoke_push_tiles: u32,
    #[serde(default)]
    pub door_smash_damage: i32,
    #[serde(default)]
    pub can_smash_locked_doors: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpellDef {
    pub id: String,
    pub name: String,
    pub short_label: String,
    #[serde(default)]
    pub radial_label: String,
    #[serde(default)]
    pub directional_label: String,
    #[serde(default)]
    pub description: String,
    pub school_id: String,
    pub shape: SpellShape,
    #[serde(default)]
    pub kinetic: bool,
    #[serde(default)]
    pub cone_half_angle_deg: f32,
    #[serde(default = "default_true")]
    pub requires_los: bool,
    pub open_ticks: u32,
    pub open_stamina: i32,
    pub feed_ticks: u32,
    pub feed_stamina: i32,
    pub release_ticks: u32,
    #[serde(default)]
    pub release_stamina: i32,
    pub cancel_ticks: u32,
    #[serde(default)]
    pub hazard_id: Option<String>,
    pub tiers: Vec<SpellTierDef>,
}

impl SpellDef {
    pub fn tier_def(&self, tier: u8) -> Option<&SpellTierDef> {
        self.tiers.iter().find(|t| t.tier == tier)
    }

    pub fn max_tier(&self) -> u8 {
        self.tiers.iter().map(|t| t.tier).max().unwrap_or(1)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TileHazardDef {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub damage_per_pulse: i32,
    #[serde(default)]
    pub intensity_damage_bonus: i32,
    #[serde(default)]
    pub pulse_interval_ticks: u64,
    #[serde(default)]
    pub light_radius: f32,
    #[serde(default)]
    pub blocks_sight: bool,
    #[serde(default)]
    pub spreads: bool,
    #[serde(default)]
    pub spread_interval_ticks: u64,
    #[serde(default)]
    pub decay_into_hazard: Option<String>,
    #[serde(default)]
    pub decay_duration_ticks: u64,
    #[serde(default)]
    pub emit_secondary_hazard: Option<String>,
    #[serde(default)]
    pub emit_secondary_duration_ticks: u64,
    #[serde(default)]
    pub door_damage_per_pulse: i32,
    #[serde(default)]
    pub prop_damage_per_pulse: i32,
    #[serde(default)]
    pub leaves_decal: Option<String>,
    pub color_hex: String,
    #[serde(default)]
    pub is_hostile_property_damage: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurfaceFlammabilityDef {
    #[serde(default)]
    pub flammable: bool,
    #[serde(default = "default_one_f32")]
    pub burn_duration_mult: f32,
    #[serde(default)]
    pub spread_eligible: bool,
}

impl Default for SurfaceFlammabilityDef {
    fn default() -> Self {
        Self {
            flammable: false,
            burn_duration_mult: 0.65,
            spread_eligible: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropFlammabilityDef {
    pub hp: i32,
    #[serde(default)]
    pub burn_bonus_ticks: u64,
    #[serde(default = "default_true")]
    pub spread_eligible: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FlammabilityConfig {
    #[serde(default)]
    pub surfaces: BTreeMap<String, SurfaceFlammabilityDef>,
    #[serde(default)]
    pub props: BTreeMap<String, PropFlammabilityDef>,
}

impl FlammabilityConfig {
    pub fn surface_name(surface: TileSurface) -> &'static str {
        match surface {
            TileSurface::Default => "Default",
            TileSurface::Cobble => "Cobble",
            TileSurface::Grass => "Grass",
            TileSurface::Dirt => "Dirt",
            TileSurface::WoodFloor => "WoodFloor",
            TileSurface::KeepStone => "KeepStone",
            TileSurface::PlasterWall => "PlasterWall",
            TileSurface::Water => "Water",
        }
    }

    pub fn surface_from_u8(v: u8) -> TileSurface {
        match v {
            1 => TileSurface::Cobble,
            2 => TileSurface::Grass,
            3 => TileSurface::Dirt,
            4 => TileSurface::WoodFloor,
            5 => TileSurface::KeepStone,
            6 => TileSurface::PlasterWall,
            7 => TileSurface::Water,
            _ => TileSurface::Default,
        }
    }

    pub fn surface_rule(&self, surface_u8: u8) -> SurfaceFlammabilityDef {
        let name = Self::surface_name(Self::surface_from_u8(surface_u8));
        self.surfaces.get(name).cloned().unwrap_or_default()
    }

    pub fn prop_rule(&self, tile_model_id: &str) -> Option<&PropFlammabilityDef> {
        self.props.get(tile_model_id)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MagicConfig {
    #[serde(default)]
    pub containment: ContainmentConfig,
    #[serde(default)]
    pub attenuation: AttenuationConfig,
    #[serde(default)]
    pub xp: MagicXpConfig,
    #[serde(default)]
    pub kinetic: KineticConfig,
    #[serde(default)]
    pub schools: Vec<MagicSchoolDef>,
    #[serde(default)]
    pub spells: Vec<SpellDef>,
    #[serde(default)]
    pub hazards: Vec<TileHazardDef>,
    #[serde(default)]
    pub flammability: FlammabilityConfig,
}

impl MagicConfig {
    pub fn school(&self, id: &str) -> Option<&MagicSchoolDef> {
        self.schools.iter().find(|s| s.id == id)
    }

    pub fn spell(&self, id: &str) -> Option<&SpellDef> {
        self.spells.iter().find(|s| s.id == id)
    }

    pub fn hazard(&self, id: &str) -> Option<&TileHazardDef> {
        self.hazards.iter().find(|h| h.id == id)
    }
}

/// Active channeled rift/gate held open by an actor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelingState {
    pub spell_id: String,
    pub tier: u8,
    pub target_x: i32,
    pub target_y: i32,
    pub aim_dir: (i32, i32),
    #[serde(default)]
    pub force_dx: i32,
    #[serde(default)]
    pub force_dy: i32,
    pub opened_at_tick: u64,
    pub last_fed_tick: u64,
    pub overchannel_steps: u8,
}

impl ChannelingState {
    pub fn has_directional_force(&self) -> bool {
        self.force_dx != 0 || self.force_dy != 0
    }
}

/// Active environmental hazard on a grid tile (e.g., burning fire, choking smoke).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveTileHazard {
    pub hazard_id: String,
    pub intensity: u8,
    pub remaining_ticks: u64,
    pub last_pulse_tick: u64,
    pub last_spread_tick: u64,
    pub source_actor_id: Option<u64>,
    pub is_player_sourced: bool,
}

/// Skill-scaled maximum origin reach (tiles from caster footprint).
pub fn max_cast_reach(effective_skill: u32, att: &AttenuationConfig) -> u32 {
    let div = att.reach_skill_divisor.max(1);
    let bonus = effective_skill / div;
    att.base_reach_tiles
        .saturating_add(bonus)
        .min(att.max_reach_cap.max(att.base_reach_tiles))
}

/// Minimum charge tier required for a rift at `origin_dist` to break through and erupt.
/// Close origins erupt immediately at Tier 1; distant origins open as a faint link and must be Fed.
pub fn min_breakthrough_tier(
    origin_dist: u32,
    effective_skill: u32,
    max_tier: u8,
    att: &AttenuationConfig,
) -> u8 {
    let div = att.breakthrough_skill_per_tile.max(1);
    let free_dist = att.breakthrough_free_dist_base.saturating_add(effective_skill / div);
    if origin_dist <= free_dist {
        return 1;
    }
    let excess = origin_dist - free_dist;
    let step = att.breakthrough_tiles_per_tier.max(1);
    let extra_tiers = excess.div_ceil(step) as u8;
    1u8.saturating_add(extra_tiers).min(max_tier.max(1))
}

/// Returns `(damage_mult, spread_mult)` for a rift at `origin_dist` and `effective_skill`.
/// Hand-origin (`origin_dist <= hand_origin_max_dist`) has full `(1.0, 1.0)`.
pub fn distance_attenuation_multipliers(
    origin_dist: u32,
    effective_skill: u32,
    att: &AttenuationConfig,
) -> (f32, f32) {
    let extra = origin_dist.saturating_sub(att.hand_origin_max_dist) as f32;
    if extra <= 0.0 {
        return (1.0, 1.0);
    }
    let soften = ((effective_skill as f32) / att.skill_attenuation_softening_divisor.max(1.0))
        .clamp(0.0, att.max_skill_attenuation_softening.clamp(0.0, 0.9));
    let dmg_mult = (1.0 - extra * att.damage_drop_per_tile * (1.0 - soften))
        .clamp(att.min_damage_mult, 1.0);
    let spread_mult = (1.0 - extra * att.spread_drop_per_tile * (1.0 - soften))
        .clamp(att.min_spread_mult, 1.0);
    (dmg_mult, spread_mult)
}

/// Deterministic containment strain from stretching origin distance and/or applying directional force.
/// Hand-origin cones (`origin_dist <= distance_strain_start_tiles`) use `hand_force_strain_cost` (0 by default).
pub fn compute_shaping_strain(
    origin_dist: u32,
    has_force: bool,
    cfg: &ContainmentConfig,
) -> u32 {
    let extra_dist = origin_dist.saturating_sub(cfg.distance_strain_start_tiles);
    let dist_strain = ((extra_dist as f32) * cfg.distance_strain_per_tile.max(0.0)).round() as u32;
    let force_strain = if !has_force {
        0
    } else if origin_dist <= cfg.distance_strain_start_tiles {
        cfg.hand_force_strain_cost
    } else {
        cfg.force_strain_skill_cost
    };
    dist_strain.saturating_add(force_strain)
}

/// Effective containment skill after subtracting heavy armour arcane interference.
pub fn effective_containment_skill(
    base_skill: u32,
    arcane_interference: f32,
    cfg: &ContainmentConfig,
) -> u32 {
    let penalty = (arcane_interference.max(0.0) * cfg.arcane_interference_skill_penalty)
        .round() as i32;
    (base_skill as i32 - penalty).max(0) as u32
}

/// Effective containment skill including spatial shaping strain (origin distance + directional force).
pub fn effective_shaped_containment_skill(
    base_skill: u32,
    arcane_interference: f32,
    origin_dist: u32,
    has_force: bool,
    cfg: &ContainmentConfig,
) -> u32 {
    let base_eff = effective_containment_skill(base_skill, arcane_interference, cfg);
    let strain = compute_shaping_strain(origin_dist, has_force, cfg);
    base_eff.saturating_sub(strain)
}

/// Highest charge tier the caster can hold safely without Overchanneling.
pub fn safe_containment_tier(effective_skill: u32, cfg: &ContainmentConfig) -> u8 {
    let mut safe = 0u8;
    for (idx, &req) in cfg.safe_tier_skill_thresholds.iter().enumerate() {
        if effective_skill >= req {
            safe = (idx as u8).saturating_add(1);
        }
    }
    safe.min(cfg.max_tier)
}

/// Returns `(self_damage, extra_stamina_cost)` for holding/feeding at `tier`.
/// Both are 0 when `tier <= safe_tier`.
pub fn compute_backlash(tier: u8, safe_tier: u8, cfg: &ContainmentConfig) -> (i32, i32) {
    if tier <= safe_tier {
        return (0, 0);
    }
    let excess = (tier - safe_tier) as i32;
    (
        excess * cfg.backlash_damage_per_excess_tier.max(0),
        excess * cfg.backlash_stamina_per_excess_tier.max(0),
    )
}

/// School-aware backlash returning `(self_damage, extra_stamina_cost, stagger_ticks)`.
pub fn compute_school_backlash(
    tier: u8,
    safe_tier: u8,
    school: Option<&MagicSchoolDef>,
    cfg: &ContainmentConfig,
) -> (i32, i32, u64) {
    if tier <= safe_tier {
        return (0, 0, 0);
    }
    let excess = (tier - safe_tier) as i32;
    let (base_dmg, base_stm) = compute_backlash(tier, safe_tier, cfg);
    let Some(sc) = school else {
        return (base_dmg, base_stm, 0);
    };
    let dmg = ((base_dmg as f32) * sc.backlash_damage_mult.max(0.0)).round() as i32;
    let stm = ((base_stm as f32) * sc.backlash_stamina_mult.max(0.0)).round() as i32;
    let stag = sc.backlash_stagger_ticks.saturating_mul(excess as u64);
    (dmg, stm, stag)
}

/// Deterministic 1-tile-at-a-time step sequence along vector `(dx, dy)` for `steps` tiles.
/// Each returned `(sdx, sdy)` has `sdx.abs() <= 1 && sdy.abs() <= 1` and `(sdx, sdy) != (0, 0)`.
pub fn kinetic_step_sequence(dx: f32, dy: f32, steps: u32) -> Vec<(i32, i32)> {
    if steps == 0 {
        return Vec::new();
    }
    let mag = (dx * dx + dy * dy).sqrt();
    if mag < 1e-4 {
        return Vec::new();
    }
    let nx = dx / mag;
    let ny = dy / mag;
    let mut out = Vec::with_capacity(steps as usize);
    let mut cur_x = 0i32;
    let mut cur_y = 0i32;
    for k in 1..=steps {
        let tx = (nx * k as f32).round() as i32;
        let ty = (ny * k as f32).round() as i32;
        let sdx = (tx - cur_x).clamp(-1, 1);
        let sdy = (ty - cur_y).clamp(-1, 1);
        if sdx == 0 && sdy == 0 {
            let fx = if nx.abs() >= ny.abs() {
                if nx >= 0.0 { 1 } else { -1 }
            } else {
                0
            };
            let fy = if ny.abs() > nx.abs() {
                if ny >= 0.0 { 1 } else { -1 }
            } else {
                0
            };
            cur_x += fx;
            cur_y += fy;
            out.push((fx, fy));
        } else {
            cur_x += sdx;
            cur_y += sdy;
            out.push((sdx, sdy));
        }
    }
    out
}

/// Computes deterministic knockback distance in tiles for an actor, accounting for
/// distance attenuation, footprint mass (small vs large), and equipped armour weight.
pub fn compute_effective_push_tiles(
    base_push: u32,
    dmg_mult: f32,
    actor_fp: Footprint,
    armour_weight_g: u32,
    kinetic: &KineticConfig,
) -> u32 {
    if base_push == 0 {
        return 0;
    }
    let attenuated = ((base_push as f32) * dmg_mult).round().max(1.0) as i32;
    let area = actor_fp.w.saturating_mul(actor_fp.h);
    let size_mod = if area <= 1 {
        kinetic.light_actor_push_bonus
    } else if area >= 9 {
        -kinetic.large_actor_push_penalty
    } else {
        0
    };
    let weight_div = kinetic.armour_weight_per_resist_g.max(1);
    let armour_resist = ((armour_weight_g / weight_div) as i32).min(kinetic.max_armour_push_resist);
    (attenuated + size_mod - armour_resist).max(0) as u32
}

/// Computes the deterministic push vector `(dx, dy)` for a target at `(tx, ty)` given the spell
/// origin `(origin_x, origin_y)`, optional directional `(force_dx, force_dy)`, and fallback `(fb_x, fb_y)`.
pub fn kinetic_push_vector(
    target_cx: f32,
    target_cy: f32,
    origin_cx: f32,
    origin_cy: f32,
    force_dx: i32,
    force_dy: i32,
    fallback: (f32, f32),
) -> (f32, f32) {
    if force_dx != 0 || force_dy != 0 {
        return (force_dx as f32, force_dy as f32);
    }
    let vx = target_cx - origin_cx;
    let vy = target_cy - origin_cy;
    if vx * vx + vy * vy > 0.01 {
        (vx, vy)
    } else if fallback.0 * fallback.0 + fallback.1 * fallback.1 > 0.01 {
        fallback
    } else {
        (0.0, -1.0)
    }
}

/// Computes deterministic swept flame tiles propelled from fire/brazier sources along the force vector.
/// Returns `(flame_tiles, hit_closed_doors)`.
#[allow(clippy::too_many_arguments)]
pub fn compute_flame_sweep_tiles(
    grid: &TileGrid,
    sources: &[(i32, i32)],
    origin_cx: f32,
    origin_cy: f32,
    force_dx: i32,
    force_dy: i32,
    fallback_dir: (f32, f32),
    range: u32,
    half_width: u32,
    exclude_fp: Option<Footprint>,
) -> (Vec<(i32, i32)>, BTreeSet<u32>) {
    let mut out = BTreeSet::new();
    let mut hit_doors = BTreeSet::new();
    if sources.is_empty() || range == 0 {
        return (Vec::new(), hit_doors);
    }
    for &(sx, sy) in sources {
        let (vx, vy) = kinetic_push_vector(
            sx as f32 + 0.5,
            sy as f32 + 0.5,
            origin_cx,
            origin_cy,
            force_dx,
            force_dy,
            fallback_dir,
        );
        let mag = (vx * vx + vy * vy).sqrt().max(1.0);
        let nx = vx / mag;
        let ny = vy / mag;
        // Perpendicular unit vector for wave width
        let px = -ny;
        let py = nx;

        let hw = half_width as i32;
        for lat in -hw..=hw {
            let start_x = sx + (px * lat as f32).round() as i32;
            let start_y = sy + (py * lat as f32).round() as i32;
            // Lateral offsets must have LOS from source so waves don't leak through walls
            if lat != 0 && !tile_los_solid(grid, sx, sy, start_x, start_y) {
                continue;
            }
            let steps = kinetic_step_sequence(nx, ny, range);
            let mut cx = start_x;
            let mut cy = start_y;
            for (sdx, sdy) in steps {
                cx += sdx;
                cy += sdy;
                let Some(tk) = grid.get(cx, cy) else {
                    break;
                };
                match tk {
                    crate::grid::TileKind::Wall | crate::grid::TileKind::Pillar => break,
                    crate::grid::TileKind::LinkedDoor {
                        door_id,
                        open: false,
                    } => {
                        hit_doors.insert(door_id);
                        break;
                    }
                    _ => {}
                }
                if exclude_fp.is_some_and(|fp| fp.contains(cx, cy)) {
                    continue;
                }
                out.insert((cx, cy));
            }
        }
    }
    (out.into_iter().collect(), hit_doors)
}

/// Computes the deterministic landing tile for a smoke cloud pushed along `(vx, vy)` by `steps` tiles.
pub fn compute_smoke_displacement(
    grid: &TileGrid,
    sx: i32,
    sy: i32,
    vx: f32,
    vy: f32,
    steps: u32,
) -> (i32, i32) {
    let mut cx = sx;
    let mut cy = sy;
    for (sdx, sdy) in kinetic_step_sequence(vx, vy, steps) {
        let nx = cx + sdx;
        let ny = cy + sdy;
        let Some(tk) = grid.get(nx, ny) else {
            break;
        };
        if matches!(
            tk,
            crate::grid::TileKind::Wall
                | crate::grid::TileKind::Pillar
                | crate::grid::TileKind::LinkedDoor { open: false, .. }
        ) {
            break;
        }
        cx = nx;
        cy = ny;
    }
    (cx, cy)
}

/// Deterministic spell damage from tier base damage, effective school skill, and distance attenuation.
pub fn compute_spell_damage_at_distance(
    tier_def: &SpellTierDef,
    effective_skill: u32,
    origin_dist: u32,
    att: &AttenuationConfig,
) -> i32 {
    let raw = compute_spell_damage(tier_def, effective_skill);
    let (dmg_mult, _) = distance_attenuation_multipliers(origin_dist, effective_skill, att);
    ((raw as f32) * dmg_mult).round().max(1.0) as i32
}

/// Deterministic spell damage from tier base damage and caster's effective school skill.
pub fn compute_spell_damage(tier_def: &SpellTierDef, effective_skill: u32) -> i32 {
    let bonus = (effective_skill as f32 * tier_def.skill_damage_scale).round() as i32;
    (tier_def.base_damage + bonus).max(1)
}

/// Bresenham LOS check between two single tiles (walls/pillars/closed doors block; smoke does not block spell geometry).
fn tile_los_solid(grid: &TileGrid, x0: i32, y0: i32, x1: i32, y1: i32) -> bool {
    let mut x = x0;
    let mut y = y0;
    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;

    loop {
        if x == x1 && y == y1 {
            return true;
        }
        if !(x == x0 && y == y0) {
            if grid.get(x, y).map(|t| t.blocks_sight()).unwrap_or(true) {
                return false;
            }
        }
        let prev_x = x;
        let prev_y = y;
        let e2 = 2 * err;
        let step_x = e2 >= dy;
        let step_y = e2 <= dx;
        if step_x {
            err += dy;
            x += sx;
        }
        if step_y {
            err += dx;
            y += sy;
        }
        if step_x && step_y {
            let side_x = grid
                .get(prev_x + sx, prev_y)
                .map(|t| t.blocks_sight())
                .unwrap_or(true);
            let side_y = grid
                .get(prev_x, prev_y + sy)
                .map(|t| t.blocks_sight())
                .unwrap_or(true);
            if side_x && side_y {
                return false;
            }
        }
    }
}

/// Computes the deterministic set of affected tiles for a spell release with `spread_mult`
/// (distance attenuation scales radius and cone length smoothly for distant origins).
#[allow(clippy::too_many_arguments)]
pub fn compute_spell_tiles_scaled(
    grid: &TileGrid,
    caster_fp: Footprint,
    spell: &SpellDef,
    tier_def: &SpellTierDef,
    target_x: i32,
    target_y: i32,
    aim_dir: (i32, i32),
    force_dx: i32,
    force_dy: i32,
    spread_mult: f32,
) -> Vec<(i32, i32)> {
    let scale = spread_mult.clamp(0.4, 1.5);
    let mut scaled_tier = tier_def.clone();
    scaled_tier.radius = (tier_def.radius * scale).max(0.75);
    if tier_def.cone_length > 0 {
        scaled_tier.cone_length = ((tier_def.cone_length as f32) * scale).round().max(2.0) as u32;
    }
    compute_spell_tiles(
        grid,
        caster_fp,
        spell,
        &scaled_tier,
        target_x,
        target_y,
        aim_dir,
        force_dx,
        force_dy,
    )
}

/// Computes the deterministic set of affected tiles for a spell release.
/// Supports unified `ShapedRift` (radial when `force_dx == 0 && force_dy == 0`, directional cone/stream
/// from `(target_x, target_y)` along `(force_dx, force_dy)` otherwise) as well as legacy shapes.
#[allow(clippy::too_many_arguments)]
pub fn compute_spell_tiles(
    grid: &TileGrid,
    caster_fp: Footprint,
    spell: &SpellDef,
    tier_def: &SpellTierDef,
    target_x: i32,
    target_y: i32,
    aim_dir: (i32, i32),
    force_dx: i32,
    force_dy: i32,
) -> Vec<(i32, i32)> {
    let mut set = BTreeSet::new();
    match spell.shape {
        SpellShape::ShapedRift => {
            if force_dx == 0 && force_dy == 0 {
                // Unshaped radial Fire Rift centered on (target_x, target_y)
                let r = tier_def.radius.max(0.5);
                let ri = r.ceil() as i32;
                let min_x = (target_x - ri).max(0);
                let max_x = (target_x + ri).min(grid.width as i32 - 1);
                let min_y = (target_y - ri).max(0);
                let max_y = (target_y + ri).min(grid.height as i32 - 1);
                let r_sq = (r + 0.25) * (r + 0.25);

                for ty in min_y..=max_y {
                    for tx in min_x..=max_x {
                        let Some(tk) = grid.get(tx, ty) else {
                            continue;
                        };
                        if matches!(tk, crate::grid::TileKind::Wall | crate::grid::TileKind::Pillar)
                        {
                            continue;
                        }
                        let dx = (tx - target_x) as f32;
                        let dy = (ty - target_y) as f32;
                        if dx * dx + dy * dy <= r_sq
                            && tile_los_solid(grid, target_x, target_y, tx, ty)
                        {
                            set.insert((tx, ty));
                        }
                    }
                }
            } else {
                // Directional cone/stream anchored at (target_x, target_y) pushed along (force_dx, force_dy)
                let mag = ((force_dx * force_dx + force_dy * force_dy) as f32)
                    .sqrt()
                    .max(1.0);
                let dir_x = force_dx as f32 / mag;
                let dir_y = force_dy as f32 / mag;
                let half_angle_rad = spell.cone_half_angle_deg.clamp(12.0, 85.0).to_radians();
                let cos_limit = half_angle_rad.cos();
                let cone_len = if tier_def.cone_length > 0 {
                    tier_def.cone_length
                } else {
                    tier_def.range.clamp(3, 12)
                } as f32;
                let search_r = cone_len.ceil() as i32 + 1;
                let min_x = (target_x - search_r).max(0);
                let max_x = (target_x + search_r).min(grid.width as i32 - 1);
                let min_y = (target_y - search_r).max(0);
                let max_y = (target_y + search_r).min(grid.height as i32 - 1);

                // Include the origin tile itself if non-wall and not inside caster's own footprint
                if !caster_fp.contains(target_x, target_y) {
                    if let Some(tk) = grid.get(target_x, target_y) {
                        if !matches!(tk, crate::grid::TileKind::Wall | crate::grid::TileKind::Pillar)
                        {
                            set.insert((target_x, target_y));
                        }
                    }
                }

                for ty in min_y..=max_y {
                    for tx in min_x..=max_x {
                        if (tx == target_x && ty == target_y) || caster_fp.contains(tx, ty) {
                            continue;
                        }
                        let Some(tk) = grid.get(tx, ty) else {
                            continue;
                        };
                        if matches!(tk, crate::grid::TileKind::Wall | crate::grid::TileKind::Pillar)
                        {
                            continue;
                        }
                        let vx = (tx - target_x) as f32;
                        let vy = (ty - target_y) as f32;
                        let dist = (vx * vx + vy * vy).sqrt();
                        if dist < 0.1 || dist > cone_len + 0.35 {
                            continue;
                        }
                        let dot = (vx * dir_x + vy * dir_y) / dist;
                        let eff_cos = if dist <= 1.5 {
                            cos_limit.min(0.55)
                        } else {
                            cos_limit
                        };
                        if dot < eff_cos {
                            continue;
                        }
                        if tile_los_solid(grid, target_x, target_y, tx, ty) {
                            set.insert((tx, ty));
                        }
                    }
                }
            }
        }
        SpellShape::Cone => {
            let (cx, cy) = caster_fp.center_f32();
            let mut dir_x = (target_x as f32 + 0.5) - cx;
            let mut dir_y = (target_y as f32 + 0.5) - cy;
            let mag = (dir_x * dir_x + dir_y * dir_y).sqrt();
            if mag < 0.001 {
                dir_x = aim_dir.0 as f32;
                dir_y = aim_dir.1 as f32;
                let amag = (dir_x * dir_x + dir_y * dir_y).sqrt().max(1.0);
                dir_x /= amag;
                dir_y /= amag;
            } else {
                dir_x /= mag;
                dir_y /= mag;
            }
            let half_angle_rad = spell.cone_half_angle_deg.clamp(10.0, 85.0).to_radians();
            let cos_limit = half_angle_rad.cos();
            let max_range = tier_def.range as f32 + (caster_fp.w.max(caster_fp.h) as f32) * 0.5;
            let search_r = max_range.ceil() as i32 + 1;
            let min_x = (cx.floor() as i32 - search_r).max(0);
            let max_x = (cx.ceil() as i32 + search_r).min(grid.width as i32 - 1);
            let min_y = (cy.floor() as i32 - search_r).max(0);
            let max_y = (cy.ceil() as i32 + search_r).min(grid.height as i32 - 1);

            for ty in min_y..=max_y {
                for tx in min_x..=max_x {
                    if caster_fp.contains(tx, ty) {
                        continue;
                    }
                    let Some(tk) = grid.get(tx, ty) else {
                        continue;
                    };
                    if matches!(tk, crate::grid::TileKind::Wall | crate::grid::TileKind::Pillar) {
                        continue;
                    }
                    let vx = (tx as f32 + 0.5) - cx;
                    let vy = (ty as f32 + 0.5) - cy;
                    let dist = (vx * vx + vy * vy).sqrt();
                    if dist < 0.1 || dist > max_range + 0.35 {
                        continue;
                    }
                    let edge_d = caster_fp.edge_distance(Footprint::new(tx, ty, 1, 1));
                    if edge_d > tier_def.range {
                        continue;
                    }
                    let dot = (vx * dir_x + vy * dir_y) / dist;
                    // Allow immediate frontal tiles slightly wider to avoid narrow dead-spots on 2x2 actors
                    let eff_cos = if edge_d <= 1 {
                        cos_limit.min(0.55)
                    } else {
                        cos_limit
                    };
                    if dot < eff_cos {
                        continue;
                    }
                    let clear = caster_fp
                        .tiles()
                        .into_iter()
                        .any(|(ox, oy)| tile_los_solid(grid, ox, oy, tx, ty));
                    if clear {
                        set.insert((tx, ty));
                    }
                }
            }
        }
        SpellShape::Burst => {
            let r = tier_def.radius.max(0.5);
            let ri = r.ceil() as i32;
            let min_x = (target_x - ri).max(0);
            let max_x = (target_x + ri).min(grid.width as i32 - 1);
            let min_y = (target_y - ri).max(0);
            let max_y = (target_y + ri).min(grid.height as i32 - 1);
            let r_sq = (r + 0.25) * (r + 0.25);

            for ty in min_y..=max_y {
                for tx in min_x..=max_x {
                    let Some(tk) = grid.get(tx, ty) else {
                        continue;
                    };
                    if matches!(tk, crate::grid::TileKind::Wall | crate::grid::TileKind::Pillar) {
                        continue;
                    }
                    let dx = (tx - target_x) as f32;
                    let dy = (ty - target_y) as f32;
                    if dx * dx + dy * dy <= r_sq && tile_los_solid(grid, target_x, target_y, tx, ty)
                    {
                        set.insert((tx, ty));
                    }
                }
            }
        }
        SpellShape::SelfNova => {
            let (cx, cy) = caster_fp.center_f32();
            let origin_x = cx.floor() as i32;
            let origin_y = cy.floor() as i32;
            let r = tier_def.radius.max(1.5);
            let ri = r.ceil() as i32 + 1;
            let min_x = (origin_x - ri).max(0);
            let max_x = (origin_x + ri).min(grid.width as i32 - 1);
            let min_y = (origin_y - ri).max(0);
            let max_y = (origin_y + ri).min(grid.height as i32 - 1);
            let r_sq = (r + 0.35) * (r + 0.35);

            for ty in min_y..=max_y {
                for tx in min_x..=max_x {
                    let Some(tk) = grid.get(tx, ty) else {
                        continue;
                    };
                    if matches!(tk, crate::grid::TileKind::Wall | crate::grid::TileKind::Pillar) {
                        continue;
                    }
                    let dx = (tx as f32 + 0.5) - cx;
                    let dy = (ty as f32 + 0.5) - cy;
                    if dx * dx + dy * dy <= r_sq {
                        let clear = caster_fp.contains(tx, ty)
                            || caster_fp
                                .tiles()
                                .into_iter()
                                .any(|(ox, oy)| tile_los_solid(grid, ox, oy, tx, ty));
                        if clear {
                            set.insert((tx, ty));
                        }
                    }
                }
            }
        }
    }
    set.into_iter().collect()
}

/// Computes detonation tiles centered on `caster_fp` (used for Interrupt Detonation & Rupture).
pub fn compute_detonation_tiles(
    grid: &TileGrid,
    caster_fp: Footprint,
    tier_def: &SpellTierDef,
) -> Vec<(i32, i32)> {
    let mut set = BTreeSet::new();
    let (cx, cy) = caster_fp.center_f32();
    let r = tier_def.radius.max(1.8);
    let ri = r.ceil() as i32 + 1;
    let min_x = (cx.floor() as i32 - ri).max(0);
    let max_x = (cx.ceil() as i32 + ri).min(grid.width as i32 - 1);
    let min_y = (cy.floor() as i32 - ri).max(0);
    let max_y = (cy.ceil() as i32 + ri).min(grid.height as i32 - 1);
    let r_sq = (r + 0.35) * (r + 0.35);

    for ty in min_y..=max_y {
        for tx in min_x..=max_x {
            let Some(tk) = grid.get(tx, ty) else {
                continue;
            };
            if matches!(tk, crate::grid::TileKind::Wall | crate::grid::TileKind::Pillar) {
                continue;
            }
            let dx = (tx as f32 + 0.5) - cx;
            let dy = (ty as f32 + 0.5) - cy;
            if dx * dx + dy * dy <= r_sq {
                let clear = caster_fp.contains(tx, ty)
                    || caster_fp
                        .tiles()
                        .into_iter()
                        .any(|(ox, oy)| tile_los_solid(grid, ox, oy, tx, ty));
                if clear {
                    set.insert((tx, ty));
                }
            }
        }
    }
    set.into_iter().collect()
}
