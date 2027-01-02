use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::actor::Disposition;
use crate::dialogue::{DialogueCondition, DialogueDef, DialogueEffect, QuestDef};
use crate::magic::MagicConfig;
use crate::model_schema::{from_json_str, validate_blueprint, ModelBlueprint, TileThemeDef};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SkillKind {
    Stealth,
    Ranged,
    #[serde(alias = "Combat", alias = "Might")]
    Melee,
    BlockArmour,
    Dodge,
    Persuasion,
    Arcane,
    Force,
}

impl SkillKind {
    pub const ALL: [SkillKind; 8] = [
        SkillKind::Stealth,
        SkillKind::Ranged,
        SkillKind::Melee,
        SkillKind::BlockArmour,
        SkillKind::Dodge,
        SkillKind::Persuasion,
        SkillKind::Arcane,
        SkillKind::Force,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SkillKind::Stealth => "Stealth",
            SkillKind::Ranged => "Ranged",
            SkillKind::Melee => "Melee",
            SkillKind::BlockArmour => "Block & Armour",
            SkillKind::Dodge => "Dodge",
            SkillKind::Persuasion => "Persuasion",
            SkillKind::Arcane => "Arcane",
            SkillKind::Force => "Force Magic",
        }
    }
}

/// Phase 2 typed power-source hook for procedural magic contracts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PowerSource {
    Divine,
    Demonic,
    Arcane,
    Nature,
}

/// Phase 2 typed item enchantment/contract hook (unused mechanically in Phase 1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemMagicHook {
    pub power_source: PowerSource,
    pub contract_tag: String,
    pub resonance_power: i32,
}

/// Phase 2 typed actor magic contract/corruption hook.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ActorMagicState {
    pub active_contracts: Vec<String>,
    pub corruption: i32,
    pub oath_fidelity: i32,
}

/// Phase 3 typed overmap region metadata hook (fixed danger band, no global level scaling).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegionMeta {
    pub region_id: String,
    pub region_name: String,
    pub danger_band: u8,
    pub world_x: i32,
    pub world_y: i32,
}

impl Default for RegionMeta {
    fn default() -> Self {
        Self {
            region_id: "watchtower_slice".to_string(),
            region_name: "Ruined Watchtower & Breached Bailey".to_string(),
            danger_band: 1,
            world_x: 0,
            world_y: 0,
        }
    }
}

/// The 5 single-slot body armour zones (each holds at most one armour item).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum HitZone {
    Head,
    Torso,
    Hands,
    Legs,
    Feet,
}

impl HitZone {
    pub const ALL: [HitZone; 5] = [
        HitZone::Head,
        HitZone::Torso,
        HitZone::Hands,
        HitZone::Legs,
        HitZone::Feet,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HitZone::Head => "Head",
            HitZone::Torso => "Torso",
            HitZone::Hands => "Hands",
            HitZone::Legs => "Legs",
            HitZone::Feet => "Feet",
        }
    }
}

/// Material family of an armour piece, used for tooltips, combat-log clarity and armour-shape lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArmourClass {
    Padded,
    Leather,
    Mail,
    Plate,
}

