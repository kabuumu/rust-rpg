use std::path::Path;

use rpg_core::actor::{AlertState, Disposition};
use rpg_core::dungeon::GroundItem;
use rpg_core::equipment::PaperdollSlot;
use rpg_core::game::{emit_noise, step_action, GameEvent, GameState, PlayerAction};
use rpg_core::grid::Footprint;
use rpg_core::items::{ContentRegistry, ItemInstance, ItemKind};
use rpg_core::preview::preview_action;


fn spec_for_preset(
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

fn load_reg() -> ContentRegistry {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let data_dir = manifest_dir.parent().unwrap().join("data");
    ContentRegistry::load_from_dir(&data_dir).expect("data/*.toml should load cleanly")
}

fn make_item(id: u64, kind: ItemKind, material_id: &str) -> ItemInstance {
    ItemInstance {
        instance_id: id,
        kind,
        material_id: material_id.to_string(),
        durability: 100,
        max_durability: 100,
        quantity: 1,
        magic_hook: None,
        custom_name: None,
        quest_tag: None,
        owner_id: None,
    }
}

fn count_all_items(state: &GameState) -> usize {
    let mut n = state.ground_items.len();
    for a in &state.actors {
        n += a.inventory.iter_items().count();
        if a.equipment.main_hand.is_some() {
            n += 1;
        }
        if a.equipment.off_hand.is_some() {
            n += 1;
        }
        n += a.equipment.armour.len();
        n += a.equipment.accessories.len();
    }
    n
}

fn count_weapon_id(state: &GameState, weapon_id: &str) -> usize {
    let p = state.player().expect("player");
    let mut count = 0usize;
    if p.equipment
        .main_hand
        .as_ref()
        .is_some_and(|i| i.def_id() == weapon_id)
    {
        count += 1;
    }
    if p.equipment
        .off_hand
        .as_ref()
        .is_some_and(|i| i.def_id() == weapon_id)
    {
        count += 1;
    }
    count += p
        .inventory
        .iter_items()
        .filter(|i| i.def_id() == weapon_id)
        .count();
    count
}

#[test]
fn test_starting_weapons_deduplicated_against_stat_tier_grants() {
    let reg = load_reg();

    // STR 8 grants raven_warhammer via stat tier; choosing it in starting_weapons must NOT duplicate it.
    let s_str = GameState::new_dungeon_with_character(42, &spec_for_preset(&reg, "fighter", &["raven_warhammer".to_string(), "battle_axe".to_string()]), &reg)
    .expect("str dungeon");
    assert_eq!(
        count_weapon_id(&s_str, "raven_warhammer"),
        1,
        "STR 8 + raven_warhammer must not produce duplicate War Picks"
    );
    assert_eq!(count_weapon_id(&s_str, "battle_axe"), 1);

    // STL 7 grants hunting_bow via stat tier; choosing it in starting_weapons must NOT duplicate it.
    let s_stl = GameState::new_dungeon_with_character(42, &spec_for_preset(&reg, "thief", &["rondel_dagger".to_string(), "hunting_bow".to_string()]), &reg)
    .expect("stl dungeon");
    assert_eq!(
        count_weapon_id(&s_stl, "hunting_bow"),
        1,
        "STL 7 + hunting_bow must not produce duplicate Hunting Bows"
    );
    assert_eq!(count_weapon_id(&s_stl, "rondel_dagger"), 1);
}

#[test]
fn test_packed_inventory_2h_and_1h_shield_swap_and_priority_quest_pickup() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon_with_character(42, &spec_for_preset(&reg, "fighter", &["arming_sword".to_string(), "raven_warhammer".to_string()]), &reg)
    .expect("dungeon");

    // Equip arming_sword (1H) + heater_shield (off-hand), and keep raven_warhammer (2H) in backpack.
    let warhammer_id = state
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .find(|i| i.def_id() == "raven_warhammer")
        .or_else(|| {
            state
                .player()
                .unwrap()
                .equipment
                .main_hand
                .as_ref()
                .filter(|i| i.def_id() == "raven_warhammer")
        })
        .expect("warhammer")
        .instance_id;
    let sword_id = state
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .find(|i| i.def_id() == "arming_sword")
        .or_else(|| {
            state
                .player()
                .unwrap()
                .equipment
                .main_hand
                .as_ref()
                .filter(|i| i.def_id() == "arming_sword")
        })
        .expect("sword")
        .instance_id;
    if state
        .player()
        .unwrap()
        .equipment
        .main_hand
        .as_ref()
        .map(|i| i.instance_id)
        != Some(sword_id)
    {
        step_action(
            &mut state,
            &reg,
            PlayerAction::EquipItemToSlot {
                item_id: sword_id,
                target_slot: None,
            },
        );
    }
    // Ensure a heater_shield is equipped in off_hand
    if state.player().unwrap().equipment.off_hand.is_none() {
        let shield_id = state.next_item_id;
        state.next_item_id += 1;
        let shield = make_item(
            shield_id,
            ItemKind::Weapon("heater_shield".to_string()),
            "steel",
        );
        state
            .actors[0]
            .equipment
            .equip_item(shield, None, &reg)
            .expect("equip shield");
    }
    assert!(state.player().unwrap().equipment.main_hand.is_some());
    assert!(state.player().unwrap().equipment.off_hand.is_some());

    // Pack EVERY remaining backpack cell completely full with 1x1 junk rings!
    while state.actors[0]
        .inventory
        .find_first_fit(1, 1)
        .is_some()
    {
        let jid = state.next_item_id;
        state.next_item_id += 1;
        let junk = make_item(jid, ItemKind::Accessory("iron_signet_ring".into()), "iron");
        state.actors[0]
            .inventory
            .auto_place_item(junk, &reg)
            .expect("fill junk");
    }
    assert!(
        state.actors[0].inventory.find_first_fit(1, 1).is_none(),
        "backpack must be 100% packed before swap"
    );

    let total_before = count_all_items(&state);

    // Swap 1H+Shield -> 2H War Pick while completely packed!
    // (War Pick is 2x3 = 6 cells; arming_sword is 1x3 = 3 cells + heater_shield 2x2 = 4 cells ->
    // wait: 3 + 4 = 7 > 6 cells, so test 2H -> 1H+Shield and also 1x1-free packed 1H+Shield -> 2H).
    // First clear 1 single 1x1 junk cell so total cells match (6 + 1 = 7 cells for sword 3 + shield 4).
    let one_junk_id = state.actors[0]
        .inventory
        .iter_items()
        .find(|i| i.def_id() == "iron_signet_ring")
        .unwrap()
        .instance_id;
    state.actors[0].inventory.remove_item(one_junk_id);
    let total_after_trim = count_all_items(&state);

    let evs1 = step_action(
        &mut state,
        &reg,
        PlayerAction::EquipItemToSlot {
            item_id: warhammer_id,
            target_slot: None,
        },
    );
    assert!(
        evs1.iter()
            .any(|e| matches!(e, GameEvent::ItemEquipped { instance_id, .. } if *instance_id == warhammer_id)),
        "EquipItem 1H+Shield -> 2H must succeed after freeing incoming 2H cells; got {evs1:?}"
    );
    assert_eq!(count_all_items(&state), total_after_trim);

    // Now swap back 2H -> 1H sword via EquipItemToSlot while packed!
    let evs2 = step_action(
        &mut state,
        &reg,
        PlayerAction::EquipItemToSlot {
            item_id: sword_id,
            target_slot: Some(PaperdollSlot::MainHand),
        },
    );
    assert!(
        evs2.iter()
            .any(|e| matches!(e, GameEvent::ItemEquipped { instance_id, .. } if *instance_id == sword_id)),
        "EquipItemToSlot 2H -> 1H must succeed after freeing incoming cells; got {evs2:?}"
    );
    assert_eq!(count_all_items(&state), total_after_trim);

    // Now pack backpack 100% full again and drop a Quest Key + Ironcrown Seal at player's feet.
    while state.actors[0]
        .inventory
        .find_first_fit(1, 1)
        .is_some()
    {
        let jid = state.next_item_id;
        state.next_item_id += 1;
        let junk = make_item(jid, ItemKind::Accessory("iron_signet_ring".into()), "iron");
        state.actors[0]
            .inventory
            .auto_place_item(junk, &reg)
            .expect("refill junk");
    }
    let p_fp = state.player().unwrap().footprint;
    let key_id = state.next_item_id;
    state.next_item_id += 1;
    let mut key_item = make_item(
        key_id,
        ItemKind::Accessory("iron_signet_ring".into()),
        "brass",
    );
    key_item.custom_name = Some("Garrison Gate Key".into());
    key_item.quest_tag = Some("garrison_key".into());
    state.ground_items.push(GroundItem {
        x: p_fp.x,
        y: p_fp.y,
        item: key_item,
    });

    let seal_id = state.next_item_id;
    state.next_item_id += 1;
    let seal_item = make_item(
        seal_id,
        ItemKind::Accessory(reg.dungeon.goal_item_id.clone()),
        "gold",
    );
    state.ground_items.push(GroundItem {
        x: p_fp.x,
        y: p_fp.y,
        item: seal_item,
    });

    let total_with_quest = count_all_items(&state);
    assert!(total_with_quest >= total_before);

    // Picking up quest key must succeed by evicting junk to ground (strict item conservation!)
    let evs_key = step_action(
        &mut state,
        &reg,
        PlayerAction::PickupItem {
            instance_id: key_id,
        },
    );
    assert!(
        evs_key
            .iter()
            .any(|e| matches!(e, GameEvent::ItemPickedUp { instance_id, .. } if *instance_id == key_id)),
        "Quest key pickup must never be blocked by junk loot; got {evs_key:?}"
    );
    assert!(
        evs_key.iter().any(|e| matches!(e, GameEvent::ItemDropped { .. })),
        "Evicted junk must be dropped cleanly to ground"
    );
    assert_eq!(
        count_all_items(&state),
        total_with_quest,
        "Strict item conservation violated during priority quest key pickup"
    );

    // Picking up Ironcrown Seal must also succeed even with full pack!
    let evs_seal = step_action(
        &mut state,
        &reg,
        PlayerAction::PickupItem {
            instance_id: seal_id,
        },
    );
    assert!(
        evs_seal
            .iter()
            .any(|e| matches!(e, GameEvent::ItemPickedUp { instance_id, .. } if *instance_id == seal_id)),
        "Ironcrown Seal pickup must never be blocked by junk loot; got {evs_seal:?}"
    );
    assert_eq!(count_all_items(&state), total_with_quest);
}

