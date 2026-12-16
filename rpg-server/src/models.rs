use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use rpg_core::items::{ArmourClass, HitZone};
use rpg_core::model_schema::{
    validate_armour_shape, validate_blueprint, validate_item_model, validate_tile_model,
    ArmourShapeBlueprint, ItemModelBlueprint, ModelBlueprint, TileModelBlueprint, TileThemeDef,
};
use rpg_core::{AccessoryKind, ContentRegistry};
use serde::{Deserialize, Serialize};

use crate::server::{
    armour_visual_from_inst, cloak_visual_from_inst, weapon_visual_from_inst, EquippedVisualPiece,
    WeaponVisual,
};

#[derive(Debug, Serialize)]
pub struct ModelsResponse {
    pub models: BTreeMap<String, ModelBlueprint>,
    pub armour_shapes: BTreeMap<String, ArmourShapeBlueprint>,
    pub lineup: Vec<String>,
    pub lineup_abominations: Vec<String>,
    pub all_ids: Vec<String>,
}

pub fn load_and_validate_models(
    data_dir: &Path,
) -> Result<BTreeMap<String, ModelBlueprint>, String> {
    let models_dir = data_dir.join("models");
    let entries = fs::read_dir(&models_dir).map_err(|e| {
        format!(
            "Failed to read models directory {}: {e}",
            models_dir.display()
        )
    })?;

    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed reading models dir entry: {e}"))?;
        let p = entry.path();
        if p.extension().and_then(|s| s.to_str()) == Some("json") {
            paths.push(p);
        }
    }
    paths.sort();

    if paths.is_empty() {
        return Err(format!(
            "No JSON model blueprints found in {}",
            models_dir.display()
        ));
    }

    let mut models = BTreeMap::new();
    for path in paths {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let text = fs::read_to_string(&path)
            .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
        let bp: ModelBlueprint = serde_json::from_str(&text)
            .map_err(|e| format!("Invalid JSON in {}: {e}", path.display()))?;
        if bp.id != stem {
            return Err(format!(
                "Model file {} has mismatched id '{}' (expected '{}')",
                path.display(),
                bp.id,
                stem
            ));
        }
        validate_blueprint(&bp)?;
        if models.insert(bp.id.clone(), bp).is_some() {
            return Err(format!("Duplicate model id '{stem}'"));
        }
    }

    Ok(models)
}

pub fn validate_creatures_reference_models(
    reg: &ContentRegistry,
    models: &BTreeMap<String, ModelBlueprint>,
) -> Result<(), String> {
    for c in reg.creatures.values() {
        if !models.contains_key(&c.model_id) {
            return Err(format!(
                "Creature '{}' references unknown model_id '{}'",
                c.id, c.model_id
            ));
        }
    }
    Ok(())
}

pub fn load_and_validate_armour_shapes(
    data_dir: &Path,
) -> Result<BTreeMap<String, ArmourShapeBlueprint>, String> {
    let shapes_dir = data_dir.join("armour_shapes");
    let entries = fs::read_dir(&shapes_dir).map_err(|e| {
        format!(
            "Failed to read armour_shapes directory {}: {e}",
            shapes_dir.display()
        )
    })?;

    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed reading armour_shapes dir entry: {e}"))?;
        let p = entry.path();
        if p.extension().and_then(|s| s.to_str()) == Some("json") {
            paths.push(p);
        }
    }
    paths.sort();

    if paths.is_empty() {
        return Err(format!(
            "No JSON armour shape blueprints found in {}",
            shapes_dir.display()
        ));
    }

    let mut shapes = BTreeMap::new();
    for path in paths {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let text = fs::read_to_string(&path)
            .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
        let shape: ArmourShapeBlueprint = serde_json::from_str(&text)
            .map_err(|e| format!("Invalid JSON in {}: {e}", path.display()))?;
        if shape.id != stem {
            return Err(format!(
                "Armour shape file {} has mismatched id '{}' (expected '{}')",
                path.display(),
                shape.id,
                stem
            ));
        }
        validate_armour_shape(&shape)?;
        if shapes.insert(shape.id.clone(), shape).is_some() {
            return Err(format!("Duplicate armour shape id '{stem}'"));
        }
    }

    Ok(shapes)
}

