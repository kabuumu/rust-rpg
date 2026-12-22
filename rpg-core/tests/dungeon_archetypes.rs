use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;

use rpg_core::fov::has_line_of_sight;
use rpg_core::grid::{Footprint, TileGrid, TileKind, ZoneId};
use rpg_core::{
    actor_hearing_radius, compute_enemy_hearing_range, compute_noise_tiles, emit_noise,
    emit_noise_with_volume, move_noise_profile, move_noise_radius, noise_turn_threshold,
    state_hash, step_action, AlertState, ContentRegistry, Disposition, GameEvent, GameState,
    PlayerAction, SkillKind, VictorySummary,
};

fn data_dir() -> PathBuf {
    let local = PathBuf::from("data");
    if local.is_dir() {
        return local;
    }
    PathBuf::from("../data")
}

fn load_reg() -> ContentRegistry {
    ContentRegistry::load_from_dir(&data_dir()).expect("load data/*.toml including dungeon.toml")
}

fn open_doors_grid(grid: &TileGrid, only_doors: Option<&[u32]>) -> TileGrid {
    let mut g = grid.clone();
    for tile in &mut g.tiles {
        if let TileKind::LinkedDoor { door_id, open } = *tile {
            if !open && only_doors.is_none_or(|allowed| allowed.contains(&door_id)) {
                *tile = TileKind::LinkedDoor {
                    door_id,
                    open: true,
                };
            }
        }
    }
    g
}

fn is_2x2_reachable(grid: &TileGrid, start: Footprint, goal: Footprint, _max_steps: usize) -> bool {
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    visited.insert((start.x, start.y));
    queue.push_back((start.x, start.y));
    let dirs = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    while let Some((x, y)) = queue.pop_front() {
        let fp = Footprint::new(x, y, start.w, start.h);
        if fp.edge_distance(goal) <= 1 {
            return true;
        }
        for (dx, dy) in dirs {
            let nx = x + dx;
            let ny = y + dy;
            if visited.contains(&(nx, ny)) {
                continue;
            }
            let nfp = Footprint::new(nx, ny, start.w, start.h);
            if grid.can_place_footprint(nfp) {
                visited.insert((nx, ny));
                queue.push_back((nx, ny));
            }
        }
    }
    false
}

#[test]
fn test_dungeon_toml_loads_and_archetypes_distinct() {
    let reg = load_reg();
    assert!(reg.dungeon.rooms.len() >= 5);
    assert!(reg.dungeon.rooms.iter().any(|r| r.is_safe_room));

    let archetypes = reg.playable_archetypes();
    assert_eq!(archetypes.len(), 3, "expected 3 playable archetypes");

    let mh = archetypes
        .iter()
        .find(|a| a.role == "player_murder_hobo")
        .expect("murder-hobo archetype");
    assert!(mh.stealth_skill <= 10);
    assert!(mh.persuasion_skill <= 10);
    assert!(mh.might_skill >= 80);
    assert!(mh.combat_skill >= 75);

    let th = archetypes
        .iter()
        .find(|a| a.role == "player_sneak_thief")
        .expect("sneak-thief archetype");
    assert!(th.stealth_skill >= 85);
    assert!(th.persuasion_skill <= 30);

    let pa = archetypes
        .iter()
        .find(|a| a.role == "player_pacifist")
        .expect("pacifist archetype");
    assert!(pa.persuasion_skill >= 85);
    assert!(pa.combat_skill <= 25);
    assert!(pa.main_hand.is_none(), "pacifist should start unarmed");

    // Verify accessory bonuses apply via Actor::skill_value
    let th_state = GameState::new_dungeon(42, Some("player_sneak_thief"), &reg).unwrap();
    let th_p = th_state.player().unwrap();
    assert!(th_p.skill_value(SkillKind::Stealth, &reg) >= 100);

    let pa_state = GameState::new_dungeon(42, Some("player_pacifist"), &reg).unwrap();
    let pa_p = pa_state.player().unwrap();
    assert!(pa_p.skill_value(SkillKind::Persuasion, &reg) >= 100);

    // Ensure legacy lookup roles remain untouched
    assert_eq!(reg.first_creature_by_role("boss").unwrap().id, "hill_ogre");
    assert_eq!(
        reg.first_creature_by_role("player").unwrap().id,
        "frontier_mercenary"
    );
}

#[test]
fn test_dungeon_spatial_safe_room_and_multi_path_invariants() {
    let reg = load_reg();
    let state = GameState::new_dungeon(42, Some("player_murder_hobo"), &reg).unwrap();
    assert_eq!(state.zone_id, ZoneId::Dungeon);
    assert_eq!(state.sub_regions.len(), 8);
    assert_eq!(state.region.region_name, "Safe Antechamber");
    assert!(!state.doors.is_empty());

    let safe_room = reg
        .dungeon
        .rooms
        .iter()
        .find(|r| r.is_safe_room)
        .expect("safe room");
    let player = state.player().unwrap();
    assert!(safe_room.contains(player.footprint.x, player.footprint.y));

    // Zero hostile actors inside the safe room, and zero enemy LOS at spawn
    for a in &state.actors {
        if a.is_player {
            continue;
        }
        assert!(
            state.grid.can_place_footprint(a.footprint),
            "actor '{}' at {:?} spawned on blocked terrain",
            a.name,
            a.footprint
        );
        assert_eq!(a.alert_state, AlertState::Unaware);
        if a.is_hostile_to(player) {
            assert!(
                !safe_room.contains(a.footprint.x, a.footprint.y),
                "hostile '{}' spawned in safe room",
                a.name
            );
            assert!(
                !has_line_of_sight(&state.grid, a.footprint, player.footprint),
                "hostile '{}' has LOS into safe room at spawn",
                a.name
            );
        }
        for &(wx, wy) in &a.patrol_waypoints {
            let wfp = Footprint::new(wx, wy, a.footprint.w, a.footprint.h);
            assert!(
                state.grid.can_place_footprint(wfp),
                "patrol waypoint ({wx}, {wy}) blocked for '{}'",
                a.name
            );
        }
    }

    // No living actors overlap
    for (i, a) in state.actors.iter().enumerate() {
        for (j, b) in state.actors.iter().enumerate() {
            if i != j {
                assert!(
                    !a.footprint.overlaps(b.footprint),
                    "actors '{}' and '{}' overlap at spawn",
                    a.name,
                    b.name
                );
            }
        }
    }

    // All ground items rest on walkable floor
    for g in &state.ground_items {
        assert!(
            state.grid.can_place_footprint(Footprint::new(g.x, g.y, 1, 1)),
            "ground item '{}' at ({}, {}) on blocked tile",
            g.item.display_name(&reg),
            g.x,
            g.y
        );
    }

    // Verify all 3 branching paths are 2x2 connected from player spawn to Sovereign's Vault goal
    let goal_fp = Footprint::new(reg.dungeon.goal_pos[0], reg.dungeon.goal_pos[1], 1, 1);
    for (label, door_ids) in [
        ("West Stealth Path", &[1, 2, 6, 12][..]),
        ("Center Martial Path", &[1, 3, 5, 9][..]),
        ("East Diplomacy Path", &[1, 4, 8, 9][..]),
    ] {
        let g = open_doors_grid(&state.grid, Some(door_ids));
        assert!(
            is_2x2_reachable(&g, player.footprint, goal_fp, 240),
            "{label} ({door_ids:?}) is not reachable for a 2x2 footprint"
        );
    }

    // Room 8 (Drainage Cellar) has 1x1 vermin behind a closed door and an internal 1x1 grate
    let cellar = reg
        .dungeon
        .rooms
        .iter()
        .find(|r| r.id == "drainage_cellar")
        .expect("drainage cellar");
    let rats: Vec<_> = state
        .actors
        .iter()
        .filter(|a| a.footprint.w == 1 && a.footprint.h == 1 && cellar.contains(a.footprint.x, a.footprint.y))
        .collect();
    assert!(!rats.is_empty(), "expected 1x1 rats in Drainage Cellar");
    assert!(matches!(
        state.grid.get(50, 48),
        Some(TileKind::Grate1x1)
    ));
    assert!(state.grid.can_place_footprint(Footprint::new(50, 48, 1, 1)));
    assert!(!state.grid.can_place_footprint(Footprint::new(50, 48, 2, 2)));
}