#[test]
fn test_scoped_pacification_and_sentry_again_never_leaves_speaker_hostile() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("diplomat"), &reg).unwrap();
    state.world_flags.insert("learned_watchword".into());

    // 1. Pacify Gatehouse Warden (Outer Bailey: ironcrown_bailey)
    let warden_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_gatekeeper")
        .unwrap()
        .id;
    let w_fp = state
        .actors
        .iter()
        .find(|a| a.id == warden_id)
        .unwrap()
        .footprint;
    state.actors[0].footprint = Footprint::new(w_fp.x, w_fp.y + 2, 2, 2);
    step_action(
        &mut state,
        &reg,
        PlayerAction::TalkTo {
            target_id: warden_id,
        },
    );
    assert!(state.active_dialogue.is_some());
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "gate_persuade_watchword".into(),
        },
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);
    assert!(state.world_flags.contains("bailey_pacified"));
    assert!(!state.world_flags.contains("watchpost_pacified"));
    assert!(!state.world_flags.contains("garrison_pacified"));
    assert!(!state.world_flags.contains("tribute_pacified"));

    // Bailey patrol is pacified, but Watchpost Sentry, Garrison Captain, and Quartermaster Hark MUST remain Hostile!
    assert_eq!(
        state
            .actors
            .iter()
            .find(|a| a.role == "dungeon_patrol" && a.faction == "ironcrown_bailey")
            .unwrap()
            .disposition,
        Disposition::Pacified
    );
    assert_eq!(
        state
            .actors
            .iter()
            .find(|a| a.role == "dungeon_sentry")
            .unwrap()
            .disposition,
        Disposition::Hostile
    );
    assert_eq!(
        state
            .actors
            .iter()
            .find(|a| a.role == "dungeon_captain")
            .unwrap()
            .disposition,
        Disposition::Hostile
    );
    assert_eq!(
        state
            .actors
            .iter()
            .find(|a| a.role == "dungeon_quartermaster")
            .unwrap()
            .disposition,
        Disposition::Hostile
    );

    // 2. Guarantee `sentry_again` NEVER leaves a speaker hostile:
    // Even if `watchpost_pacified` is already set while sentry is Hostile, talking enters `sentry_again`
    // and pacifies the speaker immediately!
    state.world_flags.insert("watchpost_pacified".into());
    let sentry_idx = state
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry")
        .unwrap();
    let sentry_id = state.actors[sentry_idx].id;
    state.actors[sentry_idx].disposition = Disposition::Hostile;
    state.actors[sentry_idx].alert_state = AlertState::Unaware;
    let s_fp = state.actors[sentry_idx].footprint;
    state.actors[0].footprint = Footprint::new(s_fp.x, s_fp.y + 2, 2, 2);

    step_action(
        &mut state,
        &reg,
        PlayerAction::TalkTo {
            target_id: sentry_id,
        },
    );
    assert_eq!(
        state
            .active_dialogue
            .as_ref()
            .map(|d| d.node_id.as_str()),
        Some("sentry_again")
    );
    assert_eq!(
        state.actors[sentry_idx].disposition,
        Disposition::Pacified,
        "sentry_again must never leave the speaker hostile"
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);
}

