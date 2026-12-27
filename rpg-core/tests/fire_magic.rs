use std::path::Path;

use rpg_core::fov::has_line_of_sight;
use rpg_core::grid::{Footprint, TileKind, TileSurface};
use rpg_core::{
    preview_action, state_hash, step_action, ContentRegistry, Disposition, GameEvent, GameState,
    PlayerAction, SkillKind,
};

fn load_reg() -> ContentRegistry {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let data_dir = manifest_dir.parent().unwrap().join("data");
    ContentRegistry::load_from_dir(&data_dir).expect("data/*.toml should load cleanly")
}

#[test]
fn test_arcane_pyromancer_starting_archetype_and_zero_empty_room_xp() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg)
        .expect("arcane_pyromancer dungeon should build");
    assert_eq!(state.archetype_id, "arcane_pyromancer");
    let p = state.player().unwrap();
    assert_eq!(p.base_max_hp, 68);
    assert_eq!(p.base_skill_level(SkillKind::Arcane), 25);
    assert_eq!(p.base_skill_level(SkillKind::Melee), 10);
    assert_eq!(p.base_skill_level(SkillKind::BlockArmour), 8);
    assert!(p.equipment.main_hand.is_none(), "pyromancer starts without martial blade");
    assert!(p.equipment.off_hand.is_none(), "pyromancer starts without shield");
    assert!(p.known_spells.contains(&"flame_cone".to_string()));
    assert!(p.known_spells.contains(&"fire_rift".to_string()));
    assert_eq!(p.safe_containment_tier(&reg), 2);

    // Village start also works with arcane_pyromancer
    let vstate = GameState::new_village_with_archetype(42, Some("arcane_pyromancer"), &reg)
        .expect("arcane_pyromancer village should build");
    assert_eq!(vstate.archetype_id, "arcane_pyromancer");
    assert_eq!(vstate.player().unwrap().base_skill_level(SkillKind::Arcane), 25);

    // Anti-cheese: casting into an empty safe room grants 0 Arcane XP
    let xp_before = state.player().unwrap().skills.get(&SkillKind::Arcane).unwrap().xp;
    let pfp = state.player().unwrap().footprint;
    step_action(
        &mut state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "flame_cone".into(),
            target_x: pfp.x,
            target_y: pfp.y - 3,
        },
    );
    step_action(&mut state, &reg, PlayerAction::ReleaseSpell);
    let xp_after = state.player().unwrap().skills.get(&SkillKind::Arcane).unwrap().xp;
    assert_eq!(xp_after, xp_before, "empty-room casts must not award Arcane XP");
}

