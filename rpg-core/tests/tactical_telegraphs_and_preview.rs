use std::path::Path;

use rpg_core::actor::TelegraphedAttack;
use rpg_core::combat::compute_weapon_telegraph_tiles;
use rpg_core::{
    preview_action, step_action, AbilityAllocation, ContentRegistry, GameEvent, GameState,
    PlayerAction,
};

fn load_reg() -> ContentRegistry {
    let dir = if Path::new("data").is_dir() {
        Path::new("data")
    } else {
        Path::new("../data")
    };
    ContentRegistry::load_from_dir(dir).expect("load data registry")
}

#[test]
fn test_weapon_telegraph_shapes_are_distinct() {
    let reg = load_reg();
    let state = GameState::new_dungeon_with_allocation(42, AbilityAllocation::new(4, 3, 3), &reg)
        .expect("dungeon");
    let att = rpg_core::grid::Footprint::new(26, 28, 2, 2);
    let tgt = rpg_core::grid::Footprint::new(26, 26, 2, 2);

    let front = compute_weapon_telegraph_tiles(&state.grid, att, tgt, 2, "front");
    let line = compute_weapon_telegraph_tiles(&state.grid, att, tgt, 3, "line");
    let arc = compute_weapon_telegraph_tiles(&state.grid, att, tgt, 2, "arc");

    assert!(!front.is_empty());
    assert!(line.len() > front.len(), "spear line should reach deeper than front");
    assert!(arc.len() > front.len(), "axe arc should be wider than front");
}

#[test]
fn test_telegraph_graze_friendly_fire_and_fixed_block() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon_with_loadout(
        42,
        AbilityAllocation::new(10, 0, 0),
        &["battle_axe".to_string()],
        &reg,
    )
    .expect("dungeon");

    // Place player in open Garrison Hall area and two enemies nearby
    let p_idx = state.actors.iter().position(|a| a.is_player).unwrap();
    state.actors[p_idx].footprint = rpg_core::grid::Footprint::new(26, 28, 2, 2);
    state.actors[p_idx].facing = (0, -1);

    let enemy_indices: Vec<usize> = state
        .actors
        .iter()
        .enumerate()
        .filter(|&(_, a)| {
            !a.is_player
                && a.is_alive()
                && a.disposition == rpg_core::Disposition::Hostile
                && a.footprint.w == 2
        })
        .map(|(i, _)| i)
        .take(2)
        .collect();
    let att_idx = enemy_indices[0];
    let ally_idx = enemy_indices[1];

    // Attacker winds up a tile-locked slam covering the right half of player (graze!) + full ally (friendly fire!)
    state.actors[att_idx].footprint = rpg_core::grid::Footprint::new(26, 24, 2, 2);
    state.actors[ally_idx].footprint = rpg_core::grid::Footprint::new(28, 28, 2, 2);
    let now = state.world_tick;
    let exec_tick = now + 20;
    let tiles = vec![
        (27, 28), (27, 29), // overlaps ONLY right half (2 of 4 cells) of player -> 50% graze
        (28, 28), (29, 28), (28, 29), (29, 29), // full overlap of ally -> friendly fire!
    ];
    state.actors[att_idx].telegraph = Some(TelegraphedAttack {
        attack_name: "Test Slam".to_string(),
        target_tiles: tiles,
        raw_blunt: 24,
        stagger_power: 30,
        executes_at_tick: exec_tick,
        shape: "slam".to_string(),
        weapon_def_id: "ogre_greatclub".to_string(),
        stance_id: "overhead_heavy".to_string(),
        push_dir: Some((0, 1)),
        push_tiles: 0,
        recovery_ticks: 100,
    });
    state.actors[att_idx].next_act_tick = exec_tick;

    // Preview Wait (fixed Block + Graze + Friendly Fire)
    let prev = preview_action(&state, &reg, &PlayerAction::Wait);
    assert!(prev.player_blocked, "waiting facing attacker must apply fixed block");
    assert!(prev.player_grazed, "partial overlap must trigger 50% graze");
    assert!(prev.player_block_saved > 0, "block must save positive HP");
    assert!(
        prev.targets.iter().any(|t| t.actor_id == state.actors[ally_idx].id && t.friendly_fire && t.damage > 0),
        "friendly fire must damage ally standing in telegraph"
    );

    // Execute the exact same Wait and verify preview == actual
    let ally_id = state.actors[ally_idx].id;
    let p_hp_before = state.actors[p_idx].hp;
    let ally_hp_before = state.actors[ally_idx].hp;
    let events = step_action(&mut state, &reg, PlayerAction::Wait);

    let actual_p_loss = p_hp_before - state.actors[p_idx].hp;
    let actual_ally_loss = ally_hp_before - state.actors.iter().find(|a| a.id == ally_id).unwrap().hp;
    assert_eq!(prev.player_hp_loss, actual_p_loss, "preview player HP loss must match actual");
    assert_eq!(
        prev.targets.iter().find(|t| t.actor_id == ally_id).unwrap().damage,
        actual_ally_loss,
        "preview friendly-fire damage must match actual"
    );
    assert!(events.iter().any(|e| matches!(e, GameEvent::TelegraphExecuted { hits, .. } if *hits >= 2)));
}