#[test]
fn test_state_hash_sensitive_to_all_new_dungeon_fields() {
    let reg = load_reg();
    let s1 = GameState::new_dungeon(42, Some("player_sneak_thief"), &reg).unwrap();
    let s2 = GameState::new_dungeon(42, Some("player_sneak_thief"), &reg).unwrap();
    let base = state_hash(&s1);
    assert_eq!(base, state_hash(&s2));

    let mut m = s1.clone();
    m.archetype_id = "other".into();
    assert_ne!(base, state_hash(&m), "archetype_id");

    let mut m = s1.clone();
    m.grid.set_shadow(28, 50, true);
    assert_ne!(base, state_hash(&m), "shadow_tiles");

    let mut m = s1.clone();
    m.doors.get_mut(&2).unwrap().locked = false;
    assert_ne!(base, state_hash(&m), "doors.locked");

    let mut m = s1.clone();
    m.doors.get_mut(&2).unwrap().hp -= 5;
    assert_ne!(base, state_hash(&m), "doors.hp");

    let mut m = s1.clone();
    m.doors.get_mut(&2).unwrap().broken = true;
    assert_ne!(base, state_hash(&m), "doors.broken");

    let mut m = s1.clone();
    m.world_flags.insert("bloodstained".into());
    assert_ne!(base, state_hash(&m), "world_flags");

    let mut m = s1.clone();
    m.telemetry.damage_dealt += 1;
    assert_ne!(base, state_hash(&m), "telemetry.damage_dealt");

    let mut m = s1.clone();
    m.victory = Some(VictorySummary {
        archetype_id: "player_sneak_thief".into(),
        archetype_name: "Shadow Cutthroat".into(),
        goal_item_name: "Ironcrown Seal".into(),
        world_tick: 123,
        telemetry: m.telemetry.clone(),
        world_flags: Vec::new(),
    });
    assert_ne!(base, state_hash(&m), "victory");

    let mut m = s1.clone();
    m.actors[1].disposition = Disposition::Pacified;
    assert_ne!(base, state_hash(&m), "disposition");

    let mut m = s1.clone();
    m.actors[1].alert_state = AlertState::Suspicious;
    assert_ne!(base, state_hash(&m), "alert_state");

    let mut m = s1.clone();
    m.actors[0].stealth_active = true;
    assert_ne!(base, state_hash(&m), "stealth_active");

    let mut m = s1.clone();
    m.actors[1].patrol_index = 1;
    assert_ne!(base, state_hash(&m), "patrol_index");

    let mut m = s1.clone();
    m.actors[1].challenged_player = true;
    assert_ne!(base, state_hash(&m), "challenged_player");
}

#[test]
fn test_murder_hobo_full_playthrough() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("player_murder_hobo"), &reg).unwrap();

    // Helper: navigate via footprint A* (treating closed doors as passable for high-level steering),
    // opening/smashing doors, fighting adjacent foes, and healing/resting when low.
    let go_and_brawl = |state: &mut GameState, goal: Footprint, max_steps: usize| -> bool {
        for _ in 0..max_steps {
            let p = state.player().unwrap().clone();
            assert!(
                p.is_alive(),
                "Murder-Hobo died at {:?} in {} (hp {}/{})",
                p.footprint,
                state.region.region_name,
                p.hp,
                p.max_hp
            );
            if p.footprint.edge_distance(goal) <= 1 {
                return true;
            }
            if p.pending_attack.as_ref().is_some_and(|pa| !pa.resolved) {
                step_action(state, &reg, PlayerAction::Wait);
                continue;
            }
            if p.hp < (p.max_hp * 55) / 100 || p.bleed_turns > 0 {
                if let Some(cid) = p
                    .inventory
                    .iter_items()
                    .find(|i| i.is_consumable())
                    .map(|i| i.instance_id)
                {
                    step_action(state, &reg, PlayerAction::UseItem { item_id: cid });
                    continue;
                }
            }
            if p.hp < (p.max_hp * 75) / 100 && state.can_player_rest() {
                step_action(state, &reg, PlayerAction::Rest);
                continue;
            }
            let reach = p.weapon_reach(&reg);
            if let Some(foe) = state
                .actors
                .iter()
                .filter(|a| {
                    a.is_alive()
                        && a.is_hostile_to(&p)
                        && p.footprint.edge_distance(a.footprint) <= reach
                })
                .min_by_key(|a| (p.footprint.edge_distance(a.footprint), a.id))
                .cloned()
            {
                if p.stamina < 16 {
                    step_action(state, &reg, PlayerAction::Wait);
                } else {
                    step_action(state, &reg, PlayerAction::Attack { target_id: foe.id });
                }
                continue;
            }
            let open_grid = open_doors_grid(&state.grid, None);
            let non_hostile: Vec<_> = state
                .actors
                .iter()
                .filter(|a| a.is_alive() && !a.is_hostile_to(&p))
                .cloned()
                .collect();
            if let Some((dx, dy)) = rpg_core::ai::next_footprint_step(
                &open_grid,
                p.id,
                p.footprint,
                goal,
                &non_hostile,
            ) {
                let next_fp = p.footprint.shifted(dx, dy);
                if let Some(d_id) = state.grid.adjacent_door_id(p.footprint).filter(|&id| {
                    state.doors.get(&id).is_some_and(|d| d.locked && !d.broken)
                        && state
                            .grid
                            .door_tiles(id)
                            .iter()
                            .any(|&(tx, ty)| next_fp.overlaps(Footprint::new(tx, ty, 1, 1)))
                }) {
                    step_action(state, &reg, PlayerAction::SmashDoor { door_id: Some(d_id) });
                } else {
                    step_action(state, &reg, PlayerAction::Move { dx, dy });
                }
            } else if let Some((dx, dy)) = rpg_core::ai::next_footprint_step(
                &open_grid,
                p.id,
                p.footprint,
                goal,
                &state.actors,
            ) {
                step_action(state, &reg, PlayerAction::Move { dx, dy });
            } else {
                step_action(state, &reg, PlayerAction::Wait);
            }
        }
        false
    };

    // 1. Kill Brother Corvus in Safe Antechamber -> sets bloodstained & npcs_killed == 1
    let hermit_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_hermit")
        .unwrap()
        .id;
    let hermit_fp = state.actors.iter().find(|a| a.id == hermit_id).unwrap().footprint;
    assert!(go_and_brawl(&mut state, hermit_fp, 20));
    for _ in 0..20 {
        if !state.actors.iter().find(|a| a.id == hermit_id).unwrap().is_alive() {
            break;
        }
        if state.player().unwrap().pending_attack.as_ref().is_some_and(|pa| !pa.resolved) {
            step_action(&mut state, &reg, PlayerAction::Wait);
        } else {
            step_action(&mut state, &reg, PlayerAction::Attack { target_id: hermit_id });
        }
    }
    assert!(!state.actors.iter().find(|a| a.id == hermit_id).unwrap().is_alive());
    assert_eq!(state.telemetry.npcs_killed, 1);
    assert!(state.world_flags.contains("bloodstained"));

    // 2. Verify Murder-Hobo CANNOT pick locked Door #2
    assert!(go_and_brawl(&mut state, Footprint::new(15, 38, 1, 2), 60));
    step_action(&mut state, &reg, PlayerAction::PickLock { door_id: Some(2) });
    assert!(state.doors.get(&2).unwrap().locked, "Murder-Hobo must fail picking DC 45 lock");
    assert_eq!(state.telemetry.locks_picked, 0);

    // 3. Smash locked Door #2 directly to prove smashing works & emits noise
    for _ in 0..6 {
        if state.doors.get(&2).unwrap().broken {
            break;
        }
        step_action(&mut state, &reg, PlayerAction::SmashDoor { door_id: Some(2) });
    }
    assert!(
        state.doors.get(&2).unwrap().broken,
        "Door #2 should be broken, got {:?}; tail events: {:?}",
        state.doors.get(&2),
        &state.event_history[state.event_history.len().saturating_sub(4)..]
    );
    assert!(state.telemetry.doors_smashed >= 1);

    // 4. Rampage through Center Martial Path: Crossroads -> Garrison -> Throne Room -> Sovereign's Vault
    assert!(go_and_brawl(&mut state, Footprint::new(28, 26, 2, 2), 140));
    assert!(go_and_brawl(&mut state, Footprint::new(28, 15, 2, 2), 180));
    // Kill Warlord Varek (4x4 boss)
    let boss_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_warlord")
        .unwrap()
        .id;
    let boss_fp = state.actors.iter().find(|a| a.id == boss_id).unwrap().footprint;
    assert!(go_and_brawl(&mut state, boss_fp, 120));
    for _ in 0..80 {
        if !state.actors.iter().find(|a| a.id == boss_id).unwrap().is_alive() {
            break;
        }
        let p = state.player().unwrap().clone();
        if p.hp < (p.max_hp * 50) / 100 {
            if let Some(cid) = p.inventory.iter_items().find(|i| i.is_consumable()).map(|i| i.instance_id) {
                step_action(&mut state, &reg, PlayerAction::UseItem { item_id: cid });
                continue;
            }
        }
        if p.pending_attack.as_ref().is_some_and(|pa| !pa.resolved) || p.stamina < 16 {
            step_action(&mut state, &reg, PlayerAction::Wait);
        } else {
            step_action(&mut state, &reg, PlayerAction::Attack { target_id: boss_id });
        }
    }
    assert!(
        !state.actors.iter().find(|a| a.id == boss_id).unwrap().is_alive(),
        "Murder-Hobo should slay Warlord Varek"
    );

    // 5. Enter Sovereign's Vault & claim the Ironcrown Seal
    let goal_pos = reg.dungeon.goal_pos;
    assert!(go_and_brawl(&mut state, Footprint::new(goal_pos[0], goal_pos[1], 1, 1), 100));
    step_action(&mut state, &reg, PlayerAction::PickupNearby);

    let v = state.victory.expect("Murder-Hobo must trigger VictorySummary");
    assert_eq!(v.archetype_id, "archetype_murder_hobo");
    assert_eq!(v.telemetry.npcs_killed, 1);
    assert!(v.telemetry.enemies_killed >= 3);
    assert!(v.telemetry.doors_smashed >= 1);
    assert!(v.telemetry.damage_dealt > 0);
    assert!(v.world_flags.contains(&"bloodstained".to_string()));
}

