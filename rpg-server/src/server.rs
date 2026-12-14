use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

use rpg_core::actor::ActorActionKind;
use rpg_core::equipment::{AccessorySlot, Equipment};
use rpg_core::items::{
    AccessoryTotals, ArmourClass, EquipSocket, HitZone, ItemInstance, ItemKind, StanceDef,
};
use rpg_core::model_schema::DungeonPropPlacement;
use rpg_core::{
    state_hash, step_action, ContentRegistry, GameEvent, GameState, InitiativeEntry, PaperdollSlot,
    PlayerAction,
};
use serde::{Deserialize, Serialize};

use crate::models;

const CLIENT_HTML: &str = include_str!("client.html");
const MODEL_LAB_HTML: &str = include_str!("model_lab.html");
const SPRITE_BAKER_JS: &str = include_str!("sprite_baker.js");

struct ServerState {
    data_dir: PathBuf,
    registry: ContentRegistry,
    game: GameState,
}

#[derive(Deserialize)]
struct ResetRequest {
    seed: Option<u64>,
}

#[derive(Serialize)]
struct ActionResponse {
    prev_world_tick: u64,
    state: GameView,
    events: Vec<GameEvent>,
}

#[derive(Serialize)]
struct ItemView {
    instance_id: u64,
    def_id: String,
    name: String,
    description: String,
    kind: String,
    material_id: String,
    material_name: String,
    color_hex: String,
    color_rgb: [u8; 3],
    trim_rgb: [u8; 3],
    metalness: f32,
    roughness: f32,
    silhouette: String,
    icon_model_id: String,
    grid_w: u8,
    grid_h: u8,
    allowed_slots: Vec<PaperdollSlot>,
    durability: i32,
    max_durability: i32,
    weight_g: u32,
    equip_ticks: u32,
    zone: Option<HitZone>,
    armour_class: Option<ArmourClass>,
    blunt_transmission: Option<f32>,
    slot_kind: Option<String>,
    mods: Option<AccessoryTotals>,
    hand_slot: Option<String>,
    reach_tiles: Option<u32>,
    slash_dmg: Option<i32>,
    pierce_dmg: Option<i32>,
    blunt_dmg: Option<i32>,
    is_ranged: Option<bool>,
    heal_hp: Option<i32>,
    restore_stamina: Option<i32>,
    stops_bleeding: Option<bool>,
    use_ticks: Option<u32>,
    slash_res: Option<f32>,
    pierce_res: Option<f32>,
    blunt_res: Option<f32>,
    coverage: Option<u32>,
}

#[derive(Serialize)]
struct ZoneView {
    zone: HitZone,
    item_name: Option<String>,
    armour_class: Option<ArmourClass>,
    slash_res: f32,
    pierce_res: f32,
    blunt_res: f32,
    coverage: f32,
    blunt_transmission: f32,
}

#[derive(Serialize)]
struct EquipmentView {
    main_hand: Option<ItemView>,
    off_hand: Option<ItemView>,
    armour_pieces: Vec<ItemView>,
    cloak: Option<ItemView>,
    neck: Option<ItemView>,
    belt: Option<ItemView>,
    ring_left: Option<ItemView>,
    ring_right: Option<ItemView>,
    focus: Option<ItemView>,
    zone_summaries: Vec<ZoneView>,
    accessory_totals: AccessoryTotals,
    speed_penalty: i32,
    total_weight_g: u32,
    encumbrance: String,
    noise: i32,
    arcane_interference: f32,
}

#[derive(Serialize)]
pub(crate) struct EquippedVisualPiece {
    zone: Option<HitZone>,
    armour_class: ArmourClass,
    silhouette: String,
    color_rgb: [u8; 3],
    trim_rgb: [u8; 3],
    metalness: f32,
    roughness: f32,
}

#[derive(Serialize)]
pub(crate) struct WeaponVisual {
    hand_slot: String,
    attack_style: String,
    silhouette: String,
    icon_model_id: String,
    color_rgb: [u8; 3],
    trim_rgb: [u8; 3],
    metalness: f32,
    roughness: f32,
    visual_length: f32,
}

#[derive(Serialize)]
struct ActorView {
    id: u64,
    name: String,
    role: String,
    faction: String,
    color_hex: String,
    is_player: bool,
    alive: bool,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    facing: (i32, i32),
    hp: i32,
    max_hp: i32,
    stamina: i32,
    max_stamina: i32,
    stance_id: String,
    stance_name: String,
    stance_pose: String,
    anim_state: String,
    light_level: f32,
    light_radius: f32,
    model_id: String,
    model_scale: f32,
    palette_overrides: BTreeMap<String, [u8; 3]>,
    visual_armour: Vec<EquippedVisualPiece>,
    visual_cloak: Option<EquippedVisualPiece>,
    visual_main_hand: Option<WeaponVisual>,
    visual_off_hand: Option<WeaponVisual>,
    stagger_turns: u32,
    bleed_turns: u32,
    weapon_reach: u32,
    weapon_is_ranged: bool,
    weapon_silhouette: Option<String>,
    attack_style: Option<String>,
    action_start_tick: u64,
    action_end_tick: u64,
    action_kind: ActorActionKind,
    action_from: Option<(i32, i32)>,
    action_target: Option<(f32, f32)>,
    base_speed: u32,
    effective_speed: u32,
    armour_speed_penalty: i32,
    move_cost_ticks: u64,
    attack_cost_ticks: u64,
    wait_cost_ticks: u64,
    next_act_tick: u64,
    ticks_until_act: u64,
    telegraph_tiles: Vec<(i32, i32)>,
    telegraph_name: Option<String>,
    telegraph_ticks_until: Option<u64>,
    equipment: EquipmentView,
    inventory: Vec<ItemView>,
    inventory_grid: InventoryGridView,
    paperdoll_profile: PaperdollProfileView,
}

