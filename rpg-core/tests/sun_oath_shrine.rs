use std::path::Path;

use rpg_core::{
    state_hash, step_action, CharacterCreationSpec, ContentRegistry, GameEvent, GameState,
    PlayerAction, SkillKind, ZoneId,
};

fn load_registry() -> ContentRegistry {
    let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../data");
    ContentRegistry::load_from_dir(&data_dir).expect("load data/*.toml")
}

fn pray_and_swear_sun_oath(state: &mut GameState, reg: &ContentRegistry) {
    let altar = state
        .props
        .iter()
        .find(|pr| pr.dialogue_id.as_deref() == Some("sun_oath_altar"))
        .expect("Sacred Sun-Oath Altar prop must exist in Shrine")
        .clone();

    // Walk north from spawn toward the altar until within interaction range
    for _ in 0..15 {
        let p_fp = state.player().unwrap().footprint;
        let dx = (altar.x - p_fp.x).signum();
        let dy = (altar.y - p_fp.y).signum();
        let dist = p_fp.edge_distance(rpg_core::grid::Footprint::new(altar.x, altar.y, 1, 1));
        if dist <= 3 {
            break;
        }
        step_action(state, reg, PlayerAction::Move { dx, dy });
    }

    let evs = step_action(
        state,
        reg,
        PlayerAction::InteractProp { prop_id: altar.id },
    );
    assert!(
        evs.iter()
            .any(|e| matches!(e, GameEvent::DialogueStarted { .. })),
        "Interacting with Sacred Sun-Oath Altar should open dialogue; got {evs:?}"
    );
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("altar_initial")
    );

    let reply_evs = step_action(
        state,
        reg,
        PlayerAction::DialogueReply {
            choice_id: "swear_sun_oath".to_string(),
        },
    );
    assert!(
        reply_evs.iter().any(|e| matches!(
            e,
            GameEvent::PatronEffectApplied { effect_id, .. } if effect_id == "sun_oath_blessing"
        )),
        "Swearing the Sun-Oath should emit PatronEffectApplied"
    );
    step_action(state, reg, PlayerAction::CloseDialogue);
}

#[test]
fn shrine_altar_bestows_blessing_and_boosts_persuasion() {
    let reg = load_registry();
    let mut state = GameState::new_shrine(42, Some("traveller"), &reg).expect("new_shrine");
    let pers_before = state.player().unwrap().skill_value(SkillKind::Persuasion, &reg);

    pray_and_swear_sun_oath(&mut state, &reg);

    let p = state.player().unwrap();
    assert!(p.has_patron_effect("sun_oath_blessing"));
    let pers_after = p.skill_value(SkillKind::Persuasion, &reg);
    assert_eq!(
        pers_after,
        pers_before + 18,
        "Oath of the Unstained Sun must grant +18 effective Persuasion"
    );

    // Re-interacting while blessed should open the calm mid-journey node
    let altar_id = state
        .props
        .iter()
        .find(|pr| pr.dialogue_id.as_deref() == Some("sun_oath_altar"))
        .unwrap()
        .id;
    step_action(&mut state, &reg, PlayerAction::InteractProp { prop_id: altar_id });
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("altar_blessed")
    );
}

