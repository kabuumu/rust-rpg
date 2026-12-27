use std::collections::BTreeSet;
use std::path::PathBuf;

use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use rpg_core::actor::Actor;
use rpg_core::combat::resolve_attack;
use rpg_core::fov::compute_footprint_fov;
use rpg_core::grid::{Footprint, TileGrid, TileKind};
use rpg_core::items::{ContentRegistry, HitZone};
use rpg_core::{state_hash, step_action, GameEvent, GameState, PlayerAction};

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

#[test]
fn test_content_registry_loads_all_toml() {
    let reg = load_reg();
    assert!(reg.materials.len() >= 8);
    assert!(reg.armour.len() >= 15);
    assert!(reg.weapons.len() >= 6);
    assert!(reg.consumables.len() >= 2);
    assert!(reg.stances.len() >= 5);
    assert!(reg.creatures.len() >= 5);
}

#[test]
fn test_deterministic_replay_and_state_hash() {
    let reg = load_reg();
    let mut s1 = GameState::new_watchtower(1337, &reg).unwrap();
    let mut s2 = GameState::new_watchtower(1337, &reg).unwrap();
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

    let s3 = GameState::new_watchtower(9999, &reg).unwrap();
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
    let mut slash_total = 0;
    let mut torso_hits = 0;
    for _ in 0..20 {
        let mut def = make_defender(&["steel_cuirass"]);
        let out = resolve_attack(
            &attacker,
            &mut def,
            sword,
            Some(balanced),
            None,
            false,
            &reg,
            &mut rng,
        );
        if out.hit_zone == HitZone::Torso {
            torso_hits += 1;
            slash_total += out.total_damage;
        }
    }
    let unarmoured_est = torso_hits * (sword.slash_dmg + sword.pierce_dmg + sword.blunt_dmg);
    assert!(torso_hits > 0 && slash_total * 2 < unarmoured_est);

    // 2. Blunt through rigid Plate transmits shock inward; a padded gambeson cushions it entirely
    let mut plate_only_shock = 0;
    let mut plate_pad_shock = 0;
    let mut rng1 = ChaCha8Rng::seed_from_u64(123);
    let mut rng2 = ChaCha8Rng::seed_from_u64(123);
    for _ in 0..30 {
        let mut d_plate = make_defender(&["steel_cuirass"]);
        let o1 = resolve_attack(
            &attacker,
            &mut d_plate,
            hammer,
            Some(balanced),
            None,
            false,
            &reg,
            &mut rng1,
        );
        plate_only_shock += o1.shock_damage;

        let mut d_padded = make_defender(&["linen_gambeson"]);
        let o2 = resolve_attack(
            &attacker,
            &mut d_padded,
            hammer,
            Some(balanced),
            None,
            false,
            &reg,
            &mut rng2,
        );
        plate_pad_shock += o2.shock_damage;
    }
    assert!(plate_only_shock > 0);
    assert_eq!(plate_pad_shock, 0);

    // 3. Gap-Seeker Pierce bypasses full-body Plate far more often than Balanced
    let full_plate = [
        "kettle_helm",
        "steel_cuirass",
        "plate_gauntlets",
        "steel_greaves",
        "sabatons",
    ];
    let mut bal_bypasses = 0;
    let mut gap_bypasses = 0;
    let mut r_bal = ChaCha8Rng::seed_from_u64(555);
    let mut r_gap = ChaCha8Rng::seed_from_u64(555);
    for _ in 0..60 {
        let mut d1 = make_defender(&full_plate);
        let o1 = resolve_attack(
            &attacker,
            &mut d1,
            dagger,
            Some(balanced),
            None,
            false,
            &reg,
            &mut r_bal,
        );
        bal_bypasses += o1.armour.iter().filter(|l| l.gap_bypassed).count();

        let mut d2 = make_defender(&full_plate);
        let o2 = resolve_attack(
            &attacker,
            &mut d2,
            dagger,
            Some(gap_seeker),
            None,
            false,
            &reg,
            &mut r_gap,
        );
        gap_bypasses += o2.armour.iter().filter(|l| l.gap_bypassed).count();
    }
    assert!(gap_bypasses > bal_bypasses);

    // 4. Unarmoured flesh slash applies Bleeding; rear attack bypasses directional shield arc
    let mut unarmoured = make_defender(&[]);
    unarmoured.facing = (-1, 0); // facing West away from attacker? Attacker is at (8,10), defender at (10,10) -> facing East (+1,0) means attacker is behind!
    unarmoured.facing = (1, 0);
    let mut r_bleed = ChaCha8Rng::seed_from_u64(99);
    let o_bleed = resolve_attack(
        &attacker,
        &mut unarmoured,
        sword,
        Some(balanced),
        None,
        false,
        &reg,
        &mut r_bleed,
    );
    assert!(o_bleed.bleed_applied > 0);
    assert!(o_bleed.notes.iter().any(|n| n == "Rear Flank"));
}

