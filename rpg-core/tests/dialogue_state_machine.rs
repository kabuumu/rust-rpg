use std::path::Path;

use rpg_core::grid::Footprint;
use rpg_core::{
    step_action, CampaignResolution, CharacterCreationSpec, ContentRegistry, GameState,
    PlayerAction, QuestStatus, SkillKind, ZoneId,
};

fn load_reg() -> ContentRegistry {
    let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../data");
    ContentRegistry::load_from_dir(&data_dir).expect("load data/*.toml")
}

fn find_free_2x2_near(state: &GameState, target: Footprint, max_dist: u32) -> Footprint {
    let p_id = state.player().map(|p| p.id);
    let mut best: Option<(u32, Footprint)> = None;
    let r = (max_dist + 4) as i32;
    for y in
        (target.y - r).max(0)..=(target.y + target.h as i32 + r).min(state.grid.height as i32 - 2)
    {
        for x in (target.x - r).max(0)
            ..=(target.x + target.w as i32 + r).min(state.grid.width as i32 - 2)
        {
            let cand = Footprint::new(x, y, 2, 2);
            let d = cand.edge_distance(target);
            if d >= 1
                && d <= max_dist
                && !cand.overlaps(target)
                && state.grid.can_place_footprint(cand)
                && state.is_footprint_free(cand, p_id)
            {
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, cand));
                }
            }
        }
    }
    best.expect("walkable 2x2 footprint near target").1
}

fn give_player_ironcrown_seal(state: &mut GameState, reg: &ContentRegistry) {
    let seal_id = state.next_item_id;
    state.next_item_id += 1;
    let mut seal = reg
        .instantiate_by_id(seal_id, &reg.dungeon.goal_item_id, None)
        .expect("ironcrown_seal item");
    seal.quest_tag = Some(reg.dungeon.goal_tag.clone());
    state.actors[0]
        .inventory
        .auto_place_item(seal, reg)
        .expect("place seal in pack");
}

fn active_node(state: &GameState) -> Option<&str> {
    state.active_dialogue.as_ref().map(|d| d.node_id.as_str())
}

fn visible_choice_ids(state: &GameState, reg: &ContentRegistry) -> Vec<String> {
    state
        .visible_choices_for_active_dialogue(reg)
        .into_iter()
        .map(|c| c.id)
        .collect()
}

/// 1. First visit to Mayor Aldric post-resolution:
/// `on_open_flag = "met_mayor"` must be applied AFTER entry-node selection so
/// `turn_in_stranger_*` triggers on first visit, and choosing "Give me a moment first"
/// then reopening transitions to `turn_in_pre_contract_*`.
#[test]
fn mayor_first_visit_post_resolution_stranger_then_pre_contract() {
    let reg = load_reg();

    // Test Combat, Stealth, ordinary Diplomacy, and Sun-Oath Sanctum Clause Diplomacy
    enum Case {
        Combat,
        Stealth,
        Diplomacy,
        SunOathDiplomacy,
    }
    let cases = [
        (
            Case::Combat,
            "turn_in_stranger_combat",
            "turn_in_pre_contract_combat",
            "turned_in",
        ),
        (
            Case::Stealth,
            "turn_in_stranger_stealth",
            "turn_in_pre_contract_stealth",
            "turned_in_stealth",
        ),
        (
            Case::Diplomacy,
            "turn_in_stranger_diplomacy",
            "turn_in_pre_contract_diplomacy",
            "turned_in",
        ),
        (
            Case::SunOathDiplomacy,
            "turn_in_stranger_diplomacy_sun_oath",
            "turn_in_pre_contract_diplomacy_sun_oath",
            "turned_in_sun_oath",
        ),
    ];

    for (case, expected_stranger, expected_known, expected_turned_in) in cases {
        let mut s = GameState::new_village_with_preset(42, Some("traveller"), &reg).unwrap();
        assert!(!s.world_flags.contains("met_mayor"));
        match case {
            Case::Combat => {
                s.world_flags.insert("varek_slain".into());
            }
            Case::Stealth => {
                give_player_ironcrown_seal(&mut s, &reg);
            }
            Case::Diplomacy => {
                s.world_flags.insert("boss_persuaded".into());
                s.world_flags.insert("ironcrown_resolved_bloodlessly".into());
            }
            Case::SunOathDiplomacy => {
                s.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
                s.world_flags.insert("boss_persuaded".into());
                s.world_flags.insert("varek_yielded_sun_oath".into());
                s.world_flags.insert("ironcrown_resolved_bloodlessly".into());
            }
        }
        let mayor = s
            .actors
            .iter()
            .find(|a| a.role == "npc_quest_giver")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, mayor.footprint, 2);

        // First visit: stranger node triggers, then met_mayor is set
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: mayor.id });
        assert_eq!(active_node(&s), Some(expected_stranger));
        assert!(s.world_flags.contains("met_mayor"));

        // Pick "Give me a moment first" -> closes dialogue
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "pre_turn_in_later".into(),
            },
        );
        assert!(s.active_dialogue.is_none());

        // Reopen -> transitions to known pre-contract node
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: mayor.id });
        assert_eq!(active_node(&s), Some(expected_known));

        // Completing standard turn-in routes to the expected outro
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "pre_turn_in_standard".into(),
            },
        );
        assert_eq!(active_node(&s), Some(expected_turned_in));
    }
}

