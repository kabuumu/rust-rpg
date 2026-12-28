use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::combat::weapon_hit_fraction;
use crate::equipment::{Equipment, InventoryGrid};
use crate::grid::Footprint;
use crate::items::{
    AbilityAllocationConfig, ActorMagicState, AiArchetype, ContentRegistry, CreatureDef,
    EquipSocket, HandSlot, HitZone, SkillKind, StanceDef,
};
use crate::magic::{
    compute_shaping_strain, effective_containment_skill, effective_shaped_containment_skill,
    max_cast_reach, min_breakthrough_tier, safe_containment_tier, ChannelingState,
    StartingArchetypeDef,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SkillProgress {
    pub level: u32,
    pub xp: u32,
}

fn default_character_level() -> u32 {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbilityAllocation {
    pub strength: u32,
    pub charisma: u32,
    pub stealth: u32,
}

impl Default for AbilityAllocation {
    fn default() -> Self {
        Self {
            strength: 4,
            charisma: 3,
            stealth: 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DerivedAbilityStats {
    pub max_hp: i32,
    pub max_stamina: i32,
    pub base_speed: u32,
    pub base_move_ticks: u32,
    pub base_attack_ticks: u32,
    pub combat_skill: u32,
    pub might_skill: u32,
    pub stealth_skill: u32,
    pub persuasion_skill: u32,
    pub perception_skill: u32,
}

impl AbilityAllocation {
    pub const DEFAULT_BUDGET: u32 = 10;

    pub fn new(strength: u32, charisma: u32, stealth: u32) -> Self {
        Self {
            strength,
            charisma,
            stealth,
        }
    }

    pub fn total(self) -> u32 {
        self.strength
            .saturating_add(self.charisma)
            .saturating_add(self.stealth)
    }

    pub fn key(self) -> String {
        format!("alloc_{}_{}_{}", self.strength, self.charisma, self.stealth)
    }

    pub fn display_label(self) -> String {
        format!(
            "STR {} / CHA {} / STL {}",
            self.strength, self.charisma, self.stealth
        )
    }

    pub fn validate(self, cfg: &AbilityAllocationConfig) -> Result<(), String> {
        for (name, val) in [
            ("strength", self.strength),
            ("charisma", self.charisma),
            ("stealth", self.stealth),
        ] {
            if val < cfg.min_per_ability || val > cfg.max_per_ability {
                return Err(format!(
                    "{name} must be between {} and {} (got {val})",
                    cfg.min_per_ability, cfg.max_per_ability
                ));
            }
        }
        let sum = self.total();
        if sum != cfg.budget {
            return Err(format!(
                "Ability points must sum to {} (got {sum}: STR {} + CHA {} + STL {})",
                cfg.budget, self.strength, self.charisma, self.stealth
            ));
        }
        Ok(())
    }

    pub fn points_for(self, ability: &str) -> u32 {
        match ability {
            "strength" => self.strength,
            "charisma" => self.charisma,
            "stealth" => self.stealth,
            _ => 0,
        }
    }

    /// Deterministically derive core combat/exploration stats from the 3-ability allocation.
    pub fn derived_stats(self) -> DerivedAbilityStats {
        let s = self.strength;
        let c = self.charisma;
        let t = self.stealth;
        DerivedAbilityStats {
            max_hp: (70 + 8 * s + 2 * c) as i32,
            max_stamina: (70 + 2 * s + 2 * t + c) as i32,
            base_speed: 92 + 2 * t + c,
            base_move_ticks: (58i32 - t as i32).max(46) as u32,
            base_attack_ticks: (98i32 - 2 * t as i32 - (s as i32 / 2)).max(68) as u32,
            combat_skill: (10 + 7 * s + 3 * t).min(100),
            might_skill: (10 + 8 * s).min(100),
            stealth_skill: (2 + 9 * t).min(100),
            persuasion_skill: (2 + 9 * c).min(100),
            perception_skill: (40 + 2 * t + 2 * c).min(100),
        }
    }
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
    pub attack_id: u64,
    pub target_ids: Vec<u64>,
    pub start_tick: u64,
    pub impact_tick: u64,
    pub end_tick: u64,
    pub resolved: bool,
    pub weapon_def_id: String,
    pub stance_id: String,
    pub flanking: bool,
    pub outcome_tag: Option<String>,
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
    pub raw_blunt: i32,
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
    pub last_parry_tick: u64,
    pub magic_state: ActorMagicState,
    #[serde(default)]
    pub known_spells: Vec<String>,
    #[serde(default)]
    pub channeling: Option<ChannelingState>,
    pub death_info: Option<DeathInfo>,
    /// Visual snapshot `(zone, def_id, material_id)` of armour/cloak worn at death so persistent
    /// corpses retain their recognizable silhouette while dropped items live in `ground_items`.
    pub corpse_armour_visuals: Vec<(Option<HitZone>, String, String)>,
    #[serde(default)]
    pub quest_boss_site_id: Option<u32>,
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
        let disposition = if is_player || def.ai_archetype == AiArchetype::FriendlyNpc {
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
            last_parry_tick: 0,
            magic_state: ActorMagicState::default(),
            known_spells: Vec::new(),
            channeling: None,
            death_info: None,
            corpse_armour_visuals: Vec::new(),
            quest_boss_site_id: None,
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

    /// Effective containment skill for channeling (penalized by heavy armour `arcane_interference`).
    pub fn effective_arcane_skill(&self, reg: &ContentRegistry) -> u32 {
        let base = self.skill_value(SkillKind::Arcane, reg);
        let interf = self.equipment.arcane_interference(reg);
        effective_containment_skill(base, interf, &reg.magic.containment)
    }

    /// Highest spell charge tier this actor can hold without Overchanneling (base, unshaped close rift).
    pub fn safe_containment_tier(&self, reg: &ContentRegistry) -> u8 {
        safe_containment_tier(self.effective_arcane_skill(reg), &reg.magic.containment)
    }

    /// Shaping containment strain for a rift at `origin_dist` tiles with optional directional force.
    pub fn shaping_strain_for(&self, origin_dist: u32, has_force: bool, reg: &ContentRegistry) -> u32 {
        compute_shaping_strain(origin_dist, has_force, &reg.magic.containment)
    }

    /// Highest safe containment tier for a rift placed at `origin_dist` tiles with optional directional force.
    pub fn safe_containment_tier_for(
        &self,
        origin_dist: u32,
        has_force: bool,
        reg: &ContentRegistry,
    ) -> u8 {
        let base = self.skill_value(SkillKind::Arcane, reg);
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

    /// Skill-scaled maximum origin reach (tiles from this actor's footprint).
    pub fn max_spell_reach(&self, reg: &ContentRegistry) -> u32 {
        max_cast_reach(self.effective_arcane_skill(reg), &reg.magic.attenuation)
    }

    /// Minimum charge tier required for a rift at `origin_dist` to break through and erupt.
    pub fn min_breakthrough_tier_for(
        &self,
        origin_dist: u32,
        max_tier: u8,
        reg: &ContentRegistry,
    ) -> u8 {
        min_breakthrough_tier(
            origin_dist,
            self.effective_arcane_skill(reg),
            max_tier,
            &reg.magic.attenuation,
        )
    }

    /// Highest safe containment tier for this actor's currently open rift (or base if not channeling).
    pub fn active_safe_containment_tier(&self, reg: &ContentRegistry) -> u8 {
        let Some(ch) = &self.channeling else {
            return self.safe_containment_tier(reg);
        };
        let dist = self
            .footprint
            .edge_distance(Footprint::new(ch.target_x, ch.target_y, 1, 1));
        self.safe_containment_tier_for(dist, ch.has_directional_force(), reg)
    }

    /// Configures this actor from a data-driven `StartingArchetypeDef` in `data/magic.toml`.
    pub fn apply_starting_archetype(
        &mut self,
        arch: &StartingArchetypeDef,
        next_item_id: &mut u64,
        reg: &ContentRegistry,
    ) -> Result<(), String> {
        if arch.use_level1_defaults {
            self.apply_level1_blank_canvas(reg);
            self.known_spells = arch.known_spells.clone();
            return Ok(());
        }
        let p = &reg.progression;
        self.character_level = p.starting_level;
        self.skill_ups_toward_level = 0;
        self.base_max_hp = arch.max_hp.unwrap_or(p.starting_max_hp);
        self.base_max_stamina = arch.max_stamina.unwrap_or(p.starting_max_stamina);
        self.base_speed = arch.base_speed.unwrap_or(p.starting_base_speed);
        self.base_move_ticks = arch.base_move_ticks.unwrap_or(p.starting_base_move_ticks);
        self.base_attack_ticks = arch.base_attack_ticks.unwrap_or(p.starting_base_attack_ticks);
        self.perception_skill = arch.perception.unwrap_or(p.starting_perception);
        if let Some(g) = arch.starting_gold {
            self.gold = g;
        }
        self.raw_strength = 8;

        // Replace starting gear cleanly with the archetype's kit.
        self.equipment = Equipment::default();
        let (gw, gh) = (self.inventory.width, self.inventory.height);
        self.inventory = InventoryGrid::new(gw, gh);

        if let Some(mh_id) = &arch.main_hand {
            let iid = *next_item_id;
            *next_item_id += 1;
            let inst = reg.instantiate_weapon(iid, mh_id, None)?;
            let displaced = self.equipment.equip_item(inst, None, reg)?;
            for d in displaced {
                self.inventory.auto_place_item(d, reg)?;
            }
        }
        if let Some(oh_id) = &arch.off_hand {
            let iid = *next_item_id;
            *next_item_id += 1;
            let inst = reg.instantiate_weapon(iid, oh_id, None)?;
            let displaced = self.equipment.equip_item(inst, None, reg)?;
            for d in displaced {
                self.inventory.auto_place_item(d, reg)?;
            }
        }
        for arm_id in &arch.equipped_armour {
            let iid = *next_item_id;
            *next_item_id += 1;
            let inst = reg.instantiate_armour(iid, arm_id, None)?;
            let displaced = self.equipment.equip_item(inst, None, reg)?;
            for d in displaced {
                self.inventory.auto_place_item(d, reg)?;
            }
        }
        for acc_id in &arch.equipped_accessories {
            let iid = *next_item_id;
            *next_item_id += 1;
            let inst = reg.instantiate_accessory(iid, acc_id)?;
            let displaced = self.equipment.equip_item(inst, None, reg)?;
            for d in displaced {
                self.inventory.auto_place_item(d, reg)?;
            }
        }
        for inv_id in &arch.inventory_items {
            let iid = *next_item_id;
            *next_item_id += 1;
            let inst = reg.instantiate_by_id(iid, inv_id, None)?;
            self.inventory.auto_place_item(inst, reg)?;
        }

        self.skills.clear();
        for skill in SkillKind::ALL {
            let lvl = arch.skills.get(&skill).copied().unwrap_or(p.starting_skill);
            self.skills.insert(
                skill,
                SkillProgress {
                    level: lvl.clamp(1, p.max_skill),
                    xp: 0,
                },
            );
        }
        self.known_spells = arch.known_spells.clone();
        self.channeling = None;
        self.sync_legacy_skill_mirrors();
        self.refresh_derived_stats(reg);
        self.hp = self.max_hp;
        self.stamina = self.max_stamina;
        Ok(())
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

    /// Configures this actor as a Level 1 blank-canvas starting character from `data/progression.toml`.
    pub fn apply_level1_blank_canvas(&mut self, reg: &ContentRegistry) {
        let p = &reg.progression;
        self.character_level = p.starting_level;
        self.skill_ups_toward_level = 0;
        self.base_max_hp = p.starting_max_hp;
        self.base_max_stamina = p.starting_max_stamina;
        self.base_speed = p.starting_base_speed;
        self.base_move_ticks = p.starting_base_move_ticks;
        self.base_attack_ticks = p.starting_base_attack_ticks;
        self.perception_skill = p.starting_perception;
        self.raw_strength = 10;
        self.skills.clear();
        for skill in SkillKind::ALL {
            self.skills.insert(
                skill,
                SkillProgress {
                    level: p.starting_skill,
                    xp: 0,
                },
            );
        }
        self.sync_legacy_skill_mirrors();
        self.refresh_derived_stats(reg);
        self.hp = self.max_hp;
        self.stamina = self.max_stamina;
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
            SkillKind::Arcane => 20,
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

    pub fn effective_speed(&self, reg: &ContentRegistry) -> u32 {
        let block_skill = self.skill_value(SkillKind::BlockArmour, reg);
        let eff_dodge = self.skill_value(SkillKind::Dodge, reg);
        let dodge_speed_bonus = (eff_dodge.saturating_sub(20) / 5).min(12) as i32;
        let raw = self.base_speed as i32
            - self.equipment.speed_penalty_with_skill(block_skill, reg)
            - self.low_stamina_penalty()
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

    pub fn skill_value(&self, skill: SkillKind, reg: &ContentRegistry) -> u32 {
        let acc = self.equipment.accessory_totals(reg);
        let base = self.base_skill_level(skill) as i32;
        let raw = match skill {
            SkillKind::Stealth => base + acc.stealth_bonus,
            SkillKind::Ranged | SkillKind::Melee | SkillKind::BlockArmour | SkillKind::Arcane => base,
            SkillKind::Dodge => {
                let (mail, plate) = self.equipment.heavy_armour_counts(reg);
                base - (mail as i32) * reg.progression.dodge_mail_penalty
                    - (plate as i32) * reg.progression.dodge_plate_penalty
            }
            SkillKind::Persuasion => base + acc.persuasion_bonus,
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
        !self.is_staggered_at(tick)
            && !self.is_mid_attack_at(tick)
            && (self.action_end_tick <= tick
                || matches!(self.action_kind, ActorActionKind::Idle | ActorActionKind::Wait))
    }

    pub fn clear_transient_combat_state(&mut self) {
        self.pending_attack = None;
        self.stagger_until_tick = 0;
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