#[test]
fn test_preview_matches_actual_for_attack_and_knockback() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon_with_loadout(
        42,
        AbilityAllocation::new(10, 0, 0),
        &["raven_warhammer".to_string()],
        &reg,
    )
    .expect("dungeon");

    let p_idx = state.actors.iter().position(|a| a.is_player).unwrap();
    let e_idx = state.actors.iter().position(|a| !a.is_player && a.is_alive()).unwrap();
    state.actors[p_idx].footprint = rpg_core::grid::Footprint::new(26, 28, 2, 2);
    state.actors[e_idx].footprint = rpg_core::grid::Footprint::new(26, 25, 2, 2);
    let e_id = state.actors[e_idx].id;
    let e_hp_before = state.actors[e_idx].hp;

    let action = PlayerAction::Attack { target_id: e_id };
    let prev = preview_action(&state, &reg, &action);
    let _events = step_action(&mut state, &reg, action);

    let e_after = state.actors.iter().find(|a| a.id == e_id).unwrap();
    let actual_dmg = (e_hp_before - e_after.hp).max(0);
    let t_prev = prev
        .targets
        .iter()
        .find(|t| t.actor_id == e_id)
        .expect("target in preview");
    assert_eq!(t_prev.damage, actual_dmg, "preview damage must equal actual damage");
    assert_eq!(
        t_prev.to_pos,
        (e_after.footprint.x, e_after.footprint.y),
        "preview knockback destination must match actual position"
    );
}

#[test]
fn test_8way_melee_telegraph_always_overlaps_target_footprint() {
    let reg = load_reg();
    let state = GameState::new_dungeon_with_allocation(42, AbilityAllocation::new(4, 3, 3), &reg)
        .expect("dungeon");
    // Open center of Garrison Hall
    let att = rpg_core::grid::Footprint::new(26, 26, 2, 2);
    let offsets = [
        (0, -2), (2, -2), (2, 0), (2, 2),
        (0, 2), (-2, 2), (-2, 0), (-2, -2),
    ];
    for &(ox, oy) in &offsets {
        let tgt = att.shifted(ox, oy);
        for &(shape, reach) in &[("front", 2u32), ("line", 3u32), ("arc", 2u32), ("slam", 3u32)] {
            let tiles = compute_weapon_telegraph_tiles(&state.grid, att, tgt, reach, shape);
            let overlaps = tiles.iter().any(|&(tx, ty)| tgt.contains(tx, ty));
            assert!(
                overlaps,
                "shape={shape} reach={reach} offset=({ox},{oy}) must overlap target footprint on windup start; tiles={tiles:?}"
            );
        }
    }
}

