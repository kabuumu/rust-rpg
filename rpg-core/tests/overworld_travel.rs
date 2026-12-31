use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;

use rpg_core::actor::Disposition;
use rpg_core::grid::{Footprint, TileKind, TileSurface, ZoneId};
use rpg_core::{
    state_hash, step_action, CharacterCreationSpec, ContentRegistry, GameEvent, GameState,
    PlayerAction,
};

fn data_dir() -> PathBuf {
    let local = PathBuf::from("data");
    if local.is_dir() {
        return local;
    }
    PathBuf::from("../data")
}

fn load_reg() -> ContentRegistry {
    ContentRegistry::load_from_dir(&data_dir()).expect("data/*.toml should load cleanly")
}

fn bfs_path_2x2(
    state: &GameState,
    start: Footprint,
    avoid_portals: bool,
    goal: impl Fn(Footprint) -> bool,
) -> Option<Vec<(i32, i32)>> {
    let p_id = state.player().map(|p| p.id);
    let mut visited = BTreeSet::new();
    let mut queue: VecDeque<(Footprint, Vec<(i32, i32)>)> = VecDeque::new();
    visited.insert((start.x, start.y));
    queue.push_back((start, Vec::new()));

    while let Some((cur, path)) = queue.pop_front() {
        if goal(cur) {
            return Some(path);
        }
        for (dx, dy) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
            let next = cur.shifted(dx, dy);
            if visited.contains(&(next.x, next.y)) {
                continue;
            }
            if avoid_portals && state.portals.iter().any(|pt| next.overlaps(pt.footprint())) {
                continue;
            }
            if state.grid.can_place_footprint(next) && state.is_footprint_free(next, p_id) {
                visited.insert((next.x, next.y));
                let mut np = path.clone();
                np.push((dx, dy));
                queue.push_back((next, np));
            }
        }
    }
    None
}

fn walk_to_and_open_overworld(state: &mut GameState, reg: &ContentRegistry) -> Vec<GameEvent> {
    let portal = state
        .portals
        .iter()
        .find(|p| p.opens_overworld)
        .expect("current zone must have an opens_overworld travel exit")
        .clone();
    let start = state.player().unwrap().footprint;
    let path = bfs_path_2x2(state, start, false, |fp| fp.overlaps(portal.footprint()))
        .expect("2x2 path from player to overworld exit portal");
    let mut all_events = Vec::new();
    for (dx, dy) in path {
        let evs = step_action(state, reg, PlayerAction::Move { dx, dy });
        all_events.extend(evs);
        if state.overworld_active || state.active_dialogue.is_some() {
            break;
        }
    }
    all_events
}

