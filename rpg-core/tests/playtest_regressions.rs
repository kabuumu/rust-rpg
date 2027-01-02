use rpg_core::grid::Footprint;
use rpg_core::{
    step_action, AlertState, ContentRegistry, Disposition, GameEvent, GameState,
    PlayerAction, ZoneId,
};
use std::path::Path;


fn spec_for_build(
    reg: &ContentRegistry,
    preset: &str,
    weapons: &[String],
) -> rpg_core::CharacterCreationSpec {
    let mut spec = rpg_core::CharacterCreationSpec::from_preset(preset, reg)
        .unwrap_or_else(|_| rpg_core::CharacterCreationSpec::level1_default(reg));
    if !weapons.is_empty() {
        spec.starting_weapons = weapons.to_vec();
    }
    spec
}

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
        let (reg, mut s, p, e) = setup("fighter", "dungeon_sentry");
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
    let (reg, mut s, _p, e) = setup("thief", "dungeon_sentry");
    s.actors[e].alert_state = AlertState::Alerted;
    for _ in 0..20 {
        step_action(&mut s, &reg, PlayerAction::Wait);
    }
    assert_eq!(s.actors[e].alert_state, AlertState::Unaware);
}

#[test]
fn captain_opens_gate_after_faction_was_already_pacified() {
    let (reg, mut s, p, e) = setup("diplomat", "dungeon_captain");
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
        let (reg, mut s, p, e) = setup("diplomat", foe);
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
    let (reg, mut s, p, e) = setup("thief", "dungeon_sentry");
    // Move player far away so guard never spots them
    s.actors[p].footprint = Footprint::new(5, 48, 2, 2);
    // Find a second Ironcrown actor to serve as the corpse in the guard's view
    let victim_idx = s
        .actors
        .iter()
        .position(|a| {
            !a.is_player && a.role != "dungeon_sentry" && a.faction.starts_with("ironcrown")
        })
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
    let (reg, mut s, p, e) = setup("diplomat", "dungeon_sentry");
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
    let (reg, mut s, _p, e) = setup("diplomat", "dungeon_sentry");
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
    let (reg, mut s, p, _e) = setup("thief", "dungeon_sentry");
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
    let (reg, mut s, _p, e) = setup("fighter", "dungeon_sentry");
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
    let (reg, mut s, p, _) = setup("diplomat", "dungeon_sentry");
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
    let (reg, mut s, p, _e) = setup("fighter", "dungeon_sentry");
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
    let (reg, mut s, p, e) = setup("diplomat", "dungeon_captain");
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

#[test]
fn scoped_combat_parley_lockout_and_squadmate_challenge_grace() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();
    let mut s = GameState::new_dungeon(42, Some("diplomat"), &reg).unwrap();
    let p_idx = s.player_idx().unwrap();

    // 1. Alerting an enemy in one faction (ironcrown_garrison Skirmisher) must NOT block TalkTo
    //    on an unrelated Unaware actor (Quartermaster Hark or Warlord Varek).
    let skirm_idx = s.actors.iter().position(|a| a.role == "skirmisher").unwrap();
    s.actors[skirm_idx].alert_state = AlertState::Alerted;
    let varek_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_warlord")
        .unwrap();
    let varek_id = s.actors[varek_idx].id;
    let varek_fp = s.actors[varek_idx].footprint;
    s.actors[p_idx].footprint = Footprint::new(varek_fp.x, varek_fp.y + 5, 2, 2);
    s.actors[p_idx].stealth_active = false;
    s.recompute_fov();

    let evs = step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: varek_id });
    assert_eq!(
        s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("varek_parley"),
        "Unaware Warlord Varek must still allow parley even when another faction is Alerted; evs={evs:?}"
    );

    // 2. Non-parleyable Garrison Skirmisher defers to Ironcrown Captain's challenge grace
    //    when an unstealthed, non-bloodstained envoy enters Garrison Hall.
    let mut s2 = GameState::new_dungeon(42, Some("diplomat"), &reg).unwrap();
    let p2 = s2.player_idx().unwrap();
    let sk2 = s2.actors.iter().position(|a| a.role == "skirmisher").unwrap();
    let cap2 = s2
        .actors
        .iter()
        .position(|a| a.role == "dungeon_captain")
        .unwrap();
    let cap_id = s2.actors[cap2].id;
    // Place player in Garrison Hall right in front of Skirmisher & within range of Captain
    s2.actors[sk2].footprint = Footprint::new(26, 27, 2, 2);
    s2.actors[sk2].facing = (0, 1);
    s2.actors[cap2].footprint = Footprint::new(28, 24, 2, 2);
    s2.actors[cap2].facing = (0, 1);
    s2.actors[p2].footprint = Footprint::new(26, 30, 2, 2);
    s2.actors[p2].stealth_active = false;
    s2.recompute_fov();

    let wait_evs = step_action(&mut s2, &reg, PlayerAction::Wait);
    assert_ne!(
        s2.actors[sk2].alert_state,
        AlertState::Alerted,
        "Garrison Skirmisher must hold in challenge grace instead of immediately going Alerted; evs={wait_evs:?}"
    );
    assert!(
        s2.actors[sk2].challenge_until_tick > s2.world_tick,
        "Garrison Skirmisher must enter active challenge grace deferring to Captain"
    );
    step_action(&mut s2, &reg, PlayerAction::TalkTo { target_id: cap_id });
    assert_eq!(
        s2.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("cap_parley"),
        "Ironcrown Captain must remain parleyable while squad holds in challenge grace"
    );
}

fn find_free_2x2_near_with_los(state: &GameState, target: Footprint, max_dist: u32) -> Footprint {
    let p_id = state.player().map(|p| p.id);
    let mut best: Option<(u32, Footprint)> = None;
    let r = (max_dist + 4) as i32;
    for y in (target.y - r).max(0)..=(target.y + target.h as i32 + r).min(state.grid.height as i32 - 2) {
        for x in (target.x - r).max(0)..=(target.x + target.w as i32 + r).min(state.grid.width as i32 - 2) {
            let cand = Footprint::new(x, y, 2, 2);
            let d = cand.edge_distance(target);
            if d >= 1
                && d <= max_dist
                && !cand.overlaps(target)
                && state.grid.can_place_footprint(cand)
                && state.is_footprint_free(cand, p_id)
                && rpg_core::fov::has_line_of_sight(&state.grid, cand, target)
            {
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, cand));
                }
            }
        }
    }
    best.expect("walkable 2x2 footprint with LOS near target").1
}

fn find_free_2x2_for_ground_item(state: &GameState, gx: i32, gy: i32) -> Footprint {
    let p_id = state.player().map(|p| p.id);
    let g_fp = Footprint::new(gx, gy, 1, 1);
    for dy in -2..=2 {
        for dx in -2..=2 {
            let cand = Footprint::new(gx + dx, gy + dy, 2, 2);
            if cand.edge_distance(g_fp) <= 1
                && state.grid.can_place_footprint(cand)
                && state.is_footprint_free(cand, p_id)
            {
                return cand;
            }
        }
    }
    panic!("walkable 2x2 footprint adjacent to ground item ({gx},{gy})");
}

