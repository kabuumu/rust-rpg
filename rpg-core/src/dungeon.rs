use std::collections::BTreeMap;

use rand::Rng;
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

use crate::actor::{AbilityAllocation, Actor, AlertState, Disposition};
use crate::equipment::EquipSlot;
use crate::grid::{DoorState, TileGrid, TileKind, TileSurface, ZoneId, ZonePortal};
use crate::items::{
    AccessoryKind, AiArchetype, ContentRegistry, HandSlot, ItemInstance, LoadoutTierDef,
};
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
    pub ability_allocation: AbilityAllocation,
    pub starting_weapons: Vec<String>,
}

/// Validate and apply up to 2 player-selected starting weapons from `dungeon.toml` `[ability_allocation].starter_weapons`.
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
    let allowed = &reg.dungeon.ability_allocation.starter_weapons;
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

    // Deduplicate chosen starting_weapons against any weapons granted by stat loadout_tiers
    // (e.g. STR 7+ grants raven_warhammer in inventory; STL 4+ grants hunting_bow in inventory).
    actor
        .inventory
        .placements
        .retain(|p| !starting_weapons.iter().any(|wid| wid == p.item.def_id()));
    if actor
        .equipment
        .off_hand
        .as_ref()
        .is_some_and(|i| starting_weapons.iter().any(|wid| wid == i.def_id()))
    {
        actor.equipment.off_hand = None;
    }

    let mut needs_ammo_types: Vec<String> = Vec::new();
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
        if let Some(ref atype) = wdef.ammo_type {
            if !needs_ammo_types.iter().any(|t| t == atype) {
                needs_ammo_types.push(atype.clone());
            }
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

fn apply_loadout_tier(
    actor: &mut Actor,
    tier: &LoadoutTierDef,
    next_item_id: &mut u64,
    reg: &ContentRegistry,
) -> Result<(), String> {
    if let Some(ref st) = tier.stance_id {
        if reg.stances.contains_key(st) {
            actor.stance_id = st.clone();
        }
    }
    if let Some(ref mh_id) = tier.main_hand {
        let iid = *next_item_id;
        *next_item_id += 1;
        let inst = reg.instantiate_weapon(iid, mh_id, None)?;
        let _ = actor.equipment.equip_item(inst, Some(EquipSlot::MainHand), reg)?;
    }
    if let Some(ref oh_id) = tier.off_hand {
        let iid = *next_item_id;
        *next_item_id += 1;
        let inst = reg.instantiate_weapon(iid, oh_id, None)?;
        let _ = actor.equipment.equip_item(inst, Some(EquipSlot::OffHand), reg)?;
    }
    for arm_id in &tier.armour {
        let iid = *next_item_id;
        *next_item_id += 1;
        let inst = reg.instantiate_armour(iid, arm_id, None)?;
        let _ = actor.equipment.equip_item(inst, None, reg)?;
    }
    for acc_id in &tier.accessories {
        let iid = *next_item_id;
        *next_item_id += 1;
        let inst = reg.instantiate_accessory(iid, acc_id)?;
        let _ = actor.equipment.equip_item(inst, None, reg)?;
    }
    for inv_id in &tier.inventory_items {
        let iid = *next_item_id;
        *next_item_id += 1;
        let inst = reg.instantiate_by_id(iid, inv_id, None)?;
        let _ = actor.inventory.auto_place_item(inst, reg);
    }
    Ok(())
}

/// Apply derived stats and data-driven `loadout_tiers` from `dungeon.toml` onto the base player actor.
pub fn apply_ability_allocation_to_actor(
    actor: &mut Actor,
    alloc: AbilityAllocation,
    next_item_id: &mut u64,
    reg: &ContentRegistry,
) -> Result<(), String> {
    let cfg = &reg.dungeon.ability_allocation;
    alloc.validate(cfg)?;

    let derived = alloc.derived_stats();
    actor.base_max_hp = derived.max_hp;
    actor.base_max_stamina = derived.max_stamina;
    actor.base_speed = derived.base_speed;
    actor.base_move_ticks = derived.base_move_ticks;
    actor.base_attack_ticks = derived.base_attack_ticks;
    actor.combat_skill = derived.combat_skill;
    actor.might_skill = derived.might_skill;
    actor.stealth_skill = derived.stealth_skill;
    actor.persuasion_skill = derived.persuasion_skill;
    actor.perception_skill = derived.perception_skill;

    // Pick the highest matching tier for each ability, ordered by ascending points so the
    // player's primary ability gets final say on conflicting slots (weapon/stance/armour).
    let mut selected: Vec<(u32, &str, &LoadoutTierDef)> = Vec::new();
    for ability in ["charisma", "stealth", "strength"] {
        let pts = alloc.points_for(ability);
        if let Some(best) = cfg
            .loadout_tiers
            .iter()
            .filter(|t| t.ability == ability && pts >= t.min_points)
            .max_by_key(|t| t.min_points)
        {
            selected.push((pts, ability, best));
        }
    }
    selected.sort_by_key(|(pts, ability, _)| (*pts, *ability));
    for (_, _, tier) in selected {
        apply_loadout_tier(actor, tier, next_item_id, reg)?;
    }

    actor.refresh_derived_stats(reg);
    actor.hp = actor.max_hp;
    actor.stamina = actor.max_stamina;
    Ok(())
}

/// Deterministically builds the data-driven Sunken Vault dungeon from `data/dungeon.toml`.
/// Zero room coordinates, door IDs, lock DCs, or creature IDs are hardcoded in Rust.
pub fn generate_dungeon_from_config(
    reg: &ContentRegistry,
    alloc: AbilityAllocation,
    starting_weapons: &[String],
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
        });
    }

    let base_role = reg.dungeon.ability_allocation.base_creature_role.as_str();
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
    apply_ability_allocation_to_actor(&mut player, alloc, next_item_id, reg)?;
    apply_starting_weapons(&mut player, starting_weapons, next_item_id, reg)?;
    player.facing = (cfg.player_facing[0], cfg.player_facing[1]);
    player.alert_state = AlertState::Unaware;
    let archetype_id = alloc.key();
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
        ability_allocation: alloc,
        starting_weapons: starting_weapons.to_vec(),
    })
}

