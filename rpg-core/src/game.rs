use std::collections::{BTreeMap, BTreeSet, VecDeque};

use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

use crate::actor::{
    Actor, ActorActionKind, AlertState, AllyOrder, CharacterCreationSpec, DeathInfo, Disposition,
    PendingAttack, TelegraphedAttack, BASE_DOOR_TICKS, BASE_DROP_TICKS, BASE_IDLE_TICKS,
    BASE_OGRE_RECOVERY_TICKS, BASE_OGRE_WINDUP_TICKS, BASE_PICKUP_TICKS, BASE_REST_TICKS,
    CHALLENGE_GRACE_TICKS, PATROL_DWELL_STEPS, PATROL_DWELL_STEP_TICKS,
};
use crate::ai::{
    next_footprint_step, next_footprint_step_exact, next_footprint_step_ignoring_faction,
    next_footprint_step_with_dist,
};
use crate::combat::{
    classify_flank, compute_bolt_line_tiles, compute_ogre_telegraph_tiles,
    compute_weapon_telegraph_tiles, is_in_front_arc, is_projectile_blocker,
    is_ranged_cqc_pressured, resolve_attack_at, roll_defense_for_attack_at,
    roll_defense_with_stagger_at, roll_interrupt, AttackOutcome, DefenseResult, FlankState,
};
use crate::dialogue::{
    ActiveDialogue, DialogueChoiceDef, DialogueCondition, DialogueDef, DialogueEffect, QuestDef,
    QuestStatus,
};
use crate::dungeon::{generate_dungeon_from_config, GroundItem};
use crate::equipment::{AccessorySlot, Equipment, PaperdollSlot};
use crate::fov::{
    compute_footprint_fov, has_line_of_sight, has_melee_cleave_path, has_strict_line_of_sight,
};
use crate::grid::{DoorState, Footprint, TileGrid, TileKind, ZoneId, ZonePortal};
use crate::items::{
    compute_buy_price, compute_sell_price, AiArchetype, ContentRegistry, HitZone, ItemInstance,
    ItemKind, PatronEffectKind, PatronVowKind, RegionMeta, SkillKind,
};
use crate::magic::{
    compute_detonation_tiles, compute_effective_push_tiles, compute_flame_sweep_tiles,
    compute_school_backlash, compute_smoke_displacement, compute_spell_damage,
    compute_spell_damage_at_distance, compute_spell_tiles_scaled,
    distance_attenuation_multipliers, kinetic_push_vector, kinetic_step_sequence,
    ActiveTileHazard, ChannelingState,
};

pub const VILLAGE_HEALER_BASE_COST: u32 = 20;

pub use crate::dialogue::CampaignResolution;
use crate::model_schema::DungeonPropPlacement;
use crate::world::SubRegionBox;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum PlayerAction {
    Move {
        dx: i32,
        dy: i32,
    },
    Dive {
        dx: i32,
        dy: i32,
    },
    Attack {
        target_id: u64,
    },
    ToggleDoor {
        door_id: Option<u32>,
    },
    PickLock {
        door_id: Option<u32>,
    },
    SmashDoor {
        door_id: Option<u32>,
    },
    ShootProp {
        prop_id: u32,
    },
    ToggleStealth,
    PickupItem {
        instance_id: u64,
    },
    PickupNearby,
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
    InteractProp {
        prop_id: u32,
    },
    DialogueReply {
        choice_id: String,
    },
    CloseDialogue,
    BuyItem {
        merchant_id: u64,
        item_id: u64,
    },
    SellItem {
        merchant_id: u64,
        item_id: u64,
    },
    CloseOverworld,
    TravelOverworld {
        destination_id: String,
    },
    OpenSpell {
        spell_id: String,
        target_x: i32,
        target_y: i32,
        #[serde(default)]
        force_dx: i32,
        #[serde(default)]
        force_dy: i32,
    },
    FeedSpell,
    ReleaseSpell,
    CancelSpell,
    SwapWithAlly {
        target_id: u64,
    },
    SetAllyOrder {
        order: AllyOrder,
    },
    Rest,
    Wait,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NoiseReaction {
    pub actor_id: u64,
    pub received_volume: u32,
    pub turned: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KnockbackCause {
    ParryRecoil,
    ShieldRecoil,
    GuardCrushThrow,
    HeavyKnockback,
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
    ActorDived {
        tick: u64,
        actor_id: u64,
        from_x: i32,
        from_y: i32,
        x: i32,
        y: i32,
        duration_ticks: u64,
        lands_prone: bool,
        equip_load_tier: String,
    },
    ActorStoodUp {
        tick: u64,
        actor_id: u64,
        duration_ticks: u64,
        equip_load_tier: String,
    },
    ActorKnockedBack {
        tick: u64,
        actor_id: u64,
        from_x: i32,
        from_y: i32,
        to_x: i32,
        to_y: i32,
        dir_x: i32,
        dir_y: i32,
        duration_ticks: u64,
        cause: KnockbackCause,
        wall_slammed: bool,
        wall_slam_damage: i32,
        applied_prone: bool,
        impact_force: f32,
    },
    ActorSwapped {
        tick: u64,
        actor_a_id: u64,
        actor_b_id: u64,
        a_from: (i32, i32),
        a_to: (i32, i32),
        b_from: (i32, i32),
        b_to: (i32, i32),
        duration_ticks: u64,
    },
    AllyOrderChanged {
        tick: u64,
        order: AllyOrder,
    },
    AllyRecruited {
        tick: u64,
        actor_id: u64,
        actor_name: String,
    },
    AllyDismissed {
        tick: u64,
        actor_id: u64,
        actor_name: String,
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
    DoorLocked {
        tick: u64,
        door_id: u32,
        lock_dc: u32,
        hp: i32,
        max_hp: i32,
    },
    DoorLockPicked {
        tick: u64,
        door_id: u32,
    },
    DoorDamaged {
        tick: u64,
        door_id: u32,
        damage: i32,
        remaining_hp: i32,
        broken: bool,
    },
    DungeonCompleted {
        tick: u64,
        summary: VictorySummary,
    },
    StealthToggled {
        tick: u64,
        active: bool,
    },
    NoiseEmitted {
        tick: u64,
        origin_x: f32,
        origin_y: f32,
        radius: u32,
        volume: u32,
        tiles: Vec<(i32, i32)>,
        heard_by: Vec<u64>,
        reactions: Vec<NoiseReaction>,
        #[serde(default)]
        is_distraction: bool,
    },
    PropHit {
        tick: u64,
        prop_id: u32,
        x: i32,
        y: i32,
        tile_model_id: String,
        label: String,
        extinguished: bool,
        noise_radius: u32,
        volume: u32,
    },
    PlayerSpotted {
        tick: u64,
        spotter_id: u64,
        spotter_name: String,
    },
    ActorPacified {
        tick: u64,
        actor_id: u64,
        actor_name: String,
    },
    PatronEffectApplied {
        tick: u64,
        effect_id: String,
        effect_name: String,
        kind: PatronEffectKind,
    },
    OathBroken {
        tick: u64,
        broken_effect_id: String,
        curse_effect_id: String,
        curse_name: String,
        victim_name: String,
    },
    SkillCheckResolved {
        tick: u64,
        skill: SkillKind,
        player_value: u32,
        dc: u32,
        succeeded: bool,
    },
    SkillIncreased {
        tick: u64,
        skill: SkillKind,
        new_level: u32,
    },
    LevelUp {
        tick: u64,
        new_level: u32,
        max_hp: i32,
        max_stamina: i32,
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
    ItemBought {
        tick: u64,
        merchant_id: u64,
        item_id: u64,
        item_name: String,
        price: u32,
        gold_remaining: u32,
    },
    ItemSold {
        tick: u64,
        merchant_id: u64,
        item_id: u64,
        item_name: String,
        price: u32,
        gold_remaining: u32,
    },
    TheftCaught {
        tick: u64,
        witness_id: u64,
        witness_name: String,
        reason: String,
    },
    PaidHeal {
        tick: u64,
        healer_id: u64,
        cost: u32,
        hp_restored: i32,
        stamina_restored: i32,
        bleed_cured: bool,
        gold_remaining: u32,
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
    EnemyPerceptionEvaluated {
        tick: u64,
        actor_id: u64,
        actor_name: String,
        role: String,
        pos: (i32, i32),
        facing: (i32, i32),
        alert_before: AlertState,
        alert_after: AlertState,
        player_pos: (i32, i32),
        dist_to_player: i32,
        player_in_shadow: bool,
        player_stealth_active: bool,
        player_eff_stealth: i32,
        enemy_perception_skill: u32,
        vision_range: i32,
        sees_player: bool,
        corpse_spotted_id: Option<u64>,
        heard_noise: bool,
        noise_awareness: u32,
        reason: String,
    },
    EnemyDecisionMade {
        tick: u64,
        actor_id: u64,
        actor_name: String,
        role: String,
        pos: (i32, i32),
        hp: i32,
        max_hp: i32,
        alert_state: AlertState,
        disposition: Disposition,
        ai_archetype: AiArchetype,
        decision: String,
        target_pos: Option<(i32, i32)>,
        target_actor_id: Option<u64>,
        dist_to_target: Option<i32>,
        reason: String,
    },
    Info {
        tick: u64,
        message: String,
    },
    SpellOpened {
        tick: u64,
        actor_id: u64,
        spell_id: String,
        spell_name: String,
        tier: u8,
        target_x: i32,
        target_y: i32,
        overchanneling: bool,
    },
    SpellFed {
        tick: u64,
        actor_id: u64,
        spell_id: String,
        spell_name: String,
        tier: u8,
        overchanneling: bool,
        backlash_damage: i32,
        backlash_stamina: i32,
    },
    SpellReleased {
        tick: u64,
        actor_id: u64,
        spell_id: String,
        spell_name: String,
        tier: u8,
        target_x: i32,
        target_y: i32,
        affected_tiles: Vec<(i32, i32)>,
        hits: usize,
        total_damage: i32,
    },
    SpellCanceled {
        tick: u64,
        actor_id: u64,
        spell_id: String,
        spell_name: String,
        tier: u8,
    },
    SpellDetonated {
        tick: u64,
        actor_id: u64,
        spell_id: String,
        spell_name: String,
        tier: u8,
        reason: String,
        affected_tiles: Vec<(i32, i32)>,
        self_damage: i32,
        hits: usize,
    },
    ForceActorPushed {
        tick: u64,
        actor_id: u64,
        from_x: i32,
        from_y: i32,
        to_x: i32,
        to_y: i32,
        wall_slam: bool,
        wall_slam_damage: i32,
        collided_with_actor_id: Option<u64>,
        collision_damage: i32,
        shoved_into_hazard: bool,
        interrupted: bool,
    },
    ForceWorldEffect {
        tick: u64,
        swept_flame_tiles: Vec<(i32, i32)>,
        displaced_smoke_tiles: Vec<(i32, i32)>,
        affected_door_ids: Vec<u32>,
    },
    HazardBurnTick {
        tick: u64,
        actor_id: u64,
        actor_name: String,
        hazard_id: String,
        damage: i32,
    },
    PropBurned {
        tick: u64,
        prop_id: u32,
        x: i32,
        y: i32,
        tile_model_id: String,
        destroyed: bool,
    },
    OverworldOpened {
        tick: u64,
        location_id: String,
    },
    OverworldTraveled {
        tick: u64,
        from_id: String,
        to_id: String,
        travel_ticks: u64,
        road_name: String,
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
    pub tile_hazards: BTreeMap<(i32, i32), Vec<ActiveTileHazard>>,
    pub prop_hp: BTreeMap<u32, i32>,
    pub last_hazard_tick: u64,
    pub doors: BTreeMap<u32, DoorState>,
    pub portals: Vec<ZonePortal>,
    pub sub_regions: Vec<SubRegionBox>,
    pub sparring_yard_bounds: Option<(i32, i32, i32, i32)>,
    pub default_spawn: (i32, i32),
    pub is_outdoor: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaythroughTelemetry {
    pub enemies_killed: u32,
    pub npcs_killed: u32,
    #[serde(default)]
    pub mortal_kills: u32,
    pub doors_smashed: u32,
    pub locks_picked: u32,
    pub times_spotted: u32,
    pub attacks_made: u32,
    pub damage_dealt: i32,
    pub persuasions_succeeded: u32,
    pub backstabs_landed: u32,
    pub rooms_visited: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VictorySummary {
    pub archetype_id: String,
    pub goal_item_name: String,
    pub world_tick: u64,
    pub telemetry: PlaythroughTelemetry,
    pub world_flags: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct GameState {
    pub seed: u64,
    pub turn: u64,
    pub world_tick: u64,
    pub last_action_ticks: u64,
    pub next_actor_id: u64,
    pub next_item_id: u64,
    pub rng: ChaCha8Rng,
    pub zone_id: ZoneId,
    pub run_origin: ZoneId,
    pub archetype_id: String,
    pub character_spec: Option<CharacterCreationSpec>,
    pub starting_weapons: Vec<String>,
    pub region: RegionMeta,
    pub grid: TileGrid,
    pub visible: Vec<bool>,
    pub explored: Vec<bool>,
    pub actors: Vec<Actor>,
    pub ground_items: Vec<GroundItem>,
    pub props: Vec<DungeonPropPlacement>,
    pub decals: BTreeMap<(i32, i32), DecalKind>,
    pub tile_hazards: BTreeMap<(i32, i32), Vec<ActiveTileHazard>>,
    pub prop_hp: BTreeMap<u32, i32>,
    pub last_hazard_tick: u64,
    pub doors: BTreeMap<u32, DoorState>,
    pub world_flags: BTreeSet<String>,
    pub burned_obstacle_ids: BTreeSet<String>,
    pub village_bounty_gold: u32,
    pub village_stolen_item_ids: Vec<u64>,
    pub village_stolen_item_origins: BTreeMap<u64, (i32, i32)>,
    pub telemetry: PlaythroughTelemetry,
    pub victory: Option<VictorySummary>,
    pub portals: Vec<ZonePortal>,
    pub sub_regions: Vec<SubRegionBox>,
    pub sparring_yard_bounds: Option<(i32, i32, i32, i32)>,
    pub default_spawn: (i32, i32),
    pub is_outdoor: bool,
    pub cached_zones: BTreeMap<ZoneId, ZoneSnapshot>,
    pub overworld_active: bool,
    pub overworld_location_id: String,
    pub overworld_visited: BTreeSet<String>,
    pub overworld_travel_count: u32,
    pub quests: BTreeMap<String, QuestStatus>,
    pub active_dialogue: Option<ActiveDialogue>,
    pub ally_order: AllyOrder,
    pub event_history: Vec<GameEvent>,
}

impl GameState {
    fn dungeon_return_portals(village_return: (i32, i32), label: &str) -> Vec<ZonePortal> {
        vec![ZonePortal {
            x: 28,
            y: 73,
            w: 2,
            h: 1,
            target_zone: ZoneId::Village,
            target_spawn: village_return,
            opens_overworld: true,
            label: label.to_string(),
        }]
    }

    fn initial_overworld_loc(zone: ZoneId, reg: &ContentRegistry) -> (String, BTreeSet<String>) {
        let loc_id = reg
            .overworld
            .location_for_zone(zone)
            .map(|l| l.id.clone())
            .unwrap_or_default();
        let mut visited = BTreeSet::new();
        if !loc_id.is_empty() {
            visited.insert(loc_id.clone());
        }
        (loc_id, visited)
    }

    fn known_village_return_spawn(&self) -> (i32, i32) {
        if self.zone_id == ZoneId::Village {
            self.default_spawn
        } else if let Some(snap) = self.cached_zones.get(&ZoneId::Village) {
            snap.default_spawn
        } else {
            (0, 0)
        }
    }

    /// Unified entry point to launch any starting area (`Village`, `Dungeon`, or `Shrine`)
    /// with a `CharacterCreationSpec`.
    pub fn new_with_character(
        zone: ZoneId,
        seed: u64,
        spec: &CharacterCreationSpec,
        reg: &ContentRegistry,
    ) -> Result<Self, String> {
        match zone {
            ZoneId::Village => Self::new_village_with_character(seed, spec, reg),
            ZoneId::Dungeon => Self::new_dungeon_with_character(seed, spec, reg),
            ZoneId::Shrine => Self::new_shrine_with_character(seed, spec, reg),
        }
    }

    /// Starts a new Campaign Village with the default Level 1 Traveller character.
    pub fn new_village(seed: u64, reg: &ContentRegistry) -> Result<Self, String> {
        Self::new_village_level1(seed, &[], reg)
    }

    /// Starts a new Campaign Village with a Level 1 character and optional 1-2 starter weapons.
    pub fn new_village_level1(
        seed: u64,
        starting_weapons: &[String],
        reg: &ContentRegistry,
    ) -> Result<Self, String> {
        let mut spec = CharacterCreationSpec::level1_default(reg);
        if !starting_weapons.is_empty() {
            spec.starting_weapons = starting_weapons.to_vec();
        }
        Self::new_village_with_character(seed, &spec, reg)
    }

    /// Starts a new Campaign Village with a named preset from `data/progression.toml`.
    pub fn new_village_with_preset(
        seed: u64,
        preset_id: Option<&str>,
        reg: &ContentRegistry,
    ) -> Result<Self, String> {
        let spec = match preset_id {
            None | Some("level_1") | Some("blank_canvas") => {
                CharacterCreationSpec::level1_default(reg)
            }
            Some(pid) => CharacterCreationSpec::from_preset(pid, reg)?,
        };
        Self::new_village_with_character(seed, &spec, reg)
    }

    /// Starts a new Campaign Village with an explicit `CharacterCreationSpec`.
    pub fn new_village_with_character(
        seed: u64,
        spec: &CharacterCreationSpec,
        reg: &ContentRegistry,
    ) -> Result<Self, String> {
        let rng = ChaCha8Rng::seed_from_u64(seed);
        let mut next_actor_id = 1u64;
        let mut next_item_id = 1u64;
        let village = crate::village_gen::generate_campaign_village(
            seed,
            reg,
            Some(spec),
            &mut next_actor_id,
            &mut next_item_id,
        )?;
        let total = (village.slice.grid.width * village.slice.grid.height) as usize;

        let mut state = Self {
            seed,
            turn: 1,
            world_tick: 0,
            last_action_ticks: 0,
            next_actor_id,
            next_item_id,
            rng,
            zone_id: ZoneId::Village,
            run_origin: ZoneId::Village,
            archetype_id: village.archetype_id,
            character_spec: village.character_spec,
            starting_weapons: village.starting_weapons,
            region: RegionMeta {
                region_id: reg.village_gen.region_id.clone(),
                region_name: reg.village_gen.region_name.clone(),
                danger_band: 1,
                world_x: 0,
                world_y: 0,
            },
            grid: village.slice.grid,
            visible: vec![false; total],
            explored: vec![false; total],
            actors: village.slice.actors,
            ground_items: village.slice.ground_items,
            props: village.slice.props,
            decals: BTreeMap::new(),
            tile_hazards: BTreeMap::new(),
            prop_hp: BTreeMap::new(),
            last_hazard_tick: 0,
            doors: village.doors,
            world_flags: BTreeSet::new(),
            burned_obstacle_ids: BTreeSet::new(),
            telemetry: PlaythroughTelemetry::default(),
            victory: None,
            portals: village.portals,
            sub_regions: village.sub_regions,
            sparring_yard_bounds: village.sparring_yard_bounds,
            default_spawn: village.gate_return_spawn,
            is_outdoor: true,
            cached_zones: BTreeMap::new(),
            overworld_active: false,
            overworld_location_id: Self::initial_overworld_loc(ZoneId::Village, reg).0,
            overworld_visited: Self::initial_overworld_loc(ZoneId::Village, reg).1,
            overworld_travel_count: 0,
            quests: Self::initial_quests(reg),
            village_bounty_gold: 0,
            village_stolen_item_ids: Vec::new(),
            village_stolen_item_origins: BTreeMap::new(),
            active_dialogue: None,
            ally_order: AllyOrder::Follow,
            event_history: Vec::new(),
        };
        state.recompute_fov();
        state.update_frontier_region_name();
        Ok(state)
    }

    /// Starts a standalone Ironcrown Keep dungeon with a Level 1 character and optional weapons.
    pub fn new_dungeon_level1(
        seed: u64,
        starting_weapons: &[String],
        reg: &ContentRegistry,
    ) -> Result<Self, String> {
        let mut spec = CharacterCreationSpec::level1_default(reg);
        if !starting_weapons.is_empty() {
            spec.starting_weapons = starting_weapons.to_vec();
        }
        Self::new_dungeon_with_character(seed, &spec, reg)
    }

    /// Starts a standalone Ironcrown Keep dungeon with an explicit `CharacterCreationSpec`.
    pub fn new_dungeon_with_character(
        seed: u64,
        spec: &CharacterCreationSpec,
        reg: &ContentRegistry,
    ) -> Result<Self, String> {
        let rng = ChaCha8Rng::seed_from_u64(seed);
        let mut next_actor_id = 1u64;
        let mut next_item_id = 1u64;
        let dungeon = generate_dungeon_from_config(
            reg,
            Some(spec),
            &mut next_actor_id,
            &mut next_item_id,
        )?;
        let total = (dungeon.slice.grid.width * dungeon.slice.grid.height) as usize;

        let mut state = Self {
            seed,
            turn: 1,
            world_tick: 0,
            last_action_ticks: 0,
            next_actor_id,
            next_item_id,
            rng,
            zone_id: ZoneId::Dungeon,
            run_origin: ZoneId::Dungeon,
            archetype_id: dungeon.archetype_id,
            character_spec: dungeon.character_spec,
            starting_weapons: dungeon.starting_weapons,
            region: RegionMeta {
                region_id: reg.dungeon.id.clone(),
                region_name: reg.dungeon.name.clone(),
                danger_band: 2,
                world_x: 0,
                world_y: 0,
            },
            grid: dungeon.slice.grid,
            visible: vec![false; total],
            explored: vec![false; total],
            actors: dungeon.slice.actors,
            ground_items: dungeon.slice.ground_items,
            props: dungeon.slice.props,
            decals: BTreeMap::new(),
            tile_hazards: BTreeMap::new(),
            prop_hp: BTreeMap::new(),
            last_hazard_tick: 0,
            doors: dungeon.doors,
            world_flags: BTreeSet::new(),
            burned_obstacle_ids: BTreeSet::new(),
            telemetry: PlaythroughTelemetry::default(),
            victory: None,
            portals: Self::dungeon_return_portals((0, 0), &reg.village_gen.return_portal_label),
            sub_regions: dungeon.sub_regions,
            sparring_yard_bounds: None,
            default_spawn: (reg.dungeon.player_spawn[0], reg.dungeon.player_spawn[1]),
            is_outdoor: false,
            cached_zones: BTreeMap::new(),
            overworld_active: false,
            overworld_location_id: Self::initial_overworld_loc(ZoneId::Dungeon, reg).0,
            overworld_visited: Self::initial_overworld_loc(ZoneId::Dungeon, reg).1,
            overworld_travel_count: 0,
            quests: BTreeMap::new(),
            village_bounty_gold: 0,
            village_stolen_item_ids: Vec::new(),
            village_stolen_item_origins: BTreeMap::new(),
            active_dialogue: None,
            ally_order: AllyOrder::Follow,
            event_history: Vec::new(),
        };
        state.recompute_fov();
        state.update_frontier_region_name();
        Ok(state)
    }

    pub fn new_shrine(
        seed: u64,
        preset_id: Option<&str>,
        reg: &ContentRegistry,
    ) -> Result<Self, String> {
        let spec = match preset_id {
            Some(pid) if !pid.is_empty() => CharacterCreationSpec::from_preset(pid, reg)?,
            _ => CharacterCreationSpec::level1_default(reg),
        };
        Self::new_shrine_with_character(seed, &spec, reg)
    }

    pub fn new_shrine_with_character(
        seed: u64,
        spec: &CharacterCreationSpec,
        reg: &ContentRegistry,
    ) -> Result<Self, String> {
        let rng = ChaCha8Rng::seed_from_u64(seed);
        let mut next_actor_id = 1u64;
        let mut next_item_id = 1u64;
        let shrine = crate::shrine::generate_shrine_from_config(
            reg,
            Some(spec),
            &mut next_actor_id,
            &mut next_item_id,
        )?;
        let total = (shrine.slice.grid.width * shrine.slice.grid.height) as usize;
        let (ow_loc, ow_visited) = Self::initial_overworld_loc(ZoneId::Shrine, reg);

        let mut state = Self {
            seed,
            turn: 1,
            world_tick: 0,
            last_action_ticks: 0,
            next_actor_id,
            next_item_id,
            rng,
            zone_id: ZoneId::Shrine,
            run_origin: ZoneId::Shrine,
            archetype_id: shrine.archetype_id,
            character_spec: shrine.character_spec,
            starting_weapons: shrine.starting_weapons,
            region: RegionMeta {
                region_id: reg.shrine.id.clone(),
                region_name: reg.shrine.name.clone(),
                danger_band: 0,
                world_x: 0,
                world_y: 0,
            },
            grid: shrine.slice.grid,
            visible: vec![false; total],
            explored: vec![false; total],
            actors: shrine.slice.actors,
            ground_items: shrine.slice.ground_items,
            props: shrine.slice.props,
            decals: BTreeMap::new(),
            tile_hazards: BTreeMap::new(),
            prop_hp: BTreeMap::new(),
            last_hazard_tick: 0,
            doors: BTreeMap::new(),
            world_flags: BTreeSet::new(),
            burned_obstacle_ids: BTreeSet::new(),
            telemetry: PlaythroughTelemetry::default(),
            victory: None,
            portals: shrine.portals,
            sub_regions: shrine.sub_regions,
            sparring_yard_bounds: None,
            default_spawn: shrine.player_spawn,
            is_outdoor: true,
            cached_zones: BTreeMap::new(),
            overworld_active: false,
            overworld_location_id: ow_loc,
            overworld_visited: ow_visited,
            overworld_travel_count: 0,
            quests: BTreeMap::new(),
            village_bounty_gold: 0,
            village_stolen_item_ids: Vec::new(),
            village_stolen_item_origins: BTreeMap::new(),
            active_dialogue: None,
            ally_order: AllyOrder::Follow,
            event_history: Vec::new(),
        };
        state.recompute_fov();
        state.update_frontier_region_name();
        Ok(state)
    }

    /// Creates a dungeon state from an optional preset ID in `data/progression.toml`.
    pub fn new_dungeon(
        seed: u64,
        preset_id: Option<&str>,
        reg: &ContentRegistry,
    ) -> Result<Self, String> {
        let spec = match preset_id {
            None | Some("level_1") | Some("blank_canvas") => {
                CharacterCreationSpec::level1_default(reg)
            }
            Some(pid) => CharacterCreationSpec::from_preset(pid, reg)?,
        };
        Self::new_dungeon_with_character(seed, &spec, reg)
    }

    pub fn get_quest_def<'a>(&'a self, quest_id: &str, reg: &'a ContentRegistry) -> Option<&'a QuestDef> {
        reg.quests.get(quest_id)
    }

    pub fn all_quest_defs<'a>(&'a self, reg: &'a ContentRegistry) -> Vec<&'a QuestDef> {
        reg.quests.values().collect()
    }

    pub fn get_dialogue_def<'a>(&'a self, dialogue_id: &str, reg: &'a ContentRegistry) -> Option<&'a DialogueDef> {
        reg.dialogues.get(dialogue_id)
    }

    fn initial_quests(reg: &ContentRegistry) -> BTreeMap<String, QuestStatus> {
        let mut map = BTreeMap::new();
        for id in reg.quests.keys() {
            map.insert(id.clone(), QuestStatus::NotStarted);
        }
        map
    }

    pub fn update_frontier_region_name(&mut self) {
        if matches!(self.zone_id, ZoneId::Dungeon | ZoneId::Village) {
            let Some(p) = self.player() else {
                return;
            };
            let cx = p.footprint.x;
            let cy = p.footprint.y;
            if let Some(sr) = self.sub_regions.iter().find(|r| r.contains(cx, cy)) {
                let name = sr.name.clone();
                if self.zone_id == ZoneId::Dungeon {
                    self.telemetry.rooms_visited.insert(name.clone());
                }
                if self.region.region_name != name {
                    self.region.region_name = name;
                }
            } else if self.zone_id == ZoneId::Village
                && self.region.region_name != "Oakhaven Village Square"
            {
                self.region.region_name = "Oakhaven Village Square".to_string();
            }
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

    /// Deterministic Ironcrown Keep campaign resolution precedence:
    /// 1. Combat (Warlord Varek slain)
    /// 2. Diplomacy (Warlord Varek pacified / treaty secured while Varek alive)
    /// 3. Stealth (Player possesses Ironcrown Seal while Varek alive & unpacified)
    pub fn ironcrown_resolution(&self, reg: &ContentRegistry) -> Option<CampaignResolution> {
        let warlord_opt = self
            .actors
            .iter()
            .find(|a| a.role == "dungeon_warlord")
            .or_else(|| {
                self.cached_zones
                    .get(&ZoneId::Dungeon)
                    .and_then(|snap| snap.actors.iter().find(|a| a.role == "dungeon_warlord"))
            });
        let varek_dead = self.world_flags.contains("varek_slain")
            || warlord_opt.is_some_and(|w| !w.is_alive());
        if varek_dead {
            return Some(CampaignResolution::Combat);
        }
        let varek_pacified = self.world_flags.contains("boss_persuaded")
            || self.world_flags.contains("varek_pacified")
            || warlord_opt
                .is_some_and(|w| w.is_alive() && w.disposition == Disposition::Pacified);
        if varek_pacified {
            return Some(CampaignResolution::Diplomacy);
        }
        let has_seal = self.player_has_quest_tag(&reg.dungeon.goal_tag)
            || self.player_has_item_def(&reg.dungeon.goal_item_id)
            || self.world_flags.contains("campaign_resolution_stealth");
        if has_seal {
            return Some(CampaignResolution::Stealth);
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
        if quest_id == "village_ironcrown_contract" {
            return self.ironcrown_resolution(reg).is_some();
        }
        self.player_has_item_def(&q.target_item_id)
    }

    pub fn eval_dialogue_condition(&self, cond: &DialogueCondition, reg: &ContentRegistry) -> bool {
        let speaker_id = self.active_dialogue.as_ref().map(|d| d.npc_id);
        self.eval_dialogue_condition_for_speaker(cond, speaker_id, reg)
    }

    pub fn eval_dialogue_condition_for_speaker(
        &self,
        cond: &DialogueCondition,
        speaker_id: Option<u64>,
        reg: &ContentRegistry,
    ) -> bool {
        match cond {
            DialogueCondition::QuestStatus { quest_id, status } => {
                self.quest_status(quest_id) == *status
            }
            DialogueCondition::HasItem { item_id } => self.player_has_item_def(item_id),
            DialogueCondition::HasItemAndQuestNotCompleted { quest_id, item_id } => {
                self.quest_status(quest_id) != QuestStatus::Completed
                    && self.player_has_item_def(item_id)
            }
            DialogueCondition::FlagSet { flag } => self.world_flags.contains(flag),
            DialogueCondition::FlagNotSet { flag } => !self.world_flags.contains(flag),
            DialogueCondition::SkillAtLeast { skill, min } => self
                .player()
                .is_some_and(|p| p.skill_value(*skill, reg) >= *min),
            DialogueCondition::SpeakerPacified => speaker_id.is_some_and(|sid| {
                self.actors
                    .iter()
                    .find(|a| a.id == sid)
                    .is_some_and(|a| a.disposition == Disposition::Pacified)
            }),
            DialogueCondition::SpeakerIsAlly => speaker_id.is_some_and(|sid| {
                self.actors
                    .iter()
                    .find(|a| a.id == sid)
                    .is_some_and(|a| a.is_alive() && a.is_player_ally)
            }),
            DialogueCondition::HasActiveAlly => self.has_active_ally(),
            DialogueCondition::IroncrownResolvedPreContract { quest_id } => {
                self.quest_status(quest_id) == QuestStatus::NotStarted
                    && self.ironcrown_resolution(reg).is_some()
            }
            DialogueCondition::IroncrownResolvedActive { quest_id } => {
                self.quest_status(quest_id) == QuestStatus::Active
                    && self.ironcrown_resolution(reg).is_some()
            }
            DialogueCondition::IroncrownResolutionIs { resolution } => {
                self.ironcrown_resolution(reg) == Some(*resolution)
            }
            DialogueCondition::IroncrownResolved => self.ironcrown_resolution(reg).is_some(),
            DialogueCondition::HasPatronEffect { effect_id } => self
                .player()
                .is_some_and(|p| p.has_patron_effect(effect_id)),
            DialogueCondition::LacksPatronEffect { effect_id } => self
                .player()
                .is_some_and(|p| !p.has_patron_effect(effect_id)),
            DialogueCondition::BloodlessRecord => {
                self.telemetry.mortal_kills == 0 && !self.world_flags.contains("bloodstained")
            }
            DialogueCondition::All { conditions } => conditions
                .iter()
                .all(|c| self.eval_dialogue_condition_for_speaker(c, speaker_id, reg)),
            DialogueCondition::Any { conditions } => conditions
                .iter()
                .any(|c| self.eval_dialogue_condition_for_speaker(c, speaker_id, reg)),
            DialogueCondition::Not { condition } => {
                !self.eval_dialogue_condition_for_speaker(condition, speaker_id, reg)
            }
        }
    }

    /// True when any living hostile enemy in active sight has `AlertState::Alerted` (i.e. SPOTTED / active combat).
    pub fn is_player_spotted(&self) -> bool {
        self.actors.iter().any(|a| {
            !a.is_player
                && a.is_alive()
                && a.disposition == Disposition::Hostile
                && a.alert_state == AlertState::Alerted
        })
    }

    /// True when this actor (or an active combatant in the same non-empty faction when this actor
    /// is already aware/suspicious and not currently holding an open challenge grace window) is
    /// actively in combat and refuses parley.
    pub fn is_actor_in_active_combat(&self, actor: &Actor) -> bool {
        if actor.alert_state == AlertState::Alerted
            || actor.telegraph.is_some()
            || actor.pending_attack.is_some()
        {
            return true;
        }
        if actor.alert_state == AlertState::Unaware
            || actor.faction.is_empty()
            || actor.challenge_until_tick > self.world_tick
        {
            return false;
        }
        self.actors.iter().any(|other| {
            other.id != actor.id
                && !other.is_player
                && other.is_alive()
                && other.disposition == Disposition::Hostile
                && other.faction == actor.faction
                && ((other.alert_state == AlertState::Alerted
                    && other.challenge_until_tick <= self.world_tick)
                    || other.telegraph.is_some()
                    || other.pending_attack.is_some())
        })
    }

    /// Single-source-of-truth shadow check for the player: true only when not SPOTTED and the
    /// player's entire footprint lies in shadow (accounting for live torch/brazier props).
    pub fn is_player_in_shadow(&self) -> bool {
        !self.is_player_spotted()
            && self
                .player()
                .is_some_and(|p| self.is_footprint_in_shadow(p.footprint))
    }

    fn dialogue_effect_is_unconsumed(&self, eff: &DialogueEffect) -> bool {
        match eff {
            DialogueEffect::RecruitSpeaker | DialogueEffect::DismissAlly => true,
            DialogueEffect::UnlockDoor { door_id } => {
                self.doors.get(door_id).is_some_and(|d| d.locked && !d.broken)
            }
            DialogueEffect::SetFlag { flag } => !self.world_flags.contains(flag),
            DialogueEffect::AcceptQuest { quest_id } => {
                self.quest_status(quest_id) == QuestStatus::NotStarted
            }
            DialogueEffect::CompleteQuest { quest_id }
            | DialogueEffect::CompleteIroncrownContract { quest_id, .. } => {
                self.quest_status(quest_id) != QuestStatus::Completed
            }
            DialogueEffect::SettleVillageCrime { .. } => {
                self.world_flags.contains("village_crime_active")
            }
            DialogueEffect::GiveItem { .. }
            | DialogueEffect::GiveGold { .. }
            | DialogueEffect::PayGold { .. }
            | DialogueEffect::HealPlayer
            | DialogueEffect::PaidHeal { .. }
            | DialogueEffect::ApplyPatronEffect { .. } => true,
            DialogueEffect::Multiple { effects } => effects
                .iter()
                .any(|sub| self.dialogue_effect_is_unconsumed(sub)),
            DialogueEffect::PacifySpeaker
            | DialogueEffect::ProvokeSpeaker
            | DialogueEffect::PacifySpeakerFaction
            | DialogueEffect::ProvokeSpeakerFaction => false,
            DialogueEffect::DismissSpeakerFaction => true,
        }
    }

    /// True when `actor`'s current entry dialogue node still offers an unconsumed gate, ledger,
    /// quest, flag, or skill-check branch (so `[PARLEY]` remains visible even after pacification).
    pub fn actor_has_unconsumed_dialogue(&self, actor: &Actor, reg: &ContentRegistry) -> bool {
        let Some(ref dialogue_id) = actor.dialogue_id else {
            return false;
        };
        let Some(dlg) = self.get_dialogue_def(dialogue_id, reg) else {
            return false;
        };
        let chosen_node = dlg
            .nodes
            .iter()
            .find(|n| {
                n.entry_condition.as_ref().is_some_and(|c| {
                    self.eval_dialogue_condition_for_speaker(c, Some(actor.id), reg)
                })
            })
            .or_else(|| dlg.nodes.iter().find(|n| n.entry_condition.is_none()))
            .or_else(|| dlg.nodes.first());
        let Some(node) = chosen_node else {
            return false;
        };
        node.choices.iter().any(|ch| {
            let cond_ok = ch.condition.as_ref().is_none_or(|c| {
                self.eval_dialogue_condition_for_speaker(c, Some(actor.id), reg)
            });
            cond_ok
                && (ch.skill_check.is_some()
                    || ch
                        .effect
                        .as_ref()
                        .is_some_and(|e| self.dialogue_effect_is_unconsumed(e)))
        })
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
                    .is_none_or(|c| self.eval_dialogue_condition(c, reg))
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

        // Prepare target snapshot BEFORE mutating self so errors never corrupt GameState.
        let from_cache = self.cached_zones.contains_key(&target);
        let mut incoming = if let Some(snap) = self.cached_zones.remove(&target) {
            snap
        } else {
            match target {
                ZoneId::Village => {
                    let village = crate::village_gen::generate_campaign_village(
                        self.seed,
                        reg,
                        self.character_spec.as_ref(),
                        &mut self.next_actor_id,
                        &mut self.next_item_id,
                    )?;
                    let total = (village.slice.grid.width * village.slice.grid.height) as usize;
                    ZoneSnapshot {
                        region: RegionMeta {
                            region_id: reg.village_gen.region_id.clone(),
                            region_name: reg.village_gen.region_name.clone(),
                            danger_band: 1,
                            world_x: 0,
                            world_y: 0,
                        },
                        grid: village.slice.grid,
                        visible: vec![false; total],
                        explored: vec![false; total],
                        actors: village
                            .slice
                            .actors
                            .into_iter()
                            .filter(|a| !a.is_player)
                            .collect(),
                        ground_items: village.slice.ground_items,
                        props: village.slice.props,
                        decals: BTreeMap::new(),
                        tile_hazards: BTreeMap::new(),
                        prop_hp: BTreeMap::new(),
                        last_hazard_tick: 0,
                        doors: village.doors,
                        portals: village.portals,
                        sub_regions: village.sub_regions,
                        sparring_yard_bounds: village.sparring_yard_bounds,
                        default_spawn: village.gate_return_spawn,
                        is_outdoor: true,
                    }
                }
                ZoneId::Dungeon => {
                    let dungeon = generate_dungeon_from_config(
                        reg,
                        self.character_spec.as_ref(),
                        &mut self.next_actor_id,
                        &mut self.next_item_id,
                    )?;
                    let total = (dungeon.slice.grid.width * dungeon.slice.grid.height) as usize;
                    ZoneSnapshot {
                        region: RegionMeta {
                            region_id: reg.dungeon.id.clone(),
                            region_name: reg.dungeon.name.clone(),
                            danger_band: 2,
                            world_x: 0,
                            world_y: 0,
                        },
                        grid: dungeon.slice.grid,
                        visible: vec![false; total],
                        explored: vec![false; total],
                        actors: dungeon
                            .slice
                            .actors
                            .into_iter()
                            .filter(|a| !a.is_player)
                            .collect(),
                        ground_items: dungeon.slice.ground_items,
                        props: dungeon.slice.props,
                        decals: BTreeMap::new(),
                        tile_hazards: BTreeMap::new(),
                        prop_hp: BTreeMap::new(),
                        last_hazard_tick: 0,
                        doors: dungeon.doors,
                        portals: Self::dungeon_return_portals(
                            self.known_village_return_spawn(),
                            &reg.village_gen.return_portal_label,
                        ),
                        sub_regions: dungeon.sub_regions,
                        sparring_yard_bounds: None,
                        default_spawn: (reg.dungeon.player_spawn[0], reg.dungeon.player_spawn[1]),
                        is_outdoor: false,
                    }
                }
                ZoneId::Shrine => {
                    let shrine = crate::shrine::generate_shrine_from_config(
                        reg,
                        self.character_spec.as_ref(),
                        &mut self.next_actor_id,
                        &mut self.next_item_id,
                    )?;
                    let total = (shrine.slice.grid.width * shrine.slice.grid.height) as usize;
                    ZoneSnapshot {
                        region: RegionMeta {
                            region_id: reg.shrine.id.clone(),
                            region_name: reg.shrine.name.clone(),
                            danger_band: 0,
                            world_x: 0,
                            world_y: 0,
                        },
                        grid: shrine.slice.grid,
                        visible: vec![false; total],
                        explored: vec![false; total],
                        actors: shrine
                            .slice
                            .actors
                            .into_iter()
                            .filter(|a| !a.is_player)
                            .collect(),
                        ground_items: shrine.slice.ground_items,
                        props: shrine.slice.props,
                        decals: BTreeMap::new(),
                        tile_hazards: BTreeMap::new(),
                        prop_hp: BTreeMap::new(),
                        last_hazard_tick: 0,
                        doors: BTreeMap::new(),
                        portals: shrine.portals,
                        sub_regions: shrine.sub_regions,
                        sparring_yard_bounds: None,
                        default_spawn: shrine.player_spawn,
                        is_outdoor: true,
                    }
                }
            }
        };

        let effective_spawn = if target == ZoneId::Village {
            let cand = Footprint::new(spawn.0, spawn.1, 2, 2);
            let requested_safe = spawn != (0, 0)
                && incoming.grid.can_place_footprint(cand)
                && cand
                    .tiles()
                    .into_iter()
                    .all(|(tx, ty)| incoming.grid.get_building_id(tx, ty).is_none())
                && !incoming
                    .portals
                    .iter()
                    .any(|p| cand.overlaps(p.footprint()));
            if requested_safe {
                spawn
            } else {
                incoming.default_spawn
            }
        } else {
            spawn
        };

        let mut player = self.actors.remove(p_pos);
        player.footprint.x = effective_spawn.0;
        player.footprint.y = effective_spawn.1;
        player.action_from = None;
        player.action_target = None;
        player.action_kind = ActorActionKind::Idle;

        // Extract all living recruited allies so they travel across zones cleanly without duplication.
        let mut traveling_allies: Vec<Actor> = Vec::new();
        let mut i_rem = 0usize;
        while i_rem < self.actors.len() {
            if self.actors[i_rem].is_alive() && self.actors[i_rem].is_player_ally {
                let mut ally = self.actors.remove(i_rem);
                ally.action_from = None;
                ally.action_target = None;
                ally.action_kind = ActorActionKind::Idle;
                ally.telegraph = None;
                ally.clear_transient_combat_state();
                traveling_allies.push(ally);
            } else {
                i_rem += 1;
            }
        }
        // Defensive dedup in case the target snapshot ever retained a copy of a traveling ally.
        let ally_ids: BTreeSet<u64> = traveling_allies.iter().map(|a| a.id).collect();
        if !ally_ids.is_empty() {
            incoming.actors.retain(|a| !ally_ids.contains(&a.id));
        }

        let departing = ZoneSnapshot {
            region: self.region.clone(),
            grid: self.grid.clone(),
            visible: self.visible.clone(),
            explored: self.explored.clone(),
            actors: std::mem::take(&mut self.actors),
            ground_items: std::mem::take(&mut self.ground_items),
            props: std::mem::take(&mut self.props),
            decals: std::mem::take(&mut self.decals),
            tile_hazards: std::mem::take(&mut self.tile_hazards),
            prop_hp: std::mem::take(&mut self.prop_hp),
            last_hazard_tick: self.last_hazard_tick,
            doors: std::mem::take(&mut self.doors),
            portals: std::mem::take(&mut self.portals),
            sub_regions: std::mem::take(&mut self.sub_regions),
            sparring_yard_bounds: self.sparring_yard_bounds.take(),
            default_spawn: self.default_spawn,
            is_outdoor: self.is_outdoor,
        };
        self.cached_zones.insert(self.zone_id, departing);

        let spawn_fp = Footprint::new(
            effective_spawn.0,
            effective_spawn.1,
            player.footprint.w,
            player.footprint.h,
        );
        for a in &mut incoming.actors {
            a.clear_transient_combat_state();
            a.telegraph = None;
            a.next_act_tick = a.next_act_tick.max(self.world_tick);
            a.last_status_tick = self.world_tick;
            if from_cache
                && a.is_alive()
                && a.disposition == Disposition::Hostile
                && a.alert_state != AlertState::Unaware
            {
                reset_actor_to_patrol(a);
                a.challenged_player = false;
                a.challenge_until_tick = 0;
            }
        }
        if from_cache {
            let actor_count = incoming.actors.len();
            for i in 0..actor_count {
                if !incoming.actors[i].is_alive() {
                    continue;
                }
                let fp = incoming.actors[i].footprint;
                let is_hostile = incoming.actors[i].disposition == Disposition::Hostile;
                let needs_relocate =
                    fp.overlaps(spawn_fp) || (is_hostile && fp.edge_distance(spawn_fp) <= 6);
                if !needs_relocate {
                    continue;
                }
                let w = fp.w;
                let h = fp.h;
                let is_clear = |cand: Footprint, actors: &[Actor]| -> bool {
                    !cand.overlaps(spawn_fp)
                        && incoming.grid.can_place_footprint(cand)
                        && actors
                            .iter()
                            .enumerate()
                            .all(|(j, o)| j == i || !o.is_alive() || !o.footprint.overlaps(cand))
                };
                let mut chosen: Option<Footprint> = None;
                for &(wx, wy) in &incoming.actors[i].patrol_waypoints {
                    let cand = Footprint::new(wx, wy, w, h);
                    if is_clear(cand, &incoming.actors)
                        && (!is_hostile || cand.edge_distance(spawn_fp) > 6)
                    {
                        chosen = Some(cand);
                        break;
                    }
                }
                if chosen.is_none() {
                    'outer: for r in 1..=12i32 {
                        for dy in -r..=r {
                            for dx in -r..=r {
                                if dx.abs().max(dy.abs()) != r {
                                    continue;
                                }
                                let cand = Footprint::new(fp.x + dx, fp.y + dy, w, h);
                                if is_clear(cand, &incoming.actors)
                                    && (!is_hostile || cand.edge_distance(spawn_fp) > 6)
                                {
                                    chosen = Some(cand);
                                    break 'outer;
                                }
                            }
                        }
                    }
                }
                if let Some(new_fp) = chosen {
                    incoming.actors[i].footprint = new_fp;
                    if !incoming.actors[i].patrol_waypoints.is_empty() {
                        incoming.actors[i].patrol_index = nearest_patrol_waypoint_index(
                            new_fp,
                            &incoming.actors[i].patrol_waypoints,
                        );
                    }
                }
            }
        }
        self.zone_id = target;
        self.region = incoming.region;
        self.grid = incoming.grid;
        self.visible = incoming.visible;
        self.explored = incoming.explored;
        self.actors = incoming.actors;
        self.ground_items = incoming.ground_items;
        self.props = incoming.props;
        self.decals = incoming.decals;
        self.tile_hazards = incoming.tile_hazards;
        self.prop_hp = incoming.prop_hp;
        self.last_hazard_tick = incoming.last_hazard_tick.max(self.world_tick);
        self.doors = incoming.doors;
        self.portals = incoming.portals;
        self.sub_regions = incoming.sub_regions;
        self.sparring_yard_bounds = incoming.sparring_yard_bounds;
        self.default_spawn = incoming.default_spawn;
        self.is_outdoor = incoming.is_outdoor;

        player.clear_transient_combat_state();
        player.next_act_tick = self.world_tick;
        player.last_status_tick = self.world_tick;
        self.actors.insert(0, player);

        // Place traveling recruited allies beside the player (or return them to their home post if
        // the Ironcrown campaign is resolved and we're returning to their origin village).
        let ironcrown_done = self.ironcrown_resolution(reg).is_some();
        for mut ally in traveling_allies {
            ally.next_act_tick = self.world_tick;
            ally.last_status_tick = self.world_tick;
            if ironcrown_done
                && target == ZoneId::Village
                && ally.ally_origin_zone == Some(ZoneId::Village)
            {
                let home_pos = ally.ally_home_pos.unwrap_or(effective_spawn);
                let home_fp = Footprint::new(home_pos.0, home_pos.1, ally.footprint.w, ally.footprint.h);
                let place_fp = self
                    .find_free_footprint_near(home_fp, target == ZoneId::Village, 0, 8)
                    .unwrap_or(home_fp);
                ally.footprint = place_fp;
                if let Some(hf) = ally.ally_home_facing {
                    ally.facing = hf;
                }
                ally.is_player_ally = false;
                if let Some(hf) = ally.ally_home_faction.take() {
                    ally.faction = hf;
                }
                if let Some(ha) = ally.ally_home_archetype.take() {
                    ally.ai_archetype = ha;
                }
                ally.disposition = Disposition::Friendly;
                ally.alert_state = AlertState::Unaware;
                if let Some(ref rf) = ally.ally_recruited_flag {
                    self.world_flags.remove(rf);
                }
                if let Some(ref retf) = ally.ally_returned_flag {
                    self.world_flags.insert(retf.clone());
                }
                let aname = ally.name.clone();
                self.actors.push(ally);
                self.event_history.push(GameEvent::Info {
                    tick: self.world_tick,
                    message: format!("{aname} nods and returns to post in Oakhaven square."),
                });
            } else {
                let anchor = Footprint::new(
                    effective_spawn.0,
                    effective_spawn.1,
                    ally.footprint.w,
                    ally.footprint.h,
                );
                let spawn_pos = self
                    .find_free_footprint_near(anchor, target == ZoneId::Village, 1, 8)
                    .unwrap_or(anchor);
                ally.footprint = spawn_pos;
                ally.facing = self.actors[0].facing;
                self.actors.push(ally);
            }
        }
        self.active_dialogue = None;
        self.overworld_active = false;
        if let Some(loc) = reg.overworld.location_for_zone(self.zone_id) {
            self.overworld_location_id = loc.id.clone();
            self.overworld_visited.insert(loc.id.clone());
        }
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

    pub fn has_active_ally(&self) -> bool {
        self.actors.iter().any(|a| a.is_alive() && a.is_player_ally)
    }

    /// Deterministic BFS/ring search for a walkable footprint near `anchor` avoiding portals,
    /// living actors, and (optionally) village building interiors.
    pub fn find_free_footprint_near(
        &self,
        anchor: Footprint,
        avoid_buildings: bool,
        min_radius: i32,
        max_radius: i32,
    ) -> Option<Footprint> {
        let is_valid = |cand: Footprint| -> bool {
            if !self.grid.can_place_footprint(cand) {
                return false;
            }
            if !self.is_footprint_free(cand, None) {
                return false;
            }
            if self.portals.iter().any(|p| cand.overlaps(p.footprint())) {
                return false;
            }
            if avoid_buildings
                && cand
                    .tiles()
                    .into_iter()
                    .any(|(tx, ty)| self.grid.get_building_id(tx, ty).is_some())
            {
                return false;
            }
            true
        };
        for r in min_radius..=max_radius {
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx.abs().max(dy.abs()) != r {
                        continue;
                    }
                    let cand = Footprint::new(anchor.x + dx, anchor.y + dy, anchor.w, anchor.h);
                    if is_valid(cand) {
                        return Some(cand);
                    }
                }
            }
        }
        None
    }

    pub fn is_footprint_visible(&self, fp: Footprint) -> bool {
        fp.tiles()
            .into_iter()
            .any(|(x, y)| self.grid.idx(x, y).is_some_and(|idx| self.visible[idx]))
    }

    pub fn is_footprint_explored_or_visible(&self, fp: Footprint) -> bool {
        fp.tiles().into_iter().any(|(x, y)| {
            self.grid
                .idx(x, y)
                .is_some_and(|idx| self.visible[idx] || self.explored[idx])
        })
    }

    /// Environmental shadow check decoupled from the player's personal ambient light radius.
    /// In dungeons and the fixed village, tiles are in shadow if marked in `shadow_tiles` or not lit by any light-emitting prop.
    pub fn is_tile_in_shadow(&self, x: i32, y: i32) -> bool {
        if !matches!(self.zone_id, ZoneId::Dungeon | ZoneId::Village) {
            return self.grid.is_shadow(x, y);
        }
        is_tile_in_shadow_with_props(&self.grid, &self.props, x, y)
    }

    pub fn is_footprint_in_shadow(&self, fp: Footprint) -> bool {
        if !matches!(self.zone_id, ZoneId::Dungeon | ZoneId::Village) {
            return fp.tiles().into_iter().all(|(x, y)| self.grid.is_shadow(x, y));
        }
        is_footprint_in_shadow_with_props(&self.grid, &self.props, fp)
    }

    /// Computes the live per-tile environmental shadow map matching `is_tile_in_shadow(x, y)`.
    /// Incorporates both static `grid.shadow_tiles` and live light-emitting props (including
    /// extinguished braziers) so presentation and stealth logic share a single source of truth.
    pub fn effective_shadow_tiles(&self) -> Vec<bool> {
        let w = self.grid.width as i32;
        let h = self.grid.height as i32;
        if !matches!(self.zone_id, ZoneId::Dungeon | ZoneId::Village) {
            return self.grid.shadow_tiles.clone();
        }
        let lit_props: Vec<(i32, i32, f32)> = self
            .props
            .iter()
            .filter_map(|p| {
                let r = p.effective_light_radius();
                (r > 0.0).then_some((p.x, p.y, r * r))
            })
            .collect();
        let mut out = vec![true; (self.grid.width * self.grid.height) as usize];
        for y in 0..h {
            for x in 0..w {
                let idx = (y * w + x) as usize;
                if self.grid.is_shadow(x, y) {
                    out[idx] = true;
                    continue;
                }
                let tile_fp = Footprint::new(x, y, 1, 1);
                let mut lit = false;
                for &(px, py, r_sq) in &lit_props {
                    let dx = (x - px) as f32;
                    let dy = (y - py) as f32;
                    if dx * dx + dy * dy <= r_sq
                        && has_line_of_sight(&self.grid, Footprint::new(px, py, 1, 1), tile_fp)
                    {
                        lit = true;
                        break;
                    }
                }
                out[idx] = !lit;
            }
        }
        out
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
            if !a.is_alive() || (!a.is_player && a.disposition != Disposition::Hostile) {
                continue;
            }
            if !a.is_player && !self.is_footprint_visible(a.footprint) {
                continue;
            }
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

    // Freeze world ticks and non-dialogue world actions while a conversation modal is open
    // (Attack still explicitly breaks dialogue; Buy/Sell allowed during merchant trade).
    if state.active_dialogue.is_some()
        && !matches!(
            action,
            PlayerAction::DialogueReply { .. }
                | PlayerAction::CloseDialogue
                | PlayerAction::Attack { .. }
                | PlayerAction::TalkTo { .. }
                | PlayerAction::InteractProp { .. }
                | PlayerAction::BuyItem { .. }
                | PlayerAction::SellItem { .. }
        )
    {
        events.push(GameEvent::Info {
            tick: now,
            message: "Finish or close the conversation first.".into(),
        });
        return events;
    }

    // While actively holding an open magical rift, lock stance to channeling actions.
    if state.actors[p_idx].channeling.is_some()
        && !matches!(
            action,
            PlayerAction::FeedSpell
                | PlayerAction::ReleaseSpell
                | PlayerAction::CancelSpell
                | PlayerAction::CloseDialogue
        )
    {
        events.push(GameEvent::Info {
            tick: now,
            message: "You are channeling an open rift — Feed, Release, or Cancel it first.".into(),
        });
        return events;
    }

    let mut delta_t: u64 = 0;
    let mut is_resting = false;
    let mut is_waiting = false;
    let mut wait_was_guard = false;
    let mut is_standing_up = false;
    let mut rest_interrupted = false;
    let mut transitioned_zone = false;

    match action {
        PlayerAction::Move { dx, dy } => {
            if state.actors[p_idx].is_prone {
                is_standing_up = true;
                delta_t = execute_stand_up(state, reg, p_idx, &mut events);
            } else {
                let dx = dx.clamp(-1, 1);
                let dy = dy.clamp(-1, 1);
                if dx == 0 && dy == 0 {
                    return events;
                }
                let p_id = state.actors[p_idx].id;
                let p_fp = state.actors[p_idx].footprint;
                state.actors[p_idx].facing = (dx, dy);

                let dest = p_fp.shifted(dx, dy);

                if state.actors.iter().any(|a| {
                    a.is_alive()
                        && a.id != p_id
                        && a.is_hostile_to(&state.actors[p_idx])
                        && a.footprint.overlaps(dest)
                }) {
                    let holding_ranged = state.actors[p_idx]
                        .equipment
                        .main_weapon_def(reg)
                        .is_some_and(|w| w.is_ranged);
                    if holding_ranged {
                        events.push(GameEvent::Info {
                            tick: now,
                            message: "Path blocked — ranged weapon equipped (use Attack to shoot or switch to melee).".into(),
                        });
                    } else {
                        events.push(GameEvent::Info {
                            tick: now,
                            message: "Path blocked — use Cmd/Ctrl+Click (or Attack) to strike.".into(),
                        });
                    }
                } else if let Some(npc_idx) = state.actors.iter().position(|a| {
                    a.is_alive()
                        && a.id != p_id
                        && !a.is_hostile_to(&state.actors[p_idx])
                        && a.footprint.overlaps(dest)
                }) {
                    if state.actors[npc_idx].is_player_ally {
                        delta_t = execute_ally_tile_swap(state, reg, p_idx, npc_idx, &mut events);
                    } else {
                        let npc_id = state.actors[npc_idx].id;
                        let npc_fp = state.actors[npc_idx].footprint;
                        let dest_clear_of_others = state.grid.can_place_footprint(dest)
                            && state.actors.iter().all(|a| {
                                !a.is_alive() || a.id == p_id || a.id == npc_id || !a.footprint.overlaps(dest)
                            });
                        let yield_pair = if dest_clear_of_others {
                            find_yield_footprint(state, p_id, npc_id, npc_fp, dest, dx, dy)
                                .map(|npc_dest| (dest, npc_dest, true))
                        } else {
                            None
                        };
                        // Fallback direct position swap for narrow doorways / pacified NPCs / off-axis bumps.
                        let swap_pair = yield_pair.or_else(|| {
                            let p_swap = Footprint::new(npc_fp.x, npc_fp.y, p_fp.w, p_fp.h);
                            let npc_swap = Footprint::new(p_fp.x, p_fp.y, npc_fp.w, npc_fp.h);
                            let others_clear = |cand: Footprint| {
                                state.actors.iter().all(|a| {
                                    !a.is_alive()
                                        || a.id == p_id
                                        || a.id == npc_id
                                        || !a.footprint.overlaps(cand)
                                })
                            };
                            if !p_swap.overlaps(npc_swap)
                                && state.grid.can_place_footprint(p_swap)
                                && state.grid.can_place_footprint(npc_swap)
                                && others_clear(p_swap)
                                && others_clear(npc_swap)
                            {
                                Some((p_swap, npc_swap, false))
                            } else {
                                None
                            }
                        });
                        if let Some((player_dest, npc_dest, _yielded)) = swap_pair {
                            let n_dx = (npc_dest.x - npc_fp.x).clamp(-1, 1);
                            let n_dy = (npc_dest.y - npc_fp.y).clamp(-1, 1);
                            state.actors[npc_idx].footprint = npc_dest;
                            if n_dx != 0 || n_dy != 0 {
                                state.actors[npc_idx].facing = (n_dx, n_dy);
                            }
                            let npc_mv = state.actors[npc_idx].move_ticks(n_dx, n_dy, true, reg);
                            record_actor_action(
                                &mut state.actors[npc_idx],
                                ActorActionKind::Move,
                                now,
                                npc_mv,
                                Some((npc_fp.x, npc_fp.y)),
                                None,
                            );
                            events.push(GameEvent::Moved {
                                tick: now,
                                actor_id: npc_id,
                                from_x: npc_fp.x,
                                from_y: npc_fp.y,
                                x: npc_dest.x,
                                y: npc_dest.y,
                                duration_ticks: npc_mv,
                                nudged: true,
                            });
                            state.actors[p_idx].footprint = player_dest;
                            let p_dx = (player_dest.x - p_fp.x).clamp(-1, 1);
                            let p_dy = (player_dest.y - p_fp.y).clamp(-1, 1);
                            let base_mv = state.actors[p_idx].move_ticks(p_dx, p_dy, false, reg);
                            delta_t = if state.actors[p_idx].stealth_active {
                                ((base_mv as f32) * 1.20).round() as u64
                            } else {
                                base_mv
                            };
                            record_actor_action(
                                &mut state.actors[p_idx],
                                ActorActionKind::Move,
                                now,
                                delta_t,
                                Some((p_fp.x, p_fp.y)),
                                None,
                            );
                            let (noise_r, noise_vol) = move_noise_profile(&state.actors[p_idx], reg);
                            emit_footstep_noise(state, player_dest, noise_r, noise_vol, &mut events);
                            events.push(GameEvent::Moved {
                                tick: now,
                                actor_id: p_id,
                                from_x: p_fp.x,
                                from_y: p_fp.y,
                                x: player_dest.x,
                                y: player_dest.y,
                                duration_ticks: delta_t,
                                nudged: false,
                            });
                        } else if state.actors[npc_idx].is_friendly_npc() {
                            open_npc_dialogue(state, reg, p_idx, npc_id, &mut events);
                        } else {
                            events.push(GameEvent::Info {
                                tick: now,
                                message: "Path blocked.".into(),
                            });
                        }
                    }
            } else if let Some(door_id) = closed_door_on_footprint(&state.grid, dest) {
                if try_unlock_with_key(state, door_id, now, &mut events) {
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
                } else if is_door_locked(state, door_id) {
                    emit_door_locked_info(state, door_id, now, &mut events);
                } else {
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
                }
            } else if state.grid.can_place_footprint(dest)
                && state.is_footprint_free(dest, Some(p_id))
            {
                state.actors[p_idx].footprint = dest;
                let base_mv = state.actors[p_idx].move_ticks(dx, dy, false, reg);
                delta_t = if state.actors[p_idx].stealth_active {
                    ((base_mv as f32) * 1.20).round() as u64
                } else {
                    base_mv
                };
                record_actor_action(
                    &mut state.actors[p_idx],
                    ActorActionKind::Move,
                    now,
                    delta_t,
                    Some((p_fp.x, p_fp.y)),
                    None,
                );
                let (noise_r, noise_vol) = move_noise_profile(&state.actors[p_idx], reg);
                emit_footstep_noise(state, dest, noise_r, noise_vol, &mut events);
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
                let base_mv = state.actors[p_idx].move_ticks(dx, dy, true, reg);
                delta_t = if state.actors[p_idx].stealth_active {
                    ((base_mv as f32) * 1.20).round() as u64
                } else {
                    base_mv
                };
                record_actor_action(
                    &mut state.actors[p_idx],
                    ActorActionKind::Move,
                    now,
                    delta_t,
                    Some((p_fp.x, p_fp.y)),
                    None,
                );
                let (noise_r, noise_vol) = move_noise_profile(&state.actors[p_idx], reg);
                emit_footstep_noise(state, nudged, noise_r, noise_vol, &mut events);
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
            } else if let Some((nudged, npc_idx, npc_dest)) = state
                .grid
                .try_auto_nudge(p_fp, dx, dy, |fp| {
                    let blockers: Vec<usize> = state
                        .actors
                        .iter()
                        .enumerate()
                        .filter(|&(_, a)| a.is_alive() && a.id != p_id && a.footprint.overlaps(fp))
                        .map(|(i, _)| i)
                        .collect();
                    blockers.len() == 1 && !state.actors[blockers[0]].is_hostile_to(&state.actors[p_idx])
                })
                .and_then(|nudged| {
                    let npc_idx = state.actors.iter().position(|a| {
                        a.is_alive()
                            && a.id != p_id
                            && !a.is_hostile_to(&state.actors[p_idx])
                            && a.footprint.overlaps(nudged)
                    })?;
                    let npc_id = state.actors[npc_idx].id;
                    let npc_fp = state.actors[npc_idx].footprint;
                    let npc_dest = find_yield_footprint(state, p_id, npc_id, npc_fp, nudged, dx, dy)
                        .or_else(|| {
                            let cand = Footprint::new(p_fp.x, p_fp.y, npc_fp.w, npc_fp.h);
                            if !cand.overlaps(nudged)
                                && state.grid.can_place_footprint(cand)
                                && state.actors.iter().all(|a| {
                                    !a.is_alive()
                                        || a.id == p_id
                                        || a.id == npc_id
                                        || !a.footprint.overlaps(cand)
                                })
                            {
                                Some(cand)
                            } else {
                                None
                            }
                        })?;
                    Some((nudged, npc_idx, npc_dest))
                })
            {
                let npc_id = state.actors[npc_idx].id;
                let npc_fp = state.actors[npc_idx].footprint;
                let n_dx = (npc_dest.x - npc_fp.x).clamp(-1, 1);
                let n_dy = (npc_dest.y - npc_fp.y).clamp(-1, 1);
                state.actors[npc_idx].footprint = npc_dest;
                if n_dx != 0 || n_dy != 0 {
                    state.actors[npc_idx].facing = (n_dx, n_dy);
                }
                let npc_mv = state.actors[npc_idx].move_ticks(n_dx, n_dy, true, reg);
                record_actor_action(
                    &mut state.actors[npc_idx],
                    ActorActionKind::Move,
                    now,
                    npc_mv,
                    Some((npc_fp.x, npc_fp.y)),
                    None,
                );
                events.push(GameEvent::Moved {
                    tick: now,
                    actor_id: npc_id,
                    from_x: npc_fp.x,
                    from_y: npc_fp.y,
                    x: npc_dest.x,
                    y: npc_dest.y,
                    duration_ticks: npc_mv,
                    nudged: true,
                });
                state.actors[p_idx].footprint = nudged;
                let base_mv = state.actors[p_idx].move_ticks(dx, dy, true, reg);
                delta_t = if state.actors[p_idx].stealth_active {
                    ((base_mv as f32) * 1.20).round() as u64
                } else {
                    base_mv
                };
                record_actor_action(
                    &mut state.actors[p_idx],
                    ActorActionKind::Move,
                    now,
                    delta_t,
                    Some((p_fp.x, p_fp.y)),
                    None,
                );
                let (noise_r, noise_vol) = move_noise_profile(&state.actors[p_idx], reg);
                emit_footstep_noise(state, nudged, noise_r, noise_vol, &mut events);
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
            } else if let Some(ally_idx) = {
                let step_fp = p_fp.shifted(dx, dy);
                let blockers: Vec<usize> = state
                    .actors
                    .iter()
                    .enumerate()
                    .filter(|&(_, a)| a.is_alive() && a.id != p_id && a.footprint.overlaps(step_fp))
                    .map(|(i, _)| i)
                    .collect();
                if blockers.len() == 1
                    && state.actors[blockers[0]].is_player_ally
                    && !state.actors[blockers[0]].is_hostile_to(&state.actors[p_idx])
                    && p_fp.edge_distance(state.actors[blockers[0]].footprint) <= 1
                {
                    Some(blockers[0])
                } else {
                    None
                }
            } {
                delta_t = execute_ally_tile_swap(state, reg, p_idx, ally_idx, &mut events);
            } else {
                events.push(GameEvent::Info {
                    tick: now,
                    message: "Path blocked.".into(),
                });
            }
            if delta_t > 0 {
                // Bethesda-style Stealth XP: sneaking near an unaware/suspicious hostile (anti-cheese throttled)
                if state.actors[p_idx].stealth_active
                    && now >= state.actors[p_idx].last_stealth_xp_tick.saturating_add(60)
                {
                    let cur_fp = state.actors[p_idx].footprint;
                    let near_hostile = state.actors.iter().any(|a| {
                        !a.is_player
                            && a.is_alive()
                            && a.disposition == Disposition::Hostile
                            && a.alert_state != AlertState::Alerted
                            && a.footprint.edge_distance(cur_fp) <= 12
                    });
                    if near_hostile {
                        state.actors[p_idx].last_stealth_xp_tick = now;
                        award_player_skill_xp(
                            state,
                            reg,
                            SkillKind::Stealth,
                            reg.progression.xp_stealth_near_hostile_step,
                            now,
                            &mut events,
                        );
                    }
                }
                state.active_dialogue = None;
                state.update_frontier_region_name();
                let cur_fp = state.actors[p_idx].footprint;
                if let Some(portal) = state
                    .portals
                    .iter()
                    .find(|pt| cur_fp.overlaps(pt.footprint()))
                    .cloned()
                {
                    if portal.opens_overworld {
                        // Check if Oakhaven's Ironcrown bridge tollmen actively block the exit
                        let mut blocked_by_toll = false;
                        let mut tollkeeper_to_talk: Option<(u64, String, String)> = None;
                        if state.zone_id == ZoneId::Village {
                            let toll_resolved = reg
                                .village_gen
                                .bridge_toll_flag
                                .as_deref()
                                .is_some_and(|f| state.world_flags.contains(f));
                            if !toll_resolved {
                                let tk_role = reg.village_gen.bridge_tollkeeper_role.as_deref();
                                let gd_role = reg.village_gen.bridge_guard_role.as_deref();
                                for actor in &state.actors {
                                    if actor.is_player || !actor.is_alive() {
                                        continue;
                                    }
                                    let is_bridge_bandit = tk_role == Some(actor.role.as_str())
                                        || gd_role == Some(actor.role.as_str());
                                    if !is_bridge_bandit || actor.disposition == Disposition::Friendly {
                                        continue;
                                    }
                                    if can_enemy_see_player_with_props(
                                        &state.grid,
                                        &state.props,
                                        actor,
                                        &state.actors[p_idx],
                                        reg,
                                    ) {
                                        blocked_by_toll = true;
                                    }
                                }
                                if blocked_by_toll {
                                    if let Some(tk) = state.actors.iter().find(|a| {
                                        !a.is_player
                                            && a.is_alive()
                                            && tk_role == Some(a.role.as_str())
                                            && a.disposition == Disposition::Neutral
                                    }) {
                                        if let Some(ref did) = tk.dialogue_id {
                                            tollkeeper_to_talk = Some((
                                                tk.id,
                                                tk.name.clone(),
                                                did.clone(),
                                            ));
                                        }
                                    }
                                }
                            }
                        }

                        if blocked_by_toll {
                            // Halt player on the bridge approach rather than letting them slip out unseen
                            state.actors[p_idx].footprint.x = p_fp.x;
                            state.actors[p_idx].footprint.y = p_fp.y;
                            state.recompute_fov();
                            if let Some((npc_id, npc_name, dialogue_id)) = tollkeeper_to_talk {
                                if let Some(dlg) = state.get_dialogue_def(&dialogue_id, reg).cloned() {
                                    let entry_node = dlg
                                        .nodes
                                        .iter()
                                        .find(|n| {
                                            n.entry_condition.as_ref().is_none_or(|c| {
                                                state.eval_dialogue_condition(c, reg)
                                            })
                                        })
                                        .or_else(|| dlg.nodes.first());
                                    if let Some(node) = entry_node {
                                        state.active_dialogue = Some(ActiveDialogue {
                                            npc_id,
                                            prop_id: None,
                                            dialogue_id,
                                            node_id: node.id.clone(),
                                        });
                                        events.push(GameEvent::DialogueStarted {
                                            tick: now,
                                            npc_id,
                                            npc_name,
                                            node_id: node.id.clone(),
                                        });
                                    }
                                }
                            } else {
                                events.push(GameEvent::Info {
                                    tick: now,
                                    message: "Ironcrown tollmen block the bridge! Pay the toll, persuade them, sneak past, or fight.".into(),
                                });
                            }
                        } else {
                            // Open the Overworld Map cleanly and park player at safe return landing
                            let landing = state.default_spawn;
                            let landing_fp = Footprint::new(landing.0, landing.1, cur_fp.w, cur_fp.h);
                            if state.grid.can_place_footprint(landing_fp)
                                && state.is_footprint_free(landing_fp, Some(state.actors[p_idx].id))
                            {
                                state.actors[p_idx].footprint.x = landing.0;
                                state.actors[p_idx].footprint.y = landing.1;
                            } else {
                                state.actors[p_idx].footprint.x = p_fp.x;
                                state.actors[p_idx].footprint.y = p_fp.y;
                            }
                            if state.overworld_location_id.is_empty() {
                                if let Some(loc) = reg.overworld.location_for_zone(state.zone_id) {
                                    state.overworld_location_id = loc.id.clone();
                                    state.overworld_visited.insert(loc.id.clone());
                                }
                            }
                            state.overworld_active = true;
                            state.recompute_fov();
                            transitioned_zone = true;
                            events.push(GameEvent::OverworldOpened {
                                tick: now,
                                location_id: state.overworld_location_id.clone(),
                            });
                            events.push(GameEvent::Info {
                                tick: now,
                                message: format!("Stepped onto the frontier road from {}.", state.region.region_name),
                            });
                        }
                    } else if state
                        .transition_to_zone(portal.target_zone, portal.target_spawn, reg)
                        .is_ok()
                    {
                        transitioned_zone = true;
                        events.push(GameEvent::Info {
                            tick: now,
                            message: format!("Entered {}.", state.region.region_name),
                        });
                    }
                }
            }
            }
        }
        PlayerAction::Dive { dx, dy } => {
            delta_t = execute_player_dive(state, reg, p_idx, dx, dy, &mut events);
        }
        PlayerAction::Attack { target_id } => {
            if state.actors[p_idx].is_prone {
                is_standing_up = true;
                delta_t = execute_stand_up(state, reg, p_idx, &mut events);
            } else {
                delta_t = execute_player_attack(state, reg, p_idx, target_id, &mut events);
            }
        }
        PlayerAction::ToggleDoor { door_id } => {
            let p_fp = state.actors[p_idx].footprint;
            let resolved_id = door_id.or_else(|| state.grid.adjacent_door_id(p_fp));
            match resolved_id {
                Some(id) => {
                    let is_adjacent = state
                        .grid
                        .door_tiles(id)
                        .into_iter()
                        .any(|(tx, ty)| p_fp.edge_distance(Footprint::new(tx, ty, 1, 1)) <= 1);
                    if !is_adjacent {
                        events.push(GameEvent::Info {
                            tick: now,
                            message: "Move closer to the door.".into(),
                        });
                    } else if state.doors.get(&id).is_some_and(|d| d.broken) {
                        events.push(GameEvent::Info {
                            tick: now,
                            message: "Door is smashed beyond repair.".into(),
                        });
                    } else if is_door_locked(state, id)
                        && !try_unlock_with_key(state, id, now, &mut events)
                    {
                        emit_door_locked_info(state, id, now, &mut events);
                    } else {
                        let fps = state.living_footprints();
                        match state.grid.toggle_linked_door(id, &fps) {
                            Ok(open) => {
                                events.push(GameEvent::DoorToggled {
                                    tick: now,
                                    door_id: id,
                                    open,
                                });
                                delta_t =
                                    state.actors[p_idx].scale_ticks(BASE_DOOR_TICKS, 1.0, reg);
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
                }
                None => events.push(GameEvent::Info {
                    tick: now,
                    message: "No adjacent linked door to toggle.".into(),
                }),
            }
        }
        PlayerAction::PickLock { door_id } => {
            delta_t = execute_pick_lock(state, reg, p_idx, door_id, &mut events);
        }
        PlayerAction::SmashDoor { door_id } => {
            delta_t = execute_smash_door(state, reg, p_idx, door_id, &mut events);
        }
        PlayerAction::ShootProp { prop_id } => {
            delta_t = execute_shoot_prop(state, reg, p_idx, prop_id, &mut events);
        }
        PlayerAction::ToggleStealth => {
            let currently_on = state.actors[p_idx].stealth_active;
            if !currently_on {
                let p_fp = state.actors[p_idx].footprint;
                let spotted_in_plain_sight = state.actors.iter().any(|a| {
                    !a.is_player
                        && a.is_alive()
                        && a.disposition == Disposition::Hostile
                        && a.alert_state == AlertState::Alerted
                        && a.footprint.edge_distance(p_fp) <= a.vision_radius
                        && has_line_of_sight(&state.grid, a.footprint, p_fp)
                });
                if spotted_in_plain_sight {
                    events.push(GameEvent::Info {
                        tick: now,
                        message: "Cannot hide while spotted in plain sight!".into(),
                    });
                } else {
                    state.actors[p_idx].stealth_active = true;
                    events.push(GameEvent::StealthToggled {
                        tick: now,
                        active: true,
                    });
                }
            } else {
                state.actors[p_idx].stealth_active = false;
                events.push(GameEvent::StealthToggled {
                    tick: now,
                    active: false,
                });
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
                let is_priority = state.ground_items[pos].item.quest_tag.is_some()
                    || state.ground_items[pos].item.def_id() == reg.dungeon.goal_item_id;
                if is_priority
                    && !can_stack
                    && state.actors[p_idx].inventory.find_first_fit(w, h).is_none()
                {
                    let evicted = state.actors[p_idx].inventory.make_room_for_priority_item(
                        w,
                        h,
                        &reg.dungeon.goal_item_id,
                        reg,
                    );
                    for ev in evicted {
                        let ev_name = ev.display_name(reg);
                        let ev_id = ev.instance_id;
                        state.ground_items.push(GroundItem {
                            x: p_fp.x,
                            y: p_fp.y,
                            item: ev,
                        });
                        events.push(GameEvent::ItemDropped {
                            tick: now,
                            instance_id: ev_id,
                            item_name: ev_name.clone(),
                        });
                        events.push(GameEvent::Info {
                            tick: now,
                            message: format!("Dropped {ev_name} to make room for a key item."),
                        });
                    }
                }
                if can_stack || state.actors[p_idx].inventory.find_first_fit(w, h).is_some() {
                    let mut g = state.ground_items.remove(pos);
                    let owner_id = g.item.owner_id.take();
                    let stolen_base_val = g.item.base_value(reg);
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
                    if let Some(oid) = owner_id {
                        record_village_stolen_item(
                            state,
                            Some(instance_id),
                            stolen_base_val,
                            Some((g.x, g.y)),
                        );
                        check_theft_witnessed(
                            state,
                            reg,
                            p_idx,
                            Some(oid),
                            "stealing shop goods",
                            now,
                            &mut events,
                        );
                    }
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
            } else if state.actors[p_idx].inventory.get_item(instance_id).is_some()
                || state.actors[p_idx]
                    .equipment
                    .all_items()
                    .into_iter()
                    .any(|it| it.instance_id == instance_id)
            {
                events.push(GameEvent::Info {
                    tick: now,
                    message: "Item is already in your possession.".into(),
                });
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
            let mut skipped_owned = 0usize;
            let mut idx = 0usize;
            while idx < state.ground_items.len() {
                let g = &state.ground_items[idx];
                if Footprint::new(g.x, g.y, 1, 1).edge_distance(p_fp) <= 1 {
                    if g.item.owner_id.is_some() {
                        skipped_owned += 1;
                        idx += 1;
                        continue;
                    }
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
                    let is_priority = g.item.quest_tag.is_some()
                        || g.item.def_id() == reg.dungeon.goal_item_id;
                    if is_priority
                        && !can_stack
                        && state.actors[p_idx].inventory.find_first_fit(w, h).is_none()
                    {
                        let evicted = state.actors[p_idx].inventory.make_room_for_priority_item(
                            w,
                            h,
                            &reg.dungeon.goal_item_id,
                            reg,
                        );
                        for ev in evicted {
                            let ev_name = ev.display_name(reg);
                            let ev_id = ev.instance_id;
                            state.ground_items.push(GroundItem {
                                x: p_fp.x,
                                y: p_fp.y,
                                item: ev,
                            });
                            events.push(GameEvent::ItemDropped {
                                tick: now,
                                instance_id: ev_id,
                                item_name: ev_name.clone(),
                            });
                            events.push(GameEvent::Info {
                                tick: now,
                                message: format!("Dropped {ev_name} to make room for a key item."),
                            });
                        }
                    }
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
            } else if skipped_owned > 0 {
                events.push(GameEvent::Info {
                    tick: now,
                    message: "Nearby shop goods belong to the merchant — buy via trade or pick up an individual item to steal.".into(),
                });
            } else {
                events.push(GameEvent::Info {
                    tick: now,
                    message: "No loot within reach (or pack full).".into(),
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

            if let Some(mut item) = candidate {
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
                    let stolen_owner_id = if ground_pos.is_some() {
                        item.owner_id.take()
                    } else {
                        None
                    };
                    let stolen_base_val = if stolen_owner_id.is_some() {
                        item.base_value(reg)
                    } else {
                        0
                    };
                    let name = item.display_name(reg);
                    let equipped_def_id = item.def_id().to_string();
                    let base_equip = item.equip_ticks(reg);
                    let pref_slot = target_slot.map(|s| s.to_equip_slot());
                    let is_priority_ground = ground_pos.is_some()
                        && (item.quest_tag.is_some()
                            || item.def_id() == reg.dungeon.goal_item_id);
                    match state.actors[p_idx]
                        .equipment
                        .equip_item(item, pref_slot, reg)
                    {
                        Ok(displaced) => {
                            let placed_displaced = state.actors[p_idx]
                                .inventory
                                .auto_place_all_atomic(displaced.clone(), reg)
                                .is_ok();
                            if placed_displaced || is_priority_ground {
                                if !placed_displaced {
                                    for disp in displaced {
                                        let dname = disp.display_name(reg);
                                        let did = disp.instance_id;
                                        state.ground_items.push(GroundItem {
                                            x: p_fp.x,
                                            y: p_fp.y,
                                            item: disp,
                                        });
                                        events.push(GameEvent::ItemDropped {
                                            tick: now,
                                            instance_id: did,
                                            item_name: dname.clone(),
                                        });
                                        events.push(GameEvent::Info {
                                            tick: now,
                                            message: format!(
                                                "Dropped {dname} to equip key item."
                                            ),
                                        });
                                    }
                                }
                                if let Some(gpos) = ground_pos {
                                    let removed_g = state.ground_items.remove(gpos);
                                    if let Some(oid) = stolen_owner_id {
                                        record_village_stolen_item(
                                            state,
                                            Some(item_id),
                                            stolen_base_val,
                                            Some((removed_g.x, removed_g.y)),
                                        );
                                        check_theft_witnessed(
                                            state,
                                            reg,
                                            p_idx,
                                            Some(oid),
                                            "stealing shop goods",
                                            now,
                                            &mut events,
                                        );
                                    }
                                    notify_if_quest_item_acquired(
                                        state,
                                        reg,
                                        &equipped_def_id,
                                        now,
                                        &mut events,
                                    );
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
                let is_priority = state.ground_items[pos].item.quest_tag.is_some()
                    || state.ground_items[pos].item.def_id() == reg.dungeon.goal_item_id;
                let exact_fit = state.actors[p_idx]
                    .inventory
                    .can_place(to_x, to_y, w, h, None);
                if !exact_fit && is_priority {
                    let evicted = state.actors[p_idx].inventory.make_room_for_priority_item(
                        w,
                        h,
                        &reg.dungeon.goal_item_id,
                        reg,
                    );
                    for ev in evicted {
                        let ev_name = ev.display_name(reg);
                        let ev_id = ev.instance_id;
                        state.ground_items.push(GroundItem {
                            x: p_fp.x,
                            y: p_fp.y,
                            item: ev,
                        });
                        events.push(GameEvent::ItemDropped {
                            tick: now,
                            instance_id: ev_id,
                            item_name: ev_name.clone(),
                        });
                        events.push(GameEvent::Info {
                            tick: now,
                            message: format!("Dropped {ev_name} to make room for a key item."),
                        });
                    }
                }
                let can_fallback_auto =
                    is_priority && state.actors[p_idx].inventory.find_first_fit(w, h).is_some();
                if exact_fit || can_fallback_auto {
                    let mut g = state.ground_items.remove(pos);
                    let owner_id = g.item.owner_id.take();
                    let stolen_base_val = g.item.base_value(reg);
                    let picked_def_id = g.item.def_id().to_string();
                    let name = g.item.display_name(reg);
                    if exact_fit {
                        let _ = state.actors[p_idx]
                            .inventory
                            .place_item(g.item, to_x, to_y, reg);
                    } else {
                        let _ = state.actors[p_idx]
                            .inventory
                            .auto_place_or_stack_item(g.item, reg);
                    }
                    events.push(GameEvent::ItemPickedUp {
                        tick: now,
                        instance_id: item_id,
                        item_name: name,
                    });
                    if let Some(oid) = owner_id {
                        record_village_stolen_item(
                            state,
                            Some(item_id),
                            stolen_base_val,
                            Some((g.x, g.y)),
                        );
                        check_theft_witnessed(
                            state,
                            reg,
                            p_idx,
                            Some(oid),
                            "stealing shop goods",
                            now,
                            &mut events,
                        );
                    }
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
            } else if state.actors[p_idx].inventory.get_item(item_id).is_some()
                || state.actors[p_idx]
                    .equipment
                    .all_items()
                    .into_iter()
                    .any(|it| it.instance_id == item_id)
            {
                events.push(GameEvent::Info {
                    tick: now,
                    message: "Item is already in your possession.".into(),
                });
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
        PlayerAction::TalkTo { target_id } => {
            open_npc_dialogue(state, reg, p_idx, target_id, &mut events);
        }
        PlayerAction::InteractProp { prop_id } => {
            open_prop_dialogue(state, reg, p_idx, prop_id, &mut events);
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
        PlayerAction::BuyItem {
            merchant_id,
            item_id,
        } => {
            execute_buy_item(state, reg, p_idx, merchant_id, item_id, &mut events);
        }
        PlayerAction::SellItem {
            merchant_id,
            item_id,
        } => {
            execute_sell_item(state, reg, p_idx, merchant_id, item_id, &mut events);
        }
        PlayerAction::CloseOverworld => {
            state.overworld_active = false;
        }
        PlayerAction::TravelOverworld { destination_id } => {
            if !state.overworld_active {
                events.push(GameEvent::Error {
                    tick: now,
                    message: "Reach a travel exit (Oakhaven Bridge or Ironcrown Approach Road) to travel on the Overworld Map.".into(),
                });
            } else if let Some(dest) = reg.overworld.find_location(&destination_id).cloned() {
                let from_id = if state.overworld_location_id.is_empty() {
                    reg.overworld
                        .location_for_zone(state.zone_id)
                        .map(|l| l.id.clone())
                        .unwrap_or_default()
                } else {
                    state.overworld_location_id.clone()
                };
                if from_id == dest.id {
                    state.overworld_active = false;
                    events.push(GameEvent::Info {
                        tick: now,
                        message: format!("Returned to {}.", dest.name),
                    });
                } else if let Some(route) = reg.overworld.find_route(&from_id, &dest.id) {
                    let target_spawn = match dest.zone_id {
                        ZoneId::Village => state.known_village_return_spawn(),
                        ZoneId::Dungeon => (reg.dungeon.player_spawn[0], reg.dungeon.player_spawn[1]),
                        ZoneId::Shrine => (reg.shrine.player_spawn[0], reg.shrine.player_spawn[1]),
                    };
                    // Deterministic time advancement (zero RNG, zero random encounters)
                    state.world_tick = state.world_tick.saturating_add(route.travel_ticks);
                    state.last_action_ticks = route.travel_ticks;
                    match state.transition_to_zone(dest.zone_id, target_spawn, reg) {
                        Ok(()) => {
                            state.overworld_active = false;
                            state.overworld_location_id = dest.id.clone();
                            state.overworld_visited.insert(dest.id.clone());
                            state.overworld_travel_count =
                                state.overworld_travel_count.saturating_add(1);
                            for a in &mut state.actors {
                                a.next_act_tick = a.next_act_tick.max(state.world_tick);
                                a.last_status_tick = state.world_tick;
                            }
                            transitioned_zone = true;
                            events.push(GameEvent::OverworldTraveled {
                                tick: state.world_tick,
                                from_id,
                                to_id: dest.id.clone(),
                                travel_ticks: route.travel_ticks,
                                road_name: route.road_name.clone(),
                            });
                            events.push(GameEvent::Info {
                                tick: state.world_tick,
                                message: format!(
                                    "Arrived at {} via {} ({}).",
                                    dest.name, route.road_name, route.travel_hours_label
                                ),
                            });
                        }
                        Err(msg) => {
                            events.push(GameEvent::Error {
                                tick: now,
                                message: msg,
                            });
                        }
                    }
                } else {
                    events.push(GameEvent::Error {
                        tick: now,
                        message: format!("No road connects {} to {}.", from_id, dest.name),
                    });
                }
            } else {
                events.push(GameEvent::Error {
                    tick: now,
                    message: format!("Unknown overworld destination '{destination_id}'."),
                });
            }
        }
        PlayerAction::OpenSpell {
            spell_id,
            target_x,
            target_y,
            force_dx,
            force_dy,
        } => {
            delta_t = execute_open_spell(
                state,
                reg,
                p_idx,
                &spell_id,
                target_x,
                target_y,
                force_dx,
                force_dy,
                &mut events,
            );
        }
        PlayerAction::FeedSpell => {
            delta_t = execute_feed_spell(state, reg, p_idx, &mut events);
        }
        PlayerAction::ReleaseSpell => {
            delta_t = execute_release_spell(state, reg, p_idx, &mut events);
        }
        PlayerAction::CancelSpell => {
            delta_t = execute_cancel_spell(state, reg, p_idx, &mut events);
        }
        PlayerAction::SwapWithAlly { target_id } => {
            if state.actors[p_idx].is_prone {
                is_standing_up = true;
                delta_t = execute_stand_up(state, reg, p_idx, &mut events);
            } else if let Some(ally_idx) = state
                .actors
                .iter()
                .position(|a| a.id == target_id && a.is_alive() && a.is_player_ally)
            {
                delta_t = execute_ally_tile_swap(state, reg, p_idx, ally_idx, &mut events);
            } else {
                events.push(GameEvent::Info {
                    tick: now,
                    message: "No adjacent ally to swap tiles with.".into(),
                });
            }
        }
        PlayerAction::SetAllyOrder { order } => {
            if state.has_active_ally() {
                state.ally_order = order;
                events.push(GameEvent::AllyOrderChanged { tick: now, order });
                events.push(GameEvent::Info {
                    tick: now,
                    message: match order {
                        AllyOrder::Follow => "Ally order: FOLLOW (engaging hostiles and trailing you).".into(),
                        AllyOrder::Hold => "Ally order: HOLD (holding position in place).".into(),
                    },
                });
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
                delta_t = BASE_REST_TICKS;
                is_resting = true;
                record_actor_action(p, ActorActionKind::Wait, now, delta_t, None, None);
            }
        }
        PlayerAction::Wait => {
            is_waiting = true;
            let (dt, braced) = execute_player_wait(state, p_idx, &mut events);
            delta_t = dt;
            wait_was_guard = braced;
        }
    }

    let Some(p_idx) = state.player_idx() else {
        return events;
    };
    state.actors[p_idx].refresh_derived_stats(reg);

    if delta_t > 0 {
        state.turn += 1;
        let mut player_next = now + delta_t;
        state.actors[p_idx].next_act_tick = player_next;

        // Discrete-event chronological timeline loop (skip enemy AI ticks during a portal
        // transition step so newly entered zone actors start cleanly at arrival time).
        if transitioned_zone {
            for a in &mut state.actors {
                if !a.is_player {
                    a.next_act_tick = a.next_act_tick.max(player_next);
                    a.last_status_tick = player_next;
                }
            }
        }
        while !transitioned_zone {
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

            // Advance continuous status effects & tile hazards up to state.world_tick
            let act_is_player = state.actors[act_idx].is_player;
            let act_is_resting_party = is_resting && (act_is_player || state.actors[act_idx].is_player_ally);
            advance_actor_statuses(
                state,
                reg,
                act_idx,
                state.world_tick,
                act_is_resting_party,
                (wait_was_guard || is_standing_up) && act_is_player,
                &mut events,
            );
            advance_tile_hazards(state, reg, state.world_tick, &mut events);
            let Some(cur_p_idx) = state.player_idx() else {
                break;
            };
            if cur_p_idx != act_idx {
                advance_actor_statuses(
                    state,
                    reg,
                    cur_p_idx,
                    state.world_tick,
                    is_resting,
                    wait_was_guard || is_standing_up,
                    &mut events,
                );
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
                    let npc_delta = run_single_ai_step(
                        state,
                        reg,
                        act_idx,
                        cur_p_idx,
                        &mut player_next,
                        &mut events,
                    );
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
                            rest_interrupted = true;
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
            if is_resting {
                if let Some(cur_p_idx) = state.player_idx() {
                    let elapsed = state.last_action_ticks;
                    let p = &mut state.actors[cur_p_idx];
                    let prev_hp = p.hp;
                    let prev_stm = p.stamina;
                    let rest_cap = (p.max_hp * 3) / 4;
                    let hp_target = if p.hp < rest_cap { rest_cap } else { p.hp };
                    let bleed_cured = if !rest_interrupted {
                        let had = p.bleed_turns > 0;
                        p.bleed_turns = 0;
                        p.hp = hp_target;
                        p.stamina = p.max_stamina;
                        had
                    } else {
                        let frac_hp =
                            (((hp_target - p.hp) as u64) * elapsed) / BASE_REST_TICKS.max(1);
                        let frac_stm =
                            (((p.max_stamina - p.stamina).max(0) as u64) * elapsed)
                                / BASE_REST_TICKS.max(1);
                        p.hp = (p.hp + frac_hp as i32).min(hp_target);
                        p.stamina = (p.stamina + frac_stm as i32).min(p.max_stamina);
                        false
                    };
                    let hp_restored = (p.hp - prev_hp).max(0);
                    let stamina_restored = (p.stamina - prev_stm).max(0);
                    let cur_hp = p.hp;
                    let max_hp = p.max_hp;
                    events.push(GameEvent::Rested {
                        tick: state.world_tick,
                        hp_restored,
                        stamina_restored,
                        bleed_cured,
                        duration_ticks: elapsed,
                    });
                    // Apply matching rest recovery (75% max_hp cap, full stamina, bleed cure) to active allies.
                    for ally in &mut state.actors {
                        if !ally.is_alive() || !ally.is_player_ally {
                            continue;
                        }
                        let a_cap = (ally.max_hp * 3) / 4;
                        let a_hp_target = if ally.hp < a_cap { a_cap } else { ally.hp };
                        if !rest_interrupted {
                            ally.bleed_turns = 0;
                            ally.hp = a_hp_target;
                            ally.stamina = ally.max_stamina;
                        } else {
                            let frac_hp =
                                (((a_hp_target - ally.hp) as u64) * elapsed) / BASE_REST_TICKS.max(1);
                            let frac_stm = (((ally.max_stamina - ally.stamina).max(0) as u64) * elapsed)
                                / BASE_REST_TICKS.max(1);
                            ally.hp = (ally.hp + frac_hp as i32).min(a_hp_target);
                            ally.stamina = (ally.stamina + frac_stm as i32).min(ally.max_stamina);
                        }
                    }
                    if hp_restored == 0 && !rest_interrupted {
                        let msg = if cur_hp >= max_hp {
                            if stamina_restored > 0 && bleed_cured {
                                format!(
                                    "You rest for {elapsed}t (already at full HP {cur_hp}/{max_hp}; stamina restored and bleed cured)."
                                )
                            } else if stamina_restored > 0 {
                                format!(
                                    "You rest for {elapsed}t (already at full HP {cur_hp}/{max_hp}; stamina restored)."
                                )
                            } else if bleed_cured {
                                format!(
                                    "You rest for {elapsed}t (already at full HP {cur_hp}/{max_hp}; bleed cured)."
                                )
                            } else {
                                format!(
                                    "You rest for {elapsed}t (already at full HP {cur_hp}/{max_hp} and full stamina)."
                                )
                            }
                        } else if cur_hp >= rest_cap {
                            format!(
                                "You rest for {elapsed}t (0 HP restored: already at or above the 75% rest cap {rest_cap}/{max_hp} — use a tonic to heal higher)."
                            )
                        } else {
                            format!("You rest for {elapsed}t (0 HP restored).")
                        };
                        events.push(GameEvent::Info {
                            tick: state.world_tick,
                            message: msg,
                        });
                    }
                }
            }
            if is_waiting {
                if let Some(cur_p_idx) = state.player_idx() {
                    let p_id = state.actors[cur_p_idx].id;
                    let player_defended = events.iter().any(|ev| {
                        matches!(
                            ev,
                            GameEvent::AttackResolved {
                                defender_id,
                                outcome,
                                ..
                            } if *defender_id == p_id && (outcome.blocked || outcome.parried)
                        )
                    });
                    if !player_defended {
                        let p = &mut state.actors[cur_p_idx];
                        let stamina_restored = (p.max_stamina - p.stamina).min(10);
                        p.stamina += stamina_restored;
                        events.push(GameEvent::Info {
                            tick: state.world_tick,
                            message: if wait_was_guard {
                                format!("You hold your guard and recover {stamina_restored} stamina.")
                            } else {
                                format!("You wait and recover {stamina_restored} stamina.")
                            },
                        });
                    }
                }
            }
            advance_tile_hazards(state, reg, state.world_tick, &mut events);
            let mut ids: Vec<u64> = state
                .actors
                .iter()
                .filter(|a| a.is_alive())
                .map(|a| a.id)
                .collect();
            ids.sort();
            for aid in ids {
                if let Some(idx) = state.actors.iter().position(|a| a.id == aid) {
                    let is_p = state.actors[idx].is_player;
                    let is_party_rest = is_resting && (is_p || state.actors[idx].is_player_ally);
                    advance_actor_statuses(
                        state,
                        reg,
                        idx,
                        state.world_tick,
                        is_party_rest,
                        (wait_was_guard || is_standing_up) && is_p,
                        &mut events,
                    );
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
    pause_bleed: bool,
    pause_stamina_regen: bool,
    events: &mut Vec<GameEvent>,
) {
    while state.actors[idx].is_alive()
        && target_tick.saturating_sub(state.actors[idx].last_status_tick) >= 100
    {
        state.actors[idx].last_status_tick += 100;
        let tick = state.actors[idx].last_status_tick;

        if !pause_bleed && state.actors[idx].bleed_turns > 0 {
            state.actors[idx].bleed_turns -= 1;
            state.actors[idx].hp = (state.actors[idx].hp - 1).max(0);
            let fp = state.actors[idx].footprint;
            state.decals.insert((fp.x, fp.y), DecalKind::Blood);
            if !state.actors[idx].is_alive() {
                let bleed_src = state.actors[idx].bleed_source_id;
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
                        attacker_id: bleed_src,
                        weapon_name: None,
                    },
                    events,
                );
                break;
            }
        }

        if !pause_stamina_regen {
            let max_s = state.actors[idx].max_stamina;
            state.actors[idx].stamina = (state.actors[idx].stamina + 4).min(max_s);
        }
    }
}

fn find_yield_footprint(
    state: &GameState,
    p_id: u64,
    npc_id: u64,
    npc_fp: Footprint,
    player_dest: Footprint,
    dx: i32,
    dy: i32,
) -> Option<Footprint> {
    let is_valid = |cand: Footprint| -> bool {
        !cand.overlaps(player_dest)
            && state.grid.can_place_footprint(cand)
            && state
                .actors
                .iter()
                .all(|a| !a.is_alive() || a.id == p_id || a.id == npc_id || !a.footprint.overlaps(cand))
    };

    let mut dirs: Vec<(i32, i32)> = Vec::new();
    let mut push_dir = |ox: i32, oy: i32| {
        if (ox != 0 || oy != 0) && !dirs.contains(&(ox, oy)) {
            dirs.push((ox, oy));
        }
    };
    push_dir(-dy, dx);
    push_dir(dy, -dx);
    if dx != 0 && dy != 0 {
        push_dir(dx, 0);
        push_dir(0, dy);
    }
    push_dir(dx, dy);
    for (ox, oy) in [
        (1, 0), (-1, 0), (0, 1), (0, -1),
        (1, 1), (1, -1), (-1, 1), (-1, -1),
    ] {
        push_dir(ox, oy);
    }

    for dist in 1..=2 {
        for &(ox, oy) in &dirs {
            let cand = npc_fp.shifted(ox * dist, oy * dist);
            if is_valid(cand) {
                return Some(cand);
            }
        }
    }

    // Narrow corridor / doorway swap: slip behind the player's new footprint.
    let max_back = player_dest.w.max(player_dest.h) as i32 + 1;
    for dist in 1..=max_back {
        let back = npc_fp.shifted(-dx * dist, -dy * dist);
        if is_valid(back) {
            return Some(back);
        }
        for nudge in [-1, 1] {
            let nudged = back.shifted(-dy * nudge, dx * nudge);
            if is_valid(nudged) {
                return Some(nudged);
            }
        }
    }
    None
}

/// Executes an atomic tile swap between the player and an adjacent friendly recruited ally
/// at standard Move tick cost so a 2x2 ally can never deadlock a 2-tile doorway or corridor.
fn execute_ally_tile_swap(
    state: &mut GameState,
    reg: &ContentRegistry,
    p_idx: usize,
    ally_idx: usize,
    events: &mut Vec<GameEvent>,
) -> u64 {
    let now = state.world_tick;
    let p_id = state.actors[p_idx].id;
    let a_id = state.actors[ally_idx].id;
    let p_fp = state.actors[p_idx].footprint;
    let a_fp = state.actors[ally_idx].footprint;
    if p_fp.edge_distance(a_fp) > 1 {
        events.push(GameEvent::Info {
            tick: now,
            message: "Move adjacent to swap tiles with your ally.".into(),
        });
        return 0;
    }
    let p_dest = Footprint::new(a_fp.x, a_fp.y, p_fp.w, p_fp.h);
    let a_dest = Footprint::new(p_fp.x, p_fp.y, a_fp.w, a_fp.h);
    let others_clear = |cand: Footprint| {
        state.actors.iter().all(|a| {
            !a.is_alive() || a.id == p_id || a.id == a_id || !a.footprint.overlaps(cand)
        })
    };
    if !state.grid.can_place_footprint(p_dest)
        || !state.grid.can_place_footprint(a_dest)
        || !others_clear(p_dest)
        || !others_clear(a_dest)
    {
        events.push(GameEvent::Info {
            tick: now,
            message: "Cannot swap tiles here.".into(),
        });
        return 0;
    }

    let p_dx = (p_dest.x - p_fp.x).clamp(-1, 1);
    let p_dy = (p_dest.y - p_fp.y).clamp(-1, 1);
    let a_dx = (a_dest.x - a_fp.x).clamp(-1, 1);
    let a_dy = (a_dest.y - a_fp.y).clamp(-1, 1);

    let base_mv = state.actors[p_idx].move_ticks(p_dx, p_dy, false, reg);
    let delta_t = if state.actors[p_idx].stealth_active {
        ((base_mv as f32) * 1.20).round() as u64
    } else {
        base_mv
    };

    state.actors[p_idx].footprint = p_dest;
    if p_dx != 0 || p_dy != 0 {
        state.actors[p_idx].facing = (p_dx, p_dy);
    }
    record_actor_action(
        &mut state.actors[p_idx],
        ActorActionKind::Move,
        now,
        delta_t,
        Some((p_fp.x, p_fp.y)),
        None,
    );

    state.actors[ally_idx].footprint = a_dest;
    if a_dx != 0 || a_dy != 0 {
        state.actors[ally_idx].facing = (a_dx, a_dy);
    }
    state.actors[ally_idx].next_act_tick = state.actors[ally_idx].next_act_tick.max(now + delta_t);
    record_actor_action(
        &mut state.actors[ally_idx],
        ActorActionKind::Move,
        now,
        delta_t,
        Some((a_fp.x, a_fp.y)),
        None,
    );

    let (p_nr, p_nv) = move_noise_profile(&state.actors[p_idx], reg);
    emit_footstep_noise(state, p_dest, p_nr, p_nv, events);
    let (a_nr, a_nv) = move_noise_profile(&state.actors[ally_idx], reg);
    emit_footstep_noise(state, a_dest, a_nr, a_nv, events);

    events.push(GameEvent::ActorSwapped {
        tick: now,
        actor_a_id: p_id,
        actor_b_id: a_id,
        a_from: (p_fp.x, p_fp.y),
        a_to: (p_dest.x, p_dest.y),
        b_from: (a_fp.x, a_fp.y),
        b_to: (a_dest.x, a_dest.y),
        duration_ticks: delta_t,
    });
    delta_t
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

fn is_door_locked(state: &GameState, door_id: u32) -> bool {
    state
        .doors
        .get(&door_id)
        .is_some_and(|d| d.locked && !d.broken)
}

fn emit_door_locked_info(
    state: &GameState,
    door_id: u32,
    tick: u64,
    events: &mut Vec<GameEvent>,
) {
    if let Some(d) = state.doors.get(&door_id) {
        events.push(GameEvent::DoorLocked {
            tick,
            door_id,
            lock_dc: d.lock_dc,
            hp: d.hp,
            max_hp: d.max_hp,
        });
        events.push(GameEvent::Info {
            tick,
            message: "Locked.".into(),
        });
    }
}

fn try_unlock_with_key(
    state: &mut GameState,
    door_id: u32,
    tick: u64,
    events: &mut Vec<GameEvent>,
) -> bool {
    let key_tag = state
        .doors
        .get(&door_id)
        .filter(|d| d.locked && !d.broken)
        .and_then(|d| d.key_tag.clone());
    let Some(tag) = key_tag else {
        return false;
    };
    if !state.player_has_quest_tag(&tag) {
        return false;
    }
    let label = if let Some(d) = state.doors.get_mut(&door_id) {
        d.locked = false;
        d.label.clone()
    } else {
        return false;
    };
    events.push(GameEvent::Info {
        tick,
        message: format!("Unlocked {label} with a key."),
    });
    true
}

fn isqrt_u32(n: u32) -> u32 {
    if n == 0 {
        return 0;
    }
    let mut x = n;
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

/// Perception-scaled threshold of received volume required to turn an unaware listener.
pub fn noise_turn_threshold(listener: &Actor) -> u32 {
    (42 - (listener.perception_skill as i32 - 40) / 2).clamp(18, 60) as u32
}

/// Deterministic `(radius_tiles, source_volume)` for an actor's next step.
/// Both stealth skill and armour noise shape volume and reach; casual heavy-armour walking
/// is meaningfully louder than light/stealth attire while staying well below blast-level noise.
pub fn move_noise_profile(actor: &Actor, reg: &ContentRegistry) -> (u32, u32) {
    let nr = actor.equipment.noise_rating(reg).max(0);
    let stl = actor.skill_value(SkillKind::Stealth, reg) as i32;
    if actor.stealth_active {
        let vol = (18 + (nr * 2) / 3 - stl / 5).clamp(4, 45) as u32;
        let radius = (1 + nr / 15).clamp(1, 4) as u32;
        (radius, vol)
    } else {
        let vol = (24 + (nr * 3) / 4 - stl / 8).clamp(10, 55) as u32;
        let radius = (2 + nr / 14).clamp(2, 5) as u32;
        (radius, vol)
    }
}

/// Compact circular hearing aura around an actor driven strictly by perception_skill.
pub fn actor_hearing_radius(actor: &Actor) -> u32 {
    (2 + (actor.perception_skill as i32 - 40) / 8).clamp(1, 5) as u32
}

/// Exact deterministic circular LOS-attenuated tiles affected by a sound emitted from `origin_fp`.
pub fn compute_noise_tiles(
    grid: &TileGrid,
    origin_fp: Footprint,
    radius: u32,
) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    if radius == 0 {
        return out;
    }
    let r = radius as i32;
    let x0 = (origin_fp.x - r).max(0);
    let x1 = (origin_fp.x + origin_fp.w as i32 - 1 + r).min(grid.width as i32 - 1);
    let y0 = (origin_fp.y - r).max(0);
    let y1 = (origin_fp.y + origin_fp.h as i32 - 1 + r).min(grid.height as i32 - 1);
    for y in y0..=y1 {
        for x in x0..=x1 {
            if grid.get(x, y).is_none_or(|t| t.blocks_sight()) {
                continue;
            }
            let tfp = Footprint::new(x, y, 1, 1);
            let eff_r = if has_line_of_sight(grid, origin_fp, tfp) {
                radius
            } else {
                radius / 2
            };
            if eff_r > 0 && origin_fp.edge_distance_sq(tfp) <= eff_r * eff_r {
                out.push((x, y));
            }
        }
    }
    out
}

/// Emits a loud circular sound wave (default volume 100) from `origin_fp`.
pub fn emit_noise(
    state: &mut GameState,
    origin_fp: Footprint,
    radius: u32,
    events: &mut Vec<GameEvent>,
) {
    emit_noise_with_volume(state, origin_fp, radius, 100, events);
}

/// Emits a circular distraction sound wave (`is_distraction: true`) from `origin_fp`.
/// Can redirect `Suspicious` actors in addition to alerting `Unaware` ones.
pub fn emit_distraction_noise(
    state: &mut GameState,
    origin_fp: Footprint,
    radius: u32,
    volume: u32,
    events: &mut Vec<GameEvent>,
) {
    emit_noise_inner(state, origin_fp, radius, volume, NoiseKind::Distraction, events);
}

/// Emits a circular sound wave with explicit `volume` (0..=100). Attenuates volume by
/// distance and walls; faint rustles accumulate `noise_awareness` without turning the enemy,
/// while loud noises (or accumulated rustles meeting the listener's threshold) turn them.
pub fn emit_noise_with_volume(
    state: &mut GameState,
    origin_fp: Footprint,
    radius: u32,
    volume: u32,
    events: &mut Vec<GameEvent>,
) {
    emit_noise_inner(state, origin_fp, radius, volume, NoiseKind::Disturbance, events);
}

fn emit_footstep_noise(
    state: &mut GameState,
    origin_fp: Footprint,
    radius: u32,
    volume: u32,
    events: &mut Vec<GameEvent>,
) {
    emit_noise_inner(state, origin_fp, radius, volume, NoiseKind::Footstep, events);
}

/// Aggregates a merchant's single-authority catalog:
/// non-displayed `shop_stock` + all world `ground_items` owned by `merchant_id`.
/// Returns `(item, is_physical_ground_item)` in deterministic order.
pub fn merchant_catalog_items<'a>(
    state: &'a GameState,
    merchant_id: u64,
) -> Vec<(&'a ItemInstance, bool)> {
    let mut out = Vec::new();
    if let Some(m) = state
        .actors
        .iter()
        .find(|a| a.id == merchant_id && a.is_alive() && a.is_merchant && !a.service_revoked)
    {
        if m.disposition == Disposition::Hostile {
            return out;
        }
        let mut stock: Vec<&ItemInstance> = m.shop_stock.iter().collect();
        stock.sort_by_key(|i| i.instance_id);
        for it in stock {
            out.push((it, false));
        }
        let mut physical: Vec<&ItemInstance> = state
            .ground_items
            .iter()
            .filter(|g| g.item.owner_id == Some(merchant_id))
            .map(|g| &g.item)
            .collect();
        physical.sort_by_key(|i| i.instance_id);
        for it in physical {
            out.push((it, true));
        }
    }
    out
}

/// Awards Bethesda-style use-based XP to the player's skill and emits `SkillIncreased` / `LevelUp` events.
fn award_player_skill_xp(
    state: &mut GameState,
    reg: &ContentRegistry,
    skill: SkillKind,
    amount: u32,
    tick: u64,
    events: &mut Vec<GameEvent>,
) {
    let Some(p_idx) = state.player_idx() else {
        return;
    };
    let (skill_ups, level_ups) = state.actors[p_idx].award_skill_xp(skill, amount, reg);
    for new_lvl in skill_ups {
        events.push(GameEvent::SkillIncreased {
            tick,
            skill,
            new_level: new_lvl,
        });
        events.push(GameEvent::Info {
            tick,
            message: format!("{} increased to {}!", skill.label(), new_lvl),
        });
    }
    for new_char_lvl in level_ups {
        let max_hp = state.actors[p_idx].max_hp;
        let max_stm = state.actors[p_idx].max_stamina;
        events.push(GameEvent::LevelUp {
            tick,
            new_level: new_char_lvl,
            max_hp,
            max_stamina: max_stm,
        });
        events.push(GameEvent::Info {
            tick,
            message: format!(
                "Level Up! Reached Level {} (Max HP {}, Max Stamina {}).",
                new_char_lvl, max_hp, max_stm
            ),
        });
    }
}

/// Checks if any visual witness (the owner or a property-watching guard) spots the player
/// committing theft or picking an owned lock. Hearing alone never catches theft.
fn record_village_stolen_item(
    state: &mut GameState,
    item_id: Option<u64>,
    base_value: u32,
    origin: Option<(i32, i32)>,
) {
    if state.zone_id != ZoneId::Village {
        return;
    }
    if let Some(iid) = item_id {
        if !state.village_stolen_item_ids.contains(&iid) {
            state.village_stolen_item_ids.push(iid);
        }
        if let Some(pos) = origin {
            state.village_stolen_item_origins.entry(iid).or_insert(pos);
        }
    }
    let add_fine = base_value.saturating_mul(2).max(25);
    state.village_bounty_gold = state.village_bounty_gold.saturating_add(add_fine);
}

fn check_theft_witnessed(
    state: &mut GameState,
    reg: &ContentRegistry,
    p_idx: usize,
    owner_id: Option<u64>,
    reason: &str,
    now: u64,
    events: &mut Vec<GameEvent>,
) -> bool {
    let p_snap = state.actors[p_idx].clone();
    let grid_ref = &state.grid;
    let props_ref = &state.props;

    let witness = state
        .actors
        .iter()
        .find(|w| {
            !w.is_player
                && w.is_alive()
                && w.disposition != Disposition::Pacified
                && (w.watches_property || Some(w.id) == owner_id)
                && has_strict_line_of_sight(grid_ref, w.footprint, p_snap.footprint)
                && can_enemy_see_player_with_props(grid_ref, props_ref, w, &p_snap, reg)
        })
        .map(|w| (w.id, w.name.clone(), w.role.clone()));

    let Some((witness_id, witness_name, witness_role)) = witness else {
        return false;
    };

    state.world_flags.insert("village_theft_caught".to_string());
    state.world_flags.insert("village_theft_crime".to_string());
    state.world_flags.insert("village_crime_active".to_string());
    state.village_bounty_gold = state.village_bounty_gold.max(25);
    state.actors[p_idx].stealth_active = false;
    state.telemetry.times_spotted += 1;

    let can_confront = !state.world_flags.contains("village_crime_unforgivable");
    for a in &mut state.actors {
        if a.is_alive()
            && !a.is_player
            && (a.watches_property || a.is_merchant || Some(a.id) == owner_id)
        {
            a.disposition = Disposition::Hostile;
            a.alert_state = AlertState::Alerted;
            a.suspicious_target = None;
            a.suspicious_wait_until_tick = 0;
            if a.role == "npc_watchman" && witness_role == "npc_watchman" && can_confront {
                a.challenged_player = true;
                a.challenge_until_tick = now + CHALLENGE_GRACE_TICKS;
            } else {
                a.challenge_until_tick = 0;
            }
            if a.is_merchant {
                a.service_revoked = true;
            }
        }
    }

    if state.active_dialogue.as_ref().is_some_and(|d| {
        state
            .actors
            .iter()
            .find(|a| a.id == d.npc_id)
            .is_some_and(|a| a.disposition == Disposition::Hostile)
    }) {
        state.active_dialogue = None;
    }

    events.push(GameEvent::TheftCaught {
        tick: now,
        witness_id,
        witness_name: witness_name.clone(),
        reason: reason.to_string(),
    });
    let msg = if witness_role == "npc_watchman" && can_confront {
        format!(
            "{witness_name} catches you {reason}! Talk to {witness_name} [T] to pay the fine, return goods, or bluff — or fight/flee!"
        )
    } else {
        format!(
            "{witness_name} catches you {reason}! Shop service is revoked and the watch attacks! (Speak to Watchman Bram [T] to settle the charge.)"
        )
    };
    events.push(GameEvent::Info {
        tick: now,
        message: msg,
    });
    true
}

fn execute_buy_item(
    state: &mut GameState,
    reg: &ContentRegistry,
    p_idx: usize,
    merchant_id: u64,
    item_id: u64,
    events: &mut Vec<GameEvent>,
) {
    let now = state.world_tick;
    let Some(m_idx) = state
        .actors
        .iter()
        .position(|a| a.id == merchant_id && a.is_alive())
    else {
        events.push(GameEvent::Info {
            tick: now,
            message: "Merchant is not available.".into(),
        });
        return;
    };
    if !state.actors[m_idx].is_merchant {
        events.push(GameEvent::Info {
            tick: now,
            message: format!("{} is not a merchant.", state.actors[m_idx].name),
        });
        return;
    }
    if state.actors[m_idx].service_revoked
        || state.actors[m_idx].disposition == Disposition::Hostile
    {
        events.push(GameEvent::Info {
            tick: now,
            message: format!("{} refuses to trade with you.", state.actors[m_idx].name),
        });
        return;
    }
    let p_fp = state.actors[p_idx].footprint;
    let m_fp = state.actors[m_idx].footprint;
    if p_fp.edge_distance(m_fp) > 4 {
        events.push(GameEvent::Info {
            tick: now,
            message: format!("Move closer to {} to trade.", state.actors[m_idx].name),
        });
        return;
    }

    let stock_pos = state.actors[m_idx]
        .shop_stock
        .iter()
        .position(|i| i.instance_id == item_id);
    let ground_pos = if stock_pos.is_none() {
        state
            .ground_items
            .iter()
            .position(|g| g.item.instance_id == item_id && g.item.owner_id == Some(merchant_id))
    } else {
        None
    };

    let item_preview = match (stock_pos, ground_pos) {
        (Some(sp), _) => state.actors[m_idx].shop_stock[sp].clone(),
        (None, Some(gp)) => state.ground_items[gp].item.clone(),
        (None, None) => {
            events.push(GameEvent::Info {
                tick: now,
                message: "That item is no longer for sale.".into(),
            });
            return;
        }
    };

    let persuasion = state.actors[p_idx].skill_value(SkillKind::Persuasion, reg);
    let base_val = item_preview.base_value(reg);
    let price = compute_buy_price(base_val, persuasion);
    if state.actors[p_idx].gold < price {
        events.push(GameEvent::Info {
            tick: now,
            message: format!(
                "Not enough gold for {} (need {price}g, have {}g).",
                item_preview.display_name(reg),
                state.actors[p_idx].gold
            ),
        });
        return;
    }

    // Verify backpack capacity before mutating gold or stock
    let mut trial_inv = state.actors[p_idx].inventory.clone();
    let mut item_for_trial = item_preview.clone();
    item_for_trial.owner_id = None;
    if trial_inv.auto_place_or_stack_item(item_for_trial, reg).is_err() {
        events.push(GameEvent::Error {
            tick: now,
            message: "Backpack grid is full.".into(),
        });
        return;
    }

    // Commit single-authority transfer atomically
    let mut item = if let Some(sp) = stock_pos {
        state.actors[m_idx].shop_stock.remove(sp)
    } else {
        state.ground_items.remove(ground_pos.unwrap()).item
    };
    item.owner_id = None;
    let item_name = item.display_name(reg);
    state.actors[p_idx].gold -= price;
    state.actors[m_idx].gold = state.actors[m_idx].gold.saturating_add(price);
    let gold_remaining = state.actors[p_idx].gold;
    let _ = state.actors[p_idx]
        .inventory
        .auto_place_or_stack_item(item, reg);

    events.push(GameEvent::ItemBought {
        tick: now,
        merchant_id,
        item_id,
        item_name: item_name.clone(),
        price,
        gold_remaining,
    });
    events.push(GameEvent::Info {
        tick: now,
        message: format!("Bought {item_name} for {price}g ({gold_remaining}g left)."),
    });
    if state.actors[p_idx].trade_xp_items.insert(item_id) {
        award_player_skill_xp(
            state,
            reg,
            SkillKind::Persuasion,
            reg.progression.xp_persuasion_trade,
            now,
            events,
        );
    }
}

fn execute_sell_item(
    state: &mut GameState,
    reg: &ContentRegistry,
    p_idx: usize,
    merchant_id: u64,
    item_id: u64,
    events: &mut Vec<GameEvent>,
) {
    let now = state.world_tick;
    let Some(m_idx) = state
        .actors
        .iter()
        .position(|a| a.id == merchant_id && a.is_alive())
    else {
        events.push(GameEvent::Info {
            tick: now,
            message: "Merchant is not available.".into(),
        });
        return;
    };
    if !state.actors[m_idx].is_merchant {
        events.push(GameEvent::Info {
            tick: now,
            message: format!("{} is not a merchant.", state.actors[m_idx].name),
        });
        return;
    }
    if state.actors[m_idx].service_revoked
        || state.actors[m_idx].disposition == Disposition::Hostile
    {
        events.push(GameEvent::Info {
            tick: now,
            message: format!("{} refuses to trade with you.", state.actors[m_idx].name),
        });
        return;
    }
    let p_fp = state.actors[p_idx].footprint;
    let m_fp = state.actors[m_idx].footprint;
    if p_fp.edge_distance(m_fp) > 4 {
        events.push(GameEvent::Info {
            tick: now,
            message: format!("Move closer to {} to trade.", state.actors[m_idx].name),
        });
        return;
    }

    let Some(placed) = state.actors[p_idx].inventory.get_item(item_id).cloned() else {
        events.push(GameEvent::Info {
            tick: now,
            message: "Item not found in backpack (unequip items before selling).".into(),
        });
        return;
    };
    let base_val = placed.item.base_value(reg);
    if base_val == 0 || placed.item.quest_tag.is_some() {
        events.push(GameEvent::Info {
            tick: now,
            message: "The merchant will not buy that item.".into(),
        });
        return;
    }

    let persuasion = state.actors[p_idx].skill_value(SkillKind::Persuasion, reg);
    let price = compute_sell_price(base_val, persuasion);
    let Some(mut item) = state.actors[p_idx].inventory.remove_item(item_id) else {
        return;
    };
    let item_name = item.display_name(reg);
    item.owner_id = Some(merchant_id);
    state.actors[m_idx].shop_stock.push(item);
    state.actors[p_idx].gold = state.actors[p_idx].gold.saturating_add(price);
    let gold_remaining = state.actors[p_idx].gold;

    events.push(GameEvent::ItemSold {
        tick: now,
        merchant_id,
        item_id,
        item_name: item_name.clone(),
        price,
        gold_remaining,
    });
    if state.actors[p_idx].trade_xp_items.insert(item_id) {
        award_player_skill_xp(
            state,
            reg,
            SkillKind::Persuasion,
            reg.progression.xp_persuasion_trade,
            now,
            events,
        );
    }
    events.push(GameEvent::Info {
        tick: now,
        message: format!("Sold {item_name} for {price}g ({gold_remaining}g total)."),
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NoiseKind {
    Footstep,
    Disturbance,
    Distraction,
}

fn emit_noise_inner(
    state: &mut GameState,
    origin_fp: Footprint,
    radius: u32,
    volume: u32,
    kind: NoiseKind,
    events: &mut Vec<GameEvent>,
) {
    if !matches!(state.zone_id, ZoneId::Dungeon | ZoneId::Village) || radius == 0 || volume == 0 {
        return;
    }
    let is_distraction = kind == NoiseKind::Distraction;
    let grid = state.grid.clone();
    let tiles = compute_noise_tiles(&grid, origin_fp, radius);
    let (ox, oy) = origin_fp.center_f32();
    let mut heard_by = Vec::new();
    let mut reactions = Vec::new();
    let zone_id = state.zone_id;
    let village_crime_active = state.world_flags.contains("village_crime_active");
    for a in &mut state.actors {
        // Friendly/neutral village property-watchers ignore normal ambient footsteps (e.g. a lawful
        // customer walking around in heavy plate) unless a village crime is active, while still
        // reacting to disturbances (door smashing, lockpicking, combat) and distractions.
        let village_watch_listens = zone_id == ZoneId::Village
            && a.watches_property
            && a.disposition != Disposition::Pacified
            && (kind != NoiseKind::Footstep || village_crime_active);
        let neutral_guard_listens = a.disposition == Disposition::Neutral
            && a.ai_archetype != AiArchetype::FriendlyNpc
            && kind != NoiseKind::Footstep;
        let can_hear =
            a.disposition == Disposition::Hostile || village_watch_listens || neutral_guard_listens;
        if a.is_player || !a.is_alive() || !can_hear {
            continue;
        }
        if a.alert_state == AlertState::Alerted
            || (a.alert_state == AlertState::Suspicious && !is_distraction && volume < 60)
        {
            continue;
        }
        let has_los = has_line_of_sight(&grid, a.footprint, origin_fp);
        let eff_sound_r = if has_los { radius } else { radius / 2 };
        if eff_sound_r == 0 {
            continue;
        }
        let hearing_r = actor_hearing_radius(a);
        let eff_hearing_r = if has_los { hearing_r } else { hearing_r / 2 };
        let max_reach = eff_sound_r + eff_hearing_r;
        let dist_sq = a.footprint.edge_distance_sq(origin_fp);
        if dist_sq <= max_reach * max_reach {
            let dist = isqrt_u32(dist_sq).min(max_reach);
            let falloff_pct = 100 - (65 * dist / max_reach.max(1));
            let wall_pct = if has_los { 100 } else { 45 };
            let received = ((volume as u64 * falloff_pct as u64 * wall_pct as u64) / 10_000) as u32;
            if received == 0 {
                continue;
            }
            let threshold = noise_turn_threshold(a);
            let was_suspicious = a.alert_state == AlertState::Suspicious;
            let new_awareness = a.noise_awareness.saturating_add(received).min(100);
            a.noise_awareness = new_awareness;
            a.last_noise_heard_tick = state.world_tick;
            let should_turn = if was_suspicious {
                (is_distraction || volume >= 60) && received >= threshold
            } else {
                received >= threshold || new_awareness >= threshold
            };
            if should_turn {
                a.alert_state = AlertState::Suspicious;
                a.suspicious_target = Some((origin_fp.x, origin_fp.y));
                a.suspicious_wait_until_tick = 0;
                let (acx, acy) = a.footprint.center_f32();
                let fdx = (ox - acx).round() as i32;
                let fdy = (oy - acy).round() as i32;
                if fdx != 0 || fdy != 0 {
                    a.facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
                }
                heard_by.push(a.id);
                reactions.push(NoiseReaction {
                    actor_id: a.id,
                    received_volume: received,
                    turned: true,
                });
            } else {
                reactions.push(NoiseReaction {
                    actor_id: a.id,
                    received_volume: received,
                    turned: false,
                });
            }
        }
    }
    events.push(GameEvent::NoiseEmitted {
        tick: state.world_tick,
        origin_x: ox,
        origin_y: oy,
        radius,
        volume,
        tiles,
        heard_by,
        reactions,
        is_distraction,
    });
}

fn execute_shoot_prop(
    state: &mut GameState,
    reg: &ContentRegistry,
    p_idx: usize,
    prop_id: u32,
    events: &mut Vec<GameEvent>,
) -> u64 {
    let now = state.world_tick;
    let Some(prop_idx) = state.props.iter().position(|pr| pr.id == prop_id) else {
        events.push(GameEvent::Info {
            tick: now,
            message: "No such target to distract.".into(),
        });
        return 0;
    };
    if !state.props[prop_idx].distractible {
        events.push(GameEvent::Info {
            tick: now,
            message: "That cannot be used as a distraction.".into(),
        });
        return 0;
    }

    let Some(weapon) = state.actors[p_idx]
        .equipment
        .main_weapon_def(reg)
        .filter(|w| w.is_ranged)
        .cloned()
    else {
        events.push(GameEvent::Info {
            tick: now,
            message: "Equip a bow or ranged weapon to distract that.".into(),
        });
        return 0;
    };

    let p_fp = state.actors[p_idx].footprint;
    let prop_x = state.props[prop_idx].x;
    let prop_y = state.props[prop_idx].y;
    let prop_fp = Footprint::new(prop_x, prop_y, 1, 1);

    let dist = p_fp.edge_distance(prop_fp);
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
    if !has_line_of_sight(&state.grid, p_fp, prop_fp) {
        events.push(GameEvent::Info {
            tick: now,
            message: "No clear line of sight to target.".into(),
        });
        return 0;
    }

    let stance = state.actors[p_idx].stance_def(reg).cloned();
    let cqc_extra_stam = if weapon.is_ranged
        && is_ranged_cqc_pressured(&state.actors[p_idx], &state.actors, now, reg)
    {
        reg.combat.ranged_cqc_stamina_extra
    } else {
        0
    };
    let stam_cost = ((weapon.stamina_cost as f32)
        * stance.as_ref().map(|s| s.stamina_mult).unwrap_or(1.0)
        + state.actors[p_idx].equipment.stamina_penalty_with_skill(
            state.actors[p_idx].skill_value(SkillKind::BlockArmour, reg),
            reg,
        ) as f32)
        .round() as i32
        + cqc_extra_stam;
    if state.actors[p_idx].stamina < stam_cost {
        events.push(GameEvent::Info {
            tick: now,
            message: "Too exhausted! Wait to catch your breath.".into(),
        });
        return 0;
    }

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
        let _ = state.actors[p_idx].consume_one_ammo(ammo_type, reg);
    }

    state.actors[p_idx].stamina -= stam_cost;

    let (pcx, pcy) = p_fp.center_f32();
    let (tx, ty) = prop_fp.center_f32();
    let fdx = (tx - pcx).round() as i32;
    let fdy = (ty - pcy).round() as i32;
    if fdx != 0 || fdy != 0 {
        state.actors[p_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
    }

    // Do NOT break stealth_active: only the impact at the prop makes noise.
    let prop = &mut state.props[prop_idx];
    prop.hit_count += 1;
    let tile_model_id = prop.tile_model_id.clone();
    let label = prop
        .distraction_label
        .clone()
        .unwrap_or_else(|| tile_model_id.replace('_', " "));
    let noise_radius = prop.distraction_noise_radius;
    let volume = prop.distraction_volume;
    let newly_extinguished = if prop.extinguishable && !prop.extinguished {
        prop.extinguished = true;
        prop.light_radius = 0.0;
        true
    } else {
        false
    };
    let (eff_noise_radius, eff_volume) = if newly_extinguished {
        (
            reg.progression.brazier_extinguish_noise_radius,
            reg.progression.brazier_extinguish_noise_volume,
        )
    } else {
        (noise_radius, volume)
    };

    events.push(GameEvent::Info {
        tick: now,
        message: if newly_extinguished {
            format!("Your arrow extinguishes the {label}!")
        } else {
            format!("Your arrow strikes the {label}, creating a distraction!")
        },
    });
    events.push(GameEvent::PropHit {
        tick: now,
        prop_id,
        x: prop_x,
        y: prop_y,
        tile_model_id,
        label,
        extinguished: newly_extinguished,
        noise_radius: eff_noise_radius,
        volume: eff_volume,
    });

    if newly_extinguished {
        let near_hostile = state.actors.iter().any(|a| {
            !a.is_player
                && a.is_alive()
                && a.disposition == Disposition::Hostile
                && a.footprint.edge_distance(prop_fp) <= 14
        });
        if near_hostile {
            award_player_skill_xp(
                state,
                reg,
                SkillKind::Stealth,
                reg.progression.xp_stealth_extinguish_near_hostile,
                now,
                events,
            );
        }
    }

    emit_distraction_noise(state, prop_fp, eff_noise_radius, eff_volume, events);

    // Snap-shooting a stationary distraction prop doesn't require full combat draw tension
    let shot_ticks = state.actors[p_idx].scale_ticks(weapon.attack_ticks.min(115), 1.0, reg);
    record_actor_action(
        &mut state.actors[p_idx],
        ActorActionKind::Attack,
        now,
        shot_ticks,
        None,
        Some((tx, ty)),
    );
    shot_ticks
}

fn execute_pick_lock(
    state: &mut GameState,
    reg: &ContentRegistry,
    p_idx: usize,
    door_id: Option<u32>,
    events: &mut Vec<GameEvent>,
) -> u64 {
    let now = state.world_tick;
    let p_fp = state.actors[p_idx].footprint;
    let resolved_id = door_id.or_else(|| state.grid.adjacent_door_id(p_fp));
    let Some(id) = resolved_id else {
        events.push(GameEvent::Info {
            tick: now,
            message: "No adjacent locked door to pick.".into(),
        });
        return 0;
    };
    let coords = state.grid.door_tiles(id);
    if coords.is_empty()
        || !coords
            .iter()
            .any(|&(tx, ty)| Footprint::new(tx, ty, 1, 1).edge_distance(p_fp) <= 1)
    {
        events.push(GameEvent::Info {
            tick: now,
            message: "Move closer to pick that lock.".into(),
        });
        return 0;
    }
    let Some((locked, broken, lock_dc, label, door_owner)) = state
        .doors
        .get(&id)
        .map(|d| (d.locked, d.broken, d.lock_dc, d.label.clone(), d.owner_id))
    else {
        events.push(GameEvent::Info {
            tick: now,
            message: "That door has no lock.".into(),
        });
        return 0;
    };
    if broken || !locked {
        events.push(GameEvent::Info {
            tick: now,
            message: format!("{label} is already unlocked."),
        });
        return 0;
    }
    if state.is_player_spotted() {
        events.push(GameEvent::Info {
            tick: now,
            message: "Cannot pick locks while spotted in active combat!".into(),
        });
        return 0;
    }
    let in_shadow = state.is_player_in_shadow();
    let eff = state.actors[p_idx].effective_stealth(in_shadow, reg);
    if eff < lock_dc as i32 {
        events.push(GameEvent::Info {
            tick: now,
            message: format!(
                "Lock too complex (Need Stealth {lock_dc}, effective {eff}). Smash [B] or find a key."
            ),
        });
        return 0;
    }
    if let Some(d) = state.doors.get_mut(&id) {
        d.locked = false;
    }
    state.telemetry.locks_picked += 1;
    events.push(GameEvent::DoorLockPicked {
        tick: now,
        door_id: id,
    });
    award_player_skill_xp(
        state,
        reg,
        SkillKind::Stealth,
        reg.progression.xp_stealth_lockpick,
        now,
        events,
    );
    let fps = state.living_footprints();
    if let Ok(open) = state.grid.toggle_linked_door(id, &fps) {
        events.push(GameEvent::DoorToggled {
            tick: now,
            door_id: id,
            open,
        });
    }
    events.push(GameEvent::Info {
        tick: now,
        message: format!("Quietly picked {label} (Stealth {eff}/{lock_dc})."),
    });
    let door_pos = coords[0];
    emit_noise_with_volume(state, Footprint::new(door_pos.0, door_pos.1, 1, 1), 3, 40, events);
    if let Some(oid) = door_owner {
        record_village_stolen_item(state, None, 15, None);
        check_theft_witnessed(
            state,
            reg,
            p_idx,
            Some(oid),
            "picking the shop's locked backroom door",
            now,
            events,
        );
    }
    let dt = state.actors[p_idx].scale_ticks(BASE_DOOR_TICKS, 1.0, reg);
    record_actor_action(
        &mut state.actors[p_idx],
        ActorActionKind::Interact,
        now,
        dt,
        None,
        None,
    );
    dt
}

fn execute_smash_door(
    state: &mut GameState,
    reg: &ContentRegistry,
    p_idx: usize,
    door_id: Option<u32>,
    events: &mut Vec<GameEvent>,
) -> u64 {
    let now = state.world_tick;
    let p_fp = state.actors[p_idx].footprint;
    let resolved_id = door_id.or_else(|| state.grid.adjacent_door_id(p_fp));
    let Some(id) = resolved_id else {
        events.push(GameEvent::Info {
            tick: now,
            message: "No adjacent door to smash.".into(),
        });
        return 0;
    };
    let coords = state.grid.door_tiles(id);
    if coords.is_empty() {
        events.push(GameEvent::Info {
            tick: now,
            message: "No adjacent door to smash.".into(),
        });
        return 0;
    }
    let Some(weapon) = state.actors[p_idx].equipment.main_weapon_def(reg).cloned() else {
        events.push(GameEvent::Info {
            tick: now,
            message: "Equip a melee weapon to smash doors.".into(),
        });
        return 0;
    };
    if weapon.is_ranged {
        events.push(GameEvent::Info {
            tick: now,
            message: "Cannot smash a heavy door with a ranged weapon.".into(),
        });
        return 0;
    }
    let max_reach = weapon.reach_tiles.max(1);
    let in_reach = coords.iter().any(|&(tx, ty)| {
        let dfp = Footprint::new(tx, ty, 1, 1);
        dfp.edge_distance(p_fp) <= max_reach
            && (max_reach <= 1 || has_line_of_sight(&state.grid, p_fp, dfp))
    });
    if !in_reach {
        events.push(GameEvent::Info {
            tick: now,
            message: format!(
                "Door is out of reach (weapon reach {max_reach}). Move closer to smash it."
            ),
        });
        return 0;
    }
    let is_open = matches!(
        state.grid.get(coords[0].0, coords[0].1),
        Some(TileKind::LinkedDoor { open: true, .. })
    );
    if is_open || state.doors.get(&id).is_some_and(|d| d.broken) {
        events.push(GameEvent::Info {
            tick: now,
            message: "That door is already open.".into(),
        });
        return 0;
    }
    let dmg = (weapon.blunt_dmg + weapon.slash_dmg / 2 + (state.actors[p_idx].might_skill as i32 / 3))
        .max(4);
    let door_pos = coords[0];
    let was_locked = state.doors.get(&id).is_some_and(|d| d.locked);
    let door_owner = state.doors.get(&id).and_then(|d| d.owner_id);
    // Smashing a door breaks stealth, costs stamina, and turns the player toward the door.
    state.actors[p_idx].stealth_active = false;
    state.actors[p_idx].stamina = (state.actors[p_idx].stamina - 4).max(0);
    let (pcx, pcy) = p_fp.center_f32();
    let fdx = ((door_pos.0 as f32 + 0.5) - pcx).round() as i32;
    let fdy = ((door_pos.1 as f32 + 0.5) - pcy).round() as i32;
    if fdx != 0 || fdy != 0 {
        state.actors[p_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
    }
    let (remaining_hp, broken, label) = if let Some(d) = state.doors.get_mut(&id) {
        d.hp = (d.hp - dmg).max(0);
        if d.hp == 0 {
            d.broken = true;
            d.locked = false;
        }
        (d.hp, d.broken, d.label.clone())
    } else {
        // Legacy zone door without DoorState entry: smash straight open
        state.doors.insert(
            id,
            DoorState {
                door_id: id,
                locked: false,
                lock_dc: 0,
                key_tag: None,
                hp: 0,
                max_hp: 40,
                broken: true,
                label: format!("Door #{id}"),
                owner_id: None,
            },
        );
        (0, true, format!("Door #{id}"))
    };
    events.push(GameEvent::DoorDamaged {
        tick: now,
        door_id: id,
        damage: dmg,
        remaining_hp,
        broken,
    });
    if broken {
        state.telemetry.doors_smashed += 1;
        state.decals.insert(door_pos, DecalKind::Scorch);
        let fps = state.living_footprints();
        let _ = state.grid.toggle_linked_door(id, &fps);
        events.push(GameEvent::Info {
            tick: now,
            message: format!("Smashed {label} apart ({dmg} dmg)!"),
        });
    } else {
        events.push(GameEvent::Info {
            tick: now,
            message: format!("Struck {label} for {dmg} dmg ({remaining_hp} HP left)."),
        });
    }
    emit_noise(state, Footprint::new(door_pos.0, door_pos.1, 1, 1), 14, events);
    if let Some(oid) = door_owner {
        record_village_stolen_item(state, None, 15, None);
        check_theft_witnessed(
            state,
            reg,
            p_idx,
            Some(oid),
            "breaking into the shop",
            now,
            events,
        );
    }
    // Smashing a locked gate in plain sight of a neutral guard (e.g. Gatehouse Warden) provokes them!
    // Require strict LOS to the player (never through a closed door to a friendly NPC on the other side).
    if was_locked {
        let grid_snap = state.grid.clone();
        let mut provoked_guards: Vec<(usize, String)> = Vec::new();
        for (gi, g) in state.actors.iter().enumerate() {
            if g.is_player
                || !g.is_alive()
                || !g.attackable_by_player
                || g.disposition != Disposition::Neutral
            {
                continue;
            }
            if g.footprint.edge_distance(p_fp) <= g.vision_radius
                && has_strict_line_of_sight(&grid_snap, g.footprint, p_fp)
            {
                provoked_guards.push((gi, g.name.clone()));
            }
        }
        for (gi, gname) in provoked_guards {
            state.actors[gi].disposition = Disposition::Hostile;
            state.actors[gi].alert_state = AlertState::Alerted;
            state.actors[gi].challenge_until_tick = 0;
            events.push(GameEvent::Info {
                tick: now,
                message: format!("{gname} sees you smashing {label} and turns hostile!"),
            });
        }
    }
    let dt = state.actors[p_idx].attack_ticks(reg);
    record_actor_action(
        &mut state.actors[p_idx],
        ActorActionKind::Attack,
        now,
        dt,
        None,
        Some((door_pos.0 as f32 + 0.5, door_pos.1 as f32 + 0.5)),
    );
    dt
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
    if !state.actors[t_idx].can_be_attacked_by_player() {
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

    if !has_line_of_sight(&state.grid, p_fp, t_fp) {
        events.push(GameEvent::Info {
            tick: now,
            message: "No clear line of sight to target.".into(),
        });
        return 0;
    }

    let stance = state.actors[p_idx].stance_def(reg).cloned();
    let cqc_extra_stam = if weapon.is_ranged
        && is_ranged_cqc_pressured(&state.actors[p_idx], &state.actors, now, reg)
    {
        reg.combat.ranged_cqc_stamina_extra
    } else {
        0
    };
    let stam_cost = ((weapon.stamina_cost as f32)
        * stance.as_ref().map(|s| s.stamina_mult).unwrap_or(1.0)
        + state.actors[p_idx].equipment.stamina_penalty_with_skill(
            state.actors[p_idx].skill_value(SkillKind::BlockArmour, reg),
            reg,
        ) as f32)
        .round() as i32
        + cqc_extra_stam;

    if state.actors[p_idx].stamina < stam_cost {
        events.push(GameEvent::Info {
            tick: now,
            message: "Too exhausted! Wait to catch your breath.".into(),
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
    state.telemetry.attacks_made += 1;

    // Attacking immediately breaks any active challenge grace window and closes dialogue with target
    state.actors[t_idx].challenge_until_tick = 0;
    if state
        .active_dialogue
        .as_ref()
        .is_some_and(|d| d.npc_id == state.actors[t_idx].id)
    {
        state.active_dialogue = None;
    }

    // Attacking Watchman Bram or Greta during a Village crime cancels surrender/confrontation
    if state.zone_id == ZoneId::Village
        && (state.actors[t_idx].role == "npc_watchman"
            || state.actors[t_idx].role == "npc_shopkeeper")
        && state.world_flags.contains("village_crime_active")
    {
        state
            .world_flags
            .insert("village_crime_unforgivable".to_string());
    }

    // Provoking a non-hostile killable NPC flips them hostile, sets zone-scoped crime/bloodstained flag, and alerts nearby ears.
    // Attacking an active ally directly via Force Attack breaks the alliance cleanly.
    let target_was_non_hostile = state.actors[t_idx].disposition != Disposition::Hostile;
    let t_fp = state.actors[t_idx].footprint;
    if target_was_non_hostile {
        let t_name = state.actors[t_idx].name.clone();
        let target_is_ally = state.actors[t_idx].is_player_ally;
        let target_is_resident = is_village_resident(&state.actors[t_idx]);
        if target_is_ally {
            state.actors[t_idx].is_player_ally = false;
            if let Some(hf) = state.actors[t_idx].ally_home_faction.take() {
                state.actors[t_idx].faction = hf;
            }
            if let Some(ref rf) = state.actors[t_idx].ally_recruited_flag {
                state.world_flags.remove(rf);
            }
        }
        state.actors[t_idx].disposition = Disposition::Hostile;
        state.actors[t_idx].alert_state = AlertState::Alerted;
        if state.zone_id == ZoneId::Dungeon && !target_is_ally {
            state.world_flags.insert("bloodstained".to_string());
            events.push(GameEvent::Info {
                tick: now,
                message: format!("You attacked {t_name}! The vault will remember this bloodshed."),
            });
        } else if state.zone_id == ZoneId::Village
            && (target_is_resident || (target_is_ally && state.actors[t_idx].ally_origin_zone == Some(ZoneId::Village)))
        {
            state.world_flags.insert("village_resident_harmed".to_string());
            trigger_village_crime_alarm(
                state,
                reg,
                t_fp,
                "assault",
                now,
                &format!("You attacked {t_name}!"),
                true,
                events,
            );
        } else {
            events.push(GameEvent::Info {
                tick: now,
                message: format!("You attacked {t_name}!"),
            });
        }
        emit_noise_with_volume(state, t_fp, 10, 90, events);
    }
    // Propagate allied distress to nearby faction allies (including Neutral guards)
    propagate_allied_combat_alert(state, t_idx, t_fp, !weapon.is_ranged && !state.actors[p_idx].stealth_active, now, events);

    let is_sweep = weapon.cleave_adjacent;
    let mut target_ids = vec![state.actors[t_idx].id];
    if weapon.is_ranged {
        // Check if a living recruited ally stands directly along the shot line between player and target.
        let ray = compute_bolt_line_tiles(&state.grid, p_fp, t_fp, weapon.reach_tiles);
        let mut clipped_ally: Option<u64> = None;
        for &(rx, ry) in &ray {
            if t_fp.contains(rx, ry) {
                break;
            }
            if let Some(ally) = state.actors.iter().find(|a| {
                a.is_alive()
                    && a.id != state.actors[p_idx].id
                    && a.id != state.actors[t_idx].id
                    && a.is_player_ally
                    && a.footprint.contains(rx, ry)
            }) {
                clipped_ally = Some(ally.id);
                break;
            }
        }
        if let Some(ally_id) = clipped_ally {
            target_ids = vec![ally_id];
        }
    } else if is_sweep {
        let (pcx, pcy) = p_fp.center_f32();
        let (tcx, tcy) = t_fp.center_f32();
        let aim_x = tcx - pcx;
        let aim_y = tcy - pcy;
        for (idx, a) in state.actors.iter().enumerate() {
            if idx != t_idx
                && idx != p_idx
                && a.is_alive()
                && (a.is_hostile_to(&state.actors[p_idx]) || a.is_player_ally)
                && p_fp.edge_distance(a.footprint) <= weapon.reach_tiles
                && has_melee_cleave_path(&state.grid, p_fp, a.footprint)
            {
                if a.is_player_ally {
                    // Only clip an adjacent ally if they lie on the forward cleave hemisphere toward the primary target
                    let (acx, acy) = a.footprint.center_f32();
                    let dot = (acx - pcx) * aim_x + (acy - pcy) * aim_y;
                    if dot <= 0.0 {
                        continue;
                    }
                }
                target_ids.push(a.id);
            }
        }
    }

    let (is_backstab, backstab_mult) =
        if can_backstab_target(&state.actors[p_idx], &state.actors[t_idx], reg) {
            let in_shadow = state.is_player_in_shadow();
            let eff_stealth = state.actors[p_idx].effective_stealth(in_shadow, reg);
            let mult = 1.5 + (eff_stealth as f32 / 35.0) + weapon.backstab_bonus_mult;
            (true, mult)
        } else {
            if weapon.is_ranged && state.actors[p_idx].stealth_active {
                state.actors[p_idx].stealth_active = false;
            }
            (false, 1.0)
        };

    let flanking = !weapon.is_ranged
        && matches!(
            classify_flank(p_fp, t_fp, state.actors[t_idx].facing),
            FlankState::SideFlank | FlankState::RearFlank
        );

    start_actor_attack(
        state,
        reg,
        p_idx,
        target_ids,
        &weapon,
        flanking,
        ammo_def_id,
        is_backstab,
        backstab_mult,
        events,
    )
}

fn actor_weapon_stamina_cost(
    actor: &Actor,
    weapon: &crate::items::WeaponDef,
    reg: &ContentRegistry,
) -> i32 {
    let stance = actor.stance_def(reg);
    ((weapon.stamina_cost as f32) * stance.map(|s| s.stamina_mult).unwrap_or(1.0)
        + actor
            .equipment
            .stamina_penalty_with_skill(actor.skill_value(SkillKind::BlockArmour, reg), reg)
            as f32)
        .round()
        .max(1.0) as i32
}

fn execute_stand_up(
    state: &mut GameState,
    reg: &ContentRegistry,
    idx: usize,
    events: &mut Vec<GameEvent>,
) -> u64 {
    let now = state.world_tick;
    let (ticks, stam_cost) = state.actors[idx].stand_up_profile(reg);
    let load_tier = state.actors[idx].equip_load_tier(reg).label().to_lowercase();
    let actor = &mut state.actors[idx];
    let actor_id = actor.id;
    let spent = actor.stamina.min(stam_cost);
    actor.stamina = (actor.stamina - stam_cost).max(0);
    actor.is_prone = false;
    let is_player = actor.is_player;
    let name = actor.name.clone();
    record_actor_action(actor, ActorActionKind::StandUp, now, ticks, None, None);
    events.push(GameEvent::ActorStoodUp {
        tick: now,
        actor_id,
        duration_ticks: ticks,
        equip_load_tier: load_tier,
    });
    events.push(GameEvent::Info {
        tick: now,
        message: if is_player {
            format!("You scramble to your feet ({ticks}t, -{spent} stamina).")
        } else {
            format!("{name} scrambles back to their feet.")
        },
    });
    ticks
}

/// Executes a 1- or 2-tile Dive-Dodge burst in any direction (Chebyshev radius 1–2).
fn execute_player_dive(
    state: &mut GameState,
    reg: &ContentRegistry,
    p_idx: usize,
    dx: i32,
    dy: i32,
    events: &mut Vec<GameEvent>,
) -> u64 {
    let now = state.world_tick;
    if state.actors[p_idx].is_prone {
        events.push(GameEvent::Info {
            tick: now,
            message: "You are Prone — move or act to stand up first.".into(),
        });
        return 0;
    }
    let len = dx.abs().max(dy.abs());
    if len != 1 && len != 2 {
        events.push(GameEvent::Info {
            tick: now,
            message: "Dive must be 1 or 2 tiles in any direction.".into(),
        });
        return 0;
    }
    let (dive_ticks, stam_cost, lands_prone) = state.actors[p_idx].dive_profile(reg);
    if state.actors[p_idx].stamina < stam_cost {
        events.push(GameEvent::Info {
            tick: now,
            message: format!("Too exhausted to Dive (need {stam_cost} stamina)!"),
        });
        return 0;
    }

    let p_id = state.actors[p_idx].id;
    let p_fp = state.actors[p_idx].footprint;
    let dest = p_fp.shifted(dx, dy);
    let can_stand = |fp: Footprint| {
        state.grid.can_place_footprint(fp) && state.is_footprint_free(fp, Some(p_id))
    };
    let diag_hop_clear = |from: Footprint, sx: i32, sy: i32| {
        // Prevent squeezing through two diagonal walls touching at a solid corner,
        // while allowing a diagonal dive past a single pillar/doorpost/ally.
        state.grid.can_place_footprint(from.shifted(sx, 0))
            || state.grid.can_place_footprint(from.shifted(0, sy))
    };

    if !can_stand(dest) {
        events.push(GameEvent::Info {
            tick: now,
            message: "Dive landing path is blocked.".into(),
        });
        return 0;
    }

    let sx = dx.signum();
    let sy = dy.signum();
    let path_ok = if len == 1 {
        if sx != 0 && sy != 0 {
            diag_hop_clear(p_fp, sx, sy)
        } else {
            true
        }
    } else if dx == 0 || dy == 0 {
        // Straight 2-tile cardinal dive
        can_stand(p_fp.shifted(sx, sy))
    } else if dx.abs() == dy.abs() {
        // Straight 2-tile diagonal dive
        let mid = p_fp.shifted(sx, sy);
        can_stand(mid) && diag_hop_clear(p_fp, sx, sy) && diag_hop_clear(mid, sx, sy)
    } else {
        // Knight-style 2x1 / 1x2 offset: require at least one unobstructed 2-step route
        let mid_diag = p_fp.shifted(sx, sy);
        let mid_card = if dx.abs() == 2 {
            p_fp.shifted(sx, 0)
        } else {
            p_fp.shifted(0, sy)
        };
        (can_stand(mid_diag) && diag_hop_clear(p_fp, sx, sy))
            || (can_stand(mid_card) && diag_hop_clear(mid_card, dest.x - mid_card.x, dest.y - mid_card.y))
    };
    if !path_ok {
        events.push(GameEvent::Info {
            tick: now,
            message: "Dive path is blocked.".into(),
        });
        return 0;
    }

    let load_label = state.actors[p_idx].equip_load_tier(reg).label();
    state.actors[p_idx].stamina -= stam_cost;
    state.actors[p_idx].stealth_active = false;
    state.actors[p_idx].facing = (sx, sy);
    state.actors[p_idx].footprint = dest;
    state.actors[p_idx].is_prone = lands_prone;
    record_actor_action(
        &mut state.actors[p_idx],
        ActorActionKind::Dive,
        now,
        dive_ticks,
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
        duration_ticks: dive_ticks,
        nudged: false,
    });
    events.push(GameEvent::ActorDived {
        tick: now,
        actor_id: p_id,
        from_x: p_fp.x,
        from_y: p_fp.y,
        x: dest.x,
        y: dest.y,
        duration_ticks: dive_ticks,
        lands_prone,
        equip_load_tier: load_label.to_lowercase(),
    });
    let (base_r, base_vol) = move_noise_profile(&state.actors[p_idx], reg);
    let dive_r = (base_r + 2).max(5);
    let dive_vol = (base_vol + 22).min(95);
    emit_footstep_noise(state, dest, dive_r, dive_vol, events);
    events.push(GameEvent::Info {
        tick: now,
        message: if lands_prone {
            format!(
                "You hurl yourself {len} tiles ({load_label} load, -{stam_cost} stamina) and hit the floor PRONE!"
            )
        } else {
            format!("You dive {len} tiles ({load_label} load, -{stam_cost} stamina).")
        },
    });
    state.update_frontier_region_name();
    dive_ticks
}

/// Computes an 8-way unit push direction from `from_fp` toward `to_fp`.
fn push_dir_8way(from_fp: Footprint, to_fp: Footprint) -> (i32, i32) {
    let (fcx, fcy) = from_fp.center_f32();
    let (tcx, tcy) = to_fp.center_f32();
    let dx = tcx - fcx;
    let dy = tcy - fcy;
    let abs_x = dx.abs();
    let abs_y = dy.abs();
    if abs_x < 0.001 && abs_y < 0.001 {
        (0, 0)
    } else if abs_x > abs_y * 2.414 {
        (dx.signum() as i32, 0)
    } else if abs_y > abs_x * 2.414 {
        (0, dy.signum() as i32)
    } else {
        (dx.signum() as i32, dy.signum() as i32)
    }
}

/// Deterministically pushes `target_idx` up to `tiles` along `(step_x, step_y)` with wall-slam
/// damage, optional `Prone`, and stagger. Returns `(moved, wall_slam_damage)`.
#[allow(clippy::too_many_arguments)]
fn apply_spatial_push(
    state: &mut GameState,
    reg: &ContentRegistry,
    target_idx: usize,
    step_x: i32,
    step_y: i32,
    tiles: u32,
    apply_prone: bool,
    stagger_ticks: u64,
    cause: KnockbackCause,
    impact_force: f32,
    player_next: &mut u64,
    events: &mut Vec<GameEvent>,
) -> (bool, i32) {
    if tiles == 0 || (step_x == 0 && step_y == 0) || !state.actors[target_idx].is_alive() {
        return (false, 0);
    }
    let start_fp = state.actors[target_idx].footprint;
    if start_fp.w >= 4 || start_fp.h >= 4 {
        return (false, 0);
    }
    let now = state.world_tick;
    let target_id = state.actors[target_idx].id;
    let mut pushed_fp = start_fp;
    let mut slammed = false;
    for _ in 0..tiles {
        let cand = pushed_fp.shifted(step_x, step_y);
        if state.grid.can_place_footprint(cand) && state.is_footprint_free(cand, Some(target_id)) {
            pushed_fp = cand;
        } else {
            slammed = true;
            break;
        }
    }
    let moved = pushed_fp != start_fp;
    if moved {
        state.actors[target_idx].footprint = pushed_fp;
        events.push(GameEvent::Moved {
            tick: now,
            actor_id: target_id,
            from_x: start_fp.x,
            from_y: start_fp.y,
            x: pushed_fp.x,
            y: pushed_fp.y,
            duration_ticks: 24,
            nudged: false,
        });
    }
    if apply_prone {
        state.actors[target_idx].is_prone = true;
        state.actors[target_idx].telegraph = None;
    }
    let mut slam_dmg = 0;
    let mut eff_stagger = stagger_ticks;
    if slammed {
        slam_dmg = reg.combat.wall_slam_damage;
        state.actors[target_idx].hp = (state.actors[target_idx].hp - slam_dmg).max(0);
        state.actors[target_idx].telegraph = None;
        eff_stagger = eff_stagger.max(reg.combat.wall_slam_stagger_ticks);
    }
    if moved || slammed || apply_prone {
        events.push(GameEvent::ActorKnockedBack {
            tick: now,
            actor_id: target_id,
            from_x: start_fp.x,
            from_y: start_fp.y,
            to_x: pushed_fp.x,
            to_y: pushed_fp.y,
            dir_x: step_x,
            dir_y: step_y,
            duration_ticks: 24,
            cause,
            wall_slammed: slammed,
            wall_slam_damage: slam_dmg,
            applied_prone: apply_prone,
            impact_force,
        });
    }
    if eff_stagger > 0 {
        let stagger_until = now + eff_stagger;
        state.actors[target_idx].stagger_until_tick = state.actors[target_idx]
            .stagger_until_tick
            .max(stagger_until);
        state.actors[target_idx].next_act_tick = state.actors[target_idx]
            .next_act_tick
            .max(stagger_until);
        if state.actors[target_idx].is_player {
            *player_next = (*player_next).max(stagger_until);
        }
    }
    (moved, slam_dmg)
}

fn cleanup_expired_combat_state(actor: &mut Actor, now: u64) {
    if actor
        .pending_attack
        .as_ref()
        .is_some_and(|pa| pa.resolved && pa.end_tick <= now)
    {
        actor.pending_attack = None;
    }
    if actor.is_prone || actor.is_staggered_at(now) || actor.is_off_balance_at(now) {
        actor.shield_advancing = false;
    }
}

/// Smart-duration Guard / Wait:
/// - When standing inside an active overlapping enemy telegraph (or targeted by a pending attack)
///   and NOT `Prone`, faces the earliest threat and holds `ActorActionKind::Guard` cleanly through
///   the impact tick so 1 hover previews the clash and 1 click resolves it (no free rest-stamina).
/// - Otherwise waits for `wait_ticks()` and recovers idle stamina at turn end if no blow landed.
fn execute_player_wait(
    state: &mut GameState,
    p_idx: usize,
    events: &mut Vec<GameEvent>,
) -> (u64, bool) {
    let now = state.world_tick;
    let p_id = state.actors[p_idx].id;
    let p_fp = state.actors[p_idx].footprint;
    let is_prone = state.actors[p_idx].is_prone;

    let nearest_threat = if !is_prone {
        state
            .actors
            .iter()
            .filter(|a| a.is_alive() && !a.is_player)
            .filter_map(|a| {
                let tel_threat = a.telegraph.as_ref().and_then(|tel| {
                    let overlaps = tel
                        .target_tiles
                        .iter()
                        .any(|&(tx, ty)| p_fp.contains(tx, ty));
                    (overlaps && tel.executes_at_tick > now)
                        .then_some((tel.executes_at_tick, a.footprint))
                });
                let pa_threat = a.pending_attack.as_ref().and_then(|pa| {
                    (!pa.resolved && pa.impact_tick > now && pa.target_ids.contains(&p_id))
                        .then_some((pa.impact_tick, a.footprint))
                });
                match (tel_threat, pa_threat) {
                    (Some(t1), Some(t2)) => Some(if t1.0 <= t2.0 { t1 } else { t2 }),
                    (Some(t), None) | (None, Some(t)) => Some(t),
                    (None, None) => None,
                }
            })
            .min_by_key(|&(t, _)| t)
    } else {
        None
    };

    if let Some((threat_tick, tfp)) = nearest_threat {
        let (pcx, pcy) = p_fp.center_f32();
        let (tcx, tcy) = tfp.center_f32();
        let fdx = (tcx - pcx).round() as i32;
        let fdy = (tcy - pcy).round() as i32;
        if fdx != 0 || fdy != 0 {
            state.actors[p_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
        }
        let base_wait = state.actors[p_idx].wait_ticks();
        let delta_t = threat_tick
            .saturating_sub(now)
            .saturating_add(1)
            .max(base_wait)
            .min(260);
        let player = &mut state.actors[p_idx];
        record_actor_action(player, ActorActionKind::Guard, now, delta_t, None, None);
        events.push(GameEvent::Info {
            tick: now,
            message: "You raise your guard against the incoming blow.".into(),
        });
        (delta_t, true)
    } else {
        let delta_t = state.actors[p_idx].wait_ticks();
        let player = &mut state.actors[p_idx];
        record_actor_action(player, ActorActionKind::Wait, now, delta_t, None, None);
        (delta_t, false)
    }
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
    is_backstab: bool,
    backstab_mult: f32,
    events: &mut Vec<GameEvent>,
) -> u64 {
    let now = state.world_tick;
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
        target_ids: target_ids.clone(),
        start_tick: now,
        impact_tick,
        end_tick,
        resolved: false,
        weapon_def_id: weapon.id.clone(),
        stance_id,
        flanking,
        ammo_def_id,
        is_backstab,
        backstab_mult,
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
        if !has_line_of_sight(&state.grid, att_fp, def_fp) {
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
        let defense = if !pending.is_backstab
            && def_idle
            && in_front
            && state.actors[def_idx].can_active_guard(reg)
        {
            roll_defense_for_attack_at(
                &attacker_snapshot,
                &state.actors[def_idx],
                weapon.is_ranged,
                now,
                reg,
                &mut state.rng,
            )
        } else {
            DefenseResult::Open
        };

        let def_stance = state.actors[def_idx].stance_def(reg).cloned();
        let defender_id = state.actors[def_idx].id;
        let primary_tid = pending.target_ids.first().copied().unwrap_or(defender_id);
        let is_cleave_secondary =
            weapon.cleave_adjacent && !weapon.is_ranged && defender_id != primary_tid;
        let cqc_pressured = weapon.is_ranged
            && is_ranged_cqc_pressured(&attacker_snapshot, &state.actors, now, reg);
        let cleave_mult = if is_cleave_secondary { 0.65 } else { 1.0 };
        let cqc_mult = if cqc_pressured {
            reg.combat.ranged_cqc_damage_mult
        } else {
            1.0
        };
        let mut outcome = resolve_attack_at(
            &attacker_snapshot,
            &mut state.actors[def_idx],
            &weapon,
            att_stance.as_ref(),
            def_stance.as_ref(),
            pending.flanking,
            defense,
            if pending.is_backstab {
                Some(pending.backstab_mult)
            } else {
                None
            },
            cleave_mult * cqc_mult,
            now,
            None,
            reg,
            &mut state.rng,
        );
        if cqc_pressured {
            outcome.cqc_pressured = true;
            outcome.notes.push("Close-Quarters".to_string());
        }
        if is_cleave_secondary {
            outcome.is_cleave = true;
            outcome.notes.push("Cleave".to_string());
        }
        if state.actors[def_idx].is_player_ally && attacker_snapshot.is_player {
            outcome.notes.push("Friendly Fire".to_string());
            events.push(GameEvent::Info {
                tick: now,
                message: format!(
                    "Friendly fire! You clipped {} for {} damage.",
                    state.actors[def_idx].name, outcome.total_damage
                ),
            });
        }
        if pending.is_backstab && attacker_snapshot.is_player {
            state.telemetry.backstabs_landed += 1;
        }

        let defender_name = state.actors[def_idx].name.clone();
        let dfp = state.actors[def_idx].footprint;
        let impact_force = outcome.impact_force;
        let hit_zone = outcome.hit_zone;
        let attacker_id = attacker_snapshot.id;
        // Record deterministic aggro threat whenever an opposing combatant engages this defender.
        if attacker_id != defender_id
            && (attacker_snapshot.is_player || attacker_snapshot.is_player_ally)
                != (state.actors[def_idx].is_player || state.actors[def_idx].is_player_ally)
            && (outcome.total_damage > 0 || outcome.blocked || outcome.parried)
        {
            state.actors[def_idx].last_attacker_id = Some(attacker_id);
            state.actors[def_idx].last_attacked_tick = now;
        }
        let attacker_fp = attacker_snapshot.footprint;

        // Post-impact consequences (Parry recoil + Off-Balance + counter window, Shield Recoil, Guard Crush throw, Mid-attack interrupt)
        let mut parry_open_ticks = None;
        let mut interrupted_msg = None;
        match defense {
            DefenseResult::Parried => {
                state.actors[def_idx].last_parry_tick = now;
                let stagger_dur = state.actors[att_idx].scale_ticks(
                    reg.combat.parry_stagger_ticks,
                    1.0,
                    reg,
                );
                parry_open_ticks = Some(stagger_dur);
                let stagger_until = now + stagger_dur;
                state.actors[att_idx].stagger_until_tick =
                    state.actors[att_idx].stagger_until_tick.max(stagger_until);
                state.actors[att_idx].off_balance_until_tick = state.actors[att_idx]
                    .off_balance_until_tick
                    .max(now + reg.combat.off_balance_ticks);
                state.actors[att_idx].next_act_tick =
                    state.actors[att_idx].next_act_tick.max(stagger_until);
                if let Some(pa) = state.actors[att_idx].pending_attack.as_mut() {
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

                // 1-tile Parry Recoil pushing attacker away from defender (triggers wall-slam if blocked)
                let (rx, ry) = push_dir_8way(dfp, attacker_fp);
                let (recoiled, recoil_slam) = apply_spatial_push(
                    state,
                    reg,
                    att_idx,
                    rx,
                    ry,
                    reg.combat.parry_recoil_tiles,
                    false,
                    0,
                    KnockbackCause::ParryRecoil,
                    4.5,
                    player_next,
                    events,
                );
                if recoiled || recoil_slam > 0 {
                    outcome.attacker_recoiled = true;
                    outcome.attacker_recoil_wall_slam = recoil_slam;
                    if recoil_slam > 0 {
                        outcome.notes.push("Recoil Wall Slam!".to_string());
                    } else {
                        outcome.notes.push("Recoil!".to_string());
                    }
                }
                if !state.actors[att_idx].is_alive() && state.actors[att_idx].death_info.is_none() {
                    let cur_att_fp = state.actors[att_idx].footprint;
                    handle_actor_death(
                        state,
                        reg,
                        att_idx,
                        DeathInfo {
                            death_tick: now,
                            impact_tick: now,
                            impulse_dir: compute_impulse_dir(dfp, cur_att_fp),
                            impact_force: 6.0,
                            hit_zone: HitZone::Torso,
                            attacker_id: Some(defender_id),
                            weapon_name: Some("Parry Recoil".into()),
                        },
                        events,
                    );
                }

                // Defender can counter immediately after a parry (no riposte damage bonus, no stamina cost)
                if state.actors[def_idx].is_player {
                    let ready = now + 1;
                    state.actors[def_idx].next_act_tick =
                        state.actors[def_idx].next_act_tick.min(ready);
                    *player_next = (*player_next).min(ready);
                }
            }
            DefenseResult::Blocked { with_shield } => {
                if outcome.guard_crushed && state.actors[def_idx].is_alive() {
                    let (tx, ty) = push_dir_8way(attacker_fp, dfp);
                    let (moved, slam) = apply_spatial_push(
                        state,
                        reg,
                        def_idx,
                        tx,
                        ty,
                        reg.combat.guard_crush_throw_tiles,
                        true,
                        reg.combat.guard_crush_stagger_ticks,
                        KnockbackCause::GuardCrushThrow,
                        8.5,
                        player_next,
                        events,
                    );
                    outcome.defender_prone_applied = true;
                    if moved {
                        outcome.knocked_back = true;
                    }
                    if slam > 0 {
                        outcome.wall_slam_damage += slam;
                        outcome.total_damage += slam;
                        outcome.notes.push("Wall slam!".to_string());
                    }
                    outcome.notes.push("Thrown & Prone!".to_string());
                } else if with_shield
                    && !weapon.is_ranged
                    && weapon.stagger_power <= reg.combat.firm_shield_recoil_max_stagger
                    && state.actors[att_idx].is_alive()
                {
                    let (rx, ry) = push_dir_8way(dfp, attacker_fp);
                    let (recoiled, recoil_slam) = apply_spatial_push(
                        state,
                        reg,
                        att_idx,
                        rx,
                        ry,
                        reg.combat.parry_recoil_tiles,
                        false,
                        0,
                        KnockbackCause::ShieldRecoil,
                        4.0,
                        player_next,
                        events,
                    );
                    state.actors[att_idx].off_balance_until_tick = state.actors[att_idx]
                        .off_balance_until_tick
                        .max(now + (reg.combat.off_balance_ticks * 3) / 4);
                    if recoiled || recoil_slam > 0 {
                        outcome.attacker_recoiled = true;
                        outcome.attacker_recoil_wall_slam = recoil_slam;
                        outcome.notes.push("Shield Recoil!".to_string());
                    }
                    if !state.actors[att_idx].is_alive()
                        && state.actors[att_idx].death_info.is_none()
                    {
                        let cur_att_fp = state.actors[att_idx].footprint;
                        handle_actor_death(
                            state,
                            reg,
                            att_idx,
                            DeathInfo {
                                death_tick: now,
                                impact_tick: now,
                                impulse_dir: compute_impulse_dir(dfp, cur_att_fp),
                                impact_force: 5.0,
                                hit_zone: HitZone::Torso,
                                attacker_id: Some(defender_id),
                                weapon_name: Some("Shield Recoil".into()),
                            },
                            events,
                        );
                    }
                }
            }
            DefenseResult::Open => {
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
                                if let Some(aid) = def_pa.ammo_def_id.take() {
                                    refunded_ranged = true;
                                    if let Ok(mut inst) =
                                        reg.instantiate_ammo(state.next_item_id, &aid, None)
                                    {
                                        state.next_item_id += 1;
                                        inst.quantity = 1;
                                        if state.actors[def_idx]
                                            .inventory
                                            .auto_place_or_stack_item(inst.clone(), reg)
                                            .is_err()
                                        {
                                            let dfp_drop = state.actors[def_idx].footprint;
                                            state.ground_items.push(GroundItem {
                                                x: dfp_drop.x,
                                                y: dfp_drop.y,
                                                item: inst,
                                            });
                                        }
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

        // Spatial pushback & symmetric heavy knockdown (poise stability check for both sides)
        // + wall slam bonus, with deterministic post-stagger immunity for >= 4×4 bosses.
        // Blocked or parried hits do not push the defender.
        let is_heavy_kd = crate::combat::is_heavy_knockdown_attack(weapon.stagger_power, reg);
        if (weapon.push_tiles > 0 || is_heavy_kd)
            && !matches!(defense, DefenseResult::Parried | DefenseResult::Blocked { .. })
            && outcome.total_damage > 0
            && state.actors[def_idx].is_alive()
        {
            let (acx, acy) = attacker_fp.center_f32();
            let (dcx, dcy) = dfp.center_f32();
            let dx = dcx - acx;
            let dy = dcy - acy;
            let abs_x = dx.abs();
            let abs_y = dy.abs();
            let (step_x, step_y) = if abs_x < 0.001 && abs_y < 0.001 {
                (0, 0)
            } else if abs_x > abs_y * 2.414 {
                (dx.signum() as i32, 0)
            } else if abs_y > abs_x * 2.414 {
                (0, dy.signum() as i32)
            } else {
                (dx.signum() as i32, dy.signum() as i32)
            };
            if step_x != 0 || step_y != 0 {
                if dfp.w >= 4 || dfp.h >= 4 {
                    // Break Heavy stagger! stun-lock: require poise breach AND 300-tick post-stagger immunity
                    let def_poise = crate::combat::defender_poise(&state.actors[def_idx], reg);
                    let prev_stag = state.actors[def_idx].stagger_until_tick;
                    let in_immunity = prev_stag > 0 && now < prev_stag.saturating_add(300);
                    if weapon.stagger_power >= def_poise && !in_immunity {
                        let stagger_until = now + 90;
                        state.actors[def_idx].telegraph = None;
                        state.actors[def_idx].stagger_until_tick =
                            state.actors[def_idx].stagger_until_tick.max(stagger_until);
                        state.actors[def_idx].next_act_tick =
                            state.actors[def_idx].next_act_tick.max(stagger_until);
                        if state.actors[def_idx].is_player {
                            *player_next = (*player_next).max(stagger_until);
                        }
                        outcome.notes.push("Heavy stagger!".to_string());
                    }
                } else {
                    let fails_poise = is_heavy_kd
                        && weapon.stagger_power
                            > crate::combat::knockdown_resistance(&state.actors[def_idx], now, reg);
                    let push_n = weapon.push_tiles.max(if fails_poise { 1 } else { 0 });
                    let att_recovery_rem = state
                        .actors
                        .get(att_idx)
                        .map(|a| a.action_end_tick.saturating_sub(now))
                        .unwrap_or(0);
                    let kd_stagger = if fails_poise {
                        reg.combat
                            .heavy_knockdown_stagger_ticks
                            .max(att_recovery_rem.saturating_add(10))
                    } else {
                        0
                    };
                    let (moved, slam) = apply_spatial_push(
                        state,
                        reg,
                        def_idx,
                        step_x,
                        step_y,
                        push_n,
                        fails_poise,
                        kd_stagger,
                        KnockbackCause::HeavyKnockback,
                        if fails_poise { 7.5 } else { 5.2 },
                        player_next,
                        events,
                    );
                    if moved {
                        outcome.knocked_back = true;
                    }
                    if fails_poise {
                        outcome.defender_prone_applied = true;
                        outcome.notes.push("Knocked Prone!".to_string());
                    }
                    if slam > 0 {
                        outcome.total_damage += slam;
                        outcome.wall_slam_damage += slam;
                        outcome.notes.push("Wall slam!".to_string());
                    }
                }
            }
        }

        let xp_was_backstab = outcome.backstab;
        let xp_was_interrupted = outcome.interrupted;
        let xp_was_parried = outcome.parried;
        let xp_was_blocked = outcome.blocked;
        let xp_armour_absorb = outcome.armour.as_ref().map(|a| {
            let abs = a.absorbed_slash + a.absorbed_pierce + a.absorbed_blunt;
            (abs, a.armour_class)
        });
        let xp_def_is_player = state.actors[def_idx].is_player;
        let xp_def_killed = !state.actors[def_idx].is_alive();
        let xp_total_dmg = outcome.total_damage;

        if attacker_snapshot.is_player {
            state.telemetry.damage_dealt += outcome.total_damage;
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

        // Bethesda-style combat XP awards
        if attacker_snapshot.is_player && !xp_def_is_player && xp_total_dmg > 0 {
            let (skill, mut amt) = if weapon.is_ranged {
                (SkillKind::Ranged, reg.progression.xp_ranged_hit)
            } else {
                (SkillKind::Melee, reg.progression.xp_melee_hit)
            };
            if xp_def_killed {
                amt += if weapon.is_ranged {
                    reg.progression.xp_ranged_kill_bonus
                } else {
                    reg.progression.xp_melee_kill_bonus
                };
            }
            if xp_was_interrupted {
                amt += if weapon.is_ranged {
                    reg.progression.xp_ranged_interrupt_bonus
                } else {
                    reg.progression.xp_melee_interrupt_bonus
                };
            }
            award_player_skill_xp(state, reg, skill, amt, now, events);
            if xp_was_backstab {
                award_player_skill_xp(
                    state,
                    reg,
                    SkillKind::Stealth,
                    reg.progression.xp_stealth_backstab,
                    now,
                    events,
                );
            }
        }
        if xp_def_is_player && !attacker_snapshot.is_player {
            if xp_was_parried {
                award_player_skill_xp(
                    state,
                    reg,
                    SkillKind::BlockArmour,
                    reg.progression.xp_parry_hit,
                    now,
                    events,
                );
                award_player_skill_xp(
                    state,
                    reg,
                    SkillKind::Melee,
                    reg.progression.xp_melee_hit / 2,
                    now,
                    events,
                );
            } else if xp_was_blocked {
                award_player_skill_xp(
                    state,
                    reg,
                    SkillKind::BlockArmour,
                    reg.progression.xp_block_hit,
                    now,
                    events,
                );
            }
            if let Some((abs, cls)) = xp_armour_absorb {
                if abs > 0.5 {
                    let amt = if matches!(cls, crate::items::ArmourClass::Mail | crate::items::ArmourClass::Plate) {
                        reg.progression.xp_armour_absorb_heavy
                    } else {
                        reg.progression.xp_armour_absorb_light
                    };
                    award_player_skill_xp(state, reg, SkillKind::BlockArmour, amt, now, events);
                }
            }
        }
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
            // Avoid duplicating AttackResolved in the combat log; keep message only if useful for tests/telemetry
            let _ = msg;
        }

        if xp_total_dmg > 0 && state.actors[def_idx].is_alive() {
            check_overchannel_interrupt_detonation(state, reg, def_idx, xp_total_dmg, now, events);
        }

        if !state.actors[def_idx].is_alive() {
            let def_is_player = state.actors[def_idx].is_player;
            if state.actors[def_idx].death_info.is_none() {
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
            if !def_is_player {
                // Witness check on dungeon/village kill (unwitnessed backstab keeps thief hidden!)
                if matches!(state.zone_id, ZoneId::Dungeon | ZoneId::Village)
                    && attacker_snapshot.is_player
                {
                    let victim_id = defender_id;
                    let victim_fp = dfp;
                    let p_idx_opt = state.player_idx();
                    if let Some(pi) = p_idx_opt {
                        let p_snap = state.actors[pi].clone();
                        let grid_ref = &state.grid;
                        let props_ref = &state.props;
                        let mut spotted_by: Option<(usize, u64, String)> = None;
                        for (wi, w) in state.actors.iter().enumerate() {
                            if w.is_player
                                || !w.is_alive()
                                || w.id == victim_id
                                || pending.target_ids.contains(&w.id)
                                || w.disposition != Disposition::Hostile
                                || w.alert_state == AlertState::Alerted
                            {
                                continue;
                            }
                            // Real unobstructed LOS required to witness a strike (never through solid walls;
                            // sound through walls only raises Suspicious via emit_noise).
                            let has_real_los =
                                has_strict_line_of_sight(grid_ref, w.footprint, p_snap.footprint)
                                    || has_strict_line_of_sight(grid_ref, w.footprint, victim_fp);
                            if !has_real_los {
                                continue;
                            }
                            let sees_player = has_strict_line_of_sight(
                                grid_ref,
                                w.footprint,
                                p_snap.footprint,
                            ) && can_enemy_see_player_with_props(
                                grid_ref,
                                props_ref,
                                w,
                                &p_snap,
                                reg,
                            );
                            let sees_victim =
                                has_strict_line_of_sight(grid_ref, w.footprint, victim_fp)
                                    && is_in_vision_cone(
                                        grid_ref,
                                        w,
                                        victim_fp,
                                        w.vision_radius,
                                    );
                            if sees_player || sees_victim {
                                spotted_by = Some((wi, w.id, w.name.clone()));
                                break;
                            }
                        }
                        if let Some((wi, wid, wname)) = spotted_by {
                            state.actors[wi].alert_state = AlertState::Alerted;
                            if state.actors[pi].stealth_active {
                                state.actors[pi].stealth_active = false;
                            }
                            state.telemetry.times_spotted += 1;
                            events.push(GameEvent::PlayerSpotted {
                                tick: now,
                                spotter_id: wid,
                                spotter_name: wname.clone(),
                            });
                            events.push(GameEvent::Info {
                                tick: now,
                                message: format!("{wname} witnessed the strike!"),
                            });
                        }
                    }
                }
            }
        } else if matches!(state.zone_id, ZoneId::Dungeon | ZoneId::Village)
            && attacker_snapshot.is_player
        {
            // Surviving target immediately alerts and exposes the attacker
            if state.actors[def_idx].disposition == Disposition::Hostile
                && state.actors[def_idx].alert_state != AlertState::Alerted
            {
                let d_id = state.actors[def_idx].id;
                let d_name = state.actors[def_idx].name.clone();
                state.actors[def_idx].alert_state = AlertState::Alerted;
                state.actors[def_idx].challenge_until_tick = 0;
                state.telemetry.times_spotted += 1;
                events.push(GameEvent::PlayerSpotted {
                    tick: now,
                    spotter_id: d_id,
                    spotter_name: d_name,
                });
            } else {
                state.actors[def_idx].challenge_until_tick = 0;
            }
            if let Some(pi) = state.player_idx() {
                state.actors[pi].stealth_active = false;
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
    let actor_role = actor.role.clone();
    let actor_faction = actor.faction.clone();
    let actor_model = actor.model_id.clone();
    let is_dead_player = actor.is_player;
    let was_player_ally = actor.is_player_ally;
    let ally_fallen_flag = actor.ally_fallen_flag.clone();
    let ally_recruited_flag = actor.ally_recruited_flag.clone();
    let was_friendly_npc = actor.ai_archetype == AiArchetype::FriendlyNpc;
    let was_resident = is_village_resident(actor);
    let gold_drop = if !is_dead_player {
        let g = actor.gold;
        actor.gold = 0;
        g
    } else {
        0
    };
    let drop_x = actor.footprint.x;
    let drop_y = actor.footprint.y;
    if state
        .active_dialogue
        .as_ref()
        .is_some_and(|d| d.npc_id == actor_id)
    {
        state.active_dialogue = None;
    }

    let mut drops = Vec::new();
    if !is_dead_player {
        for item in actor.equipment.take_all_items() {
            let droppable = match &item.kind {
                crate::items::ItemKind::Weapon(id) => {
                    reg.weapons.get(id).is_some_and(|w| w.droppable)
                }
                crate::items::ItemKind::Armour(_)
                | crate::items::ItemKind::Accessory(_)
                | crate::items::ItemKind::Consumable(_)
                | crate::items::ItemKind::Ammo(_)
                | crate::items::ItemKind::Key(_) => true,
            };
            if droppable {
                drops.push(item);
            }
        }
        drops.append(&mut actor.inventory.take_all_items());
    }

    let dropped_count = drops.len();
    for item in drops {
        state.ground_items.push(GroundItem {
            x: drop_x,
            y: drop_y,
            item,
        });
    }

    if gold_drop > 0 {
        if let Some(p_idx) = state.player_idx() {
            state.actors[p_idx].gold = state.actors[p_idx].gold.saturating_add(gold_drop);
            events.push(GameEvent::Info {
                tick: death_info.death_tick,
                message: format!("Looted {gold_drop} gold from {actor_name}."),
            });
        }
    }

    if actor_role == "dungeon_warlord" {
        state.world_flags.insert("varek_slain".to_string());
        state.world_flags.remove("ironcrown_resolved_bloodlessly");
        state.world_flags.remove("varek_yielded_sun_oath");
    }
    if actor_role == "dungeon_hermit" {
        state.world_flags.insert("corvus_slain".to_string());
    }
    if was_player_ally {
        // Recruited ally fell in battle: permanently remove from roster & record battlefield sacrifice flag
        // (never conflate battlefield death with murdering a townsperson in Oakhaven square).
        if let Some(ref rf) = ally_recruited_flag {
            state.world_flags.remove(rf);
        }
        if let Some(ref ff) = ally_fallen_flag {
            state.world_flags.insert(ff.clone());
        }
    } else if state.zone_id == ZoneId::Village {
        if actor_role == "npc_watchman" {
            state.world_flags.insert("village_watchman_killed".to_string());
            state.world_flags.insert("village_resident_harmed".to_string());
        } else if was_resident {
            state.world_flags.insert("village_resident_harmed".to_string());
        }
        if actor_faction == "ironcrown_bridge" {
            let any_bridge_bandit_alive = state
                .actors
                .iter()
                .any(|a| !a.is_player && a.is_alive() && a.faction == "ironcrown_bridge");
            if !any_bridge_bandit_alive {
                state
                    .world_flags
                    .insert("bridge_bandits_slaughtered".to_string());
            }
        }
    }

    if was_friendly_npc {
        state.telemetry.npcs_killed += 1;
        if state.zone_id == ZoneId::Dungeon {
            state.world_flags.insert("bloodstained".to_string());
        } else if state.zone_id == ZoneId::Village && was_resident {
            state
                .world_flags
                .insert("village_crime_unforgivable".to_string());
            state
                .world_flags
                .insert("village_assault_crime".to_string());
        }
    } else if !is_dead_player && !was_player_ally {
        state.telemetry.enemies_killed += 1;
    }

    // Deterministic mortal-kill tracking and patron vow enforcement (covers melee, ranged,
    // bleed, Fire/Force magic, lethal knockback slams, actor collisions, player-lit fire,
    // AND mortal kills scored by recruited player allies so allies cannot cheese Sun-Oath vows).
    let killer_is_player_or_ally = death_info.attacker_id.is_some_and(|kid| {
        state
            .actors
            .iter()
            .any(|a| a.id == kid && (a.is_player || a.is_player_ally))
    });
    if !is_dead_player && killer_is_player_or_ally {
        let is_vermin = actor_role == "vermin"
            || actor_faction == "vermin"
            || actor_model == "rat";
        if !is_vermin {
            state.telemetry.mortal_kills = state.telemetry.mortal_kills.saturating_add(1);
        }

        if let Some(p_idx) = state.player_idx() {
            let active_ids: Vec<String> = state.actors[p_idx]
                .active_patron_effects
                .iter()
                .cloned()
                .collect();
            for eff_id in active_ids {
                let Some(eff_def) = reg.patron_effects.get(&eff_id) else {
                    continue;
                };
                let Some(vow) = &eff_def.vow else {
                    continue;
                };
                if vow.kind != PatronVowKind::NoMortalBlood {
                    continue;
                }
                let exempt = vow.exempt_roles.iter().any(|r| r == &actor_role)
                    || vow.exempt_factions.iter().any(|f| f == &actor_faction)
                    || vow.exempt_models.iter().any(|m| m == &actor_model);
                if exempt {
                    continue;
                }

                state.actors[p_idx].remove_patron_effect(&eff_id);
                state.actors[p_idx].apply_patron_effect(&vow.curse_effect_id, reg);
                let curse_name = reg
                    .patron_effects
                    .get(&vow.curse_effect_id)
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| vow.curse_effect_id.clone());
                let curse_kind = reg
                    .patron_effects
                    .get(&vow.curse_effect_id)
                    .map(|c| c.kind)
                    .unwrap_or(PatronEffectKind::Curse);
                events.push(GameEvent::OathBroken {
                    tick: death_info.death_tick,
                    broken_effect_id: eff_id.clone(),
                    curse_effect_id: vow.curse_effect_id.clone(),
                    curse_name: curse_name.clone(),
                    victim_name: actor_name.clone(),
                });
                events.push(GameEvent::PatronEffectApplied {
                    tick: death_info.death_tick,
                    effect_id: vow.curse_effect_id.clone(),
                    effect_name: curse_name,
                    kind: curse_kind,
                });
                let msg = if vow.violation_message.is_empty() {
                    format!(
                        "You slew {actor_name}, shattering your vow and incurring {}!",
                        vow.curse_effect_id
                    )
                } else {
                    vow.violation_message.clone()
                };
                events.push(GameEvent::Info {
                    tick: death_info.death_tick,
                    message: msg,
                });
            }
        }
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
}

fn normalized_patrol_dir(dir: i8) -> i8 {
    if dir < 0 {
        -1
    } else {
        1
    }
}

fn advance_ping_pong_index(len: usize, cur: usize, dir: i8) -> (usize, i8) {
    if len <= 1 {
        return (0, 1);
    }
    let mut d = normalized_patrol_dir(dir);
    let mut next_i = cur as isize + d as isize;
    if next_i < 0 {
        d = 1;
        next_i = 1;
    } else if next_i >= len as isize {
        d = -1;
        next_i = (len as isize) - 2;
    }
    (next_i as usize, d)
}

fn nearest_patrol_waypoint_index(fp: Footprint, waypoints: &[(i32, i32)]) -> usize {
    waypoints
        .iter()
        .enumerate()
        .min_by_key(|&(idx, &(wx, wy))| {
            let origin_cheb = (fp.x - wx).abs().max((fp.y - wy).abs()) as u32;
            (origin_cheb, idx)
        })
        .map(|(idx, _)| idx)
        .unwrap_or(0)
}

fn cardinal_or_diag_dir(from: (i32, i32), to: (i32, i32)) -> Option<(i32, i32)> {
    let dx = (to.0 - from.0).signum();
    let dy = (to.1 - from.1).signum();
    if dx == 0 && dy == 0 {
        None
    } else {
        Some((dx, dy))
    }
}

fn left_perp_facing(f: (i32, i32)) -> (i32, i32) {
    let (dx, dy) = (f.0.signum(), f.1.signum());
    if dx == 0 && dy == 0 {
        (0, -1)
    } else {
        (dy, -dx)
    }
}

fn reset_actor_to_patrol(actor: &mut Actor) {
    actor.suspicious_target = None;
    actor.suspicious_wait_until_tick = 0;
    actor.alert_state = AlertState::Unaware;
    actor.challenged_player = false;
    actor.challenge_until_tick = 0;
    actor.noise_awareness = 0;
    actor.patrol_wait_until_tick = 0;
    actor.patrol_scan_step = 0;
    if !actor.patrol_waypoints.is_empty() {
        actor.patrol_index =
            nearest_patrol_waypoint_index(actor.footprint, &actor.patrol_waypoints);
    }
}

fn push_enemy_perception(
    events: &mut Vec<GameEvent>,
    state: &GameState,
    reg: &ContentRegistry,
    a_idx: usize,
    p_idx: usize,
    alert_before: AlertState,
    sees_player: bool,
    corpse_spotted_id: Option<u64>,
    reason: &str,
) {
    let a = &state.actors[a_idx];
    let p = &state.actors[p_idx];
    let in_shadow = state.is_player_in_shadow();
    let eff_stealth = p.effective_stealth(in_shadow, reg);
    let dist = a.footprint.edge_distance(p.footprint) as i32;
    let heard_noise = a.noise_awareness > 0
        && state.world_tick.saturating_sub(a.last_noise_heard_tick) < 150;
    events.push(GameEvent::EnemyPerceptionEvaluated {
        tick: state.world_tick,
        actor_id: a.id,
        actor_name: a.name.clone(),
        role: a.role.clone(),
        pos: (a.footprint.x, a.footprint.y),
        facing: a.facing,
        alert_before,
        alert_after: a.alert_state,
        player_pos: (p.footprint.x, p.footprint.y),
        dist_to_player: dist,
        player_in_shadow: in_shadow,
        player_stealth_active: p.stealth_active,
        player_eff_stealth: eff_stealth,
        enemy_perception_skill: a.perception_skill,
        vision_range: a.vision_radius as i32,
        sees_player,
        corpse_spotted_id,
        heard_noise,
        noise_awareness: a.noise_awareness,
        reason: reason.to_string(),
    });
}

fn classify_no_see_reason(
    state: &GameState,
    reg: &ContentRegistry,
    a_idx: usize,
    p_idx: usize,
) -> &'static str {
    let a = &state.actors[a_idx];
    let p = &state.actors[p_idx];
    let dist = a.footprint.edge_distance(p.footprint);
    if dist > a.vision_radius {
        return "outside_range";
    }
    if !has_line_of_sight(&state.grid, a.footprint, p.footprint) {
        return "no_los";
    }
    if p.stealth_active {
        let in_shadow = state.is_player_in_shadow();
        let eff_stealth = p.effective_stealth(in_shadow, reg);
        if eff_stealth >= a.perception_skill as i32 {
            return "stealth_hidden";
        }
    }
    "outside_cone"
}

fn push_enemy_decision(
    events: &mut Vec<GameEvent>,
    state: &GameState,
    a_idx: usize,
    decision: &str,
    target_pos: Option<(i32, i32)>,
    target_actor_id: Option<u64>,
    reason: &str,
) {
    let a = &state.actors[a_idx];
    let dist_to_target = target_pos
        .map(|(tx, ty)| a.footprint.edge_distance(Footprint::new(tx, ty, 1, 1)) as i32);
    events.push(GameEvent::EnemyDecisionMade {
        tick: state.world_tick,
        actor_id: a.id,
        actor_name: a.name.clone(),
        role: a.role.clone(),
        pos: (a.footprint.x, a.footprint.y),
        hp: a.hp,
        max_hp: a.max_hp,
        alert_state: a.alert_state,
        disposition: a.disposition,
        ai_archetype: a.ai_archetype,
        decision: decision.to_string(),
        target_pos,
        target_actor_id,
        dist_to_target,
        reason: reason.to_string(),
    });
}

fn run_neutral_patrol_or_investigate_step(
    state: &mut GameState,
    reg: &ContentRegistry,
    a_idx: usize,
    now: u64,
    events: &mut Vec<GameEvent>,
) -> u64 {
    let a_fp = state.actors[a_idx].footprint;
    let aid = state.actors[a_idx].id;

    // 1. Suspicious investigation (triggered by hearing noise; never flips to Hostile on sight alone)
    if state.actors[a_idx].alert_state == AlertState::Suspicious {
        if let Some((tx, ty)) = state.actors[a_idx].suspicious_target {
            let goal_fp = Footprint::new(tx, ty, 1, 1);
            let stay_at_post =
                state.actors[a_idx].is_merchant && state.actors[a_idx].patrol_waypoints.len() <= 1;
            if stay_at_post || a_fp.edge_distance(goal_fp) <= 1 {
                let wait_until = state.actors[a_idx].suspicious_wait_until_tick;
                if wait_until == 0 {
                    state.actors[a_idx].suspicious_wait_until_tick =
                        now + PATROL_DWELL_STEP_TICKS * 3;
                    state.actors[a_idx].facing = left_perp_facing(state.actors[a_idx].facing);
                    let hold_ticks = PATROL_DWELL_STEP_TICKS;
                    record_actor_action(
                        &mut state.actors[a_idx],
                        ActorActionKind::Wait,
                        now,
                        hold_ticks,
                        None,
                        None,
                    );
                    push_enemy_decision(
                        events,
                        state,
                        a_idx,
                        "investigate_scan",
                        Some((tx, ty)),
                        None,
                        "neutral_investigate_noise",
                    );
                    return hold_ticks;
                } else if now < wait_until {
                    let cur_f = state.actors[a_idx].facing;
                    let opp = (-cur_f.0.signum(), -cur_f.1.signum());
                    if opp != (0, 0) {
                        state.actors[a_idx].facing = opp;
                    }
                    let hold_ticks = PATROL_DWELL_STEP_TICKS;
                    record_actor_action(
                        &mut state.actors[a_idx],
                        ActorActionKind::Wait,
                        now,
                        hold_ticks,
                        None,
                        None,
                    );
                    push_enemy_decision(
                        events,
                        state,
                        a_idx,
                        "investigate_scan",
                        Some((tx, ty)),
                        None,
                        "neutral_investigate_noise",
                    );
                    return hold_ticks;
                } else {
                    reset_actor_to_patrol(&mut state.actors[a_idx]);
                }
            } else if let Some((dx, dy)) =
                next_footprint_step(&state.grid, aid, a_fp, goal_fp, &state.actors)
            {
                let nfp = a_fp.shifted(dx, dy);
                if state.grid.can_place_footprint(nfp) && state.is_footprint_free(nfp, Some(aid)) {
                    state.actors[a_idx].footprint = nfp;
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
                        x: nfp.x,
                        y: nfp.y,
                        duration_ticks: mv_ticks,
                        nudged: false,
                    });
                    push_enemy_decision(
                        events,
                        state,
                        a_idx,
                        "investigate_noise",
                        Some((tx, ty)),
                        None,
                        "neutral_moving_to_noise",
                    );
                    return mv_ticks;
                }
                reset_actor_to_patrol(&mut state.actors[a_idx]);
            } else {
                // Blocked by wall/door: turn and briefly dwell before returning to patrol
                let wait_until = state.actors[a_idx].suspicious_wait_until_tick;
                if wait_until == 0 {
                    state.actors[a_idx].suspicious_wait_until_tick =
                        now + PATROL_DWELL_STEP_TICKS * 2;
                    let hold_ticks = PATROL_DWELL_STEP_TICKS;
                    record_actor_action(
                        &mut state.actors[a_idx],
                        ActorActionKind::Wait,
                        now,
                        hold_ticks,
                        None,
                        None,
                    );
                    push_enemy_decision(
                        events,
                        state,
                        a_idx,
                        "investigate_scan",
                        Some((tx, ty)),
                        None,
                        "neutral_noise_blocked",
                    );
                    return hold_ticks;
                } else if now < wait_until {
                    let hold_ticks = PATROL_DWELL_STEP_TICKS;
                    record_actor_action(
                        &mut state.actors[a_idx],
                        ActorActionKind::Wait,
                        now,
                        hold_ticks,
                        None,
                        None,
                    );
                    return hold_ticks;
                } else {
                    reset_actor_to_patrol(&mut state.actors[a_idx]);
                }
            }
        } else {
            reset_actor_to_patrol(&mut state.actors[a_idx]);
        }
    }

    // 2. Neutral ping-pong waypoint patrol with dwell-scan
    if !state.actors[a_idx].patrol_waypoints.is_empty() {
        let wp_len = state.actors[a_idx].patrol_waypoints.len();
        let mut wp_idx = state.actors[a_idx].patrol_index % wp_len;
        let (mut wx, mut wy) = state.actors[a_idx].patrol_waypoints[wp_idx];

        if a_fp.x == wx && a_fp.y == wy {
            if wp_len == 1 {
                if state.actors[a_idx].is_merchant {
                    let (ax, ay) = a_fp.center_f32();
                    let mut sum_x = 0.0f32;
                    let mut sum_y = 0.0f32;
                    let mut count = 0u32;
                    for g in &state.ground_items {
                        if g.item.owner_id == Some(aid)
                            && has_line_of_sight(&state.grid, a_fp, Footprint::new(g.x, g.y, 1, 1))
                        {
                            sum_x += (g.x as f32 + 0.5) - ax;
                            sum_y += (g.y as f32 + 0.5) - ay;
                            count += 1;
                        }
                    }
                    if count > 0 {
                        if sum_x.abs() >= sum_y.abs() && sum_x != 0.0 {
                            state.actors[a_idx].facing = (if sum_x > 0.0 { 1 } else { -1 }, 0);
                        } else if sum_y != 0.0 {
                            state.actors[a_idx].facing = (0, if sum_y > 0.0 { 1 } else { -1 });
                        }
                    }
                }
                let hold_ticks = PATROL_DWELL_STEP_TICKS;
                record_actor_action(
                    &mut state.actors[a_idx],
                    ActorActionKind::Idle,
                    now,
                    hold_ticks,
                    None,
                    None,
                );
                push_enemy_decision(
                    events,
                    state,
                    a_idx,
                    "neutral_post_idle",
                    Some((wx, wy)),
                    None,
                    "at_home_post",
                );
                return hold_ticks;
            }
            let scan_step = state.actors[a_idx].patrol_scan_step;
            let wait_until = state.actors[a_idx].patrol_wait_until_tick;
            if scan_step == 0 {
                state.actors[a_idx].patrol_wait_until_tick =
                    now + PATROL_DWELL_STEP_TICKS * PATROL_DWELL_STEPS;
                state.actors[a_idx].patrol_scan_step = 1;
                state.actors[a_idx].facing = left_perp_facing(state.actors[a_idx].facing);
                let hold_ticks = PATROL_DWELL_STEP_TICKS;
                record_actor_action(
                    &mut state.actors[a_idx],
                    ActorActionKind::Wait,
                    now,
                    hold_ticks,
                    None,
                    None,
                );
                push_enemy_decision(
                    events,
                    state,
                    a_idx,
                    "patrol_dwell_scan",
                    Some((wx, wy)),
                    None,
                    "neutral_scanning_at_waypoint",
                );
                return hold_ticks;
            } else if now < wait_until {
                if scan_step == 1 {
                    let cur_f = state.actors[a_idx].facing;
                    let opp = (-cur_f.0.signum(), -cur_f.1.signum());
                    if opp != (0, 0) {
                        state.actors[a_idx].facing = opp;
                    }
                    state.actors[a_idx].patrol_scan_step = 2;
                } else if scan_step == 2 {
                    let (next_idx, _) =
                        advance_ping_pong_index(wp_len, wp_idx, state.actors[a_idx].patrol_dir);
                    let next_wp = state.actors[a_idx].patrol_waypoints[next_idx];
                    if let Some(dir) = cardinal_or_diag_dir((wx, wy), next_wp) {
                        state.actors[a_idx].facing = dir;
                    }
                    state.actors[a_idx].patrol_scan_step = 3;
                }
                let hold_ticks = PATROL_DWELL_STEP_TICKS;
                record_actor_action(
                    &mut state.actors[a_idx],
                    ActorActionKind::Wait,
                    now,
                    hold_ticks,
                    None,
                    None,
                );
                push_enemy_decision(
                    events,
                    state,
                    a_idx,
                    "patrol_dwell_scan",
                    Some((wx, wy)),
                    None,
                    "neutral_scanning_at_waypoint",
                );
                return hold_ticks;
            } else {
                state.actors[a_idx].patrol_wait_until_tick = 0;
                state.actors[a_idx].patrol_scan_step = 0;
                let (next_idx, next_dir) =
                    advance_ping_pong_index(wp_len, wp_idx, state.actors[a_idx].patrol_dir);
                state.actors[a_idx].patrol_index = next_idx;
                state.actors[a_idx].patrol_dir = next_dir;
                wp_idx = next_idx;
                let next_wp = state.actors[a_idx].patrol_waypoints[wp_idx];
                wx = next_wp.0;
                wy = next_wp.1;
            }
        }

        let goal_fp = Footprint::new(wx, wy, a_fp.w, a_fp.h);
        if let Some((dx, dy)) =
            next_footprint_step_exact(&state.grid, aid, a_fp, goal_fp, &state.actors)
        {
            let nfp = a_fp.shifted(dx, dy);
            if state.grid.can_place_footprint(nfp) && state.is_footprint_free(nfp, Some(aid)) {
                state.actors[a_idx].footprint = nfp;
                state.actors[a_idx].facing = (dx, dy);
                state.actors[a_idx].patrol_wait_until_tick = 0;
                state.actors[a_idx].patrol_scan_step = 0;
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
                    x: nfp.x,
                    y: nfp.y,
                    duration_ticks: mv_ticks,
                    nudged: false,
                });
                push_enemy_decision(
                    events,
                    state,
                    a_idx,
                    "patrol_step",
                    Some((wx, wy)),
                    None,
                    "neutral_waypoint_patrol",
                );
                return mv_ticks;
            }
        } else if wp_len >= 2 {
            let new_dir = -normalized_patrol_dir(state.actors[a_idx].patrol_dir);
            let (rev_idx, clamped_dir) = advance_ping_pong_index(wp_len, wp_idx, new_dir);
            state.actors[a_idx].patrol_index = rev_idx;
            state.actors[a_idx].patrol_dir = clamped_dir;
        }
        let hold_ticks = PATROL_DWELL_STEP_TICKS;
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

    if state.actors[a_idx].alert_state == AlertState::Unaware
        && state.actors[a_idx].noise_awareness > 0
        && now.saturating_sub(state.actors[a_idx].last_noise_heard_tick) >= 150
    {
        state.actors[a_idx].noise_awareness =
            state.actors[a_idx].noise_awareness.saturating_sub(1);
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

/// Deterministic AI step for a recruited `PlayerAlly` (obeys Pass 1/2 stamina, Prone, Winded,
/// shield/parry rules, `Follow`/`Hold` orders, normal footstep noise, and zero friendly fire on player).
fn run_player_ally_ai_step(
    state: &mut GameState,
    reg: &ContentRegistry,
    a_idx: usize,
    p_idx: usize,
    events: &mut Vec<GameEvent>,
) -> u64 {
    let now = state.world_tick;
    if state.actors[a_idx].is_prone {
        return execute_stand_up(state, reg, a_idx, events);
    }

    let aid = state.actors[a_idx].id;
    let a_fp = state.actors[a_idx].footprint;
    let p_fp = state.actors[p_idx].footprint;
    let vision = state.actors[a_idx].vision_radius;
    let reach = state.actors[a_idx].weapon_reach(reg);
    let max_s = state.actors[a_idx].max_stamina.max(1);

    // Find nearest living, actively alerted hostile enemy within vision (never attacks Neutral/Pacified/Unaware).
    // In Follow mode, also respond to alerted hostiles actively threatening the player within sight of the squad
    // so the ally charges into frontline contact instead of hovering behind doorways/pillars.
    let best_hostile: Option<(usize, u32, bool)> = state
        .actors
        .iter()
        .enumerate()
        .filter(|&(idx, other)| {
            idx != a_idx
                && !other.is_player
                && !other.is_player_ally
                && other.is_alive()
                && other.disposition == Disposition::Hostile
                && other.alert_state == AlertState::Alerted
                && other.is_hostile_to(&state.actors[a_idx])
        })
        .filter_map(|(idx, other)| {
            let d = a_fp.edge_distance(other.footprint);
            let d_player = p_fp.edge_distance(other.footprint);
            let los = has_line_of_sight(&state.grid, a_fp, other.footprint);
            let p_los = has_line_of_sight(&state.grid, p_fp, other.footprint);
            let in_ally_sight = d <= vision.max(reach + 2) && (los || d <= 6);
            let in_squad_fight = state.ally_order == AllyOrder::Follow
                && d_player <= vision
                && p_los
                && d <= vision + 6;
            if in_ally_sight || in_squad_fight {
                Some((idx, d, los))
            } else {
                None
            }
        })
        .min_by_key(|&(idx, d, los)| (u8::from(!los), d, state.actors[idx].id));

    // In Follow mode, if an alerted hostile is at reach==2 (not yet in tight dist==1 frontline contact)
    // and the player is at equal or closer distance, proactively step into dist==1 melee contact on a
    // clear tile (preferring a position off-axis from the player to pin the enemy's facing for flanks).
    if state.ally_order == AllyOrder::Follow {
        if let Some((h_idx, h_dist, _)) = best_hostile {
            let h_fp = state.actors[h_idx].footprint;
            let p_dist = p_fp.edge_distance(h_fp);
            if h_dist > 1 && h_dist <= reach && p_dist <= h_dist {
                const FRONT_DIRS: [(i32, i32); 8] = [
                    (0, -1), (0, 1), (-1, 0), (1, 0),
                    (-1, -1), (1, -1), (-1, 1), (1, 1),
                ];
                let best_front = FRONT_DIRS
                    .iter()
                    .filter_map(|&(dx, dy)| {
                        if dx != 0 && dy != 0 {
                            if !state.grid.can_place_footprint(a_fp.shifted(dx, 0))
                                || !state.grid.can_place_footprint(a_fp.shifted(0, dy))
                            {
                                return None;
                            }
                        }
                        let cand = a_fp.shifted(dx, dy);
                        if cand.edge_distance(h_fp) == 1
                            && state.grid.can_place_footprint(cand)
                            && state.is_footprint_free(cand, Some(aid))
                        {
                            // Prefer stepping to a tile further from the player to split angles & set up flanks
                            let sep_from_player = cand.edge_distance(p_fp);
                            Some((dx, dy, cand, sep_from_player))
                        } else {
                            None
                        }
                    })
                    .max_by_key(|&(dx, dy, _, sep)| (sep, -dy.abs(), -dx.abs(), dx, dy));
                if let Some((dx, dy, next_fp, _)) = best_front {
                    let h_ranged = state.actors[h_idx]
                        .equipment
                        .main_weapon_def(reg)
                        .is_some_and(|w| w.is_ranged);
                    state.actors[a_idx].footprint = next_fp;
                    let (ncx, ncy) = next_fp.center_f32();
                    let (hcx, hcy) = h_fp.center_f32();
                    let fdx = (hcx - ncx).round() as i32;
                    let fdy = (hcy - ncy).round() as i32;
                    state.actors[a_idx].facing = if fdx != 0 || fdy != 0 {
                        (fdx.clamp(-1, 1), fdy.clamp(-1, 1))
                    } else {
                        (dx, dy)
                    };
                    state.actors[a_idx].shield_advancing =
                        h_ranged && state.actors[a_idx].has_shield(reg) && !state.actors[a_idx].is_winded_at(now, reg);
                    let mv_ticks = state.actors[a_idx].move_ticks(dx, dy, false, reg);
                    record_actor_action(
                        &mut state.actors[a_idx],
                        ActorActionKind::Move,
                        now,
                        mv_ticks,
                        Some((a_fp.x, a_fp.y)),
                        None,
                    );
                    let (nr, nv) = move_noise_profile(&state.actors[a_idx], reg);
                    emit_footstep_noise(state, next_fp, nr, nv, events);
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
        }
    }

    // Engage active hostile in weapon reach (both Follow and Hold defend themselves in melee reach).
    if let Some((h_idx, h_dist, h_los)) = best_hostile {
        let h_fp = state.actors[h_idx].footprint;
        let h_id = state.actors[h_idx].id;
        if h_dist <= reach && h_los {
            let (acx, acy) = a_fp.center_f32();
            let (hcx, hcy) = h_fp.center_f32();
            let fdx = (hcx - acx).round() as i32;
            let fdy = (hcy - acy).round() as i32;
            if fdx != 0 || fdy != 0 {
                state.actors[a_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
            }
            if let Some(weapon) = state.actors[a_idx].equipment.main_weapon_def(reg).cloned() {
                let stam_cost = actor_weapon_stamina_cost(&state.actors[a_idx], &weapon, reg);
                if state.actors[a_idx].stamina < stam_cost
                    || state.actors[a_idx].is_winded_at(now, reg)
                {
                    let breath_ticks = state.actors[a_idx].scale_ticks(60, 1.0, reg);
                    state.actors[a_idx].stamina = (state.actors[a_idx].stamina + 14).min(max_s);
                    if state.actors[a_idx].stamina >= stam_cost
                        && !state.actors[a_idx].is_winded_by_stamina(reg)
                    {
                        state.actors[a_idx].winded_until_tick = 0;
                    }
                    record_actor_action(
                        &mut state.actors[a_idx],
                        ActorActionKind::Guard,
                        now,
                        breath_ticks,
                        None,
                        None,
                    );
                    return breath_ticks;
                }
                state.actors[a_idx].stamina = (state.actors[a_idx].stamina - stam_cost).max(0);
                state.actors[a_idx].shield_advancing = false;
                if state.actors[a_idx].is_winded_by_stamina(reg) {
                    state.actors[a_idx].winded_until_tick = now + reg.combat.winded_recovery_ticks;
                }
                let flanking = matches!(
                    classify_flank(a_fp, h_fp, state.actors[h_idx].facing),
                    FlankState::SideFlank | FlankState::RearFlank
                );
                // Single-target strike: allies never cleave/friendly-fire the player.
                return start_actor_attack(
                    state,
                    reg,
                    a_idx,
                    vec![h_id],
                    &weapon,
                    flanking,
                    None,
                    false,
                    1.0,
                    events,
                );
            }
        }
    }

    // Hold order: stay parked on current tile, recover stamina, and guard silently (zero movement noise).
    if state.ally_order == AllyOrder::Hold {
        let hold_ticks = state.actors[a_idx].scale_ticks(BASE_IDLE_TICKS, 1.0, reg);
        state.actors[a_idx].stamina = (state.actors[a_idx].stamina + 10).min(max_s);
        record_actor_action(
            &mut state.actors[a_idx],
            ActorActionKind::Guard,
            now,
            hold_ticks,
            None,
            None,
        );
        return hold_ticks;
    }

    // Follow order: close distance to engage active hostile if present.
    if let Some((h_idx, _, _)) = best_hostile {
        let h_fp = state.actors[h_idx].footprint;
        if let Some((dx, dy)) = next_footprint_step(&state.grid, aid, a_fp, h_fp, &state.actors) {
            let next_fp = a_fp.shifted(dx, dy);
            if state.grid.can_place_footprint(next_fp)
                && state.is_footprint_free(next_fp, Some(aid))
            {
                let h_ranged = state.actors[h_idx]
                    .equipment
                    .main_weapon_def(reg)
                    .is_some_and(|w| w.is_ranged);
                state.actors[a_idx].footprint = next_fp;
                if h_ranged && state.actors[a_idx].has_shield(reg) && !state.actors[a_idx].is_winded_at(now, reg) {
                    let (ncx, ncy) = next_fp.center_f32();
                    let (hcx, hcy) = h_fp.center_f32();
                    let fdx = (hcx - ncx).round() as i32;
                    let fdy = (hcy - ncy).round() as i32;
                    state.actors[a_idx].facing = if fdx != 0 || fdy != 0 {
                        (fdx.clamp(-1, 1), fdy.clamp(-1, 1))
                    } else {
                        (dx, dy)
                    };
                    state.actors[a_idx].shield_advancing = true;
                } else {
                    state.actors[a_idx].facing = (dx, dy);
                    state.actors[a_idx].shield_advancing = false;
                }
                let mv_ticks = state.actors[a_idx].move_ticks(dx, dy, false, reg);
                record_actor_action(
                    &mut state.actors[a_idx],
                    ActorActionKind::Move,
                    now,
                    mv_ticks,
                    Some((a_fp.x, a_fp.y)),
                    None,
                );
                let (nr, nv) = move_noise_profile(&state.actors[a_idx], reg);
                emit_footstep_noise(state, next_fp, nr, nv, events);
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
    }

    // No active hostile nearby: trail player at comfortable spacing (edge distance <= 2).
    if a_fp.edge_distance(p_fp) > 2 {
        if let Some((dx, dy)) =
            next_footprint_step_with_dist(&state.grid, aid, a_fp, p_fp, &state.actors, 2)
        {
            let next_fp = a_fp.shifted(dx, dy);
            if state.grid.can_place_footprint(next_fp)
                && state.is_footprint_free(next_fp, Some(aid))
            {
                state.actors[a_idx].footprint = next_fp;
                state.actors[a_idx].facing = (dx, dy);
                state.actors[a_idx].shield_advancing = false;
                let mv_ticks = state.actors[a_idx].move_ticks(dx, dy, false, reg);
                record_actor_action(
                    &mut state.actors[a_idx],
                    ActorActionKind::Move,
                    now,
                    mv_ticks,
                    Some((a_fp.x, a_fp.y)),
                    None,
                );
                let (nr, nv) = move_noise_profile(&state.actors[a_idx], reg);
                emit_footstep_noise(state, next_fp, nr, nv, events);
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
    }

    let idle_ticks = state.actors[a_idx].scale_ticks(BASE_IDLE_TICKS, 1.0, reg);
    state.actors[a_idx].stamina = (state.actors[a_idx].stamina + 10).min(max_s);
    state.actors[a_idx].shield_advancing = false;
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

fn run_single_ai_step(
    state: &mut GameState,
    reg: &ContentRegistry,
    a_idx: usize,
    p_idx: usize,
    player_next: &mut u64,
    events: &mut Vec<GameEvent>,
) -> u64 {
    let now = state.world_tick;
    let raw_ai_type = state.actors[a_idx].ai_archetype;
    if state.actors[a_idx].is_player_ally || raw_ai_type == AiArchetype::PlayerAlly {
        return run_player_ally_ai_step(state, reg, a_idx, p_idx, events);
    }
    if state.actors[a_idx].disposition == Disposition::Pacified {
        let idle_ticks = state.actors[a_idx].scale_ticks(BASE_IDLE_TICKS, 1.0, reg);
        record_actor_action(
            &mut state.actors[a_idx],
            ActorActionKind::Idle,
            now,
            idle_ticks,
            None,
            None,
        );
        push_enemy_decision(events, state, a_idx, "pacified_idle", None, None, "pacified");
        return idle_ticks;
    }
    if (raw_ai_type == AiArchetype::FriendlyNpc
        && state.actors[a_idx].disposition != Disposition::Hostile)
        || state.actors[a_idx].disposition == Disposition::Neutral
    {
        let has_patrol = !state.actors[a_idx].patrol_waypoints.is_empty();
        let watches = state.actors[a_idx].watches_property;
        let is_suspicious = state.actors[a_idx].alert_state == AlertState::Suspicious;
        if !has_patrol && !watches && !is_suspicious {
            // Non-combatant civilian panic & shelter when fire or violence breaks out nearby
            if raw_ai_type == AiArchetype::FriendlyNpc {
                if let Some(flee_ticks) = try_civilian_panic_step(state, reg, a_idx, now, events) {
                    return flee_ticks;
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
            push_enemy_decision(
                events,
                state,
                a_idx,
                "pacified_idle",
                None,
                None,
                "friendly_npc",
            );
            return idle_ticks;
        }
        return run_neutral_patrol_or_investigate_step(state, reg, a_idx, now, events);
    }
    // Hostile FriendlyNpc (e.g. attacked or failed-parley Gatehouse Warden) fights as TacticalSoldier.
    let ai_type = if raw_ai_type == AiArchetype::FriendlyNpc {
        AiArchetype::TacticalSoldier
    } else {
        raw_ai_type
    };
    let a_fp = state.actors[a_idx].footprint;
    let p_fp = state.actors[p_idx].footprint;
    let dist = a_fp.edge_distance(p_fp);
    let vision = state.actors[a_idx].vision_radius;

    // A Prone combatant must spend their turn standing up first.
    if state.actors[a_idx].is_prone {
        let stand_ticks = execute_stand_up(state, reg, a_idx, events);
        push_enemy_decision(
            events,
            state,
            a_idx,
            "stand_up",
            None,
            None,
            "recovering_from_prone",
        );
        return stand_ticks;
    }

    // Resolve pending tile-locked telegraphed attack on exact scheduled tick (friendly fire + graze)
    if let Some(tel) = state.actors[a_idx].telegraph.take() {
        let base_rec = if tel.recovery_ticks > 0 {
            tel.recovery_ticks
        } else {
            BASE_OGRE_RECOVERY_TICKS
        };
        let rec_ticks = state.actors[a_idx].scale_ticks(base_rec, 1.0, reg);
        let impact_tick = calc_impact_tick(now, rec_ticks);
        let mut hits = 0usize;
        let mut attacker_was_parried = false;
        let mut attacker_recoil_from_fp: Option<Footprint> = None;
        let mut attacker_recoil_def_id: Option<u64> = None;
        let mut attacker_recoil_off_balance_ticks: u64 = 0;
        let weapon_opt = reg
            .weapons
            .get(&tel.weapon_def_id)
            .cloned()
            .or_else(|| state.actors[a_idx].equipment.main_weapon_def(reg).cloned());

        if let Some(weapon) = weapon_opt {
            let attacker_snap = state.actors[a_idx].clone();
            let att_stance = reg
                .stances
                .get(&tel.stance_id)
                .cloned()
                .or_else(|| attacker_snap.stance_def(reg).cloned());
            let attacker_id = attacker_snap.id;
            let attacker_fp = attacker_snap.footprint;
            let eff_stagger = tel.effective_stagger_power(reg);

            // Collect all alive targets (friendly or hostile) whose footprint overlaps target_tiles
            // AND still has unobstructed line of sight from the attacker (e.g. closed doors block swings).
            // For ranged `bolt_line` telegraphs, dynamically walk the ordered ray from shooter outward:
            // stop immediately at closed doors/pillars/walls (re-checked at impact time!) OR the first
            // living actor standing in the lane.
            let tel_is_ranged = tel.is_ranged || tel.shape == "bolt_line" || weapon.is_ranged;
            let candidate_indices: Vec<(usize, f32)> = if tel_is_ranged {
                let mut hit_target: Option<(usize, f32)> = None;
                for &(tx, ty) in &tel.target_tiles {
                    if is_projectile_blocker(&state.grid, tx, ty) {
                        break;
                    }
                    if let Some((idx, _)) = state.actors.iter().enumerate().find(|&(idx, a)| {
                        idx != a_idx && a.is_alive() && a.footprint.contains(tx, ty)
                    }) {
                        hit_target = Some((idx, 1.0));
                        break;
                    }
                }
                hit_target.into_iter().collect()
            } else {
                state
                    .actors
                    .iter()
                    .enumerate()
                    .filter(|&(idx, a)| {
                        idx != a_idx
                            && a.is_alive()
                            && has_line_of_sight(&state.grid, attacker_fp, a.footprint)
                    })
                    .filter_map(|(idx, a)| {
                        let total_cells = (a.footprint.w * a.footprint.h).max(1);
                        let overlap_cells = tel
                            .target_tiles
                            .iter()
                            .filter(|&&(tx, ty)| a.footprint.contains(tx, ty))
                            .count() as u32;
                        if overlap_cells == 0 {
                            None
                        } else {
                            let dmg_mult = if overlap_cells < total_cells { 0.5 } else { 1.0 };
                            Some((idx, dmg_mult))
                        }
                    })
                    .collect()
            };

            for (def_idx, dmg_mult) in candidate_indices {
                if !state.actors[def_idx].is_alive() {
                    continue;
                }
                hits += 1;
                let def_fp = state.actors[def_idx].footprint;
                let in_front =
                    is_in_front_arc(attacker_fp, def_fp, state.actors[def_idx].facing);
                let def_idle = state.actors[def_idx].is_idle_at(now);
                let defense = if def_idle
                    && in_front
                    && state.actors[def_idx].can_active_guard(reg)
                {
                    roll_defense_with_stagger_at(
                        eff_stagger,
                        &state.actors[def_idx],
                        tel_is_ranged,
                        now,
                        reg,
                        &mut state.rng,
                    )
                } else {
                    DefenseResult::Open
                };

                let def_stance = state.actors[def_idx].stance_def(reg).cloned();
                let mut outcome = resolve_attack_at(
                    &attacker_snap,
                    &mut state.actors[def_idx],
                    &weapon,
                    att_stance.as_ref(),
                    def_stance.as_ref(),
                    false,
                    defense,
                    None,
                    dmg_mult,
                    now,
                    Some(eff_stagger),
                    reg,
                    &mut state.rng,
                );

                // Record deterministic aggro threat on opposing defenders hit by a telegraph
                if attacker_snap.id != state.actors[def_idx].id
                    && (attacker_snap.is_player || attacker_snap.is_player_ally)
                        != (state.actors[def_idx].is_player || state.actors[def_idx].is_player_ally)
                    && (outcome.total_damage > 0 || outcome.blocked || outcome.parried)
                {
                    state.actors[def_idx].last_attacker_id = Some(attacker_snap.id);
                    state.actors[def_idx].last_attacked_tick = now;
                }

                if outcome.parried {
                    state.actors[def_idx].last_parry_tick = now;
                    attacker_was_parried = true;
                    attacker_recoil_from_fp = Some(def_fp);
                    attacker_recoil_def_id = Some(state.actors[def_idx].id);
                    attacker_recoil_off_balance_ticks = reg.combat.off_balance_ticks;
                    // Defender can counter immediately after a parry
                    if state.actors[def_idx].is_player {
                        let ready = now + 1;
                        state.actors[def_idx].next_act_tick =
                            state.actors[def_idx].next_act_tick.min(ready);
                        *player_next = (*player_next).min(ready);
                    }
                } else if outcome.guard_crushed && state.actors[def_idx].is_alive() {
                    let (pdx, pdy) = tel
                        .push_dir
                        .unwrap_or_else(|| push_dir_8way(attacker_fp, def_fp));
                    let (moved, slam) = apply_spatial_push(
                        state,
                        reg,
                        def_idx,
                        pdx,
                        pdy,
                        reg.combat.guard_crush_throw_tiles,
                        true,
                        reg.combat.guard_crush_stagger_ticks,
                        KnockbackCause::GuardCrushThrow,
                        8.5,
                        player_next,
                        events,
                    );
                    outcome.defender_prone_applied = true;
                    if moved {
                        outcome.knocked_back = true;
                    }
                    if slam > 0 {
                        outcome.wall_slam_damage += slam;
                        outcome.total_damage += slam;
                        outcome.notes.push("Wall slam!".to_string());
                    }
                    outcome.notes.push("Thrown & Prone!".to_string());
                } else if matches!(defense, DefenseResult::Blocked { with_shield: true })
                    && !tel_is_ranged
                    && !weapon.is_ranged
                    && eff_stagger <= reg.combat.firm_shield_recoil_max_stagger
                    && attacker_recoil_from_fp.is_none()
                {
                    attacker_recoil_from_fp = Some(def_fp);
                    attacker_recoil_def_id = Some(state.actors[def_idx].id);
                    attacker_recoil_off_balance_ticks = (reg.combat.off_balance_ticks * 3) / 4;
                    outcome.notes.push("Shield Recoil!".to_string());
                }

                // Apply knockback push, symmetric heavy knockdown (poise check), & wall slam on telegraphed
                // heavy strikes (blocked/parried hits are handled above and do not push here).
                let is_heavy_kd = crate::combat::is_heavy_knockdown_attack(eff_stagger, reg);
                if !outcome.parried
                    && !outcome.blocked
                    && outcome.total_damage > 0
                    && (tel.push_tiles > 0 || is_heavy_kd)
                    && state.actors[def_idx].is_alive()
                    && def_fp.w < 4
                    && def_fp.h < 4
                {
                    let fails_poise = is_heavy_kd
                        && eff_stagger
                            > crate::combat::knockdown_resistance(&state.actors[def_idx], now, reg);
                    let push_n = tel.push_tiles.max(if fails_poise { 1 } else { 0 });
                    let kd_stagger = if fails_poise {
                        reg.combat.heavy_knockdown_stagger_ticks
                    } else {
                        0
                    };
                    let (pdx, pdy) = tel
                        .push_dir
                        .unwrap_or_else(|| push_dir_8way(attacker_fp, def_fp));
                    let (moved, slam) = apply_spatial_push(
                        state,
                        reg,
                        def_idx,
                        pdx,
                        pdy,
                        push_n,
                        fails_poise,
                        kd_stagger,
                        KnockbackCause::HeavyKnockback,
                        if fails_poise { 8.5 } else { 6.5 },
                        player_next,
                        events,
                    );
                    if moved {
                        outcome.knocked_back = true;
                        if !fails_poise {
                            outcome.notes.push("Knocked back!".to_string());
                        }
                    }
                    if fails_poise {
                        outcome.defender_prone_applied = true;
                        outcome.notes.push("Thrown & Prone!".to_string());
                    }
                    if slam > 0 {
                        outcome.total_damage += slam;
                        outcome.wall_slam_damage += slam;
                        outcome.notes.push("Wall slam!".to_string());
                    }
                }

                // Apply attacker Parry / Firm Shield-Block recoil before emitting AttackResolved so outcome records it
                if let Some(ref_fp) = attacker_recoil_from_fp.take() {
                    if state.actors[a_idx].is_alive() {
                        let (rx, ry) = push_dir_8way(ref_fp, state.actors[a_idx].footprint);
                        let recoil_cause = if outcome.parried {
                            KnockbackCause::ParryRecoil
                        } else {
                            KnockbackCause::ShieldRecoil
                        };
                        let recoil_force = if outcome.parried { 4.5 } else { 4.0 };
                        let (recoiled, recoil_slam) = apply_spatial_push(
                            state,
                            reg,
                            a_idx,
                            rx,
                            ry,
                            reg.combat.parry_recoil_tiles,
                            false,
                            0,
                            recoil_cause,
                            recoil_force,
                            player_next,
                            events,
                        );
                        state.actors[a_idx].off_balance_until_tick = state.actors[a_idx]
                            .off_balance_until_tick
                            .max(now + attacker_recoil_off_balance_ticks);
                        if recoiled || recoil_slam > 0 {
                            outcome.attacker_recoiled = true;
                            outcome.attacker_recoil_wall_slam = recoil_slam;
                            if recoil_slam > 0 {
                                outcome.notes.push("Recoil Wall Slam!".to_string());
                            } else if outcome.parried {
                                outcome.notes.push("Recoil!".to_string());
                            }
                        }
                        if !state.actors[a_idx].is_alive()
                            && state.actors[a_idx].death_info.is_none()
                        {
                            let cur_att_fp = state.actors[a_idx].footprint;
                            handle_actor_death(
                                state,
                                reg,
                                a_idx,
                                DeathInfo {
                                    death_tick: now,
                                    impact_tick: now,
                                    impulse_dir: compute_impulse_dir(ref_fp, cur_att_fp),
                                    impact_force: 6.0,
                                    hit_zone: HitZone::Torso,
                                    attacker_id: attacker_recoil_def_id,
                                    weapon_name: Some("Parry Recoil".into()),
                                },
                                events,
                            );
                        }
                    }
                }

                let impact_force = outcome.impact_force;
                let hit_zone = outcome.hit_zone;
                let tel_def_is_player = state.actors[def_idx].is_player;
                let tel_was_parried = outcome.parried;
                let tel_was_blocked = outcome.blocked;
                let tel_was_grazed = outcome.grazed;
                let tel_armour_absorb = outcome.armour.as_ref().map(|a| {
                    let abs = a.absorbed_slash + a.absorbed_pierce + a.absorbed_blunt;
                    (abs, a.armour_class)
                });
                let tel_total_dmg = outcome.total_damage;
                events.push(GameEvent::AttackResolved {
                    tick: now,
                    attacker_id,
                    attacker_name: attacker_snap.name.clone(),
                    defender_id: state.actors[def_idx].id,
                    defender_name: state.actors[def_idx].name.clone(),
                    weapon_name: tel.attack_name.clone(),
                    duration_ticks: rec_ticks,
                    impact_tick,
                    outcome,
                    is_ranged: tel_is_ranged,
                });
                if tel_total_dmg > 0 && state.actors[def_idx].is_alive() {
                    check_overchannel_interrupt_detonation(
                        state,
                        reg,
                        def_idx,
                        tel_total_dmg,
                        now,
                        events,
                    );
                }
                if tel_def_is_player {
                    if tel_was_parried {
                        award_player_skill_xp(
                            state,
                            reg,
                            SkillKind::BlockArmour,
                            reg.progression.xp_parry_hit,
                            now,
                            events,
                        );
                    } else if tel_was_blocked {
                        award_player_skill_xp(
                            state,
                            reg,
                            SkillKind::BlockArmour,
                            reg.progression.xp_block_hit,
                            now,
                            events,
                        );
                    }
                    if tel_was_grazed {
                        award_player_skill_xp(
                            state,
                            reg,
                            SkillKind::Dodge,
                            reg.progression.xp_dodge_telegraph_graze,
                            now,
                            events,
                        );
                    }
                    if let Some((abs, cls)) = tel_armour_absorb {
                        if abs > 0.5 {
                            let amt = if matches!(
                                cls,
                                crate::items::ArmourClass::Mail | crate::items::ArmourClass::Plate
                            ) {
                                reg.progression.xp_armour_absorb_heavy
                            } else {
                                reg.progression.xp_armour_absorb_light
                            };
                            award_player_skill_xp(
                                state,
                                reg,
                                SkillKind::BlockArmour,
                                amt,
                                now,
                                events,
                            );
                        }
                    }
                }

                if !state.actors[def_idx].is_alive() && state.actors[def_idx].death_info.is_none() {
                    let cur_fp = state.actors[def_idx].footprint;
                    let death_info = DeathInfo {
                        death_tick: now,
                        impact_tick,
                        impulse_dir: compute_impulse_dir(attacker_fp, cur_fp),
                        impact_force,
                        hit_zone,
                        attacker_id: Some(attacker_id),
                        weapon_name: Some(tel.attack_name.clone()),
                    };
                    handle_actor_death(state, reg, def_idx, death_info, events);
                }
            }
        }
        if tel.shape == "slam" || tel.shape.is_empty() {
            for &(tx, ty) in &tel.target_tiles {
                state.decals.insert((tx, ty), DecalKind::Scorch);
            }
        }
        // Bethesda-style Dodge XP: player actively sidestepped cleanly out of a nearby telegraphed strike
        if let Some(cur_p) = state.player() {
            if cur_p.is_alive() {
                let pfp = cur_p.footprint;
                let overlapped_tel = tel.target_tiles.iter().any(|&(tx, ty)| pfp.contains(tx, ty));
                if !overlapped_tel {
                    let near_tel = tel
                        .target_tiles
                        .iter()
                        .any(|&(tx, ty)| pfp.edge_distance(Footprint::new(tx, ty, 1, 1)) <= 3);
                    if near_tel {
                        award_player_skill_xp(
                            state,
                            reg,
                            SkillKind::Dodge,
                            reg.progression.xp_dodge_telegraph_full,
                            now,
                            events,
                        );
                    }
                }
            }
        }
        events.push(GameEvent::TelegraphExecuted {
            tick: now,
            actor_id: state.actors[a_idx].id,
            actor_name: state.actors[a_idx].name.clone(),
            attack_name: tel.attack_name,
            hits,
        });
        state.actors[a_idx].last_attack_tick = Some(now);
        if attacker_was_parried {
            let stagger_ticks = state.actors[a_idx].scale_ticks(
                reg.combat.parry_stagger_ticks,
                1.0,
                reg,
            );
            state.actors[a_idx].stagger_until_tick =
                state.actors[a_idx].stagger_until_tick.max(now + stagger_ticks);
            record_actor_action(
                &mut state.actors[a_idx],
                ActorActionKind::Stagger,
                now,
                stagger_ticks,
                None,
                None,
            );
            events.push(GameEvent::Info {
                tick: now,
                message: format!(
                    "PARRIED - {} is staggered for {stagger_ticks}t.",
                    state.actors[a_idx].name
                ),
            });
            return stagger_ticks;
        }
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

    let faction_ally_in_combat = {
        let my_id = state.actors[a_idx].id;
        let my_faction = &state.actors[a_idx].faction;
        !my_faction.is_empty()
            && state.actors.iter().any(|o| {
                o.id != my_id
                    && !o.is_player
                    && o.is_alive()
                    && o.faction == *my_faction
                    && o.disposition == Disposition::Hostile
                    && ((o.alert_state == AlertState::Alerted && o.challenge_until_tick <= now)
                        || o.telegraph.is_some()
                        || o.pending_attack.is_some())
            })
    };

    // Guaranteed pre-windup first-sight challenge window for parleyable dungeon enemies.
    // Uses full vision range so an unstealthed envoy entering a room (e.g. Tribute Chamber)
    // is hailed before auto-escalation; never hails a HIDDEN player sneaking behind an enemy
    // or while a same-faction ally is already actively fighting the player.
    if state.zone_id == ZoneId::Dungeon
        && state.actors[a_idx].dialogue_id.is_some()
        && state.actors[a_idx].disposition == Disposition::Hostile
        && state.actors[a_idx].alert_state != AlertState::Alerted
        && !state.actors[a_idx].challenged_player
        && !state.world_flags.contains("bloodstained")
        && !faction_ally_in_combat
        && !state.actors[p_idx].stealth_active
        && dist <= vision
        && can_enemy_see_player_with_props(
            &state.grid,
            &state.props,
            &state.actors[a_idx],
            &state.actors[p_idx],
            reg,
        )
    {
        let (acx, acy) = a_fp.center_f32();
        let (pcx, pcy) = p_fp.center_f32();
        let fdx = (pcx - acx).round() as i32;
        let fdy = (pcy - acy).round() as i32;
        if fdx != 0 || fdy != 0 {
            state.actors[a_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
        }
        let aname = state.actors[a_idx].name.clone();
        let extra_approach_ticks = (dist.saturating_sub(4) as u64) * 75;
        let peaceful_envoy_bonus = if state.actors[p_idx].equipment.main_hand.is_none()
            || state.actors[p_idx].has_any_patron_effect_kind(PatronEffectKind::Blessing, reg)
        {
            CHALLENGE_GRACE_TICKS
        } else {
            0
        };
        state.actors[a_idx].challenged_player = true;
        state.actors[a_idx].challenge_until_tick =
            now + CHALLENGE_GRACE_TICKS + extra_approach_ticks + peaceful_envoy_bonus;
        state.actors[a_idx].alert_state = AlertState::Suspicious;
        state.actors[a_idx].suspicious_target = Some((p_fp.x, p_fp.y));
        state.actors[a_idx].suspicious_wait_until_tick = 0;
        state.actors[a_idx].patrol_wait_until_tick = 0;
        state.actors[a_idx].patrol_scan_step = 0;
        let hail_line = state.actors[a_idx]
            .dialogue_id
            .as_deref()
            .and_then(|did| state.get_dialogue_def(did, reg))
            .and_then(|dlg| dlg.hail_bark.as_deref())
            .unwrap_or("Hold! State your business before I strike!");
        events.push(GameEvent::Info {
            tick: now,
            message: format!("{aname} hails you: \"{hail_line}\""),
        });
        let hold_ticks = PATROL_DWELL_STEP_TICKS;
        record_actor_action(
            &mut state.actors[a_idx],
            ActorActionKind::Wait,
            now,
            hold_ticks,
            None,
            None,
        );
        push_enemy_perception(
            events,
            state,
            reg,
            a_idx,
            p_idx,
            AlertState::Unaware,
            true,
            None,
            "challenge_grace",
        );
        push_enemy_decision(
            events,
            state,
            a_idx,
            "challenge_wait",
            Some((p_fp.x, p_fp.y)),
            Some(state.actors[p_idx].id),
            "first_sight_challenge",
        );
        return hold_ticks;
    }

    // Non-parleyable squadmates (e.g. Garrison Skirmisher) defer to a living, non-alerted parleyable
    // leader in the same faction instead of charging in and spoiling an unstealthed envoy's hail.
    if state.zone_id == ZoneId::Dungeon
        && state.actors[a_idx].dialogue_id.is_none()
        && !state.actors[a_idx].faction.is_empty()
        && state.actors[a_idx].disposition == Disposition::Hostile
        && state.actors[a_idx].alert_state != AlertState::Alerted
        && !state.actors[a_idx].challenged_player
        && !state.world_flags.contains("bloodstained")
        && !state.actors[p_idx].stealth_active
        && dist <= vision
        && can_enemy_see_player_with_props(
            &state.grid,
            &state.props,
            &state.actors[a_idx],
            &state.actors[p_idx],
            reg,
        )
    {
        let my_faction = state.actors[a_idx].faction.clone();
        let leader_info = state
            .actors
            .iter()
            .find(|o| {
                o.id != state.actors[a_idx].id
                    && !o.is_player
                    && o.is_alive()
                    && o.faction == my_faction
                    && o.dialogue_id.is_some()
                    && o.disposition == Disposition::Hostile
                    && o.alert_state != AlertState::Alerted
            })
            .map(|o| (o.name.clone(), o.challenge_until_tick));
        if let Some((leader_name, leader_until)) = leader_info {
            let (acx, acy) = a_fp.center_f32();
            let (pcx, pcy) = p_fp.center_f32();
            let fdx = (pcx - acx).round() as i32;
            let fdy = (pcy - acy).round() as i32;
            if fdx != 0 || fdy != 0 {
                state.actors[a_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
            }
            let aname = state.actors[a_idx].name.clone();
            let extra_approach_ticks = (dist.saturating_sub(4) as u64) * 75;
            let peaceful_envoy_bonus = if state.actors[p_idx].equipment.main_hand.is_none()
                || state.actors[p_idx].has_any_patron_effect_kind(PatronEffectKind::Blessing, reg)
            {
                CHALLENGE_GRACE_TICKS
            } else {
                0
            };
            let until = leader_until
                .max(now + CHALLENGE_GRACE_TICKS + extra_approach_ticks + peaceful_envoy_bonus);
            state.actors[a_idx].challenged_player = true;
            state.actors[a_idx].challenge_until_tick = until;
            state.actors[a_idx].alert_state = AlertState::Suspicious;
            state.actors[a_idx].suspicious_target = Some((p_fp.x, p_fp.y));
            state.actors[a_idx].suspicious_wait_until_tick = 0;
            state.actors[a_idx].patrol_wait_until_tick = 0;
            state.actors[a_idx].patrol_scan_step = 0;
            events.push(GameEvent::Info {
                tick: now,
                message: format!(
                    "{aname} holds steel, motioning you to speak with {leader_name}."
                ),
            });
            let hold_ticks = PATROL_DWELL_STEP_TICKS;
            record_actor_action(
                &mut state.actors[a_idx],
                ActorActionKind::Wait,
                now,
                hold_ticks,
                None,
                None,
            );
            push_enemy_perception(
                events,
                state,
                reg,
                a_idx,
                p_idx,
                AlertState::Unaware,
                true,
                None,
                "challenge_grace",
            );
            push_enemy_decision(
                events,
                state,
                a_idx,
                "challenge_wait",
                Some((p_fp.x, p_fp.y)),
                Some(state.actors[p_idx].id),
                "squad_defers_to_leader",
            );
            return hold_ticks;
        }
    }

    // Active Envoy / Village Watch confrontation grace window: hold post facing player without escalating
    if matches!(state.zone_id, ZoneId::Dungeon | ZoneId::Village)
        && state.actors[a_idx].challenge_until_tick > 0
    {
        let grace_broken = if state.zone_id == ZoneId::Dungeon {
            state.world_flags.contains("bloodstained") || faction_ally_in_combat
        } else {
            state.world_flags.contains("village_crime_unforgivable") || faction_ally_in_combat
        };
        let hostile = state.actors[a_idx].disposition == Disposition::Hostile;
        if grace_broken || !hostile {
            state.actors[a_idx].challenge_until_tick = 0;
            if hostile && faction_ally_in_combat {
                state.actors[a_idx].alert_state = AlertState::Alerted;
                state.actors[a_idx].suspicious_target = None;
            }
        } else if now < state.actors[a_idx].challenge_until_tick {
            if dist > vision {
                state.actors[a_idx].challenge_until_tick = 0;
                if state.actors[a_idx].alert_state == AlertState::Suspicious
                    && state.actors[a_idx].suspicious_target.is_none()
                {
                    state.actors[a_idx].suspicious_target = Some((p_fp.x, p_fp.y));
                }
            } else {
                if has_line_of_sight(&state.grid, a_fp, p_fp) {
                    let (acx, acy) = a_fp.center_f32();
                    let (pcx, pcy) = p_fp.center_f32();
                    let fdx = (pcx - acx).round() as i32;
                    let fdy = (pcy - acy).round() as i32;
                    if fdx != 0 || fdy != 0 {
                        state.actors[a_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
                    }
                }
                let hold_ticks = PATROL_DWELL_STEP_TICKS;
                record_actor_action(
                    &mut state.actors[a_idx],
                    ActorActionKind::Wait,
                    now,
                    hold_ticks,
                    None,
                    None,
                );
                push_enemy_perception(
                    events,
                    state,
                    reg,
                    a_idx,
                    p_idx,
                    AlertState::Suspicious,
                    true,
                    None,
                    "challenge_grace",
                );
                push_enemy_decision(
                    events,
                    state,
                    a_idx,
                    "challenge_wait",
                    Some((p_fp.x, p_fp.y)),
                    Some(state.actors[p_idx].id),
                    "active_challenge_grace",
                );
                return hold_ticks;
            }
        } else {
            state.actors[a_idx].challenge_until_tick = 0;
        }
    }

    // Perception check (Dungeon and Village use vision cones, stealth, patrols & corpse discovery)
    if matches!(state.zone_id, ZoneId::Dungeon | ZoneId::Village)
        || state.actors[a_idx].alert_state != AlertState::Alerted
    {
        let alert_before = state.actors[a_idx].alert_state;
        let sees_player = if matches!(state.zone_id, ZoneId::Dungeon | ZoneId::Village) {
            can_enemy_see_player_with_props(
                &state.grid,
                &state.props,
                &state.actors[a_idx],
                &state.actors[p_idx],
                reg,
            )
        } else {
            can_enemy_see_player(&state.grid, &state.actors[a_idx], &state.actors[p_idx], reg)
        };
        let spotted_ally: Option<(usize, String)> = state
            .actors
            .iter()
            .enumerate()
            .find(|&(_, ally)| {
                ally.is_alive()
                    && ally.is_player_ally
                    && is_in_vision_cone(
                        &state.grid,
                        &state.actors[a_idx],
                        ally.footprint,
                        state.actors[a_idx].vision_radius,
                    )
            })
            .map(|(i, ally)| (i, ally.name.clone()));
        let sees_party = sees_player || spotted_ally.is_some();
        let mut perc_reason = if sees_player {
            "in_vision_cone"
        } else if spotted_ally.is_some() {
            "spotted_ally"
        } else {
            classify_no_see_reason(state, reg, a_idx, p_idx)
        };
        if sees_party {
            if state.actors[a_idx].alert_state != AlertState::Alerted {
                let aid = state.actors[a_idx].id;
                let aname = state.actors[a_idx].name.clone();
                state.actors[a_idx].alert_state = AlertState::Alerted;
                state.actors[a_idx].suspicious_target = None;
                state.actors[a_idx].suspicious_wait_until_tick = 0;
                if sees_player {
                    state.actors[p_idx].stealth_active = false;
                    state.telemetry.times_spotted += 1;
                    events.push(GameEvent::PlayerSpotted {
                        tick: now,
                        spotter_id: aid,
                        spotter_name: aname.clone(),
                    });
                    events.push(GameEvent::Info {
                        tick: now,
                        message: format!("{aname} spotted you!"),
                    });
                } else if let Some((_, ref ally_name)) = spotted_ally {
                    events.push(GameEvent::Info {
                        tick: now,
                        message: format!("{aname} spots {ally_name} and sounds the alarm!"),
                    });
                }
            }
            push_enemy_perception(events, state, reg, a_idx, p_idx, alert_before, sees_player, None, perc_reason);
        } else if state.actors[a_idx].alert_state == AlertState::Alerted
            && !has_line_of_sight(&state.grid, a_fp, p_fp)
            && !state.actors.iter().any(|ally| {
                ally.is_alive()
                    && ally.is_player_ally
                    && has_line_of_sight(&state.grid, a_fp, ally.footprint)
            })
            && !(state.zone_id == ZoneId::Village
                && state.actors[a_idx].watches_property
                && state.world_flags.contains("village_theft_caught"))
        {
            // Lost sight: search the last place the player could be seen instead of tracking forever
            state.actors[a_idx].alert_state = AlertState::Suspicious;
            state.actors[a_idx].suspicious_target = Some((p_fp.x, p_fp.y));
            state.actors[a_idx].suspicious_wait_until_tick = 0;
            state.actors[a_idx].noise_awareness = 0;
            perc_reason = "lost_los_cooling";
        }
        if !sees_party && state.actors[a_idx].alert_state != AlertState::Alerted {
            // Corpse discovery check for unaware actors (guards recognize fallen allies in their faction family)
            let mut corpse_spotted_id = None;
            if state.actors[a_idx].alert_state == AlertState::Unaware {
                let my_faction = state.actors[a_idx].faction.clone();
                let my_prefix = my_faction.split('_').next().unwrap_or(my_faction.as_str());
                let found_corpse = state
                    .actors
                    .iter()
                    .find(|c| {
                        let same_family = c.faction == my_faction
                            || (!my_prefix.is_empty()
                                && my_prefix != "neutral"
                                && c.faction.split('_').next() == Some(my_prefix));
                        !c.is_alive()
                            && c.death_info.is_some()
                            && same_family
                            && !state.actors[a_idx].investigated_corpse_ids.contains(&c.id)
                            && is_in_vision_cone(
                                &state.grid,
                                &state.actors[a_idx],
                                c.footprint,
                                state.actors[a_idx].vision_radius,
                            )
                    })
                    .map(|c| (c.id, c.footprint.x, c.footprint.y, c.name.clone()));
                if let Some((cid, cx, cy, cname)) = found_corpse {
                    let aname = state.actors[a_idx].name.clone();
                    state.actors[a_idx].investigated_corpse_ids.insert(cid);
                    state.actors[a_idx].alert_state = AlertState::Suspicious;
                    state.actors[a_idx].suspicious_target = Some((cx, cy));
                    state.actors[a_idx].suspicious_wait_until_tick = 0;
                    corpse_spotted_id = Some(cid);
                    perc_reason = "spotted_corpse";
                    events.push(GameEvent::Info {
                        tick: now,
                        message: format!("{aname} discovers {cname}'s body and investigates!"),
                    });
                }
            }
            push_enemy_perception(
                events,
                state,
                reg,
                a_idx,
                p_idx,
                alert_before,
                false,
                corpse_spotted_id,
                perc_reason,
            );

            // Suspicious investigation movement
            if state.actors[a_idx].alert_state == AlertState::Suspicious {
                if let Some((tx, ty)) = state.actors[a_idx].suspicious_target {
                    let goal_fp = Footprint::new(tx, ty, 1, 1);
                    if a_fp.edge_distance(goal_fp) <= 1 {
                        let wait_until = state.actors[a_idx].suspicious_wait_until_tick;
                        if wait_until == 0 {
                            state.actors[a_idx].suspicious_wait_until_tick =
                                now + PATROL_DWELL_STEP_TICKS * 4;
                            state.actors[a_idx].facing =
                                left_perp_facing(state.actors[a_idx].facing);
                            let hold_ticks = PATROL_DWELL_STEP_TICKS;
                            record_actor_action(
                                &mut state.actors[a_idx],
                                ActorActionKind::Wait,
                                now,
                                hold_ticks,
                                None,
                                None,
                            );
                            return hold_ticks;
                        } else if now < wait_until {
                            let cur_f = state.actors[a_idx].facing;
                            let opp = (-cur_f.0.signum(), -cur_f.1.signum());
                            if opp != (0, 0) {
                                state.actors[a_idx].facing = opp;
                            }
                            let hold_ticks = PATROL_DWELL_STEP_TICKS;
                            record_actor_action(
                                &mut state.actors[a_idx],
                                ActorActionKind::Wait,
                                now,
                                hold_ticks,
                                None,
                                None,
                            );
                            return hold_ticks;
                        } else {
                            reset_actor_to_patrol(&mut state.actors[a_idx]);
                        }
                    } else {
                        let aid = state.actors[a_idx].id;
                        if let Some((dx, dy)) =
                            next_footprint_step(&state.grid, aid, a_fp, goal_fp, &state.actors)
                        {
                            let nfp = a_fp.shifted(dx, dy);
                            if state.grid.can_place_footprint(nfp)
                                && state.is_footprint_free(nfp, Some(aid))
                            {
                                state.actors[a_idx].footprint = nfp;
                                state.actors[a_idx].facing = (dx, dy);
                                let mv_ticks =
                                    state.actors[a_idx].move_ticks(dx, dy, false, reg);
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
                                    x: nfp.x,
                                    y: nfp.y,
                                    duration_ticks: mv_ticks,
                                    nudged: false,
                                });
                                let reason = if state.actors[a_idx].noise_awareness > 0 {
                                    "moving_to_noise"
                                } else {
                                    "moving_to_last_seen"
                                };
                                let dec = if state.actors[a_idx].noise_awareness > 0 {
                                    "investigate_noise"
                                } else {
                                    "investigate_corpse"
                                };
                                push_enemy_decision(
                                    events,
                                    state,
                                    a_idx,
                                    dec,
                                    Some((tx, ty)),
                                    None,
                                    reason,
                                );
                                return mv_ticks;
                            }
                        } else {
                            // No route (e.g. closed door): give up the search
                            reset_actor_to_patrol(&mut state.actors[a_idx]);
                        }
                    }
                } else {
                    // Suspicious with no investigation target (e.g. post-hail dead end): return to patrol
                    reset_actor_to_patrol(&mut state.actors[a_idx]);
                }
            }

            // Ping-pong waypoint patrol loop with dwell & facing scan for unaware actors
            if state.actors[a_idx].alert_state == AlertState::Unaware
                && !state.actors[a_idx].patrol_waypoints.is_empty()
            {
                let aid = state.actors[a_idx].id;
                let targeted_by_stealthed_melee = state.actors[p_idx].is_alive()
                    && state.actors[p_idx].stealth_active
                    && state.actors[p_idx].pending_attack.as_ref().is_some_and(|pa| {
                        !pa.resolved
                            && pa.impact_tick > now
                            && pa.target_ids.contains(&aid)
                            && !reg.weapons.get(&pa.weapon_def_id).is_some_and(|w| w.is_ranged)
                    });
                if targeted_by_stealthed_melee {
                    let hold_ticks = PATROL_DWELL_STEP_TICKS;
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
                let wp_len = state.actors[a_idx].patrol_waypoints.len();
                let mut wp_idx = state.actors[a_idx].patrol_index % wp_len;
                let (mut wx, mut wy) = state.actors[a_idx].patrol_waypoints[wp_idx];

                if a_fp.x == wx && a_fp.y == wy {
                    if wp_len == 1 {
                        let hold_ticks = PATROL_DWELL_STEP_TICKS;
                        record_actor_action(
                            &mut state.actors[a_idx],
                            ActorActionKind::Wait,
                            now,
                            hold_ticks,
                            None,
                            None,
                        );
                        push_enemy_decision(
                            events,
                            state,
                            a_idx,
                            "patrol_dwell_scan",
                            Some((wx, wy)),
                            None,
                            "scanning_at_waypoint",
                        );
                        return hold_ticks;
                    }
                    let scan_step = state.actors[a_idx].patrol_scan_step;
                    let wait_until = state.actors[a_idx].patrol_wait_until_tick;
                    if scan_step == 0 {
                        state.actors[a_idx].patrol_wait_until_tick =
                            now + PATROL_DWELL_STEP_TICKS * PATROL_DWELL_STEPS;
                        state.actors[a_idx].patrol_scan_step = 1;
                        state.actors[a_idx].facing =
                            left_perp_facing(state.actors[a_idx].facing);
                        let hold_ticks = PATROL_DWELL_STEP_TICKS;
                        record_actor_action(
                            &mut state.actors[a_idx],
                            ActorActionKind::Wait,
                            now,
                            hold_ticks,
                            None,
                            None,
                        );
                        push_enemy_decision(
                            events,
                            state,
                            a_idx,
                            "patrol_dwell_scan",
                            Some((wx, wy)),
                            None,
                            "scanning_at_waypoint",
                        );
                        return hold_ticks;
                    } else if now < wait_until {
                        if scan_step == 1 {
                            let cur_f = state.actors[a_idx].facing;
                            let opp = (-cur_f.0.signum(), -cur_f.1.signum());
                            if opp != (0, 0) {
                                state.actors[a_idx].facing = opp;
                            }
                            state.actors[a_idx].patrol_scan_step = 2;
                        } else if scan_step == 2 {
                            let (next_idx, _) = advance_ping_pong_index(
                                wp_len,
                                wp_idx,
                                state.actors[a_idx].patrol_dir,
                            );
                            let next_wp = state.actors[a_idx].patrol_waypoints[next_idx];
                            if let Some(dir) = cardinal_or_diag_dir((wx, wy), next_wp) {
                                state.actors[a_idx].facing = dir;
                            }
                            state.actors[a_idx].patrol_scan_step = 3;
                        }
                        let hold_ticks = PATROL_DWELL_STEP_TICKS;
                        record_actor_action(
                            &mut state.actors[a_idx],
                            ActorActionKind::Wait,
                            now,
                            hold_ticks,
                            None,
                            None,
                        );
                        push_enemy_decision(
                            events,
                            state,
                            a_idx,
                            "patrol_dwell_scan",
                            Some((wx, wy)),
                            None,
                            "scanning_at_waypoint",
                        );
                        return hold_ticks;
                    } else {
                        state.actors[a_idx].patrol_wait_until_tick = 0;
                        state.actors[a_idx].patrol_scan_step = 0;
                        let (next_idx, next_dir) = advance_ping_pong_index(
                            wp_len,
                            wp_idx,
                            state.actors[a_idx].patrol_dir,
                        );
                        state.actors[a_idx].patrol_index = next_idx;
                        state.actors[a_idx].patrol_dir = next_dir;
                        wp_idx = next_idx;
                        let next_wp = state.actors[a_idx].patrol_waypoints[wp_idx];
                        wx = next_wp.0;
                        wy = next_wp.1;
                    }
                }

                {
                    let aid = state.actors[a_idx].id;
                    let goal_fp = Footprint::new(wx, wy, a_fp.w, a_fp.h);
                    if let Some((dx, dy)) =
                        next_footprint_step_exact(&state.grid, aid, a_fp, goal_fp, &state.actors)
                    {
                        let nfp = a_fp.shifted(dx, dy);
                        if state.grid.can_place_footprint(nfp)
                            && state.is_footprint_free(nfp, Some(aid))
                        {
                            state.actors[a_idx].footprint = nfp;
                            state.actors[a_idx].facing = (dx, dy);
                            state.actors[a_idx].patrol_wait_until_tick = 0;
                            state.actors[a_idx].patrol_scan_step = 0;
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
                                x: nfp.x,
                                y: nfp.y,
                                duration_ticks: mv_ticks,
                                nudged: false,
                            });
                            push_enemy_decision(
                                events,
                                state,
                                a_idx,
                                "patrol_step",
                                Some((wx, wy)),
                                None,
                                "waypoint_patrol",
                            );
                            return mv_ticks;
                        }
                        let hold_ticks = PATROL_DWELL_STEP_TICKS;
                        record_actor_action(
                            &mut state.actors[a_idx],
                            ActorActionKind::Wait,
                            now,
                            hold_ticks,
                            None,
                            None,
                        );
                        push_enemy_decision(
                            events,
                            state,
                            a_idx,
                            "patrol_dwell_scan",
                            Some((wx, wy)),
                            None,
                            "scanning_at_waypoint",
                        );
                        return hold_ticks;
                    }
                    // No route (e.g. closed door or actor standing on waypoint): wait and reverse cleanly
                    if wp_len >= 2 {
                        let new_dir = -normalized_patrol_dir(state.actors[a_idx].patrol_dir);
                        let (rev_idx, clamped_dir) =
                            advance_ping_pong_index(wp_len, wp_idx, new_dir);
                        state.actors[a_idx].patrol_index = rev_idx;
                        state.actors[a_idx].patrol_dir = clamped_dir;
                    }
                    let hold_ticks = PATROL_DWELL_STEP_TICKS;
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
            }

            if state.actors[a_idx].alert_state == AlertState::Unaware
                && state.actors[a_idx].noise_awareness > 0
                && now.saturating_sub(state.actors[a_idx].last_noise_heard_tick) >= 150
            {
                state.actors[a_idx].noise_awareness =
                    state.actors[a_idx].noise_awareness.saturating_sub(1);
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
            return idle_ticks;
        }
    } else if dist > vision || !has_line_of_sight(&state.grid, a_fp, p_fp) {
        if !(ai_type == AiArchetype::VerminFlanker && dist <= 14) {
            if state.actors[a_idx].alert_state == AlertState::Unaware
                && state.actors[a_idx].noise_awareness > 0
                && now.saturating_sub(state.actors[a_idx].last_noise_heard_tick) >= 150
            {
                state.actors[a_idx].noise_awareness =
                    state.actors[a_idx].noise_awareness.saturating_sub(1);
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
            return idle_ticks;
        }
    }

    // Deterministic threat-weighted target selection across {player} ∪ {living is_player_ally}.
    // Strongly weights combatants pinning this enemy in melee contact or who recently struck it,
    // breaking ties deterministically by distance/ally-engagement/actor ID rather than defaulting to player.
    let my_last_att = state.actors[a_idx].last_attacker_id;
    let my_last_att_tick = state.actors[a_idx].last_attacked_tick;
    let my_reach = state.actors[a_idx].weapon_reach(reg);
    let melee_band = my_reach.clamp(1, 2);
    let tgt_idx: usize = state
        .actors
        .iter()
        .enumerate()
        .filter(|&(idx, cand)| {
            idx != a_idx && cand.is_alive() && (cand.is_player || cand.is_player_ally)
        })
        .min_by_key(|&(idx, cand)| {
            let d = a_fp.edge_distance(cand.footprint);
            let los = has_line_of_sight(&state.grid, a_fp, cand.footprint);
            let mut threat_score = (d as i32) * 10;
            if d <= melee_band {
                threat_score -= 18;
                if cand.is_player_ally {
                    threat_score -= 8;
                }
            }
            if my_last_att == Some(cand.id) && now.saturating_sub(my_last_att_tick) <= 450 {
                threat_score -= 28;
            }
            (
                u8::from(!los),
                threat_score,
                d,
                u8::from(!cand.is_player_ally),
                state.actors[idx].id,
            )
        })
        .map(|(idx, _)| idx)
        .unwrap_or(p_idx);
    let tgt_fp = state.actors[tgt_idx].footprint;
    let tgt_id = state.actors[tgt_idx].id;
    let dist = a_fp.edge_distance(tgt_fp);
    let reach = state.actors[a_idx].weapon_reach(reg);
    let has_los = has_line_of_sight(&state.grid, a_fp, tgt_fp);
    let tgt_holds_ranged = state.actors[tgt_idx]
        .equipment
        .main_weapon_def(reg)
        .is_some_and(|w| w.is_ranged);

    // RangedSkirmisher (e.g., Ironcrown Crossbowman): seek clear firing lanes behind shield-bearers,
    // step back cautiously if crowded in melee, telegraph bolt_line cleanly, and spend stamina/reload ticks.
    if ai_type == AiArchetype::RangedSkirmisher {
        if let Some(weapon) = state.actors[a_idx].equipment.main_weapon_def(reg).cloned() {
            let stam_cost = actor_weapon_stamina_cost(&state.actors[a_idx], &weapon, reg);
            let max_s = state.actors[a_idx].max_stamina.max(1);
            let aid = state.actors[a_idx].id;
            if (state.actors[a_idx].stamina as f32 / max_s as f32) >= 0.65 {
                state.actors[a_idx].stepped_back_since_attack = false;
            }

            // 1. If crowded into melee (dist <= 2), take one cautious step back to reopen spacing
            if dist <= 2 && !state.actors[a_idx].stepped_back_since_attack {
                const STEP_DIRS: [(i32, i32); 8] = [
                    (1, 0), (-1, 0), (0, 1), (0, -1),
                    (1, 1), (1, -1), (-1, 1), (-1, -1),
                ];
                let mut best_step: Option<((i32, i32), Footprint, u32)> = None;
                for &(sdx, sdy) in &STEP_DIRS {
                    if sdx != 0 && sdy != 0 {
                        let ax = a_fp.shifted(sdx, 0);
                        let ay = a_fp.shifted(0, sdy);
                        if !state.grid.can_place_footprint(ax) || !state.grid.can_place_footprint(ay) {
                            continue;
                        }
                    }
                    let cand = a_fp.shifted(sdx, sdy);
                    let nd = cand.edge_distance(tgt_fp);
                    if nd <= dist
                        || !state.grid.can_place_footprint(cand)
                        || !state.is_footprint_free(cand, Some(aid))
                    {
                        continue;
                    }
                    if best_step.is_none_or(|(_, _, bd)| nd > bd) {
                        best_step = Some(((sdx, sdy), cand, nd));
                    }
                }
                if let Some(((sdx, sdy), next_fp, _)) = best_step {
                    state.actors[a_idx].footprint = next_fp;
                    let (ncx, ncy) = next_fp.center_f32();
                    let (tcx, tcy) = tgt_fp.center_f32();
                    let fdx = (tcx - ncx).round() as i32;
                    let fdy = (tcy - ncy).round() as i32;
                    if fdx != 0 || fdy != 0 {
                        state.actors[a_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
                    }
                    state.actors[a_idx].stepped_back_since_attack = true;
                    let mv_ticks = state.actors[a_idx].move_ticks(sdx, sdy, false, reg);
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
                    push_enemy_decision(
                        events,
                        state,
                        a_idx,
                        "ranged_step_back",
                        Some((next_fp.x, next_fp.y)),
                        Some(tgt_id),
                        "crowded_in_melee",
                    );
                    return mv_ticks;
                }
            }

            // 2. If Winded or short on stamina, pause to reload / catch breath
            if state.actors[a_idx].stamina < stam_cost || state.actors[a_idx].is_winded_at(now, reg)
            {
                let breath_ticks = state.actors[a_idx].scale_ticks(70, 1.0, reg);
                state.actors[a_idx].stamina = (state.actors[a_idx].stamina + 16).min(max_s);
                if state.actors[a_idx].stamina >= stam_cost
                    && !state.actors[a_idx].is_winded_by_stamina(reg)
                {
                    state.actors[a_idx].winded_until_tick = 0;
                    state.actors[a_idx].stepped_back_since_attack = false;
                }
                record_actor_action(
                    &mut state.actors[a_idx],
                    ActorActionKind::Wait,
                    now,
                    breath_ticks,
                    None,
                    None,
                );
                push_enemy_decision(
                    events,
                    state,
                    a_idx,
                    "ranged_reload_breath",
                    None,
                    Some(tgt_id),
                    "winded_or_reloading",
                );
                return breath_ticks;
            }

            // 3. If in weapon reach with LOS, check clear bolt lane (sidestep if a friendly shield-bearer blocks the line)
            if dist <= reach && has_los {
                let bolt_tiles = compute_bolt_line_tiles(&state.grid, a_fp, tgt_fp, weapon.reach_tiles);
                let hits_target_tile = bolt_tiles.iter().any(|&(tx, ty)| tgt_fp.contains(tx, ty));
                let friendly_in_lane = bolt_tiles.iter().take_while(|&&(tx, ty)| !tgt_fp.contains(tx, ty)).any(|&(tx, ty)| {
                    state.actors.iter().any(|o| {
                        o.id != aid
                            && o.is_alive()
                            && !o.is_hostile_to(&state.actors[a_idx])
                            && o.footprint.contains(tx, ty)
                    })
                });
                if friendly_in_lane || !hits_target_tile {
                    const SIDE_DIRS: [(i32, i32); 8] = [
                        (1, 0), (-1, 0), (0, 1), (0, -1),
                        (1, 1), (1, -1), (-1, 1), (-1, -1),
                    ];
                    let mut best_lane_step: Option<((i32, i32), Footprint)> = None;
                    for &(sdx, sdy) in &SIDE_DIRS {
                        if sdx != 0 && sdy != 0 {
                            let ax = a_fp.shifted(sdx, 0);
                            let ay = a_fp.shifted(0, sdy);
                            if !state.grid.can_place_footprint(ax) || !state.grid.can_place_footprint(ay) {
                                continue;
                            }
                        }
                        let cand = a_fp.shifted(sdx, sdy);
                        if !state.grid.can_place_footprint(cand)
                            || !state.is_footprint_free(cand, Some(aid))
                            || cand.edge_distance(tgt_fp) > weapon.reach_tiles
                        {
                            continue;
                        }
                        let cand_ray = compute_bolt_line_tiles(&state.grid, cand, tgt_fp, weapon.reach_tiles);
                        let cand_reaches = cand_ray.iter().any(|&(tx, ty)| tgt_fp.contains(tx, ty));
                        let cand_blocked = cand_ray.iter().take_while(|&&(tx, ty)| !tgt_fp.contains(tx, ty)).any(|&(tx, ty)| {
                            state.actors.iter().any(|o| {
                                o.id != aid
                                    && o.is_alive()
                                    && !o.is_hostile_to(&state.actors[a_idx])
                                    && o.footprint.contains(tx, ty)
                            })
                        });
                        if cand_reaches && !cand_blocked {
                            best_lane_step = Some(((sdx, sdy), cand));
                            break;
                        }
                    }
                    if let Some(((sdx, sdy), next_fp)) = best_lane_step {
                        state.actors[a_idx].footprint = next_fp;
                        let (ncx, ncy) = next_fp.center_f32();
                        let (tcx, tcy) = tgt_fp.center_f32();
                        let fdx = (tcx - ncx).round() as i32;
                        let fdy = (tcy - ncy).round() as i32;
                        if fdx != 0 || fdy != 0 {
                            state.actors[a_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
                        }
                        let mv_ticks = state.actors[a_idx].move_ticks(sdx, sdy, false, reg);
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
                        push_enemy_decision(
                            events,
                            state,
                            a_idx,
                            "seek_firing_lane",
                            Some((next_fp.x, next_fp.y)),
                            Some(tgt_id),
                            "clearing_squadmate_lane",
                        );
                        return mv_ticks;
                    }
                }

                if hits_target_tile && !bolt_tiles.is_empty() {
                    let (acx, acy) = a_fp.center_f32();
                    let (tcx, tcy) = tgt_fp.center_f32();
                    let fdx = (tcx - acx).round() as i32;
                    let fdy = (tcy - acy).round() as i32;
                    if fdx != 0 || fdy != 0 {
                        state.actors[a_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
                    }
                    let tile_count = bolt_tiles.len();
                    let windup = weapon.windup_ticks.unwrap_or(115);
                    let executes_at_tick = now + windup;
                    let attack_name = format!("{} Bolt", weapon.name);
                    state.actors[a_idx].stamina = (state.actors[a_idx].stamina - stam_cost).max(0);
                    state.actors[a_idx].stepped_back_since_attack = false;
                    state.actors[a_idx].shield_advancing = false;
                    if state.actors[a_idx].is_winded_by_stamina(reg) {
                        state.actors[a_idx].winded_until_tick =
                            executes_at_tick + reg.combat.winded_recovery_ticks;
                    }
                    state.actors[a_idx].telegraph = Some(TelegraphedAttack {
                        attack_name: attack_name.clone(),
                        target_tiles: bolt_tiles,
                        stagger_power: weapon.stagger_power,
                        executes_at_tick,
                        shape: weapon
                            .telegraph_shape
                            .clone()
                            .unwrap_or_else(|| "bolt_line".to_string()),
                        weapon_def_id: weapon.id.clone(),
                        stance_id: state.actors[a_idx].stance_id.clone(),
                        push_dir: None,
                        push_tiles: 0,
                        recovery_ticks: weapon.reload_ticks.max(90),
                        is_ranged: true,
                    });
                    events.push(GameEvent::TelegraphStarted {
                        tick: now,
                        actor_id: aid,
                        actor_name: state.actors[a_idx].name.clone(),
                        attack_name,
                        tile_count,
                        executes_at_tick,
                    });
                    let tgt_center = (
                        tgt_fp.x as f32 + tgt_fp.w as f32 * 0.5,
                        tgt_fp.y as f32 + tgt_fp.h as f32 * 0.5,
                    );
                    record_actor_action(
                        &mut state.actors[a_idx],
                        ActorActionKind::Windup,
                        now,
                        windup,
                        None,
                        Some(tgt_center),
                    );
                    push_enemy_decision(
                        events,
                        state,
                        a_idx,
                        "windup_bolt_line",
                        Some((tgt_fp.x, tgt_fp.y)),
                        Some(tgt_id),
                        "ranged_bolt_telegraph",
                    );
                    return windup;
                }
            }
        }
    }

    // TelegraphedBrute winds up a visible multi-tile smash scheduled at exact tick
    if ai_type == AiArchetype::TelegraphedBrute && dist <= reach + 1 && has_los {
        let weapon_def = state.actors[a_idx].equipment.main_weapon_def(reg).cloned();
        let stam_cost = weapon_def
            .as_ref()
            .map(|w| actor_weapon_stamina_cost(&state.actors[a_idx], w, reg))
            .unwrap_or(20);
        // When winded or lacking stamina for another heavy slam, pause visibly to catch breath
        if state.actors[a_idx].stamina < stam_cost || state.actors[a_idx].is_winded_at(now, reg) {
            let pause_ticks = reg.combat.winded_brute_recovery_ticks;
            let max_s = state.actors[a_idx].max_stamina;
            state.actors[a_idx].stamina = (state.actors[a_idx].stamina + 34).min(max_s);
            state.actors[a_idx].winded_until_tick = now + pause_ticks;
            let aname = state.actors[a_idx].name.clone();
            events.push(GameEvent::Info {
                tick: now,
                message: format!("{aname} is WINDED and pauses to catch breath!"),
            });
            record_actor_action(
                &mut state.actors[a_idx],
                ActorActionKind::Wait,
                now,
                pause_ticks,
                None,
                None,
            );
            push_enemy_decision(
                events,
                state,
                a_idx,
                "catch_breath_winded",
                None,
                Some(state.actors[p_idx].id),
                "brute_winded_opening",
            );
            return pause_ticks;
        }
        let target_tiles = compute_ogre_telegraph_tiles(&state.grid, a_fp, tgt_fp, reach);
        if !target_tiles.is_empty() {
            let tile_count = target_tiles.len();
            let weapon_name = weapon_def
                .as_ref()
                .map(|w| w.name.as_str())
                .unwrap_or("Heavy");
            let attack_name = format!("{weapon_name} Sweep");
            let windup = weapon_def
                .as_ref()
                .and_then(|w| w.windup_ticks)
                .unwrap_or(BASE_OGRE_WINDUP_TICKS);
            let executes_at_tick = now + windup;
            state.actors[a_idx].stamina = (state.actors[a_idx].stamina - stam_cost).max(0);
            if state.actors[a_idx].is_winded_by_stamina(reg) {
                state.actors[a_idx].winded_until_tick =
                    executes_at_tick + BASE_OGRE_RECOVERY_TICKS as u64 + 40;
            }
            let (acx, acy) = a_fp.center_f32();
            let (pcx, pcy) = tgt_fp.center_f32();
            let pdx = pcx - acx;
            let pdy = pcy - acy;
            let fdx = pdx.round() as i32;
            let fdy = pdy.round() as i32;
            if fdx != 0 || fdy != 0 {
                state.actors[a_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
            }
            let push_dir = if pdx.abs() >= pdy.abs() {
                (if pdx >= 0.0 { 1 } else { -1 }, 0)
            } else {
                (0, if pdy >= 0.0 { 1 } else { -1 })
            };
            state.actors[a_idx].telegraph = Some(TelegraphedAttack {
                attack_name: attack_name.clone(),
                target_tiles,
                stagger_power: weapon_def.as_ref().map(|w| w.stagger_power).unwrap_or(30),
                executes_at_tick,
                shape: weapon_def
                    .as_ref()
                    .and_then(|w| w.telegraph_shape.clone())
                    .unwrap_or_else(|| "slam".to_string()),
                weapon_def_id: weapon_def
                    .as_ref()
                    .map(|w| w.id.clone())
                    .unwrap_or_default(),
                stance_id: state.actors[a_idx].stance_id.clone(),
                push_dir: Some(push_dir),
                push_tiles: weapon_def.as_ref().map(|w| w.push_tiles).unwrap_or(0),
                recovery_ticks: BASE_OGRE_RECOVERY_TICKS,
                is_ranged: false,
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
                tgt_fp.x as f32 + tgt_fp.w as f32 * 0.5,
                tgt_fp.y as f32 + tgt_fp.h as f32 * 0.5,
            );
            record_actor_action(
                &mut state.actors[a_idx],
                ActorActionKind::Windup,
                now,
                windup,
                None,
                Some(p_center),
            );
            push_enemy_decision(
                events,
                state,
                a_idx,
                "windup_sweep",
                Some((tgt_fp.x, tgt_fp.y)),
                Some(tgt_id),
                "telegraphed_brute_in_range",
            );
            return windup;
        }
    }

    // Standard melee attack, cautious low-stamina step-back, or hold (idle guard) if in reach
    if dist <= reach && has_los {
        // Face target before engaging (never triggers while a telegraph is already active)
        let (acx, acy) = a_fp.center_f32();
        let (pcx, pcy) = tgt_fp.center_f32();
        let fdx = (pcx - acx).round() as i32;
        let fdy = (pcy - acy).round() as i32;
        if fdx != 0 || fdy != 0 {
            state.actors[a_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
        }

        if let Some(weapon) = state.actors[a_idx].equipment.main_weapon_def(reg).cloned() {
            let stam_cost = actor_weapon_stamina_cost(&state.actors[a_idx], &weapon, reg);
            let max_s = state.actors[a_idx].max_stamina.max(1);
            if (state.actors[a_idx].stamina as f32 / max_s as f32) >= 0.65 {
                state.actors[a_idx].stepped_back_since_attack = false;
            }
            let is_low_stam = state.actors[a_idx].stamina < stam_cost
                || state.actors[a_idx].is_winded_at(now, reg);
            if is_low_stam {
                state.actors[a_idx].shield_advancing = false;
                let aid = state.actors[a_idx].id;
                // Humanoid TacticalSoldier cautiously steps back ONCE to recover breath (capped to prevent infinite kiting)
                if ai_type == AiArchetype::TacticalSoldier
                    && !state.actors[a_idx].stepped_back_since_attack
                {
                    const STEP_DIRS: [(i32, i32); 8] = [
                        (1, 0), (-1, 0), (0, 1), (0, -1),
                        (1, 1), (1, -1), (-1, 1), (-1, -1),
                    ];
                    let mut best_step: Option<((i32, i32), Footprint, u32)> = None;
                    for &(sdx, sdy) in &STEP_DIRS {
                        if sdx != 0 && sdy != 0 {
                            let ax = a_fp.shifted(sdx, 0);
                            let ay = a_fp.shifted(0, sdy);
                            if !state.grid.can_place_footprint(ax)
                                || !state.grid.can_place_footprint(ay)
                            {
                                continue;
                            }
                        }
                        let cand = a_fp.shifted(sdx, sdy);
                        let nd = cand.edge_distance(tgt_fp);
                        if nd <= dist
                            || !state.grid.can_place_footprint(cand)
                            || !state.is_footprint_free(cand, Some(aid))
                        {
                            continue;
                        }
                        let has_hazard = cand.tiles().into_iter().any(|pos| {
                            state.tile_hazards.get(&pos).is_some_and(|list| {
                                list.iter().any(|h| {
                                    reg.magic
                                        .hazard(&h.hazard_id)
                                        .is_some_and(|hd| hd.damage_per_pulse > 0)
                                })
                            })
                        });
                        if has_hazard {
                            continue;
                        }
                        if best_step.is_none_or(|(_, _, bd)| nd > bd) {
                            best_step = Some(((sdx, sdy), cand, nd));
                        }
                    }
                    if let Some(((sdx, sdy), next_fp, _)) = best_step {
                        state.actors[a_idx].footprint = next_fp;
                        // Keep facing toward target while stepping back cautiously
                        state.actors[a_idx].stepped_back_since_attack = true;
                        state.actors[a_idx].stamina =
                            (state.actors[a_idx].stamina + 12).min(max_s);
                        let mv_ticks = state.actors[a_idx].move_ticks(sdx, sdy, false, reg);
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
                        push_enemy_decision(
                            events,
                            state,
                            a_idx,
                            "step_back_recover",
                            Some((next_fp.x, next_fp.y)),
                            Some(tgt_id),
                            "low_stamina_spacing",
                        );
                        return mv_ticks;
                    }
                }
                // Cornered or already stepped back once: catch breath in place
                let breath_ticks = state.actors[a_idx].scale_ticks(65, 1.0, reg);
                state.actors[a_idx].stamina = (state.actors[a_idx].stamina + 14).min(max_s);
                if state.actors[a_idx].stamina >= stam_cost
                    && !state.actors[a_idx].is_winded_by_stamina(reg)
                {
                    state.actors[a_idx].winded_until_tick = 0;
                    state.actors[a_idx].stepped_back_since_attack = false;
                }
                record_actor_action(
                    &mut state.actors[a_idx],
                    ActorActionKind::Wait,
                    now,
                    breath_ticks,
                    None,
                    None,
                );
                push_enemy_decision(
                    events,
                    state,
                    a_idx,
                    "catch_breath",
                    None,
                    Some(tgt_id),
                    "winded_recover_stamina",
                );
                return breath_ticks;
            }

            // Always attack a staggered/prone target (counter); otherwise attack with `aggression` or hold idle
            let player_vulnerable =
                state.actors[tgt_idx].is_staggered_at(now) || state.actors[tgt_idx].is_prone;
            if !player_vulnerable
                && state.actors[a_idx].can_active_guard(reg)
                && !state.rng.gen_bool(state.actors[a_idx].aggression as f64)
            {
                let hold_ticks = state.actors[a_idx].scale_ticks(BASE_IDLE_TICKS, 1.0, reg);
                state.actors[a_idx].stamina = (state.actors[a_idx].stamina + 8).min(max_s);
                state.actors[a_idx].shield_advancing = tgt_holds_ranged && state.actors[a_idx].has_shield(reg);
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

            // Roll out tile-locked telegraphs to all melee weapons declaring `telegraph_shape` + `windup_ticks`
            if !weapon.is_ranged {
                if let (Some(shape), Some(windup)) =
                    (weapon.telegraph_shape.as_deref(), weapon.windup_ticks)
                {
                    let target_tiles = compute_weapon_telegraph_tiles(
                        &state.grid,
                        a_fp,
                        tgt_fp,
                        weapon.reach_tiles,
                        shape,
                    );
                    if !target_tiles.is_empty() {
                        let tile_count = target_tiles.len();
                        let verb = match shape {
                            "line" => "Thrust",
                            "arc" => "Cleave",
                            "slam" => "Slam",
                            _ => "Slash",
                        };
                        let attack_name = format!("{} {}", weapon.name, verb);
                        let executes_at_tick = now + windup;
                        state.actors[a_idx].stamina =
                            (state.actors[a_idx].stamina - stam_cost).max(0);
                        state.actors[a_idx].stepped_back_since_attack = false;
                        state.actors[a_idx].shield_advancing = false;
                        if state.actors[a_idx].is_winded_by_stamina(reg) {
                            state.actors[a_idx].winded_until_tick =
                                executes_at_tick + reg.combat.winded_recovery_ticks;
                        }
                        let push_dir = {
                            let dx = pcx - acx;
                            let dy = pcy - acy;
                            let abs_x = dx.abs();
                            let abs_y = dy.abs();
                            if abs_x < 0.001 && abs_y < 0.001 {
                                (0, 1)
                            } else if abs_x > abs_y * 2.414 {
                                (dx.signum() as i32, 0)
                            } else if abs_y > abs_x * 2.414 {
                                (0, dy.signum() as i32)
                            } else {
                                (dx.signum() as i32, dy.signum() as i32)
                            }
                        };
                        state.actors[a_idx].telegraph = Some(TelegraphedAttack {
                            attack_name: attack_name.clone(),
                            target_tiles,
                            stagger_power: weapon.stagger_power,
                            executes_at_tick,
                            shape: shape.to_string(),
                            weapon_def_id: weapon.id.clone(),
                            stance_id: state.actors[a_idx].stance_id.clone(),
                            push_dir: Some(push_dir),
                            push_tiles: weapon.push_tiles,
                            recovery_ticks: (weapon.attack_ticks / 2).max(40),
                            is_ranged: false,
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
                            tgt_fp.x as f32 + tgt_fp.w as f32 * 0.5,
                            tgt_fp.y as f32 + tgt_fp.h as f32 * 0.5,
                        );
                        record_actor_action(
                            &mut state.actors[a_idx],
                            ActorActionKind::Windup,
                            now,
                            windup,
                            None,
                            Some(p_center),
                        );
                        push_enemy_decision(
                            events,
                            state,
                            a_idx,
                            "windup_attack",
                            Some((tgt_fp.x, tgt_fp.y)),
                            Some(tgt_id),
                            "telegraphed_melee_in_range",
                        );
                        return windup;
                    }
                }
            }

            state.actors[a_idx].stamina = (state.actors[a_idx].stamina - stam_cost).max(0);
            state.actors[a_idx].stepped_back_since_attack = false;
            state.actors[a_idx].shield_advancing = false;
            let flanking = ai_type == AiArchetype::VerminFlanker
                && state
                    .actors
                    .iter()
                    .filter(|a| {
                        a.is_alive() && !a.is_player && !a.is_player_ally && a.footprint.edge_distance(tgt_fp) <= 2
                    })
                    .count()
                    >= 2;
            push_enemy_decision(
                events,
                state,
                a_idx,
                "attack",
                Some((tgt_fp.x, tgt_fp.y)),
                Some(tgt_id),
                if player_vulnerable {
                    "counter_staggered_player"
                } else if flanking {
                    "flanking_attack"
                } else {
                    "in_weapon_reach"
                },
            );
            return start_actor_attack(state, reg, a_idx, vec![tgt_id], &weapon, flanking, None, false, 1.0, events);
        } else {
            // Unarmed hostile (e.g. a provoked FriendlyNpc like Brother Corvus without a weapon):
            // retreat away from the attacker instead of stalling with target_unreachable.
            let aid = state.actors[a_idx].id;
            const FLEE_DIRS: [(i32, i32); 8] = [
                (-1, 0), (1, 0), (0, -1), (0, 1),
                (-1, -1), (1, -1), (-1, 1), (1, 1),
            ];
            let best_flee = FLEE_DIRS
                .iter()
                .filter_map(|&(fdx, fdy)| {
                    if fdx != 0 && fdy != 0 {
                        if !state.grid.can_place_footprint(a_fp.shifted(fdx, 0))
                            || !state.grid.can_place_footprint(a_fp.shifted(0, fdy))
                        {
                            return None;
                        }
                    }
                    let cand = a_fp.shifted(fdx, fdy);
                    let nd = cand.edge_distance(tgt_fp);
                    if nd > dist
                        && state.grid.can_place_footprint(cand)
                        && state.is_footprint_free(cand, Some(aid))
                    {
                        Some((nd, fdx, fdy, cand))
                    } else {
                        None
                    }
                })
                .max_by_key(|&(nd, fdx, fdy, _)| (nd, fdx, fdy));
            if let Some((_, fdx, fdy, next_fp)) = best_flee {
                state.actors[a_idx].footprint = next_fp;
                state.actors[a_idx].facing = (fdx, fdy);
                let mv_ticks = state.actors[a_idx].move_ticks(fdx, fdy, false, reg);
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
                push_enemy_decision(
                    events,
                    state,
                    a_idx,
                    "flee",
                    Some((next_fp.x, next_fp.y)),
                    Some(tgt_id),
                    "unarmed_retreat",
                );
                return mv_ticks;
            }
            let cower_ticks = state.actors[a_idx].scale_ticks(BASE_IDLE_TICKS, 1.0, reg);
            push_enemy_decision(
                events,
                state,
                a_idx,
                "cower",
                None,
                Some(tgt_id),
                "cornered_unarmed",
            );
            record_actor_action(
                &mut state.actors[a_idx],
                ActorActionKind::Idle,
                now,
                cower_ticks,
                None,
                None,
            );
            return cower_ticks;
        }
    }

    // Footprint-aware A* steering toward target (with Frontal Shield-Advance against ranged attackers!)
    let aid = state.actors[a_idx].id;
    if let Some((dx, dy)) = next_footprint_step(&state.grid, aid, a_fp, tgt_fp, &state.actors) {
        let next_fp = a_fp.shifted(dx, dy);
        if state.grid.can_place_footprint(next_fp) && state.is_footprint_free(next_fp, Some(aid)) {
            state.actors[a_idx].footprint = next_fp;
            let should_shield_advance = ai_type == AiArchetype::TacticalSoldier
                && tgt_holds_ranged
                && state.actors[a_idx].has_shield(reg)
                && !state.actors[a_idx].is_winded_at(now, reg)
                && !state.actors[a_idx].is_off_balance_at(now)
                && !state.actors[a_idx].is_staggered_at(now)
                && !state.actors[a_idx].is_prone;
            if should_shield_advance {
                let (ncx, ncy) = next_fp.center_f32();
                let (tcx, tcy) = tgt_fp.center_f32();
                let fdx = (tcx - ncx).round() as i32;
                let fdy = (tcy - ncy).round() as i32;
                state.actors[a_idx].facing = if fdx != 0 || fdy != 0 {
                    (fdx.clamp(-1, 1), fdy.clamp(-1, 1))
                } else {
                    (dx, dy)
                };
                state.actors[a_idx].shield_advancing = true;
            } else {
                state.actors[a_idx].facing = (dx, dy);
                state.actors[a_idx].shield_advancing = false;
            }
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
            push_enemy_decision(
                events,
                state,
                a_idx,
                if should_shield_advance {
                    "shield_advance"
                } else {
                    "move_to_player"
                },
                Some((tgt_fp.x, tgt_fp.y)),
                Some(tgt_id),
                if should_shield_advance {
                    "bracing_shield_against_ranged"
                } else {
                    "closing_distance"
                },
            );
            return mv_ticks;
        }
    }

    // Same-faction choke-point check: if a teammate is temporarily holding a narrow passage ahead
    // of us (e.g. two guards on a 2-tile bridge), close up behind them or hold formation cleanly
    // rather than failing with target_unreachable.
    let my_faction = state.actors[a_idx].faction.clone();
    if !my_faction.is_empty()
        && next_footprint_step_ignoring_faction(
            &state.grid,
            aid,
            a_fp,
            tgt_fp,
            &state.actors,
            &my_faction,
        )
        .is_some()
    {
        const CLOSE_DIRS: [(i32, i32); 8] = [
            (-1, 0), (1, 0), (0, -1), (0, 1),
            (-1, -1), (1, -1), (-1, 1), (1, 1),
        ];
        let step_up = CLOSE_DIRS
            .iter()
            .filter_map(|&(cdx, cdy)| {
                if cdx != 0 && cdy != 0 {
                    if !state.grid.can_place_footprint(a_fp.shifted(cdx, 0))
                        || !state.grid.can_place_footprint(a_fp.shifted(0, cdy))
                    {
                        return None;
                    }
                }
                let cand = a_fp.shifted(cdx, cdy);
                let nd = cand.edge_distance(tgt_fp);
                if nd < dist
                    && state.grid.can_place_footprint(cand)
                    && state.is_footprint_free(cand, Some(aid))
                {
                    Some((nd, cdx, cdy, cand))
                } else {
                    None
                }
            })
            .min_by_key(|&(nd, cdx, cdy, _)| (nd, cdy, cdx));
        if let Some((_, cdx, cdy, next_fp)) = step_up {
            state.actors[a_idx].footprint = next_fp;
            state.actors[a_idx].facing = (cdx, cdy);
            let mv_ticks = state.actors[a_idx].move_ticks(cdx, cdy, false, reg);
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
            push_enemy_decision(
                events,
                state,
                a_idx,
                "move_to_player",
                Some((tgt_fp.x, tgt_fp.y)),
                Some(tgt_id),
                "closing_behind_ally",
            );
            return mv_ticks;
        }
        let (acx, acy) = a_fp.center_f32();
        let (tcx, tcy) = tgt_fp.center_f32();
        let fdx = (tcx - acx).round() as i32;
        let fdy = (tcy - acy).round() as i32;
        if fdx != 0 || fdy != 0 {
            state.actors[a_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
        }
        let hold_ticks = state.actors[a_idx].scale_ticks(BASE_IDLE_TICKS, 1.0, reg);
        push_enemy_decision(
            events,
            state,
            a_idx,
            "hold_formation",
            Some((tgt_fp.x, tgt_fp.y)),
            Some(tgt_id),
            "ally_blocking_choke",
        );
        record_actor_action(
            &mut state.actors[a_idx],
            ActorActionKind::Idle,
            now,
            hold_ticks,
            None,
            None,
        );
        return hold_ticks;
    }

    // Unreachable target fallback (e.g. 4x4 boss sniped through a 2-tile doorway):
    // 1. If currently exposed to player LOS, BFS for the nearest reachable tile that breaks LOS (take cover!).
    // 2. Otherwise log hold_cover explicitly so logs always show enemy intent.
    if has_los {
        let mut visited: BTreeSet<(i32, i32)> = BTreeSet::new();
        let mut q: VecDeque<((i32, i32), Option<(i32, i32)>, u32)> = VecDeque::new();
        visited.insert((a_fp.x, a_fp.y));
        q.push_back(((a_fp.x, a_fp.y), None, 0));
        let mut cover_step: Option<((i32, i32), (i32, i32))> = None;
        const DIRS8: [(i32, i32); 8] = [
            (-1, 0), (1, 0), (0, -1), (0, 1),
            (-1, -1), (1, -1), (-1, 1), (1, 1),
        ];
        while let Some(((cx, cy), first_step, depth)) = q.pop_front() {
            if depth >= 10 {
                continue;
            }
            for &(dx, dy) in &DIRS8 {
                let nx = cx + dx;
                let ny = cy + dy;
                if dx != 0 && dy != 0 {
                    let adj_x = Footprint::new(cx + dx, cy, a_fp.w, a_fp.h);
                    let adj_y = Footprint::new(cx, cy + dy, a_fp.w, a_fp.h);
                    if !state.grid.can_place_footprint(adj_x)
                        || !state.grid.can_place_footprint(adj_y)
                    {
                        continue;
                    }
                }
                if !visited.insert((nx, ny)) {
                    continue;
                }
                let cand = Footprint::new(nx, ny, a_fp.w, a_fp.h);
                if !state.grid.can_place_footprint(cand) || !state.is_footprint_free(cand, Some(aid))
                {
                    continue;
                }
                let step0 = first_step.unwrap_or((dx, dy));
                if !has_line_of_sight(&state.grid, cand, p_fp) {
                    cover_step = Some((step0, (nx, ny)));
                    break;
                }
                q.push_back(((nx, ny), Some(step0), depth + 1));
            }
            if cover_step.is_some() {
                break;
            }
        }
        if let Some(((dx, dy), cover_goal)) = cover_step {
            let next_fp = a_fp.shifted(dx, dy);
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
            push_enemy_decision(
                events,
                state,
                a_idx,
                "take_cover",
                Some(cover_goal),
                Some(state.actors[p_idx].id),
                "breaking_los_from_unreachable_attacker",
            );
            return mv_ticks;
        }
    }

    let idle_ticks = state.actors[a_idx].scale_ticks(BASE_IDLE_TICKS, 1.0, reg);
    push_enemy_decision(
        events,
        state,
        a_idx,
        "hold_cover",
        None,
        Some(state.actors[p_idx].id),
        "target_unreachable",
    );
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

pub fn is_in_vision_cone(grid: &TileGrid, viewer: &Actor, target_fp: Footprint, range: u32) -> bool {
    let dist = viewer.footprint.edge_distance(target_fp);
    if dist > range {
        return false;
    }
    if !has_line_of_sight(grid, viewer.footprint, target_fp) {
        return false;
    }
    let (vcx, vcy) = viewer.footprint.center_f32();
    let (tcx, tcy) = target_fp.center_f32();
    let dx = tcx - vcx;
    let dy = tcy - vcy;
    let len = (dx * dx + dy * dy).sqrt().max(0.001);
    let flen = ((viewer.facing.0 * viewer.facing.0 + viewer.facing.1 * viewer.facing.1) as f32)
        .sqrt()
        .max(0.001);
    let dot = (dx / len) * (viewer.facing.0 as f32 / flen)
        + (dy / len) * (viewer.facing.1 as f32 / flen);
    dot >= 0.35
}

/// Single source of truth for whether `attacker` attacking `target` right now lands a backstab.
pub fn can_backstab_target(attacker: &Actor, target: &Actor, reg: &ContentRegistry) -> bool {
    let Some(weapon) = attacker.equipment.main_weapon_def(reg) else {
        return false;
    };
    !weapon.is_ranged
        && attacker.is_alive()
        && attacker.stealth_active
        && target.is_alive()
        && target.id != attacker.id
        && target.can_be_attacked_by_player()
        && target.alert_state == AlertState::Unaware
        && !is_in_front_arc(attacker.footprint, target.footprint, target.facing)
}

/// Returns `true` when `(x, y)` is in environmental shadow based strictly on `shadow_tiles`
/// and static light-emitting props (never the player's personal ambient light radius).
pub fn is_tile_in_shadow_with_props(
    grid: &TileGrid,
    props: &[DungeonPropPlacement],
    x: i32,
    y: i32,
) -> bool {
    if grid.is_dynamically_lit(x, y) {
        return false;
    }
    if grid.is_shadow(x, y) {
        return true;
    }
    let tile_fp = Footprint::new(x, y, 1, 1);
    for prop in props {
        let eff_r = prop.effective_light_radius();
        if eff_r <= 0.0 {
            continue;
        }
        let dx = (x - prop.x) as f32;
        let dy = (y - prop.y) as f32;
        if dx * dx + dy * dy <= eff_r * eff_r
            && has_line_of_sight(grid, Footprint::new(prop.x, prop.y, 1, 1), tile_fp)
        {
            return false;
        }
    }
    true
}

pub fn is_footprint_in_shadow_with_props(
    grid: &TileGrid,
    props: &[DungeonPropPlacement],
    fp: Footprint,
) -> bool {
    fp.tiles()
        .into_iter()
        .all(|(x, y)| is_tile_in_shadow_with_props(grid, props, x, y))
}

pub fn can_enemy_see_player(
    grid: &TileGrid,
    enemy: &Actor,
    player: &Actor,
    reg: &ContentRegistry,
) -> bool {
    can_enemy_see_player_with_props(grid, &[], enemy, player, reg)
}

pub fn can_enemy_see_player_with_props(
    grid: &TileGrid,
    props: &[DungeonPropPlacement],
    enemy: &Actor,
    player: &Actor,
    reg: &ContentRegistry,
) -> bool {
    if !enemy.is_alive() || enemy.disposition == Disposition::Pacified {
        return false;
    }
    let dist = enemy.footprint.edge_distance(player.footprint);
    if dist > enemy.vision_radius {
        return false;
    }
    if !has_line_of_sight(grid, enemy.footprint, player.footprint) {
        return false;
    }
    // Smoke / opaque hazard covering the player obscures vision at range > 1.
    if dist > 1
        && player
            .footprint
            .tiles()
            .into_iter()
            .all(|(tx, ty)| grid.is_opaque_hazard(tx, ty))
    {
        return false;
    }
    // Channeling an open bright rift immediately exposes the caster in dark rooms.
    if player.channeling.is_some() && player.channeling_light_radius(reg) > 0.0 {
        return is_in_vision_cone(grid, enemy, player.footprint, enemy.vision_radius) || dist <= 4;
    }
    if !player.stealth_active {
        return is_in_vision_cone(grid, enemy, player.footprint, enemy.vision_radius) || dist <= 4;
    }
    let in_shadow = if props.is_empty() {
        player
            .footprint
            .tiles()
            .into_iter()
            .all(|(x, y)| grid.is_shadow(x, y))
    } else {
        is_footprint_in_shadow_with_props(grid, props, player.footprint)
    };
    let eff_stealth = player.effective_stealth(in_shadow, reg);
    let shadow_cut = if in_shadow {
        reg.progression.shadow_base_vision_reduction
    } else {
        0
    };
    let skill_cut = (eff_stealth - enemy.perception_skill as i32).max(0)
        / reg.progression.stealth_spot_divisor.max(1);
    let spot_dist = (enemy.vision_radius as i32 - shadow_cut - skill_cut)
        .clamp(2, enemy.vision_radius as i32) as u32;
    is_in_vision_cone(grid, enemy, player.footprint, spot_dist)
}

pub fn compute_enemy_vision_cone_with_props(
    grid: &TileGrid,
    props: &[DungeonPropPlacement],
    enemy: &Actor,
    player_eff_stealth_lit: i32,
    player_sneaking: bool,
) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    if !enemy.is_alive() || enemy.disposition == Disposition::Pacified {
        return out;
    }
    let r = enemy.vision_radius as i32;
    let x0 = (enemy.footprint.x - r).max(0);
    let x1 = (enemy.footprint.x + enemy.footprint.w as i32 - 1 + r).min(grid.width as i32 - 1);
    let y0 = (enemy.footprint.y - r).max(0);
    let y1 = (enemy.footprint.y + enemy.footprint.h as i32 - 1 + r).min(grid.height as i32 - 1);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let tfp = Footprint::new(x, y, 1, 1);
            let in_shadow = if props.is_empty() {
                grid.is_shadow(x, y)
            } else {
                is_tile_in_shadow_with_props(grid, props, x, y)
            };
            let eff = (player_eff_stealth_lit + if in_shadow { 25 } else { 0 }).max(0);
            let max_d = if player_sneaking {
                let shadow_cut = if in_shadow { 2 } else { 0 };
                let skill_cut = (eff - enemy.perception_skill as i32).max(0) / 5;
                (enemy.vision_radius as i32 - shadow_cut - skill_cut)
                    .clamp(2, enemy.vision_radius as i32) as u32
            } else {
                enemy.vision_radius
            };
            if is_in_vision_cone(grid, enemy, tfp, max_d) {
                out.push((x, y));
            }
        }
    }
    out
}

/// Exact deterministic circular hearing aura around an unaware enemy driven by perception.
pub fn compute_enemy_hearing_range(grid: &TileGrid, enemy: &Actor) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    if !enemy.is_alive()
        || enemy.disposition == Disposition::Pacified
        || enemy.alert_state != AlertState::Unaware
    {
        return out;
    }
    let hr = actor_hearing_radius(enemy);
    let max_r = hr as i32;
    let fp = enemy.footprint;
    let x0 = (fp.x - max_r).max(0);
    let x1 = (fp.x + fp.w as i32 - 1 + max_r).min(grid.width as i32 - 1);
    let y0 = (fp.y - max_r).max(0);
    let y1 = (fp.y + fp.h as i32 - 1 + max_r).min(grid.height as i32 - 1);
    for y in y0..=y1 {
        for x in x0..=x1 {
            if grid.get(x, y).is_none_or(|t| t.blocks_sight()) {
                continue;
            }
            let tfp = Footprint::new(x, y, 1, 1);
            let eff_r = if has_line_of_sight(grid, fp, tfp) {
                hr
            } else {
                hr / 2
            };
            if eff_r > 0 && fp.edge_distance_sq(tfp) <= eff_r * eff_r {
                out.push((x, y));
            }
        }
    }
    out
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
        .position(|a| a.id == target_id && a.is_alive())
    else {
        events.push(GameEvent::Info {
            tick: now,
            message: "No one to speak with.".into(),
        });
        return;
    };

    if state.actors[n_idx].dialogue_id.is_none() {
        let name = state.actors[n_idx].name.clone();
        let msg = if state.actors[n_idx].disposition == Disposition::Pacified {
            format!("{name} has stood down and lowers their weapon.")
        } else if state.actors[n_idx].is_friendly_npc() {
            format!("{name} nods quietly.")
        } else {
            format!("{name} refuses to parley.")
        };
        events.push(GameEvent::Info {
            tick: now,
            message: msg,
        });
        return;
    }

    let is_village_watch_confrontation = state.zone_id == ZoneId::Village
        && state.actors[n_idx].role == "npc_watchman"
        && state.world_flags.contains("village_crime_active")
        && !state.world_flags.contains("village_crime_unforgivable");

    if state.actors[n_idx].disposition == Disposition::Hostile && !is_village_watch_confrontation {
        if state.is_actor_in_active_combat(&state.actors[n_idx]) {
            events.push(GameEvent::Info {
                tick: now,
                message: format!(
                    "{} is in active combat and refuses to parley!",
                    state.actors[n_idx].name
                ),
            });
            return;
        }
    }

    let p_fp = state.actors[p_idx].footprint;
    let n_fp = state.actors[n_idx].footprint;
    let is_friendly_or_neutral = matches!(
        state.actors[n_idx].disposition,
        Disposition::Friendly | Disposition::Neutral
    );
    let max_range = if is_friendly_or_neutral { 2 } else { 6 };
    let dist = p_fp.edge_distance(n_fp);
    if dist > max_range
        || (state.actors[n_idx].disposition == Disposition::Hostile
            && !has_line_of_sight(&state.grid, p_fp, n_fp))
    {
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

    // Calling out to a guard / speaking from range breaks stealth so you cannot parley while HIDDEN.
    if state.actors[n_idx].disposition != Disposition::Friendly || dist > 2 {
        state.actors[p_idx].stealth_active = false;
    }

    // Turn player and NPC to face one another
    let (pcx, pcy) = p_fp.center_f32();
    let (ncx, ncy) = n_fp.center_f32();
    let fdx = (ncx - pcx).round() as i32;
    let fdy = (ncy - pcy).round() as i32;
    if fdx != 0 || fdy != 0 {
        state.actors[p_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
        state.actors[n_idx].facing = ((-fdx).clamp(-1, 1), (-fdy).clamp(-1, 1));
    }

    // Refresh challenge grace window slightly when opening parley dialogue
    if state.actors[n_idx].challenge_until_tick > 0
        && state.actors[n_idx].disposition == Disposition::Hostile
        && !state.world_flags.contains("bloodstained")
    {
        state.actors[n_idx].challenge_until_tick =
            state.actors[n_idx].challenge_until_tick.max(now + CHALLENGE_GRACE_TICKS);
    }

    // Select first entry node whose entry_condition matches, or fallback to first node without condition
    let chosen_node = dlg
        .nodes
        .iter()
        .find(|n| {
            n.entry_condition.as_ref().is_some_and(|c| {
                state.eval_dialogue_condition_for_speaker(c, Some(target_id), reg)
            })
        })
        .or_else(|| dlg.nodes.iter().find(|n| n.entry_condition.is_none()))
        .or_else(|| dlg.nodes.first());

    let Some(node) = chosen_node else {
        return;
    };

    let node_id = node.id.clone();
    if let Some(ref flag) = dlg.on_open_flag {
        state.world_flags.insert(flag.clone());
    }
    // Guarantee `sentry_again` (post-pacification greeting) never leaves its speaker hostile.
    if node_id == "sentry_again" && state.actors[n_idx].disposition == Disposition::Hostile {
        state.actors[n_idx].disposition = Disposition::Pacified;
        state.actors[n_idx].alert_state = AlertState::Unaware;
        state.actors[n_idx].suspicious_target = None;
        state.actors[n_idx].challenge_until_tick = 0;
    }
    let npc_name = state.actors[n_idx].name.clone();
    state.active_dialogue = Some(ActiveDialogue {
        npc_id: target_id,
        prop_id: None,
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

fn open_prop_dialogue(
    state: &mut GameState,
    reg: &ContentRegistry,
    p_idx: usize,
    prop_id: u32,
    events: &mut Vec<GameEvent>,
) {
    let now = state.world_tick;
    let Some(prop) = state.props.iter().find(|pr| pr.id == prop_id).cloned() else {
        events.push(GameEvent::Error {
            tick: now,
            message: "Interactive object not found.".into(),
        });
        return;
    };
    let Some(dialogue_id) = prop.dialogue_id.clone() else {
        events.push(GameEvent::Info {
            tick: now,
            message: "Nothing responds to your touch.".into(),
        });
        return;
    };
    let label = prop
        .interact_label
        .clone()
        .unwrap_or_else(|| "Sacred Altar".to_string());
    let p_fp = state.actors[p_idx].footprint;
    let prop_fp = Footprint::new(prop.x, prop.y, 1, 1);
    if p_fp.edge_distance(prop_fp) > 3 {
        events.push(GameEvent::Info {
            tick: now,
            message: format!("Move closer to commune at {label}."),
        });
        return;
    }
    let Some(dlg) = state.get_dialogue_def(&dialogue_id, reg).cloned() else {
        events.push(GameEvent::Error {
            tick: now,
            message: format!("Dialogue '{dialogue_id}' not found."),
        });
        return;
    };

    let (pcx, pcy) = p_fp.center_f32();
    let (prx, pry) = prop_fp.center_f32();
    let fdx = (prx - pcx).round() as i32;
    let fdy = (pry - pcy).round() as i32;
    if fdx != 0 || fdy != 0 {
        state.actors[p_idx].facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
    }

    let chosen_node = dlg
        .nodes
        .iter()
        .find(|n| {
            n.entry_condition
                .as_ref()
                .is_some_and(|c| state.eval_dialogue_condition_for_speaker(c, None, reg))
        })
        .or_else(|| dlg.nodes.iter().find(|n| n.entry_condition.is_none()))
        .or_else(|| dlg.nodes.first());

    let Some(node) = chosen_node else {
        return;
    };

    let node_id = node.id.clone();
    if let Some(ref flag) = dlg.on_open_flag {
        state.world_flags.insert(flag.clone());
    }
    state.active_dialogue = Some(ActiveDialogue {
        npc_id: 0,
        prop_id: Some(prop_id),
        dialogue_id,
        node_id: node_id.clone(),
    });
    events.push(GameEvent::DialogueStarted {
        tick: now,
        npc_id: 0,
        npc_name: label,
        node_id,
    });
}

/// Applies a dialogue effect. Returns `Some(override_next_node)` if a gated effect (such as
/// `PaidHeal` with insufficient gold) redirects the conversation to an alternate node.
fn apply_dialogue_effect(
    state: &mut GameState,
    reg: &ContentRegistry,
    p_idx: usize,
    speaker_id: u64,
    eff: DialogueEffect,
    now: u64,
    events: &mut Vec<GameEvent>,
) -> Option<String> {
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
            None
        }
        DialogueEffect::CompleteQuest { quest_id } => {
            if let Some(qdef) = state.get_quest_def(&quest_id, reg).cloned() {
                if state.quest_status(&quest_id) != QuestStatus::Completed {
                    let satisfied = state.remove_player_item_def(&qdef.target_item_id).is_some();
                    if satisfied {
                        state
                            .quests
                            .insert(quest_id.clone(), QuestStatus::Completed);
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
            None
        }
        DialogueEffect::HealPlayer => {
            let active_dlg = state
                .active_dialogue
                .as_ref()
                .and_then(|ad| state.get_dialogue_def(&ad.dialogue_id, reg));
            let heal_prefix = active_dlg
                .and_then(|d| d.heal_message.clone())
                .unwrap_or_else(|| "Wounds tended".to_string());
            let heal_full = active_dlg
                .and_then(|d| d.heal_full_message.clone())
                .unwrap_or_else(|| "Your wounds are tended — already at full health.".to_string());
            let p = &mut state.actors[p_idx];
            let prev_hp = p.hp;
            let prev_stm = p.stamina;
            let bleed_cured = p.bleed_turns > 0;
            p.hp = p.max_hp;
            p.stamina = p.max_stamina;
            p.bleed_turns = 0;
            let hp_restored = (p.hp - prev_hp).max(0);
            let stamina_restored = (p.stamina - prev_stm).max(0);
            events.push(GameEvent::Rested {
                tick: now,
                hp_restored,
                stamina_restored,
                bleed_cured,
                duration_ticks: 0,
            });
            let heal_msg = if hp_restored > 0 || stamina_restored > 0 || bleed_cured {
                format!(
                    "{heal_prefix} (+{hp_restored} HP, +{stamina_restored} stamina{}).",
                    if bleed_cured { ", bleed cured" } else { "" }
                )
            } else {
                heal_full
            };
            events.push(GameEvent::Info {
                tick: now,
                message: heal_msg,
            });
            None
        }
        DialogueEffect::PaidHeal {
            base_cost,
            fail_node,
        } => {
            let persuasion = state.actors[p_idx].skill_value(SkillKind::Persuasion, reg);
            let cost = compute_buy_price(base_cost, persuasion);
            if state.actors[p_idx].gold < cost {
                events.push(GameEvent::Info {
                    tick: now,
                    message: format!(
                        "Cannot afford treatment (need {cost} gold, have {} gold).",
                        state.actors[p_idx].gold
                    ),
                });
                return fail_node;
            }
            state.actors[p_idx].gold -= cost;
            if let Some(healer) = state.actors.iter_mut().find(|a| a.id == speaker_id) {
                healer.gold = healer.gold.saturating_add(cost);
            }
            let p = &mut state.actors[p_idx];
            let prev_hp = p.hp;
            let prev_stm = p.stamina;
            let bleed_cured = p.bleed_turns > 0;
            p.hp = p.max_hp;
            p.stamina = p.max_stamina;
            p.bleed_turns = 0;
            let hp_restored = (p.hp - prev_hp).max(0);
            let stamina_restored = (p.stamina - prev_stm).max(0);
            let gold_remaining = p.gold;
            events.push(GameEvent::PaidHeal {
                tick: now,
                healer_id: speaker_id,
                cost,
                hp_restored,
                stamina_restored,
                bleed_cured,
                gold_remaining,
            });
            events.push(GameEvent::Rested {
                tick: now,
                hp_restored,
                stamina_restored,
                bleed_cured,
                duration_ticks: 0,
            });
            events.push(GameEvent::Info {
                tick: now,
                message: format!(
                    "Paid {cost} gold for full treatment ({gold_remaining}g remaining)."
                ),
            });
            None
        }
        DialogueEffect::GiveGold { amount } => {
            state.actors[p_idx].gold = state.actors[p_idx].gold.saturating_add(amount);
            let total = state.actors[p_idx].gold;
            events.push(GameEvent::Info {
                tick: now,
                message: format!("Received {amount} gold ({total}g total)."),
            });
            None
        }
        DialogueEffect::PayGold {
            amount,
            fail_node,
            on_paid,
        } => {
            if state.actors[p_idx].gold < amount {
                events.push(GameEvent::Info {
                    tick: now,
                    message: format!(
                        "Not enough gold (need {amount}g, have {}g).",
                        state.actors[p_idx].gold
                    ),
                });
                return fail_node;
            }
            state.actors[p_idx].gold = state.actors[p_idx].gold.saturating_sub(amount);
            let remaining = state.actors[p_idx].gold;
            events.push(GameEvent::Info {
                tick: now,
                message: format!("Paid {amount} gold ({remaining}g remaining)."),
            });
            let mut override_node = None;
            for sub in on_paid {
                if let Some(n) =
                    apply_dialogue_effect(state, reg, p_idx, speaker_id, sub, now, events)
                {
                    override_node = Some(n);
                }
            }
            override_node
        }
        DialogueEffect::CompleteIroncrownContract {
            quest_id,
            base_bounty,
        } => {
            let Some(resolution) = state.ironcrown_resolution(reg) else {
                events.push(GameEvent::Info {
                    tick: now,
                    message: "Ironcrown Keep is not yet resolved.".into(),
                });
                return None;
            };
            if state.quest_status(&quest_id) == QuestStatus::Completed {
                return None;
            }
            let bounty = if state.world_flags.contains("contract_bounty_max") {
                base_bounty.saturating_add(75)
            } else if state.world_flags.contains("contract_bounty_high") {
                base_bounty.saturating_add(40)
            } else {
                base_bounty
            };
            state.world_flags.insert(resolution.flag().to_string());
            state
                .quests
                .insert(quest_id.clone(), QuestStatus::Completed);
            state.actors[p_idx].gold = state.actors[p_idx].gold.saturating_add(bounty);
            let total_gold = state.actors[p_idx].gold;
            let title = state
                .get_quest_def(&quest_id, reg)
                .map(|q| q.title.clone())
                .unwrap_or_else(|| "The Ironcrown Contract".to_string());
            events.push(GameEvent::QuestUpdated {
                tick: now,
                quest_id: quest_id.clone(),
                title: title.clone(),
                status: QuestStatus::Completed,
            });
            events.push(GameEvent::Info {
                tick: now,
                message: format!(
                    "Contract completed via {}! Paid {bounty} gold ({total_gold}g total).",
                    resolution.label()
                ),
            });
            if state.victory.is_none() {
                let goal_item_name = format!("Ironcrown Contract ({})", resolution.label());
                let summary = VictorySummary {
                    archetype_id: state.archetype_id.clone(),
                    goal_item_name,
                    world_tick: now,
                    telemetry: state.telemetry.clone(),
                    world_flags: state.world_flags.iter().cloned().collect(),
                };
                state.victory = Some(summary.clone());
                events.push(GameEvent::DungeonCompleted { tick: now, summary });
            }
            None
        }
        DialogueEffect::SettleVillageCrime {
            return_goods,
            min_fine,
            restore_shop,
            fail_node,
        } => {
            let fine = if return_goods {
                min_fine
            } else if min_fine > 0 {
                state.village_bounty_gold.max(min_fine)
            } else {
                0
            };
            if fine > 0 && state.actors[p_idx].gold < fine {
                events.push(GameEvent::Info {
                    tick: now,
                    message: format!(
                        "Cannot afford the {fine} gold fine (have {} gold).",
                        state.actors[p_idx].gold
                    ),
                });
                return fail_node;
            }
            if fine > 0 {
                state.actors[p_idx].gold -= fine;
                if let Some(sp) = state.actors.iter_mut().find(|a| a.id == speaker_id) {
                    sp.gold = sp.gold.saturating_add(fine);
                }
            }
            let mut returned_count = 0usize;
            if return_goods && !state.village_stolen_item_ids.is_empty() {
                let shop_id = state
                    .actors
                    .iter()
                    .find(|a| a.role == "npc_shopkeeper")
                    .map(|a| a.id);
                let stolen_ids = std::mem::take(&mut state.village_stolen_item_ids);
                let mut returned_items = Vec::new();
                for sid in stolen_ids {
                    if let Some(it) = state.actors[p_idx].inventory.remove_item(sid) {
                        returned_items.push(it);
                    } else if let Some(it) = state.actors[p_idx].equipment.unequip_by_id(sid) {
                        returned_items.push(it);
                    }
                }
                returned_count = returned_items.len();
                if let Some(sk_id) = shop_id {
                    let mut to_stock = Vec::new();
                    for mut it in returned_items {
                        it.owner_id = Some(sk_id);
                        if let Some((ox, oy)) =
                            state.village_stolen_item_origins.remove(&it.instance_id)
                        {
                            state.ground_items.push(GroundItem {
                                x: ox,
                                y: oy,
                                item: it,
                            });
                        } else {
                            to_stock.push(it);
                        }
                    }
                    if !to_stock.is_empty() {
                        if let Some(sk) = state.actors.iter_mut().find(|a| a.id == sk_id) {
                            sk.shop_stock.extend(to_stock);
                        }
                    }
                }
                state.village_stolen_item_origins.clear();
                state.actors[p_idx].refresh_derived_stats(reg);
            } else {
                state.village_stolen_item_ids.clear();
                state.village_stolen_item_origins.clear();
            }

            state.village_bounty_gold = 0;
            state.world_flags.remove("village_crime_active");
            state.world_flags.remove("village_crime_unforgivable");
            state.world_flags.remove("village_theft_crime");
            state.world_flags.remove("village_arson_crime");
            state.world_flags.remove("village_assault_crime");
            if restore_shop {
                state.world_flags.remove("village_theft_caught");
            }
            for a in &mut state.actors {
                if a.is_alive()
                    && !a.is_player
                    && (a.faction == "village_watch" || a.watches_property || a.is_merchant)
                {
                    a.disposition = Disposition::Friendly;
                    a.alert_state = AlertState::Unaware;
                    a.suspicious_target = None;
                    a.suspicious_wait_until_tick = 0;
                    a.challenged_player = false;
                    a.challenge_until_tick = 0;
                    a.telegraph = None;
                    a.pending_attack = None;
                    if a.is_merchant && restore_shop {
                        a.service_revoked = false;
                    }
                }
            }
            let gold_left = state.actors[p_idx].gold;
            let summary_msg = if return_goods {
                format!(
                    "Returned {returned_count} stolen item(s) and paid {fine}g fine ({gold_left}g remaining). Oakhaven watch stands down."
                )
            } else if fine > 0 {
                format!(
                    "Paid {fine}g bounty fine ({gold_left}g remaining). Oakhaven watch stands down."
                )
            } else if restore_shop {
                "Talked your way past Watchman Bram. The watch stands down and Oakhaven settles back to peace."
                    .to_string()
            } else {
                "Talked your way past Watchman Bram. The watch stands down, though Greta remains wary."
                    .to_string()
            };
            events.push(GameEvent::Info {
                tick: now,
                message: summary_msg,
            });
            None
        }
        DialogueEffect::PacifySpeaker => {
            let mut pacified_warlord = false;
            if let Some(sp) = state.actors.iter_mut().find(|a| a.id == speaker_id) {
                let sname = sp.name.clone();
                if sp.role == "dungeon_warlord" {
                    pacified_warlord = true;
                }
                sp.disposition = Disposition::Pacified;
                sp.alert_state = AlertState::Unaware;
                sp.suspicious_target = None;
                sp.challenge_until_tick = 0;
                sp.telegraph = None;
                sp.pending_attack = None;
                events.push(GameEvent::ActorPacified {
                    tick: now,
                    actor_id: speaker_id,
                    actor_name: sname.clone(),
                });
                events.push(GameEvent::Info {
                    tick: now,
                    message: format!("{sname} stands down peacefully."),
                });
            }
            if pacified_warlord {
                state.world_flags.insert("varek_pacified".to_string());
                if state.eval_dialogue_condition(&DialogueCondition::BloodlessRecord, reg) {
                    state
                        .world_flags
                        .insert("ironcrown_resolved_bloodlessly".to_string());
                }
            }
            None
        }
        DialogueEffect::ProvokeSpeaker => {
            if let Some(sp) = state.actors.iter_mut().find(|a| a.id == speaker_id) {
                let sname = sp.name.clone();
                sp.disposition = Disposition::Hostile;
                sp.alert_state = AlertState::Alerted;
                sp.challenge_until_tick = 0;
                events.push(GameEvent::Info {
                    tick: now,
                    message: format!("{sname} turns hostile!"),
                });
            }
            None
        }
        DialogueEffect::PacifySpeakerFaction => {
            let speaker_info = state
                .actors
                .iter()
                .find(|a| a.id == speaker_id)
                .map(|a| (a.name.clone(), a.faction.clone()));
            let mut pacified_warlord = false;
            if let Some((sname, faction)) = speaker_info {
                let mut count = 0usize;
                for a in &mut state.actors {
                    if a.is_alive()
                        && !a.is_player
                        && (a.id == speaker_id || (!faction.is_empty() && a.faction == faction))
                        && a.disposition != Disposition::Pacified
                    {
                        if a.role == "dungeon_warlord" {
                            pacified_warlord = true;
                        }
                        a.disposition = Disposition::Pacified;
                        a.alert_state = AlertState::Unaware;
                        a.suspicious_target = None;
                        a.challenge_until_tick = 0;
                        a.telegraph = None;
                        a.pending_attack = None;
                        events.push(GameEvent::ActorPacified {
                            tick: now,
                            actor_id: a.id,
                            actor_name: a.name.clone(),
                        });
                        count += 1;
                    }
                }
                let message = if count > 1 {
                    format!("{sname} orders the others to stand down peacefully.")
                } else {
                    format!("{sname} stands down peacefully.")
                };
                events.push(GameEvent::Info { tick: now, message });
            }
            if pacified_warlord {
                state.world_flags.insert("varek_pacified".to_string());
                if state.eval_dialogue_condition(&DialogueCondition::BloodlessRecord, reg) {
                    state
                        .world_flags
                        .insert("ironcrown_resolved_bloodlessly".to_string());
                }
            }
            None
        }
        DialogueEffect::ProvokeSpeakerFaction => {
            let speaker_info = state
                .actors
                .iter()
                .find(|a| a.id == speaker_id)
                .map(|a| (a.name.clone(), a.faction.clone()));
            if let Some((sname, faction)) = speaker_info {
                let mut count = 0usize;
                for a in &mut state.actors {
                    if a.is_alive()
                        && !a.is_player
                        && (a.id == speaker_id || (!faction.is_empty() && a.faction == faction))
                    {
                        a.disposition = Disposition::Hostile;
                        a.alert_state = AlertState::Alerted;
                        a.challenge_until_tick = 0;
                        count += 1;
                    }
                }
                let message = if count > 1 {
                    format!("{sname} raises the alarm - the guards turn hostile!")
                } else {
                    format!("{sname} turns hostile!")
                };
                events.push(GameEvent::Info { tick: now, message });
            }
            None
        }
        DialogueEffect::DismissSpeakerFaction => {
            let speaker_info = state
                .actors
                .iter()
                .find(|a| a.id == speaker_id)
                .map(|a| (a.name.clone(), a.faction.clone()));
            if let Some((sname, faction)) = speaker_info {
                let before_len = state.actors.len();
                state.actors.retain(|a| {
                    a.is_player
                        || !a.is_alive()
                        || (a.id != speaker_id && (faction.is_empty() || a.faction != faction))
                });
                let removed = before_len.saturating_sub(state.actors.len());
                state.recompute_fov();
                let message = if removed > 1 {
                    format!("{sname} and the other guards pack up their gear and abandon their post.")
                } else {
                    format!("{sname} packs up and abandons the post.")
                };
                events.push(GameEvent::Info { tick: now, message });
            }
            None
        }
        DialogueEffect::RecruitSpeaker => {
            if let Some(sp_idx) = state
                .actors
                .iter()
                .position(|a| a.id == speaker_id && a.is_alive())
            {
                let cdef = reg.creatures.get(&state.actors[sp_idx].def_id);
                let recruited_flag = state.actors[sp_idx]
                    .ally_recruited_flag
                    .clone()
                    .or_else(|| cdef.and_then(|c| c.ally_recruited_flag.clone()));
                let fallen_flag = state.actors[sp_idx]
                    .ally_fallen_flag
                    .clone()
                    .or_else(|| cdef.and_then(|c| c.ally_fallen_flag.clone()));
                let returned_flag = state.actors[sp_idx]
                    .ally_returned_flag
                    .clone()
                    .or_else(|| cdef.and_then(|c| c.ally_returned_flag.clone()));
                let origin_zone = state.zone_id;
                let sp = &mut state.actors[sp_idx];
                if !sp.is_player_ally {
                    sp.ally_origin_zone = Some(origin_zone);
                    sp.ally_home_pos = Some((sp.footprint.x, sp.footprint.y));
                    sp.ally_home_facing = Some(sp.facing);
                    sp.ally_home_faction = Some(sp.faction.clone());
                    sp.ally_home_archetype = Some(sp.ai_archetype);
                    sp.ally_recruited_flag = recruited_flag.clone();
                    sp.ally_fallen_flag = fallen_flag;
                    sp.ally_returned_flag = returned_flag;
                    sp.is_player_ally = true;
                    sp.faction = "player_ally".to_string();
                    sp.disposition = Disposition::Friendly;
                    sp.ai_archetype = AiArchetype::PlayerAlly;
                    sp.alert_state = AlertState::Unaware;
                    sp.patrol_waypoints.clear();
                    sp.patrol_index = 0;
                    sp.suspicious_target = None;
                    sp.challenge_until_tick = 0;
                    sp.telegraph = None;
                    sp.pending_attack = None;
                    let sname = sp.name.clone();
                    if let Some(rf) = recruited_flag {
                        state.world_flags.insert(rf);
                    }
                    state.ally_order = AllyOrder::Follow;
                    events.push(GameEvent::AllyRecruited {
                        tick: now,
                        actor_id: speaker_id,
                        actor_name: sname.clone(),
                    });
                    events.push(GameEvent::Info {
                        tick: now,
                        message: format!(
                            "{sname} joins your party! Press [O] to toggle Follow / Hold, or left-click them adjacent to swap tiles."
                        ),
                    });
                }
            }
            None
        }
        DialogueEffect::DismissAlly => {
            if let Some(sp_idx) = state
                .actors
                .iter()
                .position(|a| a.id == speaker_id && a.is_alive() && a.is_player_ally)
            {
                let origin_zone = state.actors[sp_idx].ally_origin_zone;
                let recruited_flag = state.actors[sp_idx].ally_recruited_flag.clone();
                let sname = state.actors[sp_idx].name.clone();
                if let Some(rf) = recruited_flag {
                    state.world_flags.remove(&rf);
                }
                let in_origin_zone = origin_zone.is_none() || origin_zone == Some(state.zone_id);
                if in_origin_zone {
                    let home_pos = state.actors[sp_idx].ally_home_pos;
                    let home_facing = state.actors[sp_idx].ally_home_facing;
                    let sp = &mut state.actors[sp_idx];
                    sp.is_player_ally = false;
                    if let Some(hf) = sp.ally_home_faction.take() {
                        sp.faction = hf;
                    }
                    if let Some(ha) = sp.ally_home_archetype.take() {
                        sp.ai_archetype = ha;
                    }
                    sp.disposition = Disposition::Friendly;
                    sp.alert_state = AlertState::Unaware;
                    sp.clear_transient_combat_state();
                    sp.telegraph = None;
                    if let Some(hf) = home_facing {
                        sp.facing = hf;
                    }
                    if let Some((hx, hy)) = home_pos {
                        let w = sp.footprint.w;
                        let h = sp.footprint.h;
                        let target_fp = Footprint::new(hx, hy, w, h);
                        if state.grid.can_place_footprint(target_fp)
                            && state.is_footprint_free(target_fp, Some(speaker_id))
                        {
                            state.actors[sp_idx].footprint = target_fp;
                        }
                    }
                } else {
                    // Safely extract from hostile/foreign zone and restore into origin zone snapshot so they are never stranded.
                    let mut ally = state.actors.remove(sp_idx);
                    ally.is_player_ally = false;
                    if let Some(hf) = ally.ally_home_faction.take() {
                        ally.faction = hf;
                    }
                    if let Some(ha) = ally.ally_home_archetype.take() {
                        ally.ai_archetype = ha;
                    }
                    ally.disposition = Disposition::Friendly;
                    ally.alert_state = AlertState::Unaware;
                    ally.clear_transient_combat_state();
                    ally.telegraph = None;
                    if let Some((hx, hy)) = ally.ally_home_pos {
                        ally.footprint.x = hx;
                        ally.footprint.y = hy;
                    }
                    if let Some(hf) = ally.ally_home_facing {
                        ally.facing = hf;
                    }
                    if let Some(oz) = origin_zone {
                        if let Some(snap) = state.cached_zones.get_mut(&oz) {
                            snap.actors.retain(|a| a.id != ally.id);
                            snap.actors.push(ally);
                        }
                    }
                    state.active_dialogue = None;
                }
                events.push(GameEvent::AllyDismissed {
                    tick: now,
                    actor_id: speaker_id,
                    actor_name: sname.clone(),
                });
                events.push(GameEvent::Info {
                    tick: now,
                    message: format!("{sname} returns to post in Oakhaven."),
                });
            }
            None
        }
        DialogueEffect::UnlockDoor { door_id } => {
            let label = if let Some(d) = state.doors.get_mut(&door_id) {
                d.locked = false;
                d.label.clone()
            } else {
                format!("Door #{door_id}")
            };
            let coords = state.grid.door_tiles(door_id);
            if !coords.is_empty() {
                let is_open = coords.iter().all(|&(tx, ty)| {
                    matches!(
                        state.grid.get(tx, ty),
                        Some(TileKind::LinkedDoor { open: true, .. })
                    )
                });
                if !is_open {
                    let fps = state.living_footprints();
                    if let Ok(open) = state.grid.toggle_linked_door(door_id, &fps) {
                        events.push(GameEvent::DoorToggled {
                            tick: now,
                            door_id,
                            open,
                        });
                    }
                }
            }
            events.push(GameEvent::Info {
                tick: now,
                message: format!("{label} has been unlocked."),
            });
            state.recompute_fov();
            None
        }
        DialogueEffect::SetFlag { flag } => {
            state.world_flags.insert(flag);
            None
        }
        DialogueEffect::GiveItem { item_id } => {
            let iid = state.next_item_id;
            state.next_item_id += 1;
            if let Ok(item) = reg.instantiate_by_id(iid, &item_id, None) {
                let name = item.display_name(reg);
                let p_fp = state.actors[p_idx].footprint;
                if state.actors[p_idx]
                    .inventory
                    .auto_place_item(item.clone(), reg)
                    .is_err()
                {
                    state.ground_items.push(GroundItem {
                        x: p_fp.x,
                        y: p_fp.y,
                        item,
                    });
                }
                events.push(GameEvent::Info {
                    tick: now,
                    message: format!("Received {name}."),
                });
            }
            None
        }
        DialogueEffect::ApplyPatronEffect { effect_id } => {
            if let Some(eff_def) = reg.patron_effects.get(&effect_id) {
                state.actors[p_idx].apply_patron_effect(&effect_id, reg);
                events.push(GameEvent::PatronEffectApplied {
                    tick: now,
                    effect_id: eff_def.id.clone(),
                    effect_name: eff_def.name.clone(),
                    kind: eff_def.kind,
                });
                let verb = match eff_def.kind {
                    PatronEffectKind::Blessing => "Blessing received",
                    PatronEffectKind::Curse => "Curse inflicted",
                };
                events.push(GameEvent::Info {
                    tick: now,
                    message: format!("{verb}: {}.", eff_def.name),
                });
            } else {
                events.push(GameEvent::Error {
                    tick: now,
                    message: format!("Unknown patron effect '{effect_id}'."),
                });
            }
            None
        }
        DialogueEffect::Multiple { effects } => {
            let mut override_node = None;
            for sub in effects {
                if let Some(ov) =
                    apply_dialogue_effect(state, reg, p_idx, speaker_id, sub, now, events)
                {
                    override_node = Some(ov);
                }
            }
            override_node
        }
    }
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
    let p_fp = state.actors[p_idx].footprint;
    let speaker_valid = if let Some(pid) = active.prop_id {
        state.props.iter().find(|pr| pr.id == pid).is_some_and(|pr| {
            p_fp.edge_distance(Footprint::new(pr.x, pr.y, 1, 1)) <= 3
        })
    } else {
        state.actors.iter().find(|a| a.id == active.npc_id).is_some_and(|s| {
            if !s.is_alive() {
                return false;
            }
            let max_range = if s.disposition == Disposition::Friendly {
                2
            } else {
                6
            };
            if p_fp.edge_distance(s.footprint) > max_range {
                return false;
            }
            if s.disposition == Disposition::Hostile
                && !has_line_of_sight(&state.grid, p_fp, s.footprint)
            {
                return false;
            }
            true
        })
    };
    if !speaker_valid {
        state.active_dialogue = None;
        events.push(GameEvent::Info {
            tick: now,
            message: "The conversation has ended.".into(),
        });
        return;
    }
    let Some(dlg) = state.get_dialogue_def(&active.dialogue_id, reg) else {
        state.active_dialogue = None;
        return;
    };
    let Some(node) = dlg.find_node(&active.node_id) else {
        state.active_dialogue = None;
        return;
    };
    let Some(choice) = node
        .choices
        .iter()
        .find(|c| {
            c.id == choice_id
                && c.condition
                    .as_ref()
                    .is_none_or(|cond| state.eval_dialogue_condition(cond, reg))
        })
        .cloned()
    else {
        events.push(GameEvent::Error {
            tick: now,
            message: format!("Unavailable dialogue choice '{choice_id}'."),
        });
        return;
    };

    let (next_node, chosen_effect) = if let Some(check) = choice.skill_check {
        let p_val = state.actors[p_idx].skill_value(check.skill, reg);
        let reduction = check
            .leverage_flag
            .as_deref()
            .filter(|fl| state.world_flags.contains(*fl))
            .map(|_| check.leverage_reduction)
            .unwrap_or(0);
        let eff_dc = check.dc.saturating_sub(reduction);
        let succeeded = p_val >= eff_dc;
        events.push(GameEvent::SkillCheckResolved {
            tick: now,
            skill: check.skill,
            player_value: p_val,
            dc: eff_dc,
            succeeded,
        });
        let xp_key = format!("{}:{}:{}", active.dialogue_id, active.node_id, choice_id);
        if state.actors[p_idx]
            .awarded_dialogue_xp_nodes
            .insert(xp_key)
        {
            let amt = if succeeded {
                reg.progression.xp_persuasion_check_pass
            } else {
                reg.progression.xp_persuasion_check_attempt
            };
            award_player_skill_xp(state, reg, check.skill, amt, now, events);
        }
        if succeeded {
            if check.skill == SkillKind::Persuasion {
                state.telemetry.persuasions_succeeded += 1;
            }
            (choice.next_node, choice.effect)
        } else {
            (
                Some(check.fail_node),
                check.fail_effect.map(|b| *b),
            )
        }
    } else {
        if matches!(
            choice.condition,
            Some(DialogueCondition::SkillAtLeast {
                skill: SkillKind::Persuasion,
                ..
            })
        ) {
            state.telemetry.persuasions_succeeded += 1;
            let xp_key = format!("{}:{}:{}", active.dialogue_id, active.node_id, choice_id);
            if state.actors[p_idx]
                .awarded_dialogue_xp_nodes
                .insert(xp_key)
            {
                award_player_skill_xp(
                    state,
                    reg,
                    SkillKind::Persuasion,
                    reg.progression.xp_persuasion_bounty,
                    now,
                    events,
                );
            }
        }
        (choice.next_node, choice.effect)
    };

    let mut resolved_next_node = next_node;
    if let Some(eff) = chosen_effect {
        if let Some(override_node) =
            apply_dialogue_effect(state, reg, p_idx, active.npc_id, eff, now, events)
        {
            resolved_next_node = Some(override_node);
        }
    }

    if let Some(nid) = resolved_next_node {
        state.active_dialogue = Some(ActiveDialogue {
            npc_id: active.npc_id,
            prop_id: active.prop_id,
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
    state: &mut GameState,
    reg: &ContentRegistry,
    picked_def_id: &str,
    tick: u64,
    events: &mut Vec<GameEvent>,
) {
    if state.zone_id == ZoneId::Dungeon
        && state.victory.is_none()
        && state.player_has_quest_tag(&reg.dungeon.goal_tag)
    {
        let goal_item_name = reg
            .accessories
            .get(&reg.dungeon.goal_item_id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| reg.dungeon.goal_item_id.clone());
        if !state.world_flags.contains("varek_slain")
            && !state.world_flags.contains("boss_persuaded")
            && !state.world_flags.contains("varek_pacified")
            && state.eval_dialogue_condition(&DialogueCondition::BloodlessRecord, reg)
        {
            state
                .world_flags
                .insert("ironcrown_resolved_bloodlessly".to_string());
        }
        if state.run_origin == ZoneId::Dungeon {
            let summary = VictorySummary {
                archetype_id: state.archetype_id.clone(),
                goal_item_name: goal_item_name.clone(),
                world_tick: tick,
                telemetry: state.telemetry.clone(),
                world_flags: state.world_flags.iter().cloned().collect(),
            };
            state.victory = Some(summary.clone());
            events.push(GameEvent::DungeonCompleted { tick, summary });
            events.push(GameEvent::Info {
                tick,
                message: format!(
                    "Claimed {goal_item_name}! You have conquered {}.",
                    reg.dungeon.name
                ),
            });
        } else {
            state
                .world_flags
                .insert("ironcrown_seal_acquired".to_string());
            events.push(GameEvent::Info {
                tick,
                message: format!(
                    "Claimed {goal_item_name}! Return to Mayor Aldric in Oakhaven Village to turn in the contract."
                ),
            });
        }
    }
    for q in state.all_quest_defs(reg) {
        let matched = q.target_item_id == picked_def_id;
        if matched && state.quest_status(&q.id) != QuestStatus::Completed {
            events.push(GameEvent::Info {
                tick,
                message: q.summary_ready.clone(),
            });
        }
    }
}

// =============================================================================
// Generic Channeled Magic & Systemic Environmental Hazards (Fire / Smoke / etc.)
// =============================================================================

fn sync_hazard_grid_caches(state: &mut GameState, reg: &ContentRegistry) {
    let total = (state.grid.width * state.grid.height) as usize;
    state.grid.opaque_hazard_tiles.clear();
    state.grid.opaque_hazard_tiles.resize(total, false);
    state.grid.dynamic_lit_tiles.clear();
    state.grid.dynamic_lit_tiles.resize(total, false);

    let mut light_sources: Vec<(i32, i32, f32)> = Vec::new();
    for (&(x, y), list) in &state.tile_hazards {
        let mut max_light = 0.0f32;
        let mut opaque = false;
        for hz in list {
            if let Some(def) = reg.magic.hazard(&hz.hazard_id) {
                if def.blocks_sight {
                    opaque = true;
                }
                if def.light_radius > max_light {
                    max_light = def.light_radius;
                }
            }
        }
        if opaque {
            if let Some(idx) = state.grid.idx(x, y) {
                state.grid.opaque_hazard_tiles[idx] = true;
            }
        }
        if max_light > 0.0 {
            light_sources.push((x, y, max_light));
        }
    }

    // Active channeling casts a bright dynamic light pool around the caster.
    for a in &state.actors {
        if a.is_alive() && a.channeling.is_some() {
            let r = a.channeling_light_radius(reg);
            if r > 0.0 {
                let (cx, cy) = a.footprint.center_f32();
                light_sources.push((cx.floor() as i32, cy.floor() as i32, r));
            }
        }
    }

    for (lx, ly, r) in light_sources {
        let ri = r.ceil() as i32;
        let r_sq = r * r;
        let min_x = (lx - ri).max(0);
        let max_x = (lx + ri).min(state.grid.width as i32 - 1);
        let min_y = (ly - ri).max(0);
        let max_y = (ly + ri).min(state.grid.height as i32 - 1);
        let src_fp = Footprint::new(lx, ly, 1, 1);
        for ty in min_y..=max_y {
            for tx in min_x..=max_x {
                let dx = (tx - lx) as f32;
                let dy = (ty - ly) as f32;
                if dx * dx + dy * dy <= r_sq {
                    if let Some(idx) = state.grid.idx(tx, ty) {
                        if !state.grid.dynamic_lit_tiles[idx]
                            && has_line_of_sight(&state.grid, src_fp, Footprint::new(tx, ty, 1, 1))
                        {
                            state.grid.dynamic_lit_tiles[idx] = true;
                        }
                    }
                }
            }
        }
    }
}

fn is_village_resident(actor: &Actor) -> bool {
    !actor.is_player && (actor.faction == "village" || actor.faction == "village_watch")
}

fn is_owned_village_prop(
    state: &GameState,
    prop: &DungeonPropPlacement,
    reg: &ContentRegistry,
) -> bool {
    if prop.building_id.is_some() || state.grid.get_building_id(prop.x, prop.y).is_some() {
        return true;
    }
    // Wild roadside trees/foliage and roadside lantern posts are not owned village buildings/stalls
    if reg
        .village_gen
        .tree_models
        .iter()
        .any(|tm| tm == &prop.tile_model_id)
        || prop.tile_model_id == reg.village_gen.lamp_model
    {
        return false;
    }
    // Outdoor decor (crates/barrels) counts as village property only when next to a village building
    for dy in -2..=2 {
        for dx in -2..=2 {
            if state.grid.get_building_id(prop.x + dx, prop.y + dy).is_some() {
                return true;
            }
        }
    }
    false
}

/// Alerts nearby faction allies (including Neutral guards) when an ally is attacked, damaged,
/// or killed within sight or close earshot. Once alerted, allies turn Hostile and exit parley.
fn propagate_allied_combat_alert(
    state: &mut GameState,
    victim_idx: usize,
    origin_fp: Footprint,
    is_loud: bool,
    now: u64,
    events: &mut Vec<GameEvent>,
) {
    let victim_id = state.actors[victim_idx].id;
    let victim_faction = state.actors[victim_idx].faction.clone();
    if victim_faction.is_empty() || victim_faction == "neutral" || victim_faction == "player" {
        return;
    }
    let grid = state.grid.clone();
    let (ox, oy) = origin_fp.center_f32();
    let mut alerted_names: Vec<String> = Vec::new();
    let mut alerted_ids: Vec<u64> = Vec::new();
    for a in &mut state.actors {
        if a.is_player || !a.is_alive() || a.id == victim_id {
            continue;
        }
        if a.faction != victim_faction || a.disposition == Disposition::Pacified {
            continue;
        }
        if a.disposition == Disposition::Hostile && a.alert_state == AlertState::Alerted {
            continue;
        }
        let dist = a.footprint.edge_distance(origin_fp);
        let has_los = has_line_of_sight(&grid, a.footprint, origin_fp);
        let noticed = (has_los && dist <= a.vision_radius.max(11))
            || (is_loud && dist <= 10)
            || (!is_loud && dist <= 5);
        if !noticed {
            continue;
        }
        a.disposition = Disposition::Hostile;
        a.alert_state = AlertState::Alerted;
        a.challenge_until_tick = 0;
        a.suspicious_target = None;
        a.suspicious_wait_until_tick = 0;
        let (acx, acy) = a.footprint.center_f32();
        let fdx = (ox - acx).round() as i32;
        let fdy = (oy - acy).round() as i32;
        if fdx != 0 || fdy != 0 {
            a.facing = (fdx.clamp(-1, 1), fdy.clamp(-1, 1));
        }
        alerted_names.push(a.name.clone());
        alerted_ids.push(a.id);
    }
    if let Some(ref dlg) = state.active_dialogue {
        if alerted_ids.contains(&dlg.npc_id) {
            state.active_dialogue = None;
        }
    }
    for name in alerted_names {
        events.push(GameEvent::Info {
            tick: now,
            message: format!("{name} witnesses the attack and rushes to defend their ally!"),
        });
    }
}

/// Non-combatant civilian panic & shelter response when fire or violent commotion occurs nearby.
fn try_civilian_panic_step(
    state: &mut GameState,
    reg: &ContentRegistry,
    a_idx: usize,
    now: u64,
    events: &mut Vec<GameEvent>,
) -> Option<u64> {
    let a_fp = state.actors[a_idx].footprint;
    let aid = state.actors[a_idx].id;

    // Locate nearest nearby fire hazard (within 5 tiles) or active hostile combatant (within 6 tiles)
    let mut nearest_threat: Option<(u32, i32, i32)> = None;
    for (&(hx, hy), list) in &state.tile_hazards {
        if list.iter().any(|h| h.hazard_id == "fire") {
            let d = a_fp.edge_distance(Footprint::new(hx, hy, 1, 1));
            if d <= 5 && nearest_threat.is_none_or(|(bd, _, _)| d < bd) {
                nearest_threat = Some((d, hx, hy));
            }
        }
    }
    for other in &state.actors {
        if other.is_player || !other.is_alive() || other.id == aid {
            continue;
        }
        if other.disposition == Disposition::Hostile && other.alert_state == AlertState::Alerted {
            let d = a_fp.edge_distance(other.footprint);
            if d <= 6
                && has_line_of_sight(&state.grid, a_fp, other.footprint)
                && nearest_threat.is_none_or(|(bd, _, _)| d < bd)
            {
                nearest_threat = Some((d, other.footprint.x, other.footprint.y));
            }
        }
    }
    let (cur_dist, tx, ty) = nearest_threat?;
    let threat_fp = Footprint::new(tx, ty, 1, 1);

    // Deterministically pick the adjacent walkable step that maximizes distance from the threat
    let mut best_step: Option<(u32, i32, i32)> = None;
    for (dx, dy) in [(0, -1), (0, 1), (-1, 0), (1, 0), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
        let cand = a_fp.shifted(dx, dy);
        if !state.grid.can_place_footprint(cand) || !state.is_footprint_free(cand, Some(aid)) {
            continue;
        }
        let steps_into_fire = cand.tiles().into_iter().any(|pos| {
            state
                .tile_hazards
                .get(&pos)
                .is_some_and(|list| list.iter().any(|h| h.hazard_id == "fire"))
        });
        if steps_into_fire {
            continue;
        }
        let nd = cand.edge_distance(threat_fp);
        if nd > cur_dist && best_step.is_none_or(|(bd, _, _)| nd > bd) {
            best_step = Some((nd, dx, dy));
        }
    }
    let (_, dx, dy) = best_step?;
    let dest = a_fp.shifted(dx, dy);
    let mv_ticks = state.actors[a_idx].move_ticks(dx, dy, false, reg);
    state.actors[a_idx].footprint = dest;
    state.actors[a_idx].facing = (dx.signum(), dy.signum());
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
        x: dest.x,
        y: dest.y,
        duration_ticks: mv_ticks,
        nudged: false,
    });
    push_enemy_decision(
        events,
        state,
        a_idx,
        "civilian_flee",
        Some((dest.x, dest.y)),
        None,
        "flee_fire_or_combat",
    );
    Some(mv_ticks)
}

fn trigger_village_crime_alarm(
    state: &mut GameState,
    _reg: &ContentRegistry,
    origin_fp: Footprint,
    crime_kind: &str,
    now: u64,
    reason: &str,
    unforgivable: bool,
    events: &mut Vec<GameEvent>,
) {
    if state.zone_id != ZoneId::Village {
        return;
    }
    if crime_kind == "arson" {
        state.world_flags.insert("village_buildings_burned".to_string());
    } else if crime_kind == "assault" {
        state.world_flags.insert("village_resident_harmed".to_string());
    }

    // Witness check: no telepathic map-wide alarm when nobody sees or hears the commotion.
    let grid = state.grid.clone();
    let mut witness_positions: Vec<Footprint> = Vec::new();
    for a in &state.actors {
        if !is_village_resident(a) || !a.is_alive() || a.disposition == Disposition::Pacified {
            continue;
        }
        let d = a.footprint.edge_distance(origin_fp);
        let los = has_line_of_sight(&grid, a.footprint, origin_fp);
        if (los && d <= a.vision_radius.max(12)) || d <= 10 || (unforgivable && d <= 12) {
            witness_positions.push(a.footprint);
        }
    }

    if witness_positions.is_empty() {
        // Unwitnessed commotion: emit loud noise so nearby watchmen investigate instead of telepathing
        emit_noise_with_volume(state, origin_fp, 12, 95, events);
        return;
    }

    let already_active = state.world_flags.contains("village_crime_active");
    state.world_flags.insert("village_crime_active".to_string());
    match crime_kind {
        "arson" => {
            state.world_flags.insert("village_arson_crime".to_string());
        }
        "assault" => {
            state.world_flags.insert("village_assault_crime".to_string());
        }
        _ => {
            state.world_flags.insert("village_theft_crime".to_string());
        }
    }
    if unforgivable {
        state
            .world_flags
            .insert("village_crime_unforgivable".to_string());
    }
    state.village_bounty_gold = state
        .village_bounty_gold
        .saturating_add(if unforgivable { 80 } else { 40 })
        .max(40);
    if let Some(pi) = state.player_idx() {
        state.actors[pi].stealth_active = false;
    }
    // Alert only village guards/watchers who witnessed the crime or are within alarm shout range
    for a in &mut state.actors {
        if !a.is_alive() || !is_village_resident(a) {
            continue;
        }
        let is_guard_or_watch = a.watches_property || a.is_merchant || a.role == "npc_watchman";
        if !is_guard_or_watch {
            continue;
        }
        let in_alarm_range = a.role == "npc_watchman"
            || witness_positions
                .iter()
                .any(|&wfp| a.footprint.edge_distance(wfp) <= 14 || a.footprint.edge_distance(origin_fp) <= 12);
        if in_alarm_range {
            a.disposition = Disposition::Hostile;
            a.alert_state = AlertState::Alerted;
            a.suspicious_target = None;
            a.suspicious_wait_until_tick = 0;
            a.challenge_until_tick = 0;
            if a.is_merchant && (crime_kind == "theft" || a.footprint.edge_distance(origin_fp) <= 12) {
                a.service_revoked = true;
            }
        }
    }
    if !already_active || unforgivable {
        events.push(GameEvent::Info {
            tick: now,
            message: format!("ALARM! {reason} Oakhaven's watch responds!"),
        });
    }
}

fn trigger_village_fire_hostility(
    state: &mut GameState,
    reg: &ContentRegistry,
    origin_fp: Footprint,
    now: u64,
    reason: &str,
    unforgivable: bool,
    events: &mut Vec<GameEvent>,
) {
    trigger_village_crime_alarm(state, reg, origin_fp, "arson", now, reason, unforgivable, events);
}

#[allow(clippy::too_many_arguments)]
fn ignite_tile_hazard(
    state: &mut GameState,
    reg: &ContentRegistry,
    x: i32,
    y: i32,
    hazard_id: &str,
    base_duration: u64,
    intensity: u8,
    source_actor_id: Option<u64>,
    is_player_sourced: bool,
    now: u64,
    events: &mut Vec<GameEvent>,
) {
    let Some(tk) = state.grid.get(x, y) else {
        return;
    };
    if matches!(tk, TileKind::Wall | TileKind::Pillar) {
        return;
    }
    let Some(hdef) = reg.magic.hazard(hazard_id) else {
        return;
    };
    let mut dur = base_duration.max(100);
    if hdef.spreads {
        let surf_rule = reg.magic.flammability.surface_rule(state.grid.get_surface(x, y));
        dur = ((dur as f32) * surf_rule.burn_duration_mult.max(0.25)).round() as u64;
        dur = dur.max(100);
        if matches!(tk, TileKind::LinkedDoor { open: false, .. }) {
            dur = dur.saturating_add(240);
        }
        for p in &state.props {
            if p.x == x && p.y == y {
                if let Some(pr) = reg.magic.flammability.prop_rule(&p.tile_model_id) {
                    dur = dur.saturating_add(pr.burn_bonus_ticks);
                }
            }
        }
    }

    let entry = state.tile_hazards.entry((x, y)).or_default();
    if let Some(existing) = entry.iter_mut().find(|h| h.hazard_id == hazard_id) {
        existing.intensity = existing.intensity.max(intensity);
        existing.remaining_ticks = existing.remaining_ticks.max(dur);
        if is_player_sourced {
            existing.is_player_sourced = true;
            existing.source_actor_id = source_actor_id;
        }
    } else {
        entry.push(ActiveTileHazard {
            hazard_id: hazard_id.to_string(),
            intensity,
            remaining_ticks: dur,
            source_actor_id,
            is_player_sourced,
        });
    }

    if hdef.leaves_decal.as_deref() == Some("Scorch") {
        state.decals.insert((x, y), DecalKind::Scorch);
    }

    // Recklessly igniting owned village buildings, doors, or owned town props alarms witnesses.
    // Wild roadside trees/foliage near the bridge do NOT count as village property.
    if is_player_sourced && hdef.is_hostile_property_damage && state.zone_id == ZoneId::Village {
        let in_building = state.grid.get_building_id(x, y).is_some();
        let on_door = matches!(tk, TileKind::LinkedDoor { .. });
        let on_owned_flammable_prop = state.props.iter().any(|p| {
            p.x == x
                && p.y == y
                && is_owned_village_prop(state, p, reg)
                && reg.magic.flammability.prop_rule(&p.tile_model_id).is_some()
        });
        if in_building || on_door || on_owned_flammable_prop {
            trigger_village_fire_hostility(
                state,
                reg,
                Footprint::new(x, y, 1, 1),
                now,
                "You set Oakhaven property ablaze!",
                false,
                events,
            );
        }
    }
}

fn ignite_caster_feet_backlash(
    state: &mut GameState,
    reg: &ContentRegistry,
    actor_idx: usize,
    now: u64,
    events: &mut Vec<GameEvent>,
) {
    let cfg = &reg.magic.containment;
    if !cfg.backlash_ignite_caster_feet {
        return;
    }
    let Some(hid) = cfg.backlash_hazard_id.as_deref() else {
        return;
    };
    let fp = state.actors[actor_idx].footprint;
    let aid = state.actors[actor_idx].id;
    let is_player = state.actors[actor_idx].is_player;
    let dur = cfg.backlash_hazard_duration_ticks.max(100);
    let inten = cfg.backlash_hazard_intensity.max(1);
    for (tx, ty) in fp.tiles() {
        ignite_tile_hazard(
            state,
            reg,
            tx,
            ty,
            hid,
            dur,
            inten,
            Some(aid),
            is_player,
            now,
            events,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn execute_open_spell(
    state: &mut GameState,
    reg: &ContentRegistry,
    p_idx: usize,
    spell_id: &str,
    target_x: i32,
    target_y: i32,
    force_dx: i32,
    force_dy: i32,
    events: &mut Vec<GameEvent>,
) -> u64 {
    let now = state.world_tick;
    let Some(spell) = reg.magic.spell(spell_id) else {
        events.push(GameEvent::Error {
            tick: now,
            message: format!("Unknown spell '{spell_id}'."),
        });
        return 0;
    };
    if !state.actors[p_idx].known_spells.iter().any(|s| s == spell_id) {
        events.push(GameEvent::Error {
            tick: now,
            message: format!("You do not know {}.", spell.name),
        });
        return 0;
    }
    if state.actors[p_idx].channeling.is_some() {
        events.push(GameEvent::Info {
            tick: now,
            message: "A rift is already open — Feed, Release, or Cancel it first.".into(),
        });
        return 0;
    }
    if !state.grid.in_bounds(target_x, target_y) {
        events.push(GameEvent::Error {
            tick: now,
            message: "Target is out of bounds.".into(),
        });
        return 0;
    }
    let Some(tier1) = spell.tier_def(1) else {
        return 0;
    };
    let school = reg.magic.school(&spell.school_id);
    let spell_skill = school.map(|s| s.skill).unwrap_or(SkillKind::Arcane);
    let p_fp = state.actors[p_idx].footprint;
    {
        let spell_cap = spell.tiers.iter().map(|t| t.range).max().unwrap_or(tier1.range);
        let max_range = state.actors[p_idx]
            .max_spell_reach_for_skill(spell_skill, reg)
            .min(spell_cap);
        let dist = p_fp.edge_distance(Footprint::new(target_x, target_y, 1, 1));
        if dist > max_range {
            events.push(GameEvent::Info {
                tick: now,
                message: format!(
                    "Target is out of reach ({dist} > {max_range} tiles — raise {} skill to extend reach).",
                    spell_skill.label()
                ),
            });
            return 0;
        }
        if state
            .grid
            .get(target_x, target_y)
            .is_none_or(|t| matches!(t, TileKind::Wall | TileKind::Pillar))
        {
            events.push(GameEvent::Info {
                tick: now,
                message: format!("Cannot target {} inside solid stone.", spell.name),
            });
            return 0;
        }
        if spell.requires_los
            && !has_line_of_sight(&state.grid, p_fp, Footprint::new(target_x, target_y, 1, 1))
        {
            events.push(GameEvent::Info {
                tick: now,
                message: "No line of sight to target location.".into(),
            });
            return 0;
        }
    }

    if state.actors[p_idx].stamina < spell.open_stamina {
        events.push(GameEvent::Info {
            tick: now,
            message: format!(
                "Not enough stamina to open {} (need {}).",
                spell.name, spell.open_stamina
            ),
        });
        return 0;
    }

    let (cx, cy) = p_fp.center_f32();
    let aim_dx = ((target_x as f32 + 0.5) - cx).signum() as i32;
    let aim_dy = ((target_y as f32 + 0.5) - cy).signum() as i32;
    let aim_dir = if aim_dx == 0 && aim_dy == 0 {
        state.actors[p_idx].facing
    } else {
        (aim_dx, aim_dy)
    };

    let origin_dist = p_fp.edge_distance(Footprint::new(target_x, target_y, 1, 1));
    let has_force = force_dx != 0 || force_dy != 0;
    let safe_tier = state.actors[p_idx]
        .safe_containment_tier_for_skill(spell_skill, origin_dist, has_force, reg);
    let overchanneling = 1 > safe_tier;
    let (backlash_dmg, backlash_stm, backlash_stag) =
        compute_school_backlash(1, safe_tier, school, &reg.magic.containment);

    state.actors[p_idx].stamina =
        (state.actors[p_idx].stamina - spell.open_stamina - backlash_stm).max(0);
    state.actors[p_idx].facing = aim_dir;
    state.actors[p_idx].stealth_active = false;
    state.actors[p_idx].channeling = Some(ChannelingState {
        spell_id: spell.id.clone(),
        tier: 1,
        target_x,
        target_y,
        aim_dir,
        force_dx,
        force_dy,
        overchannel_steps: u8::from(overchanneling),
    });

    let mut delta_t = state.actors[p_idx].scale_ticks(spell.open_ticks, 1.0, reg);
    if backlash_stag > 0 {
        delta_t = delta_t.saturating_add(backlash_stag / 2);
        let stag_until = now + delta_t + backlash_stag;
        state.actors[p_idx].stagger_until_tick =
            state.actors[p_idx].stagger_until_tick.max(stag_until);
    }
    record_actor_action(
        &mut state.actors[p_idx],
        ActorActionKind::Channel,
        now,
        delta_t,
        None,
        Some((target_x as f32 + 0.5, target_y as f32 + 0.5)),
    );

    if backlash_dmg > 0 {
        state.actors[p_idx].hp = (state.actors[p_idx].hp - backlash_dmg).max(0);
        if school.is_none_or(|s| s.backlash_ignite_feet) {
            ignite_caster_feet_backlash(state, reg, p_idx, now, events);
        }
    }

    let p_id = state.actors[p_idx].id;
    events.push(GameEvent::SpellOpened {
        tick: now,
        actor_id: p_id,
        spell_id: spell.id.clone(),
        spell_name: spell.name.clone(),
        tier: 1,
        target_x,
        target_y,
        overchanneling,
    });

    if let Some(school) = reg.magic.school(&spell.school_id) {
        if school.channel_noise_radius > 0 {
            emit_noise_with_volume(
                state,
                p_fp,
                school.channel_noise_radius,
                school.channel_noise_volume,
                events,
            );
        }
    }

    sync_hazard_grid_caches(state, reg);
    if !state.actors[p_idx].is_alive() {
        handle_actor_death(
            state,
            reg,
            p_idx,
            DeathInfo {
                death_tick: now,
                impact_tick: now,
                impulse_dir: [0.0, 0.0],
                impact_force: 0.0,
                hit_zone: HitZone::Torso,
                attacker_id: Some(p_id),
                weapon_name: Some(spell.name.clone()),
            },
            events,
        );
    }
    delta_t
}

fn execute_feed_spell(
    state: &mut GameState,
    reg: &ContentRegistry,
    p_idx: usize,
    events: &mut Vec<GameEvent>,
) -> u64 {
    let now = state.world_tick;
    let Some(ch) = state.actors[p_idx].channeling.clone() else {
        events.push(GameEvent::Info {
            tick: now,
            message: "No open rift to feed.".into(),
        });
        return 0;
    };
    let Some(spell) = reg.magic.spell(&ch.spell_id) else {
        state.actors[p_idx].channeling = None;
        return 0;
    };
    let max_t = spell.max_tier().min(reg.magic.containment.max_tier);
    let next_tier = ch.tier.saturating_add(1);
    if next_tier > max_t {
        // Pushed past hard rupture limit -> immediate rupture detonation centered on caster!
        let self_mult = reg.magic.containment.rupture_detonation_self_mult;
        trigger_spell_detonation(state, reg, p_idx, "rupture", self_mult, now, events);
        return state.actors[p_idx].scale_ticks(spell.release_ticks, 1.0, reg);
    }
    if state.actors[p_idx].stamina < spell.feed_stamina {
        events.push(GameEvent::Info {
            tick: now,
            message: format!(
                "Not enough stamina to feed {} (need {}). Release or Cancel instead.",
                spell.name, spell.feed_stamina
            ),
        });
        return 0;
    }

    let school = reg.magic.school(&spell.school_id);
    let safe_tier = state.actors[p_idx].active_safe_containment_tier(reg);
    let overchanneling = next_tier > safe_tier;
    let (backlash_dmg, backlash_stm, backlash_stag) =
        compute_school_backlash(next_tier, safe_tier, school, &reg.magic.containment);

    state.actors[p_idx].stamina =
        (state.actors[p_idx].stamina - spell.feed_stamina - backlash_stm).max(0);
    if let Some(c) = state.actors[p_idx].channeling.as_mut() {
        c.tier = next_tier;
        if overchanneling {
            c.overchannel_steps = c.overchannel_steps.saturating_add(1);
        }
    }

    let mut delta_t = state.actors[p_idx].scale_ticks(spell.feed_ticks, 1.0, reg);
    if backlash_stag > 0 {
        delta_t = delta_t.saturating_add(backlash_stag / 2);
        let stag_until = now + delta_t + backlash_stag;
        state.actors[p_idx].stagger_until_tick =
            state.actors[p_idx].stagger_until_tick.max(stag_until);
    }
    record_actor_action(
        &mut state.actors[p_idx],
        ActorActionKind::Channel,
        now,
        delta_t,
        None,
        Some((ch.target_x as f32 + 0.5, ch.target_y as f32 + 0.5)),
    );

    if backlash_dmg > 0 {
        state.actors[p_idx].hp = (state.actors[p_idx].hp - backlash_dmg).max(0);
        if school.is_none_or(|s| s.backlash_ignite_feet) {
            ignite_caster_feet_backlash(state, reg, p_idx, now, events);
        }
    }

    let p_id = state.actors[p_idx].id;
    let p_fp = state.actors[p_idx].footprint;
    events.push(GameEvent::SpellFed {
        tick: now,
        actor_id: p_id,
        spell_id: spell.id.clone(),
        spell_name: spell.name.clone(),
        tier: next_tier,
        overchanneling,
        backlash_damage: backlash_dmg,
        backlash_stamina: backlash_stm,
    });

    if let Some(school) = reg.magic.school(&spell.school_id) {
        if school.channel_noise_radius > 0 {
            emit_noise_with_volume(
                state,
                p_fp,
                school.channel_noise_radius + (next_tier as u32) * 2,
                school.channel_noise_volume + (next_tier as u32) * 8,
                events,
            );
        }
    }

    sync_hazard_grid_caches(state, reg);
    if !state.actors[p_idx].is_alive() {
        state.actors[p_idx].channeling = None;
        sync_hazard_grid_caches(state, reg);
        handle_actor_death(
            state,
            reg,
            p_idx,
            DeathInfo {
                death_tick: now,
                impact_tick: now,
                impulse_dir: [0.0, 0.0],
                impact_force: 0.0,
                hit_zone: HitZone::Torso,
                attacker_id: Some(p_id),
                weapon_name: Some(spell.name.clone()),
            },
            events,
        );
    }
    delta_t
}

fn execute_release_spell(
    state: &mut GameState,
    reg: &ContentRegistry,
    p_idx: usize,
    events: &mut Vec<GameEvent>,
) -> u64 {
    let now = state.world_tick;
    let Some(ch) = state.actors[p_idx].channeling.take() else {
        events.push(GameEvent::Info {
            tick: now,
            message: "No open rift to release.".into(),
        });
        return 0;
    };
    let Some(spell) = reg.magic.spell(&ch.spell_id) else {
        sync_hazard_grid_caches(state, reg);
        return 0;
    };
    let Some(tier_def) = spell.tier_def(ch.tier) else {
        sync_hazard_grid_caches(state, reg);
        return 0;
    };

    let p_id = state.actors[p_idx].id;
    let p_fp = state.actors[p_idx].footprint;
    let school = reg.magic.school(&spell.school_id);
    let spell_skill = school.map(|s| s.skill).unwrap_or(SkillKind::Arcane);
    let eff_skill = state.actors[p_idx].effective_magic_skill(spell_skill, reg);
    let origin_dist = p_fp.edge_distance(Footprint::new(ch.target_x, ch.target_y, 1, 1));
    let max_t = spell.max_tier().min(reg.magic.containment.max_tier);
    let req_tier = state.actors[p_idx].min_breakthrough_tier_for_skill(
        spell_skill,
        origin_dist,
        max_t,
        reg,
    );
    let was_overchanneling = ch.overchannel_steps > 0;

    // Distant origins that have not been Fed to their breakthrough tier fizzle harmlessly.
    if ch.tier < req_tier {
        let delta_t = state.actors[p_idx].scale_ticks(spell.cancel_ticks, 1.0, reg);
        record_actor_action(
            &mut state.actors[p_idx],
            ActorActionKind::Idle,
            now,
            delta_t,
            None,
            None,
        );
        events.push(GameEvent::SpellReleased {
            tick: now,
            actor_id: p_id,
            spell_id: spell.id.clone(),
            spell_name: spell.name.clone(),
            tier: ch.tier,
            target_x: ch.target_x,
            target_y: ch.target_y,
            affected_tiles: Vec::new(),
            hits: 0,
            total_damage: 0,
        });
        events.push(GameEvent::Info {
            tick: now,
            message: format!(
                "The distant rift was too faint to erupt (charge to Tier {req_tier} to break through)."
            ),
        });
        sync_hazard_grid_caches(state, reg);
        return delta_t;
    }

    let spell_dmg =
        compute_spell_damage_at_distance(tier_def, eff_skill, origin_dist, &reg.magic.attenuation);
    let (dmg_mult, spread_mult) =
        distance_attenuation_multipliers(origin_dist, eff_skill, &reg.magic.attenuation);

    state.actors[p_idx].stamina = (state.actors[p_idx].stamina - spell.release_stamina).max(0);
    let delta_t = state.actors[p_idx].scale_ticks(spell.release_ticks, 1.0, reg);
    record_actor_action(
        &mut state.actors[p_idx],
        ActorActionKind::Attack,
        now,
        delta_t,
        None,
        Some((ch.target_x as f32 + 0.5, ch.target_y as f32 + 0.5)),
    );

    let affected_tiles = compute_spell_tiles_scaled(
        &state.grid,
        p_fp,
        spell,
        tier_def,
        ch.target_x,
        ch.target_y,
        ch.aim_dir,
        ch.force_dx,
        ch.force_dy,
        spread_mult,
    );

    let hits: usize;
    let total_damage: i32;

    if spell.kinetic {
        let (k_hits, k_dmg, mut force_xp) = execute_kinetic_impulse(
            state,
            reg,
            p_idx,
            spell,
            tier_def,
            ch.target_x as f32 + 0.5,
            ch.target_y as f32 + 0.5,
            ch.force_dx,
            ch.force_dy,
            &affected_tiles,
            spell_dmg,
            dmg_mult,
            spread_mult,
            false,
            now,
            events,
        );
        hits = k_hits;
        total_damage = k_dmg;
        if force_xp > 0 {
            if ch.tier >= 2 {
                force_xp += reg.magic.xp.xp_high_tier_cast_bonus;
            }
            if was_overchanneling && state.actors[p_idx].is_alive() {
                force_xp += reg.magic.xp.xp_overchannel_survive_bonus;
            }
            award_player_skill_xp(state, reg, spell_skill, force_xp, now, events);
        }
    } else {
        let mut h_count = 0usize;
        let mut hostile_hits = 0usize;
        let mut hostile_kills = 0usize;
        let mut t_dmg = 0i32;

        let actor_ids: Vec<u64> = state
            .actors
            .iter()
            .filter(|a| a.is_alive())
            .map(|a| a.id)
            .collect();

        for aid in actor_ids {
            let Some(t_idx) = state.actors.iter().position(|a| a.id == aid) else {
                continue;
            };
            if !state.actors[t_idx].is_alive() {
                continue;
            }
            let t_fp = state.actors[t_idx].footprint;
            if !affected_tiles.iter().any(|&(tx, ty)| t_fp.contains(tx, ty)) {
                continue;
            }
            let is_self = t_idx == p_idx;
            let is_hostile_before =
                !is_self && state.actors[t_idx].is_hostile_to(&state.actors[p_idx]);
            let was_friendly_npc =
                !is_self && state.actors[t_idx].disposition != Disposition::Hostile;

            state.actors[t_idx].hp = (state.actors[t_idx].hp - spell_dmg).max(0);
            h_count += 1;
            t_dmg += spell_dmg;
            if is_hostile_before {
                hostile_hits += 1;
                state.telemetry.damage_dealt += spell_dmg;
            }

            if tier_def.stagger_power > 0 && state.actors[t_idx].is_alive() {
                let def_poise = crate::combat::defender_poise(&state.actors[t_idx], reg);
                if tier_def.stagger_power >= def_poise {
                    let stag = now + 70;
                    state.actors[t_idx].telegraph = None;
                    state.actors[t_idx].stagger_until_tick =
                        state.actors[t_idx].stagger_until_tick.max(stag);
                    state.actors[t_idx].next_act_tick =
                        state.actors[t_idx].next_act_tick.max(stag);
                }
            }

            if was_friendly_npc && !state.actors[t_idx].is_player_ally {
                state.actors[t_idx].disposition = Disposition::Hostile;
                state.actors[t_idx].alert_state = AlertState::Alerted;
                if state.zone_id == ZoneId::Village && is_village_resident(&state.actors[t_idx]) {
                    trigger_village_crime_alarm(
                        state,
                        reg,
                        t_fp,
                        "assault",
                        now,
                        &format!("Your {} scorched {}!", spell.name, state.actors[t_idx].name),
                        true,
                        events,
                    );
                } else if state.zone_id == ZoneId::Dungeon {
                    state.world_flags.insert("bloodstained".to_string());
                }
            } else if state.actors[t_idx].is_player_ally {
                events.push(GameEvent::Info {
                    tick: now,
                    message: format!(
                        "Friendly fire! Your {} scorched {} for {spell_dmg} damage.",
                        spell.name, state.actors[t_idx].name
                    ),
                });
            }
            if !is_self {
                propagate_allied_combat_alert(state, t_idx, t_fp, true, now, events);
            }

            if !state.actors[t_idx].is_alive() {
                if is_hostile_before {
                    hostile_kills += 1;
                }
                let impulse = compute_impulse_dir(p_fp, t_fp);
                handle_actor_death(
                    state,
                    reg,
                    t_idx,
                    DeathInfo {
                        death_tick: now,
                        impact_tick: now,
                        impulse_dir: impulse,
                        impact_force: 10.0 + (ch.tier as f32) * 4.0,
                        hit_zone: HitZone::Torso,
                        attacker_id: Some(p_id),
                        weapon_name: Some(spell.name.clone()),
                    },
                    events,
                );
            }
        }

        // Ignite affected tiles with the spell's environmental hazard and immediately scorch closed doors.
        let mut hit_door_ids: BTreeSet<u32> = BTreeSet::new();
        let damages_doors = spell
            .hazard_id
            .as_deref()
            .and_then(|hid| reg.magic.hazard(hid))
            .is_some_and(|hdef| hdef.door_damage_per_pulse > 0);
        if damages_doors {
            for &(tx, ty) in &affected_tiles {
                for (cx, cy) in [
                    (tx, ty),
                    (tx + 1, ty),
                    (tx - 1, ty),
                    (tx, ty + 1),
                    (tx, ty - 1),
                ] {
                    if let Some(TileKind::LinkedDoor {
                        door_id,
                        open: false,
                    }) = state.grid.get(cx, cy)
                    {
                        hit_door_ids.insert(door_id);
                    }
                }
            }
        }
        for door_id in hit_door_ids {
            apply_fire_damage_to_door(state, reg, door_id, spell_dmg, true, now, events);
        }

        if let Some(hid) = spell.hazard_id.as_deref() {
            for &(tx, ty) in &affected_tiles {
                ignite_tile_hazard(
                    state,
                    reg,
                    tx,
                    ty,
                    hid,
                    tier_def.hazard_duration_ticks,
                    tier_def.hazard_intensity.max(1),
                    Some(p_id),
                    true,
                    now,
                    events,
                );
            }
        }

        // Anti-cheese XP: only granted when hitting living hostiles (empty-room casts give 0 XP).
        if hostile_hits > 0 {
            let xp_cfg = &reg.magic.xp;
            let mut xp = (hostile_hits as u32) * xp_cfg.xp_spell_hostile_hit
                + (hostile_kills as u32) * xp_cfg.xp_spell_hostile_kill_bonus;
            if ch.tier >= 2 {
                xp += xp_cfg.xp_high_tier_cast_bonus;
            }
            if was_overchanneling && state.actors[p_idx].is_alive() {
                xp += xp_cfg.xp_overchannel_survive_bonus;
            }
            award_player_skill_xp(state, reg, spell_skill, xp, now, events);
        }

        hits = h_count;
        total_damage = t_dmg;
    }

    events.push(GameEvent::SpellReleased {
        tick: now,
        actor_id: p_id,
        spell_id: spell.id.clone(),
        spell_name: spell.name.clone(),
        tier: ch.tier,
        target_x: ch.target_x,
        target_y: ch.target_y,
        affected_tiles,
        hits,
        total_damage,
    });

    if tier_def.noise_radius > 0 {
        let noise_fp = Footprint::new(ch.target_x, ch.target_y, 1, 1);
        emit_noise_with_volume(
            state,
            noise_fp,
            tier_def.noise_radius,
            tier_def.noise_volume,
            events,
        );
    }

    sync_hazard_grid_caches(state, reg);
    state.recompute_fov();
    delta_t
}

fn execute_cancel_spell(
    state: &mut GameState,
    reg: &ContentRegistry,
    p_idx: usize,
    events: &mut Vec<GameEvent>,
) -> u64 {
    let now = state.world_tick;
    let Some(ch) = state.actors[p_idx].channeling.take() else {
        events.push(GameEvent::Info {
            tick: now,
            message: "No open rift to cancel.".into(),
        });
        return 0;
    };
    let (spell_name, cancel_ticks) = reg
        .magic
        .spell(&ch.spell_id)
        .map(|s| (s.name.clone(), s.cancel_ticks))
        .unwrap_or_else(|| (ch.spell_id.clone(), 20));
    let delta_t = state.actors[p_idx].scale_ticks(cancel_ticks, 1.0, reg);
    record_actor_action(
        &mut state.actors[p_idx],
        ActorActionKind::Idle,
        now,
        delta_t,
        None,
        None,
    );
    events.push(GameEvent::SpellCanceled {
        tick: now,
        actor_id: state.actors[p_idx].id,
        spell_id: ch.spell_id,
        spell_name,
        tier: ch.tier,
    });
    sync_hazard_grid_caches(state, reg);
    delta_t
}

fn check_overchannel_interrupt_detonation(
    state: &mut GameState,
    reg: &ContentRegistry,
    actor_idx: usize,
    damage_taken: i32,
    now: u64,
    events: &mut Vec<GameEvent>,
) {
    if damage_taken <= 0 || !reg.magic.containment.interrupt_detonate_on_overchannel {
        return;
    }
    let Some(ch) = &state.actors[actor_idx].channeling else {
        return;
    };
    let safe_tier = state.actors[actor_idx].active_safe_containment_tier(reg);
    if ch.tier <= safe_tier {
        return;
    }
    let self_mult = reg.magic.containment.interrupt_detonation_self_mult;
    trigger_spell_detonation(state, reg, actor_idx, "interrupt", self_mult, now, events);
}

fn trigger_spell_detonation(
    state: &mut GameState,
    reg: &ContentRegistry,
    actor_idx: usize,
    reason: &str,
    self_mult: f32,
    now: u64,
    events: &mut Vec<GameEvent>,
) {
    let Some(ch) = state.actors[actor_idx].channeling.take() else {
        return;
    };
    let Some(spell) = reg.magic.spell(&ch.spell_id) else {
        sync_hazard_grid_caches(state, reg);
        return;
    };
    let Some(tier_def) = spell.tier_def(ch.tier) else {
        sync_hazard_grid_caches(state, reg);
        return;
    };

    let caster_id = state.actors[actor_idx].id;
    let caster_is_player = state.actors[actor_idx].is_player;
    let caster_fp = state.actors[actor_idx].footprint;
    let school = reg.magic.school(&spell.school_id);
    let spell_skill = school.map(|s| s.skill).unwrap_or(SkillKind::Arcane);
    let eff_skill = state.actors[actor_idx].effective_magic_skill(spell_skill, reg);
    let base_dmg = compute_spell_damage(tier_def, eff_skill);
    let self_dmg = ((base_dmg as f32) * self_mult).round().max(1.0) as i32;
    let affected_tiles = compute_detonation_tiles(&state.grid, caster_fp, tier_def);

    if school.is_some_and(|s| s.detonation_is_kinetic) || spell.kinetic {
        // Violent self-centered kinetic shockwave: damages and staggers caster, blasts everything outward!
        let shock_self_dmg = self_dmg.max(8 + (ch.tier as i32) * 5);
        state.actors[actor_idx].hp = (state.actors[actor_idx].hp - shock_self_dmg).max(0);
        let stag = now + 90;
        state.actors[actor_idx].stagger_until_tick =
            state.actors[actor_idx].stagger_until_tick.max(stag);
        state.actors[actor_idx].next_act_tick = state.actors[actor_idx].next_act_tick.max(stag);
        let (cx, cy) = caster_fp.center_f32();
        let (hits, _, _) = execute_kinetic_impulse(
            state,
            reg,
            actor_idx,
            spell,
            tier_def,
            cx,
            cy,
            0,
            0,
            &affected_tiles,
            base_dmg,
            1.0,
            1.0,
            true,
            now,
            events,
        );
        if !state.actors[actor_idx].is_alive() {
            handle_actor_death(
                state,
                reg,
                actor_idx,
                DeathInfo {
                    death_tick: now,
                    impact_tick: now,
                    impulse_dir: [0.0, 0.0],
                    impact_force: 16.0 + (ch.tier as f32) * 4.0,
                    hit_zone: HitZone::Torso,
                    attacker_id: Some(caster_id),
                    weapon_name: Some(format!("{} Shockwave", spell.name)),
                },
                events,
            );
        }
        events.push(GameEvent::SpellDetonated {
            tick: now,
            actor_id: caster_id,
            spell_id: spell.id.clone(),
            spell_name: spell.name.clone(),
            tier: ch.tier,
            reason: reason.to_string(),
            affected_tiles,
            self_damage: shock_self_dmg,
            hits,
        });
        events.push(GameEvent::Info {
            tick: now,
            message: format!(
                "KINETIC SHOCKWAVE ({reason})! {} T{} blasts outward from you for {} damage ({} nearby hit)!",
                spell.name, ch.tier, shock_self_dmg, hits
            ),
        });
        if tier_def.noise_radius > 0 {
            emit_noise_with_volume(
                state,
                caster_fp,
                tier_def.noise_radius + 4,
                tier_def.noise_volume + 15,
                events,
            );
        }
        sync_hazard_grid_caches(state, reg);
        state.recompute_fov();
        return;
    }

    let mut hits = 0usize;
    let actor_ids: Vec<u64> = state
        .actors
        .iter()
        .filter(|a| a.is_alive())
        .map(|a| a.id)
        .collect();

    for aid in actor_ids {
        let Some(t_idx) = state.actors.iter().position(|a| a.id == aid) else {
            continue;
        };
        if !state.actors[t_idx].is_alive() {
            continue;
        }
        let t_fp = state.actors[t_idx].footprint;
        if !affected_tiles.iter().any(|&(tx, ty)| t_fp.contains(tx, ty)) {
            continue;
        }
        let is_self = aid == caster_id;
        let dmg = if is_self { self_dmg } else { base_dmg };
        state.actors[t_idx].hp = (state.actors[t_idx].hp - dmg).max(0);
        if !is_self {
            hits += 1;
            if caster_is_player
                && state.actors[t_idx].disposition != Disposition::Hostile
                && !state.actors[t_idx].is_player_ally
            {
                state.actors[t_idx].disposition = Disposition::Hostile;
                state.actors[t_idx].alert_state = AlertState::Alerted;
                if state.zone_id == ZoneId::Village && is_village_resident(&state.actors[t_idx]) {
                    trigger_village_crime_alarm(
                        state,
                        reg,
                        t_fp,
                        "assault",
                        now,
                        &format!("Your ruptured {} scorched {}!", spell.name, state.actors[t_idx].name),
                        true,
                        events,
                    );
                }
            }
            if caster_is_player {
                propagate_allied_combat_alert(state, t_idx, t_fp, true, now, events);
            }
        }
        if !state.actors[t_idx].is_alive() {
            let impulse = if is_self {
                [0.0, 0.0]
            } else {
                compute_impulse_dir(caster_fp, t_fp)
            };
            handle_actor_death(
                state,
                reg,
                t_idx,
                DeathInfo {
                    death_tick: now,
                    impact_tick: now,
                    impulse_dir: impulse,
                    impact_force: 14.0 + (ch.tier as f32) * 4.0,
                    hit_zone: HitZone::Torso,
                    attacker_id: Some(caster_id),
                    weapon_name: Some(format!("{} Detonation", spell.name)),
                },
                events,
            );
        }
    }

    let mut det_door_ids: BTreeSet<u32> = BTreeSet::new();
    if spell
        .hazard_id
        .as_deref()
        .and_then(|hid| reg.magic.hazard(hid))
        .is_some_and(|hdef| hdef.door_damage_per_pulse > 0)
    {
        for &(tx, ty) in &affected_tiles {
            for (cx, cy) in [(tx, ty), (tx + 1, ty), (tx - 1, ty), (tx, ty + 1), (tx, ty - 1)] {
                if let Some(TileKind::LinkedDoor {
                    door_id,
                    open: false,
                }) = state.grid.get(cx, cy)
                {
                    det_door_ids.insert(door_id);
                }
            }
        }
    }
    for door_id in det_door_ids {
        apply_fire_damage_to_door(state, reg, door_id, base_dmg, caster_is_player, now, events);
    }

    if let Some(hid) = spell.hazard_id.as_deref() {
        for &(tx, ty) in &affected_tiles {
            ignite_tile_hazard(
                state,
                reg,
                tx,
                ty,
                hid,
                tier_def.hazard_duration_ticks,
                tier_def.hazard_intensity.max(1),
                Some(caster_id),
                caster_is_player,
                now,
                events,
            );
        }
    }

    events.push(GameEvent::SpellDetonated {
        tick: now,
        actor_id: caster_id,
        spell_id: spell.id.clone(),
        spell_name: spell.name.clone(),
        tier: ch.tier,
        reason: reason.to_string(),
        affected_tiles,
        self_damage: self_dmg,
        hits,
    });
    events.push(GameEvent::Info {
        tick: now,
        message: format!(
            "RIFT DETONATION ({reason})! {} T{} collapses on you for {} damage ({} nearby hit)!",
            spell.name, ch.tier, self_dmg, hits
        ),
    });

    if tier_def.noise_radius > 0 {
        emit_noise_with_volume(
            state,
            caster_fp,
            tier_def.noise_radius + 4,
            tier_def.noise_volume + 15,
            events,
        );
    }
    sync_hazard_grid_caches(state, reg);
}

/// Evaluates systemic environmental tile hazards (fire burn, spread, prop/door burning, smoke decay)
/// deterministically on the 100-tick cadence.
fn advance_tile_hazards(
    state: &mut GameState,
    reg: &ContentRegistry,
    target_tick: u64,
    events: &mut Vec<GameEvent>,
) {
    if state.tile_hazards.is_empty() {
        state.last_hazard_tick = target_tick;
        return;
    }

    let mut changed = false;
    while target_tick.saturating_sub(state.last_hazard_tick) >= 100 {
        state.last_hazard_tick += 100;
        let tick = state.last_hazard_tick;
        changed = true;

        // 1. Actor burn ticks (at most one burn pulse per actor per 100 ticks, using max overlapping hazard damage)
        let mut actor_burn: BTreeMap<u64, (i32, String, bool)> = BTreeMap::new();
        for a in &state.actors {
            if !a.is_alive() {
                continue;
            }
            let mut best_dmg = 0i32;
            let mut best_hid = String::new();
            let mut player_src = false;
            for (tx, ty) in a.footprint.tiles() {
                if let Some(list) = state.tile_hazards.get(&(tx, ty)) {
                    for hz in list {
                        if let Some(def) = reg.magic.hazard(&hz.hazard_id) {
                            if def.damage_per_pulse > 0 {
                                let dmg = def.damage_per_pulse
                                    + (hz.intensity.saturating_sub(1) as i32)
                                        * def.intensity_damage_bonus;
                                if dmg > best_dmg {
                                    best_dmg = dmg;
                                    best_hid = hz.hazard_id.clone();
                                    player_src = hz.is_player_sourced;
                                }
                            }
                        }
                    }
                }
            }
            if best_dmg > 0 {
                actor_burn.insert(a.id, (best_dmg, best_hid, player_src));
            }
        }

        for (aid, (dmg, hid, player_src)) in actor_burn {
            let Some(idx) = state.actors.iter().position(|a| a.id == aid) else {
                continue;
            };
            if !state.actors[idx].is_alive() {
                continue;
            }
            let is_player = state.actors[idx].is_player;
            let aname = state.actors[idx].name.clone();
            let is_hostile_to_player = !is_player
                && state
                    .player()
                    .is_some_and(|p| state.actors[idx].is_hostile_to(p));
            let was_friendly_npc = !is_player && state.actors[idx].disposition != Disposition::Hostile;

            state.actors[idx].hp = (state.actors[idx].hp - dmg).max(0);
            events.push(GameEvent::HazardBurnTick {
                tick,
                actor_id: aid,
                actor_name: aname.clone(),
                hazard_id: hid.clone(),
                damage: dmg,
            });

            if player_src && is_hostile_to_player {
                state.telemetry.damage_dealt += dmg;
                award_player_skill_xp(
                    state,
                    reg,
                    SkillKind::Arcane,
                    reg.magic.xp.xp_hazard_hostile_burn_tick,
                    tick,
                    events,
                );
            }
            if player_src && was_friendly_npc && !state.actors[idx].is_player_ally {
                let a_fp = state.actors[idx].footprint;
                state.actors[idx].disposition = Disposition::Hostile;
                state.actors[idx].alert_state = AlertState::Alerted;
                if state.zone_id == ZoneId::Village && is_village_resident(&state.actors[idx]) {
                    trigger_village_crime_alarm(
                        state,
                        reg,
                        a_fp,
                        "assault",
                        tick,
                        &format!("Your flames burned {aname}!"),
                        true,
                        events,
                    );
                }
            }
            if player_src && idx != 0 {
                let a_fp = state.actors[idx].footprint;
                propagate_allied_combat_alert(state, idx, a_fp, true, tick, events);
            }

            if !state.actors[idx].is_alive() {
                let fire_attacker = if player_src {
                    state.player().map(|p| p.id)
                } else {
                    None
                };
                handle_actor_death(
                    state,
                    reg,
                    idx,
                    DeathInfo {
                        death_tick: tick,
                        impact_tick: tick,
                        impulse_dir: [0.0, 0.0],
                        impact_force: 2.0,
                        hit_zone: HitZone::Torso,
                        attacker_id: fire_attacker,
                        weapon_name: Some("Fire".to_string()),
                    },
                    events,
                );
            }
        }

        // 2. Door & prop burning + spread + secondary smoke + decay
        let mut door_dmg: BTreeMap<u32, (i32, bool)> = BTreeMap::new();
        let mut prop_dmg: BTreeMap<u32, (i32, bool)> = BTreeMap::new();
        let mut to_spawn: Vec<(i32, i32, String, u64, u8, Option<u64>, bool)> = Vec::new();

        let coords: Vec<(i32, i32)> = state.tile_hazards.keys().copied().collect();
        for (x, y) in coords {
            let Some(list) = state.tile_hazards.remove(&(x, y)) else {
                continue;
            };
            let mut next_list: Vec<ActiveTileHazard> = Vec::new();
            for mut hz in list {
                let Some(def) = reg.magic.hazard(&hz.hazard_id) else {
                    continue;
                };

                // Damage closed wooden doors on or cardinally adjacent to burning tiles.
                if def.door_damage_per_pulse > 0 {
                    let check_coords = [(x, y), (x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)];
                    for (cx, cy) in check_coords {
                        if let Some(TileKind::LinkedDoor { door_id, open: false }) =
                            state.grid.get(cx, cy)
                        {
                            let entry = door_dmg.entry(door_id).or_insert((0, false));
                            entry.0 = entry.0.max(def.door_damage_per_pulse);
                            entry.1 |= hz.is_player_sourced;
                        }
                    }
                }

                // Damage flammable props sitting on this tile.
                if def.prop_damage_per_pulse > 0 {
                    for p in &state.props {
                        if p.x == x
                            && p.y == y
                            && reg.magic.flammability.prop_rule(&p.tile_model_id).is_some()
                        {
                            let entry = prop_dmg.entry(p.id).or_insert((0, false));
                            entry.0 = entry.0.max(def.prop_damage_per_pulse);
                            entry.1 |= hz.is_player_sourced;
                        }
                    }
                }

                // Deterministic spread onto adjacent flammable surfaces, wooden props, or closed doors.
                if def.spreads && hz.remaining_ticks >= 100 {
                    for (nx, ny) in [(x, y - 1), (x + 1, y), (x, y + 1), (x - 1, y)] {
                        let Some(ntk) = state.grid.get(nx, ny) else {
                            continue;
                        };
                        if matches!(ntk, TileKind::Wall | TileKind::Pillar) {
                            continue;
                        }
                        let surf_spread = reg
                            .magic
                            .flammability
                            .surface_rule(state.grid.get_surface(nx, ny))
                            .spread_eligible;
                        let prop_spread = state.props.iter().any(|p| {
                            p.x == nx
                                && p.y == ny
                                && reg
                                    .magic
                                    .flammability
                                    .prop_rule(&p.tile_model_id)
                                    .is_some_and(|r| r.spread_eligible)
                        });
                        let door_spread = matches!(ntk, TileKind::LinkedDoor { open: false, .. });
                        if surf_spread || prop_spread || door_spread {
                            let already_burning = state
                                .tile_hazards
                                .get(&(nx, ny))
                                .is_some_and(|v| v.iter().any(|h| h.hazard_id == hz.hazard_id));
                            if !already_burning {
                                let spread_dur = hz.remaining_ticks.saturating_sub(60).max(160);
                                let spread_int = hz.intensity.saturating_sub(1).max(1);
                                to_spawn.push((
                                    nx,
                                    ny,
                                    hz.hazard_id.clone(),
                                    spread_dur,
                                    spread_int,
                                    hz.source_actor_id,
                                    hz.is_player_sourced,
                                ));
                            }
                        }
                    }
                }

                // Emit secondary hazard (e.g., active fire generating smoke).
                if let Some(sec_id) = &def.emit_secondary_hazard {
                    if hz.remaining_ticks > 100 && def.emit_secondary_duration_ticks > 0 {
                        to_spawn.push((
                            x,
                            y,
                            sec_id.clone(),
                            def.emit_secondary_duration_ticks,
                            1,
                            hz.source_actor_id,
                            hz.is_player_sourced,
                        ));
                    }
                }

                hz.remaining_ticks = hz.remaining_ticks.saturating_sub(100);
                if hz.remaining_ticks > 0 {
                    next_list.push(hz);
                } else if let Some(dec_id) = &def.decay_into_hazard {
                    if def.decay_duration_ticks > 0 {
                        to_spawn.push((
                            x,
                            y,
                            dec_id.clone(),
                            def.decay_duration_ticks,
                            1,
                            hz.source_actor_id,
                            hz.is_player_sourced,
                        ));
                    }
                }
            }
            if !next_list.is_empty() {
                state.tile_hazards.insert((x, y), next_list);
            }
        }

        // Apply door burn damage
        for (door_id, (dmg, player_src)) in door_dmg {
            apply_fire_damage_to_door(state, reg, door_id, dmg, player_src, tick, events);
        }

        // Apply flammable prop burn damage
        let mut destroyed_props: Vec<(u32, i32, i32, String, bool)> = Vec::new();
        for (pid, (dmg, player_src)) in prop_dmg {
            let Some(prop) = state.props.iter().find(|p| p.id == pid) else {
                continue;
            };
            let Some(rule) = reg.magic.flammability.prop_rule(&prop.tile_model_id) else {
                continue;
            };
            let hp = state.prop_hp.entry(pid).or_insert(rule.hp);
            *hp = (*hp - dmg).max(0);
            let destroyed = *hp == 0;
            let (px, py, model) = (prop.x, prop.y, prop.tile_model_id.clone());
            events.push(GameEvent::PropBurned {
                tick,
                prop_id: pid,
                x: px,
                y: py,
                tile_model_id: model.clone(),
                destroyed,
            });
            if destroyed {
                destroyed_props.push((pid, px, py, model, player_src));
            }
        }
        for (pid, px, py, model, player_src) in destroyed_props {
            let is_tree = reg.village_gen.tree_models.iter().any(|tm| tm == &model);
            let was_building_prop = state
                .props
                .iter()
                .find(|p| p.id == pid)
                .is_some_and(|p| p.building_id.is_some())
                || state.grid.get_building_id(px, py).is_some();
            state.props.retain(|p| p.id != pid);
            state.prop_hp.remove(&pid);
            if matches!(state.grid.get(px, py), Some(TileKind::PropSolid)) {
                state.grid.set(px, py, TileKind::Floor);
            }
            state.decals.insert((px, py), DecalKind::Scorch);
            if player_src {
                let key = format!("prop_{pid}");
                if state.burned_obstacle_ids.insert(key) {
                    award_player_skill_xp(
                        state,
                        reg,
                        SkillKind::Arcane,
                        reg.magic.xp.xp_hazard_obstacle_destroyed,
                        tick,
                        events,
                    );
                }
                if state.zone_id == ZoneId::Village && (was_building_prop || !is_tree) {
                    trigger_village_fire_hostility(
                        state,
                        reg,
                        Footprint::new(px, py, 1, 1),
                        tick,
                        "Your fire destroyed village property!",
                        false,
                        events,
                    );
                }
            }
        }

        // Spawn spread / secondary / decay hazards
        for (sx, sy, hid, dur, inten, src, p_src) in to_spawn {
            ignite_tile_hazard(state, reg, sx, sy, &hid, dur, inten, src, p_src, tick, events);
        }
    }

    if changed {
        sync_hazard_grid_caches(state, reg);
    }
}

fn apply_fire_damage_to_door(
    state: &mut GameState,
    reg: &ContentRegistry,
    door_id: u32,
    dmg: i32,
    player_src: bool,
    tick: u64,
    events: &mut Vec<GameEvent>,
) {
    if dmg <= 0 {
        return;
    }
    let mut broke_door = false;
    let rem_hp;
    let mut had_owner = false;
    if let Some(ds) = state.doors.get_mut(&door_id) {
        if ds.broken {
            return;
        }
        ds.hp = (ds.hp - dmg).max(0);
        rem_hp = ds.hp;
        had_owner = ds.owner_id.is_some();
        if ds.hp == 0 {
            ds.broken = true;
            ds.locked = false;
            broke_door = true;
        }
    } else {
        let max_hp = 40;
        let hp = (max_hp - dmg).max(0);
        rem_hp = hp;
        broke_door = hp == 0;
        state.doors.insert(
            door_id,
            DoorState {
                door_id,
                locked: false,
                lock_dc: 0,
                key_tag: None,
                hp,
                max_hp,
                broken: broke_door,
                label: "Wooden Door".to_string(),
                owner_id: None,
            },
        );
    }
    if broke_door {
        let d_tiles = state.grid.door_tiles(door_id);
        for (dx, dy) in &d_tiles {
            state.grid.set(
                *dx,
                *dy,
                TileKind::LinkedDoor {
                    door_id,
                    open: true,
                },
            );
            state.decals.insert((*dx, *dy), DecalKind::Scorch);
        }
        state.telemetry.doors_smashed += 1;
        if player_src {
            let key = format!("door_{door_id}");
            if state.burned_obstacle_ids.insert(key) {
                award_player_skill_xp(
                    state,
                    reg,
                    SkillKind::Arcane,
                    reg.magic.xp.xp_hazard_obstacle_destroyed,
                    tick,
                    events,
                );
            }
            if state.zone_id == ZoneId::Village || had_owner {
                let d_fp = state
                    .grid
                    .door_tiles(door_id)
                    .first()
                    .map(|&(x, y)| Footprint::new(x, y, 1, 1))
                    .unwrap_or_else(|| Footprint::new(0, 0, 1, 1));
                trigger_village_fire_hostility(
                    state,
                    reg,
                    d_fp,
                    tick,
                    "You burned down a village door!",
                    false,
                    events,
                );
            }
        }
    }
    events.push(GameEvent::DoorDamaged {
        tick,
        door_id,
        damage: dmg,
        remaining_hp: rem_hp,
        broken: broke_door,
    });
}

#[allow(clippy::too_many_arguments)]
fn execute_kinetic_impulse(
    state: &mut GameState,
    reg: &ContentRegistry,
    caster_idx: usize,
    spell: &crate::magic::SpellDef,
    tier_def: &crate::magic::SpellTierDef,
    origin_cx: f32,
    origin_cy: f32,
    force_dx: i32,
    force_dy: i32,
    affected_tiles: &[(i32, i32)],
    spell_dmg: i32,
    dmg_mult: f32,
    spread_mult: f32,
    is_detonation: bool,
    now: u64,
    events: &mut Vec<GameEvent>,
) -> (usize, i32, u32) {
    let kinetic = &reg.magic.kinetic;
    let xp_cfg = &reg.magic.xp;
    let caster_id = state.actors[caster_idx].id;
    let caster_is_player = state.actors[caster_idx].is_player;
    let caster_fp = state.actors[caster_idx].footprint;
    let (caster_cx, caster_cy) = caster_fp.center_f32();
    let fallback_dir = (
        state.actors[caster_idx].facing.0 as f32,
        state.actors[caster_idx].facing.1 as f32,
    );

    let has_active_hostile = caster_is_player
        && state.actors.iter().any(|a| {
            a.is_alive()
                && !a.is_player
                && a.is_hostile_to(&state.actors[caster_idx])
                && (a.alert_state == AlertState::Alerted
                    || a.footprint
                        .tiles()
                        .into_iter()
                        .any(|(tx, ty)| state.grid.idx(tx, ty).is_some_and(|i| state.visible[i])))
        });

    let mut hits = 0usize;
    let mut total_damage = 0i32;
    let mut force_xp = 0u32;
    let mut affected_door_ids: BTreeSet<u32> = BTreeSet::new();
    let mut toggled_in_pass1: BTreeSet<u32> = BTreeSet::new();

    // =========================================================================
    // Pass 1: Closed doors in/adjacent to affected_tiles -> blast open or smash
    // =========================================================================
    let mut closed_doors: BTreeSet<u32> = BTreeSet::new();
    let mut open_doors: BTreeSet<u32> = BTreeSet::new();
    for &(tx, ty) in affected_tiles {
        for (cx, cy) in [
            (tx, ty),
            (tx + 1, ty),
            (tx - 1, ty),
            (tx, ty + 1),
            (tx, ty - 1),
        ] {
            if let Some(TileKind::LinkedDoor { door_id, open }) = state.grid.get(cx, cy) {
                if open {
                    open_doors.insert(door_id);
                } else {
                    closed_doors.insert(door_id);
                }
            }
        }
    }

    for door_id in closed_doors {
        let is_locked = state
            .doors
            .get(&door_id)
            .is_some_and(|d| d.locked && !d.broken);
        let is_broken = state.doors.get(&door_id).is_some_and(|d| d.broken);
        if is_broken {
            continue;
        }
        if !is_locked {
            // Blast unlocked closed door open!
            let d_tiles = state.grid.door_tiles(door_id);
            for (dx, dy) in &d_tiles {
                state.grid.set(
                    *dx,
                    *dy,
                    TileKind::LinkedDoor {
                        door_id,
                        open: true,
                    },
                );
            }
            events.push(GameEvent::DoorToggled {
                tick: now,
                door_id,
                open: true,
            });
            affected_door_ids.insert(door_id);
            toggled_in_pass1.insert(door_id);
            if let Some(&(dx, dy)) = d_tiles.first() {
                emit_noise_with_volume(state, Footprint::new(dx, dy, 1, 1), 10, 75, events);
            }
            if caster_is_player && has_active_hostile {
                let key = format!("force_door_{door_id}");
                if state.burned_obstacle_ids.insert(key) {
                    force_xp += xp_cfg.xp_force_door_forced;
                }
            }
        } else if tier_def.can_smash_locked_doors && tier_def.door_smash_damage > 0 {
            let dmg = ((tier_def.door_smash_damage as f32) * dmg_mult)
                .round()
                .max(1.0) as i32;
            let mut broke_door = false;
            let mut had_owner = false;
            let rem_hp;
            if let Some(ds) = state.doors.get_mut(&door_id) {
                ds.hp = (ds.hp - dmg).max(0);
                rem_hp = ds.hp;
                had_owner = ds.owner_id.is_some();
                if ds.hp == 0 {
                    ds.broken = true;
                    ds.locked = false;
                    broke_door = true;
                }
            } else {
                rem_hp = 0;
            }
            affected_door_ids.insert(door_id);
            toggled_in_pass1.insert(door_id);
            let d_tiles = state.grid.door_tiles(door_id);
            if broke_door {
                for (dx, dy) in &d_tiles {
                    state.grid.set(
                        *dx,
                        *dy,
                        TileKind::LinkedDoor {
                            door_id,
                            open: true,
                        },
                    );
                }
                state.telemetry.doors_smashed += 1;
                if caster_is_player {
                    let key = format!("force_door_{door_id}");
                    if state.burned_obstacle_ids.insert(key) {
                        force_xp += xp_cfg.xp_force_door_forced;
                    }
                    if state.zone_id == ZoneId::Village || had_owner {
                        let d_fp = d_tiles
                            .first()
                            .map(|&(x, y)| Footprint::new(x, y, 1, 1))
                            .unwrap_or_else(|| Footprint::new(0, 0, 1, 1));
                        trigger_village_fire_hostility(
                            state,
                            reg,
                            d_fp,
                            now,
                            "You smashed through a village door with Force Magic!",
                            false,
                            events,
                        );
                    }
                }
            }
            if let Some(&(dx, dy)) = d_tiles.first() {
                emit_noise_with_volume(state, Footprint::new(dx, dy, 1, 1), 16, 105, events);
            }
            events.push(GameEvent::DoorDamaged {
                tick: now,
                door_id,
                damage: dmg,
                remaining_hp: rem_hp,
                broken: broke_door,
            });
        }
    }

    // =========================================================================
    // Pass 2: Deterministic Actor Knockback, Wall Slams, Actor Collisions & Hazards
    // =========================================================================
    let mut candidate_actors: Vec<(u64, f32, f32, f32)> = Vec::new();
    for a in &state.actors {
        if !a.is_alive() || a.id == caster_id {
            continue;
        }
        if !affected_tiles
            .iter()
            .any(|&(tx, ty)| a.footprint.contains(tx, ty))
        {
            continue;
        }
        let (acx, acy) = a.footprint.center_f32();
        let fb = if (acx - caster_cx).abs() + (acy - caster_cy).abs() > 0.01 {
            (acx - caster_cx, acy - caster_cy)
        } else {
            fallback_dir
        };
        let (vx, vy) =
            kinetic_push_vector(acx, acy, origin_cx, origin_cy, force_dx, force_dy, fb);
        let mag = (vx * vx + vy * vy).sqrt().max(1.0);
        let proj = (acx - origin_cx) * (vx / mag) + (acy - origin_cy) * (vy / mag);
        candidate_actors.push((a.id, vx, vy, proj));
    }
    // Downstream-first ordering so chains resolve cleanly without false self-collisions
    candidate_actors.sort_by(|a, b| {
        b.3.total_cmp(&a.3)
            .then_with(|| a.0.cmp(&b.0))
    });

    let wall_slam_dmg = (((kinetic.wall_slam_base_damage
        + (tier_def.tier.saturating_sub(1) as i32) * kinetic.wall_slam_per_tier_damage)
        as f32)
        * dmg_mult)
        .round()
        .max(1.0) as i32;
    let coll_dmg = (((kinetic.actor_collision_damage
        + (tier_def.tier.saturating_sub(1) as i32) * kinetic.actor_collision_per_tier_damage)
        as f32)
        * dmg_mult)
        .round()
        .max(1.0) as i32;

    for (aid, vx, vy, _) in candidate_actors {
        let Some(t_idx) = state.actors.iter().position(|a| a.id == aid) else {
            continue;
        };
        if !state.actors[t_idx].is_alive() {
            continue;
        }
        let orig_fp = state.actors[t_idx].footprint;
        let is_hostile = caster_is_player
            && state
                .player()
                .is_some_and(|p| state.actors[t_idx].is_hostile_to(p));
        let was_friendly_npc =
            caster_is_player && state.actors[t_idx].disposition != Disposition::Hostile;

        // Direct concussive impact damage
        let mut actor_dmg = 0i32;
        if spell_dmg > 0 {
            state.actors[t_idx].hp = (state.actors[t_idx].hp - spell_dmg).max(0);
            actor_dmg += spell_dmg;
            total_damage += spell_dmg;
            if is_hostile {
                state.telemetry.damage_dealt += spell_dmg;
            }
        }
        hits += 1;

        let target_fp = state.actors[t_idx].footprint;
        if was_friendly_npc && !state.actors[t_idx].is_player_ally {
            state.actors[t_idx].disposition = Disposition::Hostile;
            state.actors[t_idx].alert_state = AlertState::Alerted;
            if state.zone_id == ZoneId::Village && is_village_resident(&state.actors[t_idx]) {
                trigger_village_crime_alarm(
                    state,
                    reg,
                    target_fp,
                    "assault",
                    now,
                    &format!("Your {} slammed {}!", spell.name, state.actors[t_idx].name),
                    true,
                    events,
                );
            } else if state.zone_id == ZoneId::Dungeon {
                state.world_flags.insert("bloodstained".to_string());
            }
        }
        propagate_allied_combat_alert(state, t_idx, target_fp, true, now, events);

        let armour_weight_g = state.actors[t_idx].equipment.equipped_armour_weight_g(reg);
        let push_tiles = compute_effective_push_tiles(
            tier_def.push_tiles,
            dmg_mult,
            orig_fp,
            armour_weight_g,
            kinetic,
        );
        let steps = kinetic_step_sequence(vx, vy, push_tiles);
        let mut cur_fp = orig_fp;
        let mut wall_slam = false;
        let mut applied_wall_dmg = 0i32;
        let mut collided_with: Option<u64> = None;
        let mut applied_coll_dmg = 0i32;
        let mut interrupted = false;
        let mut shoved_into_hazard = false;
        let mut best_hazard_burn: Option<(i32, String)> = None;

        for (sdx, sdy) in steps {
            let cand = cur_fp.shifted(sdx, sdy);
            // Check actor collision first
            let blocker_id = state.actors.iter().find_map(|other| {
                if other.is_alive() && other.id != aid && other.footprint.overlaps(cand) {
                    Some(other.id)
                } else {
                    None
                }
            });
            if let Some(other_id) = blocker_id {
                collided_with = Some(other_id);
                applied_coll_dmg = coll_dmg;
                break;
            }
            if !state.grid.can_place_footprint(cand) {
                wall_slam = true;
                applied_wall_dmg = wall_slam_dmg;
                break;
            }
            cur_fp = cand;
            // Check if sliding onto a damaging tile hazard
            for (hx, hy) in cur_fp.tiles() {
                if let Some(hlist) = state.tile_hazards.get(&(hx, hy)) {
                    for hz in hlist {
                        if let Some(hdef) = reg.magic.hazard(&hz.hazard_id) {
                            if hdef.damage_per_pulse > 0 {
                                let bdmg = hdef.damage_per_pulse
                                    + (hz.intensity.saturating_sub(1) as i32)
                                        * hdef.intensity_damage_bonus;
                                if best_hazard_burn.as_ref().is_none_or(|b| bdmg > b.0) {
                                    best_hazard_burn = Some((bdmg, hz.hazard_id.clone()));
                                }
                            }
                        }
                    }
                }
            }
        }

        if cur_fp != orig_fp {
            state.actors[t_idx].footprint = cur_fp;
            events.push(GameEvent::Moved {
                tick: now,
                actor_id: aid,
                from_x: orig_fp.x,
                from_y: orig_fp.y,
                x: cur_fp.x,
                y: cur_fp.y,
                duration_ticks: 24,
                nudged: false,
            });
        }

        if wall_slam && state.actors[t_idx].is_alive() {
            state.actors[t_idx].hp = (state.actors[t_idx].hp - applied_wall_dmg).max(0);
            actor_dmg += applied_wall_dmg;
            total_damage += applied_wall_dmg;
            if is_hostile {
                state.telemetry.damage_dealt += applied_wall_dmg;
                force_xp += xp_cfg.xp_force_slam_bonus;
            }
            if state.actors[t_idx].telegraph.is_some() || state.actors[t_idx].channeling.is_some() {
                interrupted = true;
            }
            let stag = now + kinetic.wall_slam_stagger_ticks;
            state.actors[t_idx].telegraph = None;
            state.actors[t_idx].stagger_until_tick =
                state.actors[t_idx].stagger_until_tick.max(stag);
            state.actors[t_idx].next_act_tick = state.actors[t_idx].next_act_tick.max(stag);
        }

        if let Some(other_id) = collided_with {
            if state.actors[t_idx].is_alive() {
                state.actors[t_idx].hp = (state.actors[t_idx].hp - applied_coll_dmg).max(0);
                actor_dmg += applied_coll_dmg;
                total_damage += applied_coll_dmg;
                if is_hostile {
                    state.telemetry.damage_dealt += applied_coll_dmg;
                    force_xp += xp_cfg.xp_force_slam_bonus;
                }
                if state.actors[t_idx].telegraph.is_some()
                    || state.actors[t_idx].channeling.is_some()
                {
                    interrupted = true;
                }
                let stag = now + kinetic.actor_collision_stagger_ticks;
                state.actors[t_idx].telegraph = None;
                state.actors[t_idx].stagger_until_tick =
                    state.actors[t_idx].stagger_until_tick.max(stag);
                state.actors[t_idx].next_act_tick = state.actors[t_idx].next_act_tick.max(stag);
            }
            if let Some(o_idx) = state.actors.iter().position(|a| a.id == other_id) {
                if state.actors[o_idx].is_alive() {
                    let other_hostile = caster_is_player
                        && !state.actors[o_idx].is_player
                        && state
                            .player()
                            .is_some_and(|p| state.actors[o_idx].is_hostile_to(p));
                    let other_friendly = caster_is_player
                        && !state.actors[o_idx].is_player
                        && state.actors[o_idx].disposition != Disposition::Hostile;
                    state.actors[o_idx].hp = (state.actors[o_idx].hp - applied_coll_dmg).max(0);
                    total_damage += applied_coll_dmg;
                    if other_hostile {
                        state.telemetry.damage_dealt += applied_coll_dmg;
                        force_xp += xp_cfg.xp_force_slam_bonus;
                    }
                    let stag = now + kinetic.actor_collision_stagger_ticks;
                    state.actors[o_idx].telegraph = None;
                    state.actors[o_idx].stagger_until_tick =
                        state.actors[o_idx].stagger_until_tick.max(stag);
                    state.actors[o_idx].next_act_tick = state.actors[o_idx].next_act_tick.max(stag);
                    if other_friendly && !state.actors[o_idx].is_player_ally {
                        state.actors[o_idx].disposition = Disposition::Hostile;
                        state.actors[o_idx].alert_state = AlertState::Alerted;
                        if state.zone_id == ZoneId::Village && is_village_resident(&state.actors[o_idx]) {
                            let o_fp = state.actors[o_idx].footprint;
                            trigger_village_crime_alarm(
                                state,
                                reg,
                                o_fp,
                                "assault",
                                now,
                                &format!("Your {} knocked someone into {}!", spell.name, state.actors[o_idx].name),
                                true,
                                events,
                            );
                        }
                    }
                    check_overchannel_interrupt_detonation(
                        state,
                        reg,
                        o_idx,
                        applied_coll_dmg,
                        now,
                        events,
                    );
                    if !state.actors[o_idx].is_alive() {
                        let mag = (vx * vx + vy * vy).sqrt().max(1.0);
                        handle_actor_death(
                            state,
                            reg,
                            o_idx,
                            DeathInfo {
                                death_tick: now,
                                impact_tick: now,
                                impulse_dir: [vx / mag, vy / mag],
                                impact_force: 12.0 + (tier_def.tier as f32) * 3.0,
                                hit_zone: HitZone::Torso,
                                attacker_id: Some(caster_id),
                                weapon_name: Some(spell.name.clone()),
                            },
                            events,
                        );
                    }
                }
            }
        }

        // Immediate hazard burn consequence when shoved onto burning tiles
        if let Some((bdmg, bhid)) = best_hazard_burn {
            shoved_into_hazard = true;
            if state.actors[t_idx].is_alive() {
                state.actors[t_idx].hp = (state.actors[t_idx].hp - bdmg).max(0);
                actor_dmg += bdmg;
                total_damage += bdmg;
                if is_hostile {
                    state.telemetry.damage_dealt += bdmg;
                    force_xp += xp_cfg.xp_force_hazard_shove_bonus;
                }
                let aname = state.actors[t_idx].name.clone();
                events.push(GameEvent::HazardBurnTick {
                    tick: now,
                    actor_id: aid,
                    actor_name: aname,
                    hazard_id: bhid,
                    damage: bdmg,
                });
            }
        }

        // High-tier kinetic stagger even without wall slam
        if !wall_slam
            && collided_with.is_none()
            && tier_def.stagger_power > 0
            && state.actors[t_idx].is_alive()
        {
            let def_poise = crate::combat::defender_poise(&state.actors[t_idx], reg);
            if tier_def.stagger_power >= def_poise {
                if state.actors[t_idx].telegraph.is_some()
                    || state.actors[t_idx].channeling.is_some()
                {
                    interrupted = true;
                }
                let stag = now + 65;
                state.actors[t_idx].telegraph = None;
                state.actors[t_idx].stagger_until_tick =
                    state.actors[t_idx].stagger_until_tick.max(stag);
                state.actors[t_idx].next_act_tick = state.actors[t_idx].next_act_tick.max(stag);
            }
        }

        events.push(GameEvent::ForceActorPushed {
            tick: now,
            actor_id: aid,
            from_x: orig_fp.x,
            from_y: orig_fp.y,
            to_x: cur_fp.x,
            to_y: cur_fp.y,
            wall_slam,
            wall_slam_damage: applied_wall_dmg,
            collided_with_actor_id: collided_with,
            collision_damage: applied_coll_dmg,
            shoved_into_hazard,
            interrupted,
        });

        if is_hostile && (cur_fp != orig_fp || wall_slam || collided_with.is_some()) {
            force_xp += xp_cfg.xp_force_hostile_push;
        }

        if actor_dmg > 0 {
            check_overchannel_interrupt_detonation(state, reg, t_idx, actor_dmg, now, events);
        }

        if !state.actors[t_idx].is_alive() {
            if is_hostile {
                force_xp += xp_cfg.xp_spell_hostile_kill_bonus;
            }
            let mag = (vx * vx + vy * vy).sqrt().max(1.0);
            handle_actor_death(
                state,
                reg,
                t_idx,
                DeathInfo {
                    death_tick: now,
                    impact_tick: now,
                    impulse_dir: [vx / mag, vy / mag],
                    impact_force: 14.0 + (tier_def.tier as f32) * 4.5,
                    hit_zone: HitZone::Torso,
                    attacker_id: Some(caster_id),
                    weapon_name: Some(spell.name.clone()),
                },
                events,
            );
        }
    }

    // =========================================================================
    // Pass 3: Slam open doors shut (with crush prevention)
    // =========================================================================
    for door_id in open_doors {
        if toggled_in_pass1.contains(&door_id) {
            continue;
        }
        if state.doors.get(&door_id).is_some_and(|d| d.broken) {
            continue;
        }
        let d_tiles = state.grid.door_tiles(door_id);
        let occupied = state.actors.iter().any(|a| {
            a.is_alive() && d_tiles.iter().any(|&(dx, dy)| a.footprint.contains(dx, dy))
        });
        if occupied {
            continue;
        }
        for (dx, dy) in &d_tiles {
            state.grid.set(
                *dx,
                *dy,
                TileKind::LinkedDoor {
                    door_id,
                    open: false,
                },
            );
        }
        events.push(GameEvent::DoorToggled {
            tick: now,
            door_id,
            open: false,
        });
        affected_door_ids.insert(door_id);
        if let Some(&(dx, dy)) = d_tiles.first() {
            emit_noise_with_volume(state, Footprint::new(dx, dy, 1, 1), 10, 75, events);
        }
        if caster_is_player && has_active_hostile {
            let key = format!("force_door_{door_id}");
            if state.burned_obstacle_ids.insert(key) {
                force_xp += xp_cfg.xp_force_door_forced;
            }
        }
    }

    // =========================================================================
    // Pass 4: Displace Smoke Clouds along the force vector
    // =========================================================================
    let smoke_push = ((tier_def.smoke_push_tiles as f32) * spread_mult)
        .round()
        .max(1.0) as u32;
    let mut smoke_moves: Vec<((i32, i32), ActiveTileHazard)> = Vec::new();
    let mut displaced_smoke_tiles: BTreeSet<(i32, i32)> = BTreeSet::new();
    for &(tx, ty) in affected_tiles {
        if let Some(list) = state.tile_hazards.get_mut(&(tx, ty)) {
            let mut keep = Vec::new();
            for hz in list.drain(..) {
                let is_smoke = reg
                    .magic
                    .hazard(&hz.hazard_id)
                    .is_some_and(|d| d.blocks_sight);
                if is_smoke {
                    let (vx, vy) = kinetic_push_vector(
                        tx as f32 + 0.5,
                        ty as f32 + 0.5,
                        origin_cx,
                        origin_cy,
                        force_dx,
                        force_dy,
                        fallback_dir,
                    );
                    let dest =
                        compute_smoke_displacement(&state.grid, tx, ty, vx, vy, smoke_push);
                    displaced_smoke_tiles.insert(dest);
                    smoke_moves.push((dest, hz));
                } else {
                    keep.push(hz);
                }
            }
            *list = keep;
        }
    }
    state.tile_hazards.retain(|_, v| !v.is_empty());
    for ((nx, ny), hz) in smoke_moves {
        ignite_tile_hazard(
            state,
            reg,
            nx,
            ny,
            &hz.hazard_id,
            hz.remaining_ticks.max(120),
            hz.intensity.max(1),
            hz.source_actor_id,
            hz.is_player_sourced || caster_is_player,
            now,
            events,
        );
    }
    if caster_is_player && !displaced_smoke_tiles.is_empty() {
        let mut smoke_covered_hostiles = 0u32;
        for a in &state.actors {
            if !a.is_alive() || a.is_player {
                continue;
            }
            if state.player().is_some_and(|p| a.is_hostile_to(p))
                && displaced_smoke_tiles
                    .iter()
                    .any(|&(sx, sy)| a.footprint.contains(sx, sy))
            {
                smoke_covered_hostiles += 1;
            }
        }
        force_xp += smoke_covered_hostiles * xp_cfg.xp_force_smoke_cover_hostile;
    }

    // =========================================================================
    // Pass 5: Braziers & Active Fire -> Propel Deterministic Flame Wave
    // =========================================================================
    let mut fire_sources: BTreeSet<(i32, i32)> = BTreeSet::new();
    for &(tx, ty) in affected_tiles {
        if state
            .props
            .iter()
            .any(|p| p.x == tx && p.y == ty && !p.extinguished && p.effective_light_radius() > 0.0)
        {
            fire_sources.insert((tx, ty));
        }
        if state.tile_hazards.get(&(tx, ty)).is_some_and(|list| {
            list.iter().any(|hz| {
                reg.magic
                    .hazard(&hz.hazard_id)
                    .is_some_and(|d| d.damage_per_pulse > 0)
            })
        }) {
            fire_sources.insert((tx, ty));
        }
    }
    let sources_vec: Vec<(i32, i32)> = fire_sources.into_iter().collect();
    let sweep_range = ((tier_def.flame_sweep_range as f32) * spread_mult)
        .round()
        .max(2.0) as u32;
    let exclude_fp = if is_detonation { None } else { Some(caster_fp) };
    let (swept_flame_tiles, flame_hit_doors) = compute_flame_sweep_tiles(
        &state.grid,
        &sources_vec,
        origin_cx,
        origin_cy,
        force_dx,
        force_dy,
        fallback_dir,
        sweep_range,
        tier_def.flame_sweep_width,
        exclude_fp,
    );

    if !swept_flame_tiles.is_empty() {
        let flame_dur = kinetic.brazier_flame_duration_ticks
            + (tier_def.tier.saturating_sub(1) as u64) * kinetic.brazier_flame_duration_per_tier_ticks;
        let flame_int = tier_def.tier.clamp(1, 3);
        let flame_dmg = (((kinetic.brazier_flame_damage
            + (tier_def.tier.saturating_sub(1) as i32) * kinetic.brazier_flame_damage_per_tier)
            as f32)
            * dmg_mult)
            .round()
            .max(1.0) as i32;

        for &(fx, fy) in &swept_flame_tiles {
            ignite_tile_hazard(
                state,
                reg,
                fx,
                fy,
                &kinetic.swept_fire_hazard_id,
                flame_dur,
                flame_int,
                Some(caster_id),
                caster_is_player,
                now,
                events,
            );
        }
        for did in flame_hit_doors {
            apply_fire_damage_to_door(state, reg, did, flame_dmg, caster_is_player, now, events);
        }

        let living_ids: Vec<u64> = state
            .actors
            .iter()
            .filter(|a| a.is_alive() && a.id != caster_id)
            .map(|a| a.id)
            .collect();
        for aid in living_ids {
            let Some(t_idx) = state.actors.iter().position(|a| a.id == aid) else {
                continue;
            };
            if !state.actors[t_idx].is_alive() {
                continue;
            }
            let t_fp = state.actors[t_idx].footprint;
            if !swept_flame_tiles
                .iter()
                .any(|&(fx, fy)| t_fp.contains(fx, fy))
            {
                continue;
            }
            let is_hostile = caster_is_player
                && state
                    .player()
                    .is_some_and(|p| state.actors[t_idx].is_hostile_to(p));
            let was_friendly_npc =
                caster_is_player && state.actors[t_idx].disposition != Disposition::Hostile;
            state.actors[t_idx].hp = (state.actors[t_idx].hp - flame_dmg).max(0);
            total_damage += flame_dmg;
            if is_hostile {
                state.telemetry.damage_dealt += flame_dmg;
                force_xp += xp_cfg.xp_force_flame_wave_hit;
            }
            let aname = state.actors[t_idx].name.clone();
            events.push(GameEvent::HazardBurnTick {
                tick: now,
                actor_id: aid,
                actor_name: aname.clone(),
                hazard_id: kinetic.swept_fire_hazard_id.clone(),
                damage: flame_dmg,
            });
            if was_friendly_npc && !state.actors[t_idx].is_player_ally {
                state.actors[t_idx].disposition = Disposition::Hostile;
                state.actors[t_idx].alert_state = AlertState::Alerted;
                if state.zone_id == ZoneId::Village && is_village_resident(&state.actors[t_idx]) {
                    let a_fp = state.actors[t_idx].footprint;
                    trigger_village_crime_alarm(
                        state,
                        reg,
                        a_fp,
                        "assault",
                        now,
                        &format!("Your swept flames scorched {aname}!"),
                        true,
                        events,
                    );
                }
            }
            check_overchannel_interrupt_detonation(state, reg, t_idx, flame_dmg, now, events);
            if !state.actors[t_idx].is_alive() {
                if is_hostile {
                    force_xp += xp_cfg.xp_spell_hostile_kill_bonus;
                }
                handle_actor_death(
                    state,
                    reg,
                    t_idx,
                    DeathInfo {
                        death_tick: now,
                        impact_tick: now,
                        impulse_dir: compute_impulse_dir(caster_fp, t_fp),
                        impact_force: 10.0,
                        hit_zone: HitZone::Torso,
                        attacker_id: Some(caster_id),
                        weapon_name: Some("Flame Wave".to_string()),
                    },
                    events,
                );
            }
        }
    }

    events.push(GameEvent::ForceWorldEffect {
        tick: now,
        swept_flame_tiles,
        displaced_smoke_tiles: displaced_smoke_tiles.into_iter().collect(),
        affected_door_ids: affected_door_ids.into_iter().collect(),
    });

    (hits, total_damage, force_xp)
}