#[test]
fn test_dialogue_blocks_wait_and_closes_talkto_exploits() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("diplomat"), &reg).unwrap();

    // 1. Wait / Move / Rest blocked while active_dialogue is open (0 ticks elapse)
    let hermit_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_hermit")
        .unwrap()
        .id;
    state.actors[0].footprint = Footprint::new(26, 48, 2, 2);
    step_action(
        &mut state,
        &reg,
        PlayerAction::TalkTo {
            target_id: hermit_id,
        },
    );
    assert!(state.active_dialogue.is_some());
    let tick_before = state.world_tick;
    let wait_evs = step_action(&mut state, &reg, PlayerAction::Wait);
    assert_eq!(
        state.world_tick, tick_before,
        "Wait must NOT advance world_tick while active_dialogue is open"
    );
    assert!(wait_evs.iter().any(|e| matches!(e, GameEvent::Info { .. })));
    let rest_evs = step_action(&mut state, &reg, PlayerAction::Rest);
    assert_eq!(state.world_tick, tick_before);
    assert!(rest_evs.iter().any(|e| matches!(e, GameEvent::Info { .. })));
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // 2. TalkTo from dist=6 while HIDDEN breaks stealth_active
    let sentry_idx = state
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry")
        .unwrap();
    let sentry_id = state.actors[sentry_idx].id;
    let _ = state.grid.toggle_linked_door(1, &[]);
    state.actors[sentry_idx].footprint = Footprint::new(28, 37, 2, 2);
    state.actors[sentry_idx].facing = (0, -1); // facing away
    state.actors[sentry_idx].alert_state = AlertState::Unaware;
    state.actors[0].footprint = Footprint::new(28, 43, 2, 2); // edge_distance = 4 (within 6)
    state.actors[0].stealth_active = true;
    step_action(
        &mut state,
        &reg,
        PlayerAction::TalkTo {
            target_id: sentry_id,
        },
    );
    assert!(state.active_dialogue.is_some());
    assert!(
        !state.player().unwrap().stealth_active,
        "Talking to a hostile guard from range must break stealth_active (cannot stay HIDDEN)"
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // 3. TalkTo mid-combat (Alerted target) is rejected cleanly
    state.actors[sentry_idx].alert_state = AlertState::Alerted;
    let combat_talk = step_action(
        &mut state,
        &reg,
        PlayerAction::TalkTo {
            target_id: sentry_id,
        },
    );
    assert!(
        state.active_dialogue.is_none(),
        "Cannot open parley mid-combat with an Alerted enemy"
    );
    assert!(combat_talk.iter().any(|e| matches!(e, GameEvent::Info { message, .. } if message.contains("active combat"))));
}

#[test]
fn test_witness_requires_real_los_across_y18_wall() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon_with_character(42, &spec_for_preset(&reg, "thief", &["rondel_dagger".to_string()]), &reg)
    .unwrap();

    // Solid baffle wall at y=18: [11, 18], [12, 18], [13, 18], [14, 18].
    // Place victim north of the wall at (12, 16) facing east (1, 0), thief behind victim at (10, 16),
    // and witness patrol guard south of the solid y=18 wall at (12, 19) facing north (0, -1).
    let patrols: Vec<usize> = state
        .actors
        .iter()
        .enumerate()
        .filter(|(_, a)| a.role == "dungeon_patrol" && a.faction == "ironcrown_cloister")
        .map(|(i, _)| i)
        .collect();
    assert!(patrols.len() >= 2);
    let victim_idx = patrols[0];
    let witness_idx = patrols[1];
    let victim_id = state.actors[victim_idx].id;

    state.actors[victim_idx].footprint = Footprint::new(12, 16, 2, 2);
    state.actors[victim_idx].facing = (1, 0);
    state.actors[victim_idx].alert_state = AlertState::Unaware;
    state.actors[victim_idx].hp = 1; // guaranteed one-shot backstab

    state.actors[witness_idx].footprint = Footprint::new(12, 19, 2, 2);
    state.actors[witness_idx].facing = (0, -1);
    state.actors[witness_idx].alert_state = AlertState::Unaware;

    state.actors[0].footprint = Footprint::new(10, 16, 2, 2);
    state.actors[0].facing = (1, 0);
    state.actors[0].stealth_active = true;

    let evs = step_action(
        &mut state,
        &reg,
        PlayerAction::Attack {
            target_id: victim_id,
        },
    );
    assert!(
        !state.actors[victim_idx].is_alive(),
        "victim should die; events: {evs:?}"
    );
    assert!(
        !evs.iter()
            .any(|e| matches!(e, GameEvent::Info { message, .. } if message.contains("witnessed the strike"))),
        "Guard behind solid y=18 wall must NOT witness the strike! Events: {evs:?}"
    );
    assert_ne!(
        state.actors[witness_idx].alert_state,
        AlertState::Alerted,
        "Guard behind solid y=18 wall must at most become Suspicious from sound, never Alerted witness"
    );
}

#[test]
fn test_lockpicking_disabled_while_spotted() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("thief"), &reg).unwrap();

    // Place thief adjacent to locked Door #2 (15, 38..39) in shadow while sentry is Alerted (SPOTTED)
    state.actors[0].footprint = Footprint::new(16, 38, 2, 2);
    let sentry_idx = state
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry")
        .unwrap();
    state.actors[sentry_idx].alert_state = AlertState::Alerted;
    assert!(state.is_player_spotted());

    let evs = step_action(
        &mut state,
        &reg,
        PlayerAction::PickLock { door_id: Some(2) },
    );
    assert!(
        state.doors.get(&2).unwrap().locked,
        "Lockpicking must fail while SPOTTED in active combat"
    );
    assert!(
        evs.iter()
            .any(|e| matches!(e, GameEvent::Info { message, .. } if message.contains("spotted in active combat"))),
        "Expected explicit SPOTTED lockpick denial message; got {evs:?}"
    );
}

#[test]
fn test_varek_does_not_spin_from_proximity_hail_when_hidden_dagger_sneaks_behind_back() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon_with_character(42, &spec_for_preset(&reg, "thief", &["rondel_dagger".to_string()]), &reg)
    .expect("dagger thief");

    let boss_idx = state
        .actors
        .iter()
        .position(|a| a.role == "dungeon_warlord")
        .unwrap();
    let boss_id = state.actors[boss_idx].id;
    // Varek is 4x4 at (27, 10) facing south (0, 1).
    state.actors[boss_idx].footprint = Footprint::new(27, 10, 4, 4);
    state.actors[boss_idx].facing = (0, 1);
    state.actors[boss_idx].alert_state = AlertState::Unaware;

    // Place HIDDEN thief north of Varek at (28, 7) and step south to (28, 8) (edge_distance == 1 behind Varek's back)
    state.actors[0].footprint = Footprint::new(28, 7, 2, 2);
    state.actors[0].facing = (0, 1);
    state.actors[0].stealth_active = true;

    let evs = step_action(&mut state, &reg, PlayerAction::Move { dx: 0, dy: 1 });
    assert_eq!(state.player().unwrap().footprint, Footprint::new(28, 8, 2, 2));
    assert_eq!(
        state.player().unwrap().footprint.edge_distance(state.actors[boss_idx].footprint),
        1
    );
    assert_eq!(
        state.actors[boss_idx].facing,
        (0, 1),
        "HIDDEN player sneaking behind Varek must NOT spin Varek around! Events: {evs:?}"
    );
    assert_eq!(state.actors[boss_idx].alert_state, AlertState::Unaware);
    assert!(!state.actors[boss_idx].challenged_player);
    assert!(
        rpg_core::game::can_backstab_target(state.player().unwrap(), &state.actors[boss_idx], &reg),
        "Reach=1 dagger player behind Varek must be eligible to backstab"
    );

    let atk_evs = step_action(
        &mut state,
        &reg,
        PlayerAction::Attack { target_id: boss_id },
    );
    assert!(
        atk_evs.iter().any(|e| matches!(e, GameEvent::AttackResolved { .. })),
        "Backstab strike on Varek should resolve"
    );
}

