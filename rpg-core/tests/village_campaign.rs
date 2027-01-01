use std::collections::BTreeSet;
use std::path::PathBuf;

use rpg_core::actor::{AlertState, Disposition};
use rpg_core::dialogue::QuestStatus;
use rpg_core::equipment::PaperdollSlot;
use rpg_core::grid::{Footprint, TileKind, ZoneId};
use rpg_core::{
    assert_village_invariants, cha_buy_pct, cha_sell_pct, compute_buy_price, compute_sell_price,
    emit_noise_with_volume, merchant_catalog_items, state_hash, step_action, village_bfs_reachable,
    CampaignResolution, ContentRegistry, GameEvent, GameState, PlayerAction, SkillKind,
};

fn data_dir() -> PathBuf {
    let local = PathBuf::from("data");
    if local.is_dir() {
        return local;
    }
    PathBuf::from("../data")
}

fn load_reg() -> ContentRegistry {
    ContentRegistry::load_from_dir(&data_dir()).expect("data/*.toml should load cleanly")
}

fn count_all_items_including_shop_stock(state: &GameState) -> usize {
    let mut n = state.ground_items.len();
    for a in &state.actors {
        n += a.inventory.iter_items().count();
        n += a.shop_stock.len();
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

/// Semantically finds a walkable, unoccupied 2x2 footprint within `max_dist` of `target`.
fn find_free_2x2_near(state: &GameState, target: Footprint, max_dist: u32) -> Footprint {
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
            {
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, cand));
                }
            }
        }
    }
    best.expect("walkable 2x2 footprint near target").1
}

/// Semantically finds a walkable 2x2 footprint adjacent (dist <= 1) to ground tile `(gx, gy)`.
fn find_free_2x2_for_ground_tile(state: &GameState, gx: i32, gy: i32) -> Footprint {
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
    panic!("No walkable 2x2 footprint within reach of ground tile ({gx},{gy})");
}

/// Semantically locates the locked, merchant-owned shop backroom door ID.
fn find_backroom_door_id(state: &GameState, shop_id: u64) -> u32 {
    state
        .doors
        .values()
        .find(|d| d.locked && d.owner_id == Some(shop_id))
        .expect("locked owned shop backroom door")
        .door_id
}

/// Semantically locates a shadowed 2x2 exterior tile adjacent to `door_id`.
fn find_shadow_approach_outside_door(state: &GameState, door_id: u32) -> Footprint {
    let p_fp = state.player().unwrap().footprint;
    let p_id = state.player().unwrap().id;
    let reachable = village_bfs_reachable(state, p_fp, &BTreeSet::new());
    let door_tiles = state.grid.door_tiles(door_id);
    reachable
        .into_iter()
        .map(|(x, y)| Footprint::new(x, y, 2, 2))
        .find(|fp| {
            state.is_footprint_in_shadow(*fp)
                && state.is_footprint_free(*fp, Some(p_id))
                && door_tiles
                    .iter()
                    .any(|&(dx, dy)| fp.edge_distance(Footprint::new(dx, dy, 1, 1)) == 1)
        })
        .expect("shadowed 2x2 approach outside locked backroom door")
}

/// Semantically finds an owned physical item sealed behind the locked backroom door.
fn find_backroom_item(
    state: &GameState,
    shop_id: u64,
    backroom_door_id: u32,
    reg: &ContentRegistry,
) -> (i32, i32, u64) {
    let p_fp = state.player().unwrap().footprint;
    let before = village_bfs_reachable(state, p_fp, &BTreeSet::new());
    let mut unlocked = BTreeSet::new();
    unlocked.insert(backroom_door_id);
    let after = village_bfs_reachable(state, p_fp, &unlocked);

    state
        .ground_items
        .iter()
        .find(|g| {
            if g.item.owner_id != Some(shop_id) || g.item.min_strength(reg) != 0 {
                return false;
            }
            let g_fp = Footprint::new(g.x, g.y, 1, 1);
            let reach_before = before
                .iter()
                .any(|&(rx, ry)| Footprint::new(rx, ry, 2, 2).edge_distance(g_fp) <= 1);
            let reach_after = after
                .iter()
                .any(|&(rx, ry)| Footprint::new(rx, ry, 2, 2).edge_distance(g_fp) <= 1);
            !reach_before && reach_after
        })
        .map(|g| (g.x, g.y, g.item.instance_id))
        .expect("physical owned stealth item sealed behind backroom door")
}

/// Semantically finds an owned physical item in the publicly accessible shop floor.
fn find_front_display_item(state: &GameState, shop_id: u64) -> (i32, i32, u64) {
    let p_fp = state.player().unwrap().footprint;
    let reachable = village_bfs_reachable(state, p_fp, &BTreeSet::new());
    state
        .ground_items
        .iter()
        .find(|g| {
            if g.item.owner_id != Some(shop_id) {
                return false;
            }
            let g_fp = Footprint::new(g.x, g.y, 1, 1);
            reachable
                .iter()
                .any(|&(rx, ry)| Footprint::new(rx, ry, 2, 2).edge_distance(g_fp) <= 1)
        })
        .map(|g| (g.x, g.y, g.item.instance_id))
        .expect("physical owned front display item")
}

fn find_village_return_spawn(state: &GameState) -> (i32, i32) {
    state
        .portals
        .iter()
        .find(|p| p.target_zone == ZoneId::Village)
        .map(|p| p.target_spawn)
        .unwrap_or(state.default_spawn)
}