#[test]
fn watchman_bram_honest_greeting_and_off_axis_doorway_npc_yield() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();
    let mut s = GameState::new_village_with_preset(42, Some("traveller"), &reg)
        .unwrap();
    let p_idx = s.player_idx().unwrap();
    let watch_idx = s
        .actors
        .iter()
        .position(|a| a.role == "npc_watchman")
        .unwrap();
    let watch_id = s.actors[watch_idx].id;
    let watch_fp = s.actors[watch_idx].footprint;

    // 1. Honest player talking to Watchman Bram must get watch_intro, NOT watch_settled_honest
    s.actors[p_idx].footprint = find_free_2x2_near_with_los(&s, watch_fp, 2);
    step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: watch_id });
    assert_eq!(
        s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("watch_intro"),
        "Honest player with zero crime must get Watchman Bram's watch_intro greeting"
    );
    step_action(&mut s, &reg, PlayerAction::CloseDialogue);

    // 2. Semantically locate an unlocked 2-wide village doorway, open it, place player 1 tile
    //    off-axis on a clear side and Watchman Bram blocking the nudged lane: stepping toward
    //    the doorway must auto-nudge into the doorway and yield Bram cleanly!
    let mut tested_nudge = false;
    let unlocked_ids: Vec<u32> = s
        .doors
        .values()
        .filter(|d| !d.locked)
        .map(|d| d.door_id)
        .collect();
    for did in unlocked_ids {
        let mut dt = s.grid.door_tiles(did);
        dt.sort();
        if dt.len() != 2 {
            continue;
        }
        let fps = s.living_footprints();
        let _ = s.grid.toggle_linked_door(did, &fps);
        let (x0, y0) = dt[0];
        let (x1, y1) = dt[1];
        let vertical = x0 == x1 && y1 == y0 + 1;
        let horizontal = y0 == y1 && x1 == x0 + 1;
        if vertical {
            // Try stepping from East (+1) or West (-1) into doorway (x0, y0..=y0+1)
            for &(side_dx, move_dx) in &[(1, -1), (-2, 1)] {
                let expected_x = if move_dx < 0 { x0 } else { x0 - 1 };
                for &(p_dy, w_dy) in &[(-1, 1), (1, -1)] {
                    let p_fp = Footprint::new(x0 + side_dx, y0 + p_dy, 2, 2);
                    let w_fp = Footprint::new(x0 + side_dx, y0 + w_dy, 2, 2);
                    let dest_fp = Footprint::new(expected_x, y0, 2, 2);
                    if !p_fp.overlaps(w_fp)
                        && s.grid.can_place_footprint(p_fp)
                        && s.grid.can_place_footprint(w_fp)
                        && s.grid.can_place_footprint(dest_fp)
                        && s.is_footprint_free(p_fp, Some(s.actors[p_idx].id))
                        && s.is_footprint_free(w_fp, Some(watch_id))
                        && !s.grid.can_place_footprint(p_fp.shifted(move_dx, 0))
                    {
                        s.actors[p_idx].footprint = p_fp;
                        s.actors[watch_idx].footprint = w_fp;
                        let evs = step_action(&mut s, &reg, PlayerAction::Move { dx: move_dx, dy: 0 });
                        assert_eq!(
                            s.actors[p_idx].footprint, dest_fp,
                            "Off-axis vertical doorway Move must auto-nudge into {:?} and yield friendly NPC; evs={evs:?}",
                            dest_fp
                        );
                        assert!(
                            !s.actors[p_idx].footprint.overlaps(s.actors[watch_idx].footprint),
                            "Yielded Watchman Bram must not overlap player footprint"
                        );
                        tested_nudge = true;
                        break;
                    }
                }
                if tested_nudge {
                    break;
                }
            }
        } else if horizontal {
            for &(side_dy, move_dy) in &[(1, -1), (-2, 1)] {
                let expected_y = if move_dy < 0 { y0 } else { y0 - 1 };
                for &(p_dx, w_dx) in &[(-1, 1), (1, -1)] {
                    let p_fp = Footprint::new(x0 + p_dx, y0 + side_dy, 2, 2);
                    let w_fp = Footprint::new(x0 + w_dx, y0 + side_dy, 2, 2);
                    let dest_fp = Footprint::new(x0, expected_y, 2, 2);
                    if !p_fp.overlaps(w_fp)
                        && s.grid.can_place_footprint(p_fp)
                        && s.grid.can_place_footprint(w_fp)
                        && s.grid.can_place_footprint(dest_fp)
                        && s.is_footprint_free(p_fp, Some(s.actors[p_idx].id))
                        && s.is_footprint_free(w_fp, Some(watch_id))
                        && !s.grid.can_place_footprint(p_fp.shifted(0, move_dy))
                    {
                        s.actors[p_idx].footprint = p_fp;
                        s.actors[watch_idx].footprint = w_fp;
                        let evs = step_action(&mut s, &reg, PlayerAction::Move { dx: 0, dy: move_dy });
                        assert_eq!(
                            s.actors[p_idx].footprint, dest_fp,
                            "Off-axis horizontal doorway Move must auto-nudge into {:?} and yield friendly NPC; evs={evs:?}",
                            dest_fp
                        );
                        assert!(
                            !s.actors[p_idx].footprint.overlaps(s.actors[watch_idx].footprint),
                            "Yielded Watchman Bram must not overlap player footprint"
                        );
                        tested_nudge = true;
                        break;
                    }
                }
                if tested_nudge {
                    break;
                }
            }
        }
        if tested_nudge {
            break;
        }
    }
    assert!(
        tested_nudge,
        "Expected at least one unlocked village doorway supporting off-axis auto-nudge yield test"
    );
}

#[test]
fn zone_exit_and_reentry_deescalates_aggro_and_clears_spawn() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();
    let mut s = GameState::new_village_with_preset(42, Some("thief"), &reg)
        .unwrap();
    let dungeon_spawn = (reg.dungeon.player_spawn[0], reg.dungeon.player_spawn[1]);
    s.transition_to_zone(ZoneId::Dungeon, dungeon_spawn, &reg)
        .unwrap();

    // Pull a hostile Cloister Stalker directly onto the dungeon entrance spawn area and alert it
    let stalker_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_patrol" && a.faction == "ironcrown_bailey")
        .unwrap();
    let stalker_id = s.actors[stalker_idx].id;
    s.actors[stalker_idx].footprint = Footprint::new(dungeon_spawn.0, dungeon_spawn.1 - 1, 2, 2);
    s.actors[stalker_idx].alert_state = AlertState::Alerted;

    // Exit to Village via dynamic return portal target_spawn, rest, and re-enter Ironcrown Keep
    let village_return = s
        .portals
        .iter()
        .find(|p| p.target_zone == ZoneId::Village)
        .map(|p| p.target_spawn)
        .unwrap_or((0, 0));
    s.transition_to_zone(ZoneId::Village, village_return, &reg)
        .unwrap();
    step_action(&mut s, &reg, PlayerAction::Rest);
    s.transition_to_zone(ZoneId::Dungeon, dungeon_spawn, &reg)
        .unwrap();

    let stalker = s.actors.iter().find(|a| a.id == stalker_id).unwrap();
    let spawn_fp = Footprint::new(dungeon_spawn.0, dungeon_spawn.1, 2, 2);
    assert_eq!(
        stalker.alert_state,
        AlertState::Unaware,
        "Leaving and returning to a cached zone must de-escalate Alerted enemies"
    );
    assert!(
        stalker.footprint.edge_distance(spawn_fp) > 6,
        "Spawn-camping hostile must be relocated back to patrol post (dist={})",
        stalker.footprint.edge_distance(spawn_fp)
    );
    assert!(
        !s.is_player_spotted(),
        "Player must not be SPOTTED on re-entry into Ironcrown Keep"
    );
}

