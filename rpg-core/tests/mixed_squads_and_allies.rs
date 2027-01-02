use std::path::Path;

use rpg_core::grid::Footprint;
use rpg_core::{
    preview_action, state_hash, step_action, AlertState, AllyOrder, CharacterCreationSpec,
    ContentRegistry, Disposition, GameEvent, GameState, PlayerAction, ZoneId,
};

fn load_reg() -> ContentRegistry {
    let dir = if Path::new("data").is_dir() {
        Path::new("data")
    } else {
        Path::new("../data")
    };
    ContentRegistry::load_from_dir(dir).expect("load data registry")
}

fn spec_for(reg: &ContentRegistry, preset: &str, weapons: &[&str]) -> CharacterCreationSpec {
    let mut spec = CharacterCreationSpec::from_preset(preset, reg)
        .unwrap_or_else(|_| CharacterCreationSpec::level1_default(reg));
    if !weapons.is_empty() {
        spec.starting_weapons = weapons.iter().map(|s| s.to_string()).collect();
    }
    spec
}

fn accept_ironcrown_contract_in_village(state: &mut GameState, reg: &ContentRegistry) {
    let mayor_idx = state
        .actors
        .iter()
        .position(|a| a.role == "npc_quest_giver" && a.is_alive())
        .expect("Mayor Aldric present");
    let mayor_id = state.actors[mayor_idx].id;
    let mayor_fp = state.actors[mayor_idx].footprint;
    let p_idx = state.player_idx().unwrap();
    let near = state
        .find_free_footprint_near(mayor_fp, false, 1, 4)
        .expect("free spot near Mayor");
    state.actors[p_idx].footprint = near;
    let _ = step_action(state, reg, PlayerAction::TalkTo { target_id: mayor_id });
    assert!(state.active_dialogue.is_some(), "dialogue with Mayor opened");
    let _ = step_action(
        state,
        reg,
        PlayerAction::DialogueReply {
            choice_id: "accept_standard".to_string(),
        },
    );
    let _ = step_action(state, reg, PlayerAction::CloseDialogue);
    assert_eq!(
        state.quest_status("village_ironcrown_contract"),
        rpg_core::QuestStatus::Active
    );
}

fn recruit_bram_in_village(state: &mut GameState, reg: &ContentRegistry) -> u64 {
    let bram_idx = state
        .actors
        .iter()
        .position(|a| a.role == "npc_watchman" && a.is_alive())
        .expect("Watchman Bram present");
    let bram_id = state.actors[bram_idx].id;
    let bram_fp = state.actors[bram_idx].footprint;
    let p_idx = state.player_idx().unwrap();
    let near = state
        .find_free_footprint_near(bram_fp, false, 1, 4)
        .expect("free spot near Bram");
    state.actors[p_idx].footprint = near;
    let _ = step_action(state, reg, PlayerAction::TalkTo { target_id: bram_id });
    let _ = step_action(
        state,
        reg,
        PlayerAction::DialogueReply {
            choice_id: "watch_ask_recruit".to_string(),
        },
    );
    let is_blessed = state
        .player()
        .unwrap()
        .has_patron_effect("sun_oath_blessing");
    if is_blessed {
        let _ = step_action(
            state,
            reg,
            PlayerAction::DialogueReply {
                choice_id: "watch_recruit_duty_oath".to_string(),
            },
        );
        assert_eq!(
            state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
            Some("watch_recruit_oath_warn"),
            "Sun-Oath blessed player must receive Bram's explicit vow warning"
        );
        let _ = step_action(
            state,
            reg,
            PlayerAction::DialogueReply {
                choice_id: "watch_oath_confirm".to_string(),
            },
        );
    } else {
        let _ = step_action(
            state,
            reg,
            PlayerAction::DialogueReply {
                choice_id: "watch_recruit_duty".to_string(),
            },
        );
    }
    let _ = step_action(state, reg, PlayerAction::CloseDialogue);
    assert!(state.has_active_ally(), "Bram must be active ally");
    bram_id
}

