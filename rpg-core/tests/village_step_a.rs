use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;

use rpg_core::grid::{Footprint, TileKind, ZoneId};
use rpg_core::{
    assert_village_invariants, state_hash, step_action, village_bfs_reachable, ContentRegistry,
    GameState, PlayerAction,
};

fn data_dir() -> PathBuf {
    let local = PathBuf::from("data");
    if local.is_dir() {
        return local;
    }
    PathBuf::from("../data")
}

/// Shortest cardinal 2x2 path through walkable tiles (and openable unlocked doors).
fn bfs_path_2x2(
    state: &GameState,
    start: Footprint,
    is_goal: impl Fn(Footprint) -> bool,
) -> Option<Vec<(i32, i32)>> {
    let mut parent: BTreeMap<(i32, i32), (i32, i32)> = BTreeMap::new();
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    let can_stand = |fp: Footprint| -> bool {
        fp.tiles().into_iter().all(|(tx, ty)| match state.grid.get(tx, ty) {
            Some(TileKind::LinkedDoor { door_id, .. }) => {
                !state.doors.get(&door_id).is_some_and(|d| d.locked)
            }
            Some(tile) => tile.is_passable_for(fp.w, fp.h),
            None => false,
        })
    };
    visited.insert((start.x, start.y));
    queue.push_back((start.x, start.y));

    let mut found: Option<(i32, i32)> = None;
    while let Some((cx, cy)) = queue.pop_front() {
        let fp = Footprint::new(cx, cy, start.w, start.h);
        if is_goal(fp) {
            found = Some((cx, cy));
            break;
        }
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let nx = cx + dx;
            let ny = cy + dy;
            if visited.contains(&(nx, ny)) {
                continue;
            }
            let cand = Footprint::new(nx, ny, start.w, start.h);
            if can_stand(cand) {
                visited.insert((nx, ny));
                parent.insert((nx, ny), (cx, cy));
                queue.push_back((nx, ny));
            }
        }
    }

    let mut cur = found?;
    let mut steps = Vec::new();
    while cur != (start.x, start.y) {
        let prev = parent[&cur];
        steps.push((cur.0 - prev.0, cur.1 - prev.1));
        cur = prev;
    }
    steps.reverse();
    Some(steps)
}

#[test]
fn test_village_deterministic_state_hash() {
    let reg = ContentRegistry::load_from_dir(&data_dir()).unwrap();
    let s1 = GameState::new_village(42, &reg).unwrap();
    let s2 = GameState::new_village(42, &reg).unwrap();
    assert_eq!(state_hash(&s1), state_hash(&s2));
    assert_eq!(s1.zone_id, ZoneId::Village);
    assert_village_invariants(&s1, &reg);
    assert_ne!(
        state_hash(&s1),
        state_hash(&GameState::new_watchtower(42, &reg).unwrap())
    );
}

#[test]
fn test_village_walkability_and_solid_props() {
    let reg = ContentRegistry::load_from_dir(&data_dir()).unwrap();
    let state = GameState::new_village(42, &reg).unwrap();
    assert_village_invariants(&state, &reg);

    let p = state.player().unwrap();
    assert_eq!((p.footprint.w, p.footprint.h), (2, 2));
    assert!(state.grid.can_place_footprint(p.footprint));

    // Verify Wall, closed LinkedDoor, and PropSolid tiles all block 2x2 placement dynamically
    let mut checked_wall = false;
    let mut checked_closed_door = false;
    let mut checked_prop = false;
    for y in 0..state.grid.height as i32 {
        for x in 0..state.grid.width as i32 {
            match state.grid.get(x, y) {
                Some(TileKind::Wall) if !checked_wall => {
                    assert!(!state.grid.can_place_footprint(Footprint::new(x, y, 2, 2)));
                    checked_wall = true;
                }
                Some(TileKind::LinkedDoor { open: false, .. }) if !checked_closed_door => {
                    assert!(!state.grid.can_place_footprint(Footprint::new(x, y, 2, 2)));
                    checked_closed_door = true;
                }
                Some(TileKind::PropSolid) if !checked_prop => {
                    assert!(!state.grid.can_place_footprint(Footprint::new(x, y, 2, 2)));
                    checked_prop = true;
                }
                _ => {}
            }
        }
    }
    assert!(checked_wall && checked_closed_door && checked_prop);

    // PropSolid does not block sight
    assert!(!TileKind::PropSolid.blocks_sight());
}

