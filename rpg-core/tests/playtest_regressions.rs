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

#[test]
fn guard_investigates_each_corpse_only_once() {
    let (reg, mut s, p, e) = setup("player_sneak_thief", "dungeon_sentry");
    // Move player far away so guard never spots them
    s.actors[p].footprint = Footprint::new(5, 48, 2, 2);
    // Find a second Ironcrown actor to serve as the corpse in the guard's view
    let victim_idx = s
        .actors
        .iter()
        .position(|a| !a.is_player && a.role != "dungeon_sentry" && a.faction == s.actors[e].faction)
        .unwrap();
    let e_fp = s.actors[e].footprint;
    s.actors[e].alert_state = AlertState::Unaware;
    s.actors[e].challenged_player = true;
    s.actors[e].patrol_waypoints.clear();
    s.actors[e].facing = (0, 1);
    s.actors[victim_idx].footprint = Footprint::new(e_fp.x, e_fp.y + 3, 2, 2);
    s.actors[victim_idx].hp = 0;
    s.actors[victim_idx].death_info = Some(rpg_core::actor::DeathInfo {
        death_tick: 0,
        impact_tick: 0,
        impulse_dir: [0.0, 1.0],
        impact_force: 10.0,
        hit_zone: rpg_core::items::HitZone::Torso,
        attacker_id: None,
        weapon_name: None,
    });
    let mut discovery_msgs = 0usize;
    let e_id = s.actors[e].id;
    for _ in 0..120 {
        // Keep the guard facing the corpse after returning to idle to verify memory, not facing luck
        if let Some(g) = s.actors.iter_mut().find(|a| a.id == e_id) {
            if g.alert_state == AlertState::Unaware {
                g.facing = (0, 1);
            }
        }
        let evs = step_action(&mut s, &reg, PlayerAction::Wait);
        discovery_msgs += evs
            .iter()
            .filter(|ev| matches!(ev, GameEvent::Info { message, .. } if message.contains("body and investigates")))
            .count();
    }
    assert_eq!(
        discovery_msgs, 1,
        "guard should investigate the same corpse once, got {discovery_msgs}"
    );
}

#[test]
fn hailed_guard_recovers_and_alerted_guard_is_not_demoted_by_hail() {
    let (reg, mut s, p, e) = setup("player_pacifist", "dungeon_sentry");
    let e_fp = s.actors[e].footprint;
    // Alerted guard who has not yet challenged player must NOT drop back to Suspicious to hail
    s.actors[e].alert_state = AlertState::Alerted;
    s.actors[e].challenged_player = false;
    s.actors[p].footprint = Footprint::new(e_fp.x, e_fp.y + 3, 2, 2);
    s.actors[e].facing = (0, 1);
    step_action(&mut s, &reg, PlayerAction::Wait);
    assert_eq!(
        s.actors[e].alert_state,
        AlertState::Alerted,
        "alerted guard must not demote to Suspicious to issue a hail"
    );

    // Suspicious guard with no target (post-hail dead end) must return to Unaware cleanly
    let (reg, mut s, _p, e) = setup("player_pacifist", "dungeon_sentry");
    s.actors[e].alert_state = AlertState::Suspicious;
    s.actors[e].challenged_player = true;
    s.actors[e].suspicious_target = None;
    for _ in 0..20 {
        step_action(&mut s, &reg, PlayerAction::Wait);
    }
    assert_eq!(s.actors[e].alert_state, AlertState::Unaware);
}

#[test]
fn patrolling_guard_completes_round_trip_over_500_waits() {
    let (reg, mut s, p, _e) = setup("player_sneak_thief", "dungeon_sentry");
    let pat_idx = s
        .actors
        .iter()
        .position(|a| !a.is_player && a.patrol_waypoints.len() >= 2)
        .expect("dungeon should have at least one patrolling guard");
    let pat_id = s.actors[pat_idx].id;
    let wp0 = s.actors[pat_idx].patrol_waypoints[0];
    let wp_last = *s.actors[pat_idx].patrol_waypoints.last().unwrap();
    // Keep player out of sight and remove other enemies so pathing is unobstructed
    s.actors[p].footprint = Footprint::new(5, 48, 2, 2);
    s.actors.retain(|a| a.is_player || a.id == pat_id);
    let mut visited_wp0 = false;
    let mut visited_last = false;
    let mut returned_after_last = false;
    for _ in 0..500 {
        step_action(&mut s, &reg, PlayerAction::Wait);
        let cur = s.actors.iter().find(|a| a.id == pat_id).unwrap().footprint;
        if (cur.x, cur.y) == wp0 {
            visited_wp0 = true;
            if visited_last {
                returned_after_last = true;
            }
        }
        if (cur.x, cur.y) == wp_last {
            visited_last = true;
        }
    }
    assert!(visited_wp0, "patrol should reach first waypoint {wp0:?}");
    assert!(visited_last, "patrol should reach last waypoint {wp_last:?}");
    assert!(
        returned_after_last,
        "patrol should return to first waypoint after reaching last waypoint"
    );
}

