use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::actor::{Actor, AlertState, CharacterCreationSpec, Disposition};
use crate::equipment::EquipSlot;
use crate::grid::{DoorState, TileGrid, TileKind, TileSurface, ZonePortal};
use crate::items::{AiArchetype, ContentRegistry, HandSlot, ItemInstance};
use crate::model_schema::DungeonPropPlacement;
use crate::world::SubRegionBox;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroundItem {
    pub x: i32,
    pub y: i32,
    pub item: ItemInstance,
}

pub struct GeneratedSlice {
    pub grid: TileGrid,
    pub actors: Vec<Actor>,
    pub ground_items: Vec<GroundItem>,
    pub props: Vec<DungeonPropPlacement>,
}

pub struct GeneratedDungeon {
    pub slice: GeneratedSlice,
    pub doors: BTreeMap<u32, DoorState>,
    pub sub_regions: Vec<SubRegionBox>,
    pub archetype_id: String,
    pub character_spec: Option<CharacterCreationSpec>,
    pub starting_weapons: Vec<String>,
}

pub struct GeneratedVillage {
    pub slice: GeneratedSlice,
    pub doors: BTreeMap<u32, DoorState>,
    pub portals: Vec<ZonePortal>,
    pub sub_regions: Vec<SubRegionBox>,
    /// Walkable interior bounding box `(x, y, w, h)` of the Militia Sparring Yard, if present.
    pub sparring_yard_bounds: Option<(i32, i32, i32, i32)>,
    pub archetype_id: String,
    pub character_spec: Option<CharacterCreationSpec>,
    pub starting_weapons: Vec<String>,
    pub player_spawn: (i32, i32),
    pub gate_return_spawn: (i32, i32),
    pub attempts_used: u32,
}

/// Validate and apply up to 2 player-selected starting weapons from `progression.toml` `starter_weapons`.
/// Weapon #1 is equipped in `MainHand` (clearing off-hand if `TwoHand`). Weapon #2 is placed in `inventory`.
/// If any selected weapon requires ammo, one stack of matching ammo is added to `inventory` data-driven from `reg.ammo`.
pub fn apply_starting_weapons(
    actor: &mut Actor,
    starting_weapons: &[String],
    next_item_id: &mut u64,
    reg: &ContentRegistry,
) -> Result<(), String> {
    if starting_weapons.is_empty() {
        return Ok(());
    }
    if starting_weapons.len() > 2 {
        return Err(format!(
            "At most 2 starting weapons allowed (got {})",
            starting_weapons.len()
        ));
    }
    let allowed = &reg.progression.starter_weapons;
    let mut seen: Vec<&str> = Vec::new();
    for wid in starting_weapons {
        if !allowed.is_empty() && !allowed.iter().any(|a| a == wid) {
            return Err(format!("Weapon '{wid}' is not in starter_weapons"));
        }
        if !reg.weapons.contains_key(wid) {
            return Err(format!("Unknown weapon '{wid}'"));
        }
        if seen.contains(&wid.as_str()) {
            return Err(format!("Duplicate starting weapon '{wid}'"));
        }
        seen.push(wid.as_str());
    }

    // Replace stat-tier granted weapons in backpack (non-shield weapons) so choosing explicit
    // `starting_weapons` never produces duplicate weapons (e.g. 2x War Pick / 2x Bow) or
    // unrequested extra stat-tier weapons. Also prune unrequested ammo if no chosen weapon uses it.
    let mut needs_ammo_types: Vec<String> = Vec::new();
    for wid in starting_weapons {
        if let Some(ref atype) = reg.weapons.get(wid).and_then(|w| w.ammo_type.clone()) {
            if !needs_ammo_types.iter().any(|t| t == atype) {
                needs_ammo_types.push(atype.clone());
            }
        }
    }
    actor.inventory.placements.retain(|p| match &p.item.kind {
        crate::items::ItemKind::Weapon(wid) => reg
            .weapons
            .get(wid)
            .is_some_and(|w| w.hand_slot == HandSlot::OffHand)
            && !starting_weapons.iter().any(|sw| sw == wid),
        crate::items::ItemKind::Ammo(aid) => reg
            .ammo
            .get(aid)
            .is_some_and(|a| needs_ammo_types.iter().any(|t| t == &a.ammo_type)),
        _ => true,
    });
    if actor
        .equipment
        .off_hand
        .as_ref()
        .is_some_and(|i| starting_weapons.iter().any(|wid| wid == i.def_id()))
    {
        actor.equipment.off_hand = None;
    }

    for (idx, wid) in starting_weapons.iter().enumerate() {
        let wdef = reg.weapons.get(wid).unwrap();
        let iid = *next_item_id;
        *next_item_id += 1;
        let inst = reg.instantiate_weapon(iid, wid, None)?;
        if idx == 0 {
            if wdef.hand_slot == HandSlot::TwoHand {
                actor.equipment.off_hand = None;
            }
            let _ = actor.equipment.equip_item(inst, Some(EquipSlot::MainHand), reg)?;
        } else {
            let _ = actor.inventory.auto_place_item(inst, reg);
        }
    }

    // Ensure matching ammo exists for any chosen ranged weapon (resolved from ContentRegistry)
    for atype in needs_ammo_types {
        let already_has = actor.inventory.placements.iter().any(|p| {
            reg.ammo
                .get(p.item.def_id())
                .is_some_and(|a| a.ammo_type == atype)
        });
        if !already_has {
            if let Some((ammo_id, _)) = reg.ammo.iter().find(|(_, a)| a.ammo_type == atype) {
                let iid = *next_item_id;
                *next_item_id += 1;
                let inst = reg.instantiate_ammo(iid, ammo_id, None)?;
                let _ = actor.inventory.auto_place_item(inst, reg);
            }
        }
    }

    actor.refresh_derived_stats(reg);
    Ok(())
}