/// 2. Blessed Stealth run:
/// Brother Corvus, the Sun-Oath Altar, and Mayor Aldric must NEVER claim Varek yielded
/// diplomatically; Aldric keeps his Stealth unease on turn-in and post-completion.
#[test]
fn blessed_stealth_run_attribution_and_aldric_unease() {
    let reg = load_reg();

    // A. Brother Corvus in Ironcrown Keep
    {
        let mut s = GameState::new_dungeon(42, Some("thief"), &reg).unwrap();
        s.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
        let seal_pos = s
            .ground_items
            .iter()
            .find(|g| g.item.quest_tag.as_deref() == Some(reg.dungeon.goal_tag.as_str()))
            .map(|g| (g.x, g.y, g.item.instance_id))
            .expect("seal in vault");
        s.actors[0].footprint = Footprint::new(seal_pos.0, seal_pos.1, 2, 2);
        step_action(
            &mut s,
            &reg,
            PlayerAction::PickupItem {
                instance_id: seal_pos.2,
            },
        );
        assert_eq!(s.ironcrown_resolution(&reg), Some(CampaignResolution::Stealth));
        assert!(s.world_flags.contains("ironcrown_resolved_bloodlessly"));
        assert!(!s.world_flags.contains("varek_yielded_sun_oath"));

        let corvus = s
            .actors
            .iter()
            .find(|a| a.role == "dungeon_hermit")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, corvus.footprint, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: corvus.id });
        assert_eq!(active_node(&s), Some("hermit_resolved_stealth_blessed"));
        let text = &reg
            .dialogues
            .get("dungeon_hermit")
            .unwrap()
            .find_node("hermit_resolved_stealth_blessed")
            .unwrap()
            .text;
        assert!(
            !text.contains("Varek yielded"),
            "Blessed stealth Corvus node must never claim Varek yielded: {text}"
        );

        // Healing after resolution must NOT leak pre-resolution intel questions on hermit_healed
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "resolved_stealth_blessed_heal".into(),
            },
        );
        assert_eq!(active_node(&s), Some("hermit_healed"));
        let healed_choices = visible_choice_ids(&s, &reg);
        assert!(!healed_choices.contains(&"healed_ask_sun_oath_countersign".into()));
        assert!(!healed_choices.contains(&"healed_ask_sun_oath_charter".into()));
        assert!(!healed_choices.contains(&"healed_ask_watchword".into()));
        assert!(!healed_choices.contains(&"healed_ask_boss_secret".into()));
    }

    // B. Sun-Oath Altar in Shrine
    {
        let mut s = GameState::new_shrine(42, Some("thief"), &reg).unwrap();
        s.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
        give_player_ironcrown_seal(&mut s, &reg);
        let altar = s
            .props
            .iter()
            .find(|pr| pr.dialogue_id.as_deref() == Some("sun_oath_altar"))
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, Footprint::new(altar.x, altar.y, 1, 1), 2);
        step_action(
            &mut s,
            &reg,
            PlayerAction::InteractProp { prop_id: altar.id },
        );
        assert_eq!(active_node(&s), Some("altar_victory_stealth"));
    }

    // C. Mayor Aldric in Oakhaven
    {
        let mut s = GameState::new_village_with_preset(42, Some("thief"), &reg).unwrap();
        s.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
        s.quests
            .insert("village_ironcrown_contract".into(), QuestStatus::Active);
        give_player_ironcrown_seal(&mut s, &reg);
        s.world_flags.insert("ironcrown_resolved_bloodlessly".into());

        let mayor = s
            .actors
            .iter()
            .find(|a| a.role == "npc_quest_giver")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, mayor.footprint, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: mayor.id });
        assert_eq!(active_node(&s), Some("turn_in_active_stealth"));

        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "turn_in_complete".into(),
            },
        );
        assert_eq!(active_node(&s), Some("turned_in_stealth"));
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);

        // Reopen post-completion -> stays in uneasy contract_completed_stealth
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: mayor.id });
        assert_eq!(active_node(&s), Some("contract_completed_stealth"));
    }
}