#[test]
fn corvus_heal_persists_after_boss_secret_and_emits_feedback() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();
    let mut s = GameState::new_dungeon(42, Some("traveller"), &reg).unwrap();
    let p_idx = s.player_idx().unwrap();
    let h_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_hermit")
        .unwrap();
    let h_id = s.actors[h_idx].id;
    let h_fp = s.actors[h_idx].footprint;
    s.actors[p_idx].footprint = Footprint::new(h_fp.x, h_fp.y + 2, 2, 2);
    s.actors[p_idx].hp = 40;

    step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: h_id });
    step_action(
        &mut s,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "ask_boss_secret".into(),
        },
    );
    assert!(s.world_flags.contains("learned_boss_secret"));

    // Heal directly from hermit_secret node
    let evs1 = step_action(
        &mut s,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "hermit_heal".into(),
        },
    );
    assert_eq!(s.actors[p_idx].hp, s.actors[p_idx].max_hp);
    assert!(
        evs1.iter()
            .any(|e| matches!(e, GameEvent::Info { message, .. } if message.contains("Wounds tended"))),
        "HealPlayer must emit an explicit Info feedback event; evs={evs1:?}"
    );
    step_action(&mut s, &reg, PlayerAction::CloseDialogue);

    // Take damage again, re-talk to Corvus -> hermit_intro_learned still exposes hermit_heal
    s.actors[p_idx].hp = 55;
    step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: h_id });
    assert_eq!(
        s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("hermit_intro_learned")
    );
    let evs2 = step_action(
        &mut s,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "hermit_heal".into(),
        },
    );
    assert_eq!(
        s.actors[p_idx].hp, s.actors[p_idx].max_hp,
        "hermit_heal must remain available after learning boss secret; evs={evs2:?}"
    );
}

#[test]
fn returned_stolen_shop_item_restored_physically_to_rack() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();
    let mut s = GameState::new_village_with_preset(42, Some("traveller"), &reg)
        .unwrap();
    let shop_id = s
        .actors
        .iter()
        .find(|a| a.role == "npc_shopkeeper")
        .unwrap()
        .id;
    let watch_id = s
        .actors
        .iter()
        .find(|a| a.role == "npc_watchman")
        .unwrap()
        .id;
    let reachable = rpg_core::village_bfs_reachable(
        &s,
        s.player().unwrap().footprint,
        &std::collections::BTreeSet::new(),
    );
    let (ox, oy, stolen_id) = s
        .ground_items
        .iter()
        .find(|g| {
            g.item.owner_id == Some(shop_id)
                && reachable.iter().any(|&(rx, ry)| {
                    Footprint::new(rx, ry, 2, 2).edge_distance(Footprint::new(g.x, g.y, 1, 1)) <= 1
                })
        })
        .map(|g| (g.x, g.y, g.item.instance_id))
        .expect("reachable front display item");

    s.actors[0].gold = 60;
    s.actors[0].footprint = find_free_2x2_for_ground_item(&s, ox, oy);
    step_action(
        &mut s,
        &reg,
        PlayerAction::PickupItem {
            instance_id: stolen_id,
        },
    );
    assert!(s.world_flags.contains("village_crime_active"));

    // Calling PickupItem again on an item already in pack gives clear possession message
    let dup_evs = step_action(
        &mut s,
        &reg,
        PlayerAction::PickupItem {
            instance_id: stolen_id,
        },
    );
    assert!(
        dup_evs.iter().any(|e| matches!(
            e,
            GameEvent::Info { message, .. } if message.contains("already in your possession")
        )),
        "PickupItem on already-owned item must say already in possession; evs={dup_evs:?}"
    );

    // Move next to Watchman Bram and settle via restitution
    let w_fp = s.actors.iter().find(|a| a.id == watch_id).unwrap().footprint;
    s.actors[0].footprint = find_free_2x2_near_with_los(&s, w_fp, 2);
    step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: watch_id });
    step_action(
        &mut s,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "watch_return_and_fine".into(),
        },
    );

    assert!(
        s.ground_items.iter().any(|g| {
            g.item.instance_id == stolen_id
                && g.item.owner_id == Some(shop_id)
                && g.x == ox
                && g.y == oy
        }),
        "Returned stolen display item must be physically placed back on rack ({ox}, {oy})"
    );
}

#[test]
fn ranged_move_never_bump_attacks_and_persuasion_telemetry_and_cleave_witness() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();

    // 1. Wielding hunting_bow and moving into an adjacent hostile must NOT bump-attack
    let mut s = GameState::new_dungeon_with_character(42, &spec_for_build(&reg, "thief", &["hunting_bow".into(), "rondel_dagger".into()]), &reg)
    .unwrap();
    let p_idx = s.player_idx().unwrap();
    let e_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry")
        .unwrap();
    let e_fp = s.actors[e_idx].footprint;
    s.actors[p_idx].footprint = Footprint::new(e_fp.x - 2, e_fp.y, 2, 2);
    let evs = step_action(&mut s, &reg, PlayerAction::Move { dx: 1, dy: 0 });
    assert_eq!(
        s.telemetry.attacks_made, 0,
        "Move while wielding a ranged weapon must never bump-attack; evs={evs:?}"
    );
    assert!(
        evs.iter()
            .any(|e| matches!(e, GameEvent::Info { message, .. } if message.contains("ranged weapon"))),
        "Blocked ranged Move must explain why; evs={evs:?}"
    );

    // 2. accept_max_bounty & watch_bluff_crime both increment persuasions_succeeded;
    //    reeve_keep_intel exposes intel_discuss_terms back to intro
    let mut sv = GameState::new_village_with_preset(42, Some("diplomat"), &reg)
        .unwrap();
    let qg_id = sv
        .actors
        .iter()
        .find(|a| a.role == "npc_quest_giver")
        .unwrap()
        .id;
    let qg_fp = sv.actors.iter().find(|a| a.id == qg_id).unwrap().footprint;
    sv.actors[0].footprint = find_free_2x2_near_with_los(&sv, qg_fp, 2);
    step_action(&mut sv, &reg, PlayerAction::TalkTo { target_id: qg_id });
    step_action(
        &mut sv,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "intro_ask_transit".into(),
        },
    );
    assert_eq!(
        sv.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("reeve_keep_intel")
    );
    step_action(
        &mut sv,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "intel_discuss_terms".into(),
        },
    );
    assert_eq!(
        sv.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("intro")
    );
    step_action(
        &mut sv,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "accept_max_bounty".into(),
        },
    );
    assert_eq!(
        sv.telemetry.persuasions_succeeded, 1,
        "accept_max_bounty must increment persuasions_succeeded"
    );
    step_action(&mut sv, &reg, PlayerAction::CloseDialogue);

    // Trigger theft and bluff Watchman Bram -> persuasions_succeeded == 2
    let shop_id = sv
        .actors
        .iter()
        .find(|a| a.role == "npc_shopkeeper")
        .unwrap()
        .id;
    let watch_id = sv
        .actors
        .iter()
        .find(|a| a.role == "npc_watchman")
        .unwrap()
        .id;
    let shop_fp = sv.actors.iter().find(|a| a.id == shop_id).unwrap().footprint;
    let (ox, oy, sid) = sv
        .ground_items
        .iter()
        .find(|g| {
            g.item.owner_id == Some(shop_id)
                && rpg_core::fov::has_line_of_sight(
                    &sv.grid,
                    shop_fp,
                    Footprint::new(g.x, g.y, 1, 1),
                )
        })
        .map(|g| (g.x, g.y, g.item.instance_id))
        .unwrap();
    sv.actors[0].footprint = Footprint::new(ox, oy, 2, 2);
    step_action(
        &mut sv,
        &reg,
        PlayerAction::PickupItem { instance_id: sid },
    );
    let w_fp = sv
        .actors
        .iter()
        .find(|a| a.id == watch_id)
        .unwrap()
        .footprint;
    sv.actors[0].footprint = Footprint::new(w_fp.x - 2, w_fp.y, 2, 2);
    step_action(&mut sv, &reg, PlayerAction::TalkTo { target_id: watch_id });
    step_action(
        &mut sv,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "watch_bluff_crime".into(),
        },
    );
    assert_eq!(
        sv.telemetry.persuasions_succeeded, 2,
        "watch_bluff_crime must increment persuasions_succeeded"
    );

    // 3. Already-Alerted enemy must NOT fire a duplicate PlayerSpotted when an adjacent foe dies in a cleave
    let mut sc = GameState::new_dungeon_with_character(42, &spec_for_build(&reg, "fighter", &["battle_axe".into()]), &reg)
    .unwrap();
    let sentry_idx = sc
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry")
        .unwrap();
    let skirm_idx = sc
        .actors
        .iter()
        .position(|a| a.role == "skirmisher")
        .unwrap();
    sc.actors[0].footprint = Footprint::new(26, 37, 2, 2);
    sc.actors[sentry_idx].footprint = Footprint::new(28, 37, 2, 2);
    sc.actors[sentry_idx].hp = 1;
    sc.actors[sentry_idx].alert_state = AlertState::Alerted;
    sc.actors[skirm_idx].footprint = Footprint::new(28, 39, 2, 2);
    sc.actors[skirm_idx].hp = 1;
    sc.actors[skirm_idx].alert_state = AlertState::Alerted;
    sc.actors[skirm_idx].facing = (-1, 0);
    let target_id = sc.actors[sentry_idx].id;
    let spotted_before = sc.telemetry.times_spotted;
    let cleave_evs = step_action(&mut sc, &reg, PlayerAction::Attack { target_id });
    assert!(
        !cleave_evs
            .iter()
            .any(|e| matches!(e, GameEvent::PlayerSpotted { .. })),
        "Already-alerted / same-cleave enemies must never trigger duplicate PlayerSpotted; evs={cleave_evs:?}"
    );
    assert_eq!(sc.telemetry.times_spotted, spotted_before);
}