#[test]
fn test_shield_advance_and_ranged_cqc_pressure() {
    let reg = load_reg();

    // 1. Starter quiver tightened to 12 arrows & Ironcrown Keep includes lootable arrow bundles
    assert_eq!(reg.ammo.get("iron_arrows").unwrap().bundle_size, 12);
    let mut s = GameState::new_dungeon_with_character(
        42,
        &spec_for(&reg, "thief", &["hunting_bow", "rondel_dagger"]),
        &reg,
    )
    .unwrap();
    assert_eq!(s.player().unwrap().ammo_count_for_type("arrow", &reg), 12);
    assert!(
        s.ground_items
            .iter()
            .filter(|g| g.item.def_id() == "iron_arrows")
            .count()
            >= 2,
        "Ironcrown Keep should have lootable arrow bundles"
    );

    // Clear Garrison Hall corridor and place player (bow) facing shielded dungeon_sentry
    let p_idx = s.player_idx().unwrap();
    s.actors[p_idx].footprint = Footprint::new(28, 30, 2, 2);
    s.actors[p_idx].stealth_active = false;
    let e_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry" && a.is_alive())
        .unwrap();
    let e_id = s.actors[e_idx].id;
    // Silence other hostiles so we isolate 1v1 bow vs shield-bearer cleanly
    for a in &mut s.actors {
        if !a.is_player && a.id != e_id {
            a.disposition = Disposition::Pacified;
        }
    }
    s.actors[e_idx].footprint = Footprint::new(28, 22, 2, 2);
    s.actors[e_idx].facing = (0, 1);
    s.actors[e_idx].disposition = Disposition::Hostile;
    s.actors[e_idx].alert_state = AlertState::Alerted;
    s.actors[e_idx].shield_advancing = true;
    s.actors[e_idx].hp = 60;
    s.actors[e_idx].max_hp = 60;

    // 2. Frontal shot against shield-advancing guard: preview & step match 1:1 with shielded_front = true
    let act = PlayerAction::Attack { target_id: e_id };
    let prev_front = preview_action(&s, &reg, &act);
    let t_prev = prev_front
        .targets
        .iter()
        .find(|t| t.actor_id == e_id)
        .expect("target in preview");
    assert!(
        t_prev.shielded_front,
        "Hovering ranged shot onto shield-advancing front-liner must signpost shielded_front"
    );

    let mut s_front = s.clone();
    let hp_before = s_front.actors[e_idx].hp;
    let evs_front = step_action(&mut s_front, &reg, act.clone());
    let actual_front_dmg = hp_before - s_front.actors[e_idx].hp;
    assert_eq!(
        actual_front_dmg, t_prev.damage,
        "preview_action must match step_action damage 1:1"
    );
    assert!(evs_front.iter().any(|ev| matches!(
        ev,
        GameEvent::AttackResolved { outcome, is_ranged: true, .. } if outcome.shielded_front && outcome.blocked
    )));

    // 3. Flanked shot (enemy facing away) bypasses frontal shield and deals strictly higher damage
    let mut s_flank = s.clone();
    s_flank.actors[e_idx].facing = (0, -1); // Rear flank relative to player at y=30
    let prev_flank = preview_action(&s_flank, &reg, &act);
    let tf = prev_flank
        .targets
        .iter()
        .find(|t| t.actor_id == e_id)
        .unwrap();
    assert!(!tf.shielded_front, "Rear flank must bypass frontal shield");
    assert!(tf.flanked, "Ranged rear shot must register flanked");
    assert!(
        tf.damage > t_prev.damage,
        "Flanked bow shot ({}) must out-damage shielded frontal shot ({})",
        tf.damage,
        t_prev.damage
    );

    // 4. Winded enemy loses frontal shield-advance mitigation
    let mut s_winded = s.clone();
    s_winded.actors[e_idx].stamina = 4; // Winded (<30%)
    let prev_winded = preview_action(&s_winded, &reg, &act);
    let tw = prev_winded
        .targets
        .iter()
        .find(|t| t.actor_id == e_id)
        .unwrap();
    assert!(
        !tw.shielded_front && tw.damage > t_prev.damage,
        "Winded shield-bearer must lose frontal shield mitigation (winded={}, front={})",
        tw.damage,
        t_prev.damage
    );

    // 5. Close-Quarters Ranged Pressure when firing while hostile stands within melee reach
    let mut s_cqc = s.clone();
    s_cqc.actors[e_idx].footprint = Footprint::new(28, 28, 2, 2); // edge distance 0 -> adjacent
    s_cqc.actors[e_idx].facing = (0, -1); // unshielded facing so we isolate CQC dmg penalty cleanly
    s_cqc.actors[e_idx].shield_advancing = false;
    let stam_before = s_cqc.actors[p_idx].stamina;
    let prev_cqc = preview_action(&s_cqc, &reg, &act);
    let tcqc = prev_cqc
        .targets
        .iter()
        .find(|t| t.actor_id == e_id)
        .unwrap();
    assert!(tcqc.cqc_pressured, "Point-blank bow shot must signpost cqc_pressured");
    assert!(
        tcqc.damage < tf.damage,
        "CQC bow shot ({}) must deal reduced damage vs clear mid-range shot ({})",
        tcqc.damage,
        tf.damage
    );
    let _ = step_action(&mut s_cqc, &reg, act);
    let stam_spent = stam_before - s_cqc.actors[p_idx].stamina;
    let base_bow_stam = reg.weapons.get("hunting_bow").unwrap().stamina_cost;
    assert!(
        stam_spent >= base_bow_stam + reg.combat.ranged_cqc_stamina_extra - 2,
        "CQC firing must incur extra stamina strain (spent={stam_spent}, base={base_bow_stam})"
    );
}

#[test]
fn test_crossbowman_bolt_line_cover_and_guard_rules() {
    let reg = load_reg();
    let mut s = GameState::new_dungeon_with_character(
        42,
        &spec_for(&reg, "fighter", &["arming_sword"]),
        &reg,
    )
    .unwrap();

    // Verify Outer Bailey & Garrison Hall Crossbowman spawns exist
    let xbows: Vec<_> = s
        .actors
        .iter()
        .filter(|a| a.role == "dungeon_crossbowman" && a.is_alive())
        .collect();
    assert!(
        xbows.len() >= 2,
        "Expected at least 2 Ironcrown Crossbowmen (Outer Bailey & Garrison Hall), found {}",
        xbows.len()
    );

    // Isolate the Garrison Crossbowman in Garrison Hall
    let x_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_crossbowman" && a.faction == "ironcrown_garrison")
        .unwrap();
    let x_id = s.actors[x_idx].id;
    for a in &mut s.actors {
        if !a.is_player && a.id != x_id {
            a.disposition = Disposition::Pacified;
        }
    }
    let p_idx = s.player_idx().unwrap();
    // Place Crossbowman at (34, 26) and player at (28, 26) with clean LOS
    s.actors[x_idx].footprint = Footprint::new(34, 26, 2, 2);
    s.actors[x_idx].facing = (-1, 0);
    s.actors[x_idx].alert_state = AlertState::Alerted;
    s.actors[x_idx].disposition = Disposition::Hostile;
    s.actors[x_idx].challenged_player = true;
    s.actors[p_idx].footprint = Footprint::new(28, 26, 2, 2);
    s.actors[p_idx].facing = (1, 0);

    // Advance 1 wait tick so Crossbowman locks a bolt_line telegraph
    let evs1 = step_action(&mut s, &reg, PlayerAction::Wait);
    let tel = s.actors[x_idx]
        .telegraph
        .clone()
        .expect("Crossbowman must lock a bolt_line telegraph");
    assert_eq!(tel.shape, "bolt_line");
    assert!(tel.is_ranged);
    assert!(
        evs1.iter()
            .any(|e| matches!(e, GameEvent::TelegraphStarted { actor_id, .. } if *actor_id == x_id)),
        "TelegraphStarted event expected"
    );

    // Branch A: Player uses [Guard / Block] (Wait) with shield -> holds through bolt impact cleanly,
    // blocks with shield (NO parry, NO long-range recoil on the crossbowman!)
    let mut s_guard = s.clone();
    let x_pos_before = s_guard.actors[x_idx].footprint;
    let guard_prev = preview_action(&s_guard, &reg, &PlayerAction::Wait);
    assert!(guard_prev.player_blocked, "Shield Guard must block incoming bolt");
    assert!(!guard_prev.player_parried, "Ranged bolts must never be parried");
    assert!(
        guard_prev.parry_recoil_target_id.is_none() && guard_prev.shield_recoil_target_id.is_none(),
        "Blocking a distant bolt must never recoil the crossbowman"
    );
    let evs_guard = step_action(&mut s_guard, &reg, PlayerAction::Wait);
    assert_eq!(
        s_guard.actors[x_idx].footprint, x_pos_before,
        "Crossbowman position must not recoil when bolt is shield-blocked"
    );
    assert!(evs_guard.iter().any(|e| matches!(
        e,
        GameEvent::AttackResolved {
            attacker_id,
            is_ranged: true,
            outcome,
            ..
        } if *attacker_id == x_id && outcome.blocked && !outcome.parried && !outcome.attacker_recoiled
    )));

    // Branch B: Player sidesteps completely out of the bolt_line -> 0 damage
    let mut s_dodge = s.clone();
    let hp_before = s_dodge.actors[p_idx].hp;
    let _ = step_action(&mut s_dodge, &reg, PlayerAction::Dive { dx: 0, dy: -2 });
    let _ = step_action(&mut s_dodge, &reg, PlayerAction::Wait);
    assert_eq!(
        s_dodge.actors[p_idx].hp, hp_before,
        "Diving clear of the bolt_line must take 0 damage"
    );

    // Branch C: Dynamic mid-windup door closure blocks the bolt cleanly
    let mut s_door = s.clone();
    // Place an open door right in the middle of the bolt_line (tile x=31, y=26..27) and close it!
    let door_id = 99u32;
    s_door.grid.set(31, 26, rpg_core::grid::TileKind::LinkedDoor { door_id, open: false });
    s_door.grid.set(31, 27, rpg_core::grid::TileKind::LinkedDoor { door_id, open: false });
    let hp_door_before = s_door.actors[p_idx].hp;
    let _ = step_action(&mut s_door, &reg, PlayerAction::Wait);
    assert_eq!(
        s_door.actors[p_idx].hp, hp_door_before,
        "Closing a door mid-windup across a bolt_line must physically block the bolt"
    );
}

