use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::equipment::{Equipment, InventoryGrid};
use crate::grid::Footprint;
use crate::items::{
    ActorMagicState, AiArchetype, ContentRegistry, CreatureDef, EquipSocket, HitZone, StanceDef,
};

pub const BASE_WAIT_TICKS: u32 = 50;
pub const BASE_DOOR_TICKS: u32 = 60;
pub const BASE_PICKUP_TICKS: u32 = 50;
pub const BASE_STANCE_TICKS: u32 = 25;
pub const BASE_DROP_TICKS: u32 = 35;
pub const BASE_OGRE_WINDUP_TICKS: u64 = 165;
pub const BASE_OGRE_RECOVERY_TICKS: u32 = 115;
pub const BASE_IDLE_TICKS: u32 = 50;
pub const BASE_REST_TICKS: u64 = 400;
/// Baseline radius of the player's torchlight pool (tiles); accessories add `light_radius_bonus`.
pub const BASE_LIGHT_RADIUS: f32 = 7.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ActorActionKind {
    #[default]
    Idle,
    Move,
    Attack,
    Windup,
    Stance,
    Equip,
    Interact,
    Wait,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegraphedAttack {
    pub attack_name: String,
    pub target_tiles: Vec<(i32, i32)>,
    pub raw_blunt: i32,
    pub stagger_power: i32,
    pub executes_at_tick: u64,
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
    pub stagger_turns: u32,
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
    pub magic_state: ActorMagicState,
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
            stagger_turns: 0,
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
            magic_state: ActorMagicState::default(),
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

    /// Torchlight radius including accessory bonuses.
    pub fn light_radius(&self, reg: &ContentRegistry) -> f32 {
        (BASE_LIGHT_RADIUS + self.equipment.accessory_totals(reg).light_radius_bonus).max(1.0)
    }

    pub fn low_stamina_penalty(&self) -> i32 {
        let ratio = self.stamina as f32 / self.max_stamina.max(1) as f32;
        if ratio <= 0.25 {
            15
        } else if ratio <= 0.50 {
            6
        } else {
            0
        }
    }

    pub fn stagger_speed_penalty(&self) -> i32 {
        if self.stagger_turns > 0 {
            22
        } else {
            0
        }
    }

    pub fn effective_speed(&self, reg: &ContentRegistry) -> u32 {
        let raw = self.base_speed as i32
            - self.equipment.speed_penalty(reg)
            - self.low_stamina_penalty()
            - self.stagger_speed_penalty()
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

    pub fn is_hostile_to(&self, other: &Actor) -> bool {
        if self.faction == other.faction {
            return false;
        }
        if (self.is_player && other.is_friendly_npc())
            || (other.is_player && self.is_friendly_npc())
            || (self.is_friendly_npc() && other.is_friendly_npc())
        {
            return false;
        }
        true
    }
}