#[test]
fn rest_full_stamina_message_and_enemy_perception_shadow_parity() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();
    let mut s = GameState::new_dungeon(42, Some("thief"), &reg).unwrap();
    // Safe Antechamber at full HP & full stamina -> message must NOT falsely say "stamina restored"
    s.actors[0].footprint = Footprint::new(28, 50, 2, 2);
    s.actors[0].hp = s.actors[0].max_hp;
    s.actors[0].stamina = s.actors[0].max_stamina;
    let rest_evs = step_action(&mut s, &reg, PlayerAction::Rest);
    let info_msg = rest_evs
        .iter()
        .find_map(|e| match e {
            GameEvent::Info { message, .. } => Some(message.as_str()),
            _ => None,
        })
        .expect("Full-HP Rest must emit Info");
    assert!(
        info_msg.contains("full stamina") && !info_msg.contains("stamina restored"),
        "Full-stamina Rest should not falsely claim stamina restored; got '{info_msg}'"
    );

    // Shadow parity: when SPOTTED in a shadow tile, EnemyPerceptionEvaluated.player_in_shadow
    // must match state.is_player_in_shadow() (false)
    let mut sp = GameState::new_dungeon(42, Some("thief"), &reg).unwrap();
    sp.actors[0].footprint = Footprint::new(17, 37, 2, 2);
    let sentry_idx = sp
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry")
        .unwrap();
    sp.actors[sentry_idx].alert_state = AlertState::Alerted;
    assert!(!sp.is_player_in_shadow());
    let wait_evs = step_action(&mut sp, &reg, PlayerAction::Wait);
    for ev in &wait_evs {
        if let GameEvent::EnemyPerceptionEvaluated {
            player_in_shadow, ..
        } = ev
        {
            assert!(
                !player_in_shadow,
                "EnemyPerceptionEvaluated.player_in_shadow must match state.is_player_in_shadow() == false when SPOTTED"
            );
        }
    }
}

#[test]
fn varek_turns_to_face_rear_attacker_on_telegraph_windup() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();
    let mut s = GameState::new_dungeon_with_character(42, &spec_for_build(&reg, "thief", &["rondel_dagger".into()]), &reg)
    .unwrap();
    let p_idx = s.player_idx().unwrap();
    let v_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_warlord")
        .unwrap();
    let v_id = s.actors[v_idx].id;
    let v_fp = s.actors[v_idx].footprint;
    assert_eq!(s.actors[v_idx].facing, (0, 1), "Varek starts facing south");

    // Sneak directly behind Varek (north of him) and land a rear backstab
    s.actors[p_idx].footprint = Footprint::new(v_fp.x + 1, v_fp.y - 2, 2, 2);
    s.actors[p_idx].stealth_active = true;
    s.recompute_fov();
    let atk_evs = step_action(&mut s, &reg, PlayerAction::Attack { target_id: v_id });
    assert_eq!(s.telemetry.backstabs_landed, 1, "Initial rear dagger hit must backstab; evs={atk_evs:?}");

    // Wait until Varek winds up his Greatclub Sweep — his facing must turn north toward the player
    let mut wound_up = false;
    for _ in 0..8 {
        let v = s.actors.iter().find(|a| a.id == v_id).unwrap();
        if v.telegraph.is_some() {
            assert_eq!(
                v.facing.1, -1,
                "Varek must turn north to face rear attacker when winding up sweep, got facing={:?}",
                v.facing
            );
            wound_up = true;
            break;
        }
        step_action(&mut s, &reg, PlayerAction::Wait);
    }
    assert!(wound_up, "Varek should initiate his Greatclub Sweep windup");
}

#[test]
fn unaware_captain_stays_parleyable_and_cooled_guard_reissues_challenge_grace() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();
    let mut s = GameState::new_dungeon(42, Some("diplomat"), &reg).unwrap();
    let p_idx = s.player_idx().unwrap();
    let sk_idx = s.actors.iter().position(|a| a.role == "skirmisher").unwrap();
    let cap_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_captain")
        .unwrap();
    let cap_id = s.actors[cap_idx].id;

    // 1. Even if Bandit Skirmisher #9 (same faction) is Alerted elsewhere, an Unaware Captain
    //    is NOT in active combat and accepts TalkTo cleanly.
    s.actors[sk_idx].alert_state = AlertState::Alerted;
    s.actors[cap_idx].alert_state = AlertState::Unaware;
    s.actors[cap_idx].challenge_until_tick = 0;
    assert!(
        !s.is_actor_in_active_combat(&s.actors[cap_idx]),
        "Unaware Captain must not report active combat while squadmate is Alerted"
    );
    let cap_fp = s.actors[cap_idx].footprint;
    s.actors[p_idx].footprint = Footprint::new(cap_fp.x, cap_fp.y + 3, 2, 2);
    s.actors[p_idx].stealth_active = false;
    s.recompute_fov();
    step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: cap_id });
    assert_eq!(
        s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("cap_parley"),
        "Unaware Captain must accept TalkTo"
    );

    // 2. When a previously-challenged guard cools down to patrol (e.g. closed door breaks LOS),
    //    challenged_player resets so re-entering LOS grants a fresh challenge grace window.
    let mut s2 = GameState::new_dungeon(42, Some("diplomat"), &reg).unwrap();
    let sen_idx = s2
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry")
        .unwrap();
    let sen_id = s2.actors[sen_idx].id;
    let sen_fp = s2.actors[sen_idx].footprint;
    // Simulate Sentry previously alerted & challenged, now Suspicious with unreachable target behind closed Door #1
    s2.actors[sen_idx].challenged_player = true;
    s2.actors[sen_idx].challenge_until_tick = 0;
    s2.actors[sen_idx].alert_state = AlertState::Suspicious;
    s2.actors[sen_idx].suspicious_target = Some((28, 50)); // behind closed Door #1
    s2.actors[0].footprint = Footprint::new(28, 50, 2, 2);
    s2.recompute_fov();
    // Wait a couple turns so Sentry gives up search and calls reset_actor_to_patrol
    for _ in 0..4 {
        step_action(&mut s2, &reg, PlayerAction::Wait);
    }
    let sen_cooled = s2.actors.iter().find(|a| a.id == sen_id).unwrap();
    assert_eq!(sen_cooled.alert_state, AlertState::Unaware);
    assert!(
        !sen_cooled.challenged_player,
        "reset_actor_to_patrol must clear challenged_player on cooldown"
    );

    // Now open Door #1 and step into Sentry's LOS -> must hail with challenge grace, NOT instant Alerted
    let fps = s2.living_footprints();
    let _ = s2.grid.toggle_linked_door(1, &fps);
    s2.actors[sen_idx].facing = (0, 1);
    s2.actors[0].footprint = Footprint::new(sen_fp.x, sen_fp.y + 4, 2, 2);
    s2.actors[0].stealth_active = false;
    s2.recompute_fov();
    step_action(&mut s2, &reg, PlayerAction::Wait);
    let sen_reseen = s2.actors.iter().find(|a| a.id == sen_id).unwrap();
    assert_eq!(
        sen_reseen.alert_state,
        AlertState::Suspicious,
        "Cooled-down guard re-seeing non-bloodstained Envoy must hail (Suspicious), not instant Alerted"
    );
    assert!(
        sen_reseen.challenge_until_tick > s2.world_tick,
        "Cooled-down guard must re-open challenge grace window"
    );
}