#[test]
fn test_village_dungeon_round_trip_persistence_hash_and_reset_loadout() {
    let reg = load_reg();

    // 1. Village reset honors CharacterCreationSpec + starting_weapons
    let mut spec = rpg_core::CharacterCreationSpec::from_preset("diplomat", &reg).unwrap();
    spec.starting_weapons = vec!["iron_spear".to_string(), "hunting_bow".to_string()];
    let mut s1 = GameState::new_village_with_character(77, &spec, &reg).unwrap();
    let mut s2 = GameState::new_village_with_character(77, &spec, &reg).unwrap();
    assert_eq!(state_hash(&s1), state_hash(&s2));
    assert_eq!(s1.zone_id, ZoneId::Village);
    assert_eq!(s1.run_origin, ZoneId::Village);
    assert!(s1.character_spec.is_some());
    assert_eq!(s1.player().unwrap().persuasion_skill, 74);
    assert_eq!(
        s1.player()
            .unwrap()
            .equipment
            .main_hand
            .as_ref()
            .map(|i| i.def_id()),
        Some("iron_spear")
    );
    assert!(s1
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .any(|i| i.def_id() == "hunting_bow"));

    // Preset helper matches explicit spec
    let s_arch = GameState::new_village_with_preset(77, Some("diplomat"), &reg).unwrap();
    assert_eq!(s_arch.archetype_id, "diplomat");
    assert_eq!(s_arch.player().unwrap().persuasion_skill, 74);

    // 2. Round-trip Village -> Ironcrown Keep -> Village preserves state in both zones & determinism
    let run_script = |state: &mut GameState| {
        // Buy an affordable back-stock item in Village
        let shop = state
            .actors
            .iter()
            .find(|a| a.role == "npc_shopkeeper")
            .unwrap();
        let shop_id = shop.id;
        let shop_fp = shop.footprint;
        let pers = state.player().unwrap().skill_value(SkillKind::Persuasion, &reg);
        let gold_now = state.player().unwrap().gold;
        let stock_item_id = shop
            .shop_stock
            .iter()
            .find(|it| {
                let b = it.base_value(&reg);
                b > 0 && compute_buy_price(b, pers) <= gold_now
            })
            .expect("affordable back-stock item in village shop")
            .instance_id;
        let p_idx = state.player_idx().unwrap();
        state.actors[p_idx].footprint = find_free_2x2_near(state, shop_fp, 2);
        step_action(
            state,
            &reg,
            PlayerAction::BuyItem {
                merchant_id: shop_id,
                item_id: stock_item_id,
            },
        );

        // Transition to Ironcrown Keep (ZoneId::Dungeon)
        state
            .transition_to_zone(
                ZoneId::Dungeon,
                (reg.dungeon.player_spawn[0], reg.dungeon.player_spawn[1]),
                &reg,
            )
            .unwrap();
        assert_eq!(state.zone_id, ZoneId::Dungeon);
        assert_eq!(state.run_origin, ZoneId::Village);

        // Modify dungeon state: unlock/open Door #1, pacify hermit flag, acquire Ironcrown Seal
        if let Some(d) = state.doors.get_mut(&1) {
            d.broken = true;
        }
        let _ = state.grid.toggle_linked_door(1, &[]);
        state.world_flags.insert("learned_watchword".to_string());

        let seal_pos = state
            .ground_items
            .iter()
            .find(|g| g.item.quest_tag.as_deref() == Some(reg.dungeon.goal_tag.as_str()))
            .map(|g| (g.x, g.y, g.item.instance_id))
            .expect("Ironcrown Seal in dungeon");
        let p_idx = state.player_idx().unwrap();
        state.actors[p_idx].footprint = Footprint::new(seal_pos.0, seal_pos.1, 2, 2);
        let evs = step_action(
            state,
            &reg,
            PlayerAction::PickupItem {
                instance_id: seal_pos.2,
            },
        );
        // Campaign run_origin == Village must NOT trigger immediate Victory!
        assert!(
            state.victory.is_none(),
            "Village campaign must not fire immediate Victory on picking up Ironcrown Seal"
        );
        assert!(!evs
            .iter()
            .any(|e| matches!(e, GameEvent::DungeonCompleted { .. })));
        assert!(state.world_flags.contains("ironcrown_seal_acquired"));

        // Return to Village via return portal's target_spawn
        let village_return = find_village_return_spawn(state);
        state
            .transition_to_zone(ZoneId::Village, village_return, &reg)
            .unwrap();
        assert_eq!(state.zone_id, ZoneId::Village);
        // Bought item is STILL gone from shop stock
        assert!(!merchant_catalog_items(state, shop_id)
            .iter()
            .any(|(i, _)| i.instance_id == stock_item_id));
        // Return to Dungeon again -> Door #1 still broken & open, seal still gone from floor
        state
            .transition_to_zone(
                ZoneId::Dungeon,
                (reg.dungeon.player_spawn[0], reg.dungeon.player_spawn[1]),
                &reg,
            )
            .unwrap();
        assert!(state.doors.get(&1).unwrap().broken);
        assert!(!state
            .ground_items
            .iter()
            .any(|g| g.item.quest_tag.as_deref() == Some(reg.dungeon.goal_tag.as_str())));
    };

    run_script(&mut s1);
    run_script(&mut s2);
    assert_eq!(
        state_hash(&s1),
        state_hash(&s2),
        "Identical Village <-> Dungeon round-trips must produce identical state_hash"
    );

    // 3. Standalone --zone dungeon (run_origin == Dungeon) still fires immediate Victory on Seal
    let mut standalone = GameState::new_dungeon_with_character(77, &spec, &reg).unwrap();
    assert_eq!(standalone.run_origin, ZoneId::Dungeon);
    let seal_pos = standalone
        .ground_items
        .iter()
        .find(|g| g.item.quest_tag.as_deref() == Some(reg.dungeon.goal_tag.as_str()))
        .map(|g| (g.x, g.y, g.item.instance_id))
        .unwrap();
    standalone.actors[0].footprint = Footprint::new(seal_pos.0, seal_pos.1, 2, 2);
    let evs = step_action(
        &mut standalone,
        &reg,
        PlayerAction::PickupItem {
            instance_id: seal_pos.2,
        },
    );
    assert!(standalone.victory.is_some());
    assert!(evs
        .iter()
        .any(|e| matches!(e, GameEvent::DungeonCompleted { .. })));
}

#[test]
fn test_village_neutral_watchman_patrol_lamps_and_stationary_npcs() {
    let reg = load_reg();
    let mut state = GameState::new_village(42, &reg).unwrap();
    assert_village_invariants(&state, &reg);

    // Shared simulation street lamps exist in GameState.props
    let lamp_count = state.props.iter().filter(|p| p.light_radius > 0.0).count();
    assert!(
        lamp_count >= 5,
        "Village must place functional light_radius lamps as simulation props"
    );
    // Lit tile beside an active street lamp vs dark shadow approach outside locked backroom door
    let first_lamp = state
        .props
        .iter()
        .find(|p| p.light_radius > 0.0)
        .expect("active village street lamp");
    let lit_tile = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, 1)]
        .into_iter()
        .map(|(dx, dy)| (first_lamp.x + dx, first_lamp.y + dy))
        .find(|&(tx, ty)| state.grid.get(tx, ty).is_some_and(|t| t.is_passable_for(2, 2)))
        .expect("walkable tile beside street lamp");
    assert!(
        !state.is_tile_in_shadow(lit_tile.0, lit_tile.1),
        "Tile next to street lamp ({},{}) must be lit",
        first_lamp.x,
        first_lamp.y
    );
    let shop_id = state
        .actors
        .iter()
        .find(|a| a.role == "npc_shopkeeper")
        .unwrap()
        .id;
    let backroom_door_id = find_backroom_door_id(&state, shop_id);
    let shadow_approach = find_shadow_approach_outside_door(&state, backroom_door_id);
    assert!(
        state.is_footprint_in_shadow(shadow_approach),
        "Rear shadow alley outside locked backroom door must be in shadow"
    );

    let watch_id = state
        .actors
        .iter()
        .find(|a| a.role == "npc_watchman")
        .expect("Village Watchman")
        .id;
    let healer_id = state
        .actors
        .iter()
        .find(|a| a.role == "npc_healer")
        .expect("Village Healer")
        .id;
    let qg_id = state
        .actors
        .iter()
        .find(|a| a.role == "npc_quest_giver")
        .expect("Village Quest-Giver")
        .id;

    let watch_start = state
        .actors
        .iter()
        .find(|a| a.id == watch_id)
        .unwrap()
        .footprint;
    let healer_start = state
        .actors
        .iter()
        .find(|a| a.id == healer_id)
        .unwrap()
        .footprint;
    let qg_start = state
        .actors
        .iter()
        .find(|a| a.id == qg_id)
        .unwrap()
        .footprint;
    let hp_before = state.player().unwrap().hp;

    let mut visited_positions = std::collections::BTreeSet::new();
    visited_positions.insert((watch_start.x, watch_start.y));
    for _ in 0..35 {
        let evs = step_action(&mut state, &reg, PlayerAction::Wait);
        assert!(
            !evs.iter()
                .any(|e| matches!(e, GameEvent::AttackStarted { .. } | GameEvent::AttackResolved { .. })),
            "Unprovoked Watchman must never attack the player"
        );
        let w = state.actors.iter().find(|a| a.id == watch_id).unwrap();
        assert_eq!(w.disposition, Disposition::Friendly);
        visited_positions.insert((w.footprint.x, w.footprint.y));
    }

    assert!(
        visited_positions.len() >= 4,
        "Village Watchman must actively patrol waypoints (visited {:?})",
        visited_positions
    );
    assert_eq!(state.player().unwrap().hp, hp_before);
    assert_eq!(
        state
            .actors
            .iter()
            .find(|a| a.id == healer_id)
            .unwrap()
            .footprint,
        healer_start,
        "Stationary Healer must stay at her post"
    );
    assert_eq!(
        state
            .actors
            .iter()
            .find(|a| a.id == qg_id)
            .unwrap()
            .footprint,
        qg_start,
        "Stationary Quest-Giver must stay at his post"
    );
}