#[test]
fn killing_mortal_shatters_blessing_into_curse_but_vermin_is_exempt() {
    let reg = load_registry();
    let mut state = GameState::new_dungeon(42, None, &reg).expect("new_dungeon");

    // Grant the Sun-Oath Blessing to the player
    let base_pers = state.player().unwrap().skill_value(SkillKind::Persuasion, &reg);
    state.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
    assert_eq!(
        state.player().unwrap().skill_value(SkillKind::Persuasion, &reg),
        base_pers + 18
    );

    // 1. Slaying a cellar rat (vermin) must NOT break the Sun-Oath
    let rat_idx = state
        .actors
        .iter()
        .position(|a| !a.is_player && a.is_alive() && a.role == "vermin")
        .expect("watchtower should contain a vermin rat");
    let rat_id = state.actors[rat_idx].id;
    let p_fp = state.actors[0].footprint;
    state.actors[rat_idx].footprint.x = p_fp.x + p_fp.w as i32;
    state.actors[rat_idx].footprint.y = p_fp.y;
    state.actors[rat_idx].hp = 1;

    let mut rat_dead = false;
    for _ in 0..8 {
        step_action(&mut state, &reg, PlayerAction::Attack { target_id: rat_id });
        if !state.actors[rat_idx].is_alive() {
            rat_dead = true;
            break;
        }
    }
    assert!(rat_dead, "rat should be slain");
    assert!(
        state.player().unwrap().has_patron_effect("sun_oath_blessing"),
        "Slaying mindless vermin (rat) must NOT shatter the Sun-Oath Blessing"
    );
    assert_eq!(state.telemetry.mortal_kills, 0);

    // 2. Slaying a living mortal (bandit) MUST immediately shatter Blessing -> Oathbreaker Curse
    let bandit_idx = state
        .actors
        .iter()
        .position(|a| !a.is_player && a.is_alive() && a.role != "vermin" && a.model_id == "human")
        .expect("watchtower should contain a human bandit");
    let bandit_id = state.actors[bandit_idx].id;
    let p_fp = state.actors[0].footprint;
    state.actors[bandit_idx].footprint.x = p_fp.x + p_fp.w as i32;
    state.actors[bandit_idx].footprint.y = p_fp.y;
    state.actors[bandit_idx].hp = 1;
    state.actors[bandit_idx].equipment.armour.clear();

    let mut broke_oath = false;
    for _ in 0..12 {
        let evs = step_action(
            &mut state,
            &reg,
            PlayerAction::Attack {
                target_id: bandit_id,
            },
        );
        if evs.iter().any(|e| {
            matches!(
                e,
                GameEvent::OathBroken {
                    broken_effect_id,
                    curse_effect_id,
                    ..
                } if broken_effect_id == "sun_oath_blessing" && curse_effect_id == "sun_oath_curse"
            )
        }) {
            broke_oath = true;
            break;
        }
    }
    assert!(broke_oath, "Slaying a bandit must emit GameEvent::OathBroken");
    let p = state.player().unwrap();
    assert!(!p.has_patron_effect("sun_oath_blessing"));
    assert!(p.has_patron_effect("sun_oath_curse"));
    assert_eq!(
        p.skill_value(SkillKind::Persuasion, &reg),
        base_pers.saturating_sub(10),
        "Brand of the Broken Oath must strip the +18 bonus and apply -10 Persuasion"
    );
    assert_eq!(state.telemetry.mortal_kills, 1);
}

#[test]
fn killing_mortal_with_fire_magic_shatters_blessing() {
    let reg = load_registry();
    let spec = CharacterCreationSpec::from_preset("arcane_pyromancer", &reg).expect("pyro preset");
    let mut state = GameState::new_dungeon_with_character(42, &spec, &reg).expect("new_dungeon");
    state.actors[0].apply_patron_effect("sun_oath_blessing", &reg);

    // Position a hostile guard 3 tiles away on clear floor with 1 HP and cast Fire spell
    let guard_idx = state
        .actors
        .iter()
        .position(|a| !a.is_player && a.is_alive() && a.model_id == "human" && a.role != "dungeon_hermit")
        .expect("dungeon guard");
    let p_fp = state.actors[0].footprint;
    for dy in -5..=3 {
        for dx in -3..=3 {
            state.grid.set(p_fp.x + dx, p_fp.y + dy, rpg_core::grid::TileKind::Floor);
        }
    }
    state.actors[guard_idx].footprint.x = p_fp.x;
    state.actors[guard_idx].footprint.y = p_fp.y - 2;
    state.actors[guard_idx].hp = 1;
    state.actors[guard_idx].next_act_tick = 10_000;
    state.recompute_fov();
    let tx = state.actors[guard_idx].footprint.x;
    let ty = state.actors[guard_idx].footprint.y;

    let spell_id = "fire_rift".to_string();
    step_action(
        &mut state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id,
            target_x: tx,
            target_y: ty,
            force_dx: 0,
            force_dy: 0,
        },
    );
    let evs = step_action(&mut state, &reg, PlayerAction::ReleaseSpell);
    assert!(
        !state.actors[guard_idx].is_alive(),
        "Guard should die to spell release; events={evs:?}"
    );
    assert!(
        evs.iter().any(|e| matches!(e, GameEvent::OathBroken { .. })),
        "Lethal magic kill must shatter the Sun-Oath Blessing"
    );
    assert!(state.player().unwrap().has_patron_effect("sun_oath_curse"));
}

