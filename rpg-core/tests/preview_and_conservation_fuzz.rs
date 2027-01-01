use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use rand::Rng;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;

use rpg_core::actor::CharacterCreationSpec;
use rpg_core::grid::{Footprint, ZoneId};
use rpg_core::{
    assert_village_invariants, merchant_catalog_items, preview_action, state_hash, step_action,
    ContentRegistry, GameEvent, GameState, PlayerAction,
};

fn data_dir() -> PathBuf {
    let local = PathBuf::from("data");
    if local.is_dir() {
        return local;
    }
    PathBuf::from("../data")
}

/// Collects every live ItemInstance ID across the active zone AND all cached zones,
/// panicking immediately if any ItemInstance ID is duplicated anywhere.
fn collect_all_unique_item_ids(state: &GameState, step_label: &str) -> BTreeSet<u64> {
    let mut ids = BTreeSet::new();
    let mut insert_unique = |id: u64, loc: &str| {
        assert!(
            ids.insert(id),
            "[{step_label}] Duplicate ItemInstance ID {id} detected in {loc}!"
        );
    };

    for a in &state.actors {
        for it in a.inventory.iter_items() {
            insert_unique(it.instance_id, &format!("active actor {} inventory", a.id));
        }
        for it in a.equipment.all_items() {
            insert_unique(it.instance_id, &format!("active actor {} equipment", a.id));
        }
        for it in &a.shop_stock {
            insert_unique(it.instance_id, &format!("active actor {} shop_stock", a.id));
        }
    }
    for g in &state.ground_items {
        insert_unique(
            g.item.instance_id,
            &format!("active ground_items ({},{})", g.x, g.y),
        );
    }

    for (z_id, snap) in &state.cached_zones {
        for a in &snap.actors {
            for it in a.inventory.iter_items() {
                insert_unique(
                    it.instance_id,
                    &format!("cached {:?} actor {} inventory", z_id, a.id),
                );
            }
            for it in a.equipment.all_items() {
                insert_unique(
                    it.instance_id,
                    &format!("cached {:?} actor {} equipment", z_id, a.id),
                );
            }
            for it in &a.shop_stock {
                insert_unique(
                    it.instance_id,
                    &format!("cached {:?} actor {} shop_stock", z_id, a.id),
                );
            }
        }
        for g in &snap.ground_items {
            insert_unique(
                g.item.instance_id,
                &format!("cached {:?} ground_items ({},{})", z_id, g.x, g.y),
            );
        }
    }

    ids
}

#[derive(Clone)]
enum RecordedStep {
    Action(PlayerAction),
    PlacePlayer(Footprint),
    Transition { zone: ZoneId, spawn: (i32, i32) },
}

fn find_walkable_2x2_near(state: &GameState, target: Footprint, max_dist: u32) -> Option<Footprint> {
    let p_id = state.player().map(|p| p.id);
    let r = (max_dist + 3) as i32;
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
                return Some(cand);
            }
        }
    }
    None
}