#[test]
fn test_cha_pricing_exact_rounding_and_buy_sell_conservation() {
    let reg = load_reg();

    // Exact canonical formula checks (CHA 0: persuasion=2 vs CHA 10: persuasion=92)
    assert_eq!(cha_buy_pct(2), 100);
    assert_eq!(cha_sell_pct(2), 40);
    assert_eq!(cha_buy_pct(92), 75);
    assert_eq!(cha_sell_pct(92), 65);
    assert_eq!(compute_buy_price(0, 2), 0);
    assert_eq!(compute_sell_price(0, 2), 0);
    assert_eq!(compute_buy_price(1, 92), 1);
    assert_eq!(compute_sell_price(1, 2), 1);
    // Half-up rounding on buy: (10 * 75 + 50) / 100 = 8; floor on sell: (10 * 65) / 100 = 6
    assert_eq!(compute_buy_price(10, 92), 8);
    assert_eq!(compute_sell_price(10, 92), 6);
    // Half-up tie check: (2 * 75 + 50) / 100 = 2; (50 * 75 + 50) / 100 = 38 (37.5 -> 38)
    assert_eq!(compute_buy_price(50, 92), 38);
    assert_eq!(compute_sell_price(50, 92), 32);

    // Exercise BuyItem (physical display + back-stock) and SellItem at CHA 0 vs CHA 10
    for (persuasion, expected_buy_pct, expected_sell_pct) in [(2u32, 100u32, 40u32), (92u32, 75u32, 65u32)]
    {
        let mut spec = rpg_core::CharacterCreationSpec::level1_default(&reg);
        spec.skills.insert(SkillKind::Persuasion, persuasion);
        let mut state = GameState::new_village_with_character(42, &spec, &reg).unwrap();
        let shop = state
            .actors
            .iter()
            .find(|a| a.role == "npc_shopkeeper")
            .unwrap();
        let shop_id = shop.id;
        let shop_fp = shop.footprint;
        // Stand inside shop near counter
        state.actors[0].footprint = find_free_2x2_near(&state, shop_fp, 2);
        state.actors[0].gold = 500;
        let pers = state.player().unwrap().skill_value(SkillKind::Persuasion, &reg);
        assert_eq!(cha_buy_pct(pers), expected_buy_pct);
        assert_eq!(cha_sell_pct(pers), expected_sell_pct);

        let total_items_before = count_all_items_including_shop_stock(&state);

        // Buy a physical display item (lives in ground_items with owner_id == Some(shop_id))
        let (phys_id, phys_base) = merchant_catalog_items(&state, shop_id)
            .into_iter()
            .find(|(_, is_phys)| *is_phys)
            .map(|(it, _)| (it.instance_id, it.base_value(&reg)))
            .expect("physical shop display item");
        let expected_phys_price = ((phys_base as u64 * expected_buy_pct as u64 + 50) / 100).max(1) as u32;
        let gold_before = state.player().unwrap().gold;

        let evs_buy = step_action(
            &mut state,
            &reg,
            PlayerAction::BuyItem {
                merchant_id: shop_id,
                item_id: phys_id,
            },
        );
        assert!(evs_buy.iter().any(|e| matches!(
            e,
            GameEvent::ItemBought { item_id, price, .. } if *item_id == phys_id && *price == expected_phys_price
        )));
        assert_eq!(state.player().unwrap().gold, gold_before - expected_phys_price);
        // Removed from ground_items and owner_id cleared
        assert!(!state.ground_items.iter().any(|g| g.item.instance_id == phys_id));
        let bought = state
            .player()
            .unwrap()
            .inventory
            .get_item(phys_id)
            .expect("bought item in pack");
        assert_eq!(bought.item.owner_id, None);
        assert_eq!(count_all_items_including_shop_stock(&state), total_items_before);

        // Sell that exact item back -> moves into shop_stock at exact sell price
        let expected_sell_price = ((phys_base as u64 * expected_sell_pct as u64) / 100).max(1) as u32;
        let gold_pre_sell = state.player().unwrap().gold;
        let evs_sell = step_action(
            &mut state,
            &reg,
            PlayerAction::SellItem {
                merchant_id: shop_id,
                item_id: phys_id,
            },
        );
        assert!(evs_sell.iter().any(|e| matches!(
            e,
            GameEvent::ItemSold { item_id, price, .. } if *item_id == phys_id && *price == expected_sell_price
        )));
        assert_eq!(state.player().unwrap().gold, gold_pre_sell + expected_sell_price);
        assert!(state
            .actors
            .iter()
            .find(|a| a.id == shop_id)
            .unwrap()
            .shop_stock
            .iter()
            .any(|i| i.instance_id == phys_id));
        assert_eq!(count_all_items_including_shop_stock(&state), total_items_before);
    }
}

