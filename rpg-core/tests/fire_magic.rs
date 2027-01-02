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
    assert_eq!(p.base_max_hp, reg.progression.starting_max_hp);
    assert_eq!(p.base_skill_level(SkillKind::Arcane), 25);
    assert_eq!(p.base_skill_level(SkillKind::Melee), 10);
    assert_eq!(p.base_skill_level(SkillKind::BlockArmour), 8);
    assert!(p.equipment.main_hand.is_none(), "pyromancer starts without martial blade");
    assert!(p.equipment.off_hand.is_none(), "pyromancer starts without shield");
    assert!(p.known_spells.contains(&"fire_rift".to_string()));
    assert!(p.known_spells.contains(&"force_pulse".to_string()));
    assert_eq!(p.safe_containment_tier(&reg), 2);

    // Village start also works with arcane_pyromancer
    let vstate = GameState::new_village_with_preset(42, Some("arcane_pyromancer"), &reg)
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
            spell_id: "fire_rift".into(),
            target_x: pfp.x,
            target_y: pfp.y - 2,
            force_dx: 0,
            force_dy: -3,
        },
    );
    step_action(&mut state, &reg, PlayerAction::ReleaseSpell);
    let xp_after = state.player().unwrap().skills.get(&SkillKind::Arcane).unwrap().xp;
    assert_eq!(xp_after, xp_before, "empty-room casts must not award Arcane XP");
}

