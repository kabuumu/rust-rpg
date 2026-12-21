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
    state_hash, step_action, AccessoryKind, ContentRegistry, DeathInfo, GameEvent, GameState,
    InitiativeEntry, PaperdollSlot, PlayerAction, QuestObjective, QuestStatus, SiteKind, ZoneId,
    ZonePortal,
};
use serde::{Deserialize, Serialize};

use crate::forge_bridge::ForgeRuntime;
use crate::models;

const CLIENT_HTML: &str = include_str!("client.html");
const MODEL_LAB_HTML: &str = include_str!("model_lab.html");
const SPRITE_BAKER_JS: &str = include_str!("sprite_baker.js");
const QUATERNIUS_LOADER_JS: &str = include_str!("quaternius_loader.js");
const SWORDPLAY_SOLVER_JS: &str = include_str!("swordplay_solver.js");
const CANNON_ES_JS: &str = include_str!("vendor/cannon-es.umd.js");
const RAGDOLL_PHYSICS_JS: &str = include_str!("ragdoll_physics.js");

struct ServerState {
    data_dir: PathBuf,
    registry: ContentRegistry,
    game: GameState,
    initial_zone: ZoneId,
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
    quantity: u32,
    ammo_type: Option<String>,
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
    pub(crate) hand_slot: String,
    pub(crate) attack_style: String,
    pub(crate) silhouette: String,
    pub(crate) icon_model_id: String,
    pub(crate) color_rgb: [u8; 3],
    pub(crate) trim_rgb: [u8; 3],
    pub(crate) metalness: f32,
    pub(crate) roughness: f32,
    pub(crate) visual_length: f32,
}