/// 3. Ordinary Diplomacy while Blessed & Blessed Keep navigation:
/// - Aldric does not falsely credit the Sanctum Clause when ordinary Diplomacy/ledger was used.
/// - A Blessed player without Corvus's countersign is never locked out of parleying with
///   the Watchpost Sentry, Quartermaster Hark, or Ironcrown Captain.
/// - Low-Persuasion Blessed builds with Corvus's countersign/charter reliably pass Dren, Captain, and Varek.
#[test]
fn ordinary_diplomacy_while_blessed_and_blessed_keep_parley_without_countersign() {
    let reg = load_reg();

    // A. Blessed player without Corvus's countersign (or watchword/ledger) has fallback parley
    {
        let mut s = GameState::new_dungeon(42, Some("traveller"), &reg).unwrap();
        s.actors[0].apply_patron_effect("sun_oath_blessing", &reg);

        for (role, expected_choice) in [
            ("dungeon_sentry", "sentry_persuade_blessing"),
            ("dungeon_quartermaster", "hark_persuade_blessing"),
            ("dungeon_captain", "cap_persuade_blessing"),
        ] {
            let npc = s
                .actors
                .iter()
                .find(|a| a.role == role)
                .unwrap_or_else(|| panic!("missing role {role}"))
                .clone();
            s.actors[0].footprint = find_free_2x2_near(&s, npc.footprint, 2);
            s.recompute_fov();
            step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: npc.id });
            let choices = visible_choice_ids(&s, &reg);
            assert!(
                choices.contains(&expected_choice.to_string()),
                "Blessed player without countersign must see '{expected_choice}' on {role}; got {choices:?}"
            );
            step_action(&mut s, &reg, PlayerAction::CloseDialogue);
        }

        // Ordinary ledger diplomacy while Blessed sets boss_persuaded & ironcrown_resolved_bloodlessly,
        // NOT varek_yielded_sun_oath!
        s.world_flags.insert("tribute_ledger".into());
        s.actors[0].set_skill_level(SkillKind::Persuasion, 40);
        let varek = s
            .actors
            .iter()
            .find(|a| a.role == "dungeon_warlord")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, varek.footprint, 2);
        s.recompute_fov();
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: varek.id });
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "varek_present_ledger".into(),
            },
        );
        assert_eq!(active_node(&s), Some("varek_pacified_ledger"));
        assert!(s.world_flags.contains("boss_persuaded"));
        assert!(s.world_flags.contains("ironcrown_resolved_bloodlessly"));
        assert!(!s.world_flags.contains("varek_yielded_sun_oath"));
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);

        // Reopen Varek before vs after taking the Ironcrown Seal
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: varek.id });
        assert_eq!(active_node(&s), Some("varek_again"));
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);

        give_player_ironcrown_seal(&mut s, &reg);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: varek.id });
        assert_eq!(active_node(&s), Some("varek_again_seal_taken"));
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);

        // Travel to Oakhaven -> Aldric must NOT credit Sanctum Clause
        s.overworld_active = true;
        s.overworld_location_id = "ironcrown_keep".into();
        step_action(
            &mut s,
            &reg,
            PlayerAction::TravelOverworld {
                destination_id: "oakhaven".into(),
            },
        );
        s.quests
            .insert("village_ironcrown_contract".into(), QuestStatus::Active);
        let mayor = s
            .actors
            .iter()
            .find(|a| a.role == "npc_quest_giver")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, mayor.footprint, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: mayor.id });
        assert_eq!(
            active_node(&s),
            Some("turn_in_active_diplomacy"),
            "Aldric must not falsely credit Sanctum Clause when ordinary ledger diplomacy was used"
        );
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "turn_in_complete".into(),
            },
        );
        assert_eq!(active_node(&s), Some("turned_in"));
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: mayor.id });
        assert_eq!(active_node(&s), Some("contract_completed"));
    }

    // B. Low-Persuasion (base 2) Blessed build + Corvus's countersign/charter passes Dren, Captain, and Varek
    {
        let mut spec = CharacterCreationSpec::level1_default(&reg);
        spec.skills.insert(SkillKind::Persuasion, 2);
        let mut sv = GameState::new_village_with_character(42, &spec, &reg).unwrap();
        sv.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
        let dren = sv
            .actors
            .iter()
            .find(|a| a.role == "village_bridge_tollkeeper")
            .unwrap()
            .clone();
        sv.actors[0].footprint = find_free_2x2_near(&sv, dren.footprint, 2);
        step_action(&mut sv, &reg, PlayerAction::TalkTo { target_id: dren.id });
        let dren_choices = visible_choice_ids(&sv, &reg);
        assert!(dren_choices.contains(&"toll_persuade_sun_oath".into()));
        assert!(
            !dren_choices.contains(&"toll_persuade_raw".into()),
            "Redundant raw persuasion choice must be hidden when Blessed"
        );
        step_action(
            &mut sv,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "toll_persuade_sun_oath".into(),
            },
        );
        assert_eq!(active_node(&sv), Some("toll_persuaded_sun_oath"));

        let mut sd = GameState::new_dungeon_with_character(42, &spec, &reg).unwrap();
        sd.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
        sd.world_flags.insert("corvus_sun_oath_countersign".into());
        sd.world_flags.insert("corvus_sun_oath_charter".into());
        sd.world_flags.insert("learned_boss_secret".into());

        let cap = sd
            .actors
            .iter()
            .find(|a| a.role == "dungeon_captain")
            .unwrap()
            .clone();
        sd.actors[0].footprint = find_free_2x2_near(&sd, cap.footprint, 2);
        sd.recompute_fov();
        step_action(&mut sd, &reg, PlayerAction::TalkTo { target_id: cap.id });
        step_action(
            &mut sd,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "cap_persuade_sun_oath".into(),
            },
        );
        assert_eq!(active_node(&sd), Some("cap_pacified_sun_oath"));
        step_action(&mut sd, &reg, PlayerAction::CloseDialogue);

        let varek = sd
            .actors
            .iter()
            .find(|a| a.role == "dungeon_warlord")
            .unwrap()
            .clone();
        sd.actors[0].footprint = find_free_2x2_near(&sd, varek.footprint, 2);
        sd.recompute_fov();
        step_action(&mut sd, &reg, PlayerAction::TalkTo { target_id: varek.id });
        step_action(
            &mut sd,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "varek_invoke_sun_oath_charter".into(),
            },
        );
        assert_eq!(active_node(&sd), Some("varek_pacified_sun_oath"));
        assert!(sd.world_flags.contains("varek_yielded_sun_oath"));
        assert!(sd.world_flags.contains("ironcrown_resolved_bloodlessly"));
    }
}