#[test]
fn test_smashing_gate_provokes_warden_and_friendly_neutral_never_stuck_suspicious() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("fighter"), &reg).unwrap();

    // 1. Friendly non-combatant (Corvus) stays Unaware on loud noise, while Neutral guard
    //    (Gatehouse Warden) hears the loud noise (turning Suspicious) and cleanly cools back
    //    to Unaware after investigating (never stuck Suspicious).
    let hermit_idx = state
        .actors
        .iter()
        .position(|a| a.role == "dungeon_hermit")
        .unwrap();
    let warden_idx = state
        .actors
        .iter()
        .position(|a| a.role == "dungeon_gatekeeper")
        .unwrap();
    let hermit_fp = state.actors[hermit_idx].footprint;
    let warden_fp = state.actors[warden_idx].footprint;
    let mut noise_evs = Vec::new();
    emit_noise(&mut state, hermit_fp, 8, &mut noise_evs);
    emit_noise(&mut state, warden_fp, 8, &mut noise_evs);
    assert_eq!(state.actors[hermit_idx].alert_state, AlertState::Unaware);
    assert_eq!(
        state.actors[warden_idx].alert_state,
        AlertState::Suspicious,
        "Neutral guard must hear loud nearby noise"
    );
    for _ in 0..12 {
        step_action(&mut state, &reg, PlayerAction::Wait);
        if state.actors[warden_idx].alert_state == AlertState::Unaware {
            break;
        }
    }
    assert_eq!(
        state.actors[warden_idx].alert_state,
        AlertState::Unaware,
        "Neutral guard must cleanly return to Unaware after investigating noise"
    );

    // 2. Smashing locked Door #14 (28..29, 55) right in front of Gatehouse Warden (32, 57) turns him Hostile + Alerted
    state.actors[0].footprint = Footprint::new(28, 56, 2, 2);
    assert_eq!(state.actors[warden_idx].disposition, Disposition::Neutral);
    let smash_evs = step_action(
        &mut state,
        &reg,
        PlayerAction::SmashDoor { door_id: Some(14) },
    );
    assert_eq!(
        state.actors[warden_idx].disposition,
        Disposition::Hostile,
        "Gatehouse Warden must turn Hostile when you smash his locked gate in front of him; events: {smash_evs:?}"
    );
    assert_eq!(state.actors[warden_idx].alert_state, AlertState::Alerted);
    assert_eq!(
        state.actors[hermit_idx].disposition,
        Disposition::Friendly,
        "Friendly Brother Corvus behind the closed outer gate must NOT be provoked by smashing Door #14"
    );
    assert_eq!(state.actors[hermit_idx].alert_state, AlertState::Unaware);

    // Provoked hostile Gatehouse Warden must now appear in initiative_queue (while Friendly Corvus does not)
    let warden_id = state.actors[warden_idx].id;
    let hermit_id = state.actors[hermit_idx].id;
    let queue = state.initiative_queue(&reg, 10);
    assert!(
        queue.iter().any(|e| e.actor_id == warden_id),
        "Provoked hostile Gatehouse Warden must appear in initiative_queue"
    );
    assert!(
        !queue.iter().any(|e| e.actor_id == hermit_id),
        "Friendly Brother Corvus must NOT appear in initiative_queue"
    );
}

#[test]
fn test_extinguished_brazier_clears_light_radius() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon_with_character(42, &spec_for_preset(&reg, "thief", &["hunting_bow".to_string()]), &reg)
    .expect("archer");

    // Equip hunting_bow
    let bow_id = state
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .find(|i| i.def_id() == "hunting_bow")
        .or_else(|| {
            state
                .player()
                .unwrap()
                .equipment
                .main_hand
                .as_ref()
                .filter(|i| i.def_id() == "hunting_bow")
        })
        .expect("bow")
        .instance_id;
    if state
        .player()
        .unwrap()
        .equipment
        .main_hand
        .as_ref()
        .map(|i| i.instance_id)
        != Some(bow_id)
    {
        step_action(
            &mut state,
            &reg,
            PlayerAction::EquipItemToSlot {
                item_id: bow_id,
                target_slot: None,
            },
        );
    }

    let brazier = state
        .props
        .iter()
        .find(|p| p.extinguishable && !p.extinguished && p.light_radius > 0.0)
        .expect("lit brazier")
        .clone();
    // Move player within bow range with clear LOS next to the brazier
    let bx = brazier.x;
    let by = brazier.y;
    let mut placed = false;
    for dy in -3..=3 {
        for dx in -3..=3 {
            if dx == 0 && dy == 0 {
                continue;
            }
            let fp = Footprint::new(bx + dx, by + dy, 2, 2);
            if state.grid.can_place_footprint(fp)
                && state.is_footprint_free(fp, Some(state.actors[0].id))
                && rpg_core::fov::has_line_of_sight(&state.grid, fp, Footprint::new(bx, by, 1, 1))
            {
                state.actors[0].footprint = fp;
                placed = true;
                break;
            }
        }
        if placed {
            break;
        }
    }
    assert!(placed, "should find open tile with LOS to brazier");

    let evs = step_action(
        &mut state,
        &reg,
        PlayerAction::ShootProp {
            prop_id: brazier.id,
        },
    );
    let updated = state.props.iter().find(|p| p.id == brazier.id).unwrap();
    assert!(
        updated.extinguished,
        "brazier should be extinguished; events: {evs:?}"
    );
    assert_eq!(
        updated.light_radius, 0.0,
        "extinguished brazier must clear light_radius to 0.0"
    );
    assert_eq!(updated.effective_light_radius(), 0.0);
}

#[test]
fn test_cleave_clips_around_solid_wall_corner() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon_with_character(42, &spec_for_preset(&reg, "fighter", &["battle_axe".to_string()]), &reg)
    .expect("axe fighter");

    // Equip battle_axe (cleave weapon)
    let axe_id = state
        .player()
        .unwrap()
        .equipment
        .main_hand
        .as_ref()
        .filter(|i| i.def_id() == "battle_axe")
        .map(|i| i.instance_id)
        .or_else(|| {
            state
                .player()
                .unwrap()
                .inventory
                .iter_items()
                .find(|i| i.def_id() == "battle_axe")
                .map(|i| i.instance_id)
        })
        .expect("battle_axe");
    if state
        .player()
        .unwrap()
        .equipment
        .main_hand
        .as_ref()
        .map(|i| i.instance_id)
        != Some(axe_id)
    {
        step_action(
            &mut state,
            &reg,
            PlayerAction::EquipItemToSlot {
                item_id: axe_id,
                target_slot: None,
            },
        );
    }

    // Open Door #3 at (28, 34), (29, 34); solid doorway wall corner is at (27, 34).
    // Place player in doorway at (28, 34, 2, 2), primary target directly north at (28, 33, 1, 1),
    // and secondary target tucked diagonally behind the solid wall corner (27, 34) at (27, 33, 1, 1).
    let _ = state.grid.toggle_linked_door(3, &[]);
    let mut rats: Vec<usize> = state
        .actors
        .iter()
        .enumerate()
        .filter(|(_, a)| a.role == "vermin")
        .map(|(i, _)| i)
        .collect();
    assert!(rats.len() >= 2);
    let primary_idx = rats.remove(0);
    let corner_idx = rats.remove(0);
    let primary_id = state.actors[primary_idx].id;

    state.actors[0].footprint = Footprint::new(28, 34, 2, 2);
    state.actors[primary_idx].footprint = Footprint::new(28, 33, 1, 1); // directly north, clear
    state.actors[corner_idx].footprint = Footprint::new(27, 33, 1, 1); // diagonally across solid wall corner (27, 34)!
    let corner_hp_before = state.actors[corner_idx].hp;

    assert_eq!(
        state.actors[0]
            .footprint
            .edge_distance(state.actors[corner_idx].footprint),
        1
    );

    step_action(
        &mut state,
        &reg,
        PlayerAction::Attack {
            target_id: primary_id,
        },
    );
    assert_eq!(
        state.actors[corner_idx].hp, corner_hp_before,
        "Cleave arc must clip around solid doorway wall corner (27, 34) and NOT hit enemy behind it"
    );
}

