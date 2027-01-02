use std::collections::BTreeSet;
use std::path::PathBuf;

use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use rpg_core::actor::{Actor, Disposition};
use rpg_core::combat::{
    defender_poise, resolve_attack_with_mult, roll_defense_for_attack_at, roll_interrupt,
    DefenseResult,
};
use rpg_core::fov::compute_footprint_fov;
use rpg_core::grid::{Footprint, TileGrid, TileKind};
use rpg_core::items::{ContentRegistry, HitZone, SkillKind};
use rpg_core::{
    state_hash, step_action, GameEvent, GameState, PaperdollSlot, PlayerAction, ZoneId,
};

fn data_dir() -> PathBuf {
    let local = PathBuf::from("data");
    if local.is_dir() {
        return local;
    }
    PathBuf::from("../data")
}

fn load_reg() -> ContentRegistry {
    ContentRegistry::load_from_dir(&data_dir()).expect("load data/*.toml")
}

fn count_all_items(s: &GameState) -> BTreeSet<u64> {
    let mut set = BTreeSet::new();
    for g in &s.ground_items {
        assert!(set.insert(g.item.instance_id));
    }
    for a in &s.actors {
        for it in a.equipment.all_items() {
            assert!(set.insert(it.instance_id));
        }
        for it in a.inventory.iter_items() {
            assert!(set.insert(it.instance_id));
        }
    }
    set
}

fn find_open_rect(grid: &TileGrid, w: i32, h: i32) -> (i32, i32) {
    let gw = grid.width as i32;
    let gh = grid.height as i32;
    for y in 1..(gh - h) {
        for x in 1..(gw - w) {
            if grid.can_place_footprint(Footprint::new(x, y, w as u32, h as u32)) {
                return (x, y);
            }
        }
    }
    panic!("no open {w}x{h} floor rect in grid");
}

/// Builds a clean walled 40x30 open arena with `frontier_mercenary` as the player (id 1)
/// plus optional extra actors spawned from `data/creatures.toml`.
fn make_arena(seed: u64, reg: &ContentRegistry, extras: &[(&str, i32, i32)]) -> GameState {
    let mut state = GameState::new_dungeon(seed, Some("fighter"), reg).unwrap();
    let w = 40u32;
    let h = 30u32;
    let mut grid = TileGrid::new(w, h, TileKind::Floor);
    for x in 0..w as i32 {
        grid.set(x, 0, TileKind::Wall);
        grid.set(x, h as i32 - 1, TileKind::Wall);
    }
    for y in 0..h as i32 {
        grid.set(0, y, TileKind::Wall);
        grid.set(w as i32 - 1, y, TileKind::Wall);
    }
    state.grid = grid;
    state.explored = vec![false; (w * h) as usize];
    state.visible = vec![false; (w * h) as usize];
    state.ground_items.clear();
    state.doors.clear();
    state.props.clear();
    state.actors.clear();

    let mut next_item_id = 1u64;
    let player_def = reg.first_creature_by_role("player").unwrap();
    let player =
        Actor::from_creature_def(1, player_def, 10, 12, &mut next_item_id, reg).unwrap();
    state.actors.push(player);

    let mut next_actor_id = 2u64;
    for &(def_id, x, y) in extras {
        let cdef = reg
            .creatures
            .get(def_id)
            .unwrap_or_else(|| panic!("unknown creature def {def_id}"));
        let mut actor =
            Actor::from_creature_def(next_actor_id, cdef, x, y, &mut next_item_id, reg).unwrap();
        if actor.faction != "player" && actor.faction != "neutral" && actor.faction != "village" {
            actor.disposition = Disposition::Hostile;
        }
        next_actor_id += 1;
        state.actors.push(actor);
    }

    state.next_item_id = next_item_id;
    state.next_actor_id = next_actor_id;
    state.recompute_fov();
    state
}

#[test]
fn test_content_registry_loads_all_toml() {
    let reg = load_reg();
    assert!(reg.materials.len() >= 8);
    assert!(reg.armour.len() >= 15);
    assert!(reg.weapons.len() >= 6);
    assert!(reg.consumables.len() >= 2);
    assert!(reg.stances.len() >= 3);
    assert!(reg.creatures.len() >= 5);
}

#[test]
fn test_deterministic_replay_and_state_hash() {
    let reg = load_reg();
    let mut s1 = GameState::new_dungeon(1337, Some("fighter"), &reg).unwrap();
    let mut s2 = GameState::new_dungeon(1337, Some("fighter"), &reg).unwrap();
    assert_eq!(state_hash(&s1), state_hash(&s2));

    let script = vec![
        PlayerAction::Move { dx: 1, dy: 0 },
        PlayerAction::Move { dx: 1, dy: 0 },
        PlayerAction::PickupNearby,
        PlayerAction::Wait,
        PlayerAction::Move { dx: 0, dy: -1 },
    ];
    for act in script {
        let ev1 = step_action(&mut s1, &reg, act.clone());
        let ev2 = step_action(&mut s2, &reg, act);
        assert_eq!(state_hash(&s1), state_hash(&s2));
        assert_eq!(format!("{ev1:?}"), format!("{ev2:?}"));
    }

    let s3 = GameState::new_dungeon(9999, Some("fighter"), &reg).unwrap();
    assert_ne!(state_hash(&s1), state_hash(&s3));
}

#[test]
fn test_single_slot_composite_slash_pierce_blunt_and_bleed() {
    let reg = load_reg();
    let player_def = reg.first_creature_by_role("player").unwrap();

    let make_defender = |armour_ids: &[&str]| -> Actor {
        let mut next_id = 100u64;
        let mut def_actor =
            Actor::from_creature_def(2, player_def, 10, 10, &mut next_id, &reg).unwrap();
        def_actor.facing = (-1, 0);
        def_actor.equipment.take_all_items();
        for &aid in armour_ids {
            next_id += 1;
            let inst = reg.instantiate_armour(next_id, aid, None).unwrap();
            def_actor.equipment.equip_item(inst, None, &reg).unwrap();
        }
        def_actor
    };

    let mut next_id = 1u64;
    let attacker = Actor::from_creature_def(1, player_def, 8, 10, &mut next_id, &reg).unwrap();
    let sword = reg.weapons.get("arming_sword").unwrap();
    let hammer = reg.weapons.get("raven_warhammer").unwrap();
    let dagger = reg.weapons.get("rondel_dagger").unwrap();
    let balanced = reg.stances.get("balanced").unwrap();
    let gap_seeker = reg.stances.get("gap_seeker").unwrap();

    // 1. Slash against a single Steel Cuirass is strongly mitigated vs unarmoured
    let mut rng = ChaCha8Rng::seed_from_u64(77);
    let mut def = make_defender(&["steel_cuirass"]);
    let out = resolve_attack_with_mult(
        &attacker,
        &mut def,
        sword,
        Some(balanced),
        None,
        false,
        DefenseResult::Open,
        None,
        1.0,
        &reg,
        &mut rng,
    );
    assert_eq!(out.hit_zone, HitZone::Torso);
    let unarmoured_est = sword.slash_dmg + sword.pierce_dmg + sword.blunt_dmg;
    assert!(out.total_damage * 2 < unarmoured_est);

    // 2. Blunt through rigid Plate transmits shock inward; a padded gambeson cushions it entirely
    let mut rng1 = ChaCha8Rng::seed_from_u64(123);
    let mut rng2 = ChaCha8Rng::seed_from_u64(123);
    let mut d_plate = make_defender(&["steel_cuirass"]);
    let o1 = resolve_attack_with_mult(
        &attacker,
        &mut d_plate,
        hammer,
        Some(balanced),
        None,
        false,
        DefenseResult::Open,
        None,
        1.0,
        &reg,
        &mut rng1,
    );
    let mut d_padded = make_defender(&["linen_gambeson"]);
    let o2 = resolve_attack_with_mult(
        &attacker,
        &mut d_padded,
        hammer,
        Some(balanced),
        None,
        false,
        DefenseResult::Open,
        None,
        1.0,
        &reg,
        &mut rng2,
    );
    assert!(o1.shock_damage > 0);
    assert_eq!(o2.shock_damage, 0);

    // 3. Gap-Seeker Pierce bypasses full-body Plate far more effectively than Balanced
    let full_plate = [
        "kettle_helm",
        "steel_cuirass",
        "plate_gauntlets",
        "steel_greaves",
        "sabatons",
    ];
    let mut r_bal = ChaCha8Rng::seed_from_u64(555);
    let mut r_gap = ChaCha8Rng::seed_from_u64(555);
    let mut d1 = make_defender(&full_plate);
    let o_bal = resolve_attack_with_mult(
        &attacker,
        &mut d1,
        dagger,
        Some(balanced),
        None,
        false,
        DefenseResult::Open,
        None,
        1.0,
        &reg,
        &mut r_bal,
    );
    let mut d2 = make_defender(&full_plate);
    let o_gap = resolve_attack_with_mult(
        &attacker,
        &mut d2,
        dagger,
        Some(gap_seeker),
        None,
        false,
        DefenseResult::Open,
        None,
        1.0,
        &reg,
        &mut r_gap,
    );
    assert!(o_gap.armour.as_ref().is_some_and(|a| a.gap_bypassed));
    assert!(
        o_gap.total_damage > o_bal.total_damage,
        "Gap-Seeker ({}) should deal more damage through plate than Balanced ({})",
        o_gap.total_damage,
        o_bal.total_damage
    );

    // 4. Unarmoured flesh slash applies Bleeding; rear attack gets Rear Flank
    let mut unarmoured = make_defender(&[]);
    unarmoured.facing = (1, 0); // Attacker is West (8,10), defender at (10,10) facing East (+1,0) -> rear
    let mut r_bleed = ChaCha8Rng::seed_from_u64(99);
    let o_bleed = resolve_attack_with_mult(
        &attacker,
        &mut unarmoured,
        sword,
        Some(balanced),
        None,
        false,
        DefenseResult::Open,
        None,
        1.0,
        &reg,
        &mut r_bleed,
    );
    assert!(o_bleed.bleed_applied > 0);
    assert!(o_bleed.notes.iter().any(|n| n == "Rear Flank"));
}