#[derive(Serialize)]
struct GridPlacementView {
    x: u8,
    y: u8,
    w: u8,
    h: u8,
    item: ItemView,
}

#[derive(Serialize)]
struct InventoryGridView {
    width: u8,
    height: u8,
    placements: Vec<GridPlacementView>,
}

#[derive(Serialize)]
struct PaperdollProfileView {
    model_id: String,
    available_zones: Vec<HitZone>,
    available_sockets: Vec<EquipSocket>,
}

#[derive(Serialize)]
struct GroundItemView {
    x: i32,
    y: i32,
    item: ItemView,
}

#[derive(Serialize)]
struct StanceView {
    id: String,
    hotkey: u8,
    name: String,
    description: String,
    time_multiplier: f32,
    sweep_arc: bool,
}

#[derive(Serialize)]
struct DecalView {
    x: i32,
    y: i32,
    kind: String,
}

#[derive(Serialize)]
struct GameView {
    seed: u64,
    turn: u64,
    world_tick: u64,
    world_time_secs: String,
    last_action_ticks: u64,
    state_hash: String,
    player_alive: bool,
    width: u32,
    height: u32,
    tiles: Vec<serde_json::Value>,
    visible: Vec<bool>,
    explored: Vec<bool>,
    actors: Vec<ActorView>,
    ground_items: Vec<GroundItemView>,
    decals: Vec<DecalView>,
    props: Vec<DungeonPropPlacement>,
    stances: Vec<StanceView>,
    initiative_queue: Vec<InitiativeEntry>,
    region_name: String,
    can_rest: bool,
}