#[test]
fn village_heavy_armour_footsteps_do_not_alert_friendly_npcs_and_merchant_stays_at_post() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();
    let mut s = GameState::new_village_with_preset(42, Some("fighter"), &reg)
        .unwrap();
    let shop_idx = s.actors.iter().position(|a| a.is_merchant).unwrap();
    let shop_id = s.actors[shop_idx].id;
    let shop_start = (s.actors[shop_idx].footprint.x, s.actors[shop_idx].footprint.y);
    let watch_idx = s
        .actors
        .iter()
        .position(|a| a.role == "npc_watchman")
        .unwrap();
    let watch_id = s.actors[watch_idx].id;

    // Walk inside the Smithy front room wearing heavy STR-8 armour (high footstep noise)
    let shop_fp = s.actors[shop_idx].footprint;
    let start_near_shop = find_free_2x2_near_with_los(&s, shop_fp, 2);
    s.actors[0].footprint = start_near_shop;
    s.recompute_fov();
    let step_dir = [(1, 0), (-1, 0), (0, 1), (0, -1)]
        .into_iter()
        .find(|&(dx, dy)| {
            let next = start_near_shop.shifted(dx, dy);
            s.grid.can_place_footprint(next) && s.is_footprint_free(next, Some(s.actors[0].id))
        })
        .unwrap_or((0, 0));
    if step_dir != (0, 0) {
        step_action(&mut s, &reg, PlayerAction::Move { dx: step_dir.0, dy: step_dir.1 });
        step_action(&mut s, &reg, PlayerAction::Move { dx: -step_dir.0, dy: -step_dir.1 });
        step_action(&mut s, &reg, PlayerAction::Move { dx: step_dir.0, dy: step_dir.1 });
    }
    let shop = s.actors.iter().find(|a| a.id == shop_id).unwrap();
    let watch = s.actors.iter().find(|a| a.id == watch_id).unwrap();
    assert_eq!(
        shop.alert_state,
        AlertState::Unaware,
        "Lawful heavy-armour footsteps must not turn Greta the Smith Suspicious"
    );
    assert_eq!(
        (shop.footprint.x, shop.footprint.y),
        shop_start,
        "Greta the Smith must stay behind her counter"
    );
    assert_eq!(
        watch.alert_state,
        AlertState::Unaware,
        "Lawful heavy-armour footsteps must not turn Watchman Bram Suspicious"
    );

    // Even if a loud disturbance occurs near her shop, stationary merchant scans in place without leaving her counter
    let mut evs = Vec::new();
    let noise_fp = Footprint::new(shop_start.0, shop_start.1, 1, 1);
    rpg_core::game::emit_noise_with_volume(&mut s, noise_fp, 12, 95, &mut evs);
    for _ in 0..6 {
        step_action(&mut s, &reg, PlayerAction::Wait);
    }
    let shop_after = s.actors.iter().find(|a| a.id == shop_id).unwrap();
    assert_eq!(
        (shop_after.footprint.x, shop_after.footprint.y),
        shop_start,
        "Stationary merchant must remain anchored at her shop counter even after hearing a disturbance"
    );
}

#[test]
fn blessed_pacifist_can_parley_bailey_stalker_and_approach_hailed_watchpost_sentry() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();

    // 1. Low-Persuasion (20 base) blessed envoy with Mayor Aldric's Letter of Transit can
    //    persuade the Outer Bailey Cloister Stalker directly (both via Sun-Oath blessing and
    //    via the transit letter), and stepping back preserves challenge grace.
    let mut s = GameState::new_dungeon(42, Some("fighter"), &reg).unwrap();
    s.actors[0].set_skill_level(rpg_core::SkillKind::Persuasion, 20);
    s.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
    s.world_flags.insert("oakhaven_transit_letter".to_string());
    s.world_flags.remove("bloodstained");

    let stalker_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_patrol" && a.faction == "ironcrown_bailey")
        .expect("Outer Bailey Cloister Stalker must exist");
    let stalker_id = s.actors[stalker_idx].id;
    let stalker_fp = s.actors[stalker_idx].footprint;
    s.actors[stalker_idx].facing = (1, 1);
    s.actors[0].footprint = Footprint::new(stalker_fp.x + 5, stalker_fp.y + 4, 2, 2);
    s.actors[0].stealth_active = false;
    s.recompute_fov();

    // First sight hails the envoy
    step_action(&mut s, &reg, PlayerAction::Wait);
    assert_eq!(
        s.actors.iter().find(|a| a.id == stalker_id).unwrap().alert_state,
        AlertState::Suspicious
    );

    // Opening parley exposes both the Sun-Oath blessing option and Mayor's Letter of Transit
    step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: stalker_id });
    assert_eq!(
        s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("patrol_parley")
    );
    let choices: Vec<String> = s
        .visible_choices_for_active_dialogue(&reg)
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert!(
        choices.contains(&"patrol_persuade_blessing".to_string()),
        "Outer Bailey stalker must offer Sun-Oath blessing parley before meeting Corvus; got {choices:?}"
    );
    assert!(
        choices.contains(&"patrol_persuade_transit".to_string()),
        "Outer Bailey stalker must offer Mayor's Letter of Transit parley; got {choices:?}"
    );

    // Stepping back refreshes challenge grace so backing away 4 steps does not immediately aggro
    step_action(
        &mut s,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "patrol_step_back".to_string(),
        },
    );
    for _ in 0..4 {
        step_action(&mut s, &reg, PlayerAction::Move { dx: 1, dy: 0 });
    }
    assert_ne!(
        s.actors.iter().find(|a| a.id == stalker_id).unwrap().alert_state,
        AlertState::Alerted,
        "Stepping back from Outer Bailey stalker must not immediately escalate to Alerted"
    );

    // Re-engaging with the transit letter pacifies the Outer Bailey faction cleanly
    let stalker_now = s.actors.iter().find(|a| a.id == stalker_id).unwrap().footprint;
    s.actors[0].footprint = Footprint::new(stalker_now.x + 4, stalker_now.y, 2, 2);
    s.recompute_fov();
    step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: stalker_id });
    step_action(
        &mut s,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "patrol_persuade_transit".to_string(),
        },
    );
    assert_eq!(
        s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("patrol_pacified")
    );
    assert_eq!(
        s.actors.iter().find(|a| a.id == stalker_id).unwrap().disposition,
        Disposition::Pacified
    );

    // 2. Opening Door #1 from (27, 45) when Watchpost Sentry hails from (31, 37) (dist 6)
    //    must grant enough approach grace to walk 6 tiles north and open parley.
    let mut s2 = GameState::new_dungeon(42, Some("fighter"), &reg).unwrap();
    s2.actors[0].set_skill_level(rpg_core::SkillKind::Persuasion, 20);
    s2.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
    s2.world_flags.insert("corvus_sun_oath_countersign".to_string());
    s2.world_flags.remove("bloodstained");

    let sen_idx = s2
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry")
        .expect("Ironcrown Sentry must exist");
    let sen_id = s2.actors[sen_idx].id;
    s2.actors[sen_idx].footprint = Footprint::new(31, 37, 2, 2);
    s2.actors[sen_idx].facing = (0, 1);
    s2.actors[0].footprint = Footprint::new(27, 45, 2, 2);
    s2.actors[0].stealth_active = false;
    s2.recompute_fov();

    // Open Door #1 -> Sentry hails across the doorway
    step_action(&mut s2, &reg, PlayerAction::ToggleDoor { door_id: Some(1) });
    let sen_hailed = s2.actors.iter().find(|a| a.id == sen_id).unwrap();
    assert!(sen_hailed.challenged_player, "Sentry must hail through opened Door #1");
    assert_eq!(sen_hailed.alert_state, AlertState::Suspicious);

    // Walk 1 east + 5 north (matching exact playtest path to (28, 40))
    step_action(&mut s2, &reg, PlayerAction::Move { dx: 1, dy: 0 });
    for _ in 0..5 {
        step_action(&mut s2, &reg, PlayerAction::Move { dx: 0, dy: -1 });
    }
    let sen_approached = s2.actors.iter().find(|a| a.id == sen_id).unwrap();
    assert_eq!(
        sen_approached.alert_state,
        AlertState::Suspicious,
        "Sentry must remain in challenge grace while envoy walks straight north from Door #1"
    );
    assert!(
        sen_approached.telegraph.is_none(),
        "Sentry must not start telegraphing an attack during approach grace"
    );

    // Parley succeeds cleanly with the Sun-Oath countersign
    step_action(&mut s2, &reg, PlayerAction::TalkTo { target_id: sen_id });
    assert_eq!(
        s2.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("sentry_parley")
    );
    step_action(
        &mut s2,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "sentry_persuade_sun_oath".to_string(),
        },
    );
    assert_eq!(
        s2.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("sentry_pacified_sun_oath")
    );
}