#[test]
fn test_multitile_grate_clearance_and_four_sided_reach() {
    let mut grid = TileGrid::new(30, 20, TileKind::Floor);
    // Wall dividing west/east with a 1x1 grate at (10, 5) and a 2-tile LinkedDoor at (10, 12..=13)
    for y in 0..20 {
        grid.set(10, y, TileKind::Wall);
    }
    grid.set(10, 5, TileKind::Grate1x1);
    grid.set(
        10,
        12,
        TileKind::LinkedDoor {
            door_id: 3,
            open: false,
        },
    );
    grid.set(
        10,
        13,
        TileKind::LinkedDoor {
            door_id: 3,
            open: false,
        },
    );

    // 1x1 grate at (10, 5): only 1x1 fits
    assert!(grid.can_place_footprint(Footprint::new(10, 5, 1, 1)));
    assert!(!grid.can_place_footprint(Footprint::new(10, 5, 2, 2)));
    assert!(!grid.can_place_footprint(Footprint::new(9, 4, 4, 4)));

    // 2-tile LinkedDoor #3 at x=10, y=12..=13: 2x2 player fits when open, 4x4 Ogre cannot!
    grid.toggle_linked_door(3, &[]).unwrap();
    assert!(grid.can_place_footprint(Footprint::new(9, 12, 2, 2)));
    assert!(!grid.can_place_footprint(Footprint::new(8, 11, 4, 4)));

    // 4-sided edge-to-edge Chebyshev distance around a 4x4 Ogre at (20, 10)
    let ogre = Footprint::new(20, 10, 4, 4); // x:20..=23, y:10..=13
    assert_eq!(Footprint::new(18, 11, 2, 2).edge_distance(ogre), 1); // West side
    assert_eq!(Footprint::new(24, 11, 2, 2).edge_distance(ogre), 1); // East side
    assert_eq!(Footprint::new(21, 8, 2, 2).edge_distance(ogre), 1); // North side
    assert_eq!(Footprint::new(21, 14, 2, 2).edge_distance(ogre), 1); // South side
}

#[test]
fn test_doorway_auto_nudge() {
    let mut grid = TileGrid::new(10, 10, TileKind::Floor);
    for y in 0..10 {
        grid.set(5, y, TileKind::Wall);
    }
    grid.set(5, 4, TileKind::Floor);
    grid.set(5, 5, TileKind::Floor);

    let fp = Footprint::new(3, 3, 2, 2);
    let nudged = grid.try_auto_nudge(fp, 1, 0, |_| true);
    assert_eq!(nudged, Some(Footprint::new(4, 4, 2, 2)));
}

#[test]
fn test_linked_door_atomic_toggle_and_crush_prevention() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("fighter"), &reg).unwrap();

    // Find any closed multi-tile LinkedDoor in the generated dungeon
    let mut door_tiles: Vec<(u32, Vec<(i32, i32)>)> = Vec::new();
    for y in 0..state.grid.height as i32 {
        for x in 0..state.grid.width as i32 {
            if let Some(TileKind::LinkedDoor {
                door_id,
                open: false,
            }) = state.grid.get(x, y)
            {
                if let Some(entry) = door_tiles.iter_mut().find(|(id, _)| *id == door_id) {
                    entry.1.push((x, y));
                } else {
                    door_tiles.push((door_id, vec![(x, y)]));
                }
            }
        }
    }
    let (door_id, tiles) = door_tiles
        .into_iter()
        .find(|(_, ts)| ts.len() >= 2)
        .expect("dungeon should have at least one closed multi-tile LinkedDoor");

    state.grid.toggle_linked_door(door_id, &[]).unwrap();
    for &(tx, ty) in &tiles {
        assert_eq!(
            state.grid.get(tx, ty),
            Some(TileKind::LinkedDoor {
                door_id,
                open: true
            })
        );
    }

    let (bx, by) = tiles[0];
    let blocker = Footprint::new(bx, by, 2, 2);
    assert!(state.grid.toggle_linked_door(door_id, &[blocker]).is_err());
}

#[test]
fn test_telegraphed_sweep_hit_and_dodge() {
    let reg = load_reg();

    let setup_ogre_duel = || -> GameState {
        let mut s = make_arena(42, &reg, &[("dungeon_warlord", 20, 11)]);
        s.actors[0].footprint = Footprint::new(17, 12, 2, 2);
        s.recompute_fov();
        for _ in 0..5 {
            step_action(&mut s, &reg, PlayerAction::Wait);
            if s.actors.iter().any(|a| a.telegraph.is_some()) {
                break;
            }
        }
        s
    };

    let mut stay_state = setup_ogre_duel();
    assert!(stay_state.actors.iter().any(|a| a.telegraph.is_some()));

    let hp_before = stay_state.player().unwrap().hp;
    let mut stay_events = Vec::new();
    for _ in 0..6 {
        stay_events.extend(step_action(&mut stay_state, &reg, PlayerAction::Wait));
        if stay_events
            .iter()
            .any(|e| matches!(e, GameEvent::TelegraphExecuted { .. }))
        {
            break;
        }
    }
    let hp_after = stay_state.player().unwrap().hp;
    assert!(
        stay_events
            .iter()
            .any(|e| matches!(e, GameEvent::TelegraphExecuted { hits, .. } if *hits > 0))
            || hp_after < hp_before
    );

    let mut dodge_state = setup_ogre_duel();
    let hp_dodge_before = dodge_state.player().unwrap().hp;
    let mut dodge_events = Vec::new();
    for _ in 0..3 {
        dodge_events.extend(step_action(
            &mut dodge_state,
            &reg,
            PlayerAction::Move { dx: -1, dy: 0 },
        ));
        if dodge_events
            .iter()
            .any(|e| matches!(e, GameEvent::TelegraphExecuted { .. }))
        {
            break;
        }
    }
    for _ in 0..6 {
        if dodge_events
            .iter()
            .any(|e| matches!(e, GameEvent::TelegraphExecuted { .. }))
        {
            break;
        }
        dodge_events.extend(step_action(&mut dodge_state, &reg, PlayerAction::Wait));
    }
    assert!(
        dodge_events
            .iter()
            .any(|e| matches!(e, GameEvent::TelegraphExecuted { hits: 0, .. })),
        "Expected TelegraphExecuted with hits: 0, got: {dodge_events:?}"
    );
    assert_eq!(dodge_state.player().unwrap().hp, hp_dodge_before);
}

#[test]
fn test_bandit_captain_loot_drop_equip_and_conservation() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("fighter"), &reg).unwrap();
    // Start fighter in unarmoured torso so equipping the Captain's dropped Plate is a true upgrade
    // (previously this test passed accidentally when the Captain's gate key was a stat ring).
    state.actors[0].equipment.armour.remove(&HitZone::Torso);
    let initial_ids = count_all_items(&state);

    // Move player next to Ironcrown Captain on an open strip and defeat him
    let cap_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_captain")
        .unwrap()
        .id;
    for a in &mut state.actors {
        if !a.is_player && a.id != cap_id {
            a.hp = 0;
        }
    }
    let (ox, oy) = find_open_rect(&state.grid, 6, 4);
    state.actors[0].footprint = Footprint::new(ox, oy, 2, 2);
    if let Some(cap) = state.actors.iter_mut().find(|a| a.id == cap_id) {
        cap.footprint = Footprint::new(ox + 2, oy, 2, 2);
        cap.disposition = Disposition::Hostile;
        cap.hp = 1;
        cap.facing = (1, 0);
    }
    state.recompute_fov();

    let evs = step_action(
        &mut state,
        &reg,
        PlayerAction::Attack { target_id: cap_id },
    );
    assert!(evs.iter().any(|e| matches!(
        e,
        GameEvent::ActorDied { actor_id, dropped_count, .. }
            if *actor_id == cap_id && *dropped_count >= 5
    )));
    assert_eq!(count_all_items(&state), initial_ids);

    // Step next to captain's corpse, pick up and equip dropped Plate
    state.actors[0].footprint = Footprint::new(ox + 1, oy, 2, 2);
    let torso_slash_before = state
        .player()
        .unwrap()
        .equipment
        .zone_summary(HitZone::Torso, &reg)
        .slash_res;
    step_action(&mut state, &reg, PlayerAction::PickupNearby);
    assert_eq!(count_all_items(&state), initial_ids);

    let inv_ids: Vec<u64> = state
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .map(|i| i.instance_id)
        .collect();
    for iid in inv_ids {
        step_action(
            &mut state,
            &reg,
            PlayerAction::EquipItemToSlot {
                item_id: iid,
                target_slot: None,
            },
        );
        assert_eq!(count_all_items(&state), initial_ids);
    }

    let torso_slash_after = state
        .player()
        .unwrap()
        .equipment
        .zone_summary(HitZone::Torso, &reg)
        .slash_res;
    assert!(
        torso_slash_after > torso_slash_before,
        "Equipping Captain's Plate should increase Torso slash protection ({torso_slash_before} -> {torso_slash_after})"
    );
}