#[test]
fn test_ally_doorway_swap_orders_and_rest_recovery() {
    let reg = load_reg();
    let mut s = GameState::new_village_with_character(
        42,
        &spec_for(&reg, "traveller", &["arming_sword"]),
        &reg,
    )
    .unwrap();
    accept_ironcrown_contract_in_village(&mut s, &reg);
    let bram_id = recruit_bram_in_village(&mut s, &reg);

    // Travel to Ironcrown Keep -> Bram accompanies player cleanly
    s.transition_to_zone(ZoneId::Dungeon, (28, 70), &reg)
        .expect("travel to dungeon with Bram");
    let p_idx = s.player_idx().unwrap();
    let b_idx = s
        .actors
        .iter()
        .position(|a| a.id == bram_id && a.is_alive() && a.is_player_ally)
        .expect("Bram must arrive in Ironcrown Keep");
    assert!(
        s.actors[p_idx]
            .footprint
            .edge_distance(s.actors[b_idx].footprint)
            <= 3,
        "Bram should spawn near player on zone entry"
    );

    // Place player & Bram inside the 2-tile wide Antechamber Doorway (x=28..29, y=44)
    // Open Door #1 first
    let fps = s.living_footprints();
    let _ = s.grid.toggle_linked_door(1, &fps);
    s.actors[p_idx].footprint = Footprint::new(28, 45, 2, 2);
    s.actors[b_idx].footprint = Footprint::new(28, 43, 2, 2);

    // 1. Preview SwapWithAlly matches exact swap semantics
    let swap_act = PlayerAction::SwapWithAlly { target_id: bram_id };
    let sprev = preview_action(&s, &reg, &swap_act);
    assert_eq!(sprev.action_kind, "swap");
    assert_eq!(sprev.player_dest, (28, 43));

    // 2. Execute SwapWithAlly -> atomic 2x2 doorway swap with ActorSwapped event
    let h_before = state_hash(&s);
    let evs = step_action(&mut s, &reg, swap_act);
    assert_eq!(s.actors[p_idx].footprint, Footprint::new(28, 43, 2, 2));
    assert_eq!(s.actors[b_idx].footprint, Footprint::new(28, 45, 2, 2));
    assert!(evs
        .iter()
        .any(|e| matches!(e, GameEvent::ActorSwapped { .. })));

    // 3. Moving back into Bram via WASD Move { dx: 0, dy: 1 } also atomically swaps!
    let evs2 = step_action(&mut s, &reg, PlayerAction::Move { dx: 0, dy: 1 });
    assert_eq!(s.actors[p_idx].footprint, Footprint::new(28, 45, 2, 2));
    assert_eq!(s.actors[b_idx].footprint, Footprint::new(28, 43, 2, 2));
    assert!(evs2
        .iter()
        .any(|e| matches!(e, GameEvent::ActorSwapped { .. })));
    assert_ne!(h_before, state_hash(&s));

    // 4. Hold order parks Bram on his tile; state_hash reflects order change deterministically
    let h_follow = state_hash(&s);
    let _ = step_action(
        &mut s,
        &reg,
        PlayerAction::SetAllyOrder {
            order: AllyOrder::Hold,
        },
    );
    assert_eq!(s.ally_order, AllyOrder::Hold);
    assert_ne!(h_follow, state_hash(&s), "state_hash must include ally_order");
    let bram_hold_pos = s.actors[b_idx].footprint;
    // Walk player several tiles south in Safe Antechamber
    for _ in 0..4 {
        let _ = step_action(&mut s, &reg, PlayerAction::Move { dx: 0, dy: 1 });
    }
    assert_eq!(
        s.actors[b_idx].footprint, bram_hold_pos,
        "Ally on Hold must stay parked on their tile"
    );

    // 5. Rest recovery applies to active allies (75% max_hp cap, full stamina, bleed cured)
    // Move both player & Bram safely inside Safe Antechamber and close Door #1 so no hostile is in sight.
    s.actors[p_idx].footprint = Footprint::new(28, 49, 2, 2);
    s.actors[b_idx].footprint = Footprint::new(26, 49, 2, 2);
    let fps_close = s.living_footprints();
    let _ = s.grid.toggle_linked_door(1, &fps_close);
    s.recompute_fov();
    assert!(s.can_player_rest(), "Safe Antechamber with Door #1 closed must allow Rest");
    s.actors[b_idx].hp = 20;
    s.actors[b_idx].stamina = 10;
    s.actors[b_idx].bleed_turns = 2;
    let _ = step_action(&mut s, &reg, PlayerAction::Rest);
    let expected_cap = (s.actors[b_idx].max_hp * 3) / 4;
    assert_eq!(
        s.actors[b_idx].hp, expected_cap,
        "Rest must heal wounded ally up to 75% max_hp cap"
    );
    assert_eq!(
        s.actors[b_idx].stamina, s.actors[b_idx].max_stamina,
        "Rest must restore full ally stamina"
    );
    assert_eq!(s.actors[b_idx].bleed_turns, 0, "Rest must cure ally bleed");
}