#[test]
fn test_sneak_thief_ghost_playthrough_zero_detection() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("player_sneak_thief"), &reg).unwrap();

    // 1. Toggle stealth ON inside Safe Antechamber
    step_action(&mut state, &reg, PlayerAction::ToggleStealth);
    assert!(state.player().unwrap().stealth_active);

    // Helper: walk step-by-step along a safe path avoiding enemy vision cones
    let sneak_to = |state: &mut GameState, target: (i32, i32), max_steps: usize| {
        let goal = Footprint::new(target.0, target.1, 2, 2);
        for _ in 0..max_steps {
            let p = state.player().unwrap().clone();
            if p.footprint.x == target.0 && p.footprint.y == target.1 {
                return;
            }
            // Wait in place if an adjacent patrolling enemy is currently facing our next step
            let open_grid = open_doors_grid(&state.grid, Some(&[1, 2, 6, 12]));
            let blockers: Vec<_> = state
                .actors
                .iter()
                .filter(|a| a.is_alive() && !a.is_player)
                .cloned()
                .collect();
            let Some((dx, dy)) = rpg_core::ai::next_footprint_step(
                &open_grid,
                p.id,
                p.footprint,
                goal,
                &blockers,
            ) else {
                let ddx = (target.0 - p.footprint.x).signum();
                let ddy = (target.1 - p.footprint.y).signum();
                if ddx != 0 || ddy != 0 {
                    step_action(state, &reg, PlayerAction::Move { dx: ddx, dy: ddy });
                } else {
                    step_action(state, &reg, PlayerAction::Wait);
                }
                continue;
            };
            step_action(state, &reg, PlayerAction::Move { dx, dy });
            assert_eq!(
                state.telemetry.times_spotted, 0,
                "Sneak Thief was spotted at {:?} (goal {:?})! Last events: {:?}",
                state.player().unwrap().footprint,
                target,
                &state.event_history[state.event_history.len().saturating_sub(5)..]
            );
        }
        let p = state.player().unwrap();
        assert_eq!(
            (p.footprint.x, p.footprint.y),
            target,
            "Failed reaching {:?}, stopped at {:?}",
            target,
            p.footprint
        );
    };

    // Route: Safe Antechamber -> open Door #1 -> Watchpost west shadow lane -> pick Door #2
    sneak_to(&mut state, (28, 45), 20);
    step_action(&mut state, &reg, PlayerAction::ToggleDoor { door_id: Some(1) });
    sneak_to(&mut state, (28, 41), 15);
    sneak_to(&mut state, (16, 38), 30);
    step_action(&mut state, &reg, PlayerAction::PickLock { door_id: Some(2) });
    assert!(!state.doors.get(&2).unwrap().locked);

    // Shadow Cloister west gallery (completely shielded by pillars from Cloister Stalker)
    sneak_to(&mut state, (3, 38), 25);
    sneak_to(&mut state, (3, 15), 40);
    sneak_to(&mut state, (13, 15), 25);
    step_action(&mut state, &reg, PlayerAction::PickLock { door_id: Some(6) });
    assert!(!state.doors.get(&6).unwrap().locked);

    // Ironcrown Throne Room west shadowed flank -> bypass Warlord Varek -> pick Door #12 (DC 65)
    sneak_to(&mut state, (17, 15), 20);
    sneak_to(&mut state, (19, 7), 20);
    step_action(&mut state, &reg, PlayerAction::PickLock { door_id: Some(12) });
    assert!(!state.doors.get(&12).unwrap().locked);

    // Enter Sovereign's Vault & claim Ironcrown Seal
    sneak_to(&mut state, (19, 3), 20);
    sneak_to(&mut state, (26, 3), 20);
    step_action(&mut state, &reg, PlayerAction::PickupNearby);

    let v = state.victory.expect("Sneak Thief ghost run must trigger victory");
    assert_eq!(v.archetype_id, "archetype_sneak_thief");
    assert_eq!(v.telemetry.times_spotted, 0, "must complete unseen");
    assert!(v.telemetry.locks_picked >= 3, "must silently pick all 3 locks");
    assert_eq!(v.telemetry.doors_smashed, 0);
}

#[test]
fn test_sneak_thief_unwitnessed_backstab_and_corpse_discovery_and_rule_4_11() {
    let reg = load_reg();

    // 1. Unwitnessed lethal melee Backstab one-shots sentry and keeps stealth ON
    let mut s = GameState::new_dungeon(42, Some("player_sneak_thief"), &reg).unwrap();
    let sentry_id = s
        .actors
        .iter()
        .find(|a| a.role == "dungeon_sentry")
        .unwrap()
        .id;
    // Isolate sentry (disable other hostiles) so kill is unwitnessed
    for a in &mut s.actors {
        if !a.is_player && a.id != sentry_id {
            a.hp = 0;
            a.death_info = None;
        }
    }
    let sentry_idx = s.actors.iter().position(|a| a.id == sentry_id).unwrap();
    s.actors[sentry_idx].footprint = Footprint::new(28, 37, 2, 2);
    s.actors[sentry_idx].facing = (1, 0); // facing East
    s.actors[sentry_idx].alert_state = AlertState::Unaware;
    s.actors[0].footprint = Footprint::new(26, 37, 2, 2); // behind West!
    s.actors[0].stealth_active = true;
    s.recompute_fov();

    step_action(&mut s, &reg, PlayerAction::Attack { target_id: sentry_id });
    while s.player().unwrap().pending_attack.as_ref().is_some_and(|pa| !pa.resolved) {
        step_action(&mut s, &reg, PlayerAction::Wait);
    }
    assert!(!s.actors[sentry_idx].is_alive(), "backstab should one-shot 34 HP sentry");
    assert_eq!(s.telemetry.backstabs_landed, 1);
    assert_eq!(s.telemetry.times_spotted, 0, "unwitnessed kill must not count as spotted");
    assert!(s.player().unwrap().stealth_active, "should remain in stealth after unwitnessed kill");

    // 2. Corpse discovery flips nearby patrol to Suspicious without counting as spotted
    let mut s2 = GameState::new_dungeon(42, Some("player_sneak_thief"), &reg).unwrap();
    let p_id = s2.player().unwrap().id;
    let patrol_id = s2
        .actors
        .iter()
        .find(|a| a.role == "dungeon_patrol")
        .unwrap()
        .id;
    let sentry_id2 = s2
        .actors
        .iter()
        .find(|a| a.role == "dungeon_sentry")
        .unwrap()
        .id;
    let si = s2.actors.iter().position(|a| a.id == sentry_id2).unwrap();
    s2.actors[si].hp = 0;
    s2.actors[si].footprint = Footprint::new(11, 28, 2, 2);
    s2.actors[si].death_info = Some(rpg_core::DeathInfo {
        death_tick: 0,
        impact_tick: 0,
        impulse_dir: [1.0, 0.0],
        impact_force: 1.0,
        hit_zone: rpg_core::HitZone::Torso,
        attacker_id: Some(p_id),
        weapon_name: None,
    });
    let pi = s2.actors.iter().position(|a| a.id == patrol_id).unwrap();
    s2.actors[pi].footprint = Footprint::new(11, 32, 2, 2);
    s2.actors[pi].facing = (0, -1); // looking North straight at the corpse
    s2.actors[pi].alert_state = AlertState::Unaware;
    step_action(&mut s2, &reg, PlayerAction::Wait);
    let pat = s2.actors.iter().find(|a| a.id == patrol_id).unwrap();
    assert_eq!(pat.alert_state, AlertState::Suspicious);
    assert_eq!(s2.telemetry.times_spotted, 0);

    // 3. Rule 4.11: ToggleStealth rejected while Alerted enemy has LOS
    let mut s3 = GameState::new_dungeon(42, Some("player_sneak_thief"), &reg).unwrap();
    let si3 = s3.actors.iter().position(|a| a.role == "dungeon_sentry").unwrap();
    s3.actors[si3].footprint = Footprint::new(28, 48, 2, 2);
    s3.actors[si3].alert_state = AlertState::Alerted;
    s3.actors[0].footprint = Footprint::new(28, 50, 2, 2);
    step_action(&mut s3, &reg, PlayerAction::ToggleStealth);
    assert!(!s3.player().unwrap().stealth_active, "cannot hide while alerted foe has LOS");

    // 4. Ranged bow shot from stealth does NOT backstab and drops stealth
    let mut s4 = GameState::new_dungeon(42, Some("player_sneak_thief"), &reg).unwrap();
    let bow_id = s4
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .find(|i| i.def_id() == "hunting_bow")
        .unwrap()
        .instance_id;
    step_action(
        &mut s4,
        &reg,
        PlayerAction::EquipItem {
            instance_id: bow_id,
            slot: None,
        },
    );
    let si4 = s4.actors.iter().position(|a| a.role == "dungeon_sentry").unwrap();
    let sid4 = s4.actors[si4].id;
    s4.actors[si4].footprint = Footprint::new(28, 46, 2, 2);
    s4.actors[si4].facing = (0, -1); // facing away North
    s4.actors[si4].alert_state = AlertState::Unaware;
    s4.actors[0].footprint = Footprint::new(28, 50, 2, 2);
    s4.actors[0].stealth_active = true;
    step_action(&mut s4, &reg, PlayerAction::Attack { target_id: sid4 });
    assert!(!s4.player().unwrap().stealth_active, "bow shot breaks stealth");
    assert_eq!(s4.telemetry.backstabs_landed, 0, "ranged shots never backstab");
}