#[test]
fn test_preview_does_not_show_push_dest_on_blocked_knockback_hit() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon_with_character(42, &spec_for_preset(&reg, "fighter", &["raven_warhammer".to_string()]), &reg)
    .expect("warhammer fighter");

    // Equip raven_warhammer (has knockback_tiles > 0)
    let wh_id = state
        .player()
        .unwrap()
        .equipment
        .main_hand
        .as_ref()
        .filter(|i| i.def_id() == "raven_warhammer")
        .map(|i| i.instance_id)
        .or_else(|| {
            state
                .player()
                .unwrap()
                .inventory
                .iter_items()
                .find(|i| i.def_id() == "raven_warhammer")
                .map(|i| i.instance_id)
        })
        .expect("raven_warhammer");
    if state
        .player()
        .unwrap()
        .equipment
        .main_hand
        .as_ref()
        .map(|i| i.instance_id)
        != Some(wh_id)
    {
        step_action(
            &mut state,
            &reg,
            PlayerAction::EquipItemToSlot {
                item_id: wh_id,
                target_slot: None,
            },
        );
    }

    // Place Watchpost Sentry (with heater_shield) directly facing the player and waiting/braced
    let sentry_idx = state
        .actors
        .iter()
        .position(|a| a.role == "dungeon_sentry")
        .unwrap();
    let sentry_id = state.actors[sentry_idx].id;
    state.actors[0].footprint = Footprint::new(28, 40, 2, 2);
    state.actors[0].facing = (0, -1);
    state.actors[sentry_idx].footprint = Footprint::new(28, 38, 2, 2);
    state.actors[sentry_idx].facing = (0, 1);
    state.actors[sentry_idx].alert_state = AlertState::Alerted;
    state.actors[sentry_idx].action_kind = rpg_core::actor::ActorActionKind::Wait;
    state.actors[sentry_idx].action_start_tick = state.world_tick;
    state.actors[sentry_idx].action_end_tick = state.world_tick + 200;
    state.actors[sentry_idx].next_act_tick = state.world_tick + 200;
    state.actors[sentry_idx].stamina = state.actors[sentry_idx].max_stamina;

    let action = PlayerAction::Attack {
        target_id: sentry_id,
    };
    let prev = preview_action(&state, &reg, &action);
    let t_prev = prev
        .targets
        .iter()
        .find(|t| t.actor_id == sentry_id)
        .expect("sentry preview");
    assert_eq!(
        t_prev.push_dest, None,
        "preview_action must NOT report push_dest on a blocked/parried hit!"
    );

    let pos_before = (
        state.actors[sentry_idx].footprint.x,
        state.actors[sentry_idx].footprint.y,
    );
    let actual_evs = step_action(&mut state, &reg, action);
    assert!(
        actual_evs.iter().any(|e| matches!(
            e,
            GameEvent::AttackResolved { outcome, .. } if outcome.blocked || outcome.parried
        )),
        "braced shield sentry facing player should block or parry; events: {actual_evs:?}"
    );
    let pos_after = (
        state.actors[sentry_idx].footprint.x,
        state.actors[sentry_idx].footprint.y,
    );
    assert_eq!(
        pos_after, pos_before,
        "Actual resolution must match preview: blocked hit must not knock target back"
    );
}

#[test]
fn test_rest_zero_hp_emits_explicit_info_message() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("fighter"), &reg).unwrap();
    // Safe Antechamber behind sealed doors — no hostiles can interrupt rest
    state.actors[0].footprint = Footprint::new(28, 50, 2, 2);
    let max_hp = state.player().unwrap().max_hp;
    state.actors[0].hp = max_hp;

    // 1. Full HP rest -> 0 HP restored + explicit Info explaining already at full HP
    let evs_full = step_action(&mut state, &reg, PlayerAction::Rest);
    assert!(evs_full.iter().any(|e| matches!(
        e,
        GameEvent::Rested {
            hp_restored: 0,
            ..
        }
    )));
    assert!(
        evs_full
            .iter()
            .any(|e| matches!(e, GameEvent::Info { message, .. } if message.contains("already at full HP"))),
        "Full-HP Rest must emit explicit Info explaining 0 HP restored; got {evs_full:?}"
    );

    // 2. Above 75% rest cap -> 0 HP restored + explicit Info explaining 75% rest cap
    let rest_cap = (max_hp * 3) / 4;
    state.actors[0].hp = (rest_cap + 2).min(max_hp - 1);
    let evs_cap = step_action(&mut state, &reg, PlayerAction::Rest);
    assert!(evs_cap.iter().any(|e| matches!(
        e,
        GameEvent::Rested {
            hp_restored: 0,
            ..
        }
    )));
    assert!(
        evs_cap
            .iter()
            .any(|e| matches!(e, GameEvent::Info { message, .. } if message.contains("75% rest cap"))),
        "Above-cap Rest must emit explicit Info explaining the 75% rest cap; got {evs_cap:?}"
    );
}

#[test]
fn test_balanced_4_3_3_vs_brawler_loadout_tiers_and_varek_guard_crush() {
    let reg = load_reg();
    // 1. Balanced 4/3/3 starts in light padded armour (no free mail_hauberk / heater_shield)
    let bal = GameState::new_dungeon(42, Some("traveller"), &reg)
        .expect("4/3/3 dungeon");
    let p_bal = bal.player().unwrap();
    assert!(
        p_bal.equipment.off_hand.is_none(),
        "4/3/3 balanced build should not start with a free shield"
    );
    assert!(
        p_bal
            .equipment
            .armour
            .values()
            .all(|i| i.def_id() != "mail_hauberk" && i.def_id() != "steel_cuirass"),
        "4/3/3 balanced build should start in padded skirmisher gear, not mail/plate"
    );

    // 2. Dedicated STR 6 brawler earns mail_hauberk + heater_shield
    let brw = GameState::new_dungeon(42, Some("fighter"), &reg)
        .expect("6/2/2 brawler");
    let p_brw = brw.player().unwrap();
    assert!(
        p_brw.equipment.off_hand.is_some(),
        "STR 6 brawler should start with off-hand shield"
    );
    assert!(
        p_brw
            .equipment
            .armour
            .values()
            .any(|i| i.def_id() == "mail_hauberk" || i.def_id() == "steel_cuirass"),
        "Fighter preset should start with heavy torso armour"
    );

    // 3. Blocking Warlord Varek's crushing greatclub triggers Guard Crush (22 stamina cost + note)
    let mut s = GameState::new_dungeon(42, Some("fighter"), &reg)
        .expect("brawler vs varek");
    let boss_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_warlord")
        .unwrap();
    s.actors[0].footprint = Footprint::new(28, 15, 2, 2);
    s.actors[0].facing = (0, -1);
    s.actors[boss_idx].footprint = Footprint::new(27, 11, 4, 4);
    s.actors[boss_idx].facing = (0, 1);
    let exec_tick = s.world_tick + 10;
    s.actors[boss_idx].telegraph = Some(rpg_core::actor::TelegraphedAttack {
        attack_name: "Ironbound Greatclub Sweep".into(),
        target_tiles: vec![(28, 15), (29, 15), (28, 16), (29, 16)],
        stagger_power: 34,
        executes_at_tick: exec_tick,
        shape: "slam".into(),
        weapon_def_id: "ogre_greatclub".into(),
        stance_id: "overhead_heavy".into(),
        push_dir: Some((0, 1)),
        push_tiles: 1,
        recovery_ticks: 125,
        is_ranged: false,
    });
    s.actors[boss_idx].next_act_tick = exec_tick;
    let stam_before = s.actors[0].stamina;
    let evs = step_action(&mut s, &reg, PlayerAction::Wait);
    let crushed = evs.iter().any(|e| {
        matches!(
            e,
            GameEvent::AttackResolved { outcome, .. }
                if outcome.blocked && outcome.notes.iter().any(|n| n.contains("Guard Crushed"))
        )
    });
    assert!(
        crushed,
        "Blocking Varek's crushing greatclub sweep must trigger Guard Crushed; events: {evs:?}"
    );
    assert!(
        s.actors[0].stamina <= stam_before - 12,
        "Guard Crush must drain heavy stamina (before={stam_before}, after={})",
        s.actors[0].stamina
    );
}

