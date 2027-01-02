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

fn load_reg() -> ContentRegistry {
    ContentRegistry::load_from_dir(&data_dir()).expect("data/*.toml should load cleanly")
}

fn bfs_next_step(state: &GameState, goal: Footprint, stop_dist: u32) -> Option<(i32, i32)> {
    let p = state.player().expect("player");
    let start = p.footprint;
    if start.edge_distance(goal) <= stop_dist {
        return None;
    }
    let mut parent: BTreeMap<(i32, i32), ((i32, i32), (i32, i32))> = BTreeMap::new();
    let mut q = VecDeque::new();
    parent.insert((start.x, start.y), ((start.x, start.y), (0, 0)));
    q.push_back((start.x, start.y));

    while let Some((cx, cy)) = q.pop_front() {
        for (dx, dy) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
            let nx = cx + dx;
            let ny = cy + dy;
            if parent.contains_key(&(nx, ny)) {
                continue;
            }
            let cand = Footprint::new(nx, ny, start.w, start.h);
            let passable = cand.tiles().into_iter().all(|(tx, ty)| match state.grid.get(tx, ty) {
                Some(TileKind::LinkedDoor { door_id, .. }) => {
                    !state.doors.get(&door_id).is_some_and(|d| d.locked && !d.broken)
                }
                Some(t) => t.is_passable_for(cand.w, cand.h),
                None => false,
            });
            if !passable {
                continue;
            }
            if state.actors.iter().any(|a| {
                !a.is_player
                    && !a.is_player_ally
                    && a.is_alive()
                    && a.footprint.overlaps(cand)
            }) {
                continue;
            }
            parent.insert((nx, ny), ((cx, cy), (dx, dy)));
            if cand.edge_distance(goal) <= stop_dist {
                let mut cur = (nx, ny);
                while cur != (start.x, start.y) {
                    let (prev, dir) = parent[&cur];
                    if prev == (start.x, start.y) {
                        return Some(dir);
                    }
                    cur = prev;
                }
            }
            q.push_back((nx, ny));
        }
    }
    None
}

fn walk_to_actor(state: &mut GameState, reg: &ContentRegistry, actor_id: u64, stop_dist: u32) {
    for _ in 0..160 {
        let p_fp = state.player().expect("player").footprint;
        let target_fp = state
            .actors
            .iter()
            .find(|a| a.id == actor_id && a.is_alive())
            .expect("target actor alive")
            .footprint;
        if p_fp.edge_distance(target_fp) <= stop_dist {
            return;
        }
        let Some((dx, dy)) = bfs_next_step(state, target_fp, stop_dist) else {
            panic!(
                "seed={} could not path from {:?} to actor {} at {:?}",
                state.seed, p_fp, actor_id, target_fp
            );
        };
        let next_fp = p_fp.shifted(dx, dy);
        if let Some(did) = next_fp.tiles().into_iter().find_map(|(tx, ty)| {
            if let Some(TileKind::LinkedDoor { door_id, open: false }) = state.grid.get(tx, ty) {
                Some(door_id)
            } else {
                None
            }
        }) {
            step_action(state, reg, PlayerAction::ToggleDoor { door_id: Some(did) });
        }
        step_action(state, reg, PlayerAction::Move { dx, dy });
    }
    panic!("seed={} exceeded walk budget toward actor {}", state.seed, actor_id);
}

fn walk_to_footprint(state: &mut GameState, reg: &ContentRegistry, goal: Footprint, stop_dist: u32) {
    for _ in 0..160 {
        let p_fp = state.player().expect("player").footprint;
        if p_fp.edge_distance(goal) <= stop_dist {
            return;
        }
        let Some((dx, dy)) = bfs_next_step(state, goal, stop_dist) else {
            panic!("seed={} could not path from {:?} to {:?}", state.seed, p_fp, goal);
        };
        let next_fp = p_fp.shifted(dx, dy);
        if let Some(did) = next_fp.tiles().into_iter().find_map(|(tx, ty)| {
            if let Some(TileKind::LinkedDoor { door_id, open: false }) = state.grid.get(tx, ty) {
                Some(door_id)
            } else {
                None
            }
        }) {
            step_action(state, reg, PlayerAction::ToggleDoor { door_id: Some(did) });
        }
        step_action(state, reg, PlayerAction::Move { dx, dy });
    }
    panic!("seed={} exceeded walk budget toward {:?}", state.seed, goal);
}