#[test]
fn test_persuasive_pacifist_full_playthrough_zero_combat() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("player_pacifist"), &reg).unwrap();

    // 1. Talk to Brother Corvus in Safe Antechamber for watchword + boss secret leverage
    let hermit_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_hermit")
        .unwrap()
        .id;
    let walk_to = |state: &mut GameState, target: (i32, i32), open_list: &[u32], max_steps: usize| {
        let goal = Footprint::new(target.0, target.1, 2, 2);
        for _ in 0..max_steps {
            let p = state.player().unwrap().clone();
            if p.footprint.x == target.0 && p.footprint.y == target.1 {
                return;
            }
            let open_grid = open_doors_grid(&state.grid, Some(open_list));
            let blockers: Vec<_> = state
                .actors
                .iter()
                .filter(|a| a.is_alive() && !a.is_player)
                .cloned()
                .collect();
            if let Some((dx, dy)) = rpg_core::ai::next_footprint_step(
                &open_grid,
                p.id,
                p.footprint,
                goal,
                &blockers,
            ) {
                step_action(state, &reg, PlayerAction::Move { dx, dy });
            } else {
                let ddx = (target.0 - p.footprint.x).signum();
                let ddy = (target.1 - p.footprint.y).signum();
                if ddx != 0 || ddy != 0 {
                    step_action(state, &reg, PlayerAction::Move { dx: ddx, dy: ddy });
                } else {
                    break;
                }
            }
        }
    };

    walk_to(&mut state, (26, 48), &[], 15);
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: hermit_id });
    step_action(&mut state, &reg, PlayerAction::DialogueReply { choice_id: "ask_watchword".into() });
    step_action(&mut state, &reg, PlayerAction::DialogueReply { choice_id: "watchword_ask_secret".into() });
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);
    assert!(state.world_flags.contains("learned_watchword"));
    assert!(state.world_flags.contains("learned_boss_secret"));

    // 2. Open Door #1, enter Crossroads Watchpost, parley & pacify Watchpost Sentry
    walk_to(&mut state, (28, 45), &[1], 15);
    step_action(&mut state, &reg, PlayerAction::ToggleDoor { door_id: Some(1) });
    walk_to(&mut state, (28, 42), &[1], 15);
    let sentry_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_sentry")
        .unwrap()
        .id;
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: sentry_id });
    assert!(state.active_dialogue.is_some(), "should open parley with sentry");
    step_action(&mut state, &reg, PlayerAction::DialogueReply { choice_id: "sentry_persuade_watchword".into() });
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);
    assert_eq!(
        state.actors.iter().find(|a| a.id == sentry_id).unwrap().disposition,
        Disposition::Pacified
    );

    // 3. Enter East Tribute Chamber via Door #4, parley with Quartermaster Hark -> unlocks Door #8
    walk_to(&mut state, (41, 38), &[1, 4], 30);
    step_action(&mut state, &reg, PlayerAction::ToggleDoor { door_id: Some(4) });
    walk_to(&mut state, (46, 33), &[1, 4], 30);
    let hark_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_quartermaster")
        .unwrap()
        .id;
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: hark_id });
    assert!(state.active_dialogue.is_some(), "should open parley with Hark");
    step_action(&mut state, &reg, PlayerAction::DialogueReply { choice_id: "hark_persuade_watchword".into() });
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);
    assert_eq!(
        state.actors.iter().find(|a| a.id == hark_id).unwrap().disposition,
        Disposition::Pacified
    );
    assert!(!state.doors.get(&8).unwrap().locked, "Hark should unlock Door #8");
    assert!(state.world_flags.contains("tribute_ledger"));

    // 4. Enter Throne Room via unlocked Door #8, parley with Warlord Varek -> unlocks Door #9
    walk_to(&mut state, (43, 15), &[1, 4, 8], 40);
    walk_to(&mut state, (35, 15), &[1, 4, 8], 20);
    let boss_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_warlord")
        .unwrap()
        .id;
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: boss_id });
    assert!(state.active_dialogue.is_some(), "should open parley with Warlord Varek");
    step_action(&mut state, &reg, PlayerAction::DialogueReply { choice_id: "varek_invoke_oath".into() });
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);
    assert_eq!(
        state.actors.iter().find(|a| a.id == boss_id).unwrap().disposition,
        Disposition::Pacified
    );
    assert!(!state.doors.get(&9).unwrap().locked, "Varek should unlock Sovereign Vault Gate #9");

    // 5. Claim Ironcrown Seal in Sovereign's Vault with ZERO combat!
    walk_to(&mut state, (28, 7), &[1, 4, 8, 9], 30);
    walk_to(&mut state, (28, 3), &[1, 4, 8, 9], 20);
    step_action(&mut state, &reg, PlayerAction::PickupNearby);

    let v = state.victory.expect("Pacifist playthrough must trigger victory");
    assert_eq!(v.archetype_id, "archetype_persuasive_pacifist");
    assert_eq!(v.telemetry.attacks_made, 0);
    assert_eq!(v.telemetry.damage_dealt, 0);
    assert_eq!(v.telemetry.enemies_killed, 0);
    assert_eq!(v.telemetry.npcs_killed, 0);
    assert!(v.telemetry.persuasions_succeeded >= 3);
}

#[test]
fn test_boss_parley_challenge_window_both_entrances_and_murder_hobo_fails_parley() {
    let reg = load_reg();

    // 1. Pacifist entering Throne Room from East Door #8 lane (dist <= 7) AND Center Door #5 both trigger challenge window
    for entry_pos in [(37, 15), (28, 17)] {
        let mut s = GameState::new_dungeon(42, Some("player_pacifist"), &reg).unwrap();
        s.actors[0].footprint = Footprint::new(entry_pos.0, entry_pos.1, 2, 2);
        let pre_hp = s.actors[0].hp;
        step_action(&mut s, &reg, PlayerAction::Wait);
        let boss = s.actors.iter().find(|a| a.role == "dungeon_warlord").unwrap();
        assert!(boss.challenged_player, "Varek must challenge before winding up from {entry_pos:?}");
        assert!(boss.telegraph.is_none(), "Varek must not wind up sweep during challenge");
        assert_eq!(s.actors[0].hp, pre_hp, "zero damage taken during challenge window");
    }

    // 2. Murder-Hobo fails Sentry persuasion and provokes combat
    let mut mh = GameState::new_dungeon(42, Some("player_murder_hobo"), &reg).unwrap();
    let sentry_id = mh.actors.iter().find(|a| a.role == "dungeon_sentry").unwrap().id;
    mh.actors[0].footprint = Footprint::new(28, 41, 2, 2);
    step_action(&mut mh, &reg, PlayerAction::TalkTo { target_id: sentry_id });
    assert!(mh.active_dialogue.is_some());
    step_action(&mut mh, &reg, PlayerAction::DialogueReply { choice_id: "sentry_persuade".into() });
    assert_eq!(mh.active_dialogue.as_ref().unwrap().node_id, "sentry_failed");
    assert_eq!(
        mh.actors.iter().find(|a| a.id == sentry_id).unwrap().disposition,
        Disposition::Hostile
    );
    assert_eq!(mh.telemetry.persuasions_succeeded, 0);

    // 3. Bloodstained flag triggers hostile reaction dialogue immediately
    mh.world_flags.insert("bloodstained".into());
    step_action(&mut mh, &reg, PlayerAction::CloseDialogue);
    step_action(&mut mh, &reg, PlayerAction::TalkTo { target_id: sentry_id });
    assert_eq!(
        mh.active_dialogue.as_ref().unwrap().node_id,
        "sentry_bloodstained"
    );
}