#[test]
fn test_ally_assisted_flanking_and_opening_bypass() {
    let reg = load_reg();
    let mut s = GameState::new_village_with_character(
        42,
        &spec_for(&reg, "traveller", &["arming_sword"]),
        &reg,
    )
    .unwrap();
    accept_ironcrown_contract_in_village(&mut s, &reg);
    let bram_id = recruit_bram_in_village(&mut s, &reg);
    s.transition_to_zone(ZoneId::Dungeon, (28, 70), &reg).unwrap();

    // Isolate the armoured Ironcrown Captain in Garrison Hall
    let cap_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_captain" && a.is_alive())
        .unwrap();
    let cap_id = s.actors[cap_idx].id;
    for a in &mut s.actors {
        if !a.is_player && !a.is_player_ally && a.id != cap_id {
            a.disposition = Disposition::Pacified;
        }
    }
    let p_idx = s.player_idx().unwrap();
    let b_idx = s.actors.iter().position(|a| a.id == bram_id).unwrap();

    // Position Captain at (28, 26), Bram directly in front at (28, 28), player at (28, 24) behind Captain
    s.actors[cap_idx].footprint = Footprint::new(28, 26, 2, 2);
    s.actors[cap_idx].facing = (0, 1); // Facing Bram!
    s.actors[cap_idx].alert_state = AlertState::Alerted;
    s.actors[cap_idx].disposition = Disposition::Hostile;
    s.actors[b_idx].footprint = Footprint::new(28, 28, 2, 2);
    s.actors[b_idx].facing = (0, -1);

    // Compare frontal player strike vs rear-flank strike while Bram pins the Captain's front arc
    let mut s_front = s.clone();
    s_front.actors[b_idx].footprint = Footprint::new(22, 28, 2, 2); // move Bram aside
    s_front.actors[p_idx].footprint = Footprint::new(28, 28, 2, 2); // player in front
    let prev_front = preview_action(&s_front, &reg, &PlayerAction::Attack { target_id: cap_id });
    let t_front = prev_front.targets.iter().find(|t| t.actor_id == cap_id).unwrap();

    s.actors[p_idx].footprint = Footprint::new(28, 24, 2, 2); // player behind Captain while Bram holds front!
    let prev_flank = preview_action(&s, &reg, &PlayerAction::Attack { target_id: cap_id });
    let t_flank = prev_flank.targets.iter().find(|t| t.actor_id == cap_id).unwrap();
    assert!(t_flank.flanked && t_flank.opening_hit, "Striking Captain's back while Bram holds front must trigger Flank + Opening");
    assert!(
        t_flank.damage > t_front.damage,
        "Ally-assisted rear flank ({}) must deal strictly more damage than frontal hit ({})",
        t_flank.damage,
        t_front.damage
    );
}