#[test]
fn test_footprint_union_fov() {
    let mut grid = TileGrid::new(15, 15, TileKind::Floor);
    grid.set(7, 5, TileKind::Wall);
    let fp = Footprint::new(5, 5, 2, 2);
    let vis = compute_footprint_fov(&grid, fp, 8);
    assert!(vis[grid.idx(8, 6).unwrap()]);
}

#[test]
fn test_rat_attack_resolves_before_a_committed_heavy_swing() {
    let reg = load_reg();
    let mut state = make_arena(42, &reg, &[("plague_rat", 10, 11)]);
    // Equip heavy Warhammer
    let hammer_id = player_pack_id(&state, "raven_warhammer");
    step_action(
        &mut state,
        &reg,
        PlayerAction::EquipItemToSlot {
            item_id: hammer_id,
            target_slot: Some(PaperdollSlot::MainHand),
        },
    );
    let rat_id = state.actors.iter().find(|a| a.role == "vermin").unwrap().id;
    if let Some(rat) = state.actors.iter_mut().find(|a| a.id == rat_id) {
        rat.footprint = Footprint::new(10, 11, 1, 1);
        rat.hp = 80;
        rat.next_act_tick = state.world_tick;
    }

    let events = step_action(
        &mut state,
        &reg,
        PlayerAction::Attack { target_id: rat_id },
    );
    assert!(events.iter().any(|e| matches!(
        e,
        GameEvent::AttackStarted { attacker_id, .. } if *attacker_id == rat_id
    )));
    let impact_tick = |actor_id| {
        events.iter().find_map(|event| match event {
            GameEvent::AttackStarted {
                attacker_id,
                impact_tick,
                ..
            } if *attacker_id == actor_id => Some(*impact_tick),
            _ => None,
        })
    };
    let player_impact = impact_tick(state.player().unwrap().id).unwrap();
    let rat_impact = impact_tick(rat_id).unwrap();
    assert!(
        rat_impact < player_impact,
        "Rat should threaten an earlier impact than the heavy swing"
    );
    assert!(
        state.world_tick >= rat_impact,
        "the world should continue through the rat's attack instead of pausing for a choice"
    );
    assert!(events.iter().any(|e| matches!(
        e,
        GameEvent::AttackResolved { attacker_id, .. } if *attacker_id == rat_id
    )));
}

#[test]
fn test_agile_player_multi_action_advantage_over_ogre() {
    let reg = load_reg();
    let mut state = make_arena(42, &reg, &[("dungeon_warlord", 13, 11)]);
    // Equip fast Rondel Dagger
    let dagger_id = player_pack_id(&state, "rondel_dagger");
    step_action(
        &mut state,
        &reg,
        PlayerAction::EquipItemToSlot {
            item_id: dagger_id,
            target_slot: Some(PaperdollSlot::MainHand),
        },
    );
    let ogre_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_warlord")
        .unwrap()
        .id;
    state.actors[0].footprint = Footprint::new(11, 12, 2, 2);
    if let Some(ogre) = state.actors.iter_mut().find(|a| a.id == ogre_id) {
        ogre.hp = 500;
        ogre.telegraph = None;
        ogre.next_act_tick = state.world_tick;
    }

    // Trigger Ogre wind-up via Wait, then count how many dagger attacks player lands before Ogre executes
    step_action(&mut state, &reg, PlayerAction::Wait);
    let mut player_attacks = 0;
    for _ in 0..6 {
        let evs = step_action(
            &mut state,
            &reg,
            PlayerAction::Attack { target_id: ogre_id },
        );
        player_attacks += evs
            .iter()
            .filter(
                |e| matches!(e, GameEvent::AttackResolved { attacker_id, .. } if *attacker_id == 1),
            )
            .count();
        if evs
            .iter()
            .any(|e| matches!(e, GameEvent::TelegraphExecuted { .. }))
        {
            break;
        }
    }
    assert!(
        player_attacks >= 2,
        "Agile dagger player should land >= 2 attacks during a single Ogre swing cycle, got {player_attacks}"
    );
}

#[test]
fn test_encumbrance_and_stance_speed_scaling() {
    let reg = load_reg();
    let mut state = make_arena(42, &reg, &[]);
    let base_spd = state.player().unwrap().effective_speed(&reg);
    let base_atk = state.player().unwrap().attack_ticks(&reg);
    let base_mov = state.player().unwrap().move_ticks(1, 0, false, &reg);

    // Equip heavy Plate pieces across distinct body zones
    for aid in ["steel_cuirass", "kettle_helm", "steel_greaves"] {
        let iid = state.next_item_id;
        state.next_item_id += 1;
        let inst = reg.instantiate_armour(iid, aid, None).unwrap();
        state.actors[0]
            .inventory
            .auto_place_item(inst, &reg)
            .unwrap();
        step_action(
            &mut state,
            &reg,
            PlayerAction::EquipItemToSlot {
                item_id: iid,
                target_slot: None,
            },
        );
    }

    let heavy_spd = state.player().unwrap().effective_speed(&reg);
    let heavy_atk = state.player().unwrap().attack_ticks(&reg);
    let heavy_mov = state.player().unwrap().move_ticks(1, 0, false, &reg);
    assert!(heavy_spd < base_spd);
    assert!(heavy_atk > base_atk);
    assert!(heavy_mov > base_mov);
}

#[test]
fn test_tick_accurate_bleed_and_telegraph_schedule() {
    let reg = load_reg();
    // Place enemies far away so they don't attack the player while waiting
    let mut state = make_arena(
        42,
        &reg,
        &[("plague_rat", 30, 5), ("dungeon_warlord", 30, 20)],
    );

    let rat_idx = state
        .actors
        .iter()
        .position(|a| a.role == "vermin")
        .unwrap();
    let ogre_idx = state
        .actors
        .iter()
        .position(|a| a.role == "dungeon_warlord")
        .unwrap();
    state.actors[rat_idx].bleed_turns = 3;
    state.actors[ogre_idx].bleed_turns = 3;
    let rat_hp0 = state.actors[rat_idx].hp;
    let ogre_hp0 = state.actors[ogre_idx].hp;

    for _ in 0..20 {
        if state.world_tick >= 300 {
            break;
        }
        step_action(&mut state, &reg, PlayerAction::Wait);
    }
    assert!(
        state.world_tick >= 300 && state.world_tick < 400,
        "Expected world_tick in [300, 400), got {}",
        state.world_tick
    );
    assert_eq!(rat_hp0 - state.actors[rat_idx].hp, 3);
    assert_eq!(ogre_hp0 - state.actors[ogre_idx].hp, 3);
    assert_eq!(state.actors[rat_idx].bleed_turns, 0);
    assert_eq!(state.actors[ogre_idx].bleed_turns, 0);
}

#[test]
fn test_unseen_creature_bone_derived_anatomy() {
    use rpg_core::items::CreatureDef;
    use rpg_core::EquipSocket;

    let reg = load_reg();
    let inline_toml = r##"
id = "procedural_goblin_raider"
name = "Ironcrown Goblin Raider"
role = "procedural_test"
faction = "monsters"
footprint_w = 2
footprint_h = 2
max_hp = 45
max_stamina = 60
base_speed = 104
base_move_ticks = 52
base_attack_ticks = 88
vision_radius = 12
ai_archetype = "TacticalSoldier"
default_stance = "balanced"
main_hand = "battle_axe"
equipped_armour = ["steel_cuirass", "padded_gloves"]
inventory_items = []
color_hex = "#849952"
model_id = "goblin"
model_scale = 1.0
"##;
    let cdef: CreatureDef = toml::from_str(inline_toml).expect("parse unseen creature");
    let mut next_id = 500u64;
    let actor = Actor::from_creature_def(99, &cdef, 10, 10, &mut next_id, &reg).unwrap();
    assert_eq!(actor.footprint.w, 2);
    assert_eq!(actor.footprint.h, 2);
    assert!(actor.available_zones.contains(&HitZone::Torso));
    assert!(actor.available_zones.contains(&HitZone::Hands));
    assert!(actor.available_sockets.contains(&EquipSocket::MainHand));
    assert!(actor.available_sockets.contains(&EquipSocket::OffHand));
    assert_eq!(actor.equipment.armour.len(), 2);
}

#[test]
fn test_mid_animation_freeze_and_attack_impact_timing() {
    use rpg_core::actor::ActorActionKind;

    let reg = load_reg();
    let mut state = make_arena(42, &reg, &[("plague_rat", 12, 12)]);
    let enemy_id = state
        .actors
        .iter()
        .find(|a| !a.is_player && a.is_alive())
        .map(|a| a.id)
        .unwrap();
    state.actors[0].next_act_tick = state.world_tick;

    let prev_tick = state.world_tick;
    let evs = step_action(
        &mut state,
        &reg,
        PlayerAction::Attack {
            target_id: enemy_id,
        },
    );

    let atk = evs
        .iter()
        .find_map(|e| match e {
            GameEvent::AttackResolved {
                tick,
                attacker_id,
                duration_ticks,
                impact_tick,
                ..
            } if *attacker_id == state.actors[0].id => Some((*tick, *duration_ticks, *impact_tick)),
            _ => None,
        })
        .expect("Player attack should emit AttackResolved with timing");

    assert_eq!(atk.0, prev_tick);
    assert!(
        atk.1 >= 40,
        "Attack duration should reflect real weapon ticks"
    );
    assert!(
        atk.2 > atk.0 && atk.2 < atk.0 + atk.1,
        "impact_tick must be inside attack span"
    );

    let p = &state.actors[0];
    assert_eq!(p.action_kind, ActorActionKind::Attack);
    assert_eq!(p.action_start_tick, prev_tick);
    assert_eq!(p.action_end_tick, prev_tick + atk.1);
    assert!(p.action_target.is_some());

    for a in state.actors.iter().filter(|a| !a.is_player && a.is_alive()) {
        if a.action_end_tick > a.action_start_tick {
            assert!(
                a.action_end_tick >= state.world_tick,
                "Living enemy {} should not have stale past action_end_tick ({} < {})",
                a.name,
                a.action_end_tick,
                state.world_tick
            );
        }
    }
}