#[test]
fn test_hermit_dialogue_is_stateful_and_skipping_corvus_fails_parley() {
    let reg = load_reg();

    // 1. Skipping Brother Corvus fails Sentry persuasion check (102/105 FAIL -> Hostile)
    let mut skip = GameState::new_dungeon(42, Some("player_pacifist"), &reg).unwrap();
    let sentry_id = skip.actors.iter().find(|a| a.role == "dungeon_sentry").unwrap().id;
    skip.actors[0].footprint = Footprint::new(28, 41, 2, 2);
    step_action(&mut skip, &reg, PlayerAction::TalkTo { target_id: sentry_id });
    assert!(skip.active_dialogue.is_some());
    let skip_choices: Vec<String> = skip
        .visible_choices_for_active_dialogue(&reg)
        .into_iter()
        .map(|c| c.id.clone())
        .collect();
    assert!(skip_choices.contains(&"sentry_persuade".to_string()));
    assert!(!skip_choices.contains(&"sentry_persuade_watchword".to_string()));
    step_action(&mut skip, &reg, PlayerAction::DialogueReply { choice_id: "sentry_persuade".into() });
    assert_eq!(skip.active_dialogue.as_ref().unwrap().node_id, "sentry_failed");
    assert_eq!(
        skip.actors.iter().find(|a| a.id == sentry_id).unwrap().disposition,
        Disposition::Hostile
    );

    // 2. Skipping Corvus & Hark hides leverage choices on Varek and bluff fails (102/120)
    let mut varek_run = GameState::new_dungeon(42, Some("player_pacifist"), &reg).unwrap();
    let varek_id = varek_run.actors.iter().find(|a| a.role == "dungeon_warlord").unwrap().id;
    varek_run.actors[0].footprint = Footprint::new(28, 17, 2, 2);
    step_action(&mut varek_run, &reg, PlayerAction::TalkTo { target_id: varek_id });
    let choice_ids: Vec<String> = varek_run
        .visible_choices_for_active_dialogue(&reg)
        .into_iter()
        .map(|c| c.id.clone())
        .collect();
    assert!(!choice_ids.contains(&"varek_invoke_oath".to_string()));
    assert!(!choice_ids.contains(&"varek_present_ledger".to_string()));
    assert!(choice_ids.contains(&"varek_bluff".to_string()));
    step_action(&mut varek_run, &reg, PlayerAction::DialogueReply { choice_id: "varek_bluff".into() });
    assert_eq!(varek_run.active_dialogue.as_ref().unwrap().node_id, "varek_failed");

    // 3. Brother Corvus dialogue is stateful: once oath/watchword are learned they aren't offered again
    let mut state = GameState::new_dungeon(42, Some("player_pacifist"), &reg).unwrap();
    let hermit_id = state.actors.iter().find(|a| a.role == "dungeon_hermit").unwrap().id;
    let hermit_fp = state.actors.iter().find(|a| a.id == hermit_id).unwrap().footprint;
    state.actors[0].footprint = Footprint::new(hermit_fp.x + 2, hermit_fp.y, 2, 2);
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: hermit_id });
    step_action(&mut state, &reg, PlayerAction::DialogueReply { choice_id: "ask_boss_secret".into() });
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);
    assert!(state.world_flags.contains("learned_boss_secret"));

    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: hermit_id });
    assert_eq!(state.active_dialogue.as_ref().unwrap().node_id, "hermit_intro_learned");
    let c2: Vec<String> = state
        .visible_choices_for_active_dialogue(&reg)
        .into_iter()
        .map(|c| c.id.clone())
        .collect();
    assert!(!c2.contains(&"ask_boss_secret".to_string()));
    assert!(c2.contains(&"ask_watchword_again".to_string()));

    step_action(&mut state, &reg, PlayerAction::DialogueReply { choice_id: "ask_watchword_again".into() });
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);
    assert!(state.world_flags.contains("learned_watchword"));

    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: hermit_id });
    assert_eq!(state.active_dialogue.as_ref().unwrap().node_id, "hermit_intro_learned");
    let c3: Vec<String> = state
        .visible_choices_for_active_dialogue(&reg)
        .into_iter()
        .map(|c| c.id.clone())
        .collect();
    assert!(!c3.contains(&"ask_boss_secret".to_string()));
    assert!(!c3.contains(&"ask_watchword_again".to_string()));
    assert!(!c3.contains(&"ask_watchword".to_string()));
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // 4. After learning watchword, Sentry shows BOTH watchword choice AND plain non-quest choice
    let sentry_id2 = state.actors.iter().find(|a| a.role == "dungeon_sentry").unwrap().id;
    state.actors[0].footprint = Footprint::new(28, 41, 2, 2);
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: sentry_id2 });
    let s_choices: Vec<_> = state.visible_choices_for_active_dialogue(&reg);
    assert!(s_choices.iter().any(|c| c.id == "sentry_persuade_watchword" && c.label.contains("Ashen Crown")));
    assert!(s_choices.iter().any(|c| c.id == "sentry_persuade"));
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // 5. Captain accepts watchword ('Ashen Crown', 102/95 PASS) AND keeps plain choice visible
    let cap_id = state.actors.iter().find(|a| a.role == "dungeon_captain").unwrap().id;
    let cap_fp = state.actors.iter().find(|a| a.id == cap_id).unwrap().footprint;
    state.actors[0].footprint = Footprint::new(cap_fp.x, cap_fp.y + 3, 2, 2);
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: cap_id });
    let cap_choices: Vec<_> = state.visible_choices_for_active_dialogue(&reg);
    assert!(cap_choices.iter().any(|c| c.id == "cap_persuade_watchword" && c.label.contains("Ashen Crown")));
    assert!(cap_choices.iter().any(|c| c.id == "cap_persuade"));
    step_action(&mut state, &reg, PlayerAction::DialogueReply { choice_id: "cap_persuade_watchword".into() });
    assert_eq!(
        state.actors.iter().find(|a| a.id == cap_id).unwrap().disposition,
        Disposition::Pacified
    );
    assert!(!state.doors.get(&5).unwrap().locked, "Captain watchword parley must unlock Door #5");
}

#[test]
fn test_non_hostile_npc_yields_when_player_moves_through_doorway() {
    let reg = load_reg();

    // 1. Friendly NPC (Brother Corvus) blocking Antechamber oak door yields cleanly on Move
    let mut s = GameState::new_dungeon(42, Some("player_pacifist"), &reg).unwrap();
    let hermit_idx = s.actors.iter().position(|a| a.role == "dungeon_hermit").unwrap();
    let hermit_id = s.actors[hermit_idx].id;
    s.actors[hermit_idx].footprint = Footprint::new(28, 45, 2, 2);
    s.actors[0].footprint = Footprint::new(28, 46, 2, 2);
    let hermit_hp = s.actors[hermit_idx].hp;

    step_action(&mut s, &reg, PlayerAction::Move { dx: 0, dy: -1 });
    assert_eq!(s.actors[0].footprint, Footprint::new(28, 45, 2, 2), "player must advance into NPC's tile");
    assert_ne!(s.actors[hermit_idx].footprint, Footprint::new(28, 45, 2, 2), "Corvus must step aside");
    assert!(s.grid.can_place_footprint(s.actors[hermit_idx].footprint), "Corvus must land on walkable floor");
    assert!(!s.actors[hermit_idx].footprint.overlaps(s.actors[0].footprint), "footprints must not overlap");
    assert_eq!(s.actors[hermit_idx].hp, hermit_hp, "yielding must deal zero damage");
    assert_eq!(s.actors[hermit_idx].disposition, Disposition::Friendly);
    assert_eq!(s.telemetry.attacks_made, 0);
    assert!(s.actors.iter().any(|a| a.id == hermit_id && a.is_alive()));

    // 2. Pacified enemy (Ironcrown Sentry) blocking open doorway also yields cleanly
    let mut s2 = GameState::new_dungeon(42, Some("player_pacifist"), &reg).unwrap();
    let fps = s2.living_footprints();
    let _ = s2.grid.toggle_linked_door(1, &fps);
    let sentry_idx = s2.actors.iter().position(|a| a.role == "dungeon_sentry").unwrap();
    s2.actors[sentry_idx].disposition = Disposition::Pacified;
    s2.actors[sentry_idx].footprint = Footprint::new(28, 44, 2, 2);
    s2.actors[0].footprint = Footprint::new(28, 45, 2, 2);

    step_action(&mut s2, &reg, PlayerAction::Move { dx: 0, dy: -1 });
    assert_eq!(s2.actors[0].footprint, Footprint::new(28, 44, 2, 2), "player must walk through pacified sentry");
    assert!(!s2.actors[sentry_idx].footprint.overlaps(s2.actors[0].footprint));
    assert!(s2.grid.can_place_footprint(s2.actors[sentry_idx].footprint));
    assert_eq!(s2.actors[sentry_idx].disposition, Disposition::Pacified);
    assert_eq!(s2.telemetry.attacks_made, 0);
}