#[test]
fn brother_corvus_bonus_dialogue_gated_by_blessing_and_blocked_by_curse() {
    let reg = load_registry();
    let mut state = GameState::new_dungeon(42, Some("traveller"), &reg).expect("new_dungeon");

    let corvus = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_hermit")
        .expect("Brother Corvus must exist in Ironcrown Keep")
        .clone();
    // Place player adjacent to Brother Corvus
    state.actors[0].footprint.x = corvus.footprint.x;
    state.actors[0].footprint.y = corvus.footprint.y + 2;
    state.recompute_fov();

    // 1. Unblessed: no Sun-Oath bonus choices
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: corvus.id });
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("hermit_intro")
    );
    let unblessed_choices: Vec<String> = state
        .visible_choices_for_active_dialogue(&reg)
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert!(!unblessed_choices.contains(&"ask_sun_oath_countersign".to_string()));
    assert!(!unblessed_choices.contains(&"ask_sun_oath_charter".to_string()));
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // 2. Blessed: Corvus recognizes the mark and unlocks both Sun-Oath intel options
    state.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: corvus.id });
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("hermit_blessed_intro")
    );
    let blessed_choices: Vec<String> = state
        .visible_choices_for_active_dialogue(&reg)
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert!(blessed_choices.contains(&"ask_sun_oath_countersign".to_string()));
    assert!(blessed_choices.contains(&"ask_sun_oath_charter".to_string()));

    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "ask_sun_oath_countersign".to_string(),
        },
    );
    assert!(state.world_flags.contains("corvus_sun_oath_countersign"));
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "countersign_ask_charter".to_string(),
        },
    );
    assert!(state.world_flags.contains("corvus_sun_oath_charter"));
    assert!(state.world_flags.contains("learned_boss_secret"));
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // 3. Cursed (Oathbreaker): Corvus reacts with grief and blocks the sacred Sun-Oath options
    state.actors[0].apply_patron_effect("sun_oath_curse", &reg);
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: corvus.id });
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("hermit_oathbreaker")
    );
    let cursed_choices: Vec<String> = state
        .visible_choices_for_active_dialogue(&reg)
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert!(!cursed_choices.contains(&"ask_sun_oath_countersign".to_string()));
    assert!(!cursed_choices.contains(&"ask_sun_oath_charter".to_string()));
}