/// 4. Oathbreaker, Corvus-alive accuracy, Varek latent lockout fix, and Gatehouse bloodstained parity:
/// - Swearing then breaking the vow to kill Varek triggers Corvus's Oathbreaker post-combat reaction.
/// - Varek never accuses the player of killing Corvus while Corvus is alive (only when `corvus_slain`).
/// - Losing `sun_oath_blessing` after setting `corvus_sun_oath_charter` does not lock out `varek_invoke_oath`.
/// - Gatehouse Warden reacts to `bloodstained`.
#[test]
fn oathbreaker_corvus_alive_varek_lockout_and_gatehouse_bloodstained() {
    let reg = load_reg();

    // A. Swearing Sun-Oath, then slaying Varek -> Corvus enters hermit_resolved_combat_oathbreaker
    {
        let mut s = GameState::new_dungeon(42, Some("fighter"), &reg).unwrap();
        s.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
        let varek_idx = s
            .actors
            .iter()
            .position(|a| a.role == "dungeon_warlord")
            .unwrap();
        let varek_id = s.actors[varek_idx].id;
        s.actors[0].footprint = find_free_2x2_near(&s, s.actors[varek_idx].footprint, 1);
        s.actors[varek_idx].hp = 1;
        s.actors[varek_idx].equipment.armour.clear();
        for _ in 0..10 {
            if !s.actors[varek_idx].is_alive() {
                break;
            }
            step_action(&mut s, &reg, PlayerAction::Attack { target_id: varek_id });
        }
        assert!(!s.actors[varek_idx].is_alive());
        assert!(s.world_flags.contains("varek_slain"));
        assert!(s.player().unwrap().has_patron_effect("sun_oath_curse"));

        let corvus = s
            .actors
            .iter()
            .find(|a| a.role == "dungeon_hermit")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, corvus.footprint, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: corvus.id });
        assert_eq!(active_node(&s), Some("hermit_resolved_combat_oathbreaker"));
    }

    // B. Varek bloodstained without Corvus dead vs with Corvus actually slain + Gatehouse bloodstained
    {
        let mut s = GameState::new_dungeon(42, Some("fighter"), &reg).unwrap();
        s.world_flags.insert("bloodstained".into());

        let gatekeeper = s
            .actors
            .iter()
            .find(|a| a.role == "dungeon_gatekeeper")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, gatekeeper.footprint, 2);
        s.recompute_fov();
        step_action(
            &mut s,
            &reg,
            PlayerAction::TalkTo {
                target_id: gatekeeper.id,
            },
        );
        assert_eq!(active_node(&s), Some("gate_bloodstained"));
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);

        let varek = s
            .actors
            .iter()
            .find(|a| a.role == "dungeon_warlord")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, varek.footprint, 2);
        s.recompute_fov();
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: varek.id });
        assert_eq!(active_node(&s), Some("varek_bloodstained"));
        let alive_text = &reg
            .dialogues
            .get("boss_varek_parley")
            .unwrap()
            .find_node("varek_bloodstained")
            .unwrap()
            .text;
        assert!(
            !alive_text.to_ascii_lowercase().contains("hermit")
                && !alive_text.to_ascii_lowercase().contains("monk"),
            "Varek must not accuse player of killing Corvus while Corvus is alive: {alive_text}"
        );
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);

        // Now actually kill Corvus -> corvus_slain is set -> varek_bloodstained_corvus triggers!
        let corvus_idx = s
            .actors
            .iter()
            .position(|a| a.role == "dungeon_hermit")
            .unwrap();
        let corvus_id = s.actors[corvus_idx].id;
        s.actors[0].footprint = find_free_2x2_near(&s, s.actors[corvus_idx].footprint, 1);
        s.actors[corvus_idx].hp = 1;
        s.actors[corvus_idx].equipment.armour.clear();
        for _ in 0..10 {
            if !s.actors[corvus_idx].is_alive() {
                break;
            }
            step_action(&mut s, &reg, PlayerAction::Attack { target_id: corvus_id });
        }
        assert!(!s.actors[corvus_idx].is_alive());
        assert!(s.world_flags.contains("corvus_slain"));

        s.actors[0].footprint = find_free_2x2_near(&s, varek.footprint, 2);
        s.recompute_fov();
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: varek.id });
        assert_eq!(active_node(&s), Some("varek_bloodstained_corvus"));
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);
    }

    // C. Losing sun_oath_blessing after setting corvus_sun_oath_charter does not lock out varek_invoke_oath
    {
        let mut s = GameState::new_dungeon(42, Some("diplomat"), &reg).unwrap();
        s.world_flags.insert("corvus_sun_oath_charter".into());
        s.world_flags.insert("learned_boss_secret".into());
        s.actors[0].apply_patron_effect("sun_oath_curse", &reg); // no blessing, cursed instead

        let varek = s
            .actors
            .iter()
            .find(|a| a.role == "dungeon_warlord")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, varek.footprint, 2);
        s.recompute_fov();
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: varek.id });
        let choices = visible_choice_ids(&s, &reg);
        assert!(!choices.contains(&"varek_invoke_sun_oath_charter".into()));
        assert!(
            choices.contains(&"varek_invoke_oath".into()),
            "Losing sun_oath_blessing after learning charter must still expose varek_invoke_oath; got {choices:?}"
        );
    }
}

