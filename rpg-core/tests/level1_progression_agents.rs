use std::collections::BTreeSet;
use std::path::Path;

use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use rpg_core::combat::{resolve_attack_with_mult, DefenseResult};
use rpg_core::equipment::PaperdollSlot;
use rpg_core::game::{
    merchant_catalog_items, step_action, GameEvent, GameState, PlayerAction,
};
use rpg_core::grid::{Footprint, TileGrid, TileKind, ZoneId};
use rpg_core::hash::state_hash;
use rpg_core::items::{AiArchetype, ContentRegistry, SkillKind};
use rpg_core::{AlertState, Disposition};

fn load_reg() -> ContentRegistry {
    ContentRegistry::load_from_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../data"))
        .expect("data/*.toml loads cleanly")
}

fn open_unlocked_doors_grid(state: &GameState) -> TileGrid {
    let mut g = state.grid.clone();
    for tile in &mut g.tiles {
        if let TileKind::LinkedDoor { door_id, open } = *tile {
            if !open && !state.doors.get(&door_id).is_some_and(|d| d.locked) {
                *tile = TileKind::LinkedDoor {
                    door_id,
                    open: true,
                };
            }
        }
    }
    g
}

fn adjacent_closed_door(state: &GameState, fp: Footprint, want_locked: bool) -> Option<u32> {
    for y in (fp.y - 1)..=(fp.y + fp.h as i32) {
        for x in (fp.x - 1)..=(fp.x + fp.w as i32) {
            if let Some(TileKind::LinkedDoor { door_id, open }) = state.grid.get(x, y) {
                if !open {
                    let is_locked = state.doors.get(&door_id).is_some_and(|d| d.locked);
                    let is_broken = state.doors.get(&door_id).is_some_and(|d| d.broken);
                    if !is_broken && is_locked == want_locked {
                        return Some(door_id);
                    }
                }
            }
        }
    }
    None
}

fn find_free_2x2_near(state: &GameState, target: Footprint, max_dist: u32) -> Footprint {
    let open_grid = open_unlocked_doors_grid(state);
    let p = state.player().unwrap();
    for dist in 1..=max_dist {
        let d_i = dist as i32;
        for y in (target.y - d_i - 2)..=(target.y + target.h as i32 + d_i) {
            for x in (target.x - d_i - 2)..=(target.x + target.w as i32 + d_i) {
                let fp = Footprint::new(x, y, 2, 2);
                if fp.edge_distance(target) == dist
                    && !fp.overlaps(target)
                    && state.grid.can_place_footprint(fp)
                    && state.is_footprint_free(fp, Some(p.id))
                    && rpg_core::fov::has_line_of_sight(&state.grid, fp, target)
                    && (fp == p.footprint
                        || rpg_core::ai::next_footprint_step(&open_grid, p.id, p.footprint, fp, &[])
                            .is_some())
                {
                    return fp;
                }
            }
        }
    }
    panic!("no free reachable 2x2 near {target:?}");
}

/// Autonomous pathing helper that uses `next_footprint_step` and only issues real `PlayerAction`s.
/// Opens unlocked closed doors along the way.
fn walk_toward(
    state: &mut GameState,
    reg: &ContentRegistry,
    goal: (i32, i32),
    max_steps: usize,
    stop_if_hostile_within: Option<u32>,
) -> bool {
    let start_zone = state.zone_id;
    for _ in 0..max_steps {
        if state.zone_id != start_zone {
            return true;
        }
        let p = state.player().unwrap();
        if !p.is_alive() {
            return false;
        }
        if (p.footprint.x, p.footprint.y) == goal {
            return true;
        }
        if let Some(radius) = stop_if_hostile_within {
            let p_fp = p.footprint;
            let nearby_hostile = state.actors.iter().any(|a| {
                a.is_alive()
                    && !a.is_player
                    && a.disposition == Disposition::Hostile
                    && a.ai_archetype != AiArchetype::FriendlyNpc
                    && a.footprint.edge_distance(p_fp) <= radius
                    && rpg_core::fov::has_line_of_sight(&state.grid, p_fp, a.footprint)
            });
            if nearby_hostile {
                return false;
            }
        }

        let p_fp = p.footprint;
        if let Some(did) = adjacent_closed_door(state, p_fp, false) {
            step_action(state, reg, PlayerAction::ToggleDoor { door_id: Some(did) });
            continue;
        }

        let open_grid = open_unlocked_doors_grid(state);
        let blockers: Vec<_> = state
            .actors
            .iter()
            .filter(|a| a.is_alive() && !a.is_player)
            .cloned()
            .collect();
        let goal_fp = Footprint::new(goal.0, goal.1, 2, 2);
        let step = rpg_core::ai::next_footprint_step(&open_grid, p.id, p_fp, goal_fp, &blockers)
            .or_else(|| rpg_core::ai::next_footprint_step(&open_grid, p.id, p_fp, goal_fp, &[]));
        if let Some((dx, dy)) = step {
            let before = p_fp;
            step_action(state, reg, PlayerAction::Move { dx, dy });
            if state.player().unwrap().footprint == before && dx != 0 && dy != 0 {
                step_action(state, reg, PlayerAction::Move { dx, dy: 0 });
                if state.player().unwrap().footprint == before {
                    step_action(state, reg, PlayerAction::Move { dx: 0, dy });
                }
            }
        } else {
            let dx = (goal.0 - p_fp.x).signum();
            let dy = (goal.1 - p_fp.y).signum();
            if dx == 0 && dy == 0 {
                return true;
            }
            step_action(state, reg, PlayerAction::Move { dx, dy });
        }
    }
    if state.zone_id != start_zone {
        return true;
    }
    let p = state.player().unwrap();
    (p.footprint.x, p.footprint.y) == goal
}