#[test]
fn test_unified_radial_vs_directional_scaling_and_cancel() {
    let reg = load_reg();
    let mut base = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg).unwrap();
    // Raise Arcane skill so Tiers 1..=4 are all safe for clean scaling comparison
    base.actors[0].set_skill_level(SkillKind::Arcane, 90);

    let pfp = base.player().unwrap().footprint;
    let (tx, ty) = (pfp.x, pfp.y - 2);

    // Stance lock & Cancel test
    let mut cancel_state = base.clone();
    let ev_open = step_action(
        &mut cancel_state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "fire_rift".into(),
            target_x: tx,
            target_y: ty,
            force_dx: 0,
            force_dy: 0,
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

    // Radial vs Directional cone produce distinct footprints from the same unified fire_rift spell
    let radial_prev = preview_action(
        &base,
        &reg,
        &PlayerAction::OpenSpell {
            spell_id: "fire_rift".into(),
            target_x: tx,
            target_y: ty,
            force_dx: 0,
            force_dy: 0,
        },
    );
    let cone_prev = preview_action(
        &base,
        &reg,
        &PlayerAction::OpenSpell {
            spell_id: "fire_rift".into(),
            target_x: tx,
            target_y: ty,
            force_dx: 0,
            force_dy: -3,
        },
    );
    assert!(!radial_prev.spell_is_directional);
    assert!(cone_prev.spell_is_directional);
    assert_ne!(
        radial_prev.spell_tiles, cone_prev.spell_tiles,
        "directional drag must project a cone distinct from an unshaped radial bloom"
    );
    // Directional north cone should NOT extend south behind the origin, while radial bloom does
    assert!(
        radial_prev.spell_tiles.iter().any(|&(_, y)| y > ty),
        "radial bloom expands in all directions around origin"
    );
    assert!(
        cone_prev.spell_tiles.iter().all(|&(_, y)| y <= ty),
        "northward directional cone projects forward along force vector"
    );

    // Compare Tier 1..=4 blast area & damage scaling for both radial and directional shapes
    for (label, fdx, fdy) in [("radial", 0, 0), ("directional_cone", 0, -3)] {
        let mut prev_tiles = 0usize;
        let mut prev_dmg = 0i32;
        for target_tier in 1..=4u8 {
            let mut s = base.clone();
            let t0 = s.world_tick;
            step_action(
                &mut s,
                &reg,
                PlayerAction::OpenSpell {
                    spell_id: "fire_rift".into(),
                    target_x: tx,
                    target_y: ty,
                    force_dx: fdx,
                    force_dy: fdy,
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
                "{label} T{target_tier} tile_count ({tile_count}) should expand past T{} ({prev_tiles})",
                target_tier - 1
            );
            assert!(
                prev.spell_direct_damage > prev_dmg,
                "{label} T{target_tier} damage ({}) should exceed previous ({prev_dmg})",
                prev.spell_direct_damage
            );
            prev_tiles = tile_count;
            prev_dmg = prev.spell_direct_damage;
        }
    }
}

#[test]
fn test_shaping_strain_containment_heat_backlash_and_heavy_armour() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg).unwrap();
    let pfp = state.player().unwrap().footprint;
    assert_eq!(state.player().unwrap().safe_containment_tier(&reg), 2);

    // 1. Hand-origin close radial rift (dist = 1, no force): 0 strain -> safe ceiling = T2
    let close_radial = preview_action(
        &state,
        &reg,
        &PlayerAction::OpenSpell {
            spell_id: "fire_rift".into(),
            target_x: pfp.x,
            target_y: pfp.y - 1,
            force_dx: 0,
            force_dy: 0,
        },
    );
    assert_eq!(close_radial.spell_shaping_strain, 0);
    assert_eq!(close_radial.spell_safe_tier, 2);
    assert!(!close_radial.spell_is_unformed);

    // 2. Hand-origin Flame Cone (dist = 1, dragged outward): 0 extra shaping strain -> safe ceiling = T2!
    let hand_cone = preview_action(
        &state,
        &reg,
        &PlayerAction::OpenSpell {
            spell_id: "fire_rift".into(),
            target_x: pfp.x,
            target_y: pfp.y - 1,
            force_dx: 0,
            force_dy: -3,
        },
    );
    assert_eq!(hand_cone.spell_shaping_strain, 0);
    assert_eq!(hand_cone.spell_safe_tier, 2);
    assert!(!hand_cone.spell_is_unformed);

    // 3. Distant directional stream (dist = 4, dragged): high distance + force strain -> safe ceiling drops to T1!
    let distant_cone = preview_action(
        &state,
        &reg,
        &PlayerAction::OpenSpell {
            spell_id: "fire_rift".into(),
            target_x: pfp.x,
            target_y: pfp.y - 4,
            force_dx: 0,
            force_dy: -3,
        },
    );
    assert!(distant_cone.spell_shaping_strain > reg.magic.containment.force_strain_skill_cost);
    assert_eq!(distant_cone.spell_safe_tier, 1);

    // Verify feeding a distant directional cone to T2 triggers Overchannel Heat Backlash at Arcane 25
    let mut cone_state = state.clone();
    step_action(
        &mut cone_state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "fire_rift".into(),
            target_x: pfp.x,
            target_y: pfp.y - 4,
            force_dx: 0,
            force_dy: -3,
        },
    );
    let hp_before_cone_t2 = cone_state.player().unwrap().hp;
    let ev_cone_t2 = step_action(&mut cone_state, &reg, PlayerAction::FeedSpell);
    assert!(
        ev_cone_t2.iter().any(|e| matches!(
            e,
            GameEvent::SpellFed {
                tier: 2,
                overchanneling: true,
                backlash_damage,
                ..
            } if *backlash_damage > 0
        )),
        "feeding a strained distant cone to T2 at Arcane 25 must trigger Overchannel backlash"
    );
    assert!(cone_state.player().unwrap().hp < hp_before_cone_t2);

    // 4. Close hand-origin radial rift holds T2 safely, then Overchannels at T3 with exact Heat Backlash
    step_action(
        &mut state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "fire_rift".into(),
            target_x: pfp.x,
            target_y: pfp.y - 1,
            force_dx: 0,
            force_dy: 0,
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

    // Regression: feeding to T4 with NO enemy attacking must NOT trigger an Interrupt Detonation
    // from the caster's own ground-fire burn ticks!
    let ev_t4 = step_action(&mut state, &reg, PlayerAction::FeedSpell);
    assert!(
        !ev_t4.iter().any(|e| matches!(e, GameEvent::SpellDetonated { .. })),
        "caster's own backlash flames at feet must never trigger Interrupt Detonation"
    );
    assert!(
        state.player().unwrap().channeling.as_ref().is_some_and(|c| c.tier == 4),
        "player should still be holding Tier 4 cleanly when no enemy interrupts them"
    );

    // 5. Equipping heavy plate armour lowers safe containment tier via arcane_interference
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
            target_y: pfp.y - 2,
            force_dx: 0,
            force_dy: -3,
        },
    );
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
    state.actors[0].set_skill_level(SkillKind::Arcane, 85);

    let locked_door_id = state
        .doors
        .values()
        .find(|d| d.locked && !d.broken)
        .map(|d| d.door_id)
        .expect("dungeon must have at least one locked wooden door");
    let door_tiles = state.grid.door_tiles(locked_door_id);
    let (dx, dy) = door_tiles[0];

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
    for a in &mut state.actors {
        if !a.is_player {
            a.hp = 0;
        }
    }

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
            dialogue_id: None,
            interact_label: None,
            cursed_light_radius: None,
        });
    }

    let arcane_xp_before = state.player().unwrap().skills.get(&SkillKind::Arcane).unwrap().xp;

    step_action(
        &mut state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "fire_rift".into(),
            target_x: dx,
            target_y: dy,
            force_dx: 0,
            force_dy: 0,
        },
    );
    step_action(&mut state, &reg, PlayerAction::FeedSpell);
    step_action(&mut state, &reg, PlayerAction::FeedSpell);
    step_action(&mut state, &reg, PlayerAction::ReleaseSpell);

    let mut saw_smoke = false;
    let mut saw_smoke_blocks_los = false;
    for _ in 0..14 {
        step_action(&mut state, &reg, PlayerAction::Wait);
        for (&(sx, sy), list) in &state.tile_hazards {
            if list.iter().any(|h| h.hazard_id == "smoke") {
                saw_smoke = true;
                assert!(state.grid.is_opaque_hazard(sx, sy), "smoke tile must mark opaque_hazard_tiles");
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
    let mut state = GameState::new_village_with_preset(42, Some("arcane_pyromancer"), &reg).unwrap();

    let target_prop = state
        .props
        .iter()
        .find(|p| {
            p.building_id.is_some()
                && p.cutaway_role.is_none()
                && reg.magic.flammability.prop_rule(&p.tile_model_id).is_some()
        })
        .cloned()
        .expect("village must have flammable wooden building props");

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
            force_dx: 0,
            force_dy: 0,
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
    let run_script = |fdx: i32, fdy: i32| -> Vec<(u64, i32)> {
        let mut s = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg).unwrap();
        let pfp = s.player().unwrap().footprint;
        let actions = vec![
            PlayerAction::OpenSpell {
                spell_id: "fire_rift".into(),
                target_x: pfp.x,
                target_y: pfp.y - 2,
                force_dx: fdx,
                force_dy: fdy,
            },
            PlayerAction::FeedSpell,
            PlayerAction::FeedSpell,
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

    // Both radial and directional casts match 1:1 with preview and replay deterministically
    let radial_1 = run_script(0, 0);
    let radial_2 = run_script(0, 0);
    assert_eq!(radial_1, radial_2, "radial replay must produce identical state_hash() trace");

    let cone_1 = run_script(0, -3);
    let cone_2 = run_script(0, -3);
    assert_eq!(cone_1, cone_2, "directional cone replay must produce identical state_hash() trace");
    assert_ne!(radial_1, cone_1, "radial vs directional casts must produce distinct state hashes");
}

#[test]
fn test_skill_scaled_reach_and_distant_breakthrough_attenuation() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg).unwrap();
    let pfp = state.player().unwrap().footprint;

    // 1. Novice (Arcane 25) reach is tightly constrained to 5 tiles -> dist 7 is blocked!
    let novice_reach = state.player().unwrap().max_spell_reach(&reg);
    assert_eq!(novice_reach, 5);
    let out_of_reach_act = PlayerAction::OpenSpell {
        spell_id: "fire_rift".into(),
        target_x: pfp.x,
        target_y: pfp.y - 7,
        force_dx: 0,
        force_dy: 0,
    };
    let oor_prev = preview_action(&state, &reg, &out_of_reach_act);
    assert!(oor_prev.spell_out_of_reach);
    assert_eq!(oor_prev.spell_max_reach, 5);
    let tick_before = state.world_tick;
    step_action(&mut state, &reg, out_of_reach_act.clone());
    assert_eq!(state.world_tick, tick_before, "out-of-reach cast must spend 0 ticks");
    assert!(state.player().unwrap().channeling.is_none(), "out-of-reach cast must not open a rift");

    // 2. Distant in-reach origin (dist 4 at Arcane 25) starts unformed (needs Tier 2 to break through!)
    let distant_open = PlayerAction::OpenSpell {
        spell_id: "fire_rift".into(),
        target_x: pfp.x,
        target_y: pfp.y - 4,
        force_dx: 0,
        force_dy: 0,
    };
    let dist_prev = preview_action(&state, &reg, &distant_open);
    assert!(!dist_prev.spell_out_of_reach);
    assert!(dist_prev.spell_is_unformed, "dist 4 at Arcane 25 must start as a faint unformed link");
    assert_eq!(dist_prev.spell_min_breakthrough_tier, 2);
    assert_eq!(dist_prev.spell_direct_damage, 0);

    // Releasing an unformed Tier 1 distant rift fizzles harmlessly (no cheap Tier 1 sniping!)
    let mut fizzle_state = state.clone();
    step_action(&mut fizzle_state, &reg, distant_open.clone());
    let ev_fizzle = step_action(&mut fizzle_state, &reg, PlayerAction::ReleaseSpell);
    assert!(ev_fizzle.iter().any(|e| matches!(
        e,
        GameEvent::SpellReleased {
            affected_tiles,
            total_damage: 0,
            ..
        } if affected_tiles.is_empty()
    )));
    assert!(fizzle_state.tile_hazards.is_empty(), "fizzled unformed rift must not ignite tiles");

    // Feeding the distant rift to Tier 2 breaks through and erupts cleanly!
    let mut breakthrough_state = state.clone();
    step_action(&mut breakthrough_state, &reg, distant_open);
    step_action(&mut breakthrough_state, &reg, PlayerAction::FeedSpell);
    let ev_erupt = step_action(&mut breakthrough_state, &reg, PlayerAction::ReleaseSpell);
    assert!(ev_erupt.iter().any(|e| matches!(
        e,
        GameEvent::SpellReleased {
            tier: 2,
            affected_tiles,
            ..
        } if !affected_tiles.is_empty()
    )));
    assert!(!breakthrough_state.tile_hazards.is_empty());

    // 3. Hand-origin (dist 1) has stronger Tier 1 damage & wider spread than dist 4 even when formed
    let mut skilled = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg).unwrap();
    skilled.actors[0].set_skill_level(SkillKind::Arcane, 75);
    assert!(skilled.player().unwrap().max_spell_reach(&reg) >= 10, "high Arcane skill must expand reach");

    // Distance 7 is now cleanly in reach at Arcane 75!
    let high_reach_prev = preview_action(&skilled, &reg, &out_of_reach_act);
    assert!(!high_reach_prev.spell_out_of_reach);

    // Compare Hand-Origin (dist 1) vs Mid-Range (dist 4) at Arcane 75 (both immediately formed at T1)
    let hand_prev = preview_action(
        &skilled,
        &reg,
        &PlayerAction::OpenSpell {
            spell_id: "fire_rift".into(),
            target_x: pfp.x,
            target_y: pfp.y - 1,
            force_dx: 0,
            force_dy: 0,
        },
    );
    let mid_prev = preview_action(
        &skilled,
        &reg,
        &PlayerAction::OpenSpell {
            spell_id: "fire_rift".into(),
            target_x: pfp.x,
            target_y: pfp.y - 4,
            force_dx: 0,
            force_dy: 0,
        },
    );
    assert!(!hand_prev.spell_is_unformed);
    assert!(!mid_prev.spell_is_unformed, "high Arcane skill softens breakthrough distance");
    assert!(
        hand_prev.spell_direct_damage > mid_prev.spell_direct_damage,
        "hand-origin thermal punch ({}) must exceed distant punch ({})",
        hand_prev.spell_direct_damage,
        mid_prev.spell_direct_damage
    );
    assert!(
        hand_prev.spell_tiles.len() >= mid_prev.spell_tiles.len(),
        "hand-origin spread ({}) must be at least as wide as distant spread ({})",
        hand_prev.spell_tiles.len(),
        mid_prev.spell_tiles.len()
    );
}