fn item_to_view(inst: &ItemInstance, reg: &ContentRegistry) -> ItemView {
    let mat = reg.materials.get(&inst.material_id);
    let mat_name = mat
        .map(|m| m.name.clone())
        .unwrap_or_else(|| inst.material_id.clone());
    let color_hex = mat
        .map(|m| m.color_hex.clone())
        .unwrap_or_else(|| "#9aa3b2".to_string());
    let color_rgb = mat.map(|m| m.color_rgb).unwrap_or([160, 165, 175]);
    let trim_rgb = mat.map(|m| m.trim_rgb).unwrap_or([110, 95, 78]);
    let metalness = mat.map(|m| m.metalness).unwrap_or(0.0);
    let roughness = mat.map(|m| m.roughness).unwrap_or(0.65);
    let (grid_w, grid_h) = inst.grid_size(reg);
    let icon_model_id = inst.icon_model_id(reg);
    let allowed_slots =
        Equipment::allowed_slots_for_item(inst, &HitZone::ALL, &EquipSocket::ALL, reg);

    match &inst.kind {
        ItemKind::Weapon(id) => {
            let def = reg.weapons.get(id);
            ItemView {
                instance_id: inst.instance_id,
                def_id: id.clone(),
                name: inst.display_name(reg),
                description: def.map(|d| d.description.clone()).unwrap_or_default(),
                kind: "Weapon".to_string(),
                material_id: inst.material_id.clone(),
                material_name: mat_name,
                color_hex,
                color_rgb,
                trim_rgb,
                metalness,
                roughness,
                silhouette: def
                    .map(|d| d.silhouette.clone())
                    .unwrap_or_else(|| "sword".to_string()),
                icon_model_id,
                grid_w,
                grid_h,
                allowed_slots,
                durability: inst.durability,
                max_durability: inst.max_durability,
                weight_g: inst.weight_g(reg),
                equip_ticks: inst.equip_ticks(reg),
                zone: None,
                armour_class: None,
                blunt_transmission: None,
                slot_kind: None,
                mods: None,
                hand_slot: def.map(|d| format!("{:?}", d.hand_slot)),
                reach_tiles: def.map(|d| d.reach_tiles),
                slash_dmg: def.map(|d| d.slash_dmg),
                pierce_dmg: def.map(|d| d.pierce_dmg),
                blunt_dmg: def.map(|d| d.blunt_dmg),
                is_ranged: def.map(|d| d.is_ranged),
                heal_hp: None,
                restore_stamina: None,
                stops_bleeding: None,
                use_ticks: None,
                slash_res: None,
                pierce_res: None,
                blunt_res: None,
                coverage: None,
            }
        }
        ItemKind::Armour(id) => {
            let def = reg.armour.get(id);
            let df = inst.durability_factor();
            let slash_mult = mat.map(|m| m.slash_mult).unwrap_or(1.0);
            let pierce_mult = mat.map(|m| m.pierce_mult).unwrap_or(1.0);
            let blunt_mult = mat.map(|m| m.blunt_mult).unwrap_or(1.0);
            ItemView {
                instance_id: inst.instance_id,
                def_id: id.clone(),
                name: inst.display_name(reg),
                description: def.map(|d| d.description.clone()).unwrap_or_default(),
                kind: "Armour".to_string(),
                material_id: inst.material_id.clone(),
                material_name: mat_name,
                color_hex,
                color_rgb,
                trim_rgb,
                metalness,
                roughness,
                silhouette: def
                    .map(|d| d.silhouette.clone())
                    .unwrap_or_else(|| "quilted".to_string()),
                icon_model_id,
                grid_w,
                grid_h,
                allowed_slots,
                durability: inst.durability,
                max_durability: inst.max_durability,
                weight_g: inst.weight_g(reg),
                equip_ticks: inst.equip_ticks(reg),
                zone: def.map(|d| d.zone),
                armour_class: def.map(|d| d.armour_class),
                blunt_transmission: def.map(|d| d.blunt_transmission),
                slot_kind: None,
                mods: None,
                hand_slot: None,
                reach_tiles: None,
                slash_dmg: None,
                pierce_dmg: None,
                blunt_dmg: None,
                is_ranged: None,
                heal_hp: None,
                restore_stamina: None,
                stops_bleeding: None,
                use_ticks: None,
                slash_res: def
                    .map(|d| ((d.base_slash_res * slash_mult * df) * 10.0).round() / 10.0),
                pierce_res: def
                    .map(|d| ((d.base_pierce_res * pierce_mult * df) * 10.0).round() / 10.0),
                blunt_res: def
                    .map(|d| ((d.base_blunt_res * blunt_mult * df) * 10.0).round() / 10.0),
                coverage: def.map(|d| (d.coverage * 100.0).round() as u32),
            }
        }
        ItemKind::Accessory(id) => {
            let def = reg.accessories.get(id);
            ItemView {
                instance_id: inst.instance_id,
                def_id: id.clone(),
                name: inst.display_name(reg),
                description: def.map(|d| d.description.clone()).unwrap_or_default(),
                kind: "Accessory".to_string(),
                material_id: inst.material_id.clone(),
                material_name: mat_name,
                color_hex,
                color_rgb,
                trim_rgb,
                metalness,
                roughness,
                silhouette: def
                    .map(|d| d.silhouette.clone())
                    .unwrap_or_else(|| "ring".to_string()),
                icon_model_id,
                grid_w,
                grid_h,
                allowed_slots,
                durability: inst.durability,
                max_durability: inst.max_durability,
                weight_g: inst.weight_g(reg),
                equip_ticks: inst.equip_ticks(reg),
                zone: None,
                armour_class: None,
                blunt_transmission: None,
                slot_kind: def.map(|d| format!("{:?}", d.slot_kind)),
                mods: def.map(|d| d.modifiers()),
                hand_slot: None,
                reach_tiles: None,
                slash_dmg: None,
                pierce_dmg: None,
                blunt_dmg: None,
                is_ranged: None,
                heal_hp: None,
                restore_stamina: None,
                stops_bleeding: None,
                use_ticks: None,
                slash_res: None,
                pierce_res: None,
                blunt_res: None,
                coverage: None,
            }
        }
        ItemKind::Consumable(id) => {
            let def = reg.consumables.get(id);
            ItemView {
                instance_id: inst.instance_id,
                def_id: id.clone(),
                name: inst.display_name(reg),
                description: def.map(|d| d.description.clone()).unwrap_or_default(),
                kind: "Consumable".to_string(),
                material_id: inst.material_id.clone(),
                material_name: mat_name,
                color_hex,
                color_rgb,
                trim_rgb,
                metalness,
                roughness,
                silhouette: def
                    .map(|d| d.silhouette.clone())
                    .unwrap_or_else(|| "tonic".to_string()),
                icon_model_id,
                grid_w,
                grid_h,
                allowed_slots,
                durability: inst.durability,
                max_durability: inst.max_durability,
                weight_g: inst.weight_g(reg),
                equip_ticks: inst.equip_ticks(reg),
                zone: None,
                armour_class: None,
                blunt_transmission: None,
                slot_kind: None,
                mods: None,
                hand_slot: None,
                reach_tiles: None,
                slash_dmg: None,
                pierce_dmg: None,
                blunt_dmg: None,
                is_ranged: None,
                heal_hp: def.map(|d| d.heal_hp),
                restore_stamina: def.map(|d| d.restore_stamina),
                stops_bleeding: def.map(|d| d.stops_bleeding),
                use_ticks: def.map(|d| d.use_ticks),
                slash_res: None,
                pierce_res: None,
                blunt_res: None,
                coverage: None,
            }
        }
    }
}

fn derive_stance_pose(st: Option<&StanceDef>) -> String {
    let Some(s) = st else {
        return "balanced".to_string();
    };
    if s.sweep_arc {
        "sweep".to_string()
    } else if s.block_bonus > 0.15 {
        "brace_guard".to_string()
    } else if s.target_weakest_zone {
        "thrust".to_string()
    } else if s.preferred_zones.contains(&HitZone::Head) {
        "overhead".to_string()
    } else {
        "balanced".to_string()
    }
}

pub(crate) fn weapon_visual_from_inst(
    inst: &ItemInstance,
    reg: &ContentRegistry,
    off_hand_occupied: bool,
) -> Option<WeaponVisual> {
    let ItemKind::Weapon(id) = &inst.kind else {
        return None;
    };
    let def = reg.weapons.get(id)?;
    let mat = reg.materials.get(&inst.material_id);
    Some(WeaponVisual {
        hand_slot: format!("{:?}", def.hand_slot),
        attack_style: def
            .attack_style
            .resolved(off_hand_occupied)
            .as_str()
            .to_string(),
        silhouette: def.silhouette.clone(),
        icon_model_id: inst.icon_model_id(reg),
        color_rgb: mat.map(|m| m.color_rgb).unwrap_or([160, 165, 175]),
        trim_rgb: mat.map(|m| m.trim_rgb).unwrap_or([110, 95, 78]),
        metalness: mat.map(|m| m.metalness).unwrap_or(0.5),
        roughness: mat.map(|m| m.roughness).unwrap_or(0.5),
        visual_length: def.visual_length,
    })
}

