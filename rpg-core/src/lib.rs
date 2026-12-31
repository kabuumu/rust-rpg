pub mod actor;
pub mod ai;
pub mod combat;
pub mod dialogue;
pub mod dungeon;
pub mod dungeon_invariants;
pub mod equipment;
pub mod fov;
pub mod game;
pub mod grid;
pub mod hash;
pub mod items;
pub mod magic;
pub mod model_schema;
pub mod preview;
pub mod shrine;
pub mod village_gen;
pub mod village_invariants;
pub mod world;
pub mod world_gen;

pub use actor::{
    preview_character_creation, AlertState, CharacterCreationPreview, CharacterCreationSpec,
    DeathInfo, Disposition, SkillProgress,
};
pub use dialogue::{
    ActiveDialogue, DialogueChoiceDef, DialogueCondition, DialogueDef, DialogueEffect,
    DialogueNodeDef, DialogueSkillCheck, QuestDef, QuestObjective, QuestStatus,
};
pub use equipment::{AccessorySlot, EquipSlot, GridItemPlacement, InventoryGrid, PaperdollSlot};
pub use game::{
    actor_hearing_radius, can_backstab_target, can_enemy_see_player,
    can_enemy_see_player_with_props, compute_enemy_hearing_range, compute_enemy_vision_cone,
    compute_enemy_vision_cone_with_props, compute_noise_tiles, emit_distraction_noise, emit_noise,
    emit_noise_with_volume, is_footprint_in_shadow_with_props, is_in_vision_cone,
    is_tile_in_shadow_with_props, merchant_catalog_items, move_noise_profile, move_noise_radius,
    noise_turn_threshold, step_action, CampaignResolution, GameEvent, GameState, InitiativeEntry,
    NoiseReaction, PlayerAction, PlaythroughTelemetry, VictorySummary, VILLAGE_HEALER_BASE_COST,
};
pub use grid::{DoorState, TileSurface, ZoneId, ZonePortal};
pub use hash::state_hash;
pub use items::{
    cha_buy_pct, cha_sell_pct, compute_buy_price, compute_sell_price, AccessoryKind, ArmourClass,
    AttackStyle, CampaignVillageConfig, CharacterPresetDef, ContentRegistry, ContentSources,
    DungeonConfig, EquipSocket, HitZone, PatronEffectDef, PatronEffectKind, PatronVowKind,
    PatronVowRule, ProgressionConfig, ShrineConfig, SkillKind, StartingKitDef,
};
pub use magic::{
    compute_backlash, compute_detonation_tiles, compute_shaping_strain, compute_spell_damage,
    compute_spell_damage_at_distance, compute_spell_tiles, compute_spell_tiles_scaled,
    distance_attenuation_multipliers, effective_containment_skill,
    effective_shaped_containment_skill, max_cast_reach, min_breakthrough_tier,
    safe_containment_tier, ActiveTileHazard, AttenuationConfig, ChannelingState,
    ContainmentConfig, FlammabilityConfig, MagicConfig, MagicSchoolDef, MagicXpConfig,
    PropFlammabilityDef, SpellDef, SpellShape, SpellTierDef, SurfaceFlammabilityDef,
    TileHazardDef,
};
pub use preview::{preview_action, ActionPreview, TargetOutcomePreview};
pub use dungeon_invariants::{
    assert_dungeon_invariants, assert_dungeon_invariants_with_registry, dungeon_bfs_reachable,
    dungeon_bfs_reachable_unseen, validate_dungeon_invariants,
    validate_dungeon_invariants_with_registry,
};
pub use village_gen::generate_campaign_village;
pub use village_invariants::{
    assert_village_invariants, validate_village_invariants, village_bfs_reachable,
    village_layout_fingerprint, VillageLayoutFingerprint,
};
pub use world::{
    CardinalDir, GlobalTileCoord, MacroCell, MacroCoord, MacroTerrain, SiteKind, SubRegionBox,
    WorldMap, WorldSite,
};