#[test]
fn test_paid_healer_cha_discount_and_insufficient_gold_rejection() {
    let reg = load_reg();

    for (persuasion, expected_cost) in [(2u32, 20u32), (92u32, 15u32)] {
        let mut spec = rpg_core::CharacterCreationSpec::level1_default(&reg);
        spec.skills.insert(SkillKind::Persuasion, persuasion);
        let mut state = GameState::new_village_with_character(42, &spec, &reg).unwrap();
        let healer = state
            .actors
            .iter()
            .find(|a| a.role == "npc_healer")
            .unwrap();
        let healer_id = healer.id;
        let healer_fp = healer.footprint;
        // Stand inside Apothecary next to Healer
        state.actors[0].footprint = find_free_2x2_near(&state, healer_fp, 2);
        state.actors[0].hp = 15;
        state.actors[0].stamina = 10;
        state.actors[0].bleed_turns = 4;

        // 1. Insufficient gold -> clear rejection, 0 gold spent, ZERO healing
        state.actors[0].gold = expected_cost - 1;
        step_action(
            &mut state,
            &reg,
            PlayerAction::TalkTo {
                target_id: healer_id,
            },
        );
        let evs_fail = step_action(
            &mut state,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "pay_heal".into(),
            },
        );
        assert!(evs_fail.iter().any(
            |e| matches!(e, GameEvent::Info { message, .. } if message.contains("Cannot afford"))
        ));
        assert_eq!(
            state.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
            Some("healer_no_gold")
        );
        assert_eq!(state.player().unwrap().hp, 15);
        assert_eq!(state.player().unwrap().stamina, 10);
        assert_eq!(state.player().unwrap().bleed_turns, 4);
        assert_eq!(state.player().unwrap().gold, expected_cost - 1);
        step_action(&mut state, &reg, PlayerAction::CloseDialogue);

        // 2. Exact gold -> deducts expected_cost, restores full HP + stamina, clears bleed
        state.actors[0].gold = expected_cost + 5;
        step_action(
            &mut state,
            &reg,
            PlayerAction::TalkTo {
                target_id: healer_id,
            },
        );
        let evs_ok = step_action(
            &mut state,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "pay_heal".into(),
            },
        );
        assert!(evs_ok.iter().any(|e| matches!(
            e,
            GameEvent::PaidHeal { cost, bleed_cured, gold_remaining, .. }
                if *cost == expected_cost && *bleed_cured && *gold_remaining == 5
        )));
        let p = state.player().unwrap();
        assert_eq!(p.hp, p.max_hp);
        assert_eq!(p.stamina, p.max_stamina);
        assert_eq!(p.bleed_turns, 0);
        assert_eq!(p.gold, 5);
    }
}

#[test]
fn test_raw_strength_gating_both_equip_paths_and_starter_audit() {
    let reg = load_reg();

    // 1. Audit EVERY starter preset + all starter_weapons
    for preset in &reg.progression.character_presets {
        for w in &reg.progression.starter_weapons {
            let mut spec = rpg_core::CharacterCreationSpec::from_preset(&preset.id, &reg).unwrap();
            spec.starting_weapons = vec![w.clone()];
            let s = GameState::new_village_with_character(42, &spec, &reg)
                .unwrap_or_else(|e| {
                    panic!("Starter loadout failed for preset '{}' + {}: {e}", preset.id, w)
                });
            let p = s.player().unwrap();
            for it in p
                .equipment
                .all_items()
                .into_iter()
                .chain(p.inventory.iter_items())
            {
                assert!(
                    p.raw_strength >= it.min_strength(&reg),
                    "Starter item '{}' (min_strength {}) violates raw_strength {} for preset '{}'",
                    it.def_id(),
                    it.min_strength(&reg),
                    p.raw_strength,
                    preset.id
                );
            }
        }
    }
    // Explicit 4/3/3 check
    let s_bal = GameState::new_village_with_preset(42, Some("traveller"), &reg)
        .unwrap();
    for it in s_bal
        .player()
        .unwrap()
        .equipment
        .all_items()
        .into_iter()
        .chain(s_bal.player().unwrap().inventory.iter_items())
    {
        assert!(s_bal.player().unwrap().raw_strength >= it.min_strength(&reg));
    }

    // 2. Heavy gear is NOT hard-gated at Level 1: low-BlockArmour player can equip both
    //    steel_cuirass (backpack EquipItem) and ironclad_broadaxe (ground EquipItemToSlot),
    //    but suffers steeper speed/stamina & Dodge penalties than a skilled BlockArmour user.
    let mut low_str = GameState::new_village_level1(42, &[], &reg).unwrap();
    let base_speed_low = low_str.player().unwrap().effective_speed(&reg);
    let base_dodge_low = low_str.player().unwrap().skill_value(rpg_core::SkillKind::Dodge, &reg);

    let cuirass_id = low_str.next_item_id;
    low_str.next_item_id += 1;
    let cuirass = reg.instantiate_armour(cuirass_id, "steel_cuirass", None).unwrap();
    low_str.actors[0]
        .inventory
        .auto_place_item(cuirass, &reg)
        .unwrap();

    let axe_id = low_str.next_item_id;
    low_str.next_item_id += 1;
    let axe = reg
        .instantiate_weapon(axe_id, "ironclad_broadaxe", None)
        .unwrap();
    let p_fp = low_str.player().unwrap().footprint;
    low_str.ground_items.push(rpg_core::dungeon::GroundItem {
        x: p_fp.x,
        y: p_fp.y,
        item: axe,
    });

    let evs_pack = step_action(
        &mut low_str,
        &reg,
        PlayerAction::EquipItemToSlot {
            item_id: cuirass_id,
            target_slot: None,
        },
    );
    assert!(
        evs_pack.iter().any(|e| matches!(e, GameEvent::ItemEquipped { instance_id, .. } if *instance_id == cuirass_id)),
        "Expected ItemEquipped for backpack EquipItem, got {:?}",
        evs_pack
    );
    let heavy_speed_untrained = low_str.player().unwrap().effective_speed(&reg);
    let heavy_dodge_untrained = low_str.player().unwrap().skill_value(rpg_core::SkillKind::Dodge, &reg);
    assert!(
        heavy_speed_untrained < base_speed_low,
        "Plate cuirass must reduce effective speed for untrained Level 1 user"
    );
    assert!(
        heavy_dodge_untrained < base_dodge_low,
        "Plate cuirass must reduce effective Dodge"
    );

    let evs_ground = step_action(
        &mut low_str,
        &reg,
        PlayerAction::EquipItemToSlot {
            item_id: axe_id,
            target_slot: Some(PaperdollSlot::MainHand),
        },
    );
    assert!(
        evs_ground.iter().any(|e| matches!(e, GameEvent::ItemEquipped { instance_id, .. } if *instance_id == axe_id)),
        "Expected ItemEquipped for ground EquipItemToSlot, got {:?}",
        evs_ground
    );
    assert!(!low_str.ground_items.iter().any(|g| g.item.instance_id == axe_id));

    // Training BlockArmour reduces heavy armour speed drag.
    low_str.actors[0].set_skill_level(rpg_core::SkillKind::BlockArmour, 80);
    let heavy_speed_trained = low_str.player().unwrap().effective_speed(&reg);
    assert!(
        heavy_speed_trained > heavy_speed_untrained,
        "Trained BlockArmour ({heavy_speed_trained}) must suffer less heavy-armour drag than untrained ({heavy_speed_untrained})"
    );

    // 3. High-STR (STR 7) player equips both cleanly
    let mut hi_str =
        GameState::new_village_with_preset(42, Some("fighter"), &reg).unwrap();
    let axe2_id = hi_str.next_item_id;
    hi_str.next_item_id += 1;
    let axe2 = reg
        .instantiate_weapon(axe2_id, "ironclad_broadaxe", None)
        .unwrap();
    let p_fp2 = hi_str.player().unwrap().footprint;
    hi_str.ground_items.push(rpg_core::dungeon::GroundItem {
        x: p_fp2.x,
        y: p_fp2.y,
        item: axe2,
    });
    let evs_ok = step_action(
        &mut hi_str,
        &reg,
        PlayerAction::EquipItemToSlot {
            item_id: axe2_id,
            target_slot: Some(PaperdollSlot::MainHand),
        },
    );
    assert!(evs_ok
        .iter()
        .any(|e| matches!(e, GameEvent::ItemEquipped { instance_id, .. } if *instance_id == axe2_id)));
}