pub fn validate_armour_defs_have_shapes(
    reg: &ContentRegistry,
    shapes: &BTreeMap<String, ArmourShapeBlueprint>,
) -> Result<(), String> {
    for a in reg.armour.values() {
        let found = shapes
            .values()
            .any(|s| s.zone == Some(a.zone) && s.armour_class == a.armour_class);
        if !found {
            return Err(format!(
                "Armour '{}' ({:?}, {:?}) has no matching JSON armour shape",
                a.id, a.zone, a.armour_class
            ));
        }
    }
    for acc in reg.accessories.values() {
        if acc.slot_kind == AccessoryKind::Cloak
            && !shapes
                .values()
                .any(|s| s.accessory == Some(AccessoryKind::Cloak))
        {
            return Err(format!(
                "Cloak accessory '{}' has no matching JSON cloak shape",
                acc.id
            ));
        }
    }
    Ok(())
}

fn collect_showcase_ids(models: &BTreeMap<String, ModelBlueprint>, group: &str) -> Vec<String> {
    let mut entries: Vec<(u32, String)> = models
        .values()
        .filter(|m| m.showcase_group.as_deref() == Some(group))
        .map(|m| (m.showcase_order.unwrap_or(u32::MAX), m.id.clone()))
        .collect();
    entries.sort();
    entries.into_iter().map(|(_, id)| id).collect()
}

pub fn build_models_response(data_dir: &Path) -> Result<ModelsResponse, String> {
    let models = load_and_validate_models(data_dir)?;
    let armour_shapes = load_and_validate_armour_shapes(data_dir)?;
    let mut lineup = collect_showcase_ids(&models, "core");
    if lineup.is_empty() {
        lineup = models.keys().cloned().collect();
    }
    let lineup_abominations = collect_showcase_ids(&models, "abominations");
    let all_ids: Vec<String> = models.keys().cloned().collect();
    Ok(ModelsResponse {
        models,
        armour_shapes,
        lineup,
        lineup_abominations,
        all_ids,
    })
}

#[derive(Debug, Serialize)]
pub struct ItemModelsResponse {
    pub item_models: BTreeMap<String, ItemModelBlueprint>,
    pub all_ids: Vec<String>,
}

pub fn load_and_validate_item_models(
    data_dir: &Path,
) -> Result<BTreeMap<String, ItemModelBlueprint>, String> {
    let dir = data_dir.join("item_models");
    let entries = fs::read_dir(&dir).map_err(|e| {
        format!(
            "Failed to read item_models directory {}: {e}",
            dir.display()
        )
    })?;

    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed reading item_models dir entry: {e}"))?;
        let p = entry.path();
        if p.extension().and_then(|s| s.to_str()) == Some("json") {
            paths.push(p);
        }
    }
    paths.sort();

    if paths.is_empty() {
        return Err(format!(
            "No JSON item model blueprints found in {}",
            dir.display()
        ));
    }

    let mut item_models = BTreeMap::new();
    for path in paths {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let text = fs::read_to_string(&path)
            .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
        let bp: ItemModelBlueprint = serde_json::from_str(&text)
            .map_err(|e| format!("Invalid JSON in {}: {e}", path.display()))?;
        if bp.id != stem {
            return Err(format!(
                "Item model file {} has mismatched id '{}' (expected '{}')",
                path.display(),
                bp.id,
                stem
            ));
        }
        validate_item_model(&bp)?;
        if item_models.insert(bp.id.clone(), bp).is_some() {
            return Err(format!("Duplicate item model id '{stem}'"));
        }
    }

    Ok(item_models)
}