#[test]
fn test_open_feed_release_scaling_and_cancel() {
    let reg = load_reg();
    let mut base = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg).unwrap();
    // Raise Arcane skill so Tiers 1..=4 are all safe for clean scaling comparison
    base.actors[0].set_skill_level(SkillKind::Arcane, 85);

    let pfp = base.player().unwrap().footprint;
    let (tx, ty) = (pfp.x, pfp.y - 3);

    // Stance lock & Cancel test
    let mut cancel_state = base.clone();
    let ev_open = step_action(
        &mut cancel_state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "fire_rift".into(),
            target_x: tx,
            target_y: ty,
        },
    );
    assert!(ev_open.iter().any(|e| matches!(e, GameEvent::SpellOpened { tier: 1, .. })));
    assert!(cancel_state.player().unwrap().channeling.is_some());
    assert!(
        cancel_state.player().unwrap().channeling_light_radius(&reg) > 4.0,
        "open rift must emit bright dynamic light"
    );

    // Moving while channeling is blocked by stance lock
    let tick_locked = cancel_state.world_tick;
    let ev_move = step_action(&mut cancel_state, &reg, PlayerAction::Move { dx: 1, dy: 0 });
    assert_eq!(cancel_state.world_tick, tick_locked);
    assert!(ev_move.iter().any(|e| matches!(e, GameEvent::Info { message, .. } if message.contains("channeling"))));

    // Cancel closes the rift safely without firing
    let ev_cancel = step_action(&mut cancel_state, &reg, PlayerAction::CancelSpell);
    assert!(ev_cancel.iter().any(|e| matches!(e, GameEvent::SpellCanceled { tier: 1, .. })));
    assert!(cancel_state.player().unwrap().channeling.is_none());
    assert!(cancel_state.tile_hazards.is_empty());

    // Compare Tier 1 vs Tier 2 vs Tier 3 vs Tier 4 blast area & damage scaling for both spells
    for spell_id in ["flame_cone", "fire_rift"] {
        let mut prev_tiles = 0usize;
        let mut prev_dmg = 0i32;
        for target_tier in 1..=4u8 {
            let mut s = base.clone();
            let t0 = s.world_tick;
            step_action(
                &mut s,
                &reg,
                PlayerAction::OpenSpell {
                    spell_id: spell_id.into(),
                    target_x: tx,
                    target_y: ty,
                },
            );
            assert!(s.world_tick > t0, "opening rift must advance world ticks");
            for _ in 1..target_tier {
                let tb = s.world_tick;
                step_action(&mut s, &reg, PlayerAction::FeedSpell);
                assert!(s.world_tick > tb, "feeding rift must advance world ticks");
            }
            let prev = preview_action(&s, &reg, &PlayerAction::ReleaseSpell);
            let evs = step_action(&mut s, &reg, PlayerAction::ReleaseSpell);
            let released = evs.iter().find_map(|e| match e {
                GameEvent::SpellReleased {
                    tier,
                    affected_tiles,
                    ..
                } => Some((*tier, affected_tiles.len())),
                _ => None,
            });
            let (tier, tile_count) = released.expect("SpellReleased event must fire");
            assert_eq!(tier, target_tier);
            assert!(
                tile_count >= prev_tiles && (target_tier == 1 || tile_count > prev_tiles),
                "{spell_id} T{target_tier} tile_count ({tile_count}) should expand past T{} ({prev_tiles})",
                target_tier - 1
            );
            assert!(
                prev.spell_direct_damage > prev_dmg,
                "{spell_id} T{target_tier} damage ({}) should exceed previous ({prev_dmg})",
                prev.spell_direct_damage
            );
            prev_tiles = tile_count;
            prev_dmg = prev.spell_direct_damage;
        }
    }
}

#[test]
fn test_containment_heat_backlash_and_heavy_armour_interference() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg).unwrap();
    let pfp = state.player().unwrap().footprint;
    assert_eq!(state.player().unwrap().safe_containment_tier(&reg), 2);

    // Open T1 & Feed to T2 (safe ceiling): 0 backlash
    step_action(
        &mut state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "fire_rift".into(),
            target_x: pfp.x,
            target_y: pfp.y - 3,
        },
    );
    let hp_t1 = state.player().unwrap().hp;
    let ev_t2 = step_action(&mut state, &reg, PlayerAction::FeedSpell);
    assert!(ev_t2.iter().any(|e| matches!(
        e,
        GameEvent::SpellFed {
            tier: 2,
            overchanneling: false,
            backlash_damage: 0,
            ..
        }
    )));
    assert_eq!(state.player().unwrap().hp, hp_t1);

    // Feed to T3 (Overchanneling!): exact Heat Backlash self-burn + ignites caster's feet!
    let ev_t3 = step_action(&mut state, &reg, PlayerAction::FeedSpell);
    let fed_t3 = ev_t3.iter().find_map(|e| match e {
        GameEvent::SpellFed {
            tier: 3,
            overchanneling,
            backlash_damage,
            backlash_stamina,
            ..
        } => Some((*overchanneling, *backlash_damage, *backlash_stamina)),
        _ => None,
    });
    let (over, bdmg, bstm) = fed_t3.expect("T3 SpellFed must emit");
    assert!(over, "Tier 3 must be overchanneling at Arcane 25");
    assert_eq!(bdmg, reg.magic.containment.backlash_damage_per_excess_tier);
    assert_eq!(bstm, reg.magic.containment.backlash_stamina_per_excess_tier);
    assert_eq!(state.player().unwrap().hp, hp_t1 - bdmg);
    assert!(
        pfp.tiles().iter().all(|&(tx, ty)| state.tile_hazards.contains_key(&(tx, ty))),
        "Heat Backlash must ignite floor tiles under caster's feet"
    );

    // Equipping heavy plate armour lowers safe containment tier via arcane_interference
    let mut armoured = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg).unwrap();
    let cuirass = reg.instantiate_armour(99999, "steel_cuirass", None).unwrap();
    let _ = armoured.actors[0].equipment.equip_item(cuirass, None, &reg).unwrap();
    assert!(armoured.actors[0].equipment.arcane_interference(&reg) > 0.0);
    assert!(
        armoured.actors[0].safe_containment_tier(&reg) < 2,
        "heavy plate arcane_interference must reduce safe containment ceiling"
    );
}