#[test]
fn test_stealth_friendly_fire_and_sun_oath_integrity() {
    let reg = load_reg();
    let mut s = GameState::new_village_with_character(
        42,
        &spec_for(&reg, "fighter", &["battle_axe"]),
        &reg,
    )
    .unwrap();
    accept_ironcrown_contract_in_village(&mut s, &reg);
    let bram_id = recruit_bram_in_village(&mut s, &reg);

    // 1. Zone-agnostic accidental friendly-fire isolation (Ashwater Bridge inside ZoneId::Village!)
    let p_idx = s.player_idx().unwrap();
    let b_idx = s.actors.iter().position(|a| a.id == bram_id).unwrap();
    let dren_idx = s
        .actors
        .iter()
        .position(|a| a.faction == "ironcrown_bridge" && a.is_alive())
        .expect("bridge bandit present");
    let dren_id = s.actors[dren_idx].id;
    let dren_fp = s.actors[dren_idx].footprint;
    s.actors[dren_idx].disposition = Disposition::Hostile;
    s.actors[dren_idx].alert_state = AlertState::Alerted;
    // Place player & Bram adjacent to Dren so player's Battle Axe cleave clips Bram on Ashwater Bridge!
    s.actors[p_idx].footprint = Footprint::new(dren_fp.x - 2, dren_fp.y, 2, 2);
    s.actors[b_idx].footprint = Footprint::new(dren_fp.x, dren_fp.y + 2, 2, 2);
    let atk = PlayerAction::Attack { target_id: dren_id };
    let prev = preview_action(&s, &reg, &atk);
    let bram_prev = prev.targets.iter().find(|t| t.actor_id == bram_id);
    assert!(
        bram_prev.is_some_and(|t| t.friendly_fire),
        "Battle Axe cleave clipping Bram must preview [FRIENDLY]; targets={:?}",
        prev.targets
    );
    let _ = step_action(&mut s, &reg, atk);
    assert!(
        !s.world_flags.contains("village_assault_crime")
            && !s.world_flags.contains("village_crime_unforgivable"),
        "Accidental Battle Axe cleave onto Bram at Ashwater Bridge must NOT trigger Oakhaven town crime!"
    );
    assert!(
        s.actors[b_idx].is_player_ally && s.actors[b_idx].disposition == Disposition::Friendly,
        "Accidental cleave must NOT flip recruited ally hostile"
    );

    // 2. Ally killing a mortal breaks BloodlessRecord & shatters sun_oath_blessing into sun_oath_curse!
    let mut s_oath = GameState::new_village_with_character(
        42,
        &spec_for(&reg, "traveller", &["arming_sword"]),
        &reg,
    )
    .unwrap();
    accept_ironcrown_contract_in_village(&mut s_oath, &reg);
    let p_idx = s_oath.player_idx().unwrap();
    s_oath.actors[p_idx].apply_patron_effect("sun_oath_blessing", &reg);
    let bram_id2 = recruit_bram_in_village(&mut s_oath, &reg);
    s_oath
        .transition_to_zone(ZoneId::Dungeon, (28, 70), &reg)
        .unwrap();
    let b_idx2 = s_oath.actors.iter().position(|a| a.id == bram_id2).unwrap();
    let sentry_idx = s_oath
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry" && a.is_alive())
        .unwrap();
    s_oath.actors[sentry_idx].footprint = Footprint::new(28, 37, 2, 2);
    s_oath.actors[sentry_idx].hp = 1;
    s_oath.actors[sentry_idx].disposition = Disposition::Hostile;
    s_oath.actors[sentry_idx].alert_state = AlertState::Alerted;
    s_oath.actors[b_idx2].footprint = Footprint::new(26, 37, 2, 2);
    let p_idx = s_oath.player_idx().unwrap();
    s_oath.actors[p_idx].footprint = Footprint::new(22, 37, 2, 2);
    let mut oath_broken_seen = false;
    for _ in 0..5 {
        let evs = step_action(&mut s_oath, &reg, PlayerAction::Wait);
        if evs.iter().any(|e| matches!(e, GameEvent::OathBroken { .. })) {
            oath_broken_seen = true;
            break;
        }
    }
    assert!(
        oath_broken_seen,
        "Mortal killed by recruited ally must emit GameEvent::OathBroken"
    );
    assert!(
        s_oath.telemetry.mortal_kills >= 1,
        "Ally mortal kill must count against BloodlessRecord"
    );
    assert!(
        s_oath
            .player()
            .unwrap()
            .has_patron_effect("sun_oath_curse")
            && !s_oath
                .player()
                .unwrap()
                .has_patron_effect("sun_oath_blessing"),
        "Sun-Oath Blessing must shatter into Brand of the Broken Oath on ally mortal kill"
    );

    // 3. Stealth Friction: active ally in enemy vision cone breaks unawareness
    let mut s_stl = GameState::new_village_with_character(
        42,
        &spec_for(&reg, "thief", &["rondel_dagger"]),
        &reg,
    )
    .unwrap();
    accept_ironcrown_contract_in_village(&mut s_stl, &reg);
    let bram_id3 = recruit_bram_in_village(&mut s_stl, &reg);
    s_stl
        .transition_to_zone(ZoneId::Dungeon, (28, 70), &reg)
        .unwrap();
    let p_idx = s_stl.player_idx().unwrap();
    let b_idx3 = s_stl.actors.iter().position(|a| a.id == bram_id3).unwrap();
    let sentry_idx = s_stl
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry" && a.is_alive())
        .unwrap();
    // Hide player out of sight in shadow, put Bram directly in front of unaware sentry
    s_stl.actors[p_idx].footprint = Footprint::new(18, 37, 2, 2);
    s_stl.actors[p_idx].stealth_active = true;
    s_stl.actors[sentry_idx].footprint = Footprint::new(28, 37, 2, 2);
    s_stl.actors[sentry_idx].facing = (1, 0);
    s_stl.actors[sentry_idx].alert_state = AlertState::Unaware;
    s_stl.actors[b_idx3].footprint = Footprint::new(32, 37, 2, 2);
    let _ = step_action(&mut s_stl, &reg, PlayerAction::Wait);
    assert_eq!(
        s_stl.actors[sentry_idx].alert_state,
        AlertState::Alerted,
        "Spotting an armoured recruited ally must break enemy unawareness"
    );
}

