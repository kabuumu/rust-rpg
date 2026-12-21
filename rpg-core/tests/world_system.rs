use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;

use rpg_core::grid::{Footprint, TileKind, ZoneId};
use rpg_core::{
    state_hash, step_action, CardinalDir, ContentRegistry, GameState, GlobalTileCoord, MacroCoord,
    PlayerAction, QuestObjective, QuestStatus, SiteKind,
};

fn data_dir() -> PathBuf {
    let local = PathBuf::from("data");
    if local.is_dir() {
        return local;
    }
    PathBuf::from("../data")
}

#[test]
fn test_world_determinism_and_multi_seed_variety() {
    let reg = ContentRegistry::load_from_dir(&data_dir()).unwrap();

    let s1 = GameState::new_world(42, &reg).unwrap();
    let s2 = GameState::new_world(42, &reg).unwrap();
    assert_eq!(state_hash(&s1), state_hash(&s2));
    assert_eq!(s1.zone_id, ZoneId::World);
    assert_eq!(s1.dynamic_quests, s2.dynamic_quests);

    let w42 = s1.world.as_ref().unwrap();
    let s_alt = GameState::new_world(1337, &reg).unwrap();
    let w1337 = s_alt.world.as_ref().unwrap();

    assert_ne!(state_hash(&s1), state_hash(&s_alt));

    let v42: Vec<_> = w42
        .sites
        .iter()
        .filter(|s| s.kind == SiteKind::Village)
        .map(|s| s.name.as_str())
        .collect();
    let v1337: Vec<_> = w1337
        .sites
        .iter()
        .filter(|s| s.kind == SiteKind::Village)
        .map(|s| s.name.as_str())
        .collect();
    assert!(v42.len() >= 3);
    assert!(v1337.len() >= 3);
    assert_ne!(v42, v1337, "Different seeds must generate different village names");

    let d42: Vec<_> = w42
        .sites
        .iter()
        .filter(|s| s.kind == SiteKind::Dungeon)
        .map(|s| s.name.as_str())
        .collect();
    let d1337: Vec<_> = w1337
        .sites
        .iter()
        .filter(|s| s.kind == SiteKind::Dungeon)
        .map(|s| s.name.as_str())
        .collect();
    assert!(d42.len() >= 3);
    assert!(d1337.len() >= 3);
    assert_ne!(d42, d1337, "Different seeds must generate different dungeon names");

    let q42: Vec<_> = s1.dynamic_quests.values().map(|q| q.title.as_str()).collect();
    let q1337: Vec<_> = s_alt.dynamic_quests.values().map(|q| q.title.as_str()).collect();
    assert!(q42.len() >= 4);
    assert!(q1337.len() >= 4);
    assert_ne!(q42, q1337, "Different seeds must generate different procedural quest titles");
}

