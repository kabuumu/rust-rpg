use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::combat::{is_crushing_attack, weapon_hit_fraction};
use crate::equipment::{EquipLoadTier, Equipment, InventoryGrid};
use crate::grid::{Footprint, ZoneId};
use crate::items::{
    ActorMagicState, AiArchetype, ContentRegistry, CreatureDef, EquipSocket, HandSlot, HitZone,
    PatronEffectKind, SkillKind, StanceDef,
};
use crate::magic::{
    compute_shaping_strain, effective_containment_skill, effective_shaped_containment_skill,
    max_cast_reach, min_breakthrough_tier, safe_containment_tier, ChannelingState,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SkillProgress {
    pub level: u32,
    pub xp: u32,
}

fn default_character_level() -> u32 {
    1
}

/// Unified, deterministic character creation payload shared between core simulation, HTTP server,
/// WASM bridge, and web UI. Drives starting level, vitals, skills, kit, magic schools, and weapons
/// strictly through the real progression rules in `data/progression.toml` and `data/magic.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CharacterCreationSpec {
    #[serde(default)]
    pub preset_id: Option<String>,
    #[serde(default)]
    pub skills: BTreeMap<SkillKind, u32>,
    #[serde(default)]
    pub kit_id: Option<String>,
    #[serde(default)]
    pub magic_schools: Vec<String>,
    #[serde(default)]
    pub starting_weapons: Vec<String>,
}

impl CharacterCreationSpec {
    /// Builds the default Level 1 character spec from `data/progression.toml`.
    pub fn level1_default(reg: &ContentRegistry) -> Self {
        if let Some(preset) = reg.progression.default_preset() {
            Self::from_preset_def(preset, reg)
        } else {
            let mut skills = BTreeMap::new();
            for sk in SkillKind::ALL {
                skills.insert(sk, reg.progression.starting_skill);
            }
            Self {
                preset_id: None,
                skills,
                kit_id: Some(reg.progression.default_kit_id.clone()),
                magic_schools: Vec::new(),
                starting_weapons: Vec::new(),
            }
        }
    }

    /// Builds a character creation spec from a named preset in `data/progression.toml`.
    pub fn from_preset(preset_id: &str, reg: &ContentRegistry) -> Result<Self, String> {
        let preset = reg
            .progression
            .preset(preset_id)
            .ok_or_else(|| format!("Unknown character preset '{preset_id}'"))?;
        Ok(Self::from_preset_def(preset, reg))
    }

    fn from_preset_def(
        preset: &crate::items::CharacterPresetDef,
        reg: &ContentRegistry,
    ) -> Self {
        let mut skills = BTreeMap::new();
        for sk in SkillKind::ALL {
            let lvl = preset
                .skills
                .get(&sk)
                .copied()
                .unwrap_or(reg.progression.starting_skill)
                .clamp(1, reg.progression.max_skill);
            skills.insert(sk, lvl);
        }
        Self {
            preset_id: Some(preset.id.clone()),
            skills,
            kit_id: Some(preset.kit_id.clone()),
            magic_schools: preset.magic_schools.clone(),
            starting_weapons: preset.starting_weapons.clone(),
        }
    }

    /// Validates and canonicalizes this spec against `ContentRegistry`, populating all 8 skills,
    /// normalizing kit/magic/weapons, and detecting whether the spec matches a known preset or is Custom.
    pub fn normalized(&self, reg: &ContentRegistry) -> Result<Self, String> {
        let p = &reg.progression;
        let mut skills = BTreeMap::new();
        for sk in SkillKind::ALL {
            let raw = self.skills.get(&sk).copied().unwrap_or(p.starting_skill);
            if raw < 1 || raw > p.max_skill {
                return Err(format!(
                    "Skill {:?} level {} must be between 1 and {}",
                    sk, raw, p.max_skill
                ));
            }
            skills.insert(sk, raw);
        }

        let kit_id = self
            .kit_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&p.default_kit_id)
            .to_string();
        if !p.starting_kits.is_empty() && p.kit(&kit_id).is_none() {
            return Err(format!("Unknown starting kit '{kit_id}'"));
        }

        let mut magic_schools = Vec::new();
        for sid in &self.magic_schools {
            if reg.magic.school(sid).is_none() {
                return Err(format!("Unknown magic school '{sid}'"));
            }
            if !magic_schools.iter().any(|s| s == sid) {
                magic_schools.push(sid.clone());
            }
        }
        // Canonical order matching `reg.magic.schools`
        magic_schools.sort_by_key(|sid| {
            reg.magic
                .schools
                .iter()
                .position(|s| &s.id == sid)
                .unwrap_or(usize::MAX)
        });

        if self.starting_weapons.len() > 2 {
            return Err(format!(
                "At most 2 starting weapons allowed (got {})",
                self.starting_weapons.len()
            ));
        }
        let allowed = &p.starter_weapons;
        let mut starting_weapons = Vec::new();
        for wid in &self.starting_weapons {
            if !reg.weapons.contains_key(wid) {
                return Err(format!("Unknown weapon '{wid}'"));
            }
            if !allowed.is_empty() && !allowed.iter().any(|a| a == wid) {
                return Err(format!("Weapon '{wid}' is not in starter_weapons"));
            }
            if starting_weapons.iter().any(|w| w == wid) {
                return Err(format!("Duplicate starting weapon '{wid}'"));
            }
            starting_weapons.push(wid.clone());
        }

        let matched_preset = p
            .character_presets
            .iter()
            .find(|pr| {
                if pr.kit_id != kit_id {
                    return false;
                }
                let mut pr_schools = pr.magic_schools.clone();
                pr_schools.sort_by_key(|sid| {
                    reg.magic
                        .schools
                        .iter()
                        .position(|s| &s.id == sid)
                        .unwrap_or(usize::MAX)
                });
                if pr_schools != magic_schools {
                    return false;
                }
                if pr.starting_weapons != starting_weapons {
                    return false;
                }
                SkillKind::ALL.iter().all(|sk| {
                    let expected = pr.skills.get(sk).copied().unwrap_or(p.starting_skill);
                    skills.get(sk).copied().unwrap_or(p.starting_skill) == expected
                })
            })
            .map(|pr| pr.id.clone());