#[test]
fn sun_oath_dialogue_polish_hails_altar_heal_mayor_and_varek_choices() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();

    // 1. Distinct per-dialogue hail barks (Sentry vs Warlord Varek)
    let mut s = GameState::new_dungeon(42, Some("diplomat"), &reg).unwrap();
    let sen_idx = s.actors.iter().position(|a| a.role == "dungeon_sentry").unwrap();
    let _ = s.grid.toggle_linked_door(1, &[]);
    s.actors[sen_idx].footprint = Footprint::new(31, 37, 2, 2);
    s.actors[sen_idx].facing = (0, 1);
    s.actors[0].footprint = Footprint::new(28, 42, 2, 2);
    s.actors[0].stealth_active = false;
    s.recompute_fov();
    let sen_evs = step_action(&mut s, &reg, PlayerAction::Wait);
    assert!(
        sen_evs.iter().any(|e| matches!(
            e,
            GameEvent::Info { message, .. }
            if message.contains("Ironcrown Sentry hails you:") && message.contains("Watchpost")
        )),
        "Sentry must emit its custom Watchpost hail bark; got {sen_evs:?}"
    );

    let varek_idx = s.actors.iter().position(|a| a.role == "dungeon_warlord").unwrap();
    let varek_id = s.actors[varek_idx].id;
    let varek_fp = s.actors[varek_idx].footprint;
    s.actors[varek_idx].facing = (0, 1);
    s.actors[0].footprint = Footprint::new(varek_fp.x, varek_fp.y + 4, 2, 2);
    s.recompute_fov();
    let mut varek_evs = Vec::new();
    for _ in 0..3 {
        varek_evs.extend(step_action(&mut s, &reg, PlayerAction::Wait));
    }
    assert!(
        varek_evs.iter().any(|e| matches!(
            e,
            GameEvent::Info { message, .. }
            if message.contains("Warlord Varek hails you:") && message.contains("greatclub")
        )),
        "Warlord Varek must emit his custom ogre warlord hail bark; got {varek_evs:?}"
    );

    // 2. Varek hides contradictory 'varek_bluff' and duplicate 'varek_invoke_oath' when holding Sun-Oath charter
    s.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
    s.world_flags.insert("corvus_sun_oath_charter".to_string());
    s.world_flags.insert("learned_boss_secret".to_string());
    step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: varek_id });
    let v_choices: Vec<String> = s
        .visible_choices_for_active_dialogue(&reg)
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert!(v_choices.contains(&"varek_invoke_sun_oath_charter".to_string()));
    assert!(!v_choices.contains(&"varek_bluff".to_string()));
    assert!(!v_choices.contains(&"varek_invoke_oath".to_string()));
    step_action(&mut s, &reg, PlayerAction::CloseDialogue);

    // 3. Brother Corvus heal does not dead-end when secrets are still unlearned
    let mut s_corvus = GameState::new_dungeon(42, Some("diplomat"), &reg).unwrap();
    s_corvus.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
    let corvus_idx = s_corvus.actors.iter().position(|a| a.role == "dungeon_hermit").unwrap();
    let corvus_id = s_corvus.actors[corvus_idx].id;
    let corvus_fp = s_corvus.actors[corvus_idx].footprint;
    s_corvus.actors[0].footprint = Footprint::new(corvus_fp.x + 2, corvus_fp.y, 2, 2);
    s_corvus.recompute_fov();
    step_action(&mut s_corvus, &reg, PlayerAction::TalkTo { target_id: corvus_id });
    step_action(
        &mut s_corvus,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "blessed_heal".to_string(),
        },
    );
    assert_eq!(
        s_corvus.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("hermit_healed")
    );
    let healed_choices: Vec<String> = s_corvus
        .visible_choices_for_active_dialogue(&reg)
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert!(healed_choices.contains(&"healed_ask_sun_oath_countersign".to_string()));
    assert!(healed_choices.contains(&"healed_ask_sun_oath_charter".to_string()));

    // 4. Sacred Sun-Oath Altar uses altar-flavored Chronicle heal message
    let mut s_shrine = GameState::new_shrine(42, Some("diplomat"), &reg).unwrap();
    s_shrine.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
    let altar = s_shrine
        .props
        .iter()
        .find(|pr| pr.dialogue_id.as_deref() == Some("sun_oath_altar"))
        .expect("Sun-Oath altar prop")
        .clone();
    s_shrine.actors[0].footprint = Footprint::new(altar.x, altar.y + 2, 2, 2);
    s_shrine.recompute_fov();
    step_action(&mut s_shrine, &reg, PlayerAction::InteractProp { prop_id: altar.id });
    let altar_evs = step_action(
        &mut s_shrine,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "altar_blessed_heal".to_string(),
        },
    );
    assert!(
        altar_evs.iter().any(|e| matches!(
            e,
            GameEvent::Info { message, .. } if message.contains("altar's golden warmth")
        )),
        "Altar heal at full HP must use altar-flavored message; got {altar_evs:?}"
    );

    // 5. Mayor Aldric recognizes both Sun-Oath blessing and settled bridge on intro, and uses dedicated Sun-Oath turn-in
    let mut s_v = GameState::new_village_with_preset(42, Some("diplomat"), &reg).unwrap();
    s_v.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
    s_v.world_flags.insert("bridge_toll_resolved".to_string());
    let mayor = s_v
        .actors
        .iter()
        .find(|a| a.dialogue_id.as_deref() == Some("village_quest_giver"))
        .expect("Mayor Aldric")
        .clone();
    s_v.actors[0].footprint = Footprint::new(mayor.footprint.x + 2, mayor.footprint.y, 2, 2);
    s_v.recompute_fov();
    step_action(&mut s_v, &reg, PlayerAction::TalkTo { target_id: mayor.id });
    assert_eq!(
        s_v.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("intro_sun_oath_blessed_bridge_settled")
    );
    step_action(
        &mut s_v,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "accept_standard".to_string(),
        },
    );
    assert_eq!(
        s_v.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("accepted_bridge_settled")
    );
    step_action(&mut s_v, &reg, PlayerAction::CloseDialogue);

    // Simulate bloodless Sanctum Clause diplomacy resolution and verify dedicated Sun-Oath turn-in outro
    s_v.world_flags.insert("boss_persuaded".to_string());
    s_v.world_flags.insert("varek_yielded_sun_oath".to_string());
    s_v.world_flags.insert("ironcrown_resolved_bloodlessly".to_string());
    step_action(&mut s_v, &reg, PlayerAction::TalkTo { target_id: mayor.id });
    assert_eq!(
        s_v.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("turn_in_active_diplomacy_sun_oath")
    );
    step_action(
        &mut s_v,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "turn_in_complete".to_string(),
        },
    );
    assert_eq!(
        s_v.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("turned_in_sun_oath")
    );
}