#[test]
fn test_village_cottage_door_and_building_id() {
    let reg = ContentRegistry::load_from_dir(&data_dir()).unwrap();
    let mut state = GameState::new_village(42, &reg).unwrap();
    assert_village_invariants(&state, &reg);

    // Semantically locate an unlocked building door (e.g. Reeve's Hall / Cottage) with building_id
    let (door_id, building_id, door_tiles) = state
        .doors
        .values()
        .find_map(|d| {
            if d.locked {
                return None;
            }
            let tiles = state.grid.door_tiles(d.door_id);
            let bid = tiles
                .iter()
                .find_map(|&(tx, ty)| state.grid.get_building_id(tx, ty))?;
            Some((d.door_id, bid, tiles))
        })
        .expect("unlocked village building door with building_id");

    let p_fp = state.player().unwrap().footprint;
    let reachable = village_bfs_reachable(&state, p_fp, &BTreeSet::new());

    // Find an outdoor 2x2 tile immediately outside the door and an indoor 2x2 tile inside the building
    let outdoor_fp = reachable
        .iter()
        .map(|&(x, y)| Footprint::new(x, y, 2, 2))
        .find(|fp| {
            fp.tiles()
                .into_iter()
                .all(|(tx, ty)| state.grid.get_building_id(tx, ty).is_none())
                && door_tiles
                    .iter()
                    .any(|&(dx, dy)| fp.edge_distance(Footprint::new(dx, dy, 1, 1)) == 1)
                && state.is_footprint_free(*fp, Some(state.player().unwrap().id))
        })
        .expect("outdoor 2x2 tile adjacent to unlocked building door");

    let indoor_fp = reachable
        .iter()
        .map(|&(x, y)| Footprint::new(x, y, 2, 2))
        .find(|fp| {
            fp.tiles()
                .into_iter()
                .all(|(tx, ty)| state.grid.get_building_id(tx, ty) == Some(building_id))
                && door_tiles
                    .iter()
                    .all(|&(dx, dy)| !fp.contains(dx, dy))
                && state.is_footprint_free(*fp, Some(state.player().unwrap().id))
        })
        .expect("indoor 2x2 tile inside building");

    // Walk player to the outdoor side of the building door via BFS
    let to_door = bfs_path_2x2(&state, p_fp, |fp| fp == outdoor_fp)
        .expect("2x2 path from spawn to outside building door");
    for (dx, dy) in to_door {
        step_action(&mut state, &reg, PlayerAction::Move { dx, dy });
    }
    assert_eq!(state.player().unwrap().footprint, outdoor_fp);
    assert_eq!(state.grid.get_building_id(outdoor_fp.x, outdoor_fp.y), None);

    // Toggle the building door open
    step_action(
        &mut state,
        &reg,
        PlayerAction::ToggleDoor {
            door_id: Some(door_id),
        },
    );
    assert!(door_tiles.iter().all(|&(tx, ty)| matches!(
        state.grid.get(tx, ty),
        Some(TileKind::LinkedDoor {
            door_id: did,
            open: true
        }) if did == door_id
    )));

    // Step inside the building -> building_id == Some(building_id)
    let to_inside = bfs_path_2x2(&state, outdoor_fp, |fp| fp == indoor_fp)
        .expect("2x2 path through open door into building");
    for (dx, dy) in to_inside {
        step_action(&mut state, &reg, PlayerAction::Move { dx, dy });
    }
    let fp_in = state.player().unwrap().footprint;
    assert_eq!(fp_in, indoor_fp);
    assert_eq!(state.grid.get_building_id(fp_in.x, fp_in.y), Some(building_id));

    // Step back outside -> building_id == None
    let to_outside = bfs_path_2x2(&state, indoor_fp, |fp| fp == outdoor_fp)
        .expect("2x2 path back outside through open door");
    for (dx, dy) in to_outside {
        step_action(&mut state, &reg, PlayerAction::Move { dx, dy });
    }
    let fp_out = state.player().unwrap().footprint;
    assert_eq!(fp_out, outdoor_fp);
    assert_eq!(state.grid.get_building_id(fp_out.x, fp_out.y), None);
}

