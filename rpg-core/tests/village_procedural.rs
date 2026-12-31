use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;

use rpg_core::actor::Disposition;
use rpg_core::dialogue::QuestStatus;
use rpg_core::fov::has_line_of_sight;
use rpg_core::grid::{Footprint, TileKind, ZoneId};
use rpg_core::model_schema::DungeonPropPlacement;
use rpg_core::{
    assert_village_invariants, generate_campaign_village, merchant_catalog_items, state_hash,
    step_action, validate_village_invariants, village_bfs_reachable, village_layout_fingerprint,
    ContentRegistry, GameEvent, GameState, PlayerAction,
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

/// Shortest cardinal 2x2 path avoiding walls, locked doors, and optionally living NPCs.
fn find_walk_steps<F>(state: &GameState, ignore_patrollers: bool, goal: &F) -> Vec<(i32, i32)>
where
    F: Fn(&GameState, Footprint) -> bool,
{
    let p = state.player().expect("player");
    let start = p.footprint;
    if goal(state, start) {
        return Vec::new();
    }
    let mut parent: BTreeMap<(i32, i32), ((i32, i32), (i32, i32))> = BTreeMap::new();
    let mut queue = VecDeque::new();
    parent.insert((start.x, start.y), ((start.x, start.y), (0, 0)));
    queue.push_back((start.x, start.y));

    let can_step = |fp: Footprint| -> bool {
        let tiles_ok = fp.tiles().into_iter().all(|(tx, ty)| match state.grid.get(tx, ty) {
            Some(TileKind::LinkedDoor { door_id, .. }) => {
                !state.doors.get(&door_id).is_some_and(|d| d.locked && !d.broken)
            }
            Some(tile) => tile.is_passable_for(fp.w, fp.h),
            None => false,
        });
        if !tiles_ok {
            return false;
        }
        if !goal(state, fp) && state.portals.iter().any(|pt| fp.overlaps(pt.footprint())) {
            return false;
        }
        !state.actors.iter().any(|a| {
            !a.is_player
                && a.is_alive()
                && !(ignore_patrollers
                    && a.disposition != Disposition::Hostile
                    && a.patrol_waypoints.len() >= 2)
                && a.footprint.overlaps(fp)
        })
    };

    let mut target_pos = None;
    while let Some((cx, cy)) = queue.pop_front() {
        for (dx, dy) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
            let nx = cx + dx;
            let ny = cy + dy;
            if parent.contains_key(&(nx, ny)) {
                continue;
            }
            let cand = Footprint::new(nx, ny, start.w, start.h);
            if !can_step(cand) {
                continue;
            }
            parent.insert((nx, ny), ((cx, cy), (dx, dy)));
            if goal(state, cand) {
                target_pos = Some((nx, ny));
                break;
            }
            queue.push_back((nx, ny));
        }
        if target_pos.is_some() {
            break;
        }
    }

    let Some(mut cur) = target_pos else {
        return Vec::new();
    };
    let mut steps = Vec::new();
    while cur != (start.x, start.y) {
        let (prev, dir) = parent[&cur];
        steps.push(dir);
        cur = prev;
    }
    steps.reverse();
    steps
}

fn walk_real_actions<F>(state: &mut GameState, reg: &ContentRegistry, goal: F)
where
    F: Fn(&GameState, Footprint) -> bool,
{
    for _ in 0..220 {
        let p_fp = state.player().expect("player").footprint;
        if goal(state, p_fp) {
            return;
        }
        let steps = find_walk_steps(state, false, &goal);
        let (dx, dy) = if let Some(&step) = steps.first() {
            step
        } else {
            let static_steps = find_walk_steps(state, true, &goal);
            if let Some(&step) = static_steps.first() {
                step
            } else {
                panic!(
                    "seed={} no walkable 2x2 path found from {:?}",
                    state.seed, p_fp
                );
            }
        };
        let next_fp = p_fp.shifted(dx, dy);
        let closed_door = next_fp.tiles().into_iter().find_map(|(tx, ty)| {
            if let Some(TileKind::LinkedDoor {
                door_id,
                open: false,
            }) = state.grid.get(tx, ty)
            {
                Some(door_id)
            } else {
                None
            }
        });
        if let Some(did) = closed_door {
            step_action(
                state,
                reg,
                PlayerAction::ToggleDoor { door_id: Some(did) },
            );
        }
        let zone_before = state.zone_id;
        step_action(state, reg, PlayerAction::Move { dx, dy });
        if state.zone_id != zone_before {
            return;
        }
    }
    panic!("seed={} walk_real_actions exceeded step budget", state.seed);
}