#[test]
fn test_macro_micro_alignment_and_portal_reciprocity_two_seeds() {
    let reg = ContentRegistry::load_from_dir(&data_dir()).unwrap();

    for seed in [42u64, 1337u64] {
        let mut state = GameState::new_world(seed, &reg).unwrap();
        let world = state.world.as_ref().unwrap().clone();

        // Global <-> macro/local bijection
        for (mx, my) in [(0, 0), (3, 4), (world.width - 1, world.height - 1)] {
            for (lx, ly) in [(0, 0), (22, 25), (47, 47)] {
                let mc = MacroCoord::new(mx, my);
                let g = mc.to_global(lx, ly, world.chunk_size);
                let (mc2, lx2, ly2) = GlobalTileCoord::from_global(g.x, g.y, world.chunk_size);
                assert_eq!((mc, lx, ly), (mc2, lx2, ly2));
            }
        }

        // Reciprocal road masks across every adjacent macro cell pair
        for y in 0..world.height {
            for x in 0..world.width {
                let c = world.cell(MacroCoord::new(x, y)).unwrap();
                for dir in CardinalDir::ALL {
                    let nb_coord = c.coord.step(dir);
                    if let Some(nb) = world.cell(nb_coord) {
                        assert_eq!(
                            c.has_road(dir),
                            nb.has_road(dir.opposite()),
                            "Seed {seed}: asymmetric road between {:?} ({:?}) and {:?}",
                            c.coord,
                            dir,
                            nb_coord
                        );
                    }
                }
            }
        }

        // Single connected road network linking all sites
        let start = world.current_cell;
        let mut seen = BTreeSet::new();
        let mut q = VecDeque::new();
        seen.insert(start);
        q.push_back(start);
        while let Some(cur) = q.pop_front() {
            let cell = world.cell(cur).unwrap();
            for dir in CardinalDir::ALL {
                if cell.has_road(dir) {
                    let next = cur.step(dir);
                    if world.in_bounds(next) && seen.insert(next) {
                        q.push_back(next);
                    }
                }
            }
        }
        for site in &world.sites {
            assert!(
                seen.contains(&site.coord),
                "Seed {seed}: site '{}' at {:?} is disconnected from road graph",
                site.name,
                site.coord
            );
        }

        // Walk out via a road portal and walk straight back in
        assert!(!state.portals.is_empty(), "Starting village must have road portal(s)");
        let first_portal = state.portals[0].clone();
        let (target_x, target_y) = first_portal.target_macro.expect("World portal must have target_macro");
        state
            .transition_to_macro_cell(MacroCoord::new(target_x, target_y), Some(first_portal.target_spawn), &reg)
            .unwrap();
        assert_eq!(state.world.as_ref().unwrap().current_cell, MacroCoord::new(target_x, target_y));

        // Neighbor cell must contain a reciprocal portal back to start
        let back = state
            .portals
            .iter()
            .find(|p| p.target_macro == Some((start.x, start.y)))
            .cloned()
            .expect("Adjacent macro cell must have a reciprocal portal back to starting village");
        state
            .transition_to_macro_cell(start, Some(back.target_spawn), &reg)
            .unwrap();
        assert_eq!(state.world.as_ref().unwrap().current_cell, start);
    }
}

fn can_reach_2x2(state: &GameState, start: (i32, i32), target: (i32, i32)) -> bool {
    let mut open_grid = state.grid.clone();
    for t in &mut open_grid.tiles {
        if let TileKind::LinkedDoor { door_id, open: false } = *t {
            *t = TileKind::LinkedDoor { door_id, open: true };
        }
    }
    let mut visited = BTreeSet::new();
    let mut q = VecDeque::new();
    visited.insert(start);
    q.push_back(start);
    while let Some((x, y)) = q.pop_front() {
        if Footprint::new(x, y, 2, 2).edge_distance(Footprint::new(target.0, target.1, 1, 1)) <= 1 {
            return true;
        }
        for (dx, dy) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
            let nx = x + dx;
            let ny = y + dy;
            if visited.contains(&(nx, ny)) {
                continue;
            }
            if open_grid.can_place_footprint(Footprint::new(nx, ny, 2, 2)) {
                visited.insert((nx, ny));
                q.push_back((nx, ny));
            }
        }
    }
    false
}

#[test]
fn test_all_sites_and_chunks_spatial_and_reachability_invariants() {
    let reg = ContentRegistry::load_from_dir(&data_dir()).unwrap();

    for seed in [42u64, 1337u64] {
        let mut state = GameState::new_world(seed, &reg).unwrap();
        let sites = state.world.as_ref().unwrap().sites.clone();

        for site in sites {
            state
                .transition_to_macro_cell(site.coord, None, &reg)
                .unwrap();

            // Every actor fits its footprint with zero overlap
            for (i, a) in state.actors.iter().enumerate() {
                assert!(
                    state.grid.can_place_footprint(a.footprint),
                    "Seed {seed} site '{}': actor '{}' spawned on blocked terrain {:?}",
                    site.name,
                    a.name,
                    a.footprint
                );
                for (j, b) in state.actors.iter().enumerate() {
                    if i != j {
                        assert!(
                            !a.footprint.overlaps(b.footprint),
                            "Seed {seed} site '{}': actors '{}' and '{}' overlap",
                            site.name,
                            a.name,
                            b.name
                        );
                    }
                }
            }

            // Every ground item sits on passable floor
            for g in &state.ground_items {
                assert!(
                    state.grid.can_place_footprint(Footprint::new(g.x, g.y, 1, 1)),
                    "Seed {seed} site '{}': item '{}' at ({},{}) blocked",
                    site.name,
                    g.item.display_name(&reg),
                    g.x,
                    g.y
                );
            }

            // In dungeons, player spawn must reach the procedural quest relic
            if site.kind == SiteKind::Dungeon {
                let p = state.player().unwrap().footprint;
                let tag = site.relic_quest_tag.as_deref().unwrap();
                let relic = state
                    .ground_items
                    .iter()
                    .find(|g| g.item.quest_tag.as_deref() == Some(tag))
                    .expect("Dungeon must contain its procedural quest relic");
                assert!(
                    can_reach_2x2(&state, (p.x, p.y), (relic.x, relic.y)),
                    "Seed {seed} dungeon '{}': relic at ({},{}) unreachable from ({},{})",
                    site.name,
                    relic.x,
                    relic.y,
                    p.x,
                    p.y
                );
            }
        }
    }
}