#[test]
fn test_multitile_grate_clearance_and_four_sided_reach() {
    let reg = load_reg();
    let mut state = GameState::new_watchtower(42, &reg).unwrap();

    // 1x1 grate at (10, 15)
    assert!(state.grid.can_place_footprint(Footprint::new(10, 15, 1, 1)));
    assert!(!state.grid.can_place_footprint(Footprint::new(10, 15, 2, 2)));
    assert!(!state.grid.can_place_footprint(Footprint::new(9, 14, 4, 4)));

    // 2-tile LinkedDoor #3 at x=35, y=22..=23: 2x2 player fits when open, 4x4 Ogre cannot!
    state.grid.toggle_linked_door(3, &[]).unwrap();
    assert!(state.grid.can_place_footprint(Footprint::new(34, 22, 2, 2)));
    assert!(!state.grid.can_place_footprint(Footprint::new(33, 21, 4, 4)));

    // 4-sided edge-to-edge Chebyshev distance around a 4x4 Ogre at (43, 21)
    let ogre = Footprint::new(43, 21, 4, 4); // x:43..=46, y:21..=24
    assert_eq!(Footprint::new(41, 22, 2, 2).edge_distance(ogre), 1); // West side
    assert_eq!(Footprint::new(47, 22, 2, 2).edge_distance(ogre), 1); // East side
    assert_eq!(Footprint::new(44, 19, 2, 2).edge_distance(ogre), 1); // North side
    assert_eq!(Footprint::new(44, 25, 2, 2).edge_distance(ogre), 1); // South side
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
    let mut state = GameState::new_watchtower(42, &reg).unwrap();

    state.grid.toggle_linked_door(2, &[]).unwrap();
    assert_eq!(
        state.grid.get(16, 22),
        Some(TileKind::LinkedDoor {
            door_id: 2,
            open: true
        })
    );
    assert_eq!(
        state.grid.get(16, 23),
        Some(TileKind::LinkedDoor {
            door_id: 2,
            open: true
        })
    );

    let blocker = Footprint::new(15, 22, 2, 2);
    assert!(state.grid.toggle_linked_door(2, &[blocker]).is_err());
}