fn use_healing_if_needed(state: &mut GameState, reg: &ContentRegistry, threshold_pct: f32) -> bool {
    let p = state.player().unwrap();
    if (p.hp as f32) / (p.max_hp.max(1) as f32) > threshold_pct {
        return false;
    }
    let heal_item = p
        .inventory
        .iter_items()
        .find(|it| {
            reg.consumables
                .get(it.def_id())
                .is_some_and(|c| c.heal_hp > 0)
        })
        .map(|it| it.instance_id);
    if let Some(item_id) = heal_item {
        step_action(state, reg, PlayerAction::UseItem { item_id });
        return true;
    }
    false
}

fn enemy_telegraph_tiles(state: &GameState, player_id: u64) -> BTreeSet<(i32, i32)> {
    state
        .actors
        .iter()
        .filter(|a| a.is_alive() && a.id != player_id)
        .filter_map(|a| a.telegraph.as_ref())
        .flat_map(|t| t.target_tiles.iter().copied())
        .collect()
}

fn find_safe_sidestep(state: &GameState) -> Option<(i32, i32)> {
    let p = state.player()?;
    let p_fp = p.footprint;
    let danger = enemy_telegraph_tiles(state, p.id);
    if danger.is_empty() {
        return None;
    }
    let cur_ov = p_fp.tiles().iter().filter(|t| danger.contains(t)).count();
    if cur_ov == 0 {
        return None;
    }
    let dirs = [
        (1, 0),
        (-1, 0),
        (0, 1),
        (0, -1),
        (1, 1),
        (-1, 1),
        (1, -1),
        (-1, -1),
    ];
    let mut best: Option<((i32, i32), usize)> = None;
    for (dx, dy) in dirs {
        let next_fp = p_fp.shifted(dx, dy);
        if !state.grid.can_place_footprint(next_fp) || !state.is_footprint_free(next_fp, Some(p.id))
        {
            continue;
        }
        let overlap = next_fp.tiles().iter().filter(|t| danger.contains(t)).count();
        if best.map_or(true, |(_, best_ov)| overlap < best_ov) {
            best = Some(((dx, dy), overlap));
        }
    }
    best.and_then(|(dir, ov)| if ov < cur_ov { Some(dir) } else { None })
}

fn format_skills(state: &GameState, reg: &ContentRegistry) -> String {
    let p = state.player().unwrap();
    format!(
        "Lv{} ({}/{}) [Stl={} Rng={} Mel={} Blk={} Ddg={} Prs={}]",
        p.character_level,
        p.skill_ups_toward_level,
        reg.progression.skill_ups_per_level,
        p.base_skill_level(SkillKind::Stealth),
        p.base_skill_level(SkillKind::Ranged),
        p.base_skill_level(SkillKind::Melee),
        p.base_skill_level(SkillKind::BlockArmour),
        p.base_skill_level(SkillKind::Dodge),
        p.base_skill_level(SkillKind::Persuasion),
    )
}

#[test]
fn test_level1_blank_canvas_skills_anti_cheese_and_dodge_graze() {
    let reg = load_reg();

    // 1. Level 1 blank-canvas defaults in both Village and Dungeon
    let v_state = GameState::new_village_level1(42, &[], &reg).unwrap();
    let d_state = GameState::new_dungeon_level1(42, &[], &reg).unwrap();
    for state in [&v_state, &d_state] {
        let p = state.player().unwrap();
        assert_eq!(p.character_level, 1);
        assert_eq!(p.skill_ups_toward_level, 0);
        for sk in SkillKind::ALL {
            assert_eq!(
                p.base_skill_level(sk),
                reg.progression.starting_skill,
                "blank-canvas skill {sk:?} must start at {}",
                reg.progression.starting_skill
            );
            assert_eq!(p.skills.get(&sk).map(|s| s.xp).unwrap_or(0), 0);
        }
    }

    // 2. Anti-cheese: waiting or sneaking far from hostiles grants 0 XP in all skills
    let mut idle = GameState::new_village_level1(42, &[], &reg).unwrap();
    step_action(&mut idle, &reg, PlayerAction::ToggleStealth);
    for _ in 0..15 {
        step_action(&mut idle, &reg, PlayerAction::Wait);
    }
    let p_idle = idle.player().unwrap();
    for sk in SkillKind::ALL {
        assert_eq!(
            p_idle.base_skill_level(sk),
            reg.progression.starting_skill,
            "idle waiting must not level {sk:?}"
        );
        assert_eq!(
            p_idle.skills.get(&sk).map(|s| s.xp).unwrap_or(0),
            0,
            "idle waiting must not grant XP to {sk:?}"
        );
    }

    // 3. Heavy armour is un-gated at Level 1, penalizes Dodge, and slows untrained BlockArmour
    //    more than trained BlockArmour.
    let mut heavy = GameState::new_village_level1(42, &[], &reg).unwrap();
    let speed_naked = heavy.player().unwrap().effective_speed(&reg);
    let dodge_naked = heavy.player().unwrap().skill_value(SkillKind::Dodge, &reg);

    let cuirass_id = heavy.next_item_id;
    heavy.next_item_id += 1;
    let cuirass = reg.instantiate_armour(cuirass_id, "steel_cuirass", None).unwrap();
    heavy.actors[0].inventory.auto_place_item(cuirass, &reg).unwrap();
    let evs = step_action(
        &mut heavy,
        &reg,
        PlayerAction::EquipItemToSlot {
            item_id: cuirass_id,
            target_slot: None,
        },
    );
    assert!(evs
        .iter()
        .any(|e| matches!(e, GameEvent::ItemEquipped { instance_id, .. } if *instance_id == cuirass_id)));

    let speed_untrained = heavy.player().unwrap().effective_speed(&reg);
    let dodge_plate = heavy.player().unwrap().skill_value(SkillKind::Dodge, &reg);
    assert!(speed_untrained < speed_naked);
    assert_eq!(
        dodge_plate,
        dodge_naked.saturating_sub(reg.progression.dodge_plate_penalty as u32)
    );

    heavy.actors[0].set_skill_level(SkillKind::BlockArmour, 85);
    let speed_trained = heavy.player().unwrap().effective_speed(&reg);
    assert!(speed_trained > speed_untrained);

    // 4. Dodge deterministically reduces graze damage (and cleanly evades at >= 65 effective Dodge)
    let weapon = reg.weapons.get("arming_sword").unwrap();
    let mut attacker = d_state.actors[0].clone();
    attacker.set_skill_level(SkillKind::Melee, 40);

    let mut def_low = d_state.actors[0].clone();
    def_low.set_skill_level(SkillKind::Dodge, 20);
    let mut def_mid = d_state.actors[0].clone();
    def_mid.set_skill_level(SkillKind::Dodge, 50);
    let mut def_high = d_state.actors[0].clone();
    def_high.set_skill_level(SkillKind::Dodge, 70);

    let mut rng1 = ChaCha8Rng::seed_from_u64(77);
    let mut rng2 = ChaCha8Rng::seed_from_u64(77);
    let mut rng3 = ChaCha8Rng::seed_from_u64(77);
    let o_low = resolve_attack_with_mult(
        &attacker,
        &mut def_low,
        weapon,
        None,
        None,
        false,
        DefenseResult::Open,
        None,
        0.5,
        &reg,
        &mut rng1,
    );
    let o_mid = resolve_attack_with_mult(
        &attacker,
        &mut def_mid,
        weapon,
        None,
        None,
        false,
        DefenseResult::Open,
        None,
        0.5,
        &reg,
        &mut rng2,
    );
    let o_high = resolve_attack_with_mult(
        &attacker,
        &mut def_high,
        weapon,
        None,
        None,
        false,
        DefenseResult::Open,
        None,
        0.5,
        &reg,
        &mut rng3,
    );
    assert!(
        o_mid.total_damage < o_low.total_damage,
        "Dodge 50 graze ({}) must deal less damage than Dodge 20 graze ({})",
        o_mid.total_damage,
        o_low.total_damage
    );
    assert_eq!(
        o_high.total_damage, 0,
        "Dodge 70 unarmoured must cleanly evade a graze"
    );

    // 5. Deterministic replay produces identical state_hash
    let mut r1 = GameState::new_dungeon_level1(42, &["arming_sword".to_string()], &reg).unwrap();
    let mut r2 = GameState::new_dungeon_level1(42, &["arming_sword".to_string()], &reg).unwrap();
    let actions = vec![
        PlayerAction::Move { dx: 0, dy: -1 },
        PlayerAction::Move { dx: 0, dy: -1 },
        PlayerAction::ToggleStealth,
        PlayerAction::Wait,
    ];
    for act in &actions {
        step_action(&mut r1, &reg, act.clone());
        step_action(&mut r2, &reg, act.clone());
    }
    assert_eq!(state_hash(&r1), state_hash(&r2));
}