#[test]
fn test_use_consumable_heals_stops_bleed_and_advances_tick() {
    let reg = load_reg();
    let mut state = make_arena(42, &reg, &[]);

    assert!(state
        .player()
        .unwrap()
        .equipment
        .armour
        .get(&HitZone::Legs)
        .is_some_and(|p| p.def_id() == "padded_chausses"));

    let bandage_id = player_pack_id(&state, "linen_bandage");
    let tonic_id = player_pack_id(&state, "apothecary_tonic");

    state.actors[0].hp = 40;
    state.actors[0].bleed_turns = 3;
    state.actors[0].stamina = 30;
    let tick0 = state.world_tick;

    let evs1 = step_action(
        &mut state,
        &reg,
        PlayerAction::UseItem {
            item_id: bandage_id,
        },
    );
    assert!(evs1.iter().any(|e| matches!(
        e,
        GameEvent::ItemUsed {
            instance_id,
            hp_restored: 18,
            bleed_cured: true,
            ..
        } if *instance_id == bandage_id
    )));
    assert_eq!(state.player().unwrap().hp, 58);
    assert_eq!(state.player().unwrap().bleed_turns, 0);
    assert!(state.world_tick > tick0);
    assert!(!state
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .any(|i| i.instance_id == bandage_id));

    state.actors[0].hp = 80;
    let tick1 = state.world_tick;
    let evs2 = step_action(
        &mut state,
        &reg,
        PlayerAction::UseItem { item_id: tonic_id },
    );
    assert!(evs2.iter().any(|e| matches!(
        e,
        GameEvent::ItemUsed {
            instance_id,
            hp_restored: 20,
            stamina_restored: 20,
            bleed_cured: false,
            ..
        } if *instance_id == tonic_id
    )));
    assert_eq!(state.player().unwrap().hp, state.player().unwrap().max_hp);
    assert!(state.world_tick > tick1);
}

#[test]
fn test_rest_safe_recovery_and_hostile_rejection() {
    let reg = load_reg();
    let mut state = make_arena(42, &reg, &[("plague_rat", 14, 12)]);

    state.recompute_fov();
    assert!(!state.can_player_rest());
    let tick_before = state.world_tick;
    let evs_reject = step_action(&mut state, &reg, PlayerAction::Rest);
    assert_eq!(state.world_tick, tick_before);
    assert!(evs_reject.iter().any(|e| matches!(
        e,
        GameEvent::Info { message, .. } if message.contains("Cannot rest with hostiles in sight")
    )));

    // Clear all hostiles -> Rest recovers up to 75% max HP, full stamina, and clears bleed
    for a in &mut state.actors {
        if !a.is_player {
            a.hp = 0;
        }
    }
    state.recompute_fov();
    assert!(state.can_player_rest());
    state.actors[0].hp = 35;
    state.actors[0].stamina = 12;
    state.actors[0].bleed_turns = 2;

    let evs_ok = step_action(&mut state, &reg, PlayerAction::Rest);
    assert!(evs_ok.iter().any(|e| matches!(
        e,
        GameEvent::Rested {
            hp_restored: 40,
            bleed_cured: true,
            duration_ticks: 400,
            ..
        }
    )));
    assert_eq!(state.player().unwrap().hp, 75);
    assert_eq!(
        state.player().unwrap().stamina,
        state.player().unwrap().max_stamina
    );
    assert_eq!(state.player().unwrap().bleed_turns, 0);
    assert_eq!(state.world_tick, tick_before + 400);
}

#[test]
fn test_spatial_inventory_grid_and_drag_drop_conservation() {
    let reg = load_reg();
    let mut state = make_arena(42, &reg, &[]);
    let initial_ids = count_all_items(&state);

    let hammer = state
        .player()
        .unwrap()
        .inventory
        .placements
        .iter()
        .find(|p| p.item.def_id() == "raven_warhammer")
        .unwrap()
        .clone();
    assert_eq!((hammer.w, hammer.h), (2, 3));

    let dagger = state
        .player()
        .unwrap()
        .inventory
        .placements
        .iter()
        .find(|p| p.item.def_id() == "rondel_dagger")
        .unwrap()
        .clone();
    assert_eq!((dagger.w, dagger.h), (1, 2));

    let tick0 = state.world_tick;
    let evs_move = step_action(
        &mut state,
        &reg,
        PlayerAction::MoveInventoryItem {
            item_id: hammer.item.instance_id,
            to_x: 6,
            to_y: 4,
        },
    );
    assert!(!evs_move
        .iter()
        .any(|e| matches!(e, GameEvent::Error { .. })));
    assert_eq!(state.world_tick, tick0);
    let moved_hammer = state
        .player()
        .unwrap()
        .inventory
        .get_item(hammer.item.instance_id)
        .unwrap();
    assert_eq!((moved_hammer.x, moved_hammer.y), (6, 4));

    let evs_swap = step_action(
        &mut state,
        &reg,
        PlayerAction::MoveInventoryItem {
            item_id: dagger.item.instance_id,
            to_x: 6,
            to_y: 4,
        },
    );
    assert!(!evs_swap
        .iter()
        .any(|e| matches!(e, GameEvent::Error { .. })));
    assert_eq!(count_all_items(&state), initial_ids);

    let sword_id = state
        .player()
        .unwrap()
        .equipment
        .main_hand
        .as_ref()
        .unwrap()
        .instance_id;
    step_action(
        &mut state,
        &reg,
        PlayerAction::EquipItemToSlot {
            item_id: hammer.item.instance_id,
            target_slot: Some(PaperdollSlot::MainHand),
        },
    );
    assert_eq!(
        state
            .player()
            .unwrap()
            .equipment
            .main_hand
            .as_ref()
            .unwrap()
            .instance_id,
        hammer.item.instance_id
    );
    assert!(state
        .player()
        .unwrap()
        .inventory
        .get_item(sword_id)
        .is_some());
    assert_eq!(count_all_items(&state), initial_ids);

    let evs_unq = step_action(
        &mut state,
        &reg,
        PlayerAction::UnequipSlotToGrid {
            source_slot: PaperdollSlot::Armour {
                zone: HitZone::Torso,
            },
            to_x: None,
            to_y: None,
        },
    );
    assert!(
        !evs_unq.iter().any(|e| matches!(e, GameEvent::Error { .. })),
        "{evs_unq:?}"
    );
    let gambeson_place = state
        .player()
        .unwrap()
        .inventory
        .placements
        .iter()
        .find(|p| p.item.def_id() == "linen_gambeson")
        .unwrap();
    assert_eq!((gambeson_place.w, gambeson_place.h), (2, 3));
    let gambeson_id = gambeson_place.item.instance_id;

    step_action(
        &mut state,
        &reg,
        PlayerAction::DropEquippedOrPackItem {
            item_id: gambeson_id,
        },
    );
    assert!(state
        .player()
        .unwrap()
        .inventory
        .get_item(gambeson_id)
        .is_none());
    assert!(state
        .ground_items
        .iter()
        .any(|g| g.item.instance_id == gambeson_id));

    step_action(
        &mut state,
        &reg,
        PlayerAction::PickupItemToGrid {
            item_id: gambeson_id,
            to_x: 8,
            to_y: 4,
        },
    );
    let picked = state
        .player()
        .unwrap()
        .inventory
        .get_item(gambeson_id)
        .unwrap();
    assert_eq!((picked.x, picked.y), (8, 4));
    assert_eq!(count_all_items(&state), initial_ids);
}

#[test]
fn test_anatomy_slot_enforcement() {
    use rpg_core::equipment::Equipment;
    use rpg_core::EquipSocket;

    let reg = load_reg();
    let human_def = reg.creatures.get("frontier_mercenary").unwrap();
    let (h_zones, h_sockets) = human_def.resolved_anatomy(&reg);
    assert!(h_zones.contains(&HitZone::Legs));
    assert!(h_zones.contains(&HitZone::Feet));
    assert!(h_sockets.contains(&EquipSocket::MainHand));

    let rat_def = reg.creatures.get("plague_rat").unwrap();
    let (r_zones, r_sockets) = rat_def.resolved_anatomy(&reg);
    assert!(r_zones.is_empty());
    assert!(r_sockets.is_empty());

    let boots = reg.instantiate_armour(9001, "leather_boots", None).unwrap();
    assert!(Equipment::validate_for_anatomy(&boots, None, &h_zones, &h_sockets, &reg).is_ok());
    let err =
        Equipment::validate_for_anatomy(&boots, None, &r_zones, &r_sockets, &reg).unwrap_err();
    assert!(err.contains("anatomy"), "Unexpected error: {err}");
}