pub fn validate_items_reference_item_models(
    reg: &ContentRegistry,
    item_models: &BTreeMap<String, ItemModelBlueprint>,
) -> Result<(), String> {
    for w in reg.weapons.values() {
        let icon_id = w.icon_model_id.as_deref().unwrap_or(&w.silhouette);
        let Some(model) = item_models.get(icon_id) else {
            return Err(format!(
                "Weapon '{}' references unknown item model '{}'",
                w.id, icon_id
            ));
        };
        if model.tip_anchor.is_none() {
            return Err(format!(
                "Weapon '{}' item model '{}' must declare a tip_anchor striking point",
                w.id, icon_id
            ));
        }
        if w.attack_style == rpg_core::AttackStyle::Bow2h
            && model.mount_socket != Some(rpg_core::model_schema::ModelSocket::OffHand)
        {
            return Err(format!(
                "Bow weapon '{}' item model '{}' must mount in the OffHand",
                w.id, icon_id
            ));
        }
    }
    for a in reg.armour.values() {
        let icon_id = a.icon_model_id.as_deref().unwrap_or(&a.silhouette);
        if !item_models.contains_key(icon_id) {
            return Err(format!(
                "Armour '{}' references unknown item model '{}'",
                a.id, icon_id
            ));
        }
    }
    for a in reg.accessories.values() {
        let icon_id = a.icon_model_id.as_deref().unwrap_or(&a.silhouette);
        if !item_models.contains_key(icon_id) {
            return Err(format!(
                "Accessory '{}' references unknown item model '{}'",
                a.id, icon_id
            ));
        }
    }
    for c in reg.consumables.values() {
        let icon_id = c.icon_model_id.as_deref().unwrap_or(&c.silhouette);
        if !item_models.contains_key(icon_id) {
            return Err(format!(
                "Consumable '{}' references unknown item model '{}'",
                c.id, icon_id
            ));
        }
    }
    Ok(())
}

pub fn build_item_models_response(data_dir: &Path) -> Result<ItemModelsResponse, String> {
    let item_models = load_and_validate_item_models(data_dir)?;
    let all_ids: Vec<String> = item_models.keys().cloned().collect();
    Ok(ItemModelsResponse {
        item_models,
        all_ids,
    })
}

#[derive(Debug, Serialize)]
pub struct TileModelsResponse {
    pub tile_models: BTreeMap<String, TileModelBlueprint>,
    pub theme: TileThemeDef,
    pub tiles_group: Vec<String>,
    pub weird_props_group: Vec<String>,
    pub all_ids: Vec<String>,
}

pub fn load_and_validate_tile_models(
    data_dir: &Path,
) -> Result<BTreeMap<String, TileModelBlueprint>, String> {
    let dir = data_dir.join("tile_models");
    let entries = fs::read_dir(&dir).map_err(|e| {
        format!(
            "Failed to read tile_models directory {}: {e}",
            dir.display()
        )
    })?;

    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed reading tile_models dir entry: {e}"))?;
        let p = entry.path();
        if p.extension().and_then(|s| s.to_str()) == Some("json") {
            paths.push(p);
        }
    }
    paths.sort();

    if paths.is_empty() {
        return Err(format!(
            "No JSON tile model blueprints found in {}",
            dir.display()
        ));
    }

    let mut tile_models = BTreeMap::new();
    for path in paths {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let text = fs::read_to_string(&path)
            .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
        let bp: TileModelBlueprint = serde_json::from_str(&text)
            .map_err(|e| format!("Invalid JSON in {}: {e}", path.display()))?;
        if bp.id != stem {
            return Err(format!(
                "Tile model file {} has mismatched id '{}' (expected '{}')",
                path.display(),
                bp.id,
                stem
            ));
        }
        validate_tile_model(&bp)?;
        if tile_models.insert(bp.id.clone(), bp).is_some() {
            return Err(format!("Duplicate tile model id '{stem}'"));
        }
    }

    Ok(tile_models)
}

pub fn validate_tiles_reference_tile_models(
    reg: &ContentRegistry,
    tile_models: &BTreeMap<String, TileModelBlueprint>,
) -> Result<(), String> {
    for (kind, mapping) in &reg.tile_theme.tiles {
        if !tile_models.contains_key(&mapping.tile_model_id) {
            return Err(format!(
                "tiles.toml mapping '{kind}' references unknown tile_model_id '{}'",
                mapping.tile_model_id
            ));
        }
    }
    for (idx, prop) in reg.tile_theme.props.iter().enumerate() {
        if !tile_models.contains_key(&prop.tile_model_id) {
            return Err(format!(
                "tiles.toml prop[{idx}] references unknown tile_model_id '{}'",
                prop.tile_model_id
            ));
        }
    }
    Ok(())
}

fn collect_tile_showcase_ids(
    tile_models: &BTreeMap<String, TileModelBlueprint>,
    group: &str,
) -> Vec<String> {
    let mut entries: Vec<(u32, String)> = tile_models
        .values()
        .filter(|m| m.showcase_group.as_deref() == Some(group))
        .map(|m| (m.showcase_order.unwrap_or(u32::MAX), m.id.clone()))
        .collect();
    entries.sort();
    entries.into_iter().map(|(_, id)| id).collect()
}