#[test]
fn test_warhammer_cannot_stunlock_boss_varek() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon_with_loadout(
        42,
        AbilityAllocation::new(10, 0, 0),
        &["raven_warhammer".to_string()],
        &reg,
    )
    .expect("dungeon");

    let p_idx = state.actors.iter().position(|a| a.is_player).unwrap();
    let v_idx = state
        .actors
        .iter()
        .position(|a| a.role == "dungeon_warlord")
        .expect("warlord");
    state.actors[p_idx].footprint = rpg_core::grid::Footprint::new(28, 16, 2, 2);
    state.actors[v_idx].footprint = rpg_core::grid::Footprint::new(27, 11, 4, 4);
    let v_id = state.actors[v_idx].id;

    let evs = step_action(&mut state, &reg, PlayerAction::Attack { target_id: v_id });
    let heavy_staggered = evs.iter().any(|e| match e {
        GameEvent::AttackResolved {
            defender_id,
            outcome,
            ..
        } if *defender_id == v_id => outcome.notes.iter().any(|n| n == "Heavy stagger!"),
        _ => false,
    });
    assert!(
        !heavy_staggered,
        "Iron War Pick (stagger_power 22) must not Heavy stagger! high-poise boss Warlord Varek"
    );
}

#[test]
fn test_hostile_gatehouse_warden_engages_in_combat() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon_with_loadout(
        42,
        AbilityAllocation::new(4, 3, 3),
        &["arming_sword".to_string()],
        &reg,
    )
    .expect("dungeon");

    let p_idx = state.actors.iter().position(|a| a.is_player).unwrap();
    let w_idx = state
        .actors
        .iter()
        .position(|a| a.role == "dungeon_gatekeeper")
        .expect("Gatehouse Warden");
    let w_id = state.actors[w_idx].id;
    let w_fp = state.actors[w_idx].footprint;

    // Place player adjacent to Gatehouse Warden and provoke via attack
    state.actors[p_idx].footprint = w_fp.shifted(-2, 0);
    let attack_evs = step_action(&mut state, &reg, PlayerAction::Attack { target_id: w_id });

    // Confirm Warden turned Hostile and actively engages (not stuck in pacified_idle)
    let w_after_hit = state.actors.iter().find(|a| a.id == w_id).unwrap();
    assert_eq!(w_after_hit.disposition, rpg_core::Disposition::Hostile);

    let is_warden_combat = |e: &GameEvent| match e {
        GameEvent::EnemyDecisionMade {
            actor_id,
            decision,
            ..
        } if *actor_id == w_id => decision != "pacified_idle" && decision != "idle",
        GameEvent::TelegraphStarted { actor_id, .. } if *actor_id == w_id => true,
        GameEvent::AttackStarted { attacker_id, .. } if *attacker_id == w_id => true,
        _ => false,
    };
    let mut engaged = attack_evs.iter().any(is_warden_combat);
    for _ in 0..6 {
        if engaged {
            break;
        }
        let evs = step_action(&mut state, &reg, PlayerAction::Wait);
        if evs.iter().any(is_warden_combat) {
            engaged = true;
            break;
        }
    }
    assert!(
        engaged,
        "Hostile Gatehouse Warden must engage as TacticalSoldier instead of staying in pacified_idle (warden={:?}, last_events={:?})",
        state.actors.iter().find(|a| a.id == w_id).map(|a| (a.hp, a.alert_state, a.disposition, a.next_act_tick, a.stagger_until_tick)),
        &state.event_history[state.event_history.len().saturating_sub(12)..]
    );
}