#[test]
fn overworld_travel_and_persistence_across_all_three_locations() {
    let reg = load_registry();

    let run_journey = || -> (u64, GameState) {
        let mut state = GameState::new_village(42, &reg).expect("new_village");
        assert_eq!(state.zone_id, ZoneId::Village);

        // Oakhaven -> Sun-Oath Shrine
        state.overworld_active = true;
        assert!(state.overworld_active);
        let evs1 = step_action(
            &mut state,
            &reg,
            PlayerAction::TravelOverworld {
                destination_id: "sun_oath_shrine".to_string(),
            },
        );
        assert_eq!(state.zone_id, ZoneId::Shrine);
        assert!(evs1.iter().any(|e| matches!(
            e,
            GameEvent::OverworldTraveled { to_id, .. } if to_id == "sun_oath_shrine"
        )));

        // Pray at the Sacred Altar
        pray_and_swear_sun_oath(&mut state, &reg);
        assert!(state.player().unwrap().has_patron_effect("sun_oath_blessing"));

        // Sun-Oath Shrine -> Ironcrown Keep
        state.overworld_active = true;
        step_action(
            &mut state,
            &reg,
            PlayerAction::TravelOverworld {
                destination_id: "ironcrown_keep".to_string(),
            },
        );
        assert_eq!(state.zone_id, ZoneId::Dungeon);
        assert!(
            state.player().unwrap().has_patron_effect("sun_oath_blessing"),
            "Blessing must persist across overworld travel to Ironcrown Keep"
        );

        // Simulate bloodless resolution of Ironcrown Keep and return to Shrine -> Victory node
        state.world_flags.insert("boss_persuaded".to_string());
        state.overworld_active = true;
        step_action(
            &mut state,
            &reg,
            PlayerAction::TravelOverworld {
                destination_id: "sun_oath_shrine".to_string(),
            },
        );
        assert_eq!(state.zone_id, ZoneId::Shrine);
        let altar_id = state
            .props
            .iter()
            .find(|pr| pr.dialogue_id.as_deref() == Some("sun_oath_altar"))
            .unwrap()
            .id;
        // Walk near altar and commune
        for _ in 0..15 {
            let p_fp = state.player().unwrap().footprint;
            let altar = state.props.iter().find(|pr| pr.id == altar_id).unwrap();
            if p_fp.edge_distance(rpg_core::grid::Footprint::new(altar.x, altar.y, 1, 1)) <= 3 {
                break;
            }
            let dx = (altar.x - p_fp.x).signum();
            let dy = (altar.y - p_fp.y).signum();
            step_action(&mut state, &reg, PlayerAction::Move { dx, dy });
        }
        step_action(
            &mut state,
            &reg,
            PlayerAction::InteractProp { prop_id: altar_id },
        );
        assert_eq!(
            state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
            Some("altar_victory_kept")
        );
        step_action(&mut state, &reg, PlayerAction::CloseDialogue);

        // Return to Oakhaven
        state.overworld_active = true;
        step_action(
            &mut state,
            &reg,
            PlayerAction::TravelOverworld {
                destination_id: "oakhaven".to_string(),
            },
        );
        assert_eq!(state.zone_id, ZoneId::Village);
        assert!(state.overworld_visited.contains("oakhaven"));
        assert!(state.overworld_visited.contains("sun_oath_shrine"));
        assert!(state.overworld_visited.contains("ironcrown_keep"));
        assert!(state.player().unwrap().has_patron_effect("sun_oath_blessing"));

        (state_hash(&state), state)
    };

    let (h1, _) = run_journey();
    let (h2, _) = run_journey();
    assert_eq!(h1, h2, "Deterministic 3-location overworld journey must produce identical state_hash()");
}

#[test]
fn oakhaven_npcs_signpost_sun_oath_abbey_and_react_to_blessing() {
    let reg = load_registry();
    let mut state = GameState::new_village(42, &reg).expect("new_village");

    // 1. Sister Maren: unblessed intro exposes abbey lore; blessed unlocks free healing; cursed reacts
    let healer = state
        .actors
        .iter()
        .find(|a| a.role == "npc_healer")
        .expect("Sister Maren must exist")
        .clone();
    state.actors[0].footprint.x = healer.footprint.x;
    state.actors[0].footprint.y = healer.footprint.y + 2;
    state.recompute_fov();

    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: healer.id });
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("healer_intro")
    );
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "healer_ask_abbey".to_string(),
        },
    );
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("healer_abbey_lore")
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // Blessed: free heal without spending gold
    state.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
    state.actors[0].hp = 20;
    let gold_before = state.actors[0].gold;
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: healer.id });
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("healer_sun_oath_blessed")
    );
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "blessed_free_heal".to_string(),
        },
    );
    assert_eq!(state.actors[0].hp, state.actors[0].max_hp);
    assert_eq!(state.actors[0].gold, gold_before, "Sun-Oath blessed heal must be free");
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // 2. Toll-Sergeant Dren: Sun-Oath parley option waives toll
    let dren = state
        .actors
        .iter()
        .find(|a| a.role == "village_bridge_tollkeeper")
        .expect("Toll-Sergeant Dren must exist")
        .clone();
    state.actors[0].footprint.x = dren.footprint.x;
    state.actors[0].footprint.y = dren.footprint.y + 2;
    state.recompute_fov();
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: dren.id });
    let dren_choices: Vec<String> = state
        .visible_choices_for_active_dialogue(&reg)
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert!(dren_choices.contains(&"toll_persuade_sun_oath".to_string()));
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "toll_persuade_sun_oath".to_string(),
        },
    );
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("toll_persuaded_sun_oath")
    );
    assert!(state.world_flags.contains("bridge_toll_resolved"));
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // 3. Mayor Aldric: Sun-Oath Sanctum Clause diplomacy turn-in node
    let mayor = state
        .actors
        .iter()
        .find(|a| a.role == "npc_quest_giver")
        .expect("Mayor Aldric must exist")
        .clone();
    state.actors[0].footprint.x = mayor.footprint.x;
    state.actors[0].footprint.y = mayor.footprint.y + 2;
    state.recompute_fov();
    state.quests.insert(
        "village_ironcrown_contract".to_string(),
        rpg_core::QuestStatus::Active,
    );
    state.world_flags.insert("boss_persuaded".to_string());
    state.world_flags.insert("varek_yielded_sun_oath".to_string());
    state.world_flags.insert("ironcrown_resolved_bloodlessly".to_string());
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: mayor.id });
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("turn_in_active_diplomacy_sun_oath")
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // 4. Sister Maren cursed reaction (both post-resolution and pre-resolution)
    state.actors[0].apply_patron_effect("sun_oath_curse", &reg);
    state.actors[0].footprint.x = healer.footprint.x;
    state.actors[0].footprint.y = healer.footprint.y + 2;
    state.recompute_fov();
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: healer.id });
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("healer_resolved_cursed")
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    state.world_flags.remove("boss_persuaded");
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: healer.id });
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("healer_sun_oath_cursed")
    );
}