pub(crate) fn armour_visual_from_inst(
    inst: &ItemInstance,
    reg: &ContentRegistry,
) -> Option<EquippedVisualPiece> {
    let def = reg.armour.get(inst.def_id())?;
    let mat = reg.materials.get(&inst.material_id);
    Some(EquippedVisualPiece {
        zone: Some(def.zone),
        armour_class: def.armour_class,
        silhouette: def.silhouette.clone(),
        color_rgb: mat.map(|m| m.color_rgb).unwrap_or([160, 165, 175]),
        trim_rgb: mat.map(|m| m.trim_rgb).unwrap_or([110, 95, 78]),
        metalness: mat.map(|m| m.metalness).unwrap_or(0.0),
        roughness: mat.map(|m| m.roughness).unwrap_or(0.7),
    })
}

impl WeaponVisual {
    pub(crate) fn attack_style(&self) -> &str {
        &self.attack_style
    }
}

fn build_game_view(state: &GameState, reg: &ContentRegistry) -> GameView {
    let tiles = state
        .grid
        .tiles
        .iter()
        .map(|t| serde_json::to_value(t).unwrap_or(serde_json::Value::Null))
        .collect();

    let player_fp = state.player().map(|p| p.footprint);
    let actors = state
        .actors
        .iter()
        .filter(|a| a.is_player || a.is_alive())
        .map(|a| {
            let zone_summaries = HitZone::ALL
                .iter()
                .map(|&z| {
                    let s = a.equipment.zone_summary(z, reg);
                    ZoneView {
                        zone: s.zone,
                        item_name: s.item_name,
                        armour_class: s.armour_class,
                        slash_res: (s.slash_res * 10.0).round() / 10.0,
                        pierce_res: (s.pierce_res * 10.0).round() / 10.0,
                        blunt_res: (s.blunt_res * 10.0).round() / 10.0,
                        coverage: (s.coverage * 100.0).round(),
                        blunt_transmission: (s.blunt_transmission * 100.0).round(),
                    }
                })
                .collect();

            let eq = EquipmentView {
                main_hand: a.equipment.main_hand.as_ref().map(|i| item_to_view(i, reg)),
                off_hand: a.equipment.off_hand.as_ref().map(|i| item_to_view(i, reg)),
                armour_pieces: a
                    .equipment
                    .armour
                    .values()
                    .map(|i| item_to_view(i, reg))
                    .collect(),
                cloak: a
                    .equipment
                    .accessories
                    .get(&AccessorySlot::Cloak)
                    .map(|i| item_to_view(i, reg)),
                neck: a
                    .equipment
                    .accessories
                    .get(&AccessorySlot::Neck)
                    .map(|i| item_to_view(i, reg)),
                belt: a
                    .equipment
                    .accessories
                    .get(&AccessorySlot::Belt)
                    .map(|i| item_to_view(i, reg)),
                ring_left: a
                    .equipment
                    .accessories
                    .get(&AccessorySlot::RingLeft)
                    .map(|i| item_to_view(i, reg)),
                ring_right: a
                    .equipment
                    .accessories
                    .get(&AccessorySlot::RingRight)
                    .map(|i| item_to_view(i, reg)),
                focus: a
                    .equipment
                    .accessories
                    .get(&AccessorySlot::Focus)
                    .map(|i| item_to_view(i, reg)),
                zone_summaries,
                accessory_totals: a.equipment.accessory_totals(reg),
                speed_penalty: a.equipment.speed_penalty(reg),
                total_weight_g: a.equipment.total_weight_g(reg),
                encumbrance: a.equipment.encumbrance_tier(reg).to_string(),
                noise: a.equipment.noise_rating(reg),
                arcane_interference: (a.equipment.arcane_interference(reg) * 100.0).round(),
            };

            let stance_def = reg.stances.get(&a.stance_id);
            let stance_name = stance_def
                .map(|s| s.name.clone())
                .unwrap_or_else(|| a.stance_id.clone());
            let stance_pose = derive_stance_pose(stance_def);

            let anim_state = if !a.is_alive() {
                "dead".to_string()
            } else if a.telegraph.is_some() {
                "windup".to_string()
            } else if a
                .last_attack_tick
                .is_some_and(|t| state.world_tick.saturating_sub(t) <= 135)
            {
                "attack".to_string()
            } else if a.stagger_turns > 0 {
                "staggered".to_string()
            } else {
                "idle".to_string()
            };

            let light_level = if a.is_player {
                1.0
            } else if let Some(pfp) = player_fp {
                let d = pfp.edge_distance(a.footprint) as f32;
                (1.0 - d * 0.045).clamp(0.45, 1.0)
            } else {
                0.75
            };

            let visual_armour = a
                .equipment
                .armour
                .values()
                .filter_map(|inst| armour_visual_from_inst(inst, reg))
                .collect();

            let visual_cloak =
                a.equipment
                    .accessories
                    .get(&AccessorySlot::Cloak)
                    .and_then(|inst| {
                        let def = reg.accessories.get(inst.def_id())?;
                        let mat = reg.materials.get(&inst.material_id);
                        Some(EquippedVisualPiece {
                            zone: None,
                            armour_class: ArmourClass::Padded,
                            silhouette: def.silhouette.clone(),
                            color_rgb: mat.map(|m| m.color_rgb).unwrap_or([122, 94, 72]),
                            trim_rgb: mat.map(|m| m.trim_rgb).unwrap_or([205, 168, 92]),
                            metalness: mat.map(|m| m.metalness).unwrap_or(0.0),
                            roughness: mat.map(|m| m.roughness).unwrap_or(0.9),
                        })
                    });

            let visual_main_hand = a
                .equipment
                .main_hand
                .as_ref()
                .and_then(|i| weapon_visual_from_inst(i, reg, a.equipment.off_hand.is_some()));
            let visual_off_hand = a
                .equipment
                .off_hand
                .as_ref()
                .and_then(|i| weapon_visual_from_inst(i, reg, true));

            ActorView {
                id: a.id,
                name: a.name.clone(),
                role: a.role.clone(),
                faction: a.faction.clone(),
                color_hex: a.color_hex.clone(),
                is_player: a.is_player,
                alive: a.is_alive(),
                x: a.footprint.x,
                y: a.footprint.y,
                w: a.footprint.w,
                h: a.footprint.h,
                facing: a.facing,
                hp: a.hp,
                max_hp: a.max_hp,
                stamina: a.stamina,
                max_stamina: a.max_stamina,
                stance_id: a.stance_id.clone(),
                stance_name,
                stance_pose,
                anim_state,
                light_level,
                light_radius: a.light_radius(reg),
                model_id: a.model_id.clone(),
                model_scale: a.model_scale,
                palette_overrides: a.palette_overrides.clone(),
                visual_armour,
                visual_cloak,
                visual_main_hand,
                visual_off_hand,
                stagger_turns: a.stagger_turns,
                bleed_turns: a.bleed_turns,
                weapon_reach: a.weapon_reach(reg),
                weapon_is_ranged: a
                    .equipment
                    .main_weapon_def(reg)
                    .is_some_and(|w| w.is_ranged),
                weapon_silhouette: a
                    .equipment
                    .main_weapon_def(reg)
                    .map(|w| w.silhouette.clone()),
                attack_style: a.equipment.main_weapon_def(reg).map(|w| {
                    w.attack_style
                        .resolved(a.equipment.off_hand.is_some())
                        .as_str()
                        .to_string()
                }),
                action_start_tick: a.action_start_tick,
                action_end_tick: a.action_end_tick,
                action_kind: a.action_kind,
                action_from: a.action_from,
                action_target: a.action_target,
                base_speed: a.base_speed,
                effective_speed: a.effective_speed(reg),
                armour_speed_penalty: a.equipment.speed_penalty(reg),
                move_cost_ticks: a.move_ticks(1, 0, false, reg),
                attack_cost_ticks: a.attack_ticks(reg),
                wait_cost_ticks: a.wait_ticks(),
                next_act_tick: a.next_act_tick,
                ticks_until_act: a.next_act_tick.saturating_sub(state.world_tick),
                telegraph_tiles: a
                    .telegraph
                    .as_ref()
                    .map(|t| t.target_tiles.clone())
                    .unwrap_or_default(),
                telegraph_name: a.telegraph.as_ref().map(|t| t.attack_name.clone()),
                telegraph_ticks_until: a
                    .telegraph
                    .as_ref()
                    .map(|t| t.executes_at_tick.saturating_sub(state.world_tick)),
                equipment: eq,
                inventory: a
                    .inventory
                    .iter_items()
                    .map(|i| item_to_view(i, reg))
                    .collect(),
                inventory_grid: InventoryGridView {
                    width: a.inventory.width,
                    height: a.inventory.height,
                    placements: a
                        .inventory
                        .placements
                        .iter()
                        .map(|p| GridPlacementView {
                            x: p.x,
                            y: p.y,
                            w: p.w,
                            h: p.h,
                            item: item_to_view(&p.item, reg),
                        })
                        .collect(),
                },
                paperdoll_profile: PaperdollProfileView {
                    model_id: a.model_id.clone(),
                    available_zones: a.available_zones.clone(),
                    available_sockets: a.available_sockets.clone(),
                },
            }
        })
        .collect();

    let ground_items = state
        .ground_items
        .iter()
        .map(|g| GroundItemView {
            x: g.x,
            y: g.y,
            item: item_to_view(&g.item, reg),
        })
        .collect();

    let stances = reg
        .ordered_stances()
        .into_iter()
        .map(|s| StanceView {
            id: s.id.clone(),
            hotkey: s.hotkey,
            name: s.name.clone(),
            description: s.description.clone(),
            time_multiplier: s.time_multiplier,
            sweep_arc: s.sweep_arc,
        })
        .collect();

    let decals = state
        .decals
        .iter()
        .map(|(&(x, y), &kind)| DecalView {
            x,
            y,
            kind: format!("{kind:?}"),
        })
        .collect();

    let initiative_queue = state.initiative_queue(reg, 10);

    GameView {
        seed: state.seed,
        turn: state.turn,
        world_tick: state.world_tick,
        world_time_secs: format!("{:.2}s", state.world_tick as f64 / 100.0),
        last_action_ticks: state.last_action_ticks,
        state_hash: format!("{:016x}", state_hash(state)),
        player_alive: state.player().is_some_and(|p| p.is_alive()),
        width: state.grid.width,
        height: state.grid.height,
        tiles,
        visible: state.visible.clone(),
        explored: state.explored.clone(),
        actors,
        ground_items,
        decals,
        props: reg.tile_theme.props.clone(),
        stances,
        initiative_queue,
        region_name: state.region.region_name.clone(),
        can_rest: state.can_player_rest(),
    }
}