#[test]
fn test_warlord_takes_cover_when_sniped_through_narrow_doorway() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon_with_loadout(
        42,
        AbilityAllocation::new(0, 0, 10),
        &["hunting_bow".to_string()],
        &reg,
    )
    .expect("dungeon");

    // Unlock Door #5 (Iron Garrison Gate at y=19), place player at [28, 20], and open it
    for d in state.doors.values_mut() {
        if d.door_id == 5 {
            d.locked = false;
        }
    }
    let p_idx = state.actors.iter().position(|a| a.is_player).unwrap();
    state.actors[p_idx].footprint = rpg_core::grid::Footprint::new(28, 20, 2, 2);
    let _ = step_action(&mut state, &reg, PlayerAction::ToggleDoor { door_id: Some(5) });

    let v_idx = state
        .actors
        .iter()
        .position(|a| a.role == "dungeon_warlord")
        .expect("Warlord Varek");
    let v_id = state.actors[v_idx].id;
    let v_start = (state.actors[v_idx].footprint.x, state.actors[v_idx].footprint.y);

    // Shoot Varek from outside the 2-tile doorway; over the next few turns he must move to take cover
    let mut took_cover = false;
    let mut moved_from_start = false;
    for _ in 0..6 {
        let evs = step_action(&mut state, &reg, PlayerAction::Attack { target_id: v_id });
        if evs.iter().any(|e| {
            matches!(
                e,
                GameEvent::EnemyDecisionMade { actor_id, decision, .. }
                    if *actor_id == v_id && decision == "take_cover"
            )
        }) {
            took_cover = true;
        }
        if let Some(v) = state.actors.iter().find(|a| a.id == v_id) {
            if (v.footprint.x, v.footprint.y) != v_start {
                moved_from_start = true;
            }
        }
        if took_cover && moved_from_start {
            break;
        }
    }
    assert!(
        took_cover && moved_from_start,
        "4x4 Warlord Varek must step toward cover instead of freezing Idle when sniped through a 2-tile doorway"
    );
}

#[test]
fn test_parry_consumes_stamina_and_respects_cooldown() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon_with_loadout(
        42,
        AbilityAllocation::new(4, 3, 3),
        &["rondel_dagger".to_string()],
        &reg,
    )
    .expect("dungeon");

    let p_idx = state.actors.iter().position(|a| a.is_player).unwrap();
    let e_idx = state
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry")
        .expect("sword sentry");
    let e_id = state.actors[e_idx].id;
    state.actors[p_idx].footprint = rpg_core::grid::Footprint::new(26, 37, 2, 2);
    state.actors[e_idx].footprint = rpg_core::grid::Footprint::new(28, 37, 2, 2);
    state.actors[e_idx].facing = (-1, 0);
    state.actors[e_idx].combat_skill = 40; // threshold = 8 >= dagger stagger 4
    let st_before = state.actors[e_idx].stamina;

    // First swing: idle facing sword sentry parries cleanly and spends PARRY_STAMINA_COST
    let evs1 = step_action(&mut state, &reg, PlayerAction::Attack { target_id: e_id });
    let parried1 = evs1.iter().any(|e| {
        matches!(e, GameEvent::AttackResolved { defender_id, outcome, .. } if *defender_id == e_id && outcome.parried)
    });
    assert!(parried1, "first idle front dagger attack should be parried");
    let e_after1 = state.actors.iter().find(|a| a.id == e_id).unwrap();
    assert!(e_after1.stamina < st_before, "parry must consume defender stamina");
    assert!(e_after1.last_parry_tick > 0, "parry must record last_parry_tick cooldown");

    // Second immediate check within PARRY_COOLDOWN_TICKS cannot parry again
    let def2 = rpg_core::combat::roll_defense_for_attack_at(
        &state.actors[p_idx],
        e_after1,
        false,
        e_after1.last_parry_tick + 20,
        &reg,
        &mut state.rng,
    );
    assert_ne!(
        def2,
        rpg_core::combat::DefenseResult::Parried,
        "parry must not trigger again during PARRY_COOLDOWN_TICKS"
    );
}

