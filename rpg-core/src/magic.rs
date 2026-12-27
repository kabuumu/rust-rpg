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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MagicXpConfig {
    pub xp_spell_hostile_hit: u32,
    pub xp_spell_hostile_kill_bonus: u32,
    pub xp_hazard_hostile_burn_tick: u32,
    pub xp_hazard_obstacle_destroyed: u32,
    pub xp_high_tier_cast_bonus: u32,
    pub xp_overchannel_survive_bonus: u32,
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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpellTierDef {
    pub tier: u8,
    pub range: u32,
    pub radius: f32,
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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpellDef {
    pub id: String,
    pub name: String,
    pub short_label: String,
    #[serde(default)]
    pub description: String,
    pub school_id: String,
    pub shape: SpellShape,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StartingArchetypeDef {
    pub id: String,
    pub name: String,
    pub short_label: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub use_level1_defaults: bool,
    #[serde(default = "default_true")]
    pub allow_starter_weapons: bool,
    #[serde(default)]
    pub max_hp: Option<i32>,
    #[serde(default)]
    pub max_stamina: Option<i32>,
    #[serde(default)]
    pub base_speed: Option<u32>,
    #[serde(default)]
    pub base_move_ticks: Option<u32>,
    #[serde(default)]
    pub base_attack_ticks: Option<u32>,
    #[serde(default)]
    pub perception: Option<u32>,
    #[serde(default)]
    pub starting_gold: Option<u32>,
    #[serde(default)]
    pub main_hand: Option<String>,
    #[serde(default)]
    pub off_hand: Option<String>,
    #[serde(default)]
    pub equipped_armour: Vec<String>,
    #[serde(default)]
    pub equipped_accessories: Vec<String>,
    #[serde(default)]
    pub inventory_items: Vec<String>,
    #[serde(default)]
    pub known_spells: Vec<String>,
    #[serde(default)]
    pub skills: BTreeMap<SkillKind, u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MagicConfig {
    #[serde(default)]
    pub containment: ContainmentConfig,
    #[serde(default)]
    pub xp: MagicXpConfig,
    #[serde(default)]
    pub schools: Vec<MagicSchoolDef>,
    #[serde(default)]
    pub spells: Vec<SpellDef>,
    #[serde(default)]
    pub hazards: Vec<TileHazardDef>,
    #[serde(default)]
    pub flammability: FlammabilityConfig,
    #[serde(default)]
    pub starting_archetypes: Vec<StartingArchetypeDef>,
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

    pub fn starting_archetype(&self, id: &str) -> Option<&StartingArchetypeDef> {
        self.starting_archetypes.iter().find(|a| a.id == id)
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
    pub opened_at_tick: u64,
    pub last_fed_tick: u64,
    pub overchannel_steps: u8,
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

/// Returns `(self_burn_damage, extra_stamina_cost)` for holding/feeding at `tier`.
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

/// Computes the deterministic set of affected tiles for a spell release.
/// Respects multi-tile caster footprints and solid terrain occlusion.
pub fn compute_spell_tiles(
    grid: &TileGrid,
    caster_fp: Footprint,
    spell: &SpellDef,
    tier_def: &SpellTierDef,
    target_x: i32,
    target_y: i32,
    aim_dir: (i32, i32),
) -> Vec<(i32, i32)> {
    let mut set = BTreeSet::new();
    match spell.shape {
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