#[test]
fn interrupted_rest_does_not_grant_full_recovery() {
    let (reg, mut s, _p, e) = setup("player_murder_hobo", "dungeon_sentry");
    let e_id = s.actors[e].id;
    s.actors.retain(|a| a.is_player || a.id == e_id);
    let p = s.player_idx().unwrap();
    let e = s.actors.iter().position(|a| a.id == e_id).unwrap();
    // Place player wounded with low stamina out of sight of an alerted guard
    // who will step into LOS on their next tick right after Rest starts.
    s.actors[p].footprint = Footprint::new(24, 48, 2, 2);
    s.actors[p].hp = 10;
    s.actors[p].stamina = 0;
    s.actors[p].bleed_turns = 3;
    let vis = s.actors[p].vision_radius as i32;
    let e_y = (s.actors[p].footprint.y - vis - 3).max(2);
    for y in e_y..=s.actors[p].footprint.y + 1 {
        for x in 23..=26 {
            s.grid.set(x, y, rpg_core::grid::TileKind::Floor);
        }
    }
    s.actors[e].footprint = Footprint::new(24, e_y, 2, 2);
    s.actors[e].alert_state = AlertState::Alerted;
    s.actors[e].next_act_tick = s.world_tick + 10;
    s.recompute_fov();
    assert!(s.can_player_rest(), "setup expects rest to be allowed initially");
    let evs = step_action(&mut s, &reg, PlayerAction::Rest);
    assert!(
        evs.iter()
            .any(|ev| matches!(ev, GameEvent::Info { message, .. } if message.contains("interrupted"))),
        "rest should be interrupted when alerted hostile steps into view"
    );
    let rest_cap = (s.actors[p].max_hp * 3) / 4;
    assert!(
        s.actors[p].hp < rest_cap,
        "interrupted rest must not heal to full rest cap (got {} vs cap {})",
        s.actors[p].hp,
        rest_cap
    );
    assert!(
        s.actors[p].bleed_turns > 0,
        "interrupted rest must not cure bleed immediately"
    );
}

#[test]
fn dialogue_reply_rejects_dead_speaker_and_attack_clears_dialogue() {
    let (reg, mut s, p, _) = setup("player_pacifist", "dungeon_sentry");
    let h_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_hermit")
        .unwrap();
    let h_id = s.actors[h_idx].id;
    let h_fp = s.actors[h_idx].footprint;
    s.actors[p].footprint = Footprint::new(h_fp.x, h_fp.y + 2, 2, 2);
    s.actors[p].hp = 20;
    step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: h_id });
    assert!(s.active_dialogue.is_some());

    // Simulate speaker dying mid-conversation
    s.actors[h_idx].hp = 0;
    step_action(
        &mut s,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "hermit_heal".into(),
        },
    );
    assert_eq!(s.actors[p].hp, 20, "dead speaker must not heal the player");
    assert!(
        s.active_dialogue.is_none(),
        "dialogue should close when speaker is dead"
    );
}

#[test]
fn toggle_door_requires_adjacency() {
    let (reg, mut s, p, _e) = setup("player_murder_hobo", "dungeon_sentry");
    let door_id = *s.doors.keys().next().unwrap();
    let door_tiles = s.grid.door_tiles(door_id);
    // Ensure player is far from this door
    let p_fp = s.actors[p].footprint;
    assert!(
        door_tiles
            .iter()
            .all(|&(tx, ty)| p_fp.edge_distance(Footprint::new(tx, ty, 1, 1)) > 2),
        "setup expects chosen door to be far from player"
    );
    let was_open = matches!(
        s.grid.get(door_tiles[0].0, door_tiles[0].1),
        Some(rpg_core::grid::TileKind::LinkedDoor { open: true, .. })
    );
    if let Some(d) = s.doors.get_mut(&door_id) {
        d.locked = false;
    }
    step_action(
        &mut s,
        &reg,
        PlayerAction::ToggleDoor {
            door_id: Some(door_id),
        },
    );
    let is_open = matches!(
        s.grid.get(door_tiles[0].0, door_tiles[0].1),
        Some(rpg_core::grid::TileKind::LinkedDoor { open: true, .. })
    );
    assert_eq!(is_open, was_open, "remote ToggleDoor must not toggle the door");
}