#[test]
fn test_single_authority_shop_unseen_heist_noise_suspicion_and_witnessed_theft() {
    let reg = load_reg();

    // Part A: Unseen backroom lockpick (DC 42) + stealth theft removes items from shop catalog cleanly
    let mut thief =
        GameState::new_village_with_preset(42, Some("thief"), &reg).unwrap();
    let shop_id = thief
        .actors
        .iter()
        .find(|a| a.role == "npc_shopkeeper")
        .unwrap()
        .id;
    let watch_id = thief
        .actors
        .iter()
        .find(|a| a.role == "npc_watchman")
        .unwrap()
        .id;

    // Semantically locate locked shop backroom door and a shadowed exterior 2x2 tile adjacent to it
    let backroom_door_id = find_backroom_door_id(&thief, shop_id);
    let backroom_tiles = thief.grid.door_tiles(backroom_door_id);
    let backroom_item = find_backroom_item(&thief, shop_id, backroom_door_id, &reg);
    let shadow_approach = find_shadow_approach_outside_door(&thief, backroom_door_id);

    thief.actors[0].footprint = shadow_approach;
    thief.actors[0].stealth_active = true;
    assert!(thief.is_footprint_in_shadow(thief.actors[0].footprint));
    assert!(thief.doors.get(&backroom_door_id).unwrap().locked);
    assert!(
        (reg.village_gen.smithy_backroom_lock_dc_min..=reg.village_gen.smithy_backroom_lock_dc_max)
            .contains(&thief.doors.get(&backroom_door_id).unwrap().lock_dc)
    );

    let evs_pick = step_action(
        &mut thief,
        &reg,
        PlayerAction::PickLock {
            door_id: Some(backroom_door_id),
        },
    );
    assert!(evs_pick
        .iter()
        .any(|e| matches!(e, GameEvent::DoorLockPicked { door_id, .. } if *door_id == backroom_door_id)));
    assert!(!evs_pick
        .iter()
        .any(|e| matches!(e, GameEvent::TheftCaught { .. })));
    assert!(!thief.doors.get(&backroom_door_id).unwrap().locked);
    assert!(backroom_tiles.iter().all(|&(tx, ty)| matches!(
        thief.grid.get(tx, ty),
        Some(TileKind::LinkedDoor {
            door_id,
            open: true
        }) if door_id == backroom_door_id
    )));

    // Steal backroom item via direct ground-to-equip EquipItemToSlot
    assert!(merchant_catalog_items(&thief, shop_id)
        .iter()
        .any(|(i, _)| i.instance_id == backroom_item.2));

    thief.actors[0].footprint =
        find_free_2x2_for_ground_tile(&thief, backroom_item.0, backroom_item.1);
    let evs_steal = step_action(
        &mut thief,
        &reg,
        PlayerAction::EquipItemToSlot {
            item_id: backroom_item.2,
            target_slot: None,
        },
    );
    assert!(
        !evs_steal
            .iter()
            .any(|e| matches!(e, GameEvent::TheftCaught { .. })),
        "Unseen backroom theft behind solid partition wall must NOT be caught"
    );
    assert!(
        !merchant_catalog_items(&thief, shop_id)
            .iter()
            .any(|(i, _)| i.instance_id == backroom_item.2),
        "Stolen physical item must immediately disappear from trade catalog with zero sync logic"
    );
    assert_eq!(
        thief
            .actors
            .iter()
            .find(|a| a.id == shop_id)
            .unwrap()
            .disposition,
        Disposition::Friendly
    );

    // Part B: Hearing-only noise raises Suspicious without catching theft or turning Hostile
    let mut noise_state =
        GameState::new_village_with_preset(42, Some("traveller"), &reg).unwrap();
    let w_idx = noise_state
        .actors
        .iter()
        .position(|a| a.id == watch_id)
        .unwrap();
    let watch_fp = noise_state.actors[w_idx].footprint;
    noise_state.actors[w_idx].facing = (0, 1); // facing south away from noise
    noise_state.actors[w_idx].alert_state = AlertState::Unaware;
    let mut n_evs = Vec::new();
    emit_noise_with_volume(
        &mut noise_state,
        Footprint::new(watch_fp.x, (watch_fp.y - 2).max(1), 1, 1),
        5,
        80,
        &mut n_evs,
    );
    assert_eq!(
        noise_state.actors[w_idx].alert_state,
        AlertState::Suspicious,
        "Hearing noise must raise Watchman to Suspicious"
    );
    assert_eq!(
        noise_state.actors[w_idx].disposition,
        Disposition::Friendly,
        "Hearing noise alone must NOT flip Watchman Hostile or catch theft"
    );
    assert!(!n_evs
        .iter()
        .any(|e| matches!(e, GameEvent::TheftCaught { .. })));

    // Part C: Visually witnessed theft flips Shopkeeper & Watchman Hostile -> TacticalSoldier combat,
    // revokes Shopkeeper service permanently, and keeps Healer & Quest-Giver available!
    let mut caught_state =
        GameState::new_village_with_preset(42, Some("traveller"), &reg).unwrap();
    let front_item = find_front_display_item(&caught_state, shop_id);
    // Player stands unstealthed next to a front display item (strict LOS in lit shop)
    caught_state.actors[0].footprint =
        find_free_2x2_for_ground_tile(&caught_state, front_item.0, front_item.1);
    caught_state.actors[0].stealth_active = false;

    let evs_caught = step_action(
        &mut caught_state,
        &reg,
        PlayerAction::PickupItem {
            instance_id: front_item.2,
        },
    );
    assert!(
        evs_caught
            .iter()
            .any(|e| matches!(e, GameEvent::TheftCaught { .. })),
        "Stealing display item in Shopkeeper's LOS must emit TheftCaught; got {:?}",
        evs_caught
    );

    let shop = caught_state
        .actors
        .iter()
        .find(|a| a.role == "npc_shopkeeper")
        .unwrap();
    let watch = caught_state
        .actors
        .iter()
        .find(|a| a.role == "npc_watchman")
        .unwrap();
    let healer = caught_state
        .actors
        .iter()
        .find(|a| a.role == "npc_healer")
        .unwrap();
    let qg = caught_state
        .actors
        .iter()
        .find(|a| a.role == "npc_quest_giver")
        .unwrap();

    assert_eq!(shop.disposition, Disposition::Hostile);
    assert_eq!(shop.alert_state, AlertState::Alerted);
    assert!(shop.service_revoked);
    assert_eq!(watch.disposition, Disposition::Hostile);
    assert_eq!(watch.alert_state, AlertState::Alerted);
    assert!(merchant_catalog_items(&caught_state, shop.id).is_empty());

    // Healer & Quest-Giver remain Friendly and available!
    assert_eq!(healer.disposition, Disposition::Friendly);
    assert_eq!(qg.disposition, Disposition::Friendly);

    // Shopkeeper refuses trade even if attempted
    let any_stock = shop.shop_stock[0].instance_id;
    let evs_refused = step_action(
        &mut caught_state,
        &reg,
        PlayerAction::BuyItem {
            merchant_id: shop_id,
            item_id: any_stock,
        },
    );
    assert!(evs_refused.iter().any(
        |e| matches!(e, GameEvent::Info { message, .. } if message.contains("refuses to trade"))
    ));

    // Regression: theft-provoked FriendlyNpc (Shopkeeper) dispatches straight into TacticalSoldier combat AI and fights back!
    let shop_fp = caught_state
        .actors
        .iter()
        .find(|a| a.id == shop_id)
        .unwrap()
        .footprint;
    caught_state.actors[0].footprint = find_free_2x2_near(&caught_state, shop_fp, 1);
    let mut shopkeeper_attacked = false;
    for _ in 0..10 {
        let evs = step_action(&mut caught_state, &reg, PlayerAction::Wait);
        if evs.iter().any(|e| {
            matches!(
                e,
                GameEvent::AttackStarted { attacker_id, .. }
                    | GameEvent::TelegraphStarted { actor_id: attacker_id, .. }
                    if *attacker_id == shop_id
            )
        }) {
            shopkeeper_attacked = true;
            break;
        }
    }
    assert!(
        shopkeeper_attacked,
        "Theft-provoked Shopkeeper must fight back via TacticalSoldier combat AI"
    );

    // Also verify PickupNearby skips owned shop goods (never steals silently or auto-aggros)
    let mut nearby_state =
        GameState::new_village_with_preset(42, Some("traveller"), &reg).unwrap();
    nearby_state.actors[0].footprint =
        find_free_2x2_for_ground_tile(&nearby_state, front_item.0, front_item.1);
    let evs_nearby = step_action(&mut nearby_state, &reg, PlayerAction::PickupNearby);
    assert!(
        !evs_nearby
            .iter()
            .any(|e| matches!(e, GameEvent::TheftCaught { .. })),
        "PickupNearby must skip owned shop wares instead of silently auto-stealing"
    );
    assert!(
        nearby_state
            .ground_items
            .iter()
            .any(|g| g.item.instance_id == front_item.2 && g.item.owner_id == Some(shop_id)),
        "Owned shop item must remain on display rack after PickupNearby"
    );
    assert!(
        evs_nearby.iter().any(|e| matches!(
            e,
            GameEvent::Info { message, .. } if message.contains("belong to the merchant")
        )),
        "PickupNearby next to only owned shop goods must explain why they were skipped"
    );
}