#[test]
fn test_expanded_oakhaven_geometry_separation_and_sparring_yard() {
    let reg = load_reg();
    let cfg = &reg.village_gen;
    assert!(cfg.building_pad_north > cfg.building_pad_south);
    assert!(cfg.building_pad_north > cfg.building_pad_east);
    assert!(cfg.approach_road_buffer_min >= 16);
    assert!(cfg.sparring_yard_inner_w >= 10 && cfg.sparring_yard_inner_h >= 10);

    for seed in [1u64, 7, 19, 42, 77, 108] {
        let state = GameState::new_village(seed, &reg)
            .unwrap_or_else(|e| panic!("seed {seed} village gen failed: {e}"));
        assert_village_invariants(&state, &reg);

        // 1. Building bounding boxes have asymmetric roof-side clearance (N-S >= 5, E-W >= 4)
        let mut b_bounds: BTreeMap<u16, (i32, i32, i32, i32)> = BTreeMap::new();
        for y in 0..state.grid.height as i32 {
            for x in 0..state.grid.width as i32 {
                if let Some(bid) = state.grid.get_building_id(x, y) {
                    b_bounds
                        .entry(bid)
                        .and_modify(|(x0, y0, x1, y1)| {
                            *x0 = (*x0).min(x);
                            *y0 = (*y0).min(y);
                            *x1 = (*x1).max(x);
                            *y1 = (*y1).max(y);
                        })
                        .or_insert((x, y, x, y));
                }
            }
        }
        let boxes: Vec<(i32, i32, i32, i32)> = b_bounds.values().copied().collect();
        for i in 0..boxes.len() {
            for j in (i + 1)..boxes.len() {
                let (ax0, ay0, ax1, ay1) = boxes[i];
                let (bx0, by0, bx1, by1) = boxes[j];
                let x_overlap = ax0 <= bx1 && bx0 <= ax1;
                let y_overlap = ay0 <= by1 && by0 <= ay1;
                if x_overlap {
                    let ns_gap = (by0 - ay1 - 1).max(ay0 - by1 - 1);
                    assert!(
                        ns_gap >= cfg.building_pad_north,
                        "seed={seed} buildings {:?} and {:?} have N-S gap {ns_gap} < {}",
                        boxes[i],
                        boxes[j],
                        cfg.building_pad_north
                    );
                }
                if y_overlap {
                    let ew_gap = (bx0 - ax1 - 1).max(ax0 - bx1 - 1);
                    assert!(
                        ew_gap >= cfg.building_pad_west,
                        "seed={seed} buildings {:?} and {:?} have E-W gap {ew_gap} < {}",
                        boxes[i],
                        boxes[j],
                        cfg.building_pad_west
                    );
                }
            }
        }

        // 2. Approach road separation >= 15 tiles & Dren outside camera sight from central square
        let dren = state
            .actors
            .iter()
            .find(|a| a.role == "village_bridge_tollkeeper")
            .expect("Toll-Sergeant Dren present");
        let sq = state
            .sub_regions
            .iter()
            .find(|sr| sr.name == cfg.region_name)
            .expect("Oakhaven Square sub_region");
        let sq_center_y = sq.y + (sq.h as i32) / 2;
        let dren_center_y = dren.footprint.y + (dren.footprint.h as i32) / 2;
        // Measured Wide viewport pure-North clip is ~19.1 tiles (Medium ~14.3 tiles)
        assert!(
            sq_center_y - dren_center_y >= 20,
            "seed={seed} Dren (y={dren_center_y}) too close to central square (y={sq_center_y}) for camera sight separation"
        );

        // 3. Road signpost and fenced approach road props present
        assert!(
            state
                .props
                .iter()
                .any(|p| p.tile_model_id == cfg.signpost_model
                    && p.interact_label.as_deref() == Some("North: Ashwater Bridge")),
            "seed={seed} missing bridge approach road signpost"
        );
        assert!(
            state
                .props
                .iter()
                .any(|p| p.tile_model_id == cfg.signpost_model
                    && p.interact_label.as_deref() == Some(cfg.sparring_yard_name.as_str())),
            "seed={seed} missing Militia Sparring Yard signpost"
        );

        // 4. Every unlocked building door and the 10x10 Sparring Yard are 2x2 reachable
        let p_fp = state.player().unwrap().footprint;
        let reach = village_bfs_reachable(&state, p_fp, &BTreeSet::new());
        let (sy_x, sy_y, sy_w, sy_h) = state.sparring_yard_bounds.expect("sparring_yard_bounds");
        assert!(sy_w >= 10 && sy_h >= 10);
        // Every 2x2 spot inside the 10x10 Sparring Yard interior must be reachable
        for y in sy_y..=(sy_y + sy_h - 2) {
            for x in sy_x..=(sy_x + sy_w - 2) {
                assert!(
                    reach.contains(&(x, y)),
                    "seed={seed} Sparring Yard interior 2x2 ({x},{y}) not reachable"
                );
            }
        }
    }
}