#[test]
fn test_strength_scales_melee_and_captain_axe_uses_arc_telegraph() {
    let reg = load_reg();
    // 1. High Strength deals strictly more melee damage than 0 Strength with same weapon
    let mut s_low = GameState::new_dungeon_with_loadout(
        42,
        AbilityAllocation::new(0, 0, 10),
        &["arming_sword".to_string()],
        &reg,
    )
    .expect("low str");
    let mut s_hi = GameState::new_dungeon_with_loadout(
        42,
        AbilityAllocation::new(10, 0, 0),
        &["arming_sword".to_string()],
        &reg,
    )
    .expect("hi str");
    let sword = reg.weapons.get("arming_sword").unwrap();
    let stance = reg.stances.get("balanced");
    let p_low = s_low.player().unwrap().clone();
    let p_hi = s_hi.player().unwrap().clone();
    let mut d1 = s_low.actors.iter().find(|a| a.role == "dungeon_warlord").unwrap().clone();
    let mut d2 = d1.clone();
    let o_low = rpg_core::combat::resolve_attack_full(
        &p_low, &mut d1, sword, stance, None, false, rpg_core::combat::DefenseResult::Open, None, &reg, &mut s_low.rng,
    );
    let o_hi = rpg_core::combat::resolve_attack_full(
        &p_hi, &mut d2, sword, stance, None, false, rpg_core::combat::DefenseResult::Open, None, &reg, &mut s_hi.rng,
    );
    assert!(
        o_hi.total_damage > o_low.total_damage,
        "STR 10 melee ({}) must out-damage STR 0 ({})",
        o_hi.total_damage,
        o_low.total_damage
    );

    // 2. Ironcrown Captain (battle_axe) now initiates an `arc` tile-locked telegraph
    let mut state = GameState::new_dungeon_with_loadout(
        42,
        AbilityAllocation::new(4, 3, 3),
        &["arming_sword".to_string()],
        &reg,
    )
    .expect("dungeon");
    let p_idx = state.actors.iter().position(|a| a.is_player).unwrap();
    let c_idx = state
        .actors
        .iter()
        .position(|a| a.role == "dungeon_captain")
        .expect("Ironcrown Captain");
    let c_id = state.actors[c_idx].id;
    let c_fp = state.actors[c_idx].footprint;
    state.actors[p_idx].footprint = c_fp.shifted(0, 2);
    state.actors[c_idx].alert_state = rpg_core::AlertState::Alerted;
    state.actors[c_idx].disposition = rpg_core::Disposition::Hostile;
    state.actors[c_idx].challenged_player = true;
    state.actors[c_idx].next_act_tick = state.world_tick + 10;

    let mut saw_arc = false;
    for _ in 0..4 {
        let _ = step_action(&mut state, &reg, PlayerAction::Wait);
        if let Some(cap) = state.actors.iter().find(|a| a.id == c_id) {
            if cap.telegraph.as_ref().is_some_and(|t| t.shape == "arc") {
                saw_arc = true;
                break;
            }
        }
    }
    assert!(saw_arc, "Ironcrown Captain with battle_axe must start an arc tile-locked telegraph");
}

#[test]
fn test_cleave_secondary_hit_kills_low_hp_enemy_and_never_heals() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon_with_loadout(
        42,
        AbilityAllocation::new(10, 0, 0),
        &["battle_axe".to_string()],
        &reg,
    )
    .expect("dungeon");

    let p_idx = state.actors.iter().position(|a| a.is_player).unwrap();
    let enemies: Vec<usize> = state
        .actors
        .iter()
        .enumerate()
        .filter(|&(_, a)| !a.is_player && a.is_alive() && a.footprint.w == 2)
        .map(|(i, _)| i)
        .take(2)
        .collect();
    let primary_idx = enemies[0];
    let secondary_idx = enemies[1];
    let primary_id = state.actors[primary_idx].id;
    let secondary_id = state.actors[secondary_idx].id;

    state.actors[p_idx].footprint = rpg_core::grid::Footprint::new(26, 28, 2, 2);
    state.actors[primary_idx].footprint = rpg_core::grid::Footprint::new(26, 26, 2, 2);
    state.actors[secondary_idx].footprint = rpg_core::grid::Footprint::new(28, 26, 2, 2);
    state.actors[primary_idx].disposition = rpg_core::Disposition::Hostile;
    state.actors[secondary_idx].disposition = rpg_core::Disposition::Hostile;
    // Strip secondary armour and set HP low enough that 65% cleave must kill cleanly
    state.actors[secondary_idx].equipment.armour.clear();
    state.actors[secondary_idx].hp = 4;

    let _ = step_action(&mut state, &reg, PlayerAction::Attack { target_id: primary_id });
    let sec = state.actors.iter().find(|a| a.id == secondary_id).unwrap();
    assert!(
        !sec.is_alive() && sec.hp == 0,
        "secondary cleave target with 4 HP must die, not heal/resurrect (got hp={})",
        sec.hp
    );
}