/// 5. Watchman Bram crime branch isolation, Sister Maren free heal through rumor,
/// and Mayor Aldric active-contract / transit / abbey-history continuity.
#[test]
fn watchman_crime_isolation_healer_free_rumor_heal_and_mayor_continuity() {
    let reg = load_reg();

    // A. Assault: cannot-pay must offer NO bluff choice and route to watch_assault_fight
    {
        let mut s = GameState::new_village_with_preset(42, Some("diplomat"), &reg).unwrap();
        s.world_flags.insert("village_crime_active".into());
        s.world_flags.insert("village_assault_crime".into());
        s.actors[0].gold = 10;
        let watch = s
            .actors
            .iter()
            .find(|a| a.role == "npc_watchman")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, watch.footprint, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: watch.id });
        assert_eq!(active_node(&s), Some("watch_confront_assault"));

        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "watch_assault_fine".into(),
            },
        );
        assert_eq!(active_node(&s), Some("watch_assault_cannot_pay"));
        let choices = visible_choice_ids(&s, &reg);
        assert_eq!(choices, vec!["watch_assault_cannot_pay_fight".to_string()]);
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "watch_assault_cannot_pay_fight".into(),
            },
        );
        assert_eq!(active_node(&s), Some("watch_assault_fight"));
        let fight_text = &reg
            .dialogues
            .get("village_watchman")
            .unwrap()
            .find_node("watch_assault_fight")
            .unwrap()
            .text;
        assert!(!fight_text.to_ascii_lowercase().contains("thief"));
    }

    // B. Arson: cannot-pay must use DC 32 arson bluff (not DC 28 theft) and bluffed text must not ban Greta's shop
    {
        let mut s = GameState::new_village_with_preset(42, Some("traveller"), &reg).unwrap();
        s.actors[0].set_skill_level(SkillKind::Persuasion, 30); // passes DC 28 theft, FAILS DC 32 arson!
        s.world_flags.insert("village_crime_active".into());
        s.world_flags.insert("village_arson_crime".into());
        s.actors[0].gold = 5;
        let watch = s
            .actors
            .iter()
            .find(|a| a.role == "npc_watchman")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, watch.footprint, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: watch.id });
        assert_eq!(active_node(&s), Some("watch_confront_arson"));

        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "watch_arson_fine".into(),
            },
        );
        assert_eq!(active_node(&s), Some("watch_arson_cannot_pay"));
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "watch_arson_cannot_pay_bluff".into(),
            },
        );
        assert_eq!(
            active_node(&s),
            Some("watch_bluff_failed"),
            "Persuasion 30 must FAIL arson cannot-pay DC 32 bluff instead of getting DC 28 theft bluff"
        );
    }
    {
        let mut s = GameState::new_village_with_preset(42, Some("diplomat"), &reg).unwrap();
        s.world_flags.insert("village_crime_active".into());
        s.world_flags.insert("village_arson_crime".into());
        let watch = s
            .actors
            .iter()
            .find(|a| a.role == "npc_watchman")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, watch.footprint, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: watch.id });
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "watch_arson_bluff".into(),
            },
        );
        assert_eq!(active_node(&s), Some("watch_arson_bluffed"));
        let text = &reg
            .dialogues
            .get("village_watchman")
            .unwrap()
            .find_node("watch_arson_bluffed")
            .unwrap()
            .text;
        assert!(!text.contains("Greta") && !text.contains("Mayor's inspection"));
    }

    // C. Sister Maren preserves free healing for Blessed players through healer_keep_rumor
    {
        let mut s = GameState::new_village_with_preset(42, Some("traveller"), &reg).unwrap();
        s.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
        s.actors[0].hp = 20;
        s.actors[0].gold = 0; // broke, so PaidHeal would fail!
        let healer = s
            .actors
            .iter()
            .find(|a| a.role == "npc_healer")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, healer.footprint, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: healer.id });
        assert_eq!(active_node(&s), Some("healer_sun_oath_blessed"));
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "blessed_ask_rumor".into(),
            },
        );
        assert_eq!(active_node(&s), Some("healer_keep_rumor"));
        let choices = visible_choice_ids(&s, &reg);
        assert!(choices.contains(&"healer_rumor_free_heal".into()));
        assert!(!choices.contains(&"healer_rumor_heal".into()));
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "healer_rumor_free_heal".into(),
            },
        );
        assert_eq!(active_node(&s), Some("healer_treated"));
        assert_eq!(s.player().unwrap().hp, s.player().unwrap().max_hp);
    }

    // D. Mayor Aldric: bridge_slaughtered does not shadow active contract, transit routes to settled intel,
    //    and mayor_abbey_history preserves blessing + bridge_toll_resolved context.
    {
        let mut s = GameState::new_village_with_preset(42, Some("traveller"), &reg).unwrap();
        s.world_flags.insert("bridge_bandits_slaughtered".into());
        let mayor = s
            .actors
            .iter()
            .find(|a| a.role == "npc_quest_giver")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, mayor.footprint, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: mayor.id });
        assert_eq!(active_node(&s), Some("mayor_bridge_slaughtered"));

        // Asking for transit goes to reeve_keep_intel_bridge_settled (never claiming Dren is alive!)
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "bridge_dead_transit".into(),
            },
        );
        assert_eq!(active_node(&s), Some("reeve_keep_intel_bridge_settled"));
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "intel_settled_accept_bridge_dead".into(),
            },
        );
        assert_eq!(active_node(&s), Some("accepted_bridge_dead"));
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);

        // Reopening now enters contract_active_bridge_slaughtered (NOT pre-contract mayor_bridge_slaughtered)
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: mayor.id });
        assert_eq!(active_node(&s), Some("contract_active_bridge_slaughtered"));
    }
    {
        let mut s = GameState::new_village_with_preset(42, Some("traveller"), &reg).unwrap();
        s.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
        s.world_flags.insert("bridge_toll_resolved".into());
        let mayor = s
            .actors
            .iter()
            .find(|a| a.role == "npc_quest_giver")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, mayor.footprint, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: mayor.id });
        assert_eq!(active_node(&s), Some("intro_sun_oath_blessed_bridge_settled"));
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "intro_ask_abbey".into(),
            },
        );
        assert_eq!(active_node(&s), Some("mayor_abbey_history"));
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "abbey_hist_terms_blessed_settled".into(),
            },
        );
        assert_eq!(active_node(&s), Some("intro_sun_oath_blessed_bridge_settled"));
    }
}