#[test]
fn test_pacifying_captain_pacifies_entire_guard_faction_not_boss() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("player_pacifist"), &reg).unwrap();
    state.world_flags.insert("learned_watchword".into());

    let cap_id = state.actors.iter().find(|a| a.role == "dungeon_captain").unwrap().id;
    let cap_fp = state.actors.iter().find(|a| a.id == cap_id).unwrap().footprint;
    state.actors[0].footprint = Footprint::new(cap_fp.x, cap_fp.y + 3, 2, 2);

    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: cap_id });
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "cap_persuade_watchword".into(),
        },
    );

    // Every guard sharing the captain's faction (including the garrison skirmisher) stands down
    for role in [
        "dungeon_sentry",
        "dungeon_patrol",
        "dungeon_captain",
        "dungeon_quartermaster",
        "skirmisher",
    ] {
        let a = state
            .actors
            .iter()
            .find(|a| a.role == role)
            .unwrap_or_else(|| panic!("missing role {role}"));
        assert_eq!(
            a.disposition,
            Disposition::Pacified,
            "{role} should be pacified together with the guard faction"
        );
    }

    // Final boss remains in a separate faction and stays hostile
    let boss = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_warlord")
        .unwrap();
    assert_eq!(boss.disposition, Disposition::Hostile);

    // Friendly hermit remains Friendly
    let hermit = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_hermit")
        .unwrap();
    assert_eq!(hermit.disposition, Disposition::Friendly);
}

#[test]
fn test_hearing_range_matches_noise_and_perception() {
    let reg = load_reg();

    // 1. All 3 archetypes have distinct sneaking noise profiles driven by stealth skill + armour noise
    let mut thief = GameState::new_dungeon(42, Some("player_sneak_thief"), &reg).unwrap();
    let mut envoy = GameState::new_dungeon(42, Some("player_pacifist"), &reg).unwrap();
    let mut brute = GameState::new_dungeon(42, Some("player_murder_hobo"), &reg).unwrap();
    thief.actors[0].stealth_active = true;
    envoy.actors[0].stealth_active = true;
    let brute_stand = move_noise_profile(brute.player().unwrap(), &reg);
    brute.actors[0].stealth_active = true;

    let (thief_r, thief_vol) = move_noise_profile(thief.player().unwrap(), &reg);
    let (envoy_r, envoy_vol) = move_noise_profile(envoy.player().unwrap(), &reg);
    let (brute_r, brute_vol) = move_noise_profile(brute.player().unwrap(), &reg);

    assert_eq!(thief_r, 1, "thief still emits a tiny 1-tile whisper ripple");
    assert!(thief_vol <= 10, "master thief whisper should be very quiet (got {thief_vol})");
    assert_eq!(envoy_r, 1, "envoy emits a small 1-tile ripple");
    assert!(
        envoy_vol > thief_vol && envoy_vol < brute_vol,
        "sneak volume must order Thief ({thief_vol}) < Envoy ({envoy_vol}) < Marauder ({brute_vol})"
    );
    assert!(brute_r >= 4 && brute_vol >= 90, "plate armour is loud even crouched");
    assert!(brute_stand.0 > brute_r && brute_stand.1 >= brute_vol, "standing is louder/wider than sneaking");
    assert!(compute_noise_tiles(&thief.grid, thief.actors[0].footprint, 0).is_empty());

    // 2. Perception governs both hearing circle radius and volume turn threshold
    let sentry_idx = thief
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry")
        .unwrap();
    let mut probe = thief.actors[sentry_idx].clone();
    probe.perception_skill = 32;
    assert_eq!(actor_hearing_radius(&probe), 1);
    let thresh_dull = noise_turn_threshold(&probe);
    probe.perception_skill = 40;
    assert_eq!(actor_hearing_radius(&probe), 2);
    let thresh_base = noise_turn_threshold(&probe);
    probe.perception_skill = 48;
    assert_eq!(actor_hearing_radius(&probe), 3);
    let thresh_sharp = noise_turn_threshold(&probe);
    assert!(thresh_sharp < thresh_base && thresh_base < thresh_dull);

    // 3. Open test grid: circular Euclidean radius + wall attenuation + multi-tile + state gating
    let mut grid = TileGrid::new(24, 24, TileKind::Floor);
    for y in 0..24 {
        grid.set(14, y, TileKind::Wall);
    }
    probe.footprint = Footprint::new(10, 10, 4, 4); // x in 10..=13, y in 10..=13
    probe.alert_state = AlertState::Unaware;
    probe.disposition = Disposition::Hostile;
    probe.perception_skill = 48; // hearing radius = 3

    let tiles = compute_enemy_hearing_range(&grid, &probe);
    assert!(tiles.contains(&(7, 10)), "edge_distance 3 with LOS should be included");
    assert!(!tiles.contains(&(6, 10)), "edge_distance 4 with LOS should be excluded");
    assert!(!tiles.contains(&(7, 7)), "diagonal corner (3,3) exceeds circular radius 3");
    assert!(!tiles.contains(&(15, 10)), "edge_distance 2 behind wall exceeds 3/2=1");
    assert!(!tiles.contains(&(14, 10)), "wall tile itself must be excluded");
    probe.perception_skill = 56; // hearing radius = 4 -> 4/2 = 2 behind wall
    let tiles_keen = compute_enemy_hearing_range(&grid, &probe);
    assert!(tiles_keen.contains(&(15, 10)), "edge_distance 2 behind wall should be included (4/2=2)");
    assert!(!tiles_keen.contains(&(16, 10)), "edge_distance 3 behind wall should be excluded");

    probe.alert_state = AlertState::Suspicious;
    assert!(compute_enemy_hearing_range(&grid, &probe).is_empty());
    probe.alert_state = AlertState::Alerted;
    assert!(compute_enemy_hearing_range(&grid, &probe).is_empty());
    probe.alert_state = AlertState::Unaware;
    probe.disposition = Disposition::Pacified;
    assert!(compute_enemy_hearing_range(&grid, &probe).is_empty());

    // 4. Volume falloff & backstab: Thief approaching to dist=1 behind sentry causes faint
    //    rustle (stays Unaware -> backstab still works), while Envoy shuffling/loud plate turns them!
    let mut open_state = GameState::new_dungeon(42, Some("player_sneak_thief"), &reg).unwrap();
    let si = open_state
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry")
        .unwrap();
    let sentry_id = open_state.actors[si].id;
    open_state.grid = TileGrid::new(30, 30, TileKind::Floor);
    for (idx, a) in open_state.actors.iter_mut().enumerate() {
        if idx != 0 && idx != si {
            a.hp = 0;
        }
    }
    open_state.actors[si].footprint = Footprint::new(16, 14, 2, 2);
    open_state.actors[si].facing = (1, 0); // facing East, away from player to the West
    open_state.actors[si].alert_state = AlertState::Unaware;
    open_state.actors[si].perception_skill = 42; // hearing_r = 2, turn_threshold = 41
    open_state.actors[si].noise_awareness = 0;

    // Thief steps right up behind the sentry (dist 3 -> 2 -> 1)
    for px in [11, 12, 13] {
        let mut evs = Vec::new();
        emit_noise_with_volume(&mut open_state, Footprint::new(px, 14, 2, 2), thief_r, thief_vol, &mut evs);
        assert_eq!(
            open_state.actors[si].alert_state,
            AlertState::Unaware,
            "thief whisper approach must stay unaware so dagger backstab remains possible"
        );
        assert_eq!(open_state.actors[si].facing, (1, 0));
    }
    assert!(
        open_state.actors[si].noise_awareness > 0,
        "faint rustles should still accumulate slight noise_awareness"
    );

    // Miss check (dist 6 > 3+2=5): no reaction, no turn
    open_state.actors[si].noise_awareness = 0;
    let mut evs_miss = Vec::new();
    emit_noise(&mut open_state, Footprint::new(9, 14, 2, 2), 3, &mut evs_miss);
    assert!(evs_miss.iter().any(|e| matches!(e, GameEvent::NoiseEmitted { radius: 3, reactions, .. } if reactions.is_empty())));
    assert_eq!(open_state.actors[si].alert_state, AlertState::Unaware);

    // Outer edge of loud wave (dist 5 == 3+2): attenuated to 35% (< 41) -> rustle first, doesn't turn yet
    let mut evs_edge = Vec::new();
    emit_noise(&mut open_state, Footprint::new(10, 14, 2, 2), 3, &mut evs_edge);
    assert!(evs_edge.iter().any(|e| matches!(
        e,
        GameEvent::NoiseEmitted { heard_by, reactions, .. }
            if heard_by.is_empty() && reactions.len() == 1 && !reactions[0].turned
    )));
    assert_eq!(open_state.actors[si].alert_state, AlertState::Unaware);

    // Second noise (or louder close clank) pushes awareness >= 41 -> turns toward source!
    let mut evs_hit = Vec::new();
    emit_noise(&mut open_state, Footprint::new(10, 14, 2, 2), 3, &mut evs_hit);
    assert!(evs_hit.iter().any(|e| matches!(
        e,
        GameEvent::NoiseEmitted { heard_by, .. } if heard_by == &vec![sentry_id]
    )));
    assert_eq!(open_state.actors[si].alert_state, AlertState::Suspicious);
    assert_eq!(open_state.actors[si].facing, (-1, 0));

    // Close loud plate bang (dist 4 with volume = 100) turns immediately in a single step
    open_state.actors[si].alert_state = AlertState::Unaware;
    open_state.actors[si].facing = (1, 0);
    open_state.actors[si].noise_awareness = 0;
    let mut evs_bang = Vec::new();
    emit_noise_with_volume(&mut open_state, Footprint::new(10, 14, 2, 2), brute_r, brute_vol, &mut evs_bang);
    assert!(evs_bang.iter().any(|e| matches!(
        e,
        GameEvent::NoiseEmitted { heard_by, .. } if heard_by == &vec![sentry_id]
    )));
    assert_eq!(open_state.actors[si].alert_state, AlertState::Suspicious);
    assert_eq!(open_state.actors[si].facing, (-1, 0));
    assert!(move_noise_radius(brute.player().unwrap(), &reg) >= 4);
}