/// Deterministically builds the Phase 1 Ruined Frontier Watchtower, Courtyard & Undercroft Breach (56×62).
/// All creatures, weapons, and armour are resolved from `ContentRegistry` via roles/tiers—zero hardcoded IDs.
pub fn generate_watchtower_slice(
    reg: &ContentRegistry,
    rng: &mut ChaCha8Rng,
    next_actor_id: &mut u64,
    next_item_id: &mut u64,
) -> Result<GeneratedSlice, String> {
    let w = 56u32;
    let h = 62u32;
    let mut grid = TileGrid::new(w, h, TileKind::Floor);

    // Outer perimeter walls
    for x in 0..(w as i32) {
        grid.set(x, 0, TileKind::Wall);
        grid.set(x, h as i32 - 1, TileKind::Wall);
    }
    for y in 0..(h as i32) {
        grid.set(0, y, TileKind::Wall);
        grid.set(w as i32 - 1, y, TileKind::Wall);
    }

    // North Cracked Cellar / Storage Wing wall along y = 15 (x = 1..35)
    for x in 1..36 {
        grid.set(x, 15, TileKind::Wall);
    }
    // 1x1 Grates / Wall-cracks passable only by 1x1 vermin
    grid.set(10, 15, TileKind::Grate1x1);
    grid.set(14, 15, TileKind::Grate1x1);
    grid.set(22, 15, TileKind::Grate1x1);
    // 2-tile Linked Door #1 into Cellar from Guardroom
    grid.set(
        6,
        15,
        TileKind::LinkedDoor {
            door_id: 1,
            open: false,
        },
    );
    grid.set(
        7,
        15,
        TileKind::LinkedDoor {
            door_id: 1,
            open: false,
        },
    );

    // South wall of Guardroom along y = 31 (x = 1..16) with 2-tile Linked Door #4 into Undercroft Breach
    for x in 1..17 {
        grid.set(x, 31, TileKind::Wall);
    }
    grid.set(
        6,
        31,
        TileKind::LinkedDoor {
            door_id: 4,
            open: false,
        },
    );
    grid.set(
        7,
        31,
        TileKind::LinkedDoor {
            door_id: 4,
            open: false,
        },
    );

    // Barracks / Courtyard south wall along y = 43 (x = 1..55), open archway at x = 5..=11, Linked Door #5 at (24..=25, 43)
    for x in 1..55 {
        grid.set(x, 43, TileKind::Wall);
    }
    for x in 5..=11 {
        grid.set(x, 43, TileKind::Floor);
    }
    grid.set(
        24,
        43,
        TileKind::LinkedDoor {
            door_id: 5,
            open: false,
        },
    );
    grid.set(
        25,
        43,
        TileKind::LinkedDoor {
            door_id: 5,
            open: false,
        },
    );

    // Seal unused SE block (x = 36..55, y = 44..61)
    for y in 44..(h as i32 - 1) {
        for x in 36..(w as i32 - 1) {
            grid.set(x, y, TileKind::Wall);
        }
    }

    // Guardroom -> Watchtower Barracks wall along x = 16 (y = 16..43)
    for y in 16..43 {
        grid.set(16, y, TileKind::Wall);
    }
    // 2-tile Linked Door #2 between Guardroom and Barracks
    grid.set(
        16,
        22,
        TileKind::LinkedDoor {
            door_id: 2,
            open: false,
        },
    );
    grid.set(
        16,
        23,
        TileKind::LinkedDoor {
            door_id: 2,
            open: false,
        },
    );

    // Watchtower Barracks -> Outer Courtyard / Breach wall along x = 35 (y = 1..43)
    // 2-tile Linked Door #3: 2x2 player fits cleanly, 4x4 Ogre physically cannot pass!
    for y in 1..(h as i32 - 1) {
        grid.set(35, y, TileKind::Wall);
    }
    grid.set(
        35,
        22,
        TileKind::LinkedDoor {
            door_id: 3,
            open: false,
        },
    );
    grid.set(
        35,
        23,
        TileKind::LinkedDoor {
            door_id: 3,
            open: false,
        },
    );

    // Stone pillars in Cellar, Barracks, and Courtyard (maintaining wide lanes)
    for &(px, py) in &[
        (11, 7),
        (23, 7),
        (22, 20),
        (22, 29),
        (29, 20),
        (29, 29),
        // Outer Courtyard pillars spaced >= 6 tiles apart for 4x4 Ogre movement & player cover
        (40, 12),
        (49, 12),
        (40, 32),
        (49, 32),
        // Undercroft Menagerie Hall pillars
        (14, 52),
        (28, 52),
    ] {
        grid.set(px, py, TileKind::Pillar);
    }

    // Seed-varied rubble patches
    let rubble_spots = [
        (4, 27),
        (12, 19),
        (8, 6),
        (19, 10),
        (25, 25),
        (31, 35),
        (39, 19),
        (46, 28),
        (51, 16),
    ];
    for &(rx, ry) in &rubble_spots {
        if rng.gen_bool(0.75) {
            grid.set(rx, ry, TileKind::Rubble);
        }
    }

    // Spawn actors by structural role from ContentRegistry
    let mut actors = Vec::new();
    let player_def = reg
        .first_creature_by_role("player")
        .ok_or_else(|| "No creature with role 'player' in creatures.toml".to_string())?;
    let pid = *next_actor_id;
    *next_actor_id += 1;
    actors.push(Actor::from_creature_def(
        pid,
        player_def,
        6,
        22,
        next_item_id,
        reg,
    )?);

    // 4x Plague Rats (1x1): 1 near Guardroom grate, 3 in Cracked Cellar
    if let Some(vermin_def) = reg.first_creature_by_role("vermin") {
        for &(vx, vy) in &[(10, 17), (14, 12), (22, 11), (9, 8)] {
            let id = *next_actor_id;
            *next_actor_id += 1;
            actors.push(Actor::from_creature_def(
                id,
                vermin_def,
                vx,
                vy,
                next_item_id,
                reg,
            )?);
        }
    }

    // Watchtower Barracks: 2x2 Bandit Skirmisher + 2x2 Armoured Bandit Captain
    if let Some(skirm_def) = reg.first_creature_by_role("skirmisher") {
        for &(sx, sy) in &[(20, 22), (25, 31)] {
            let id = *next_actor_id;
            *next_actor_id += 1;
            actors.push(Actor::from_creature_def(
                id,
                skirm_def,
                sx,
                sy,
                next_item_id,
                reg,
            )?);
        }
    }
    if let Some(cap_def) = reg.first_creature_by_role("captain") {
        let id = *next_actor_id;
        *next_actor_id += 1;
        actors.push(Actor::from_creature_def(
            id,
            cap_def,
            30,
            23,
            next_item_id,
            reg,
        )?);
    }

    // Outer Courtyard / Breach: 4x4 Ironclad Hill Ogre
    if let Some(boss_def) = reg.first_creature_by_role("boss") {
        let id = *next_actor_id;
        *next_actor_id += 1;
        actors.push(Actor::from_creature_def(
            id,
            boss_def,
            43,
            21,
            next_item_id,
            reg,
        )?);
    }

    // Undercroft Breach / Menagerie Hall (south of Guardroom via Linked Door #4):
    // 2x2 Goblin Skirmisher, 2x2 War Hound, 3x3 Grizzly Bear, 3x3 Plate-Armoured Spider-Centaur Knight
    for (role, sx, sy) in [
        ("goblin", 8, 35),
        ("hound", 4, 38),
        ("bear", 8, 49),
        ("spider_knight", 21, 50),
    ] {
        if let Some(cdef) = reg.first_creature_by_role(role) {
            let id = *next_actor_id;
            *next_actor_id += 1;
            actors.push(Actor::from_creature_def(
                id,
                cdef,
                sx,
                sy,
                next_item_id,
                reg,
            )?);
        }
    }

    // Deterministic data-driven loot racks & chests
    let mut ground_items = Vec::new();

    // Guardroom Weapon Rack (9, 19..=21): Tier-2 droppable melee weapons
    let mut tier2_melee: Vec<&str> = reg
        .weapons
        .values()
        .filter(|w| {
            w.droppable && !w.is_ranged && w.loot_tier >= 2 && w.hand_slot == HandSlot::MainHand
        })
        .map(|w| w.id.as_str())
        .collect();
    tier2_melee.sort();
    for (idx, id) in tier2_melee.into_iter().take(3).enumerate() {
        let iid = *next_item_id;
        *next_item_id += 1;
        ground_items.push(GroundItem {
            x: 9,
            y: 19 + idx as i32,
            item: reg.instantiate_weapon(iid, id, None)?,
        });
    }

    // Guardroom Armour Chest (9, 25..=26): Tier-2 Mail/Plate + Cloak accessory
    let mut tier2_armour: Vec<&str> = reg
        .armour
        .values()
        .filter(|a| a.loot_tier == 2)
        .map(|a| a.id.as_str())
        .collect();
    tier2_armour.sort();
    for (idx, arm_id) in tier2_armour.iter().take(2).enumerate() {
        let iid = *next_item_id;
        *next_item_id += 1;
        ground_items.push(GroundItem {
            x: 9,
            y: 25 + idx as i32,
            item: reg.instantiate_armour(iid, arm_id, None)?,
        });
    }

    // Guardroom accessory table: Belt, Ring and Cloak so every accessory slot can be exercised early.
    for (kind, tier, x, y) in [
        (AccessoryKind::Belt, 1u8, 10, 25),
        (AccessoryKind::Ring, 1, 11, 25),
        (AccessoryKind::Cloak, 2, 11, 26),
    ] {
        if let Some(id) = reg.accessory_ids_by_kind_tier(kind, tier).first() {
            let iid = *next_item_id;
            *next_item_id += 1;
            ground_items.push(GroundItem {
                x,
                y,
                item: reg.instantiate_accessory(iid, id)?,
            });
        }
    }

    // Cracked Cellar cache (4, 5)
    if let Some(arm_id) = tier2_armour.get(2) {
        let iid = *next_item_id;
        *next_item_id += 1;
        ground_items.push(GroundItem {
            x: 4,
            y: 5,
            item: reg.instantiate_armour(iid, arm_id, None)?,
        });
    }

    // Watchtower Barracks loot table (25, 18) & (26, 18)
    let mut tier3_armour: Vec<&str> = reg
        .armour
        .values()
        .filter(|a| a.loot_tier >= 3)
        .map(|a| a.id.as_str())
        .collect();
    tier3_armour.sort();
    for (idx, arm_id) in tier3_armour.iter().take(2).enumerate() {
        let iid = *next_item_id;
        *next_item_id += 1;
        ground_items.push(GroundItem {
            x: 25 + idx as i32,
            y: 18,
            item: reg.instantiate_armour(iid, arm_id, None)?,
        });
    }

    // Outer Courtyard Vaulted Chest behind Ogre (50, 22)
    for (idx, arm_id) in tier3_armour.iter().skip(2).take(2).enumerate() {
        let iid = *next_item_id;
        *next_item_id += 1;
        ground_items.push(GroundItem {
            x: 50,
            y: 21 + idx as i32,
            item: reg.instantiate_armour(iid, arm_id, None)?,
        });
    }

    // Barracks and Courtyard accessory caches: Neck, Focus and a second Ring/Belt tier
    for (kind, tier, x, y) in [
        (AccessoryKind::Neck, 2u8, 25, 19),
        (AccessoryKind::Focus, 2, 26, 19),
        (AccessoryKind::Ring, 2, 51, 21),
        (AccessoryKind::Belt, 2, 51, 22),
        (AccessoryKind::Focus, 3, 50, 23),
    ] {
        if let Some(id) = reg.accessory_ids_by_kind_tier(kind, tier).first() {
            let iid = *next_item_id;
            *next_item_id += 1;
            ground_items.push(GroundItem {
                x,
                y,
                item: reg.instantiate_accessory(iid, id)?,
            });
        }
    }

    // Data-driven Consumable drops in Guardroom, Cellar, and Barracks
    let mut tier1_consumables: Vec<&str> = reg
        .consumables
        .values()
        .filter(|c| c.loot_tier == 1)
        .map(|c| c.id.as_str())
        .collect();
    tier1_consumables.sort();

    let mut tier2_consumables: Vec<&str> = reg
        .consumables
        .values()
        .filter(|c| c.loot_tier >= 2)
        .map(|c| c.id.as_str())
        .collect();
    tier2_consumables.sort();

    if let Some(id) = tier1_consumables.first() {
        for &(cx, cy) in &[(10, 26), (27, 18)] {
            let iid = *next_item_id;
            *next_item_id += 1;
            ground_items.push(GroundItem {
                x: cx,
                y: cy,
                item: reg.instantiate_consumable(iid, id, None)?,
            });
        }
    }
    if let Some(id) = tier2_consumables.first() {
        for &(cx, cy) in &[(5, 5), (28, 18)] {
            let iid = *next_item_id;
            *next_item_id += 1;
            ground_items.push(GroundItem {
                x: cx,
                y: cy,
                item: reg.instantiate_consumable(iid, id, None)?,
            });
        }
    }

    Ok(GeneratedSlice {
        grid,
        actors,
        ground_items,
        props: reg.tile_theme.props.clone(),
    })
}