#[test]
fn test_procedural_quests_travel_and_completion_two_seeds() {
    let reg = ContentRegistry::load_from_dir(&data_dir()).unwrap();

    for seed in [42u64, 1337u64] {
        let mut state = GameState::new_world(seed, &reg).unwrap();
        let start_site = state
            .world
            .as_ref()
            .unwrap()
            .site(0)
            .unwrap()
            .clone();

        // Find the starting village FetchRelic quest
        let relic_q = state
            .dynamic_quests
            .values()
            .find(|q| {
                q.source_site_id == Some(0)
                    && matches!(q.objective, Some(QuestObjective::FetchTaggedItem { .. }))
            })
            .cloned()
            .expect("Starting village must have a FetchRelic procedural quest");
        let target_dungeon = state
            .world
            .as_ref()
            .unwrap()
            .site(relic_q.target_site_id.unwrap())
            .unwrap()
            .clone();

        assert!(
            relic_q.title.contains(&target_dungeon.name),
            "Quest title '{}' must mention generated dungeon '{}'",
            relic_q.title,
            target_dungeon.name
        );
        assert!(
            relic_q.summary_active.contains(&start_site.name),
            "Quest summary '{}' must mention starting village '{}'",
            relic_q.summary_active,
            start_site.name
        );

        // Talk to starting village Elder and accept quest
        let elder_id = state
            .actors
            .iter()
            .find(|a| a.role == "npc_elder")
            .unwrap()
            .id;
        let elder_fp = state
            .actors
            .iter()
            .find(|a| a.id == elder_id)
            .unwrap()
            .footprint;
        state.actors[0].footprint = Footprint::new(elder_fp.x, elder_fp.y + 2, 2, 2);
        step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: elder_id });
        let dlg = state.active_dialogue.clone().unwrap();
        assert_eq!(dlg.node_id, "intro");
        step_action(
            &mut state,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "accept_quest".to_string(),
            },
        );
        assert_eq!(state.quest_status(&relic_q.id), QuestStatus::Active);
        step_action(&mut state, &reg, PlayerAction::CloseDialogue);

        // Travel to the named dungeon
        step_action(
            &mut state,
            &reg,
            PlayerAction::TravelToMacroCell {
                x: target_dungeon.coord.x,
                y: target_dungeon.coord.y,
            },
        );
        assert_eq!(state.world.as_ref().unwrap().current_cell, target_dungeon.coord);

        // Locate & pick up the procedural relic
        let relic_tag = match &relic_q.objective {
            Some(QuestObjective::FetchTaggedItem { quest_tag }) => quest_tag.clone(),
            _ => unreachable!(),
        };
        let (rx, ry, rid) = state
            .ground_items
            .iter()
            .find(|g| g.item.quest_tag.as_deref() == Some(relic_tag.as_str()))
            .map(|g| (g.x, g.y, g.item.instance_id))
            .expect("Dungeon must contain tagged relic");
        assert!(state.grid.can_place_footprint(Footprint::new(rx, ry, 1, 1)));
        // Place player adjacent to relic for direct pickup verification
        let p_id = state.player().unwrap().id;
        let actors_now = state.actors.clone();
        // Clear hostiles so fast-travel back home is permitted after relic recovery
        for a in &mut state.actors {
            if a.id != p_id && !a.is_friendly_npc() {
                a.hp = 0;
            }
        }
        let (px, py) = rpg_core::world_gen::find_nearest_free_2x2(&state.grid, &actors_now, (rx, ry));
        state.actors[0].footprint = Footprint::new(px, py, 2, 2);
        // Ensure edge distance <= 1 for pickup
        if Footprint::new(px, py, 2, 2).edge_distance(Footprint::new(rx, ry, 1, 1)) > 1 {
            if let Some(g) = state.ground_items.iter_mut().find(|g| g.item.instance_id == rid) {
                g.x = px;
                g.y = py;
            }
        }
        step_action(&mut state, &reg, PlayerAction::PickupItem { instance_id: rid });
        assert!(state.player_has_quest_tag(&relic_tag));
        assert!(state.is_quest_ready_to_turn_in(&relic_q.id, &reg));

        // Return home to starting village and turn in quest
        step_action(
            &mut state,
            &reg,
            PlayerAction::TravelToMacroCell {
                x: start_site.coord.x,
                y: start_site.coord.y,
            },
        );
        let elder_id = state
            .actors
            .iter()
            .find(|a| a.role == "npc_elder")
            .unwrap()
            .id;
        let elder_fp = state
            .actors
            .iter()
            .find(|a| a.id == elder_id)
            .unwrap()
            .footprint;
        state.actors[0].footprint = Footprint::new(elder_fp.x, elder_fp.y + 2, 2, 2);
        step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: elder_id });
        assert_eq!(state.active_dialogue.as_ref().unwrap().node_id, "turn_in");
        step_action(
            &mut state,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "complete_elder_q".to_string(),
            },
        );
        assert_eq!(state.quest_status(&relic_q.id), QuestStatus::Completed);
        assert!(!state.player_has_quest_tag(&relic_tag));
        assert!(state.player_has_item_def(&relic_q.reward_item_id));
        step_action(&mut state, &reg, PlayerAction::CloseDialogue);

        // Also test Village-to-Village dispatch quest!
        let disp_q = state
            .dynamic_quests
            .values()
            .find(|q| matches!(q.objective, Some(QuestObjective::TalkToSiteNpc { .. })))
            .cloned()
            .expect("World must have a village-to-village dispatch quest");
        let target_v = state
            .world
            .as_ref()
            .unwrap()
            .site(disp_q.target_site_id.unwrap())
            .unwrap()
            .clone();
        let warden_id = state
            .actors
            .iter()
            .find(|a| a.role == "npc_warden")
            .unwrap()
            .id;
        let warden_fp = state
            .actors
            .iter()
            .find(|a| a.id == warden_id)
            .unwrap()
            .footprint;
        state.actors[0].footprint = Footprint::new(warden_fp.x + 2, warden_fp.y, 2, 2);
        step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: warden_id });
        step_action(
            &mut state,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "accept_dispatch".to_string(),
            },
        );
        assert_eq!(state.quest_status(&disp_q.id), QuestStatus::Active);
        step_action(&mut state, &reg, PlayerAction::CloseDialogue);

        // Travel to target village and hand dispatch to its Elder
        step_action(
            &mut state,
            &reg,
            PlayerAction::TravelToMacroCell {
                x: target_v.coord.x,
                y: target_v.coord.y,
            },
        );
        let target_elder_id = state
            .actors
            .iter()
            .find(|a| a.role == "npc_elder")
            .unwrap()
            .id;
        let te_fp = state
            .actors
            .iter()
            .find(|a| a.id == target_elder_id)
            .unwrap()
            .footprint;
        state.actors[0].footprint = Footprint::new(te_fp.x, te_fp.y + 2, 2, 2);
        step_action(
            &mut state,
            &reg,
            PlayerAction::TalkTo {
                target_id: target_elder_id,
            },
        );
        step_action(
            &mut state,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: format!("complete_{}", disp_q.id),
            },
        );
        assert_eq!(state.quest_status(&disp_q.id), QuestStatus::Completed);
    }
}
