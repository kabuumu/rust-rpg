use std::collections::BTreeMap;

use rpg_core::actor::ActorActionKind;
use rpg_core::equipment::{AccessorySlot, Equipment};
use rpg_core::grid::TileKind;
use rpg_core::items::{
    AccessoryTotals, ArmourClass, EquipSocket, HitZone, ItemInstance, ItemKind, StanceDef,
};
use rpg_core::model_schema::DungeonPropPlacement;
use rpg_core::magic::{
    compute_school_backlash, compute_spell_damage, compute_spell_damage_at_distance,
    compute_spell_tiles_scaled, distance_attenuation_multipliers,
};
use rpg_core::{
    can_backstab_target, cha_buy_pct, cha_sell_pct, compute_buy_price,
    compute_enemy_hearing_range, compute_enemy_vision_cone_with_props, compute_sell_price,
    merchant_catalog_items, preview_action, state_hash, AccessoryKind, ActionPreview, AlertState,
    CharacterCreationSpec, ContentRegistry, DeathInfo, DialogueEffect, Disposition, DoorState,
    GameEvent, GameState, InitiativeEntry, PaperdollSlot, PlayerAction, PlaythroughTelemetry,
    QuestObjective, QuestStatus, SiteKind, SkillKind, VictorySummary, ZoneId, ZonePortal,
    PatronEffectKind,
    VILLAGE_HEALER_BASE_COST,
};
use serde::Serialize;

#[derive(Serialize)]
pub struct StarterWeaponView {
    pub id: String,
    pub name: String,
    pub short_label: String,
    pub trait_hint: String,
    pub is_ranged: bool,
    pub hand_slot: String,
}

#[derive(Serialize)]
pub struct ActionResponse {
    pub prev_world_tick: u64,
    pub state: GameView,
    pub events: Vec<GameEvent>,
}

#[derive(Serialize)]
pub struct ItemView {
    pub instance_id: u64,
    pub def_id: String,
    pub name: String,
    pub description: String,
    pub kind: String,
    pub material_id: String,
    pub material_name: String,
    pub color_hex: String,
    pub color_rgb: [u8; 3],
    pub trim_rgb: [u8; 3],
    pub metalness: f32,
    pub roughness: f32,
    pub silhouette: String,
    pub icon_model_id: String,
    pub grid_w: u8,
    pub grid_h: u8,
    pub allowed_slots: Vec<PaperdollSlot>,
    pub durability: i32,
    pub max_durability: i32,
    pub quantity: u32,
    pub ammo_type: Option<String>,
    pub weight_g: u32,
    pub equip_ticks: u32,
    pub zone: Option<HitZone>,
    pub armour_class: Option<ArmourClass>,
    pub blunt_transmission: Option<f32>,
    pub slot_kind: Option<String>,
    pub mods: Option<AccessoryTotals>,
    pub hand_slot: Option<String>,
    pub reach_tiles: Option<u32>,
    pub slash_dmg: Option<i32>,
    pub pierce_dmg: Option<i32>,
    pub blunt_dmg: Option<i32>,
    pub is_ranged: Option<bool>,
    pub heal_hp: Option<i32>,
    pub restore_stamina: Option<i32>,
    pub stops_bleeding: Option<bool>,
    pub use_ticks: Option<u32>,
    pub slash_res: Option<f32>,
    pub pierce_res: Option<f32>,
    pub blunt_res: Option<f32>,
    pub coverage: Option<u32>,
    pub base_value: u32,
    pub buy_price: u32,
    pub sell_price: u32,
    pub min_strength: u8,
    pub owner_id: Option<u64>,
}

#[derive(Serialize)]
pub struct ShopItemView {
    pub item: ItemView,
    pub base_value: u32,
    pub buy_price: u32,
    pub is_physical: bool,
    pub min_strength: u8,
}

#[derive(Serialize)]
pub struct ZoneView {
    pub zone: HitZone,
    pub item_name: Option<String>,
    pub armour_class: Option<ArmourClass>,
    pub slash_res: f32,
    pub pierce_res: f32,
    pub blunt_res: f32,
    pub coverage: f32,
    pub blunt_transmission: f32,
}

#[derive(Serialize)]
pub struct EquipmentView {
    pub main_hand: Option<ItemView>,
    pub off_hand: Option<ItemView>,
    pub armour_pieces: Vec<ItemView>,
    pub cloak: Option<ItemView>,
    pub neck: Option<ItemView>,
    pub belt: Option<ItemView>,
    pub ring_left: Option<ItemView>,
    pub ring_right: Option<ItemView>,
    pub focus: Option<ItemView>,
    pub zone_summaries: Vec<ZoneView>,
    pub accessory_totals: AccessoryTotals,
    pub speed_penalty: i32,
    pub total_weight_g: u32,
    pub encumbrance: String,
    pub noise: i32,
    pub arcane_interference: f32,
}

#[derive(Serialize)]
pub struct EquippedVisualPiece {
    pub zone: Option<HitZone>,
    pub armour_class: ArmourClass,
    pub silhouette: String,
    pub color_rgb: [u8; 3],
    pub trim_rgb: [u8; 3],
    pub metalness: f32,
    pub roughness: f32,
}

#[derive(Serialize)]
pub struct WeaponVisual {
    pub hand_slot: String,
    pub attack_style: String,
    pub silhouette: String,
    pub icon_model_id: String,
    pub color_rgb: [u8; 3],
    pub trim_rgb: [u8; 3],
    pub metalness: f32,
    pub roughness: f32,
    pub visual_length: f32,
}

#[derive(Serialize)]
pub struct ActorView {
    pub id: u64,
    pub name: String,
    pub role: String,
    pub faction: String,
    pub color_hex: String,
    pub is_player: bool,
    pub is_friendly_npc: bool,
    pub attackable_by_player: bool,
    pub can_parley: bool,
    pub backstab_eligible: bool,
    pub challenged_player: bool,
    pub patrol_waypoints: Vec<(i32, i32)>,
    pub disposition: String,
    pub alert_state: String,
    pub stealth_active: bool,
    pub vision_cone_tiles: Vec<(i32, i32)>,
    pub hearing_range_tiles: Vec<(i32, i32)>,
    pub dialogue_id: Option<String>,
    pub quest_marker: Option<String>,
    pub alive: bool,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub facing: (i32, i32),
    pub hp: i32,
    pub max_hp: i32,
    pub stamina: i32,
    pub max_stamina: i32,
    pub gold: u32,
    pub raw_strength: u8,
    pub is_merchant: bool,
    pub service_revoked: bool,
    pub shop_items: Vec<ShopItemView>,
    pub stance_id: String,
    pub stance_name: String,
    pub stance_pose: String,
    pub anim_state: String,
    pub guarding: bool,
    pub light_level: f32,
    pub light_radius: f32,
    pub model_id: String,
    pub model_scale: f32,
    pub mass_kg: f32,
    pub death_info: Option<DeathInfo>,
    pub palette_overrides: BTreeMap<String, [u8; 3]>,
    pub visual_armour: Vec<EquippedVisualPiece>,
    pub visual_cloak: Option<EquippedVisualPiece>,
    pub visual_main_hand: Option<WeaponVisual>,
    pub visual_off_hand: Option<WeaponVisual>,
    pub staggered: bool,
    pub bleed_turns: u32,
    pub weapon_reach: u32,
    pub weapon_is_ranged: bool,
    pub ammo_count: Option<u32>,
    pub weapon_silhouette: Option<String>,
    pub attack_style: Option<String>,
    pub action_start_tick: u64,
    pub action_end_tick: u64,
    pub action_kind: ActorActionKind,
    pub action_from: Option<(i32, i32)>,
    pub action_target: Option<(f32, f32)>,
    pub base_speed: u32,
    pub effective_speed: u32,
    pub armour_speed_penalty: i32,
    pub move_cost_ticks: u64,
    pub attack_cost_ticks: u64,
    pub wait_cost_ticks: u64,
    pub next_act_tick: u64,
    pub ticks_until_act: u64,
    pub telegraph_tiles: Vec<(i32, i32)>,
    pub telegraph_name: Option<String>,
    pub telegraph_ticks_until: Option<u64>,
    pub telegraph_shape: Option<String>,
    pub telegraph_push_dir: Option<(i32, i32)>,
    pub channeling: bool,
    pub channeling_tier: u8,
    pub channeling_color: Option<String>,
    pub telegraph_push_tiles: u32,
    pub equipment: EquipmentView,
    pub inventory: Vec<ItemView>,
    pub inventory_grid: InventoryGridView,
    pub paperdoll_profile: PaperdollProfileView,
}

#[derive(Serialize)]
pub struct GridPlacementView {
    pub x: u8,
    pub y: u8,
    pub w: u8,
    pub h: u8,
    pub item: ItemView,
}

#[derive(Serialize)]
pub struct InventoryGridView {
    pub width: u8,
    pub height: u8,
    pub placements: Vec<GridPlacementView>,
}

#[derive(Serialize)]
pub struct PaperdollProfileView {
    pub model_id: String,
    pub available_zones: Vec<HitZone>,
    pub available_sockets: Vec<EquipSocket>,
}

#[derive(Serialize)]
pub struct GroundItemView {
    pub x: i32,
    pub y: i32,
    pub item: ItemView,
}

#[derive(Serialize)]
pub struct DecalView {
    pub x: i32,
    pub y: i32,
    pub kind: String,
}

#[derive(Serialize)]
pub struct StaticMeshPlacement {
    pub url: String,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub rot_y_deg: f32,
    pub scale: [f32; 3],
    pub ground_to_y: Option<f32>,
    pub building_id: Option<u16>,
    pub cutaway_role: String,
    pub door_id: Option<u32>,
    pub hinge_swing_deg: f32,
    pub surf_class: f32,
    pub light_rgb: Option<[u8; 3]>,
    pub light_radius: Option<f32>,
    pub light_offset: Option<[f32; 3]>,
}

#[derive(Serialize)]
pub struct DialogueChoiceView {
    pub id: String,
    pub label: String,
    pub skill_check_label: Option<String>,
    pub will_succeed: Option<bool>,
    pub fail_consequence: Option<String>,
    pub gold_cost: Option<u32>,
}

#[derive(Serialize)]
pub struct ActiveDialogueView {
    pub npc_id: u64,
    pub speaker_name: String,
    pub speaker_title: String,
    pub node_id: String,
    pub text: String,
    pub choices: Vec<DialogueChoiceView>,
}