#[test]
fn test_agent_level1_stealth_thief_completes_ironcrown_and_levels_up() {
    let reg = load_reg();
    for seed in [42u64, 108u64] {
        let mut state = GameState::new_dungeon_level1(
            seed,
            &["rondel_dagger".to_string(), "hunting_bow".to_string()],
            &reg,
        )
        .unwrap();
        assert_eq!(state.player().unwrap().character_level, 1);

        let has_picks = state
            .player()
            .unwrap()
            .inventory
            .iter_items()
            .any(|i| i.def_id() == "thief_lockpicks");
        if !has_picks {
            let iid = state.next_item_id;
            state.next_item_id += 1;
            let picks = reg.instantiate_by_id(iid, "thief_lockpicks", None).unwrap();
            state.actors[0].inventory.auto_place_item(picks, &reg).unwrap();
            step_action(
                &mut state,
                &reg,
                PlayerAction::EquipItemToSlot {
                    item_id: iid,
                    target_slot: None,
                },
            );
        }

        step_action(&mut state, &reg, PlayerAction::ToggleStealth);
        assert!(state.player().unwrap().stealth_active);

        // Hug the shadowed west courtyard flank to Postern Door #15 (DC 30)
        assert!(walk_toward(&mut state, &reg, (5, 58), 40, None));
        assert!(walk_toward(&mut state, &reg, (5, 44), 40, None));
        let pick15_evs = step_action(&mut state, &reg, PlayerAction::PickLock { door_id: Some(15) });
        assert!(
            !state.doors.get(&15).unwrap().locked,
            "Level 1 stealth agent should pick Postern Door #15 (eff stealth={}, {}, evs={pick15_evs:?})",
            state.player().unwrap().skill_value(SkillKind::Stealth, &reg),
            format_skills(&state, &reg)
        );
        step_action(&mut state, &reg, PlayerAction::ToggleDoor { door_id: Some(15) });

        assert!(walk_toward(&mut state, &reg, (3, 38), 30, None));
        assert!(walk_toward(&mut state, &reg, (3, 15), 50, None));

        let bow_id = state
            .player()
            .unwrap()
            .inventory
            .iter_items()
            .find(|i| i.def_id() == "hunting_bow")
            .map(|i| i.instance_id)
            .unwrap();
        step_action(
            &mut state,
            &reg,
            PlayerAction::EquipItemToSlot {
                item_id: bow_id,
                target_slot: None,
            },
        );
        let brazier_id = state
            .props
            .iter()
            .find(|p| p.extinguishable && p.x == 8 && p.y == 22)
            .expect("Cloister Brazier")
            .id;
        step_action(&mut state, &reg, PlayerAction::ShootProp { prop_id: brazier_id });

        let postern_guard_id = state
            .actors
            .iter()
            .find(|a| !a.is_player && a.is_alive() && a.footprint.x <= 14 && a.footprint.y <= 19)
            .expect("Postern Guard")
            .id;
        for _ in 0..14 {
            let g = state.actors.iter().find(|a| a.id == postern_guard_id).unwrap();
            if g.footprint.y >= 18 {
                break;
            }
            step_action(&mut state, &reg, PlayerAction::Wait);
        }

        assert!(walk_toward(&mut state, &reg, (13, 15), 30, None));
        step_action(&mut state, &reg, PlayerAction::PickLock { door_id: Some(6) });
        assert!(
            !state.doors.get(&6).unwrap().locked,
            "Level 1 stealth agent should pick Door #6 (eff stealth={}, {})",
            state.player().unwrap().skill_value(SkillKind::Stealth, &reg),
            format_skills(&state, &reg)
        );

        assert!(walk_toward(&mut state, &reg, (17, 15), 20, None));
        assert!(walk_toward(&mut state, &reg, (19, 7), 25, None));
        step_action(&mut state, &reg, PlayerAction::PickLock { door_id: Some(12) });
        assert!(
            !state.doors.get(&12).unwrap().locked,
            "Level 1 stealth agent should pick Door #12 (eff stealth={}, {})",
            state.player().unwrap().skill_value(SkillKind::Stealth, &reg),
            format_skills(&state, &reg)
        );

        assert!(walk_toward(&mut state, &reg, (19, 3), 20, None));
        assert!(walk_toward(&mut state, &reg, (26, 3), 20, None));
        step_action(&mut state, &reg, PlayerAction::PickupNearby);

        let p = state.player().unwrap();
        println!(
            "[Stealth Agent seed={seed}] victory={} hp={}/{} spotted={} {}",
            state.victory.is_some(),
            p.hp,
            p.max_hp,
            state.telemetry.times_spotted,
            format_skills(&state, &reg),
        );
        assert!(state.victory.is_some(), "Level 1 Stealth agent must complete Ironcrown Keep");
        assert!(p.is_alive());
        assert!(
            p.base_skill_level(SkillKind::Stealth) > reg.progression.starting_skill,
            "Stealth must increase during stealth run"
        );
        assert!(
            p.character_level >= 2,
            "Focused Level 1 Stealth agent must reach at least Level 2 (got {})",
            format_skills(&state, &reg)
        );
    }
}