#[derive(Serialize)]
struct ActorView {
    id: u64,
    name: String,
    role: String,
    faction: String,
    color_hex: String,
    is_player: bool,
    is_friendly_npc: bool,
    dialogue_id: Option<String>,
    quest_marker: Option<String>,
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
    guarding: bool,
    light_level: f32,
    light_radius: f32,
    model_id: String,
    model_scale: f32,
    mass_kg: f32,
    death_info: Option<DeathInfo>,
    palette_overrides: BTreeMap<String, [u8; 3]>,
    visual_armour: Vec<EquippedVisualPiece>,
    visual_cloak: Option<EquippedVisualPiece>,
    visual_main_hand: Option<WeaponVisual>,
    visual_off_hand: Option<WeaponVisual>,
    staggered: bool,
    bleed_turns: u32,
    weapon_reach: u32,
    weapon_is_ranged: bool,
    ammo_count: Option<u32>,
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
struct DecalView {
    x: i32,
    y: i32,
    kind: String,
}

#[derive(Serialize)]
struct StaticMeshPlacement {
    url: String,
    x: f32,
    y: f32,
    z: f32,
    rot_y_deg: f32,
    scale: [f32; 3],
    ground_to_y: Option<f32>,
    building_id: Option<u16>,
    cutaway_role: String,
    door_id: Option<u32>,
    hinge_swing_deg: f32,
    surf_class: f32,
    light_rgb: Option<[u8; 3]>,
    light_radius: Option<f32>,
    light_offset: Option<[f32; 3]>,
}

#[derive(Serialize)]
struct DialogueChoiceView {
    id: String,
    label: String,
}

#[derive(Serialize)]
struct ActiveDialogueView {
    npc_id: u64,
    speaker_name: String,
    speaker_title: String,
    node_id: String,
    text: String,
    choices: Vec<DialogueChoiceView>,
}

#[derive(Serialize)]
struct QuestView {
    id: String,
    title: String,
    status: String,
    ready_to_turn_in: bool,
    summary: String,
    target_item_id: String,
    source_site_id: Option<u32>,
    target_site_id: Option<u32>,
}

#[derive(Serialize)]
struct MacroCellView {
    x: i32,
    y: i32,
    terrain: String,
    road_mask: u8,
    site_id: Option<u32>,
    site_kind: Option<String>,
    site_name: Option<String>,
    danger_band: u8,
    discovered: bool,
    visited: bool,
    quest_marker: Option<String>,
}

#[derive(Serialize)]
struct WorldSiteSummary {
    id: u32,
    kind: String,
    name: String,
    x: i32,
    y: i32,
    danger_band: u8,
    visited: bool,
    quest_marker: Option<String>,
}

#[derive(Serialize)]
struct WorldMapView {
    width: i32,
    height: i32,
    chunk_size: u32,
    current_x: i32,
    current_y: i32,
    global_x: i64,
    global_y: i64,
    cells: Vec<MacroCellView>,
    sites: Vec<WorldSiteSummary>,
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
    zone_id: String,
    is_outdoor: bool,
    width: u32,
    height: u32,
    tiles: Vec<serde_json::Value>,
    building_ids: Vec<Option<u16>>,
    surface_tags: Vec<u8>,
    portals: Vec<ZonePortal>,
    static_meshes: Vec<StaticMeshPlacement>,
    visible: Vec<bool>,
    explored: Vec<bool>,
    actors: Vec<ActorView>,
    ground_items: Vec<GroundItemView>,
    decals: Vec<DecalView>,
    props: Vec<DungeonPropPlacement>,
    initiative_queue: Vec<InitiativeEntry>,
    active_dialogue: Option<ActiveDialogueView>,
    quests: Vec<QuestView>,
    world_map: Option<WorldMapView>,
    region_name: String,
    can_rest: bool,
}

fn static_mesh(url: &str, x: f32, y: f32, z: f32, rot_y_deg: f32) -> StaticMeshPlacement {
    StaticMeshPlacement {
        url: url.to_string(),
        x,
        y,
        z,
        rot_y_deg,
        scale: [1.0, 1.0, 1.0],
        ground_to_y: None,
        building_id: None,
        cutaway_role: "none".to_string(),
        door_id: None,
        hinge_swing_deg: 0.0,
        surf_class: 0.0,
        light_rgb: None,
        light_radius: None,
        light_offset: None,
    }
}

fn build_village_static_meshes() -> Vec<StaticMeshPlacement> {
    let mut out = Vec::new();
    let v = "/assets/quaternius/village";
    let p = "/assets/quaternius/props";
    let n = "/assets/quaternius/nature";

    // Cottage interior floor (3..9 x 3..9)
    for &fz in &[4.0, 6.0, 8.0] {
        for &fx in &[4.0, 6.0, 8.0] {
            let mut m = static_mesh(&format!("{v}/Floor_WoodDark.gltf"), fx, 0.02, fz, 0.0);
            m.building_id = Some(1);
            out.push(m);
        }
    }

    // Cottage North back wall (z = 3.0, always visible)
    for &(url, wx) in &[
        ("Wall_Plaster_Straight.gltf", 4.0),
        ("Wall_Plaster_Window_Wide_Flat.gltf", 6.0),
        ("Wall_Plaster_Straight.gltf", 8.0),
    ] {
        let mut m = static_mesh(&format!("{v}/{url}"), wx, 0.0, 3.0, 180.0);
        m.building_id = Some(1);
        out.push(m);
    }

    // Cottage West back wall (x = 3.0, always visible)
    for &(url, wz) in &[
        ("Wall_Plaster_Straight.gltf", 4.0),
        ("Wall_Plaster_Window_Wide_Flat.gltf", 6.0),
        ("Wall_Plaster_Straight.gltf", 8.0),
    ] {
        let mut m = static_mesh(&format!("{v}/{url}"), 3.0, 0.0, wz, -90.0);
        m.building_id = Some(1);
        out.push(m);
    }

    // Cottage South front wall (z = 9.0, camera-facing cutaway)
    for &(url, wx) in &[
        ("Wall_Plaster_Window_Wide_Flat.gltf", 4.0),
        ("Wall_Plaster_Door_Flat.gltf", 6.0),
        ("Wall_Plaster_Window_Wide_Flat.gltf", 8.0),
    ] {
        let mut m = static_mesh(&format!("{v}/{url}"), wx, 0.0, 9.0, 0.0);
        m.building_id = Some(1);
        m.cutaway_role = "front_wall".to_string();
        out.push(m);
    }

    // Cottage East front wall (x = 9.0, camera-facing cutaway)
    for &(url, wz) in &[
        ("Wall_Plaster_Straight.gltf", 4.0),
        ("Wall_Plaster_Window_Wide_Flat.gltf", 6.0),
        ("Wall_Plaster_Straight.gltf", 8.0),
    ] {
        let mut m = static_mesh(&format!("{v}/{url}"), 9.0, 0.0, wz, 90.0);
        m.building_id = Some(1);
        m.cutaway_role = "front_wall".to_string();
        out.push(m);
    }

    // Cottage corner trim
    for &(cx, cz, role) in &[
        (3.0, 3.0, "none"),
        (9.0, 3.0, "front_wall"),
        (3.0, 9.0, "front_wall"),
        (9.0, 9.0, "front_wall"),
    ] {
        let mut m = static_mesh(&format!("{v}/Corner_Exterior_Wood.gltf"), cx, 0.0, cz, 0.0);
        m.building_id = Some(1);
        m.cutaway_role = role.to_string();
        out.push(m);
    }

    // Interactive hinged door leaf (Door_1_Flat pivots around local x = 0)
    {
        let mut m = static_mesh(&format!("{v}/Door_1_Flat.gltf"), 5.44, 0.0, 9.0, 0.0);
        m.building_id = Some(1);
        m.cutaway_role = "door_leaf".to_string();
        m.door_id = Some(101);
        m.hinge_swing_deg = -95.0;
        m.surf_class = 1.0;
        out.push(m);
    }

    // Gap-free Cottage Roof + Gables + Chimney
    {
        let mut roof = static_mesh(
            &format!("{v}/Roof_RoundTiles_6x6.gltf"),
            6.0,
            3.12,
            6.0,
            0.0,
        );
        roof.building_id = Some(1);
        roof.cutaway_role = "roof".to_string();
        out.push(roof);

        let mut g_s = static_mesh(&format!("{v}/Roof_Front_Brick6.gltf"), 6.0, 3.12, 9.0, 0.0);
        g_s.building_id = Some(1);
        g_s.cutaway_role = "roof".to_string();
        out.push(g_s);

        let mut g_n = static_mesh(
            &format!("{v}/Roof_Front_Brick6.gltf"),
            6.0,
            3.12,
            3.0,
            180.0,
        );
        g_n.building_id = Some(1);
        g_n.cutaway_role = "roof".to_string();
        out.push(g_n);

        let mut ch = static_mesh(&format!("{v}/Prop_Chimney.gltf"), 4.2, 3.12, 4.2, 0.0);
        ch.building_id = Some(1);
        ch.cutaway_role = "roof".to_string();
        out.push(ch);
    }

    // Wall-mounted lanterns (never placed on ground)
    for &(lx, ly, lz, rot, b_id, role, rgb, rad) in &[
        (
            7.15,
            1.65,
            9.02,
            0.0,
            Some(1),
            "front_wall",
            [255, 198, 118],
            8.5,
        ),
        (6.0, 1.65, 3.05, 0.0, Some(1), "none", [255, 204, 130], 7.5),
        (13.2, 1.75, 3.02, 0.0, None, "none", [255, 188, 108], 8.0),
    ] {
        let mut l = static_mesh(&format!("{p}/Lantern_Wall.gltf"), lx, ly, lz, rot);
        l.scale = [0.55, 0.55, 0.55];
        l.building_id = b_id;
        l.cutaway_role = role.to_string();
        l.surf_class = 1.0;
        l.light_rgb = Some(rgb);
        l.light_radius = Some(rad);
        l.light_offset = Some([0.0, 0.4, 0.55]);
        out.push(l);
    }

    // Cottage interior props (grounded flush on wood floor y = 0.02)
    for &(url, px, pz, rot, scale) in &[
        ("Bed_Twin1.gltf", 4.0, 4.1, 0.0, [0.95, 0.95, 0.95]),
        ("Table_Large.gltf", 7.0, 3.55, 0.0, [0.70, 0.85, 0.85]),
        ("Chair_1.gltf", 6.5, 4.5, 180.0, [0.90, 0.90, 0.90]),
        ("Chest_Wood.gltf", 8.45, 4.5, -90.0, [0.85, 0.85, 0.85]),
    ] {
        let mut m = static_mesh(&format!("{p}/{url}"), px, 0.02, pz, rot);
        m.scale = scale;
        m.ground_to_y = Some(0.02);
        m.building_id = Some(1);
        m.surf_class = 1.0;
        out.push(m);
    }

    // Stone Keep Gate (archway + flanking brick walls + stone floor apron)
    {
        out.push(static_mesh(
            &format!("{v}/Wall_UnevenBrick_Door_Round.gltf"),
            15.0,
            0.0,
            3.0,
            0.0,
        ));
        out.push(static_mesh(
            &format!("{v}/Wall_UnevenBrick_Straight.gltf"),
            13.0,
            0.0,
            3.0,
            0.0,
        ));
        out.push(static_mesh(
            &format!("{v}/Wall_UnevenBrick_Straight.gltf"),
            17.0,
            0.0,
            3.0,
            0.0,
        ));
        out.push(static_mesh(
            &format!("{v}/Floor_UnevenBrick.gltf"),
            15.0,
            0.02,
            3.0,
            0.0,
        ));
        out.push(static_mesh(
            &format!("{v}/Floor_UnevenBrick.gltf"),
            15.0,
            0.02,
            5.0,
            0.0,
        ));
    }

    // Village framing props (fences, wagon, barrels, crates)
    for &(fx, fz, rot) in &[
        (3.0, 17.5, 0.0),
        (5.0, 17.5, 0.0),
        (7.0, 17.5, 0.0),
        (18.5, 11.0, 90.0),
        (18.5, 13.0, 90.0),
        (18.5, 15.0, 90.0),
    ] {
        let mut m = static_mesh(
            &format!("{v}/Prop_WoodenFence_Single.gltf"),
            fx,
            0.0,
            fz,
            rot,
        );
        m.ground_to_y = Some(0.0);
        m.surf_class = 1.0;
        out.push(m);
    }

    {
        let mut wagon = static_mesh(&format!("{v}/Prop_Wagon.gltf"), 16.5, 0.0, 16.0, 90.0);
        wagon.scale = [0.75, 0.75, 0.75];
        wagon.ground_to_y = Some(0.0);
        wagon.surf_class = 1.0;
        out.push(wagon);
    }

    for &(url, px, pz, rot) in &[
        ("Barrel.gltf", 10.5, 7.5, 15.0),
        ("Crate_Wooden.gltf", 10.5, 8.5, 0.0),
        ("Barrel.gltf", 14.5, 17.5, 45.0),
        ("Crate_Wooden.gltf", 17.5, 14.5, 20.0),
    ] {
        let mut m = static_mesh(&format!("{p}/{url}"), px, 0.0, pz, rot);
        m.scale = [0.8, 0.8, 0.8];
        m.ground_to_y = Some(0.0);
        m.surf_class = 1.0;
        out.push(m);
    }

    // Perimeter Nature (trees, pines, bushes, rocks)
    for &(url, nx, nz, rot, s) in &[
        ("CommonTree_1.gltf", 1.5, 5.5, 20.0, 0.85),
        ("Pine_3.gltf", 1.5, 13.5, 45.0, 0.90),
        ("CommonTree_1.gltf", 1.5, 18.5, 110.0, 0.85),
        ("Bush_Common.gltf", 2.5, 11.5, 10.0, 0.75),
        ("Rock_Medium_1.gltf", 2.5, 19.5, 30.0, 0.55),
        ("CommonTree_1.gltf", 5.5, 19.5, 70.0, 0.90),
        ("Bush_Common.gltf", 9.5, 19.5, 140.0, 0.80),
        ("Pine_3.gltf", 10.5, 3.5, 15.0, 0.85),
        ("Rock_Medium_1.gltf", 11.5, 2.5, 95.0, 0.50),
        ("Pine_3.gltf", 11.5, 19.5, 200.0, 0.90),
        ("Bush_Common.gltf", 13.5, 19.5, 50.0, 0.75),
        ("CommonTree_1.gltf", 17.5, 19.5, 160.0, 0.85),
        ("Pine_3.gltf", 18.5, 2.5, 35.0, 0.90),
        ("CommonTree_1.gltf", 18.5, 4.5, 120.0, 0.85),
        ("Bush_Common.gltf", 18.5, 7.5, 80.0, 0.75),
        ("Rock_Medium_1.gltf", 18.5, 18.5, 210.0, 0.55),
        ("CommonTree_1.gltf", 19.5, 8.5, 250.0, 0.85),
        ("Pine_3.gltf", 19.5, 13.5, 15.0, 0.90),
        ("CommonTree_1.gltf", 19.5, 17.5, 90.0, 0.85),
        ("Grass_Common_Short.gltf", 3.5, 18.5, 25.0, 0.85),
        ("Grass_Common_Short.gltf", 8.5, 18.5, 75.0, 0.85),
        ("Grass_Common_Short.gltf", 12.2, 6.5, 125.0, 0.85),
    ] {
        let mut m = static_mesh(&format!("{n}/{url}"), nx, 0.0, nz, rot);
        m.scale = [s, s, s];
        m.ground_to_y = Some(0.0);
        m.surf_class = 1.0;
        out.push(m);
    }

    out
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
                quantity: inst.quantity,
                ammo_type: def.and_then(|d| d.ammo_type.clone()),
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
                quantity: inst.quantity,
                ammo_type: None,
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
                quantity: inst.quantity,
                ammo_type: None,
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
                quantity: inst.quantity,
                ammo_type: None,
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
        ItemKind::Ammo(id) => {
            let def = reg.ammo.get(id);
            ItemView {
                instance_id: inst.instance_id,
                def_id: id.clone(),
                name: inst.display_name(reg),
                description: def.map(|d| d.description.clone()).unwrap_or_default(),
                kind: "Ammo".to_string(),
                material_id: inst.material_id.clone(),
                material_name: mat_name,
                color_hex,
                color_rgb,
                trim_rgb,
                metalness,
                roughness,
                silhouette: def
                    .map(|d| d.silhouette.clone())
                    .unwrap_or_else(|| "arrows".to_string()),
                icon_model_id,
                grid_w,
                grid_h,
                allowed_slots,
                durability: inst.durability,
                max_durability: inst.max_durability,
                quantity: inst.quantity,
                ammo_type: def.map(|d| d.ammo_type.clone()),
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
                pierce_dmg: def.map(|d| d.pierce_bonus),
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

pub(crate) fn cloak_visual_from_inst(
    inst: &ItemInstance,
    reg: &ContentRegistry,
) -> Option<EquippedVisualPiece> {
    let def = reg.accessories.get(inst.def_id())?;
    if def.slot_kind != AccessoryKind::Cloak {
        return None;
    }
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

            let incoming_attack = if a.is_alive() && a.can_active_guard(reg) {
                state
                    .actors
                    .iter()
                    .filter(|attacker| attacker.is_alive() && attacker.is_hostile_to(a))
                    .filter_map(|attacker| {
                        let pending = attacker.pending_attack.as_ref()?;
                        (!pending.resolved
                            && pending.impact_tick > state.world_tick
                            && pending.target_ids.contains(&a.id))
                        .then(|| (pending.impact_tick, attacker.footprint.center_f32()))
                    })
                    .min_by_key(|(impact_tick, _)| *impact_tick)
            } else {
                None
            };
            let auto_guarding = incoming_attack.is_some() && a.is_idle_at(state.world_tick);
            let guarding = auto_guarding;
            let (action_kind, action_start_tick, action_end_tick, action_target) = if auto_guarding
            {
                let (impact_tick, target) = incoming_attack.expect("incoming attack exists");
                (
                    ActorActionKind::Guard,
                    state.world_tick,
                    impact_tick.saturating_add(1),
                    Some(target),
                )
            } else {
                (
                    a.action_kind,
                    a.action_start_tick,
                    a.action_end_tick,
                    a.action_target,
                )
            };
            let anim_state = if !a.is_alive() {
                "dead".to_string()
            } else if a.telegraph.is_some() {
                "windup".to_string()
            } else if a.is_staggered_at(state.world_tick) {
                "staggered".to_string()
            } else if auto_guarding {
                "guard".to_string()
            } else if a
                .last_attack_tick
                .is_some_and(|t| state.world_tick.saturating_sub(t) <= 135)
            {
                "attack".to_string()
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

            let mut visual_armour: Vec<EquippedVisualPiece> = a
                .equipment
                .armour
                .values()
                .filter_map(|inst| armour_visual_from_inst(inst, reg))
                .collect();

            let mut visual_cloak = a
                .equipment
                .accessories
                .get(&AccessorySlot::Cloak)
                .and_then(|inst| cloak_visual_from_inst(inst, reg));

            // Preserve corpse visual armour/cloak after equipment has been dropped as loot
            if !a.is_alive() && visual_armour.is_empty() && !a.corpse_armour_visuals.is_empty() {
                for (zone_opt, def_id, mat_id) in &a.corpse_armour_visuals {
                    let mat = reg.materials.get(mat_id);
                    if let Some(_z) = zone_opt {
                        if let Some(def) = reg.armour.get(def_id) {
                            visual_armour.push(EquippedVisualPiece {
                                zone: Some(def.zone),
                                armour_class: def.armour_class,
                                silhouette: def.silhouette.clone(),
                                color_rgb: mat.map(|m| m.color_rgb).unwrap_or([160, 165, 175]),
                                trim_rgb: mat.map(|m| m.trim_rgb).unwrap_or([110, 95, 78]),
                                metalness: mat.map(|m| m.metalness).unwrap_or(0.0),
                                roughness: mat.map(|m| m.roughness).unwrap_or(0.7),
                            });
                        }
                    } else if visual_cloak.is_none() {
                        if let Some(def) = reg.accessories.get(def_id) {
                            if def.slot_kind == AccessoryKind::Cloak {
                                visual_cloak = Some(EquippedVisualPiece {
                                    zone: None,
                                    armour_class: ArmourClass::Padded,
                                    silhouette: def.silhouette.clone(),
                                    color_rgb: mat.map(|m| m.color_rgb).unwrap_or([122, 94, 72]),
                                    trim_rgb: mat.map(|m| m.trim_rgb).unwrap_or([205, 168, 92]),
                                    metalness: mat.map(|m| m.metalness).unwrap_or(0.0),
                                    roughness: mat.map(|m| m.roughness).unwrap_or(0.9),
                                });
                            }
                        }
                    }
                }
            }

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

            let quest_marker = if a.is_friendly_npc() {
                let cur_site_id = state
                    .world
                    .as_ref()
                    .and_then(|w| w.site_at(w.current_cell))
                    .map(|s| s.id);
                let mut marker: Option<String> = None;
                for q in state.all_quest_defs(reg) {
                    let st = state.quest_status(&q.id);
                    let ready = state.is_quest_ready_to_turn_in(&q.id, reg);
                    if let Some(QuestObjective::TalkToSiteNpc { site_id, npc_role }) = &q.objective {
                        if st == QuestStatus::Active
                            && Some(*site_id) == cur_site_id
                            && npc_role == &a.role
                        {
                            marker = Some("ready".to_string());
                            break;
                        }
                    }
                    let giver_here = q.source_site_id.is_none() || q.source_site_id == cur_site_id;
                    if giver_here && q.giver_role == a.role {
                        if st != QuestStatus::Completed && ready {
                            marker = Some("ready".to_string());
                            break;
                        } else if st == QuestStatus::NotStarted {
                            marker = Some("available".to_string());
                        } else if st == QuestStatus::Active && marker.is_none() {
                            marker = Some("active".to_string());
                        }
                    }
                }
                marker
            } else {
                None
            };

            ActorView {
                id: a.id,
                name: a.name.clone(),
                role: a.role.clone(),
                faction: a.faction.clone(),
                color_hex: a.color_hex.clone(),
                is_player: a.is_player,
                is_friendly_npc: a.is_friendly_npc(),
                dialogue_id: a.dialogue_id.clone(),
                quest_marker,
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
                guarding,
                light_level,
                light_radius: a.light_radius(reg),
                model_id: a.model_id.clone(),
                model_scale: a.model_scale,
                mass_kg: a.mass_kg,
                death_info: a.death_info.clone(),
                palette_overrides: a.palette_overrides.clone(),
                visual_armour,
                visual_cloak,
                visual_main_hand,
                visual_off_hand,
                staggered: a.is_staggered_at(state.world_tick),
                bleed_turns: a.bleed_turns,
                weapon_reach: a.weapon_reach(reg),
                weapon_is_ranged: a
                    .equipment
                    .main_weapon_def(reg)
                    .is_some_and(|w| w.is_ranged),
                ammo_count: a
                    .equipment
                    .main_weapon_def(reg)
                    .and_then(|w| w.ammo_type.as_deref())
                    .map(|at| a.ammo_count_for_type(at, reg)),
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
                action_start_tick,
                action_end_tick,
                action_kind,
                action_from: a.action_from,
                action_target,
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

    let zone_id = match state.zone_id {
        ZoneId::Village => "Village".to_string(),
        ZoneId::Keep => "Keep".to_string(),
        ZoneId::Frontier => "Frontier".to_string(),
        ZoneId::World => "World".to_string(),
    };
    let static_meshes = match state.zone_id {
        ZoneId::Village => build_village_static_meshes(),
        ZoneId::Keep | ZoneId::Frontier | ZoneId::World => Vec::new(),
    };

    let active_dialogue = state.active_dialogue.as_ref().and_then(|active| {
        let dlg = state.get_dialogue_def(&active.dialogue_id, reg)?;
        let node = dlg.find_node(&active.node_id)?;
        let speaker_name = state
            .actors
            .iter()
            .find(|a| a.id == active.npc_id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| dlg.speaker_title.clone());
        let choices = state
            .visible_choices_for_active_dialogue(reg)
            .into_iter()
            .map(|ch| DialogueChoiceView {
                id: ch.id.clone(),
                label: ch.label.clone(),
            })
            .collect();
        Some(ActiveDialogueView {
            npc_id: active.npc_id,
            speaker_name,
            speaker_title: dlg.speaker_title.clone(),
            node_id: node.id.clone(),
            text: node.text.clone(),
            choices,
        })
    });

    let all_quests = state.all_quest_defs(reg);
    let quests: Vec<QuestView> = all_quests
        .iter()
        .map(|q| {
            let st = state.quest_status(&q.id);
            let ready = state.is_quest_ready_to_turn_in(&q.id, reg);
            let status_str = match st {
                QuestStatus::NotStarted => "NotStarted",
                QuestStatus::Active => {
                    if ready {
                        "Ready"
                    } else {
                        "Active"
                    }
                }
                QuestStatus::Completed => "Completed",
            };
            let summary = match st {
                QuestStatus::NotStarted => q.summary_active.clone(),
                QuestStatus::Active => {
                    if ready {
                        q.summary_ready.clone()
                    } else {
                        q.summary_active.clone()
                    }
                }
                QuestStatus::Completed => q.summary_completed.clone(),
            };
            QuestView {
                id: q.id.clone(),
                title: q.title.clone(),
                status: status_str.to_string(),
                ready_to_turn_in: ready,
                summary,
                target_item_id: q.target_item_id.clone(),
                source_site_id: q.source_site_id,
                target_site_id: q.target_site_id,
            }
        })
        .collect();

    let world_map = state.world.as_ref().map(|world| {
        let p_fp = state.player().map(|p| (p.footprint.x, p.footprint.y)).unwrap_or((0, 0));
        let global = world.current_cell.to_global(p_fp.0, p_fp.1, world.chunk_size);
        let site_marker = |sid: u32| -> Option<String> {
            let mut m: Option<String> = None;
            for q in &all_quests {
                let st = state.quest_status(&q.id);
                let ready = state.is_quest_ready_to_turn_in(&q.id, reg);
                if st != QuestStatus::Completed && ready && q.source_site_id == Some(sid) {
                    return Some("ready".to_string());
                }
                if st == QuestStatus::Active && q.target_site_id == Some(sid) {
                    m = Some("active".to_string());
                } else if st == QuestStatus::NotStarted
                    && q.source_site_id == Some(sid)
                    && m.is_none()
                {
                    m = Some("available".to_string());
                }
            }
            m
        };
        let cells = world
            .cells
            .iter()
            .map(|c| {
                let site = c.site_id.and_then(|sid| world.site(sid));
                MacroCellView {
                    x: c.coord.x,
                    y: c.coord.y,
                    terrain: c.terrain.label().to_string(),
                    road_mask: c.road_mask,
                    site_id: c.site_id,
                    site_kind: site.map(|s| match s.kind {
                        SiteKind::Village => "Village".to_string(),
                        SiteKind::Dungeon => "Dungeon".to_string(),
                    }),
                    site_name: site.map(|s| s.name.clone()),
                    danger_band: c.danger_band,
                    discovered: c.discovered,
                    visited: c.visited,
                    quest_marker: c.site_id.and_then(site_marker),
                }
            })
            .collect();
        let sites = world
            .sites
            .iter()
            .map(|s| WorldSiteSummary {
                id: s.id,
                kind: match s.kind {
                    SiteKind::Village => "Village".to_string(),
                    SiteKind::Dungeon => "Dungeon".to_string(),
                },
                name: s.name.clone(),
                x: s.coord.x,
                y: s.coord.y,
                danger_band: s.danger_band,
                visited: world.cell(s.coord).is_some_and(|c| c.visited),
                quest_marker: site_marker(s.id),
            })
            .collect();
        WorldMapView {
            width: world.width,
            height: world.height,
            chunk_size: world.chunk_size,
            current_x: world.current_cell.x,
            current_y: world.current_cell.y,
            global_x: global.x,
            global_y: global.y,
            cells,
            sites,
        }
    });

    GameView {
        seed: state.seed,
        turn: state.turn,
        world_tick: state.world_tick,
        world_time_secs: format!("{:.2}s", state.world_tick as f64 / 100.0),
        last_action_ticks: state.last_action_ticks,
        state_hash: format!("{:016x}", state_hash(state)),
        player_alive: state.player().is_some_and(|p| p.is_alive()),
        zone_id,
        is_outdoor: state.is_outdoor,
        width: state.grid.width,
        height: state.grid.height,
        tiles,
        building_ids: state.grid.building_ids.clone(),
        surface_tags: state.grid.surfaces.clone(),
        portals: state.portals.clone(),
        static_meshes,
        visible: state.visible.clone(),
        explored: state.explored.clone(),
        actors,
        ground_items,
        decals,
        props: state.props.clone(),
        initiative_queue,
        active_dialogue,
        quests,
        world_map,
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

    let initial_zone = initial_state.zone_id;
    let forge = Arc::new(Mutex::new(ForgeRuntime::from_data_dir(&data_dir)));
    let shared = Arc::new(Mutex::new(ServerState {
        data_dir,
        registry,
        game: initial_state,
        initial_zone,
    }));

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let st = Arc::clone(&shared);
                let fg = Arc::clone(&forge);
                thread::spawn(move || {
                    let _ = handle_client(stream, st, fg);
                });
            }
            Err(err) => eprintln!("Accept error: {err}"),
        }
    }
    Ok(())
}

fn handle_client(
    mut stream: TcpStream,
    shared: Arc<Mutex<ServerState>>,
    forge: Arc<Mutex<ForgeRuntime>>,
) -> io::Result<()> {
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
        ("GET", "/quaternius_loader.js") => write_response(
            &mut stream,
            200,
            "application/javascript; charset=utf-8",
            QUATERNIUS_LOADER_JS.as_bytes(),
        ),
        ("GET", "/swordplay_solver.js") => write_response(
            &mut stream,
            200,
            "application/javascript; charset=utf-8",
            SWORDPLAY_SOLVER_JS.as_bytes(),
        ),
        ("GET", "/cannon-es.js") => write_response(
            &mut stream,
            200,
            "application/javascript; charset=utf-8",
            CANNON_ES_JS.as_bytes(),
        ),
        ("GET", "/ragdoll_physics.js") => write_response(
            &mut stream,
            200,
            "application/javascript; charset=utf-8",
            RAGDOLL_PHYSICS_JS.as_bytes(),
        ),
        ("GET", "/api/forge/config") => {
            let json = {
                let guard = forge.lock().unwrap();
                serde_json::to_vec(guard.config()).unwrap()
            };
            write_response(&mut stream, 200, "application/json", &json)
        }
        ("POST", "/api/forge/compile") => {
            let parsed: Result<forge_schema::CreatureSpec, _> = serde_json::from_slice(&body);
            match parsed {
                Ok(spec) => {
                    let res = {
                        let mut guard = forge.lock().unwrap();
                        guard.compile_dynamic_creature(&spec)
                    };
                    match res {
                        Ok((hash, glb, clips)) => {
                            let resp = serde_json::json!({
                                "id": format!("gen_{hash}"),
                                "url": format!("/api/forge/gen/{hash}.glb"),
                                "bytes": glb.len(),
                                "clips": clips,
                            });
                            let bytes = serde_json::to_vec(&resp).unwrap();
                            write_response(&mut stream, 200, "application/json", &bytes)
                        }
                        Err(err) => {
                            let msg = serde_json::json!({ "error": err }).to_string();
                            write_response(&mut stream, 400, "application/json", msg.as_bytes())
                        }
                    }
                }
                Err(err) => {
                    let msg = serde_json::json!({ "error": err.to_string() }).to_string();
                    write_response(&mut stream, 400, "application/json", msg.as_bytes())
                }
            }
        }
        ("GET", p) if p.starts_with("/api/forge/creature/") && p.ends_with(".glb") => {
            let id = &p["/api/forge/creature/".len()..p.len() - 4];
            let res = {
                let mut guard = forge.lock().unwrap();
                guard.compile_creature_recipe(id)
            };
            match res {
                Ok(bytes) => write_response(&mut stream, 200, "model/gltf-binary", &bytes),
                Err(err) => write_response(&mut stream, 404, "text/plain", err.as_bytes()),
            }
        }
        ("GET", p) if p.starts_with("/api/forge/item/") && p.ends_with(".glb") => {
            let id = &p["/api/forge/item/".len()..p.len() - 4];
            let res = {
                let mut guard = forge.lock().unwrap();
                guard.compile_item_recipe(id)
            };
            match res {
                Ok(bytes) => write_response(&mut stream, 200, "model/gltf-binary", &bytes),
                Err(err) => write_response(&mut stream, 404, "text/plain", err.as_bytes()),
            }
        }
        ("GET", p) if p.starts_with("/api/forge/gen/") && p.ends_with(".glb") => {
            let hash = &p["/api/forge/gen/".len()..p.len() - 4];
            let bytes_opt = {
                let guard = forge.lock().unwrap();
                guard.get_dynamic_glb(hash)
            };
            match bytes_opt {
                Some(bytes) => write_response(&mut stream, 200, "model/gltf-binary", &bytes),
                None => write_response(&mut stream, 404, "text/plain", b"Not Found"),
            }
        }
        ("GET", p) if p.starts_with("/assets/quaternius/") => {
            let rel_raw = &p["/assets/quaternius/".len()..];
            let rel = rel_raw.replace("%20", " ");
            if rel.is_empty() || rel.starts_with('/') || rel.contains("..") || rel.contains('\\') {
                return write_response(&mut stream, 404, "text/plain", b"Not Found");
            }
            let data_dir = {
                let guard = shared.lock().unwrap();
                guard.data_dir.clone()
            };
            let candidate_root = data_dir
                .parent()
                .unwrap_or_else(|| std::path::Path::new("."))
                .join("assets")
                .join("quaternius");
            let assets_root = if candidate_root.is_dir() {
                candidate_root
            } else {
                PathBuf::from("assets/quaternius")
            };
            let Ok(canon_root) = std::fs::canonicalize(&assets_root) else {
                return write_response(&mut stream, 404, "text/plain", b"Not Found");
            };
            let Ok(canon_target) = std::fs::canonicalize(canon_root.join(&rel)) else {
                return write_response(&mut stream, 404, "text/plain", b"Not Found");
            };
            if !canon_target.starts_with(&canon_root) || !canon_target.is_file() {
                return write_response(&mut stream, 404, "text/plain", b"Not Found");
            }
            let Ok(bytes) = std::fs::read(&canon_target) else {
                return write_response(&mut stream, 404, "text/plain", b"Not Found");
            };
            let ext = canon_target
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let mime = match ext.as_str() {
                "gltf" => "model/gltf+json",
                "glb" => "model/gltf-binary",
                "bin" => "application/octet-stream",
                "png" => "image/png",
                "jpg" | "jpeg" => "image/jpeg",
                "json" => "application/json",
                _ => "application/octet-stream",
            };
            write_response(&mut stream, 200, mime, &bytes)
        }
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
            let new_game_res = match guard.initial_zone {
                ZoneId::Keep => GameState::new_watchtower(new_seed, &guard.registry),
                ZoneId::Village => GameState::new_village(new_seed, &guard.registry),
                ZoneId::Frontier => GameState::new_frontier(new_seed, &guard.registry),
                ZoneId::World => GameState::new_world(new_seed, &guard.registry),
            };
            match new_game_res {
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
        assert!(!json.contains("combat_decision"));
        assert!(json.contains("\"guarding\":false"));

        let act: PlayerAction = serde_json::from_str(r#"{"type":"Move","dx":1,"dy":0}"#).unwrap();
        assert!(matches!(act, PlayerAction::Move { dx: 1, dy: 0 }));
        assert!(serde_json::from_str::<PlayerAction>(r#"{"type":"Guard"}"#).is_err());
        assert!(serde_json::from_str::<PlayerAction>(r#"{"type":"Dodge"}"#).is_err());
        assert!(
            serde_json::from_str::<PlayerAction>(r#"{"type":"SwitchStance","stance_id":"balanced"}"#)
                .is_err()
        );
    }

    #[test]
    fn test_idle_player_guards_visually_during_incoming_windup() {
        let reg = ContentRegistry::load_from_dir(&test_data_dir()).unwrap();
        let mut state = GameState::new_watchtower(42, &reg).unwrap();
        let bandit_id = state
            .actors
            .iter()
            .find(|actor| actor.role == "skirmisher")
            .unwrap()
            .id;
        for actor in &mut state.actors {
            if !actor.is_player && actor.id != bandit_id {
                actor.hp = 0;
            }
        }
        let player_id = state.player().unwrap().id;
        state.actors[0].footprint = rpg_core::grid::Footprint::new(28, 23, 2, 2);
        let bandit = state
            .actors
            .iter_mut()
            .find(|actor| actor.id == bandit_id)
            .unwrap();
        bandit.footprint = rpg_core::grid::Footprint::new(30, 23, 2, 2);
        bandit.facing = (-1, 0);
        bandit.pending_attack = Some(rpg_core::actor::PendingAttack {
            attack_id: 1,
            target_ids: vec![player_id],
            start_tick: state.world_tick,
            impact_tick: state.world_tick + 40,
            end_tick: state.world_tick + 60,
            resolved: false,
            weapon_def_id: "test_weapon".into(),
            stance_id: bandit.stance_id.clone(),
            flanking: false,
            outcome_tag: None,
            ammo_def_id: None,
        });
        state.recompute_fov();

        let view = build_game_view(&state, &reg);
        let player = view.actors.iter().find(|actor| actor.is_player).unwrap();
        assert_eq!(player.anim_state, "guard");
        assert_eq!(player.action_kind, ActorActionKind::Guard);
        assert!(player.guarding);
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
        let mut droppable_styles = std::collections::BTreeSet::new();
        for w in reg.weapons.values() {
            if w.droppable && w.hand_slot != rpg_core::items::HandSlot::OffHand {
                droppable_styles.insert(w.attack_style.as_str());
            }
        }
        for style in droppable_styles {
            assert!(
                resp.presets
                    .iter()
                    .any(|p| p.attack_style.as_deref() == Some(style)),
                "no lab preset for {style}"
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
    fn test_lab_gear_catalog_and_preset_slots() {
        let dir = test_data_dir();
        let reg = ContentRegistry::load_from_dir(&dir).unwrap();
        let resp = models::build_lab_gear_response(&dir, &reg).unwrap();
        assert_eq!(resp.catalog.weapons.len(), reg.weapons.len());
        assert_eq!(resp.catalog.armour.len(), reg.armour.len());
        assert_eq!(resp.catalog.accessories.len(), reg.accessories.len());
        assert_eq!(resp.catalog.materials.len(), reg.materials.len());

        for acc in &resp.catalog.accessories {
            if acc.slot_kind == "Cloak" {
                assert!(acc.visual.is_some(), "cloak '{}' missing visual", acc.id);
            } else {
                assert!(
                    acc.visual.is_none(),
                    "non-cloak '{}' should not have cloak visual",
                    acc.id
                );
            }
        }

        let sword_shield = resp
            .presets
            .iter()
            .find(|p| p.id == "sword_shield")
            .expect("sword_shield preset");
        assert_eq!(
            sword_shield.slots.main_hand.as_deref(),
            Some("arming_sword")
        );
        assert_eq!(
            sword_shield.slots.off_hand.as_deref(),
            Some("heater_shield")
        );
        assert!(sword_shield.slots.head.is_some());
        assert!(sword_shield.slots.torso.is_some());
        assert!(sword_shield.slots.hands.is_some());
        assert!(sword_shield.slots.legs.is_some());
        assert!(sword_shield.slots.feet.is_some());

        let unarmed = resp
            .presets
            .iter()
            .find(|p| p.id == "unarmed")
            .expect("unarmed preset");
        assert!(unarmed.slots.main_hand.is_none());
        assert!(unarmed.slots.off_hand.is_none());
        assert!(unarmed.slots.head.is_none());
        assert!(unarmed.slots.torso.is_none());

        let axe = resp
            .catalog
            .weapons
            .iter()
            .find(|w| w.id == "battle_axe")
            .expect("battle_axe in catalog");
        assert_eq!(axe.visual_1h.attack_style, "slash_1h");
        assert!(axe.droppable);
    }

    #[test]
    fn test_attack_style_resolves_for_occupied_off_hand() {
        let dir = test_data_dir();
        let reg = ContentRegistry::load_from_dir(&dir).unwrap();
        let club = reg.instantiate_weapon(1, "ogre_greatclub", None).unwrap();
        let two = weapon_visual_from_inst(&club, &reg, false).unwrap();
        let one = weapon_visual_from_inst(&club, &reg, true).unwrap();
        assert_eq!(two.attack_style(), "bludgeon_2h");
        assert_eq!(one.attack_style(), "bludgeon_1h");
        let state = GameState::new_watchtower(42, &reg).unwrap();
        let view = serde_json::to_value(build_game_view(&state, &reg)).unwrap();
        let spider = view["actors"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["role"] == "spider_knight")
            .unwrap();
        assert_eq!(spider["attack_style"], "slash_1h");
        assert_eq!(spider["visual_main_hand"]["attack_style"], "slash_1h");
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
        assert!(MODEL_LAB_HTML.contains("equipBar"));
        assert!(MODEL_LAB_HTML.contains("equippedSlots"));
        assert!(MODEL_LAB_HTML.contains("slotMainHand"));
        assert!(MODEL_LAB_HTML.contains("slotOffHand"));
        assert!(MODEL_LAB_HTML.contains("slotHead"));
        assert!(MODEL_LAB_HTML.contains("slotTorso"));
        assert!(MODEL_LAB_HTML.contains("slotHands"));
        assert!(MODEL_LAB_HTML.contains("slotLegs"));
        assert!(MODEL_LAB_HTML.contains("slotFeet"));
        assert!(MODEL_LAB_HTML.contains("slotCloak"));
        assert!(MODEL_LAB_HTML.contains("slotMaterial"));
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
        assert!(!CANNON_ES_JS.is_empty());
        assert!(!RAGDOLL_PHYSICS_JS.is_empty());
        assert!(!SWORDPLAY_SOLVER_JS.is_empty());
        assert!(SPRITE_BAKER_JS.contains("resolveActorSwordplaySpec"));
        assert!(CLIENT_HTML.contains("/cannon-es.js"));
        assert!(CLIENT_HTML.contains("/ragdoll_physics.js"));
        assert!(CLIENT_HTML.contains("/swordplay_solver.js"));
        assert!(CLIENT_HTML.contains("getOrRollStrikeZone"));
    }

    #[test]
    fn test_game_view_keeps_persistent_corpses_with_death_info() {
        let reg = ContentRegistry::load_from_dir(&test_data_dir()).unwrap();
        let mut state = GameState::new_watchtower(42, &reg).unwrap();
        let cap_id = state
            .actors
            .iter()
            .find(|a| a.role == "captain")
            .unwrap()
            .id;
        state.actors[0].footprint = rpg_core::grid::Footprint::new(28, 23, 2, 2);
        if let Some(cap) = state.actors.iter_mut().find(|a| a.id == cap_id) {
            cap.hp = 1;
            cap.facing = (1, 0);
        }
        step_action(&mut state, &reg, PlayerAction::Attack { target_id: cap_id });
        let view = build_game_view(&state, &reg);
        let corpse = view
            .actors
            .iter()
            .find(|a| a.id == cap_id)
            .expect("slain enemy must remain in GameView as a persistent corpse");
        assert!(!corpse.alive);
        assert_eq!(corpse.anim_state, "dead");
        assert!(corpse.mass_kg > 0.0);
        assert!(corpse.death_info.is_some());
        assert!(corpse.visual_main_hand.is_none());
        assert!(
            !corpse.visual_armour.is_empty(),
            "corpse view retains visual armour snapshot while loot is on the floor"
        );
    }

    #[test]
    fn test_village_static_meshes_exist_with_valid_uris() {
        let dir = test_data_dir();
        let workspace = dir.parent().expect("workspace root");
        let placements = build_village_static_meshes();
        assert!(!placements.is_empty());
        let mut checked = std::collections::BTreeSet::new();
        for m in &placements {
            let rel = m
                .url
                .strip_prefix("/assets/quaternius/")
                .expect("static mesh url must be under /assets/quaternius/");
            if !checked.insert(rel.to_string()) {
                continue;
            }
            let gltf_path = workspace.join("assets/quaternius").join(rel);
            assert!(gltf_path.is_file(), "missing gltf {}", gltf_path.display());
            let gltf: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&gltf_path).unwrap()).unwrap();
            let parent = gltf_path.parent().unwrap();
            for buf in gltf["buffers"].as_array().into_iter().flatten() {
                if let Some(uri) = buf["uri"].as_str() {
                    if !uri.starts_with("data:") {
                        let decoded = uri.replace("%20", " ");
                        assert!(
                            parent.join(&decoded).is_file(),
                            "missing buffer {decoded} for {}",
                            gltf_path.display()
                        );
                    }
                }
            }
            for img in gltf["images"].as_array().into_iter().flatten() {
                if let Some(uri) = img["uri"].as_str() {
                    if !uri.starts_with("data:") {
                        let decoded = uri.replace("%20", " ");
                        assert!(
                            parent.join(&decoded).is_file(),
                            "missing image {decoded} for {}",
                            gltf_path.display()
                        );
                    }
                }
            }
        }
    }
}