#[test]
fn test_campaign_turn_in_all_routes_precedence_pre_contract_and_cha_bounty() {
    let reg = load_reg();

    // 1. CHA skill-threshold negotiation options on opening contract
    // CHA 0 (persuasion 2): only standard 100g
    {
        let mut s = GameState::new_village_with_preset(42, Some("fighter"), &reg)
            .unwrap();
        let qg = s
            .actors
            .iter()
            .find(|a| a.role == "npc_quest_giver")
            .unwrap();
        let qg_id = qg.id;
        let qg_fp = qg.footprint;
        s.actors[0].footprint = find_free_2x2_near(&s, qg_fp, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: qg_id });
        let choices: Vec<String> = s
            .visible_choices_for_active_dialogue(&reg)
            .into_iter()
            .map(|c| c.id)
            .collect();
        assert!(choices.contains(&"accept_standard".to_string()));
        assert!(!choices.contains(&"accept_high_bounty".to_string()));
        assert!(!choices.contains(&"accept_max_bounty".to_string()));
    }
    // Persuasion 26 (24..31): high bounty visible, max hidden
    {
        let mut s = GameState::new_village_level1(42, &[], &reg).unwrap();
        s.actors[0].set_skill_level(rpg_core::SkillKind::Persuasion, 26);
        let qg = s
            .actors
            .iter()
            .find(|a| a.role == "npc_quest_giver")
            .unwrap();
        let qg_id = qg.id;
        let qg_fp = qg.footprint;
        s.actors[0].footprint = find_free_2x2_near(&s, qg_fp, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: qg_id });
        let choices: Vec<String> = s
            .visible_choices_for_active_dialogue(&reg)
            .into_iter()
            .map(|c| c.id)
            .collect();
        assert!(choices.contains(&"accept_high_bounty".to_string()));
        assert!(!choices.contains(&"accept_max_bounty".to_string()));
    }
    // CHA 8 (persuasion 74 >= 72): max bounty + upfront advance (+25g + Apothecary Tonic)
    {
        let mut s = GameState::new_village_with_preset(42, Some("diplomat"), &reg)
            .unwrap();
        let qg = s
            .actors
            .iter()
            .find(|a| a.role == "npc_quest_giver")
            .unwrap();
        let qg_id = qg.id;
        let qg_fp = qg.footprint;
        let gold_before = s.player().unwrap().gold;
        let tonics_before = s
            .player()
            .unwrap()
            .inventory
            .iter_items()
            .filter(|i| i.def_id() == "apothecary_tonic")
            .count();
        s.actors[0].footprint = find_free_2x2_near(&s, qg_fp, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: qg_id });
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "accept_max_bounty".into(),
            },
        );
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);
        assert_eq!(s.quest_status("village_ironcrown_contract"), QuestStatus::Active);
        assert_eq!(s.player().unwrap().gold, gold_before + 25);
        assert_eq!(
            s.player()
                .unwrap()
                .inventory
                .iter_items()
                .filter(|i| i.def_id() == "apothecary_tonic")
                .count(),
            tonics_before + 1
        );

        // Resolve via Stealth (Seal only, Varek alive & unpacified) -> pays 175g max bounty + Campaign Victory!
        let seal_id = s.next_item_id;
        s.next_item_id += 1;
        let mut seal = reg
            .instantiate_by_id(seal_id, &reg.dungeon.goal_item_id, None)
            .unwrap();
        seal.quest_tag = Some(reg.dungeon.goal_tag.clone());
        s.actors[0].inventory.auto_place_item(seal, &reg).unwrap();
        assert_eq!(s.ironcrown_resolution(&reg), Some(CampaignResolution::Stealth));

        let gold_pre_turn_in = s.player().unwrap().gold;
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: qg_id });
        assert_eq!(
            s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
            Some("turn_in_active_stealth")
        );
        let evs = step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "turn_in_complete".into(),
            },
        );
        assert_eq!(s.player().unwrap().gold, gold_pre_turn_in + 175);
        assert_eq!(s.quest_status("village_ironcrown_contract"), QuestStatus::Completed);
        assert!(s.world_flags.contains("campaign_resolution_stealth"));
        assert!(s.victory.is_some());
        assert!(evs
            .iter()
            .any(|e| matches!(e, GameEvent::DungeonCompleted { .. })));
    }

    // 2. Multi-route precedence: Diplomacy beats Stealth (Varek pacified + Seal held -> Diplomacy)
    {
        let mut spec = rpg_core::CharacterCreationSpec::level1_default(&reg);
        spec.skills.insert(SkillKind::Persuasion, 47);
        let mut s = GameState::new_village_with_character(42, &spec, &reg).unwrap();
        let qg = s
            .actors
            .iter()
            .find(|a| a.role == "npc_quest_giver")
            .unwrap();
        let qg_id = qg.id;
        let qg_fp = qg.footprint;
        s.actors[0].footprint = find_free_2x2_near(&s, qg_fp, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: qg_id });
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "accept_high_bounty".into(),
            },
        );
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);

        // Hold Seal AND pacify Varek
        let seal_id = s.next_item_id;
        s.next_item_id += 1;
        let mut seal = reg
            .instantiate_by_id(seal_id, &reg.dungeon.goal_item_id, None)
            .unwrap();
        seal.quest_tag = Some(reg.dungeon.goal_tag.clone());
        s.actors[0].inventory.auto_place_item(seal, &reg).unwrap();
        s.world_flags.insert("boss_persuaded".into());
        assert_eq!(s.ironcrown_resolution(&reg), Some(CampaignResolution::Diplomacy));

        let gold_pre = s.player().unwrap().gold;
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: qg_id });
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "turn_in_complete".into(),
            },
        );
        assert_eq!(s.player().unwrap().gold, gold_pre + 140);
        assert!(s.world_flags.contains("campaign_resolution_diplomacy"));
        assert!(s.victory.is_some());
    }

    // 3. Multi-route precedence: Combat beats Diplomacy & Stealth (Varek slain + pacified + Seal -> Combat)
    //    AND Pre-Contract turn-in offers CHA negotiation check without penalizing exploring first!
    {
        let mut s = GameState::new_village_with_preset(42, Some("diplomat"), &reg)
            .unwrap();
        let qg_id = s
            .actors
            .iter()
            .find(|a| a.role == "npc_quest_giver")
            .unwrap()
            .id;
        // Player never accepted contract yet!
        assert_eq!(
            s.quest_status("village_ironcrown_contract"),
            QuestStatus::NotStarted
        );

        // Qualify for ALL THREE routes simultaneously -> Combat must win!
        let seal_id = s.next_item_id;
        s.next_item_id += 1;
        let mut seal = reg
            .instantiate_by_id(seal_id, &reg.dungeon.goal_item_id, None)
            .unwrap();
        seal.quest_tag = Some(reg.dungeon.goal_tag.clone());
        s.actors[0].inventory.auto_place_item(seal, &reg).unwrap();
        s.world_flags.insert("boss_persuaded".into());
        s.world_flags.insert("varek_slain".into());
        assert_eq!(s.ironcrown_resolution(&reg), Some(CampaignResolution::Combat));

        let qg_fp = s.actors.iter().find(|a| a.id == qg_id).unwrap().footprint;
        s.actors[0].footprint = find_free_2x2_near(&s, qg_fp, 2);
        let gold_pre = s.player().unwrap().gold;
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: qg_id });
        assert_eq!(
            s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
            Some("turn_in_stranger_combat"),
            "Resolving Ironcrown via combat before meeting Mayor Aldric must enter turn_in_stranger_combat"
        );
        let choices: Vec<String> = s
            .visible_choices_for_active_dialogue(&reg)
            .into_iter()
            .map(|c| c.id)
            .collect();
        assert!(choices.contains(&"pre_turn_in_max".to_string()));
        assert!(choices.contains(&"pre_turn_in_high".to_string()));
        assert!(choices.contains(&"pre_turn_in_standard".to_string()));

        let evs = step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "pre_turn_in_max".into(),
            },
        );
        // 25g supply bonus + 175g max bounty = 200g total
        assert_eq!(s.player().unwrap().gold, gold_pre + 200);
        assert_eq!(
            s.quest_status("village_ironcrown_contract"),
            QuestStatus::Completed
        );
        assert!(s.world_flags.contains("campaign_resolution_combat"));
        assert!(!s.world_flags.contains("campaign_resolution_diplomacy"));
        assert!(!s.world_flags.contains("campaign_resolution_stealth"));
        assert!(s.victory.is_some());
        assert!(evs
            .iter()
            .any(|e| matches!(e, GameEvent::DungeonCompleted { .. })));
    }
}