#[test]
fn test_agent_level1_melee_heavy_armour_fighter_clears_ironcrown() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon_level1(42, &["arming_sword".to_string()], &reg).unwrap();
    assert_eq!(state.player().unwrap().character_level, 1);

    // Equip heavy armour (Mail Hauberk) + Heater Shield at Level 1 — no strength gate!
    let mail_id = state.next_item_id;
    state.next_item_id += 1;
    let mail = reg.instantiate_armour(mail_id, "mail_hauberk", None).unwrap();
    state.actors[0].inventory.auto_place_item(mail, &reg).unwrap();
    step_action(
        &mut state,
        &reg,
        PlayerAction::EquipItemToSlot {
            item_id: mail_id,
            target_slot: None,
        },
    );
    let shield_id = state.next_item_id;
    state.next_item_id += 1;
    let shield = reg.instantiate_by_id(shield_id, "heater_shield", None).unwrap();
    state.actors[0].inventory.auto_place_item(shield, &reg).unwrap();
    step_action(
        &mut state,
        &reg,
        PlayerAction::EquipItemToSlot {
            item_id: shield_id,
            target_slot: Some(PaperdollSlot::OffHand),
        },
    );
    for _ in 0..2 {
        let bid = state.next_item_id;
        state.next_item_id += 1;
        let b = reg.instantiate_by_id(bid, "linen_bandage", None).unwrap();
        state.actors[0].inventory.auto_place_item(b, &reg).unwrap();
    }

    let waypoints = [
        (28, 56),
        (28, 45),
        (28, 37),
        (28, 27),
        (28, 17),
        (28, 10),
        (26, 3),
    ];
    let mut wp_idx = 0usize;
    let mut total_turns = 0usize;

    while state.victory.is_none() && total_turns < 450 {
        total_turns += 1;
        if !state.player().unwrap().is_alive() {
            break;
        }
        if use_healing_if_needed(&mut state, &reg, 0.48) {
            continue;
        }

        let p_fp = state.player().unwrap().footprint;
        let p_id = state.player().unwrap().id;
        let nearest_hostile = state
            .actors
            .iter()
            .filter(|a| {
                a.is_alive()
                    && !a.is_player
                    && a.disposition == Disposition::Hostile
                    && a.ai_archetype != AiArchetype::FriendlyNpc
                    && a.footprint.edge_distance(p_fp) <= 8
                    && (a.alert_state == AlertState::Alerted
                        || rpg_core::fov::has_line_of_sight(&state.grid, p_fp, a.footprint))
            })
            .min_by_key(|a| a.footprint.edge_distance(p_fp))
            .map(|a| (a.id, a.footprint, a.footprint.edge_distance(p_fp)));

        if let Some((tid, tfp, dist)) = nearest_hostile {
            if state.player().unwrap().is_prone {
                step_action(&mut state, &reg, PlayerAction::Move { dx: 0, dy: -1 });
                continue;
            }
            let danger = enemy_telegraph_tiles(&state, p_id);
            let in_telegraph = p_fp.tiles().iter().any(|pt| danger.contains(pt));
            let in_crushing = state.actors.iter().any(|a| {
                a.is_alive()
                    && !a.is_player
                    && a.telegraph.as_ref().is_some_and(|t| {
                        t.is_crushing(&reg)
                            && t.target_tiles.iter().any(|&(tx, ty)| p_fp.contains(tx, ty))
                    })
            });
            if in_telegraph {
                let wait_prev = rpg_core::preview_action(&state, &reg, &PlayerAction::Wait);
                if wait_prev.player_parried && wait_prev.player_hp_loss == 0 {
                    step_action(&mut state, &reg, PlayerAction::Wait);
                    continue;
                }
                let hp_ratio =
                    state.player().unwrap().hp as f32 / state.player().unwrap().max_hp.max(1) as f32;
                if in_crushing || wait_prev.player_guard_crushed || hp_ratio < 0.60 {
                    // Prefer a preview-verified 0-damage 1-step or 2-tile Dive out of Crushing slams
                    let dirs8 = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, 1), (1, -1), (-1, -1)];
                    let mut best_evade: Option<(PlayerAction, i32)> = None;
                    for (dx, dy) in dirs8 {
                        let act = PlayerAction::Move { dx, dy };
                        let pr = rpg_core::preview_action(&state, &reg, &act);
                        if pr.player_dest != pr.player_from
                            && best_evade.as_ref().is_none_or(|b| pr.player_hp_loss < b.1)
                        {
                            best_evade = Some((act, pr.player_hp_loss));
                            if pr.player_hp_loss == 0 {
                                break;
                            }
                        }
                    }
                    if best_evade.as_ref().is_none_or(|b| b.1 > 0) {
                        for (dx, dy) in dirs8 {
                            let act = PlayerAction::Dive { dx: dx * 2, dy: dy * 2 };
                            let pr = rpg_core::preview_action(&state, &reg, &act);
                            if pr.player_dest != pr.player_from
                                && best_evade.as_ref().is_none_or(|b| pr.player_hp_loss < b.1)
                            {
                                best_evade = Some((act, pr.player_hp_loss));
                                if pr.player_hp_loss == 0 {
                                    break;
                                }
                            }
                        }
                    }
                    if let Some((act, loss)) = best_evade {
                        if in_crushing || wait_prev.player_guard_crushed || loss < wait_prev.player_hp_loss {
                            step_action(&mut state, &reg, act);
                            continue;
                        }
                    }
                }
                step_action(&mut state, &reg, PlayerAction::Wait);
                continue;
            }
            if state.player().unwrap().stamina < 12 {
                step_action(&mut state, &reg, PlayerAction::Wait);
                continue;
            }
            let reach = state.player().unwrap().weapon_reach(&reg);
            if dist <= reach {
                step_action(&mut state, &reg, PlayerAction::Attack { target_id: tid });
            } else {
                walk_toward(&mut state, &reg, (tfp.x, tfp.y), 1, None);
            }
            continue;
        }

        if wp_idx < waypoints.len() {
            let goal = waypoints[wp_idx];
            if (p_fp.x, p_fp.y) == goal {
                wp_idx += 1;
                continue;
            }
            if let Some(did) = adjacent_closed_door(&state, p_fp, true) {
                step_action(&mut state, &reg, PlayerAction::SmashDoor { door_id: Some(did) });
                continue;
            }
            walk_toward(&mut state, &reg, goal, 1, Some(7));
        } else {
            step_action(&mut state, &reg, PlayerAction::PickupNearby);
            break;
        }
    }

    if state.victory.is_none() && state.player().unwrap().is_alive() {
        step_action(&mut state, &reg, PlayerAction::PickupNearby);
    }

    let p = state.player().unwrap();
    println!(
        "[Melee+BlockArmour Agent] victory={} turns={} hp={}/{} kills={} {}",
        state.victory.is_some(),
        total_turns,
        p.hp,
        p.max_hp,
        state.telemetry.enemies_killed,
        format_skills(&state, &reg),
    );
    assert!(
        state.victory.is_some(),
        "Level 1 Melee+BlockArmour agent must clear Ironcrown Keep (hp={}/{}, pos={:?}, {})",
        p.hp,
        p.max_hp,
        p.footprint,
        format_skills(&state, &reg)
    );
    assert!(p.is_alive());
    assert!(p.base_skill_level(SkillKind::Melee) > reg.progression.starting_skill);
    assert!(p.base_skill_level(SkillKind::BlockArmour) > reg.progression.starting_skill);
    assert!(
        p.character_level >= 2,
        "Focused Level 1 Melee+BlockArmour agent must reach at least Level 2 (got {})",
        format_skills(&state, &reg)
    );
}