        Ok(Self {
            preset_id: matched_preset,
            skills,
            kit_id: Some(kit_id),
            magic_schools,
            starting_weapons,
        })
    }

    /// Derives `(character_level, skill_ups_toward_level)` strictly from the real skill-by-use
    /// progression math (`skill_ups_per_level` total skill increases above Lv 1 baseline = +1 Lv).
    pub fn derived_level_and_progress(&self, reg: &ContentRegistry) -> (u32, u32) {
        let p = &reg.progression;
        let baseline_sum = (SkillKind::ALL.len() as u32).saturating_mul(p.starting_skill);
        let skill_sum: u32 = SkillKind::ALL
            .iter()
            .map(|sk| {
                self.skills
                    .get(sk)
                    .copied()
                    .unwrap_or(p.starting_skill)
                    .clamp(1, p.max_skill)
            })
            .sum();
        let total_ups = skill_sum.saturating_sub(baseline_sum);
        let per_lvl = p.skill_ups_per_level.max(1);
        let raw_level = p.starting_level.saturating_add(total_ups / per_lvl);
        let cap = p.max_starting_level.max(p.starting_level);
        if raw_level >= cap {
            (cap, 0)
        } else {
            (raw_level, total_ups % per_lvl)
        }
    }

    /// Adjusts skills deterministically so the derived Character Level matches `target_level`.
    pub fn set_target_level(&mut self, target_level: u32, reg: &ContentRegistry) {
        let p = &reg.progression;
        let clamped_target = target_level.clamp(p.starting_level, p.max_starting_level.max(1));
        for sk in SkillKind::ALL {
            self.skills.entry(sk).or_insert(p.starting_skill);
        }
        let baseline_sum = (SkillKind::ALL.len() as u32).saturating_mul(p.starting_skill);
        let per_lvl = p.skill_ups_per_level.max(1);
        let target_sum = baseline_sum.saturating_add(
            clamped_target
                .saturating_sub(p.starting_level)
                .saturating_mul(per_lvl),
        );
        let current_sum: u32 = SkillKind::ALL
            .iter()
            .map(|sk| self.skills.get(sk).copied().unwrap_or(p.starting_skill))
            .sum();

        if target_sum > current_sum {
            let mut rem = target_sum - current_sum;
            let mut progressed = true;
            while rem > 0 && progressed {
                progressed = false;
                for sk in SkillKind::ALL {
                    if rem == 0 {
                        break;
                    }
                    let entry = self.skills.entry(sk).or_insert(p.starting_skill);
                    if *entry < p.max_skill {
                        *entry += 1;
                        rem -= 1;
                        progressed = true;
                    }
                }
            }
        } else if target_sum < current_sum {
            let mut rem = current_sum - target_sum;
            let mut progressed = true;
            while rem > 0 && progressed {
                progressed = false;
                for sk in SkillKind::ALL.iter().rev() {
                    if rem == 0 {
                        break;
                    }
                    let entry = self.skills.entry(*sk).or_insert(p.starting_skill);
                    if *entry > 1 {
                        *entry -= 1;
                        rem -= 1;
                        progressed = true;
                    }
                }
            }
        }
        self.preset_id = None;
    }

    /// Deterministic identifier for logging/telemetry/hashing.
    pub fn label_id(&self) -> String {
        self.preset_id
            .clone()
            .unwrap_or_else(|| "custom".to_string())
    }
}

/// Live preview of a `CharacterCreationSpec`, computed directly from the core simulation actor
/// initialization so previewed stats match Turn 1 simulation state 1:1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CharacterCreationPreview {
    pub spec: CharacterCreationSpec,
    pub is_custom: bool,
    pub preset_name: String,
    pub level: u32,
    pub skill_ups_toward_level: u32,
    pub skill_ups_per_level: u32,
    pub max_hp: i32,
    pub max_stamina: i32,
    pub effective_speed: u32,
    pub move_ticks: u64,
    pub perception: u32,
    pub starting_gold: u32,
    pub skills: BTreeMap<String, u32>,
    pub effective_skills: BTreeMap<String, u32>,
    pub known_spells: Vec<String>,
    pub magic_schools: Vec<String>,
    pub safe_containment_tier: u8,
    pub max_spell_reach: u32,
    pub effective_arcane_skill: u32,
    pub effective_force_skill: u32,
    pub arcane_interference: f32,
    pub equipped_summary: Vec<String>,
}

/// Computes an exact 1:1 preview of a character creation spec using the real core initialization path.
pub fn preview_character_creation(
    spec: &CharacterCreationSpec,
    reg: &ContentRegistry,
) -> Result<CharacterCreationPreview, String> {
    let base_role = reg.progression.base_creature_role.as_str();
    let player_def = reg
        .first_creature_by_role(base_role)
        .or_else(|| reg.first_creature_by_role("player"))
        .ok_or_else(|| {
            format!(
                "No playable base creature with role '{base_role}' or 'player' in creatures.toml"
            )
        })?;
    let mut next_item_id = 1u64;
    let mut actor = Actor::from_creature_def(1, player_def, 0, 0, &mut next_item_id, reg)?;
    let norm = actor.apply_character_creation_spec(spec, &mut next_item_id, reg)?;

    let mut skills = BTreeMap::new();
    let mut effective_skills = BTreeMap::new();
    for sk in SkillKind::ALL {
        let key = format!("{sk:?}");
        skills.insert(key.clone(), actor.base_skill_level(sk));
        effective_skills.insert(key, actor.skill_value(sk, reg));
    }

    let mut equipped_summary = Vec::new();
    if let Some(mh) = &actor.equipment.main_hand {
        if let Some(w) = reg.weapons.get(mh.def_id()) {
            equipped_summary.push(w.name.clone());
        }
    }
    if let Some(oh) = &actor.equipment.off_hand {
        if let Some(w) = reg.weapons.get(oh.def_id()) {
            equipped_summary.push(w.name.clone());
        }
    }
    if let Some(kit_id) = norm.kit_id.as_deref() {
        if let Some(kit) = reg.progression.kit(kit_id) {
            equipped_summary.push(kit.name.clone());
        }
    }

    let eff_arc = actor.effective_magic_skill(SkillKind::Arcane, reg);
    let eff_frc = actor.effective_magic_skill(SkillKind::Force, reg);
    let (safe_tier, max_reach) = if norm.magic_schools.is_empty() {
        (0, 0)
    } else {
        let mut best_tier = 0u8;
        let mut best_reach = 0u32;
        for sid in &norm.magic_schools {
            if let Some(sc) = reg.magic.school(sid) {
                best_tier = best_tier.max(actor.safe_containment_tier_for_skill(
                    sc.skill, 0, false, reg,
                ));
                best_reach = best_reach.max(actor.max_spell_reach_for_skill(sc.skill, reg));
            }
        }
        (best_tier, best_reach)
    };

    let preset_name = norm
        .preset_id
        .as_deref()
        .and_then(|pid| reg.progression.preset(pid))
        .map(|p| p.name.clone())
        .unwrap_or_else(|| "Custom".to_string());

    Ok(CharacterCreationPreview {
        is_custom: norm.preset_id.is_none(),
        preset_name,
        level: actor.character_level,
        skill_ups_toward_level: actor.skill_ups_toward_level,
        skill_ups_per_level: reg.progression.skill_ups_per_level,
        max_hp: actor.max_hp,
        max_stamina: actor.max_stamina,
        effective_speed: actor.effective_speed(reg),
        move_ticks: actor.move_ticks(1, 0, false, reg),
        perception: actor.perception_skill,
        starting_gold: actor.gold,
        skills,
        effective_skills,
        known_spells: actor.known_spells.clone(),
        magic_schools: norm.magic_schools.clone(),
        safe_containment_tier: safe_tier,
        max_spell_reach: max_reach,
        effective_arcane_skill: eff_arc,
        effective_force_skill: eff_frc,
        arcane_interference: actor.equipment.arcane_interference(reg),
        equipped_summary,
        spec: norm,
    })
}

pub const BASE_WAIT_TICKS: u32 = 50;
pub const BASE_DOOR_TICKS: u32 = 60;
pub const BASE_PICKUP_TICKS: u32 = 50;
pub const BASE_DROP_TICKS: u32 = 35;
pub const BASE_OGRE_WINDUP_TICKS: u64 = 200;
pub const BASE_OGRE_RECOVERY_TICKS: u32 = 125;
pub const PARRY_COOLDOWN_TICKS: u64 = 120;
pub const PARRY_STAMINA_COST: i32 = 10;
pub const BASE_IDLE_TICKS: u32 = 50;
pub const BASE_REST_TICKS: u64 = 400;
pub const PATROL_DWELL_STEP_TICKS: u64 = 50;
pub const PATROL_DWELL_STEPS: u64 = 3;
pub const CHALLENGE_GRACE_TICKS: u64 = 260;