/// Deterministically builds the data-driven Sunken Vault dungeon from `data/dungeon.toml`.
/// Zero room coordinates, door IDs, lock DCs, or creature IDs are hardcoded in Rust.
pub fn generate_dungeon_from_config(
    reg: &ContentRegistry,
    spec: Option<&CharacterCreationSpec>,
    next_actor_id: &mut u64,
    next_item_id: &mut u64,
) -> Result<GeneratedDungeon, String> {
    let cfg = &reg.dungeon;
    let mut grid = TileGrid::new(cfg.width, cfg.height, TileKind::Wall);
    for y in 0..(cfg.height as i32) {
        for x in 0..(cfg.width as i32) {
            grid.set_surface(x, y, TileSurface::KeepStone);
        }
    }

    let mut sub_regions = Vec::with_capacity(cfg.rooms.len());
    for room in &cfg.rooms {
        for dy in 0..(room.h as i32) {
            for dx in 0..(room.w as i32) {
                grid.set(room.x + dx, room.y + dy, TileKind::Floor);
                if room.outdoor {
                    grid.set_surface(room.x + dx, room.y + dy, TileSurface::Grass);
                }
            }
        }
        sub_regions.push(SubRegionBox {
            x: room.x,
            y: room.y,
            w: room.w,
            h: room.h,
            name: room.name.clone(),
            building_id: None,
        });
    }

    for r in &cfg.carved_rects {
        for dy in 0..r[3] {
            for dx in 0..r[2] {
                grid.set(r[0] + dx, r[1] + dy, TileKind::Floor);
                grid.set_surface(r[0] + dx, r[1] + dy, TileSurface::Dirt);
            }
        }
    }

    for sr in &cfg.surface_rects {
        for dy in 0..sr.h {
            for dx in 0..sr.w {
                grid.set_surface(sr.x + dx, sr.y + dy, sr.surface);
            }
        }
    }

    for t in &cfg.wall_tiles {
        grid.set(t[0], t[1], TileKind::Wall);
    }
    for t in &cfg.pillar_tiles {
        grid.set(t[0], t[1], TileKind::Pillar);
    }
    for t in &cfg.grate_tiles {
        grid.set(t[0], t[1], TileKind::Grate1x1);
    }
    for t in &cfg.rubble_tiles {
        grid.set(t[0], t[1], TileKind::Rubble);
    }
    for sr in &cfg.shadow_rects {
        for dy in 0..sr[3] {
            for dx in 0..sr[2] {
                grid.set_shadow(sr[0] + dx, sr[1] + dy, true);
            }
        }
    }

    let mut doors = BTreeMap::new();
    for ddef in &cfg.doors {
        for t in &ddef.tiles {
            grid.set(
                t[0],
                t[1],
                TileKind::LinkedDoor {
                    door_id: ddef.door_id,
                    open: ddef.open,
                },
            );
        }
        doors.insert(
            ddef.door_id,
            DoorState {
                door_id: ddef.door_id,
                locked: ddef.locked,
                lock_dc: ddef.lock_dc,
                key_tag: ddef.key_tag.clone(),
                hp: ddef.hp,
                max_hp: ddef.hp,
                broken: false,
                label: ddef.label.clone(),
                owner_id: None,
            },
        );
    }

    let mut props = Vec::new();
    let mut next_prop_id: u32 = 1;
    for pdef in &cfg.prop_spawns {
        if pdef.solid {
            grid.set(pdef.pos[0], pdef.pos[1], TileKind::PropSolid);
        }
        let pid = next_prop_id;
        next_prop_id += 1;
        props.push(DungeonPropPlacement {
            id: pid,
            x: pdef.pos[0],
            y: pdef.pos[1],
            tile_model_id: pdef.tile_model_id.clone(),
            yaw_deg: pdef.yaw_deg,
            palette_overrides: BTreeMap::new(),
            building_id: None,
            cutaway_role: None,
            light_radius: pdef.light_radius,
            distractible: pdef.distractible,
            distraction_noise_radius: pdef.distraction_noise_radius,
            distraction_volume: pdef.distraction_volume,
            distraction_label: pdef.distraction_label.clone(),
            extinguishable: pdef.extinguishable,
            extinguished: false,
            hit_count: 0,
            dialogue_id: None,
            interact_label: None,
            cursed_light_radius: None,
        });
    }

    let base_role = reg.progression.base_creature_role.as_str();
    let player_def = reg
        .first_creature_by_role(base_role)
        .or_else(|| reg.first_creature_by_role("player"))
        .ok_or_else(|| {
            format!("No playable base creature with role '{base_role}' or 'player' in creatures.toml")
        })?;

    let mut actors = Vec::new();
    let pid = *next_actor_id;
    *next_actor_id += 1;
    let mut player = Actor::from_creature_def(
        pid,
        player_def,
        cfg.player_spawn[0],
        cfg.player_spawn[1],
        next_item_id,
        reg,
    )?;
    let default_spec = CharacterCreationSpec::level1_default(reg);
    let active_spec = spec.unwrap_or(&default_spec);
    let norm_spec = player.apply_character_creation_spec(active_spec, next_item_id, reg)?;
    let archetype_id = norm_spec.label_id();
    let starting_weapons = norm_spec.starting_weapons.clone();
    player.facing = (cfg.player_facing[0], cfg.player_facing[1]);
    player.alert_state = AlertState::Unaware;
    actors.push(player);

    for sp in &cfg.actor_spawns {
        let cdef = reg
            .first_creature_by_role(&sp.role)
            .ok_or_else(|| format!("Unknown role '{}' in dungeon.toml", sp.role))?;
        let aid = *next_actor_id;
        *next_actor_id += 1;
        let mut actor = Actor::from_creature_def(aid, cdef, sp.pos[0], sp.pos[1], next_item_id, reg)?;
        actor.facing = (sp.facing[0], sp.facing[1]);
        if let Some(ref f) = sp.faction {
            actor.faction = f.clone();
        }
        actor.alert_state = AlertState::Unaware;
        actor.disposition = sp.disposition.unwrap_or(if cdef.ai_archetype == AiArchetype::FriendlyNpc {
            Disposition::Friendly
        } else {
            Disposition::Hostile
        });
        actor.patrol_waypoints = sp.patrol_waypoints.iter().map(|p| (p[0], p[1])).collect();
        actor.patrol_index = 0;
        actor.patrol_dir = 1;
        actor.patrol_wait_until_tick = 0;
        actor.patrol_scan_step = 0;
        actor.challenge_until_tick = 0;

        if let Some(ref key_item_id) = sp.key_drop_item_id {
            let iid = *next_item_id;
            *next_item_id += 1;
            let mut key_inst = reg.instantiate_by_id(iid, key_item_id, None)?;
            key_inst.custom_name = sp.key_drop_name.clone();
            key_inst.quest_tag = sp.key_drop_tag.clone();
            actor.inventory.auto_place_item(key_inst, reg).map_err(|e| {
                format!(
                    "Failed placing key '{}' on actor '{}': {e}",
                    key_item_id, sp.role
                )
            })?;
        }

        actors.push(actor);
    }

    let mut ground_items = Vec::new();
    for loot in &cfg.loot_spawns {
        let iid = *next_item_id;
        *next_item_id += 1;
        let mut item = reg.instantiate_by_id(iid, &loot.item_id, None)?;
        item.custom_name = loot.custom_name.clone();
        item.quest_tag = loot.quest_tag.clone();
        ground_items.push(GroundItem {
            x: loot.pos[0],
            y: loot.pos[1],
            item,
        });
    }

    // Place the dungeon goal item on/before the goal pedestal
    let gid = *next_item_id;
    *next_item_id += 1;
    let mut goal_item = reg.instantiate_by_id(gid, &cfg.goal_item_id, None)?;
    goal_item.quest_tag = Some(cfg.goal_tag.clone());
    ground_items.push(GroundItem {
        x: cfg.goal_pos[0],
        y: cfg.goal_pos[1],
        item: goal_item,
    });

    Ok(GeneratedDungeon {
        slice: GeneratedSlice {
            grid,
            actors,
            ground_items,
            props,
        },
        doors,
        sub_regions,
        archetype_id,
        character_spec: Some(norm_spec),
        starting_weapons,
    })
}