#[test]
fn test_50_seed_generation_invariants_diversity_and_retry_histogram() {
    let reg = load_reg();
    let mut retry_histogram: BTreeMap<u32, usize> = BTreeMap::new();
    let mut unique_fingerprints = BTreeSet::new();
    let mut unique_gates = BTreeSet::new();
    let mut unique_buildings = BTreeSet::new();
    let mut observed_facings = BTreeSet::new();
    let mut unique_patrols = BTreeSet::new();
    let mut unique_stocks = BTreeSet::new();
    let mut unique_lock_dcs = BTreeSet::new();
    let mut unique_spawns = BTreeSet::new();

    for seed in 1..=50u64 {
        let mut next_a = 1u64;
        let mut next_i = 1u64;
        let generated = generate_campaign_village(seed, &reg, None, &mut next_a, &mut next_i)
            .unwrap_or_else(|e| panic!("Seed {seed} failed to generate village: {e}"));
        assert!(
            generated.attempts_used >= 1 && generated.attempts_used <= reg.village_gen.max_attempts,
            "Seed {seed} attempts_used={} out of range",
            generated.attempts_used
        );
        *retry_histogram.entry(generated.attempts_used).or_insert(0) += 1;

        let state = GameState::new_village(seed, &reg)
            .unwrap_or_else(|e| panic!("GameState::new_village({seed}) failed: {e}"));
        assert_village_invariants(&state, &reg);

        let fp = village_layout_fingerprint(&state);
        unique_gates.insert(fp.gate_pos);
        unique_spawns.insert(fp.player_spawn);
        for b in &fp.buildings {
            observed_facings.insert(b.5);
        }
        unique_buildings.insert(fp.buildings.clone());
        unique_patrols.insert(fp.watchman_patrol.clone());
        unique_stocks.insert(fp.shop_stock_multiset.clone());
        unique_lock_dcs.insert(fp.backroom_lock_dc);
        unique_fingerprints.insert(fp);
    }

    eprintln!(
        "[50-seed diversity] fingerprints={}/50 gates={} spawns={} buildings={} facings={:?} patrols={} stocks={} lock_dcs={} retry_histogram={:?}",
        unique_fingerprints.len(),
        unique_gates.len(),
        unique_spawns.len(),
        unique_buildings.len(),
        observed_facings,
        unique_patrols.len(),
        unique_stocks.len(),
        unique_lock_dcs.len(),
        retry_histogram
    );

    assert!(
        unique_fingerprints.len() >= 48,
        "Expected near-unique seed-independent fingerprints across 50 seeds, got {}",
        unique_fingerprints.len()
    );
    assert!(
        unique_gates.len() >= 12,
        "Expected >= 12 distinct Keep Gate positions across 50 seeds, got {}",
        unique_gates.len()
    );
    assert!(
        unique_buildings.len() >= 48,
        "Expected >= 48 distinct building placement/orientation layouts across 50 seeds, got {}",
        unique_buildings.len()
    );
    for dir in ['N', 'S', 'E', 'W'] {
        assert!(
            observed_facings.contains(&dir),
            "Expected all 4 road-facing building orientations N/S/E/W across 50 seeds; missing '{dir}' (observed {:?})",
            observed_facings
        );
    }
    assert!(
        unique_patrols.len() >= 45,
        "Expected >= 45 distinct Watchman patrol routes across 50 seeds, got {}",
        unique_patrols.len()
    );
    assert!(
        unique_stocks.len() >= 25,
        "Expected >= 25 distinct shop stock multisets across 50 seeds, got {}",
        unique_stocks.len()
    );
    assert!(
        unique_lock_dcs.len() >= 6,
        "Expected >= 6 distinct backroom lock DCs across 50 seeds, got {:?}",
        unique_lock_dcs
    );
}

