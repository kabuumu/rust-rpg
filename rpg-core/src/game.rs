use std::collections::BTreeMap;

use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

use crate::actor::{
    Actor, ActorActionKind, DeathInfo, PendingAttack, TelegraphedAttack, BASE_DOOR_TICKS,
    BASE_DROP_TICKS, BASE_IDLE_TICKS, BASE_OGRE_RECOVERY_TICKS, BASE_OGRE_WINDUP_TICKS,
    BASE_PICKUP_TICKS, BASE_REST_TICKS,
};
use crate::ai::next_footprint_step;
use crate::combat::{
    compute_ogre_telegraph_tiles, is_in_front_arc, resolve_attack_with_defense,
    roll_defense_for_attack, roll_interrupt, AttackOutcome, DefenseResult,
};
use crate::dialogue::{
    ActiveDialogue, DialogueChoiceDef, DialogueCondition, DialogueDef, DialogueEffect, QuestDef,
    QuestObjective, QuestStatus,
};
use crate::dungeon::{
    generate_frontier_slice, generate_village_slice, generate_watchtower_slice, GroundItem,
};
use crate::equipment::{AccessorySlot, EquipSlot, Equipment, PaperdollSlot};
use crate::fov::{compute_footprint_fov, has_line_of_sight};
use crate::grid::{Footprint, TileGrid, TileKind, ZoneId, ZonePortal};
use crate::items::{AiArchetype, ContentRegistry, HitZone, ItemInstance, ItemKind, RegionMeta};
use crate::model_schema::DungeonPropPlacement;
use crate::world::{generate_world_quests_and_dialogues, MacroCoord, SubRegionBox, WorldMap};
use crate::world_gen::{find_nearest_free_2x2, generate_macro_chunk};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum PlayerAction {
    Move {
        dx: i32,
        dy: i32,
    },
    Attack {
        target_id: u64,
    },
    ToggleDoor {
        door_id: Option<u32>,
    },
    PickupItem {
        instance_id: u64,
    },
    PickupNearby,
    EquipItem {
        instance_id: u64,
        slot: Option<EquipSlot>,
    },
    UnequipItem {
        instance_id: u64,
    },
    DropItem {
        instance_id: u64,
    },
    UseItem {
        #[serde(alias = "instance_id")]
        item_id: u64,
    },
    MoveInventoryItem {
        item_id: u64,
        to_x: u8,
        to_y: u8,
    },
    EquipItemToSlot {
        item_id: u64,
        target_slot: Option<PaperdollSlot>,
    },
    UnequipSlotToGrid {
        source_slot: PaperdollSlot,
        to_x: Option<u8>,
        to_y: Option<u8>,
    },
    PickupItemToGrid {
        item_id: u64,
        to_x: u8,
        to_y: u8,
    },
    DropEquippedOrPackItem {
        item_id: u64,
    },
    TalkTo {
        target_id: u64,
    },
    DialogueReply {
        choice_id: String,
    },
    CloseDialogue,
    TravelToMacroCell {
        x: i32,
        y: i32,
    },
    Rest,
    Wait,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum GameEvent {
    Moved {
        tick: u64,
        actor_id: u64,
        from_x: i32,
        from_y: i32,
        x: i32,
        y: i32,
        duration_ticks: u64,
        nudged: bool,
    },
    AttackStarted {
        tick: u64,
        attacker_id: u64,
        attacker_name: String,
        defender_id: u64,
        defender_name: String,
        weapon_name: String,
        duration_ticks: u64,
        impact_tick: u64,
        #[serde(default)]
        is_ranged: bool,
    },
    AttackWhiffed {
        tick: u64,
        attacker_id: u64,
        attacker_name: String,
        defender_id: u64,
        defender_name: String,
        weapon_name: String,
    },
    AttackResolved {
        tick: u64,
        attacker_id: u64,
        attacker_name: String,
        defender_id: u64,
        defender_name: String,
        weapon_name: String,
        duration_ticks: u64,
        impact_tick: u64,
        outcome: AttackOutcome,
        #[serde(default)]
        is_ranged: bool,
    },
    ActorDied {
        tick: u64,
        actor_id: u64,
        actor_name: String,
        dropped_count: usize,
        impact_tick: u64,
        impulse_dir: [f32; 2],
        impact_force: f32,
        hit_zone: HitZone,
    },
    DoorToggled {
        tick: u64,
        door_id: u32,
        open: bool,
    },
    ItemPickedUp {
        tick: u64,
        instance_id: u64,
        item_name: String,
    },
    ItemEquipped {
        tick: u64,
        instance_id: u64,
        item_name: String,
    },
    ItemUnequipped {
        tick: u64,
        instance_id: u64,
        item_name: String,
    },
    ItemDropped {
        tick: u64,
        instance_id: u64,
        item_name: String,
    },
    ItemUsed {
        tick: u64,
        instance_id: u64,
        item_name: String,
        hp_restored: i32,
        stamina_restored: i32,
        bleed_cured: bool,
    },
    Rested {
        tick: u64,
        hp_restored: i32,
        stamina_restored: i32,
        bleed_cured: bool,
        duration_ticks: u64,
    },
    TelegraphStarted {
        tick: u64,
        actor_id: u64,
        actor_name: String,
        attack_name: String,
        tile_count: usize,
        executes_at_tick: u64,
    },
    TelegraphExecuted {
        tick: u64,
        actor_id: u64,
        actor_name: String,
        attack_name: String,
        hits: usize,
    },
    DialogueStarted {
        tick: u64,
        npc_id: u64,
        npc_name: String,
        node_id: String,
    },
    DialogueEnded {
        tick: u64,
        npc_id: u64,
    },
    QuestUpdated {
        tick: u64,
        quest_id: String,
        title: String,
        status: QuestStatus,
    },
    Info {
        tick: u64,
        message: String,
    },
    Error {
        tick: u64,
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InitiativeEntry {
    pub label: String,
    pub actor_id: u64,
    pub is_player: bool,
    pub is_telegraph: bool,
    pub ticks_until: u64,
    pub footprint_size: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum DecalKind {
    Blood = 1,
    Scorch = 2,
}

#[derive(Debug, Clone)]
pub struct ZoneSnapshot {
    pub region: RegionMeta,
    pub grid: TileGrid,
    pub visible: Vec<bool>,
    pub explored: Vec<bool>,
    pub actors: Vec<Actor>,
    pub ground_items: Vec<GroundItem>,
    pub props: Vec<DungeonPropPlacement>,
    pub decals: BTreeMap<(i32, i32), DecalKind>,
    pub portals: Vec<ZonePortal>,
    pub sub_regions: Vec<SubRegionBox>,
    pub is_outdoor: bool,
}

#[derive(Debug, Clone)]
pub struct GameState {
    pub seed: u64,
    pub turn: u64,
    pub world_tick: u64,
    pub last_action_ticks: u64,
    pub next_actor_id: u64,
    pub next_item_id: u64,
    pub next_attack_id: u64,
    pub rng: ChaCha8Rng,
    pub zone_id: ZoneId,
    pub region: RegionMeta,
    pub grid: TileGrid,
    pub visible: Vec<bool>,
    pub explored: Vec<bool>,
    pub actors: Vec<Actor>,
    pub ground_items: Vec<GroundItem>,
    pub props: Vec<DungeonPropPlacement>,
    pub decals: BTreeMap<(i32, i32), DecalKind>,
    pub portals: Vec<ZonePortal>,
    pub sub_regions: Vec<SubRegionBox>,
    pub is_outdoor: bool,
    pub cached_zones: BTreeMap<ZoneId, ZoneSnapshot>,
    pub cached_chunks: BTreeMap<MacroCoord, ZoneSnapshot>,
    pub world: Option<WorldMap>,
    pub dynamic_quests: BTreeMap<String, QuestDef>,
    pub dynamic_dialogues: BTreeMap<String, DialogueDef>,
    pub quests: BTreeMap<String, QuestStatus>,
    pub active_dialogue: Option<ActiveDialogue>,
    pub event_history: Vec<GameEvent>,
}

impl GameState {
    fn keep_return_portals() -> Vec<ZonePortal> {
        vec![ZonePortal {
            x: 1,
            y: 22,
            w: 2,
            h: 2,
            target_zone: ZoneId::Village,
            target_spawn: (14, 5),
            target_macro: None,
            label: "Village Gate".to_string(),
        }]
    }

    pub fn new_watchtower(seed: u64, reg: &ContentRegistry) -> Result<Self, String> {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let mut next_actor_id = 1u64;
        let mut next_item_id = 1u64;
        let slice =
            generate_watchtower_slice(reg, &mut rng, &mut next_actor_id, &mut next_item_id)?;
        let total = (slice.grid.width * slice.grid.height) as usize;

        let mut state = Self {
            seed,
            turn: 1,
            world_tick: 0,
            last_action_ticks: 0,
            next_actor_id,
            next_item_id,
            next_attack_id: 1,
            rng,
            zone_id: ZoneId::Keep,
            region: RegionMeta::default(),
            grid: slice.grid,
            visible: vec![false; total],
            explored: vec![false; total],
            actors: slice.actors,
            ground_items: slice.ground_items,
            props: slice.props,
            decals: BTreeMap::new(),
            portals: Self::keep_return_portals(),
            sub_regions: Vec::new(),
            is_outdoor: false,
            cached_zones: BTreeMap::new(),
            cached_chunks: BTreeMap::new(),
            world: None,
            dynamic_quests: BTreeMap::new(),
            dynamic_dialogues: BTreeMap::new(),
            quests: Self::initial_quests(reg),
            active_dialogue: None,
            event_history: Vec::new(),
        };
        state.recompute_fov();
        Ok(state)
    }

    pub fn new_village(seed: u64, reg: &ContentRegistry) -> Result<Self, String> {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let mut next_actor_id = 1u64;
        let mut next_item_id = 1u64;
        let (slice, portals) =
            generate_village_slice(reg, &mut rng, &mut next_actor_id, &mut next_item_id)?;
        let total = (slice.grid.width * slice.grid.height) as usize;

        let mut state = Self {
            seed,
            turn: 1,
            world_tick: 0,
            last_action_ticks: 0,
            next_actor_id,
            next_item_id,
            next_attack_id: 1,
            rng,
            zone_id: ZoneId::Village,
            region: RegionMeta {
                region_name: "Oakhaven Village Square".to_string(),
                ..RegionMeta::default()
            },
            grid: slice.grid,
            visible: vec![false; total],
            explored: vec![false; total],
            actors: slice.actors,
            ground_items: slice.ground_items,
            props: slice.props,
            decals: BTreeMap::new(),
            portals,
            sub_regions: Vec::new(),
            is_outdoor: true,
            cached_zones: BTreeMap::new(),
            cached_chunks: BTreeMap::new(),
            world: None,
            dynamic_quests: BTreeMap::new(),
            dynamic_dialogues: BTreeMap::new(),
            quests: Self::initial_quests(reg),
            active_dialogue: None,
            event_history: Vec::new(),
        };
        state.recompute_fov();
        Ok(state)
    }

    pub fn new_frontier(seed: u64, reg: &ContentRegistry) -> Result<Self, String> {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let mut next_actor_id = 1u64;
        let mut next_item_id = 1u64;
        let slice = generate_frontier_slice(reg, &mut rng, &mut next_actor_id, &mut next_item_id)?;
        let total = (slice.grid.width * slice.grid.height) as usize;

        let mut state = Self {
            seed,
            turn: 1,
            world_tick: 0,
            last_action_ticks: 0,
            next_actor_id,
            next_item_id,
            next_attack_id: 1,
            rng,
            zone_id: ZoneId::Frontier,
            region: RegionMeta {
                region_id: "oakhaven_frontier".to_string(),
                region_name: "Oakhaven Village Square".to_string(),
                ..RegionMeta::default()
            },
            grid: slice.grid,
            visible: vec![false; total],
            explored: vec![false; total],
            actors: slice.actors,
            ground_items: slice.ground_items,
            props: slice.props,
            decals: BTreeMap::new(),
            portals: Vec::new(),
            sub_regions: Vec::new(),
            is_outdoor: true,
            cached_zones: BTreeMap::new(),
            cached_chunks: BTreeMap::new(),
            world: None,
            dynamic_quests: BTreeMap::new(),
            dynamic_dialogues: BTreeMap::new(),
            quests: Self::initial_quests(reg),
            active_dialogue: None,
            event_history: Vec::new(),
        };
        state.recompute_fov();
        state.update_frontier_region_name();
        Ok(state)
    }

    pub fn new_world(seed: u64, reg: &ContentRegistry) -> Result<Self, String> {
        let world = WorldMap::generate(seed, reg)?;
        let (dynamic_quests, dynamic_dialogues) = generate_world_quests_and_dialogues(&world, reg);
        let start_coord = world.current_cell;
        let rng = ChaCha8Rng::seed_from_u64(seed);
        let mut next_actor_id = 1u64;
        let mut next_item_id = 1u64;

        let chunk = generate_macro_chunk(
            &world,
            start_coord,
            reg,
            &mut next_actor_id,
            &mut next_item_id,
        )?;
        let total = (chunk.slice.grid.width * chunk.slice.grid.height) as usize;

        let mut actors = chunk.slice.actors;
        let player_def = reg
            .first_creature_by_role("player")
            .ok_or_else(|| "No creature with role 'player' in creatures.toml".to_string())?;
        let pid = next_actor_id;
        next_actor_id += 1;
        let (px, py) = find_nearest_free_2x2(&chunk.slice.grid, &actors, chunk.default_spawn);
        let mut player = Actor::from_creature_def(pid, player_def, px, py, &mut next_item_id, reg)?;
        player.facing = (0, -1);
        actors.insert(0, player);

        let mut quests = BTreeMap::new();
        for id in dynamic_quests.keys() {
            quests.insert(id.clone(), QuestStatus::NotStarted);
        }

        let start_site = world.site_at(start_coord);
        let region_id = start_site
            .map(|s| format!("site_{}", s.id))
            .unwrap_or_else(|| format!("cell_{}_{}", start_coord.x, start_coord.y));
        let region_name = start_site
            .map(|s| format!("{} Square", s.name))
            .unwrap_or_else(|| "Frontier".to_string());
        let danger_band = world
            .cell(start_coord)
            .map(|c| c.danger_band)
            .unwrap_or(1);

        let mut state = Self {
            seed,
            turn: 1,
            world_tick: 0,
            last_action_ticks: 0,
            next_actor_id,
            next_item_id,
            next_attack_id: 1,
            rng,
            zone_id: ZoneId::World,
            region: RegionMeta {
                region_id,
                region_name,
                danger_band,
                world_x: start_coord.x,
                world_y: start_coord.y,
            },
            grid: chunk.slice.grid,
            visible: vec![false; total],
            explored: vec![false; total],
            actors,
            ground_items: chunk.slice.ground_items,
            props: chunk.slice.props,
            decals: BTreeMap::new(),
            portals: chunk.portals,
            sub_regions: chunk.sub_regions,
            is_outdoor: chunk.is_outdoor,
            cached_zones: BTreeMap::new(),
            cached_chunks: BTreeMap::new(),
            world: Some(world),
            dynamic_quests,
            dynamic_dialogues,
            quests,
            active_dialogue: None,
            event_history: Vec::new(),
        };
        state.recompute_fov();
        state.update_frontier_region_name();
        Ok(state)
    }

    pub fn get_quest_def<'a>(&'a self, quest_id: &str, reg: &'a ContentRegistry) -> Option<&'a QuestDef> {
        if self.zone_id == ZoneId::World {
            self.dynamic_quests.get(quest_id)
        } else {
            reg.quests.get(quest_id)
        }
    }

    pub fn all_quest_defs<'a>(&'a self, reg: &'a ContentRegistry) -> Vec<&'a QuestDef> {
        if self.zone_id == ZoneId::World {
            self.dynamic_quests.values().collect()
        } else {
            reg.quests.values().collect()
        }
    }

    pub fn get_dialogue_def<'a>(&'a self, dialogue_id: &str, reg: &'a ContentRegistry) -> Option<&'a DialogueDef> {
        if self.zone_id == ZoneId::World {
            self.dynamic_dialogues.get(dialogue_id)
        } else {
            reg.dialogues.get(dialogue_id)
        }
    }

    fn initial_quests(reg: &ContentRegistry) -> BTreeMap<String, QuestStatus> {
        let mut map = BTreeMap::new();
        for id in reg.quests.keys() {
            map.insert(id.clone(), QuestStatus::NotStarted);
        }
        map
    }

    pub fn update_frontier_region_name(&mut self) {
        if self.zone_id == ZoneId::World {
            let Some(p) = self.player() else {
                return;
            };
            let cx = p.footprint.x;
            let cy = p.footprint.y;
            if let Some(sr) = self.sub_regions.iter().find(|r| r.contains(cx, cy)) {
                if self.region.region_name != sr.name {
                    self.region.region_name = sr.name.clone();
                }
                return;
            }
            if let Some(world) = &self.world {
                if let Some(site) = world.site_at(world.current_cell) {
                    if self.region.region_name != site.name {
                        self.region.region_name = site.name.clone();
                    }
                }
            }
            return;
        }
        if self.zone_id != ZoneId::Frontier {
            return;
        }
        let Some(p) = self.player() else {
            return;
        };
        let cx = p.footprint.x;
        let cy = p.footprint.y;
        let bid = self.grid.get_building_id(cx, cy);
        let name = if bid == Some(1) {
            "Elder's Cottage"
        } else if bid == Some(2) {
            "Greta's Smithy"
        } else if cy >= 44 {
            "Oakhaven Village Square"
        } else if cy >= 33 {
            "North Keep Road"
        } else if cy >= 20 {
            if cx < 13 {
                "West Cracked Cellar"
            } else if cx > 32 {
                "Breached Courtyard"
            } else {
                "Watchtower Guardroom"
            }
        } else if cy >= 10 {
            if cx > 32 {
                "Breached Courtyard"
            } else {
                "Watchtower Barracks"
            }
        } else if cx > 32 {
            "Breached Courtyard"
        } else {
            "Northern Relic Sanctum"
        };
        if self.region.region_name != name {
            self.region.region_name = name.to_string();
        }
    }

    pub fn quest_status(&self, quest_id: &str) -> QuestStatus {
        self.quests
            .get(quest_id)
            .copied()
            .unwrap_or(QuestStatus::NotStarted)
    }

    pub fn player_has_item_def(&self, def_id: &str) -> bool {
        let Some(p) = self.player() else {
            return false;
        };
        if p.inventory.iter_items().any(|i| i.def_id() == def_id) {
            return true;
        }
        p.equipment
            .all_items()
            .into_iter()
            .any(|i| i.def_id() == def_id)
    }

    pub fn remove_player_item_def(&mut self, def_id: &str) -> Option<ItemInstance> {
        let p_idx = self.player_idx()?;
        let inv_id = self.actors[p_idx]
            .inventory
            .iter_items()
            .find(|i| i.def_id() == def_id)
            .map(|i| i.instance_id);
        if let Some(iid) = inv_id {
            return self.actors[p_idx].inventory.remove_item(iid);
        }
        let eq_id = self.actors[p_idx]
            .equipment
            .all_items()
            .into_iter()
            .find(|i| i.def_id() == def_id)
            .map(|i| i.instance_id);
        if let Some(iid) = eq_id {
            return self.actors[p_idx].equipment.unequip_by_id(iid);
        }
        None
    }

    pub fn player_has_quest_tag(&self, quest_tag: &str) -> bool {
        let Some(p) = self.player() else {
            return false;
        };
        if p.inventory
            .iter_items()
            .any(|i| i.quest_tag.as_deref() == Some(quest_tag))
        {
            return true;
        }
        p.equipment
            .all_items()
            .into_iter()
            .any(|i| i.quest_tag.as_deref() == Some(quest_tag))
    }

    pub fn remove_player_quest_tag(&mut self, quest_tag: &str) -> Option<ItemInstance> {
        let p_idx = self.player_idx()?;
        let inv_id = self.actors[p_idx]
            .inventory
            .iter_items()
            .find(|i| i.quest_tag.as_deref() == Some(quest_tag))
            .map(|i| i.instance_id);
        if let Some(iid) = inv_id {
            return self.actors[p_idx].inventory.remove_item(iid);
        }
        let eq_id = self.actors[p_idx]
            .equipment
            .all_items()
            .into_iter()
            .find(|i| i.quest_tag.as_deref() == Some(quest_tag))
            .map(|i| i.instance_id);
        if let Some(iid) = eq_id {
            return self.actors[p_idx].equipment.unequip_by_id(iid);
        }
        None
    }

    pub fn is_quest_ready_to_turn_in(&self, quest_id: &str, reg: &ContentRegistry) -> bool {
        let Some(q) = self.get_quest_def(quest_id, reg) else {
            return false;
        };
        let st = self.quest_status(quest_id);
        if st == QuestStatus::Completed {
            return false;
        }
        match &q.objective {
            Some(QuestObjective::FetchTaggedItem { quest_tag }) => {
                self.player_has_quest_tag(quest_tag)
            }
            Some(QuestObjective::ClearSiteBoss { site_id }) => self
                .world
                .as_ref()
                .and_then(|w| w.site(*site_id))
                .is_some_and(|s| s.boss_defeated),
            Some(QuestObjective::TalkToSiteNpc { .. }) => st == QuestStatus::Active,
            Some(QuestObjective::FetchItem { item_id }) => self.player_has_item_def(item_id),
            None => self.player_has_item_def(&q.target_item_id),
        }
    }

    pub fn eval_dialogue_condition(&self, cond: &DialogueCondition) -> bool {
        match cond {
            DialogueCondition::QuestStatus { quest_id, status } => {
                self.quest_status(quest_id) == *status
            }
            DialogueCondition::HasItemAndQuestNotCompleted { quest_id, item_id } => {
                self.quest_status(quest_id) != QuestStatus::Completed
                    && self.player_has_item_def(item_id)
            }
            DialogueCondition::HasQuestTagAndNotCompleted {
                quest_id,
                quest_tag,
            } => {
                self.quest_status(quest_id) != QuestStatus::Completed
                    && self.player_has_quest_tag(quest_tag)
            }
            DialogueCondition::BossDefeatedAndQuestNotCompleted {
                quest_id,
                target_site_id,
            } => {
                self.quest_status(quest_id) != QuestStatus::Completed
                    && self
                        .world
                        .as_ref()
                        .and_then(|w| w.site(*target_site_id))
                        .is_some_and(|s| s.boss_defeated)
            }
        }
    }

    pub fn visible_choices_for_active_dialogue<'a>(
        &self,
        reg: &'a ContentRegistry,
    ) -> Vec<DialogueChoiceDef> {
        let Some(active) = &self.active_dialogue else {
            return Vec::new();
        };
        let Some(dlg) = self.get_dialogue_def(&active.dialogue_id, reg) else {
            return Vec::new();
        };
        let Some(node) = dlg.find_node(&active.node_id) else {
            return Vec::new();
        };
        node.choices
            .iter()
            .filter(|ch| {
                ch.condition
                    .as_ref()
                    .is_none_or(|c| self.eval_dialogue_condition(c))
            })
            .cloned()
            .collect()
    }

    pub fn transition_to_zone(
        &mut self,
        target: ZoneId,
        spawn: (i32, i32),
        reg: &ContentRegistry,
    ) -> Result<(), String> {
        if self.zone_id == target {
            return Ok(());
        }
        let Some(p_pos) = self.player_idx() else {
            return Err("No player actor to transition".to_string());
        };
        let mut player = self.actors.remove(p_pos);
        player.footprint.x = spawn.0;
        player.footprint.y = spawn.1;
        player.action_from = None;
        player.action_target = None;
        player.action_kind = ActorActionKind::Idle;

        let departing = ZoneSnapshot {
            region: self.region.clone(),
            grid: self.grid.clone(),
            visible: self.visible.clone(),
            explored: self.explored.clone(),
            actors: std::mem::take(&mut self.actors),
            ground_items: std::mem::take(&mut self.ground_items),
            props: std::mem::take(&mut self.props),
            decals: std::mem::take(&mut self.decals),
            portals: std::mem::take(&mut self.portals),
            sub_regions: std::mem::take(&mut self.sub_regions),
            is_outdoor: self.is_outdoor,
        };
        self.cached_zones.insert(self.zone_id, departing);

        if let Some(snap) = self.cached_zones.remove(&target) {
            self.zone_id = target;
            self.region = snap.region;
            self.grid = snap.grid;
            self.visible = snap.visible;
            self.explored = snap.explored;
            self.actors = snap.actors;
            self.ground_items = snap.ground_items;
            self.props = snap.props;
            self.decals = snap.decals;
            self.portals = snap.portals;
            self.sub_regions = snap.sub_regions;
            self.is_outdoor = snap.is_outdoor;
        } else {
            match target {
                ZoneId::Keep => {
                    let slice = generate_watchtower_slice(
                        reg,
                        &mut self.rng,
                        &mut self.next_actor_id,
                        &mut self.next_item_id,
                    )?;
                    let total = (slice.grid.width * slice.grid.height) as usize;
                    self.zone_id = ZoneId::Keep;
                    self.region = RegionMeta::default();
                    self.grid = slice.grid;
                    self.visible = vec![false; total];
                    self.explored = vec![false; total];
                    self.actors = slice.actors.into_iter().filter(|a| !a.is_player).collect();
                    self.ground_items = slice.ground_items;
                    self.props = slice.props;
                    self.decals = BTreeMap::new();
                    self.portals = Self::keep_return_portals();
                    self.sub_regions = Vec::new();
                    self.is_outdoor = false;
                }
                ZoneId::Village => {
                    let (slice, portals) = generate_village_slice(
                        reg,
                        &mut self.rng,
                        &mut self.next_actor_id,
                        &mut self.next_item_id,
                    )?;
                    let total = (slice.grid.width * slice.grid.height) as usize;
                    self.zone_id = ZoneId::Village;
                    self.region = RegionMeta {
                        region_name: "Oakhaven Village Square".to_string(),
                        ..RegionMeta::default()
                    };
                    self.grid = slice.grid;
                    self.visible = vec![false; total];
                    self.explored = vec![false; total];
                    self.actors = slice.actors.into_iter().filter(|a| !a.is_player).collect();
                    self.ground_items = slice.ground_items;
                    self.props = slice.props;
                    self.decals = BTreeMap::new();
                    self.portals = portals;
                    self.sub_regions = Vec::new();
                    self.is_outdoor = true;
                }
                ZoneId::Frontier => {
                    let slice = generate_frontier_slice(
                        reg,
                        &mut self.rng,
                        &mut self.next_actor_id,
                        &mut self.next_item_id,
                    )?;
                    let total = (slice.grid.width * slice.grid.height) as usize;
                    self.zone_id = ZoneId::Frontier;
                    self.region = RegionMeta {
                        region_id: "oakhaven_frontier".to_string(),
                        region_name: "Oakhaven Village Square".to_string(),
                        ..RegionMeta::default()
                    };
                    self.grid = slice.grid;
                    self.visible = vec![false; total];
                    self.explored = vec![false; total];
                    self.actors = slice.actors.into_iter().filter(|a| !a.is_player).collect();
                    self.ground_items = slice.ground_items;
                    self.props = slice.props;
                    self.decals = BTreeMap::new();
                    self.portals = Vec::new();
                    self.sub_regions = Vec::new();
                    self.is_outdoor = true;
                }
                ZoneId::World => {
                    return Err("Use transition_to_macro_cell for World navigation".to_string());
                }
            }
        }

        player.clear_transient_combat_state();
        player.next_act_tick = self.world_tick;
        self.actors.insert(0, player);
        self.recompute_fov();
        Ok(())
    }

    pub fn transition_to_macro_cell(
        &mut self,
        target: MacroCoord,
        spawn_override: Option<(i32, i32)>,
        reg: &ContentRegistry,
    ) -> Result<(), String> {
        let Some(current_cell) = self.world.as_ref().map(|w| w.current_cell) else {
            return Err("No active WorldMap for macro travel".to_string());
        };
        if !self.world.as_ref().is_some_and(|w| w.in_bounds(target)) {
            return Err(format!("Target cell ({}, {}) is out of bounds", target.x, target.y));
        }
        if current_cell == target {
            return Ok(());
        }
        let Some(p_pos) = self.player_idx() else {
            return Err("No player actor to transition".to_string());
        };
        let mut player = self.actors.remove(p_pos);
        player.action_from = None;
        player.action_target = None;
        player.action_kind = ActorActionKind::Idle;

        let departing = ZoneSnapshot {
            region: self.region.clone(),
            grid: self.grid.clone(),
            visible: self.visible.clone(),
            explored: self.explored.clone(),
            actors: std::mem::take(&mut self.actors),
            ground_items: std::mem::take(&mut self.ground_items),
            props: std::mem::take(&mut self.props),
            decals: std::mem::take(&mut self.decals),
            portals: std::mem::take(&mut self.portals),
            sub_regions: std::mem::take(&mut self.sub_regions),
            is_outdoor: self.is_outdoor,
        };
        self.cached_chunks.insert(current_cell, departing);

        let desired_spawn = if let Some(snap) = self.cached_chunks.remove(&target) {
            self.region = snap.region;
            self.grid = snap.grid;
            self.visible = snap.visible;
            self.explored = snap.explored;
            self.actors = snap.actors;
            self.ground_items = snap.ground_items;
            self.props = snap.props;
            self.decals = snap.decals;
            self.portals = snap.portals;
            self.sub_regions = snap.sub_regions;
            self.is_outdoor = snap.is_outdoor;
            spawn_override.unwrap_or((23, 25))
        } else {
            let chunk = generate_macro_chunk(
                self.world.as_ref().unwrap(),
                target,
                reg,
                &mut self.next_actor_id,
                &mut self.next_item_id,
            )?;
            let total = (chunk.slice.grid.width * chunk.slice.grid.height) as usize;
            let site = self.world.as_ref().unwrap().site_at(target);
            let danger_band = self
                .world
                .as_ref()
                .unwrap()
                .cell(target)
                .map(|c| c.danger_band)
                .unwrap_or(1);
            self.region = RegionMeta {
                region_id: site
                    .map(|s| format!("site_{}", s.id))
                    .unwrap_or_else(|| format!("cell_{}_{}", target.x, target.y)),
                region_name: site
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| format!("Wilds ({},{})", target.x, target.y)),
                danger_band,
                world_x: target.x,
                world_y: target.y,
            };
            self.grid = chunk.slice.grid;
            self.visible = vec![false; total];
            self.explored = vec![false; total];
            self.actors = chunk.slice.actors;
            self.ground_items = chunk.slice.ground_items;
            self.props = chunk.slice.props;
            self.decals = BTreeMap::new();
            self.portals = chunk.portals;
            self.sub_regions = chunk.sub_regions;
            self.is_outdoor = chunk.is_outdoor;
            spawn_override.unwrap_or(chunk.default_spawn)
        };

        if let Some(world) = self.world.as_mut() {
            world.current_cell = target;
            if let Some(c) = world.cell_mut(target) {
                c.discovered = true;
                c.visited = true;
            }
            for dir in crate::world::CardinalDir::ALL {
                if let Some(nc) = world.cell_mut(target.step(dir)) {
                    nc.discovered = true;
                }
            }
        }

        let (sx, sy) = find_nearest_free_2x2(&self.grid, &self.actors, desired_spawn);
        player.footprint.x = sx;
        player.footprint.y = sy;
        player.clear_transient_combat_state();
        player.next_act_tick = self.world_tick;
        self.actors.insert(0, player);
        self.active_dialogue = None;
        self.recompute_fov();
        self.update_frontier_region_name();
        Ok(())
    }

    pub fn player(&self) -> Option<&Actor> {
        self.actors.iter().find(|a| a.is_player)
    }

    pub fn player_idx(&self) -> Option<usize> {
        self.actors.iter().position(|a| a.is_player)
    }

    pub fn is_footprint_visible(&self, fp: Footprint) -> bool {
        fp.tiles()
            .into_iter()
            .any(|(x, y)| self.grid.idx(x, y).is_some_and(|idx| self.visible[idx]))
    }

    pub fn recompute_fov(&mut self) {
        if let Some(p) = self.player() {
            let vis = compute_footprint_fov(&self.grid, p.footprint, p.vision_radius);
            for (i, &v) in vis.iter().enumerate() {
                self.visible[i] = v;
                if v {
                    self.explored[i] = true;
                }
            }
        }
    }

    pub fn is_footprint_free(&self, fp: Footprint, ignore_actor_id: Option<u64>) -> bool {
        !self
            .actors
            .iter()
            .any(|a| a.is_alive() && Some(a.id) != ignore_actor_id && a.footprint.overlaps(fp))
    }

    pub fn living_footprints(&self) -> Vec<Footprint> {
        self.actors
            .iter()
            .filter(|a| a.is_alive())
            .map(|a| a.footprint)
            .collect()
    }

    /// Returns true when the player is alive and no living hostile is visible in FOV or immediate hearing/LOS aggro range.
    pub fn can_player_rest(&self) -> bool {
        let Some(p) = self.player() else {
            return false;
        };
        if !p.is_alive() {
            return false;
        }
        !self.actors.iter().any(|a| {
            a.is_alive()
                && a.id != p.id
                && a.is_hostile_to(p)
                && (self.is_footprint_visible(a.footprint)
                    || (a.footprint.edge_distance(p.footprint) <= 8
                        && has_line_of_sight(&self.grid, p.footprint, a.footprint)))
        })
    }

    /// Projects the chronological initiative queue for visible actors and active telegraphs.
    pub fn initiative_queue(
        &self,
        reg: &ContentRegistry,
        max_entries: usize,
    ) -> Vec<InitiativeEntry> {
        let mut raw: Vec<(u64, bool, bool, u64, InitiativeEntry)> = Vec::new();
        for a in &self.actors {
            if !a.is_alive() || a.is_friendly_npc() {
                continue;
            }
            if !a.is_player && !self.is_footprint_visible(a.footprint) {
                continue;
            }
            let fp_size = format!("{}×{}", a.footprint.w, a.footprint.h);

            if let Some(tel) = &a.telegraph {
                let t_until = tel.executes_at_tick.saturating_sub(self.world_tick);
                raw.push((
                    tel.executes_at_tick,
                    true,
                    a.is_player,
                    a.id,
                    InitiativeEntry {
                        label: tel.attack_name.clone(),
                        actor_id: a.id,
                        is_player: false,
                        is_telegraph: true,
                        ticks_until: t_until,
                        footprint_size: fp_size.clone(),
                    },
                ));
            } else if let Some(pa) = a
                .pending_attack
                .as_ref()
                .filter(|pa| !pa.resolved && pa.impact_tick > self.world_tick)
            {
                let t_until = pa.impact_tick.saturating_sub(self.world_tick);
                raw.push((
                    pa.impact_tick,
                    true,
                    a.is_player,
                    a.id,
                    InitiativeEntry {
                        label: format!("{} HIT", a.name),
                        actor_id: a.id,
                        is_player: a.is_player,
                        is_telegraph: true,
                        ticks_until: t_until,
                        footprint_size: fp_size.clone(),
                    },
                ));
            } else {
                let t_until = a.next_act_tick.saturating_sub(self.world_tick);
                raw.push((
                    a.next_act_tick,
                    false,
                    a.is_player,
                    a.id,
                    InitiativeEntry {
                        label: if a.is_player {
                            "YOU".to_string()
                        } else {
                            a.name.clone()
                        },
                        actor_id: a.id,
                        is_player: a.is_player,
                        is_telegraph: false,
                        ticks_until: t_until,
                        footprint_size: fp_size.clone(),
                    },
                ));

                // Project second action for fast visible actors so tempo differences are clear
                if !a.is_player {
                    let est_step = a.move_ticks(1, 0, false, reg).min(a.attack_ticks(reg));
                    let second_tick = a.next_act_tick + est_step;
                    raw.push((
                        second_tick,
                        false,
                        false,
                        a.id,
                        InitiativeEntry {
                            label: a.name.clone(),
                            actor_id: a.id,
                            is_player: false,
                            is_telegraph: false,
                            ticks_until: second_tick.saturating_sub(self.world_tick),
                            footprint_size: fp_size,
                        },
                    ));
                }
            }
        }

        raw.sort_by_key(|(tick, is_tel, is_p, id, _)| (*tick, !*is_tel, !*is_p, *id));
        raw.into_iter()
            .take(max_entries)
            .map(|(_, _, _, _, entry)| entry)
            .collect()
    }
}

/// Pure headless simulation step: `(GameState, PlayerAction) -> Vec<GameEvent>`.
pub fn step_action(
    state: &mut GameState,
    reg: &ContentRegistry,
    action: PlayerAction,
) -> Vec<GameEvent> {
    let mut events = Vec::new();
    let Some(p_idx) = state.player_idx() else {
        events.push(GameEvent::Error {
            tick: state.world_tick,
            message: "No player actor in state".into(),
        });
        return events;
    };
    if !state.actors[p_idx].is_alive() {
        let already_fallen = matches!(
            state.event_history.last(),
            Some(GameEvent::Error { message, .. }) if message.starts_with("You have fallen")
        );
        if !already_fallen {
            let err = GameEvent::Error {
                tick: state.world_tick,
                message: "You have fallen. Start a new run to try again.".into(),
            };
            state.event_history.push(err.clone());
            events.push(err);
        }
        return events;
    }

    let now = state.world_tick;
    for a in &mut state.actors {
        cleanup_expired_combat_state(a, now);
    }
    let mut delta_t: u64 = 0;
    let mut is_resting = false;

    match action {
        PlayerAction::Move { dx, dy } => {
            let dx = dx.clamp(-1, 1);
            let dy = dy.clamp(-1, 1);
            if dx == 0 && dy == 0 {
                return events;
            }
            let p_id = state.actors[p_idx].id;
            let p_fp = state.actors[p_idx].footprint;
            state.actors[p_idx].facing = (dx, dy);

            let dest = p_fp.shifted(dx, dy);

            if let Some(target_idx) = state.actors.iter().position(|a| {
                a.is_alive()
                    && a.id != p_id
                    && a.is_hostile_to(&state.actors[p_idx])
                    && a.footprint.overlaps(dest)
            }) {
                let target_id = state.actors[target_idx].id;
                delta_t = execute_player_attack(state, reg, p_idx, target_id, &mut events);
            } else if let Some(npc_idx) = state.actors.iter().position(|a| {
                a.is_alive() && a.id != p_id && a.is_friendly_npc() && a.footprint.overlaps(dest)
            }) {
                let npc_id = state.actors[npc_idx].id;
                open_npc_dialogue(state, reg, p_idx, npc_id, &mut events);
            } else if let Some(door_id) = closed_door_on_footprint(&state.grid, dest) {
                let fps = state.living_footprints();
                if let Ok(open) = state.grid.toggle_linked_door(door_id, &fps) {
                    events.push(GameEvent::DoorToggled {
                        tick: now,
                        door_id,
                        open,
                    });
                    delta_t = state.actors[p_idx].scale_ticks(BASE_DOOR_TICKS, 1.0, reg);
                    record_actor_action(
                        &mut state.actors[p_idx],
                        ActorActionKind::Interact,
                        now,
                        delta_t,
                        None,
                        None,
                    );
                }
            } else if state.grid.can_place_footprint(dest)
                && state.is_footprint_free(dest, Some(p_id))
            {
                state.actors[p_idx].footprint = dest;
                delta_t = state.actors[p_idx].move_ticks(dx, dy, false, reg);
                record_actor_action(
                    &mut state.actors[p_idx],
                    ActorActionKind::Move,
                    now,
                    delta_t,
                    Some((p_fp.x, p_fp.y)),
                    None,
                );
                events.push(GameEvent::Moved {
                    tick: now,
                    actor_id: p_id,
                    from_x: p_fp.x,
                    from_y: p_fp.y,
                    x: dest.x,
                    y: dest.y,
                    duration_ticks: delta_t,
                    nudged: false,
                });
            } else if let Some(nudged) = state
                .grid
                .try_auto_nudge(p_fp, dx, dy, |fp| state.is_footprint_free(fp, Some(p_id)))
            {
                state.actors[p_idx].footprint = nudged;
                delta_t = state.actors[p_idx].move_ticks(dx, dy, true, reg);
                record_actor_action(
                    &mut state.actors[p_idx],
                    ActorActionKind::Move,
                    now,
                    delta_t,
                    Some((p_fp.x, p_fp.y)),
                    None,
                );
                events.push(GameEvent::Moved {
                    tick: now,
                    actor_id: p_id,
                    from_x: p_fp.x,
                    from_y: p_fp.y,
                    x: nudged.x,
                    y: nudged.y,
                    duration_ticks: delta_t,
                    nudged: true,
                });
            } else {
                events.push(GameEvent::Info {
                    tick: now,
                    message: "Path blocked.".into(),
                });
            }
            if delta_t > 0 {
                state.active_dialogue = None;
                state.update_frontier_region_name();
                let cur_fp = state.actors[p_idx].footprint;
                if let Some(portal) = state
                    .portals
                    .iter()
                    .find(|pt| cur_fp.overlaps(pt.footprint()))
                    .cloned()
                {
                    if let Some((mx, my)) = portal.target_macro {
                        if state
                            .transition_to_macro_cell(
                                MacroCoord::new(mx, my),
                                Some(portal.target_spawn),
                                reg,
                            )
                            .is_ok()
                        {
                            events.push(GameEvent::Info {
                                tick: now,
                                message: format!("Entered {}.", state.region.region_name),
                            });
                        }
                    } else if state
                        .transition_to_zone(portal.target_zone, portal.target_spawn, reg)
                        .is_ok()
                    {
                        events.push(GameEvent::Info {
                            tick: now,
                            message: format!("Entered {}.", state.region.region_name),
                        });
                    }
                }
            }
        }
        PlayerAction::Attack { target_id } => {
            delta_t = execute_player_attack(state, reg, p_idx, target_id, &mut events);
        }
        PlayerAction::ToggleDoor { door_id } => {
            let p_fp = state.actors[p_idx].footprint;
            let resolved_id = door_id.or_else(|| state.grid.adjacent_door_id(p_fp));
            match resolved_id {
                Some(id) => {
                    let fps = state.living_footprints();
                    match state.grid.toggle_linked_door(id, &fps) {
                        Ok(open) => {
                            events.push(GameEvent::DoorToggled {
                                tick: now,
                                door_id: id,
                                open,
                            });
                            delta_t = state.actors[p_idx].scale_ticks(BASE_DOOR_TICKS, 1.0, reg);
                            record_actor_action(
                                &mut state.actors[p_idx],
                                ActorActionKind::Interact,
                                now,
                                delta_t,
                                None,
                                None,
                            );
                        }
                        Err(msg) => events.push(GameEvent::Error {
                            tick: now,
                            message: msg,
                        }),
                    }
                }
                None => events.push(GameEvent::Info {
                    tick: now,
                    message: "No adjacent linked door to toggle.".into(),
                }),
            }
        }
        PlayerAction::PickupItem { instance_id } => {
            let p_fp = state.actors[p_idx].footprint;
            if let Some(pos) = state.ground_items.iter().position(|g| {
                g.item.instance_id == instance_id
                    && Footprint::new(g.x, g.y, 1, 1).edge_distance(p_fp) <= 1
            }) {
                let can_stack = {
                    let g_item = &state.ground_items[pos].item;
                    if let ItemKind::Ammo(ref aid) = g_item.kind {
                        reg.ammo.get(aid).is_some_and(|def| {
                            state.actors[p_idx].inventory.placements.iter().any(|p| {
                                p.item.def_id() == aid.as_str()
                                    && p.item.material_id == g_item.material_id
                                    && p.item.quantity + g_item.quantity <= def.max_stack
                            })
                        })
                    } else {
                        false
                    }
                };
                let (w, h) = state.ground_items[pos].item.grid_size(reg);
                if can_stack || state.actors[p_idx].inventory.find_first_fit(w, h).is_some() {
                    let g = state.ground_items.remove(pos);
                    let picked_def_id = g.item.def_id().to_string();
                    let name = g.item.display_name(reg);
                    let _ = state.actors[p_idx]
                        .inventory
                        .auto_place_or_stack_item(g.item, reg);
                    events.push(GameEvent::ItemPickedUp {
                        tick: now,
                        instance_id,
                        item_name: name,
                    });
                    notify_if_quest_item_acquired(state, reg, &picked_def_id, now, &mut events);
                    delta_t = state.actors[p_idx].scale_ticks(BASE_PICKUP_TICKS, 1.0, reg);
                    record_actor_action(
                        &mut state.actors[p_idx],
                        ActorActionKind::Interact,
                        now,
                        delta_t,
                        None,
                        None,
                    );
                } else {
                    events.push(GameEvent::Error {
                        tick: now,
                        message: "Backpack grid is full.".into(),
                    });
                }
            } else {
                events.push(GameEvent::Info {
                    tick: now,
                    message: "Item is out of reach.".into(),
                });
            }
        }
        PlayerAction::PickupNearby => {
            let p_fp = state.actors[p_idx].footprint;
            let mut picked = 0usize;
            let mut idx = 0usize;
            while idx < state.ground_items.len() {
                let g = &state.ground_items[idx];
                if Footprint::new(g.x, g.y, 1, 1).edge_distance(p_fp) <= 1 {
                    let can_stack = if let ItemKind::Ammo(ref aid) = g.item.kind {
                        reg.ammo.get(aid).is_some_and(|def| {
                            state.actors[p_idx].inventory.placements.iter().any(|p| {
                                p.item.def_id() == aid.as_str()
                                    && p.item.material_id == g.item.material_id
                                    && p.item.quantity + g.item.quantity <= def.max_stack
                            })
                        })
                    } else {
                        false
                    };
                    let (w, h) = g.item.grid_size(reg);
                    if can_stack || state.actors[p_idx].inventory.find_first_fit(w, h).is_some() {
                        let removed = state.ground_items.remove(idx);
                        let iid = removed.item.instance_id;
                        let picked_def_id = removed.item.def_id().to_string();
                        let name = removed.item.display_name(reg);
                        let _ = state.actors[p_idx]
                            .inventory
                            .auto_place_or_stack_item(removed.item, reg);
                        events.push(GameEvent::ItemPickedUp {
                            tick: now,
                            instance_id: iid,
                            item_name: name,
                        });
                        notify_if_quest_item_acquired(state, reg, &picked_def_id, now, &mut events);
                        picked += 1;
                    } else {
                        idx += 1;
                    }
                } else {
                    idx += 1;
                }
            }
            if picked > 0 {
                delta_t = state.actors[p_idx].scale_ticks(BASE_PICKUP_TICKS, 1.0, reg);
                record_actor_action(
                    &mut state.actors[p_idx],
                    ActorActionKind::Interact,
                    now,
                    delta_t,
                    None,
                    None,
                );
            } else {
                events.push(GameEvent::Info {
                    tick: now,
                    message: "No loot within reach (or pack full).".into(),
                });
            }
        }
        PlayerAction::EquipItem { instance_id, slot } => {
            if let Some(placed) = state.actors[p_idx].inventory.get_item(instance_id).cloned() {
                let item = placed.item;
                if let Err(msg) = Equipment::validate_for_anatomy(
                    &item,
                    None,
                    &state.actors[p_idx].available_zones,
                    &state.actors[p_idx].available_sockets,
                    reg,
                ) {
                    events.push(GameEvent::Error {
                        tick: now,
                        message: msg,
                    });
                } else {
                    let saved_eq = state.actors[p_idx].equipment.clone();
                    let saved_inv = state.actors[p_idx].inventory.clone();
                    let _ = state.actors[p_idx].inventory.remove_item(instance_id);
                    let name = item.display_name(reg);
                    let base_equip = item.equip_ticks(reg);
                    match state.actors[p_idx].equipment.equip_item(item, slot, reg) {
                        Ok(displaced) => {
                            let mut all_fit = true;
                            for d in displaced {
                                if state.actors[p_idx]
                                    .inventory
                                    .auto_place_item(d, reg)
                                    .is_err()
                                {
                                    all_fit = false;
                                    break;
                                }
                            }
                            if all_fit {
                                events.push(GameEvent::ItemEquipped {
                                    tick: now,
                                    instance_id,
                                    item_name: name,
                                });
                                delta_t = state.actors[p_idx].scale_ticks(base_equip, 1.0, reg);
                                record_actor_action(
                                    &mut state.actors[p_idx],
                                    ActorActionKind::Equip,
                                    now,
                                    delta_t,
                                    None,
                                    None,
                                );
                            } else {
                                state.actors[p_idx].equipment = saved_eq;
                                state.actors[p_idx].inventory = saved_inv;
                                events.push(GameEvent::Error {
                                    tick: now,
                                    message: "Not enough space in backpack for displaced gear."
                                        .into(),
                                });
                            }
                        }
                        Err(msg) => {
                            state.actors[p_idx].equipment = saved_eq;
                            state.actors[p_idx].inventory = saved_inv;
                            events.push(GameEvent::Error {
                                tick: now,
                                message: msg,
                            });
                        }
                    }
                }
            } else {
                events.push(GameEvent::Error {
                    tick: now,
                    message: "Item not found in backpack.".into(),
                });
            }
        }
        PlayerAction::UnequipItem { instance_id } => {
            let saved_eq = state.actors[p_idx].equipment.clone();
            if let Some(item) = state.actors[p_idx].equipment.unequip_by_id(instance_id) {
                let name = item.display_name(reg);
                let base_equip = item.equip_ticks(reg);
                if state.actors[p_idx]
                    .inventory
                    .auto_place_item(item, reg)
                    .is_ok()
                {
                    events.push(GameEvent::ItemUnequipped {
                        tick: now,
                        instance_id,
                        item_name: name,
                    });
                    delta_t = state.actors[p_idx].scale_ticks(base_equip, 1.0, reg);
                    record_actor_action(
                        &mut state.actors[p_idx],
                        ActorActionKind::Equip,
                        now,
                        delta_t,
                        None,
                        None,
                    );
                } else {
                    state.actors[p_idx].equipment = saved_eq;
                    events.push(GameEvent::Error {
                        tick: now,
                        message: "Backpack grid is full.".into(),
                    });
                }
            } else {
                events.push(GameEvent::Error {
                    tick: now,
                    message: "Equipped item not found.".into(),
                });
            }
        }
        PlayerAction::DropItem { instance_id } => {
            let p_fp = state.actors[p_idx].footprint;
            let removed = state.actors[p_idx]
                .inventory
                .remove_item(instance_id)
                .or_else(|| state.actors[p_idx].equipment.unequip_by_id(instance_id));

            if let Some(item) = removed {
                let name = item.display_name(reg);
                state.ground_items.push(GroundItem {
                    x: p_fp.x,
                    y: p_fp.y,
                    item,
                });
                events.push(GameEvent::ItemDropped {
                    tick: now,
                    instance_id,
                    item_name: name,
                });
                delta_t = state.actors[p_idx].scale_ticks(BASE_DROP_TICKS, 1.0, reg);
                record_actor_action(
                    &mut state.actors[p_idx],
                    ActorActionKind::Equip,
                    now,
                    delta_t,
                    None,
                    None,
                );
            } else {
                events.push(GameEvent::Error {
                    tick: now,
                    message: "Item not found to drop.".into(),
                });
            }
        }
        PlayerAction::UseItem { item_id } => {
            if let Some(placed) = state.actors[p_idx].inventory.get_item(item_id).cloned() {
                let item = placed.item;
                if let ItemKind::Consumable(def_id) = &item.kind {
                    if let Some(def) = reg.consumables.get(def_id).cloned() {
                        state.actors[p_idx].inventory.remove_item(item_id);
                        let item_name = item.display_name(reg);
                        let p = &mut state.actors[p_idx];
                        let prev_hp = p.hp;
                        let prev_stm = p.stamina;
                        let was_bleeding = p.bleed_turns > 0;
                        p.hp = (p.hp + def.heal_hp).min(p.max_hp);
                        p.stamina = (p.stamina + def.restore_stamina).min(p.max_stamina);
                        let bleed_cured = def.stops_bleeding && was_bleeding;
                        if def.stops_bleeding {
                            p.bleed_turns = 0;
                        }
                        let hp_restored = (p.hp - prev_hp).max(0);
                        let stamina_restored = (p.stamina - prev_stm).max(0);
                        let reduction = p.equipment.accessory_totals(reg).consumable_tick_reduction;
                        let use_ticks = def.use_ticks.saturating_sub(reduction).max(10);
                        delta_t = p.scale_ticks(use_ticks, 1.0, reg);
                        record_actor_action(
                            &mut state.actors[p_idx],
                            ActorActionKind::Interact,
                            now,
                            delta_t,
                            None,
                            None,
                        );
                        events.push(GameEvent::ItemUsed {
                            tick: now,
                            instance_id: item_id,
                            item_name,
                            hp_restored,
                            stamina_restored,
                            bleed_cured,
                        });
                    } else {
                        events.push(GameEvent::Error {
                            tick: now,
                            message: format!("Unknown consumable '{def_id}'."),
                        });
                    }
                } else {
                    events.push(GameEvent::Error {
                        tick: now,
                        message: "That item cannot be consumed.".into(),
                    });
                }
            } else {
                events.push(GameEvent::Error {
                    tick: now,
                    message: "Consumable not found in backpack.".into(),
                });
            }
        }
        PlayerAction::MoveInventoryItem {
            item_id,
            to_x,
            to_y,
        } => {
            if let Err(msg) = state.actors[p_idx]
                .inventory
                .move_or_swap_item(item_id, to_x, to_y)
            {
                events.push(GameEvent::Error {
                    tick: now,
                    message: msg,
                });
            }
        }
        PlayerAction::EquipItemToSlot {
            item_id,
            target_slot,
        } => {
            let p_fp = state.actors[p_idx].footprint;
            let from_pack = state.actors[p_idx]
                .inventory
                .get_item(item_id)
                .cloned()
                .map(|p| p.item);
            let ground_pos = if from_pack.is_none() {
                state.ground_items.iter().position(|g| {
                    g.item.instance_id == item_id
                        && Footprint::new(g.x, g.y, 1, 1).edge_distance(p_fp) <= 1
                })
            } else {
                None
            };
            let candidate = from_pack
                .clone()
                .or_else(|| ground_pos.map(|pos| state.ground_items[pos].item.clone()));

            if let Some(item) = candidate {
                if let Err(msg) = Equipment::validate_for_anatomy(
                    &item,
                    target_slot,
                    &state.actors[p_idx].available_zones,
                    &state.actors[p_idx].available_sockets,
                    reg,
                ) {
                    events.push(GameEvent::Error {
                        tick: now,
                        message: msg,
                    });
                } else {
                    let saved_eq = state.actors[p_idx].equipment.clone();
                    let saved_inv = state.actors[p_idx].inventory.clone();
                    if from_pack.is_some() {
                        state.actors[p_idx].inventory.remove_item(item_id);
                    }
                    let name = item.display_name(reg);
                    let base_equip = item.equip_ticks(reg);
                    let pref_slot = target_slot.map(|s| s.to_equip_slot());
                    match state.actors[p_idx]
                        .equipment
                        .equip_item(item, pref_slot, reg)
                    {
                        Ok(displaced) => {
                            let mut all_fit = true;
                            for d in displaced {
                                if state.actors[p_idx]
                                    .inventory
                                    .auto_place_item(d, reg)
                                    .is_err()
                                {
                                    all_fit = false;
                                    break;
                                }
                            }
                            if all_fit {
                                if let Some(gpos) = ground_pos {
                                    state.ground_items.remove(gpos);
                                }
                                events.push(GameEvent::ItemEquipped {
                                    tick: now,
                                    instance_id: item_id,
                                    item_name: name,
                                });
                                delta_t = state.actors[p_idx].scale_ticks(base_equip, 1.0, reg);
                                record_actor_action(
                                    &mut state.actors[p_idx],
                                    ActorActionKind::Equip,
                                    now,
                                    delta_t,
                                    None,
                                    None,
                                );
                            } else {
                                state.actors[p_idx].equipment = saved_eq;
                                state.actors[p_idx].inventory = saved_inv;
                                events.push(GameEvent::Error {
                                    tick: now,
                                    message: "Not enough space in backpack for displaced gear."
                                        .into(),
                                });
                            }
                        }
                        Err(msg) => {
                            state.actors[p_idx].equipment = saved_eq;
                            state.actors[p_idx].inventory = saved_inv;
                            events.push(GameEvent::Error {
                                tick: now,
                                message: msg,
                            });
                        }
                    }
                }
            } else {
                events.push(GameEvent::Error {
                    tick: now,
                    message: "Item not found in backpack or nearby ground.".into(),
                });
            }
        }
        PlayerAction::UnequipSlotToGrid {
            source_slot,
            to_x,
            to_y,
        } => {
            let saved_eq = state.actors[p_idx].equipment.clone();
            if let Some(item) = state.actors[p_idx].equipment.unequip_slot(source_slot) {
                let iid = item.instance_id;
                let name = item.display_name(reg);
                let base_equip = item.equip_ticks(reg);
                let place_res = match (to_x, to_y) {
                    (Some(x), Some(y)) => state.actors[p_idx].inventory.place_item(item, x, y, reg),
                    _ => state.actors[p_idx]
                        .inventory
                        .auto_place_item(item, reg)
                        .map(|_| ()),
                };
                if let Err(msg) = place_res {
                    state.actors[p_idx].equipment = saved_eq;
                    events.push(GameEvent::Error {
                        tick: now,
                        message: msg,
                    });
                } else {
                    events.push(GameEvent::ItemUnequipped {
                        tick: now,
                        instance_id: iid,
                        item_name: name,
                    });
                    delta_t = state.actors[p_idx].scale_ticks(base_equip, 1.0, reg);
                    record_actor_action(
                        &mut state.actors[p_idx],
                        ActorActionKind::Equip,
                        now,
                        delta_t,
                        None,
                        None,
                    );
                }
            } else {
                events.push(GameEvent::Error {
                    tick: now,
                    message: "No equipped item in that slot.".into(),
                });
            }
        }
        PlayerAction::PickupItemToGrid {
            item_id,
            to_x,
            to_y,
        } => {
            let p_fp = state.actors[p_idx].footprint;
            if let Some(pos) = state.ground_items.iter().position(|g| {
                g.item.instance_id == item_id
                    && Footprint::new(g.x, g.y, 1, 1).edge_distance(p_fp) <= 1
            }) {
                let (w, h) = state.ground_items[pos].item.grid_size(reg);
                if state.actors[p_idx]
                    .inventory
                    .can_place(to_x, to_y, w, h, None)
                {
                    let g = state.ground_items.remove(pos);
                    let picked_def_id = g.item.def_id().to_string();
                    let name = g.item.display_name(reg);
                    let _ = state.actors[p_idx]
                        .inventory
                        .place_item(g.item, to_x, to_y, reg);
                    events.push(GameEvent::ItemPickedUp {
                        tick: now,
                        instance_id: item_id,
                        item_name: name,
                    });
                    notify_if_quest_item_acquired(state, reg, &picked_def_id, now, &mut events);
                    delta_t = state.actors[p_idx].scale_ticks(BASE_PICKUP_TICKS, 1.0, reg);
                    record_actor_action(
                        &mut state.actors[p_idx],
                        ActorActionKind::Interact,
                        now,
                        delta_t,
                        None,
                        None,
                    );
                } else {
                    events.push(GameEvent::Error {
                        tick: now,
                        message: "Target backpack cells are occupied or out of bounds.".into(),
                    });
                }
            } else {
                events.push(GameEvent::Info {
                    tick: now,
                    message: "Item is out of reach.".into(),
                });
            }
        }
        PlayerAction::DropEquippedOrPackItem { item_id } => {
            let p_fp = state.actors[p_idx].footprint;
            let removed = state.actors[p_idx]
                .inventory
                .remove_item(item_id)
                .or_else(|| state.actors[p_idx].equipment.unequip_by_id(item_id));
            if let Some(item) = removed {
                let name = item.display_name(reg);
                state.ground_items.push(GroundItem {
                    x: p_fp.x,
                    y: p_fp.y,
                    item,
                });
                events.push(GameEvent::ItemDropped {
                    tick: now,
                    instance_id: item_id,
                    item_name: name,
                });
                delta_t = state.actors[p_idx].scale_ticks(25, 1.0, reg);
                record_actor_action(
                    &mut state.actors[p_idx],
                    ActorActionKind::Equip,
                    now,
                    delta_t,
                    None,
                    None,
                );
            } else {
                events.push(GameEvent::Error {
                    tick: now,
                    message: "Item not found to drop.".into(),
                });
            }
        }
        PlayerAction::TalkTo { target_id } => {
            open_npc_dialogue(state, reg, p_idx, target_id, &mut events);
        }
        PlayerAction::DialogueReply { choice_id } => {
            handle_dialogue_reply(state, reg, p_idx, &choice_id, &mut events);
        }
        PlayerAction::CloseDialogue => {
            if let Some(prev) = state.active_dialogue.take() {
                events.push(GameEvent::DialogueEnded {
                    tick: now,
                    npc_id: prev.npc_id,
                });
            }
        }
        PlayerAction::TravelToMacroCell { x, y } => {
            if state.zone_id != ZoneId::World || state.world.is_none() {
                events.push(GameEvent::Error {
                    tick: now,
                    message: "World travel is only available in World mode.".into(),
                });
            } else if !state.can_player_rest() {
                events.push(GameEvent::Error {
                    tick: now,
                    message: "Cannot fast-travel while enemies are nearby.".into(),
                });
            } else {
                let target = MacroCoord::new(x, y);
                let travel_ticks = if let Some(world) = state.world.as_mut() {
                    let from = world.current_cell;
                    if let Some(path) = world.find_macro_path(from, target) {
                        for step_coord in &path {
                            if let Some(c) = world.cell_mut(*step_coord) {
                                c.discovered = true;
                            }
                        }
                        (path.len().saturating_sub(1) as u64) * 120
                    } else {
                        0
                    }
                } else {
                    0
                };
                match state.transition_to_macro_cell(target, None, reg) {
                    Ok(()) => {
                        if travel_ticks > 0 {
                            state.world_tick = state.world_tick.saturating_add(travel_ticks);
                            state.last_action_ticks = travel_ticks;
                            if let Some(pi) = state.player_idx() {
                                state.actors[pi].next_act_tick = state.world_tick;
                            }
                        }
                        events.push(GameEvent::Info {
                            tick: state.world_tick,
                            message: format!("Traveled to {}.", state.region.region_name),
                        });
                    }
                    Err(msg) => {
                        events.push(GameEvent::Error {
                            tick: now,
                            message: msg,
                        });
                    }
                }
            }
        }
        PlayerAction::Rest => {
            if !state.can_player_rest() {
                events.push(GameEvent::Info {
                    tick: now,
                    message: "Cannot rest with hostiles in sight!".into(),
                });
            } else {
                let p = &mut state.actors[p_idx];
                let prev_hp = p.hp;
                let prev_stm = p.stamina;
                let bleed_cured = p.bleed_turns > 0;
                p.bleed_turns = 0;
                let rest_cap = (p.max_hp * 3) / 4;
                if p.hp < rest_cap {
                    p.hp = rest_cap;
                }
                p.stamina = p.max_stamina;
                let hp_restored = (p.hp - prev_hp).max(0);
                let stamina_restored = (p.stamina - prev_stm).max(0);
                delta_t = BASE_REST_TICKS;
                is_resting = true;
                record_actor_action(p, ActorActionKind::Wait, now, delta_t, None, None);
                events.push(GameEvent::Rested {
                    tick: now,
                    hp_restored,
                    stamina_restored,
                    bleed_cured,
                    duration_ticks: delta_t,
                });
            }
        }
        PlayerAction::Wait => delta_t = execute_player_wait(state, p_idx, &mut events),
    }

    state.actors[p_idx].refresh_derived_stats(reg);

    if delta_t > 0 {
        state.turn += 1;
        let mut player_next = now + delta_t;
        state.actors[p_idx].next_act_tick = player_next;

        // Discrete-event chronological timeline loop
        loop {
            let Some(p_cur) = state.player() else {
                break;
            };
            if !p_cur.is_alive() {
                break;
            }

            #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
            enum TimelineEventKind {
                Impact = 0,
                AiDecision = 1,
            }

            let mut best: Option<(u64, TimelineEventKind, u64, usize)> = None;
            for (idx, a) in state.actors.iter().enumerate() {
                if !a.is_alive() {
                    continue;
                }
                if let Some(pa) = &a.pending_attack {
                    if !pa.resolved && pa.impact_tick <= player_next {
                        let cand = (pa.impact_tick, TimelineEventKind::Impact, a.id, idx);
                        if best.is_none_or(|b| cand < b) {
                            best = Some(cand);
                        }
                    }
                }
                if !a.is_player && a.next_act_tick <= player_next {
                    let cand = (a.next_act_tick, TimelineEventKind::AiDecision, a.id, idx);
                    if best.is_none_or(|b| cand < b) {
                        best = Some(cand);
                    }
                }
            }

            let Some((ev_tick, ev_kind, _aid, act_idx)) = best else {
                break;
            };

            if ev_tick > state.world_tick {
                state.world_tick = ev_tick;
            }

            // Advance continuous status effects up to state.world_tick
            advance_actor_statuses(state, reg, act_idx, state.world_tick, &mut events);
            let Some(cur_p_idx) = state.player_idx() else {
                break;
            };
            if cur_p_idx != act_idx {
                advance_actor_statuses(state, reg, cur_p_idx, state.world_tick, &mut events);
            }
            if !state.actors[cur_p_idx].is_alive() {
                break;
            }
            if !state.actors[act_idx].is_alive() {
                state.actors[act_idx].clear_transient_combat_state();
                continue;
            }

            let cur_tick = state.world_tick;
            cleanup_expired_combat_state(&mut state.actors[act_idx], cur_tick);
            if cur_p_idx != act_idx {
                cleanup_expired_combat_state(&mut state.actors[cur_p_idx], cur_tick);
            }

            match ev_kind {
                TimelineEventKind::Impact => {
                    resolve_pending_attack(state, reg, act_idx, &mut player_next, &mut events);
                }
                TimelineEventKind::AiDecision => {
                    let npc_delta = run_single_ai_step(state, reg, act_idx, cur_p_idx, &mut events);
                    state.actors[act_idx].next_act_tick = state.world_tick + npc_delta.max(10);

                    if is_resting {
                        let p_fp = state.actors[cur_p_idx].footprint;
                        let p_vis = state.actors[cur_p_idx].vision_radius;
                        let a_fp = state.actors[act_idx].footprint;
                        if state.actors[act_idx].is_alive()
                            && state.actors[act_idx].is_hostile_to(&state.actors[cur_p_idx])
                            && a_fp.edge_distance(p_fp) <= p_vis
                            && has_line_of_sight(&state.grid, p_fp, a_fp)
                        {
                            player_next = state.world_tick;
                            state.actors[cur_p_idx].next_act_tick = player_next;
                            events.push(GameEvent::Info {
                                tick: state.world_tick,
                                message: "Your rest is interrupted by a nearby hostile!".into(),
                            });
                            break;
                        }
                    }
                }
            }
        }

        // Advance world_tick to player's next_act_tick if player survived
        if state.player().is_some_and(|p| p.is_alive()) {
            state.world_tick = state.world_tick.max(player_next);
            state.last_action_ticks = state.world_tick.saturating_sub(now);
            let mut ids: Vec<u64> = state
                .actors
                .iter()
                .filter(|a| a.is_alive())
                .map(|a| a.id)
                .collect();
            ids.sort();
            for aid in ids {
                if let Some(idx) = state.actors.iter().position(|a| a.id == aid) {
                    advance_actor_statuses(state, reg, idx, state.world_tick, &mut events);
                    cleanup_expired_combat_state(&mut state.actors[idx], state.world_tick);
                    if !state.actors[idx].is_player
                        && state.actors[idx].action_end_tick > state.actors[idx].action_start_tick
                        && state.actors[idx].action_end_tick < state.world_tick
                    {
                        state.actors[idx].action_kind = ActorActionKind::Idle;
                        state.actors[idx].action_start_tick = 0;
                        state.actors[idx].action_end_tick = 0;
                        state.actors[idx].action_from = None;
                        state.actors[idx].action_target = None;
                    }
                }
            }
        } else {
            state.last_action_ticks = state.world_tick.saturating_sub(now);
        }

        state.recompute_fov();
    }

    state.event_history.extend(events.iter().cloned());
    if state.event_history.len() > 200 {
        let excess = state.event_history.len() - 200;
        state.event_history.drain(0..excess);
    }

    events
}

/// Evaluates continuous status effects (Bleed, Stamina regen, Stagger decay) strictly per 100 world ticks (1.00s).
fn advance_actor_statuses(
    state: &mut GameState,
    reg: &ContentRegistry,
    idx: usize,
    target_tick: u64,
    events: &mut Vec<GameEvent>,
) {
    while state.actors[idx].is_alive()
        && target_tick.saturating_sub(state.actors[idx].last_status_tick) >= 100
    {
        state.actors[idx].last_status_tick += 100;
        let tick = state.actors[idx].last_status_tick;

        if state.actors[idx].bleed_turns > 0 {
            state.actors[idx].bleed_turns -= 1;
            state.actors[idx].hp = (state.actors[idx].hp - 1).max(0);
            let fp = state.actors[idx].footprint;
            state.decals.insert((fp.x, fp.y), DecalKind::Blood);
            if !state.actors[idx].is_alive() {
                handle_actor_death(
                    state,
                    reg,
                    idx,
                    DeathInfo {
                        death_tick: tick,
                        impact_tick: tick,
                        impulse_dir: [0.0, 0.0],
                        impact_force: 0.0,
                        hit_zone: HitZone::Torso,
                        attacker_id: None,
                        weapon_name: None,
                    },
                    events,
                );
                break;
            }
        }

        let max_s = state.actors[idx].max_stamina;
        state.actors[idx].stamina = (state.actors[idx].stamina + 4).min(max_s);
    }
}

fn closed_door_on_footprint(grid: &TileGrid, fp: Footprint) -> Option<u32> {
    for (tx, ty) in fp.tiles() {
        if let Some(TileKind::LinkedDoor {
            door_id,
            open: false,
        }) = grid.get(tx, ty)
        {
            return Some(door_id);
        }
    }
    None
}

fn execute_player_attack(
    state: &mut GameState,
    reg: &ContentRegistry,
    p_idx: usize,
    target_id: u64,
    events: &mut Vec<GameEvent>,
) -> u64 {
    let now = state.world_tick;
    if state.actors[p_idx]
        .pending_attack
        .as_ref()
        .is_some_and(|pending| !pending.resolved)
    {
        events.push(GameEvent::Info {
            tick: now,
            message: "You are already committed to a swing.".into(),
        });
        return 0;
    }
    let Some(t_idx) = state
        .actors
        .iter()
        .position(|a| a.id == target_id && a.is_alive())
    else {
        events.push(GameEvent::Info {
            tick: now,
            message: "Target is no longer alive.".into(),
        });
        return 0;
    };
    if !state.actors[t_idx].is_hostile_to(&state.actors[p_idx]) {
        events.push(GameEvent::Info {
            tick: now,
            message: format!("{} is friendly.", state.actors[t_idx].name),
        });
        return 0;
    }
    let p_fp = state.actors[p_idx].footprint;
    let t_fp = state.actors[t_idx].footprint;
    let (pcx, pcy) = p_fp.center_f32();
    let (tcx, tcy) = t_fp.center_f32();
    let fdx = (tcx - pcx).round() as i32;
    let fdy = (tcy - pcy).round() as i32;
    if fdx != 0 || fdy != 0 {
        state.actors[p_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
    }
    let dist = p_fp.edge_distance(t_fp);

    let Some(weapon) = state.actors[p_idx].equipment.main_weapon_def(reg).cloned() else {
        events.push(GameEvent::Error {
            tick: now,
            message: "No main-hand weapon equipped.".into(),
        });
        return 0;
    };

    if dist > weapon.reach_tiles {
        events.push(GameEvent::Info {
            tick: now,
            message: format!(
                "Target is out of reach (dist {}, weapon reach {}).",
                dist, weapon.reach_tiles
            ),
        });
        return 0;
    }

    if weapon.is_ranged && !has_line_of_sight(&state.grid, p_fp, t_fp) {
        events.push(GameEvent::Info {
            tick: now,
            message: "No clear line of sight to target.".into(),
        });
        return 0;
    }

    let stance = state.actors[p_idx].stance_def(reg).cloned();
    let stam_cost = ((weapon.stamina_cost as f32)
        * stance.as_ref().map(|s| s.stamina_mult).unwrap_or(1.0)
        + state.actors[p_idx].equipment.stamina_penalty(reg) as f32)
        .round() as i32;

    if state.actors[p_idx].stamina < stam_cost {
        events.push(GameEvent::Info {
            tick: now,
            message: "Too exhausted! Wait or switch to a lighter stance.".into(),
        });
        return 0;
    }

    let ammo_def_id = if weapon.is_ranged {
        if let Some(ammo_type) = weapon.ammo_type.as_deref() {
            if state.actors[p_idx].ammo_count_for_type(ammo_type, reg) == 0 {
                events.push(GameEvent::Info {
                    tick: now,
                    message: format!(
                        "Out of {ammo_type}s! Equip a melee weapon or find more ammunition."
                    ),
                });
                return 0;
            }
            state.actors[p_idx].consume_one_ammo(ammo_type, reg)
        } else {
            None
        }
    } else {
        None
    };

    state.actors[p_idx].stamina -= stam_cost;

    let is_sweep = stance.as_ref().is_some_and(|s| s.sweep_arc);
    let mut target_ids = vec![state.actors[t_idx].id];
    if is_sweep && !weapon.is_ranged {
        for (idx, a) in state.actors.iter().enumerate() {
            if idx != t_idx
                && idx != p_idx
                && a.is_alive()
                && a.is_hostile_to(&state.actors[p_idx])
                && p_fp.edge_distance(a.footprint) <= weapon.reach_tiles
            {
                target_ids.push(a.id);
            }
        }
    }

    start_actor_attack(
        state,
        reg,
        p_idx,
        target_ids,
        &weapon,
        false,
        ammo_def_id,
        events,
    )
}

fn alloc_attack_id(state: &mut GameState) -> u64 {
    let id = state.next_attack_id;
    state.next_attack_id += 1;
    id
}

fn cleanup_expired_combat_state(actor: &mut Actor, now: u64) {
    if actor
        .pending_attack
        .as_ref()
        .is_some_and(|pa| pa.resolved && pa.end_tick <= now)
    {
        actor.pending_attack = None;
    }
}

fn execute_player_wait(state: &mut GameState, p_idx: usize, events: &mut Vec<GameEvent>) -> u64 {
    let now = state.world_tick;
    let delta_t = state.actors[p_idx].wait_ticks();
    let player = &mut state.actors[p_idx];
    let stamina_restored = (player.max_stamina - player.stamina).min(10);
    player.stamina += stamina_restored;
    record_actor_action(player, ActorActionKind::Wait, now, delta_t, None, None);
    events.push(GameEvent::Info {
        tick: now,
        message: format!("You wait and recover {stamina_restored} stamina."),
    });
    delta_t
}

#[allow(clippy::too_many_arguments)]
fn start_actor_attack(
    state: &mut GameState,
    reg: &ContentRegistry,
    att_idx: usize,
    target_ids: Vec<u64>,
    weapon: &crate::items::WeaponDef,
    flanking: bool,
    ammo_def_id: Option<String>,
    events: &mut Vec<GameEvent>,
) -> u64 {
    let now = state.world_tick;
    let attack_id = alloc_attack_id(state);
    let duration_ticks = state.actors[att_idx].attack_ticks(reg);
    let impact_tick = state.actors[att_idx].attack_impact_tick(now, duration_ticks, reg);
    let end_tick = now + duration_ticks;

    let first_target_info = target_ids
        .first()
        .and_then(|&tid| state.actors.iter().find(|a| a.id == tid && a.is_alive()))
        .map(|t| {
            (
                t.id,
                t.name.clone(),
                (
                    t.footprint.x as f32 + t.footprint.w as f32 * 0.5,
                    t.footprint.y as f32 + t.footprint.h as f32 * 0.5,
                ),
            )
        });

    let stance_id = state.actors[att_idx].stance_id.clone();
    state.actors[att_idx].last_attack_tick = Some(now);
    state.actors[att_idx].pending_attack = Some(PendingAttack {
        attack_id,
        target_ids: target_ids.clone(),
        start_tick: now,
        impact_tick,
        end_tick,
        resolved: false,
        weapon_def_id: weapon.id.clone(),
        stance_id,
        flanking,
        outcome_tag: None,
        ammo_def_id,
    });
    record_actor_action(
        &mut state.actors[att_idx],
        ActorActionKind::Attack,
        now,
        duration_ticks,
        None,
        first_target_info.as_ref().map(|(_, _, c)| *c),
    );

    let att_snap = state.actors[att_idx].clone();
    if let Some((def_id, def_name, _)) = first_target_info {
        events.push(GameEvent::AttackStarted {
            tick: now,
            attacker_id: att_snap.id,
            attacker_name: att_snap.name.clone(),
            defender_id: def_id,
            defender_name: def_name,
            weapon_name: weapon.name.clone(),
            duration_ticks,
            impact_tick,
            is_ranged: weapon.is_ranged,
        });
    }

    // Ambushed-from-behind enemies cannot instantaneously spin 180 degrees before impact
    for &tid in &target_ids {
        let Some(def_idx) = state
            .actors
            .iter()
            .position(|a| a.id == tid && a.is_alive())
        else {
            continue;
        };

        if !state.actors[def_idx].is_player && !weapon.is_ranged {
            let in_front = is_in_front_arc(
                att_snap.footprint,
                state.actors[def_idx].footprint,
                state.actors[def_idx].facing,
            );
            if !in_front && state.actors[def_idx].next_act_tick <= now {
                state.actors[def_idx].next_act_tick = impact_tick + 1;
            }
        }
    }

    duration_ticks
}

fn resolve_pending_attack(
    state: &mut GameState,
    reg: &ContentRegistry,
    att_idx: usize,
    player_next: &mut u64,
    events: &mut Vec<GameEvent>,
) {
    let now = state.world_tick;
    let Some(pending) = state.actors[att_idx].pending_attack.clone() else {
        return;
    };
    if pending.resolved {
        return;
    }
    if let Some(pa) = state.actors[att_idx].pending_attack.as_mut() {
        pa.resolved = true;
    }
    if !state.actors[att_idx].is_alive() || state.actors[att_idx].is_staggered_at(now) {
        if let Some(pa) = state.actors[att_idx].pending_attack.as_mut() {
            pa.outcome_tag = Some("interrupted".to_string());
        }
        return;
    }

    let Some(mut weapon) = reg.weapons.get(&pending.weapon_def_id).cloned() else {
        return;
    };
    if let Some(ref aid) = pending.ammo_def_id {
        if let Some(adef) = reg.ammo.get(aid) {
            weapon.pierce_dmg += adef.pierce_bonus;
            weapon.gap_find_bonus += adef.gap_find_bonus;
        }
    }
    let att_stance = reg.stances.get(&pending.stance_id).cloned();
    let duration_ticks = pending.end_tick.saturating_sub(pending.start_tick).max(1);

    for target_id in &pending.target_ids {
        if !state.actors[att_idx].is_alive() || state.actors[att_idx].is_staggered_at(now) {
            break;
        }
        let Some(def_idx) = state
            .actors
            .iter()
            .position(|a| a.id == *target_id && a.is_alive())
        else {
            continue;
        };

        let att_fp = state.actors[att_idx].footprint;
        let def_fp = state.actors[def_idx].footprint;
        let dist = att_fp.edge_distance(def_fp);

        // Check footwork evasion / out-of-reach whiff at impact tick
        if dist > weapon.reach_tiles {
            if let Some(pa) = state.actors[att_idx].pending_attack.as_mut() {
                pa.outcome_tag = Some("whiffed".to_string());
            }
            events.push(GameEvent::AttackWhiffed {
                tick: now,
                attacker_id: state.actors[att_idx].id,
                attacker_name: state.actors[att_idx].name.clone(),
                defender_id: state.actors[def_idx].id,
                defender_name: state.actors[def_idx].name.clone(),
                weapon_name: weapon.name.clone(),
            });
            continue;
        }
        if weapon.is_ranged && !has_line_of_sight(&state.grid, att_fp, def_fp) {
            events.push(GameEvent::AttackWhiffed {
                tick: now,
                attacker_id: state.actors[att_idx].id,
                attacker_name: state.actors[att_idx].name.clone(),
                defender_id: state.actors[def_idx].id,
                defender_name: state.actors[def_idx].name.clone(),
                weapon_name: weapon.name.clone(),
            });
            continue;
        }

        // Simplified defense classification at exact impact tick:
        // - Only idle (standing still / waiting), facing, non-staggered defenders with a guard item roll block/parry.
        // - Mid-attack defenders are open and may be interrupted if damage > 0.
        let in_front = is_in_front_arc(att_fp, def_fp, state.actors[def_idx].facing);
        let def_mid_attack = state.actors[def_idx].is_mid_attack_at(now);
        let def_idle = state.actors[def_idx].is_idle_at(now);
        let attacker_snapshot = state.actors[att_idx].clone();
        let defense = if def_idle && in_front && state.actors[def_idx].can_active_guard(reg) {
            roll_defense_for_attack(
                &attacker_snapshot,
                &state.actors[def_idx],
                weapon.is_ranged,
                reg,
                &mut state.rng,
            )
        } else {
            DefenseResult::Open
        };

        let def_stance = state.actors[def_idx].stance_def(reg).cloned();
        let mut outcome = resolve_attack_with_defense(
            &attacker_snapshot,
            &mut state.actors[def_idx],
            &weapon,
            att_stance.as_ref(),
            def_stance.as_ref(),
            pending.flanking,
            defense,
            reg,
            &mut state.rng,
        );

        let defender_id = state.actors[def_idx].id;
        let defender_name = state.actors[def_idx].name.clone();
        let dfp = state.actors[def_idx].footprint;
        let impact_force = outcome.impact_force;
        let hit_zone = outcome.hit_zone;
        let attacker_id = attacker_snapshot.id;
        let attacker_fp = attacker_snapshot.footprint;

        // Post-impact consequences (Parry stagger + counter window, Block, Mid-attack interrupt)
        let mut parry_open_ticks = None;
        let mut interrupted_msg = None;
        match defense {
            DefenseResult::Parried => {
                let stagger_dur = state.actors[att_idx].scale_ticks(
                    reg.combat.parry_stagger_ticks,
                    1.0,
                    reg,
                );
                parry_open_ticks = Some(stagger_dur);
                let stagger_until = now + stagger_dur;
                state.actors[att_idx].stagger_until_tick =
                    state.actors[att_idx].stagger_until_tick.max(stagger_until);
                state.actors[att_idx].next_act_tick =
                    state.actors[att_idx].next_act_tick.max(stagger_until);
                if let Some(pa) = state.actors[att_idx].pending_attack.as_mut() {
                    pa.outcome_tag = Some("parried".to_string());
                    pa.end_tick = now + 8;
                }
                record_actor_action(
                    &mut state.actors[att_idx],
                    ActorActionKind::Stagger,
                    now,
                    stagger_dur,
                    None,
                    None,
                );
                if state.actors[att_idx].is_player {
                    *player_next = (*player_next).max(stagger_until);
                }

                // Defender can counter immediately after a parry (no riposte damage bonus, no stamina cost)
                if state.actors[def_idx].is_player {
                    let ready = now + 1;
                    state.actors[def_idx].next_act_tick =
                        state.actors[def_idx].next_act_tick.min(ready);
                    *player_next = (*player_next).min(ready);
                }
            }
            DefenseResult::Blocked { .. } => {
                if let Some(pa) = state.actors[att_idx].pending_attack.as_mut() {
                    pa.outcome_tag = Some("blocked".to_string());
                }
            }
            DefenseResult::Open => {
                if let Some(pa) = state.actors[att_idx].pending_attack.as_mut() {
                    pa.outcome_tag = Some("hit".to_string());
                }
                if outcome.total_damage >= 3 {
                    state.decals.insert((dfp.x, dfp.y), DecalKind::Blood);
                }
                if def_mid_attack && state.actors[def_idx].is_alive() && outcome.total_damage > 0 {
                    let did_interrupt = roll_interrupt(
                        &attacker_snapshot,
                        &state.actors[def_idx],
                        &weapon,
                        outcome.total_damage,
                        reg,
                        &mut state.rng,
                    );
                    if did_interrupt {
                        outcome.interrupted = true;
                        outcome.notes.push("Interrupted!".to_string());
                        let mut refunded_ranged = false;
                        if let Some(def_pa) = state.actors[def_idx].pending_attack.as_mut() {
                            if !def_pa.resolved {
                                def_pa.resolved = true;
                                def_pa.outcome_tag = Some("interrupted".to_string());
                                if let Some(aid) = def_pa.ammo_def_id.take() {
                                    refunded_ranged = true;
                                    if let Some(existing) = state.actors[def_idx]
                                        .inventory
                                        .placements
                                        .iter_mut()
                                        .find(|p| p.item.def_id() == aid.as_str())
                                    {
                                        existing.item.quantity += 1;
                                    } else if let Ok(mut inst) =
                                        reg.instantiate_ammo(state.next_item_id, &aid, None)
                                    {
                                        state.next_item_id += 1;
                                        inst.quantity = 1;
                                        let _ = state.actors[def_idx]
                                            .inventory
                                            .auto_place_item(inst, reg);
                                    }
                                }
                            }
                        }
                        state.actors[def_idx].telegraph = None;
                        let flinch_dur = state.actors[def_idx].scale_ticks(
                            reg.combat.interrupt_flinch_ticks,
                            1.0,
                            reg,
                        );
                        let flinch_until = now + flinch_dur;
                        state.actors[def_idx].stagger_until_tick =
                            state.actors[def_idx].stagger_until_tick.max(flinch_until);
                        state.actors[def_idx].next_act_tick =
                            state.actors[def_idx].next_act_tick.max(flinch_until);
                        record_actor_action(
                            &mut state.actors[def_idx],
                            ActorActionKind::Stagger,
                            now,
                            flinch_dur,
                            None,
                            None,
                        );
                        if state.actors[def_idx].is_player {
                            *player_next = (*player_next).max(flinch_until);
                        }
                        let verb = if refunded_ranged { "shot" } else { "swing" };
                        interrupted_msg = Some(format!(
                            "INTERRUPTED - {} loses {verb} ({flinch_dur}t flinch).",
                            defender_name
                        ));
                    }
                }
            }
        }

        events.push(GameEvent::AttackResolved {
            tick: pending.start_tick,
            attacker_id,
            attacker_name: attacker_snapshot.name.clone(),
            defender_id,
            defender_name,
            weapon_name: weapon.name.clone(),
            duration_ticks,
            impact_tick: pending.impact_tick,
            outcome,
            is_ranged: weapon.is_ranged,
        });
        if let Some(open_ticks) = parry_open_ticks {
            events.push(GameEvent::Info {
                tick: now,
                message: format!(
                    "PARRIED - {} is staggered for {open_ticks}t.",
                    attacker_snapshot.name
                ),
            });
        }
        if let Some(msg) = interrupted_msg {
            events.push(GameEvent::Info {
                tick: now,
                message: msg,
            });
        }

        if !state.actors[def_idx].is_alive() {
            state.actors[def_idx].clear_transient_combat_state();
            if state.actors[def_idx].is_player {
                if state.actors[def_idx].death_info.is_none() {
                    state.actors[def_idx].death_info = Some(DeathInfo {
                        death_tick: now,
                        impact_tick: pending.impact_tick,
                        impulse_dir: compute_impulse_dir(attacker_fp, dfp),
                        impact_force,
                        hit_zone,
                        attacker_id: Some(attacker_id),
                        weapon_name: Some(weapon.name.clone()),
                    });
                }
            } else {
                let impulse_dir = compute_impulse_dir(attacker_fp, dfp);
                handle_actor_death(
                    state,
                    reg,
                    def_idx,
                    DeathInfo {
                        death_tick: now,
                        impact_tick: pending.impact_tick,
                        impulse_dir,
                        impact_force,
                        hit_zone,
                        attacker_id: Some(attacker_id),
                        weapon_name: Some(weapon.name.clone()),
                    },
                    events,
                );
            }
        }
    }
}

/// Computes the exact tick at which melee/weapon contact occurs (`42%` into the action) for telegraphs.
fn calc_impact_tick(start_tick: u64, duration_ticks: u64) -> u64 {
    start_tick + ((duration_ticks as f32 * 0.42).round() as u64).max(1)
}

/// Records an actor's active animation span so the frontend can scrub/freeze at `world_tick`.
fn record_actor_action(
    actor: &mut Actor,
    kind: ActorActionKind,
    start_tick: u64,
    duration_ticks: u64,
    from: Option<(i32, i32)>,
    target: Option<(f32, f32)>,
) {
    actor.action_kind = kind;
    actor.action_start_tick = start_tick;
    actor.action_end_tick = start_tick + duration_ticks.max(1);
    actor.action_from = from;
    actor.action_target = target;
}

fn compute_impulse_dir(from: Footprint, to: Footprint) -> [f32; 2] {
    let (fx, fy) = from.center_f32();
    let (tx, ty) = to.center_f32();
    let dx = tx - fx;
    let dy = ty - fy;
    let len = (dx * dx + dy * dy).sqrt();
    if len > 1e-4 {
        [dx / len, dy / len]
    } else {
        [1.0, 0.0]
    }
}

fn handle_actor_death(
    state: &mut GameState,
    reg: &ContentRegistry,
    idx: usize,
    death_info: DeathInfo,
    events: &mut Vec<GameEvent>,
) {
    let actor = &mut state.actors[idx];
    actor.telegraph = None;
    actor.clear_transient_combat_state();
    actor.death_info = Some(death_info.clone());

    // Preserve visual armour/cloak snapshot on the corpse before dropping items to ground_items
    // so dead enemies remain recognizable while item conservation stays strictly exact.
    let mut corpse_vis = Vec::new();
    for (&zone, inst) in &actor.equipment.armour {
        corpse_vis.push((
            Some(zone),
            inst.def_id().to_string(),
            inst.material_id.clone(),
        ));
    }
    if let Some(cloak) = actor.equipment.accessories.get(&AccessorySlot::Cloak) {
        corpse_vis.push((None, cloak.def_id().to_string(), cloak.material_id.clone()));
    }
    actor.corpse_armour_visuals = corpse_vis;

    let actor_id = actor.id;
    let actor_name = actor.name.clone();
    let drop_x = actor.footprint.x;
    let drop_y = actor.footprint.y;
    let boss_site_id = actor.quest_boss_site_id;

    let mut drops = Vec::new();
    for item in actor.equipment.take_all_items() {
        let droppable = match &item.kind {
            crate::items::ItemKind::Weapon(id) => reg.weapons.get(id).is_some_and(|w| w.droppable),
            crate::items::ItemKind::Armour(_)
            | crate::items::ItemKind::Accessory(_)
            | crate::items::ItemKind::Consumable(_)
            | crate::items::ItemKind::Ammo(_) => true,
        };
        if droppable {
            drops.push(item);
        }
    }
    drops.append(&mut actor.inventory.take_all_items());

    let dropped_count = drops.len();
    for item in drops {
        state.ground_items.push(GroundItem {
            x: drop_x,
            y: drop_y,
            item,
        });
    }

    events.push(GameEvent::ActorDied {
        tick: death_info.death_tick,
        actor_id,
        actor_name,
        dropped_count,
        impact_tick: death_info.impact_tick,
        impulse_dir: death_info.impulse_dir,
        impact_force: death_info.impact_force,
        hit_zone: death_info.hit_zone,
    });
    if let Some(sid) = boss_site_id {
        if let Some(world) = state.world.as_mut() {
            if let Some(site) = world.site_mut(sid) {
                site.boss_defeated = true;
            }
        }
    }
}

fn run_single_ai_step(
    state: &mut GameState,
    reg: &ContentRegistry,
    a_idx: usize,
    p_idx: usize,
    events: &mut Vec<GameEvent>,
) -> u64 {
    let now = state.world_tick;
    let ai_type = state.actors[a_idx].ai_archetype;
    if ai_type == AiArchetype::FriendlyNpc {
        let idle_ticks = state.actors[a_idx].scale_ticks(BASE_IDLE_TICKS, 1.0, reg);
        record_actor_action(
            &mut state.actors[a_idx],
            ActorActionKind::Idle,
            now,
            idle_ticks,
            None,
            None,
        );
        return idle_ticks;
    }
    let a_fp = state.actors[a_idx].footprint;
    let p_fp = state.actors[p_idx].footprint;
    let dist = a_fp.edge_distance(p_fp);
    let vision = state.actors[a_idx].vision_radius;

    // Resolve pending telegraphed brute sweep on exact scheduled tick
    if let Some(tel) = state.actors[a_idx].telegraph.take() {
        let rec_ticks = state.actors[a_idx].scale_ticks(BASE_OGRE_RECOVERY_TICKS, 1.0, reg);
        let impact_tick = calc_impact_tick(now, rec_ticks);
        let mut hits = 0usize;
        if let Some(weapon) = state.actors[a_idx].equipment.main_weapon_def(reg).cloned() {
            let p_overlaps = tel
                .target_tiles
                .iter()
                .any(|&(tx, ty)| state.actors[p_idx].footprint.contains(tx, ty));
            if p_overlaps {
                hits += 1;
                let attacker_snap = state.actors[a_idx].clone();
                let att_stance = attacker_snap.stance_def(reg).cloned();
                let def_stance = state.actors[p_idx].stance_def(reg).cloned();
                let outcome = resolve_attack_with_defense(
                    &attacker_snap,
                    &mut state.actors[p_idx],
                    &weapon,
                    att_stance.as_ref(),
                    def_stance.as_ref(),
                    false,
                    DefenseResult::Open,
                    reg,
                    &mut state.rng,
                );
                let impact_force = outcome.impact_force;
                let hit_zone = outcome.hit_zone;
                let attacker_id = attacker_snap.id;
                let attacker_fp = attacker_snap.footprint;
                events.push(GameEvent::AttackResolved {
                    tick: now,
                    attacker_id,
                    attacker_name: attacker_snap.name,
                    defender_id: state.actors[p_idx].id,
                    defender_name: state.actors[p_idx].name.clone(),
                    weapon_name: tel.attack_name.clone(),
                    duration_ticks: rec_ticks,
                    impact_tick,
                    outcome,
                    is_ranged: false,
                });
                if !state.actors[p_idx].is_alive() && state.actors[p_idx].death_info.is_none() {
                    let pfp_cur = state.actors[p_idx].footprint;
                    state.actors[p_idx].death_info = Some(DeathInfo {
                        death_tick: now,
                        impact_tick,
                        impulse_dir: compute_impulse_dir(attacker_fp, pfp_cur),
                        impact_force,
                        hit_zone,
                        attacker_id: Some(attacker_id),
                        weapon_name: Some(tel.attack_name.clone()),
                    });
                }
            }
        }
        for &(tx, ty) in &tel.target_tiles {
            state.decals.insert((tx, ty), DecalKind::Scorch);
        }
        events.push(GameEvent::TelegraphExecuted {
            tick: now,
            actor_id: state.actors[a_idx].id,
            actor_name: state.actors[a_idx].name.clone(),
            attack_name: tel.attack_name,
            hits,
        });
        state.actors[a_idx].last_attack_tick = Some(now);
        let p_center = (
            p_fp.x as f32 + p_fp.w as f32 * 0.5,
            p_fp.y as f32 + p_fp.h as f32 * 0.5,
        );
        record_actor_action(
            &mut state.actors[a_idx],
            ActorActionKind::Attack,
            now,
            rec_ticks,
            None,
            Some(p_center),
        );
        return rec_ticks;
    }

    // Perception check
    if dist > vision || !has_line_of_sight(&state.grid, a_fp, p_fp) {
        if !(ai_type == AiArchetype::VerminFlanker && dist <= 14) {
            let idle_ticks = state.actors[a_idx].scale_ticks(BASE_IDLE_TICKS, 1.0, reg);
            record_actor_action(
                &mut state.actors[a_idx],
                ActorActionKind::Idle,
                now,
                idle_ticks,
                None,
                None,
            );
            return idle_ticks;
        }
    }

    let reach = state.actors[a_idx].weapon_reach(reg);

    // TelegraphedBrute winds up a visible multi-tile smash scheduled at exact tick
    if ai_type == AiArchetype::TelegraphedBrute && dist <= reach + 1 {
        let target_tiles = compute_ogre_telegraph_tiles(&state.grid, a_fp, p_fp, reach);
        if !target_tiles.is_empty() {
            let tile_count = target_tiles.len();
            let weapon_name = state.actors[a_idx]
                .equipment
                .main_weapon_def(reg)
                .map(|w| w.name.as_str())
                .unwrap_or("Heavy");
            let attack_name = format!("{weapon_name} Sweep");
            let executes_at_tick = now + BASE_OGRE_WINDUP_TICKS;
            state.actors[a_idx].telegraph = Some(TelegraphedAttack {
                attack_name: attack_name.clone(),
                target_tiles,
                raw_blunt: 28,
                stagger_power: 30,
                executes_at_tick,
            });
            events.push(GameEvent::TelegraphStarted {
                tick: now,
                actor_id: state.actors[a_idx].id,
                actor_name: state.actors[a_idx].name.clone(),
                attack_name,
                tile_count,
                executes_at_tick,
            });
            let p_center = (
                p_fp.x as f32 + p_fp.w as f32 * 0.5,
                p_fp.y as f32 + p_fp.h as f32 * 0.5,
            );
            record_actor_action(
                &mut state.actors[a_idx],
                ActorActionKind::Windup,
                now,
                BASE_OGRE_WINDUP_TICKS,
                None,
                Some(p_center),
            );
            return BASE_OGRE_WINDUP_TICKS;
        }
    }

    // Standard melee attack or hold (idle so it can auto-block/parry) if in reach
    if dist <= reach {
        // Face player before engaging
        let (acx, acy) = a_fp.center_f32();
        let (pcx, pcy) = p_fp.center_f32();
        let fdx = (pcx - acx).round() as i32;
        let fdy = (pcy - acy).round() as i32;
        if fdx != 0 || fdy != 0 {
            state.actors[a_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
        }

        // Always attack a staggered player (counter); otherwise attack with `aggression` or hold idle
        let player_staggered = state.actors[p_idx].is_staggered_at(now);
        if !player_staggered
            && state.actors[a_idx].can_active_guard(reg)
            && !state.rng.gen_bool(state.actors[a_idx].aggression as f64)
        {
            let hold_ticks = state.actors[a_idx].scale_ticks(BASE_IDLE_TICKS, 1.0, reg);
            record_actor_action(
                &mut state.actors[a_idx],
                ActorActionKind::Wait,
                now,
                hold_ticks,
                None,
                None,
            );
            return hold_ticks;
        }

        if let Some(weapon) = state.actors[a_idx].equipment.main_weapon_def(reg).cloned() {
            let flanking = ai_type == AiArchetype::VerminFlanker
                && state
                    .actors
                    .iter()
                    .filter(|a| {
                        a.is_alive() && !a.is_player && a.footprint.edge_distance(p_fp) <= 2
                    })
                    .count()
                    >= 2;
            let p_id = state.actors[p_idx].id;
            return start_actor_attack(state, reg, a_idx, vec![p_id], &weapon, flanking, None, events);
        }
    }

    // Footprint-aware A* steering toward player
    let aid = state.actors[a_idx].id;
    if let Some((dx, dy)) = next_footprint_step(&state.grid, aid, a_fp, p_fp, &state.actors) {
        let next_fp = a_fp.shifted(dx, dy);
        if state.grid.can_place_footprint(next_fp) && state.is_footprint_free(next_fp, Some(aid)) {
            state.actors[a_idx].footprint = next_fp;
            state.actors[a_idx].facing = (dx, dy);
            let mv_ticks = state.actors[a_idx].move_ticks(dx, dy, false, reg);
            record_actor_action(
                &mut state.actors[a_idx],
                ActorActionKind::Move,
                now,
                mv_ticks,
                Some((a_fp.x, a_fp.y)),
                None,
            );
            events.push(GameEvent::Moved {
                tick: now,
                actor_id: aid,
                from_x: a_fp.x,
                from_y: a_fp.y,
                x: next_fp.x,
                y: next_fp.y,
                duration_ticks: mv_ticks,
                nudged: false,
            });
            return mv_ticks;
        }
    }

    let idle_ticks = state.actors[a_idx].scale_ticks(BASE_IDLE_TICKS, 1.0, reg);
    record_actor_action(
        &mut state.actors[a_idx],
        ActorActionKind::Idle,
        now,
        idle_ticks,
        None,
        None,
    );
    idle_ticks
}

fn open_npc_dialogue(
    state: &mut GameState,
    reg: &ContentRegistry,
    p_idx: usize,
    target_id: u64,
    events: &mut Vec<GameEvent>,
) {
    let now = state.world_tick;
    let Some(n_idx) = state
        .actors
        .iter()
        .position(|a| a.id == target_id && a.is_alive() && a.is_friendly_npc())
    else {
        events.push(GameEvent::Info {
            tick: now,
            message: "No friendly NPC to speak with.".into(),
        });
        return;
    };

    let p_fp = state.actors[p_idx].footprint;
    let n_fp = state.actors[n_idx].footprint;
    if p_fp.edge_distance(n_fp) > 2 {
        events.push(GameEvent::Info {
            tick: now,
            message: format!("Move closer to speak with {}.", state.actors[n_idx].name),
        });
        return;
    }

    let Some(dialogue_id) = state.actors[n_idx].dialogue_id.clone() else {
        events.push(GameEvent::Info {
            tick: now,
            message: format!("{} nods quietly.", state.actors[n_idx].name),
        });
        return;
    };
    let Some(dlg) = state.get_dialogue_def(&dialogue_id, reg).cloned() else {
        events.push(GameEvent::Error {
            tick: now,
            message: format!("Dialogue '{dialogue_id}' not found."),
        });
        return;
    };

    // Turn player and NPC to face one another
    let (pcx, pcy) = p_fp.center_f32();
    let (ncx, ncy) = n_fp.center_f32();
    let fdx = (ncx - pcx).round() as i32;
    let fdy = (ncy - pcy).round() as i32;
    if fdx != 0 || fdy != 0 {
        state.actors[p_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
        state.actors[n_idx].facing = ((-fdx).clamp(-1, 1), (-fdy).clamp(-1, 1));
    }

    // Select first entry node whose entry_condition matches, or fallback to first node without condition
    let chosen_node = dlg
        .nodes
        .iter()
        .find(|n| {
            n.entry_condition
                .as_ref()
                .is_some_and(|c| state.eval_dialogue_condition(c))
        })
        .or_else(|| dlg.nodes.iter().find(|n| n.entry_condition.is_none()))
        .or_else(|| dlg.nodes.first());

    let Some(node) = chosen_node else {
        return;
    };

    let node_id = node.id.clone();
    let npc_name = state.actors[n_idx].name.clone();
    state.active_dialogue = Some(ActiveDialogue {
        npc_id: target_id,
        dialogue_id,
        node_id: node_id.clone(),
    });
    events.push(GameEvent::DialogueStarted {
        tick: now,
        npc_id: target_id,
        npc_name,
        node_id,
    });
}

fn handle_dialogue_reply(
    state: &mut GameState,
    reg: &ContentRegistry,
    p_idx: usize,
    choice_id: &str,
    events: &mut Vec<GameEvent>,
) {
    let now = state.world_tick;
    let Some(active) = state.active_dialogue.clone() else {
        events.push(GameEvent::Info {
            tick: now,
            message: "No active conversation.".into(),
        });
        return;
    };
    let Some(dlg) = state.get_dialogue_def(&active.dialogue_id, reg) else {
        state.active_dialogue = None;
        return;
    };
    let Some(node) = dlg.find_node(&active.node_id) else {
        state.active_dialogue = None;
        return;
    };
    let Some(choice) = node.choices.iter().find(|c| {
        c.id == choice_id
            && c.condition
                .as_ref()
                .is_none_or(|cond| state.eval_dialogue_condition(cond))
    }) else {
        events.push(GameEvent::Error {
            tick: now,
            message: format!("Unavailable dialogue choice '{choice_id}'."),
        });
        return;
    };

    let next_node = choice.next_node.clone();
    let effect = choice.effect.clone();

    if let Some(eff) = effect {
        match eff {
            DialogueEffect::AcceptQuest { quest_id } => {
                if let Some(qdef) = state.get_quest_def(&quest_id, reg).cloned() {
                    if state.quest_status(&quest_id) == QuestStatus::NotStarted {
                        state.quests.insert(quest_id.clone(), QuestStatus::Active);
                        events.push(GameEvent::QuestUpdated {
                            tick: now,
                            quest_id: quest_id.clone(),
                            title: qdef.title.clone(),
                            status: QuestStatus::Active,
                        });
                        events.push(GameEvent::Info {
                            tick: now,
                            message: format!("Quest accepted: {}.", qdef.title),
                        });
                    }
                }
            }
            DialogueEffect::CompleteQuest { quest_id } => {
                if let Some(qdef) = state.get_quest_def(&quest_id, reg).cloned() {
                    if state.quest_status(&quest_id) != QuestStatus::Completed {
                        let satisfied = match &qdef.objective {
                            Some(QuestObjective::FetchTaggedItem { quest_tag }) => {
                                state.remove_player_quest_tag(quest_tag).is_some()
                            }
                            Some(QuestObjective::ClearSiteBoss { site_id }) => state
                                .world
                                .as_ref()
                                .and_then(|w| w.site(*site_id))
                                .is_some_and(|s| s.boss_defeated),
                            Some(QuestObjective::TalkToSiteNpc { .. }) => true,
                            Some(QuestObjective::FetchItem { item_id }) => {
                                state.remove_player_item_def(item_id).is_some()
                            }
                            None => state.remove_player_item_def(&qdef.target_item_id).is_some(),
                        };
                        if satisfied {
                            state
                                .quests
                                .insert(quest_id.clone(), QuestStatus::Completed);
                            // Award quest reward item into backpack (or onto floor if pack is full)
                            let reward_id = state.next_item_id;
                            state.next_item_id += 1;
                            if let Ok(reward_item) =
                                reg.instantiate_by_id(reward_id, &qdef.reward_item_id, None)
                            {
                                let reward_name = reward_item.display_name(reg);
                                let p_fp = state.actors[p_idx].footprint;
                                if state.actors[p_idx]
                                    .inventory
                                    .auto_place_item(reward_item.clone(), reg)
                                    .is_err()
                                {
                                    state.ground_items.push(GroundItem {
                                        x: p_fp.x,
                                        y: p_fp.y,
                                        item: reward_item,
                                    });
                                }
                                events.push(GameEvent::Info {
                                    tick: now,
                                    message: format!("Received reward: {reward_name}!"),
                                });
                            }
                            // Restore player's vitality as part of village celebration
                            let p = &mut state.actors[p_idx];
                            p.hp = p.max_hp;
                            p.stamina = p.max_stamina;
                            p.bleed_turns = 0;

                            events.push(GameEvent::QuestUpdated {
                                tick: now,
                                quest_id: quest_id.clone(),
                                title: qdef.title.clone(),
                                status: QuestStatus::Completed,
                            });
                            events.push(GameEvent::Info {
                                tick: now,
                                message: format!("Quest completed: {}!", qdef.title),
                            });
                        } else {
                            events.push(GameEvent::Error {
                                tick: now,
                                message: "Required quest item is not in your possession.".into(),
                            });
                        }
                    }
                }
            }
            DialogueEffect::HealPlayer => {
                let p = &mut state.actors[p_idx];
                let prev_hp = p.hp;
                let prev_stm = p.stamina;
                let bleed_cured = p.bleed_turns > 0;
                p.hp = p.max_hp;
                p.stamina = p.max_stamina;
                p.bleed_turns = 0;
                events.push(GameEvent::Rested {
                    tick: now,
                    hp_restored: (p.hp - prev_hp).max(0),
                    stamina_restored: (p.stamina - prev_stm).max(0),
                    bleed_cured,
                    duration_ticks: 0,
                });
            }
        }
    }

    if let Some(nid) = next_node {
        state.active_dialogue = Some(ActiveDialogue {
            npc_id: active.npc_id,
            dialogue_id: active.dialogue_id,
            node_id: nid,
        });
    } else {
        state.active_dialogue = None;
        events.push(GameEvent::DialogueEnded {
            tick: now,
            npc_id: active.npc_id,
        });
    }
}

fn notify_if_quest_item_acquired(
    state: &GameState,
    reg: &ContentRegistry,
    picked_def_id: &str,
    tick: u64,
    events: &mut Vec<GameEvent>,
) {
    for q in state.all_quest_defs(reg) {
        let matched = match &q.objective {
            Some(QuestObjective::FetchTaggedItem { quest_tag }) => {
                state.player_has_quest_tag(quest_tag)
            }
            Some(QuestObjective::FetchItem { item_id }) => item_id == picked_def_id,
            None => q.target_item_id == picked_def_id,
            _ => false,
        };
        if matched && state.quest_status(&q.id) != QuestStatus::Completed {
            events.push(GameEvent::Info {
                tick,
                message: q.summary_ready.clone(),
            });
        }
    }
}