#[test]
fn test_unblocked_heavy_and_crushing_hits_knock_prone_on_failed_poise_both_sides() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();

    // 1. Enemy -> Player: Warlord Varek's unblocked Greatclub Sweep pushes & knocks Fighter Prone
    let mut s = GameState::new_dungeon(42, Some("fighter"), &reg).unwrap();
    let p_idx = s.player_idx().unwrap();
    let v_idx = s.actors.iter().position(|a| a.role == "dungeon_warlord").unwrap();
    let v_id = s.actors[v_idx].id;
    s.actors[v_idx].footprint = Footprint::new(27, 11, 4, 4);
    s.actors[v_idx].alert_state = AlertState::Alerted;
    s.actors[v_idx].disposition = Disposition::Hostile;
    s.actors[p_idx].footprint = Footprint::new(28, 15, 2, 2);
    s.actors[p_idx].facing = (0, -1);
    s.recompute_fov();

    // Let Varek wind up his Ironbound Greatclub Sweep
    let mut varek_wound_up = false;
    for _ in 0..4 {
        step_action(&mut s, &reg, PlayerAction::Wait);
        if s.actors[v_idx].telegraph.is_some() {
            varek_wound_up = true;
            break;
        }
    }
    assert!(varek_wound_up, "Warlord Varek should wind up his telegraphed Greatclub Sweep");

    // Advance until Varek's telegraph executes during a player Attack (unblocked)
    let mut player_knocked_prone = false;
    let mut preview_predicted_prone = false;
    for _ in 0..4 {
        let prev = rpg_core::preview::preview_action(&s, &reg, &PlayerAction::Attack { target_id: v_id });
        if prev.player_knocked_prone_by_hit && prev.player_lands_prone {
            preview_predicted_prone = true;
        }
        let evs = step_action(&mut s, &reg, PlayerAction::Attack { target_id: v_id });
        if evs.iter().any(|e| matches!(
            e,
            GameEvent::AttackResolved { attacker_id, defender_id, outcome, .. }
                if *attacker_id == v_id && *defender_id == s.actors[p_idx].id && outcome.defender_prone_applied
        )) {
            player_knocked_prone = true;
            break;
        }
    }
    assert!(preview_predicted_prone, "ActionPreview must warn when an unblocked heavy hit will knock player Prone");
    assert!(player_knocked_prone, "Warlord Varek's unblocked Greatclub Sweep must knock player Prone");
    assert!(s.actors[p_idx].is_prone, "Player must be Prone after failing poise check against Greatclub Sweep");
    assert_ne!(
        (s.actors[p_idx].footprint.x, s.actors[p_idx].footprint.y),
        (28, 15),
        "Warlord Varek's unblocked Greatclub Sweep must also push the player back"
    );

    // 2. Player -> Enemy: Player swinging raven_warhammer (stagger 24, push 1) knocks low-poise Sentry Prone
    let mut s2 = GameState::new_dungeon(42, Some("fighter"), &reg).unwrap();
    let p2 = s2.player_idx().unwrap();
    let e2 = s2.actors.iter().position(|a| a.role == "dungeon_sentry").unwrap();
    let e2_id = s2.actors[e2].id;
    let wh = reg.instantiate_weapon(999_001, "raven_warhammer", None).unwrap();
    s2.actors[p2].equipment.main_hand = Some(wh);
    s2.actors[p2].equipment.off_hand = None;
    s2.actors[e2].footprint = Footprint::new(28, 37, 2, 2);
    s2.actors[e2].alert_state = AlertState::Alerted;
    s2.actors[e2].disposition = Disposition::Hostile;
    s2.actors[e2].hp = 90;
    s2.actors[e2].max_hp = 90;
    s2.actors[e2].stamina = 0; // open / unblocked
    s2.actors[e2].next_act_tick = s2.world_tick + 120; // mid-recovery so sentry doesn't step out of reach at t=0
    s2.actors[p2].footprint = Footprint::new(28, 39, 2, 2);
    s2.actors[p2].facing = (0, -1);
    s2.recompute_fov();

    let prev2 = rpg_core::preview::preview_action(&s2, &reg, &PlayerAction::Attack { target_id: e2_id });
    assert!(
        prev2.targets.iter().any(|t| t.actor_id == e2_id && t.prone),
        "Preview must indicate target will be knocked Prone by heavy warhammer"
    );
    let evs2 = step_action(&mut s2, &reg, PlayerAction::Attack { target_id: e2_id });
    assert!(
        evs2.iter().any(|e| matches!(
            e,
            GameEvent::AttackResolved { defender_id, outcome, .. }
                if *defender_id == e2_id && outcome.defender_prone_applied
        )),
        "Player heavy warhammer hit should knock low-poise enemy Prone; evs={evs2:?}"
    );
    assert!(s2.actors[e2].is_prone, "Enemy must be Prone after failing poise check against player's warhammer");
}

#[test]
fn test_dive_1_to_2_tiles_in_any_direction_including_knight_offsets() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();
    let mut s = GameState::new_dungeon(42, Some("traveller"), &reg).unwrap();
    let p_idx = s.player_idx().unwrap();
    // Open courtyard floor in Outer Bailey around (28, 60)
    for &(dx, dy) in &[(2, 1), (-2, 1), (1, -2), (-1, -2), (1, 1), (-2, 0)] {
        s.actors[p_idx].footprint = Footprint::new(28, 60, 2, 2);
        s.actors[p_idx].stamina = s.actors[p_idx].max_stamina;
        s.actors[p_idx].is_prone = false;
        let evs = step_action(&mut s, &reg, PlayerAction::Dive { dx, dy });
        assert!(
            evs.iter().any(|e| matches!(e, GameEvent::ActorDived { x, y, .. } if *x == 28 + dx && *y == 60 + dy)),
            "Expected Dive ({dx}, {dy}) to succeed from (28, 60); got {evs:?}"
        );
    }
    // Still rejects radius > 2
    s.actors[p_idx].footprint = Footprint::new(28, 60, 2, 2);
    s.actors[p_idx].stamina = s.actors[p_idx].max_stamina;
    let bad = step_action(&mut s, &reg, PlayerAction::Dive { dx: 3, dy: 0 });
    assert!(!bad.iter().any(|e| matches!(e, GameEvent::ActorDived { .. })));
}