#[test]
fn ironcrown_sun_oath_reliquary_countersign_varek_and_corvus_epilogue() {
    let reg = load_registry();
    let spec = CharacterCreationSpec::from_preset("diplomat", &reg).expect("diplomat preset");
    let mut state = GameState::new_dungeon_with_character(42, &spec, &reg).expect("new_dungeon");
    state.actors[0].apply_patron_effect("sun_oath_blessing", &reg);

    // 1. Brother Corvus recognizes the Diplomat's Sun-Oath Reliquary via HasItem
    let corvus = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_hermit")
        .expect("Brother Corvus")
        .clone();
    state.actors[0].footprint.x = corvus.footprint.x;
    state.actors[0].footprint.y = corvus.footprint.y + 2;
    state.recompute_fov();

    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: corvus.id });
    let choices: Vec<String> = state
        .visible_choices_for_active_dialogue(&reg)
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert!(
        choices.contains(&"blessed_ask_reliquary".to_string()),
        "Corvus should recognize equipped Sun-Oath Reliquary; choices={choices:?}"
    );
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "blessed_ask_reliquary".to_string(),
        },
    );
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("hermit_reliquary_note")
    );
    assert!(state.world_flags.contains("corvus_seen_reliquary"));
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // Gather Sun-Oath countersign & charter
    state.world_flags.insert("corvus_sun_oath_countersign".to_string());
    state.world_flags.insert("corvus_sun_oath_charter".to_string());

    // 2. Gatehouse Warden accepts [Sun-Oath] 'Dawn-Bell Unbroken'
    let gatekeeper = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_gatekeeper")
        .expect("Gatehouse Warden")
        .clone();
    state.actors[0].footprint.x = gatekeeper.footprint.x;
    state.actors[0].footprint.y = gatekeeper.footprint.y + 2;
    state.recompute_fov();
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: gatekeeper.id });
    let gate_choices: Vec<String> = state
        .visible_choices_for_active_dialogue(&reg)
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert!(gate_choices.contains(&"gate_persuade_sun_oath".to_string()));
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "gate_persuade_sun_oath".to_string(),
        },
    );
    assert!(state.world_flags.contains("outer_gate_unbarred"));
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // 3. Warlord Varek Sanctum Clause lands on distinct varek_pacified_sun_oath node
    let varek = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_warlord")
        .expect("Warlord Varek")
        .clone();
    state.actors[0].footprint.x = varek.footprint.x;
    state.actors[0].footprint.y = varek.footprint.y + 4;
    state.recompute_fov();
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: varek.id });
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "varek_invoke_sun_oath_charter".to_string(),
        },
    );
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("varek_pacified_sun_oath")
    );
    assert!(state.world_flags.contains("boss_persuaded"));
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // 4. Brother Corvus reacts with bloodless Sun-Oath epilogue
    state.actors[0].footprint.x = corvus.footprint.x;
    state.actors[0].footprint.y = corvus.footprint.y + 2;
    state.recompute_fov();
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: corvus.id });
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("hermit_resolved_sun_oath")
    );
}
