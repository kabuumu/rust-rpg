use rpg_core::grid::Footprint;
use rpg_core::{
    step_action, AlertState, ContentRegistry, Disposition, GameEvent, GameState, PlayerAction,
};
use std::path::Path;

fn setup(role: &str, foe: &str) -> (ContentRegistry, GameState, usize, usize) {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();
    let s = GameState::new_dungeon(42, Some(role), &reg).unwrap();
    let p = s.player_idx().unwrap();
    let e = s.actors.iter().position(|a| a.role == foe).unwrap();
    (reg, s, p, e)
}

#[test]
fn melee_cannot_hit_through_walls_or_closed_doors() {
    for x in [28, 24] {
        let (reg, mut s, p, e) = setup("player_murder_hobo", "dungeon_sentry");
        s.actors[p].footprint = Footprint::new(x, 45, 2, 2);
        s.actors[e].footprint = Footprint::new(x, 42, 2, 2);
        s.actors[e].alert_state = AlertState::Alerted;
        let target_id = s.actors[e].id;
        let mut ev = step_action(&mut s, &reg, PlayerAction::Attack { target_id });
        for _ in 0..6 {
            ev.extend(step_action(&mut s, &reg, PlayerAction::Wait));
        }
        assert!(
            !ev.iter()
                .any(|e| matches!(e, GameEvent::AttackResolved { .. })),
            "melee should not resolve through wall or closed door at x={x}"
        );
    }
}

#[test]
fn alerted_guard_calms_down_after_losing_the_player() {
    let (reg, mut s, _p, e) = setup("player_sneak_thief", "dungeon_sentry");
    s.actors[e].alert_state = AlertState::Alerted;
    for _ in 0..20 {
        step_action(&mut s, &reg, PlayerAction::Wait);
    }
    assert_eq!(s.actors[e].alert_state, AlertState::Unaware);
}

#[test]
fn captain_opens_gate_after_faction_was_already_pacified() {
    let (reg, mut s, p, e) = setup("player_pacifist", "dungeon_captain");
    s.world_flags.insert("learned_watchword".into());
    s.actors[e].disposition = Disposition::Pacified;
    let f = s.actors[e].footprint;
    s.actors[p].footprint = Footprint::new(f.x, f.y + 3, 2, 2);
    let target_id = s.actors[e].id;
    step_action(&mut s, &reg, PlayerAction::TalkTo { target_id });
    step_action(
        &mut s,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "cap_persuade_watchword".into(),
        },
    );
    assert!(!s.doors[&5].locked);
}

#[test]
fn talking_again_after_success_does_not_replay_the_opening() {
    for (foe, choice, opening) in [
        ("dungeon_sentry", "sentry_persuade_watchword", "sentry_parley"),
        (
            "dungeon_quartermaster",
            "hark_persuade_watchword",
            "hark_parley",
        ),
        ("dungeon_captain", "cap_persuade_watchword", "cap_parley"),
        ("dungeon_warlord", "varek_invoke_oath", "varek_parley"),
    ] {
        let (reg, mut s, p, e) = setup("player_pacifist", foe);
        s.world_flags.insert("learned_watchword".into());
        s.world_flags.insert("learned_boss_secret".into());
        let f = s.actors[e].footprint;
        s.actors[p].footprint = Footprint::new(f.x, f.y + f.h as i32, 2, 2);
        let target_id = s.actors[e].id;
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id });
        assert_eq!(s.active_dialogue.as_ref().unwrap().node_id, opening);
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: choice.into(),
            },
        );
        assert_eq!(s.actors[e].disposition, Disposition::Pacified);
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id });
        assert_ne!(
            s.active_dialogue.as_ref().unwrap().node_id,
            opening,
            "{foe} replays its opening"
        );
    }
}

#[test]
fn warlord_has_innate_interrupt_resistance() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();
    let warlord = reg.creatures.get("dungeon_warlord").unwrap();
    assert!(
        warlord.interrupt_resist_pct >= 50,
        "warlord should resist being endlessly interrupt-locked"
    );
}
