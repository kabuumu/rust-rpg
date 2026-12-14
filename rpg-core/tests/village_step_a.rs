use std::path::PathBuf;

use rpg_core::grid::{Footprint, TileKind, ZoneId};
use rpg_core::{state_hash, step_action, ContentRegistry, GameState, PlayerAction};

fn data_dir() -> PathBuf {
    let local = PathBuf::from("data");
    if local.is_dir() {
        return local;
    }
    PathBuf::from("../data")
}

#[test]
fn test_village_deterministic_state_hash() {
    let reg = ContentRegistry::load_from_dir(&data_dir()).unwrap();
    let s1 = GameState::new_village(42, &reg).unwrap();
    let s2 = GameState::new_village(42, &reg).unwrap();
    assert_eq!(state_hash(&s1), state_hash(&s2));
    assert_eq!(s1.zone_id, ZoneId::Village);
    assert_ne!(
        state_hash(&s1),
        state_hash(&GameState::new_watchtower(42, &reg).unwrap())
    );
}

#[test]
fn test_village_walkability_and_solid_props() {
    let reg = ContentRegistry::load_from_dir(&data_dir()).unwrap();
    let state = GameState::new_village(42, &reg).unwrap();
    let p = state.player().unwrap();
    assert_eq!(p.footprint, Footprint::new(10, 13, 2, 2));
    assert!(state.grid.can_place_footprint(p.footprint));

    // Cottage walls, closed door, furniture, fences, wagon, trees are non-walkable
    assert!(!state.grid.can_place_footprint(Footprint::new(2, 2, 2, 2)));
    assert!(!state.grid.can_place_footprint(Footprint::new(5, 8, 2, 2))); // closed door at y=9
    assert!(!state.grid.can_place_footprint(Footprint::new(3, 3, 2, 2))); // bed
    assert!(!state.grid.can_place_footprint(Footprint::new(6, 3, 2, 2))); // table
    assert!(!state.grid.can_place_footprint(Footprint::new(15, 15, 2, 2))); // wagon
    assert!(!state.grid.can_place_footprint(Footprint::new(3, 17, 2, 2))); // SW fence
    assert!(!state.grid.can_place_footprint(Footprint::new(1, 5, 2, 2))); // tree

    // PropSolid does not block sight
    assert!(!TileKind::PropSolid.blocks_sight());
}

#[test]
fn test_village_cottage_door_and_building_id() {
    let reg = ContentRegistry::load_from_dir(&data_dir()).unwrap();
    let mut state = GameState::new_village(42, &reg).unwrap();

    // Move player to (5, 10) right in front of cottage door at (5..=6, 9)
    for _ in 0..5 {
        step_action(&mut state, &reg, PlayerAction::Move { dx: -1, dy: 0 });
    }
    for _ in 0..3 {
        step_action(&mut state, &reg, PlayerAction::Move { dx: 0, dy: -1 });
    }
    assert_eq!(
        state.player().unwrap().footprint,
        Footprint::new(5, 10, 2, 2)
    );
    assert_eq!(state.grid.get_building_id(5, 10), None);

    // Toggle door 101 open
    step_action(
        &mut state,
        &reg,
        PlayerAction::ToggleDoor { door_id: Some(101) },
    );
    assert!(matches!(
        state.grid.get(5, 9),
        Some(TileKind::LinkedDoor {
            door_id: 101,
            open: true
        })
    ));

    // Step inside cottage onto (5, 7) -> building_id == Some(1)
    for _ in 0..3 {
        step_action(&mut state, &reg, PlayerAction::Move { dx: 0, dy: -1 });
    }
    let fp = state.player().unwrap().footprint;
    assert_eq!(fp, Footprint::new(5, 7, 2, 2));
    assert_eq!(state.grid.get_building_id(fp.x, fp.y), Some(1));

    // Step back outside onto (5, 10) -> building_id == None
    for _ in 0..3 {
        step_action(&mut state, &reg, PlayerAction::Move { dx: 0, dy: 1 });
    }
    let fp_out = state.player().unwrap().footprint;
    assert_eq!(fp_out, Footprint::new(5, 10, 2, 2));
    assert_eq!(state.grid.get_building_id(fp_out.x, fp_out.y), None);
}

#[test]
fn test_village_keep_portal_round_trip() {
    let reg = ContentRegistry::load_from_dir(&data_dir()).unwrap();
    let mut state = GameState::new_village(42, &reg).unwrap();
    let initial_hp = state.player().unwrap().hp;
    let initial_mh = state
        .player()
        .unwrap()
        .equipment
        .main_hand
        .as_ref()
        .map(|i| i.instance_id);

    // Move from (10, 13) to Keep Gate portal at (14, 2, 2, 2)
    for _ in 0..4 {
        step_action(&mut state, &reg, PlayerAction::Move { dx: 1, dy: 0 });
    }
    for _ in 0..11 {
        step_action(&mut state, &reg, PlayerAction::Move { dx: 0, dy: -1 });
        if state.zone_id == ZoneId::Keep {
            break;
        }
    }
    assert_eq!(state.zone_id, ZoneId::Keep);
    assert_eq!(
        state.player().unwrap().footprint,
        Footprint::new(6, 22, 2, 2)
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

    // Return west to Village Gate portal at (1, 22, 2, 2)
    for _ in 0..6 {
        step_action(&mut state, &reg, PlayerAction::Move { dx: -1, dy: 0 });
        if state.zone_id == ZoneId::Village {
            break;
        }
    }
    assert_eq!(state.zone_id, ZoneId::Village);
    assert_eq!(
        state.player().unwrap().footprint,
        Footprint::new(14, 5, 2, 2)
    );
    assert_eq!(state.player().unwrap().hp, initial_hp);
}