#[test]
fn test_overworld_click_to_travel_time_progression_zero_encounters_and_determinism() {
    let reg = load_reg();
    assert_eq!(reg.overworld.locations.len(), 3);
    assert!(reg.overworld.find_location("oakhaven").is_some());
    assert!(reg.overworld.find_location("sun_oath_shrine").is_some());
    assert!(reg.overworld.find_location("ironcrown_keep").is_some());
    let expected_route = reg
        .overworld
        .find_route("oakhaven", "ironcrown_keep")
        .expect("route from oakhaven to ironcrown_keep");
    assert!(expected_route.travel_ticks > 0);

    let run_once = || -> (GameState, u64, u64) {
        let spec = CharacterCreationSpec::from_preset("diplomat", &reg).unwrap();
        let mut s = GameState::new_village_with_character(42, &spec, &reg).unwrap();
        assert_eq!(s.zone_id, ZoneId::Village);
        assert_eq!(s.overworld_location_id, "oakhaven");
        assert!(!s.overworld_active);

        // Verify Ashwater River water tiles & wooden toll bridge exist
        let water_count = s
            .grid
            .surfaces
            .iter()
            .filter(|&&surf| surf == TileSurface::Water as u8)
            .count();
        assert!(
            water_count >= 20,
            "Oakhaven should have Ashwater River water tiles along the northern edge"
        );
        let bridge_portal = s
            .portals
            .iter()
            .find(|p| p.opens_overworld)
            .expect("Oakhaven bridge exit portal");
        assert_eq!(
            s.grid.get_surface(bridge_portal.x, bridge_portal.y),
            TileSurface::WoodFloor as u8,
            "Bridge exit should sit on wooden bridge planks"
        );

        // Verify Mayor Aldric & bridge tollkeeper exist
        let mayor = s
            .actors
            .iter()
            .find(|a| a.role == "npc_quest_giver")
            .expect("Mayor Aldric");
        assert!(
            mayor.name.contains("Mayor"),
            "Quest giver should be Mayor Aldric, got {}",
            mayor.name
        );
        let tollkeeper = s
            .actors
            .iter()
            .find(|a| a.role == "village_bridge_tollkeeper")
            .expect("Toll-Sergeant Dren")
            .clone();

        // Walk up to Toll-Sergeant Dren and pay the 15g bridge toll
        let gold_before = s.player().unwrap().gold;
        let path_to_dren = bfs_path_2x2(&s, s.player().unwrap().footprint, true, |fp| {
            fp.edge_distance(tollkeeper.footprint) <= 2 && !fp.overlaps(bridge_portal.footprint())
        })
        .expect("path to bridge tollkeeper");
        for (dx, dy) in path_to_dren {
            step_action(&mut s, &reg, PlayerAction::Move { dx, dy });
            if s.player().unwrap().footprint.edge_distance(tollkeeper.footprint) <= 2 {
                break;
            }
        }
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: tollkeeper.id });
        assert!(s.active_dialogue.is_some());
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "toll_pay".to_string(),
            },
        );
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);
        assert_eq!(s.player().unwrap().gold, gold_before - 15);
        assert!(s.world_flags.contains("bridge_toll_resolved"));

        // Cross the Ashwater Bridge -> opens Overworld Map cleanly
        let evs = walk_to_and_open_overworld(&mut s, &reg);
        assert!(s.overworld_active, "Crossing bridge must open Overworld Map");
        assert!(
            evs.iter()
                .any(|e| matches!(e, GameEvent::OverworldOpened { location_id, .. } if location_id == "oakhaven"))
        );

        let tick_before_travel = s.world_tick;
        let hp_before_travel = s.player().unwrap().hp;

        // Click-to-travel to Ironcrown Keep
        let travel_evs = step_action(
            &mut s,
            &reg,
            PlayerAction::TravelOverworld {
                destination_id: "ironcrown_keep".to_string(),
            },
        );
        assert!(!s.overworld_active);
        assert_eq!(s.zone_id, ZoneId::Dungeon);
        assert_eq!(s.overworld_location_id, "ironcrown_keep");
        assert_eq!(s.overworld_travel_count, 1);
        // Deterministic time progression & zero random encounters (zero HP loss)
        assert_eq!(
            s.world_tick,
            tick_before_travel + expected_route.travel_ticks,
            "Travel must advance world_tick deterministically by route.travel_ticks"
        );
        assert_eq!(
            s.player().unwrap().hp,
            hp_before_travel,
            "Zero random encounters: HP must be unchanged on arrival"
        );
        assert!(travel_evs.iter().any(|e| matches!(
            e,
            GameEvent::OverworldTraveled {
                from_id,
                to_id,
                travel_ticks,
                ..
            } if from_id == "oakhaven" && to_id == "ironcrown_keep" && *travel_ticks == expected_route.travel_ticks
        )));

        let hash = state_hash(&s);
        let tick = s.world_tick;
        (s, hash, tick)
    };

    let (s1, h1, t1) = run_once();
    let (s2, h2, t2) = run_once();
    assert_eq!(h1, h2, "Overworld travel replay must be bit-for-bit deterministic");
    assert_eq!(t1, t2);
    assert_eq!(s1.player().unwrap().footprint, s2.player().unwrap().footprint);
}