#[test]
fn test_all_json_blueprints_validate_in_core() {
    use rpg_core::model_schema::{
        from_json_str, validate_blueprint, validate_item_model, validate_tile_model,
        ItemModelBlueprint, ModelBlueprint, TileModelBlueprint,
    };
    use std::fs;

    let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("data");

    let check_dir = |sub: &str, f: &dyn Fn(&str) -> Result<(), String>| {
        let dir = data_dir.join(sub);
        let mut paths: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
            .collect();
        paths.sort();
        assert!(
            !paths.is_empty(),
            "Expected JSON files in {}",
            dir.display()
        );
        for p in paths {
            let txt = fs::read_to_string(&p).unwrap();
            f(&txt).unwrap_or_else(|e| panic!("Validation failed for {}: {e}", p.display()));
        }
    };

    check_dir("models", &|txt| {
        let bp: ModelBlueprint = from_json_str(txt)?;
        validate_blueprint(&bp)
    });
    check_dir("item_models", &|txt| {
        let bp: ItemModelBlueprint = from_json_str(txt)?;
        validate_item_model(&bp)
    });
    check_dir("tile_models", &|txt| {
        let bp: TileModelBlueprint = from_json_str(txt)?;
        validate_tile_model(&bp)
    });
}

fn player_pack_id(state: &GameState, def_id: &str) -> u64 {
    state
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .find(|i| i.def_id() == def_id)
        .unwrap_or_else(|| panic!("player pack should contain {def_id}"))
        .instance_id
}

fn quiet_state(reg: &ContentRegistry) -> GameState {
    make_arena(42, reg, &[])
}

#[test]
fn test_single_slot_armour_swap_and_zone_summary() {
    use rpg_core::equipment::Equipment;

    let reg = load_reg();
    let mut eq = Equipment::default();
    let cuirass = reg.instantiate_armour(1, "steel_cuirass", None).unwrap();
    let gambeson = reg.instantiate_armour(2, "linen_gambeson", None).unwrap();
    assert!(eq.equip_item(cuirass, None, &reg).unwrap().is_empty());
    let displaced = eq.equip_item(gambeson, None, &reg).unwrap();
    assert_eq!(displaced.len(), 1);
    assert_eq!(displaced[0].def_id(), "steel_cuirass");
    assert_eq!(eq.armour.len(), 1);

    let torso = eq.zone_summary(HitZone::Torso, &reg);
    let gam = reg.armour.get("linen_gambeson").unwrap();
    assert_eq!(torso.blunt_transmission, 0.0);
    assert!(torso.slash_res > 0.0 && torso.slash_res <= gam.base_slash_res * 2.0);
    assert_eq!(torso.item_name.as_deref(), Some("Linen Gambeson"));

    for c in reg.creatures.values() {
        let mut zones = BTreeSet::new();
        for id in &c.equipped_armour {
            assert!(zones.insert(reg.armour[id].zone), "{} doubles a zone", c.id);
        }
    }
}

#[test]
fn test_blunt_transmission_plate_vs_padded_and_gap_seeker_single_piece() {
    let reg = load_reg();
    let player_def = reg.first_creature_by_role("player").unwrap();
    let mut next_id = 1u64;
    let attacker = Actor::from_creature_def(1, player_def, 8, 10, &mut next_id, &reg).unwrap();
    let hammer = reg.weapons.get("raven_warhammer").unwrap();
    let dagger = reg.weapons.get("rondel_dagger").unwrap();
    let balanced = reg.stances.get("balanced").unwrap();
    let gap_seeker = reg.stances.get("gap_seeker").unwrap();

    let dress = |ids: &[&str]| -> Actor {
        let mut nid = 100u64;
        let mut a = Actor::from_creature_def(2, player_def, 10, 10, &mut nid, &reg).unwrap();
        a.equipment.take_all_items();
        for id in ids {
            nid += 1;
            let inst = reg.instantiate_armour(nid, id, None).unwrap();
            a.equipment.equip_item(inst, None, &reg).unwrap();
        }
        a
    };

    let mut rng_p = ChaCha8Rng::seed_from_u64(5);
    let mut rng_m = ChaCha8Rng::seed_from_u64(5);
    let mut rng_g = ChaCha8Rng::seed_from_u64(5);
    let mut d = dress(&["steel_cuirass"]);
    let plate_shock = resolve_attack_with_mult(
        &attacker,
        &mut d,
        hammer,
        Some(balanced),
        None,
        false,
        DefenseResult::Open,
        None,
        1.0,
        &reg,
        &mut rng_p,
    )
    .shock_damage;
    let mut d = dress(&["mail_hauberk"]);
    let mail_shock = resolve_attack_with_mult(
        &attacker,
        &mut d,
        hammer,
        Some(balanced),
        None,
        false,
        DefenseResult::Open,
        None,
        1.0,
        &reg,
        &mut rng_m,
    )
    .shock_damage;
    let mut d = dress(&["linen_gambeson"]);
    let padded_shock = resolve_attack_with_mult(
        &attacker,
        &mut d,
        hammer,
        Some(balanced),
        None,
        false,
        DefenseResult::Open,
        None,
        1.0,
        &reg,
        &mut rng_g,
    )
    .shock_damage;
    assert!(plate_shock > 0);
    assert!(plate_shock > mail_shock);
    assert_eq!(padded_shock, 0);

    let full_plate = [
        "steel_cuirass",
        "kettle_helm",
        "steel_greaves",
        "plate_gauntlets",
        "sabatons",
    ];
    let mut rb = ChaCha8Rng::seed_from_u64(11);
    let mut rg = ChaCha8Rng::seed_from_u64(11);
    let mut d1 = dress(&full_plate);
    d1.facing = (-1, 0);
    let o_bal = resolve_attack_with_mult(
        &attacker,
        &mut d1,
        dagger,
        Some(balanced),
        None,
        false,
        DefenseResult::Open,
        None,
        1.0,
        &reg,
        &mut rb,
    );
    let mut d2 = dress(&full_plate);
    d2.facing = (-1, 0);
    let o_gap = resolve_attack_with_mult(
        &attacker,
        &mut d2,
        dagger,
        Some(gap_seeker),
        None,
        false,
        DefenseResult::Open,
        None,
        1.0,
        &reg,
        &mut rg,
    );
    assert!(o_gap.armour.as_ref().is_some_and(|r| r.gap_bypassed));
    assert!(!o_bal.armour.as_ref().is_some_and(|r| r.gap_bypassed));
    assert!(o_gap.total_damage > o_bal.total_damage);
}

#[test]
fn test_six_accessory_slots_stats_and_unequip_reverts() {
    use rpg_core::equipment::AccessorySlot;

    let reg = load_reg();
    let mut state = quiet_state(&reg);
    let base_hp = state.player().unwrap().max_hp;
    let base_st = state.player().unwrap().max_stamina;
    let base_speed = state.player().unwrap().effective_speed(&reg);
    let base_light = state.player().unwrap().light_radius(&reg);

    assert!(state
        .player()
        .unwrap()
        .equipment
        .accessories
        .get(&AccessorySlot::Cloak)
        .is_some_and(|i| i.def_id() == "traveler_cloak"));

    let grant = |state: &mut GameState, def_id: &str| -> u64 {
        let id = state.next_item_id;
        state.next_item_id += 1;
        let inst = reg.instantiate_by_id(id, def_id, None).unwrap();
        state.actors[0]
            .inventory
            .auto_place_item(inst, &reg)
            .unwrap();
        id
    };
    let equip = |state: &mut GameState, id: u64, slot: PaperdollSlot| {
        let evs = step_action(
            state,
            &reg,
            PlayerAction::EquipItemToSlot {
                item_id: id,
                target_slot: Some(slot),
            },
        );
        assert!(
            !evs.iter().any(|e| matches!(e, GameEvent::Error { .. })),
            "{evs:?}"
        );
    };

    let belt = player_pack_id(&state, "apothecary_belt");
    let sig = player_pack_id(&state, "iron_signet_ring");
    let lantern = player_pack_id(&state, "brass_lantern_charm");
    let band = grant(&mut state, "quicksilver_band");
    let blood = grant(&mut state, "bloodstone_ring");
    let talisman = grant(&mut state, "bone_talisman");
    let reliquary = grant(&mut state, "oath_reliquary");

    equip(
        &mut state,
        belt,
        PaperdollSlot::Accessory {
            slot: AccessorySlot::Belt,
        },
    );
    equip(
        &mut state,
        sig,
        PaperdollSlot::Accessory {
            slot: AccessorySlot::RingLeft,
        },
    );
    equip(
        &mut state,
        band,
        PaperdollSlot::Accessory {
            slot: AccessorySlot::RingRight,
        },
    );
    equip(
        &mut state,
        talisman,
        PaperdollSlot::Accessory {
            slot: AccessorySlot::Neck,
        },
    );
    equip(
        &mut state,
        lantern,
        PaperdollSlot::Accessory {
            slot: AccessorySlot::Focus,
        },
    );

    {
        let p = state.player().unwrap();
        assert_eq!(p.equipment.accessories.len(), 6);
        assert_eq!(p.max_hp, base_hp + 10);
        assert_eq!(p.max_stamina, base_st + 5 + 5);
        assert!(p.effective_speed(&reg) >= base_speed + 6 - 1);
        assert!((p.light_radius(&reg) - (base_light + 2.5)).abs() < 0.01);
        assert_eq!(
            p.equipment.accessory_totals(&reg).consumable_tick_reduction,
            20
        );
    }

    let b1 = player_pack_id(&state, "linen_bandage");
    step_action(&mut state, &reg, PlayerAction::UseItem { item_id: b1 });
    let with_belt = state.last_action_ticks;
    let unq = step_action(
        &mut state,
        &reg,
        PlayerAction::UnequipSlotToGrid {
            source_slot: PaperdollSlot::Accessory {
                slot: AccessorySlot::Belt,
            },
            to_x: None,
            to_y: None,
        },
    );
    assert!(!unq.iter().any(|e| matches!(e, GameEvent::Error { .. })));
    let b2 = player_pack_id(&state, "linen_bandage");
    step_action(&mut state, &reg, PlayerAction::UseItem { item_id: b2 });
    assert!(with_belt < state.last_action_ticks);

    let ring_item = state.player().unwrap().equipment.accessories[&AccessorySlot::RingLeft].clone();
    let p = state.player().unwrap();
    for slot in [AccessorySlot::RingLeft, AccessorySlot::RingRight] {
        assert!(rpg_core::equipment::Equipment::validate_for_anatomy(
            &ring_item,
            Some(PaperdollSlot::Accessory { slot }),
            &p.available_zones,
            &p.available_sockets,
            &reg
        )
        .is_ok());
    }
    assert!(rpg_core::equipment::Equipment::validate_for_anatomy(
        &ring_item,
        Some(PaperdollSlot::Accessory {
            slot: AccessorySlot::Neck
        }),
        &p.available_zones,
        &p.available_sockets,
        &reg
    )
    .is_err());

    equip(
        &mut state,
        blood,
        PaperdollSlot::Accessory {
            slot: AccessorySlot::RingRight,
        },
    );
    equip(
        &mut state,
        reliquary,
        PaperdollSlot::Accessory {
            slot: AccessorySlot::Focus,
        },
    );
    assert_eq!(state.player().unwrap().max_hp, base_hp + 10 + 8);
    assert!(state.player().unwrap().inventory.get_item(band).is_some());
    assert!(state
        .player()
        .unwrap()
        .inventory
        .get_item(lantern)
        .is_some());

    for slot in [
        AccessorySlot::Neck,
        AccessorySlot::RingLeft,
        AccessorySlot::RingRight,
        AccessorySlot::Focus,
    ] {
        step_action(
            &mut state,
            &reg,
            PlayerAction::UnequipSlotToGrid {
                source_slot: PaperdollSlot::Accessory { slot },
                to_x: None,
                to_y: None,
            },
        );
    }
    let p = state.player().unwrap();
    assert_eq!(p.max_hp, base_hp);
    assert_eq!(p.max_stamina, base_st);
    assert_eq!(p.effective_speed(&reg), base_speed);
    assert!((p.light_radius(&reg) - base_light).abs() < 0.01);
}