#[test]
fn test_watchman_bram_recruitment_dismiss_return_and_permadeath() {
    let reg = load_reg();

    // 1. Safe Dismiss outside home zone restores Bram to Oakhaven snapshot cleanly
    let mut s_dis = GameState::new_village_with_character(
        42,
        &spec_for(&reg, "traveller", &["arming_sword"]),
        &reg,
    )
    .unwrap();
    accept_ironcrown_contract_in_village(&mut s_dis, &reg);
    let bram_id = recruit_bram_in_village(&mut s_dis, &reg);
    s_dis
        .transition_to_zone(ZoneId::Dungeon, (28, 70), &reg)
        .unwrap();
    // Dismiss Bram inside Ironcrown Keep
    let _ = step_action(&mut s_dis, &reg, PlayerAction::TalkTo { target_id: bram_id });
    assert_eq!(
        s_dis.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("watch_ally_active")
    );
    let _ = step_action(
        &mut s_dis,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "watch_ally_dismiss".to_string(),
        },
    );
    assert!(
        !s_dis.actors.iter().any(|a| a.id == bram_id),
        "Dismissed Bram must be removed from hostile dungeon immediately"
    );
    s_dis
        .transition_to_zone(ZoneId::Village, (0, 0), &reg)
        .unwrap();
    assert!(
        s_dis
            .actors
            .iter()
            .any(|a| a.id == bram_id && a.is_alive() && !a.is_player_ally),
        "Dismissed Bram must be safely back at his Oakhaven post"
    );

    // 2. Surviving Bram auto-returns on Ironcrown resolution with veteran nod
    let mut s_surv = GameState::new_village_with_character(
        42,
        &spec_for(&reg, "traveller", &["arming_sword"]),
        &reg,
    )
    .unwrap();
    accept_ironcrown_contract_in_village(&mut s_surv, &reg);
    let bram_id_surv = recruit_bram_in_village(&mut s_surv, &reg);
    s_surv
        .transition_to_zone(ZoneId::Dungeon, (28, 70), &reg)
        .unwrap();
    s_surv.world_flags.insert("varek_slain".to_string());
    s_surv
        .transition_to_zone(ZoneId::Village, (0, 0), &reg)
        .unwrap();
    assert!(
        s_surv.world_flags.contains("ally_watchman_returned_home"),
        "Surviving Bram must set ally_watchman_returned_home on return to Oakhaven"
    );
    let b_idx = s_surv
        .actors
        .iter()
        .position(|a| a.id == bram_id_surv && a.is_alive())
        .expect("Bram returned alive");
    assert!(!s_surv.actors[b_idx].is_player_ally);
    let p_idx = s_surv.player_idx().unwrap();
    s_surv.actors[p_idx].footprint = s_surv
        .find_free_footprint_near(s_surv.actors[b_idx].footprint, false, 1, 4)
        .unwrap();
    let _ = step_action(
        &mut s_surv,
        &reg,
        PlayerAction::TalkTo {
            target_id: bram_id_surv,
        },
    );
    assert_eq!(
        s_surv.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("watch_resolved_veteran"),
        "Surviving veteran Bram must greet player with veteran nod"
    );

    // 3. Bram Permadeath in Ironcrown Keep -> permanently removed from Oakhaven + distinct sacrifice flag
    let mut s_dead = GameState::new_village_with_character(
        42,
        &spec_for(&reg, "traveller", &["arming_sword"]),
        &reg,
    )
    .unwrap();
    accept_ironcrown_contract_in_village(&mut s_dead, &reg);
    let bram_id_dead = recruit_bram_in_village(&mut s_dead, &reg);
    s_dead
        .transition_to_zone(ZoneId::Dungeon, (28, 70), &reg)
        .unwrap();
    let b_idx = s_dead
        .actors
        .iter()
        .position(|a| a.id == bram_id_dead)
        .unwrap();
    let cap_idx = s_dead
        .actors
        .iter()
        .position(|a| a.role == "dungeon_captain" && a.is_alive())
        .unwrap();
    let p_idx = s_dead.player_idx().unwrap();
    // Place Bram at 1 HP in front of alerted Captain so Captain slays Bram in battle
    s_dead.actors[cap_idx].footprint = Footprint::new(28, 24, 2, 2);
    s_dead.actors[cap_idx].alert_state = AlertState::Alerted;
    s_dead.actors[cap_idx].disposition = Disposition::Hostile;
    s_dead.actors[cap_idx].stamina = s_dead.actors[cap_idx].max_stamina;
    s_dead.actors[b_idx].footprint = Footprint::new(28, 26, 2, 2);
    s_dead.actors[b_idx].hp = 1;
    s_dead.actors[b_idx].stamina = 0; // open to strike
    s_dead.actors[p_idx].footprint = Footprint::new(20, 26, 2, 2);
    for _ in 0..8 {
        let _ = step_action(&mut s_dead, &reg, PlayerAction::Wait);
        if !s_dead.actors[b_idx].is_alive() {
            break;
        }
    }
    assert!(
        !s_dead.actors[b_idx].is_alive(),
        "Captain should slay 1-HP Bram in battle"
    );
    assert!(
        s_dead
            .world_flags
            .contains("ally_watchman_fallen_in_battle"),
        "Bram battlefield death must set ally_watchman_fallen_in_battle"
    );
    assert!(
        !s_dead.world_flags.contains("village_watchman_killed"),
        "Bram battlefield death must NEVER set village_watchman_killed!"
    );

    // Return to Oakhaven: Bram is permanently gone, and Mayor Aldric honors his sacrifice!
    s_dead.world_flags.insert("varek_slain".to_string());
    s_dead
        .transition_to_zone(ZoneId::Village, (0, 0), &reg)
        .unwrap();
    assert!(
        !s_dead
            .actors
            .iter()
            .any(|a| a.role == "npc_watchman" && a.is_alive()),
        "Fallen Bram must remain permanently removed from Oakhaven"
    );
    let mayor_idx = s_dead
        .actors
        .iter()
        .position(|a| a.role == "npc_quest_giver" && a.is_alive())
        .unwrap();
    let mayor_id = s_dead.actors[mayor_idx].id;
    let p_idx = s_dead.player_idx().unwrap();
    s_dead.actors[p_idx].footprint = s_dead
        .find_free_footprint_near(s_dead.actors[mayor_idx].footprint, false, 1, 4)
        .unwrap();
    let _ = step_action(
        &mut s_dead,
        &reg,
        PlayerAction::TalkTo {
            target_id: mayor_id,
        },
    );
    assert_eq!(
        s_dead.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("turn_in_active_watchman_fallen"),
        "Mayor Aldric must use battlefield-sacrifice turn-in node, never murder-in-square panic node!"
    );
}