#[test]
fn test_starting_weapons_prune_unrequested_stat_tier_weapons_and_ammo() {
    let reg = load_reg();

    // STR 8 tier grants battle_axe + raven_warhammer; explicitly choosing ["arming_sword", "iron_spear"]
    // must NOT leave an unrequested raven_warhammer or battle_axe behind.
    let s_str = GameState::new_dungeon_with_character(42, &spec_for_preset(&reg, "fighter", &["arming_sword".to_string(), "iron_spear".to_string()]), &reg)
    .expect("str custom weapons");
    assert_eq!(count_weapon_id(&s_str, "arming_sword"), 1);
    assert_eq!(count_weapon_id(&s_str, "iron_spear"), 1);
    assert_eq!(
        count_weapon_id(&s_str, "raven_warhammer"),
        0,
        "STR 8 choosing arming_sword+iron_spear must not keep unrequested stat-tier raven_warhammer"
    );
    assert_eq!(
        count_weapon_id(&s_str, "battle_axe"),
        0,
        "STR 8 choosing arming_sword+iron_spear must not keep unrequested stat-tier battle_axe"
    );
    // Shield in off-hand is defensive gear, preserved for 1H main_hand
    assert_eq!(
        s_str
            .player()
            .unwrap()
            .equipment
            .off_hand
            .as_ref()
            .map(|i| i.def_id()),
        Some("heater_shield")
    );

    // STL 7 tier grants rondel_dagger + hunting_bow + iron_arrows; explicitly choosing ["rondel_dagger"]
    // must NOT leave an unrequested hunting_bow or unused iron_arrows behind.
    let s_stl = GameState::new_dungeon_with_character(42, &spec_for_preset(&reg, "thief", &["rondel_dagger".to_string()]), &reg)
    .expect("stl dagger only");
    assert_eq!(count_weapon_id(&s_stl, "rondel_dagger"), 1);
    assert_eq!(
        count_weapon_id(&s_stl, "hunting_bow"),
        0,
        "STL 7 choosing dagger only must not keep unrequested stat-tier hunting_bow"
    );
    assert!(
        s_stl
            .player()
            .unwrap()
            .inventory
            .iter_items()
            .all(|i| !matches!(i.kind, ItemKind::Ammo(_))),
        "STL 7 choosing dagger only must not keep unrequested arrows"
    );
}

#[test]
fn test_full_pack_grid_pickup_and_ground_equip_never_block_ironcrown_seal() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("traveller"), &reg).unwrap();
    // Fill every single pack cell with 1x1 junk rings AND fill Focus slot so ground-equip displaces it
    while state.actors[0].inventory.find_first_fit(1, 1).is_some() {
        let jid = state.next_item_id;
        state.next_item_id += 1;
        let junk = make_item(jid, ItemKind::Accessory("iron_signet_ring".into()), "iron");
        state.actors[0]
            .inventory
            .auto_place_item(junk, &reg)
            .unwrap();
    }
    let focus_id = state.next_item_id;
    state.next_item_id += 1;
    let existing_focus = make_item(
        focus_id,
        ItemKind::Accessory("brass_lantern_charm".into()),
        "brass",
    );
    let _ = state.actors[0]
        .equipment
        .equip_item(existing_focus, None, &reg)
        .unwrap();

    // 1. Dragging a quest key into an occupied cell via PickupItemToGrid evicts junk & succeeds
    let p_fp = state.actors[0].footprint;
    let key_id = state.next_item_id;
    state.next_item_id += 1;
    let mut key = make_item(key_id, ItemKind::Accessory("iron_signet_ring".into()), "brass");
    key.quest_tag = Some("garrison_key".into());
    state.ground_items.push(GroundItem {
        x: p_fp.x,
        y: p_fp.y,
        item: key,
    });
    let total_before = count_all_items(&state);
    let evs_grid = step_action(
        &mut state,
        &reg,
        PlayerAction::PickupItemToGrid {
            item_id: key_id,
            to_x: 0,
            to_y: 0,
        },
    );
    assert!(
        evs_grid
            .iter()
            .any(|e| matches!(e, GameEvent::ItemPickedUp { instance_id, .. } if *instance_id == key_id)),
        "PickupItemToGrid must never block a priority quest key; got {evs_grid:?}"
    );
    assert_eq!(count_all_items(&state), total_before);

    // 2. Refill pack 100% and equip Ironcrown Seal directly from ground onto occupied Focus slot
    while state.actors[0].inventory.find_first_fit(1, 1).is_some() {
        let jid = state.next_item_id;
        state.next_item_id += 1;
        let junk = make_item(jid, ItemKind::Accessory("iron_signet_ring".into()), "iron");
        state.actors[0]
            .inventory
            .auto_place_item(junk, &reg)
            .unwrap();
    }
    let seal_id = state.next_item_id;
    state.next_item_id += 1;
    let mut seal = make_item(
        seal_id,
        ItemKind::Accessory(reg.dungeon.goal_item_id.clone()),
        "gold",
    );
    seal.quest_tag = Some(reg.dungeon.goal_tag.clone());
    state.ground_items.push(GroundItem {
        x: p_fp.x,
        y: p_fp.y,
        item: seal,
    });
    let total_with_seal = count_all_items(&state);
    let evs_equip = step_action(
        &mut state,
        &reg,
        PlayerAction::EquipItemToSlot {
            item_id: seal_id,
            target_slot: None,
        },
    );
    assert!(
        evs_equip
            .iter()
            .any(|e| matches!(e, GameEvent::ItemEquipped { instance_id, .. } if *instance_id == seal_id)),
        "EquipItemToSlot from ground must never block Ironcrown Seal on a full pack; got {evs_equip:?}"
    );
    assert_eq!(count_all_items(&state), total_with_seal);
}