/// Deterministically builds the Step A Starting Village Square + Explorable Cottage + Keep Gate (22×22).
pub fn generate_village_slice(
    reg: &ContentRegistry,
    _rng: &mut ChaCha8Rng,
    next_actor_id: &mut u64,
    next_item_id: &mut u64,
) -> Result<(GeneratedSlice, Vec<ZonePortal>), String> {
    let w = 22u32;
    let h = 22u32;
    let mut grid = TileGrid::new(w, h, TileKind::Floor);

    // Default outdoor surface is grass
    for y in 0..(h as i32) {
        for x in 0..(w as i32) {
            grid.set_surface(x, y, TileSurface::Grass);
        }
    }

    // Outer perimeter walls
    for x in 0..(w as i32) {
        grid.set(x, 0, TileKind::Wall);
        grid.set(x, h as i32 - 1, TileKind::Wall);
    }
    for y in 0..(h as i32) {
        grid.set(0, y, TileKind::Wall);
        grid.set(w as i32 - 1, y, TileKind::Wall);
    }

    // Cobbled Village Square (x = 5..=16, y = 10..=17)
    for y in 10..=17 {
        for x in 5..=16 {
            grid.set_surface(x, y, TileSurface::Cobble);
        }
    }
    // Dirt lane leading north to the Keep Gate (x = 13..=15, y = 4..=9)
    for y in 4..=9 {
        for x in 13..=15 {
            grid.set_surface(x, y, TileSurface::Dirt);
        }
    }
    // Keep Gate stone apron (x = 14..=15, y = 2..=4)
    for y in 2..=4 {
        for x in 14..=15 {
            grid.set_surface(x, y, TileSurface::KeepStone);
        }
    }

    // Explorable Cottage: perimeter walls on x=2, x=9, y=2, y=9 for x in 2..=9, y in 2..=9
    for x in 2..=9 {
        grid.set(x, 2, TileKind::Wall);
        grid.set(x, 9, TileKind::Wall);
    }
    for y in 2..=9 {
        grid.set(2, y, TileKind::Wall);
        grid.set(9, y, TileKind::Wall);
    }
    // 2-tile interactive hinged door at (5, 9) and (6, 9)
    grid.set(
        5,
        9,
        TileKind::LinkedDoor {
            door_id: 101,
            open: false,
        },
    );
    grid.set(
        6,
        9,
        TileKind::LinkedDoor {
            door_id: 101,
            open: false,
        },
    );
    grid.set_surface(5, 9, TileSurface::WoodFloor);
    grid.set_surface(6, 9, TileSurface::WoodFloor);

    // Cottage interior (x = 3..=8, y = 3..=8)
    for y in 3..=8 {
        for x in 3..=8 {
            grid.set_building_id(x, y, Some(1));
            grid.set_surface(x, y, TileSurface::WoodFloor);
        }
    }

    // Solid interior cottage furniture (PropSolid, building_id = Some(1))
    for &(fx, fy) in &[
        (3, 3),
        (4, 3),
        (3, 4),
        (4, 4), // Bed
        (6, 3),
        (7, 3), // Table
        (6, 4), // Chair
        (8, 4), // Chest
    ] {
        grid.set(fx, fy, TileKind::PropSolid);
    }

    // Stone Keep Gate on north edge of square
    for &(wx, wy) in &[(12, 2), (13, 2), (16, 2), (17, 2)] {
        grid.set(wx, wy, TileKind::Wall);
        grid.set_surface(wx, wy, TileSurface::KeepStone);
    }
    for x in 12..=17 {
        grid.set(x, 1, TileKind::Wall);
        grid.set_surface(x, 1, TileSurface::KeepStone);
    }
    for &(ax, ay) in &[(14, 2), (15, 2), (14, 3), (15, 3)] {
        grid.set(ax, ay, TileKind::Floor);
        grid.set_surface(ax, ay, TileSurface::KeepStone);
    }

    // Village framing props & perimeter nature (all non-walkable PropSolid)
    // SW wooden fence run
    for x in 2..=7 {
        grid.set(x, 17, TileKind::PropSolid);
    }
    // East wooden fence run
    for y in 10..=15 {
        grid.set(18, y, TileKind::PropSolid);
    }
    // Wagon
    for y in 15..=16 {
        for x in 15..=17 {
            grid.set(x, y, TileKind::PropSolid);
        }
    }
    // Barrels & crates
    for &(px, py) in &[(10, 7), (10, 8), (14, 17), (17, 14)] {
        grid.set(px, py, TileKind::PropSolid);
    }
    // Perimeter trees, bushes, and rocks
    for &(nx, ny) in &[
        (1, 5),
        (1, 13),
        (1, 18),
        (2, 11),
        (2, 19),
        (5, 19),
        (9, 19),
        (10, 3),
        (11, 2),
        (11, 19),
        (13, 19),
        (17, 19),
        (18, 2),
        (18, 4),
        (18, 7),
        (18, 18),
        (19, 8),
        (19, 13),
        (19, 17),
    ] {
        grid.set(nx, ny, TileKind::PropSolid);
    }

    // Player spawn on open cobbled square
    let mut actors = Vec::new();
    let player_def = reg
        .first_creature_by_role("player")
        .ok_or_else(|| "No creature with role 'player' in creatures.toml".to_string())?;
    let pid = *next_actor_id;
    *next_actor_id += 1;
    actors.push(Actor::from_creature_def(
        pid,
        player_def,
        10,
        13,
        next_item_id,
        reg,
    )?);

    let portals = vec![ZonePortal {
        x: 14,
        y: 2,
        w: 2,
        h: 2,
        target_zone: ZoneId::Keep,
        target_spawn: (6, 22),
        target_macro: None,
        label: "Keep Gate".to_string(),
    }];

    Ok((
        GeneratedSlice {
            grid,
            actors,
            ground_items: Vec::new(),
            props: Vec::new(),
        },
        portals,
    ))
}