#[test]
fn test_procedural_village_determinism_and_clean_retry_failure() {
    let reg = load_reg();
    for seed in [1u64, 7, 19, 42, 50] {
        let s1 = GameState::new_village(seed, &reg).unwrap();
        let s2 = GameState::new_village(seed, &reg).unwrap();
        assert_eq!(state_hash(&s1), state_hash(&s2));
        assert_eq!(s1.grid.tiles, s2.grid.tiles);
        assert_eq!(s1.grid.surfaces, s2.grid.surfaces);
        assert_eq!(s1.grid.building_ids, s2.grid.building_ids);
        assert_eq!(s1.grid.shadow_tiles, s2.grid.shadow_tiles);
        assert_eq!(s1.doors, s2.doors);
        assert_eq!(s1.portals, s2.portals);
        assert_eq!(s1.default_spawn, s2.default_spawn);
        assert_eq!(
            village_layout_fingerprint(&s1),
            village_layout_fingerprint(&s2)
        );

        let shop1 = s1.actors.iter().find(|a| a.is_merchant).unwrap().id;
        let shop2 = s2.actors.iter().find(|a| a.is_merchant).unwrap().id;
        let cat1: Vec<(u64, String, bool)> = merchant_catalog_items(&s1, shop1)
            .into_iter()
            .map(|(it, p)| (it.instance_id, it.def_id().to_string(), p))
            .collect();
        let cat2: Vec<(u64, String, bool)> = merchant_catalog_items(&s2, shop2)
            .into_iter()
            .map(|(it, p)| (it.instance_id, it.def_id().to_string(), p))
            .collect();
        assert_eq!(cat1, cat2);
    }

    // Exhausted retries must return a clear Err (never fall back to a hardcoded layout)
    // and must NOT pollute next_actor_id / next_item_id on failed attempts.
    let mut impossible_reg = reg.clone();
    impossible_reg.village_gen.max_attempts = 3;
    impossible_reg.village_gen.street_lamp_min = 99;
    impossible_reg.village_gen.street_lamp_max = 99;

    let mut next_a = 100u64;
    let mut next_i = 500u64;
    let err = generate_campaign_village(
        42,
        &impossible_reg,
        None,
        &mut next_a,
        &mut next_i,
    )
    .err()
    .expect("exhausted retries must return Err, never silent fallback");
    assert!(
        err.contains("after 3 attempts"),
        "Expected clear attempt-cap diagnostic, got: {err}"
    );
    assert_eq!(next_a, 100, "Failed attempts must not pollute next_actor_id");
    assert_eq!(next_i, 500, "Failed attempts must not pollute next_item_id");
}