#[test]
fn test_ironcrown_keep_unmistakably_outdoor_arrival_and_three_entrances() {
    let reg = load_reg();
    let spec = CharacterCreationSpec::level1_default(&reg);
    let s = GameState::new_dungeon_with_character(42, &spec, &reg).unwrap();
    let p_fp = s.player().unwrap().footprint;

    // 1. Arrival must be in an outdoor room with outdoor ground surfaces (Dirt/Grass/Cobble)
    let cx = p_fp.x + 1;
    let cy = p_fp.y + 1;
    let in_outdoor_room = reg
        .dungeon
        .rooms
        .iter()
        .any(|r| r.outdoor && r.contains(cx, cy));
    assert!(
        in_outdoor_room,
        "Ironcrown Keep arrival spawn ({},{}) must lie in an outdoor room",
        p_fp.x, p_fp.y
    );
    let spawn_surf = s.grid.get_surface(p_fp.x, p_fp.y);
    assert!(
        spawn_surf == TileSurface::Dirt as u8
            || spawn_surf == TileSurface::Grass as u8
            || spawn_surf == TileSurface::Cobble as u8,
        "Arrival ground surface must be outdoor Dirt/Grass/Cobble, got {spawn_surf}"
    );

    // 2. Return exit portal must be present on the exterior approach road and open Overworld
    let exit_portal = s
        .portals
        .iter()
        .find(|p| p.opens_overworld)
        .expect("Ironcrown Keep must have an exterior road return exit opening the Overworld Map");
    assert!(
        bfs_path_2x2(&s, p_fp, false, |fp| fp.overlaps(exit_portal.footprint())).is_some(),
        "Exterior return exit must be directly walkable from arrival spawn"
    );

    // 3. All 3 distinct perimeter entrances (#14 Main Gate, #15 West Postern, #16 East Cellar Postern)
    //    must be reachable from the exterior arrival!
    for (door_id, name) in [
        (14u32, "Ironcrown Outer Gate"),
        (15u32, "West Postern Gate"),
        (16u32, "East Cellar Postern"),
    ] {
        assert!(
            s.doors.contains_key(&door_id),
            "Ironcrown Keep missing perimeter entrance Door #{door_id} ({name})"
        );
        let tiles = s.grid.door_tiles(door_id);
        assert!(
            !tiles.is_empty(),
            "Door #{door_id} ({name}) has no tiles in grid"
        );
        let reachable = bfs_path_2x2(&s, p_fp, true, |fp| {
            tiles
                .iter()
                .any(|&(dx, dy)| fp.edge_distance(Footprint::new(dx, dy, 1, 1)) <= 1)
        });
        assert!(
            reachable.is_some(),
            "Perimeter entrance Door #{door_id} ({name}) must be reachable from Ironcrown Keep's outdoor arrival"
        );
    }
}

