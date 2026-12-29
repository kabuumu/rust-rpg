use std::path::PathBuf;

use rpg_core::grid::Footprint;
use rpg_core::{
    state_hash, step_action, AlertState, CharacterCreationSpec, ContentRegistry, Disposition,
    GameEvent, GameState, PlayerAction,
};

fn load_reg() -> ContentRegistry {
    let dir = if PathBuf::from("data").is_dir() {
        PathBuf::from("data")
    } else {
        PathBuf::from("../data")
    };
    ContentRegistry::load_from_dir(&dir).expect("load registry")
}

fn spawn_test_enemy(
    state: &mut GameState,
    reg: &ContentRegistry,
    role: &str,
    x: i32,
    y: i32,
) -> u64 {
    let cdef = reg.first_creature_by_role(role).expect("creature role");
    let id = state.next_actor_id;
    state.next_actor_id += 1;
    let mut enemy = rpg_core::actor::Actor::from_creature_def(
        id,
        cdef,
        x,
        y,
        &mut state.next_item_id,
        reg,
    )
    .expect("spawn enemy");
    enemy.disposition = Disposition::Hostile;
    enemy.alert_state = AlertState::Alerted;
    enemy.hp = 120;
    enemy.max_hp = 120;
    enemy.next_act_tick = state.world_tick + 5000;
    state.actors.push(enemy);
    id
}

#[test]
fn test_starting_weapons_selection_ammo_and_validation() {
    let reg = load_reg();
    let mut bad = CharacterCreationSpec::level1_default(&reg);
    bad.starting_weapons = vec![
        "rondel_dagger".into(),
        "arming_sword".into(),
        "iron_spear".into(),
    ];

    // Reject >2 starting weapons
    assert!(GameState::new_dungeon_with_character(42, &bad, &reg).is_err());

    // Valid: iron_spear equipped in main_hand, hunting_bow in inventory + arrows
    let mut spec1 = CharacterCreationSpec::level1_default(&reg);
    spec1.starting_weapons = vec!["iron_spear".into(), "hunting_bow".into()];
    let s1 = GameState::new_dungeon_with_character(42, &spec1, &reg)
        .expect("valid 2-weapon loadout");
    let p = s1.player().unwrap();
    assert_eq!(
        p.equipment.main_hand.as_ref().map(|i| i.def_id()),
        Some("iron_spear")
    );
    assert!(
        p.inventory
            .placements
            .iter()
            .any(|pl| pl.item.def_id() == "hunting_bow"),
        "expected hunting_bow in inventory"
    );
    assert!(
        p.inventory
            .placements
            .iter()
            .any(|pl| reg.ammo.contains_key(pl.item.def_id())),
        "expected matching arrows in inventory for hunting_bow"
    );

    // state_hash distinguishes starting_weapons
    let mut spec2 = CharacterCreationSpec::level1_default(&reg);
    spec2.starting_weapons = vec!["battle_axe".into()];
    let s2 = GameState::new_dungeon_with_character(42, &spec2, &reg).expect("axe loadout");
    assert_ne!(state_hash(&s1), state_hash(&s2));
}

#[test]
fn test_battle_axe_cleaves_adjacent_hostile() {
    let reg = load_reg();
    let mut spec = CharacterCreationSpec::from_preset("fighter", &reg).unwrap();
    spec.starting_weapons = vec!["battle_axe".into()];
    let mut state = GameState::new_dungeon_with_character(42, &spec, &reg).unwrap();
    // Open courtyard spot inside Outer Bailey
    state.actors[0].footprint = Footprint::new(28, 60, 2, 2);
    let e1 = spawn_test_enemy(&mut state, &reg, "vermin", 28, 59);
    let e2 = spawn_test_enemy(&mut state, &reg, "vermin", 29, 59);
    let hp2_before = state.actors.iter().find(|a| a.id == e2).unwrap().hp;

    let mut events = step_action(&mut state, &reg, PlayerAction::Attack { target_id: e1 });
    for _ in 0..8 {
        if events
            .iter()
            .any(|e| matches!(e, GameEvent::AttackResolved { defender_id, .. } if *defender_id == e2))
        {
            break;
        }
        events.extend(step_action(&mut state, &reg, PlayerAction::Wait));
    }

    let hp2_after = state.actors.iter().find(|a| a.id == e2).unwrap().hp;
    assert!(hp2_after < hp2_before, "battle_axe cleave must damage adjacent hostile");
    assert!(events.iter().any(|e| matches!(
        e,
        GameEvent::AttackResolved { defender_id, outcome, .. }
            if *defender_id == e2 && outcome.notes.iter().any(|n| n == "Cleave")
    )));
}