#[test]
fn test_cloister_and_tribute_factions_are_strictly_scoped() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("diplomat"), &reg).unwrap();
    state.world_flags.insert("learned_watchword".into());

    // Persuading Quartermaster Hark (Tribute Chamber: ironcrown_tribute) must NOT pacify Shadow Cloister guards!
    let hark_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_quartermaster")
        .unwrap()
        .id;
    let h_fp = state
        .actors
        .iter()
        .find(|a| a.id == hark_id)
        .unwrap()
        .footprint;
    state.actors[0].footprint = Footprint::new(h_fp.x - 2, h_fp.y, 2, 2);
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: hark_id });
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "hark_persuade_watchword".into(),
        },
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    assert!(state.world_flags.contains("tribute_pacified"));
    assert!(!state.world_flags.contains("cloister_pacified"));
    let cloister_guards: Vec<&rpg_core::actor::Actor> = state
        .actors
        .iter()
        .filter(|a| a.faction == "ironcrown_cloister")
        .collect();
    assert_eq!(cloister_guards.len(), 2);
    assert!(
        cloister_guards
            .iter()
            .all(|g| g.disposition == Disposition::Hostile),
        "Persuading Quartermaster Hark in Tribute Chamber must NOT pacify Shadow Cloister patrols"
    );

    // Persuading a Cloister patrol sets cloister_pacified and pacifies Cloister guards without affecting Garrison
    let patrol_id = cloister_guards[0].id;
    let pt_fp = cloister_guards[0].footprint;
    state.actors[0].footprint = Footprint::new(pt_fp.x - 2, pt_fp.y, 2, 2);
    step_action(
        &mut state,
        &reg,
        PlayerAction::TalkTo {
            target_id: patrol_id,
        },
    );
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "patrol_persuade_watchword".into(),
        },
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);
    assert!(state.world_flags.contains("cloister_pacified"));
    assert!(state
        .actors
        .iter()
        .filter(|a| a.faction == "ironcrown_cloister")
        .all(|g| g.disposition == Disposition::Pacified));
    assert_eq!(
        state
            .actors
            .iter()
            .find(|a| a.role == "dungeon_captain")
            .unwrap()
            .disposition,
        Disposition::Hostile
    );
}

#[test]
fn test_village_to_keep_hooks_enable_cha3_early_parley_while_keeping_varek_high_dc() {
    let reg = load_reg();
    // CHA 3 (persuasion = 29): talk to Reeve Aldric + Sister Maren in Oakhaven Village
    let mut spec = rpg_core::CharacterCreationSpec::level1_default(&reg);
    spec.skills.insert(rpg_core::SkillKind::Persuasion, 29);
    let mut state = GameState::new_village_with_character(42, &spec, &reg).unwrap();
    let reeve_id = state
        .actors
        .iter()
        .find(|a| a.role == "npc_quest_giver")
        .unwrap()
        .id;
    let healer_id = state
        .actors
        .iter()
        .find(|a| a.role == "npc_healer")
        .unwrap()
        .id;

    let find_near = |st: &GameState, target: Footprint| -> Footprint {
        let p_id = st.player().map(|p| p.id);
        let mut best: Option<(u32, Footprint)> = None;
        for y in (target.y - 4).max(0)..=(target.y + target.h as i32 + 4).min(st.grid.height as i32 - 2) {
            for x in (target.x - 4).max(0)..=(target.x + target.w as i32 + 4).min(st.grid.width as i32 - 2) {
                let cand = Footprint::new(x, y, 2, 2);
                let d = cand.edge_distance(target);
                if d >= 1
                    && d <= 2
                    && !cand.overlaps(target)
                    && st.grid.can_place_footprint(cand)
                    && st.is_footprint_free(cand, p_id)
                    && rpg_core::fov::has_line_of_sight(&st.grid, cand, target)
                {
                    if best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, cand));
                    }
                }
            }
        }
        best.expect("walkable 2x2 near NPC").1
    };

    // 1. Obtain Oakhaven Letter of Transit from Reeve Aldric
    let r_fp = state
        .actors
        .iter()
        .find(|a| a.id == reeve_id)
        .unwrap()
        .footprint;
    state.actors[0].footprint = find_near(&state, r_fp);
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: reeve_id });
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "intro_ask_transit".into(),
        },
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);
    assert!(state.world_flags.contains("oakhaven_transit_letter"));

    // 2. Obtain Ironcrown watchword rumor from Sister Maren
    let h_fp = state
        .actors
        .iter()
        .find(|a| a.id == healer_id)
        .unwrap()
        .footprint;
    state.actors[0].footprint = find_near(&state, h_fp);
    step_action(
        &mut state,
        &reg,
        PlayerAction::TalkTo {
            target_id: healer_id,
        },
    );
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "healer_ask_rumor".into(),
        },
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);
    assert!(state.world_flags.contains("learned_watchword"));

    // 3. Travel north into Ironcrown Keep: CHA 3 (29) + Reeve's Letter of Transit passes Gatehouse Warden (DC 25)
    state
        .transition_to_zone(
            rpg_core::grid::ZoneId::Dungeon,
            (reg.dungeon.player_spawn[0], reg.dungeon.player_spawn[1]),
            &reg,
        )
        .unwrap();
    let warden_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_gatekeeper")
        .unwrap()
        .id;
    let w_fp = state
        .actors
        .iter()
        .find(|a| a.id == warden_id)
        .unwrap()
        .footprint;
    state.actors[0].footprint = Footprint::new(w_fp.x, w_fp.y + 2, 2, 2);
    step_action(
        &mut state,
        &reg,
        PlayerAction::TalkTo {
            target_id: warden_id,
        },
    );
    let gate_choices = state.visible_choices_for_active_dialogue(&reg);
    assert!(gate_choices.iter().any(|c| c.id == "gate_persuade_transit"));
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "gate_persuade_transit".into(),
        },
    );
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("gate_pacified"),
        "CHA 3 with Reeve's Letter of Transit must pass Gatehouse Warden"
    );
    assert!(!state.doors.get(&14).unwrap().locked);
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // 4. CHA 3 (29) + Sister Maren's watchword passes Watchpost Sentry (DC 29)
    let sentry_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_sentry")
        .unwrap()
        .id;
    let s_fp = state
        .actors
        .iter()
        .find(|a| a.id == sentry_id)
        .unwrap()
        .footprint;
    state.actors[0].footprint = Footprint::new(s_fp.x, s_fp.y + 2, 2, 2);
    step_action(
        &mut state,
        &reg,
        PlayerAction::TalkTo {
            target_id: sentry_id,
        },
    );
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "sentry_persuade_watchword".into(),
        },
    );
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("sentry_pacified"),
        "CHA 3 with watchword must pass Watchpost Sentry"
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // 5. Warlord Varek still demands a true Charisma build (DC 75 leveraged): CHA 3 (29) MUST fail!
    state.world_flags.insert("learned_boss_secret".into());
    let varek_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_warlord")
        .unwrap()
        .id;
    state.actors[0].footprint = Footprint::new(28, 17, 2, 2);
    step_action(
        &mut state,
        &reg,
        PlayerAction::TalkTo {
            target_id: varek_id,
        },
    );
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "varek_invoke_oath".into(),
        },
    );
    assert_eq!(
        state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("varek_failed"),
        "CHA 3 must still fail Warlord Varek's high-CHA oath check"
    );
}