#[test]
fn test_accessory_bleed_resist_and_global_ward() {
    let reg = load_reg();
    let player_def = reg.first_creature_by_role("player").unwrap();
    let mut next_id = 1u64;
    let attacker = Actor::from_creature_def(1, player_def, 8, 10, &mut next_id, &reg).unwrap();
    let sword = reg.weapons.get("arming_sword").unwrap();
    let balanced = reg.stances.get("balanced").unwrap();

    let dressed = |acc: Option<&str>| -> Actor {
        let mut nid = 100u64;
        let mut a = Actor::from_creature_def(2, player_def, 10, 10, &mut nid, &reg).unwrap();
        a.equipment.take_all_items();
        a.facing = (1, 0);
        if let Some(id) = acc {
            let inst = reg.instantiate_accessory(nid + 1, id).unwrap();
            a.equipment.equip_item(inst, None, &reg).unwrap();
        }
        a
    };

    let mut r1 = ChaCha8Rng::seed_from_u64(3);
    let mut r2 = ChaCha8Rng::seed_from_u64(3);
    let mut d_bare = dressed(None);
    let o_bare = resolve_attack_with_mult(
        &attacker,
        &mut d_bare,
        sword,
        Some(balanced),
        None,
        false,
        DefenseResult::Open,
        None,
        1.0,
        &reg,
        &mut r1,
    );
    let mut d_ward = dressed(Some("silver_ward_amulet"));
    let o_ward = resolve_attack_with_mult(
        &attacker,
        &mut d_ward,
        sword,
        Some(balanced),
        None,
        false,
        DefenseResult::Open,
        None,
        1.0,
        &reg,
        &mut r2,
    );
    assert!(o_bare.bleed_applied > 0);
    assert!(o_ward.bleed_applied < o_bare.bleed_applied);
    assert!(
        o_ward.total_damage < o_bare.total_damage,
        "global ward should shave damage"
    );
}

#[test]
fn test_humanoid_vs_vermin_accessory_anatomy() {
    use rpg_core::equipment::{AccessorySlot, Equipment};
    use rpg_core::EquipSocket;

    let reg = load_reg();
    let (r_zones, r_sockets) = reg.creatures["plague_rat"].resolved_anatomy(&reg);
    let belt = reg.instantiate_accessory(3, "apothecary_belt").unwrap();
    assert!(Equipment::validate_for_anatomy(
        &belt,
        Some(PaperdollSlot::Accessory {
            slot: AccessorySlot::Belt
        }),
        &r_zones,
        &r_sockets,
        &reg
    )
    .is_err());

    let (h_zones, h_sockets) = reg.creatures["frontier_mercenary"].resolved_anatomy(&reg);
    assert_eq!(h_zones, HitZone::ALL.to_vec());
    for s in [
        EquipSocket::Belt,
        EquipSocket::Cloak,
        EquipSocket::Neck,
        EquipSocket::RingLeft,
        EquipSocket::RingRight,
        EquipSocket::Focus,
    ] {
        assert!(h_sockets.contains(&s));
    }
    assert!(Equipment::validate_for_anatomy(
        &belt,
        Some(PaperdollSlot::Accessory {
            slot: AccessorySlot::Belt
        }),
        &h_zones,
        &h_sockets,
        &reg
    )
    .is_ok());
}

#[test]
fn test_accessories_toml_roster_and_belt_model() {
    use rpg_core::items::AccessoryKind;
    use rpg_core::model_schema::{from_json_str, validate_item_model, ItemModelBlueprint};

    let reg = load_reg();
    for kind in [
        AccessoryKind::Cloak,
        AccessoryKind::Neck,
        AccessoryKind::Belt,
        AccessoryKind::Ring,
        AccessoryKind::Focus,
    ] {
        assert!(
            reg.accessories.values().any(|a| a.slot_kind == kind),
            "no accessory for {kind:?}"
        );
    }
    assert!(
        reg.accessories
            .values()
            .filter(|a| a.slot_kind == AccessoryKind::Ring)
            .count()
            >= 3
    );
    for a in reg.accessories.values() {
        if a.slot_kind == AccessoryKind::Belt {
            assert_eq!((a.grid_w, a.grid_h), (2, 1), "{} must be 2x1", a.id);
        }
        if a.slot_kind == AccessoryKind::Cloak {
            assert_eq!((a.grid_w, a.grid_h), (2, 2));
        }
        let icon = a.icon_model_id.as_deref().unwrap_or(&a.silhouette);
        let path = data_dir().join("item_models").join(format!("{icon}.json"));
        let txt = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("missing icon model {}", path.display()));
        let bp: ItemModelBlueprint = from_json_str(&txt).unwrap();
        validate_item_model(&bp).unwrap();
    }
    let girdle = &reg.accessories["iron_girdle"];
    assert_eq!((girdle.speed_bonus, girdle.blunt_res), (3, 1));
    assert_eq!(
        reg.accessories["apothecary_belt"].consumable_tick_reduction,
        20
    );
    assert_eq!(reg.accessories["silver_ward_amulet"].bleed_resist_pct, 50);
    assert_eq!(reg.accessories["bone_talisman"].max_hp_bonus, 10);
    assert!((reg.accessories["brass_lantern_charm"].light_radius_bonus - 2.5).abs() < 0.001);
    assert!(data_dir().join("item_models/belt.json").is_file());
}

#[test]
fn test_all_ground_items_sit_on_walkable_floor() {
    let reg = load_reg();
    for state in [
        GameState::new_village(42, &reg).unwrap(),
        GameState::new_dungeon(42, Some("fighter"), &reg).unwrap(),
    ] {
        for g in &state.ground_items {
            assert!(
                state
                    .grid
                    .can_place_footprint(Footprint::new(g.x, g.y, 1, 1)),
                "{} at ({}, {}) is not on walkable floor in {:?}",
                g.item.def_id(),
                g.x,
                g.y,
                state.zone_id
            );
        }
    }
}