#[test]
fn test_interrupt_detonation_when_hit_while_overchanneling() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg).unwrap();
    let pfp = state.player().unwrap().footprint;

    // Move an existing hostile skirmisher right next to the player and alert them
    let enemy_idx = state
        .actors
        .iter()
        .position(|a| !a.is_player && a.is_alive() && a.disposition == Disposition::Hostile && a.footprint.w == 2)
        .expect("dungeon must have a 2x2 hostile");
    let enemy_id = state.actors[enemy_idx].id;
    state.actors[enemy_idx].footprint = Footprint::new(pfp.x + 2, pfp.y, 2, 2);
    state.actors[enemy_idx].alert_state = rpg_core::AlertState::Alerted;
    state.actors[enemy_idx].hp = 80;
    state.actors[enemy_idx].max_hp = 80;
    state.actors[enemy_idx].next_act_tick = state.world_tick;

    // Put player directly into overchanneling T3 (safe ceiling = 2) with plenty of HP to survive the hit + detonation
    state.actors[0].hp = 200;
    state.actors[0].max_hp = 200;
    state.actors[0].stamina = 200;
    state.actors[0].max_stamina = 200;
    step_action(
        &mut state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "fire_rift".into(),
            target_x: pfp.x,
            target_y: pfp.y - 4,
        },
    );
    // Feed until overchanneling T3 and enemy lands a strike -> Interrupt Detonation!
    let mut detonated = false;
    let enemy_hp_before = state.actors.iter().find(|a| a.id == enemy_id).unwrap().hp;
    for _ in 0..4 {
        if state.player().unwrap().channeling.is_none() {
            break;
        }
        let evs = step_action(&mut state, &reg, PlayerAction::FeedSpell);
        if evs.iter().any(|e| {
            matches!(
                e,
                GameEvent::SpellDetonated {
                    reason,
                    self_damage,
                    hits,
                    ..
                } if reason == "interrupt" && *self_damage > 0 && *hits >= 1
            )
        }) {
            detonated = true;
            break;
        }
    }
    assert!(detonated, "taking damage while overchanneling must trigger Interrupt Detonation");
    assert!(state.player().unwrap().channeling.is_none(), "detonation must collapse the open rift");
    let enemy_hp_after = state.actors.iter().find(|a| a.id == enemy_id).unwrap().hp;
    assert!(
        enemy_hp_after < enemy_hp_before,
        "Interrupt Detonation must scorch the adjacent attacker"
    );
}