impl ArmourClass {
    pub fn label(self) -> &'static str {
        match self {
            ArmourClass::Padded => "Padded",
            ArmourClass::Leather => "Leather",
            ArmourClass::Mail => "Mail",
            ArmourClass::Plate => "Plate",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AccessoryKind {
    Cloak,
    Neck,
    Belt,
    Ring,
    Focus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum HandSlot {
    MainHand,
    OffHand,
    TwoHand,
}

/// Declarative procedural attack-animation profile of a weapon (presentation hint; no combat stats).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AttackStyle {
    #[serde(rename = "slash_1h")]
    Slash1h,
    #[serde(rename = "thrust_1h")]
    Thrust1h,
    #[serde(rename = "bludgeon_1h")]
    Bludgeon1h,
    #[serde(rename = "slash_2h")]
    Slash2h,
    #[serde(rename = "thrust_2h")]
    Thrust2h,
    #[serde(rename = "bludgeon_2h")]
    Bludgeon2h,
    #[serde(rename = "bow_2h")]
    Bow2h,
}

impl AttackStyle {
    pub const ALL: [AttackStyle; 7] = [
        AttackStyle::Slash1h,
        AttackStyle::Thrust1h,
        AttackStyle::Bludgeon1h,
        AttackStyle::Slash2h,
        AttackStyle::Thrust2h,
        AttackStyle::Bludgeon2h,
        AttackStyle::Bow2h,
    ];

    /// Melee `*_2h` profiles fall back to their one-handed counterpart when the off hand is occupied.
    pub fn resolved(self, off_hand_occupied: bool) -> AttackStyle {
        if !off_hand_occupied {
            return self;
        }
        match self {
            AttackStyle::Slash2h => AttackStyle::Slash1h,
            AttackStyle::Thrust2h => AttackStyle::Thrust1h,
            AttackStyle::Bludgeon2h => AttackStyle::Bludgeon1h,
            other => other,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            AttackStyle::Slash1h => "slash_1h",
            AttackStyle::Thrust1h => "thrust_1h",
            AttackStyle::Bludgeon1h => "bludgeon_1h",
            AttackStyle::Slash2h => "slash_2h",
            AttackStyle::Thrust2h => "thrust_2h",
            AttackStyle::Bludgeon2h => "bludgeon_2h",
            AttackStyle::Bow2h => "bow_2h",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EquipSocket {
    MainHand,
    OffHand,
    Cloak,
    Neck,
    Belt,
    RingLeft,
    RingRight,
    Focus,
}

impl EquipSocket {
    pub const ALL: [EquipSocket; 8] = [
        EquipSocket::MainHand,
        EquipSocket::OffHand,
        EquipSocket::Cloak,
        EquipSocket::Neck,
        EquipSocket::Belt,
        EquipSocket::RingLeft,
        EquipSocket::RingRight,
        EquipSocket::Focus,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AiArchetype {
    PlayerControlled,
    FriendlyNpc,
    PlayerAlly,
    VerminFlanker,
    TacticalSoldier,
    RangedSkirmisher,
    TelegraphedBrute,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterialDef {
    pub id: String,
    pub name: String,
    pub slash_mult: f32,
    pub pierce_mult: f32,
    pub blunt_mult: f32,
    pub durability_mult: f32,
    pub noise_mult: f32,
    pub arcane_interference: f32,
    pub color_hex: String,
    #[serde(default = "default_color_rgb")]
    pub color_rgb: [u8; 3],
    #[serde(default = "default_trim_rgb")]
    pub trim_rgb: [u8; 3],
    #[serde(default)]
    pub metalness: f32,
    #[serde(default = "default_roughness")]
    pub roughness: f32,
}

fn default_color_rgb() -> [u8; 3] {
    [160, 165, 175]
}
fn default_trim_rgb() -> [u8; 3] {
    [110, 95, 78]
}
fn default_roughness() -> f32 {
    0.65
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArmourDef {
    pub id: String,
    pub name: String,
    pub description: String,
    pub default_material: String,
    pub zone: HitZone,
    pub armour_class: ArmourClass,
    pub base_slash_res: f32,
    pub base_pierce_res: f32,
    pub base_blunt_res: f32,
    pub coverage: f32,
    /// Fraction of residual blunt force converted into inward shock; `0.0` means the piece cushions blunt hits.
    #[serde(default)]
    pub blunt_transmission: f32,
    pub base_weight_g: u32,
    pub base_durability: i32,
    pub base_noise: i32,
    pub stamina_penalty: i32,
    pub equip_ticks: u32,
    pub speed_penalty: i32,
    pub loot_tier: u8,
    #[serde(default = "default_armour_silhouette")]
    pub silhouette: String,
    #[serde(default = "default_grid_1")]
    pub grid_w: u8,
    #[serde(default = "default_grid_1")]
    pub grid_h: u8,
    #[serde(default)]
    pub icon_model_id: Option<String>,
    #[serde(default)]
    pub base_value: u32,
    #[serde(default)]
    pub min_strength: u8,
}

fn default_armour_silhouette() -> String {
    "quilted".to_string()
}

fn default_grid_1() -> u8 {
    1
}

/// Data-driven accessory (cloak, neck, belt, ring, focus). Every modifier defaults to zero.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccessoryDef {
    pub id: String,
    pub name: String,
    pub description: String,
    pub slot_kind: AccessoryKind,
    pub material_id: String,
    pub silhouette: String,
    pub loot_tier: u8,
    #[serde(default = "default_grid_1")]
    pub grid_w: u8,
    #[serde(default = "default_grid_1")]
    pub grid_h: u8,
    #[serde(default)]
    pub weight_kg: f32,
    #[serde(default)]
    pub equip_ticks: u32,
    #[serde(default)]
    pub icon_model_id: Option<String>,
    #[serde(default)]
    pub max_hp_bonus: i32,
    #[serde(default)]
    pub max_stamina_bonus: i32,
    #[serde(default)]
    pub speed_bonus: i32,
    #[serde(default)]
    pub slash_res: i32,
    #[serde(default)]
    pub pierce_res: i32,
    #[serde(default)]
    pub blunt_res: i32,
    #[serde(default)]
    pub bleed_resist_pct: u8,
    #[serde(default)]
    pub stagger_resist_pct: u8,
    #[serde(default)]
    pub consumable_tick_reduction: u32,
    #[serde(default)]
    pub arcane_interference: i32,
    #[serde(default)]
    pub light_radius_bonus: f32,
    #[serde(default)]
    pub noise_delta: i32,
    #[serde(default)]
    pub stealth_bonus: i32,
    #[serde(default)]
    pub persuasion_bonus: i32,
    #[serde(default)]
    pub base_value: u32,
    #[serde(default)]
    pub magic_hook: Option<ItemMagicHook>,
}

/// Summed accessory modifiers (per item or across all worn accessories).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct AccessoryTotals {
    pub max_hp_bonus: i32,
    pub max_stamina_bonus: i32,
    pub speed_bonus: i32,
    pub slash_res: i32,
    pub pierce_res: i32,
    pub blunt_res: i32,
    pub bleed_resist_pct: u32,
    pub stagger_resist_pct: u32,
    pub consumable_tick_reduction: u32,
    pub arcane_interference: i32,
    pub light_radius_bonus: f32,
    pub noise_delta: i32,
    pub stealth_bonus: i32,
    pub persuasion_bonus: i32,
}

impl AccessoryTotals {
    pub fn add_def(&mut self, d: &AccessoryDef) {
        self.max_hp_bonus += d.max_hp_bonus;
        self.max_stamina_bonus += d.max_stamina_bonus;
        self.speed_bonus += d.speed_bonus;
        self.slash_res += d.slash_res;
        self.pierce_res += d.pierce_res;
        self.blunt_res += d.blunt_res;
        self.bleed_resist_pct = (self.bleed_resist_pct + d.bleed_resist_pct as u32).min(90);
        self.stagger_resist_pct = (self.stagger_resist_pct + d.stagger_resist_pct as u32).min(90);
        self.consumable_tick_reduction += d.consumable_tick_reduction;
        self.arcane_interference += d.arcane_interference;
        self.light_radius_bonus += d.light_radius_bonus;
        self.noise_delta += d.noise_delta;
        self.stealth_bonus += d.stealth_bonus;
        self.persuasion_bonus += d.persuasion_bonus;
    }
}

impl AccessoryDef {
    pub fn modifiers(&self) -> AccessoryTotals {
        let mut t = AccessoryTotals::default();
        t.add_def(self);
        t
    }
}

fn default_pack_w() -> u8 {
    10
}

fn default_pack_h() -> u8 {
    7
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaponDef {
    pub id: String,
    pub name: String,
    pub description: String,
    pub default_material: String,
    pub hand_slot: HandSlot,
    pub weapon_class: String,
    pub attack_style: AttackStyle,
    pub reach_tiles: u32,
    pub attack_ticks: u32,
    pub swap_ticks: u32,
    pub stamina_cost: i32,
    pub slash_dmg: i32,
    pub pierce_dmg: i32,
    pub blunt_dmg: i32,
    pub gap_find_bonus: f32,
    pub stagger_power: i32,
    /// Data-driven knockback impulse force (used for death ragdoll velocity). Falls back to
    /// blunt/stagger/weight formula when omitted.
    #[serde(default)]
    pub knockback_force: Option<f32>,
    pub block_chance: f32,
    pub block_mitigation: f32,
    pub is_ranged: bool,
    #[serde(default)]
    pub cleave_adjacent: bool,
    #[serde(default)]
    pub push_tiles: u32,
    #[serde(default)]
    pub interrupt_bonus_pct: u32,
    #[serde(default)]
    pub backstab_bonus_mult: f32,
    #[serde(default)]
    pub telegraph_shape: Option<String>,
    #[serde(default)]
    pub windup_ticks: Option<u64>,
    #[serde(default)]
    pub reload_ticks: u32,
    #[serde(default)]
    pub parry_window: bool,
    #[serde(default)]
    pub parry_threshold_bonus: i32,
    #[serde(default)]
    pub guard_stamina_drain: i32,
    #[serde(default)]
    pub armour_pierce_pct: f32,
    #[serde(default)]
    pub punish_mult: f32,
    #[serde(default)]
    pub spacing_bonus_mult: f32,
    #[serde(default)]
    pub ammo_type: Option<String>,
    pub weight_g: u32,
    pub base_durability: i32,
    pub droppable: bool,
    pub loot_tier: u8,
    #[serde(default = "default_weapon_silhouette")]
    pub silhouette: String,
    #[serde(default = "default_visual_length")]
    pub visual_length: f32,
    #[serde(default = "default_grid_1")]
    pub grid_w: u8,
    #[serde(default = "default_grid_1")]
    pub grid_h: u8,
    #[serde(default)]
    pub icon_model_id: Option<String>,
    #[serde(default)]
    pub base_value: u32,
    #[serde(default)]
    pub min_strength: u8,
}

fn default_weapon_silhouette() -> String {
    "sword".to_string()
}
fn default_visual_length() -> f32 {
    0.85
}

impl WeaponDef {
    /// Returns the weapon's data-driven knockback force, falling back to a physical
    /// formula derived from blunt damage, stagger power, and mass.
    pub fn effective_knockback_force(&self) -> f32 {
        if let Some(f) = self.knockback_force {
            return f.max(0.1);
        }
        (self.blunt_dmg as f32 * 0.55
            + self.stagger_power as f32 * 0.18
            + (self.weight_g as f32 / 1000.0) * 0.65)
            .max(0.8)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsumableDef {
    pub id: String,
    pub name: String,
    pub description: String,
    pub default_material: String,
    pub use_ticks: u32,
    pub heal_hp: i32,
    pub restore_stamina: i32,
    pub stops_bleeding: bool,
    pub weight_g: u32,
    pub loot_tier: u8,
    #[serde(default = "default_consumable_silhouette")]
    pub silhouette: String,
    #[serde(default = "default_grid_1")]
    pub grid_w: u8,
    #[serde(default = "default_grid_1")]
    pub grid_h: u8,
    #[serde(default)]
    pub icon_model_id: Option<String>,
    #[serde(default)]
    pub base_value: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyDef {
    pub id: String,
    pub name: String,
    pub description: String,
    pub default_material: String,
    pub weight_g: u32,
    #[serde(default = "default_key_silhouette")]
    pub silhouette: String,
    #[serde(default = "default_grid_1")]
    pub grid_w: u8,
    #[serde(default = "default_grid_1")]
    pub grid_h: u8,
    #[serde(default)]
    pub icon_model_id: Option<String>,
    #[serde(default)]
    pub base_value: u32,
}

fn default_key_silhouette() -> String {
    "key".to_string()
}

fn default_consumable_silhouette() -> String {
    "tonic".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AmmoDef {
    pub id: String,
    pub name: String,
    pub description: String,
    pub ammo_type: String,
    pub default_material: String,
    pub bundle_size: u32,
    pub max_stack: u32,
    #[serde(default)]
    pub pierce_bonus: i32,
    #[serde(default)]
    pub gap_find_bonus: f32,
    pub weight_g_per_unit: u32,
    pub loot_tier: u8,
    #[serde(default = "default_ammo_silhouette")]
    pub silhouette: String,
    #[serde(default = "default_grid_1")]
    pub grid_w: u8,
    #[serde(default = "default_grid_1")]
    pub grid_h: u8,
    #[serde(default)]
    pub icon_model_id: Option<String>,
    #[serde(default)]
    pub base_value: u32,
}

fn default_ammo_silhouette() -> String {
    "arrows".to_string()
}

fn default_quantity_1() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StanceDef {
    pub id: String,
    pub name: String,
    pub description: String,
    pub slash_mult: f32,
    pub pierce_mult: f32,
    pub blunt_mult: f32,
    pub gap_find_bonus: f32,
    pub block_bonus: f32,
    pub stagger_mult: f32,
    pub time_multiplier: f32,
    pub stamina_mult: f32,
    pub move_time_mult: f32,
    pub preferred_zones: Vec<HitZone>,
    pub target_weakest_zone: bool,
}

fn default_model_id() -> String {
    "human".to_string()
}

fn default_model_scale() -> f32 {
    1.0
}

fn default_combat_skill() -> u32 {
    40
}

fn default_might_skill() -> u32 {
    40
}

fn default_stealth_skill() -> u32 {
    30
}

fn default_persuasion_skill() -> u32 {
    30
}

fn default_perception_skill() -> u32 {
    40
}

fn default_aggression() -> f32 {
    0.75
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CombatRules {
    pub block_blunt_mitigation_factor: f32,
    pub parry_stagger_ticks: u32,
    pub interrupt_flinch_ticks: u32,
    #[serde(default = "default_parry_threshold_base")]
    pub parry_threshold_base: i32,
    #[serde(default = "default_parry_recoil_tiles")]
    pub parry_recoil_tiles: u32,
    #[serde(default = "default_firm_shield_recoil_max_stagger")]
    pub firm_shield_recoil_max_stagger: i32,
    #[serde(default = "default_off_balance_ticks")]
    pub off_balance_ticks: u64,
    #[serde(default = "default_guard_crush_stagger_threshold")]
    pub guard_crush_stagger_threshold: i32,
    #[serde(default = "default_guard_crush_stamina_cost")]
    pub guard_crush_stamina_cost: i32,
    #[serde(default = "default_guard_crush_throw_tiles")]
    pub guard_crush_throw_tiles: u32,
    #[serde(default = "default_guard_crush_stagger_ticks")]
    pub guard_crush_stagger_ticks: u64,
    #[serde(default = "default_heavy_knockdown_stagger_threshold")]
    pub heavy_knockdown_stagger_threshold: i32,
    #[serde(default = "default_heavy_knockdown_stagger_ticks")]
    pub heavy_knockdown_stagger_ticks: u64,
    #[serde(default = "default_wall_slam_damage")]
    pub wall_slam_damage: i32,
    #[serde(default = "default_wall_slam_stagger_ticks")]
    pub wall_slam_stagger_ticks: u64,
    #[serde(default = "default_equip_load_light_max_g")]
    pub equip_load_light_max_g: u32,
    #[serde(default = "default_equip_load_medium_max_g")]
    pub equip_load_medium_max_g: u32,
    #[serde(default = "default_equip_load_skill_relief_max")]
    pub equip_load_skill_relief_max: f32,
    #[serde(default = "default_dive_light_stamina")]
    pub dive_light_stamina: i32,
    #[serde(default = "default_dive_light_ticks")]
    pub dive_light_ticks: u32,
    #[serde(default = "default_dive_medium_stamina")]
    pub dive_medium_stamina: i32,
    #[serde(default = "default_dive_medium_ticks")]
    pub dive_medium_ticks: u32,
    #[serde(default = "default_dive_heavy_stamina")]
    pub dive_heavy_stamina: i32,
    #[serde(default = "default_dive_heavy_ticks")]
    pub dive_heavy_ticks: u32,
    #[serde(default = "default_stand_up_light_ticks")]
    pub stand_up_light_ticks: u32,
    #[serde(default = "default_stand_up_light_stamina")]
    pub stand_up_light_stamina: i32,
    #[serde(default = "default_stand_up_medium_ticks")]
    pub stand_up_medium_ticks: u32,
    #[serde(default = "default_stand_up_medium_stamina")]
    pub stand_up_medium_stamina: i32,
    #[serde(default = "default_stand_up_heavy_ticks")]
    pub stand_up_heavy_ticks: u32,
    #[serde(default = "default_stand_up_heavy_stamina")]
    pub stand_up_heavy_stamina: i32,
    #[serde(default = "default_prone_damage_mult")]
    pub prone_damage_mult: f32,
    #[serde(default = "default_winded_stamina_ratio")]
    pub winded_stamina_ratio: f32,
    #[serde(default = "default_winded_recovery_ticks")]
    pub winded_recovery_ticks: u64,
    #[serde(default = "default_winded_brute_recovery_ticks")]
    pub winded_brute_recovery_ticks: u64,
    #[serde(default = "default_winded_block_mult")]
    pub winded_block_mult: f32,
    #[serde(default = "default_winded_speed_penalty")]
    pub winded_speed_penalty: i32,
    #[serde(default = "default_opening_armour_res_mult")]
    pub opening_armour_res_mult: f32,
    #[serde(default = "default_opening_gap_bonus")]
    pub opening_gap_bonus: f32,
    #[serde(default = "default_shield_advance_ranged_mitigation")]
    pub shield_advance_ranged_mitigation: f32,
    #[serde(default = "default_ranged_melee_pressure_range")]
    pub ranged_melee_pressure_range: u32,
    #[serde(default = "default_ranged_cqc_damage_mult")]
    pub ranged_cqc_damage_mult: f32,
    #[serde(default = "default_ranged_cqc_stamina_extra")]
    pub ranged_cqc_stamina_extra: i32,
}

fn default_parry_threshold_base() -> i32 { 4 }
fn default_parry_recoil_tiles() -> u32 { 1 }
fn default_firm_shield_recoil_max_stagger() -> i32 { 10 }
fn default_off_balance_ticks() -> u64 { 140 }
fn default_guard_crush_stagger_threshold() -> i32 { 28 }
fn default_guard_crush_stamina_cost() -> i32 { 22 }
fn default_guard_crush_throw_tiles() -> u32 { 2 }
fn default_guard_crush_stagger_ticks() -> u64 { 45 }
fn default_heavy_knockdown_stagger_threshold() -> i32 { 20 }
fn default_heavy_knockdown_stagger_ticks() -> u64 { 45 }
fn default_wall_slam_damage() -> i32 { 8 }
fn default_wall_slam_stagger_ticks() -> u64 { 90 }
fn default_equip_load_light_max_g() -> u32 { 6500 }
fn default_equip_load_medium_max_g() -> u32 { 12500 }
fn default_equip_load_skill_relief_max() -> f32 { 0.15 }
fn default_dive_light_stamina() -> i32 { 14 }
fn default_dive_light_ticks() -> u32 { 42 }
fn default_dive_medium_stamina() -> i32 { 22 }
fn default_dive_medium_ticks() -> u32 { 58 }
fn default_dive_heavy_stamina() -> i32 { 30 }
fn default_dive_heavy_ticks() -> u32 { 68 }
fn default_stand_up_light_ticks() -> u32 { 35 }
fn default_stand_up_light_stamina() -> i32 { 6 }
fn default_stand_up_medium_ticks() -> u32 { 55 }
fn default_stand_up_medium_stamina() -> i32 { 10 }
fn default_stand_up_heavy_ticks() -> u32 { 85 }
fn default_stand_up_heavy_stamina() -> i32 { 16 }
fn default_prone_damage_mult() -> f32 { 1.35 }
fn default_winded_stamina_ratio() -> f32 { 0.30 }
fn default_winded_recovery_ticks() -> u64 { 120 }
fn default_winded_brute_recovery_ticks() -> u64 { 155 }
fn default_winded_block_mult() -> f32 { 0.60 }
fn default_winded_speed_penalty() -> i32 { 14 }
fn default_opening_armour_res_mult() -> f32 { 0.45 }
fn default_opening_gap_bonus() -> f32 { 0.30 }
fn default_shield_advance_ranged_mitigation() -> f32 { 0.72 }
fn default_ranged_melee_pressure_range() -> u32 { 2 }
fn default_ranged_cqc_damage_mult() -> f32 { 0.60 }
fn default_ranged_cqc_stamina_extra() -> i32 { 6 }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreatureDef {
    pub id: String,
    pub name: String,
    pub role: String,
    pub faction: String,
    pub footprint_w: u32,
    pub footprint_h: u32,
    pub max_hp: i32,
    pub max_stamina: i32,
    pub base_speed: u32,
    pub base_move_ticks: u32,
    pub base_attack_ticks: u32,
    pub vision_radius: u32,
    pub ai_archetype: AiArchetype,
    #[serde(default = "default_combat_skill")]
    pub combat_skill: u32,
    #[serde(default = "default_might_skill")]
    pub might_skill: u32,
    #[serde(default = "default_stealth_skill")]
    pub stealth_skill: u32,
    #[serde(default = "default_persuasion_skill")]
    pub persuasion_skill: u32,
    #[serde(default = "default_perception_skill")]
    pub perception_skill: u32,
    #[serde(default)]
    pub attackable_by_player: Option<bool>,
    #[serde(default)]
    pub archetype_label: Option<String>,
    #[serde(default)]
    pub archetype_summary: Option<String>,
    /// Innate % resistance to losing a swing or telegraph when hit (0 = none, 100 = immune).
    #[serde(default)]
    pub interrupt_resist_pct: u32,
    #[serde(default)]
    pub poise: Option<i32>,
    #[serde(default = "default_aggression")]
    pub aggression: f32,
    pub default_stance: String,
    pub main_hand: Option<String>,
    pub off_hand: Option<String>,
    pub equipped_armour: Vec<String>,
    #[serde(default)]
    pub equipped_accessories: Vec<String>,
    pub inventory_items: Vec<String>,
    #[serde(default)]
    pub dialogue_id: Option<String>,
    #[serde(default)]
    pub recruitable: bool,
    #[serde(default)]
    pub ally_recruited_flag: Option<String>,
    #[serde(default)]
    pub ally_fallen_flag: Option<String>,
    #[serde(default)]
    pub ally_returned_flag: Option<String>,
    #[serde(default)]
    pub starting_gold: u32,
    #[serde(default)]
    pub gold_drop: u32,
    pub color_hex: String,
    #[serde(default = "default_model_id")]
    pub model_id: String,
    #[serde(default = "default_model_scale")]
    pub model_scale: f32,
    /// Optional creature body mass in kg for ragdoll impulse scaling.
    #[serde(default)]
    pub mass_kg: Option<f32>,
    #[serde(default)]
    pub palette_overrides: BTreeMap<String, [u8; 3]>,
    #[serde(default)]
    pub available_zones: Option<Vec<HitZone>>,
    #[serde(default)]
    pub available_sockets: Option<Vec<EquipSocket>>,
    #[serde(default = "default_pack_w")]
    pub inventory_grid_w: u8,
    #[serde(default = "default_pack_h")]
    pub inventory_grid_h: u8,
}

impl CreatureDef {
    /// Returns the creature's body mass in kg, defaulting from its multi-tile footprint area.
    pub fn effective_mass_kg(&self) -> f32 {
        if let Some(m) = self.mass_kg {
            return m.max(5.0);
        }
        ((self.footprint_w * self.footprint_h) as f32 * 20.0).max(10.0)
    }

    /// Resolves supported anatomical hit zones and equipment sockets from TOML overrides or the creature's JSON model bones.
    pub fn resolved_anatomy(&self, reg: &ContentRegistry) -> (Vec<HitZone>, Vec<EquipSocket>) {
        let (default_zones, default_sockets) = reg
            .model_anatomies
            .get(&self.model_id)
            .cloned()
            .unwrap_or_default();
        let zones = match &self.available_zones {
            Some(z) => z.clone(),
            None => default_zones,
        };
        let sockets = match &self.available_sockets {
            Some(s) => s.clone(),
            None => default_sockets,
        };
        (zones, sockets)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemKind {
    Weapon(String),
    Armour(String),
    Accessory(String),
    Consumable(String),
    Ammo(String),
    Key(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemInstance {
    pub instance_id: u64,
    pub kind: ItemKind,
    pub material_id: String,
    pub durability: i32,
    pub max_durability: i32,
    #[serde(default = "default_quantity_1")]
    pub quantity: u32,
    pub magic_hook: Option<ItemMagicHook>,
    #[serde(default)]
    pub custom_name: Option<String>,
    #[serde(default)]
    pub quest_tag: Option<String>,
    #[serde(default)]
    pub owner_id: Option<u64>,
}

impl ItemInstance {
    pub fn def_id(&self) -> &str {
        match &self.kind {
            ItemKind::Weapon(id)
            | ItemKind::Armour(id)
            | ItemKind::Accessory(id)
            | ItemKind::Consumable(id)
            | ItemKind::Ammo(id)
            | ItemKind::Key(id) => id.as_str(),
        }
    }

    pub fn is_consumable(&self) -> bool {
        matches!(self.kind, ItemKind::Consumable(_))
    }

    pub fn is_ammo(&self) -> bool {
        matches!(self.kind, ItemKind::Ammo(_))
    }

    pub fn is_key(&self) -> bool {
        matches!(self.kind, ItemKind::Key(_))
    }

    pub fn durability_factor(&self) -> f32 {
        if self.max_durability <= 0 {
            return 1.0;
        }
        let ratio = self.durability.max(0) as f32 / self.max_durability as f32;
        0.45 + 0.55 * ratio.clamp(0.0, 1.0)
    }

    pub fn display_name(&self, reg: &ContentRegistry) -> String {
        if let Some(ref custom) = self.custom_name {
            return custom.clone();
        }
        let base = match &self.kind {
            ItemKind::Weapon(id) => reg
                .weapons
                .get(id)
                .map(|w| w.name.as_str())
                .unwrap_or(id.as_str()),
            ItemKind::Armour(id) => reg
                .armour
                .get(id)
                .map(|a| a.name.as_str())
                .unwrap_or(id.as_str()),
            ItemKind::Accessory(id) => reg
                .accessories
                .get(id)
                .map(|a| a.name.as_str())
                .unwrap_or(id.as_str()),
            ItemKind::Consumable(id) => reg
                .consumables
                .get(id)
                .map(|c| c.name.as_str())
                .unwrap_or(id.as_str()),
            ItemKind::Ammo(id) => reg
                .ammo
                .get(id)
                .map(|a| a.name.as_str())
                .unwrap_or(id.as_str()),
            ItemKind::Key(id) => reg
                .keys
                .get(id)
                .map(|k| k.name.as_str())
                .unwrap_or(id.as_str()),
        };
        let default_mat = match &self.kind {
            ItemKind::Weapon(id) => reg.weapons.get(id).map(|w| w.default_material.as_str()),
            ItemKind::Armour(id) => reg.armour.get(id).map(|a| a.default_material.as_str()),
            ItemKind::Accessory(id) => reg.accessories.get(id).map(|a| a.material_id.as_str()),
            ItemKind::Consumable(id) => {
                reg.consumables.get(id).map(|c| c.default_material.as_str())
            }
            ItemKind::Ammo(id) => reg.ammo.get(id).map(|a| a.default_material.as_str()),
            ItemKind::Key(id) => reg.keys.get(id).map(|k| k.default_material.as_str()),
        };
        if default_mat == Some(self.material_id.as_str()) {
            base.to_string()
        } else {
            let mat_name = reg
                .materials
                .get(&self.material_id)
                .map(|m| m.name.as_str())
                .unwrap_or(self.material_id.as_str());
            format!("{} ({})", base, mat_name)
        }
    }

    pub fn weight_g(&self, reg: &ContentRegistry) -> u32 {
        match &self.kind {
            ItemKind::Weapon(id) => reg.weapons.get(id).map(|w| w.weight_g).unwrap_or(0),
            ItemKind::Armour(id) => reg.armour.get(id).map(|a| a.base_weight_g).unwrap_or(0),
            ItemKind::Accessory(id) => reg
                .accessories
                .get(id)
                .map(|a| (a.weight_kg * 1000.0).round() as u32)
                .unwrap_or(0),
            ItemKind::Consumable(id) => reg.consumables.get(id).map(|c| c.weight_g).unwrap_or(0),
            ItemKind::Ammo(id) => reg
                .ammo
                .get(id)
                .map(|a| a.weight_g_per_unit * self.quantity)
                .unwrap_or(0),
            ItemKind::Key(id) => reg.keys.get(id).map(|k| k.weight_g).unwrap_or(0),
        }
    }

    pub fn equip_ticks(&self, reg: &ContentRegistry) -> u32 {
        match &self.kind {
            ItemKind::Weapon(id) => reg.weapons.get(id).map(|w| w.swap_ticks).unwrap_or(75),
            ItemKind::Armour(id) => reg.armour.get(id).map(|a| a.equip_ticks).unwrap_or(120),
            ItemKind::Accessory(id) => reg.accessories.get(id).map(|a| a.equip_ticks).unwrap_or(60),
            ItemKind::Consumable(id) => reg.consumables.get(id).map(|c| c.use_ticks).unwrap_or(60),
            ItemKind::Ammo(_) | ItemKind::Key(_) => 0,
        }
    }

    pub fn grid_size(&self, reg: &ContentRegistry) -> (u8, u8) {
        match &self.kind {
            ItemKind::Weapon(id) => reg
                .weapons
                .get(id)
                .map(|w| (w.grid_w.max(1), w.grid_h.max(1)))
                .unwrap_or((1, 1)),
            ItemKind::Armour(id) => reg
                .armour
                .get(id)
                .map(|a| (a.grid_w.max(1), a.grid_h.max(1)))
                .unwrap_or((1, 1)),
            ItemKind::Accessory(id) => reg
                .accessories
                .get(id)
                .map(|a| (a.grid_w.max(1), a.grid_h.max(1)))
                .unwrap_or((1, 1)),
            ItemKind::Consumable(id) => reg
                .consumables
                .get(id)
                .map(|c| (c.grid_w.max(1), c.grid_h.max(1)))
                .unwrap_or((1, 1)),
            ItemKind::Ammo(id) => reg
                .ammo
                .get(id)
                .map(|a| (a.grid_w.max(1), a.grid_h.max(1)))
                .unwrap_or((1, 1)),
            ItemKind::Key(id) => reg
                .keys
                .get(id)
                .map(|k| (k.grid_w.max(1), k.grid_h.max(1)))
                .unwrap_or((1, 1)),
        }
    }

    pub fn icon_model_id(&self, reg: &ContentRegistry) -> String {
        match &self.kind {
            ItemKind::Weapon(id) => reg
                .weapons
                .get(id)
                .map(|w| {
                    w.icon_model_id
                        .clone()
                        .unwrap_or_else(|| w.silhouette.clone())
                })
                .unwrap_or_else(|| "sword".to_string()),
            ItemKind::Armour(id) => reg
                .armour
                .get(id)
                .map(|a| {
                    a.icon_model_id
                        .clone()
                        .unwrap_or_else(|| a.silhouette.clone())
                })
                .unwrap_or_else(|| "quilted".to_string()),
            ItemKind::Accessory(id) => reg
                .accessories
                .get(id)
                .map(|a| {
                    a.icon_model_id
                        .clone()
                        .unwrap_or_else(|| a.silhouette.clone())
                })
                .unwrap_or_else(|| "ring".to_string()),
            ItemKind::Consumable(id) => reg
                .consumables
                .get(id)
                .map(|c| {
                    c.icon_model_id
                        .clone()
                        .unwrap_or_else(|| c.silhouette.clone())
                })
                .unwrap_or_else(|| "tonic".to_string()),
            ItemKind::Ammo(id) => reg
                .ammo
                .get(id)
                .map(|a| {
                    a.icon_model_id
                        .clone()
                        .unwrap_or_else(|| a.silhouette.clone())
                })
                .unwrap_or_else(|| "arrows".to_string()),
            ItemKind::Key(id) => reg
                .keys
                .get(id)
                .map(|k| {
                    k.icon_model_id
                        .clone()
                        .unwrap_or_else(|| k.silhouette.clone())
                })
                .unwrap_or_else(|| "key".to_string()),
        }
    }

    pub fn base_value(&self, reg: &ContentRegistry) -> u32 {
        match &self.kind {
            ItemKind::Weapon(id) => reg.weapons.get(id).map(|w| w.base_value).unwrap_or(0),
            ItemKind::Armour(id) => reg.armour.get(id).map(|a| a.base_value).unwrap_or(0),
            ItemKind::Accessory(id) => reg.accessories.get(id).map(|a| a.base_value).unwrap_or(0),
            ItemKind::Consumable(id) => reg.consumables.get(id).map(|c| c.base_value).unwrap_or(0),
            ItemKind::Ammo(id) => reg.ammo.get(id).map(|a| a.base_value).unwrap_or(0),
            ItemKind::Key(id) => reg.keys.get(id).map(|k| k.base_value).unwrap_or(0),
        }
    }

    pub fn min_strength(&self, reg: &ContentRegistry) -> u8 {
        match &self.kind {
            ItemKind::Weapon(id) => reg.weapons.get(id).map(|w| w.min_strength).unwrap_or(0),
            ItemKind::Armour(id) => reg.armour.get(id).map(|a| a.min_strength).unwrap_or(0),
            ItemKind::Accessory(_)
            | ItemKind::Consumable(_)
            | ItemKind::Ammo(_)
            | ItemKind::Key(_) => 0,
        }
    }
}

/// Canonical CHA buy-price percentage: linear from 100% at persuasion <= 2 down to 75% at persuasion >= 92.
pub fn cha_buy_pct(persuasion_skill: u32) -> u32 {
    let clamped = persuasion_skill.clamp(2, 92);
    let discount = ((clamped - 2) * 25 + 45) / 90;
    100 - discount
}

/// Canonical CHA sell-price percentage: linear from 40% at persuasion <= 2 up to 65% at persuasion >= 92.
pub fn cha_sell_pct(persuasion_skill: u32) -> u32 {
    let clamped = persuasion_skill.clamp(2, 92);
    let bonus = ((clamped - 2) * 25 + 45) / 90;
    40 + bonus
}

/// Canonical buy/service price with exact half-up integer rounding, min 1 when `base_value > 0`.
pub fn compute_buy_price(base_value: u32, persuasion_skill: u32) -> u32 {
    if base_value == 0 {
        return 0;
    }
    let pct = cha_buy_pct(persuasion_skill);
    ((base_value as u64 * pct as u64 + 50) / 100).max(1) as u32
}

/// Canonical sell price with exact floor integer rounding, min 1 when `base_value > 0` (0 if `base_value == 0`).
pub fn compute_sell_price(base_value: u32, persuasion_skill: u32) -> u32 {
    if base_value == 0 {
        return 0;
    }
    let pct = cha_sell_pct(persuasion_skill);
    ((base_value as u64 * pct as u64) / 100).max(1) as u32
}

#[derive(Debug, Deserialize)]
struct MaterialsFile {
    materials: Vec<MaterialDef>,
}

#[derive(Debug, Deserialize)]
struct ArmourFile {
    armour: Vec<ArmourDef>,
}

#[derive(Debug, Deserialize)]
struct AccessoriesFile {
    accessories: Vec<AccessoryDef>,
}

#[derive(Debug, Deserialize)]
struct WeaponsFile {
    weapons: Vec<WeaponDef>,
}

#[derive(Debug, Deserialize)]
struct ConsumablesFile {
    consumables: Vec<ConsumableDef>,
    #[serde(default)]
    keys: Vec<KeyDef>,
}

#[derive(Debug, Deserialize)]
struct AmmoFile {
    ammo: Vec<AmmoDef>,
}

#[derive(Debug, Deserialize)]
struct StancesFile {
    stances: Vec<StanceDef>,
}

#[derive(Debug, Deserialize)]
struct CreaturesFile {
    creatures: Vec<CreatureDef>,
}

#[derive(Debug, Deserialize)]
struct QuestsFile {
    quests: Vec<QuestDef>,
}

#[derive(Debug, Clone, Deserialize)]
struct DialoguesFile {
    dialogues: Vec<DialogueDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressionConfig {
    pub starting_level: u32,
    pub starting_skill: u32,
    pub max_skill: u32,
    pub starting_max_hp: i32,
    pub starting_max_stamina: i32,
    pub starting_base_speed: u32,
    pub starting_base_move_ticks: u32,
    pub starting_base_attack_ticks: u32,
    pub starting_perception: u32,
    pub skill_ups_per_level: u32,
    pub hp_per_level: i32,
    pub stamina_per_level: i32,
    pub perception_per_level: u32,
    pub xp_base: u32,
    pub xp_per_level: u32,
    pub xp_melee_hit: u32,
    pub xp_melee_kill_bonus: u32,
    pub xp_melee_interrupt_bonus: u32,
    pub xp_ranged_hit: u32,
    pub xp_ranged_kill_bonus: u32,
    pub xp_ranged_interrupt_bonus: u32,
    pub xp_block_hit: u32,
    pub xp_parry_hit: u32,
    pub xp_armour_absorb_heavy: u32,
    pub xp_armour_absorb_light: u32,
    pub xp_dodge_telegraph_full: u32,
    pub xp_dodge_telegraph_graze: u32,
    pub xp_stealth_near_hostile_step: u32,
    pub xp_stealth_lockpick: u32,
    pub xp_stealth_extinguish_near_hostile: u32,
    pub xp_stealth_backstab: u32,
    pub xp_persuasion_check_pass: u32,
    pub xp_persuasion_check_attempt: u32,
    pub xp_persuasion_trade: u32,
    pub xp_persuasion_bounty: u32,
    pub shadow_stealth_bonus: i32,
    pub stealth_spot_divisor: i32,
    pub shadow_base_vision_reduction: i32,
    pub brazier_extinguish_noise_radius: u32,
    pub brazier_extinguish_noise_volume: u32,
    pub heavy_penalty_mult_low: f32,
    pub heavy_penalty_mult_high: f32,
    pub block_mitigation_skill_bonus_max: f32,
    pub dodge_mail_penalty: i32,
    pub dodge_plate_penalty: i32,
    pub graze_mult_base: f32,
    pub graze_mult_min: f32,
    pub graze_clean_evade_threshold: u32,
    #[serde(default = "default_max_starting_level")]
    pub max_starting_level: u32,
    #[serde(default = "default_base_creature_role")]
    pub base_creature_role: String,
    #[serde(default = "default_kit_id")]
    pub default_kit_id: String,
    #[serde(default = "default_preset_id")]
    pub default_preset_id: String,
    #[serde(default)]
    pub starter_weapons: Vec<String>,
    #[serde(default)]
    pub starting_kits: Vec<StartingKitDef>,
    #[serde(default)]
    pub character_presets: Vec<CharacterPresetDef>,
}

fn default_max_starting_level() -> u32 {
    25
}
fn default_base_creature_role() -> String {
    "player_base".to_string()
}
fn default_kit_id() -> String {
    "traveller".to_string()
}
fn default_preset_id() -> String {
    "traveller".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartingKitDef {
    pub id: String,
    pub name: String,
    pub short_label: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub default_main_hand: Option<String>,
    #[serde(default)]
    pub off_hand: Option<String>,
    #[serde(default)]
    pub armour: Vec<String>,
    #[serde(default)]
    pub accessories: Vec<String>,
    #[serde(default)]
    pub inventory_items: Vec<String>,
    #[serde(default)]
    pub starting_gold: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterPresetDef {
    pub id: String,
    pub name: String,
    pub short_label: String,
    #[serde(default)]
    pub summary: String,
    pub kit_id: String,
    #[serde(default)]
    pub magic_schools: Vec<String>,
    #[serde(default)]
    pub starting_weapons: Vec<String>,
    #[serde(default)]
    pub skills: BTreeMap<SkillKind, u32>,
}

impl ProgressionConfig {
    pub fn kit(&self, id: &str) -> Option<&StartingKitDef> {
        self.starting_kits.iter().find(|k| k.id == id)
    }

    pub fn preset(&self, id: &str) -> Option<&CharacterPresetDef> {
        self.character_presets.iter().find(|p| p.id == id)
    }

    pub fn default_preset(&self) -> Option<&CharacterPresetDef> {
        self.preset(&self.default_preset_id)
            .or_else(|| self.character_presets.first())
    }

    pub fn xp_for_next_skill_level(&self, current_level: u32) -> u32 {
        self.xp_base
            .saturating_add(current_level.saturating_sub(1).saturating_mul(self.xp_per_level))
            .max(1)
    }

    /// Penalty multiplier for Mail/Plate speed & stamina drag as a function of `Block & Armour` skill.
    /// Untrained characters (`skill <= 20`) suffer `heavy_penalty_mult_low` (e.g. 1.55x), scaling
    /// smoothly down to `heavy_penalty_mult_high` (e.g. 0.55x) at skill 100.
    pub fn heavy_armour_penalty_mult(&self, block_armour_skill: u32) -> f32 {
        let t = (block_armour_skill.saturating_sub(20).min(80) as f32) / 80.0;
        self.heavy_penalty_mult_low + t * (self.heavy_penalty_mult_high - self.heavy_penalty_mult_low)
    }

    /// Deterministic graze damage multiplier from effective Dodge skill (already penalized by heavy armour).
    /// Returns `0.0` (clean evade) once effective Dodge reaches `graze_clean_evade_threshold`.
    pub fn dodge_graze_multiplier(&self, eff_dodge: u32) -> f32 {
        if eff_dodge >= self.graze_clean_evade_threshold {
            return 0.0;
        }
        let denom = self.graze_clean_evade_threshold.max(1) as f32;
        let t = (eff_dodge as f32 / denom).clamp(0.0, 1.0);
        (self.graze_mult_base - t * (self.graze_mult_base - self.graze_mult_min))
            .clamp(self.graze_mult_min, self.graze_mult_base)
    }
}

fn default_sparring_yard_name() -> String {
    "Militia Sparring Yard".to_string()
}
fn default_approach_road_buffer_min() -> i32 { 16 }
fn default_approach_road_buffer_max() -> i32 { 20 }
fn default_road_lane_width() -> i32 { 4 }
fn default_building_pad_north() -> i32 { 4 }
fn default_building_pad_south() -> i32 { 3 }
fn default_building_pad_west() -> i32 { 4 }
fn default_building_pad_east() -> i32 { 3 }
fn default_yard_depth_front() -> i32 { 3 }
fn default_sparring_yard_inner_w() -> i32 { 10 }
fn default_sparring_yard_inner_h() -> i32 { 10 }
fn default_fence_model() -> String { "wood_fence".to_string() }
fn default_signpost_model() -> String { "road_signpost".to_string() }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CampaignVillageConfig {
    pub width: u32,
    pub height: u32,
    pub max_attempts: u32,
    pub region_id: String,
    pub region_name: String,
    pub gate_label: String,
    pub return_portal_label: String,
    pub quest_giver_role: String,
    pub shopkeeper_role: String,
    pub healer_role: String,
    pub watchman_role: String,
    #[serde(default)]
    pub bridge_tollkeeper_role: Option<String>,
    #[serde(default)]
    pub bridge_guard_role: Option<String>,
    #[serde(default)]
    pub bridge_toll_flag: Option<String>,
    pub quest_hall_name: String,
    pub smithy_front_name: String,
    pub smithy_backroom_name: String,
    pub smithy_alley_name: String,
    pub apothecary_name: String,
    #[serde(default = "default_sparring_yard_name")]
    pub sparring_yard_name: String,
    pub filler_names: Vec<String>,
    pub gate_x_min: i32,
    pub gate_x_max: i32,
    #[serde(default = "default_approach_road_buffer_min")]
    pub approach_road_buffer_min: i32,
    #[serde(default = "default_approach_road_buffer_max")]
    pub approach_road_buffer_max: i32,
    #[serde(default = "default_road_lane_width")]
    pub road_lane_width: i32,
    #[serde(default = "default_building_pad_north")]
    pub building_pad_north: i32,
    #[serde(default = "default_building_pad_south")]
    pub building_pad_south: i32,
    #[serde(default = "default_building_pad_west")]
    pub building_pad_west: i32,
    #[serde(default = "default_building_pad_east")]
    pub building_pad_east: i32,
    #[serde(default = "default_yard_depth_front")]
    pub yard_depth_front: i32,
    pub square_w_min: i32,
    pub square_w_max: i32,
    pub square_h_min: i32,
    pub square_h_max: i32,
    #[serde(default = "default_sparring_yard_inner_w")]
    pub sparring_yard_inner_w: i32,
    #[serde(default = "default_sparring_yard_inner_h")]
    pub sparring_yard_inner_h: i32,
    pub filler_building_min: usize,
    pub filler_building_max: usize,
    pub smithy_backroom_lock_dc_min: u32,
    pub smithy_backroom_lock_dc_max: u32,
    pub smithy_backroom_loot_min: usize,
    pub smithy_backroom_loot_max: usize,
    pub smithy_front_display_min: usize,
    pub smithy_front_display_max: usize,
    pub shop_stock_extra_min: usize,
    pub shop_stock_extra_max: usize,
    pub heavy_strength_min: u8,
    pub low_noise_armour_max: i32,
    pub street_lamp_min: usize,
    pub street_lamp_max: usize,
    pub street_lamp_radius: f32,
    pub street_lamp_alley_buffer: f32,
    pub indoor_lamp_radius: f32,
    pub smithy_front_lamp_radius: f32,
    pub watchman_waypoints_min: usize,
    pub watchman_waypoints_max: usize,
    pub watchman_min_waypoint_spacing: u32,
    pub tree_count_min: usize,
    pub tree_count_max: usize,
    pub decor_prop_count_min: usize,
    pub decor_prop_count_max: usize,
    pub roof_model: String,
    pub gate_arch_model: String,
    pub lamp_model: String,
    pub smithy_lamp_model: String,
    pub well_model: String,
    pub bed_model: String,
    pub table_model: String,
    pub chest_model: String,
    pub anvil_model: String,
    pub barrel_model: String,
    #[serde(default = "default_fence_model")]
    pub fence_model: String,
    #[serde(default = "default_signpost_model")]
    pub signpost_model: String,
    pub tree_models: Vec<String>,
    pub decor_models: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverworldLocationDef {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub kind: String,
    pub zone_id: crate::grid::ZoneId,
    pub x: f32,
    pub y: f32,
    pub landmark_style: String,
    pub description: String,
    #[serde(default)]
    pub danger_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverworldRouteDef {
    pub from: String,
    pub to: String,
    pub road_name: String,
    pub distance_leagues: u32,
    pub travel_ticks: u64,
    pub travel_hours_label: String,
    #[serde(default)]
    pub waypoints: Vec<[f32; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverworldFeatureDef {
    pub kind: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub label_pos: Option<[f32; 2]>,
    #[serde(default)]
    pub points: Vec<[f32; 2]>,
}

fn default_ticks_per_hour() -> u64 {
    100
}

fn default_start_hour() -> u32 {
    8
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverworldConfig {
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub parchment_seed: u64,
    #[serde(default = "default_ticks_per_hour")]
    pub ticks_per_hour: u64,
    #[serde(default = "default_start_hour")]
    pub start_hour: u32,
    pub locations: Vec<OverworldLocationDef>,
    #[serde(default)]
    pub routes: Vec<OverworldRouteDef>,
    #[serde(default)]
    pub features: Vec<OverworldFeatureDef>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OverworldResolvedRoute {
    pub travel_ticks: u64,
    pub distance_leagues: u32,
    pub road_name: String,
    pub travel_hours_label: String,
    pub waypoints: Vec<[f32; 2]>,
}

impl OverworldConfig {
    pub fn find_location(&self, id: &str) -> Option<&OverworldLocationDef> {
        self.locations.iter().find(|loc| loc.id == id)
    }

    pub fn location_for_zone(&self, zone: crate::grid::ZoneId) -> Option<&OverworldLocationDef> {
        self.locations.iter().find(|loc| loc.zone_id == zone)
    }

    /// Deterministically resolves the shortest route between `from_id` and `to_id`
    /// over the undirected `routes` graph (scales cleanly from 2 to N locations).
    pub fn find_route(&self, from_id: &str, to_id: &str) -> Option<OverworldResolvedRoute> {
        if from_id == to_id {
            let loc = self.find_location(from_id)?;
            return Some(OverworldResolvedRoute {
                travel_ticks: 0,
                distance_leagues: 0,
                road_name: String::new(),
                travel_hours_label: "0m".to_string(),
                waypoints: vec![[loc.x, loc.y]],
            });
        }
        // Direct route check first (fast path + preserves exact road_name/label/waypoints)
        for r in &self.routes {
            if r.from == from_id && r.to == to_id {
                return Some(OverworldResolvedRoute {
                    travel_ticks: r.travel_ticks,
                    distance_leagues: r.distance_leagues,
                    road_name: r.road_name.clone(),
                    travel_hours_label: r.travel_hours_label.clone(),
                    waypoints: r.waypoints.clone(),
                });
            }
            if r.to == from_id && r.from == to_id {
                let mut rev = r.waypoints.clone();
                rev.reverse();
                return Some(OverworldResolvedRoute {
                    travel_ticks: r.travel_ticks,
                    distance_leagues: r.distance_leagues,
                    road_name: r.road_name.clone(),
                    travel_hours_label: r.travel_hours_label.clone(),
                    waypoints: rev,
                });
            }
        }
        // General deterministic Dijkstra for multi-hop future overworlds
        let mut best_cost: BTreeMap<String, u64> = BTreeMap::new();
        let mut prev: BTreeMap<String, (String, usize, bool)> = BTreeMap::new();
        let mut unvisited: BTreeMap<String, u64> = BTreeMap::new();
        best_cost.insert(from_id.to_string(), 0);
        unvisited.insert(from_id.to_string(), 0);

        while !unvisited.is_empty() {
            let cur = unvisited
                .iter()
                .min_by(|a, b| a.1.cmp(b.1).then_with(|| a.0.cmp(b.0)))
                .map(|(k, &v)| (k.clone(), v))?;
            unvisited.remove(&cur.0);
            if cur.0 == to_id {
                break;
            }
            for (idx, r) in self.routes.iter().enumerate() {
                let (next_id, reversed) = if r.from == cur.0 {
                    (&r.to, false)
                } else if r.to == cur.0 {
                    (&r.from, true)
                } else {
                    continue;
                };
                let cand = cur.1.saturating_add(r.travel_ticks);
                if cand < *best_cost.get(next_id).unwrap_or(&u64::MAX) {
                    best_cost.insert(next_id.clone(), cand);
                    prev.insert(next_id.clone(), (cur.0.clone(), idx, reversed));
                    unvisited.insert(next_id.clone(), cand);
                }
            }
        }
        let total_ticks = *best_cost.get(to_id)?;
        let mut hops: Vec<(usize, bool)> = Vec::new();
        let mut cur = to_id.to_string();
        while cur != from_id {
            let (p, idx, rev) = prev.get(&cur)?.clone();
            hops.push((idx, rev));
            cur = p;
        }
        hops.reverse();
        let mut total_leagues = 0u32;
        let mut waypoints: Vec<[f32; 2]> = Vec::new();
        let mut road_names: Vec<String> = Vec::new();
        for (idx, rev) in hops {
            let r = &self.routes[idx];
            total_leagues = total_leagues.saturating_add(r.distance_leagues);
            if !road_names.contains(&r.road_name) {
                road_names.push(r.road_name.clone());
            }
            let mut pts = r.waypoints.clone();
            if rev {
                pts.reverse();
            }
            for pt in pts {
                if waypoints.last() != Some(&pt) {
                    waypoints.push(pt);
                }
            }
        }
        let tph = self.ticks_per_hour.max(1);
        let mins = (total_ticks * 60) / tph;
        let hrs = mins / 60;
        let rem_m = mins % 60;
        let travel_hours_label = if rem_m == 0 {
            format!("{hrs}h")
        } else {
            format!("{hrs}h {rem_m:02}m")
        };
        Some(OverworldResolvedRoute {
            travel_ticks: total_ticks,
            distance_leagues: total_leagues,
            road_name: road_names.join(" -> "),
            travel_hours_label,
            waypoints,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DungeonSurfaceRectDef {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub surface: crate::grid::TileSurface,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DungeonRoomDef {
    pub id: String,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    #[serde(default)]
    pub is_safe_room: bool,
    #[serde(default)]
    pub outdoor: bool,
}

impl DungeonRoomDef {
    pub fn contains(&self, tx: i32, ty: i32) -> bool {
        tx >= self.x
            && tx < self.x + self.w as i32
            && ty >= self.y
            && ty < self.y + self.h as i32
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DungeonDoorDef {
    pub door_id: u32,
    pub tiles: Vec<[i32; 2]>,
    #[serde(default)]
    pub open: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub lock_dc: u32,
    #[serde(default)]
    pub key_tag: Option<String>,
    pub hp: i32,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DungeonActorSpawnDef {
    pub role: String,
    pub pos: [i32; 2],
    pub facing: [i32; 2],
    #[serde(default)]
    pub faction: Option<String>,
    #[serde(default)]
    pub disposition: Option<Disposition>,
    #[serde(default)]
    pub patrol_waypoints: Vec<[i32; 2]>,
    #[serde(default)]
    pub key_drop_item_id: Option<String>,
    #[serde(default)]
    pub key_drop_name: Option<String>,
    #[serde(default)]
    pub key_drop_tag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DungeonLootSpawnDef {
    pub pos: [i32; 2],
    pub item_id: String,
    #[serde(default)]
    pub custom_name: Option<String>,
    #[serde(default)]
    pub quest_tag: Option<String>,
    #[serde(default)]
    pub owner_id: Option<u64>,
}

fn default_distraction_volume() -> u32 {
    100
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DungeonPropSpawnDef {
    pub pos: [i32; 2],
    pub tile_model_id: String,
    #[serde(default)]
    pub yaw_deg: f32,
    #[serde(default)]
    pub solid: bool,
    #[serde(default)]
    pub light_radius: f32,
    #[serde(default)]
    pub distractible: bool,
    #[serde(default)]
    pub distraction_noise_radius: u32,
    #[serde(default = "default_distraction_volume")]
    pub distraction_volume: u32,
    #[serde(default)]
    pub distraction_label: Option<String>,
    #[serde(default)]
    pub extinguishable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DungeonConfig {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub player_spawn: [i32; 2],
    pub player_facing: [i32; 2],
    pub goal_tag: String,
    pub goal_item_id: String,
    pub goal_pos: [i32; 2],
    pub goal_pedestal_pos: [i32; 2],
    pub rooms: Vec<DungeonRoomDef>,
    #[serde(default)]
    pub carved_rects: Vec<[i32; 4]>,
    #[serde(default)]
    pub wall_tiles: Vec<[i32; 2]>,
    #[serde(default)]
    pub pillar_tiles: Vec<[i32; 2]>,
    #[serde(default)]
    pub grate_tiles: Vec<[i32; 2]>,
    #[serde(default)]
    pub rubble_tiles: Vec<[i32; 2]>,
    #[serde(default)]
    pub shadow_rects: Vec<[i32; 4]>,
    #[serde(default)]
    pub surface_rects: Vec<DungeonSurfaceRectDef>,
    #[serde(default)]
    pub doors: Vec<DungeonDoorDef>,
    #[serde(default)]
    pub actor_spawns: Vec<DungeonActorSpawnDef>,
    #[serde(default)]
    pub loot_spawns: Vec<DungeonLootSpawnDef>,
    #[serde(default)]
    pub prop_spawns: Vec<DungeonPropSpawnDef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PatronEffectKind {
    Blessing,
    Curse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PatronVowKind {
    NoMortalBlood,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatronVowRule {
    pub kind: PatronVowKind,
    #[serde(default)]
    pub exempt_roles: Vec<String>,
    #[serde(default)]
    pub exempt_factions: Vec<String>,
    #[serde(default)]
    pub exempt_models: Vec<String>,
    pub curse_effect_id: String,
    #[serde(default)]
    pub violation_message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatronEffectDef {
    pub id: String,
    pub patron_id: String,
    pub name: String,
    #[serde(default)]
    pub short_badge: String,
    pub kind: PatronEffectKind,
    #[serde(default)]
    pub color_hex: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub skill_bonuses: BTreeMap<SkillKind, i32>,
    #[serde(default)]
    pub replaces_effects: Vec<String>,
    #[serde(default)]
    pub vow: Option<PatronVowRule>,
}

#[derive(Debug, Deserialize)]
struct PatronEffectsFile {
    #[serde(default)]
    effects: Vec<PatronEffectDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShrineExitPortalDef {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShrineRectDef {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShrineAltarDef {
    pub x: i32,
    pub y: i32,
    pub tile_model_id: String,
    pub dialogue_id: String,
    pub interact_label: String,
    #[serde(default)]
    pub light_radius: f32,
    #[serde(default)]
    pub cursed_light_radius: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShrinePropDef {
    pub x: i32,
    pub y: i32,
    pub tile_model_id: String,
    #[serde(default)]
    pub light_radius: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShrineTileDef {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShrineTreeDef {
    pub x: i32,
    pub y: i32,
    pub tile_model_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShrineConfig {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub player_spawn: [i32; 2],
    pub return_portal_label: String,
    pub exit_portal: ShrineExitPortalDef,
    pub sanctuary_rect: ShrineRectDef,
    pub altar: ShrineAltarDef,
    #[serde(default)]
    pub props: Vec<ShrinePropDef>,
    #[serde(default)]
    pub pillars: Vec<ShrineTileDef>,
    #[serde(default)]
    pub rubble: Vec<ShrineTileDef>,
    #[serde(default)]
    pub trees: Vec<ShrineTreeDef>,
}

/// Central immutable data registry loaded exclusively from `data/*.toml` and `data/models/*.json`.
#[derive(Debug, Clone)]
pub struct ContentRegistry {
    pub materials: BTreeMap<String, MaterialDef>,
    pub armour: BTreeMap<String, ArmourDef>,
    pub accessories: BTreeMap<String, AccessoryDef>,
    pub weapons: BTreeMap<String, WeaponDef>,
    pub consumables: BTreeMap<String, ConsumableDef>,
    pub ammo: BTreeMap<String, AmmoDef>,
    pub keys: BTreeMap<String, KeyDef>,
    pub stances: BTreeMap<String, StanceDef>,
    pub creatures: BTreeMap<String, CreatureDef>,
    pub quests: BTreeMap<String, QuestDef>,
    pub dialogues: BTreeMap<String, DialogueDef>,
    pub patron_effects: BTreeMap<String, PatronEffectDef>,
    pub model_anatomies: BTreeMap<String, (Vec<HitZone>, Vec<EquipSocket>)>,
    pub tile_theme: TileThemeDef,
    pub combat: CombatRules,
    pub overworld: OverworldConfig,
    pub dungeon: DungeonConfig,
    pub shrine: ShrineConfig,
    pub village_gen: CampaignVillageConfig,
    pub progression: ProgressionConfig,
    pub magic: MagicConfig,
}

pub struct ContentSources<'a> {
    pub materials: &'a str,
    pub armour: &'a str,
    pub accessories: &'a str,
    pub weapons: &'a str,
    pub consumables: &'a str,
    pub ammo: &'a str,
    pub stances: &'a str,
    pub creatures: &'a str,
    pub tiles: &'a str,
    pub quests: &'a str,
    pub dialogues: &'a str,
    pub combat: &'a str,
    pub overworld: &'a str,
    pub dungeon: &'a str,
    pub village_gen: &'a str,
    pub progression: &'a str,
    pub magic: &'a str,
    pub blessings: &'a str,
    pub shrine: &'a str,
    pub models: &'a [(&'a str, &'a str)],
}

impl ContentRegistry {
    pub fn load_from_dir(dir: &Path) -> Result<Self, String> {
        let mat_txt = fs::read_to_string(dir.join("materials.toml"))
            .map_err(|e| format!("Failed reading materials.toml: {e}"))?;
        let arm_txt = fs::read_to_string(dir.join("armour.toml"))
            .map_err(|e| format!("Failed reading armour.toml: {e}"))?;
        let acc_txt = fs::read_to_string(dir.join("accessories.toml"))
            .map_err(|e| format!("Failed reading accessories.toml: {e}"))?;
        let wep_txt = fs::read_to_string(dir.join("weapons.toml"))
            .map_err(|e| format!("Failed reading weapons.toml: {e}"))?;
        let con_txt = fs::read_to_string(dir.join("consumables.toml"))
            .map_err(|e| format!("Failed reading consumables.toml: {e}"))?;
        let ammo_txt = fs::read_to_string(dir.join("ammo.toml"))
            .map_err(|e| format!("Failed reading ammo.toml: {e}"))?;
        let stn_txt = fs::read_to_string(dir.join("stances.toml"))
            .map_err(|e| format!("Failed reading stances.toml: {e}"))?;
        let cre_txt = fs::read_to_string(dir.join("creatures.toml"))
            .map_err(|e| format!("Failed reading creatures.toml: {e}"))?;
        let tiles_txt = fs::read_to_string(dir.join("tiles.toml"))
            .map_err(|e| format!("Failed reading tiles.toml: {e}"))?;
        let quests_txt = fs::read_to_string(dir.join("quests.toml"))
            .map_err(|e| format!("Failed reading quests.toml: {e}"))?;
        let dialogues_txt = fs::read_to_string(dir.join("dialogues.toml"))
            .map_err(|e| format!("Failed reading dialogues.toml: {e}"))?;
        let combat_txt = fs::read_to_string(dir.join("combat.toml"))
            .map_err(|e| format!("Failed reading combat.toml: {e}"))?;
        let overworld_txt = fs::read_to_string(dir.join("overworld.toml"))
            .map_err(|e| format!("Failed reading overworld.toml: {e}"))?;
        let dungeon_txt = fs::read_to_string(dir.join("dungeon.toml"))
            .map_err(|e| format!("Failed reading dungeon.toml: {e}"))?;
        let village_gen_txt = fs::read_to_string(dir.join("village_gen.toml"))
            .map_err(|e| format!("Failed reading village_gen.toml: {e}"))?;
        let progression_txt = fs::read_to_string(dir.join("progression.toml"))
            .map_err(|e| format!("Failed reading progression.toml: {e}"))?;
        let magic_txt = fs::read_to_string(dir.join("magic.toml"))
            .map_err(|e| format!("Failed reading magic.toml: {e}"))?;
        let blessings_txt = fs::read_to_string(dir.join("blessings.toml"))
            .map_err(|e| format!("Failed reading blessings.toml: {e}"))?;
        let shrine_txt = fs::read_to_string(dir.join("shrine.toml"))
            .map_err(|e| format!("Failed reading shrine.toml: {e}"))?;

        let models_dir = dir.join("models");
        let entries = fs::read_dir(&models_dir)
            .map_err(|e| format!("Failed reading models dir {}: {e}", models_dir.display()))?;
        let mut model_paths = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| format!("Failed reading models dir entry: {e}"))?;
            let p = entry.path();
            if p.extension().and_then(|s| s.to_str()) == Some("json") {
                model_paths.push(p);
            }
        }
        model_paths.sort();
        let mut model_files = Vec::with_capacity(model_paths.len());
        for path in model_paths {
            let text = fs::read_to_string(&path)
                .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
            let label = path.display().to_string();
            model_files.push((label, text));
        }
        let model_refs: Vec<(&str, &str)> = model_files
            .iter()
            .map(|(l, t)| (l.as_str(), t.as_str()))
            .collect();

        Self::load_from_sources(&ContentSources {
            materials: &mat_txt,
            armour: &arm_txt,
            accessories: &acc_txt,
            weapons: &wep_txt,
            consumables: &con_txt,
            ammo: &ammo_txt,
            stances: &stn_txt,
            creatures: &cre_txt,
            tiles: &tiles_txt,
            quests: &quests_txt,
            dialogues: &dialogues_txt,
            combat: &combat_txt,
            overworld: &overworld_txt,
            dungeon: &dungeon_txt,
            village_gen: &village_gen_txt,
            progression: &progression_txt,
            magic: &magic_txt,
            blessings: &blessings_txt,
            shrine: &shrine_txt,
            models: &model_refs,
        })
    }

    pub fn load_from_sources(src: &ContentSources<'_>) -> Result<Self, String> {
        let mat_file: MaterialsFile =
            toml::from_str(src.materials).map_err(|e| format!("Invalid materials.toml: {e}"))?;
        let arm_file: ArmourFile =
            toml::from_str(src.armour).map_err(|e| format!("Invalid armour.toml: {e}"))?;
        let acc_file: AccessoriesFile =
            toml::from_str(src.accessories).map_err(|e| format!("Invalid accessories.toml: {e}"))?;
        let wep_file: WeaponsFile =
            toml::from_str(src.weapons).map_err(|e| format!("Invalid weapons.toml: {e}"))?;
        let con_file: ConsumablesFile =
            toml::from_str(src.consumables).map_err(|e| format!("Invalid consumables.toml: {e}"))?;
        let ammo_file: AmmoFile =
            toml::from_str(src.ammo).map_err(|e| format!("Invalid ammo.toml: {e}"))?;
        let stn_file: StancesFile =
            toml::from_str(src.stances).map_err(|e| format!("Invalid stances.toml: {e}"))?;
        let cre_file: CreaturesFile =
            toml::from_str(src.creatures).map_err(|e| format!("Invalid creatures.toml: {e}"))?;
        let tile_theme: TileThemeDef =
            toml::from_str(src.tiles).map_err(|e| format!("Invalid tiles.toml: {e}"))?;
        let quests_file: QuestsFile =
            toml::from_str(src.quests).map_err(|e| format!("Invalid quests.toml: {e}"))?;
        let dialogues_file: DialoguesFile =
            toml::from_str(src.dialogues).map_err(|e| format!("Invalid dialogues.toml: {e}"))?;
        let combat: CombatRules =
            toml::from_str(src.combat).map_err(|e| format!("Invalid combat.toml: {e}"))?;
        let overworld: OverworldConfig =
            toml::from_str(src.overworld).map_err(|e| format!("Invalid overworld.toml: {e}"))?;
        let dungeon: DungeonConfig =
            toml::from_str(src.dungeon).map_err(|e| format!("Invalid dungeon.toml: {e}"))?;
        let village_gen: CampaignVillageConfig = toml::from_str(src.village_gen)
            .map_err(|e| format!("Invalid village_gen.toml: {e}"))?;
        let progression: ProgressionConfig = toml::from_str(src.progression)
            .map_err(|e| format!("Invalid progression.toml: {e}"))?;
        let magic: MagicConfig =
            toml::from_str(src.magic).map_err(|e| format!("Invalid magic.toml: {e}"))?;
        let blessings_file: PatronEffectsFile =
            toml::from_str(src.blessings).map_err(|e| format!("Invalid blessings.toml: {e}"))?;
        let shrine: ShrineConfig =
            toml::from_str(src.shrine).map_err(|e| format!("Invalid shrine.toml: {e}"))?;

        let mut model_anatomies = BTreeMap::new();
        for &(label, text) in src.models {
            let bp: ModelBlueprint = from_json_str(text)
                .map_err(|e| format!("Invalid JSON in {label}: {e}"))?;
            validate_blueprint(&bp)?;
            let anatomy = bp.derive_anatomy()?;
            model_anatomies.insert(bp.id, anatomy);
        }

        fn insert_unique<V>(
            map: &mut BTreeMap<String, V>,
            key: String,
            val: V,
            kind: &str,
        ) -> Result<(), String> {
            if map.insert(key.clone(), val).is_some() {
                return Err(format!("Duplicate {kind} id '{key}'"));
            }
            Ok(())
        }

        let mut materials = BTreeMap::new();
        for m in mat_file.materials {
            insert_unique(&mut materials, m.id.clone(), m, "material")?;
        }
        let mut armour = BTreeMap::new();
        for a in arm_file.armour {
            insert_unique(&mut armour, a.id.clone(), a, "armour")?;
        }
        let mut accessories = BTreeMap::new();
        for a in acc_file.accessories {
            insert_unique(&mut accessories, a.id.clone(), a, "accessory")?;
        }
        let mut weapons = BTreeMap::new();
        for w in wep_file.weapons {
            insert_unique(&mut weapons, w.id.clone(), w, "weapon")?;
        }
        let mut consumables = BTreeMap::new();
        for c in con_file.consumables {
            insert_unique(&mut consumables, c.id.clone(), c, "consumable")?;
        }
        let mut keys = BTreeMap::new();
        for k in con_file.keys {
            insert_unique(&mut keys, k.id.clone(), k, "key")?;
        }
        let mut ammo = BTreeMap::new();
        for a in ammo_file.ammo {
            insert_unique(&mut ammo, a.id.clone(), a, "ammo")?;
        }
        let mut stances = BTreeMap::new();
        for s in stn_file.stances {
            insert_unique(&mut stances, s.id.clone(), s, "stance")?;
        }
        let mut creatures = BTreeMap::new();
        for c in cre_file.creatures {
            insert_unique(&mut creatures, c.id.clone(), c, "creature")?;
        }
        let mut quests = BTreeMap::new();
        for q in quests_file.quests {
            insert_unique(&mut quests, q.id.clone(), q, "quest")?;
        }
        let mut dialogues = BTreeMap::new();
        for d in dialogues_file.dialogues {
            insert_unique(&mut dialogues, d.id.clone(), d, "dialogue")?;
        }
        let mut patron_effects = BTreeMap::new();
        for eff in blessings_file.effects {
            insert_unique(&mut patron_effects, eff.id.clone(), eff, "patron_effect")?;
        }

        let reg = Self {
            materials,
            armour,
            accessories,
            weapons,
            consumables,
            ammo,
            keys,
            stances,
            creatures,
            quests,
            dialogues,
            patron_effects,
            model_anatomies,
            tile_theme,
            combat,
            overworld,
            dungeon,
            shrine,
            village_gen,
            progression,
            magic,
        };
        reg.validate()?;
        Ok(reg)
    }

    fn validate(&self) -> Result<(), String> {
        let cr = &self.combat;
        if cr.parry_stagger_ticks == 0 || cr.interrupt_flinch_ticks == 0 {
            return Err(
                "combat.toml: parry_stagger_ticks and interrupt_flinch_ticks must be > 0".into(),
            );
        }
        if cr.equip_load_light_max_g == 0
            || cr.equip_load_medium_max_g <= cr.equip_load_light_max_g
        {
            return Err(
                "combat.toml: equip_load_light_max_g must be > 0 and < equip_load_medium_max_g"
                    .into(),
            );
        }
        if cr.dive_light_ticks == 0
            || cr.dive_medium_ticks == 0
            || cr.dive_heavy_ticks == 0
            || cr.stand_up_light_ticks == 0
            || cr.stand_up_medium_ticks == 0
            || cr.stand_up_heavy_ticks == 0
        {
            return Err("combat.toml: dive and stand_up ticks must all be > 0".into());
        }
        if !(0.05..=0.80).contains(&cr.winded_stamina_ratio)
            || !(0.10..=1.0).contains(&cr.opening_armour_res_mult)
            || cr.prone_damage_mult < 1.0
        {
            return Err("combat.toml: invalid winded / opening / prone multipliers".into());
        }
        for w in self.weapons.values() {
            if !(0.0..=0.95).contains(&w.armour_pierce_pct) {
                return Err(format!(
                    "weapons.toml: weapon '{}' armour_pierce_pct must be in 0.0..=0.95",
                    w.id
                ));
            }
        }
        self.validate_magic()?;
        if self.overworld.locations.is_empty() {
            return Err("overworld.toml must define at least one location".into());
        }
        let mut ow_ids = std::collections::BTreeSet::new();
        for loc in &self.overworld.locations {
            if !ow_ids.insert(loc.id.as_str()) {
                return Err(format!("overworld.toml: duplicate location id '{}'", loc.id));
            }
            if !(0.0..=1.0).contains(&loc.x) || !(0.0..=1.0).contains(&loc.y) {
                return Err(format!(
                    "overworld.toml: location '{}' coords ({}, {}) must be in 0..=1",
                    loc.id, loc.x, loc.y
                ));
            }
        }
        for route in &self.overworld.routes {
            if !ow_ids.contains(route.from.as_str()) {
                return Err(format!(
                    "overworld.toml: route references unknown from location '{}'",
                    route.from
                ));
            }
            if !ow_ids.contains(route.to.as_str()) {
                return Err(format!(
                    "overworld.toml: route references unknown to location '{}'",
                    route.to
                ));
            }
            if route.travel_ticks == 0 {
                return Err(format!(
                    "overworld.toml: route '{}' -> '{}' must have travel_ticks > 0",
                    route.from, route.to
                ));
            }
        }
        for eff in self.patron_effects.values() {
            for rep in &eff.replaces_effects {
                if !self.patron_effects.contains_key(rep) {
                    return Err(format!(
                        "blessings.toml: effect '{}' replaces unknown effect '{}'",
                        eff.id, rep
                    ));
                }
            }
            if let Some(vow) = &eff.vow {
                if !self.patron_effects.contains_key(&vow.curse_effect_id) {
                    return Err(format!(
                        "blessings.toml: effect '{}' vow references unknown curse_effect_id '{}'",
                        eff.id, vow.curse_effect_id
                    ));
                }
            }
        }
        if !self.dialogues.contains_key(&self.shrine.altar.dialogue_id) {
            return Err(format!(
                "shrine.toml: altar references unknown dialogue_id '{}'",
                self.shrine.altar.dialogue_id
            ));
        }
        for a in self.armour.values() {
            if !self.materials.contains_key(&a.default_material) {
                return Err(format!(
                    "Armour '{}' references unknown material '{}'",
                    a.id, a.default_material
                ));
            }
            if !(0.0..=1.0).contains(&a.blunt_transmission) {
                return Err(format!(
                    "Armour '{}' blunt_transmission must be within 0..=1",
                    a.id
                ));
            }
            if a.grid_w == 0 || a.grid_h == 0 {
                return Err(format!(
                    "Armour '{}' must have grid_w >= 1 and grid_h >= 1",
                    a.id
                ));
            }
        }
        for a in self.accessories.values() {
            if !self.materials.contains_key(&a.material_id) {
                return Err(format!(
                    "Accessory '{}' references unknown material '{}'",
                    a.id, a.material_id
                ));
            }
            if a.grid_w == 0 || a.grid_h == 0 {
                return Err(format!(
                    "Accessory '{}' must have grid_w >= 1 and grid_h >= 1",
                    a.id
                ));
            }
            if self.armour.contains_key(&a.id)
                || self.weapons.contains_key(&a.id)
                || self.consumables.contains_key(&a.id)
            {
                return Err(format!("Accessory '{}' duplicates another item id", a.id));
            }
        }
        for w in self.weapons.values() {
            if !self.materials.contains_key(&w.default_material) {
                return Err(format!(
                    "Weapon '{}' references unknown material '{}'",
                    w.id, w.default_material
                ));
            }
            if w.grid_w == 0 || w.grid_h == 0 {
                return Err(format!(
                    "Weapon '{}' must have grid_w >= 1 and grid_h >= 1",
                    w.id
                ));
            }
            if let Some(ref at) = w.ammo_type {
                if !self.ammo.values().any(|a| a.ammo_type == *at) {
                    return Err(format!(
                        "Weapon '{}' requires ammo_type '{}' but no matching ammo is defined",
                        w.id, at
                    ));
                }
            }
        }
        for c in self.consumables.values() {
            if !self.materials.contains_key(&c.default_material) {
                return Err(format!(
                    "Consumable '{}' references unknown material '{}'",
                    c.id, c.default_material
                ));
            }
            if c.use_ticks == 0 {
                return Err(format!("Consumable '{}' must have use_ticks > 0", c.id));
            }
            if c.grid_w == 0 || c.grid_h == 0 {
                return Err(format!(
                    "Consumable '{}' must have grid_w >= 1 and grid_h >= 1",
                    c.id
                ));
            }
        }
        for a in self.ammo.values() {
            if !self.materials.contains_key(&a.default_material) {
                return Err(format!(
                    "Ammo '{}' references unknown material '{}'",
                    a.id, a.default_material
                ));
            }
            if a.grid_w == 0 || a.grid_h == 0 {
                return Err(format!(
                    "Ammo '{}' must have grid_w >= 1 and grid_h >= 1",
                    a.id
                ));
            }
            if a.bundle_size == 0 || a.max_stack == 0 {
                return Err(format!(
                    "Ammo '{}' must have bundle_size >= 1 and max_stack >= 1",
                    a.id
                ));
            }
            if a.bundle_size > a.max_stack {
                return Err(format!(
                    "Ammo '{}' bundle_size ({}) cannot exceed max_stack ({})",
                    a.id, a.bundle_size, a.max_stack
                ));
            }
            if self.armour.contains_key(&a.id)
                || self.accessories.contains_key(&a.id)
                || self.weapons.contains_key(&a.id)
                || self.consumables.contains_key(&a.id)
            {
                return Err(format!("Ammo '{}' duplicates another item id", a.id));
            }
        }
        for k in self.keys.values() {
            if !self.materials.contains_key(&k.default_material) {
                return Err(format!(
                    "Key '{}' references unknown material '{}'",
                    k.id, k.default_material
                ));
            }
            if self.armour.contains_key(&k.id)
                || self.accessories.contains_key(&k.id)
                || self.weapons.contains_key(&k.id)
                || self.consumables.contains_key(&k.id)
                || self.ammo.contains_key(&k.id)
            {
                return Err(format!("Key '{}' duplicates another item id", k.id));
            }
        }
        for c in self.creatures.values() {
            if !(1..=100).contains(&c.combat_skill) {
                return Err(format!(
                    "Creature '{}' combat_skill must be within 1..=100",
                    c.id
                ));
            }
            for (skill_name, val) in [
                ("might_skill", c.might_skill),
                ("stealth_skill", c.stealth_skill),
                ("persuasion_skill", c.persuasion_skill),
                ("perception_skill", c.perception_skill),
            ] {
                if !(1..=100).contains(&val) {
                    return Err(format!(
                        "Creature '{}' {skill_name} must be within 1..=100",
                        c.id
                    ));
                }
            }
            if !(0.0..=1.0).contains(&c.aggression) {
                return Err(format!(
                    "Creature '{}' aggression must be within 0..=1",
                    c.id
                ));
            }
            if !self.model_anatomies.contains_key(&c.model_id) {
                return Err(format!(
                    "Creature '{}' references unknown model_id '{}'",
                    c.id, c.model_id
                ));
            }
            if !self.stances.contains_key(&c.default_stance) {
                return Err(format!(
                    "Creature '{}' references unknown stance '{}'",
                    c.id, c.default_stance
                ));
            }
            if let Some(mh) = &c.main_hand {
                if !self.weapons.contains_key(mh) {
                    return Err(format!(
                        "Creature '{}' references unknown main_hand '{}'",
                        c.id, mh
                    ));
                }
            }
            if let Some(oh) = &c.off_hand {
                if !self.weapons.contains_key(oh) {
                    return Err(format!(
                        "Creature '{}' references unknown off_hand '{}'",
                        c.id, oh
                    ));
                }
            }
            let mut used_zones = Vec::new();
            for arm_id in &c.equipped_armour {
                let Some(adef) = self.armour.get(arm_id) else {
                    return Err(format!(
                        "Creature '{}' references unknown armour '{}'",
                        c.id, arm_id
                    ));
                };
                if used_zones.contains(&adef.zone) {
                    return Err(format!(
                        "Creature '{}' equips more than one armour item in zone {:?}",
                        c.id, adef.zone
                    ));
                }
                used_zones.push(adef.zone);
            }
            for acc_id in &c.equipped_accessories {
                if !self.accessories.contains_key(acc_id) {
                    return Err(format!(
                        "Creature '{}' references unknown accessory '{}'",
                        c.id, acc_id
                    ));
                }
            }
            for item_id in &c.inventory_items {
                if !self.has_item_def(item_id) {
                    return Err(format!(
                        "Creature '{}' references unknown inventory item '{}'",
                        c.id, item_id
                    ));
                }
            }
            if let Some(dlg_id) = &c.dialogue_id {
                if !self.dialogues.contains_key(dlg_id) {
                    return Err(format!(
                        "Creature '{}' references unknown dialogue '{}'",
                        c.id, dlg_id
                    ));
                }
            }
        }
        for q in self.quests.values() {
            if !self.has_item_def(&q.target_item_id) {
                return Err(format!(
                    "Quest '{}' references unknown target_item_id '{}'",
                    q.id, q.target_item_id
                ));
            }
            if !self.has_item_def(&q.reward_item_id) {
                return Err(format!(
                    "Quest '{}' references unknown reward_item_id '{}'",
                    q.id, q.reward_item_id
                ));
            }
        }
        for d in self.dialogues.values() {
            if d.nodes.is_empty() {
                return Err(format!("Dialogue '{}' must have at least one node", d.id));
            }
            for node in &d.nodes {
                if let Some(cond) = &node.entry_condition {
                    self.validate_dialogue_condition(&d.id, cond)?;
                }
                let mut seen_choice_ids = std::collections::BTreeSet::new();
                for ch in &node.choices {
                    if !seen_choice_ids.insert(ch.id.as_str()) {
                        return Err(format!(
                            "Dialogue '{}' node '{}' has duplicate choice id '{}'",
                            d.id, node.id, ch.id
                        ));
                    }
                    if let Some(next_id) = &ch.next_node {
                        if d.find_node(next_id).is_none() {
                            return Err(format!(
                                "Dialogue '{}' choice '{}' references unknown next_node '{}'",
                                d.id, ch.id, next_id
                            ));
                        }
                    }
                    if let Some(cond) = &ch.condition {
                        self.validate_dialogue_condition(&d.id, cond)?;
                    }
                    if let Some(eff) = &ch.effect {
                        self.validate_dialogue_effect(&d.id, &ch.id, eff)?;
                    }
                    if let Some(check) = &ch.skill_check {
                        if d.find_node(&check.fail_node).is_none() {
                            return Err(format!(
                                "Dialogue '{}' choice '{}' skill_check references unknown fail_node '{}'",
                                d.id, ch.id, check.fail_node
                            ));
                        }
                        if let Some(fe) = &check.fail_effect {
                            self.validate_dialogue_effect(&d.id, &ch.id, fe)?;
                        }
                    }
                }
            }
        }
        for req_tile in [
            "Floor",
            "Wall",
            "Pillar",
            "Grate1x1",
            "LinkedDoor",
            "Brazier",
            "Rubble",
            "Blood",
            "Scorch",
        ] {
            if !self.tile_theme.tiles.contains_key(req_tile) {
                return Err(format!(
                    "tiles.toml is missing required tile mapping '{req_tile}'"
                ));
            }
        }
        self.validate_dungeon()?;
        self.validate_village_gen()?;
        self.validate_progression()?;
        Ok(())
    }

    fn validate_progression(&self) -> Result<(), String> {
        let p = &self.progression;
        if p.starting_level == 0 || p.starting_skill == 0 || p.starting_skill > p.max_skill {
            return Err("progression.toml: invalid starting_level / starting_skill / max_skill".into());
        }
        if p.skill_ups_per_level == 0 || p.xp_base == 0 {
            return Err("progression.toml: skill_ups_per_level and xp_base must be >= 1".into());
        }
        if p.stealth_spot_divisor <= 0 {
            return Err("progression.toml: stealth_spot_divisor must be > 0".into());
        }
        if p.heavy_penalty_mult_high > p.heavy_penalty_mult_low || p.heavy_penalty_mult_high <= 0.0 {
            return Err("progression.toml: invalid heavy_penalty_mult range".into());
        }
        if p.graze_mult_min > p.graze_mult_base || p.graze_mult_min < 0.0 {
            return Err("progression.toml: invalid graze_mult range".into());
        }
        Ok(())
    }

    fn validate_village_gen(&self) -> Result<(), String> {
        let v = &self.village_gen;
        if v.width < 32 || v.height < 22 {
            return Err("village_gen.toml: dimensions must be at least 32x22".into());
        }
        if v.max_attempts == 0 {
            return Err("village_gen.toml: max_attempts must be >= 1".into());
        }
        if v.gate_x_min < 3 || v.gate_x_min > v.gate_x_max || v.gate_x_max + 4 >= v.width as i32 {
            return Err(format!(
                "village_gen.toml: invalid gate_x range ({}..={}) for width {}",
                v.gate_x_min, v.gate_x_max, v.width
            ));
        }
        if v.square_w_min < 6
            || v.square_w_min > v.square_w_max
            || v.square_h_min < 4
            || v.square_h_min > v.square_h_max
        {
            return Err("village_gen.toml: invalid central square dimensions".into());
        }
        if v.approach_road_buffer_min < 0
            || v.approach_road_buffer_min > v.approach_road_buffer_max
            || 6 + v.approach_road_buffer_max + 16 >= v.height as i32
        {
            return Err("village_gen.toml: invalid approach_road_buffer range for map height".into());
        }
        if v.road_lane_width < 3 || v.road_lane_width > 6 {
            return Err("village_gen.toml: road_lane_width must be in 3..=6".into());
        }
        if v.building_pad_north < 2
            || v.building_pad_south < 2
            || v.building_pad_west < 2
            || v.building_pad_east < 2
            || v.yard_depth_front < 2
        {
            return Err("village_gen.toml: invalid building padding or yard_depth_front".into());
        }
        if v.sparring_yard_inner_w < 8 || v.sparring_yard_inner_h < 8 {
            return Err("village_gen.toml: sparring_yard_inner_w/h must be at least 8x8".into());
        }
        if v.filler_building_min < 1 || v.filler_building_min > v.filler_building_max {
            return Err("village_gen.toml: invalid filler_building range".into());
        }
        if v.smithy_backroom_lock_dc_min == 0
            || v.smithy_backroom_lock_dc_min > v.smithy_backroom_lock_dc_max
        {
            return Err("village_gen.toml: invalid smithy_backroom_lock_dc range".into());
        }
        if v.smithy_backroom_loot_min < 1
            || v.smithy_backroom_loot_min > v.smithy_backroom_loot_max
        {
            return Err("village_gen.toml: invalid smithy_backroom_loot range".into());
        }
        if v.smithy_front_display_min < 1
            || v.smithy_front_display_min > v.smithy_front_display_max
        {
            return Err("village_gen.toml: invalid smithy_front_display range".into());
        }
        if v.shop_stock_extra_min > v.shop_stock_extra_max {
            return Err("village_gen.toml: invalid shop_stock_extra range".into());
        }
        if v.street_lamp_min < 1
            || v.street_lamp_min > v.street_lamp_max
            || v.street_lamp_radius <= 0.0
            || v.indoor_lamp_radius <= 0.0
            || v.smithy_front_lamp_radius <= 0.0
        {
            return Err("village_gen.toml: invalid street/indoor lamp settings".into());
        }
        if v.watchman_waypoints_min < 3
            || v.watchman_waypoints_min > v.watchman_waypoints_max
            || v.watchman_waypoints_max > 5
        {
            return Err("village_gen.toml: watchman_waypoints range must lie within 3..=5".into());
        }
        if v.filler_names.is_empty() || v.tree_models.is_empty() || v.decor_models.is_empty() {
            return Err(
                "village_gen.toml: filler_names, tree_models, and decor_models must not be empty"
                    .into(),
            );
        }
        for (label, role) in [
            ("quest_giver_role", &v.quest_giver_role),
            ("shopkeeper_role", &v.shopkeeper_role),
            ("healer_role", &v.healer_role),
            ("watchman_role", &v.watchman_role),
        ] {
            if self.first_creature_by_role(role).is_none() {
                return Err(format!(
                    "village_gen.toml: {label} '{}' matches no creature in creatures.toml",
                    role
                ));
            }
        }
        Ok(())
    }

    fn validate_dungeon(&self) -> Result<(), String> {
        let d = &self.dungeon;
        if d.width < 20 || d.height < 20 {
            return Err("dungeon.toml: dimensions must be at least 20x20".into());
        }
        if d.rooms.len() < 5 {
            return Err(format!(
                "dungeon.toml: must define at least 5 rooms (found {})",
                d.rooms.len()
            ));
        }
        if !d.rooms.iter().any(|r| r.is_safe_room) {
            return Err("dungeon.toml: must define at least one safe room".into());
        }
        if !self.has_item_def(&d.goal_item_id) {
            return Err(format!(
                "dungeon.toml: unknown goal_item_id '{}'",
                d.goal_item_id
            ));
        }

        let in_bounds = |x: i32, y: i32| -> bool {
            x >= 0 && y >= 0 && (x as u32) < d.width && (y as u32) < d.height
        };
        if !in_bounds(d.player_spawn[0], d.player_spawn[1]) {
            return Err("dungeon.toml: player_spawn out of bounds".into());
        }
        if !in_bounds(d.goal_pos[0], d.goal_pos[1])
            || !in_bounds(d.goal_pedestal_pos[0], d.goal_pedestal_pos[1])
        {
            return Err("dungeon.toml: goal_pos or goal_pedestal_pos out of bounds".into());
        }

        let mut door_ids = std::collections::BTreeSet::new();
        for door in &d.doors {
            if !door_ids.insert(door.door_id) {
                return Err(format!("dungeon.toml: duplicate door_id {}", door.door_id));
            }
            if door.tiles.is_empty() {
                return Err(format!(
                    "dungeon.toml: door {} has no tiles",
                    door.door_id
                ));
            }
            if door.hp <= 0 {
                return Err(format!(
                    "dungeon.toml: door {} hp must be > 0",
                    door.door_id
                ));
            }
            for t in &door.tiles {
                if !in_bounds(t[0], t[1]) {
                    return Err(format!(
                        "dungeon.toml: door {} tile ({}, {}) out of bounds",
                        door.door_id, t[0], t[1]
                    ));
                }
            }
        }

        let mut available_key_tags = std::collections::BTreeSet::new();
        for sp in &d.actor_spawns {
            let Some(cdef) = self.first_creature_by_role(&sp.role) else {
                return Err(format!(
                    "dungeon.toml: unknown actor spawn role '{}'",
                    sp.role
                ));
            };
            if !in_bounds(sp.pos[0], sp.pos[1]) {
                return Err(format!(
                    "dungeon.toml: actor spawn '{}' at ({}, {}) out of bounds",
                    sp.role, sp.pos[0], sp.pos[1]
                ));
            }
            if let Some(ref kid) = sp.key_drop_item_id {
                if !self.has_item_def(kid) {
                    return Err(format!(
                        "dungeon.toml: actor spawn '{}' references unknown key_drop_item_id '{kid}'",
                        sp.role
                    ));
                }
            }
            if let Some(ref tag) = sp.key_drop_tag {
                available_key_tags.insert(tag.clone());
            }
            let disp = sp.disposition.unwrap_or(if cdef.ai_archetype == AiArchetype::FriendlyNpc {
                Disposition::Friendly
            } else {
                Disposition::Hostile
            });
            if disp == Disposition::Hostile {
                for r in d.rooms.iter().filter(|r| r.is_safe_room) {
                    if r.contains(sp.pos[0], sp.pos[1]) {
                        return Err(format!(
                            "dungeon.toml: hostile spawn '{}' placed inside safe room '{}'",
                            sp.role, r.id
                        ));
                    }
                }
            }
        }

        for loot in &d.loot_spawns {
            if !self.has_item_def(&loot.item_id) {
                return Err(format!(
                    "dungeon.toml: loot spawn references unknown item_id '{}'",
                    loot.item_id
                ));
            }
            if !in_bounds(loot.pos[0], loot.pos[1]) {
                return Err(format!(
                    "dungeon.toml: loot spawn '{}' at ({}, {}) out of bounds",
                    loot.item_id, loot.pos[0], loot.pos[1]
                ));
            }
            if let Some(ref tag) = loot.quest_tag {
                available_key_tags.insert(tag.clone());
            }
        }

        for door in &d.doors {
            if door.locked {
                if let Some(ref ktag) = door.key_tag {
                    if !available_key_tags.contains(ktag) {
                        return Err(format!(
                            "dungeon.toml: locked door {} requires key_tag '{ktag}' which is not dropped or placed anywhere",
                            door.door_id
                        ));
                    }
                }
            }
        }

        for pdef in &d.prop_spawns {
            if !in_bounds(pdef.pos[0], pdef.pos[1]) {
                return Err(format!(
                    "dungeon.toml: prop spawn '{}' at ({}, {}) out of bounds",
                    pdef.tile_model_id, pdef.pos[0], pdef.pos[1]
                ));
            }
            if pdef.distractible {
                if pdef.distraction_noise_radius == 0 {
                    return Err(format!(
                        "dungeon.toml: distractible prop '{}' at ({}, {}) must have distraction_noise_radius > 0",
                        pdef.tile_model_id, pdef.pos[0], pdef.pos[1]
                    ));
                }
                if pdef.distraction_volume > 100 {
                    return Err(format!(
                        "dungeon.toml: distractible prop '{}' at ({}, {}) distraction_volume ({}) must be <= 100",
                        pdef.tile_model_id, pdef.pos[0], pdef.pos[1], pdef.distraction_volume
                    ));
                }
            }
        }

        Ok(())
    }

    pub fn has_item_def(&self, item_id: &str) -> bool {
        self.armour.contains_key(item_id)
            || self.accessories.contains_key(item_id)
            || self.weapons.contains_key(item_id)
            || self.consumables.contains_key(item_id)
            || self.ammo.contains_key(item_id)
            || self.keys.contains_key(item_id)
    }

    fn validate_dialogue_condition(
        &self,
        dialogue_id: &str,
        cond: &DialogueCondition,
    ) -> Result<(), String> {
        match cond {
            DialogueCondition::QuestStatus { quest_id, .. } => {
                if !self.quests.contains_key(quest_id) {
                    return Err(format!(
                        "Dialogue '{}' condition references unknown quest '{}'",
                        dialogue_id, quest_id
                    ));
                }
            }
            DialogueCondition::HasItem { item_id } => {
                if !self.has_item_def(item_id) {
                    return Err(format!(
                        "Dialogue '{}' condition references unknown item '{}'",
                        dialogue_id, item_id
                    ));
                }
            }
            DialogueCondition::HasItemAndQuestNotCompleted { quest_id, item_id } => {
                if !self.quests.contains_key(quest_id) {
                    return Err(format!(
                        "Dialogue '{}' condition references unknown quest '{}'",
                        dialogue_id, quest_id
                    ));
                }
                if !self.has_item_def(item_id) {
                    return Err(format!(
                        "Dialogue '{}' condition references unknown item '{}'",
                        dialogue_id, item_id
                    ));
                }
            }
            DialogueCondition::IroncrownResolvedPreContract { quest_id }
            | DialogueCondition::IroncrownResolvedActive { quest_id } => {
                if !self.quests.contains_key(quest_id) {
                    return Err(format!(
                        "Dialogue '{}' condition references unknown quest '{}'",
                        dialogue_id, quest_id
                    ));
                }
            }
            DialogueCondition::All { conditions } | DialogueCondition::Any { conditions } => {
                for sub in conditions {
                    self.validate_dialogue_condition(dialogue_id, sub)?;
                }
            }
            DialogueCondition::Not { condition } => {
                self.validate_dialogue_condition(dialogue_id, condition)?;
            }
            DialogueCondition::HasPatronEffect { effect_id }
            | DialogueCondition::LacksPatronEffect { effect_id } => {
                if !self.patron_effects.contains_key(effect_id) {
                    return Err(format!(
                        "Dialogue '{}' references unknown patron effect '{}'",
                        dialogue_id, effect_id
                    ));
                }
            }
            DialogueCondition::FlagSet { .. }
            | DialogueCondition::FlagNotSet { .. }
            | DialogueCondition::SkillAtLeast { .. }
            | DialogueCondition::SpeakerPacified
            | DialogueCondition::SpeakerIsAlly
            | DialogueCondition::HasActiveAlly
            | DialogueCondition::IroncrownResolutionIs { .. }
            | DialogueCondition::IroncrownResolved
            | DialogueCondition::BloodlessRecord => {}
        }
        Ok(())
    }

    fn validate_dialogue_effect(
        &self,
        dialogue_id: &str,
        choice_id: &str,
        eff: &DialogueEffect,
    ) -> Result<(), String> {
        match eff {
            DialogueEffect::AcceptQuest { quest_id }
            | DialogueEffect::CompleteQuest { quest_id }
            | DialogueEffect::CompleteIroncrownContract { quest_id, .. } => {
                if !self.quests.contains_key(quest_id) {
                    return Err(format!(
                        "Dialogue '{}' choice '{}' references unknown quest '{}'",
                        dialogue_id, choice_id, quest_id
                    ));
                }
            }
            DialogueEffect::UnlockDoor { door_id } => {
                if !self.dungeon.doors.iter().any(|d| d.door_id == *door_id) {
                    return Err(format!(
                        "Dialogue '{}' choice '{}' references unknown dungeon door '{}'",
                        dialogue_id, choice_id, door_id
                    ));
                }
            }
            DialogueEffect::GiveItem { item_id } => {
                if !self.has_item_def(item_id) {
                    return Err(format!(
                        "Dialogue '{}' choice '{}' references unknown item '{}'",
                        dialogue_id, choice_id, item_id
                    ));
                }
            }
            DialogueEffect::Multiple { effects } => {
                for sub in effects {
                    self.validate_dialogue_effect(dialogue_id, choice_id, sub)?;
                }
            }
            DialogueEffect::PaidHeal { fail_node, .. }
            | DialogueEffect::SettleVillageCrime { fail_node, .. } => {
                if let Some(ref fid) = fail_node {
                    if let Some(dlg) = self.dialogues.get(dialogue_id) {
                        if dlg.find_node(fid).is_none() {
                            return Err(format!(
                                "Dialogue '{}' choice '{}' references unknown fail_node '{}'",
                                dialogue_id, choice_id, fid
                            ));
                        }
                    }
                }
            }
            DialogueEffect::PayGold {
                fail_node, on_paid, ..
            } => {
                if let Some(ref fid) = fail_node {
                    if let Some(dlg) = self.dialogues.get(dialogue_id) {
                        if dlg.find_node(fid).is_none() {
                            return Err(format!(
                                "Dialogue '{}' choice '{}' references unknown fail_node '{}'",
                                dialogue_id, choice_id, fid
                            ));
                        }
                    }
                }
                for sub in on_paid {
                    self.validate_dialogue_effect(dialogue_id, choice_id, sub)?;
                }
            }
            DialogueEffect::ApplyPatronEffect { effect_id } => {
                if !self.patron_effects.contains_key(effect_id) {
                    return Err(format!(
                        "Dialogue '{}' choice '{}' references unknown patron effect '{}'",
                        dialogue_id, choice_id, effect_id
                    ));
                }
            }
            DialogueEffect::HealPlayer
            | DialogueEffect::GiveGold { .. }
            | DialogueEffect::PacifySpeaker
            | DialogueEffect::ProvokeSpeaker
            | DialogueEffect::PacifySpeakerFaction
            | DialogueEffect::ProvokeSpeakerFaction
            | DialogueEffect::DismissSpeakerFaction
            | DialogueEffect::RecruitSpeaker
            | DialogueEffect::DismissAlly
            | DialogueEffect::SetFlag { .. } => {}
        }
        Ok(())
    }

    pub fn instantiate_weapon(
        &self,
        instance_id: u64,
        weapon_id: &str,
        material_override: Option<&str>,
    ) -> Result<ItemInstance, String> {
        let def = self
            .weapons
            .get(weapon_id)
            .ok_or_else(|| format!("Unknown weapon '{weapon_id}'"))?;
        let mat_id = material_override.unwrap_or(&def.default_material);
        let mat = self
            .materials
            .get(mat_id)
            .ok_or_else(|| format!("Unknown material '{mat_id}'"))?;
        let max_dur = ((def.base_durability as f32) * mat.durability_mult).round() as i32;
        Ok(ItemInstance {
            instance_id,
            kind: ItemKind::Weapon(def.id.clone()),
            material_id: mat.id.clone(),
            durability: max_dur.max(1),
            max_durability: max_dur.max(1),
            quantity: 1,
            magic_hook: None,
            custom_name: None,
            quest_tag: None,
            owner_id: None,
        })
    }

    pub fn instantiate_armour(
        &self,
        instance_id: u64,
        armour_id: &str,
        material_override: Option<&str>,
    ) -> Result<ItemInstance, String> {
        let def = self
            .armour
            .get(armour_id)
            .ok_or_else(|| format!("Unknown armour '{armour_id}'"))?;
        let mat_id = material_override.unwrap_or(&def.default_material);
        let mat = self
            .materials
            .get(mat_id)
            .ok_or_else(|| format!("Unknown material '{mat_id}'"))?;
        let max_dur = ((def.base_durability as f32) * mat.durability_mult).round() as i32;
        Ok(ItemInstance {
            instance_id,
            kind: ItemKind::Armour(def.id.clone()),
            material_id: mat.id.clone(),
            durability: max_dur.max(1),
            max_durability: max_dur.max(1),
            quantity: 1,
            magic_hook: None,
            custom_name: None,
            quest_tag: None,
            owner_id: None,
        })
    }

    pub fn instantiate_accessory(
        &self,
        instance_id: u64,
        accessory_id: &str,
    ) -> Result<ItemInstance, String> {
        let def = self
            .accessories
            .get(accessory_id)
            .ok_or_else(|| format!("Unknown accessory '{accessory_id}'"))?;
        Ok(ItemInstance {
            instance_id,
            kind: ItemKind::Accessory(def.id.clone()),
            material_id: def.material_id.clone(),
            durability: 1,
            max_durability: 1,
            quantity: 1,
            magic_hook: def.magic_hook.clone(),
            custom_name: None,
            quest_tag: None,
            owner_id: None,
        })
    }

    pub fn instantiate_consumable(
        &self,
        instance_id: u64,
        consumable_id: &str,
        material_override: Option<&str>,
    ) -> Result<ItemInstance, String> {
        let def = self
            .consumables
            .get(consumable_id)
            .ok_or_else(|| format!("Unknown consumable '{consumable_id}'"))?;
        let mat_id = material_override.unwrap_or(&def.default_material);
        let mat = self
            .materials
            .get(mat_id)
            .ok_or_else(|| format!("Unknown material '{mat_id}'"))?;
        Ok(ItemInstance {
            instance_id,
            kind: ItemKind::Consumable(def.id.clone()),
            material_id: mat.id.clone(),
            durability: 1,
            max_durability: 1,
            quantity: 1,
            magic_hook: None,
            custom_name: None,
            quest_tag: None,
            owner_id: None,
        })
    }

    pub fn instantiate_ammo(
        &self,
        instance_id: u64,
        ammo_id: &str,
        material_override: Option<&str>,
    ) -> Result<ItemInstance, String> {
        let def = self
            .ammo
            .get(ammo_id)
            .ok_or_else(|| format!("Unknown ammo '{ammo_id}'"))?;
        let mat_id = material_override.unwrap_or(&def.default_material);
        let mat = self
            .materials
            .get(mat_id)
            .ok_or_else(|| format!("Unknown material '{mat_id}'"))?;
        Ok(ItemInstance {
            instance_id,
            kind: ItemKind::Ammo(def.id.clone()),
            material_id: mat.id.clone(),
            durability: 1,
            max_durability: 1,
            quantity: def.bundle_size.max(1),
            magic_hook: None,
            custom_name: None,
            quest_tag: None,
            owner_id: None,
        })
    }

    pub fn instantiate_key(
        &self,
        instance_id: u64,
        key_id: &str,
        material_override: Option<&str>,
    ) -> Result<ItemInstance, String> {
        let def = self
            .keys
            .get(key_id)
            .ok_or_else(|| format!("Unknown key '{key_id}'"))?;
        let mat_id = material_override.unwrap_or(&def.default_material);
        let mat = self
            .materials
            .get(mat_id)
            .ok_or_else(|| format!("Unknown material '{mat_id}'"))?;
        Ok(ItemInstance {
            instance_id,
            kind: ItemKind::Key(def.id.clone()),
            material_id: mat.id.clone(),
            durability: 1,
            max_durability: 1,
            quantity: 1,
            magic_hook: None,
            custom_name: None,
            quest_tag: None,
            owner_id: None,
        })
    }

    pub fn instantiate_by_id(
        &self,
        instance_id: u64,
        def_id: &str,
        material_override: Option<&str>,
    ) -> Result<ItemInstance, String> {
        if self.weapons.contains_key(def_id) {
            self.instantiate_weapon(instance_id, def_id, material_override)
        } else if self.armour.contains_key(def_id) {
            self.instantiate_armour(instance_id, def_id, material_override)
        } else if self.accessories.contains_key(def_id) {
            self.instantiate_accessory(instance_id, def_id)
        } else if self.consumables.contains_key(def_id) {
            self.instantiate_consumable(instance_id, def_id, material_override)
        } else if self.ammo.contains_key(def_id) {
            self.instantiate_ammo(instance_id, def_id, material_override)
        } else if self.keys.contains_key(def_id) {
            self.instantiate_key(instance_id, def_id, material_override)
        } else {
            Err(format!("Unknown item definition '{def_id}'"))
        }
    }

    /// Lookup first creature matching a structural role (e.g. "player", "vermin", "guard", "boss").
    pub fn first_creature_by_role(&self, role: &str) -> Option<&CreatureDef> {
        self.creatures.values().find(|c| c.role == role)
    }

    /// Playable dungeon archetypes sorted by id (`ai_archetype == PlayerControlled && role.starts_with("player_")`).
    pub fn playable_archetypes(&self) -> Vec<&CreatureDef> {
        self.creatures
            .values()
            .filter(|c| c.ai_archetype == AiArchetype::PlayerControlled && c.role.starts_with("player_"))
            .collect()
    }

    fn validate_magic(&self) -> Result<(), String> {
        use std::collections::BTreeSet;
        let m = &self.magic;
        if m.containment.max_tier == 0 {
            return Err("magic.toml: containment.max_tier must be >= 1".into());
        }
        let mut school_ids = BTreeSet::new();
        for s in &m.schools {
            if !school_ids.insert(s.id.as_str()) {
                return Err(format!("magic.toml: duplicate school id '{}'", s.id));
            }
        }
        let mut hazard_ids = BTreeSet::new();
        for h in &m.hazards {
            if !hazard_ids.insert(h.id.as_str()) {
                return Err(format!("magic.toml: duplicate hazard id '{}'", h.id));
            }
        }
        if let Some(bh) = &m.containment.backlash_hazard_id {
            if !hazard_ids.contains(bh.as_str()) {
                return Err(format!(
                    "magic.toml: containment.backlash_hazard_id '{}' is unknown",
                    bh
                ));
            }
        }
        for h in &m.hazards {
            if let Some(dec) = &h.decay_into_hazard {
                if !hazard_ids.contains(dec.as_str()) {
                    return Err(format!(
                        "magic.toml: hazard '{}' decay_into_hazard '{}' is unknown",
                        h.id, dec
                    ));
                }
            }
            if let Some(sec) = &h.emit_secondary_hazard {
                if !hazard_ids.contains(sec.as_str()) {
                    return Err(format!(
                        "magic.toml: hazard '{}' emit_secondary_hazard '{}' is unknown",
                        h.id, sec
                    ));
                }
            }
        }
        let mut spell_ids = BTreeSet::new();
        for sp in &m.spells {
            if !spell_ids.insert(sp.id.as_str()) {
                return Err(format!("magic.toml: duplicate spell id '{}'", sp.id));
            }
            if !school_ids.contains(sp.school_id.as_str()) {
                return Err(format!(
                    "magic.toml: spell '{}' references unknown school '{}'",
                    sp.id, sp.school_id
                ));
            }
            if let Some(hid) = &sp.hazard_id {
                if !hazard_ids.contains(hid.as_str()) {
                    return Err(format!(
                        "magic.toml: spell '{}' references unknown hazard '{}'",
                        sp.id, hid
                    ));
                }
            }
            if sp.tiers.is_empty() {
                return Err(format!("magic.toml: spell '{}' has no tiers", sp.id));
            }
            for expected_tier in 1..=sp.tiers.len() {
                if sp.tier_def(expected_tier as u8).is_none() {
                    return Err(format!(
                        "magic.toml: spell '{}' missing contiguous tier {}",
                        sp.id, expected_tier
                    ));
                }
            }
        }
        // Validate unified character creation config in progression.toml
        let prog = &self.progression;
        if prog.max_starting_level < prog.starting_level {
            return Err(format!(
                "progression.toml: max_starting_level ({}) < starting_level ({})",
                prog.max_starting_level, prog.starting_level
            ));
        }
        if self.first_creature_by_role(&prog.base_creature_role).is_none() {
            return Err(format!(
                "progression.toml: base_creature_role '{}' not found in creatures.toml",
                prog.base_creature_role
            ));
        }
        for wid in &prog.starter_weapons {
            if !self.weapons.contains_key(wid) {
                return Err(format!(
                    "progression.toml: starter_weapons references unknown weapon '{}'",
                    wid
                ));
            }
        }
        let mut kit_ids = BTreeSet::new();
        for kit in &prog.starting_kits {
            if !kit_ids.insert(kit.id.as_str()) {
                return Err(format!(
                    "progression.toml: duplicate starting_kit id '{}'",
                    kit.id
                ));
            }
            if let Some(ref mh) = kit.default_main_hand {
                if !self.weapons.contains_key(mh) {
                    return Err(format!(
                        "progression.toml: starting_kit '{}' unknown default_main_hand '{}'",
                        kit.id, mh
                    ));
                }
            }
            if let Some(ref oh) = kit.off_hand {
                if !self.weapons.contains_key(oh) {
                    return Err(format!(
                        "progression.toml: starting_kit '{}' unknown off_hand '{}'",
                        kit.id, oh
                    ));
                }
            }
            for arm in &kit.armour {
                if !self.armour.contains_key(arm) {
                    return Err(format!(
                        "progression.toml: starting_kit '{}' unknown armour '{}'",
                        kit.id, arm
                    ));
                }
            }
            for acc in &kit.accessories {
                if !self.accessories.contains_key(acc) {
                    return Err(format!(
                        "progression.toml: starting_kit '{}' unknown accessory '{}'",
                        kit.id, acc
                    ));
                }
            }
            for it in &kit.inventory_items {
                if !self.has_item_def(it) {
                    return Err(format!(
                        "progression.toml: starting_kit '{}' unknown inventory_item '{}'",
                        kit.id, it
                    ));
                }
            }
        }
        if !kit_ids.is_empty() && !kit_ids.contains(prog.default_kit_id.as_str()) {
            return Err(format!(
                "progression.toml: default_kit_id '{}' not found in starting_kits",
                prog.default_kit_id
            ));
        }
        let mut preset_ids = BTreeSet::new();
        for preset in &prog.character_presets {
            if !preset_ids.insert(preset.id.as_str()) {
                return Err(format!(
                    "progression.toml: duplicate character_preset id '{}'",
                    preset.id
                ));
            }
            if !kit_ids.contains(preset.kit_id.as_str()) {
                return Err(format!(
                    "progression.toml: character_preset '{}' unknown kit_id '{}'",
                    preset.id, preset.kit_id
                ));
            }
            for sid in &preset.magic_schools {
                if !school_ids.contains(sid.as_str()) {
                    return Err(format!(
                        "progression.toml: character_preset '{}' unknown magic_school '{}'",
                        preset.id, sid
                    ));
                }
            }
            if preset.starting_weapons.len() > 2 {
                return Err(format!(
                    "progression.toml: character_preset '{}' has more than 2 starting_weapons",
                    preset.id
                ));
            }
            for wid in &preset.starting_weapons {
                if !self.weapons.contains_key(wid) {
                    return Err(format!(
                        "progression.toml: character_preset '{}' unknown starting_weapon '{}'",
                        preset.id, wid
                    ));
                }
            }
            for (&sk, &lvl) in &preset.skills {
                if lvl < 1 || lvl > prog.max_skill {
                    return Err(format!(
                        "progression.toml: character_preset '{}' skill {:?} level {} out of 1..={}",
                        preset.id, sk, lvl, prog.max_skill
                    ));
                }
            }
        }
        if !preset_ids.is_empty() && !preset_ids.contains(prog.default_preset_id.as_str()) {
            return Err(format!(
                "progression.toml: default_preset_id '{}' not found in character_presets",
                prog.default_preset_id
            ));
        }
        Ok(())
    }
}