pub fn build_tile_models_response(
    data_dir: &Path,
    reg: &ContentRegistry,
) -> Result<TileModelsResponse, String> {
    let tile_models = load_and_validate_tile_models(data_dir)?;
    validate_tiles_reference_tile_models(reg, &tile_models)?;
    let tiles_group = collect_tile_showcase_ids(&tile_models, "tiles");
    let weird_props_group = collect_tile_showcase_ids(&tile_models, "weird_props");
    let all_ids: Vec<String> = tile_models.keys().cloned().collect();
    Ok(TileModelsResponse {
        tile_models,
        theme: reg.tile_theme.clone(),
        tiles_group,
        weird_props_group,
        all_ids,
    })
}

#[derive(Debug, Deserialize)]
struct LabGearPresetDef {
    id: String,
    label: String,
    #[serde(default)]
    main_hand: Option<String>,
    #[serde(default)]
    off_hand: Option<String>,
    #[serde(default)]
    cloak: Option<String>,
    #[serde(default)]
    armoured: bool,
}

#[derive(Debug, Deserialize)]
struct LabGearFile {
    armour: Vec<String>,
    presets: Vec<LabGearPresetDef>,
}

#[derive(Serialize, Clone, Default)]
pub struct LabGearSlots {
    pub main_hand: Option<String>,
    pub off_hand: Option<String>,
    pub head: Option<String>,
    pub torso: Option<String>,
    pub hands: Option<String>,
    pub legs: Option<String>,
    pub feet: Option<String>,
    pub cloak: Option<String>,
}

#[derive(Serialize)]
pub struct LabGearPreset {
    pub id: String,
    pub label: String,
    pub attack_style: Option<String>,
    pub armour: Vec<EquippedVisualPiece>,
    pub cloak: Option<EquippedVisualPiece>,
    pub mh: Option<WeaponVisual>,
    pub oh: Option<WeaponVisual>,
    pub slots: LabGearSlots,
}

#[derive(Serialize)]
pub struct LabWeaponEntry {
    pub id: String,
    pub name: String,
    pub hand_slot: String,
    pub weapon_class: String,
    pub default_material: String,
    pub droppable: bool,
    pub visual_1h: WeaponVisual,
    pub visual_2h: WeaponVisual,
}

#[derive(Serialize)]
pub struct LabArmourEntry {
    pub id: String,
    pub name: String,
    pub zone: HitZone,
    pub armour_class: ArmourClass,
    pub default_material: String,
    pub visual: EquippedVisualPiece,
}

#[derive(Serialize)]
pub struct LabAccessoryEntry {
    pub id: String,
    pub name: String,
    pub slot_kind: String,
    pub default_material: String,
    pub visual: Option<EquippedVisualPiece>,
}

#[derive(Serialize)]
pub struct LabMaterialEntry {
    pub id: String,
    pub name: String,
    pub color_hex: String,
    pub color_rgb: [u8; 3],
    pub trim_rgb: [u8; 3],
    pub metalness: f32,
    pub roughness: f32,
}

#[derive(Serialize)]
pub struct LabGearCatalog {
    pub weapons: Vec<LabWeaponEntry>,
    pub armour: Vec<LabArmourEntry>,
    pub accessories: Vec<LabAccessoryEntry>,
    pub materials: Vec<LabMaterialEntry>,
}

#[derive(Serialize)]
pub struct LabGearResponse {
    pub presets: Vec<LabGearPreset>,
    pub catalog: LabGearCatalog,
}