#[test]
fn test_move_into_adjacent_ally_in_doorway_auto_swaps() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();
    let mut s = GameState::new_dungeon(42, Some("traveller"), &reg).unwrap();
    let p_idx = s.player_idx().unwrap();
    // Spawn a recruited Watchman Bram standing in the 2-tile Crossroads doorway (28, 44)
    let mut next_item_id = 900_000u64;
    let watchman_def = reg
        .creatures
        .values()
        .find(|c| c.role == "npc_watchman")
        .expect("npc_watchman creature def");
    let mut bram = rpg_core::actor::Actor::from_creature_def(
        777,
        watchman_def,
        28,
        44,
        &mut next_item_id,
        &reg,
    )
    .unwrap();
    bram.facing = (0, 1);
    bram.is_player_ally = true;
    bram.disposition = Disposition::Friendly;
    let bram_id = bram.id;
    s.actors.push(bram);
    for (tx, ty) in [(28, 44), (29, 44)] {
        if let Some(rpg_core::grid::TileKind::LinkedDoor { door_id, .. }) = s.grid.get(tx, ty) {
            s.grid.set(tx, ty, rpg_core::grid::TileKind::LinkedDoor { door_id, open: true });
        }
    }
    s.actors[p_idx].footprint = Footprint::new(28, 46, 2, 2);
    s.recompute_fov();

    let evs = step_action(&mut s, &reg, PlayerAction::Move { dx: 0, dy: -1 });
    assert!(
        evs.iter().any(|e| matches!(e, GameEvent::ActorSwapped { actor_b_id, .. } if *actor_b_id == bram_id)),
        "Moving into an adjacent ally blocking a doorway must auto-swap tiles; evs={evs:?}"
    );
    assert_eq!((s.actors[p_idx].footprint.x, s.actors[p_idx].footprint.y), (28, 44));
    let bram_after = s.actors.iter().find(|a| a.id == bram_id).unwrap();
    assert_eq!((bram_after.footprint.x, bram_after.footprint.y), (28, 46));
}

#[test]
fn test_gate_keys_are_dedicated_key_kind_and_crossbow_has_crossbow_icon() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();

    // Crossbow uses dedicated crossbow silhouette/icon
    let xbow = reg.weapons.get("ironcrown_crossbow").expect("ironcrown_crossbow");
    assert_eq!(xbow.silhouette, "crossbow");

    // Dungeon keys are ItemKind::Key, render as "key", cannot be equipped to ring slots, and unlock gates
    let mut s = GameState::new_dungeon(42, Some("fighter"), &reg).unwrap();
    let p_idx = s.player_idx().unwrap();
    let key_inst = s
        .actors
        .iter()
        .flat_map(|a| a.inventory.placements.iter().map(|pl| &pl.item))
        .find(|it| it.quest_tag.as_deref() == Some("outer_gate_key"))
        .expect("outer_gate_key carrier");
    assert!(key_inst.is_key(), "Gate key must be ItemKind::Key, got {:?}", key_inst.kind);
    assert_eq!(key_inst.icon_model_id(&reg), "key");

    let ring_before = s.actors[p_idx].equipment.accessories.clone();
    let max_hp_before = s.actors[p_idx].max_hp;
    let mut dropped_key = key_inst.clone();
    dropped_key.instance_id = 888_123;
    s.ground_items.push(rpg_core::dungeon::GroundItem {
        x: s.actors[p_idx].footprint.x,
        y: s.actors[p_idx].footprint.y,
        item: dropped_key,
    });
    // Attempting EquipItemToSlot on a Key must NOT displace equipped rings or alter max_hp
    step_action(
        &mut s,
        &reg,
        PlayerAction::EquipItemToSlot {
            item_id: 888_123,
            target_slot: None,
        },
    );
    assert_eq!(s.actors[p_idx].equipment.accessories, ring_before);
    assert_eq!(s.actors[p_idx].max_hp, max_hp_before);
}

#[test]
fn test_corvus_and_bridge_footpad_never_stall_target_unreachable() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();

    // 1. Brother Corvus provoked at dist=1 flees/cowers instead of logging target_unreachable
    let mut s = GameState::new_dungeon(42, Some("fighter"), &reg).unwrap();
    let p_idx = s.player_idx().unwrap();
    let c_idx = s.actors.iter().position(|a| a.role == "dungeon_hermit").unwrap();
    let c_id = s.actors[c_idx].id;
    s.actors[p_idx].footprint = Footprint::new(26, 50, 2, 2);
    s.actors[c_idx].footprint = Footprint::new(24, 48, 2, 2);
    s.actors[c_idx].hp = 120;
    s.actors[c_idx].max_hp = 120;
    s.recompute_fov();

    let mut all_evs = step_action(&mut s, &reg, PlayerAction::Attack { target_id: c_id });
    all_evs.extend(step_action(&mut s, &reg, PlayerAction::Wait));
    all_evs.extend(step_action(&mut s, &reg, PlayerAction::Wait));
    assert!(
        !all_evs.iter().any(|e| matches!(
            e,
            GameEvent::EnemyDecisionMade { actor_id, reason, .. }
                if *actor_id == c_id && reason.contains("unreachable")
        )),
        "Unarmed provoked Brother Corvus must never log target_unreachable"
    );

    // 2. Ironcrown Footpad behind Toll-Sergeant Dren on the Oakhaven bridge holds formation cleanly
    let mut sv = GameState::new_village_with_preset(42, Some("fighter"), &reg).unwrap();
    let pv = sv.player_idx().unwrap();
    let dren_idx = sv.actors.iter().position(|a| a.role == "village_bridge_tollkeeper").unwrap();
    let foot_idx = sv.actors.iter().position(|a| a.role == "village_bridge_guard").unwrap();
    let foot_id = sv.actors[foot_idx].id;
    let bridge_return = sv.default_spawn;
    sv.actors[pv].footprint = Footprint::new(bridge_return.0, bridge_return.1 + 1, 2, 2);
    sv.actors[dren_idx].disposition = Disposition::Hostile;
    sv.actors[dren_idx].alert_state = AlertState::Alerted;
    sv.actors[foot_idx].disposition = Disposition::Hostile;
    sv.actors[foot_idx].alert_state = AlertState::Alerted;
    sv.recompute_fov();

    let mut v_evs = Vec::new();
    for _ in 0..3 {
        v_evs.extend(step_action(&mut sv, &reg, PlayerAction::Wait));
    }
    assert!(
        !v_evs.iter().any(|e| matches!(
            e,
            GameEvent::EnemyDecisionMade { actor_id, reason, .. }
                if *actor_id == foot_id && reason.contains("unreachable")
        )),
        "Trailing bridge Footpad blocked by Dren must hold formation / close up instead of target_unreachable"
    );
}

#[test]
fn test_action_preview_surfaces_projected_telegraphs_and_same_turn_trades() {
    let reg = ContentRegistry::load_from_dir(Path::new("../data")).unwrap();
    let mut s = GameState::new_dungeon(42, Some("traveller"), &reg).unwrap();
    let p_idx = s.player_idx().unwrap();
    let e_idx = s.actors.iter().position(|a| a.role == "dungeon_sentry").unwrap();
    s.actors[e_idx].footprint = Footprint::new(28, 37, 2, 2);
    s.actors[e_idx].alert_state = AlertState::Alerted;
    s.actors[e_idx].disposition = Disposition::Hostile;
    s.actors[e_idx].next_act_tick = s.world_tick + 5;
    s.actors[p_idx].footprint = Footprint::new(28, 41, 2, 2);
    s.recompute_fov();

    // Moving 1 step into melee range provokes the Sentry to wind up a telegraph -> projected_telegraphs!
    let prev_move = rpg_core::preview::preview_action(&s, &reg, &PlayerAction::Move { dx: 0, dy: -1 });
    assert!(
        prev_move.projected_telegraphs.iter().any(|pt| pt.actor_id == s.actors[e_idx].id && pt.is_new),
        "Move preview into enemy range should surface newly provoked telegraph; got {prev_move:?}"
    );
}