/// 6. Oakhaven post-resolution reactivity (Dren Combat/Diplomacy/Stealth, Maren, Greta, Bram)
/// and Sun-Oath Altar rejection of retroactive swearing after mortal kills or Ironcrown resolution.
#[test]
fn oakhaven_post_resolution_reactivity_and_altar_retroactive_rejection() {
    let reg = load_reg();

    // A. Dren reacts accurately to Combat, Diplomacy, and Stealth (never charging 15g post-resolution)
    for (route, expected_node, dismiss_choice, expected_after) in [
        (
            CampaignResolution::Combat,
            "toll_varek_dead",
            "toll_varek_dead_dismiss",
            "toll_varek_dead_fled",
        ),
        (
            CampaignResolution::Diplomacy,
            "toll_resolved_diplomacy",
            "toll_dip_dismiss",
            "toll_dip_departed",
        ),
        (
            CampaignResolution::Stealth,
            "toll_resolved_stealth",
            "toll_stealth_dismiss",
            "toll_stealth_fled",
        ),
    ] {
        let mut s = GameState::new_village_with_preset(42, Some("traveller"), &reg).unwrap();
        match route {
            CampaignResolution::Combat => {
                s.world_flags.insert("varek_slain".into());
            }
            CampaignResolution::Diplomacy => {
                s.world_flags.insert("boss_persuaded".into());
            }
            CampaignResolution::Stealth => {
                give_player_ironcrown_seal(&mut s, &reg);
            }
        }
        let dren = s
            .actors
            .iter()
            .find(|a| a.role == "village_bridge_tollkeeper")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, dren.footprint, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: dren.id });
        assert_eq!(active_node(&s), Some(expected_node));
        assert!(!visible_choice_ids(&s, &reg).contains(&"toll_pay".into()));
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: dismiss_choice.into(),
            },
        );
        assert_eq!(active_node(&s), Some(expected_after));
        assert!(!s.actors.iter().any(|a| a.faction == "ironcrown_bridge"));
    }

    // B. Maren, Greta, and Bram all react to IroncrownResolved
    {
        let mut s = GameState::new_village_with_preset(42, Some("traveller"), &reg).unwrap();
        s.world_flags.insert("boss_persuaded".into());

        let maren = s
            .actors
            .iter()
            .find(|a| a.role == "npc_healer")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, maren.footprint, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: maren.id });
        assert_eq!(active_node(&s), Some("healer_resolved"));
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);

        let greta = s
            .actors
            .iter()
            .find(|a| a.role == "npc_shopkeeper")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, greta.footprint, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: greta.id });
        assert_eq!(active_node(&s), Some("shop_resolved"));
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);

        let bram = s
            .actors
            .iter()
            .find(|a| a.role == "npc_watchman")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, bram.footprint, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: bram.id });
        assert_eq!(active_node(&s), Some("watch_resolved"));
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "watch_resolved_ask_trails".into(),
            },
        );
        assert_eq!(active_node(&s), Some("watch_trails_lore_resolved"));
        let trails_text = &reg
            .dialogues
            .get("village_watchman")
            .unwrap()
            .find_node("watch_trails_lore_resolved")
            .unwrap()
            .text;
        assert!(!trails_text.contains("Varek's gate"));
    }

    // C. Sun-Oath Altar rejects retroactive swearing after mortal kills or after IroncrownResolved
    {
        let mut s_blood = GameState::new_shrine(42, Some("fighter"), &reg).unwrap();
        s_blood.telemetry.mortal_kills = 1;
        let altar = s_blood
            .props
            .iter()
            .find(|pr| pr.dialogue_id.as_deref() == Some("sun_oath_altar"))
            .unwrap()
            .clone();
        s_blood.actors[0].footprint =
            find_free_2x2_near(&s_blood, Footprint::new(altar.x, altar.y, 1, 1), 2);
        step_action(
            &mut s_blood,
            &reg,
            PlayerAction::InteractProp { prop_id: altar.id },
        );
        assert_eq!(active_node(&s_blood), Some("altar_bloodstained_unsworn"));
        assert!(!visible_choice_ids(&s_blood, &reg).contains(&"swear_sun_oath".into()));
    }
    {
        let mut s_done = GameState::new_shrine(42, Some("diplomat"), &reg).unwrap();
        s_done.world_flags.insert("boss_persuaded".into());
        let altar = s_done
            .props
            .iter()
            .find(|pr| pr.dialogue_id.as_deref() == Some("sun_oath_altar"))
            .unwrap()
            .clone();
        s_done.actors[0].footprint =
            find_free_2x2_near(&s_done, Footprint::new(altar.x, altar.y, 1, 1), 2);
        step_action(
            &mut s_done,
            &reg,
            PlayerAction::InteractProp { prop_id: altar.id },
        );
        assert_eq!(active_node(&s_done), Some("altar_post_resolution_unsworn"));
        assert!(!visible_choice_ids(&s_done, &reg).contains(&"swear_sun_oath".into()));
    }

    // D. Brother Corvus reliquary restored on hermit_intro_learned and Blessed watchword flow stays connected
    {
        let mut s = GameState::new_dungeon(42, Some("diplomat"), &reg).unwrap();
        s.world_flags.insert("learned_boss_secret".into());
        let corvus = s
            .actors
            .iter()
            .find(|a| a.role == "dungeon_hermit")
            .unwrap()
            .clone();
        s.actors[0].footprint = find_free_2x2_near(&s, corvus.footprint, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: corvus.id });
        assert_eq!(active_node(&s), Some("hermit_intro_learned"));
        assert!(visible_choice_ids(&s, &reg).contains(&"learned_ask_reliquary".into()));
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);

        // Blessed player asking for watchword still sees Sun-Oath Blessed choices on hermit_watchword
        s.actors[0].apply_patron_effect("sun_oath_blessing", &reg);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: corvus.id });
        assert_eq!(active_node(&s), Some("hermit_blessed_intro"));
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "blessed_ask_watchword".into(),
            },
        );
        assert_eq!(active_node(&s), Some("hermit_watchword"));
        let w_choices = visible_choice_ids(&s, &reg);
        assert!(w_choices.contains(&"watchword_ask_sun_oath_countersign".into()));
        assert!(w_choices.contains(&"watchword_ask_sun_oath_charter".into()));
        assert_eq!(s.zone_id, ZoneId::Dungeon);
    }
}