#[test]
fn test_mayor_aldric_met_flag_and_method_aware_turn_in_dialogues() {
    let reg = load_reg();

    // 0. Audit Persuasion threshold labels against actual SkillAtLeast conditions
    let mayor_dlg = reg
        .dialogues
        .get("village_quest_giver")
        .expect("village_quest_giver dialogue exists");
    for node in &mayor_dlg.nodes {
        for choice in &node.choices {
            if let Some(rpg_core::dialogue::DialogueCondition::SkillAtLeast {
                skill: SkillKind::Persuasion,
                min,
            }) = &choice.condition
            {
                let expected = format!("[Persuasion {min}+]");
                assert!(
                    choice.label.contains(&expected),
                    "Choice '{}' in node '{}' must display '{}' (label='{}')",
                    choice.id,
                    node.id,
                    expected,
                    choice.label
                );
            }
        }
    }

    // 1. Unmet stranger walking in with stolen Seal gets startled stealth turn-in + sets met_mayor
    {
        let mut s = GameState::new_village_with_preset(42, Some("thief"), &reg).unwrap();
        assert!(!s.world_flags.contains("met_mayor"));
        let qg = s
            .actors
            .iter()
            .find(|a| a.role == "npc_quest_giver")
            .unwrap();
        let qg_id = qg.id;
        let qg_fp = qg.footprint;
        let seal_id = s.next_item_id;
        s.next_item_id += 1;
        let mut seal = reg
            .instantiate_by_id(seal_id, &reg.dungeon.goal_item_id, None)
            .unwrap();
        seal.quest_tag = Some(reg.dungeon.goal_tag.clone());
        s.actors[0].inventory.auto_place_item(seal, &reg).unwrap();
        s.actors[0].footprint = find_free_2x2_near(&s, qg_fp, 2);

        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: qg_id });
        assert_eq!(
            s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
            Some("turn_in_stranger_stealth")
        );
        assert!(
            s.world_flags.contains("met_mayor"),
            "Speaking to Mayor Aldric must set met_mayor flag"
        );
        // Declining turn-in and speaking again now enters known pre-contract stealth node
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "pre_turn_in_later".into(),
            },
        );
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: qg_id });
        assert_eq!(
            s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
            Some("turn_in_pre_contract_stealth")
        );
    }

    // 2. Active contract distinguishes Combat vs Diplomacy turn-in nodes
    for (flag, expected_node) in [
        ("varek_slain", "turn_in_active_combat"),
        ("boss_persuaded", "turn_in_active_diplomacy"),
    ] {
        let mut s = GameState::new_village_with_preset(42, Some("fighter"), &reg).unwrap();
        let qg = s
            .actors
            .iter()
            .find(|a| a.role == "npc_quest_giver")
            .unwrap();
        let qg_id = qg.id;
        let qg_fp = qg.footprint;
        s.actors[0].footprint = find_free_2x2_near(&s, qg_fp, 2);
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: qg_id });
        step_action(
            &mut s,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "accept_standard".into(),
            },
        );
        step_action(&mut s, &reg, PlayerAction::CloseDialogue);

        s.world_flags.insert(flag.into());
        step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: qg_id });
        assert_eq!(
            s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
            Some(expected_node),
            "Active contract turn-in with flag '{flag}' must enter '{expected_node}'"
        );
    }
}

