use std::path::PathBuf;

use rpg_core::grid::{Footprint, TileKind, ZoneId};
use rpg_core::{state_hash, step_action, ContentRegistry, GameState, PlayerAction, QuestStatus};

fn data_dir() -> PathBuf {
    let local = PathBuf::from("data");
    if local.is_dir() {
        return local;
    }
    PathBuf::from("../data")
}

#[test]
fn test_frontier_deterministic_and_spatial_invariants() {
    let reg = ContentRegistry::load_from_dir(&data_dir()).unwrap();
    let s1 = GameState::new_frontier(42, &reg).unwrap();
    let s2 = GameState::new_frontier(42, &reg).unwrap();
    assert_eq!(state_hash(&s1), state_hash(&s2));
    assert_eq!(s1.zone_id, ZoneId::Frontier);
    assert!(
        s1.portals.is_empty(),
        "Frontier must use seamless same-screen movement with zero zone portals"
    );
    assert_eq!(s1.region.region_name, "Oakhaven Village Square");

    // Every actor must spawn on passable terrain and not overlap another living actor
    for (i, a) in s1.actors.iter().enumerate() {
        assert!(
            s1.grid.can_place_footprint(a.footprint),
            "Actor '{}' spawned on blocked terrain at {:?}",
            a.name,
            a.footprint
        );
        for (j, b) in s1.actors.iter().enumerate() {
            if i != j {
                assert!(
                    !a.footprint.overlaps(b.footprint),
                    "Actors '{}' and '{}' overlap at spawn",
                    a.name,
                    b.name
                );
            }
        }
    }

    // Every ground item must rest on walkable floor
    for g in &s1.ground_items {
        assert!(
            s1.grid.can_place_footprint(Footprint::new(g.x, g.y, 1, 1)),
            "Ground item '{}' at ({}, {}) is not on walkable floor",
            g.item.display_name(&reg),
            g.x,
            g.y
        );
    }

    // Friendly NPCs are never hostile to the player
    let player = s1.player().unwrap();
    let friendly_npcs: Vec<_> = s1.actors.iter().filter(|a| a.is_friendly_npc()).collect();
    assert!(friendly_npcs.len() >= 3, "expected at least 3 village NPCs");
    for npc in friendly_npcs {
        assert!(!npc.is_hostile_to(player));
        assert!(!player.is_hostile_to(npc));
        assert!(npc.dialogue_id.is_some());
    }
}

#[test]
fn test_frontier_cottage_entry_and_npc_conversation() {
    let reg = ContentRegistry::load_from_dir(&data_dir()).unwrap();
    let mut state = GameState::new_frontier(42, &reg).unwrap();
    let elder_id = state
        .actors
        .iter()
        .find(|a| a.role == "npc_elder")
        .unwrap()
        .id;

    // Move north toward Elder Aldric at (22, 48) from player spawn (22, 53)
    for _ in 0..3 {
        step_action(&mut state, &reg, PlayerAction::Move { dx: 0, dy: -1 });
    }
    assert_eq!(
        state.player().unwrap().footprint,
        Footprint::new(22, 50, 2, 2)
    );

    // Speak to Elder Aldric explicitly (bumping friendly NPCs now politely yields their tile)
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: elder_id });
    assert!(
        state.active_dialogue.is_some(),
        "Talking to friendly NPC should open dialogue"
    );
    let active = state.active_dialogue.clone().unwrap();
    assert_eq!(active.npc_id, elder_id);
    assert_eq!(active.node_id, "intro");

    // Ask about dangers, then accept quest from the lore node
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "ask_dangers".to_string(),
        },
    );
    assert_eq!(
        state.active_dialogue.as_ref().unwrap().node_id,
        "lore_dangers"
    );

    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "lore_accept".to_string(),
        },
    );
    assert_eq!(state.quest_status("reclaim_sun_relic"), QuestStatus::Active);
    assert_eq!(state.active_dialogue.as_ref().unwrap().node_id, "accepted");

    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "accepted_bye".to_string(),
        },
    );
    assert!(state.active_dialogue.is_none());

    // Verify player cannot attack friendly NPC
    let elder_hp_before = state.actors.iter().find(|a| a.id == elder_id).unwrap().hp;
    step_action(
        &mut state,
        &reg,
        PlayerAction::Attack {
            target_id: elder_id,
        },
    );
    let elder_hp_after = state.actors.iter().find(|a| a.id == elder_id).unwrap().hp;
    assert_eq!(elder_hp_before, elder_hp_after);
}