#[test]
fn test_telegraph_cannot_project_or_hit_through_wall_or_closed_door() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon_with_allocation(42, AbilityAllocation::new(4, 3, 3), &reg)
        .expect("dungeon");

    // Erect a 1-tile wall separating (26,28) attacker from (26,25) target
    for x in 24..=30 {
        state.grid.set(x, 27, rpg_core::grid::TileKind::Wall);
    }
    let att = rpg_core::grid::Footprint::new(26, 28, 2, 2);
    let tgt = rpg_core::grid::Footprint::new(26, 25, 2, 2);
    for shape in ["front", "line", "arc", "slam"] {
        let tiles = compute_weapon_telegraph_tiles(&state.grid, att, tgt, 3, shape);
        assert!(
            !tiles.iter().any(|&(_, y)| y <= 26),
            "shape={shape} must not project through 1-tile wall at y=27; tiles={tiles:?}"
        );
    }

    // Even if a telegraph was already armed before a door slammed shut, execution must be blocked by LOS
    for x in 24..=30 {
        state
            .grid
            .set(x, 27, rpg_core::grid::TileKind::LinkedDoor { door_id: 99, open: false });
    }
    let p_idx = state.actors.iter().position(|a| a.is_player).unwrap();
    let e_idx = state
        .actors
        .iter()
        .position(|a| !a.is_player && a.is_alive() && a.disposition == rpg_core::Disposition::Hostile)
        .unwrap();
    state.actors[p_idx].footprint = tgt;
    state.actors[e_idx].footprint = att;
    let p_hp_before = state.actors[p_idx].hp;
    let exec_tick = state.world_tick + 20;
    state.actors[e_idx].telegraph = Some(TelegraphedAttack {
        attack_name: "Door-Blocked Slam".to_string(),
        target_tiles: vec![(26, 25), (27, 25), (26, 26), (27, 26)],
        raw_blunt: 24,
        stagger_power: 30,
        executes_at_tick: exec_tick,
        shape: "slam".to_string(),
        weapon_def_id: "ogre_greatclub".to_string(),
        stance_id: "overhead_heavy".to_string(),
        push_dir: Some((0, -1)),
        push_tiles: 0,
        recovery_ticks: 100,
    });
    state.actors[e_idx].next_act_tick = exec_tick;

    let _ = step_action(&mut state, &reg, PlayerAction::Wait);
    assert_eq!(
        state.actors[p_idx].hp, p_hp_before,
        "closed door must block telegraphed attack execution"
    );
}

