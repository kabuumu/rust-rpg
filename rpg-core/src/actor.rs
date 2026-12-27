use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::combat::weapon_hit_fraction;
use crate::equipment::{Equipment, InventoryGrid};
use crate::grid::Footprint;
use crate::items::{
    AbilityAllocationConfig, ActorMagicState, AiArchetype, ContentRegistry, CreatureDef,
    EquipSocket, HandSlot, HitZone, SkillKind, StanceDef,
};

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

    /// Torchlight radius including accessory bonuses.
    pub fn light_radius(&self, reg: &ContentRegistry) -> f32 {
        (BASE_LIGHT_RADIUS + self.equipment.accessory_totals(reg).light_radius_bonus).max(1.0)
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

    pub fn effective_speed(&self, reg: &ContentRegistry) -> u32 {
        let raw = self.base_speed as i32
            - self.equipment.speed_penalty(reg)
            - self.low_stamina_penalty()
            + self.equipment.accessory_totals(reg).speed_bonus;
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
        let base = self
            .equipment
            .main_weapon_def(reg)
            .map(|w| w.attack_ticks)
            .unwrap_or(self.base_attack_ticks);
        let stance_mult = self
            .stance_def(reg)
            .map(|s| s.time_multiplier)
            .unwrap_or(1.0);
        self.scale_ticks(base, stance_mult, reg)
    }

    pub fn wait_ticks(&self) -> u64 {
        BASE_WAIT_TICKS as u64
    }

    /// Data-driven martial skill loaded from `data/creatures.toml`.
    pub fn combat_skill(&self) -> u32 {
        self.combat_skill.clamp(1, 100)
    }

    pub fn skill_value(&self, skill: SkillKind, reg: &ContentRegistry) -> u32 {
        let acc = self.equipment.accessory_totals(reg);
        let raw = match skill {
            SkillKind::Combat => self.combat_skill as i32,
            SkillKind::Might => self.might_skill as i32,
            SkillKind::Stealth => self.stealth_skill as i32 + acc.stealth_bonus,
            SkillKind::Persuasion => self.persuasion_skill as i32 + acc.persuasion_bonus,
        };
        raw.max(0) as u32
    }

    /// Unclamped lit stealth value before shadow bonus and zero floor (used so shadow calculations
    /// match between enemy detection and rendered vision-cone previews).
    pub fn raw_stealth_lit(&self, reg: &ContentRegistry) -> i32 {
        let acc = self.equipment.accessory_totals(reg);
        self.stealth_skill as i32 + acc.stealth_bonus - self.equipment.noise_rating(reg) * 2
    }

    pub fn effective_stealth(&self, in_shadow: bool, reg: &ContentRegistry) -> i32 {
        (self.raw_stealth_lit(reg) + if in_shadow { 20 } else { 0 }).max(0)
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