#[test]
fn test_bridge_toll_blocks_open_crossing_and_round_trip_preserves_all_changes() {
    let reg = load_reg();
    let spec = CharacterCreationSpec::from_preset("fighter", &reg).unwrap();
    let mut s = GameState::new_village_with_character(42, &spec, &reg).unwrap();

    // 1. Attempting to walk straight across the bridge unstealthed while toll is unresolved
    //    must halt the player and trigger Toll-Sergeant Dren's confrontation!
    walk_to_and_open_overworld(&mut s, &reg);
    assert!(
        !s.overworld_active,
        "Unstealthed player should be halted by Ironcrown tollmen before crossing the bridge"
    );
    assert!(
        s.active_dialogue.is_some(),
        "Toll-Sergeant Dren should confront the player at the bridge"
    );

    // 2. Refuse and provoke -> fight & defeat Toll-Sergeant Dren (leaving a corpse!)
    step_action(
        &mut s,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "toll_fight".to_string(),
        },
    );
    step_action(&mut s, &reg, PlayerAction::CloseDialogue);

    // Verify village watchman Bram is NOT provoked by fighting Ironcrown bridge bandits
    let watchman = s
        .actors
        .iter()
        .find(|a| a.role == "npc_watchman")
        .expect("Watchman Bram");
    assert_eq!(
        watchman.disposition,
        Disposition::Friendly,
        "Fighting Ironcrown bridge bandits must not turn Watchman Bram hostile"
    );

    // Defeat both bridge bandits
    let bandit_ids: Vec<u64> = s
        .actors
        .iter()
        .filter(|a| {
            a.role == "village_bridge_tollkeeper" || a.role == "village_bridge_guard"
        })
        .map(|a| a.id)
        .collect();
    assert_eq!(bandit_ids.len(), 2);
    for bid in &bandit_ids {
        for _ in 0..80 {
            let alive = s.actors.iter().any(|a| a.id == *bid && a.is_alive());
            if !alive {
                break;
            }
            if s.player().unwrap().hp < 40 {
                let tonic_id = s
                    .player()
                    .unwrap()
                    .inventory
                    .iter_items()
                    .find(|i| i.def_id() == "apothecary_tonic" || i.def_id() == "linen_bandage")
                    .map(|i| i.instance_id);
                if let Some(tonic_id) = tonic_id {
                    step_action(&mut s, &reg, PlayerAction::UseItem { item_id: tonic_id });
                    continue;
                }
            }
            let target_fp = s.actors.iter().find(|a| a.id == *bid).unwrap().footprint;
            let p_fp = s.player().unwrap().footprint;
            if p_fp.edge_distance(target_fp) <= 1 {
                step_action(&mut s, &reg, PlayerAction::Attack { target_id: *bid });
            } else if let Some(path) = bfs_path_2x2(&s, p_fp, true, |fp| {
                fp.edge_distance(target_fp) <= 1
            }) {
                if let Some(&(dx, dy)) = path.first() {
                    step_action(&mut s, &reg, PlayerAction::Move { dx, dy });
                }
            } else {
                step_action(&mut s, &reg, PlayerAction::Wait);
            }
        }
        let b_after = s.actors.iter().find(|a| a.id == *bid).unwrap();
        assert!(
            !b_after.is_alive(),
            "Fighter (hp={}/{}, alive={}) should defeat bridge bandit #{bid} (hp={}, disp={:?}, fp={:?}, p_fp={:?})",
            s.player().unwrap().hp,
            s.player().unwrap().max_hp,
            s.player().unwrap().is_alive(),
            b_after.hp,
            b_after.disposition,
            b_after.footprint,
            s.player().unwrap().footprint,
        );
    }

    // 3. Cross the now-cleared bridge -> Overworld -> travel to Ironcrown Keep
    walk_to_and_open_overworld(&mut s, &reg);
    assert!(s.overworld_active, "Bridge should open Overworld once bandits are defeated");
    step_action(
        &mut s,
        &reg,
        PlayerAction::TravelOverworld {
            destination_id: "ironcrown_keep".to_string(),
        },
    );
    assert_eq!(s.zone_id, ZoneId::Dungeon);

    // 4. Alter Ironcrown Keep: walk to East Cellar Postern (Door #16) and smash it down!
    let door16_tiles = s.grid.door_tiles(16);
    let path_to_d16 = bfs_path_2x2(&s, s.player().unwrap().footprint, true, |fp| {
        door16_tiles
            .iter()
            .any(|&(dx, dy)| fp.edge_distance(Footprint::new(dx, dy, 1, 1)) <= 1)
    })
    .expect("path to Door #16 East Cellar Postern");
    for (dx, dy) in path_to_d16 {
        step_action(&mut s, &reg, PlayerAction::Move { dx, dy });
    }
    for _ in 0..12 {
        if s.doors.get(&16).is_some_and(|d| d.broken) {
            break;
        }
        step_action(&mut s, &reg, PlayerAction::SmashDoor { door_id: Some(16) });
    }
    assert!(
        s.doors.get(&16).is_some_and(|d| d.broken),
        "Door #16 East Cellar Postern should be smashed open"
    );
    let door16_open_in_grid = door16_tiles
        .iter()
        .all(|&(dx, dy)| matches!(s.grid.get(dx, dy), Some(TileKind::LinkedDoor { open: true, .. })));
    assert!(door16_open_in_grid);

    // 5. Return to exterior exit -> Overworld -> travel back to Oakhaven
    walk_to_and_open_overworld(&mut s, &reg);
    assert!(s.overworld_active);
    assert_eq!(s.overworld_location_id, "ironcrown_keep");
    step_action(
        &mut s,
        &reg,
        PlayerAction::TravelOverworld {
            destination_id: "oakhaven".to_string(),
        },
    );
    assert_eq!(s.zone_id, ZoneId::Village);
    assert_eq!(s.overworld_location_id, "oakhaven");

    // Verify Oakhaven changes persisted: both bridge bandits remain dead!
    for bid in &bandit_ids {
        let bandit = s
            .actors
            .iter()
            .find(|a| a.id == *bid)
            .expect("Dead bridge bandit corpse must persist in Oakhaven");
        assert!(!bandit.is_alive(), "Defeated bridge bandit #{bid} must stay dead on return");
    }

    // 6. Travel back to Ironcrown Keep -> verify smashed Door #16 persisted!
    walk_to_and_open_overworld(&mut s, &reg);
    assert!(s.overworld_active);
    step_action(
        &mut s,
        &reg,
        PlayerAction::TravelOverworld {
            destination_id: "ironcrown_keep".to_string(),
        },
    );
    assert_eq!(s.zone_id, ZoneId::Dungeon);
    assert!(
        s.doors.get(&16).is_some_and(|d| d.broken),
        "Smashed Door #16 in Ironcrown Keep must stay broken on return"
    );
}