/// Resolves `data/model_lab_gear.json` presets and full item/armour/material catalogs through
/// `ContentRegistry` so `/model-lab` renders real visuals without hardcoded item IDs.
pub fn build_lab_gear_response(
    data_dir: &Path,
    reg: &ContentRegistry,
) -> Result<LabGearResponse, String> {
    let path = data_dir.join("model_lab_gear.json");
    let text =
        fs::read_to_string(&path).map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
    let file: LabGearFile = serde_json::from_str(&text)
        .map_err(|e| format!("Invalid JSON in {}: {e}", path.display()))?;
    let mut next_id = 1u64;
    let mut seen = std::collections::BTreeSet::new();
    let mut presets = Vec::new();
    for def in &file.presets {
        if !seen.insert(def.id.clone()) {
            return Err(format!("Duplicate lab gear preset '{}'", def.id));
        }
        let mut weapon =
            |id: &Option<String>, off_occupied: bool| -> Result<Option<WeaponVisual>, String> {
                let Some(id) = id else { return Ok(None) };
                let inst = reg.instantiate_weapon(next_id, id, None)?;
                next_id += 1;
                Ok(weapon_visual_from_inst(&inst, reg, off_occupied))
            };
        let mh = weapon(&def.main_hand, def.off_hand.is_some())?;
        let oh = weapon(&def.off_hand, true)?;
        let mut slots = LabGearSlots {
            main_hand: def.main_hand.clone(),
            off_hand: def.off_hand.clone(),
            cloak: def.cloak.clone(),
            ..Default::default()
        };
        let mut armour_visuals = Vec::new();
        if def.armoured {
            for id in &file.armour {
                let inst = reg.instantiate_armour(next_id, id, None)?;
                next_id += 1;
                let piece = armour_visual_from_inst(&inst, reg)
                    .ok_or_else(|| format!("Lab armour '{id}' has no visual"))?;
                if let Some(arm_def) = reg.armour.get(id) {
                    match arm_def.zone {
                        HitZone::Head => slots.head = Some(id.clone()),
                        HitZone::Torso => slots.torso = Some(id.clone()),
                        HitZone::Hands => slots.hands = Some(id.clone()),
                        HitZone::Legs => slots.legs = Some(id.clone()),
                        HitZone::Feet => slots.feet = Some(id.clone()),
                    }
                }
                armour_visuals.push(piece);
            }
        }
        let cloak = if let Some(cloak_id) = &def.cloak {
            let inst = reg.instantiate_accessory(next_id, cloak_id)?;
            next_id += 1;
            Some(
                cloak_visual_from_inst(&inst, reg)
                    .ok_or_else(|| format!("Lab cloak '{cloak_id}' has no visual"))?,
            )
        } else {
            None
        };
        presets.push(LabGearPreset {
            id: def.id.clone(),
            label: def.label.clone(),
            attack_style: mh.as_ref().map(|w| w.attack_style().to_string()),
            armour: armour_visuals,
            cloak,
            mh,
            oh,
            slots,
        });
    }
    if presets.is_empty() {
        return Err("model_lab_gear.json must define at least one preset".to_string());
    }

    let mut weapons = Vec::with_capacity(reg.weapons.len());
    for w in reg.weapons.values() {
        let inst = reg.instantiate_weapon(next_id, &w.id, None)?;
        next_id += 1;
        let visual_1h = weapon_visual_from_inst(&inst, reg, true)
            .ok_or_else(|| format!("Lab weapon '{}' has no 1h visual", w.id))?;
        let visual_2h = weapon_visual_from_inst(&inst, reg, false)
            .ok_or_else(|| format!("Lab weapon '{}' has no 2h visual", w.id))?;
        weapons.push(LabWeaponEntry {
            id: w.id.clone(),
            name: w.name.clone(),
            hand_slot: format!("{:?}", w.hand_slot),
            weapon_class: w.weapon_class.clone(),
            default_material: w.default_material.clone(),
            droppable: w.droppable,
            visual_1h,
            visual_2h,
        });
    }

    let mut armour = Vec::with_capacity(reg.armour.len());
    for a in reg.armour.values() {
        let inst = reg.instantiate_armour(next_id, &a.id, None)?;
        next_id += 1;
        let visual = armour_visual_from_inst(&inst, reg)
            .ok_or_else(|| format!("Lab armour '{}' has no visual", a.id))?;
        armour.push(LabArmourEntry {
            id: a.id.clone(),
            name: a.name.clone(),
            zone: a.zone,
            armour_class: a.armour_class,
            default_material: a.default_material.clone(),
            visual,
        });
    }

    let mut accessories = Vec::with_capacity(reg.accessories.len());
    for acc in reg.accessories.values() {
        let inst = reg.instantiate_accessory(next_id, &acc.id)?;
        next_id += 1;
        let visual = cloak_visual_from_inst(&inst, reg);
        accessories.push(LabAccessoryEntry {
            id: acc.id.clone(),
            name: acc.name.clone(),
            slot_kind: format!("{:?}", acc.slot_kind),
            default_material: acc.material_id.clone(),
            visual,
        });
    }

    let materials = reg
        .materials
        .values()
        .map(|m| LabMaterialEntry {
            id: m.id.clone(),
            name: m.name.clone(),
            color_hex: m.color_hex.clone(),
            color_rgb: m.color_rgb,
            trim_rgb: m.trim_rgb,
            metalness: m.metalness,
            roughness: m.roughness,
        })
        .collect();

    Ok(LabGearResponse {
        presets,
        catalog: LabGearCatalog {
            weapons,
            armour,
            accessories,
            materials,
        },
    })
}