#[derive(Serialize)]
pub struct QuestView {
    pub id: String,
    pub title: String,
    pub status: String,
    pub ready_to_turn_in: bool,
    pub summary: String,
    pub target_item_id: String,
    pub source_site_id: Option<u32>,
    pub target_site_id: Option<u32>,
}

#[derive(Serialize)]
pub struct MacroCellView {
    pub x: i32,
    pub y: i32,
    pub terrain: String,
    pub road_mask: u8,
    pub site_id: Option<u32>,
    pub site_kind: Option<String>,
    pub site_name: Option<String>,
    pub danger_band: u8,
    pub discovered: bool,
    pub visited: bool,
    pub quest_marker: Option<String>,
}

#[derive(Serialize)]
pub struct WorldSiteSummary {
    pub id: u32,
    pub kind: String,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub danger_band: u8,
    pub visited: bool,
    pub quest_marker: Option<String>,
}

#[derive(Serialize)]
pub struct WorldMapView {
    pub width: i32,
    pub height: i32,
    pub chunk_size: u32,
    pub current_x: i32,
    pub current_y: i32,
    pub global_x: i64,
    pub global_y: i64,
    pub cells: Vec<MacroCellView>,
    pub sites: Vec<WorldSiteSummary>,
}

#[derive(Serialize)]
pub struct ArchetypeView {
    pub id: String,
    pub role: String,
    pub name: String,
    pub label: String,
    pub summary: String,
    pub combat_skill: u32,
    pub might_skill: u32,
    pub stealth_skill: u32,
    pub persuasion_skill: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlayerSkillView {
    pub id: String,
    pub label: String,
    pub base_level: u32,
    pub effective_level: u32,
    pub xp: u32,
    pub xp_to_next: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct SpellTierView {
    pub tier: u8,
    pub range: u32,
    pub radius: f32,
    pub damage: i32,
    pub hazard_duration_ticks: u64,
    pub hazard_intensity: u8,
    pub push_tiles: u32,
    pub flame_sweep_range: u32,
    pub can_smash_locked_doors: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SpellView {
    pub id: String,
    pub name: String,
    pub short_label: String,
    pub radial_label: String,
    pub directional_label: String,
    pub description: String,
    pub school_id: String,
    pub shape: String,
    pub kinetic: bool,
    pub skill_label: String,
    pub effective_skill: u32,
    pub safe_tier: u8,
    pub max_reach: u32,
    pub color_hex: String,
    pub glow_color_hex: String,
    pub open_ticks: u32,
    pub open_stamina: i32,
    pub feed_ticks: u32,
    pub feed_stamina: i32,
    pub release_ticks: u32,
    pub cancel_ticks: u32,
    pub max_tier: u8,
    pub tiers: Vec<SpellTierView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChannelingView {
    pub spell_id: String,
    pub spell_name: String,
    pub school_id: String,
    pub radial_label: String,
    pub directional_label: String,
    pub kinetic: bool,
    pub skill_label: String,
    pub effective_skill: u32,
    pub backlash_ignite_feet: bool,
    pub tier: u8,
    pub max_tier: u8,
    pub safe_tier: u8,
    pub base_safe_tier: u8,
    pub overchanneling: bool,
    pub target_x: i32,
    pub target_y: i32,
    pub force_dx: i32,
    pub force_dy: i32,
    pub is_directional: bool,
    pub origin_dist: u32,
    pub shaping_strain: u32,
    pub min_breakthrough_tier: u8,
    pub is_unformed: bool,
    pub blast_tiles: Vec<(i32, i32)>,
    pub next_tier_blast_tiles: Vec<(i32, i32)>,
    pub current_damage: i32,
    pub next_tier_damage: i32,
    pub next_backlash_damage: i32,
    pub next_backlash_stamina: i32,
    pub next_backlash_stagger_ticks: u64,
    pub next_is_rupture: bool,
    pub color_hex: String,
    pub glow_color_hex: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TileHazardView {
    pub x: i32,
    pub y: i32,
    pub hazard_id: String,
    pub name: String,
    pub intensity: u8,
    pub remaining_ticks: u64,
    pub light_radius: f32,
    pub blocks_sight: bool,
    pub color_hex: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SkillMetaView {
    pub id: String,
    pub label: String,
    pub short_label: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct StartingKitView {
    pub id: String,
    pub name: String,
    pub short_label: String,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MagicSchoolView {
    pub id: String,
    pub name: String,
    pub short_label: String,
    pub skill_id: String,
    pub color_hex: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CharacterPresetView {
    pub id: String,
    pub name: String,
    pub short_label: String,
    pub summary: String,
    pub level: u32,
    pub spec: CharacterCreationSpec,
}

#[derive(Debug, Clone, Serialize)]
pub struct CharacterCreationConfigView {
    pub starting_level: u32,
    pub max_starting_level: u32,
    pub starting_skill: u32,
    pub max_skill: u32,
    pub skill_ups_per_level: u32,
    pub default_preset_id: String,
    pub default_kit_id: String,
    pub default_spec: CharacterCreationSpec,
    pub skills: Vec<SkillMetaView>,
    pub kits: Vec<StartingKitView>,
    pub magic_schools: Vec<MagicSchoolView>,
    pub presets: Vec<CharacterPresetView>,
}

#[derive(Serialize)]
pub struct OverworldLocationView {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub kind: String,
    pub x: f32,
    pub y: f32,
    pub landmark_style: String,
    pub description: String,
    pub danger_label: String,
    pub visited: bool,
    pub is_current: bool,
    pub travel_ticks: Option<u64>,
    pub distance_leagues: Option<u32>,
    pub travel_hours_label: Option<String>,
    pub road_name: Option<String>,
    pub route_waypoints: Vec<[f32; 2]>,
}

#[derive(Serialize)]
pub struct OverworldRouteView {
    pub from: String,
    pub to: String,
    pub road_name: String,
    pub distance_leagues: u32,
    pub travel_ticks: u64,
    pub travel_hours_label: String,
    pub waypoints: Vec<[f32; 2]>,
}

#[derive(Serialize)]
pub struct OverworldFeatureView {
    pub kind: String,
    pub label: String,
    pub label_pos: Option<[f32; 2]>,
    pub points: Vec<[f32; 2]>,
}

#[derive(Serialize)]
pub struct OverworldView {
    pub active: bool,
    pub title: String,
    pub subtitle: String,
    pub parchment_seed: u64,
    pub current_location_id: String,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub clock_label: String,
    pub travel_count: u32,
    pub locations: Vec<OverworldLocationView>,
    pub routes: Vec<OverworldRouteView>,
    pub features: Vec<OverworldFeatureView>,
}

#[derive(Serialize)]
pub struct PatronEffectView {
    pub id: String,
    pub patron_id: String,
    pub name: String,
    pub short_badge: String,
    pub kind: String,
    pub color_hex: String,
    pub description: String,
    pub skill_bonuses: BTreeMap<String, i32>,
}

#[derive(Serialize)]
pub struct GameView {
    pub seed: u64,
    pub turn: u64,
    pub world_tick: u64,
    pub world_time_secs: String,
    pub last_action_ticks: u64,
    pub state_hash: String,
    pub player_alive: bool,
    pub zone_id: String,
    pub run_origin: String,
    pub player_gold: u32,
    pub player_buy_pct: u32,
    pub player_sell_pct: u32,
    pub healer_cost: u32,
    pub is_outdoor: bool,
    pub width: u32,
    pub height: u32,
    pub tiles: Vec<TileKind>,
    pub building_ids: Vec<Option<u16>>,
    pub surface_tags: Vec<u8>,
    pub portals: Vec<ZonePortal>,
    pub static_meshes: Vec<StaticMeshPlacement>,
    pub visible: Vec<bool>,
    pub explored: Vec<bool>,
    pub shadow_tiles: Vec<bool>,
    pub stealth_status: String,
    pub player_in_shadow: bool,
    pub player_effective_stealth: i32,
    pub actors: Vec<ActorView>,
    pub ground_items: Vec<GroundItemView>,
    pub decals: Vec<DecalView>,
    pub props: Vec<DungeonPropPlacement>,
    pub initiative_queue: Vec<InitiativeEntry>,
    pub active_dialogue: Option<ActiveDialogueView>,
    pub quests: Vec<QuestView>,
    pub world_map: Option<WorldMapView>,
    pub overworld: Option<OverworldView>,
    pub region_name: String,
    pub can_rest: bool,
    pub archetype_id: String,
    pub character_spec: Option<CharacterCreationSpec>,
    pub starting_weapons: Vec<String>,
    pub starter_weapons: Vec<StarterWeaponView>,
    pub character_creation: CharacterCreationConfigView,
    pub player_level: u32,
    pub player_skill_ups_toward_level: u32,
    pub player_skill_ups_per_level: u32,
    pub player_skills: Vec<PlayerSkillView>,
    pub active_patron_effects: Vec<PatronEffectView>,
    pub doors: Vec<DoorState>,
    pub world_flags: Vec<String>,
    pub telemetry: PlaythroughTelemetry,
    pub victory: Option<VictorySummary>,
    pub archetypes: Vec<ArchetypeView>,
    pub needs_character_select: bool,
    pub block_preview: Option<ActionPreview>,
    pub known_spells: Vec<SpellView>,
    pub channeling: Option<ChannelingView>,
    pub feed_preview: Option<ActionPreview>,
    pub release_preview: Option<ActionPreview>,
    pub safe_containment_tier: u8,
    pub max_spell_reach: u32,
    pub effective_arcane_skill: u32,
    pub effective_force_skill: u32,
    pub arcane_interference: f32,
    pub tile_hazards: Vec<TileHazardView>,
}

fn item_to_view(inst: &ItemInstance, reg: &ContentRegistry, player_persuasion: u32) -> ItemView {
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
    let base_value = inst.base_value(reg);
    let buy_price = compute_buy_price(base_value, player_persuasion);
    let sell_price = compute_sell_price(base_value, player_persuasion);
    let min_strength = inst.min_strength(reg);
    let owner_id = inst.owner_id;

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
                base_value,
                buy_price,
                sell_price,
                min_strength,
                owner_id,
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
                base_value,
                buy_price,
                sell_price,
                min_strength,
                owner_id,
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
                base_value,
                buy_price,
                sell_price,
                min_strength,
                owner_id,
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
                base_value,
                buy_price,
                sell_price,
                min_strength,
                owner_id,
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
                base_value,
                buy_price,
                sell_price,
                min_strength,
                owner_id,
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

pub fn weapon_visual_from_inst(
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

pub fn armour_visual_from_inst(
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

pub fn cloak_visual_from_inst(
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
    pub fn attack_style(&self) -> &str {
        &self.attack_style
    }
}

pub fn build_game_view(
    state: &GameState,
    reg: &ContentRegistry,
    static_meshes: Vec<StaticMeshPlacement>,
) -> GameView {
    let tiles = state.grid.tiles.clone();
    let all_quest_defs = state.all_quest_defs(reg);

    let player_ref = state.player();
    let player_fp = player_ref.map(|p| p.footprint);
    let player_persuasion = player_ref
        .map(|p| p.skill_value(SkillKind::Persuasion, reg))
        .unwrap_or(2);
    let player_gold = player_ref.map(|p| p.gold).unwrap_or(0);
    let player_buy_pct = cha_buy_pct(player_persuasion);
    let player_sell_pct = cha_sell_pct(player_persuasion);
    let healer_cost = compute_buy_price(VILLAGE_HEALER_BASE_COST, player_persuasion);
    let player_sneaking = player_ref.is_some_and(|p| p.stealth_active);
    let any_alerted = state.is_player_spotted();
    let player_in_shadow = state.is_player_in_shadow();
    let player_eff_stealth_lit = player_ref
        .map(|p| p.raw_stealth_lit(reg))
        .unwrap_or(0);
    let player_effective_stealth = player_ref
        .map(|p| p.effective_stealth(player_in_shadow, reg))
        .unwrap_or(0);
    let any_suspicious = state.actors.iter().any(|a| {
        !a.is_player
            && a.is_alive()
            && (a.disposition == Disposition::Hostile
                || (state.zone_id == ZoneId::Village && a.watches_property))
            && a.alert_state == AlertState::Suspicious
            && state.is_footprint_visible(a.footprint)
    });
    let stealth_status = if !matches!(state.zone_id, ZoneId::Dungeon | ZoneId::Village) {
        "OFF".to_string()
    } else if any_alerted {
        "SPOTTED".to_string()
    } else if player_sneaking {
        if any_suspicious {
            "CAUTION".to_string()
        } else {
            "HIDDEN".to_string()
        }
    } else {
        "OFF".to_string()
    };
    let active_dlg_npc = state.active_dialogue.as_ref().map(|d| d.npc_id);
    let killer_id = player_ref
        .and_then(|p| p.death_info.as_ref())
        .and_then(|d| d.attacker_id);
    let actors = state
        .actors
        .iter()
        .filter(|a| {
            a.is_player
                || Some(a.id) == active_dlg_npc
                || Some(a.id) == killer_id
                || if a.is_alive() {
                    state.is_footprint_visible(a.footprint)
                } else {
                    state.is_footprint_explored_or_visible(a.footprint)
                }
        })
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
                main_hand: a
                    .equipment
                    .main_hand
                    .as_ref()
                    .map(|i| item_to_view(i, reg, player_persuasion)),
                off_hand: a
                    .equipment
                    .off_hand
                    .as_ref()
                    .map(|i| item_to_view(i, reg, player_persuasion)),
                armour_pieces: a
                    .equipment
                    .armour
                    .values()
                    .map(|i| item_to_view(i, reg, player_persuasion))
                    .collect(),
                cloak: a
                    .equipment
                    .accessories
                    .get(&AccessorySlot::Cloak)
                    .map(|i| item_to_view(i, reg, player_persuasion)),
                neck: a
                    .equipment
                    .accessories
                    .get(&AccessorySlot::Neck)
                    .map(|i| item_to_view(i, reg, player_persuasion)),
                belt: a
                    .equipment
                    .accessories
                    .get(&AccessorySlot::Belt)
                    .map(|i| item_to_view(i, reg, player_persuasion)),
                ring_left: a
                    .equipment
                    .accessories
                    .get(&AccessorySlot::RingLeft)
                    .map(|i| item_to_view(i, reg, player_persuasion)),
                ring_right: a
                    .equipment
                    .accessories
                    .get(&AccessorySlot::RingRight)
                    .map(|i| item_to_view(i, reg, player_persuasion)),
                focus: a
                    .equipment
                    .accessories
                    .get(&AccessorySlot::Focus)
                    .map(|i| item_to_view(i, reg, player_persuasion)),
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
                if matches!(state.zone_id, ZoneId::Dungeon | ZoneId::Village) && player_in_shadow {
                    0.35
                } else {
                    1.0
                }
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
                for q in &all_quest_defs {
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

            let shop_items: Vec<ShopItemView> = if a.is_merchant {
                merchant_catalog_items(state, a.id)
                    .into_iter()
                    .map(|(it, is_physical)| {
                        let base_value = it.base_value(reg);
                        let buy_price = compute_buy_price(base_value, player_persuasion);
                        let min_strength = it.min_strength(reg);
                        ShopItemView {
                            item: item_to_view(it, reg, player_persuasion),
                            base_value,
                            buy_price,
                            is_physical,
                            min_strength,
                        }
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let show_stealth_overlays = matches!(state.zone_id, ZoneId::Dungeon | ZoneId::Village)
                && !a.is_player
                && a.is_alive()
                && (a.disposition == Disposition::Hostile
                    || (state.zone_id == ZoneId::Village && a.watches_property))
                && state.is_footprint_visible(a.footprint);

            ActorView {
                id: a.id,
                name: a.name.clone(),
                role: a.role.clone(),
                faction: a.faction.clone(),
                color_hex: a.color_hex.clone(),
                is_player: a.is_player,
                is_friendly_npc: a.is_friendly_npc(),
                attackable_by_player: a.can_be_attacked_by_player(),
                can_parley: !a.is_player
                    && a.is_alive()
                    && a.dialogue_id.is_some()
                    && ((a.disposition == Disposition::Pacified
                        && state.actor_has_unconsumed_dialogue(a, reg))
                        || matches!(a.disposition, Disposition::Friendly | Disposition::Neutral)
                        || (state.zone_id == ZoneId::Village
                            && a.role == "npc_watchman"
                            && state.world_flags.contains("village_crime_active")
                            && !state.world_flags.contains("village_crime_unforgivable"))
                        || (a.disposition == Disposition::Hostile
                            && !state.is_actor_in_active_combat(a)
                            && !state.world_flags.contains("bloodstained"))),
                backstab_eligible: !a.is_player
                    && player_ref.is_some_and(|p| can_backstab_target(p, a, reg)),
                challenged_player: a.challenged_player,
                patrol_waypoints: if show_stealth_overlays {
                    a.patrol_waypoints.clone()
                } else {
                    Vec::new()
                },
                disposition: format!("{:?}", a.disposition),
                alert_state: format!("{:?}", a.alert_state),
                stealth_active: a.stealth_active,
                vision_cone_tiles: if show_stealth_overlays {
                    compute_enemy_vision_cone_with_props(
                        &state.grid,
                        &state.props,
                        a,
                        player_eff_stealth_lit,
                        true,
                    )
                } else {
                    Vec::new()
                },
                hearing_range_tiles: if show_stealth_overlays && a.alert_state == AlertState::Unaware
                {
                    compute_enemy_hearing_range(&state.grid, a)
                } else {
                    Vec::new()
                },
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
                gold: a.gold,
                raw_strength: a.raw_strength,
                is_merchant: a.is_merchant,
                service_revoked: a.service_revoked,
                shop_items,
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
                telegraph_shape: a
                    .telegraph
                    .as_ref()
                    .map(|t| t.shape.clone())
                    .filter(|s| !s.is_empty()),
                telegraph_push_dir: a.telegraph.as_ref().and_then(|t| t.push_dir),
                channeling: a.channeling.is_some(),
                channeling_tier: a.channeling.as_ref().map(|c| c.tier).unwrap_or(0),
                channeling_color: a.channeling.as_ref().and_then(|c| {
                    let sp = reg.magic.spell(&c.spell_id)?;
                    let sc = reg.magic.school(&sp.school_id)?;
                    Some(sc.glow_color_hex.clone())
                }),
                telegraph_push_tiles: a.telegraph.as_ref().map(|t| t.push_tiles).unwrap_or(0),
                equipment: eq,
                inventory: a
                    .inventory
                    .iter_items()
                    .map(|i| item_to_view(i, reg, player_persuasion))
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
                            item: item_to_view(&p.item, reg, player_persuasion),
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

    let tile_exp_or_vis = |x: i32, y: i32| -> bool {
        state
            .grid
            .idx(x, y)
            .is_some_and(|i| state.visible[i] || state.explored[i])
    };
    let ground_items = state
        .ground_items
        .iter()
        .filter(|g| tile_exp_or_vis(g.x, g.y))
        .map(|g| GroundItemView {
            x: g.x,
            y: g.y,
            item: item_to_view(&g.item, reg, player_persuasion),
        })
        .collect();

    let decals = state
        .decals
        .iter()
        .filter(|(&(x, y), _)| tile_exp_or_vis(x, y))
        .map(|(&(x, y), &kind)| DecalView {
            x,
            y,
            kind: format!("{kind:?}"),
        })
        .collect();

    let mut seen_buildings = std::collections::BTreeSet::new();
    for (idx, bid_opt) in state.grid.building_ids.iter().enumerate() {
        if let Some(bid) = bid_opt {
            if state.visible.get(idx).copied().unwrap_or(false)
                || state.explored.get(idx).copied().unwrap_or(false)
            {
                seen_buildings.insert(*bid);
            }
        }
    }
    let player_has_curse = state.player().is_some_and(|p| {
        p.active_patron_effects.iter().any(|id| {
            reg.patron_effects
                .get(id)
                .is_some_and(|def| def.kind == PatronEffectKind::Curse)
        })
    });
    let props: Vec<_> = state
        .props
        .iter()
        .filter(|pr| {
            if pr.cutaway_role.as_deref() == Some("roof") {
                pr.building_id
                    .is_some_and(|bid| seen_buildings.contains(&bid))
            } else {
                tile_exp_or_vis(pr.x, pr.y)
            }
        })
        .cloned()
        .map(|mut pr| {
            if player_has_curse {
                if let Some(cursed_r) = pr.cursed_light_radius {
                    pr.light_radius = cursed_r;
                }
            }
            pr
        })
        .collect();

    let shadow_tiles: Vec<bool> = state
        .effective_shadow_tiles()
        .into_iter()
        .enumerate()
        .map(|(idx, s)| {
            s && (state.visible.get(idx).copied().unwrap_or(false)
                || state.explored.get(idx).copied().unwrap_or(false))
        })
        .collect();

    let initiative_queue = state.initiative_queue(reg, 10);

    let zone_id = match state.zone_id {
        ZoneId::Village => "Village".to_string(),
        ZoneId::Keep => "Keep".to_string(),
        ZoneId::Frontier => "Frontier".to_string(),
        ZoneId::World => "World".to_string(),
        ZoneId::Dungeon => "Dungeon".to_string(),
        ZoneId::Shrine => "Shrine".to_string(),
    };
    let run_origin = match state.run_origin {
        ZoneId::Village => "Village".to_string(),
        ZoneId::Keep => "Keep".to_string(),
        ZoneId::Frontier => "Frontier".to_string(),
        ZoneId::World => "World".to_string(),
        ZoneId::Dungeon => "Dungeon".to_string(),
        ZoneId::Shrine => "Shrine".to_string(),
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
            .map(|ch| {
                let (skill_check_label, will_succeed, fail_consequence) =
                    if let Some(ref sc) = ch.skill_check {
                        let p_val = state
                            .player()
                            .map(|p| p.skill_value(sc.skill, reg))
                            .unwrap_or(0);
                        let red = sc
                            .leverage_flag
                            .as_deref()
                            .filter(|fl| state.world_flags.contains(*fl))
                            .map(|_| sc.leverage_reduction)
                            .unwrap_or(0);
                        let eff_dc = sc.dc.saturating_sub(red);
                        let ok = p_val >= eff_dc;
                        let sk_name = format!("{:?}", sc.skill).to_ascii_uppercase();
                        let status = if ok { "PASS" } else { "FAIL" };
                        let lbl = format!("{sk_name} {p_val}/{eff_dc} {status}");
                        let fail_c = if sc.fail_effect.is_some() {
                            Some("HOSTILE".to_string())
                        } else {
                            None
                        };
                        (Some(lbl), Some(ok), fail_c)
                    } else if let Some(rpg_core::DialogueCondition::SkillAtLeast { skill, min }) =
                        ch.condition
                    {
                        let p_val = state
                            .player()
                            .map(|p| p.skill_value(skill, reg))
                            .unwrap_or(0);
                        let ok = p_val >= min;
                        let sk_name = format!("{skill:?}").to_ascii_uppercase();
                        let status = if ok { "PASS" } else { "FAIL" };
                        let lbl = format!("{sk_name} {p_val}/{min} {status}");
                        (Some(lbl), Some(ok), None)
                    } else {
                        (None, None, None)
                    };
                let gold_cost = match &ch.effect {
                    Some(DialogueEffect::PaidHeal { base_cost, .. }) => {
                        Some(compute_buy_price(*base_cost, player_persuasion))
                    }
                    Some(DialogueEffect::PayGold { amount, .. }) => Some(*amount),
                    Some(DialogueEffect::SettleVillageCrime {
                        return_goods,
                        min_fine,
                        ..
                    }) if *min_fine > 0 => Some(if *return_goods {
                        *min_fine
                    } else {
                        state.village_bounty_gold.max(*min_fine)
                    }),
                    _ => None,
                };
                DialogueChoiceView {
                    id: ch.id.clone(),
                    label: ch.label.clone(),
                    skill_check_label,
                    will_succeed,
                    fail_consequence,
                    gold_cost,
                }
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

    let block_preview = state.player().and_then(|p| {
        let threatened = state.actors.iter().any(|a| {
            a.is_alive()
                && !a.is_player
                && (a
                    .telegraph
                    .as_ref()
                    .is_some_and(|t| {
                        t.target_tiles
                            .iter()
                            .any(|&(tx, ty)| p.footprint.contains(tx, ty))
                    })
                    || a.pending_attack
                        .as_ref()
                        .is_some_and(|pa| !pa.resolved && pa.target_ids.contains(&p.id)))
        });
        if threatened {
            Some(preview_action(state, reg, &PlayerAction::Wait))
        } else {
            None
        }
    });

    let safe_containment_tier = state
        .player()
        .map(|p| p.safe_containment_tier(reg))
        .unwrap_or(0);
    let max_spell_reach = state
        .player()
        .map(|p| p.max_spell_reach(reg))
        .unwrap_or(0);
    let effective_arcane_skill = state
        .player()
        .map(|p| p.effective_arcane_skill(reg))
        .unwrap_or(0);
    let effective_force_skill = state
        .player()
        .map(|p| p.effective_magic_skill(SkillKind::Force, reg))
        .unwrap_or(0);
    let arcane_interference = state
        .player()
        .map(|p| p.equipment.arcane_interference(reg))
        .unwrap_or(0.0);

    let known_spells: Vec<SpellView> = state
        .player()
        .map(|p| {
            p.known_spells
                .iter()
                .filter_map(|sid| {
                    let sp = reg.magic.spell(sid)?;
                    let sc = reg.magic.school(&sp.school_id);
                    let sk = sc.map(|s| s.skill).unwrap_or(SkillKind::Arcane);
                    let eff_sk = p.effective_magic_skill(sk, reg);
                    let sp_safe_tier = p.safe_containment_tier_for_skill(sk, 0, false, reg);
                    let sp_max_reach = p.max_spell_reach_for_skill(sk, reg);
                    let color_hex = sc
                        .map(|s| s.color_hex.clone())
                        .unwrap_or_else(|| "#ff6b2b".to_string());
                    let glow_color_hex = sc
                        .map(|s| s.glow_color_hex.clone())
                        .unwrap_or_else(|| "#ffbe55".to_string());
                    let max_tier = sp.max_tier().min(reg.magic.containment.max_tier);
                    let tiers = sp
                        .tiers
                        .iter()
                        .map(|td| SpellTierView {
                            tier: td.tier,
                            range: td.range,
                            radius: td.radius,
                            damage: compute_spell_damage(td, eff_sk),
                            hazard_duration_ticks: td.hazard_duration_ticks,
                            hazard_intensity: td.hazard_intensity,
                            push_tiles: td.push_tiles,
                            flame_sweep_range: td.flame_sweep_range,
                            can_smash_locked_doors: td.can_smash_locked_doors,
                        })
                        .collect();
                    Some(SpellView {
                        id: sp.id.clone(),
                        name: sp.name.clone(),
                        short_label: sp.short_label.clone(),
                        radial_label: if sp.radial_label.is_empty() {
                            sp.name.to_uppercase()
                        } else {
                            sp.radial_label.clone()
                        },
                        directional_label: if sp.directional_label.is_empty() {
                            sp.name.to_uppercase()
                        } else {
                            sp.directional_label.clone()
                        },
                        description: sp.description.clone(),
                        school_id: sp.school_id.clone(),
                        shape: format!("{:?}", sp.shape),
                        kinetic: sp.kinetic,
                        skill_label: sk.label().to_string(),
                        effective_skill: eff_sk,
                        safe_tier: sp_safe_tier,
                        max_reach: sp_max_reach,
                        color_hex,
                        glow_color_hex,
                        open_ticks: sp.open_ticks,
                        open_stamina: sp.open_stamina,
                        feed_ticks: sp.feed_ticks,
                        feed_stamina: sp.feed_stamina,
                        release_ticks: sp.release_ticks,
                        cancel_ticks: sp.cancel_ticks,
                        max_tier,
                        tiers,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let channeling: Option<ChannelingView> = state.player().and_then(|p| {
        let ch = p.channeling.as_ref()?;
        let sp = reg.magic.spell(&ch.spell_id)?;
        let td = sp.tier_def(ch.tier)?;
        let sc = reg.magic.school(&sp.school_id);
        let sk = sc.map(|s| s.skill).unwrap_or(SkillKind::Arcane);
        let eff_sk = p.effective_magic_skill(sk, reg);
        let base_sp_safe = p.safe_containment_tier_for_skill(sk, 0, false, reg);
        let max_tier = sp.max_tier().min(reg.magic.containment.max_tier);
        let origin_dist = p
            .footprint
            .edge_distance(rpg_core::grid::Footprint::new(ch.target_x, ch.target_y, 1, 1));
        let is_directional = ch.has_directional_force();
        let shaping_strain = p.shaping_strain_for(origin_dist, is_directional, reg);
        let shaped_safe_tier = p.safe_containment_tier_for_skill(sk, origin_dist, is_directional, reg);
        let min_breakthrough_tier = p.min_breakthrough_tier_for_skill(sk, origin_dist, max_tier, reg);
        let is_unformed = ch.tier < min_breakthrough_tier;
        let (_, spread_mult) = distance_attenuation_multipliers(
            origin_dist,
            eff_sk,
            &reg.magic.attenuation,
        );
        let blast_tiles = compute_spell_tiles_scaled(
            &state.grid,
            p.footprint,
            sp,
            td,
            ch.target_x,
            ch.target_y,
            ch.aim_dir,
            ch.force_dx,
            ch.force_dy,
            spread_mult,
        );
        let next_tier = ch.tier.saturating_add(1);
        let next_is_rupture = next_tier > max_tier;
        let next_tier_def = sp.tier_def(next_tier);
        let next_tier_blast_tiles = next_tier_def
            .map(|ntd| {
                compute_spell_tiles_scaled(
                    &state.grid,
                    p.footprint,
                    sp,
                    ntd,
                    ch.target_x,
                    ch.target_y,
                    ch.aim_dir,
                    ch.force_dx,
                    ch.force_dy,
                    spread_mult,
                )
            })
            .unwrap_or_default();
        let current_damage = if is_unformed {
            0
        } else {
            compute_spell_damage_at_distance(
                td,
                eff_sk,
                origin_dist,
                &reg.magic.attenuation,
            )
        };
        let next_tier_damage = next_tier_def
            .map(|ntd| {
                if next_tier < min_breakthrough_tier {
                    0
                } else {
                    compute_spell_damage_at_distance(
                        ntd,
                        eff_sk,
                        origin_dist,
                        &reg.magic.attenuation,
                    )
                }
            })
            .unwrap_or(current_damage);
        let (next_backlash_damage, next_backlash_stamina, next_backlash_stagger_ticks) =
            if next_is_rupture {
                let rup_dmg = if sc.is_some_and(|s| s.detonation_is_kinetic) || sp.kinetic {
                    ((current_damage as f32) * reg.magic.containment.rupture_detonation_self_mult)
                        .round()
                        .max((8 + (ch.tier as i32) * 5) as f32) as i32
                } else {
                    ((current_damage as f32) * reg.magic.containment.rupture_detonation_self_mult)
                        .round() as i32
                };
                (rup_dmg, 0, if sp.kinetic { 90 } else { 0 })
            } else {
                compute_school_backlash(next_tier, shaped_safe_tier, sc, &reg.magic.containment)
            };
        Some(ChannelingView {
            spell_id: sp.id.clone(),
            spell_name: sp.name.clone(),
            school_id: sp.school_id.clone(),
            radial_label: if sp.radial_label.is_empty() {
                sp.name.to_uppercase()
            } else {
                sp.radial_label.clone()
            },
            directional_label: if sp.directional_label.is_empty() {
                sp.name.to_uppercase()
            } else {
                sp.directional_label.clone()
            },
            kinetic: sp.kinetic,
            skill_label: sk.label().to_string(),
            effective_skill: eff_sk,
            backlash_ignite_feet: sc.is_none_or(|s| s.backlash_ignite_feet),
            tier: ch.tier,
            max_tier,
            safe_tier: shaped_safe_tier,
            base_safe_tier: base_sp_safe,
            overchanneling: ch.tier > shaped_safe_tier,
            target_x: ch.target_x,
            target_y: ch.target_y,
            force_dx: ch.force_dx,
            force_dy: ch.force_dy,
            is_directional,
            origin_dist,
            shaping_strain,
            min_breakthrough_tier,
            is_unformed,
            blast_tiles,
            next_tier_blast_tiles,
            current_damage,
            next_tier_damage,
            next_backlash_damage,
            next_backlash_stamina,
            next_backlash_stagger_ticks,
            next_is_rupture,
            color_hex: sc
                .map(|s| s.color_hex.clone())
                .unwrap_or_else(|| "#ff6b2b".to_string()),
            glow_color_hex: sc
                .map(|s| s.glow_color_hex.clone())
                .unwrap_or_else(|| "#ffbe55".to_string()),
        })
    });

    let (feed_preview, release_preview) = if channeling.is_some()
        && state.player().is_some_and(|p| p.is_alive())
    {
        (
            Some(preview_action(state, reg, &PlayerAction::FeedSpell)),
            Some(preview_action(state, reg, &PlayerAction::ReleaseSpell)),
        )
    } else {
        (None, None)
    };

    let mut tile_hazards: Vec<TileHazardView> = Vec::new();
    for (&(hx, hy), list) in &state.tile_hazards {
        let is_vis = state.grid.idx(hx, hy).is_some_and(|i| state.visible[i]);
        if !is_vis {
            continue;
        }
        for hz in list {
            if let Some(hdef) = reg.magic.hazard(&hz.hazard_id) {
                tile_hazards.push(TileHazardView {
                    x: hx,
                    y: hy,
                    hazard_id: hz.hazard_id.clone(),
                    name: hdef.name.clone(),
                    intensity: hz.intensity,
                    remaining_ticks: hz.remaining_ticks,
                    light_radius: hdef.light_radius,
                    blocks_sight: hdef.blocks_sight,
                    color_hex: hdef.color_hex.clone(),
                });
            }
        }
    }

    let character_creation = {
        let p = &reg.progression;
        let skills: Vec<SkillMetaView> = SkillKind::ALL
            .iter()
            .map(|&sk| {
                let short_label = match sk {
                    SkillKind::Stealth => "STL",
                    SkillKind::Ranged => "RNG",
                    SkillKind::Melee => "MEL",
                    SkillKind::BlockArmour => "BLK",
                    SkillKind::Dodge => "DDG",
                    SkillKind::Persuasion => "PRS",
                    SkillKind::Arcane => "ARC",
                    SkillKind::Force => "FRC",
                };
                SkillMetaView {
                    id: format!("{sk:?}"),
                    label: sk.label().to_string(),
                    short_label: short_label.to_string(),
                }
            })
            .collect();
        let kits: Vec<StartingKitView> = p
            .starting_kits
            .iter()
            .map(|k| StartingKitView {
                id: k.id.clone(),
                name: k.name.clone(),
                short_label: k.short_label.clone(),
                summary: k.summary.clone(),
            })
            .collect();
        let magic_schools: Vec<MagicSchoolView> = reg
            .magic
            .schools
            .iter()
            .map(|s| MagicSchoolView {
                id: s.id.clone(),
                name: s.name.clone(),
                short_label: s.id.to_ascii_uppercase(),
                skill_id: format!("{:?}", s.skill),
                color_hex: s.color_hex.clone(),
            })
            .collect();
        let presets: Vec<CharacterPresetView> = p
            .character_presets
            .iter()
            .filter_map(|pr| {
                let spec = CharacterCreationSpec::from_preset(&pr.id, reg).ok()?;
                let (level, _) = spec.derived_level_and_progress(reg);
                Some(CharacterPresetView {
                    id: pr.id.clone(),
                    name: pr.name.clone(),
                    short_label: pr.short_label.clone(),
                    summary: pr.summary.clone(),
                    level,
                    spec,
                })
            })
            .collect();
        CharacterCreationConfigView {
            starting_level: p.starting_level,
            max_starting_level: p.max_starting_level,
            starting_skill: p.starting_skill,
            max_skill: p.max_skill,
            skill_ups_per_level: p.skill_ups_per_level,
            default_preset_id: p.default_preset_id.clone(),
            default_kit_id: p.default_kit_id.clone(),
            default_spec: CharacterCreationSpec::level1_default(reg),
            skills,
            kits,
            magic_schools,
            presets,
        }
    };

    let overworld = if matches!(state.zone_id, ZoneId::Village | ZoneId::Dungeon | ZoneId::Shrine)
        || state.overworld_active
    {
        let ow = &reg.overworld;
        let current_loc_id = if !state.overworld_location_id.is_empty() {
            state.overworld_location_id.clone()
        } else {
            ow.location_for_zone(state.zone_id)
                .map(|l| l.id.clone())
                .unwrap_or_default()
        };
        let tph = ow.ticks_per_hour.max(1);
        let total_minutes = (ow.start_hour as u64) * 60 + (state.world_tick * 60) / tph;
        let day = (total_minutes / (24 * 60)) as u32 + 1;
        let day_min = (total_minutes % (24 * 60)) as u32;
        let hour = day_min / 60;
        let minute = day_min % 60;
        let clock_label = format!("Day {day}, {hour:02}:{minute:02}");

        let locations = ow
            .locations
            .iter()
            .map(|loc| {
                let is_current = loc.id == current_loc_id;
                let resolved = if !current_loc_id.is_empty() {
                    ow.find_route(&current_loc_id, &loc.id)
                } else {
                    None
                };
                let dynamic_danger = if loc.zone_id == ZoneId::Village
                    && reg
                        .village_gen
                        .bridge_toll_flag
                        .as_deref()
                        .is_some_and(|f| state.world_flags.contains(f))
                {
                    "CALM — BRIDGE CLEAR".to_string()
                } else {
                    loc.danger_label.clone()
                };
                OverworldLocationView {
                    id: loc.id.clone(),
                    name: loc.name.clone(),
                    subtitle: loc.subtitle.clone(),
                    kind: loc.kind.clone(),
                    x: loc.x,
                    y: loc.y,
                    landmark_style: loc.landmark_style.clone(),
                    description: loc.description.clone(),
                    danger_label: dynamic_danger,
                    visited: state.overworld_visited.contains(&loc.id) || is_current,
                    is_current,
                    travel_ticks: resolved.as_ref().map(|r| r.travel_ticks),
                    distance_leagues: resolved.as_ref().map(|r| r.distance_leagues),
                    travel_hours_label: resolved.as_ref().map(|r| r.travel_hours_label.clone()),
                    road_name: resolved.as_ref().map(|r| r.road_name.clone()),
                    route_waypoints: resolved
                        .map(|r| r.waypoints)
                        .unwrap_or_default(),
                }
            })
            .collect();
        let routes = ow
            .routes
            .iter()
            .map(|r| OverworldRouteView {
                from: r.from.clone(),
                to: r.to.clone(),
                road_name: r.road_name.clone(),
                distance_leagues: r.distance_leagues,
                travel_ticks: r.travel_ticks,
                travel_hours_label: r.travel_hours_label.clone(),
                waypoints: r.waypoints.clone(),
            })
            .collect();
        let features = ow
            .features
            .iter()
            .map(|f| OverworldFeatureView {
                kind: f.kind.clone(),
                label: f.label.clone(),
                label_pos: f.label_pos,
                points: f.points.clone(),
            })
            .collect();
        Some(OverworldView {
            active: state.overworld_active,
            title: ow.title.clone(),
            subtitle: ow.subtitle.clone(),
            parchment_seed: ow.parchment_seed,
            current_location_id: current_loc_id,
            day,
            hour,
            minute,
            clock_label,
            travel_count: state.overworld_travel_count,
            locations,
            routes,
            features,
        })
    } else {
        None
    };

    let effective_is_outdoor = if state.is_outdoor {
        true
    } else if state.zone_id == ZoneId::Dungeon {
        state.player().is_some_and(|p| {
            let cx = p.footprint.x + (p.footprint.w as i32) / 2;
            let cy = p.footprint.y + (p.footprint.h as i32) / 2;
            reg.dungeon
                .rooms
                .iter()
                .any(|r| r.outdoor && r.contains(cx, cy))
        })
    } else {
        false
    };

    GameView {
        seed: state.seed,
        turn: state.turn,
        world_tick: state.world_tick,
        world_time_secs: format!("{:.2}s", state.world_tick as f64 / 100.0),
        last_action_ticks: state.last_action_ticks,
        state_hash: format!("{:016x}", state_hash(state)),
        player_alive: state.player().is_some_and(|p| p.is_alive()),
        zone_id,
        run_origin,
        player_gold,
        player_buy_pct,
        player_sell_pct,
        healer_cost,
        is_outdoor: effective_is_outdoor,
        width: state.grid.width,
        height: state.grid.height,
        tiles,
        building_ids: state.grid.building_ids.clone(),
        surface_tags: state.grid.surfaces.clone(),
        portals: state.portals.clone(),
        static_meshes,
        visible: state.visible.clone(),
        explored: state.explored.clone(),
        shadow_tiles,
        stealth_status,
        player_in_shadow,
        player_effective_stealth,
        actors,
        ground_items,
        decals,
        props,
        initiative_queue,
        active_dialogue,
        quests,
        world_map,
        overworld,
        region_name: state.region.region_name.clone(),
        can_rest: state.can_player_rest(),
        archetype_id: state.archetype_id.clone(),
        character_spec: state.character_spec.clone(),
        starting_weapons: state.starting_weapons.clone(),
        starter_weapons: reg
            .progression
            .starter_weapons
            .iter()
            .filter_map(|wid| {
                let w = reg.weapons.get(wid)?;
                let short_label = w.weapon_class.to_ascii_uppercase();
                let trait_hint = if w.cleave_adjacent {
                    format!("Cleave adj. 65% dmg (R{})", w.reach_tiles)
                } else if w.push_tiles > 0 {
                    format!("Push {}t / Wall slam +8", w.push_tiles)
                } else if w.is_ranged && w.interrupt_bonus_pct > 0 {
                    format!("Ranged R{} / +{}% interrupt", w.reach_tiles, w.interrupt_bonus_pct)
                } else if w.backstab_bonus_mult > 0.0 {
                    format!(
                        "Fast {}t / +{:.1}x backstab",
                        w.attack_ticks, w.backstab_bonus_mult
                    )
                } else if w.reach_tiles >= 3 {
                    format!("Reach {}t thrust", w.reach_tiles)
                } else if w.parry_window {
                    format!(
                        "Parry window / {}% blk mit.",
                        (w.block_mitigation * 100.0).round() as u32
                    )
                } else {
                    format!(
                        "Guard {}% mit.",
                        (w.block_mitigation * 100.0).round() as u32
                    )
                };
                Some(StarterWeaponView {
                    id: w.id.clone(),
                    name: w.name.clone(),
                    short_label,
                    trait_hint,
                    is_ranged: w.is_ranged,
                    hand_slot: format!("{:?}", w.hand_slot),
                })
            })
            .collect(),
        character_creation,
        player_level: state.player().map(|p| p.character_level).unwrap_or(1),
        player_skill_ups_toward_level: state
            .player()
            .map(|p| p.skill_ups_toward_level)
            .unwrap_or(0),
        player_skill_ups_per_level: reg.progression.skill_ups_per_level,
        player_skills: state
            .player()
            .map(|p| {
                SkillKind::ALL
                    .into_iter()
                    .map(|sk| {
                        let base_level = p.base_skill_level(sk);
                        let xp = p.skills.get(&sk).map(|sp| sp.xp).unwrap_or(0);
                        PlayerSkillView {
                            id: format!("{sk:?}"),
                            label: sk.label().to_string(),
                            base_level,
                            effective_level: p.skill_value(sk, reg),
                            xp,
                            xp_to_next: reg.progression.xp_for_next_skill_level(base_level),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default(),
        active_patron_effects: state
            .player()
            .map(|p| {
                p.active_patron_effects
                    .iter()
                    .filter_map(|eid| reg.patron_effects.get(eid))
                    .map(|def| PatronEffectView {
                        id: def.id.clone(),
                        patron_id: def.patron_id.clone(),
                        name: def.name.clone(),
                        short_badge: if def.short_badge.is_empty() {
                            def.name.clone()
                        } else {
                            def.short_badge.clone()
                        },
                        kind: format!("{:?}", def.kind),
                        color_hex: def.color_hex.clone(),
                        description: def.description.clone(),
                        skill_bonuses: def
                            .skill_bonuses
                            .iter()
                            .map(|(k, v)| (format!("{k:?}"), *v))
                            .collect(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        doors: state
            .doors
            .values()
            .filter(|d| {
                state.zone_id == ZoneId::Village
                    || state.grid.door_tiles(d.door_id).into_iter().any(|(x, y)| {
                        state
                            .grid
                            .idx(x, y)
                            .is_some_and(|i| state.visible[i] || state.explored[i])
                    })
            })
            .cloned()
            .collect(),
        world_flags: state.world_flags.iter().cloned().collect(),
        telemetry: state.telemetry.clone(),
        victory: state.victory.clone(),
        archetypes: reg
            .playable_archetypes()
            .into_iter()
            .map(|c| ArchetypeView {
                id: c.id.clone(),
                role: c.role.clone(),
                name: c.name.clone(),
                label: c
                    .archetype_label
                    .clone()
                    .unwrap_or_else(|| c.name.clone()),
                summary: c.archetype_summary.clone().unwrap_or_default(),
                combat_skill: c.combat_skill,
                might_skill: c.might_skill,
                stealth_skill: c.stealth_skill,
                persuasion_skill: c.persuasion_skill,
            })
            .collect(),
        needs_character_select: false,
        block_preview,
        known_spells,
        channeling,
        feed_preview,
        release_preview,
        safe_containment_tier,
        max_spell_reach,
        effective_arcane_skill,
        effective_force_skill,
        arcane_interference,
        tile_hazards,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpg_core::actor::{AlertState, Disposition};
    use rpg_core::game::{step_action, PlayerAction};
    use rpg_core::grid::Footprint;
    use std::path::Path;

    fn load_reg() -> ContentRegistry {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let data_dir = manifest_dir.parent().unwrap().join("data");
        ContentRegistry::load_from_dir(&data_dir).expect("data/*.toml should load")
    }

    #[test]
    fn test_pacified_npc_keeps_can_parley_until_gate_node_consumed() {
        let reg = load_reg();
        let mut state = GameState::new_dungeon(42, Some("diplomat"), &reg).unwrap();
        let cap_idx = state
            .actors
            .iter()
            .position(|a| a.role == "dungeon_captain")
            .unwrap();
        let cap_id = state.actors[cap_idx].id;

        // Pacify Captain without unbarring Door #5 yet
        state.actors[cap_idx].disposition = Disposition::Pacified;
        state.world_flags.insert("garrison_pacified".into());
        // Make Captain visible to player
        let c_fp = state.actors[cap_idx].footprint;
        state.actors[0].footprint = Footprint::new(c_fp.x, c_fp.y + 2, 2, 2);
        step_action(&mut state, &reg, PlayerAction::Wait);

        let view_before = build_game_view(&state, &reg, Vec::new());
        let cap_view_before = view_before
            .actors
            .iter()
            .find(|a| a.id == cap_id)
            .expect("captain in view");
        assert!(
            cap_view_before.can_parley,
            "Pacified Captain must keep can_parley=true while garrison_gate_unbarred is still unconsumed"
        );

        // Once garrison_gate_unbarred is consumed, can_parley turns false
        state.world_flags.insert("garrison_gate_unbarred".into());
        let view_after = build_game_view(&state, &reg, Vec::new());
        let cap_view_after = view_after
            .actors
            .iter()
            .find(|a| a.id == cap_id)
            .expect("captain in view");
        assert!(
            !cap_view_after.can_parley,
            "Pacified Captain should set can_parley=false once unbar choice is consumed"
        );
    }

    #[test]
    fn test_spotted_strips_shadow_bonus_in_view() {
        let reg = load_reg();
        let mut state = GameState::new_dungeon(42, Some("thief"), &reg).unwrap();
        // Put thief on shadow tile inside Watchpost west shadowed lane [16, 35, 6, 9]
        state.actors[0].footprint = Footprint::new(17, 37, 2, 2);
        let view_hidden = build_game_view(&state, &reg, Vec::new());
        assert!(view_hidden.player_in_shadow, "should be in shadow while not SPOTTED");
        let stealth_in_shadow = view_hidden.player_effective_stealth;

        // Alert sentry -> player is now SPOTTED
        let sentry_idx = state
            .actors
            .iter()
            .position(|a| a.role == "dungeon_sentry")
            .unwrap();
        state.actors[sentry_idx].alert_state = AlertState::Alerted;

        let view_spotted = build_game_view(&state, &reg, Vec::new());
        assert_eq!(view_spotted.stealth_status, "SPOTTED");
        assert!(
            !view_spotted.player_in_shadow,
            "SPOTTED must strip player_in_shadow so shadow bonus is not granted in combat"
        );
        assert!(
            view_spotted.player_effective_stealth < stealth_in_shadow,
            "SPOTTED effective stealth ({}) must drop below shadow-boosted stealth ({})",
            view_spotted.player_effective_stealth,
            stealth_in_shadow
        );
    }

    #[test]
    fn test_game_view_cha_pricing_matches_buy_sell_1_to_1() {
        let reg = load_reg();
        for (persuasion, exp_buy_pct, exp_sell_pct, exp_healer) in [
            (2u32, 100u32, 40u32, 20u32),
            (92u32, 75u32, 65u32, 15u32),
        ] {
            let mut spec = CharacterCreationSpec::level1_default(&reg);
            spec.skills.insert(SkillKind::Persuasion, persuasion);
            let mut state = GameState::new_village_with_character(42, &spec, &reg).unwrap();
            let shop_fp = state
                .actors
                .iter()
                .find(|a| a.is_merchant)
                .unwrap()
                .footprint;
            let p_id = state.player().unwrap().id;
            let near_shop = (0..state.grid.height as i32)
                .flat_map(|y| (0..state.grid.width as i32).map(move |x| Footprint::new(x, y, 2, 2)))
                .find(|fp| {
                    let d = fp.edge_distance(shop_fp);
                    d >= 1
                        && d <= 2
                        && !fp.overlaps(shop_fp)
                        && state.grid.can_place_footprint(*fp)
                        && state.is_footprint_free(*fp, Some(p_id))
                        && rpg_core::fov::has_line_of_sight(&state.grid, *fp, shop_fp)
                })
                .expect("walkable 2x2 near shopkeeper");
            state.actors[0].footprint = near_shop;
            state.actors[0].gold = 500;
            state.recompute_fov();

            let view = build_game_view(&state, &reg, Vec::new());
            assert_eq!(view.run_origin, "Village");
            assert_eq!(view.player_buy_pct, exp_buy_pct);
            assert_eq!(view.player_sell_pct, exp_sell_pct);
            assert_eq!(view.healer_cost, exp_healer);
            assert_eq!(view.player_gold, 500);

            let shop_view = view
                .actors
                .iter()
                .find(|a| a.is_merchant)
                .expect("merchant in GameView");
            let first_item = shop_view.shop_items.first().expect("shop catalog item");
            let quoted_buy = first_item.buy_price;
            let quoted_sell = first_item.item.sell_price;
            let target_item_id = first_item.item.instance_id;
            let merchant_id = shop_view.id;

            step_action(
                &mut state,
                &reg,
                PlayerAction::BuyItem {
                    merchant_id,
                    item_id: target_item_id,
                },
            );
            assert_eq!(
                state.player().unwrap().gold,
                500 - quoted_buy,
                "BuyItem gold deduction must match GameView quoted buy_price 1:1"
            );

            let view_after_buy = build_game_view(&state, &reg, Vec::new());
            let shop_after = view_after_buy
                .actors
                .iter()
                .find(|a| a.id == merchant_id)
                .unwrap();
            assert!(
                !shop_after
                    .shop_items
                    .iter()
                    .any(|si| si.item.instance_id == target_item_id),
                "Bought item must disappear from GameView shop_items"
            );

            step_action(
                &mut state,
                &reg,
                PlayerAction::SellItem {
                    merchant_id,
                    item_id: target_item_id,
                },
            );
            assert_eq!(
                state.player().unwrap().gold,
                500 - quoted_buy + quoted_sell,
                "SellItem gold credit must match GameView quoted sell_price 1:1"
            );
        }
    }

    #[test]
    fn test_derived_stats_skill_at_least_and_scoped_can_parley() {
        let reg = load_reg();
        let mut spec = CharacterCreationSpec::from_preset("diplomat", &reg).unwrap();
        spec.skills.insert(SkillKind::Persuasion, 92);
        let mut state = GameState::new_village_with_character(42, &spec, &reg).unwrap();
        // Unequip any starter persuasion accessory so we can verify both raw base (92) and equipped (+bonus)
        let starter_persuasion_ids: Vec<u64> = state
            .player()
            .unwrap()
            .equipment
            .accessories
            .values()
            .filter(|it| {
                reg.accessories
                    .get(it.def_id())
                    .is_some_and(|d| d.persuasion_bonus > 0)
            })
            .map(|it| it.instance_id)
            .collect();
        for sid in starter_persuasion_ids {
            step_action(&mut state, &reg, PlayerAction::UnequipItem { instance_id: sid });
        }

        let view_before = build_game_view(&state, &reg, Vec::new());
        let base_persuasion = view_before
            .player_skills
            .iter()
            .find(|s| s.id == "Persuasion")
            .unwrap()
            .effective_level;
        assert_eq!(base_persuasion, 92);

        // Buy and equip a persuasion accessory from Greta's shop -> derived_stats must increase by +acc_bonus
        let shop_fp = state
            .actors
            .iter()
            .find(|a| a.is_merchant)
            .unwrap()
            .footprint;
        let p_id = state.player().unwrap().id;
        let near_shop = (0..state.grid.height as i32)
            .flat_map(|y| (0..state.grid.width as i32).map(move |x| Footprint::new(x, y, 2, 2)))
            .find(|fp| {
                let d = fp.edge_distance(shop_fp);
                d >= 1
                    && d <= 2
                    && !fp.overlaps(shop_fp)
                    && state.grid.can_place_footprint(*fp)
                    && state.is_footprint_free(*fp, Some(p_id))
                    && rpg_core::fov::has_line_of_sight(&state.grid, *fp, shop_fp)
            })
            .expect("walkable 2x2 near shopkeeper");
        state.actors[0].footprint = near_shop;
        state.actors[0].gold = 500;
        let shop_id = state
            .actors
            .iter()
            .find(|a| a.is_merchant)
            .unwrap()
            .id;
        let (acc_id, acc_bonus) = merchant_catalog_items(&state, shop_id)
            .into_iter()
            .find_map(|(it, _)| {
                let def = reg.accessories.get(it.def_id())?;
                (def.persuasion_bonus > 0).then_some((it.instance_id, def.persuasion_bonus as u32))
            })
            .expect("persuasion accessory in village shop");
        step_action(
            &mut state,
            &reg,
            PlayerAction::BuyItem {
                merchant_id: shop_id,
                item_id: acc_id,
            },
        );
        step_action(
            &mut state,
            &reg,
            PlayerAction::EquipItemToSlot {
                item_id: acc_id,
                target_slot: None,
            },
        );
        let view_after = build_game_view(&state, &reg, Vec::new());
        let boosted_persuasion = view_after
            .player_skills
            .iter()
            .find(|s| s.id == "Persuasion")
            .unwrap()
            .effective_level;
        assert_eq!(
            boosted_persuasion,
            base_persuasion + acc_bonus,
            "player_skills persuasion effective must include equipped persuasion accessory bonus (+{acc_bonus})"
        );

        // Talk to Reeve Aldric -> SkillAtLeast choices expose skill_check_label & will_succeed
        let qg_id = state
            .actors
            .iter()
            .find(|a| a.role == "npc_quest_giver")
            .unwrap()
            .id;
        let qg_fp = state.actors.iter().find(|a| a.id == qg_id).unwrap().footprint;
        let near_qg = (0..state.grid.height as i32)
            .flat_map(|y| (0..state.grid.width as i32).map(move |x| Footprint::new(x, y, 2, 2)))
            .find(|fp| {
                let d = fp.edge_distance(qg_fp);
                d >= 1
                    && d <= 2
                    && !fp.overlaps(qg_fp)
                    && state.grid.can_place_footprint(*fp)
                    && state.is_footprint_free(*fp, Some(p_id))
                    && rpg_core::fov::has_line_of_sight(&state.grid, *fp, qg_fp)
            })
            .expect("walkable 2x2 near quest giver");
        state.actors[0].footprint = near_qg;
        step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: qg_id });
        let view_dlg = build_game_view(&state, &reg, Vec::new());
        let max_bounty = view_dlg
            .active_dialogue
            .as_ref()
            .unwrap()
            .choices
            .iter()
            .find(|c| c.id == "accept_max_bounty")
            .expect("accept_max_bounty visible");
        assert_eq!(
            max_bounty.skill_check_label.as_deref(),
            Some(format!("PERSUASION {boosted_persuasion}/32 PASS").as_str())
        );
        assert_eq!(max_bounty.will_succeed, Some(true));

        // Scoped can_parley in Dungeon: alerting Skirmisher must not strip can_parley from Unaware Varek
        let mut ds = GameState::new_dungeon(42, Some("diplomat"), &reg).unwrap();
        let sk_idx = ds.actors.iter().position(|a| a.role == "skirmisher").unwrap();
        ds.actors[sk_idx].alert_state = AlertState::Alerted;

        // First verify Gatehouse Warden is visible when approached and has can_parley=true
        let warden_fp = ds
            .actors
            .iter()
            .find(|a| a.role == "dungeon_gatekeeper")
            .unwrap()
            .footprint;
        ds.actors[0].footprint = Footprint::new(warden_fp.x, warden_fp.y + 3, 2, 2);
        ds.recompute_fov();
        let wview = build_game_view(&ds, &reg, Vec::new());
        assert!(
            !wview.actors.iter().any(|a| a.role == "dungeon_warlord"),
            "Unseen Warlord Varek must be hidden by FOW in GameView"
        );
        let warden_view = wview
            .actors
            .iter()
            .find(|a| a.role == "dungeon_gatekeeper")
            .unwrap();
        assert!(
            warden_view.can_parley,
            "Neutral Gatehouse Warden must have can_parley=true"
        );

        // Move into Warlord Varek's FOV and confirm he retains can_parley=true
        let varek_fp = ds
            .actors
            .iter()
            .find(|a| a.role == "dungeon_warlord")
            .unwrap()
            .footprint;
        ds.actors[0].footprint = Footprint::new(varek_fp.x, varek_fp.y + 5, 2, 2);
        ds.recompute_fov();
        let dview = build_game_view(&ds, &reg, Vec::new());
        let varek_view = dview
            .actors
            .iter()
            .find(|a| a.role == "dungeon_warlord")
            .unwrap();
        assert!(
            varek_view.can_parley,
            "Unaware Warlord Varek must retain can_parley=true when an unrelated faction is Alerted"
        );
    }

    #[test]
    fn test_game_view_fow_filtering_and_shadow_tiles_parity() {
        let reg = load_reg();
        let mut state = GameState::new_dungeon(42, Some("thief"), &reg).unwrap();
        let view = build_game_view(&state, &reg, Vec::new());

        // 1. FOW filtering: unseen actors and distant ground items (e.g. Ironcrown Seal) must not leak
        assert!(
            !view.actors.iter().any(|a| a.role == "dungeon_warlord"),
            "Warlord Varek must not leak into /api/state before explored/visible"
        );
        assert!(
            !view
                .ground_items
                .iter()
                .any(|g| g.item.def_id == "ironcrown_seal"),
            "Unexplored Ironcrown Seal must not leak into /api/state ground_items"
        );
        assert!(
            view.actors
                .iter()
                .filter(|a| !a.is_player)
                .all(|a| state.is_footprint_visible(Footprint::new(a.x, a.y, a.w, a.h))),
            "All living non-player actors in GameView must be within FOV"
        );

        // 2. shadow_tiles parity: every visible tile in view.shadow_tiles matches state.is_tile_in_shadow
        let w = state.grid.width as usize;
        for y in 0..state.grid.height as i32 {
            for x in 0..state.grid.width as i32 {
                let idx = (y as usize) * w + (x as usize);
                if state.visible[idx] || state.explored[idx] {
                    assert_eq!(
                        view.shadow_tiles[idx],
                        state.is_tile_in_shadow(x, y),
                        "view.shadow_tiles must match state.is_tile_in_shadow at ({x},{y})"
                    );
                } else {
                    assert!(
                        !view.shadow_tiles[idx],
                        "unexplored shadow_tiles must stay false at ({x},{y})"
                    );
                }
            }
        }

        // 3. Extinguishing a nearby brazier immediately flips lit tiles to shadow in view.shadow_tiles
        let prop_idx = state
            .props
            .iter()
            .position(|p| p.extinguishable && !p.extinguished && p.effective_light_radius() > 0.0)
            .expect("extinguishable brazier in dungeon");
        let (bx, by) = (state.props[prop_idx].x, state.props[prop_idx].y);
        state.actors[0].footprint = Footprint::new(bx, by + 2, 2, 2);
        state.recompute_fov();
        let before = build_game_view(&state, &reg, Vec::new());
        let check_idx = ((by + 2) as usize) * w + (bx as usize);
        assert!(
            !before.shadow_tiles[check_idx],
            "Tile beside lit brazier must not be in shadow"
        );
        state.props[prop_idx].extinguished = true;
        state.props[prop_idx].light_radius = 0.0;
        let after = build_game_view(&state, &reg, Vec::new());
        assert_eq!(
            after.shadow_tiles[check_idx],
            state.is_tile_in_shadow(bx, by + 2),
            "Extinguishing brazier must immediately update view.shadow_tiles"
        );
        assert!(
            after.player_in_shadow
                == state
                    .player()
                    .unwrap()
                    .footprint
                    .tiles()
                    .into_iter()
                    .all(|(tx, ty)| after.shadow_tiles[(ty as usize) * w + (tx as usize)]),
            "player_in_shadow must agree with view.shadow_tiles when not SPOTTED"
        );
    }

    #[test]
    fn test_village_view_invariants_and_all_doors_present() {
        let reg = load_reg();
        for pers in [2u32, 30u32, 92u32] {
            let mut spec = CharacterCreationSpec::level1_default(&reg);
            spec.skills.insert(SkillKind::Persuasion, pers);
            let mut state = GameState::new_village_with_character(42, &spec, &reg).unwrap();
            rpg_core::assert_village_invariants(&state, &reg);

            // At spawn (before exploring behind the shop), GameView.doors must already expose
            // every village LinkedDoor tile including the locked owned shop backroom door.
            let view_spawn = build_game_view(&state, &reg, Vec::new());
            let mut tile_door_ids = std::collections::BTreeSet::new();
            for tile in &state.grid.tiles {
                if let rpg_core::grid::TileKind::LinkedDoor { door_id, .. } = tile {
                    tile_door_ids.insert(*door_id);
                }
            }
            let view_door_ids: std::collections::BTreeSet<u32> =
                view_spawn.doors.iter().map(|d| d.door_id).collect();
            assert_eq!(
                view_door_ids, tile_door_ids,
                "GameView.doors must expose every village LinkedDoor tile (including locked backroom door)"
            );
            assert!(
                view_spawn.doors.iter().any(|d| d.locked && d.owner_id.is_some()),
                "GameView.doors must include the locked owned shop backroom door"
            );

            // Move player into sight of the shopkeeper semantically to check GameView merchant stock & CHA prices
            let (shop_id, shop_fp) = state
                .actors
                .iter()
                .find(|a| a.is_merchant && a.is_alive())
                .map(|a| (a.id, a.footprint))
                .expect("village shopkeeper");
            let p_id = state.player().unwrap().id;
            let near_shop = (0..state.grid.height as i32)
                .flat_map(|y| (0..state.grid.width as i32).map(move |x| Footprint::new(x, y, 2, 2)))
                .find(|fp| {
                    let d = fp.edge_distance(shop_fp);
                    d >= 1
                        && d <= 2
                        && !fp.overlaps(shop_fp)
                        && state.grid.can_place_footprint(*fp)
                        && state.is_footprint_free(*fp, Some(p_id))
                })
                .expect("walkable 2x2 footprint near shopkeeper");
            state.actors[0].footprint = near_shop;
            state.recompute_fov();

            let view = build_game_view(&state, &reg, Vec::new());
            let persuasion = state
                .player()
                .unwrap()
                .skill_value(SkillKind::Persuasion, &reg);
            let shop_view = view
                .actors
                .iter()
                .find(|a| a.id == shop_id)
                .expect("shopkeeper in GameView");
            for g in state
                .ground_items
                .iter()
                .filter(|g| g.item.owner_id == Some(shop_id))
            {
                let matches: Vec<_> = shop_view
                    .shop_items
                    .iter()
                    .filter(|si| si.item.instance_id == g.item.instance_id)
                    .collect();
                assert_eq!(
                    matches.len(),
                    1,
                    "Owned physical ground item {} must appear once in GameView shop_items",
                    g.item.instance_id
                );
                let si = matches[0];
                assert!(si.is_physical);
                let base = g.item.base_value(&reg);
                assert_eq!(si.base_value, base);
                assert_eq!(si.buy_price, compute_buy_price(base, persuasion));
                assert_eq!(si.item.sell_price, compute_sell_price(base, persuasion));
            }
        }
    }

    #[test]
    fn test_village_view_parity_50_seeds() {
        let reg = load_reg();
        for seed in 1..=50u64 {
            let pers = 2 + ((seed % 11) as u32) * 9;
            let mut spec = CharacterCreationSpec::level1_default(&reg);
            spec.skills.insert(SkillKind::Persuasion, pers);
            let mut state = GameState::new_village_with_character(seed, &spec, &reg)
                .unwrap_or_else(|e| panic!("seed={seed} village generation failed: {e}"));
            rpg_core::assert_village_invariants(&state, &reg);

            // At spawn, GameView.doors must expose every village LinkedDoor tile matching state.doors 1:1
            let view_spawn = build_game_view(&state, &reg, Vec::new());
            let mut tile_door_ids = std::collections::BTreeSet::new();
            for tile in &state.grid.tiles {
                if let rpg_core::grid::TileKind::LinkedDoor { door_id, .. } = tile {
                    tile_door_ids.insert(*door_id);
                }
            }
            let view_door_ids: std::collections::BTreeSet<u32> =
                view_spawn.doors.iter().map(|d| d.door_id).collect();
            assert_eq!(
                view_door_ids, tile_door_ids,
                "seed={seed}: GameView.doors must expose every village LinkedDoor tile"
            );
            for d in &view_spawn.doors {
                assert_eq!(
                    Some(d),
                    state.doors.get(&d.door_id),
                    "seed={seed}: GameView door #{} diverged from state.doors",
                    d.door_id
                );
            }
            assert!(
                view_spawn.doors.iter().any(|d| d.locked && d.owner_id.is_some()),
                "seed={seed}: GameView.doors must include the locked owned shop backroom door"
            );

            // Move player into unobstructed interior sight of the Shopkeeper and verify CHA pricing parity
            let (shop_id, shop_fp) = state
                .actors
                .iter()
                .find(|a| a.is_merchant && a.is_alive())
                .map(|a| (a.id, a.footprint))
                .expect("village shopkeeper");
            let p_id = state.player().unwrap().id;
            let near_shop = (0..state.grid.height as i32)
                .flat_map(|y| (0..state.grid.width as i32).map(move |x| Footprint::new(x, y, 2, 2)))
                .find(|fp| {
                    let d = fp.edge_distance(shop_fp);
                    d >= 1
                        && d <= 2
                        && !fp.overlaps(shop_fp)
                        && state.grid.can_place_footprint(*fp)
                        && state.is_footprint_free(*fp, Some(p_id))
                        && rpg_core::fov::has_line_of_sight(&state.grid, *fp, shop_fp)
                })
                .unwrap_or_else(|| panic!("seed={seed}: walkable 2x2 near shopkeeper"));
            state.actors[0].footprint = near_shop;
            state.recompute_fov();

            let view = build_game_view(&state, &reg, Vec::new());
            let persuasion = state
                .player()
                .unwrap()
                .skill_value(SkillKind::Persuasion, &reg);
            let shop_view = view
                .actors
                .iter()
                .find(|a| a.id == shop_id)
                .unwrap_or_else(|| panic!("seed={seed}: shopkeeper missing from GameView"));
            let core_cat = merchant_catalog_items(&state, shop_id);
            assert_eq!(
                shop_view.shop_items.len(),
                core_cat.len(),
                "seed={seed}: GameView shop_items count must match core merchant_catalog_items"
            );
            for (core_item, core_is_phys) in &core_cat {
                let sv = shop_view
                    .shop_items
                    .iter()
                    .find(|si| si.item.instance_id == core_item.instance_id)
                    .unwrap_or_else(|| {
                        panic!(
                            "seed={seed}: item {} missing from GameView shop_items",
                            core_item.instance_id
                        )
                    });
                assert_eq!(sv.is_physical, *core_is_phys);
                let base = core_item.base_value(&reg);
                assert_eq!(sv.base_value, base);
                assert_eq!(sv.buy_price, compute_buy_price(base, persuasion));
                assert_eq!(sv.item.sell_price, compute_sell_price(base, persuasion));
            }
        }
    }

    #[test]
    fn test_dungeon_view_invariants_and_explored_doors_consistent() {
        let reg = load_reg();
        let mut state = GameState::new_dungeon(42, None, &reg)
            .expect("generate Ironcrown Keep seed 42");
        rpg_core::assert_dungeon_invariants(&state);
        rpg_core::assert_dungeon_invariants_with_registry(&state, &reg);

        // Collect all LinkedDoor IDs present in grid tiles
        let mut tile_door_ids = std::collections::BTreeSet::new();
        for tile in &state.grid.tiles {
            if let rpg_core::grid::TileKind::LinkedDoor { door_id, .. } = tile {
                tile_door_ids.insert(*door_id);
            }
        }

        // At spawn: every door in GameView.doors must correspond to a known explored/visible tile door
        let view_spawn = build_game_view(&state, &reg, Vec::new());
        for d in &view_spawn.doors {
            assert!(
                tile_door_ids.contains(&d.door_id),
                "GameView.doors entry #{} has no LinkedDoor tile in grid",
                d.door_id
            );
            let expected = state
                .doors
                .get(&d.door_id)
                .expect("GameView.doors entry must exist in state.doors");
            assert_eq!(d, expected, "GameView.doors #{} diverged from state.doors", d.door_id);
        }

        // Once all dungeon tiles are explored, GameView.doors must expose every LinkedDoor cleanly
        for e in &mut state.explored {
            *e = true;
        }
        let view_explored = build_game_view(&state, &reg, Vec::new());
        let explored_door_ids: std::collections::BTreeSet<u32> =
            view_explored.doors.iter().map(|d| d.door_id).collect();
        assert_eq!(
            explored_door_ids, tile_door_ids,
            "Once explored, GameView.doors must match every LinkedDoor tile in Ironcrown Keep"
        );
        for d in &view_explored.doors {
            assert_eq!(
                Some(d),
                state.doors.get(&d.door_id),
                "Explored GameView.doors #{} metadata mismatch",
                d.door_id
            );
        }
    }
}