#[test]
fn test_all_dungeon_double_doors_clear_and_pacified_captain_swaps() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("player_pacifist"), &reg).unwrap();

    // Every linked door in Sunken Vault must have 2 contiguous tiles, and both become passable when opened.
    let door_ids: Vec<u32> = state.doors.keys().copied().collect();
    assert!(!door_ids.is_empty());
    for id in door_ids {
        let coords = state.grid.door_tiles(id);
        assert_eq!(coords.len(), 2, "door #{id} must be a 2-tile double door");
        let (x0, y0) = coords[0];
        let (x1, y1) = coords[1];
        assert_eq!(
            (x0 - x1).abs() + (y0 - y1).abs(),
            1,
            "door #{id} tiles must be adjacent"
        );
        // Ensure zero living actors stand in the doorway for the toggle check
        let open = state.grid.toggle_linked_door(id, &[]).expect("door must toggle open");
        assert!(open, "door #{id} must open cleanly");
        for &(tx, ty) in &coords {
            let t = state.grid.get(tx, ty).unwrap();
            assert!(
                t.is_passable_for(2, 2),
                "door #{id} tile ({tx},{ty}) must be passable when opened"
            );
        }
        let fp = Footprint::new(x0.min(x1), y0.min(y1), if x0 == x1 { 1 } else { 2 }, if y0 == y1 { 1 } else { 2 });
        if x0 != x1 {
            assert!(state.grid.can_place_footprint(Footprint::new(x0.min(x1), y0, 2, 1)));
        } else {
            assert!(state.grid.can_place_footprint(Footprint::new(x0, y0.min(y1), 1, 2)));
        }
        let _ = fp;
    }

    // Pacified Ironcrown Captain pinned inside Iron Garrison Gate doorway swaps positions cleanly.
    let mut s = GameState::new_dungeon(42, Some("player_pacifist"), &reg).unwrap();
    let cap_idx = s.actors.iter().position(|a| a.role == "dungeon_captain").unwrap();
    s.doors.get_mut(&5).unwrap().locked = false;
    let _ = s.grid.toggle_linked_door(5, &[]);
    s.actors[cap_idx].disposition = Disposition::Pacified;
    s.actors[cap_idx].footprint = Footprint::new(28, 19, 2, 2);
    // Block tiles behind Captain to force true direct position swap (cannot yield forward).
    s.grid.set(28, 18, TileKind::Wall);
    s.grid.set(29, 18, TileKind::Wall);
    s.actors[0].footprint = Footprint::new(28, 21, 2, 2);

    // First step moves player into (28, 20) and yields Captain behind them to (28, 22)
    let evs = step_action(&mut s, &reg, PlayerAction::Move { dx: 0, dy: -1 });
    assert!(
        !evs.iter().any(|e| matches!(e, GameEvent::Info { message, .. } if message == "Path blocked.")),
        "bumping pacified Captain must not fail with Path blocked"
    );
    assert_eq!(s.actors[0].footprint, Footprint::new(28, 20, 2, 2));
    assert!(!s.actors[cap_idx].footprint.overlaps(s.actors[0].footprint));
    assert_eq!(s.actors[cap_idx].disposition, Disposition::Pacified);

    // Force direct position swap: 2-tile corridor walled at x=27, x=30, y=18, y=23
    s.actors[cap_idx].footprint = Footprint::new(28, 19, 2, 2);
    s.actors[0].footprint = Footprint::new(28, 21, 2, 2);
    for wy in 18..=23 {
        s.grid.set(27, wy, TileKind::Wall);
        s.grid.set(30, wy, TileKind::Wall);
    }
    s.grid.set(28, 23, TileKind::Wall);
    s.grid.set(29, 23, TileKind::Wall);
    let evs_swap = step_action(&mut s, &reg, PlayerAction::Move { dx: 0, dy: -1 });
    assert!(
        !evs_swap.iter().any(|e| matches!(e, GameEvent::Info { message, .. } if message == "Path blocked.")),
        "direct swap with pinned pacified Captain must succeed"
    );
    assert_eq!(s.actors[0].footprint, Footprint::new(28, 19, 2, 2));
    assert_eq!(s.actors[cap_idx].footprint, Footprint::new(28, 21, 2, 2));
    assert_eq!(s.actors[cap_idx].disposition, Disposition::Pacified);
}

#[test]
fn test_canonical_backstab_eligible_matches_resolution() {
    let reg = load_reg();
    let mut s = GameState::new_dungeon(42, Some("player_sneak_thief"), &reg).unwrap();
    s.grid = TileGrid::new(20, 20, TileKind::Floor);
    let sentry_idx = s.actors.iter().position(|a| a.role == "dungeon_sentry").unwrap();
    let sentry_id = s.actors[sentry_idx].id;
    s.actors[sentry_idx].footprint = Footprint::new(10, 10, 2, 2);
    s.actors[sentry_idx].facing = (0, -1); // facing North
    s.actors[sentry_idx].alert_state = AlertState::Unaware;
    s.actors[0].stealth_active = true;

    // Directly behind (South of sentry) -> eligible and lands backstab
    s.actors[0].footprint = Footprint::new(10, 12, 2, 2);
    assert!(rpg_core::can_backstab_target(&s.actors[0], &s.actors[sentry_idx], &reg));

    // Side-rear diagonal flanking outside front arc (SE corner) -> must match actual resolution
    s.actors[0].footprint = Footprint::new(12, 11, 2, 2);
    let eligible_diag = rpg_core::can_backstab_target(&s.actors[0], &s.actors[sentry_idx], &reg);
    let before = s.telemetry.backstabs_landed;
    let _ = step_action(&mut s, &reg, PlayerAction::Attack { target_id: sentry_id });
    let mut tries = 0;
    while s.telemetry.backstabs_landed == before && tries < 6 && s.actors[0].pending_attack.is_some() {
        let _ = step_action(&mut s, &reg, PlayerAction::Wait);
        tries += 1;
    }
    let landed = s.telemetry.backstabs_landed > before;
    assert_eq!(eligible_diag, landed, "can_backstab_target must match actual backstab resolution");

    // In front of sentry -> never eligible
    let mut s2 = GameState::new_dungeon(42, Some("player_sneak_thief"), &reg).unwrap();
    let si = s2.actors.iter().position(|a| a.role == "dungeon_sentry").unwrap();
    s2.actors[si].footprint = Footprint::new(10, 10, 2, 2);
    s2.actors[si].facing = (0, -1);
    s2.actors[si].alert_state = AlertState::Unaware;
    s2.actors[0].stealth_active = true;
    s2.actors[0].footprint = Footprint::new(10, 8, 2, 2);
    assert!(!rpg_core::can_backstab_target(&s2.actors[0], &s2.actors[si], &reg));
}