#[test]
fn test_village_invariants_reject_corrupted_states() {
    let reg = load_reg();
    let base = GameState::new_village(42, &reg).unwrap();
    assert_village_invariants(&base, &reg);

    let shop_id = base
        .actors
        .iter()
        .find(|a| a.is_merchant)
        .unwrap()
        .id;
    let back_door_id = base
        .doors
        .values()
        .find(|d| d.locked && d.owner_id == Some(shop_id))
        .unwrap()
        .door_id;
    let back_door_tiles = base.grid.door_tiles(back_door_id);

    // 1. Player spawn overlapping Keep Gate portal -> rejected
    {
        let mut s = base.clone();
        let pt = s.portals.iter().find(|p| p.target_zone == ZoneId::Dungeon).unwrap().clone();
        s.actors[0].footprint = Footprint::new(pt.x, pt.y, 2, 2);
        assert!(
            validate_village_invariants(&s, &reg).is_err(),
            "Player spawn overlapping portal must fail invariants"
        );
    }

    // 2. Placing a street lamp directly lighting the shadowed backroom approach -> rejected
    {
        let mut s = base.clone();
        let reach = village_bfs_reachable(&s, s.player().unwrap().footprint, &BTreeSet::new());
        let approach = reach
            .iter()
            .map(|&(x, y)| Footprint::new(x, y, 2, 2))
            .find(|fp| {
                s.is_footprint_in_shadow(*fp)
                    && back_door_tiles
                        .iter()
                        .any(|&(dx, dy)| fp.edge_distance(Footprint::new(dx, dy, 1, 1)) == 1)
            })
            .expect("shadow approach");
        s.props.push(DungeonPropPlacement {
            id: 9999,
            x: approach.x,
            y: approach.y,
            tile_model_id: "lantern_post".to_string(),
            yaw_deg: 0.0,
            palette_overrides: BTreeMap::new(),
            building_id: None,
            cutaway_role: None,
            light_radius: 6.0,
            distractible: false,
            distraction_noise_radius: 0,
            distraction_volume: 0,
            distraction_label: None,
            extinguishable: false,
            extinguished: false,
            hit_count: 0,
            dialogue_id: None,
            interact_label: None,
            cursed_light_radius: None,
        });
        assert!(
            validate_village_invariants(&s, &reg).is_err(),
            "Street lamp covering backroom shadow approach must fail invariants"
        );
    }

    // 3. Punching a hole in the Smithy front/backroom partition wall -> rejected
    {
        let mut s = base.clone();
        let smithy_bid = s
            .grid
            .get_building_id(
                s.actors.iter().find(|a| a.id == shop_id).unwrap().footprint.x,
                s.actors.iter().find(|a| a.id == shop_id).unwrap().footprint.y,
            )
            .unwrap();
        let mut punched = false;
        for y in 1..(s.grid.height as i32 - 1) {
            for x in 1..(s.grid.width as i32 - 1) {
                if s.grid.get_building_id(x, y) == Some(smithy_bid)
                    && s.grid.get(x, y) == Some(TileKind::Wall)
                {
                    let n_floor = s.grid.get_building_id(x, y - 1) == Some(smithy_bid)
                        && s.grid.get(x, y - 1) == Some(TileKind::Floor);
                    let s_floor = s.grid.get_building_id(x, y + 1) == Some(smithy_bid)
                        && s.grid.get(x, y + 1) == Some(TileKind::Floor);
                    let w_floor = s.grid.get_building_id(x - 1, y) == Some(smithy_bid)
                        && s.grid.get(x - 1, y) == Some(TileKind::Floor);
                    let e_floor = s.grid.get_building_id(x + 1, y) == Some(smithy_bid)
                        && s.grid.get(x + 1, y) == Some(TileKind::Floor);
                    if (n_floor && s_floor) || (w_floor && e_floor) {
                        s.grid.set(x, y, TileKind::PropSolid);
                        punched = true;
                        break;
                    }
                }
            }
            if punched {
                break;
            }
        }
        assert!(punched, "Must find internal Smithy partition wall tile");
        assert!(
            validate_village_invariants(&s, &reg).is_err(),
            "Broken Smithy LOS partition must fail invariants"
        );
    }

    // 4. Moving a Watchman waypoint onto a door apron -> rejected
    {
        let mut s = base.clone();
        let door_tile = back_door_tiles[0];
        let reach = village_bfs_reachable(&s, s.player().unwrap().footprint, &BTreeSet::new());
        let apron = reach
            .iter()
            .copied()
            .find(|&(rx, ry)| {
                Footprint::new(rx, ry, 2, 2).edge_distance(Footprint::new(door_tile.0, door_tile.1, 1, 1))
                    == 1
            })
            .expect("door apron");
        let w_idx = s
            .actors
            .iter()
            .position(|a| a.role == "npc_watchman")
            .unwrap();
        s.actors[w_idx].patrol_waypoints[1] = apron;
        assert!(
            validate_village_invariants(&s, &reg).is_err(),
            "Watchman waypoint intruding on door apron must fail invariants"
        );
    }

    // 5. Watchman starting with tick-0 LOS to locked backroom door -> rejected
    {
        let mut s = base.clone();
        let reach = village_bfs_reachable(&s, s.player().unwrap().footprint, &BTreeSet::new());
        let approach = reach
            .iter()
            .copied()
            .find(|&(rx, ry)| {
                let fp = Footprint::new(rx, ry, 2, 2);
                fp.tiles()
                    .into_iter()
                    .all(|(tx, ty)| s.grid.get_building_id(tx, ty).is_none())
                    && back_door_tiles
                        .iter()
                        .any(|&(dx, dy)| fp.edge_distance(Footprint::new(dx, dy, 1, 1)) == 1)
            })
            .expect("backroom approach");
        let w_idx = s
            .actors
            .iter()
            .position(|a| a.role == "npc_watchman")
            .unwrap();
        s.actors[w_idx].footprint = Footprint::new(approach.0, approach.1, 2, 2);
        assert!(
            validate_village_invariants(&s, &reg).is_err(),
            "Watchman with tick-0 LOS onto backroom door must fail invariants"
        );
    }
}