#[test]
fn test_fire_spread_props_locked_door_and_smoke_los() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg).unwrap();
    state.actors[0].set_skill_level(SkillKind::Arcane, 80);

    // Find a locked wooden door in Ironcrown Keep
    let locked_door_id = state
        .doors
        .values()
        .find(|d| d.locked && !d.broken)
        .map(|d| d.door_id)
        .expect("dungeon must have at least one locked wooden door");
    let door_tiles = state.grid.door_tiles(locked_door_id);
    let (dx, dy) = door_tiles[0];

    // Place player nearby with clear LOS to the door
    let mut placed = None;
    for oy in -4..=4 {
        for ox in -4..=4 {
            let cand = Footprint::new(dx + ox, dy + oy, 2, 2);
            if cand.edge_distance(Footprint::new(dx, dy, 1, 1)) >= 2
                && state.grid.can_place_footprint(cand)
                && has_line_of_sight(&state.grid, cand, Footprint::new(dx, dy, 1, 1))
            {
                placed = Some(cand);
                break;
            }
        }
        if placed.is_some() {
            break;
        }
    }
    let p_fp = placed.expect("must find clear cast spot near locked door");
    state.actors[0].footprint = p_fp;
    // Clear nearby hostiles so we isolate fire/door/smoke mechanics cleanly
    for a in &mut state.actors {
        if !a.is_player {
            a.hp = 0;
        }
    }

    // Also place a flammable wooden floor strip and a wooden crate next to the cast target
    let crate_pos = (p_fp.x, p_fp.y - 2);
    let wood_spread_pos = (crate_pos.0 + 1, crate_pos.1);
    if state.grid.get(crate_pos.0, crate_pos.1) == Some(TileKind::Floor)
        && state.grid.get(wood_spread_pos.0, wood_spread_pos.1) == Some(TileKind::Floor)
    {
        state.grid.set_surface(wood_spread_pos.0, wood_spread_pos.1, TileSurface::WoodFloor);
        state.props.push(rpg_core::model_schema::DungeonPropPlacement {
            id: 77777,
            x: crate_pos.0,
            y: crate_pos.1,
            tile_model_id: "wood_crate".into(),
            yaw_deg: 0.0,
            palette_overrides: Default::default(),
            building_id: None,
            cutaway_role: None,
            light_radius: 0.0,
            distractible: false,
            distraction_noise_radius: 0,
            distraction_volume: 0,
            distraction_label: None,
            extinguishable: false,
            extinguished: false,
            hit_count: 0,
        });
    }

    let arcane_xp_before = state.player().unwrap().skills.get(&SkillKind::Arcane).unwrap().xp;

    // Cast Tier 3 Fire Rift on the locked door
    step_action(
        &mut state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "fire_rift".into(),
            target_x: dx,
            target_y: dy,
        },
    );
    step_action(&mut state, &reg, PlayerAction::FeedSpell);
    step_action(&mut state, &reg, PlayerAction::FeedSpell);
    step_action(&mut state, &reg, PlayerAction::ReleaseSpell);

    // Wait several turns so fire pulses burn through the locked door & generate smoke
    let mut saw_smoke = false;
    let mut saw_smoke_blocks_los = false;
    for _ in 0..14 {
        step_action(&mut state, &reg, PlayerAction::Wait);
        for (&(sx, sy), list) in &state.tile_hazards {
            if list.iter().any(|h| h.hazard_id == "smoke") {
                saw_smoke = true;
                assert!(state.grid.is_opaque_hazard(sx, sy), "smoke tile must mark opaque_hazard_tiles");
                // Check LOS across the smoke tile is blocked
                let a = Footprint::new(sx - 1, sy, 1, 1);
                let b = Footprint::new(sx + 1, sy, 1, 1);
                if state.grid.in_bounds(sx - 1, sy)
                    && state.grid.in_bounds(sx + 1, sy)
                    && !has_line_of_sight(&state.grid, a, b)
                {
                    saw_smoke_blocks_los = true;
                }
            }
        }
    }

    let ds = state.doors.get(&locked_door_id).unwrap();
    assert!(ds.broken, "sustained fire must burn down locked wooden door");
    assert!(!ds.locked, "burned-down door must no longer be locked");
    assert!(
        matches!(state.grid.get(dx, dy), Some(TileKind::LinkedDoor { open: true, .. })),
        "burned-down door tiles must open"
    );
    assert!(saw_smoke, "burning/dying fire must generate smoke clouds");
    assert!(saw_smoke_blocks_los, "smoke cloud must block line of sight");
    let arcane_xp_after = state.player().unwrap().skills.get(&SkillKind::Arcane).unwrap().xp;
    assert!(
        arcane_xp_after > arcane_xp_before,
        "burning down a locked wooden door must award Arcane XP"
    );
}