/// 7. Authoring-only metadata guardrail:
/// Every `[[dialogues.nodes]]` in `data/dialogues.toml` carries `intent` and `subtext`
/// strictly above `text`, and neither field enters `DialogueDef` or serialized runtime state.
#[test]
fn dialogue_intent_and_subtext_are_authoring_only() {
    let reg = load_reg();
    let raw = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../data/dialogues.toml"),
    )
    .expect("read data/dialogues.toml");

    let node_blocks: Vec<&str> = raw.split("[[dialogues.nodes]]").skip(1).collect();
    assert!(!node_blocks.is_empty());
    for (idx, block) in node_blocks.iter().enumerate() {
        let head = block.split("[[dialogues.nodes.choices]]").next().unwrap_or(block);
        let intent_pos = head.find("\nintent = \"");
        let subtext_pos = head.find("\nsubtext = \"");
        let text_pos = head.find("\ntext = \"");
        assert!(
            intent_pos.is_some() && subtext_pos.is_some() && text_pos.is_some(),
            "Dialogue node #{idx} missing intent/subtext/text:\n{head}"
        );
        assert!(
            intent_pos.unwrap() < subtext_pos.unwrap() && subtext_pos.unwrap() < text_pos.unwrap(),
            "Dialogue node #{idx} must order intent -> subtext -> text:\n{head}"
        );
    }

    // Serialized runtime DialogueDef must never carry intent/subtext keys
    for (id, dlg) in &reg.dialogues {
        let serialized = toml::to_string(dlg).expect("serialize DialogueDef");
        assert!(
            !serialized.contains("\nintent =") && !serialized.contains("\nsubtext ="),
            "Dialogue '{id}' leaked authoring-only intent/subtext into runtime DialogueDef"
        );
    }
}