#[test]
fn test_headless_ironcrown_balance_ranged_vs_melee_vs_ally() {
    let reg = load_reg();

    // Helper: run a deterministic Garrison Hall mixed-squad skirmish
    // (Armoured Captain + Shield Skirmisher + Ironcrown Crossbowman)
    // returning (player_hp_remaining, enemies_remaining, turns_taken, ally_hp_remaining)
    let run_garrison_skirmish = |preset: &str, weapons: &[&str], with_bram: bool| -> (i32, usize, usize, Option<i32>) {
        let mut s = if with_bram {
            let mut vs = GameState::new_village_with_character(
                42,
                &spec_for(&reg, preset, weapons),
                &reg,
            )
            .unwrap();
            accept_ironcrown_contract_in_village(&mut vs, &reg);
            let _ = recruit_bram_in_village(&mut vs, &reg);
            vs.transition_to_zone(ZoneId::Dungeon, (28, 30), &reg).unwrap();
            vs
        } else {
            let mut ds = GameState::new_dungeon_with_character(
                42,
                &spec_for(&reg, preset, weapons),
                &reg,
            )
            .unwrap();
            let p_idx = ds.player_idx().unwrap();
            ds.actors[p_idx].footprint = Footprint::new(28, 30, 2, 2);
            ds
        };

        // Alert Garrison Hall mixed squad cleanly
        let mut squad_ids = Vec::new();
        for a in &mut s.actors {
            if a.faction == "ironcrown_garrison" && a.is_alive() {
                a.disposition = Disposition::Hostile;
                a.alert_state = AlertState::Alerted;
                a.challenged_player = true;
                squad_ids.push(a.id);
            } else if !a.is_player && !a.is_player_ally {
                a.disposition = Disposition::Pacified;
            }
        }
        assert!(squad_ids.len() >= 3, "Garrison Hall must have mixed squad >= 3 (Captain + Skirmisher + Crossbowman)");

        let mut turns = 0usize;
        for step in 0..45 {
            turns = step + 1;
            let Some(p) = s.player() else { break };
            if !p.is_alive() {
                break;
            }
            let alive_squad: Vec<(u64, Footprint, u32)> = s
                .actors
                .iter()
                .filter(|a| squad_ids.contains(&a.id) && a.is_alive())
                .map(|a| (a.id, a.footprint, p.footprint.edge_distance(a.footprint)))
                .collect();
            if alive_squad.is_empty() {
                break;
            }
            let reach = p.weapon_reach(&reg);
            let is_ranged = p
                .equipment
                .main_weapon_def(&reg)
                .is_some_and(|w| w.is_ranged);
            let has_ammo = !is_ranged || p.ammo_count_for_type("arrow", &reg) > 0;

            let in_tel = s.actors.iter().any(|a| {
                a.is_alive()
                    && !a.is_player
                    && a.telegraph.as_ref().is_some_and(|t| {
                        t.target_tiles.iter().any(|&(tx, ty)| p.footprint.contains(tx, ty))
                    })
            });
            let nearest = alive_squad.iter().min_by_key(|x| x.2).unwrap();
            let action = if in_tel && p.has_shield(&reg) && !p.is_prone {
                PlayerAction::Wait
            } else if nearest.2 <= reach
                && has_ammo
                && rpg_core::fov::has_line_of_sight(&s.grid, p.footprint, nearest.1)
                && p.stamina >= 15
            {
                PlayerAction::Attack {
                    target_id: nearest.0,
                }
            } else if let Some((dx, dy)) = rpg_core::ai::next_footprint_step(
                &s.grid,
                p.id,
                p.footprint,
                nearest.1,
                &s.actors,
            ) {
                PlayerAction::Move { dx, dy }
            } else {
                PlayerAction::Wait
            };
            let _ = step_action(&mut s, &reg, action);
        }

        let p_hp = s.player().map(|p| p.hp).unwrap_or(0);
        let rem = s
            .actors
            .iter()
            .filter(|a| squad_ids.contains(&a.id) && a.is_alive())
            .count();
        let ally_hp = s
            .actors
            .iter()
            .find(|a| a.is_player_ally)
            .map(|a| a.hp);
        (p_hp, rem, turns, ally_hp)
    };

    let (ranged_hp, ranged_rem, _rt, _) = run_garrison_skirmish("thief", &["hunting_bow"], false);
    let (melee_hp, melee_rem, melee_turns, _) = run_garrison_skirmish("traveller", &["arming_sword"], false);
    let (ally_p_hp, ally_rem, ally_turns, bram_hp) = run_garrison_skirmish("traveller", &["arming_sword"], true);

    // 1. Solo ranged kiting into a mixed Shield-Bearer + Crossbowman squad is no longer a zero-risk clear
    let thief_max = spec_for(&reg, "thief", &["hunting_bow"]);
    let thief_prev = rpg_core::preview_character_creation(&thief_max, &reg).unwrap();
    assert!(
        ranged_hp < thief_prev.max_hp || ranged_rem > 0,
        "Solo ranged standing & shooting must face real attrition/pressure (hp={ranged_hp}/{}, rem={ranged_rem})",
        thief_prev.max_hp
    );
    // 2. Recruiting Watchman Bram meaningfully improves Garrison Hall outcome (higher HP, fewer remaining foes, or faster clear)
    assert!(
        ally_p_hp > melee_hp || ally_rem < melee_rem || ally_turns < melee_turns,
        "Recruiting Bram should meaningfully shift Garrison attrition (solo: hp={melee_hp}, rem={melee_rem}, t={melee_turns}; with Bram: hp={ally_p_hp}, rem={ally_rem}, t={ally_turns}, bram_hp={bram_hp:?})"
    );
}