#[test]
fn test_village_keep_portal_round_trip() {
    let reg = ContentRegistry::load_from_dir(&data_dir()).unwrap();
    let mut state = GameState::new_village(42, &reg).unwrap();
    assert_village_invariants(&state, &reg);

    let initial_hp = state.player().unwrap().hp;
    let initial_mh = state
        .player()
        .unwrap()
        .equipment
        .main_hand
        .as_ref()
        .map(|i| i.instance_id);

    // Resolve the bridge toll so crossing Ashwater Bridge opens the Overworld Map
    state.world_flags.insert("bridge_toll_resolved".to_string());

    // Semantically locate the Ashwater Bridge Overworld exit portal and walk into it via 2x2 BFS
    let keep_portal = state
        .portals
        .iter()
        .find(|pt| pt.target_zone == ZoneId::Dungeon)
        .expect("Village portal to Ironcrown Keep")
        .clone();
    let path_to_portal = bfs_path_2x2(&state, state.player().unwrap().footprint, |fp| {
        fp.overlaps(keep_portal.footprint())
    })
    .expect("2x2 path from Village spawn to Keep Gate portal");
    for (dx, dy) in path_to_portal {
        step_action(&mut state, &reg, PlayerAction::Move { dx, dy });
        if state.overworld_active {
            break;
        }
    }
    assert!(state.overworld_active, "Crossing Ashwater Bridge must open Overworld Map");
    step_action(
        &mut state,
        &reg,
        PlayerAction::TravelOverworld {
            destination_id: "ironcrown_keep".to_string(),
        },
    );
    assert_eq!(state.zone_id, ZoneId::Dungeon);
    assert_eq!(state.run_origin, ZoneId::Village);
    assert_eq!(
        state.player().unwrap().footprint,
        Footprint::new(
            reg.dungeon.player_spawn[0],
            reg.dungeon.player_spawn[1],
            2,
            2
        )
    );
    assert_eq!(state.player().unwrap().hp, initial_hp);
    assert_eq!(
        state
            .player()
            .unwrap()
            .equipment
            .main_hand
            .as_ref()
            .map(|i| i.instance_id),
        initial_mh
    );

    // Semantically locate the return portal to Overworld in Ironcrown Approach Road and walk into it
    let return_portal = state
        .portals
        .iter()
        .find(|pt| pt.target_zone == ZoneId::Village)
        .expect("Dungeon return portal to Village")
        .clone();
    let expected_return_spawn = return_portal.target_spawn;
    let path_back = bfs_path_2x2(&state, state.player().unwrap().footprint, |fp| {
        fp.overlaps(return_portal.footprint())
    })
    .expect("2x2 path from Dungeon spawn to Village return portal");
    for (dx, dy) in path_back {
        step_action(&mut state, &reg, PlayerAction::Move { dx, dy });
        if state.overworld_active {
            break;
        }
    }
    assert!(state.overworld_active, "Stepping onto Ironcrown return road must open Overworld Map");
    step_action(
        &mut state,
        &reg,
        PlayerAction::TravelOverworld {
            destination_id: "oakhaven".to_string(),
        },
    );
    assert_eq!(state.zone_id, ZoneId::Village);
    assert_eq!(
        state.player().unwrap().footprint,
        Footprint::new(expected_return_spawn.0, expected_return_spawn.1, 2, 2)
    );
    assert_eq!(state.player().unwrap().hp, initial_hp);

    // Verify Watchtower Keep (--zone keep) still loads cleanly unchanged
    let keep = GameState::new_watchtower(42, &reg).unwrap();
    assert_eq!(keep.zone_id, ZoneId::Keep);
    assert_eq!(keep.run_origin, ZoneId::Keep);
}