#[test]
fn test_warhammer_push_and_wall_slam() {
    let reg = load_reg();
    let mut spec = CharacterCreationSpec::from_preset("fighter", &reg).unwrap();
    spec.starting_weapons = vec!["raven_warhammer".into()];
    let mut state = GameState::new_dungeon_with_character(42, &spec, &reg).unwrap();
    // 1. Open space push (2x2 target pushed north from y=58 to y=57)
    state.actors[0].footprint = Footprint::new(28, 60, 2, 2);
    let e_open = spawn_test_enemy(&mut state, &reg, "dungeon_sentry", 28, 58);
    let e_idx = state.actors.iter().position(|a| a.id == e_open).unwrap();
    state.actors[e_idx].equipment.off_hand = None;
    state.actors[e_idx].equipment.main_hand = None; // cannot parry push test

    let mut events = step_action(&mut state, &reg, PlayerAction::Attack { target_id: e_open });
    for _ in 0..8 {
        if events
            .iter()
            .any(|e| matches!(e, GameEvent::AttackResolved { defender_id, .. } if *defender_id == e_open))
        {
            break;
        }
        events.extend(step_action(&mut state, &reg, PlayerAction::Wait));
    }
    let after_open = state.actors.iter().find(|a| a.id == e_open).unwrap().footprint;
    assert_eq!(after_open.y, 57, "warhammer must push 2x2 target 1 tile north");

    // 2. Wall slam against southern wall of Outer Bailey (y=65 is baffle wall)
    let mut state2 = GameState::new_dungeon_with_character(42, &spec, &reg).unwrap();
    state2.actors[0].footprint = Footprint::new(22, 61, 2, 2);
    let e_wall = spawn_test_enemy(&mut state2, &reg, "dungeon_sentry", 22, 63);
    let w_idx = state2.actors.iter().position(|a| a.id == e_wall).unwrap();
    state2.actors[w_idx].equipment.off_hand = None;
    state2.actors[w_idx].equipment.main_hand = None;

    let mut events2 = step_action(&mut state2, &reg, PlayerAction::Attack { target_id: e_wall });
    for _ in 0..8 {
        if events2
            .iter()
            .any(|e| matches!(e, GameEvent::AttackResolved { defender_id, .. } if *defender_id == e_wall))
        {
            break;
        }
        events2.extend(step_action(&mut state2, &reg, PlayerAction::Wait));
    }
    assert!(
        events2.iter().any(|e| matches!(
            e,
            GameEvent::AttackResolved { defender_id, outcome, .. }
                if *defender_id == e_wall && outcome.notes.iter().any(|n| n == "Wall slam!")
        )),
        "expected Wall slam! note when pushed into wall, got {:?}",
        events2
    );
}

#[test]
fn test_iron_spear_hits_at_distance_3() {
    let reg = load_reg();
    let mut spec = CharacterCreationSpec::from_preset("fighter", &reg).unwrap();
    spec.starting_weapons = vec!["iron_spear".into()];
    let mut state = GameState::new_dungeon_with_character(42, &spec, &reg).unwrap();
    state.actors[0].footprint = Footprint::new(28, 62, 2, 2);
    // Chebyshev edge distance between (28,62,2,2) and (28,59,1,1): y edge 62 - 59 = 3
    let target = spawn_test_enemy(&mut state, &reg, "vermin", 28, 59);
    assert_eq!(
        state.player().unwrap().footprint.edge_distance(
            state.actors.iter().find(|a| a.id == target).unwrap().footprint
        ),
        3
    );
    let hp_before = state.actors.iter().find(|a| a.id == target).unwrap().hp;

    let mut events = step_action(&mut state, &reg, PlayerAction::Attack { target_id: target });
    for _ in 0..8 {
        if events
            .iter()
            .any(|e| matches!(e, GameEvent::AttackResolved { defender_id, .. } if *defender_id == target))
        {
            break;
        }
        events.extend(step_action(&mut state, &reg, PlayerAction::Wait));
    }
    let hp_after = state.actors.iter().find(|a| a.id == target).unwrap().hp;
    assert!(hp_after < hp_before, "iron_spear must hit at edge distance 3");
}