pub fn serve(
    port: u16,
    data_dir: PathBuf,
    registry: ContentRegistry,
    initial_state: GameState,
) -> io::Result<()> {
    let addr = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&addr)?;
    println!("Listening on http://{addr}");
    let _ = io::stdout().flush();

    let shared = Arc::new(Mutex::new(ServerState {
        data_dir,
        registry,
        game: initial_state,
    }));

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let st = Arc::clone(&shared);
                thread::spawn(move || {
                    let _ = handle_client(stream, st);
                });
            }
            Err(err) => eprintln!("Accept error: {err}"),
        }
    }
    Ok(())
}

fn handle_client(mut stream: TcpStream, shared: Arc<Mutex<ServerState>>) -> io::Result<()> {
    let cloned = stream.try_clone()?;
    let mut reader = BufReader::new(cloned);

    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let parts: Vec<&str> = request_line.trim_end().split_whitespace().collect();
    if parts.len() < 2 {
        return write_response(&mut stream, 400, "text/plain", b"Bad Request");
    }
    let method = parts[0];
    let path = parts[1].split('?').next().unwrap_or("/");

    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().unwrap_or(0);
            }
        }
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body)?;
    }

    match (method, path) {
        ("GET", "/") | ("GET", "/index.html") => write_response(
            &mut stream,
            200,
            "text/html; charset=utf-8",
            CLIENT_HTML.as_bytes(),
        ),
        ("GET", "/model-lab") | ("GET", "/model-lab/") => write_response(
            &mut stream,
            200,
            "text/html; charset=utf-8",
            MODEL_LAB_HTML.as_bytes(),
        ),
        ("GET", "/sprite_baker.js") => write_response(
            &mut stream,
            200,
            "application/javascript; charset=utf-8",
            SPRITE_BAKER_JS.as_bytes(),
        ),
        ("GET", "/api/models") => {
            let data_dir = {
                let guard = shared.lock().unwrap();
                guard.data_dir.clone()
            };
            match models::build_models_response(&data_dir) {
                Ok(resp) => {
                    let json = serde_json::to_vec(&resp).unwrap();
                    write_response(&mut stream, 200, "application/json", &json)
                }
                Err(err) => {
                    let msg = serde_json::json!({ "error": err }).to_string();
                    write_response(&mut stream, 500, "application/json", msg.as_bytes())
                }
            }
        }
        ("GET", "/api/item_models") => {
            let data_dir = {
                let guard = shared.lock().unwrap();
                guard.data_dir.clone()
            };
            match models::build_item_models_response(&data_dir) {
                Ok(resp) => {
                    let json = serde_json::to_vec(&resp).unwrap();
                    write_response(&mut stream, 200, "application/json", &json)
                }
                Err(err) => {
                    let msg = serde_json::json!({ "error": err }).to_string();
                    write_response(&mut stream, 500, "application/json", msg.as_bytes())
                }
            }
        }
        ("GET", "/api/tile_models") => {
            let (data_dir, registry) = {
                let guard = shared.lock().unwrap();
                (guard.data_dir.clone(), guard.registry.clone())
            };
            match models::build_tile_models_response(&data_dir, &registry) {
                Ok(resp) => {
                    let json = serde_json::to_vec(&resp).unwrap();
                    write_response(&mut stream, 200, "application/json", &json)
                }
                Err(err) => {
                    let msg = serde_json::json!({ "error": err }).to_string();
                    write_response(&mut stream, 500, "application/json", msg.as_bytes())
                }
            }
        }
        ("GET", "/api/lab_gear") => {
            let (data_dir, registry) = {
                let guard = shared.lock().unwrap();
                (guard.data_dir.clone(), guard.registry.clone())
            };
            match models::build_lab_gear_response(&data_dir, &registry) {
                Ok(resp) => {
                    let json = serde_json::to_vec(&resp).unwrap();
                    write_response(&mut stream, 200, "application/json", &json)
                }
                Err(err) => {
                    let msg = serde_json::json!({ "error": err }).to_string();
                    write_response(&mut stream, 500, "application/json", msg.as_bytes())
                }
            }
        }
        ("GET", "/favicon.ico") => write_response(&mut stream, 204, "image/x-icon", b""),
        ("GET", "/api/health") => {
            write_response(&mut stream, 200, "application/json", br#"{"ok":true}"#)
        }
        ("GET", "/api/state") => {
            let guard = shared.lock().unwrap();
            let view = build_game_view(&guard.game, &guard.registry);
            let json = serde_json::to_vec(&view).unwrap();
            write_response(&mut stream, 200, "application/json", &json)
        }
        ("POST", "/api/action") => {
            let action: PlayerAction = match serde_json::from_slice(&body) {
                Ok(a) => a,
                Err(e) => {
                    let msg = format!("{{\"error\":\"Invalid action JSON: {e}\"}}");
                    return write_response(&mut stream, 400, "application/json", msg.as_bytes());
                }
            };
            let mut guard = shared.lock().unwrap();
            let ServerState { registry, game, .. } = &mut *guard;
            let prev_world_tick = game.world_tick;
            let events = step_action(game, registry, action);
            let view = build_game_view(game, registry);
            let resp = ActionResponse {
                prev_world_tick,
                state: view,
                events,
            };
            let json = serde_json::to_vec(&resp).unwrap();
            write_response(&mut stream, 200, "application/json", &json)
        }
        ("POST", "/api/reset") => {
            let req: ResetRequest =
                serde_json::from_slice(&body).unwrap_or(ResetRequest { seed: None });
            let mut guard = shared.lock().unwrap();
            let new_seed = req.seed.unwrap_or(guard.game.seed);
            match GameState::new_watchtower(new_seed, &guard.registry) {
                Ok(new_game) => {
                    guard.game = new_game;
                    let view = build_game_view(&guard.game, &guard.registry);
                    let resp = ActionResponse {
                        prev_world_tick: 0,
                        state: view,
                        events: vec![GameEvent::Info {
                            tick: 0,
                            message: format!("Started new expedition (seed {new_seed})."),
                        }],
                    };
                    let json = serde_json::to_vec(&resp).unwrap();
                    write_response(&mut stream, 200, "application/json", &json)
                }
                Err(e) => {
                    let msg = format!("{{\"error\":\"{e}\"}}");
                    write_response(&mut stream, 500, "application/json", msg.as_bytes())
                }
            }
        }
        _ => write_response(&mut stream, 404, "text/plain", b"Not Found"),
    }
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> io::Result<()> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn test_data_dir() -> PathBuf {
        let local = PathBuf::from("data");
        if local.is_dir() {
            return local;
        }
        PathBuf::from("../data")
    }

    #[test]
    fn test_game_view_serializes_and_action_parses() {
        let reg = ContentRegistry::load_from_dir(&test_data_dir()).unwrap();
        let state = GameState::new_watchtower(42, &reg).unwrap();
        let view = build_game_view(&state, &reg);
        let json = serde_json::to_string(&view).unwrap();
        assert!(json.contains("state_hash"));
        assert!(json.contains("zone_summaries"));

        let act: PlayerAction = serde_json::from_str(r#"{"type":"Move","dx":1,"dy":0}"#).unwrap();
        assert!(matches!(act, PlayerAction::Move { dx: 1, dy: 0 }));
    }

    #[test]
    fn test_sprite_baker_js_embedded_and_visual_snapshot() {
        assert!(!SPRITE_BAKER_JS.is_empty());
        assert!(SPRITE_BAKER_JS.contains("SpriteBakerEngine"));
        assert!(SPRITE_BAKER_JS.contains("SceneRenderer"));

        let reg = ContentRegistry::load_from_dir(&test_data_dir()).unwrap();
        let state = GameState::new_watchtower(42, &reg).unwrap();
        let view = build_game_view(&state, &reg);
        let player = view.actors.iter().find(|a| a.is_player).unwrap();
        assert!(!player.visual_armour.is_empty());
        assert!(player.visual_main_hand.is_some());
        assert_eq!(player.anim_state, "idle");
        assert!((player.light_level - 1.0).abs() < 0.001);
        assert!(!view.ground_items.is_empty());
        assert!(!view.ground_items[0].item.silhouette.is_empty());
        assert_eq!(player.model_id, "human");
    }

    #[test]
    fn test_lab_gear_presets_cover_every_attack_style() {
        let dir = test_data_dir();
        let reg = ContentRegistry::load_from_dir(&dir).unwrap();
        let resp = models::build_lab_gear_response(&dir, &reg).unwrap();
        for style in rpg_core::AttackStyle::ALL {
            assert!(
                resp.presets
                    .iter()
                    .any(|p| p.attack_style.as_deref() == Some(style.as_str())),
                "no lab preset for {}",
                style.as_str()
            );
        }
        assert!(
            resp.presets.iter().any(|p| p.mh.is_none()),
            "unarmed preset"
        );
        let json = serde_json::to_value(&resp).unwrap();
        assert!(json["presets"][0]["mh"]["attack_style"].is_string());
    }

    #[test]
    fn test_attack_style_resolves_for_occupied_off_hand() {
        let dir = test_data_dir();
        let reg = ContentRegistry::load_from_dir(&dir).unwrap();
        let spear = reg.instantiate_weapon(1, "winged_spear", None).unwrap();
        let two = weapon_visual_from_inst(&spear, &reg, false).unwrap();
        let one = weapon_visual_from_inst(&spear, &reg, true).unwrap();
        assert_eq!(two.attack_style(), "thrust_2h");
        assert_eq!(one.attack_style(), "thrust_1h");
        let state = GameState::new_watchtower(42, &reg).unwrap();
        let view = serde_json::to_value(build_game_view(&state, &reg)).unwrap();
        let spider = view["actors"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["role"] == "spider_knight")
            .unwrap();
        assert_eq!(spider["attack_style"], "thrust_1h");
        assert_eq!(spider["visual_main_hand"]["attack_style"], "thrust_1h");
    }

    #[test]
    fn test_all_model_blueprints_load_and_cross_validate() {
        let dir = test_data_dir();
        let reg = ContentRegistry::load_from_dir(&dir).unwrap();
        let loaded = models::load_and_validate_models(&dir).unwrap();
        for id in [
            "human",
            "goblin",
            "rat",
            "dog",
            "bear",
            "ogre",
            "spider_centaur",
            "serpent_kin",
            "winged_gargoyle",
        ] {
            assert!(loaded.contains_key(id), "missing model blueprint '{id}'");
        }
        models::validate_creatures_reference_models(&reg, &loaded).unwrap();
        let shapes = models::load_and_validate_armour_shapes(&dir).unwrap();
        assert!(shapes.len() >= 16);
        assert!(
            shapes.values().any(|s| s.accessory.is_some()),
            "cloak shape required"
        );
        models::validate_armour_defs_have_shapes(&reg, &shapes).unwrap();
        let item_models = models::load_and_validate_item_models(&dir).unwrap();
        assert!(item_models.len() >= 25);
        assert!(
            item_models.contains_key("belt"),
            "2x1 belt item model required"
        );
        assert!(item_models.contains_key("lantern_charm"));
        models::validate_items_reference_item_models(&reg, &item_models).unwrap();
        let tile_models = models::load_and_validate_tile_models(&dir).unwrap();
        assert!(tile_models.len() >= 12);
        models::validate_tiles_reference_tile_models(&reg, &tile_models).unwrap();
    }

    #[test]
    fn test_generic_interpreter_and_model_lab_embedded() {
        assert!(!MODEL_LAB_HTML.is_empty());
        assert!(MODEL_LAB_HTML.contains("__MODEL_LAB_STATUS"));
        assert!(MODEL_LAB_HTML.contains("lineup_abominations"));
        assert!(MODEL_LAB_HTML.contains("activeGear"));
        assert!(MODEL_LAB_HTML.contains("env_props"));
        assert!(MODEL_LAB_HTML.contains("Env & Props"));
        assert!(MODEL_LAB_HTML.contains("/api/tile_models"));
        assert!(SPRITE_BAKER_JS.contains("ModelEngine"));
        assert!(SPRITE_BAKER_JS.contains("TileModelEngine"));
        assert!(SPRITE_BAKER_JS.contains("ModelLabRenderer"));
        assert!(SPRITE_BAKER_JS.contains("resolveArmourShape"));
        assert!(SPRITE_BAKER_JS.contains("appendTileBlueprintMesh"));
        assert!(SPRITE_BAKER_JS.contains("appendItemBlueprintMesh"));
        assert!(SPRITE_BAKER_JS.contains("uLightPosRad"));
        assert!(SPRITE_BAKER_JS.contains("uLightColor"));
        assert!(SPRITE_BAKER_JS.contains("analyzeRig"));
        assert!(SPRITE_BAKER_JS.contains("evaluateProceduralPose"));
        assert!(SPRITE_BAKER_JS.contains("clampJointRotation"));
        assert!(SPRITE_BAKER_JS.contains("solveTwoBoneChain"));
        assert!(SPRITE_BAKER_JS.contains("offhand_grip_anchor"));
        assert!(SPRITE_BAKER_JS.contains("grip_anchor"));
        assert!(SPRITE_BAKER_JS.contains("getMountMatrix"));
        assert!(MODEL_LAB_HTML.contains("Idle Guard"));
        assert!(MODEL_LAB_HTML.contains("/api/lab_gear"));
        assert!(SPRITE_BAKER_JS.contains("ATTACK_STYLE_PROFILES"));
        assert!(SPRITE_BAKER_JS.contains("tip_anchor"));
        assert!(SPRITE_BAKER_JS.contains("mount_socket"));
        assert!(MODEL_LAB_HTML.contains("Joints / Sockets"));
        assert!(MODEL_LAB_HTML.contains("phaseInput"));
        assert!(
            !SPRITE_BAKER_JS.contains("bone.id === \"knee\"")
                && !SPRITE_BAKER_JS.contains("bone.id === \"elbow\"")
                && !SPRITE_BAKER_JS.contains("bone.id.toLowerCase()"),
            "rig motion must be declared by IK chains, not bone names"
        );
        assert!(SPRITE_BAKER_JS.contains("appendCombatVfx"));
        assert!(SPRITE_BAKER_JS.contains("worldToVirtual"));
        assert!(SPRITE_BAKER_JS.contains("pickWorldVirtual"));
        assert!(MODEL_LAB_HTML.contains("activeAnimMode"));
        assert!(MODEL_LAB_HTML.contains("FRAME_PROGRESS"));
        assert!(CLIENT_HTML.contains("playbackTimeline"));
        assert!(CLIENT_HTML.contains("prev_world_tick"));
        assert!(CLIENT_HTML.contains("__ANIM_STATUS"));
        assert!(CLIENT_HTML.contains("resolveMouseIntent"));
        assert!(CLIENT_HTML.contains("drawPixelCursor"));
        assert!(CLIENT_HTML.contains("data-cursor-kind"));
        assert!(CLIENT_HTML.contains("CELL_PX = 20"));
        assert!(CLIENT_HTML.contains("scaleMode"));
        assert!(CLIENT_HTML.contains("drawFloatingTooltip"));
        assert!(SPRITE_BAKER_JS.contains("inventoryCellPx"));
        assert!(SPRITE_BAKER_JS.contains("uIsIcon"));
        assert!(
            !SPRITE_BAKER_JS.contains("addWeaponMesh")
                && !SPRITE_BAKER_JS.contains("sil === \"sword\"")
                && !SPRITE_BAKER_JS.contains("sil === \"spear\"")
                && !SPRITE_BAKER_JS.contains("sil === \"heater_shield\""),
            "sprite_baker.js must not contain legacy hardcoded weapon/shield geometry builders"
        );
        assert!(
            !SPRITE_BAKER_JS.contains("body_plan") && !SPRITE_BAKER_JS.contains("posture"),
            "sprite_baker.js must not reference legacy body_plan or posture"
        );
        assert!(
            !SPRITE_BAKER_JS.contains("if (zone === \"Head\")")
                && !SPRITE_BAKER_JS.contains("else if (zone === \"Torso\")"),
            "sprite_baker.js must not contain hardcoded zone armour geometry branches"
        );
    }
}