#[test]
fn test_telegraph_wall_slam_staggers_player_and_parry_grants_counter_window() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon_with_loadout(
        42,
        AbilityAllocation::new(10, 0, 0),
        &["arming_sword".to_string()],
        &reg,
    )
    .expect("dungeon");

    // 1. Telegraph wall-slam on player must enforce full +90 tick stagger in timeline
    let p_idx = state.actors.iter().position(|a| a.is_player).unwrap();
    let e_idx = state
        .actors
        .iter()
        .position(|a| !a.is_player && a.is_alive() && a.disposition == rpg_core::Disposition::Hostile)
        .unwrap();
    // Put a wall directly behind player at y=30
    for x in 25..=29 {
        state.grid.set(x, 30, rpg_core::grid::TileKind::Wall);
    }
    state.actors[p_idx].footprint = rpg_core::grid::Footprint::new(26, 28, 2, 2);
    state.actors[p_idx].facing = (0, 1); // facing away so attack is not parried/blocked
    state.actors[e_idx].footprint = rpg_core::grid::Footprint::new(26, 26, 2, 2);
    let exec_tick = state.world_tick + 15;
    state.actors[e_idx].telegraph = Some(TelegraphedAttack {
        attack_name: "Slam".to_string(),
        target_tiles: vec![(26, 28), (27, 28), (26, 29), (27, 29)],
        raw_blunt: 12,
        stagger_power: 25,
        executes_at_tick: exec_tick,
        shape: "slam".to_string(),
        weapon_def_id: "raven_warhammer".to_string(),
        stance_id: "overhead_heavy".to_string(),
        push_dir: Some((0, 1)),
        push_tiles: 1,
        recovery_ticks: 100,
    });
    state.actors[e_idx].next_act_tick = exec_tick;

    // Acting mid-telegraph leaves the defender open (Wait would Smart-Block and prevent push)
    let e_id = state.actors[e_idx].id;
    let _ = step_action(&mut state, &reg, PlayerAction::Attack { target_id: e_id });
    assert!(
        state.world_tick >= exec_tick + 90,
        "telegraph wall-slam must advance timeline through full 90t stagger (world_tick={}, exec_tick={})",
        state.world_tick,
        exec_tick
    );

    // 2. Parrying a sword telegraph must immediately return control at exec_tick + 1
    let mut parry_state = GameState::new_dungeon_with_loadout(
        42,
        AbilityAllocation::new(10, 0, 0),
        &["arming_sword".to_string()],
        &reg,
    )
    .expect("dungeon");
    let pi = parry_state.actors.iter().position(|a| a.is_player).unwrap();
    let ei = parry_state
        .actors
        .iter()
        .position(|a| !a.is_player && a.is_alive() && a.disposition == rpg_core::Disposition::Hostile)
        .unwrap();
    parry_state.actors[pi].footprint = rpg_core::grid::Footprint::new(26, 28, 2, 2);
    parry_state.actors[pi].facing = (0, -1);
    parry_state.actors[pi].combat_skill = 80;
    parry_state.actors[ei].footprint = rpg_core::grid::Footprint::new(26, 26, 2, 2);
    let parry_exec = parry_state.world_tick + 10;
    parry_state.actors[ei].telegraph = Some(TelegraphedAttack {
        attack_name: "Arming Sword Slash".to_string(),
        target_tiles: vec![(26, 28), (27, 28), (26, 29), (27, 29)],
        raw_blunt: 4,
        stagger_power: 8,
        executes_at_tick: parry_exec,
        shape: "front".to_string(),
        weapon_def_id: "arming_sword".to_string(),
        stance_id: "balanced".to_string(),
        push_dir: Some((0, 1)),
        push_tiles: 0,
        recovery_ticks: 60,
    });
    parry_state.actors[ei].next_act_tick = parry_exec;

    let _ = step_action(&mut parry_state, &reg, PlayerAction::Wait);
    assert_eq!(
        parry_state.world_tick,
        parry_exec + 1,
        "parrying a telegraph must grant immediate counter turn at exec_tick + 1"
    );
}