#[test]
fn test_neutral_guard_allied_awareness_noise_hearing_and_combat_follow_through() {
    let reg = load_reg();
    let spec = CharacterCreationSpec::from_preset("fighter", &reg).unwrap();
    let mut s = GameState::new_dungeon_with_character(42, &spec, &reg).unwrap();

    let warden_id = s
        .actors
        .iter()
        .find(|a| a.role == "dungeon_gatekeeper")
        .expect("Gatehouse Warden")
        .id;
    let patrol_id = s
        .actors
        .iter()
        .find(|a| a.role == "dungeon_patrol" && a.faction == "ironcrown_bailey")
        .expect("Outer Bailey patrol sharing faction with Gatehouse Warden")
        .id;

    assert_eq!(
        s.actors.iter().find(|a| a.id == warden_id).unwrap().disposition,
        Disposition::Neutral
    );

    // Move player next to the Bailey Patrol in sight/earshot of the Gatehouse Warden and attack
    let p_target_fp = s.actors.iter().find(|a| a.id == patrol_id).unwrap().footprint;
    s.actors[0].footprint = Footprint::new(p_target_fp.x + 2, p_target_fp.y, 2, 2);
    s.recompute_fov();

    let warden_start_fp = s.actors.iter().find(|a| a.id == warden_id).unwrap().footprint;
    step_action(&mut s, &reg, PlayerAction::Attack { target_id: patrol_id });

    // Gatehouse Warden must immediately flip Hostile + Alerted and refuse parley!
    let warden = s.actors.iter().find(|a| a.id == warden_id).unwrap();
    assert_eq!(
        warden.disposition,
        Disposition::Hostile,
        "Neutral Gatehouse Warden must turn Hostile when his bailey ally is attacked nearby"
    );
    assert!(
        s.is_actor_in_active_combat(warden),
        "Hostile alerted Gatehouse Warden must refuse parley"
    );

    // Over several turns, the newly-Hostile Gatehouse Warden must actively close distance / engage
    let mut moved_or_attacked = false;
    for _ in 0..8 {
        let evs = step_action(&mut s, &reg, PlayerAction::Wait);
        let w_now = s.actors.iter().find(|a| a.id == warden_id).unwrap();
        if w_now.footprint != warden_start_fp
            || evs.iter().any(|e| {
                matches!(
                    e,
                    GameEvent::AttackStarted { attacker_id, .. }
                        | GameEvent::TelegraphStarted { actor_id: attacker_id, .. }
                        if *attacker_id == warden_id
                )
            })
        {
            moved_or_attacked = true;
            break;
        }
    }
    assert!(
        moved_or_attacked,
        "Gatehouse Warden must actively close distance or attack once Hostile, not stall in Wait"
    );
}

#[test]
fn test_village_distinct_crimes_wild_trees_exempt_and_wide_bridge() {
    let reg = load_reg();
    let spec = CharacterCreationSpec::from_preset("arcane_pyromancer", &reg).unwrap();
    let mut s = GameState::new_village_with_character(42, &spec, &reg).unwrap();

    // Verify Ashwater Bridge is widened to 4 tiles for multi-actor maneuvering
    let bridge_portal = s
        .portals
        .iter()
        .find(|p| p.opens_overworld)
        .expect("Ashwater Bridge portal");
    assert!(
        bridge_portal.w >= 4,
        "Ashwater Bridge must be at least 4 tiles wide (got {})",
        bridge_portal.w
    );

    // 1. Burning a wild roadside tree must NOT trigger village arson or smithy theft!
    let tree = s
        .props
        .iter()
        .find(|p| {
            reg.village_gen.tree_models.iter().any(|tm| tm == &p.tile_model_id)
                && s.grid.get_building_id(p.x, p.y).is_none()
        })
        .cloned()
        .expect("Oakhaven must have an outdoor wild tree");
    // Place player within spell reach of the wild tree (clear of buildings)
    let cast_fp = (0..=4)
        .flat_map(|dy| (-4..=4).map(move |dx| (dx, dy)))
        .map(|(dx, dy)| Footprint::new(tree.x + dx, tree.y + dy, 2, 2))
        .find(|&fp| {
            fp.edge_distance(Footprint::new(tree.x, tree.y, 1, 1)) >= 2
                && fp.edge_distance(Footprint::new(tree.x, tree.y, 1, 1)) <= 4
                && s.grid.can_place_footprint(fp)
                && s.is_footprint_free(fp, Some(s.actors[0].id))
                && s.grid.get_building_id(fp.x, fp.y).is_none()
        })
        .expect("cast spot near wild tree");
    s.actors[0].footprint = cast_fp;
    step_action(
        &mut s,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "fire_rift".into(),
            target_x: tree.x,
            target_y: tree.y,
            force_dx: 0,
            force_dy: 0,
        },
    );
    step_action(&mut s, &reg, PlayerAction::ReleaseSpell);
    assert!(
        !s.world_flags.contains("village_theft_crime"),
        "Scorching a wild tree must never trigger smithy theft"
    );
    assert!(
        !s.world_flags.contains("village_arson_crime"),
        "Scorching a wild roadside tree must not trigger village arson"
    );
    let watchman = s
        .actors
        .iter()
        .find(|a| a.role == "npc_watchman")
        .unwrap();
    assert_eq!(
        watchman.disposition,
        Disposition::Friendly,
        "Watchman Bram must remain Friendly when only a wild tree is scorched"
    );
}