#[test]
fn test_recruited_bram_shares_aggro_and_holds_facing_for_flank() {
    let reg = load_reg();

    // Run a deterministic multi-turn Ironcrown Keep engagement with Watchman Bram (`Follow`).
    // Returns (final_hash, bram_hp_damage_taken, bram_max_hp, bram_final_hp, flanked_strike_count).
    let run_engagement = || -> (u64, i32, i32, i32, usize) {
        let mut s = GameState::new_village_with_character(
            42,
            &spec_for(&reg, "traveller", &["arming_sword"]),
            &reg,
        )
        .unwrap();
        accept_ironcrown_contract_in_village(&mut s, &reg);
        let bram_id = recruit_bram_in_village(&mut s, &reg);
        assert_eq!(s.ally_order, AllyOrder::Follow);

        // Travel to Ironcrown Keep Garrison Hall and position player + Bram facing the garrison guards
        s.transition_to_zone(ZoneId::Dungeon, (28, 30), &reg)
            .expect("travel to Ironcrown Keep with Bram");

        let mut garrison_ids = Vec::new();
        for a in &mut s.actors {
            if a.faction == "ironcrown_garrison" && a.is_alive() {
                a.disposition = Disposition::Hostile;
                a.alert_state = AlertState::Alerted;
                a.challenged_player = true;
                garrison_ids.push(a.id);
            } else if !a.is_player && !a.is_player_ally {
                a.disposition = Disposition::Pacified;
            }
        }
        assert!(
            garrison_ids.len() >= 3,
            "Ironcrown Garrison Hall must contain multiple guards"
        );

        let bram_max_hp = s
            .actors
            .iter()
            .find(|a| a.id == bram_id)
            .expect("Bram present")
            .max_hp;

        let mut bram_hp_damage_taken = 0i32;
        let mut flanked_strike_count = 0usize;

        for _step in 0..35 {
            let Some(p) = s.player().cloned() else { break };
            if !p.is_alive() {
                break;
            }
            let Some(bram) = s.actors.iter().find(|a| a.id == bram_id && a.is_alive()).cloned() else {
                break;
            };
            let alive_guards: Vec<_> = s
                .actors
                .iter()
                .filter(|a| garrison_ids.contains(&a.id) && a.is_alive())
                .cloned()
                .collect();
            if alive_guards.is_empty() {
                break;
            }

            // Pick a melee guard that Bram is currently engaging (or closest guard to Bram)
            let focus_guard = alive_guards
                .iter()
                .min_by_key(|g| (bram.footprint.edge_distance(g.footprint), g.id))
                .unwrap()
                .clone();

            let p_dist = p.footprint.edge_distance(focus_guard.footprint);
            let b_dist = bram.footprint.edge_distance(focus_guard.footprint);

            // Check whether attacking `focus_guard` right now would be a genuine Flanked / Rear Flank strike
            // while Bram is pinning the guard's frontal facing.
            let atk_act = PlayerAction::Attack {
                target_id: focus_guard.id,
            };
            let atk_prev = if p_dist <= p.weapon_reach(&reg)
                && rpg_core::fov::has_line_of_sight(&s.grid, p.footprint, focus_guard.footprint)
            {
                Some(preview_action(&s, &reg, &atk_act))
            } else {
                None
            };

            let action = if let Some(ref prev) = atk_prev {
                let is_flanked_strike = prev
                    .targets
                    .iter()
                    .any(|t| t.actor_id == focus_guard.id && t.flanked);
                if is_flanked_strike && b_dist <= 2 {
                    atk_act.clone()
                } else if b_dist <= 2 {
                    // Step or dive around the guard toward the opposite side of its facing vector
                    let target_behind = Footprint::new(
                        focus_guard.footprint.x - focus_guard.facing.0 * 2,
                        focus_guard.footprint.y - focus_guard.facing.1 * 2,
                        2,
                        2,
                    );
                    if let Some((dx, dy)) = rpg_core::ai::next_footprint_step(
                        &s.grid,
                        p.id,
                        p.footprint,
                        target_behind,
                        &s.actors,
                    ) {
                        PlayerAction::Move { dx, dy }
                    } else {
                        atk_act.clone()
                    }
                } else {
                    // Let Bram step forward into frontline contact and absorb aggro first
                    PlayerAction::Wait
                }
            } else if b_dist <= 2 {
                // Move to flank behind the guard that Bram is pinning
                let target_behind = Footprint::new(
                    focus_guard.footprint.x - focus_guard.facing.0 * 2,
                    focus_guard.footprint.y - focus_guard.facing.1 * 2,
                    2,
                    2,
                );
                if let Some((dx, dy)) = rpg_core::ai::next_footprint_step(
                    &s.grid,
                    p.id,
                    p.footprint,
                    target_behind,
                    &s.actors,
                ) {
                    PlayerAction::Move { dx, dy }
                } else if let Some((dx, dy)) = rpg_core::ai::next_footprint_step(
                    &s.grid,
                    p.id,
                    p.footprint,
                    focus_guard.footprint,
                    &s.actors,
                ) {
                    PlayerAction::Move { dx, dy }
                } else {
                    PlayerAction::Wait
                }
            } else {
                // Close in slightly so Bram charges into melee contact
                if p_dist > 5 {
                    if let Some((dx, dy)) = rpg_core::ai::next_footprint_step(
                        &s.grid,
                        p.id,
                        p.footprint,
                        focus_guard.footprint,
                        &s.actors,
                    ) {
                        PlayerAction::Move { dx, dy }
                    } else {
                        PlayerAction::Wait
                    }
                } else {
                    PlayerAction::Wait
                }
            };

            // Verify 1:1 preview_action parity whenever executing a flanked melee attack
            let preview_before = preview_action(&s, &reg, &action);
            let evs = step_action(&mut s, &reg, action.clone());

            for ev in &evs {
                if let GameEvent::AttackResolved {
                    attacker_id,
                    defender_id,
                    outcome,
                    ..
                } = ev
                {
                    if *defender_id == bram_id && garrison_ids.contains(attacker_id) {
                        bram_hp_damage_taken += outcome.total_damage;
                    }
                    if *attacker_id == p.id && *defender_id == focus_guard.id && outcome.flanked {
                        flanked_strike_count += 1;
                        let prev_tgt = preview_before
                            .targets
                            .iter()
                            .find(|t| t.actor_id == focus_guard.id)
                            .expect("preview must include attacked target");
                        assert!(
                            prev_tgt.flanked,
                            "preview_action must match step_action flanked flag 1:1"
                        );
                        let guard_hp_after = s
                            .actors
                            .iter()
                            .find(|a| a.id == focus_guard.id)
                            .map(|a| a.hp)
                            .unwrap_or(0);
                        assert_eq!(
                            prev_tgt.hp_after, guard_hp_after,
                            "preview_action hp_after must match step_action 1:1"
                        );
                        assert_eq!(
                            prev_tgt.damage,
                            (focus_guard.hp - guard_hp_after).max(0),
                            "preview_action total turn damage must match step_action 1:1"
                        );
                    }
                }
            }

            if bram_hp_damage_taken > 0 && flanked_strike_count > 0 {
                break;
            }
        }

        let bram_final_hp = s
            .actors
            .iter()
            .find(|a| a.id == bram_id)
            .map(|a| a.hp)
            .unwrap_or(0);
        (
            state_hash(&s),
            bram_hp_damage_taken,
            bram_max_hp,
            bram_final_hp,
            flanked_strike_count,
        )
    };

    let (h1, dmg1, max_hp1, final_hp1, flanks1) = run_engagement();
    let (h2, dmg2, max_hp2, final_hp2, flanks2) = run_engagement();

    assert_eq!(
        h1, h2,
        "state_hash() must remain 100% deterministic across repeated runs with identical inputs"
    );
    assert_eq!((dmg1, max_hp1, final_hp1, flanks1), (dmg2, max_hp2, final_hp2, flanks2));
    assert!(
        dmg1 > 0 && final_hp1 < max_hp1,
        "Ironcrown guards must actively target and deal real damage (> 0) to Watchman Bram on the frontline (dmg={dmg1}, hp={final_hp1}/{max_hp1})"
    );
    assert!(
        flanks1 > 0,
        "Watchman Bram must hold a guard's frontal facing long enough for the player to land a genuine Flanked / Rear Flank strike (flanks={flanks1}, bram_dmg={dmg1}, hp={final_hp1}/{max_hp1})"
    );
}