#[test]
fn test_agent_level1_ranged_dodge_skirmisher_clears_ironcrown() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon_level1(
        42,
        &["hunting_bow".to_string(), "arming_sword".to_string()],
        &reg,
    )
    .unwrap();
    assert_eq!(state.player().unwrap().character_level, 1);

    let bow_id = state
        .player()
        .unwrap()
        .inventory
        .iter_items()
        .find(|i| i.def_id() == "hunting_bow")
        .map(|i| i.instance_id);
    if let Some(bow_id) = bow_id {
        step_action(
            &mut state,
            &reg,
            PlayerAction::EquipItemToSlot {
                item_id: bow_id,
                target_slot: Some(PaperdollSlot::MainHand),
            },
        );
    }
    for _ in 0..2 {
        let aid = state.next_item_id;
        state.next_item_id += 1;
        let arrows = reg.instantiate_by_id(aid, "iron_arrows", None).unwrap();
        state.actors[0].inventory.auto_place_item(arrows, &reg).unwrap();
    }
    for _ in 0..2 {
        let bid = state.next_item_id;
        state.next_item_id += 1;
        let b = reg.instantiate_by_id(bid, "linen_bandage", None).unwrap();
        state.actors[0].inventory.auto_place_item(b, &reg).unwrap();
    }

    let waypoints = [
        (28, 56),
        (28, 45),
        (28, 37),
        (28, 27),
        (28, 17),
        (28, 10),
        (26, 3),
    ];
    let mut wp_idx = 0usize;
    let mut total_turns = 0usize;

    while state.victory.is_none() && total_turns < 450 {
        total_turns += 1;
        if !state.player().unwrap().is_alive() {
            break;
        }
        if use_healing_if_needed(&mut state, &reg, 0.50) {
            continue;
        }
        if state.can_player_rest()
            && state.player().unwrap().hp * 10 < state.player().unwrap().max_hp * 7
        {
            step_action(&mut state, &reg, PlayerAction::Rest);
            continue;
        }

        if let Some((dx, dy)) = find_safe_sidestep(&state) {
            step_action(&mut state, &reg, PlayerAction::Move { dx, dy });
            continue;
        }

        let p_fp = state.player().unwrap().footprint;
        let nearest_hostile = state
            .actors
            .iter()
            .filter(|a| {
                a.is_alive()
                    && !a.is_player
                    && a.disposition == Disposition::Hostile
                    && a.ai_archetype != AiArchetype::FriendlyNpc
                    && a.footprint.edge_distance(p_fp) <= 10
                    && rpg_core::fov::has_line_of_sight(&state.grid, p_fp, a.footprint)
            })
            .min_by_key(|a| a.footprint.edge_distance(p_fp))
            .map(|a| (a.id, a.footprint, a.footprint.edge_distance(p_fp)));

        if let Some((tid, tfp, dist)) = nearest_hostile {
            // Re-equip bow if we swapped to sword to smash a door
            let bow_equipped = state
                .player()
                .unwrap()
                .equipment
                .main_hand
                .as_ref()
                .is_some_and(|w| w.def_id() == "hunting_bow");
            if !bow_equipped {
                let bid = state
                    .player()
                    .unwrap()
                    .inventory
                    .iter_items()
                    .find(|i| i.def_id() == "hunting_bow")
                    .map(|i| i.instance_id);
                if let Some(bid) = bid {
                    step_action(
                        &mut state,
                        &reg,
                        PlayerAction::EquipItemToSlot {
                            item_id: bid,
                            target_slot: Some(PaperdollSlot::MainHand),
                        },
                    );
                    continue;
                }
            }
            let has_arrows = state.player().unwrap().ammo_count_for_type("arrow", &reg) > 0;
            if has_arrows && dist <= 10 {
                if dist <= 1 {
                    let dx = (p_fp.x - tfp.x).signum();
                    let dy = (p_fp.y - tfp.y).signum();
                    let mut retreated = false;
                    for (rx, ry) in [(dx, dy), (0, dy), (dx, 0), (0, 1)] {
                        if rx == 0 && ry == 0 {
                            continue;
                        }
                        let retreat_fp = p_fp.shifted(rx, ry);
                        if state.grid.can_place_footprint(retreat_fp)
                            && state.is_footprint_free(retreat_fp, Some(state.actors[0].id))
                        {
                            step_action(&mut state, &reg, PlayerAction::Move { dx: rx, dy: ry });
                            retreated = true;
                            break;
                        }
                    }
                    if retreated {
                        continue;
                    }
                }
                let evs = step_action(&mut state, &reg, PlayerAction::Attack { target_id: tid });
                let shot_blocked = evs.iter().any(|e| matches!(e, GameEvent::Error { .. } | GameEvent::Info { .. }));
                if shot_blocked {
                    walk_toward(&mut state, &reg, (tfp.x, tfp.y), 1, None);
                }
                continue;
            } else if !has_arrows {
                // Out of arrows: swap to sidearm sword and finish in melee
                let sw_id = state
                    .player()
                    .unwrap()
                    .inventory
                    .iter_items()
                    .find(|i| i.def_id() == "arming_sword")
                    .map(|i| i.instance_id);
                if let Some(sw_id) = sw_id {
                    step_action(
                        &mut state,
                        &reg,
                        PlayerAction::EquipItemToSlot {
                            item_id: sw_id,
                            target_slot: Some(PaperdollSlot::MainHand),
                        },
                    );
                }
                if dist <= 1 {
                    step_action(&mut state, &reg, PlayerAction::Attack { target_id: tid });
                } else {
                    walk_toward(&mut state, &reg, (tfp.x, tfp.y), 1, None);
                }
                continue;
            }
        }

        if wp_idx < waypoints.len() {
            let goal = waypoints[wp_idx];
            if (p_fp.x, p_fp.y) == goal {
                wp_idx += 1;
                continue;
            }
            if let Some(did) = adjacent_closed_door(&state, p_fp, true) {
                let sw_id = state
                    .player()
                    .unwrap()
                    .inventory
                    .iter_items()
                    .find(|i| i.def_id() == "arming_sword")
                    .map(|i| i.instance_id);
                if let Some(sw_id) = sw_id {
                    step_action(
                        &mut state,
                        &reg,
                        PlayerAction::EquipItemToSlot {
                            item_id: sw_id,
                            target_slot: Some(PaperdollSlot::MainHand),
                        },
                    );
                }
                step_action(&mut state, &reg, PlayerAction::SmashDoor { door_id: Some(did) });
                continue;
            }
            walk_toward(&mut state, &reg, goal, 1, Some(9));
        } else {
            step_action(&mut state, &reg, PlayerAction::PickupNearby);
            break;
        }
    }

    if state.victory.is_none() && state.player().unwrap().is_alive() {
        step_action(&mut state, &reg, PlayerAction::PickupNearby);
    }

    let p = state.player().unwrap();
    println!(
        "[Ranged+Dodge Agent] victory={} turns={} hp={}/{} kills={} {}",
        state.victory.is_some(),
        total_turns,
        p.hp,
        p.max_hp,
        state.telemetry.enemies_killed,
        format_skills(&state, &reg),
    );
    assert!(
        state.victory.is_some(),
        "Level 1 Ranged+Dodge agent must clear Ironcrown Keep (hp={}/{}, pos={:?}, {})",
        p.hp,
        p.max_hp,
        p.footprint,
        format_skills(&state, &reg)
    );
    assert!(p.is_alive());
    assert!(p.base_skill_level(SkillKind::Ranged) > reg.progression.starting_skill);
    assert!(
        p.character_level >= 2,
        "Focused Level 1 Ranged+Dodge agent must reach at least Level 2 (got {})",
        format_skills(&state, &reg)
    );
}