#[test]
fn test_mayor_aldric_persistent_reactivity_across_overworld_round_trip() {
    let reg = load_reg();
    let spec = CharacterCreationSpec::from_preset("fighter", &reg).unwrap();
    let mut s = GameState::new_village_with_character(42, &spec, &reg).unwrap();

    // Kill both Ironcrown bridge bandits -> sets persistent `bridge_bandits_slaughtered`
    let bandit_ids: Vec<u64> = s
        .actors
        .iter()
        .filter(|a| a.faction == "ironcrown_bridge")
        .map(|a| a.id)
        .collect();
    for bid in &bandit_ids {
        for _ in 0..80 {
            if !s.actors.iter().any(|a| a.id == *bid && a.is_alive()) {
                break;
            }
            let target_fp = s.actors.iter().find(|a| a.id == *bid).unwrap().footprint;
            let p_fp = s.player().unwrap().footprint;
            if p_fp.edge_distance(target_fp) <= 1 {
                step_action(&mut s, &reg, PlayerAction::Attack { target_id: *bid });
            } else if let Some(path) = bfs_path_2x2(&s, p_fp, true, |fp| {
                fp.edge_distance(target_fp) <= 1
            }) {
                if let Some(&(dx, dy)) = path.first() {
                    step_action(&mut s, &reg, PlayerAction::Move { dx, dy });
                }
            } else {
                step_action(&mut s, &reg, PlayerAction::Wait);
            }
        }
    }
    assert!(
        s.world_flags.contains("bridge_bandits_slaughtered"),
        "Slaughtering all Ironcrown bridge bandits must set persistent bridge_bandits_slaughtered flag"
    );

    // Travel to Ironcrown Keep and return to Oakhaven via Overworld Map
    walk_to_and_open_overworld(&mut s, &reg);
    assert!(s.overworld_active);
    step_action(
        &mut s,
        &reg,
        PlayerAction::TravelOverworld {
            destination_id: "ironcrown_keep".into(),
        },
    );
    assert_eq!(s.zone_id, ZoneId::Dungeon);
    walk_to_and_open_overworld(&mut s, &reg);
    step_action(
        &mut s,
        &reg,
        PlayerAction::TravelOverworld {
            destination_id: "oakhaven".into(),
        },
    );
    assert_eq!(s.zone_id, ZoneId::Village);

    // Speak to Mayor Aldric upon return -> must react to the bridge slaughter!
    let mayor = s
        .actors
        .iter()
        .find(|a| a.role == "npc_quest_giver")
        .unwrap()
        .clone();
    s.actors[0].footprint = Footprint::new(mayor.footprint.x, mayor.footprint.y + 2, 2, 2);
    step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: mayor.id });
    let active = s
        .active_dialogue
        .as_ref()
        .expect("Mayor Aldric dialogue should open");
    assert_eq!(
        active.node_id, "mayor_bridge_slaughtered",
        "Mayor Aldric must persistently react to the slaughtered bridge guards after returning from Ironcrown Keep"
    );
}