fn frontier_prop(
    x: i32,
    y: i32,
    tile_model_id: &str,
    yaw_deg: f32,
    building_id: Option<u16>,
    cutaway_role: Option<&str>,
) -> DungeonPropPlacement {
    DungeonPropPlacement {
        id: 0,
        x,
        y,
        tile_model_id: tile_model_id.to_string(),
        yaw_deg,
        palette_overrides: BTreeMap::new(),
        building_id,
        cutaway_role: cutaway_role.map(str::to_string),
        light_radius: 0.0,
        distractible: false,
        distraction_noise_radius: 0,
        distraction_volume: 0,
        distraction_label: None,
        extinguishable: false,
        extinguished: false,
        hit_count: 0,
    }
}

/// Deterministically builds the unified seamless Frontier world (48×64):
/// South: Oakhaven Village Square, Elder's Cottage, Greta's Smithy, and friendly NPCs.
/// Middle: Lantern-lit North Keep Road leading straight into the Stone Keep Gatehouse.
/// North: Old Watchtower Dungeon (Guardroom, West Cellar, Barracks, East Breached Courtyard,
/// and Northern Relic Sanctum housing the quest objective relic).
/// Zero zone transitions or teleport cuts — all movement is continuous on the same screen.
pub fn generate_frontier_slice(
    reg: &ContentRegistry,
    rng: &mut ChaCha8Rng,
    next_actor_id: &mut u64,
    next_item_id: &mut u64,
) -> Result<GeneratedSlice, String> {
    let w = 48u32;
    let h = 64u32;
    let mut grid = TileGrid::new(w, h, TileKind::Floor);
    let mut props: Vec<DungeonPropPlacement> = Vec::new();

    // 1. Default surfaces: North (y <= 32) is KeepStone dungeon; South (y >= 33) is outdoor Grass
    for y in 0..(h as i32) {
        for x in 0..(w as i32) {
            let surf = if y <= 32 {
                TileSurface::KeepStone
            } else {
                TileSurface::Grass
            };
            grid.set_surface(x, y, surf);
        }
    }

    // 2. Outer map boundary
    for x in 0..(w as i32) {
        grid.set(x, 0, TileKind::Wall);
        grid.set(x, h as i32 - 1, TileKind::PropSolid);
    }
    for y in 0..=32 {
        grid.set(0, y, TileKind::Wall);
        grid.set(w as i32 - 1, y, TileKind::Wall);
    }
    for y in 33..(h as i32) {
        grid.set(0, y, TileKind::PropSolid);
        grid.set(w as i32 - 1, y, TileKind::PropSolid);
    }

    // =========================================================================
    // NORTH: OLD WATCHTOWER DUNGEON (y = 0..=32)
    // =========================================================================

    // Seal unused NW corner (x = 1..13, y = 1..15) and NE top margin (x = 33..46, y = 1..3)
    for y in 1..=15 {
        for x in 1..=13 {
            grid.set(x, y, TileKind::Wall);
        }
    }
    for y in 1..=3 {
        for x in 33..=46 {
            grid.set(x, y, TileKind::Wall);
        }
    }
    // West dungeon outer wall (x = 1, y = 15..=32) and East dungeon outer wall (x = 46, y = 3..=32)
    for y in 15..=32 {
        grid.set(1, y, TileKind::Wall);
    }
    for y in 3..=32 {
        grid.set(46, y, TileKind::Wall);
    }

    // Fortified Keep Gatehouse South Wall along y = 32 (x = 1..=46)
    for x in 1..=46 {
        grid.set(x, 32, TileKind::Wall);
        grid.set_surface(x, 32, TileSurface::KeepStone);
    }
    // 2-tile Linked Door #10: Keep Gatehouse main entrance at (22..=23, 32)
    for dx in 22..=23 {
        grid.set(
            dx,
            32,
            TileKind::LinkedDoor {
                door_id: 10,
                open: false,
            },
        );
    }
    // Overhead procedural stone gatehouse arch & battlements above the entrance
    props.push(frontier_prop(22, 32, "gate_arch", 0.0, None, None));

    // Guardroom / Barracks / Sanctum West spine wall along x = 13 (y = 1..=31)
    for y in 1..=31 {
        grid.set(13, y, TileKind::Wall);
    }
    // 1x1 Grates between West Cracked Cellar and Guardroom
    grid.set(13, 23, TileKind::Grate1x1);
    grid.set(13, 25, TileKind::Grate1x1);
    // 2-tile Linked Door #11 into West Cracked Cellar at (13, 28..=29)
    for dy in 28..=29 {
        grid.set(
            13,
            dy,
            TileKind::LinkedDoor {
                door_id: 11,
                open: false,
            },
        );
    }

    // Guardroom / Barracks / Sanctum East spine wall along x = 32 (y = 1..=31)
    for y in 1..=31 {
        grid.set(32, y, TileKind::Wall);
    }
    // 2-tile Linked Door #13 from Barracks into East Breached Courtyard at (32, 14..=15)
    // 2x2 player fits cleanly; 4x4 Ogre physically cannot pass!
    for dy in 14..=15 {
        grid.set(
            32,
            dy,
            TileKind::LinkedDoor {
                door_id: 13,
                open: false,
            },
        );
    }

    // Guardroom -> Barracks dividing wall along y = 20 (x = 14..=31)
    for x in 14..=31 {
        grid.set(x, 20, TileKind::Wall);
    }
    // 2-tile Linked Door #12 between Guardroom and Barracks at (22..=23, 20)
    for dx in 22..=23 {
        grid.set(
            dx,
            20,
            TileKind::LinkedDoor {
                door_id: 12,
                open: false,
            },
        );
    }

    // Barracks -> Northern Relic Sanctum dividing wall along y = 10 (x = 14..=31)
    for x in 14..=31 {
        grid.set(x, 10, TileKind::Wall);
    }
    // 2-tile Linked Door #14 into Northern Relic Sanctum at (22..=23, 10)
    for dx in 22..=23 {
        grid.set(
            dx,
            10,
            TileKind::LinkedDoor {
                door_id: 14,
                open: false,
            },
        );
    }

    // Stone pillars throughout Dungeon wings (maintaining wide multi-tile lanes)
    for &(px, py) in &[
        // West Cellar
        (6, 22),
        (6, 27),
        // Guardroom
        (18, 25),
        (27, 25),
        // Barracks
        (18, 14),
        (27, 14),
        // Northern Relic Sanctum
        (17, 5),
        (28, 5),
        // East Breached Courtyard (spaced >= 5 tiles for 4x4 Ogre)
        (37, 10),
        (43, 10),
        (37, 24),
        (43, 24),
    ] {
        grid.set(px, py, TileKind::Pillar);
    }

    // Procedural Relic Pedestal at north focus of Relic Sanctum
    grid.set(22, 2, TileKind::PropSolid);
    props.push(frontier_prop(22, 2, "relic_pedestal", 0.0, None, None));

    // Seed-varied dungeon rubble
    for &(rx, ry) in &[
        (15, 22),
        (29, 28),
        (15, 17),
        (30, 12),
        (35, 18),
        (41, 20),
        (9, 19),
    ] {
        if rng.gen_bool(0.75) {
            grid.set(rx, ry, TileKind::Rubble);
        }
    }

    // =========================================================================
    // SOUTH: OAKHAVEN VILLAGE SQUARE & NORTH KEEP ROAD (y = 33..=62)
    // =========================================================================

    // Cobbled Village Square (x = 14..=31, y = 45..=56)
    for y in 45..=56 {
        for x in 14..=31 {
            grid.set_surface(x, y, TileSurface::Cobble);
        }
    }
    // Dirt Road connecting Village Square north to Keep Gatehouse (x = 21..=24, y = 35..=44)
    for y in 35..=44 {
        for x in 21..=24 {
            grid.set_surface(x, y, TileSurface::Dirt);
        }
    }
    // Keep Gatehouse Stone Apron (x = 20..=25, y = 33..=35)
    for y in 33..=35 {
        for x in 20..=25 {
            grid.set_surface(x, y, TileSurface::KeepStone);
        }
    }

    // Building #1: Elder's Cottage (West of Square: x = 6..=13, y = 45..=52)
    for x in 6..=13 {
        grid.set(x, 45, TileKind::Wall);
        grid.set_surface(x, 45, TileSurface::PlasterWall);
        grid.set_building_id(x, 45, Some(1));
        grid.set(x, 52, TileKind::Wall);
        grid.set_surface(x, 52, TileSurface::PlasterWall);
        grid.set_building_id(x, 52, Some(1));
    }
    for y in 45..=52 {
        grid.set(6, y, TileKind::Wall);
        grid.set_surface(6, y, TileSurface::PlasterWall);
        grid.set_building_id(6, y, Some(1));
        grid.set(13, y, TileKind::Wall);
        grid.set_surface(13, y, TileSurface::PlasterWall);
        grid.set_building_id(13, y, Some(1));
    }
    for y in 46..=51 {
        for x in 7..=12 {
            grid.set(x, y, TileKind::Floor);
            grid.set_surface(x, y, TileSurface::WoodFloor);
            grid.set_building_id(x, y, Some(1));
        }
    }
    // 2-tile hinged wooden door #101 facing the square at (13, 48..=49)
    for dy in 48..=49 {
        grid.set(
            13,
            dy,
            TileKind::LinkedDoor {
                door_id: 101,
                open: false,
            },
        );
        grid.set_surface(13, dy, TileSurface::WoodFloor);
        grid.set_building_id(13, dy, Some(1));
    }
    // Unified Procedural Pitched Shingle Roof over Elder's Cottage (cut away when player steps inside building 1)
    props.push(frontier_prop(
        6,
        45,
        "cottage_roof",
        0.0,
        Some(1),
        Some("roof"),
    ));
    // Cottage interior procedural timber furniture
    grid.set(8, 47, TileKind::PropSolid);
    props.push(frontier_prop(8, 47, "cottage_bed", 0.0, Some(1), None));
    grid.set(10, 47, TileKind::PropSolid);
    props.push(frontier_prop(10, 47, "cottage_table", 0.0, Some(1), None));
    grid.set(8, 50, TileKind::PropSolid);
    props.push(frontier_prop(8, 50, "wood_chest", 90.0, Some(1), None));

    // Building #2: Greta's Smithy (East of Square: x = 32..=39, y = 45..=52)
    for x in 32..=39 {
        grid.set(x, 45, TileKind::Wall);
        grid.set_surface(x, 45, TileSurface::PlasterWall);
        grid.set_building_id(x, 45, Some(2));
        grid.set(x, 52, TileKind::Wall);
        grid.set_surface(x, 52, TileSurface::PlasterWall);
        grid.set_building_id(x, 52, Some(2));
    }
    for y in 45..=52 {
        grid.set(32, y, TileKind::Wall);
        grid.set_surface(32, y, TileSurface::PlasterWall);
        grid.set_building_id(32, y, Some(2));
        grid.set(39, y, TileKind::Wall);
        grid.set_surface(39, y, TileSurface::PlasterWall);
        grid.set_building_id(39, y, Some(2));
    }
    for y in 46..=51 {
        for x in 33..=38 {
            grid.set(x, y, TileKind::Floor);
            grid.set_surface(x, y, TileSurface::WoodFloor);
            grid.set_building_id(x, y, Some(2));
        }
    }
    // 2-tile hinged wooden door #102 facing the square at (32, 48..=49)
    for dy in 48..=49 {
        grid.set(
            32,
            dy,
            TileKind::LinkedDoor {
                door_id: 102,
                open: false,
            },
        );
        grid.set_surface(32, dy, TileSurface::WoodFloor);
        grid.set_building_id(32, dy, Some(2));
    }
    // Unified Procedural Pitched Shingle Roof over Greta's Smithy (cut away when player enters building 2)
    props.push(frontier_prop(
        32,
        45,
        "cottage_roof",
        0.0,
        Some(2),
        Some("roof"),
    ));
    // Smithy interior procedural forge, barrel, and crate
    grid.set(36, 47, TileKind::PropSolid);
    props.push(frontier_prop(36, 47, "forge_anvil", 0.0, Some(2), None));
    grid.set(37, 50, TileKind::PropSolid);
    props.push(frontier_prop(37, 50, "wood_barrel", 25.0, Some(2), None));
    grid.set(34, 50, TileKind::PropSolid);
    props.push(frontier_prop(34, 50, "wood_crate", 0.0, Some(2), None));

    // Village Square Stone Well (West-center of square, leaving central lane open)
    grid.set(17, 50, TileKind::PropSolid);
    props.push(frontier_prop(17, 50, "village_well", 0.0, None, None));

    // Warm lantern posts lining Square and North Keep Road
    for &(lx, ly, yaw) in &[
        (19, 46, 0.0),
        (26, 46, 180.0),
        (19, 55, 0.0),
        (26, 55, 180.0),
        (20, 40, 0.0),
        (25, 40, 180.0),
        (20, 34, 0.0),
        (25, 34, 180.0),
    ] {
        grid.set(lx, ly, TileKind::PropSolid);
        props.push(frontier_prop(lx, ly, "lantern_post", yaw, None, None));
    }

    // Wooden fence runs framing Village Square and North Road
    for x in 10..=18 {
        grid.set(x, 57, TileKind::PropSolid);
        props.push(frontier_prop(x, 57, "wood_fence", 0.0, None, None));
    }
    for x in 27..=35 {
        grid.set(x, 57, TileKind::PropSolid);
        props.push(frontier_prop(x, 57, "wood_fence", 0.0, None, None));
    }
    for y in 36..=43 {
        grid.set(16, y, TileKind::PropSolid);
        props.push(frontier_prop(16, y, "wood_fence", 90.0, None, None));
        grid.set(29, y, TileKind::PropSolid);
        props.push(frontier_prop(29, y, "wood_fence", 90.0, None, None));
    }

    // Village supply barrels & crates outside buildings (keeping both cottage & smithy doorways wide clear)
    for &(bx, by, model, yaw) in &[
        (14, 45, "wood_barrel", 15.0),
        (14, 52, "wood_crate", 0.0),
        (31, 45, "wood_crate", 12.0),
        (31, 52, "wood_barrel", 40.0),
        (28, 55, "wood_barrel", 20.0),
        (29, 55, "wood_crate", 5.0),
    ] {
        grid.set(bx, by, TileKind::PropSolid);
        props.push(frontier_prop(bx, by, model, yaw, None, None));
    }

    // Procedural perimeter forest (oaks & pines) framing the village clearing
    for &(tx, ty, model, yaw) in &[
        (3, 36, "village_pine", 20.0),
        (6, 38, "village_tree", 65.0),
        (10, 36, "village_pine", 110.0),
        (13, 40, "village_tree", 15.0),
        (3, 44, "village_tree", 85.0),
        (3, 50, "village_pine", 40.0),
        (3, 56, "village_tree", 145.0),
        (6, 59, "village_pine", 200.0),
        (11, 60, "village_tree", 50.0),
        (17, 60, "village_pine", 10.0),
        (23, 60, "village_tree", 95.0),
        (29, 60, "village_pine", 170.0),
        (35, 60, "village_tree", 30.0),
        (40, 58, "village_pine", 130.0),
        (43, 53, "village_tree", 75.0),
        (43, 46, "village_pine", 15.0),
        (42, 40, "village_tree", 190.0),
        (38, 36, "village_pine", 60.0),
        (33, 38, "village_tree", 120.0),
    ] {
        grid.set(tx, ty, TileKind::PropSolid);
        props.push(frontier_prop(tx, ty, model, yaw, None, None));
    }

    // =========================================================================
    // ACTORS (All resolved by structural role from ContentRegistry)
    // =========================================================================
    let mut actors = Vec::new();

    // Player spawns in Oakhaven Village Square facing North toward Elder Aldric & the North Road
    let player_def = reg
        .first_creature_by_role("player")
        .ok_or_else(|| "No creature with role 'player' in creatures.toml".to_string())?;
    let pid = *next_actor_id;
    *next_actor_id += 1;
    let mut player = Actor::from_creature_def(pid, player_def, 22, 53, next_item_id, reg)?;
    player.facing = (0, -1);
    actors.push(player);

    // Friendly Village NPCs (2x2; Greta stands beside Smithy with doorway lane completely clear)
    for (role, nx, ny, facing) in [
        ("npc_elder", 22, 48, (0, 1)),
        ("npc_smith", 29, 51, (-1, 0)),
        ("npc_warden", 18, 37, (1, 1)),
    ] {
        if let Some(npc_def) = reg.first_creature_by_role(role) {
            let id = *next_actor_id;
            *next_actor_id += 1;
            let mut npc = Actor::from_creature_def(id, npc_def, nx, ny, next_item_id, reg)?;
            npc.facing = facing;
            actors.push(npc);
        }
    }

    // Watchtower Guardroom & West Cellar: 1x1 Plague Rats
    if let Some(vermin_def) = reg.first_creature_by_role("vermin") {
        for &(vx, vy) in &[(16, 24), (26, 26), (8, 23), (5, 25)] {
            let id = *next_actor_id;
            *next_actor_id += 1;
            actors.push(Actor::from_creature_def(
                id,
                vermin_def,
                vx,
                vy,
                next_item_id,
                reg,
            )?);
        }
    }

    // Watchtower Barracks: 2x2 Bandit Skirmishers
    if let Some(skirm_def) = reg.first_creature_by_role("skirmisher") {
        for &(sx, sy) in &[(19, 16), (25, 12)] {
            let id = *next_actor_id;
            *next_actor_id += 1;
            actors.push(Actor::from_creature_def(
                id,
                skirm_def,
                sx,
                sy,
                next_item_id,
                reg,
            )?);
        }
    }

    // Northern Relic Sanctum Guardian: 2x2 Armoured Bandit Captain
    if let Some(cap_def) = reg.first_creature_by_role("captain") {
        let id = *next_actor_id;
        *next_actor_id += 1;
        let mut cap = Actor::from_creature_def(id, cap_def, 22, 5, next_item_id, reg)?;
        cap.facing = (0, 1);
        actors.push(cap);
    }

    // East Breached Courtyard: 4x4 Ironclad Hill Ogre (optional high-risk wing)
    if let Some(boss_def) = reg.first_creature_by_role("boss") {
        let id = *next_actor_id;
        *next_actor_id += 1;
        actors.push(Actor::from_creature_def(
            id,
            boss_def,
            38,
            16,
            next_item_id,
            reg,
        )?);
    }

    // =========================================================================
    // GROUND ITEMS (Data-driven loot + Quest Objective Relic)
    // =========================================================================
    let mut ground_items = Vec::new();

    // Place the primary quest's target relic right before the Sanctum Pedestal at (22, 3)
    if let Some(quest) = reg.quests.values().next() {
        let iid = *next_item_id;
        *next_item_id += 1;
        ground_items.push(GroundItem {
            x: 22,
            y: 3,
            item: reg.instantiate_by_id(iid, &quest.target_item_id, None)?,
        });
    }

    // Data-driven Consumable caches (Village Cottage, Smithy, Guardroom, Cellar, Barracks, Sanctum)
    let mut tier1_consumables: Vec<&str> = reg
        .consumables
        .values()
        .filter(|c| c.loot_tier == 1)
        .map(|c| c.id.as_str())
        .collect();
    tier1_consumables.sort();

    let mut tier2_consumables: Vec<&str> = reg
        .consumables
        .values()
        .filter(|c| c.loot_tier >= 2)
        .map(|c| c.id.as_str())
        .collect();
    tier2_consumables.sort();

    if let Some(id) = tier1_consumables.first() {
        for &(cx, cy) in &[(10, 50), (16, 29)] {
            let iid = *next_item_id;
            *next_item_id += 1;
            ground_items.push(GroundItem {
                x: cx,
                y: cy,
                item: reg.instantiate_consumable(iid, id, None)?,
            });
        }
    }
    if let Some(id) = tier2_consumables.first() {
        for &(cx, cy) in &[(35, 49), (5, 18), (16, 12), (15, 3)] {
            let iid = *next_item_id;
            *next_item_id += 1;
            ground_items.push(GroundItem {
                x: cx,
                y: cy,
                item: reg.instantiate_consumable(iid, id, None)?,
            });
        }
    }

    // Guardroom & Cellar Tier-2 Weapon & Armour upgrades
    let mut tier2_melee: Vec<&str> = reg
        .weapons
        .values()
        .filter(|w| {
            w.droppable && !w.is_ranged && w.loot_tier >= 2 && w.hand_slot == HandSlot::MainHand
        })
        .map(|w| w.id.as_str())
        .collect();
    tier2_melee.sort();
    if let Some(id) = tier2_melee.first() {
        let iid = *next_item_id;
        *next_item_id += 1;
        ground_items.push(GroundItem {
            x: 17,
            y: 29,
            item: reg.instantiate_weapon(iid, id, None)?,
        });
    }

    let mut tier2_armour: Vec<&str> = reg
        .armour
        .values()
        .filter(|a| a.loot_tier == 2)
        .map(|a| a.id.as_str())
        .collect();
    tier2_armour.sort();
    for (idx, &(ax, ay)) in [(18, 29), (4, 18), (15, 12)].iter().enumerate() {
        if let Some(arm_id) = tier2_armour.get(idx) {
            let iid = *next_item_id;
            *next_item_id += 1;
            ground_items.push(GroundItem {
                x: ax,
                y: ay,
                item: reg.instantiate_armour(iid, arm_id, None)?,
            });
        }
    }

    // East Courtyard high-tier vault behind Ogre
    let mut tier3_armour: Vec<&str> = reg
        .armour
        .values()
        .filter(|a| a.loot_tier >= 3)
        .map(|a| a.id.as_str())
        .collect();
    tier3_armour.sort();
    if let Some(arm_id) = tier3_armour.first() {
        let iid = *next_item_id;
        *next_item_id += 1;
        ground_items.push(GroundItem {
            x: 43,
            y: 16,
            item: reg.instantiate_armour(iid, arm_id, None)?,
        });
    }
    for (kind, tier, x, y) in [
        (AccessoryKind::Ring, 2u8, 43, 17),
        (AccessoryKind::Belt, 2, 43, 18),
    ] {
        if let Some(id) = reg.accessory_ids_by_kind_tier(kind, tier).first() {
            let iid = *next_item_id;
            *next_item_id += 1;
            ground_items.push(GroundItem {
                x,
                y,
                item: reg.instantiate_accessory(iid, id)?,
            });
        }
    }

    Ok(GeneratedSlice {
        grid,
        actors,
        ground_items,
        props,
    })
}