#[test]
fn test_player_ambient_light_decoupled_from_tile_shadow() {
    let reg = load_reg();
    let mut s = GameState::new_dungeon(42, Some("player_sneak_thief"), &reg).unwrap();

    // Safe Antechamber spawn [28, 50] is far from braziers [23, 46] and [34, 46] -> unlit shadow
    assert!(
        s.is_footprint_in_shadow(s.actors[0].footprint),
        "Safe Antechamber spawn must evaluate as shadow"
    );

    // Equipping a light-radius accessory must NOT illuminate tiles for stealth purposes
    let lid = s.next_item_id;
    s.next_item_id += 1;
    let lantern = reg.instantiate_by_id(lid, "brass_lantern_charm", None).unwrap();
    s.actors[0]
        .equipment
        .accessories
        .insert(rpg_core::AccessorySlot::Focus, lantern);
    assert!(
        s.is_footprint_in_shadow(s.actors[0].footprint),
        "player ambient light charm must not count as environmental light"
    );

    // Crossroads Watchpost unlit floor must evaluate as shadow
    assert!(s.is_footprint_in_shadow(Footprint::new(28, 39, 2, 2)));

    // Tile right beside Safe Antechamber brazier [23, 46] IS environmentally lit
    assert!(
        !s.is_footprint_in_shadow(Footprint::new(24, 46, 2, 2)),
        "standing beside a lit brazier must evaluate as lit"
    );
}

#[test]
fn test_repeated_nearby_stealth_steps_cross_noise_threshold() {
    let reg = load_reg();
    let mut s = GameState::new_dungeon(42, Some("player_sneak_thief"), &reg).unwrap();
    s.grid = TileGrid::new(30, 30, TileKind::Floor);
    let si = s.actors.iter().position(|a| a.role == "dungeon_sentry").unwrap();
    for (idx, a) in s.actors.iter_mut().enumerate() {
        if idx != 0 && idx != si {
            a.hp = 0;
        }
    }
    s.actors[si].footprint = Footprint::new(16, 14, 2, 2);
    s.actors[si].facing = (1, 0); // facing East, away from player to the West
    s.actors[si].alert_state = AlertState::Unaware;
    s.actors[si].perception_skill = 42; // turn threshold = 41
    s.actors[si].noise_awareness = 0;
    s.actors[0].stealth_active = true;
    s.actors[0].footprint = Footprint::new(12, 14, 2, 2);

    // Repeated stealth shuffling right behind the sentry accumulates awareness past 41 instead of decaying away
    let mut turned = false;
    let mut prev_aw = 0u32;
    for i in 0..32 {
        let dx = if i % 2 == 0 { 1 } else { -1 };
        let _ = step_action(&mut s, &reg, PlayerAction::Move { dx, dy: 0 });
        assert!(
            s.actors[si].alert_state == AlertState::Suspicious || s.actors[si].noise_awareness >= prev_aw,
            "continuous nearby noise must not decay away between consecutive steps"
        );
        prev_aw = s.actors[si].noise_awareness;
        if s.actors[si].alert_state == AlertState::Suspicious {
            turned = true;
            break;
        }
    }
    assert!(
        turned,
        "repeated nearby stealth steps must accumulate noise_awareness past threshold and turn guard (awareness={})",
        s.actors[si].noise_awareness
    );
    assert_eq!(s.actors[si].facing.0, -1, "guard must turn toward sound source to the West");
}

#[test]
fn test_smash_door_reach_parity_and_broken_state() {
    let reg = load_reg();
    let mut s = GameState::new_dungeon(42, Some("player_murder_hobo"), &reg).unwrap();
    s.actors[0].footprint = Footprint::new(17, 38, 2, 2); // 1 tile gap (edge_distance == 2) from Cloister Lock Door (15, 38..=39)

    // With default reach-1 weapon, smashing from dist 2 must reject cleanly with 0 damage
    let w_reach = s.actors[0].weapon_reach(&reg);
    let hp_before = s.doors.get(&2).unwrap().hp;
    if w_reach <= 1 {
        let evs_far = step_action(&mut s, &reg, PlayerAction::SmashDoor { door_id: Some(2) });
        assert_eq!(s.doors.get(&2).unwrap().hp, hp_before, "out-of-reach smash must deal 0 dmg");
        assert!(evs_far.iter().any(|e| matches!(e, GameEvent::Info { message, .. } if message.contains("out of reach"))));
    }

    // Equip a reach-2 weapon and verify smashing from edge_distance == 2 deals damage cleanly
    let wid = s.next_item_id;
    s.next_item_id += 1;
    let reach2_id = reg
        .weapons
        .values()
        .find(|w| !w.is_ranged && w.reach_tiles >= 2)
        .map(|w| w.id.clone())
        .expect("registry should have a reach >= 2 melee weapon");
    let reach2_inst = reg.instantiate_by_id(wid, &reach2_id, None).unwrap();
    s.actors[0].equipment.main_hand = Some(reach2_inst);
    s.actors[0].equipment.off_hand = None;
    let evs_r2 = step_action(&mut s, &reg, PlayerAction::SmashDoor { door_id: Some(2) });
    assert!(
        s.doors.get(&2).unwrap().hp < hp_before,
        "reach-2 weapon must damage locked door from distance 2"
    );
    assert!(evs_r2.iter().any(|e| matches!(e, GameEvent::DoorDamaged { door_id: 2, .. })));

    // Keep smashing until destroyed (0 HP): must mark broken, clear both doorway tiles, and NOT emit DoorToggled
    let mut emitted_toggled = false;
    let mut emitted_broken = false;
    for _ in 0..10 {
        if s.doors.get(&2).unwrap().broken {
            break;
        }
        let evs = step_action(&mut s, &reg, PlayerAction::SmashDoor { door_id: Some(2) });
        if evs.iter().any(|e| matches!(e, GameEvent::DoorToggled { door_id: 2, .. })) {
            emitted_toggled = true;
        }
        if evs.iter().any(|e| matches!(e, GameEvent::DoorDamaged { door_id: 2, broken: true, .. })) {
            emitted_broken = true;
        }
    }
    assert!(s.doors.get(&2).unwrap().broken, "door must reach broken state");
    assert_eq!(s.doors.get(&2).unwrap().hp, 0);
    assert!(emitted_broken, "must emit DoorDamaged {{ broken: true }}");
    assert!(!emitted_toggled, "smashing a door apart must not emit DoorToggled (DOOR OPENED)");
    for &(tx, ty) in &s.grid.door_tiles(2) {
        assert!(s.grid.get(tx, ty).unwrap().is_passable_for(2, 2));
    }
}

#[test]
fn test_captain_post_unbar_dialogue_and_pacified_skirmisher_talk() {
    let reg = load_reg();
    let mut s = GameState::new_dungeon(42, Some("player_pacifist"), &reg).unwrap();
    s.world_flags.insert("learned_watchword".into());

    let cap_id = s.actors.iter().find(|a| a.role == "dungeon_captain").unwrap().id;
    let cap_fp = s.actors.iter().find(|a| a.id == cap_id).unwrap().footprint;
    s.actors[0].footprint = Footprint::new(cap_fp.x, cap_fp.y + 3, 2, 2);

    // First parley unbars Iron Garrison Gate and sets garrison_gate_unbarred flag
    step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: cap_id });
    step_action(
        &mut s,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "cap_persuade_watchword".into(),
        },
    );
    let dlg = reg.dialogues.get("vault_captain_parley").unwrap();
    let pac_node = dlg.find_node("cap_pacified").unwrap();
    assert!(!pac_node.text.contains("Gate #5"), "must not leak raw Gate #5 ID");
    assert!(pac_node.text.contains("Iron Garrison Gate"));
    assert!(s.world_flags.contains("garrison_gate_unbarred"));

    // Speaking to Captain again delivers post-unbar line instead of repeating cap_parley
    let _ = step_action(&mut s, &reg, PlayerAction::CloseDialogue);
    let re_evs = step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: cap_id });
    assert!(re_evs.iter().any(|e| matches!(
        e,
        GameEvent::DialogueStarted { node_id, .. } if node_id == "cap_post_unbar"
    )));

    // Talking to a pacified Bandit Skirmisher returns clean pacified message, not "No one to speak with."
    let skirm_id = s.actors.iter().find(|a| a.role == "skirmisher").unwrap().id;
    let skirm_fp = s.actors.iter().find(|a| a.id == skirm_id).unwrap().footprint;
    s.actors[0].footprint = Footprint::new(skirm_fp.x, skirm_fp.y + 2, 2, 2);
    let sk_evs = step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: skirm_id });
    assert!(
        !sk_evs.iter().any(|e| matches!(e, GameEvent::Info { message, .. } if message.contains("No one to speak with"))),
        "pacified skirmisher talk must not say 'No one to speak with.'"
    );
    assert!(
        sk_evs.iter().any(|e| matches!(e, GameEvent::Info { message, .. } if message.contains("stood down"))),
        "expected pacified response for skirmisher, got {sk_evs:?}"
    );
}