#[test]
fn test_multi_seed_gameplay_smoke_round_trip_and_unseen_heist() {
    let reg = load_reg();
    let smoke_seeds = [1u64, 17, 42, 49];

    for seed in smoke_seeds {
        // =====================================================================
        // Part A: Walk to Quest-Giver (open door + accept quest), walk to Keep Gate,
        //         travel to Ironcrown Keep, return to Village, verify safe gate landing
        //         and full state preservation (inventory, gold, quests, doors, ground items).
        // =====================================================================
        let mut state = GameState::new_village(seed, &reg)
            .unwrap_or_else(|e| panic!("seed={seed} init failed: {e}"));
        assert_village_invariants(&state, &reg);

        let gate_portal_fp = state
            .portals
            .iter()
            .find(|p| p.target_zone == ZoneId::Dungeon)
            .expect("Keep Gate portal")
            .footprint();

        let (qg_id, qg_fp) = state
            .actors
            .iter()
            .find(|a| a.role == "npc_quest_giver")
            .map(|a| (a.id, a.footprint))
            .unwrap();
        walk_real_actions(&mut state, &reg, |st, fp| {
            fp.edge_distance(qg_fp) <= 2 && has_line_of_sight(&st.grid, fp, qg_fp)
        });
        step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: qg_id });
        assert!(
            state.active_dialogue.is_some(),
            "seed={seed} failed to open Quest-Giver dialogue"
        );
        step_action(
            &mut state,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "accept_standard".into(),
            },
        );
        step_action(&mut state, &reg, PlayerAction::CloseDialogue);
        assert_eq!(
            state.quest_status("village_ironcrown_contract"),
            QuestStatus::Active
        );

        // Snapshot village state before traveling to Ironcrown Keep
        let open_doors_before: BTreeSet<u32> = state
            .grid
            .tiles
            .iter()
            .filter_map(|t| match *t {
                TileKind::LinkedDoor {
                    door_id,
                    open: true,
                } => Some(door_id),
                _ => None,
            })
            .collect();
        assert!(
            !open_doors_before.is_empty(),
            "seed={seed} entering Reeve's Hall must leave at least one village door open"
        );
        let gold_before = state.player().unwrap().gold;
        let inv_before: BTreeSet<u64> = state
            .player()
            .unwrap()
            .inventory
            .iter_items()
            .map(|i| i.instance_id)
            .collect();
        let ground_before: BTreeSet<(i32, i32, u64)> = state
            .ground_items
            .iter()
            .map(|g| (g.x, g.y, g.item.instance_id))
            .collect();

        // Resolve the bridge toll so crossing the bridge opens the Overworld Map
        state.world_flags.insert("bridge_toll_resolved".to_string());

        // Walk with real actions to the seed's Ashwater Bridge exit portal
        walk_real_actions(&mut state, &reg, |st, fp| {
            st.overworld_active || fp.overlaps(gate_portal_fp)
        });
        assert!(
            state.overworld_active,
            "seed={seed} crossing Ashwater Bridge must open Overworld Map"
        );
        step_action(
            &mut state,
            &reg,
            PlayerAction::TravelOverworld {
                destination_id: "ironcrown_keep".to_string(),
            },
        );
        assert_eq!(
            state.zone_id,
            ZoneId::Dungeon,
            "seed={seed} travelling via Overworld must enter Ironcrown Keep"
        );

        let return_portal = state
            .portals
            .iter()
            .find(|p| p.target_zone == ZoneId::Village)
            .expect("Dungeon return portal")
            .clone();
        let return_portal_fp = return_portal.footprint();
        let expected_landing = return_portal.target_spawn;

        // Walk back through the exterior return road to Overworld Map
        walk_real_actions(&mut state, &reg, |st, fp| {
            st.overworld_active || fp.overlaps(return_portal_fp)
        });
        assert!(
            state.overworld_active,
            "seed={seed} stepping onto return road must open Overworld Map"
        );
        step_action(
            &mut state,
            &reg,
            PlayerAction::TravelOverworld {
                destination_id: "oakhaven".to_string(),
            },
        );
        assert_eq!(
            state.zone_id,
            ZoneId::Village,
            "seed={seed} travelling via Overworld must return to Village"
        );

        let landed_fp = state.player().unwrap().footprint;
        assert_eq!(
            (landed_fp.x, landed_fp.y),
            expected_landing,
            "seed={seed} must land at return portal's dynamic gate-adjacent target_spawn"
        );
        assert!(state.grid.can_place_footprint(landed_fp));
        assert!(!landed_fp.overlaps(gate_portal_fp));
        assert_eq!(
            landed_fp.edge_distance(gate_portal_fp),
            2,
            "seed={seed} return landing must sit cleanly south of the seed's actual Keep Gate"
        );

        // Full state preservation checks
        assert_eq!(state.player().unwrap().gold, gold_before);
        assert_eq!(
            state.quest_status("village_ironcrown_contract"),
            QuestStatus::Active
        );
        let inv_after: BTreeSet<u64> = state
            .player()
            .unwrap()
            .inventory
            .iter_items()
            .map(|i| i.instance_id)
            .collect();
        assert_eq!(inv_after, inv_before);
        let open_doors_after: BTreeSet<u32> = state
            .grid
            .tiles
            .iter()
            .filter_map(|t| match *t {
                TileKind::LinkedDoor {
                    door_id,
                    open: true,
                } => Some(door_id),
                _ => None,
            })
            .collect();
        assert_eq!(open_doors_after, open_doors_before);
        let ground_after: BTreeSet<(i32, i32, u64)> = state
            .ground_items
            .iter()
            .map(|g| (g.x, g.y, g.item.instance_id))
            .collect();
        assert_eq!(ground_after, ground_before);

        // =====================================================================
        // Part B: Unseen stealth backroom lockpick & theft on the same seed
        // =====================================================================
        let mut thief = GameState::new_village_with_preset(seed, Some("thief"), &reg).unwrap();
        let shop_id = thief
            .actors
            .iter()
            .find(|a| a.is_merchant)
            .unwrap()
            .id;
        let watch_id = thief
            .actors
            .iter()
            .find(|a| a.role == "npc_watchman")
            .unwrap()
            .id;
        let back_door_id = thief
            .doors
            .values()
            .find(|d| d.locked && d.owner_id == Some(shop_id))
            .unwrap()
            .door_id;
        let back_tiles = thief.grid.door_tiles(back_door_id);

        // Identify a sealed backroom item before unlocking
        let before_reach =
            village_bfs_reachable(&thief, thief.player().unwrap().footprint, &BTreeSet::new());
        let mut with_unlocked = BTreeSet::new();
        with_unlocked.insert(back_door_id);
        let after_reach =
            village_bfs_reachable(&thief, thief.player().unwrap().footprint, &with_unlocked);
        let (item_x, item_y, stolen_id) = thief
            .ground_items
            .iter()
            .find(|g| {
                if g.item.owner_id != Some(shop_id) {
                    return false;
                }
                let gfp = Footprint::new(g.x, g.y, 1, 1);
                let rb = before_reach
                    .iter()
                    .any(|&(rx, ry)| Footprint::new(rx, ry, 2, 2).edge_distance(gfp) <= 1);
                let ra = after_reach
                    .iter()
                    .any(|&(rx, ry)| Footprint::new(rx, ry, 2, 2).edge_distance(gfp) <= 1);
                !rb && ra
            })
            .map(|g| (g.x, g.y, g.item.instance_id))
            .expect("sealed backroom owned item");
        assert!(merchant_catalog_items(&thief, shop_id)
            .iter()
            .any(|(it, is_phys)| *is_phys && it.instance_id == stolen_id));

        // Walk with real actions (stealthed) to a shadowed exterior approach outside backroom door
        step_action(&mut thief, &reg, PlayerAction::ToggleStealth);
        assert!(thief.player().unwrap().stealth_active);
        walk_real_actions(&mut thief, &reg, |st, fp| {
            fp.tiles()
                .into_iter()
                .all(|(tx, ty)| st.grid.get_building_id(tx, ty).is_none())
                && st.is_footprint_in_shadow(fp)
                && back_tiles
                    .iter()
                    .any(|&(dx, dy)| fp.edge_distance(Footprint::new(dx, dy, 1, 1)) == 1)
        });

        // Wait if Watchman happens to have rotated into LOS while we walked over
        for _ in 0..120 {
            let p_fp = thief.player().unwrap().footprint;
            let w_fp = thief
                .actors
                .iter()
                .find(|a| a.id == watch_id)
                .unwrap()
                .footprint;
            let s_fp = thief
                .actors
                .iter()
                .find(|a| a.id == shop_id)
                .unwrap()
                .footprint;
            if !has_line_of_sight(&thief.grid, w_fp, p_fp)
                && !has_line_of_sight(&thief.grid, s_fp, p_fp)
            {
                break;
            }
            step_action(&mut thief, &reg, PlayerAction::Wait);
        }

        let p_fp = thief.player().unwrap().footprint;
        let w_fp = thief
            .actors
            .iter()
            .find(|a| a.id == watch_id)
            .unwrap()
            .footprint;
        let s_fp = thief
            .actors
            .iter()
            .find(|a| a.id == shop_id)
            .unwrap()
            .footprint;
        assert!(thief.is_footprint_in_shadow(p_fp));
        assert!(
            !has_line_of_sight(&thief.grid, w_fp, p_fp),
            "seed={seed} Watchman must not have LOS when picking backroom lock"
        );
        assert!(
            !has_line_of_sight(&thief.grid, s_fp, p_fp),
            "seed={seed} Shopkeeper must not have LOS when picking backroom lock"
        );

        let pick_evs = step_action(
            &mut thief,
            &reg,
            PlayerAction::PickLock {
                door_id: Some(back_door_id),
            },
        );
        assert!(
            pick_evs
                .iter()
                .any(|e| matches!(e, GameEvent::DoorLockPicked { door_id, .. } if *door_id == back_door_id)),
            "seed={seed} expected DoorLockPicked; got {pick_evs:?}"
        );
        assert!(
            !pick_evs
                .iter()
                .any(|e| matches!(e, GameEvent::TheftCaught { .. })),
            "seed={seed} unseen backroom lockpick must not trigger TheftCaught"
        );

        // Walk inside backroom and steal the sealed item completely unseen
        let item_fp = Footprint::new(item_x, item_y, 1, 1);
        walk_real_actions(&mut thief, &reg, |_st, fp| fp.edge_distance(item_fp) <= 1);
        let steal_evs = step_action(
            &mut thief,
            &reg,
            PlayerAction::PickupItem {
                instance_id: stolen_id,
            },
        );
        assert!(
            !steal_evs
                .iter()
                .any(|e| matches!(e, GameEvent::TheftCaught { .. })),
            "seed={seed} unseen backroom theft must not trigger TheftCaught"
        );
        assert!(
            thief
                .player()
                .unwrap()
                .inventory
                .get_item(stolen_id)
                .is_some(),
            "seed={seed} stolen item must be in thief inventory"
        );
        assert!(
            !merchant_catalog_items(&thief, shop_id)
                .iter()
                .any(|(it, _)| it.instance_id == stolen_id),
            "seed={seed} stolen backroom item must disappear from merchant catalog"
        );
        assert_eq!(
            thief
                .actors
                .iter()
                .find(|a| a.id == shop_id)
                .unwrap()
                .disposition,
            Disposition::Friendly
        );
        assert_eq!(
            thief
                .actors
                .iter()
                .find(|a| a.id == watch_id)
                .unwrap()
                .disposition,
            Disposition::Friendly
        );
    }
}