#[derive(Deserialize)]
struct DuelDefaultLoadout {
    main_hand: String,
    off_hand: String,
    armoured: bool,
}

#[derive(Deserialize)]
struct DuelWeaponKinematicsDef {
    contact_y: f32,
    tip_y: f32,
    #[serde(default)]
    offhand_grip_y: Option<f32>,
}

#[derive(Deserialize)]
struct DuelExtraWeaponDef {
    id: String,
    name: String,
    hand_slot: String,
    weapon_class: String,
    attack_style: String,
    silhouette: String,
    material_id: String,
    visual_length: f32,
    contact_y: f32,
    tip_y: f32,
    #[serde(default)]
    offhand_grip_y: Option<f32>,
}

#[derive(Deserialize)]
struct DuelOpponentDef {
    id: String,
    name: String,
    role: String,
    model_id: String,
    idle_height: f32,
    default_main_hand: String,
    default_off_hand: String,
    armoured: bool,
    tint: [u8; 3],
}

#[derive(Deserialize)]
struct DuelWeaponsFile {
    default_fighter1: DuelDefaultLoadout,
    default_fighter2: DuelDefaultLoadout,
    #[serde(default)]
    opponents: Vec<DuelOpponentDef>,
    armour_sets: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    weapon_kinematics: BTreeMap<String, DuelWeaponKinematicsDef>,
    #[serde(default)]
    extra_weapons: Vec<DuelExtraWeaponDef>,
}

#[derive(Serialize)]
pub struct DuelLoadoutDefaults {
    pub main_hand: String,
    pub off_hand: String,
    pub armoured: bool,
}

#[derive(Serialize)]
pub struct DuelWeaponEntry {
    pub id: String,
    pub name: String,
    pub hand_slot: String,
    pub weapon_class: String,
    pub attack_style: String,
    pub silhouette: String,
    pub visual_length: f32,
    pub contact_y: f32,
    pub tip_y: f32,
    pub offhand_grip_y: Option<f32>,
    pub visual: WeaponVisual,
}

#[derive(Serialize)]
pub struct DuelOpponentEntry {
    pub id: String,
    pub name: String,
    pub role: String,
    pub model_id: String,
    pub idle_height: f32,
    pub default_main_hand: String,
    pub default_off_hand: String,
    pub armoured: bool,
    pub tint: [u8; 3],
}

#[derive(Serialize)]
pub struct DuelCatalogResponse {
    pub weapons: Vec<DuelWeaponEntry>,
    pub offhand_weapons: Vec<DuelWeaponEntry>,
    pub opponents: Vec<DuelOpponentEntry>,
    pub armour_sets: BTreeMap<String, Vec<EquippedVisualPiece>>,
    pub default_fighter1: DuelLoadoutDefaults,
    pub default_fighter2: DuelLoadoutDefaults,
}