#[test]
fn test_telegraphed_sweep_hit_and_dodge() {
    let reg = load_reg();

    let setup_ogre_duel = || -> GameState {
        let mut s = GameState::new_watchtower(42, &reg).unwrap();
        s.grid.toggle_linked_door(2, &[]).unwrap();
        s.grid.toggle_linked_door(3, &[]).unwrap();
        if let Some(p) = s.actors.iter_mut().find(|a| a.is_player) {
            p.footprint = Footprint::new(40, 22, 2, 2);
        }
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
    dodge_events.extend(step_action(
        &mut dodge_state,
        &reg,
        PlayerAction::Move { dx: -1, dy: 0 },
    ));
    dodge_events.extend(step_action(
        &mut dodge_state,
        &reg,
        PlayerAction::Move { dx: -1, dy: 0 },
    ));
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
    let mut state = GameState::new_watchtower(42, &reg).unwrap();

    let count_all_items = |s: &GameState| -> BTreeSet<u64> {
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
    };
    let initial_ids = count_all_items(&state);

    // Move player next to Armoured Bandit Captain at (30, 23) and defeat him
    let cap_id = state
        .actors
        .iter()
        .find(|a| a.role == "captain")
        .unwrap()
        .id;
    // Clear other barracks hostiles so equipping heavy plate doesn't take 20s under fire
    for a in &mut state.actors {
        if !a.is_player && a.id != cap_id {
            a.hp = 0;
        }
    }
    state.actors[0].footprint = Footprint::new(28, 23, 2, 2);
    if let Some(cap) = state.actors.iter_mut().find(|a| a.id == cap_id) {
        cap.hp = 1;
    }
    let evs = step_action(&mut state, &reg, PlayerAction::Attack { target_id: cap_id });
    assert!(evs.iter().any(|e| matches!(e, GameEvent::ActorDied { actor_id, dropped_count, .. } if *actor_id == cap_id && *dropped_count >= 5)));
    assert_eq!(count_all_items(&state), initial_ids);

    // Step onto/next to captain's corpse at (30, 23), pick up and equip dropped Plate
    state.actors[0].footprint = Footprint::new(29, 23, 2, 2);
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
            PlayerAction::EquipItem {
                instance_id: iid,
                slot: None,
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
        "Equipping Captain's layered Plate+Mail should increase Torso slash protection ({torso_slash_before} -> {torso_slash_after})"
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
    let mut state = GameState::new_watchtower(42, &reg).unwrap();
    // Place player at (10, 19) next to a 1x1 Plague Rat at (10, 17) (dist 2 -> rat moves + bites)
    state.actors[0].footprint = Footprint::new(10, 19, 2, 2);
    // Equip heavy Warhammer
    let hammer_id = state
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .find(|i| i.def_id() == "raven_warhammer")
        .unwrap()
        .instance_id;
    step_action(
        &mut state,
        &reg,
        PlayerAction::EquipItem {
            instance_id: hammer_id,
            slot: None,
        },
    );
    // Move the rat adjacent so its faster attack can resolve during the heavy swing.
    let rat_id = state.actors.iter().find(|a| a.role == "vermin").unwrap().id;
    if let Some(rat) = state.actors.iter_mut().find(|a| a.id == rat_id) {
        rat.footprint = Footprint::new(10, 18, 1, 1);
        rat.hp = 80;
        rat.next_act_tick = state.world_tick;
    }

    let events = step_action(&mut state, &reg, PlayerAction::Attack { target_id: rat_id });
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
    let mut state = GameState::new_watchtower(42, &reg).unwrap();
    // Strip heavy armour so player stays at full base_speed 100 and equip fast Rondel Dagger
    let dagger_id = state
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .find(|i| i.def_id() == "rondel_dagger")
        .unwrap()
        .instance_id;
    step_action(
        &mut state,
        &reg,
        PlayerAction::EquipItem {
            instance_id: dagger_id,
            slot: None,
        },
    );
    // Place agile player adjacent to 4x4 Ogre at (43, 21)
    let ogre_id = state.actors.iter().find(|a| a.role == "boss").unwrap().id;
    state.actors[0].footprint = Footprint::new(41, 22, 2, 2);
    if let Some(ogre) = state.actors.iter_mut().find(|a| a.id == ogre_id) {
        ogre.hp = 500;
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
    let mut state = GameState::new_watchtower(42, &reg).unwrap();
    state.actors.retain(|a| a.is_player);
    let base_spd = state.player().unwrap().effective_speed(&reg);
    let base_atk = state.player().unwrap().attack_ticks(&reg);
    let base_mov = state.player().unwrap().move_ticks(1, 0, false, &reg);

    // Equip heavy Plate + Mail onto player
    for aid in ["steel_cuirass", "mail_hauberk", "steel_greaves"] {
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
            PlayerAction::EquipItem {
                instance_id: iid,
                slot: None,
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
    let mut state = GameState::new_watchtower(42, &reg).unwrap();

    // Give both a fast 1x1 rat (spd 148) and slow 4x4 ogre (spd 68) bleed_turns = 3
    let rat_idx = state
        .actors
        .iter()
        .position(|a| a.role == "vermin")
        .unwrap();
    let ogre_idx = state.actors.iter().position(|a| a.role == "boss").unwrap();
    state.actors[rat_idx].bleed_turns = 3;
    state.actors[ogre_idx].bleed_turns = 3;
    let rat_hp0 = state.actors[rat_idx].hp;
    let ogre_hp0 = state.actors[ogre_idx].hp;

    // Advance at least 300 world ticks (Guarded Wait may pause early when a rat lunges to bite)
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
id = "procedural_drider_scout"
name = "Chitinous Lance-Scout"
role = "procedural_test"
faction = "monsters"
footprint_w = 3
footprint_h = 3
max_hp = 90
max_stamina = 70
base_speed = 92
base_move_ticks = 60
base_attack_ticks = 105
vision_radius = 12
ai_archetype = "TacticalSoldier"
default_stance = "balanced"
main_hand = "battle_axe"
equipped_armour = ["steel_cuirass", "padded_gloves"]
inventory_items = []
color_hex = "#849952"
model_id = "spider_centaur"
model_scale = 1.0
"##;
    let cdef: CreatureDef = toml::from_str(inline_toml).expect("parse unseen creature");
    let mut next_id = 500u64;
    let actor = Actor::from_creature_def(99, &cdef, 10, 10, &mut next_id, &reg).unwrap();
    assert_eq!(actor.footprint.w, 3);
    assert_eq!(actor.footprint.h, 3);
    assert_eq!(
        actor.available_zones,
        vec![HitZone::Head, HitZone::Torso, HitZone::Hands]
    );
    assert!(actor.available_sockets.contains(&EquipSocket::MainHand));
    assert!(actor.available_sockets.contains(&EquipSocket::OffHand));
    assert!(actor.available_sockets.contains(&EquipSocket::Cloak));
    assert!(actor.available_sockets.contains(&EquipSocket::Neck));
    assert!(actor.available_sockets.contains(&EquipSocket::RingLeft));
    assert!(actor.available_sockets.contains(&EquipSocket::RingRight));
    assert!(actor.available_sockets.contains(&EquipSocket::Focus));
    assert_eq!(actor.equipment.armour.len(), 2);
}

#[test]
fn test_spider_centaur_knight_spear_plate_combat_and_loot() {
    let reg = load_reg();
    let mut state = GameState::new_watchtower(42, &reg).unwrap();

    let count_all_items = |s: &GameState| -> BTreeSet<u64> {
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
    };
    let initial_ids = count_all_items(&state);

    let spider_id = state
        .actors
        .iter()
        .find(|a| a.role == "spider_knight")
        .expect("spider_knight should spawn in Undercroft Breach")
        .id;
    {
        let spider = state.actors.iter().find(|a| a.id == spider_id).unwrap();
        assert_eq!(spider.footprint.w, 3);
        assert_eq!(spider.footprint.h, 3);
        assert_eq!(spider.model_id, "spider_centaur");
        assert_eq!(spider.weapon_reach(&reg), 2);
        assert!(spider.equipment.off_hand.is_some());
        assert!(spider
            .equipment
            .armour
            .get(&HitZone::Torso)
            .is_some_and(|p| p.def_id() == "steel_cuirass"));
    }

    // Clear other hostiles and place player adjacent to Spider-Centaur at (21, 50)
    for a in &mut state.actors {
        if !a.is_player && a.id != spider_id {
            a.hp = 0;
        }
    }
    state.actors[0].footprint = Footprint::new(19, 50, 2, 2);

    // Strike once with arming sword to verify KCD Plate+Padding mitigation, then finish it off
    let sword = reg.weapons.get("arming_sword").unwrap();
    let balanced = reg.stances.get("balanced").unwrap();
    let mut rng = ChaCha8Rng::seed_from_u64(88);
    let attacker_snap = state.actors[0].clone();
    let out = {
        let spider_mut = state.actors.iter_mut().find(|a| a.id == spider_id).unwrap();
        resolve_attack(
            &attacker_snap,
            spider_mut,
            sword,
            Some(balanced),
            None,
            false,
            &reg,
            &mut rng,
        )
    };
    assert!(
        out.total_damage < sword.slash_dmg + sword.pierce_dmg + sword.blunt_dmg,
        "KCD Plate+Padding+Shield should mitigate sword damage"
    );

    if let Some(spider_mut) = state.actors.iter_mut().find(|a| a.id == spider_id) {
        spider_mut.hp = 1;
    }
    let evs = step_action(
        &mut state,
        &reg,
        PlayerAction::Attack {
            target_id: spider_id,
        },
    );
    assert!(evs.iter().any(|e| matches!(
        e,
        GameEvent::ActorDied { actor_id, dropped_count, .. }
            if *actor_id == spider_id && *dropped_count >= 6
    )));
    assert_eq!(count_all_items(&state), initial_ids);
    assert!(state
        .ground_items
        .iter()
        .any(|g| g.item.def_id() == "battle_axe"));
    assert!(state
        .ground_items
        .iter()
        .any(|g| g.item.def_id() == "steel_cuirass"));
}

#[test]
fn test_mid_animation_freeze_and_attack_impact_timing() {
    use rpg_core::actor::ActorActionKind;

    let reg = ContentRegistry::load_from_dir(&data_dir()).unwrap();
    let mut state = GameState::new_watchtower(42, &reg).unwrap();

    // Find a living enemy and move player next to them
    let enemy_id = state
        .actors
        .iter()
        .find(|a| !a.is_player && a.is_alive() && a.def_id.contains("rat"))
        .map(|a| a.id)
        .unwrap();
    let e_fp = state
        .actors
        .iter()
        .find(|a| a.id == enemy_id)
        .unwrap()
        .footprint;
    state.actors[0].footprint.x = e_fp.x - 2;
    state.actors[0].footprint.y = e_fp.y;
    state.actors[0].next_act_tick = state.world_tick;

    let prev_tick = state.world_tick;
    let evs = step_action(
        &mut state,
        &reg,
        PlayerAction::Attack {
            target_id: enemy_id,
        },
    );

    // AttackResolved carries duration_ticks & impact_tick at ~42% into the attack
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

    // Player's action span is recorded
    let p = &state.actors[0];
    assert_eq!(p.action_kind, ActorActionKind::Attack);
    assert_eq!(p.action_start_tick, prev_tick);
    assert_eq!(p.action_end_tick, prev_tick + atk.1);
    assert!(p.action_target.is_some());

    // Any enemy still mid-action at state.world_tick has action_end_tick >= state.world_tick
    // so the frontend freezes them mid-pose until the player's next action.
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
    let mut state = GameState::new_watchtower(42, &reg).unwrap();
    // Clear nearby hostiles so no combat interferes with healing math
    for a in &mut state.actors {
        if !a.is_player {
            a.hp = 0;
        }
    }

    // Verify starter Padded Chausses on Legs + consumables in backpack
    assert!(state
        .player()
        .unwrap()
        .equipment
        .armour
        .get(&HitZone::Legs)
        .is_some_and(|p| p.def_id() == "padded_chausses"));

    let bandage_id = state
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .find(|i| i.def_id() == "linen_bandage")
        .expect("player starts with linen_bandage")
        .instance_id;
    let tonic_id = state
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .find(|i| i.def_id() == "apothecary_tonic")
        .expect("player starts with apothecary_tonic")
        .instance_id;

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

    // Use Apothecary Tonic and verify HP/Stamina restoration capped cleanly at max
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
    let mut state = GameState::new_watchtower(42, &reg).unwrap();

    // Place a living rat in player FOV -> Rest must be rejected
    let rat_idx = state
        .actors
        .iter()
        .position(|a| a.role == "vermin")
        .unwrap();
    state.actors[rat_idx].footprint = Footprint::new(8, 22, 1, 1);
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
    use rpg_core::PaperdollSlot;

    let reg = load_reg();
    let mut state = GameState::new_watchtower(42, &reg).unwrap();
    state.actors.retain(|a| a.is_player);

    let count_all_items = |s: &GameState| -> BTreeSet<u64> {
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
    };
    let initial_ids = count_all_items(&state);

    // Verify multi-cell footprints on starting pack items (dagger 1x2, warhammer 2x3, bandage 1x1)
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

    // Move hammer to an empty grid spot (6, 4) -> 0 ticks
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

    // Atomic 1-item swap: move dagger onto hammer's (6, 4) spot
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

    // Equip hammer to MainHand -> Arming Sword returns to InventoryGrid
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

    // Unequip the Torso gambeson directly to (8, 0) in InventoryGrid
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

    // Drop gambeson to ground and pick it back up to (8, 4)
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

    let spider_def = reg.creatures.get("spider_centaur_knight").unwrap();
    let (s_zones, s_sockets) = spider_def.resolved_anatomy(&reg);
    assert_eq!(s_zones, vec![HitZone::Head, HitZone::Torso, HitZone::Hands]);
    assert!(!s_zones.contains(&HitZone::Feet));
    assert!(s_sockets.contains(&EquipSocket::MainHand));
    assert!(s_sockets.contains(&EquipSocket::OffHand));

    let boots = reg.instantiate_armour(9001, "leather_boots", None).unwrap();
    assert!(Equipment::validate_for_anatomy(&boots, None, &h_zones, &h_sockets, &reg).is_ok());
    let err =
        Equipment::validate_for_anatomy(&boots, None, &s_zones, &s_sockets, &reg).unwrap_err();
    assert!(err.contains("anatomy"), "Unexpected error: {err}");

    let rat_def = reg.creatures.get("plague_rat").unwrap();
    let (r_zones, r_sockets) = rat_def.resolved_anatomy(&reg);
    assert!(r_zones.is_empty());
    assert!(r_sockets.is_empty());
}

#[test]
fn test_all_json_blueprints_validate_in_core() {
    use rpg_core::model_schema::{
        from_json_str, validate_armour_shape, validate_blueprint, validate_item_model,
        validate_tile_model, ArmourShapeBlueprint, ItemModelBlueprint, ModelBlueprint,
        TileModelBlueprint,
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
    check_dir("armour_shapes", &|txt| {
        let bp: ArmourShapeBlueprint = from_json_str(txt)?;
        validate_armour_shape(&bp)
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
    let mut state = GameState::new_watchtower(42, reg).unwrap();
    state.actors.retain(|a| a.is_player);
    state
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

    // Every body-zone slot is unique per creature loadout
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

    let (mut plate_shock, mut mail_shock, mut padded_shock) = (0, 0, 0);
    let mut rng_p = ChaCha8Rng::seed_from_u64(5);
    let mut rng_m = ChaCha8Rng::seed_from_u64(5);
    let mut rng_g = ChaCha8Rng::seed_from_u64(5);
    for _ in 0..40 {
        let mut d = dress(&["steel_cuirass"]);
        plate_shock += resolve_attack(
            &attacker,
            &mut d,
            hammer,
            Some(balanced),
            None,
            false,
            &reg,
            &mut rng_p,
        )
        .shock_damage;
        let mut d = dress(&["mail_hauberk"]);
        mail_shock += resolve_attack(
            &attacker,
            &mut d,
            hammer,
            Some(balanced),
            None,
            false,
            &reg,
            &mut rng_m,
        )
        .shock_damage;
        let mut d = dress(&["linen_gambeson"]);
        padded_shock += resolve_attack(
            &attacker,
            &mut d,
            hammer,
            Some(balanced),
            None,
            false,
            &reg,
            &mut rng_g,
        )
        .shock_damage;
    }
    assert!(plate_shock > 0);
    assert!(plate_shock > mail_shock);
    assert_eq!(padded_shock, 0);

    // Gap-Seeker finds more gaps in a single plate piece than Balanced
    let (mut bal, mut gap) = (0, 0);
    let mut rb = ChaCha8Rng::seed_from_u64(11);
    let mut rg = ChaCha8Rng::seed_from_u64(11);
    for _ in 0..80 {
        let mut d = dress(&[
            "steel_cuirass",
            "kettle_helm",
            "steel_greaves",
            "plate_gauntlets",
            "sabatons",
        ]);
        let o = resolve_attack(
            &attacker,
            &mut d,
            dagger,
            Some(balanced),
            None,
            false,
            &reg,
            &mut rb,
        );
        bal += o.armour.iter().filter(|r| r.gap_bypassed).count();
        let mut d = dress(&[
            "steel_cuirass",
            "kettle_helm",
            "steel_greaves",
            "plate_gauntlets",
            "sabatons",
        ]);
        let o = resolve_attack(
            &attacker,
            &mut d,
            dagger,
            Some(gap_seeker),
            None,
            false,
            &reg,
            &mut rg,
        );
        gap += o.armour.iter().filter(|r| r.gap_bypassed).count();
    }
    assert!(gap > bal);
}

#[test]
fn test_six_accessory_slots_stats_and_unequip_reverts() {
    use rpg_core::equipment::AccessorySlot;
    use rpg_core::PaperdollSlot;

    let reg = load_reg();
    let mut state = quiet_state(&reg);
    let base_hp = state.player().unwrap().max_hp;
    let base_st = state.player().unwrap().max_stamina;
    let base_speed = state.player().unwrap().effective_speed(&reg);
    let base_light = state.player().unwrap().light_radius(&reg);

    // Starting kit already wears the traveler cloak
    assert!(state
        .player()
        .unwrap()
        .equipment
        .accessories
        .get(&AccessorySlot::Cloak)
        .is_some_and(|i| i.def_id() == "traveler_cloak"));

    let grant = |state: &mut GameState, def_id: &str| -> u64 {
        let id = 90_000
            + state.player().unwrap().inventory.iter_items().count() as u64
            + def_id.len() as u64;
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

    // Belt shortens consumable use time; removing it restores the base duration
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

    // Ring placement validation: rings fit both ring slots, never Neck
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

    // Replacing a ring swaps it back to the pack and swaps bonuses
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

    // Unequip everything: bonuses fully revert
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

    let (mut bare_bleeds, mut amulet_bleeds, mut bare_dmg, mut amulet_dmg) = (0, 0, 0, 0);
    let mut r1 = ChaCha8Rng::seed_from_u64(3);
    let mut r2 = ChaCha8Rng::seed_from_u64(3);
    for _ in 0..80 {
        let mut d = dressed(None);
        let o = resolve_attack(
            &attacker,
            &mut d,
            sword,
            Some(balanced),
            None,
            false,
            &reg,
            &mut r1,
        );
        bare_bleeds += o.bleed_applied as i32;
        bare_dmg += o.total_damage;
        let mut d = dressed(Some("silver_ward_amulet"));
        let o = resolve_attack(
            &attacker,
            &mut d,
            sword,
            Some(balanced),
            None,
            false,
            &reg,
            &mut r2,
        );
        amulet_bleeds += o.bleed_applied as i32;
        amulet_dmg += o.total_damage;
    }
    assert!(bare_bleeds > 0);
    assert!(amulet_bleeds < bare_bleeds);
    assert!(amulet_dmg < bare_dmg, "global ward should shave damage");
}

#[test]
fn test_spider_centaur_accessory_anatomy_and_belt_requires_waist() {
    use rpg_core::equipment::{AccessorySlot, Equipment};
    use rpg_core::{EquipSocket, PaperdollSlot};

    let reg = load_reg();
    let (s_zones, s_sockets) = reg.creatures["spider_centaur_knight"].resolved_anatomy(&reg);
    assert_eq!(s_zones, vec![HitZone::Head, HitZone::Torso, HitZone::Hands]);
    assert_eq!(
        s_sockets,
        vec![
            EquipSocket::MainHand,
            EquipSocket::OffHand,
            EquipSocket::Cloak,
            EquipSocket::Neck,
            EquipSocket::RingLeft,
            EquipSocket::RingRight,
            EquipSocket::Focus,
        ]
    );
    let boots = reg.instantiate_armour(1, "leather_boots", None).unwrap();
    let greaves = reg.instantiate_armour(2, "steel_greaves", None).unwrap();
    assert!(Equipment::validate_for_anatomy(&boots, None, &s_zones, &s_sockets, &reg).is_err());
    assert!(Equipment::validate_for_anatomy(&greaves, None, &s_zones, &s_sockets, &reg).is_err());
    let belt = reg.instantiate_accessory(3, "apothecary_belt").unwrap();
    assert!(Equipment::validate_for_anatomy(
        &belt,
        Some(PaperdollSlot::Accessory {
            slot: AccessorySlot::Belt
        }),
        &s_zones,
        &s_sockets,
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
    let state = GameState::new_watchtower(42, &reg).unwrap();
    for g in &state.ground_items {
        assert!(
            state
                .grid
                .can_place_footprint(Footprint::new(g.x, g.y, 1, 1)),
            "{} at ({}, {}) is not on walkable floor",
            g.item.def_id(),
            g.x,
            g.y
        );
    }
}

#[test]
fn test_persistent_corpses_and_force_scaled_death_info() {
    use rpg_core::ZoneId;
    let reg = load_reg();

    // 1. Compare impact force across weapons & stances on identical target
    let kill_with_weapon = |weapon_id: &str, stance_id: &str| -> (f32, [f32; 2], GameState) {
        let mut s = GameState::new_watchtower(42, &reg).unwrap();
        let cap_id = s.actors.iter().find(|a| a.role == "captain").unwrap().id;
        for a in &mut s.actors {
            if !a.is_player && a.id != cap_id {
                a.hp = 0;
            }
        }
        // Equip requested weapon from inventory or instantiate if needed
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
                PlayerAction::EquipItem {
                    instance_id: wid,
                    slot: None,
                },
            );
        }
        s.actors[0].stance_id = stance_id.to_string();

        // Place player west of captain at (28, 23) vs captain at (30, 23) -> impulse dir ~ (+1, 0)
        s.actors[0].footprint = Footprint::new(28, 23, 2, 2);
        if let Some(cap) = s.actors.iter_mut().find(|a| a.id == cap_id) {
            cap.hp = 1;
            cap.facing = (1, 0); // face away so shield never blocks
        }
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
        (di.impact_force, di.impulse_dir, s)
    };

    let (f_dagger, _, _) = kill_with_weapon("rondel_dagger", "balanced");
    let (f_sword, _, _) = kill_with_weapon("arming_sword", "balanced");
    let (f_hammer, _, mut state_hammer) = kill_with_weapon("raven_warhammer", "balanced");
    let (f_heavy_hammer, _, _) = kill_with_weapon("raven_warhammer", "overhead_heavy");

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
        .find(|a| a.role == "captain")
        .unwrap()
        .footprint;
    let cap_id = state_hammer
        .actors
        .iter()
        .find(|a| a.role == "captain")
        .unwrap()
        .id;
    assert!(state_hammer.is_footprint_free(cap_fp, None));
    assert!(state_hammer.can_player_rest());
    assert!(!state_hammer
        .initiative_queue(&reg, 20)
        .iter()
        .any(|e| e.actor_id == cap_id));

    // Walk over the corpse tile freely
    let h_before_transition = state_hash(&state_hammer);
    state_hammer
        .transition_to_zone(ZoneId::Village, (0, 0), &reg)
        .unwrap();
    state_hammer
        .transition_to_zone(ZoneId::Keep, (28, 23), &reg)
        .unwrap();
    let cap_after = state_hammer
        .actors
        .iter()
        .find(|a| a.id == cap_id)
        .expect("corpse must persist across Keep -> Village -> Keep zone transitions");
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
    for seed in 1..=30u64 {
        let mut s = GameState::new_watchtower(seed, &reg).unwrap();
        let bandit_id = s
            .actors
            .iter()
            .find(|a| a.role == "skirmisher")
            .expect("watchtower has a bandit skirmisher")
            .id;
        for a in &mut s.actors {
            if !a.is_player && a.id != bandit_id {
                a.hp = 0;
            }
        }
        s.actors[0].footprint = Footprint::new(28, 23, 2, 2);
        s.actors[0].facing = (1, 0);
        if let Some(b) = s.actors.iter_mut().find(|a| a.id == bandit_id) {
            b.footprint = Footprint::new(30, 23, 2, 2);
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
    for seed in 1..=25u64 {
        let mut s = GameState::new_watchtower(seed, &reg).unwrap();
        let bandit_id = s
            .actors
            .iter()
            .find(|a| a.role == "skirmisher")
            .unwrap()
            .id;
        for a in &mut s.actors {
            if !a.is_player && a.id != bandit_id {
                a.hp = 0;
            }
        }
        s.actors[0].footprint = Footprint::new(28, 23, 2, 2);
        s.actors[0].facing = (1, 0);
        if let Some(b) = s.actors.iter_mut().find(|a| a.id == bandit_id) {
            b.footprint = Footprint::new(30, 23, 2, 2);
            b.facing = (-1, 0);
            b.aggression = 1.0;
            b.next_act_tick = 0;
            // Pre-stage an attack about to land mid-step
            b.pending_attack = Some(rpg_core::actor::PendingAttack {
                attack_id: 99,
                target_ids: vec![1],
                start_tick: 0,
                impact_tick: 20,
                end_tick: 60,
                resolved: false,
                weapon_def_id: "bandit_shortsword".into(),
                stance_id: "balanced".into(),
                flanking: false,
                outcome_tag: None,
                ammo_def_id: None,
                is_backstab: false,
                backstab_mult: 0.0,
            });
            b.next_act_tick = 60;
        }
        s.recompute_fov();
        // Move vertically to stay within weapon reach while actively moving at impact_tick=20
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
fn test_simplified_combat_block_parry_interrupt_and_counter() {
    use rand::SeedableRng;
    use rand_chacha::ChaCha8Rng;
    use rpg_core::combat::{
        block_and_parry_chances, interrupt_chance, resolve_attack_with_defense, roll_defense,
        DefenseResult,
    };

    let reg = load_reg();

    let setup_bandit_1v1 = |seed: u64| -> (GameState, u64) {
        let mut s = GameState::new_watchtower(seed, &reg).unwrap();
        let bandit_id = s
            .actors
            .iter()
            .find(|a| a.role == "skirmisher")
            .expect("watchtower has a bandit skirmisher")
            .id;
        for a in &mut s.actors {
            if !a.is_player && a.id != bandit_id {
                a.hp = 0;
            }
        }
        s.actors[0].footprint = Footprint::new(28, 23, 2, 2);
        s.actors[0].facing = (1, 0);
        if let Some(b) = s.actors.iter_mut().find(|a| a.id == bandit_id) {
            b.footprint = Footprint::new(30, 23, 2, 2);
            b.facing = (-1, 0);
            b.hp = 120;
            b.max_hp = 120;
            b.aggression = 1.0;
            b.next_act_tick = 0;
        }
        s.recompute_fov();
        (s, bandit_id)
    };

    // 1. Block vs Parry scales with defender skill across many deterministic seeds.
    let (s_ref, b_id) = setup_bandit_1v1(42);
    let att_ref = s_ref.actors[0].clone();
    let mut def_low = s_ref.actors.iter().find(|a| a.id == b_id).unwrap().clone();
    let mut def_high = def_low.clone();
    def_low.set_skill_level(rpg_core::SkillKind::BlockArmour, 20);
    def_low.set_skill_level(rpg_core::SkillKind::Melee, 20);
    def_high.set_skill_level(rpg_core::SkillKind::BlockArmour, 90);
    def_high.set_skill_level(rpg_core::SkillKind::Melee, 90);

    let mut rng_low = ChaCha8Rng::seed_from_u64(101);
    let mut rng_high = ChaCha8Rng::seed_from_u64(101);
    let mut low_parries = 0usize;
    let mut high_parries = 0usize;
    for _ in 0..500 {
        if matches!(
            roll_defense(&att_ref, &def_low, &reg, &mut rng_low),
            DefenseResult::Parried
        ) {
            low_parries += 1;
        }
        if matches!(
            roll_defense(&att_ref, &def_high, &reg, &mut rng_high),
            DefenseResult::Parried
        ) {
            high_parries += 1;
        }
    }
    assert!(
        high_parries > low_parries,
        "High-skill defender ({high_parries}) must parry more than low-skill ({low_parries})"
    );
    let (b_low, p_low) = block_and_parry_chances(55, 20, 0.25, &reg.combat);
    let (b_high, p_high) = block_and_parry_chances(55, 90, 0.25, &reg.combat);
    assert!(b_high > b_low && p_high > p_low);

    // 2. Blocked hit takes strictly less damage than open hit; parried hit takes 0 damage.
    let weapon = reg.weapons.get("arming_sword").unwrap();
    let mut def_open = def_low.clone();
    let mut def_blk = def_low.clone();
    let mut def_par = def_low.clone();
    let o_open = resolve_attack_with_defense(
        &att_ref,
        &mut def_open,
        weapon,
        None,
        None,
        false,
        DefenseResult::Open,
        &reg,
        &mut ChaCha8Rng::seed_from_u64(7),
    );
    let o_blk = resolve_attack_with_defense(
        &att_ref,
        &mut def_blk,
        weapon,
        None,
        None,
        false,
        DefenseResult::Blocked { with_shield: true },
        &reg,
        &mut ChaCha8Rng::seed_from_u64(7),
    );
    let o_par = resolve_attack_with_defense(
        &att_ref,
        &mut def_par,
        weapon,
        None,
        None,
        false,
        DefenseResult::Parried,
        &reg,
        &mut ChaCha8Rng::seed_from_u64(7),
    );
    assert!(o_blk.blocked && !o_blk.parried && o_blk.total_damage < o_open.total_damage);
    assert!(o_par.parried && o_par.total_damage == 0);

    // 3. Interrupt chance increases with damage and attacker skill.
    let ic_low = interrupt_chance(40, 50, 5, 100, 8, 0, &reg.combat);
    let ic_high_dmg = interrupt_chance(40, 50, 35, 100, 8, 0, &reg.combat);
    let ic_high_skill = interrupt_chance(80, 50, 5, 100, 8, 0, &reg.combat);
    assert!(ic_high_dmg > ic_low);
    assert!(ic_high_skill > ic_low);

    // 4. Live mid-attack interrupt cancels the bandit's pending attack and prevents its damage.
    let mut saw_interrupt = false;
    for seed in 1..=60u64 {
        let (mut s, bid) = setup_bandit_1v1(seed);
        let p_hp0 = s.actors[0].hp;
        if let Some(b) = s.actors.iter_mut().find(|a| a.id == bid) {
            b.combat_skill = 10;
            b.pending_attack = Some(rpg_core::actor::PendingAttack {
                attack_id: 55,
                target_ids: vec![1],
                start_tick: 0,
                impact_tick: 70, // lands after player's arming sword impact (~40)
                end_tick: 110,
                resolved: false,
                weapon_def_id: "bandit_shortsword".into(),
                stance_id: "balanced".into(),
                flanking: false,
                outcome_tag: None,
                ammo_def_id: None,
                is_backstab: false,
                backstab_mult: 0.0,
            });
            b.next_act_tick = 110;
        }
        s.actors[0].combat_skill = 95;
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
        if interrupted {
            saw_interrupt = true;
            assert_eq!(
                s.actors[0].hp, p_hp0,
                "Interrupted bandit must not deal damage from cancelled swing"
            );
            let b_after = s.actors.iter().find(|a| a.id == bid).unwrap();
            assert!(
                b_after
                    .pending_attack
                    .as_ref()
                    .is_none_or(|pa| pa.outcome_tag.as_deref() == Some("interrupted"))
            );
            break;
        }
    }
    assert!(saw_interrupt, "Expected at least one mid-attack interrupt across seeds");

    // 5. Counter-attack on a staggered actor is never blocked/parried and has no riposte bonus.
    let (mut s_cnt, bid_cnt) = setup_bandit_1v1(42);
    if let Some(b) = s_cnt.actors.iter_mut().find(|a| a.id == bid_cnt) {
        b.stagger_until_tick = 500;
        b.next_act_tick = 500;
    }
    let evs_cnt = step_action(&mut s_cnt, &reg, PlayerAction::Attack { target_id: bid_cnt });
    let cnt_outcome = evs_cnt.iter().find_map(|e| match e {
        GameEvent::AttackResolved {
            attacker_id: 1,
            outcome,
            ..
        } => Some(outcome),
        _ => None,
    });
    let cnt_outcome = cnt_outcome.expect("counter attack must resolve");
    assert!(!cnt_outcome.blocked && !cnt_outcome.parried);
    assert!(
        !cnt_outcome.notes.iter().any(|n| n.contains("Riposte")),
        "Counter attacks must not apply a riposte bonus: {:?}",
        cnt_outcome.notes
    );

    // 6. Dodge and SwitchStance actions do not deserialize.
    assert!(toml::from_str::<PlayerAction>("type = \"Dodge\"").is_err());
    assert!(toml::from_str::<PlayerAction>("type = \"SwitchStance\"\nstance_id = \"balanced\"").is_err());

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
    let mut state = GameState::new_watchtower(101, &reg).unwrap();

    // 1. Starter player has hunting_bow and iron_arrows (qty 20) in inventory.
    let bow_id = state
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .find(|i| i.def_id() == "hunting_bow")
        .expect("player starts with hunting_bow")
        .instance_id;
    let arrow_item = state
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .find(|i| i.def_id() == "iron_arrows")
        .expect("player starts with iron_arrows");
    assert_eq!(arrow_item.quantity, 20);
    assert_eq!(
        state.player().unwrap().ammo_count_for_type("arrow", &reg),
        20
    );
    let arrow_id = arrow_item.instance_id;

    // 2. Equipping arrows directly is rejected cleanly.
    let equip_arrow_evs = step_action(
        &mut state,
        &reg,
        PlayerAction::EquipItem {
            instance_id: arrow_id,
            slot: None,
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
        PlayerAction::EquipItem {
            instance_id: bow_id,
            slot: None,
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
        let mut s = GameState::new_watchtower(101, &reg).unwrap();
        let bid = s
            .player()
            .unwrap()
            .inventory
            .iter_items()
            .find(|i| i.def_id() == "hunting_bow")
            .unwrap()
            .instance_id;
        step_action(
            &mut s,
            &reg,
            PlayerAction::EquipItem {
                instance_id: bid,
                slot: None,
            },
        );
        let target_id = s.actors.iter().find(|a| a.role == "skirmisher").unwrap().id;
        // Clear line of sight on open floor at distance 6
        s.actors[0].footprint = Footprint::new(22, 23, 2, 2);
        if let Some(t) = s.actors.iter_mut().find(|a| a.id == target_id) {
            t.footprint = Footprint::new(30, 23, 2, 2);
            t.hp = 40;
            t.max_hp = 40;
        }
        let p_fp = s.actors[0].footprint;
        let t_fp = s
            .actors
            .iter()
            .find(|a| a.id == target_id)
            .unwrap()
            .footprint;
        assert!(p_fp.edge_distance(t_fp) > 2);
        let pre_hp = s.actors.iter().find(|a| a.id == target_id).unwrap().hp;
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
        assert_eq!(s.player().unwrap().ammo_count_for_type("arrow", &reg), 19);
        state_hash(&s)
    };
    assert_eq!(run_shot(), run_shot());

    // 5. No LOS blocks the ranged shot with 0 arrow & 0 stamina cost.
    let target_id = state
        .actors
        .iter()
        .find(|a| a.role == "skirmisher")
        .unwrap()
        .id;
    state.actors[0].footprint = Footprint::new(22, 23, 2, 2);
    if let Some(t) = state.actors.iter_mut().find(|a| a.id == target_id) {
        t.footprint = Footprint::new(30, 23, 2, 2);
    }
    state.grid.set(26, 23, TileKind::Wall);
    state.grid.set(26, 24, TileKind::Wall);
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
        20
    );

    // 6. Out of ammo rejects the shot with 0 stamina & 0 tick cost.
    state.grid.set(26, 23, TileKind::Floor);
    state.grid.set(26, 24, TileKind::Floor);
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
