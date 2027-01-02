use std::path::Path;

use rpg_core::actor::TelegraphedAttack;
use rpg_core::grid::Footprint;
use rpg_core::{
    preview_action, step_action, AlertState, CharacterCreationSpec, ContentRegistry, Disposition,
    EquipLoadTier, GameEvent, GameState, PlayerAction, SkillKind,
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

#[test]
fn test_move_never_bump_attacks_hostiles() {
    let reg = load_reg();
    let mut s = GameState::new_dungeon_with_character(
        42,
        &spec_for(&reg, "traveller", &["arming_sword"]),
        &reg,
    )
    .unwrap();
    let p_idx = s.player_idx().unwrap();
    let e_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry")
        .unwrap();
    let e_fp = s.actors[e_idx].footprint;
    s.actors[p_idx].footprint = Footprint::new(e_fp.x - 2, e_fp.y, 2, 2);
    let hp_before = s.actors[e_idx].hp;

    let evs = step_action(&mut s, &reg, PlayerAction::Move { dx: 1, dy: 0 });
    assert_eq!(s.telemetry.attacks_made, 0, "Move must never bump-attack");
    assert_eq!(s.actors[e_idx].hp, hp_before, "Hostile HP must be unchanged");
    assert!(
        evs.iter()
            .any(|e| matches!(e, GameEvent::Info { message, .. } if message.contains("Cmd/Ctrl+Click"))),
        "Blocked melee Move should guide player to explicit Attack; evs={evs:?}"
    );
}

#[test]
fn test_equip_load_tiers_dive_prone_and_weighted_stand_up() {
    let reg = load_reg();

    // 1. Light Load (Traveller): lands Upright, rejects knight moves (2,1)
    let mut light = GameState::new_dungeon_with_character(
        42,
        &spec_for(&reg, "traveller", &["arming_sword"]),
        &reg,
    )
    .unwrap();
    let p_idx = light.player_idx().unwrap();
    light.actors[p_idx].footprint = Footprint::new(26, 28, 2, 2);
    assert_eq!(light.actors[p_idx].equip_load_tier(&reg), EquipLoadTier::Light);

    // Reject dives beyond radius 2, while allowing any 1–2 tile direction (including knight moves like (2, 1))
    let bad_evs = step_action(&mut light, &reg, PlayerAction::Dive { dx: 3, dy: 0 });
    assert_eq!(light.actors[p_idx].footprint, Footprint::new(26, 28, 2, 2));
    assert!(bad_evs.iter().any(|e| matches!(e, GameEvent::Info { .. })));

    let _ = step_action(&mut light, &reg, PlayerAction::Dive { dx: 2, dy: 1 });
    assert_eq!(light.actors[p_idx].footprint, Footprint::new(28, 29, 2, 2));
    assert!(!light.actors[p_idx].is_prone, "Light Dive must land Upright");
    light.actors[p_idx].footprint = Footprint::new(26, 28, 2, 2);
    light.actors[p_idx].stamina = light.actors[p_idx].max_stamina;

    let stm_before = light.actors[p_idx].stamina;
    let (light_ticks, light_stm, light_prone) = light.actors[p_idx].dive_profile(&reg);
    assert!(!light_prone);
    let _ = step_action(&mut light, &reg, PlayerAction::Dive { dx: 0, dy: -2 });
    assert_eq!(light.actors[p_idx].footprint, Footprint::new(26, 26, 2, 2));
    assert!(!light.actors[p_idx].is_prone, "Light Dive must land Upright");
    assert_eq!(light.last_action_ticks, light_ticks);
    assert_eq!(light.actors[p_idx].stamina, stm_before - light_stm);

    // 2. Medium Load (mixed Mail): lands Upright, higher stamina & ticks than Light
    let mut med = GameState::new_dungeon_with_character(
        42,
        &spec_for(&reg, "traveller", &["arming_sword"]),
        &reg,
    )
    .unwrap();
    let p_idx = med.player_idx().unwrap();
    med.actors[p_idx].footprint = Footprint::new(26, 28, 2, 2);
    let hauberk = reg.instantiate_armour(9001, "mail_hauberk", None).unwrap();
    let _ = med.actors[p_idx].equipment.equip_item(hauberk, None, &reg);
    assert_eq!(med.actors[p_idx].equip_load_tier(&reg), EquipLoadTier::Medium);
    let (med_ticks, med_stm, med_prone) = med.actors[p_idx].dive_profile(&reg);
    assert!(!med_prone);
    assert!(med_stm > light_stm && med_ticks > light_ticks);

    // 3. Heavy Load (Fighter Plate): lands Prone, cannot Dive while Prone, weighted Stand-Up works even at 0 stamina
    let mut heavy = GameState::new_dungeon_with_character(
        42,
        &spec_for(&reg, "fighter", &["battle_axe"]),
        &reg,
    )
    .unwrap();
    let p_idx = heavy.player_idx().unwrap();
    heavy.actors[p_idx].footprint = Footprint::new(26, 28, 2, 2);
    assert_eq!(heavy.actors[p_idx].equip_load_tier(&reg), EquipLoadTier::Heavy);
    let (heavy_ticks, heavy_stm, heavy_prone) = heavy.actors[p_idx].dive_profile(&reg);
    assert!(heavy_prone);
    assert!(heavy_stm > med_stm && heavy_ticks > med_ticks);

    let _ = step_action(&mut heavy, &reg, PlayerAction::Dive { dx: -2, dy: 0 });
    assert_eq!(heavy.actors[p_idx].footprint, Footprint::new(24, 28, 2, 2));
    assert!(heavy.actors[p_idx].is_prone, "Heavy Plate Dive must land Prone");

    // Cannot Dive while Prone
    let _ = step_action(&mut heavy, &reg, PlayerAction::Dive { dx: 2, dy: 0 });
    assert_eq!(heavy.actors[p_idx].footprint, Footprint::new(24, 28, 2, 2));
    assert!(heavy.actors[p_idx].is_prone);

    // Standing up from Prone with 0 stamina still works (no soft-lock!) and costs weighted ticks
    heavy.actors[p_idx].stamina = 0;
    let (stand_ticks, _stand_stm) = heavy.actors[p_idx].stand_up_profile(&reg);
    assert!(stand_ticks >= 70, "Heavy plate stand-up from 0 stam should be weighty, got {stand_ticks}");
    let _ = step_action(&mut heavy, &reg, PlayerAction::Move { dx: 1, dy: 0 });
    assert!(!heavy.actors[p_idx].is_prone, "Move while Prone must execute Stand-Up");
    assert_eq!(
        heavy.actors[p_idx].footprint,
        Footprint::new(24, 28, 2, 2),
        "Stand-Up consumes the turn in place without teleporting"
    );

    // 4. Prone vulnerability: incoming attacks bypass guard and deal bonus damage
    let sword = reg.weapons.get("arming_sword").unwrap();
    let att = heavy.actors.iter().find(|a| !a.is_player && a.is_alive()).unwrap().clone();
    let mut def_up = heavy.actors[p_idx].clone();
    def_up.is_prone = false;
    def_up.facing = (0, -1);
    let mut def_prone = def_up.clone();
    def_prone.is_prone = true;
    let mut rng1 = heavy.rng.clone();
    let mut rng2 = heavy.rng.clone();
    let o_up = rpg_core::combat::resolve_attack_with_mult(
        &att,
        &mut def_up,
        sword,
        None,
        None,
        false,
        rpg_core::combat::DefenseResult::Blocked { with_shield: true },
        None,
        1.0,
        &reg,
        &mut rng1,
    );
    let o_pr = rpg_core::combat::resolve_attack_with_mult(
        &att,
        &mut def_prone,
        sword,
        None,
        None,
        false,
        rpg_core::combat::DefenseResult::Blocked { with_shield: true },
        None,
        1.0,
        &reg,
        &mut rng2,
    );
    assert!(!o_pr.blocked, "Prone must bypass normal frontal guard");
    assert!(
        o_pr.total_damage > o_up.total_damage,
        "Prone target ({}) must take more damage than upright blocking target ({})",
        o_pr.total_damage,
        o_up.total_damage
    );
}

#[test]
fn test_smart_guard_parry_recoil_off_balance_and_no_free_stamina() {
    let reg = load_reg();
    let mut s = GameState::new_dungeon_with_character(
        42,
        &spec_for(&reg, "traveller", &["arming_sword"]),
        &reg,
    )
    .unwrap();
    let p_idx = s.player_idx().unwrap();
    let e_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry")
        .unwrap();
    let e_id = s.actors[e_idx].id;

    // Place in open Garrison Hall, 100-tick telegraph (> 50t base wait!)
    s.actors[p_idx].footprint = Footprint::new(26, 28, 2, 2);
    s.actors[p_idx].facing = (0, 1); // initially facing away; smart Guard auto-faces threat
    s.actors[p_idx].stamina = 40;
    s.actors[e_idx].footprint = Footprint::new(26, 26, 2, 2);
    s.actors[e_idx].disposition = Disposition::Hostile;
    s.actors[e_idx].alert_state = AlertState::Alerted;
    let exec_tick = s.world_tick + 95;
    s.actors[e_idx].telegraph = Some(TelegraphedAttack {
        attack_name: "Notched Shortsword Slash".into(),
        target_tiles: vec![(26, 28), (27, 28), (26, 29), (27, 29)],
        stagger_power: 6,
        executes_at_tick: exec_tick,
        shape: "front".into(),
        weapon_def_id: "bandit_shortsword".into(),
        stance_id: "balanced".into(),
        push_dir: Some((0, 1)),
        push_tiles: 0,
        recovery_ticks: 50,
        is_ranged: false,
    });
    s.actors[e_idx].next_act_tick = exec_tick;

    // 1. Preview Guard (Wait): must cover the full 95t telegraph in ONE preview and predict Parry + Recoil + Off-Balance
    let prev = preview_action(&s, &reg, &PlayerAction::Wait);
    assert!(prev.player_parried, "Arming Sword Lv1 must cleanly parry Shortsword telegraph");
    assert_eq!(prev.player_hp_loss, 0);
    assert_eq!(prev.parry_recoil_target_id, Some(e_id));
    assert!(
        prev.player_stamina_cost >= 10,
        "Active Parry must have net stamina cost (no free +10 rest stamina), got cost={} delta={}",
        prev.player_stamina_cost,
        prev.player_stamina_delta
    );
    assert!(
        prev.targets
            .iter()
            .any(|t| t.actor_id == e_id && t.recoiled && t.off_balance),
        "Preview must report attacker recoiled & off-balance: {:?}",
        prev.targets
    );

    // 2. Execute exact Wait and verify 1:1 parity
    let stam_before = s.actors[p_idx].stamina;
    let _ = step_action(&mut s, &reg, PlayerAction::Wait);
    let p_after = s.player().unwrap();
    let e_after = s.actors.iter().find(|a| a.id == e_id).unwrap();
    assert_eq!(p_after.stamina, prev.player_stamina_after);
    assert!(
        p_after.stamina <= stam_before - 10,
        "Parrying must not gain free rest stamina (before={}, after={})",
        stam_before,
        p_after.stamina
    );
    assert_eq!(
        (e_after.footprint.x, e_after.footprint.y),
        (26, 25),
        "Parry must recoil enemy 1 tile north (away from player)"
    );
    assert!(
        e_after.is_off_balance_at(s.world_tick),
        "Parried enemy must be Off-Balance"
    );
    assert_eq!(
        s.world_tick,
        exec_tick + 1,
        "Smart Guard must hold through 95t telegraph and return immediate counter turn at exec_tick + 1"
    );
}

#[test]
fn test_guard_crush_throws_2_tiles_wall_slams_and_knocks_prone() {
    let reg = load_reg();
    let mut s = GameState::new_dungeon_with_character(
        42,
        &spec_for(&reg, "fighter", &["battle_axe"]),
        &reg,
    )
    .unwrap();
    let p_idx = s.player_idx().unwrap();
    let v_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_warlord")
        .unwrap();

    // Place wall 1 tile south of player so 2-tile throw slams into it after 1 tile
    for x in 25..=31 {
        s.grid.set(x, 18, rpg_core::grid::TileKind::Wall);
    }
    s.actors[p_idx].footprint = Footprint::new(28, 15, 2, 2);
    s.actors[p_idx].facing = (0, -1);
    s.actors[v_idx].footprint = Footprint::new(27, 11, 4, 4);
    s.actors[v_idx].facing = (0, 1);
    let exec_tick = s.world_tick + 160;
    let tel = TelegraphedAttack {
        attack_name: "Ironbound Greatclub Sweep".into(),
        target_tiles: vec![(28, 15), (29, 15), (28, 16), (29, 16)],
        stagger_power: 34,
        executes_at_tick: exec_tick,
        shape: "slam".into(),
        weapon_def_id: "ogre_greatclub".into(),
        stance_id: "overhead_heavy".into(),
        push_dir: Some((0, 1)),
        push_tiles: 0,
        recovery_ticks: 125,
        is_ranged: false,
    };
    assert!(tel.is_crushing(&reg), "Varek's greatclub slam must classify as Crushing");
    s.actors[v_idx].telegraph = Some(tel);
    s.actors[v_idx].next_act_tick = exec_tick;

    let prev = preview_action(&s, &reg, &PlayerAction::Wait);
    assert!(prev.player_guard_crushed, "Preview must signpost Guard Crush");
    assert!(prev.player_lands_prone, "Guard Crush preview must report landing Prone");
    assert!(prev.player_wall_slam, "Guard Crush into wall must report wall slam");
    assert!(prev.player_stamina_cost >= 22, "Guard Crush must drain full stamina cost");

    let hp_before = s.actors[p_idx].hp;
    let _ = step_action(&mut s, &reg, PlayerAction::Wait);
    let p_after = s.player().unwrap();
    assert_eq!(hp_before - p_after.hp, prev.player_hp_loss, "1:1 HP loss parity");
    assert_eq!((p_after.footprint.x, p_after.footprint.y), prev.player_dest, "1:1 throw dest parity");
    assert!(p_after.is_prone, "Guard Crush must knock player Prone");
    assert_eq!(p_after.stamina, prev.player_stamina_after, "1:1 stamina parity");
}

#[test]
fn test_locked_telegraph_facing_and_player_flanking_plus_trade_preview() {
    let reg = load_reg();
    let mut s = GameState::new_dungeon_with_character(
        42,
        &spec_for(&reg, "traveller", &["arming_sword"]),
        &reg,
    )
    .unwrap();
    let p_idx = s.player_idx().unwrap();
    let c_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_captain")
        .unwrap();
    let c_id = s.actors[c_idx].id;

    // Captain locks an arc telegraph facing South (0, 1)
    s.actors[c_idx].footprint = Footprint::new(26, 26, 2, 2);
    s.actors[c_idx].facing = (0, 1);
    s.actors[c_idx].disposition = Disposition::Hostile;
    s.actors[c_idx].alert_state = AlertState::Alerted;
    let exec_tick = s.world_tick + 120;
    s.actors[c_idx].telegraph = Some(TelegraphedAttack {
        attack_name: "Bearded Battle Axe Cleave".into(),
        target_tiles: vec![(26, 28), (27, 28), (26, 29), (27, 29)],
        stagger_power: 16,
        executes_at_tick: exec_tick,
        shape: "arc".into(),
        weapon_def_id: "battle_axe".into(),
        stance_id: "balanced".into(),
        push_dir: Some((0, 1)),
        push_tiles: 0,
        recovery_ticks: 60,
        is_ranged: false,
    });
    s.actors[c_idx].next_act_tick = exec_tick;

    // 1. Standing inside the telegraph and attacking previews a TRADE (if hit resolves during swing)
    s.actors[p_idx].footprint = Footprint::new(26, 28, 2, 2);
    let mut trade_state = s.clone();
    trade_state.actors[c_idx].telegraph.as_mut().unwrap().executes_at_tick =
        trade_state.world_tick + 40;
    trade_state.actors[c_idx].next_act_tick = trade_state.world_tick + 40;
    let trade_prev = preview_action(&trade_state, &reg, &PlayerAction::Attack { target_id: c_id });
    assert!(
        trade_prev.is_trade,
        "Attacking while standing in an overlapping enemy telegraph that lands must be labeled TRADE"
    );
    assert!(trade_prev.player_hp_loss > 0);
    let p_hp0 = trade_state.actors[p_idx].hp;
    let _ = step_action(&mut trade_state, &reg, PlayerAction::Attack { target_id: c_id });
    assert_eq!(p_hp0 - trade_state.player().unwrap().hp, trade_prev.player_hp_loss);

    // 2. Compare frontal strike vs. sidestepped/flanked strike while Captain's telegraph facing is locked South
    let frontal_prev = preview_action(&s, &reg, &PlayerAction::Attack { target_id: c_id });
    let frontal_dmg = frontal_prev
        .targets
        .iter()
        .find(|t| t.actor_id == c_id)
        .map(|t| t.damage)
        .unwrap_or(0);

    // Place player directly to the East flank of South-facing Captain (locked telegraph)
    let mut flank_state = s.clone();
    flank_state.actors[p_idx].footprint = Footprint::new(28, 26, 2, 2);
    let flank_prev = preview_action(&flank_state, &reg, &PlayerAction::Attack { target_id: c_id });
    let flank_tgt = flank_prev
        .targets
        .iter()
        .find(|t| t.actor_id == c_id)
        .expect("captain in flank preview");
    assert!(flank_tgt.flanked, "Attacking East of a South-locked enemy must detect Flanked");
    assert!(flank_tgt.opening_hit, "Flanked must trigger Opening Armour Bypass");
    assert!(
        flank_tgt.damage > frontal_dmg,
        "Flanking plate Captain ({}) must deal strictly more damage than frontal hit ({})",
        flank_tgt.damage,
        frontal_dmg
    );
    let c_hp0 = flank_state.actors[c_idx].hp;
    let _ = step_action(&mut flank_state, &reg, PlayerAction::Attack { target_id: c_id });
    let c_after = flank_state.actors.iter().find(|a| a.id == c_id).unwrap();
    assert_eq!(c_hp0 - c_after.hp, flank_tgt.damage, "Flank preview 1:1 parity");
    assert_eq!(c_after.facing, (0, 1), "Telegraph facing must remain locked South");
}

#[test]
fn test_enemy_stamina_winded_and_capped_step_back_ai() {
    let reg = load_reg();

    // 1. TacticalSoldier steps back ONCE when Winded and does NOT moonwalk backward indefinitely
    let mut s = GameState::new_dungeon_with_character(
        42,
        &spec_for(&reg, "traveller", &["arming_sword"]),
        &reg,
    )
    .unwrap();
    let p_idx = s.player_idx().unwrap();
    let e_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry")
        .unwrap();
    let e_id = s.actors[e_idx].id;
    s.actors[p_idx].footprint = Footprint::new(26, 28, 2, 2);
    s.actors[e_idx].footprint = Footprint::new(26, 26, 2, 2);
    s.actors[e_idx].disposition = Disposition::Hostile;
    s.actors[e_idx].alert_state = AlertState::Alerted;
    s.actors[e_idx].challenged_player = true;
    s.actors[e_idx].stamina = 8; // Winded!
    s.actors[e_idx].next_act_tick = s.world_tick + 10;

    let evs1 = step_action(&mut s, &reg, PlayerAction::Wait);
    let stepped_back_1 = evs1.iter().any(|e| {
        matches!(e, GameEvent::EnemyDecisionMade { actor_id, decision, .. } if *actor_id == e_id && decision == "step_back_recover")
    });
    assert!(stepped_back_1, "Low-stamina TacticalSoldier should cautiously step back 1 tile; evs={evs1:?}");
    let pos_after_step = s.actors.iter().find(|a| a.id == e_id).unwrap().footprint;

    // Follow up adjacent again while keeping sentry Winded -> must NOT step back a second time (capped!)
    s.actors[p_idx].footprint = pos_after_step.shifted(0, 2);
    let e_mut = s.actors.iter_mut().find(|a| a.id == e_id).unwrap();
    e_mut.stamina = 6;
    e_mut.next_act_tick = s.world_tick + 10;
    let evs2 = step_action(&mut s, &reg, PlayerAction::Wait);
    let stepped_back_2 = evs2.iter().any(|e| {
        matches!(e, GameEvent::EnemyDecisionMade { actor_id, decision, .. } if *actor_id == e_id && decision == "step_back_recover")
    });
    assert!(
        !stepped_back_2,
        "Winded TacticalSoldier must not moonwalk backward repeatedly before swinging again; evs={evs2:?}"
    );

    // 2. Warlord Varek spends real stamina on Greatclub sweeps and becomes visibly WINDED after consecutive dodged slams
    let mut sv = GameState::new_dungeon_with_character(
        42,
        &spec_for(&reg, "traveller", &["arming_sword"]),
        &reg,
    )
    .unwrap();
    let pi = sv.player_idx().unwrap();
    let vi = sv
        .actors
        .iter()
        .position(|a| a.role == "dungeon_warlord")
        .unwrap();
    let vid = sv.actors[vi].id;
    sv.actors[pi].footprint = Footprint::new(28, 16, 2, 2);
    sv.actors[vi].footprint = Footprint::new(27, 11, 4, 4);
    sv.actors[vi].disposition = Disposition::Hostile;
    sv.actors[vi].alert_state = AlertState::Alerted;
    sv.actors[vi].challenged_player = true;
    sv.actors[vi].next_act_tick = sv.world_tick + 5;

    let mut saw_winded = false;
    let mut slams_started = 0u32;
    let dirs8 = [
        (1, 0), (-1, 0), (0, 1), (0, -1),
        (1, 1), (1, -1), (-1, 1), (-1, -1),
    ];
    for _ in 0..45 {
        let v = sv.actors.iter().find(|a| a.id == vid).unwrap().clone();
        let p = sv.player().unwrap().clone();
        if !p.is_alive() {
            break;
        }
        let in_tel = v
            .telegraph
            .as_ref()
            .is_some_and(|t| t.target_tiles.iter().any(|&(tx, ty)| p.footprint.contains(tx, ty)));
        let action = if p.is_prone {
            PlayerAction::Move { dx: 1, dy: 0 }
        } else if in_tel {
            // Pick a 0-damage 1-step or 2-tile Dive out of Varek's slam
            let mut chosen = None;
            for &(dx, dy) in &dirs8 {
                let act = PlayerAction::Move { dx, dy };
                let pr = preview_action(&sv, &reg, &act);
                if pr.player_dest != pr.player_from && pr.player_hp_loss == 0 {
                    chosen = Some(act);
                    break;
                }
            }
            if chosen.is_none() {
                for &(dx, dy) in &dirs8 {
                    let act = PlayerAction::Dive { dx: dx * 2, dy: dy * 2 };
                    let pr = preview_action(&sv, &reg, &act);
                    if pr.player_dest != pr.player_from && pr.player_hp_loss == 0 {
                        chosen = Some(act);
                        break;
                    }
                }
            }
            chosen.unwrap_or(PlayerAction::Wait)
        } else if p.footprint.edge_distance(v.footprint) > 2 {
            // Step back into bait range without stepping into telegraph
            let mut best = None;
            for &(dx, dy) in &dirs8 {
                let nfp = p.footprint.shifted(dx, dy);
                if !sv.grid.can_place_footprint(nfp) || !sv.is_footprint_free(nfp, Some(p.id)) {
                    continue;
                }
                let nd = nfp.edge_distance(v.footprint);
                if best.is_none_or(|(_, _, bd)| nd < bd) {
                    best = Some((dx, dy, nd));
                }
            }
            best.map(|(dx, dy, _)| PlayerAction::Move { dx, dy })
                .unwrap_or(PlayerAction::Wait)
        } else {
            PlayerAction::Wait
        };
        let evs = step_action(&mut sv, &reg, action);
        for e in &evs {
            if matches!(e, GameEvent::TelegraphStarted { actor_id, .. } if *actor_id == vid) {
                slams_started += 1;
            }
            if matches!(e, GameEvent::EnemyDecisionMade { actor_id, decision, .. } if *actor_id == vid && decision == "catch_breath_winded") {
                saw_winded = true;
            }
        }
        if sv.actors.iter().find(|a| a.id == vid).unwrap().is_winded_at(sv.world_tick, &reg) {
            saw_winded = true;
        }
        if slams_started >= 2 && saw_winded {
            break;
        }
    }
    assert!(
        slams_started >= 2 && saw_winded,
        "Dodging consecutive Varek slams must exhaust him into Winded (slams={slams_started}, saw_winded={saw_winded})"
    );
}

#[test]
fn test_rest_pauses_bleed_and_saves_1hp_player() {
    let reg = load_reg();
    let mut s = GameState::new_dungeon_with_character(
        42,
        &spec_for(&reg, "traveller", &["arming_sword"]),
        &reg,
    )
    .unwrap();
    // Clear nearby patrolling hostiles so we verify a full uninterrupted 400t Rest at 1 HP
    for a in &mut s.actors {
        if !a.is_player {
            a.hp = 0;
        }
    }
    let p_idx = s.player_idx().unwrap();
    s.actors[p_idx].hp = 1;
    s.actors[p_idx].bleed_turns = 3;
    assert!(s.can_player_rest());

    let evs = step_action(&mut s, &reg, PlayerAction::Rest);
    let p = s.player().unwrap();
    assert!(p.is_alive(), "1-HP bleeding player must NOT die mid-rest; evs={evs:?}");
    assert_eq!(p.bleed_turns, 0, "Completed rest must cure bleed");
    assert!(p.hp >= (p.max_hp * 3) / 4, "Completed rest must restore HP to 75% cap");
}

#[test]
fn test_dive_and_stand_up_preview_exact_1_to_1_parity() {
    let reg = load_reg();

    // Heavy Plate Dive -> lands Prone -> Stand-Up: verify 1:1 preview parity on both actions
    let mut s = GameState::new_dungeon_with_character(
        42,
        &spec_for(&reg, "fighter", &["battle_axe"]),
        &reg,
    )
    .unwrap();
    let p_idx = s.player_idx().unwrap();
    s.actors[p_idx].footprint = Footprint::new(26, 28, 2, 2);

    let dive_act = PlayerAction::Dive { dx: 0, dy: -2 };
    let d_prev = preview_action(&s, &reg, &dive_act);
    assert_eq!(d_prev.action_kind, "dive");
    assert!(d_prev.player_lands_prone, "Heavy Plate Dive preview must report lands_prone");
    assert_eq!(d_prev.player_dest, (26, 26));
    assert!(d_prev.player_stamina_cost >= 25);

    let _ = step_action(&mut s, &reg, dive_act);
    let p_mid = s.player().unwrap();
    assert_eq!((p_mid.footprint.x, p_mid.footprint.y), d_prev.player_dest);
    assert_eq!(p_mid.stamina, d_prev.player_stamina_after);
    assert_eq!(p_mid.is_prone, d_prev.player_is_prone_after);
    assert_eq!(s.last_action_ticks, d_prev.ticks_elapsed);

    // Now preview & execute Stand-Up via Move
    let stand_act = PlayerAction::Move { dx: 1, dy: 0 };
    let su_prev = preview_action(&s, &reg, &stand_act);
    assert!(su_prev.player_stood_up, "Move while Prone preview must report player_stood_up");
    assert!(!su_prev.player_is_prone_after);
    assert_eq!(su_prev.player_dest, (26, 26));

    let _ = step_action(&mut s, &reg, stand_act);
    let p_end = s.player().unwrap();
    assert_eq!(p_end.is_prone, su_prev.player_is_prone_after);
    assert_eq!(p_end.stamina, su_prev.player_stamina_after);
    assert_eq!(s.last_action_ticks, su_prev.ticks_elapsed);
}

/// Deterministic tactical melee duel driver used to validate single-weapon Ironcrown Keep duels
/// without mid-fight weapon swapping.
fn run_tactical_duel(
    reg: &ContentRegistry,
    preset: &str,
    weapon_id: &str,
    target_role: &str,
    heavy_plate_kit: bool,
) -> (bool, i32, i32, u32) {
    let mut spec = spec_for(reg, preset, &[weapon_id]);
    if heavy_plate_kit {
        spec.kit_id = Some("heavy".to_string());
    }
    let mut s = GameState::new_dungeon_with_character(42, &spec, reg).unwrap();
    let p_idx = s.player_idx().unwrap();
    let t_idx = s
        .actors
        .iter()
        .position(|a| a.role == target_role)
        .expect("target role");
    let t_id = s.actors[t_idx].id;

    // Isolate duel in open arena (remove other hostiles so duel telemetry is pure 1v1)
    for a in &mut s.actors {
        if !a.is_player && a.id != t_id {
            a.hp = 0;
        }
    }
    // Open center of Great Hall (plenty of room for spacing, flanking, dive, and recoil)
    let is_boss = s.actors[t_idx].footprint.w >= 4;
    if is_boss {
        s.actors[t_idx].footprint = Footprint::new(26, 11, 4, 4);
        s.actors[p_idx].footprint = Footprint::new(27, 16, 2, 2);
    } else {
        s.actors[t_idx].footprint = Footprint::new(26, 25, 2, 2);
        s.actors[p_idx].footprint = Footprint::new(26, 28, 2, 2);
    }
    s.actors[t_idx].disposition = Disposition::Hostile;
    s.actors[t_idx].alert_state = AlertState::Alerted;
    s.actors[t_idx].challenged_player = true;
    s.actors[t_idx].next_act_tick = s.world_tick + 20;

    let mut turns = 0u32;
    let max_hp = s.actors[p_idx].max_hp;
    let dirs8: [(i32, i32); 8] = [
        (1, 0), (-1, 0), (0, 1), (0, -1),
        (1, 1), (1, -1), (-1, 1), (-1, -1),
    ];

    while turns < 140 {
        turns += 1;
        let p = s.player().unwrap().clone();
        let t = s.actors.iter().find(|a| a.id == t_id).unwrap().clone();
        if !p.is_alive() || !t.is_alive() {
            break;
        }

        // 1. If Prone, stand up immediately
        if p.is_prone {
            let _ = step_action(&mut s, reg, PlayerAction::Move { dx: 0, dy: -1 });
            continue;
        }

        let in_tel = t
            .telegraph
            .as_ref()
            .is_some_and(|tel| tel.target_tiles.iter().any(|&(tx, ty)| p.footprint.contains(tx, ty)));
        let tel_crushing = t.telegraph.as_ref().is_some_and(|tel| tel.is_crushing(reg));
        let dist = p.footprint.edge_distance(t.footprint);
        let reach = p.weapon_reach(reg);

        // 2. React to active overlapping enemy telegraph:
        //    - If Parry preview succeeds cleanly (0 dmg), Guard!
        //    - Else try a 1-step sidestep/flank that completely dodges (0 HP loss),
        //      preferring steps that stay close / flank the locked enemy!
        //    - Else try a 2-tile Dive that cleanly dodges (0 HP loss)!
        //    - Else if not Crushing and Block saves significant damage, Guard!
        if in_tel {
            let wait_prev = preview_action(&s, reg, &PlayerAction::Wait);
            if wait_prev.player_parried && wait_prev.player_hp_loss == 0 {
                let _ = step_action(&mut s, reg, PlayerAction::Wait);
                continue;
            }
            let mut best_step: Option<(PlayerAction, i32, bool, u32)> = None;
            for &(dx, dy) in &dirs8 {
                let act = PlayerAction::Move { dx, dy };
                let pr = preview_action(&s, reg, &act);
                if pr.player_dest == pr.player_from {
                    continue;
                }
                let next_fp = Footprint::new(pr.player_dest.0, pr.player_dest.1, p.footprint.w, p.footprint.h);
                let still_in_tel = t.telegraph.as_ref().is_some_and(|tel| {
                    tel.target_tiles.iter().any(|&(tx, ty)| next_fp.contains(tx, ty))
                });
                let nd = next_fp.edge_distance(t.footprint);
                let cand = (act, pr.player_hp_loss, still_in_tel, nd);
                if best_step
                    .as_ref()
                    .is_none_or(|b| (cand.1, cand.2, cand.3) < (b.1, b.2, b.3))
                {
                    best_step = Some(cand);
                }
            }
            if let Some((ref act, loss, still_in, _)) = best_step {
                if loss == 0 && !still_in {
                    let _ = step_action(&mut s, reg, act.clone());
                    continue;
                }
            }
            // Try emergency 2-tile Dive (essential for Heavy Plate vs Varek's wide slam!)
            let mut best_dive: Option<(PlayerAction, i32, bool)> = None;
            for &(dx, dy) in &dirs8 {
                let act = PlayerAction::Dive {
                    dx: dx * 2,
                    dy: dy * 2,
                };
                let pr = preview_action(&s, reg, &act);
                if pr.player_dest == pr.player_from {
                    continue;
                }
                if pr.player_hp_loss == 0 {
                    let cand = (act, pr.player_hp_loss, pr.player_lands_prone);
                    if best_dive.as_ref().is_none_or(|b| cand.2 < b.2) {
                        best_dive = Some(cand);
                    }
                }
            }
            if let Some((act, _, _)) = best_dive {
                let _ = step_action(&mut s, reg, act);
                continue;
            }
            if !tel_crushing && wait_prev.player_blocked && !wait_prev.player_guard_crushed {
                let _ = step_action(&mut s, reg, PlayerAction::Wait);
                continue;
            }
            // Fallback: pick lowest damage step
            if let Some((act, _, _, _)) = best_step {
                let _ = step_action(&mut s, reg, act);
                continue;
            }
        }

        // 3. Heal with tonic if low HP and safe
        if p.hp <= max_hp / 3 && !in_tel {
            if let Some(tonic) = p
                .inventory
                .iter_items()
                .find(|it| it.def_id() == "apothecary_tonic")
                .map(|it| it.instance_id)
            {
                let _ = step_action(&mut s, reg, PlayerAction::UseItem { item_id: tonic });
                continue;
            }
        }

        // 4. Recover stamina when too low to swing
        let wep_cost = p
            .equipment
            .main_weapon_def(reg)
            .map(|w| w.stamina_cost)
            .unwrap_or(8);
        if p.stamina < wep_cost + 6 {
            let _ = step_action(&mut s, reg, PlayerAction::Wait);
            continue;
        }

        // 5. Strike when in reach (only when safe / not trading into a Crushing slam!)
        if dist <= reach {
            let atk_prev = preview_action(&s, reg, &PlayerAction::Attack { target_id: t_id });
            if !atk_prev.is_trade || atk_prev.targets.iter().any(|x| x.is_kill) {
                // For spear, if adjacent (dist == 1) and target is healthy, keep optimal 2-3t spacing when possible
                let _ = step_action(&mut s, reg, PlayerAction::Attack { target_id: t_id });
                continue;
            }
        }

        // 6. Step closer (or circle to flank if enemy has an active locked telegraph)
        let mut best_approach: Option<(i32, i32, u32)> = None;
        for &(dx, dy) in &dirs8 {
            let nfp = p.footprint.shifted(dx, dy);
            if !s.grid.can_place_footprint(nfp) || !s.is_footprint_free(nfp, Some(p.id)) {
                continue;
            }
            if t.telegraph
                .as_ref()
                .is_some_and(|tel| tel.target_tiles.iter().any(|&(tx, ty)| nfp.contains(tx, ty)))
            {
                continue;
            }
            let nd = nfp.edge_distance(t.footprint);
            let want = if reach >= 3 { 2 } else { 1 };
            let score = nd.abs_diff(want);
            if best_approach.is_none_or(|b| score < b.2) {
                best_approach = Some((dx, dy, score));
            }
        }
        if let Some((dx, dy, _)) = best_approach {
            let _ = step_action(&mut s, reg, PlayerAction::Move { dx, dy });
        } else {
            let _ = step_action(&mut s, reg, PlayerAction::Wait);
        }
    }

    let p_end = s.player().unwrap();
    let t_end = s.actors.iter().find(|a| a.id == t_id).unwrap();
    (!t_end.is_alive() && p_end.is_alive(), p_end.hp, max_hp, turns)
}

#[test]
fn test_single_weapon_builds_and_heavy_plate_defeat_captain_and_varek() {
    let reg = load_reg();

    // Every single melee weapon family (Sword, Axe, War Pick, Iron Spear, Rondel Dagger)
    // defeats BOTH Ironcrown Captain and Warlord Varek without mid-fight weapon swapping!
    for weapon in [
        "arming_sword",
        "battle_axe",
        "raven_warhammer",
        "iron_spear",
        "rondel_dagger",
    ] {
        // Give mid-tier skill (Melee 45, BlockArmour 40, Dodge 35) representative of Ironcrown Keep delve
        let mut cap_spec = spec_for(&reg, "traveller", &[weapon]);
        cap_spec.skills.insert(SkillKind::Melee, 45);
        cap_spec.skills.insert(SkillKind::BlockArmour, 40);
        cap_spec.skills.insert(SkillKind::Dodge, 35);

        let (won_cap, hp_cap, max_cap, t_cap) =
            run_tactical_duel(&reg, "fighter", weapon, "dungeon_captain", false);
        assert!(
            won_cap,
            "Single-weapon '{weapon}' must defeat Ironcrown Captain without swapping (hp={hp_cap}/{max_cap}, turns={t_cap})"
        );

        let (won_var, hp_var, max_var, t_var) =
            run_tactical_duel(&reg, "fighter", weapon, "dungeon_warlord", false);
        assert!(
            won_var,
            "Single-weapon '{weapon}' must defeat Warlord Varek without swapping (hp={hp_var}/{max_var}, turns={t_var})"
        );
    }

    // Heavy Plate kit specifically defeats Warlord Varek via spacing, emergency Dive/Prone, & Winded openings
    let (won_plate, hp_plate, max_plate, t_plate) =
        run_tactical_duel(&reg, "fighter", "battle_axe", "dungeon_warlord", true);
    assert!(
        won_plate,
        "Heavy Plate Fighter must defeat Warlord Varek via spacing, Dive, and Winded windows (hp={hp_plate}/{max_plate}, turns={t_plate})"
    );

    // Level 1 Traveller (Arming Sword, Light kit) can also beat Ironcrown Captain tactically via parry-recoil & flanking!
    let (won_lv1, hp_lv1, max_lv1, t_lv1) =
        run_tactical_duel(&reg, "traveller", "arming_sword", "dungeon_captain", false);
    assert!(
        won_lv1,
        "Lv1 Traveller (Arming Sword) must defeat Ironcrown Captain via parry-recoil & openings (hp={hp_lv1}/{max_lv1}, turns={t_lv1})"
    );
}

#[test]
fn test_pass2_presentation_events_and_determinism() {
    let reg = load_reg();

    // 1. ActorDived & ActorStoodUp emit structured fields with 100% deterministic state_hash
    let run_dive_stand = || {
        let mut s = GameState::new_dungeon_with_character(
            42,
            &spec_for(&reg, "fighter", &["battle_axe"]),
            &reg,
        )
        .unwrap();
        let p_idx = s.player_idx().unwrap();
        s.actors[p_idx].footprint = Footprint::new(26, 28, 2, 2);
        let dive_evs = step_action(&mut s, &reg, PlayerAction::Dive { dx: 0, dy: -2 });
        let stand_evs = step_action(&mut s, &reg, PlayerAction::Move { dx: 1, dy: 0 });
        (dive_evs, stand_evs, rpg_core::state_hash(&s))
    };
    let (dive_evs_a, stand_evs_a, hash_a) = run_dive_stand();
    let (_, _, hash_b) = run_dive_stand();
    assert_eq!(hash_a, hash_b, "Dive + StandUp must remain bit-for-bit deterministic");
    assert!(
        dive_evs_a.iter().any(|e| matches!(
            e,
            GameEvent::ActorDived { from_x: 26, from_y: 28, x: 26, y: 26, lands_prone: true, equip_load_tier, .. }
            if equip_load_tier == "heavy"
        )),
        "Heavy Plate dive must emit ActorDived with lands_prone=true; evs={dive_evs_a:?}"
    );
    assert!(
        stand_evs_a.iter().any(|e| matches!(
            e,
            GameEvent::ActorStoodUp { duration_ticks, equip_load_tier, .. }
            if *duration_ticks >= 70 && equip_load_tier == "heavy"
        )),
        "StandUp must emit ActorStoodUp with weighted duration_ticks; evs={stand_evs_a:?}"
    );

    // 2. ActorKnockedBack emits structured GuardCrushThrow + wall_slammed on Varek throw into a wall
    let mut s = GameState::new_dungeon_with_character(
        42,
        &spec_for(&reg, "fighter", &["arming_sword"]),
        &reg,
    )
    .unwrap();
    let p_idx = s.player_idx().unwrap();
    let v_idx = s
        .actors
        .iter()
        .position(|a| a.is_alive() && a.role == "dungeon_warlord")
        .expect("Varek present");
    let v_id = s.actors[v_idx].id;
    let p_id = s.actors[p_idx].id;
    // Place Varek and player right beside a solid wall so Guard-Crush Throw triggers wall-slam!
    s.actors[v_idx].footprint = Footprint::new(24, 16, 4, 4);
    s.actors[v_idx].alert_state = rpg_core::AlertState::Alerted;
    s.actors[v_idx].next_act_tick = s.world_tick;
    s.actors[p_idx].footprint = Footprint::new(28, 17, 2, 2);
    s.actors[p_idx].facing = (-1, 0);
    // Build a solid wall directly behind the player at x = 30
    for y in 15..=20 {
        if let Some(i) = s.grid.idx(30, y) {
            s.grid.tiles[i] = rpg_core::grid::TileKind::Wall;
        }
    }
    let mut saw_gc_kb = false;
    for _ in 0..8 {
        let evs = step_action(&mut s, &reg, PlayerAction::Wait);
        if evs.iter().any(|e| {
            matches!(
                e,
                GameEvent::ActorKnockedBack {
                    actor_id,
                    cause: rpg_core::KnockbackCause::GuardCrushThrow,
                    wall_slammed: true,
                    applied_prone: true,
                    ..
                } if *actor_id == p_id
            )
        }) {
            saw_gc_kb = true;
            break;
        }
        if !s.actors.iter().any(|a| a.id == v_id && a.is_alive()) {
            break;
        }
    }
    assert!(
        saw_gc_kb,
        "Blocking Varek beside a wall must emit ActorKnockedBack(GuardCrushThrow, wall_slammed=true, applied_prone=true)"
    );
}