#[test]
fn test_toll_sergeant_dren_post_varek_death_and_bridge_abandonment_persists() {
    let reg = load_reg();
    let mut s = GameState::new_village_with_preset(42, Some("fighter"), &reg).unwrap();

    // Simulate having already resolved the bridge toll earlier, then killing Varek
    s.world_flags.insert("bridge_toll_resolved".into());
    s.world_flags.insert("varek_slain".into());

    let dren = s
        .actors
        .iter()
        .find(|a| a.role == "village_bridge_tollkeeper")
        .expect("Toll-Sergeant Dren present");
    let dren_id = dren.id;
    let dren_fp = dren.footprint;
    assert!(
        s.actors.iter().any(|a| a.faction == "ironcrown_bridge"),
        "Bridge bandits start present"
    );

    s.actors[0].footprint = find_free_2x2_near(&s, dren_fp, 2);
    step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: dren_id });
    assert_eq!(
        s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("toll_varek_dead"),
        "Varek's death must take priority over toll_already_resolved"
    );

    step_action(
        &mut s,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "toll_varek_dead_dismiss".into(),
        },
    );
    assert_eq!(
        s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("toll_varek_dead_fled")
    );
    assert!(s.world_flags.contains("bridge_bandits_abandoned"));
    assert!(
        !s.actors.iter().any(|a| a.faction == "ironcrown_bridge"),
        "Dren and his Footpad must pack up and leave Ashwater Bridge"
    );
    step_action(
        &mut s,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "toll_varek_dead_fled_bye".into(),
        },
    );

    // Travel to Ironcrown Keep and back to Oakhaven — bridge must remain abandoned
    s.overworld_active = true;
    s.overworld_location_id = "oakhaven".into();
    step_action(
        &mut s,
        &reg,
        PlayerAction::TravelOverworld {
            destination_id: "ironcrown_keep".into(),
        },
    );
    assert_eq!(s.zone_id, ZoneId::Dungeon);
    s.overworld_active = true;
    step_action(
        &mut s,
        &reg,
        PlayerAction::TravelOverworld {
            destination_id: "oakhaven".into(),
        },
    );
    assert_eq!(s.zone_id, ZoneId::Village);
    assert!(
        !s.actors.iter().any(|a| a.faction == "ironcrown_bridge"),
        "Bridge bandits must stay permanently gone on subsequent visits to Oakhaven"
    );
}

#[test]
fn test_brother_corvus_abbey_keeper_dialogue_flow() {
    let reg = load_reg();
    let mut s = GameState::new_dungeon(42, Some("diplomat"), &reg).unwrap();
    let corvus = s
        .actors
        .iter()
        .find(|a| a.role == "dungeon_hermit")
        .expect("Brother Corvus present");
    let corvus_id = corvus.id;
    let corvus_fp = corvus.footprint;
    s.actors[0].footprint = find_free_2x2_near(&s, corvus_fp, 2);

    step_action(&mut s, &reg, PlayerAction::TalkTo { target_id: corvus_id });
    assert_eq!(
        s.active_dialogue.as_ref().map(|d| d.node_id.as_str()),
        Some("hermit_intro")
    );
    let intro_text = &reg
        .dialogues
        .get("dungeon_hermit")
        .unwrap()
        .find_node("hermit_intro")
        .unwrap()
        .text;
    assert!(
        intro_text.contains("Sun-Oath Abbey") && intro_text.contains("short leash"),
        "Brother Corvus intro must explain his abbey keeper role and short leash"
    );

    step_action(
        &mut s,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "ask_watchword".into(),
        },
    );
    assert!(s.world_flags.contains("learned_watchword"));
    step_action(
        &mut s,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "watchword_ask_secret".into(),
        },
    );
    assert!(s.world_flags.contains("learned_boss_secret"));
}

#[test]
fn test_challenge_wait_breaks_immediately_when_faction_ally_fights() {
    let reg = load_reg();
    let mut s = GameState::new_dungeon(42, Some("fighter"), &reg).unwrap();

    let cap_idx = s
        .actors
        .iter()
        .position(|a| a.role == "dungeon_captain")
        .expect("Ironcrown Captain present");
    let cap_id = s.actors[cap_idx].id;
    let cap_faction = s.actors[cap_idx].faction.clone();
    let ally_idx = s
        .actors
        .iter()
        .position(|a| a.id != cap_id && !a.is_player && a.faction == cap_faction)
        .expect("Same-faction ally present");

    // Put player in Garrison Hall, Captain in active challenge_wait, and ally in active combat
    s.actors[0].footprint = Footprint::new(28, 30, 2, 2);
    s.actors[cap_idx].alert_state = AlertState::Suspicious;
    s.actors[cap_idx].challenged_player = true;
    s.actors[cap_idx].challenge_until_tick = s.world_tick + 500;
    s.actors[cap_idx].next_act_tick = s.world_tick;
    s.actors[ally_idx].alert_state = AlertState::Alerted;
    s.actors[ally_idx].challenge_until_tick = 0;

    let evs = step_action(&mut s, &reg, PlayerAction::Wait);
    let cap = s.actors.iter().find(|a| a.id == cap_id).unwrap();
    assert_eq!(
        cap.challenge_until_tick, 0,
        "Captain must immediately break challenge grace when a same-faction ally fights"
    );
    assert_eq!(
        cap.alert_state,
        AlertState::Alerted,
        "Captain must transition into Alerted combat state"
    );
    let stalled_in_challenge = evs.iter().any(|e| {
        matches!(
            e,
            GameEvent::EnemyDecisionMade {
                actor_id,
                decision,
                ..
            } if *actor_id == cap_id && decision == "challenge_wait"
        )
    });
    assert!(
        !stalled_in_challenge,
        "Captain must not emit challenge_wait while ally is actively fighting"
    );
}

#[test]
fn test_overworld_return_to_oakhaven_does_not_retrigger_exit_on_first_north_step() {
    let reg = load_reg();
    let mut s = GameState::new_village_with_preset(42, Some("thief"), &reg).unwrap();
    s.world_flags.insert("bridge_toll_resolved".into());

    // Travel to Ironcrown Keep and back to Oakhaven
    s.overworld_active = true;
    s.overworld_location_id = "oakhaven".into();
    step_action(
        &mut s,
        &reg,
        PlayerAction::TravelOverworld {
            destination_id: "ironcrown_keep".into(),
        },
    );
    s.overworld_active = true;
    step_action(
        &mut s,
        &reg,
        PlayerAction::TravelOverworld {
            destination_id: "oakhaven".into(),
        },
    );
    assert_eq!(s.zone_id, ZoneId::Village);
    assert!(!s.overworld_active);

    // Stepping north once from the return spawn must NOT accidentally re-open the Overworld Map
    let evs = step_action(&mut s, &reg, PlayerAction::Move { dx: 0, dy: -1 });
    assert!(
        !s.overworld_active,
        "First north step after returning to Oakhaven must not immediately re-open Overworld"
    );
    assert!(
        !evs.iter()
            .any(|e| matches!(e, GameEvent::OverworldOpened { .. })),
        "OverworldOpened must not fire on first step north from return spawn"
    );
}