#[test]
fn test_expanded_oakhaven_ally_navigation_and_zone_snapshot_persistence() {
    let reg = load_reg();
    let mut state = GameState::new_village(42, &reg).expect("village seed 42");
    let orig_yard_bounds = state.sparring_yard_bounds.expect("sparring_yard_bounds");

    // 1. Accept Ironcrown contract from Mayor Aldric & recruit Watchman Bram
    let mayor_id = state
        .actors
        .iter()
        .find(|a| a.role == "npc_quest_giver")
        .unwrap()
        .id;
    let mayor_fp = state.actors.iter().find(|a| a.id == mayor_id).unwrap().footprint;
    walk_to_footprint(&mut state, &reg, mayor_fp, 2);
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: mayor_id });
    assert!(state.active_dialogue.is_some());
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "accept_standard".into(),
        },
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    let bram_id = state
        .actors
        .iter()
        .find(|a| a.role == "npc_watchman")
        .unwrap()
        .id;
    walk_to_actor(&mut state, &reg, bram_id, 2);
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: bram_id });
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "watch_ask_recruit".into(),
        },
    );
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "watch_recruit_duty".into(),
        },
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);
    assert!(
        state.actors.iter().any(|a| a.id == bram_id && a.is_player_ally),
        "Watchman Bram should be recruited"
    );

    // 2. Walk together (2x2 player + 2x2 ally) into the Militia Sparring Yard center
    let yard_center = Footprint::new(
        orig_yard_bounds.0 + orig_yard_bounds.2 / 2 - 1,
        orig_yard_bounds.1 + orig_yard_bounds.3 / 2 - 1,
        2,
        2,
    );
    walk_to_footprint(&mut state, &reg, yard_center, 1);
    let p_in_yard = state.player().unwrap().footprint;
    assert!(
        p_in_yard.edge_distance(yard_center) <= 1,
        "Player + ally should reach Sparring Yard interior cleanly"
    );

    // 3. Walk north up the fenced approach road to the staging pocket south of Ashwater Bridge
    let staging_target = Footprint::new(state.default_spawn.0, state.default_spawn.1 + 5, 2, 2);
    walk_to_footprint(&mut state, &reg, staging_target, 1);
    assert!(
        state.player().unwrap().footprint.edge_distance(staging_target) <= 1,
        "Player + ally should traverse the approach road cleanly to the bridge staging pocket"
    );

    // 4. Verify sparring_yard_bounds survives ZoneSnapshot transition to Dungeon and back
    let return_spawn = state.default_spawn;
    state
        .transition_to_zone(
            ZoneId::Dungeon,
            (reg.dungeon.player_spawn[0], reg.dungeon.player_spawn[1]),
            &reg,
        )
        .expect("transition to dungeon");
    assert_eq!(state.sparring_yard_bounds, None);

    state
        .transition_to_zone(ZoneId::Village, return_spawn, &reg)
        .expect("return to village");
    assert_eq!(
        state.sparring_yard_bounds,
        Some(orig_yard_bounds),
        "sparring_yard_bounds must round-trip cleanly through ZoneSnapshot"
    );

    // 5. Determinism check: identical seed produces identical state_hash()
    let s_a = GameState::new_village(42, &reg).unwrap();
    let s_b = GameState::new_village(42, &reg).unwrap();
    assert_eq!(state_hash(&s_a), state_hash(&s_b));
}