#[test]
fn test_agent_level1_persuasion_diplomat_village_to_ironcrown() {
    let reg = load_reg();
    let mut state = GameState::new_village_level1(42, &[], &reg).unwrap();
    assert_eq!(state.player().unwrap().character_level, 1);

    // 1. Visit Shopkeeper Greta in Village and buy a Persuasion accessory (data-driven lookup)
    let shop_id = state
        .actors
        .iter()
        .find(|a| a.role == "npc_shopkeeper")
        .unwrap()
        .id;
    let shop_fp = state.actors.iter().find(|a| a.id == shop_id).unwrap().footprint;
    let shop_spot = find_free_2x2_near(&state, shop_fp, 3);
    assert!(walk_toward(&mut state, &reg, (shop_spot.x, shop_spot.y), 120, None));

    let (persuasion_item_id, item_price) = merchant_catalog_items(&state, shop_id)
        .into_iter()
        .find(|(it, _)| {
            reg.accessories
                .get(it.def_id())
                .is_some_and(|a| a.persuasion_bonus > 0)
        })
        .map(|(it, _)| (it.instance_id, it.base_value(&reg)))
        .expect("procedural village shop must stock a persuasion accessory");

    // Pacifist diplomat sells their starting weapon / unused gear if needed to afford the Persuasion accessory
    if state.player().unwrap().gold < item_price + 15 {
        let weapon_to_sell = state
            .player()
            .unwrap()
            .equipment
            .main_hand
            .as_ref()
            .map(|w| w.instance_id);
        if let Some(wid) = weapon_to_sell {
            step_action(
                &mut state,
                &reg,
                PlayerAction::UnequipSlotToGrid {
                    source_slot: PaperdollSlot::MainHand,
                    to_x: None,
                    to_y: None,
                },
            );
            step_action(
                &mut state,
                &reg,
                PlayerAction::SellItem {
                    merchant_id: shop_id,
                    item_id: wid,
                },
            );
        }
        // Sell starting backpack items if still short
        let pack_ids: Vec<u64> = state
            .player()
            .unwrap()
            .inventory
            .iter_items()
            .map(|i| i.instance_id)
            .collect();
        for iid in pack_ids {
            if state.player().unwrap().gold >= item_price + 15 {
                break;
            }
            step_action(
                &mut state,
                &reg,
                PlayerAction::SellItem {
                    merchant_id: shop_id,
                    item_id: iid,
                },
            );
        }
    }

    let buy_evs = step_action(
        &mut state,
        &reg,
        PlayerAction::BuyItem {
            merchant_id: shop_id,
            item_id: persuasion_item_id,
        },
    );
    assert!(
        buy_evs.iter().any(|e| matches!(e, GameEvent::ItemBought { .. })),
        "Diplomat must successfully buy Persuasion accessory (gold={}, price={item_price}, evs={buy_evs:?})",
        state.player().unwrap().gold
    );
    step_action(
        &mut state,
        &reg,
        PlayerAction::EquipItemToSlot {
            item_id: persuasion_item_id,
            target_slot: None,
        },
    );

    // 2. Talk to Reeve Aldric & negotiate the Ironcrown contract
    let qg_id = state
        .actors
        .iter()
        .find(|a| a.role == "npc_quest_giver")
        .unwrap()
        .id;
    let qg_fp = state.actors.iter().find(|a| a.id == qg_id).unwrap().footprint;
    let qg_spot = find_free_2x2_near(&state, qg_fp, 2);
    assert!(
        walk_toward(&mut state, &reg, (qg_spot.x, qg_spot.y), 120, None),
        "failed to reach qg_spot={qg_spot:?}, player={:?}, npcs={:?}, last_evs={:?}",
        state.player().unwrap().footprint,
        state.actors.iter().filter(|a| !a.is_player).map(|a| (&a.name, a.footprint)).collect::<Vec<_>>(),
        &state.event_history[state.event_history.len().saturating_sub(5)..]
    );
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: qg_id });
    let qg_choices: Vec<String> = state
        .visible_choices_for_active_dialogue(&reg)
        .into_iter()
        .map(|c| c.id.clone())
        .collect();
    let best_bounty = if qg_choices.contains(&"accept_max_bounty".to_string()) {
        "accept_max_bounty"
    } else if qg_choices.contains(&"accept_high_bounty".to_string()) {
        "accept_high_bounty"
    } else {
        "accept_standard"
    };
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: best_bounty.into(),
        },
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);
    // Ask Reeve Aldric for the Oakhaven Letter of Transit so Gatehouse Warden can be parleyed
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: qg_id });
    if state
        .visible_choices_for_active_dialogue(&reg)
        .iter()
        .any(|c| c.id == "active_ask_transit")
    {
        step_action(
            &mut state,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: "active_ask_transit".into(),
            },
        );
    }
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // 3. Walk to the south bridgehead (state.default_spawn), then step onto Ashwater Bridge;
    //    when Toll-Sergeant Dren halts the diplomat, flash Mayor Aldric's Transit Letter,
    //    then cross onto the Overworld Map and travel to Ironcrown Keep.
    let bridgehead = state.default_spawn;
    let _ = walk_toward(&mut state, &reg, bridgehead, 150, None);
    for _ in 0..20 {
        if state.overworld_active {
            break;
        }
        if state.active_dialogue.is_some() {
            step_action(
                &mut state,
                &reg,
                PlayerAction::DialogueReply {
                    choice_id: "toll_persuade_transit".into(),
                },
            );
            step_action(&mut state, &reg, PlayerAction::CloseDialogue);
            continue;
        }
        step_action(&mut state, &reg, PlayerAction::Move { dx: 0, dy: -1 });
    }
    assert!(
        state.overworld_active,
        "Crossing Ashwater Bridge should open Overworld Map (flags={:?}, p_fp={:?})",
        state.world_flags,
        state.player().map(|p| p.footprint)
    );
    step_action(
        &mut state,
        &reg,
        PlayerAction::TravelOverworld {
            destination_id: "ironcrown_keep".into(),
        },
    );
    assert_eq!(state.zone_id, ZoneId::Dungeon);

    // 4. Parley Gatehouse Warden
    let warden_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_gatekeeper")
        .unwrap()
        .id;
    let w_fp = state.actors.iter().find(|a| a.id == warden_id).unwrap().footprint;
    let w_spot = find_free_2x2_near(&state, w_fp, 2);
    assert!(walk_toward(&mut state, &reg, (w_spot.x, w_spot.y), 60, None));
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: warden_id });
    if state.active_dialogue.is_some() {
        let choices: Vec<String> = state
            .visible_choices_for_active_dialogue(&reg)
            .into_iter()
            .map(|c| c.id.clone())
            .collect();
        if let Some(c) = choices
            .iter()
            .find(|id| id.contains("persuade") || id.contains("parley") || id.contains("pass"))
        {
            step_action(
                &mut state,
                &reg,
                PlayerAction::DialogueReply {
                    choice_id: c.clone(),
                },
            );
        }
        step_action(&mut state, &reg, PlayerAction::CloseDialogue);
    }

    // 5. Talk to Brother Corvus to learn BOTH watchword and Varek's oath
    let hermit_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_hermit")
        .unwrap()
        .id;
    let h_fp = state.actors.iter().find(|a| a.id == hermit_id).unwrap().footprint;
    let h_spot = find_free_2x2_near(&state, h_fp, 2);
    assert!(walk_toward(&mut state, &reg, (h_spot.x, h_spot.y), 60, None));
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: hermit_id });
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "ask_boss_secret".into(),
        },
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: hermit_id });
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "ask_watchword_again".into(),
        },
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // 6. Open Door #1 and parley Ironcrown Sentry with watchword leverage
    assert!(walk_toward(&mut state, &reg, (28, 45), 30, None));
    step_action(&mut state, &reg, PlayerAction::ToggleDoor { door_id: Some(1) });
    assert!(walk_toward(&mut state, &reg, (28, 41), 20, None));
    let sentry_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_sentry")
        .unwrap()
        .id;
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: sentry_id });
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: "sentry_persuade_watchword".into(),
        },
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    // 7. Enter East Tribute Chamber via Door #4 and parley Quartermaster Hark as soon as in range/LOS
    assert!(walk_toward(&mut state, &reg, (41, 38), 40, None));
    step_action(&mut state, &reg, PlayerAction::ToggleDoor { door_id: Some(4) });
    let hark_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_quartermaster")
        .unwrap()
        .id;
    for _ in 0..30 {
        let hfp = state.actors.iter().find(|a| a.id == hark_id).unwrap().footprint;
        let pfp = state.player().unwrap().footprint;
        if pfp.edge_distance(hfp) <= 6 && rpg_core::fov::has_line_of_sight(&state.grid, pfp, hfp) {
            break;
        }
        walk_toward(&mut state, &reg, (46, 33), 1, None);
    }
    let hark_talk_evs = step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: hark_id });
    let hark_choices: Vec<String> = state
        .visible_choices_for_active_dialogue(&reg)
        .into_iter()
        .map(|c| c.id.clone())
        .collect();
    if let Some(c) = hark_choices
        .iter()
        .find(|id| *id == "hark_persuade_watchword")
        .or_else(|| hark_choices.iter().find(|id| id.contains("persuade")))
    {
        step_action(
            &mut state,
            &reg,
            PlayerAction::DialogueReply {
                choice_id: c.clone(),
            },
        );
    }
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);
    assert!(
        state.world_flags.contains("tribute_ledger"),
        "Hark must grant Tribute Ledger and unlock Door #8 (eff persuasion={}, {}, choices={hark_choices:?}, talk_evs={hark_talk_evs:?})",
        state.player().unwrap().skill_value(SkillKind::Persuasion, &reg),
        format_skills(&state, &reg)
    );

    // 8. Enter Throne Room via unlocked Door #8 and parley Warlord Varek with oath + ledger leverage
    assert!(walk_toward(&mut state, &reg, (43, 15), 50, None));
    assert!(walk_toward(&mut state, &reg, (35, 15), 30, None));
    let varek_id = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_warlord")
        .unwrap()
        .id;
    step_action(&mut state, &reg, PlayerAction::TalkTo { target_id: varek_id });
    let v_choices: Vec<String> = state
        .visible_choices_for_active_dialogue(&reg)
        .into_iter()
        .map(|c| c.id.clone())
        .collect();
    let v_choice = v_choices
        .iter()
        .find(|id| *id == "varek_present_ledger")
        .or_else(|| v_choices.iter().find(|id| *id == "varek_invoke_oath"))
        .or_else(|| v_choices.iter().find(|id| *id == "varek_bluff"))
        .cloned()
        .expect("Varek parley choice");
    step_action(
        &mut state,
        &reg,
        PlayerAction::DialogueReply {
            choice_id: v_choice,
        },
    );
    step_action(&mut state, &reg, PlayerAction::CloseDialogue);

    assert!(walk_toward(&mut state, &reg, (28, 7), 40, None));
    assert!(walk_toward(&mut state, &reg, (26, 3), 40, None));
    step_action(&mut state, &reg, PlayerAction::PickupNearby);

    let p = state.player().unwrap();
    let has_seal = p
        .inventory
        .iter_items()
        .any(|i| i.def_id() == "ironcrown_seal");
    let varek_pacified = state
        .actors
        .iter()
        .find(|a| a.role == "dungeon_warlord")
        .is_some_and(|a| a.disposition == Disposition::Pacified);
    println!(
        "[Persuasion Diplomat Agent] has_seal={has_seal} varek_pacified={varek_pacified} hp={}/{} kills={} persuasions={} {}",
        p.hp,
        p.max_hp,
        state.telemetry.enemies_killed,
        state.telemetry.persuasions_succeeded,
        format_skills(&state, &reg),
    );
    assert!(
        has_seal && varek_pacified,
        "Level 1 Persuasion diplomat must pacify Warlord Varek and claim the Ironcrown Seal (has_seal={has_seal}, varek_pacified={varek_pacified}, persuasion={}, {})",
        p.skill_value(SkillKind::Persuasion, &reg),
        format_skills(&state, &reg)
    );
    assert_eq!(
        state.telemetry.enemies_killed, 0,
        "Diplomat route must have 0 kills"
    );
    assert!(p.base_skill_level(SkillKind::Persuasion) > reg.progression.starting_skill);
    assert!(
        p.character_level >= 2,
        "Focused Level 1 Persuasion diplomat must reach at least Level 2 (got {})",
        format_skills(&state, &reg)
    );
}