#[test]
fn test_ammo_stacking_is_atomic_and_respects_quest_tags() {
    let reg = load_reg();
    let ammo_id = reg.ammo.keys().next().expect("at least one ammo def").clone();
    let max_stack = reg.ammo[&ammo_id].max_stack;
    assert!(max_stack >= 4);
    let mut stack1 = reg.instantiate_ammo(1, &ammo_id, None).expect("arrow");
    stack1.quantity = max_stack - 2;
    let (aw, ah) = stack1.grid_size(&reg);
    let mut grid = rpg_core::equipment::InventoryGrid::new(aw * 2, ah);
    grid.auto_place_item(stack1, &reg).expect("place stack1");

    // Fill the second cell with a full stack so no new stack slot exists
    let mut blocker = reg.instantiate_ammo(2, &ammo_id, None).expect("arrow2");
    blocker.quantity = max_stack;
    grid.auto_place_item(blocker, &reg).expect("place blocker");

    // Try adding 5 arrows: only 2 fit into stack1, remainder 3 has no free cell -> must Err WITHOUT mutating stack1!
    let mut incoming = reg.instantiate_ammo(3, &ammo_id, None).expect("arrow3");
    incoming.quantity = 5;
    assert!(grid.auto_place_or_stack_item(incoming, &reg).is_err());
    assert_eq!(
        grid.placements[0].item.quantity,
        max_stack - 2,
        "failed auto_place_or_stack_item must not partially mutate existing stack"
    );

    // Tagged ammo must not merge into untagged stack
    let mut grid2 = rpg_core::equipment::InventoryGrid::new(4, 2);
    let mut plain = reg.instantiate_ammo(10, &ammo_id, None).expect("plain");
    plain.quantity = 2;
    grid2.auto_place_item(plain, &reg).unwrap();
    let mut tagged = reg.instantiate_ammo(11, &ammo_id, None).expect("tagged");
    tagged.quantity = 2;
    tagged.quest_tag = Some("special_arrows".to_string());
    grid2.auto_place_or_stack_item(tagged, &reg).unwrap();
    assert_eq!(grid2.placements.len(), 2, "quest-tagged ammo must stay in its own stack");
}

#[test]
fn test_state_hash_sensitive_to_facing_action_and_telegraph_metadata() {
    let reg = load_reg();
    let s1 = GameState::new_dungeon_with_allocation(42, AbilityAllocation::new(4, 3, 3), &reg)
        .expect("dungeon");
    let base = rpg_core::state_hash(&s1);

    let mut m_face = s1.clone();
    m_face.actors[0].facing = (1, 0);
    assert_ne!(base, rpg_core::state_hash(&m_face), "facing must affect state_hash");

    let mut m_act = s1.clone();
    m_act.actors[0].action_end_tick += 10;
    assert_ne!(base, rpg_core::state_hash(&m_act), "action_end_tick must affect state_hash");

    let mut m_tel1 = s1.clone();
    m_tel1.actors[1].telegraph = Some(TelegraphedAttack {
        attack_name: "Slash".to_string(),
        target_tiles: vec![(10, 10)],
        raw_blunt: 5,
        stagger_power: 8,
        executes_at_tick: 100,
        shape: "front".to_string(),
        weapon_def_id: "arming_sword".to_string(),
        stance_id: "balanced".to_string(),
        push_dir: Some((0, 1)),
        push_tiles: 0,
        recovery_ticks: 60,
    });
    let mut m_tel2 = m_tel1.clone();
    m_tel2.actors[1].telegraph.as_mut().unwrap().shape = "arc".to_string();
    assert_ne!(
        rpg_core::state_hash(&m_tel1),
        rpg_core::state_hash(&m_tel2),
        "telegraph shape must affect state_hash"
    );
}

#[test]
fn test_vision_cone_matches_detection_for_noisy_armoured_player_in_shadow() {
    let reg = load_reg();
    // Heavy STR build wears noisy plate armour -> negative raw lit stealth
    let state = GameState::new_dungeon_with_allocation(42, AbilityAllocation::new(10, 0, 0), &reg)
        .expect("dungeon");
    let p = state.player().expect("player");
    let raw_lit = p.raw_stealth_lit(&reg);
    let eff_shadow = p.effective_stealth(true, &reg);
    assert!(
        raw_lit < 0,
        "heavy plate build should have negative raw lit stealth (got {raw_lit})"
    );
    assert_eq!(
        eff_shadow,
        (raw_lit + 20).max(0),
        "effective_stealth(true) must apply +20 shadow bonus before zero clamp"
    );
    assert!(
        eff_shadow < 20,
        "clamping before adding +20 would wrongly yield 20 instead of {eff_shadow}"
    );
}