#[test]
fn test_village_fire_triggers_town_hostility() {
    let reg = load_reg();
    let mut state = GameState::new_village_with_archetype(42, Some("arcane_pyromancer"), &reg).unwrap();

    // Find a flammable village prop or building tile and place player nearby with LOS
    let target_prop = state
        .props
        .iter()
        .find(|p| reg.magic.flammability.prop_rule(&p.tile_model_id).is_some())
        .cloned()
        .expect("village must have flammable wooden props");

    let mut cast_fp = None;
    for oy in -5..=5 {
        for ox in -5..=5 {
            let cand = Footprint::new(target_prop.x + ox, target_prop.y + oy, 2, 2);
            if cand.edge_distance(Footprint::new(target_prop.x, target_prop.y, 1, 1)) >= 2
                && state.grid.can_place_footprint(cand)
                && has_line_of_sight(&state.grid, cand, Footprint::new(target_prop.x, target_prop.y, 1, 1))
            {
                cast_fp = Some(cand);
                break;
            }
        }
        if cast_fp.is_some() {
            break;
        }
    }
    state.actors[0].footprint = cast_fp.expect("must find clear cast spot near village prop");

    step_action(
        &mut state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "fire_rift".into(),
            target_x: target_prop.x,
            target_y: target_prop.y,
        },
    );
    step_action(&mut state, &reg, PlayerAction::ReleaseSpell);

    assert!(
        state.world_flags.contains("village_arson_crime"),
        "setting village property ablaze must trigger village_arson_crime"
    );
    assert!(
        state.actors.iter().any(|a| a.role == "npc_watchman" && a.disposition == Disposition::Hostile),
        "village watchman must turn hostile when town property is burned"
    );
}

#[test]
fn test_spell_preview_parity_and_deterministic_replay_hash() {
    let reg = load_reg();
    let run_script = || -> Vec<(u64, i32)> {
        let mut s = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg).unwrap();
        let pfp = s.player().unwrap().footprint;
        let actions = vec![
            PlayerAction::OpenSpell {
                spell_id: "fire_rift".into(),
                target_x: pfp.x,
                target_y: pfp.y - 3,
            },
            PlayerAction::FeedSpell,
            PlayerAction::FeedSpell, // Overchanneling T3 with Heat Backlash!
            PlayerAction::ReleaseSpell,
            PlayerAction::Wait,
            PlayerAction::Wait,
        ];
        let mut trace = Vec::new();
        for act in actions {
            let prev = preview_action(&s, &reg, &act);
            let tick_before = s.world_tick;
            step_action(&mut s, &reg, act);
            assert_eq!(
                s.player().unwrap().hp,
                prev.player_hp_after,
                "preview player_hp_after must match step_action 1:1"
            );
            assert_eq!(
                s.world_tick - tick_before,
                prev.ticks_elapsed,
                "preview ticks_elapsed must match step_action 1:1"
            );
            for t in &prev.targets {
                let actual_hp = s.actors.iter().find(|a| a.id == t.actor_id).unwrap().hp;
                assert_eq!(actual_hp, t.hp_after, "preview target hp_after must match 1:1");
            }
            trace.push((state_hash(&s), s.player().unwrap().hp));
        }
        trace
    };

    let run1 = run_script();
    let run2 = run_script();
    assert_eq!(run1, run2, "deterministic replay must produce identical state_hash() trace");
}