#[test]
fn test_persistent_corpses_and_force_scaled_death_info() {
    let reg = load_reg();

    // 1. Compare impact force across weapons & stances on identical target
    let kill_with_weapon = |weapon_id: &str, stance_id: &str| -> (f32, [f32; 2], GameState, (i32, i32)) {
        let mut s = GameState::new_dungeon(42, Some("fighter"), &reg).unwrap();
        let cap_id = s
            .actors
            .iter()
            .find(|a| a.role == "dungeon_captain")
            .unwrap()
            .id;
        for a in &mut s.actors {
            if !a.is_player && a.id != cap_id {
                a.hp = 0;
            }
        }
        let existing_id = s
            .player()
            .unwrap()
            .inventory
            .iter_items()
            .find(|i| i.def_id() == weapon_id)
            .map(|i| i.instance_id);
        let current_mh = s
            .player()
            .unwrap()
            .equipment
            .main_hand
            .as_ref()
            .map(|i| i.def_id().to_string());
        if current_mh.as_deref() != Some(weapon_id) {
            let wid = if let Some(id) = existing_id {
                id
            } else {
                let id = s.next_item_id;
                s.next_item_id += 1;
                let inst = reg.instantiate_weapon(id, weapon_id, None).unwrap();
                s.actors[0].inventory.auto_place_item(inst, &reg).unwrap();
                id
            };
            step_action(
                &mut s,
                &reg,
                PlayerAction::EquipItemToSlot {
                    item_id: wid,
                    target_slot: Some(PaperdollSlot::MainHand),
                },
            );
        }
        s.actors[0].stance_id = stance_id.to_string();

        let (ox, oy) = find_open_rect(&s.grid, 6, 4);
        s.actors[0].footprint = Footprint::new(ox, oy, 2, 2);
        if let Some(cap) = s.actors.iter_mut().find(|a| a.id == cap_id) {
            cap.footprint = Footprint::new(ox + 2, oy, 2, 2);
            cap.disposition = Disposition::Hostile;
            cap.hp = 1;
            cap.facing = (1, 0);
        }
        s.recompute_fov();

        let evs = step_action(&mut s, &reg, PlayerAction::Attack { target_id: cap_id });
        let died_ev = evs
            .iter()
            .find(|e| matches!(e, GameEvent::ActorDied { actor_id, .. } if *actor_id == cap_id))
            .expect("captain should die");
        let (ev_force, ev_dir) = match died_ev {
            GameEvent::ActorDied {
                impact_force,
                impulse_dir,
                ..
            } => (*impact_force, *impulse_dir),
            _ => unreachable!(),
        };
        let cap = s.actors.iter().find(|a| a.id == cap_id).unwrap();
        assert!(!cap.is_alive());
        let di = cap
            .death_info
            .as_ref()
            .expect("death_info recorded on corpse");
        assert!((di.impact_force - ev_force).abs() < 1e-4);
        assert_eq!(di.impulse_dir, ev_dir);
        assert!(
            ev_dir[0] > 0.95 && ev_dir[1].abs() < 0.1,
            "expected eastward impulse dir, got {ev_dir:?}"
        );
        assert!(
            !cap.corpse_armour_visuals.is_empty(),
            "armoured captain corpse preserves visual armour snapshot"
        );
        (di.impact_force, di.impulse_dir, s, (ox, oy))
    };

    let (f_dagger, _, _, _) = kill_with_weapon("rondel_dagger", "balanced");
    let (f_sword, _, _, _) = kill_with_weapon("arming_sword", "balanced");
    let (f_hammer, _, mut state_hammer, return_pos) = kill_with_weapon("raven_warhammer", "balanced");
    let (f_heavy_hammer, _, _, _) = kill_with_weapon("raven_warhammer", "overhead_heavy");

    assert!(
        f_dagger < f_sword,
        "dagger force ({f_dagger}) < sword force ({f_sword})"
    );
    assert!(
        f_hammer > f_sword * 3.5,
        "warhammer force ({f_hammer}) must dramatically exceed sword force ({f_sword})"
    );
    assert!(
        f_heavy_hammer > f_hammer,
        "overhead heavy warhammer ({f_heavy_hammer}) > balanced warhammer ({f_hammer})"
    );

    // 2. Corpse does not block movement, resting, or initiative, and persists across zone transitions
    let cap_fp = state_hammer
        .actors
        .iter()
        .find(|a| a.role == "dungeon_captain")
        .unwrap()
        .footprint;
    let cap_id = state_hammer
        .actors
        .iter()
        .find(|a| a.role == "dungeon_captain")
        .unwrap()
        .id;
    assert!(state_hammer.is_footprint_free(cap_fp, None));
    assert!(state_hammer.can_player_rest());
    assert!(!state_hammer
        .initiative_queue(&reg, 20)
        .iter()
        .any(|e| e.actor_id == cap_id));

    let h_before_transition = state_hash(&state_hammer);
    state_hammer
        .transition_to_zone(ZoneId::Village, (0, 0), &reg)
        .unwrap();
    state_hammer
        .transition_to_zone(ZoneId::Dungeon, return_pos, &reg)
        .unwrap();
    let cap_after = state_hammer
        .actors
        .iter()
        .find(|a| a.id == cap_id)
        .expect("corpse must persist across Dungeon -> Village -> Dungeon zone transitions");
    assert!(!cap_after.is_alive());
    assert!(cap_after.death_info.is_some());
    assert_ne!(h_before_transition, 0);
}