/// Runs `preview_action` -> verifies immutability -> executes `step_action` -> verifies 1:1 parity
/// on HP delta, positions, knockback destination, and strict item conservation.
fn preview_and_execute(
    state: &mut GameState,
    reg: &ContentRegistry,
    action: PlayerAction,
    step_idx: usize,
    known_ids: &mut BTreeSet<u64>,
    recorded: &mut Vec<RecordedStep>,
) -> Vec<GameEvent> {
    let label = format!("step#{step_idx}({:?}) {:?}", state.zone_id, action);

    let hash_before = state_hash(state);
    let tick_before = state.world_tick;
    let p_before = state.player().expect("player present");
    let p_hp_before = p_before.hp;
    let p_from = (p_before.footprint.x, p_before.footprint.y);

    // Snapshot non-player actor positions and HP before action
    let before_actors: BTreeMap<u64, (i32, (i32, i32))> = state
        .actors
        .iter()
        .filter(|a| !a.is_player)
        .map(|a| (a.id, (a.hp, (a.footprint.x, a.footprint.y))))
        .collect();

    // 1. Preview must NOT mutate live GameState
    let prev = preview_action(state, reg, &action);
    assert_eq!(
        state_hash(state),
        hash_before,
        "[{label}] preview_action mutated GameState!"
    );

    // 2. Execute live action
    let zone_before = state.zone_id;
    let cached_before: BTreeSet<ZoneId> = state.cached_zones.keys().copied().collect();
    let events = step_action(state, reg, action.clone());
    recorded.push(RecordedStep::Action(action.clone()));

    // 3. 1:1 preview vs live outcome checks
    let ticks_actual = state.world_tick.saturating_sub(tick_before);
    assert_eq!(
        prev.ticks_elapsed, ticks_actual,
        "[{label}] preview.ticks_elapsed ({}) != actual ({ticks_actual})",
        prev.ticks_elapsed
    );
    let p_after = state.player().expect("player present after step");
    let p_hp_after = p_after.hp;
    let p_dest = (p_after.footprint.x, p_after.footprint.y);
    assert_eq!(
        prev.player_hp_before, p_hp_before,
        "[{label}] preview.player_hp_before mismatch"
    );
    assert_eq!(
        prev.player_hp_after, p_hp_after,
        "[{label}] preview.player_hp_after ({}) != actual ({p_hp_after})",
        prev.player_hp_after
    );
    assert_eq!(
        prev.player_hp_loss,
        (p_hp_before - p_hp_after).max(0),
        "[{label}] preview.player_hp_loss mismatch"
    );
    assert_eq!(
        prev.player_from, p_from,
        "[{label}] preview.player_from mismatch"
    );
    assert_eq!(
        prev.player_dest, p_dest,
        "[{label}] preview.player_dest ({:?}) != actual ({p_dest:?})",
        prev.player_dest
    );

    // Target-level HP, position, kill, and knockback parity (when staying in same zone)
    if state.zone_id == zone_before {
        for tgt in &prev.targets {
            let live = state
                .actors
                .iter()
                .find(|a| a.id == tgt.actor_id)
                .expect("preview target exists in live state");
            assert_eq!(
                tgt.hp_after, live.hp,
                "[{label}] target {} hp_after preview ({}) != live ({})",
                tgt.actor_id, tgt.hp_after, live.hp
            );
            assert_eq!(
                tgt.to_pos,
                (live.footprint.x, live.footprint.y),
                "[{label}] target {} to_pos preview ({:?}) != live ({:?})",
                tgt.actor_id,
                tgt.to_pos,
                (live.footprint.x, live.footprint.y)
            );
            assert_eq!(
                tgt.is_kill,
                !live.is_alive(),
                "[{label}] target {} is_kill preview ({}) != live dead ({})",
                tgt.actor_id,
                tgt.is_kill,
                !live.is_alive()
            );
            if let Some(pd) = tgt.push_dest {
                let saw_kb_move = events.iter().any(|ev| {
                    matches!(
                        ev,
                        GameEvent::Moved {
                            actor_id,
                            x,
                            y,
                            duration_ticks: 24,
                            ..
                        } if *actor_id == tgt.actor_id && (*x, *y) == pd
                    )
                });
                let saw_kb_flag = events.iter().any(|ev| {
                    matches!(
                        ev,
                        GameEvent::AttackResolved {
                            defender_id,
                            outcome,
                            ..
                        } if *defender_id == tgt.actor_id && outcome.knocked_back
                    )
                });
                assert!(
                    saw_kb_move && saw_kb_flag,
                    "[{label}] target {} predicted push_dest {:?} but live events lacked knockback move/flag",
                    tgt.actor_id,
                    pd
                );
            }
        }

        // Verify every damaged non-player actor was predicted in prev.targets
        for (&aid, &(hp_b, _)) in &before_actors {
            if let Some(live) = state.actors.iter().find(|a| a.id == aid) {
                if live.hp < hp_b {
                    assert!(
                        prev.targets.iter().any(|t| t.actor_id == aid && t.hp_after == live.hp),
                        "[{label}] actor {aid} took damage ({hp_b}->{}) not predicted in preview.targets",
                        live.hp
                    );
                }
            }
        }
    }

    // 4. Full item conservation across active + cached zones
    let current_ids = collect_all_unique_item_ids(state, &label);
    let spawned_new_zone =
        state.zone_id != zone_before && !cached_before.contains(&state.zone_id);
    let allowed_consume_or_grant = matches!(
        action,
        PlayerAction::UseItem { .. }
            | PlayerAction::Attack { .. }
            | PlayerAction::ShootProp { .. }
            | PlayerAction::DialogueReply { .. }
    );
    if !spawned_new_zone && !allowed_consume_or_grant {
        // For moves, waits, buys, sells, equips, unequips, pickups, lockpicks, and cached round-trips,
        // the exact multiset of ItemInstance IDs across all zones must be strictly conserved!
        assert_eq!(
            current_ids, *known_ids,
            "[{label}] ItemInstance conservation violated! missing={:?}, extra={:?}",
            known_ids.difference(&current_ids).collect::<Vec<_>>(),
            current_ids.difference(known_ids).collect::<Vec<_>>()
        );
    } else {
        // Even on attacks/consumables/new-zone spawns, check no non-consumed item vanished unexpectedly
        if !allowed_consume_or_grant {
            for &old_id in known_ids.iter() {
                assert!(
                    current_ids.contains(&old_id),
                    "[{label}] Existing ItemInstance {old_id} vanished during zone transition!"
                );
            }
        }
        *known_ids = current_ids;
    }

    events
}