fn default_patrol_dir() -> i8 {
    1
}

fn default_raw_strength() -> u8 {
    10
}
/// Baseline radius of the player's torchlight pool (tiles); accessories add `light_radius_bonus`.
pub const BASE_LIGHT_RADIUS: f32 = 7.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub enum Disposition {
    Friendly,
    Neutral,
    #[default]
    Hostile,
    Pacified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub enum AllyOrder {
    #[default]
    Follow,
    Hold,
}

impl AllyOrder {
    pub fn label(self) -> &'static str {
        match self {
            AllyOrder::Follow => "Follow",
            AllyOrder::Hold => "Hold",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub enum AlertState {
    #[default]
    Unaware,
    Suspicious,
    Alerted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ActorActionKind {
    #[default]
    Idle,
    Move,
    Dive,
    StandUp,
    Attack,
    Windup,
    Guard,
    Stagger,
    Equip,
    Interact,
    Wait,
    Channel,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingAttack {
    pub target_ids: Vec<u64>,
    pub start_tick: u64,
    pub impact_tick: u64,
    pub end_tick: u64,
    pub resolved: bool,
    pub weapon_def_id: String,
    pub stance_id: String,
    pub flanking: bool,
    #[serde(default)]
    pub ammo_def_id: Option<String>,
    #[serde(default)]
    pub is_backstab: bool,
    #[serde(default)]
    pub backstab_mult: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegraphedAttack {
    pub attack_name: String,
    pub target_tiles: Vec<(i32, i32)>,
    pub stagger_power: i32,
    pub executes_at_tick: u64,
    #[serde(default)]
    pub shape: String,
    #[serde(default)]
    pub weapon_def_id: String,
    #[serde(default)]
    pub stance_id: String,
    #[serde(default)]
    pub push_dir: Option<(i32, i32)>,
    #[serde(default)]
    pub push_tiles: u32,
    #[serde(default)]
    pub recovery_ticks: u32,
    #[serde(default)]
    pub is_ranged: bool,
}

impl TelegraphedAttack {
    pub fn effective_stagger_power(&self, reg: &ContentRegistry) -> i32 {
        let wep_stagger = reg
            .weapons
            .get(&self.weapon_def_id)
            .map(|w| w.stagger_power)
            .unwrap_or(0);
        self.stagger_power.max(wep_stagger)
    }

    pub fn is_crushing(&self, reg: &ContentRegistry) -> bool {
        is_crushing_attack(self.effective_stagger_power(reg), reg)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeathInfo {
    pub death_tick: u64,
    pub impact_tick: u64,
    pub impulse_dir: [f32; 2],
    pub impact_force: f32,
    pub hit_zone: HitZone,
    pub attacker_id: Option<u64>,
    pub weapon_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Actor {
    pub id: u64,
    pub def_id: String,
    pub name: String,
    pub role: String,
    pub faction: String,
    pub color_hex: String,
    pub is_player: bool,
    pub footprint: Footprint,
    pub facing: (i32, i32),
    pub hp: i32,
    pub max_hp: i32,
    pub base_max_hp: i32,
    pub stamina: i32,
    pub max_stamina: i32,
    pub base_max_stamina: i32,
    pub base_speed: u32,
    pub base_move_ticks: u32,
    pub base_attack_ticks: u32,
    pub next_act_tick: u64,
    pub last_status_tick: u64,
    pub last_attack_tick: Option<u64>,
    pub action_start_tick: u64,
    pub action_end_tick: u64,
    pub action_kind: ActorActionKind,
    pub action_from: Option<(i32, i32)>,
    pub action_target: Option<(f32, f32)>,
    pub vision_radius: u32,
    pub stance_id: String,
    pub combat_skill: u32,
    #[serde(default)]
    pub might_skill: u32,
    #[serde(default)]
    pub stealth_skill: u32,
    #[serde(default)]
    pub persuasion_skill: u32,
    #[serde(default)]
    pub perception_skill: u32,
    #[serde(default = "default_character_level")]
    pub character_level: u32,
    #[serde(default)]
    pub skill_ups_toward_level: u32,
    #[serde(default)]
    pub skills: BTreeMap<SkillKind, SkillProgress>,
    #[serde(default)]
    pub awarded_dialogue_xp_nodes: BTreeSet<String>,
    #[serde(default)]
    pub last_stealth_xp_tick: u64,
    #[serde(default)]
    pub trade_xp_items: BTreeSet<u64>,
    #[serde(default = "default_raw_strength")]
    pub raw_strength: u8,
    #[serde(default)]
    pub gold: u32,
    #[serde(default)]
    pub is_merchant: bool,
    #[serde(default)]
    pub service_revoked: bool,
    #[serde(default)]
    pub watches_property: bool,
    #[serde(default)]
    pub shop_stock: Vec<crate::items::ItemInstance>,
    #[serde(default)]
    pub attackable_by_player: bool,
    #[serde(default)]
    pub disposition: Disposition,
    #[serde(default)]
    pub alert_state: AlertState,
    #[serde(default)]
    pub noise_awareness: u32,
    #[serde(default)]
    pub last_noise_heard_tick: u64,
    #[serde(default)]
    pub stealth_active: bool,
    #[serde(default)]
    pub suspicious_target: Option<(i32, i32)>,
    #[serde(default)]
    pub suspicious_wait_until_tick: u64,
    #[serde(default)]
    pub patrol_waypoints: Vec<(i32, i32)>,
    #[serde(default)]
    pub patrol_index: usize,
    #[serde(default = "default_patrol_dir")]
    pub patrol_dir: i8,
    #[serde(default)]
    pub patrol_wait_until_tick: u64,
    #[serde(default)]
    pub patrol_scan_step: u8,
    #[serde(default)]
    pub challenged_player: bool,
    #[serde(default)]
    pub challenge_until_tick: u64,
    #[serde(default)]
    pub investigated_corpse_ids: BTreeSet<u64>,
    pub aggression: f32,
    pub bleed_turns: u32,
    #[serde(default)]
    pub bleed_source_id: Option<u64>,
    #[serde(default)]
    pub active_patron_effects: BTreeSet<String>,
    pub ai_archetype: AiArchetype,
    pub dialogue_id: Option<String>,
    pub model_id: String,
    pub model_scale: f32,
    pub mass_kg: f32,
    pub palette_overrides: BTreeMap<String, [u8; 3]>,
    pub available_zones: Vec<HitZone>,
    pub available_sockets: Vec<EquipSocket>,
    pub equipment: Equipment,
    pub inventory: InventoryGrid,
    pub telegraph: Option<TelegraphedAttack>,
    pub pending_attack: Option<PendingAttack>,
    pub stagger_until_tick: u64,
    #[serde(default)]
    pub off_balance_until_tick: u64,
    #[serde(default)]
    pub winded_until_tick: u64,
    #[serde(default)]
    pub is_prone: bool,
    #[serde(default)]
    pub stepped_back_since_attack: bool,
    #[serde(default)]
    pub shield_advancing: bool,
    #[serde(default)]
    pub is_player_ally: bool,
    #[serde(default)]
    pub ally_origin_zone: Option<ZoneId>,
    #[serde(default)]
    pub ally_home_pos: Option<(i32, i32)>,
    #[serde(default)]
    pub ally_home_facing: Option<(i32, i32)>,
    #[serde(default)]
    pub ally_home_faction: Option<String>,
    #[serde(default)]
    pub ally_home_archetype: Option<AiArchetype>,
    #[serde(default)]
    pub ally_recruited_flag: Option<String>,
    #[serde(default)]
    pub ally_fallen_flag: Option<String>,
    #[serde(default)]
    pub ally_returned_flag: Option<String>,
    #[serde(default)]
    pub last_parry_tick: u64,
    #[serde(default)]
    pub last_attacker_id: Option<u64>,
    #[serde(default)]
    pub last_attacked_tick: u64,
    pub magic_state: ActorMagicState,
    #[serde(default)]
    pub known_spells: Vec<String>,
    #[serde(default)]
    pub channeling: Option<ChannelingState>,
    pub death_info: Option<DeathInfo>,
    /// Visual snapshot `(zone, def_id, material_id)` of armour/cloak worn at death so persistent
    /// corpses retain their recognizable silhouette while dropped items live in `ground_items`.
    pub corpse_armour_visuals: Vec<(Option<HitZone>, String, String)>,
}

impl Actor {
    pub fn is_alive(&self) -> bool {
        self.hp > 0
    }

    pub fn from_creature_def(
        id: u64,
        def: &CreatureDef,
        x: i32,
        y: i32,
        next_item_id: &mut u64,
        reg: &ContentRegistry,
    ) -> Result<Self, String> {
        let (available_zones, available_sockets) = def.resolved_anatomy(reg);
        let mut equipment = Equipment::default();
        let mut inventory = InventoryGrid::new(def.inventory_grid_w, def.inventory_grid_h);

        if let Some(mh_id) = &def.main_hand {
            let iid = *next_item_id;
            *next_item_id += 1;
            let inst = reg.instantiate_weapon(iid, mh_id, None)?;
            let displaced = equipment.equip_item(inst, None, reg)?;
            for d in displaced {
                inventory.auto_place_item(d, reg)?;
            }
        }
        if let Some(oh_id) = &def.off_hand {
            let iid = *next_item_id;
            *next_item_id += 1;
            let inst = reg.instantiate_weapon(iid, oh_id, None)?;
            let displaced = equipment.equip_item(inst, None, reg)?;
            for d in displaced {
                inventory.auto_place_item(d, reg)?;
            }
        }
        for arm_id in &def.equipped_armour {
            let iid = *next_item_id;
            *next_item_id += 1;
            let inst = reg.instantiate_armour(iid, arm_id, None)?;
            let displaced = equipment.equip_item(inst, None, reg)?;
            for d in displaced {
                inventory.auto_place_item(d, reg)?;
            }
        }
        for acc_id in &def.equipped_accessories {
            let iid = *next_item_id;
            *next_item_id += 1;
            let inst = reg.instantiate_accessory(iid, acc_id)?;
            let displaced = equipment.equip_item(inst, None, reg)?;
            for d in displaced {
                inventory.auto_place_item(d, reg)?;
            }
        }
        for inv_id in &def.inventory_items {
            let iid = *next_item_id;
            *next_item_id += 1;
            let inst = reg.instantiate_by_id(iid, inv_id, None)?;
            inventory.auto_place_item(inst, reg)?;
        }

        let is_player = def.ai_archetype == AiArchetype::PlayerControlled;
        let disposition = if is_player
            || matches!(
                def.ai_archetype,
                AiArchetype::FriendlyNpc | AiArchetype::PlayerAlly
            ) {
            Disposition::Friendly
        } else {
            Disposition::Hostile
        };
        let attackable_by_player = def
            .attackable_by_player
            .unwrap_or(def.ai_archetype != AiArchetype::FriendlyNpc);
        let mut actor = Self {
            id,
            def_id: def.id.clone(),
            name: def.name.clone(),
            role: def.role.clone(),
            faction: def.faction.clone(),
            color_hex: def.color_hex.clone(),
            is_player,
            footprint: Footprint::new(x, y, def.footprint_w, def.footprint_h),
            facing: (1, 0),
            hp: def.max_hp,
            max_hp: def.max_hp,
            base_max_hp: def.max_hp,
            stamina: def.max_stamina,
            max_stamina: def.max_stamina,
            base_max_stamina: def.max_stamina,
            base_speed: def.base_speed,
            base_move_ticks: def.base_move_ticks,
            base_attack_ticks: def.base_attack_ticks,
            next_act_tick: 0,
            last_status_tick: 0,
            last_attack_tick: None,
            action_start_tick: 0,
            action_end_tick: 0,
            action_kind: ActorActionKind::Idle,
            action_from: None,
            action_target: None,
            vision_radius: def.vision_radius,
            stance_id: def.default_stance.clone(),
            combat_skill: def.combat_skill.clamp(1, 100),
            might_skill: def.might_skill.clamp(1, 100),
            stealth_skill: def.stealth_skill.clamp(1, 100),
            persuasion_skill: def.persuasion_skill.clamp(1, 100),
            perception_skill: def.perception_skill.clamp(1, 100),
            character_level: reg.progression.starting_level,
            skill_ups_toward_level: 0,
            skills: {
                let mut map = BTreeMap::new();
                let melee = def.combat_skill.clamp(1, 100);
                let ranged = def.combat_skill.clamp(1, 100);
                let block = def.might_skill.max(def.combat_skill).clamp(1, 100);
                let dodge = def.stealth_skill.max(def.combat_skill / 2).clamp(1, 100);
                let stealth = def.stealth_skill.clamp(1, 100);
                let pers = def.persuasion_skill.clamp(1, 100);
                map.insert(SkillKind::Stealth, SkillProgress { level: stealth, xp: 0 });
                map.insert(SkillKind::Ranged, SkillProgress { level: ranged, xp: 0 });
                map.insert(SkillKind::Melee, SkillProgress { level: melee, xp: 0 });
                map.insert(SkillKind::BlockArmour, SkillProgress { level: block, xp: 0 });
                map.insert(SkillKind::Dodge, SkillProgress { level: dodge, xp: 0 });
                map.insert(SkillKind::Persuasion, SkillProgress { level: pers, xp: 0 });
                map.insert(
                    SkillKind::Arcane,
                    SkillProgress {
                        level: reg.progression.starting_skill,
                        xp: 0,
                    },
                );
                map
            },
            awarded_dialogue_xp_nodes: BTreeSet::new(),
            last_stealth_xp_tick: 0,
            trade_xp_items: BTreeSet::new(),
            raw_strength: default_raw_strength(),
            gold: if is_player {
                def.starting_gold
            } else {
                def.gold_drop
            },
            is_merchant: false,
            service_revoked: false,
            watches_property: false,
            shop_stock: Vec::new(),
            attackable_by_player,
            disposition,
            alert_state: AlertState::Alerted,
            noise_awareness: 0,
            last_noise_heard_tick: 0,
            stealth_active: false,
            suspicious_target: None,
            suspicious_wait_until_tick: 0,
            patrol_waypoints: Vec::new(),
            patrol_index: 0,
            patrol_dir: 1,
            patrol_wait_until_tick: 0,
            patrol_scan_step: 0,
            challenged_player: false,
            challenge_until_tick: 0,
            investigated_corpse_ids: BTreeSet::new(),
            aggression: def.aggression.clamp(0.0, 1.0),
            bleed_turns: 0,
            bleed_source_id: None,
            active_patron_effects: BTreeSet::new(),
            ai_archetype: def.ai_archetype,
            dialogue_id: def.dialogue_id.clone(),
            model_id: def.model_id.clone(),
            model_scale: def.model_scale,
            mass_kg: def.effective_mass_kg(),
            palette_overrides: def.palette_overrides.clone(),
            available_zones,
            available_sockets,
            equipment,
            inventory,
            telegraph: None,
            pending_attack: None,
            stagger_until_tick: 0,
            off_balance_until_tick: 0,
            winded_until_tick: 0,
            is_prone: false,
            stepped_back_since_attack: false,
            shield_advancing: false,
            is_player_ally: def.ai_archetype == AiArchetype::PlayerAlly,
            ally_origin_zone: None,
            ally_home_pos: None,
            ally_home_facing: None,
            ally_home_faction: None,
            ally_home_archetype: None,
            ally_recruited_flag: def.ally_recruited_flag.clone(),
            ally_fallen_flag: def.ally_fallen_flag.clone(),
            ally_returned_flag: def.ally_returned_flag.clone(),
            last_parry_tick: 0,
            last_attacker_id: None,
            last_attacked_tick: 0,
            magic_state: ActorMagicState::default(),
            known_spells: Vec::new(),
            channeling: None,
            death_info: None,
            corpse_armour_visuals: Vec::new(),
        };
        actor.refresh_derived_stats(reg);
        actor.hp = actor.max_hp;
        actor.stamina = actor.max_stamina;
        Ok(actor)
    }

    /// Recomputes `max_hp` / `max_stamina` from base values plus worn accessory bonuses, clamping current pools.
    pub fn refresh_derived_stats(&mut self, reg: &ContentRegistry) {
        let totals = self.equipment.accessory_totals(reg);
        self.max_hp = (self.base_max_hp + totals.max_hp_bonus).max(1);
        self.max_stamina = (self.base_max_stamina + totals.max_stamina_bonus).max(1);
        self.hp = self.hp.min(self.max_hp);
        self.stamina = self.stamina.min(self.max_stamina);
    }

    /// Torchlight radius including accessory bonuses and active spell channeling glow.
    pub fn light_radius(&self, reg: &ContentRegistry) -> f32 {
        let base = (BASE_LIGHT_RADIUS + self.equipment.accessory_totals(reg).light_radius_bonus)
            .max(1.0);
        base.max(self.channeling_light_radius(reg))
    }

    /// Dynamic light radius emitted while actively holding an open magical rift.
    pub fn channeling_light_radius(&self, reg: &ContentRegistry) -> f32 {
        let Some(ch) = &self.channeling else {
            return 0.0;
        };
        let Some(spell) = reg.magic.spell(&ch.spell_id) else {
            return 0.0;
        };
        let Some(school) = reg.magic.school(&spell.school_id) else {
            return 0.0;
        };
        school.channel_light_radius_base
            + school.channel_light_radius_per_tier * (ch.tier.saturating_sub(1) as f32)
    }

    /// Resolves the skill governing a spell from its data-driven school definition.
    pub fn spell_skill(&self, spell_id: &str, reg: &ContentRegistry) -> SkillKind {
        reg.magic
            .spell(spell_id)
            .and_then(|sp| reg.magic.school(&sp.school_id))
            .map(|sc| sc.skill)
            .unwrap_or(SkillKind::Arcane)
    }

    /// Effective containment skill for a given magic skill (penalized by heavy armour `arcane_interference`).
    pub fn effective_magic_skill(&self, skill: SkillKind, reg: &ContentRegistry) -> u32 {
        let base = self.skill_value(skill, reg);
        let interf = self.equipment.arcane_interference(reg);
        effective_containment_skill(base, interf, &reg.magic.containment)
    }

    /// Effective containment skill for Arcane channeling (penalized by heavy armour `arcane_interference`).
    pub fn effective_arcane_skill(&self, reg: &ContentRegistry) -> u32 {
        self.effective_magic_skill(SkillKind::Arcane, reg)
    }

    /// Highest spell charge tier this actor can hold without Overchanneling (base, unshaped close rift).
    pub fn safe_containment_tier(&self, reg: &ContentRegistry) -> u8 {
        self.safe_containment_tier_for_skill(SkillKind::Arcane, 0, false, reg)
    }

    /// Shaping containment strain for a rift at `origin_dist` tiles with optional directional force.
    pub fn shaping_strain_for(&self, origin_dist: u32, has_force: bool, reg: &ContentRegistry) -> u32 {
        compute_shaping_strain(origin_dist, has_force, &reg.magic.containment)
    }

    /// Highest safe containment tier for a given magic skill at `origin_dist` with optional directional force.
    pub fn safe_containment_tier_for_skill(
        &self,
        skill: SkillKind,
        origin_dist: u32,
        has_force: bool,
        reg: &ContentRegistry,
    ) -> u8 {
        let base = self.skill_value(skill, reg);
        let interf = self.equipment.arcane_interference(reg);
        let eff = effective_shaped_containment_skill(
            base,
            interf,
            origin_dist,
            has_force,
            &reg.magic.containment,
        );
        safe_containment_tier(eff, &reg.magic.containment)
    }

    /// Skill-scaled maximum origin reach for a given magic skill.
    pub fn max_spell_reach_for_skill(&self, skill: SkillKind, reg: &ContentRegistry) -> u32 {
        max_cast_reach(self.effective_magic_skill(skill, reg), &reg.magic.attenuation)
    }

    /// Skill-scaled maximum origin reach (tiles from this actor's footprint) for Arcane magic.
    pub fn max_spell_reach(&self, reg: &ContentRegistry) -> u32 {
        self.max_spell_reach_for_skill(SkillKind::Arcane, reg)
    }

    /// Minimum charge tier required for a rift at `origin_dist` to break through and erupt.
    pub fn min_breakthrough_tier_for_skill(
        &self,
        skill: SkillKind,
        origin_dist: u32,
        max_tier: u8,
        reg: &ContentRegistry,
    ) -> u8 {
        min_breakthrough_tier(
            origin_dist,
            self.effective_magic_skill(skill, reg),
            max_tier,
            &reg.magic.attenuation,
        )
    }

    /// Highest safe containment tier for this actor's currently open rift (or base if not channeling).
    pub fn active_safe_containment_tier(&self, reg: &ContentRegistry) -> u8 {
        let Some(ch) = &self.channeling else {
            return self.safe_containment_tier(reg);
        };
        let skill = self.spell_skill(&ch.spell_id, reg);
        let dist = self
            .footprint
            .edge_distance(Footprint::new(ch.target_x, ch.target_y, 1, 1));
        self.safe_containment_tier_for_skill(skill, dist, ch.has_directional_force(), reg)
    }

    /// Configures this actor from a unified `CharacterCreationSpec`, deriving level and vitals
    /// strictly from `data/progression.toml` and equipping the chosen kit, magic schools, and weapons.
    pub fn apply_character_creation_spec(
        &mut self,
        spec: &CharacterCreationSpec,
        next_item_id: &mut u64,
        reg: &ContentRegistry,
    ) -> Result<CharacterCreationSpec, String> {
        let norm = spec.normalized(reg)?;
        let p = &reg.progression;
        let (level, progress) = norm.derived_level_and_progress(reg);
        let levels_gained = level.saturating_sub(p.starting_level);

        self.character_level = level;
        self.skill_ups_toward_level = progress;
        self.base_max_hp = p
            .starting_max_hp
            .saturating_add((levels_gained as i32).saturating_mul(p.hp_per_level));
        self.base_max_stamina = p
            .starting_max_stamina
            .saturating_add((levels_gained as i32).saturating_mul(p.stamina_per_level));
        self.base_speed = p.starting_base_speed;
        self.base_move_ticks = p.starting_base_move_ticks;
        self.base_attack_ticks = p.starting_base_attack_ticks;
        self.perception_skill = p
            .starting_perception
            .saturating_add(levels_gained.saturating_mul(p.perception_per_level))
            .min(100);
        self.raw_strength = 10;

        self.skills.clear();
        for sk in SkillKind::ALL {
            let lvl = norm.skills.get(&sk).copied().unwrap_or(p.starting_skill);
            self.skills.insert(
                sk,
                SkillProgress {
                    level: lvl.clamp(1, p.max_skill),
                    xp: 0,
                },
            );
        }
        self.sync_legacy_skill_mirrors();

        // Replace starting gear cleanly with the selected kit + starting weapons.
        self.equipment = Equipment::default();
        let (gw, gh) = (self.inventory.width, self.inventory.height);
        self.inventory = InventoryGrid::new(gw, gh);

        if let Some(kit) = norm.kit_id.as_deref().and_then(|id| p.kit(id)) {
            if let Some(g) = kit.starting_gold {
                self.gold = g;
            }
            if norm.starting_weapons.is_empty() {
                if let Some(mh_id) = &kit.default_main_hand {
                    let iid = *next_item_id;
                    *next_item_id += 1;
                    let inst = reg.instantiate_weapon(iid, mh_id, None)?;
                    let displaced = self.equipment.equip_item(inst, None, reg)?;
                    for d in displaced {
                        self.inventory.auto_place_item(d, reg)?;
                    }
                }
            }
            if let Some(oh_id) = &kit.off_hand {
                let iid = *next_item_id;
                *next_item_id += 1;
                let inst = reg.instantiate_weapon(iid, oh_id, None)?;
                let displaced = self.equipment.equip_item(inst, None, reg)?;
                for d in displaced {
                    self.inventory.auto_place_item(d, reg)?;
                }
            }
            for arm_id in &kit.armour {
                let iid = *next_item_id;
                *next_item_id += 1;
                let inst = reg.instantiate_armour(iid, arm_id, None)?;
                let displaced = self.equipment.equip_item(inst, None, reg)?;
                for d in displaced {
                    self.inventory.auto_place_item(d, reg)?;
                }
            }
            for acc_id in &kit.accessories {
                let iid = *next_item_id;
                *next_item_id += 1;
                let inst = reg.instantiate_accessory(iid, acc_id)?;
                let displaced = self.equipment.equip_item(inst, None, reg)?;
                for d in displaced {
                    self.inventory.auto_place_item(d, reg)?;
                }
            }
            for inv_id in &kit.inventory_items {
                let iid = *next_item_id;
                *next_item_id += 1;
                let inst = reg.instantiate_by_id(iid, inv_id, None)?;
                self.inventory.auto_place_item(inst, reg)?;
            }
        }

        crate::dungeon::apply_starting_weapons(
            self,
            &norm.starting_weapons,
            next_item_id,
            reg,
        )?;

        self.known_spells.clear();
        for sp in &reg.magic.spells {
            if norm.magic_schools.iter().any(|s| s == &sp.school_id)
                && !self.known_spells.contains(&sp.id)
            {
                self.known_spells.push(sp.id.clone());
            }
        }
        self.channeling = None;

        self.refresh_derived_stats(reg);
        self.hp = self.max_hp;
        self.stamina = self.max_stamina;
        Ok(norm)
    }

    pub fn low_stamina_penalty(&self) -> i32 {
        let ratio = self.stamina as f32 / self.max_stamina.max(1) as f32;
        if ratio <= 0.25 {
            8
        } else if ratio <= 0.50 {
            3
        } else {
            0
        }
    }

    /// Synchronizes legacy convenience skill fields with the canonical 6-skill map.
    pub fn sync_legacy_skill_mirrors(&mut self) {
        self.combat_skill = self.base_skill_level(SkillKind::Melee).clamp(1, 100);
        self.might_skill = self
            .base_skill_level(SkillKind::Melee)
            .max(self.base_skill_level(SkillKind::BlockArmour))
            .clamp(1, 100);
        self.stealth_skill = self.base_skill_level(SkillKind::Stealth).clamp(1, 100);
        self.persuasion_skill = self.base_skill_level(SkillKind::Persuasion).clamp(1, 100);
    }

    /// Raw untrained/trained level of `skill` before equipment bonuses or heavy armour penalties.
    pub fn base_skill_level(&self, skill: SkillKind) -> u32 {
        if let Some(sp) = self.skills.get(&skill) {
            return sp.level;
        }
        match skill {
            SkillKind::Stealth => self.stealth_skill,
            SkillKind::Ranged | SkillKind::Melee => self.combat_skill,
            SkillKind::BlockArmour => self.might_skill.max(self.combat_skill),
            SkillKind::Dodge => self.stealth_skill,
            SkillKind::Persuasion => self.persuasion_skill,
            SkillKind::Arcane | SkillKind::Force => 20,
        }
    }

    /// Sets a skill's raw level directly (used during character creation/test setup).
    pub fn set_skill_level(&mut self, skill: SkillKind, level: u32) {
        let clamped = level.clamp(1, 100);
        let entry = self.skills.entry(skill).or_default();
        entry.level = clamped;
        entry.xp = 0;
        self.sync_legacy_skill_mirrors();
    }

    /// Awards Bethesda-style use-based XP to `skill` (player only), advancing skill levels and
    /// triggering Character Level-Ups every `reg.progression.skill_ups_per_level` skill increases.
    /// Returns `(skill_level_ups: Vec<u32>, char_level_ups: Vec<u32>)`.
    pub fn award_skill_xp(
        &mut self,
        skill: SkillKind,
        amount: u32,
        reg: &ContentRegistry,
    ) -> (Vec<u32>, Vec<u32>) {
        if !self.is_player || amount == 0 {
            return (Vec::new(), Vec::new());
        }
        let cfg = &reg.progression;
        let mut skill_ups = Vec::new();
        let mut level_ups = Vec::new();

        {
            let entry = self.skills.entry(skill).or_insert(SkillProgress {
                level: cfg.starting_skill,
                xp: 0,
            });
            if entry.level >= cfg.max_skill {
                return (skill_ups, level_ups);
            }
            entry.xp = entry.xp.saturating_add(amount);
            while entry.level < cfg.max_skill {
                let needed = cfg.xp_for_next_skill_level(entry.level);
                if entry.xp < needed {
                    break;
                }
                entry.xp -= needed;
                entry.level += 1;
                skill_ups.push(entry.level);
            }
        }

        if !skill_ups.is_empty() {
            self.skill_ups_toward_level = self
                .skill_ups_toward_level
                .saturating_add(skill_ups.len() as u32);
            while self.skill_ups_toward_level >= cfg.skill_ups_per_level {
                self.skill_ups_toward_level -= cfg.skill_ups_per_level;
                self.character_level = self.character_level.saturating_add(1);
                self.base_max_hp = self.base_max_hp.saturating_add(cfg.hp_per_level);
                self.base_max_stamina = self.base_max_stamina.saturating_add(cfg.stamina_per_level);
                self.perception_skill = self
                    .perception_skill
                    .saturating_add(cfg.perception_per_level)
                    .min(100);
                self.refresh_derived_stats(reg);
                self.hp = (self.hp + cfg.hp_per_level).min(self.max_hp);
                self.stamina = (self.stamina + cfg.stamina_per_level).min(self.max_stamina);
                level_ups.push(self.character_level);
            }
            self.sync_legacy_skill_mirrors();
        }

        (skill_ups, level_ups)
    }

    pub fn equip_load_tier(&self, reg: &ContentRegistry) -> EquipLoadTier {
        let block_skill = self.skill_value(SkillKind::BlockArmour, reg);
        self.equipment.equip_load_tier(block_skill, reg)
    }

    /// Returns `(duration_ticks, stamina_cost, lands_prone)` for `PlayerAction::Dive`.
    pub fn dive_profile(&self, reg: &ContentRegistry) -> (u64, i32, bool) {
        let cr = &reg.combat;
        let (base_ticks, stam, lands_prone) = match self.equip_load_tier(reg) {
            EquipLoadTier::Light => (cr.dive_light_ticks, cr.dive_light_stamina, false),
            EquipLoadTier::Medium => (cr.dive_medium_ticks, cr.dive_medium_stamina, false),
            EquipLoadTier::Heavy => (cr.dive_heavy_ticks, cr.dive_heavy_stamina, true),
        };
        let eff_dodge = self.skill_value(SkillKind::Dodge, reg);
        let dodge_mult = 1.0 - (eff_dodge.saturating_sub(20).min(80) as f32 / 80.0) * 0.15;
        let ticks = ((base_ticks as f32) * dodge_mult).round().max(20.0) as u64;
        (ticks, stam, lands_prone)
    }

    /// Returns `(duration_ticks, stamina_cost)` for standing up from `Prone`.
    /// Standing up while exhausted (stamina < cost) still succeeds with a +25% tick penalty
    /// so a 0-stamina Prone actor can never soft-lock.
    pub fn stand_up_profile(&self, reg: &ContentRegistry) -> (u64, i32) {
        let cr = &reg.combat;
        let (base_ticks, stam) = match self.equip_load_tier(reg) {
            EquipLoadTier::Light => (cr.stand_up_light_ticks, cr.stand_up_light_stamina),
            EquipLoadTier::Medium => (cr.stand_up_medium_ticks, cr.stand_up_medium_stamina),
            EquipLoadTier::Heavy => (cr.stand_up_heavy_ticks, cr.stand_up_heavy_stamina),
        };
        let block_skill = self.skill_value(SkillKind::BlockArmour, reg);
        let skill_mult = 1.0 - (block_skill.saturating_sub(20).min(80) as f32 / 80.0) * 0.15;
        let exhausted_mult = if self.stamina < stam { 1.25 } else { 1.0 };
        let ticks = ((base_ticks as f32) * skill_mult * exhausted_mult)
            .round()
            .max(15.0) as u64;
        (ticks, stam)
    }

    pub fn is_off_balance_at(&self, tick: u64) -> bool {
        self.off_balance_until_tick > tick
    }

    pub fn is_winded_at(&self, tick: u64, reg: &ContentRegistry) -> bool {
        self.winded_until_tick > tick || self.is_winded_by_stamina(reg)
    }

    pub fn is_winded_by_stamina(&self, reg: &ContentRegistry) -> bool {
        self.max_stamina > 0
            && (self.stamina as f32 / self.max_stamina as f32) <= reg.combat.winded_stamina_ratio
    }

    pub fn effective_speed(&self, reg: &ContentRegistry) -> u32 {
        let block_skill = self.skill_value(SkillKind::BlockArmour, reg);
        let eff_dodge = self.skill_value(SkillKind::Dodge, reg);
        let dodge_speed_bonus = (eff_dodge.saturating_sub(20) / 5).min(12) as i32;
        let winded_pen = if self.is_winded_by_stamina(reg) {
            reg.combat.winded_speed_penalty
        } else {
            0
        };
        let raw = self.base_speed as i32
            - self.equipment.speed_penalty_with_skill(block_skill, reg)
            - self.low_stamina_penalty()
            - winded_pen
            + self.equipment.accessory_totals(reg).speed_bonus
            + dodge_speed_bonus;
        raw.clamp(25, 250) as u32
    }

    pub fn scale_ticks(&self, base_ticks: u32, stance_mult: f32, reg: &ContentRegistry) -> u64 {
        let spd = self.effective_speed(reg) as f32;
        ((base_ticks as f32 * stance_mult * 100.0) / spd)
            .round()
            .max(10.0) as u64
    }

    pub fn move_ticks(&self, dx: i32, dy: i32, nudged: bool, reg: &ContentRegistry) -> u64 {
        let diag_mult = if dx != 0 && dy != 0 {
            1.418
        } else if nudged {
            1.09
        } else {
            1.0
        };
        let stance_move = self
            .stance_def(reg)
            .map(|s| s.move_time_mult)
            .unwrap_or(1.0);
        let base = (self.base_move_ticks as f32 * diag_mult).round() as u32;
        self.scale_ticks(base, stance_move, reg)
    }

    pub fn attack_ticks(&self, reg: &ContentRegistry) -> u64 {
        let wep = self.equipment.main_weapon_def(reg);
        let base = wep.map(|w| w.attack_ticks).unwrap_or(self.base_attack_ticks);
        let stance_mult = self
            .stance_def(reg)
            .map(|s| s.time_multiplier)
            .unwrap_or(1.0);
        let skill = if wep.is_some_and(|w| w.is_ranged) {
            self.skill_value(SkillKind::Ranged, reg)
        } else {
            self.skill_value(SkillKind::Melee, reg)
        };
        // Smooth tempo scaling: 1.0 at skill 20 down to 0.84 at skill 100; untrained heavy weapons add +10%.
        let skill_mult = 1.0 - (skill.saturating_sub(20).min(80) as f32 / 80.0) * 0.16;
        let heavy_wep_mult = if wep.is_some_and(|w| w.min_strength >= 6) && skill < 30 {
            1.10
        } else {
            1.0
        };
        self.scale_ticks(base, stance_mult * skill_mult * heavy_wep_mult, reg)
    }

    pub fn wait_ticks(&self) -> u64 {
        BASE_WAIT_TICKS as u64
    }

    /// Data-driven martial skill loaded from `data/creatures.toml` (or current Melee skill).
    pub fn combat_skill(&self) -> u32 {
        self.base_skill_level(SkillKind::Melee).clamp(1, 100)
    }

    pub fn patron_skill_bonus(&self, skill: SkillKind, reg: &ContentRegistry) -> i32 {
        self.active_patron_effects
            .iter()
            .filter_map(|id| reg.patron_effects.get(id))
            .filter_map(|def| def.skill_bonuses.get(&skill).copied())
            .sum()
    }

    pub fn has_patron_effect(&self, effect_id: &str) -> bool {
        self.active_patron_effects.contains(effect_id)
    }

    pub fn has_any_patron_effect_kind(
        &self,
        kind: PatronEffectKind,
        reg: &ContentRegistry,
    ) -> bool {
        self.active_patron_effects.iter().any(|id| {
            reg.patron_effects
                .get(id)
                .is_some_and(|def| def.kind == kind)
        })
    }

    /// Bestows a data-driven patron effect, removing any mutually exclusive `replaces_effects`.
    /// Returns the IDs of any replaced effects that were previously active.
    pub fn apply_patron_effect(&mut self, effect_id: &str, reg: &ContentRegistry) -> Vec<String> {
        let mut removed = Vec::new();
        if let Some(def) = reg.patron_effects.get(effect_id) {
            for rep in &def.replaces_effects {
                if self.active_patron_effects.remove(rep) {
                    removed.push(rep.clone());
                }
            }
            self.active_patron_effects.insert(effect_id.to_string());
        }
        removed
    }

    pub fn remove_patron_effect(&mut self, effect_id: &str) -> bool {
        self.active_patron_effects.remove(effect_id)
    }

    pub fn skill_value(&self, skill: SkillKind, reg: &ContentRegistry) -> u32 {
        let acc = self.equipment.accessory_totals(reg);
        let patron_bonus = self.patron_skill_bonus(skill, reg);
        let base = self.base_skill_level(skill) as i32;
        let raw = match skill {
            SkillKind::Stealth => base + acc.stealth_bonus + patron_bonus,
            SkillKind::Ranged
            | SkillKind::Melee
            | SkillKind::BlockArmour
            | SkillKind::Arcane
            | SkillKind::Force => base + patron_bonus,
            SkillKind::Dodge => {
                let (mail, plate) = self.equipment.heavy_armour_counts(reg);
                base + patron_bonus
                    - (mail as i32) * reg.progression.dodge_mail_penalty
                    - (plate as i32) * reg.progression.dodge_plate_penalty
            }
            SkillKind::Persuasion => base + acc.persuasion_bonus + patron_bonus,
        };
        raw.max(0) as u32
    }

    /// Unclamped lit stealth value before shadow bonus and zero floor (used so shadow calculations
    /// match between enemy detection and rendered vision-cone previews).
    pub fn raw_stealth_lit(&self, reg: &ContentRegistry) -> i32 {
        let acc = self.equipment.accessory_totals(reg);
        self.base_skill_level(SkillKind::Stealth) as i32 + acc.stealth_bonus
            - self.equipment.noise_rating(reg) * 2
    }

    pub fn effective_stealth(&self, in_shadow: bool, reg: &ContentRegistry) -> i32 {
        let shadow_bonus = if in_shadow {
            reg.progression.shadow_stealth_bonus
        } else {
            0
        };
        (self.raw_stealth_lit(reg) + shadow_bonus).max(0)
    }

    pub fn can_be_attacked_by_player(&self) -> bool {
        !self.is_player
            && self.is_alive()
            && (self.disposition == Disposition::Hostile || self.attackable_by_player)
    }

    pub fn has_shield(&self, reg: &ContentRegistry) -> bool {
        self.equipment
            .off_weapon_def(reg)
            .is_some_and(|w| w.weapon_class == "Shield")
    }

    /// True when the actor wields a shield or blocking weapon capable of auto-blocking/parrying.
    pub fn can_active_guard(&self, reg: &ContentRegistry) -> bool {
        self.has_shield(reg)
            || self
                .equipment
                .main_weapon_def(reg)
                .is_some_and(|w| w.block_chance > 0.0)
    }

    /// Exact contact tick inside an attack's duration using the shared weapon hit fraction.
    pub fn attack_impact_tick(
        &self,
        start_tick: u64,
        duration_ticks: u64,
        reg: &ContentRegistry,
    ) -> u64 {
        let style = self
            .equipment
            .main_weapon_def(reg)
            .map(|w| {
                let has_off =
                    self.equipment.off_hand.is_some() && !matches!(w.hand_slot, HandSlot::TwoHand);
                w.attack_style.resolved(has_off).as_str()
            })
            .unwrap_or("slash_1h");
        let frac = weapon_hit_fraction(style);
        let offset = ((duration_ticks as f32) * frac).round() as u64;
        start_tick + offset.max(1).min(duration_ticks.saturating_sub(1).max(1))
    }

    pub fn is_staggered_at(&self, tick: u64) -> bool {
        self.stagger_until_tick > tick
    }

    pub fn is_mid_attack_at(&self, tick: u64) -> bool {
        self.pending_attack
            .as_ref()
            .is_some_and(|pa| !pa.resolved && pa.impact_tick > tick)
            || self
                .telegraph
                .as_ref()
                .is_some_and(|t| t.executes_at_tick > tick)
    }

    pub fn is_idle_at(&self, tick: u64) -> bool {
        !self.is_prone
            && !self.is_staggered_at(tick)
            && !self.is_mid_attack_at(tick)
            && (self.action_end_tick <= tick
                || matches!(
                    self.action_kind,
                    ActorActionKind::Idle | ActorActionKind::Wait | ActorActionKind::Guard
                ))
    }

    pub fn clear_transient_combat_state(&mut self) {
        self.pending_attack = None;
        self.stagger_until_tick = 0;
        self.off_balance_until_tick = 0;
        self.winded_until_tick = 0;
        self.is_prone = false;
        self.stepped_back_since_attack = false;
        self.shield_advancing = false;
        self.last_attacker_id = None;
        self.last_attacked_tick = 0;
        self.channeling = None;
    }

    pub fn weapon_reach(&self, reg: &ContentRegistry) -> u32 {
        self.equipment
            .main_weapon_def(reg)
            .map(|w| w.reach_tiles)
            .unwrap_or(1)
    }

    pub fn stance_def<'a>(&self, reg: &'a ContentRegistry) -> Option<&'a StanceDef> {
        reg.stances.get(&self.stance_id)
    }

    pub fn is_friendly_npc(&self) -> bool {
        self.ai_archetype == AiArchetype::FriendlyNpc
    }

    pub fn ammo_count_for_type(&self, ammo_type: &str, reg: &ContentRegistry) -> u32 {
        self.inventory
            .iter_items()
            .filter_map(|it| match &it.kind {
                crate::items::ItemKind::Ammo(id) => reg
                    .ammo
                    .get(id)
                    .filter(|d| d.ammo_type == ammo_type)
                    .map(|_| it.quantity),
                _ => None,
            })
            .sum()
    }

    pub fn consume_one_ammo(&mut self, ammo_type: &str, reg: &ContentRegistry) -> Option<String> {
        let pos = self.inventory.placements.iter().position(|p| match &p.item.kind {
            crate::items::ItemKind::Ammo(id) => {
                p.item.quantity > 0 && reg.ammo.get(id).is_some_and(|d| d.ammo_type == ammo_type)
            }
            _ => false,
        })?;
        let def_id = self.inventory.placements[pos].item.def_id().to_string();
        if self.inventory.placements[pos].item.quantity <= 1 {
            self.inventory.placements.remove(pos);
        } else {
            self.inventory.placements[pos].item.quantity -= 1;
        }
        Some(def_id)
    }

    pub fn is_hostile_to(&self, other: &Actor) -> bool {
        if self.faction == other.faction {
            return false;
        }
        if matches!(self.disposition, Disposition::Pacified | Disposition::Neutral)
            || matches!(other.disposition, Disposition::Pacified | Disposition::Neutral)
        {
            return false;
        }
        if (self.is_player && other.disposition == Disposition::Friendly)
            || (other.is_player && self.disposition == Disposition::Friendly)
            || (self.disposition == Disposition::Friendly
                && other.disposition == Disposition::Friendly)
        {
            return false;
        }
        true
    }
}