#[test]
fn unlocking_door_via_dialogue_recomputes_fov() {
    let (reg, mut s, p, e) = setup("player_pacifist", "dungeon_captain");
    s.world_flags.insert("learned_watchword".into());
    let f = s.actors[e].footprint;
    s.actors[p].footprint = Footprint::new(f.x, f.y + 3, 2, 2);
    s.recompute_fov();
    let vis_before = s.visible.clone();
    let target_id = s.actors[e].id;
    step_action(&mut s, &reg, PlayerAction::TalkTo { target_id });
    step_action(
        &mut s,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "cap_persuade_watchword".into(),
        },
    );
    let vis_after_dialogue = s.visible.clone();
    s.recompute_fov();
    assert_eq!(
        vis_after_dialogue, s.visible,
        "FOV should already be up to date immediately after dialogue unlocks/opens a door"
    );
    let _ = vis_before;
}

#[test]
fn macro_chunk_doors_and_spawn_persist_independently() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();
    let mut s = GameState::new_world(42, &reg).unwrap();
    let start_cell = s.world.as_ref().unwrap().current_cell;
    // Pick a dungeon site cell in the generated world
    let dungeon_site = s
        .world
        .as_ref()
        .unwrap()
        .sites
        .iter()
        .find(|site| site.kind == rpg_core::world::SiteKind::Dungeon)
        .expect("world should contain a dungeon site")
        .coord;

    // Smash door 101 in the starting village (if present)
    let door_101 = s.grid.door_tiles(101);
    if let Some(&(dx, dy)) = door_101.first() {
        let p_idx = s.player_idx().unwrap();
        s.actors[p_idx].footprint = Footprint::new(dx, dy + 1, 2, 2);
        s.doors.insert(
            101,
            rpg_core::grid::DoorState {
                door_id: 101,
                label: "Village Door".into(),
                locked: false,
                lock_dc: 0,
                key_tag: None,
                hp: 0,
                max_hp: 10,
                broken: true,
            },
        );
    }

    // Travel to dungeon, record its initial spawn, leave and return
    s.transition_to_macro_cell(dungeon_site, None, &reg).unwrap();
    assert!(
        !s.doors.get(&101).is_some_and(|d| d.broken),
        "broken door 101 from starting village must not leak into dungeon chunk"
    );
    let first_spawn = s.player().unwrap().footprint;

    // Move player away from entrance inside the dungeon, leave, then fast-travel back
    s.transition_to_macro_cell(start_cell, None, &reg).unwrap();
    assert!(
        s.doors.get(&101).is_some_and(|d| d.broken),
        "returning to starting village should preserve its broken door 101"
    );
    s.transition_to_macro_cell(dungeon_site, None, &reg).unwrap();
    let second_spawn = s.player().unwrap().footprint;
    assert_eq!(
        (second_spawn.x, second_spawn.y),
        (first_spawn.x, first_spawn.y),
        "returning to a cached dungeon chunk should reuse its entrance spawn, not (23, 25)"
    );
}

#[test]
fn duplicate_content_id_fails_registry_load() {
    let dir = std::env::temp_dir().join("frontier_rpg_dup_id_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // Copy data directory recursively
    fn copy_dir(src: &Path, dst: &Path) {
        std::fs::create_dir_all(dst).unwrap();
        for entry in std::fs::read_dir(src).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let target = dst.join(entry.file_name());
            if path.is_dir() {
                copy_dir(&path, &target);
            } else {
                std::fs::copy(&path, &target).unwrap();
            }
        }
    }
    copy_dir(Path::new("../data"), &dir);
    let weapons_path = dir.join("weapons.toml");
    let content = std::fs::read_to_string(&weapons_path).unwrap();
    let first_block_start = content.find("[[weapons]]").unwrap();
    let second_block_start = content[first_block_start + 11..]
        .find("[[weapons]]")
        .map(|off| first_block_start + 11 + off)
        .unwrap();
    let dup = format!("{}\n{}", content, &content[first_block_start..second_block_start]);
    std::fs::write(&weapons_path, dup).unwrap();
    let res = ContentRegistry::load_from_dir(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        res.is_err(),
        "ContentRegistry::load_from_dir should reject duplicate IDs"
    );
}