#[test]
fn deterministic_preview_conservation_and_round_trip_stress() {
    let reg = ContentRegistry::load_from_dir(&data_dir()).expect("data/*.toml loads");
    let mut spec = CharacterCreationSpec::level1_default(&reg);
    spec.starting_weapons = vec!["raven_warhammer".to_string(), "arming_sword".to_string()];

    let mut state = GameState::new_village_with_character(42, &spec, &reg).unwrap();
    assert_village_invariants(&state, &reg);

    // Give generous gold so buys/sells/restitution can all be exercised freely
    state.actors[0].gold = 350;
    let initial_gold = state.actors[0].gold;

    let mut rng = ChaCha8Rng::seed_from_u64(0x5EED_4242);
    let mut known_ids = collect_all_unique_item_ids(&state, "init");
    let mut recorded: Vec<RecordedStep> = Vec::new();
    let mut step_idx: usize = 0;

    let mut saw_buy = false;
    let mut saw_sell = false;
    let mut saw_equip = false;
    let mut saw_lockpick = false;
    let mut saw_attack = false;
    let mut saw_knockback = false;
    let mut saw_round_trip = false;

    // -------------------------------------------------------------------------
    // Phase A: Village stress (~55 steps: moves, doors, buy, sell, equip, stealth lockpick, theft)
    // -------------------------------------------------------------------------
    let shop_id = state
        .actors
        .iter()
        .find(|a| a.role == "npc_shopkeeper")
        .unwrap()
        .id;
    let shop_fp = state.actors.iter().find(|a| a.id == shop_id).unwrap().footprint;

    // Move next to shopkeeper & exercise Buy -> Equip -> Unequip -> Sell
    if let Some(near_shop) = find_walkable_2x2_near(&state, shop_fp, 2) {
        state.actors[0].footprint = near_shop;
        state.recompute_fov();
        recorded.push(RecordedStep::PlacePlayer(near_shop));
    }

    // Buy a physical display item with min_strength <= player raw_strength
    if let Some((buy_id, _)) = merchant_catalog_items(&state, shop_id)
        .into_iter()
        .find(|(it, is_phys)| *is_phys && it.min_strength(&reg) <= state.player().unwrap().raw_strength)
        .map(|(it, p)| (it.instance_id, p))
    {
        let evs = preview_and_execute(
            &mut state,
            &reg,
            PlayerAction::BuyItem {
                merchant_id: shop_id,
                item_id: buy_id,
            },
            step_idx,
            &mut known_ids,
            &mut recorded,
        );
        step_idx += 1;
        saw_buy = evs.iter().any(|e| matches!(e, GameEvent::ItemBought { .. }));

        // Equip & unequip it (if equippable)
        let eq_evs = preview_and_execute(
            &mut state,
            &reg,
            PlayerAction::EquipItemToSlot {
                item_id: buy_id,
                target_slot: None,
            },
            step_idx,
            &mut known_ids,
            &mut recorded,
        );
        step_idx += 1;
        if eq_evs.iter().any(|e| matches!(e, GameEvent::ItemEquipped { .. })) {
            saw_equip = true;
            let eq = &state.player().unwrap().equipment;
            let equipped_slot = if eq.main_hand.as_ref().is_some_and(|i| i.instance_id == buy_id) {
                Some(rpg_core::PaperdollSlot::MainHand)
            } else if eq.off_hand.as_ref().is_some_and(|i| i.instance_id == buy_id) {
                Some(rpg_core::PaperdollSlot::OffHand)
            } else if let Some((&zone, _)) = eq.armour.iter().find(|(_, i)| i.instance_id == buy_id) {
                Some(rpg_core::PaperdollSlot::Armour { zone })
            } else {
                eq.accessories
                    .iter()
                    .find(|(_, i)| i.instance_id == buy_id)
                    .map(|(&slot, _)| rpg_core::PaperdollSlot::Accessory { slot })
            };
            if let Some(source_slot) = equipped_slot {
                preview_and_execute(
                    &mut state,
                    &reg,
                    PlayerAction::UnequipSlotToGrid {
                        source_slot,
                        to_x: None,
                        to_y: None,
                    },
                    step_idx,
                    &mut known_ids,
                    &mut recorded,
                );
                step_idx += 1;
            }
        }

        // Sell it back
        let sell_evs = preview_and_execute(
            &mut state,
            &reg,
            PlayerAction::SellItem {
                merchant_id: shop_id,
                item_id: buy_id,
            },
            step_idx,
            &mut known_ids,
            &mut recorded,
        );
        step_idx += 1;
        saw_sell = sell_evs.iter().any(|e| matches!(e, GameEvent::ItemSold { .. }));
    }

    // Equip swap between starting raven_warhammer & arming_sword in pack
    let alt_weapon_id = state
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .find(|i| i.def_id() == "arming_sword" || i.def_id() == "raven_warhammer")
        .map(|i| i.instance_id);
    if let Some(alt_weapon_id) = alt_weapon_id {
        let evs = preview_and_execute(
            &mut state,
            &reg,
            PlayerAction::EquipItemToSlot {
                item_id: alt_weapon_id,
                target_slot: None,
            },
            step_idx,
            &mut known_ids,
            &mut recorded,
        );
        step_idx += 1;
        if evs.iter().any(|e| matches!(e, GameEvent::ItemEquipped { .. })) {
            saw_equip = true;
        }
    }

    // Stealth lockpick on locked shop backroom door
    if let Some(backroom_door_id) = state
        .doors
        .values()
        .find(|d| d.locked && d.owner_id == Some(shop_id))
        .map(|d| d.door_id)
    {
        let door_tiles = state.grid.door_tiles(backroom_door_id);
        let p_id = state.player().unwrap().id;
        let approach = (0..state.grid.height as i32)
            .flat_map(|y| (0..state.grid.width as i32).map(move |x| Footprint::new(x, y, 2, 2)))
            .find(|fp| {
                state.grid.can_place_footprint(*fp)
                    && state.is_footprint_free(*fp, Some(p_id))
                    && state.is_footprint_in_shadow(*fp)
                    && door_tiles
                        .iter()
                        .any(|&(dx, dy)| fp.edge_distance(Footprint::new(dx, dy, 1, 1)) == 1)
            });
        if let Some(app_fp) = approach {
            state.actors[0].footprint = app_fp;
            state.recompute_fov();
            recorded.push(RecordedStep::PlacePlayer(app_fp));
            preview_and_execute(
                &mut state,
                &reg,
                PlayerAction::ToggleStealth,
                step_idx,
                &mut known_ids,
                &mut recorded,
            );
            step_idx += 1;
            let pick_evs = preview_and_execute(
                &mut state,
                &reg,
                PlayerAction::PickLock {
                    door_id: Some(backroom_door_id),
                },
                step_idx,
                &mut known_ids,
                &mut recorded,
            );
            step_idx += 1;
            saw_lockpick = pick_evs
                .iter()
                .any(|e| matches!(e, GameEvent::DoorLockPicked { .. }));
        }
    }

    // 50 randomized Village steps (moves, waits, stealth toggles, door toggles, pickup attempts)
    let dirs = [
        (1, 0),
        (-1, 0),
        (0, 1),
        (0, -1),
        (1, 1),
        (1, -1),
        (-1, 1),
        (-1, -1),
    ];
    for _ in 0..50 {
        if !state.player().is_some_and(|p| p.is_alive()) {
            break;
        }
        let roll: u32 = rng.gen_range(0..100);
        let action = if roll < 65 {
            let (dx, dy) = dirs[rng.gen_range(0..dirs.len())];
            PlayerAction::Move { dx, dy }
        } else if roll < 80 {
            PlayerAction::Wait
        } else if roll < 90 {
            PlayerAction::ToggleStealth
        } else {
            PlayerAction::ToggleDoor { door_id: None }
        };
        preview_and_execute(
            &mut state,
            &reg,
            action,
            step_idx,
            &mut known_ids,
            &mut recorded,
        );
        step_idx += 1;
    }

    // -------------------------------------------------------------------------
    // Phase B: Enter Ironcrown Keep, exercise melee + knockback (raven_warhammer) + braces
    // -------------------------------------------------------------------------
    let dungeon_spawn = (reg.dungeon.player_spawn[0], reg.dungeon.player_spawn[1]);
    if state.zone_id != ZoneId::Dungeon {
        state
            .transition_to_zone(ZoneId::Dungeon, dungeon_spawn, &reg)
            .unwrap();
        recorded.push(RecordedStep::Transition {
            zone: ZoneId::Dungeon,
            spawn: dungeon_spawn,
        });
        known_ids = collect_all_unique_item_ids(&state, "enter_dungeon");
    }

    // Ensure raven_warhammer (push_tiles == 1) is equipped in MainHand so knockback is exercised
    let pick_id = state
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .find(|i| i.def_id() == "raven_warhammer")
        .map(|i| i.instance_id);
    if let Some(pick_id) = pick_id {
        preview_and_execute(
            &mut state,
            &reg,
            PlayerAction::EquipItemToSlot {
                item_id: pick_id,
                target_slot: None,
            },
            step_idx,
            &mut known_ids,
            &mut recorded,
        );
        step_idx += 1;
    }

    // Engage a hostile Sentry in Watchpost to verify melee + knockback + Wait-brace preview parity
    if let Some(sentry_idx) = state
        .actors
        .iter()
        .position(|a| a.is_alive() && a.role == "dungeon_sentry")
    {
        let sentry_id = state.actors[sentry_idx].id;
        let sentry_fp = state.actors[sentry_idx].footprint;
        let p_id = state.player().unwrap().id;
        // Pick an adjacent side that has open knockback space behind the Sentry so push_dest is exercised
        let eng_opt = [(-2, 0, 1, 0), (2, 0, -1, 0), (0, -2, 0, 1), (0, 2, 0, -1)]
            .into_iter()
            .find_map(|(ox, oy, kx, ky)| {
                let cand = Footprint::new(sentry_fp.x + ox, sentry_fp.y + oy, 2, 2);
                let behind = sentry_fp.shifted(kx, ky);
                (state.grid.can_place_footprint(cand)
                    && state.is_footprint_free(cand, Some(p_id))
                    && state.grid.can_place_footprint(behind)
                    && state.is_footprint_free(behind, Some(sentry_id)))
                .then_some(cand)
            })
            .or_else(|| find_walkable_2x2_near(&state, sentry_fp, 1));
        if let Some(eng_fp) = eng_opt {
            state.actors[0].footprint = eng_fp;
            state.recompute_fov();
            recorded.push(RecordedStep::PlacePlayer(eng_fp));
            if state.actors[0].stealth_active {
                preview_and_execute(
                    &mut state,
                    &reg,
                    PlayerAction::ToggleStealth,
                    step_idx,
                    &mut known_ids,
                    &mut recorded,
                );
                step_idx += 1;
            }

            for _ in 0..10 {
                if !state.player().is_some_and(|p| p.is_alive()) {
                    break;
                }
                let target_alive = state
                    .actors
                    .iter()
                    .find(|a| a.id == sentry_id)
                    .is_some_and(|a| a.is_alive());
                if !target_alive {
                    break;
                }
                let p_fp = state.player().unwrap().footprint;
                let t_fp = state
                    .actors
                    .iter()
                    .find(|a| a.id == sentry_id)
                    .unwrap()
                    .footprint;
                let dist = p_fp.edge_distance(t_fp);
                let action = if dist <= 2 {
                    PlayerAction::Attack {
                        target_id: sentry_id,
                    }
                } else {
                    let dx = (t_fp.x - p_fp.x).signum();
                    let dy = (t_fp.y - p_fp.y).signum();
                    PlayerAction::Move { dx, dy }
                };
                let evs = preview_and_execute(
                    &mut state,
                    &reg,
                    action,
                    step_idx,
                    &mut known_ids,
                    &mut recorded,
                );
                step_idx += 1;
                if evs.iter().any(|e| matches!(e, GameEvent::AttackResolved { .. })) {
                    saw_attack = true;
                }
                if evs.iter().any(|e| {
                    matches!(
                        e,
                        GameEvent::AttackResolved { outcome, .. } if outcome.knocked_back
                    )
                }) {
                    saw_knockback = true;
                }
            }
        }
    }

    // 45 randomized Keep steps (moves, waits/braces, heals, stealth toggles, door toggles, attacks if adjacent)
    for _ in 0..45 {
        if !state.player().is_some_and(|p| p.is_alive()) {
            break;
        }
        let p = state.player().unwrap();
        let low_hp = p.hp * 2 < p.max_hp;
        let heal_id = if low_hp {
            p.inventory
                .iter_items()
                .find(|i| matches!(i.kind, rpg_core::items::ItemKind::Consumable(_)))
                .map(|i| i.instance_id)
        } else {
            None
        };
        let p_fp = p.footprint;
        let reach = p.weapon_reach(&reg);
        let adj_hostile = state
            .actors
            .iter()
            .find(|a| {
                a.is_alive()
                    && !a.is_player
                    && a.is_hostile_to(state.player().unwrap())
                    && p_fp.edge_distance(a.footprint) <= reach
            })
            .map(|a| a.id);

        let roll: u32 = rng.gen_range(0..100);
        let action = if let Some(hid) = heal_id {
            PlayerAction::UseItem { item_id: hid }
        } else if let Some(tid) = adj_hostile.filter(|_| roll < 45) {
            PlayerAction::Attack { target_id: tid }
        } else if roll < 70 {
            let (dx, dy) = dirs[rng.gen_range(0..dirs.len())];
            PlayerAction::Move { dx, dy }
        } else if roll < 88 {
            PlayerAction::Wait
        } else if roll < 95 {
            PlayerAction::ToggleStealth
        } else {
            PlayerAction::ToggleDoor { door_id: None }
        };
        let evs = preview_and_execute(
            &mut state,
            &reg,
            action,
            step_idx,
            &mut known_ids,
            &mut recorded,
        );
        step_idx += 1;
        if evs.iter().any(|e| matches!(e, GameEvent::AttackResolved { .. })) {
            saw_attack = true;
        }
    }

    // -------------------------------------------------------------------------
    // Phase C: Village <-> Keep cached round-trip + final ~25 steps
    // -------------------------------------------------------------------------
    if state.player().is_some_and(|p| p.is_alive()) {
        let village_return = state
            .portals
            .iter()
            .find(|p| p.target_zone == ZoneId::Village)
            .map(|p| p.target_spawn)
            .unwrap_or((0, 0));
        state
            .transition_to_zone(ZoneId::Village, village_return, &reg)
            .unwrap();
        recorded.push(RecordedStep::Transition {
            zone: ZoneId::Village,
            spawn: village_return,
        });
        assert_eq!(
            collect_all_unique_item_ids(&state, "return_village"),
            known_ids,
            "Returning to cached Village must strictly conserve all items"
        );

        // 15 more Village steps (moves, waits, equips)
        for _ in 0..15 {
            let roll: u32 = rng.gen_range(0..100);
            let action = if roll < 70 {
                let (dx, dy) = dirs[rng.gen_range(0..dirs.len())];
                PlayerAction::Move { dx, dy }
            } else {
                PlayerAction::Wait
            };
            preview_and_execute(
                &mut state,
                &reg,
                action,
                step_idx,
                &mut known_ids,
                &mut recorded,
            );
            step_idx += 1;
        }

        // Return to cached Keep again and execute 10 more steps
        state
            .transition_to_zone(ZoneId::Dungeon, dungeon_spawn, &reg)
            .unwrap();
        recorded.push(RecordedStep::Transition {
            zone: ZoneId::Dungeon,
            spawn: dungeon_spawn,
        });
        assert_eq!(
            collect_all_unique_item_ids(&state, "reenter_dungeon"),
            known_ids,
            "Re-entering cached Dungeon must strictly conserve all items"
        );
        saw_round_trip = true;

        for _ in 0..10 {
            if !state.player().is_some_and(|p| p.is_alive()) {
                break;
            }
            let (dx, dy) = dirs[rng.gen_range(0..dirs.len())];
            preview_and_execute(
                &mut state,
                &reg,
                PlayerAction::Move { dx, dy },
                step_idx,
                &mut known_ids,
                &mut recorded,
            );
            step_idx += 1;
        }
    }

    assert!(step_idx >= 120, "Expected at least 120 fuzz steps, ran {step_idx}");
    assert!(saw_buy, "Fuzz test must exercise BuyItem");
    assert!(saw_sell, "Fuzz test must exercise SellItem");
    assert!(saw_equip, "Fuzz test must exercise EquipItemToSlot");
    assert!(saw_lockpick, "Fuzz test must exercise PickLock");
    assert!(saw_attack, "Fuzz test must exercise Attack");
    assert!(saw_knockback, "Fuzz test must exercise knockback preview parity");
    assert!(saw_round_trip, "Fuzz test must exercise Village <-> Keep round-trip");

    let final_hash = state_hash(&state);
    let final_tick = state.world_tick;

    // -------------------------------------------------------------------------
    // Phase D: Exact deterministic replay from fresh seed = 42 state
    // -------------------------------------------------------------------------
    let mut replay = GameState::new_village_with_character(42, &spec, &reg).unwrap();
    replay.actors[0].gold = initial_gold;
    for step in &recorded {
        match step {
            RecordedStep::Action(act) => {
                step_action(&mut replay, &reg, act.clone());
            }
            RecordedStep::PlacePlayer(fp) => {
                replay.actors[0].footprint = *fp;
                replay.recompute_fov();
            }
            RecordedStep::Transition { zone, spawn } => {
                replay.transition_to_zone(*zone, *spawn, &reg).unwrap();
            }
        }
    }
    assert_eq!(
        replay.world_tick, final_tick,
        "Replay world_tick must match live run identically"
    );
    assert_eq!(
        state_hash(&replay),
        final_hash,
        "Replaying exact ~120-step action sequence from seed=42 must yield identical final state_hash"
    );
}