#[test]
fn test_idle_player_auto_blocks_and_moving_leaves_open() {
    let reg = load_reg();

    // 1. Waiting (idle) against a facing bandit yields blocked/parried outcomes.
    let mut blocked_or_parried = 0usize;
    let mut total_resolved = 0usize;
    for seed in 1..=10u64 {
        let mut s = make_arena(seed, &reg, &[("bandit_skirmisher", 12, 12)]);
        let bandit_id = s.actors[1].id;
        s.actors[0].facing = (1, 0);
        if let Some(b) = s.actors.iter_mut().find(|a| a.id == bandit_id) {
            b.facing = (-1, 0);
            b.aggression = 1.0;
            b.next_act_tick = 0;
        }
        s.recompute_fov();
        for _ in 0..3 {
            let evs = step_action(&mut s, &reg, PlayerAction::Wait);
            for e in evs {
                if let GameEvent::AttackResolved {
                    attacker_id,
                    outcome,
                    ..
                } = e
                {
                    if attacker_id == bandit_id {
                        total_resolved += 1;
                        if outcome.blocked || outcome.parried {
                            blocked_or_parried += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(
        total_resolved > 0 && blocked_or_parried > 0,
        "Idle (Waiting) player with shield must auto-block/parry; blocked_or_parried={blocked_or_parried}/{total_resolved}"
    );

    // 2. Moving when an enemy attack impacts leaves the player open (no block/parry).
    let mut saw_move_open = false;
    for seed in 1..=5u64 {
        let mut s = make_arena(seed, &reg, &[("bandit_skirmisher", 12, 12)]);
        let bandit_id = s.actors[1].id;
        s.actors[0].facing = (1, 0);
        if let Some(b) = s.actors.iter_mut().find(|a| a.id == bandit_id) {
            b.facing = (-1, 0);
            b.aggression = 1.0;
            b.pending_attack = Some(rpg_core::actor::PendingAttack {
                target_ids: vec![1],
                start_tick: 0,
                impact_tick: 20,
                end_tick: 60,
                resolved: false,
                weapon_def_id: "bandit_shortsword".into(),
                stance_id: "balanced".into(),
                flanking: false,
                ammo_def_id: None,
                is_backstab: false,
                backstab_mult: 0.0,
            });
            b.next_act_tick = 60;
        }
        s.recompute_fov();
        let evs = step_action(&mut s, &reg, PlayerAction::Move { dx: 0, dy: 1 });
        for e in evs {
            if let GameEvent::AttackResolved {
                attacker_id,
                outcome,
                ..
            } = e
            {
                if attacker_id == bandit_id {
                    assert!(
                        !outcome.blocked && !outcome.parried,
                        "Moving player must be open (no auto-block/parry), got {outcome:?}"
                    );
                    saw_move_open = true;
                }
            }
        }
    }
    assert!(saw_move_open, "Expected bandit swing to impact while moving");
}

#[test]
fn test_deterministic_combat_block_parry_interrupt_and_counter() {
    let reg = load_reg();

    let setup_bandit_1v1 = |seed: u64| -> (GameState, u64) {
        let mut s = make_arena(seed, &reg, &[("bandit_skirmisher", 12, 12)]);
        let bandit_id = s.actors[1].id;
        s.actors[0].facing = (1, 0);
        if let Some(b) = s.actors.iter_mut().find(|a| a.id == bandit_id) {
            b.facing = (-1, 0);
            b.hp = 120;
            b.max_hp = 120;
            b.aggression = 1.0;
            b.next_act_tick = 0;
        }
        s.recompute_fov();
        (s, bandit_id)
    };

    // 1. Deterministic Block vs Parry scales cleanly with defender skill threshold.
    let (s_ref, b_id) = setup_bandit_1v1(42);
    let att_ref = s_ref.actors[0].clone();
    let mut def_low = s_ref.actors.iter().find(|a| a.id == b_id).unwrap().clone();
    let mut def_high = def_low.clone();
    def_low.set_skill_level(SkillKind::BlockArmour, 20);
    def_low.set_skill_level(SkillKind::Melee, 20);
    def_high.set_skill_level(SkillKind::BlockArmour, 90);
    def_high.set_skill_level(SkillKind::Melee, 90);

    let mut rng_low = ChaCha8Rng::seed_from_u64(101);
    let mut rng_high = ChaCha8Rng::seed_from_u64(101);
    let res_low = roll_defense_for_attack_at(&att_ref, &def_low, false, 100, &reg, &mut rng_low);
    let res_high =
        roll_defense_for_attack_at(&att_ref, &def_high, false, 100, &reg, &mut rng_high);
    assert!(
        matches!(res_low, DefenseResult::Blocked { .. }),
        "Low-skill defender should block, got {res_low:?}"
    );
    assert_eq!(
        res_high,
        DefenseResult::Parried,
        "High-skill defender with parry-window blade should deterministically parry"
    );

    // 2. Blocked hit takes strictly less damage than open hit; parried hit takes 0 damage.
    let weapon = reg.weapons.get("arming_sword").unwrap();
    let mut def_open = def_low.clone();
    let mut def_blk = def_low.clone();
    let mut def_par = def_low.clone();
    let o_open = resolve_attack_with_mult(
        &att_ref,
        &mut def_open,
        weapon,
        None,
        None,
        false,
        DefenseResult::Open,
        None,
        1.0,
        &reg,
        &mut ChaCha8Rng::seed_from_u64(7),
    );
    let o_blk = resolve_attack_with_mult(
        &att_ref,
        &mut def_blk,
        weapon,
        None,
        None,
        false,
        DefenseResult::Blocked { with_shield: true },
        None,
        1.0,
        &reg,
        &mut ChaCha8Rng::seed_from_u64(7),
    );
    let o_par = resolve_attack_with_mult(
        &att_ref,
        &mut def_par,
        weapon,
        None,
        None,
        false,
        DefenseResult::Parried,
        None,
        1.0,
        &reg,
        &mut ChaCha8Rng::seed_from_u64(7),
    );
    assert!(o_blk.blocked && !o_blk.parried && o_blk.total_damage < o_open.total_damage);
    assert!(o_par.parried && o_par.total_damage == 0);

    // 3. Deterministic poise-based interrupt: heavy warhammer interrupts skirmisher, dagger does not.
    let dagger = reg.weapons.get("rondel_dagger").unwrap();
    let hammer = reg.weapons.get("raven_warhammer").unwrap();
    let mut r_int = ChaCha8Rng::seed_from_u64(9);
    assert!(defender_poise(&def_low, &reg) > 0);
    assert!(!roll_interrupt(&att_ref, &def_low, dagger, 10, &reg, &mut r_int));
    assert!(roll_interrupt(&att_ref, &def_low, hammer, 10, &reg, &mut r_int));

    // 4. Live mid-attack interrupt cancels the bandit's pending attack and prevents its damage.
    let (mut s, bid) = setup_bandit_1v1(42);
    let p_hp0 = s.actors[0].hp;
    // Equip high-stagger warhammer (or boost skill so arming_sword beats poise 10: stagger 8 + 95/20=4 = 12 >= 10)
    s.actors[0].combat_skill = 95;
    s.actors[0].set_skill_level(SkillKind::Melee, 95);
    if let Some(b) = s.actors.iter_mut().find(|a| a.id == bid) {
        b.pending_attack = Some(rpg_core::actor::PendingAttack {
            target_ids: vec![1],
            start_tick: 0,
            impact_tick: 70, // lands after player's arming sword impact (~40)
            end_tick: 110,
            resolved: false,
            weapon_def_id: "bandit_shortsword".into(),
            stance_id: "balanced".into(),
            flanking: false,
            ammo_def_id: None,
            is_backstab: false,
            backstab_mult: 0.0,
        });
        b.next_act_tick = 110;
    }
    let evs = step_action(&mut s, &reg, PlayerAction::Attack { target_id: bid });
    let interrupted = evs.iter().any(|e| {
        matches!(
            e,
            GameEvent::AttackResolved {
                attacker_id: 1,
                outcome,
                ..
            } if outcome.interrupted
        )
    });
    assert!(interrupted, "Expected mid-attack interrupt, got {evs:?}");
    assert_eq!(
        s.actors[0].hp, p_hp0,
        "Interrupted bandit must not deal damage from cancelled swing"
    );

    // 5. Counter-attack on a staggered actor is never blocked/parried and has no riposte bonus.
    let (mut s_cnt, bid_cnt) = setup_bandit_1v1(42);
    if let Some(b) = s_cnt.actors.iter_mut().find(|a| a.id == bid_cnt) {
        b.stagger_until_tick = 500;
        b.next_act_tick = 500;
    }
    let evs_cnt = step_action(
        &mut s_cnt,
        &reg,
        PlayerAction::Attack { target_id: bid_cnt },
    );
    let cnt_outcome = evs_cnt
        .iter()
        .find_map(|e| match e {
            GameEvent::AttackResolved {
                attacker_id: 1,
                outcome,
                ..
            } => Some(outcome),
            _ => None,
        })
        .expect("counter attack must resolve");
    assert!(!cnt_outcome.blocked && !cnt_outcome.parried);
    assert!(
        !cnt_outcome.notes.iter().any(|n| n.contains("Riposte")),
        "Counter attacks must not apply a riposte bonus: {:?}",
        cnt_outcome.notes
    );

    // 6. Removed legacy actions do not deserialize.
    assert!(toml::from_str::<PlayerAction>("type = \"Dodge\"").is_err());
    assert!(
        toml::from_str::<PlayerAction>("type = \"SwitchStance\"\nstance_id = \"balanced\"")
            .is_err()
    );

    // 7. Deterministic state_hash across Wait -> block/parry -> counter sequence.
    let run_seq = || {
        let (mut st, bid) = setup_bandit_1v1(77);
        step_action(&mut st, &reg, PlayerAction::Wait);
        step_action(&mut st, &reg, PlayerAction::Wait);
        step_action(&mut st, &reg, PlayerAction::Attack { target_id: bid });
        state_hash(&st)
    };
    assert_eq!(run_seq(), run_seq());
}

#[test]
fn test_ranged_bow_and_arrow_combat_and_ammo_conservation() {
    let reg = load_reg();
    let mut state = make_arena(101, &reg, &[("bandit_skirmisher", 18, 12)]);

    // 1. Starter player has hunting_bow and iron_arrows (data-driven bundle_size) in inventory.
    let expected_bundle = reg.ammo.get("iron_arrows").unwrap().bundle_size;
    let bow_id = player_pack_id(&state, "hunting_bow");
    let arrow_item = state
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .find(|i| i.def_id() == "iron_arrows")
        .expect("player starts with iron_arrows");
    assert_eq!(arrow_item.quantity, expected_bundle);
    assert_eq!(
        state.player().unwrap().ammo_count_for_type("arrow", &reg),
        expected_bundle
    );
    let arrow_id = arrow_item.instance_id;

    // 2. Equipping arrows directly is rejected cleanly.
    let equip_arrow_evs = step_action(
        &mut state,
        &reg,
        PlayerAction::EquipItemToSlot {
            item_id: arrow_id,
            target_slot: None,
        },
    );
    assert!(equip_arrow_evs
        .iter()
        .any(|e| matches!(e, GameEvent::Error { .. })));

    // 3. Equipping 2H hunting_bow displaces sword + shield into inventory with strict conservation.
    let total_before = state.player().unwrap().equipment.all_items().len()
        + state.player().unwrap().inventory.len();
    step_action(
        &mut state,
        &reg,
        PlayerAction::EquipItemToSlot {
            item_id: bow_id,
            target_slot: Some(PaperdollSlot::MainHand),
        },
    );
    let p = state.player().unwrap();
    assert_eq!(
        p.equipment.main_hand.as_ref().map(|i| i.def_id()),
        Some("hunting_bow")
    );
    assert!(p.equipment.off_hand.is_none());
    let total_after = p.equipment.all_items().len() + p.inventory.len();
    assert_eq!(total_before, total_after);

    // 4. Ranged attack at distance > 2 with clear LOS consumes 1 arrow, deals damage, and is deterministic.
    let run_shot = || {
        let mut s = make_arena(101, &reg, &[("bandit_skirmisher", 18, 12)]);
        let bid = player_pack_id(&s, "hunting_bow");
        step_action(
            &mut s,
            &reg,
            PlayerAction::EquipItemToSlot {
                item_id: bid,
                target_slot: Some(PaperdollSlot::MainHand),
            },
        );
        let target_id = s.actors[1].id;
        if let Some(t) = s.actors.iter_mut().find(|a| a.id == target_id) {
            t.hp = 40;
            t.max_hp = 40;
        }
        let p_fp = s.actors[0].footprint;
        let t_fp = s.actors[1].footprint;
        assert!(p_fp.edge_distance(t_fp) > 2);
        let pre_hp = s.actors[1].hp;
        let evs = step_action(&mut s, &reg, PlayerAction::Attack { target_id });
        let resolved = evs.iter().find_map(|e| match e {
            GameEvent::AttackResolved {
                attacker_id,
                defender_id,
                is_ranged,
                outcome,
                ..
            } if *attacker_id == s.actors[0].id && *defender_id == target_id => {
                Some((*is_ranged, outcome.clone()))
            }
            _ => None,
        });
        let (is_ranged, outcome) = resolved.expect("ranged shot must resolve");
        assert!(is_ranged);
        assert!(!outcome.parried, "ranged attacks must never be parried");
        let post_hp = s.actors.iter().find(|a| a.id == target_id).unwrap().hp;
        assert!(post_hp < pre_hp || outcome.blocked);
        assert_eq!(
            s.player().unwrap().ammo_count_for_type("arrow", &reg),
            expected_bundle - 1
        );
        state_hash(&s)
    };
    assert_eq!(run_shot(), run_shot());

    // 5. No LOS blocks the ranged shot with 0 arrow & 0 stamina cost.
    let target_id = state.actors[1].id;
    state.grid.set(14, 12, TileKind::Wall);
    state.grid.set(14, 13, TileKind::Wall);
    let stm_before = state.actors[0].stamina;
    let tick_before = state.world_tick;
    let evs = step_action(&mut state, &reg, PlayerAction::Attack { target_id });
    assert!(evs.iter().any(|e| matches!(
        e,
        GameEvent::Info { message, .. } if message.contains("line of sight")
    )));
    assert_eq!(state.actors[0].stamina, stm_before);
    assert_eq!(state.world_tick, tick_before);
    assert_eq!(
        state.player().unwrap().ammo_count_for_type("arrow", &reg),
        expected_bundle
    );

    // 6. Out of ammo rejects the shot with 0 stamina & 0 tick cost.
    state.grid.set(14, 12, TileKind::Floor);
    state.grid.set(14, 13, TileKind::Floor);
    state.actors[0].inventory.remove_item(arrow_id);
    assert_eq!(
        state.player().unwrap().ammo_count_for_type("arrow", &reg),
        0
    );
    let evs_empty = step_action(&mut state, &reg, PlayerAction::Attack { target_id });
    assert!(evs_empty.iter().any(|e| matches!(
        e,
        GameEvent::Info { message, .. } if message.contains("Out of arrows")
    )));
    assert_eq!(state.actors[0].stamina, stm_before);
    assert_eq!(state.world_tick, tick_before);
}