#[test]
fn test_village_crime_resolution_fine_return_bluff_and_ironcrown_isolation() {
    let reg = load_reg();

    // Helper: get caught stealing a front display item in Greta's Shop
    let setup_caught_theft = |preset: &str, gold: u32| -> (GameState, u64, u64, u64) {
        let mut s = GameState::new_village_with_preset(42, Some(preset), &reg).unwrap();
        s.actors[0].gold = gold;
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
        let front_item = s
            .ground_items
            .iter()
            .find(|g| {
                g.item.owner_id == Some(shop_id)
                    && reachable.iter().any(|&(rx, ry)| {
                        Footprint::new(rx, ry, 2, 2)
                            .edge_distance(Footprint::new(g.x, g.y, 1, 1))
                            <= 1
                    })
            })
            .map(|g| (g.x, g.y, g.item.instance_id))
            .expect("front display item");
        let p_id = s.player().unwrap().id;
        let item_stand = (-2..=2)
            .flat_map(|dy| (-2..=2).map(move |dx| Footprint::new(front_item.0 + dx, front_item.1 + dy, 2, 2)))
            .find(|fp| {
                fp.edge_distance(Footprint::new(front_item.0, front_item.1, 1, 1)) <= 1
                    && s.grid.can_place_footprint(*fp)
                    && s.is_footprint_free(*fp, Some(p_id))
            })
            .expect("walkable 2x2 near front display item");
        s.actors[0].footprint = item_stand;
        s.actors[0].stealth_active = false;
        let evs = step_action(
            &mut s,
            &reg,
            PlayerAction::PickupItem {
                instance_id: front_item.2,
            },
        );
        assert!(evs.iter().any(|e| matches!(e, GameEvent::TheftCaught { .. })));
        assert!(s.world_flags.contains("village_crime_active"));
        assert!(!s.world_flags.contains("bloodstained"));
        // Position player near Watchman Bram to talk
        let w_fp = s.actors.iter().find(|a| a.id == watch_id).unwrap().footprint;
        let watch_stand = (-4..=4)
            .flat_map(|dy| (-4..=4).map(move |dx| Footprint::new(w_fp.x + dx, w_fp.y + dy, 2, 2)))
            .find(|fp| {
                let d = fp.edge_distance(w_fp);
                d >= 1
                    && d <= 2
                    && !fp.overlaps(w_fp)
                    && s.grid.can_place_footprint(*fp)
                    && s.is_footprint_free(*fp, Some(p_id))
                    && rpg_core::fov::has_line_of_sight(&s.grid, *fp, w_fp)
            })
            .expect("walkable 2x2 near watchman");
        s.actors[0].footprint = watch_stand;
        (s, shop_id, watch_id, front_item.2)
    };

    // 1. Return stolen goods + pay 25g fine: restores peace, returns item to Greta's stock, reopens shop!
    {
        let (mut s, shop_id, watch_id, stolen_id) =
            setup_caught_theft("traveller", 60);
        let total_items = count_all_items(&s)
            + s.actors
                .iter()
                .map(|a| a.shop_stock.len())
                .sum::<usize>();
        step_action(
            &mut s,
            &reg,
            PlayerAction::TalkTo {
                target_id: watch_id,
            },
        );
        assert_eq!(
            s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
            Some("watch_confront_theft")
        );
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "watch_return_and_fine".into(),
            },
        );
        assert_eq!(
            s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
            Some("watch_settled_honest")
        );
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);

        assert_eq!(s.player().unwrap().gold, 35);
        assert!(!s.world_flags.contains("village_crime_active"));
        assert!(!s.world_flags.contains("village_theft_caught"));
        assert!(s.player().unwrap().inventory.get_item(stolen_id).is_none());
        let shop = s.actors.iter().find(|a| a.id == shop_id).unwrap();
        assert_eq!(shop.disposition, Disposition::Friendly);
        assert!(!shop.service_revoked);
        assert!(
            s.ground_items.iter().any(|g| {
                g.item.instance_id == stolen_id && g.item.owner_id == Some(shop_id)
            }) || shop.shop_stock.iter().any(|i| i.instance_id == stolen_id),
            "Returned stolen shop item must be restored to Greta's physical rack or shop stock"
        );
        let watch = s.actors.iter().find(|a| a.id == watch_id).unwrap();
        assert_eq!(watch.disposition, Disposition::Friendly);
        assert_eq!(
            count_all_items(&s)
                + s.actors
                    .iter()
                    .map(|a| a.shop_stock.len())
                    .sum::<usize>(),
            total_items,
            "Returning stolen goods must conserve all items"
        );
    }

    // 2. Charisma bluff (CHA 5 -> persuasion 47 >= 45): watch stands down, player keeps item, Greta stays closed
    {
        let (mut s, shop_id, watch_id, stolen_id) =
            setup_caught_theft("diplomat", 10);
        step_action(
            &mut s,
            &reg,
            PlayerAction::TalkTo {
                target_id: watch_id,
            },
        );
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "watch_bluff_crime".into(),
            },
        );
        assert_eq!(
            s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
            Some("watch_bluffed")
        );
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);
        assert_eq!(s.player().unwrap().gold, 10);
        assert!(!s.world_flags.contains("village_crime_active"));
        assert!(s.player().unwrap().inventory.get_item(stolen_id).is_some());
        let watch = s.actors.iter().find(|a| a.id == watch_id).unwrap();
        assert_eq!(watch.disposition, Disposition::Friendly);
        let shop = s.actors.iter().find(|a| a.id == shop_id).unwrap();
        assert_eq!(shop.disposition, Disposition::Friendly);
        assert!(shop.service_revoked, "Bluffing Bram leaves Greta's counter closed");
    }

    // 3. Refusing/fighting Bram stays strictly scoped to Oakhaven: Ironcrown Keep is NOT bloodstained!
    {
        let (mut s, _, watch_id, _) = setup_caught_theft("fighter", 0);
        step_action(
            &mut s,
            &reg,
            PlayerAction::TalkTo {
                target_id: watch_id,
            },
        );
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "watch_refuse_arrest".into(),
            },
        );
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);
        assert!(s.world_flags.contains("village_crime_unforgivable"));
        assert!(
            !s.world_flags.contains("bloodstained"),
            "Village crime/fighting must NEVER leak bloodstained into Ironcrown Keep"
        );

        // Travel to Ironcrown Keep -> Gatehouse Warden and Watchpost Sentry are unaffected!
        s.transition_to_zone(
            rpg_core::grid::ZoneId::Dungeon,
            (reg.dungeon.player_spawn[0], reg.dungeon.player_spawn[1]),
            &reg,
        )
        .unwrap();
        assert!(!s.world_flags.contains("bloodstained"));
        let warden_id = s
            .actors
            .iter()
            .find(|a| a.role == "dungeon_gatekeeper")
            .unwrap()
            .id;
        let w_fp = s.actors.iter().find(|a| a.id == warden_id).unwrap().footprint;
        s.actors[0].footprint = Footprint::new(w_fp.x, w_fp.y + 2, 2, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: warden_id });
        assert_eq!(
            s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
            Some("gate_parley"),
            "Ironcrown Gatehouse Warden must stay completely unaffected by Oakhaven Village crime"
        );
    }
}