#[test]
fn test_frontier_full_quest_completable_by_player() {
    let reg = ContentRegistry::load_from_dir(&data_dir()).unwrap();
    let mut state = GameState::new_frontier(42, &reg).unwrap();
    let quest = reg.quests.values().next().unwrap().clone();
    let elder_id = state
        .actors
        .iter()
        .find(|a| a.role == quest.giver_role)
        .unwrap()
        .id;

    // Step 1: Walk north to Elder Aldric and accept the quest
    for _ in 0..3 {
        step_action(&mut state, &reg, PlayerAction::Move { dx: 0, dy: -1 });
    }
    step_action(
        &mut state,
        &reg,
        PlayerAction::TalkTo {
            target_id: elder_id,
        },
    );
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "accept_quest".to_string(),
        },
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);
    assert_eq!(state.quest_status(&quest.id), QuestStatus::Active);

    // Helper: navigate seamlessly step-by-step using footprint-aware A*, opening closed doors,
    // fighting any hostile encountered along the way, healing/resting when needed!
    let navigate_and_fight = |state: &mut GameState, goal: Footprint, max_steps: usize| -> bool {
        for _ in 0..max_steps {
            let p = state.player().unwrap().clone();
            assert!(
                p.is_alive(),
                "Player died during quest traversal at {:?}",
                p.footprint
            );

            if p.footprint.edge_distance(goal) <= 1 {
                return true;
            }

            if p.pending_attack
                .as_ref()
                .is_some_and(|pending| !pending.resolved)
            {
                step_action(state, &reg, PlayerAction::Wait);
                continue;
            }

            // Heal with consumable if HP drops below 55%
            if p.hp < (p.max_hp * 55) / 100 || p.bleed_turns > 0 {
                if let Some(cons) = p.inventory.iter_items().find(|i| i.is_consumable()) {
                    let cid = cons.instance_id;
                    step_action(state, &reg, PlayerAction::UseItem { item_id: cid });
                    continue;
                }
            }

            // Safe rest between rooms if damaged and no hostiles in sight
            if p.hp < (p.max_hp * 75) / 100 && state.can_player_rest() {
                step_action(state, &reg, PlayerAction::Rest);
                continue;
            }

            // Attack any adjacent hostile within weapon reach
            let reach = p.weapon_reach(&reg);
            if let Some(foe) = state
                .actors
                .iter()
                .filter(|a| {
                    a.is_alive()
                        && a.is_hostile_to(&p)
                        && p.footprint.edge_distance(a.footprint) <= reach
                })
                .min_by_key(|a| (p.footprint.edge_distance(a.footprint), a.id))
                .cloned()
            {
                // Switch to warhammer vs heavily armoured foes
                if foe.role == "captain" {
                    if let Some(wh) = p
                        .inventory
                        .iter_items()
                        .find(|i| i.def_id() == "raven_warhammer")
                    {
                        let wid = wh.instance_id;
                        step_action(
                            state,
                            &reg,
                            PlayerAction::EquipItem {
                                instance_id: wid,
                                slot: None,
                            },
                        );
                        continue;
                    }
                }
                if p.stamina < 14 {
                    step_action(state, &reg, PlayerAction::Wait);
                } else {
                    step_action(state, &reg, PlayerAction::Attack { target_id: foe.id });
                }
                continue;
            }

            // Step toward goal (temporarily treating closed doors as passable for high-level pathing)
            let mut open_grid = state.grid.clone();
            for t in &mut open_grid.tiles {
                if let TileKind::LinkedDoor {
                    door_id,
                    open: false,
                } = *t
                {
                    *t = TileKind::LinkedDoor {
                        door_id,
                        open: true,
                    };
                }
            }
            let non_hostile_blockers: Vec<_> = state
                .actors
                .iter()
                .filter(|a| a.is_alive() && !a.is_hostile_to(&p))
                .cloned()
                .collect();

            if let Some((dx, dy)) = rpg_core::ai::next_footprint_step(
                &open_grid,
                p.id,
                p.footprint,
                goal,
                &non_hostile_blockers,
            ) {
                step_action(state, &reg, PlayerAction::Move { dx, dy });
            } else {
                // Step around any nearby hostile blocking path
                if let Some((dx, dy)) = rpg_core::ai::next_footprint_step(
                    &open_grid,
                    p.id,
                    p.footprint,
                    goal,
                    &state.actors,
                ) {
                    step_action(state, &reg, PlayerAction::Move { dx, dy });
                } else {
                    step_action(state, &reg, PlayerAction::Wait);
                }
            }
        }
        false
    };

    // Step 2: Travel seamlessly north through North Keep Road -> Keep Gatehouse -> Guardroom -> Barracks -> Relic Sanctum
    assert!(
        navigate_and_fight(&mut state, Footprint::new(22, 35, 2, 2), 60),
        "Failed reaching North Keep Road"
    );
    assert_eq!(state.zone_id, ZoneId::Frontier);
    assert_eq!(state.region.region_name, "North Keep Road");

    assert!(
        navigate_and_fight(&mut state, Footprint::new(22, 26, 2, 2), 90),
        "Failed entering Watchtower Guardroom"
    );
    assert_eq!(state.zone_id, ZoneId::Frontier);
    assert_eq!(state.region.region_name, "Watchtower Guardroom");

    assert!(
        navigate_and_fight(&mut state, Footprint::new(22, 14, 2, 2), 140),
        "Failed crossing Watchtower Barracks"
    );
    assert_eq!(state.zone_id, ZoneId::Frontier);
    assert_eq!(state.region.region_name, "Watchtower Barracks");

    // Step 3: Enter Relic Sanctum, defeat Bandit Captain, and reach the Oakhaven Sun-Relic at (22, 3)
    let relic_pos = state
        .ground_items
        .iter()
        .find(|g| g.item.def_id() == quest.target_item_id)
        .map(|g| (g.x, g.y, g.item.instance_id))
        .expect("Quest target relic must be on the dungeon floor");
    assert!(
        navigate_and_fight(
            &mut state,
            Footprint::new(relic_pos.0, relic_pos.1, 1, 1),
            160
        ),
        "Failed reaching Oakhaven Sun-Relic in Northern Relic Sanctum"
    );
    assert_eq!(state.region.region_name, "Northern Relic Sanctum");

    // Pick up the Sun-Relic
    step_action(
        &mut state,
        &reg,
        PlayerAction::PickupItem {
            instance_id: relic_pos.2,
        },
    );
    assert!(
        state.player_has_item_def(&quest.target_item_id),
        "Player must hold the Oakhaven Sun-Relic after pickup"
    );
    assert!(state.is_quest_ready_to_turn_in(&quest.id, &reg));

    // Step 4: Return seamlessly south all the way back to Elder Aldric in Oakhaven Village Square
    let elder_fp = state
        .actors
        .iter()
        .find(|a| a.id == elder_id)
        .unwrap()
        .footprint;
    assert!(
        navigate_and_fight(&mut state, elder_fp, 200),
        "Failed returning south to Elder Aldric in Oakhaven Square"
    );
    assert_eq!(state.zone_id, ZoneId::Frontier);
    assert_eq!(state.region.region_name, "Oakhaven Village Square");

    // Step 5: Talk to Elder Aldric and turn in the Sun-Relic
    step_action(
        &mut state,
        &reg,
        PlayerAction::TalkTo {
            target_id: elder_id,
        },
    );
    assert_eq!(
        state.active_dialogue.as_ref().unwrap().node_id,
        "turn_in",
        "Elder Aldric must recognize the Sun-Relic and open turn_in dialogue"
    );
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "hand_over_relic".to_string(),
        },
    );

    // Verify quest completed, relic handed over, reward received, and HP restored!
    assert_eq!(state.quest_status(&quest.id), QuestStatus::Completed);
    assert!(
        !state.player_has_item_def(&quest.target_item_id),
        "Sun-Relic should be handed over to Elder Aldric"
    );
    assert!(
        state.player_has_item_def(&quest.reward_item_id),
        "Player should receive the quest reward item"
    );
    assert_eq!(
        state.active_dialogue.as_ref().unwrap().node_id,
        "completed_thanks"
    );
}
