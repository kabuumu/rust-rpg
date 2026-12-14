use rand::Rng;
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

use crate::actor::Actor;
use crate::grid::{TileGrid, TileKind};
use crate::items::{AccessoryKind, ContentRegistry, HandSlot, ItemInstance};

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

    // Guardroom Weapon Rack (9, 19..=21): Polearm (2H), Ranged Bow, and One-Handed Spear
    let mut two_hand_melee: Vec<&str> = reg
        .weapons
        .values()
        .filter(|w| {
            w.droppable && !w.is_ranged && w.hand_slot == HandSlot::TwoHand && w.reach_tiles >= 3
        })
        .map(|w| w.id.as_str())
        .collect();
    two_hand_melee.sort();
    if let Some(id) = two_hand_melee.first() {
        let iid = *next_item_id;
        *next_item_id += 1;
        ground_items.push(GroundItem {
            x: 9,
            y: 19,
            item: reg.instantiate_weapon(iid, id, None)?,
        });
    }

    let mut ranged_weapons: Vec<&str> = reg
        .weapons
        .values()
        .filter(|w| w.droppable && w.is_ranged)
        .map(|w| w.id.as_str())
        .collect();
    ranged_weapons.sort();
    if let Some(id) = ranged_weapons.first() {
        let iid = *next_item_id;
        *next_item_id += 1;
        ground_items.push(GroundItem {
            x: 9,
            y: 20,
            item: reg.instantiate_weapon(iid, id, None)?,
        });
    }

    let mut one_hand_reach: Vec<&str> = reg
        .weapons
        .values()
        .filter(|w| {
            w.droppable && !w.is_ranged && w.hand_slot == HandSlot::MainHand && w.reach_tiles >= 3
        })
        .map(|w| w.id.as_str())
        .collect();
    one_hand_reach.sort();
    if let Some(id) = one_hand_reach.first() {
        let iid = *next_item_id;
        *next_item_id += 1;
        ground_items.push(GroundItem {
            x: 9,
            y: 21,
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
    })
}