pub fn build_duel_catalog_response(
    data_dir: &Path,
    reg: &ContentRegistry,
) -> Result<DuelCatalogResponse, String> {
    let path = data_dir.join("duel_weapons.json");
    let text =
        fs::read_to_string(&path).map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
    let file: DuelWeaponsFile = serde_json::from_str(&text)
        .map_err(|e| format!("Invalid JSON in {}: {e}", path.display()))?;

    let mut next_id = 1000u64;
    let mut weapons = Vec::new();
    let mut offhand_weapons = Vec::new();

    for w in reg.weapons.values() {
        if w.weapon_class == "Natural" {
            continue;
        }
        let inst = reg.instantiate_weapon(next_id, &w.id, None)?;
        next_id += 1;
        let is_two_hand = matches!(w.hand_slot, rpg_core::items::HandSlot::TwoHand);
        let is_off_hand = matches!(w.hand_slot, rpg_core::items::HandSlot::OffHand);
        let visual = weapon_visual_from_inst(&inst, reg, !is_two_hand)
            .ok_or_else(|| format!("Duel weapon '{}' has no visual", w.id))?;
        let kin = file.weapon_kinematics.get(&w.id);
        let entry = DuelWeaponEntry {
            id: w.id.clone(),
            name: w.name.clone(),
            hand_slot: format!("{:?}", w.hand_slot),
            weapon_class: w.weapon_class.clone(),
            attack_style: visual.attack_style().to_string(),
            silhouette: w.silhouette.clone(),
            visual_length: w.visual_length,
            contact_y: kin.map(|k| k.contact_y).unwrap_or(w.visual_length * 0.72),
            tip_y: kin.map(|k| k.tip_y).unwrap_or(w.visual_length),
            offhand_grip_y: kin.and_then(|k| k.offhand_grip_y),
            visual,
        };
        if is_off_hand {
            offhand_weapons.push(entry);
        } else {
            if w.weapon_class == "Dagger" {
                let off_visual = weapon_visual_from_inst(&inst, reg, true)
                    .ok_or_else(|| format!("Duel offhand weapon '{}' has no visual", w.id))?;
                offhand_weapons.push(DuelWeaponEntry {
                    id: entry.id.clone(),
                    name: entry.name.clone(),
                    hand_slot: "OffHand".to_string(),
                    weapon_class: entry.weapon_class.clone(),
                    attack_style: entry.attack_style.clone(),
                    silhouette: entry.silhouette.clone(),
                    visual_length: entry.visual_length,
                    contact_y: entry.contact_y,
                    tip_y: entry.tip_y,
                    offhand_grip_y: None,
                    visual: off_visual,
                });
            }
            weapons.push(entry);
        }
    }

    for extra in &file.extra_weapons {
        let mat = reg.materials.get(&extra.material_id);
        let visual = WeaponVisual {
            hand_slot: extra.hand_slot.clone(),
            attack_style: extra.attack_style.clone(),
            silhouette: extra.silhouette.clone(),
            icon_model_id: extra.silhouette.clone(),
            color_rgb: mat.map(|m| m.color_rgb).unwrap_or([182, 188, 198]),
            trim_rgb: mat.map(|m| m.trim_rgb).unwrap_or([110, 95, 78]),
            metalness: mat.map(|m| m.metalness).unwrap_or(0.65),
            roughness: mat.map(|m| m.roughness).unwrap_or(0.35),
            visual_length: extra.visual_length,
        };
        weapons.push(DuelWeaponEntry {
            id: extra.id.clone(),
            name: extra.name.clone(),
            hand_slot: extra.hand_slot.clone(),
            weapon_class: extra.weapon_class.clone(),
            attack_style: extra.attack_style.clone(),
            silhouette: extra.silhouette.clone(),
            visual_length: extra.visual_length,
            contact_y: extra.contact_y,
            tip_y: extra.tip_y,
            offhand_grip_y: extra.offhand_grip_y,
            visual,
        });
    }

    let mut armour_sets = BTreeMap::new();
    for (set_id, piece_ids) in &file.armour_sets {
        let mut visuals = Vec::new();
        for piece_id in piece_ids {
            let inst = reg.instantiate_armour(next_id, piece_id, None)?;
            next_id += 1;
            let piece = armour_visual_from_inst(&inst, reg)
                .ok_or_else(|| format!("Duel armour '{piece_id}' has no visual"))?;
            visuals.push(piece);
        }
        armour_sets.insert(set_id.clone(), visuals);
    }

    let opponents = file
        .opponents
        .into_iter()
        .map(|o| DuelOpponentEntry {
            id: o.id,
            name: o.name,
            role: o.role,
            model_id: o.model_id,
            idle_height: o.idle_height,
            default_main_hand: o.default_main_hand,
            default_off_hand: o.default_off_hand,
            armoured: o.armoured,
            tint: o.tint,
        })
        .collect();

    Ok(DuelCatalogResponse {
        weapons,
        offhand_weapons,
        opponents,
        armour_sets,
        default_fighter1: DuelLoadoutDefaults {
            main_hand: file.default_fighter1.main_hand,
            off_hand: file.default_fighter1.off_hand,
            armoured: file.default_fighter1.armoured,
        },
        default_fighter2: DuelLoadoutDefaults {
            main_hand: file.default_fighter2.main_hand,
            off_hand: file.default_fighter2.off_hand,
            armoured: file.default_fighter2.armoured,
        },
    })
}
