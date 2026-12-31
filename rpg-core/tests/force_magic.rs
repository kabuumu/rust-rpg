use std::path::Path;

use rpg_core::fov::has_line_of_sight;
use rpg_core::grid::{DoorState, Footprint, TileKind};
use rpg_core::magic::ActiveTileHazard;
use rpg_core::{
    preview_action, state_hash, step_action, ContentRegistry, Disposition, GameEvent, GameState,
    PlayerAction, SkillKind,
};

fn load_reg() -> ContentRegistry {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let data_dir = manifest_dir.parent().unwrap().join("data");
    ContentRegistry::load_from_dir(&data_dir).expect("data/*.toml should load cleanly")
}

/// Clears a spacious 15x15 stone test arena centered around `(cx, cy)` inside the dungeon grid.
fn clear_arena(state: &mut GameState, cx: i32, cy: i32, half: i32) {
    let min_x = (cx - half).max(1);
    let max_x = (cx + half).min(state.grid.width as i32 - 2);
    let min_y = (cy - half).max(1);
    let max_y = (cy + half).min(state.grid.height as i32 - 2);
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            state.grid.set(x, y, TileKind::Floor);
        }
    }
    state
        .props
        .retain(|p| p.x < min_x || p.x > max_x || p.y < min_y || p.y > max_y);
    state
        .tile_hazards
        .retain(|&(x, y), _| x < min_x || x > max_x || y < min_y || y > max_y);
    // Move unrelated actors out of the arena
    for a in &mut state.actors {
        if !a.is_player
            && a.footprint.x >= min_x - 2
            && a.footprint.x <= max_x + 2
            && a.footprint.y >= min_y - 2
            && a.footprint.y <= max_y + 2
        {
            a.hp = 0;
        }
    }
    state.recompute_fov();
}

#[test]
fn test_arcane_caster_starts_with_fire_and_force_and_zero_empty_room_xp() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg)
        .expect("arcane caster dungeon should build");
    let p = state.player().unwrap();
    assert_eq!(p.base_skill_level(SkillKind::Arcane), 25);
    assert_eq!(p.base_skill_level(SkillKind::Force), 25);
    assert!(p.known_spells.contains(&"fire_rift".to_string()));
    assert!(p.known_spells.contains(&"force_pulse".to_string()));

    // Empty-room Force cast must grant 0 Force XP (anti-cheese)
    let pfp = p.footprint;
    clear_arena(&mut state, pfp.x, pfp.y, 6);
    let xp_before = state
        .player()
        .unwrap()
        .skills
        .get(&SkillKind::Force)
        .map(|s| s.xp)
        .unwrap_or(0);
    step_action(
        &mut state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "force_pulse".into(),
            target_x: pfp.x + 2,
            target_y: pfp.y,
            force_dx: 3,
            force_dy: 0,
        },
    );
    step_action(&mut state, &reg, PlayerAction::ReleaseSpell);
    let xp_after = state
        .player()
        .unwrap()
        .skills
        .get(&SkillKind::Force)
        .map(|s| s.xp)
        .unwrap_or(0);
    assert_eq!(
        xp_after, xp_before,
        "empty-room Force casts must award 0 Force XP"
    );
}

#[test]
fn test_force_reach_attenuation_breakthrough_and_kinetic_backlash_detonation() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg).unwrap();
    let pfp = state.player().unwrap().footprint;
    clear_arena(&mut state, pfp.x, pfp.y, 10);

    // At Force 25: max reach is 5 tiles; 8 tiles away is out of reach
    let oor = preview_action(
        &state,
        &reg,
        &PlayerAction::OpenSpell {
            spell_id: "force_pulse".into(),
            target_x: pfp.x + 9,
            target_y: pfp.y,
            force_dx: 0,
            force_dy: 0,
        },
    );
    assert!(oor.spell_out_of_reach);
    assert_eq!(oor.spell_max_reach, 5);

    // Distant origin within reach (5 tiles) opens unformed at T1 and needs Feed to break through
    let dist_open = preview_action(
        &state,
        &reg,
        &PlayerAction::OpenSpell {
            spell_id: "force_pulse".into(),
            target_x: pfp.x + 6,
            target_y: pfp.y,
            force_dx: 0,
            force_dy: 0,
        },
    );
    assert!(!dist_open.spell_out_of_reach);
    assert!(dist_open.spell_is_unformed);
    assert!(dist_open.spell_min_breakthrough_tier >= 2);

    // Raising Force skill extends reach cleanly
    let mut master = state.clone();
    master.actors[0].set_skill_level(SkillKind::Force, 80);
    let master_reach = preview_action(
        &master,
        &reg,
        &PlayerAction::OpenSpell {
            spell_id: "force_pulse".into(),
            target_x: pfp.x + 9,
            target_y: pfp.y,
            force_dx: 0,
            force_dy: 0,
        },
    );
    assert!(!master_reach.spell_out_of_reach);
    assert!(master_reach.spell_max_reach >= 10);

    // Overchanneling Force causes kinetic backlash (recoil dmg + extra stamina + stagger, NO fire on feet)
    let mut oc = state.clone();
    oc.actors[0].stamina = 96;
    step_action(
        &mut oc,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "force_pulse".into(),
            target_x: pfp.x + 2,
            target_y: pfp.y,
            force_dx: 0,
            force_dy: 0,
        },
    );
    step_action(&mut oc, &reg, PlayerAction::FeedSpell); // T2 (safe at Force 25)
    let hp_t2 = oc.player().unwrap().hp;
    let ev_t3 = step_action(&mut oc, &reg, PlayerAction::FeedSpell); // T3 (overchannel!)
    assert!(
        ev_t3
            .iter()
            .any(|e| matches!(e, GameEvent::SpellFed { overchanneling: true, backlash_damage, .. } if *backlash_damage > 0)),
        "feeding Force past safe tier must cause kinetic backlash"
    );
    assert!(oc.player().unwrap().hp < hp_t2);
    assert!(
        oc.player().unwrap().stagger_until_tick > oc.world_tick,
        "kinetic overchannel backlash must stagger the caster"
    );
    assert!(
        oc.tile_hazards.is_empty(),
        "kinetic Force backlash must NOT ignite caster's feet with fire"
    );

    // Feeding past max tier (T4 -> T5) triggers violent self-centered kinetic shockwave pushing nearby foe outward
    let enemy_idx = oc
        .actors
        .iter()
        .position(|a| !a.is_player)
        .expect("dungeon has actors");
    oc.actors[enemy_idx].hp = 60;
    oc.actors[enemy_idx].max_hp = 60;
    oc.actors[enemy_idx].footprint = Footprint::new(pfp.x + 2, pfp.y, 2, 2);
    oc.actors[enemy_idx].disposition = Disposition::Hostile;
    oc.actors[enemy_idx].next_act_tick = oc.world_tick + 500;
    let enemy_x_before = oc.actors[enemy_idx].footprint.x;

    oc.actors[0].stamina = 96;
    step_action(&mut oc, &reg, PlayerAction::FeedSpell); // T4
    let ev_rup = step_action(&mut oc, &reg, PlayerAction::FeedSpell); // Rupture!
    assert!(
        ev_rup
            .iter()
            .any(|e| matches!(e, GameEvent::SpellDetonated { reason, .. } if reason == "rupture")),
        "feeding past max tier must trigger rupture shockwave"
    );
    assert!(
        oc.actors[enemy_idx].footprint.x > enemy_x_before,
        "self-centered kinetic shockwave must blast nearby enemy outward"
    );
}

#[test]
fn test_force_knockback_wall_slam_actor_collision_yank_and_fire_shove() {
    let reg = load_reg();
    let mut base = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg).unwrap();
    base.actors[0].set_skill_level(SkillKind::Force, 80);
    let pfp = base.player().unwrap().footprint;
    clear_arena(&mut base, pfp.x, pfp.y, 8);

    // Place a wall 4 tiles east of the enemy
    let wall_x = pfp.x + 6;
    for wy in (pfp.y - 3)..=(pfp.y + 4) {
        base.grid.set(wall_x, wy, TileKind::Wall);
    }

    let enemy_idx = base.actors.iter().position(|a| !a.is_player).unwrap();
    base.actors[enemy_idx].hp = 80;
    base.actors[enemy_idx].max_hp = 80;
    base.actors[enemy_idx].footprint = Footprint::new(pfp.x + 3, pfp.y, 2, 2);
    base.actors[enemy_idx].disposition = Disposition::Hostile;
    base.actors[enemy_idx].next_act_tick = base.world_tick + 500;

    // 1. Directional Force Gust east -> shoves enemy into wall for Wall Slam damage + stagger + Force XP
    let mut slam_state = base.clone();
    let xp_before = slam_state
        .player()
        .unwrap()
        .skills
        .get(&SkillKind::Force)
        .map(|s| s.xp)
        .unwrap_or(0);
    let open_act = PlayerAction::OpenSpell {
        spell_id: "force_pulse".into(),
        target_x: pfp.x + 2,
        target_y: pfp.y,
        force_dx: 3,
        force_dy: 0,
    };
    let open_prev = preview_action(&slam_state, &reg, &open_act);
    assert!(open_prev.spell_is_kinetic);
    assert!(
        open_prev
            .spell_projected_targets
            .iter()
            .any(|t| t.actor_id == slam_state.actors[enemy_idx].id && t.wall_slam),
        "aiming preview must project exact wall slam before committing"
    );
    step_action(&mut slam_state, &reg, open_act);
    let rel_prev = preview_action(&slam_state, &reg, &PlayerAction::ReleaseSpell);
    let ev_rel = step_action(&mut slam_state, &reg, PlayerAction::ReleaseSpell);
    assert!(
        ev_rel
            .iter()
            .any(|e| matches!(e, GameEvent::ForceActorPushed { wall_slam: true, wall_slam_damage, .. } if *wall_slam_damage > 0)),
        "slamming enemy into wall must deal wall slam damage"
    );
    assert!(slam_state.actors[enemy_idx].is_staggered_at(slam_state.world_tick));
    assert_eq!(
        rel_prev.targets[0].hp_after, slam_state.actors[enemy_idx].hp,
        "ReleaseSpell preview HP must match actual HP 1:1"
    );
    assert_eq!(
        rel_prev.targets[0].to_pos,
        (
            slam_state.actors[enemy_idx].footprint.x,
            slam_state.actors[enemy_idx].footprint.y
        ),
        "ReleaseSpell preview landing tile must match actual position 1:1"
    );
    let xp_after = slam_state
        .player()
        .unwrap()
        .skills
        .get(&SkillKind::Force)
        .map(|s| s.xp)
        .unwrap_or(0);
    assert!(xp_after > xp_before, "wall-slamming hostile must grant Force XP");

    // 2. Inward yank: place origin behind enemy and drag west toward caster
    let mut yank_state = base.clone();
    yank_state.actors[enemy_idx].footprint = Footprint::new(pfp.x + 3, pfp.y, 2, 2);
    step_action(
        &mut yank_state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "force_pulse".into(),
            target_x: pfp.x + 5,
            target_y: pfp.y,
            force_dx: -3,
            force_dy: 0,
        },
    );
    step_action(&mut yank_state, &reg, PlayerAction::ReleaseSpell);
    assert!(
        yank_state.actors[enemy_idx].footprint.x < pfp.x + 3,
        "dragging inward from behind target must yank them closer"
    );

    // 3. Actor-to-actor collision: shove Actor A into Actor B -> damages & staggers both
    let mut coll_state = base.clone();
    clear_arena(&mut coll_state, pfp.x, pfp.y, 8);
    let other_idx = coll_state
        .actors
        .iter()
        .enumerate()
        .find(|&(i, a)| !a.is_player && i != enemy_idx)
        .map(|(i, _)| i)
        .unwrap();
    coll_state.actors[enemy_idx].hp = 60;
    coll_state.actors[enemy_idx].max_hp = 60;
    coll_state.actors[enemy_idx].footprint = Footprint::new(pfp.x + 3, pfp.y, 2, 2);
    coll_state.actors[enemy_idx].disposition = Disposition::Hostile;
    coll_state.actors[enemy_idx].next_act_tick = coll_state.world_tick + 500;

    // Actor B stands at x+6 (just outside T1 radial pulse at x+2, directly in Actor A's knockback path)
    coll_state.actors[other_idx].hp = 60;
    coll_state.actors[other_idx].max_hp = 60;
    coll_state.actors[other_idx].footprint = Footprint::new(pfp.x + 6, pfp.y, 2, 2);
    coll_state.actors[other_idx].disposition = Disposition::Hostile;
    coll_state.actors[other_idx].next_act_tick = coll_state.world_tick + 500;

    step_action(
        &mut coll_state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "force_pulse".into(),
            target_x: pfp.x + 2,
            target_y: pfp.y,
            force_dx: 0,
            force_dy: 0,
        },
    );
    let ev_coll = step_action(&mut coll_state, &reg, PlayerAction::ReleaseSpell);
    assert!(
        ev_coll
            .iter()
            .any(|e| matches!(e, GameEvent::ForceActorPushed { collided_with_actor_id: Some(_), collision_damage, .. } if *collision_damage > 0)),
        "shoving one actor into another must trigger actor collision"
    );
    assert!(coll_state.actors[other_idx].hp < 60);
    assert!(coll_state.actors[other_idx].is_staggered_at(coll_state.world_tick));

    // 4. Shoving enemy onto burning floor tile immediately applies fire burn damage
    let mut fire_shove = base.clone();
    clear_arena(&mut fire_shove, pfp.x, pfp.y, 8);
    fire_shove.actors[enemy_idx].hp = 60;
    fire_shove.actors[enemy_idx].max_hp = 60;
    fire_shove.actors[enemy_idx].footprint = Footprint::new(pfp.x + 2, pfp.y, 2, 2);
    fire_shove.actors[enemy_idx].disposition = Disposition::Hostile;
    fire_shove.actors[enemy_idx].next_act_tick = fire_shove.world_tick + 500;
    fire_shove.tile_hazards.insert(
        (pfp.x + 5, pfp.y),
        vec![ActiveTileHazard {
            hazard_id: "fire".into(),
            intensity: 2,
            remaining_ticks: 300,
            last_pulse_tick: fire_shove.world_tick,
            last_spread_tick: fire_shove.world_tick,
            source_actor_id: Some(fire_shove.actors[0].id),
            is_player_sourced: true,
        }],
    );
    step_action(
        &mut fire_shove,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "force_pulse".into(),
            target_x: pfp.x + 2,
            target_y: pfp.y,
            force_dx: 3,
            force_dy: 0,
        },
    );
    let ev_fire_shove = step_action(&mut fire_shove, &reg, PlayerAction::ReleaseSpell);
    assert!(
        ev_fire_shove
            .iter()
            .any(|e| matches!(e, GameEvent::ForceActorPushed { shoved_into_hazard: true, .. })),
        "shoving an actor onto burning tiles must immediately trigger fire hazard consequence"
    );
    assert!(
        ev_fire_shove
            .iter()
            .any(|e| matches!(e, GameEvent::HazardBurnTick { actor_id, damage, .. } if *actor_id == fire_shove.actors[enemy_idx].id && *damage > 0))
    );
}

#[test]
fn test_force_sweeps_brazier_flames_and_displaces_smoke_altering_los() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg).unwrap();
    state.actors[0].set_skill_level(SkillKind::Force, 80);
    let pfp = state.player().unwrap().footprint;
    clear_arena(&mut state, pfp.x, pfp.y, 9);

    // Place a lit brazier at (pfp.x + 2, pfp.y) and a hostile enemy downstream at (pfp.x + 5, pfp.y)
    state.props.push(rpg_core::model_schema::DungeonPropPlacement {
        id: 99901,
        x: pfp.x + 2,
        y: pfp.y,
        tile_model_id: "brazier_iron".into(),
        yaw_deg: 0.0,
        palette_overrides: Default::default(),
        building_id: None,
        cutaway_role: None,
        light_radius: 5.0,
        distractible: false,
        distraction_noise_radius: 0,
        distraction_volume: 0,
        distraction_label: None,
        extinguishable: true,
        extinguished: false,
        hit_count: 0,
        dialogue_id: None,
        interact_label: None,
        cursed_light_radius: None,
    });
    let enemy_idx = state.actors.iter().position(|a| !a.is_player).unwrap();
    state.actors[enemy_idx].hp = 60;
    state.actors[enemy_idx].max_hp = 60;
    state.actors[enemy_idx].footprint = Footprint::new(pfp.x + 5, pfp.y, 2, 2);
    state.actors[enemy_idx].disposition = Disposition::Hostile;
    state.actors[enemy_idx].next_act_tick = state.world_tick + 500;

    let open_act = PlayerAction::OpenSpell {
        spell_id: "force_pulse".into(),
        target_x: pfp.x + 2,
        target_y: pfp.y,
        force_dx: 3,
        force_dy: 0,
    };
    let prev = preview_action(&state, &reg, &open_act);
    assert!(
        !prev.spell_swept_flame_tiles.is_empty(),
        "preview must project swept flame tiles from lit brazier"
    );

    step_action(&mut state, &reg, open_act);
    step_action(&mut state, &reg, PlayerAction::FeedSpell); // Tier 2 for wider, longer flame wave
    let ev = step_action(&mut state, &reg, PlayerAction::ReleaseSpell);
    assert!(
        ev.iter()
            .any(|e| matches!(e, GameEvent::ForceWorldEffect { swept_flame_tiles, .. } if swept_flame_tiles.len() >= 4)),
        "Tier 2 Force Gust across lit brazier must launch a multi-tile flame wave"
    );
    assert!(
        state.tile_hazards.contains_key(&(pfp.x + 5, pfp.y)),
        "swept brazier flame wave must ignite downstream tiles"
    );
    assert!(
        state.actors[enemy_idx].hp < 60,
        "swept brazier flame wave must scorch downstream hostile"
    );

    // Smoke displacement altering Line of Sight
    let mut smoke_state = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg).unwrap();
    smoke_state.actors[0].set_skill_level(SkillKind::Force, 80);
    let spfp = smoke_state.player().unwrap().footprint;
    clear_arena(&mut smoke_state, spfp.x, spfp.y, 8);
    // Place a vertical smoke curtain 2 tiles east blocking sight to (spfp.x + 6, spfp.y)
    for dy in -2..=3 {
        let sx = spfp.x + 3;
        let sy = spfp.y + dy;
        smoke_state.tile_hazards.insert(
            (sx, sy),
            vec![ActiveTileHazard {
                hazard_id: "smoke".into(),
                intensity: 1,
                remaining_ticks: 300,
                last_pulse_tick: smoke_state.world_tick,
                last_spread_tick: smoke_state.world_tick,
                source_actor_id: None,
                is_player_sourced: false,
            }],
        );
        if let Some(idx) = smoke_state.grid.idx(sx, sy) {
            smoke_state.grid.opaque_hazard_tiles[idx] = true;
        }
    }
    assert!(
        !has_line_of_sight(
            &smoke_state.grid,
            spfp,
            Footprint::new(spfp.x + 6, spfp.y, 1, 1)
        ),
        "smoke curtain should initially block LOS"
    );
    // Sweep smoke south out of the corridor
    step_action(
        &mut smoke_state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "force_pulse".into(),
            target_x: spfp.x + 3,
            target_y: spfp.y,
            force_dx: 0,
            force_dy: 4,
        },
    );
    step_action(&mut smoke_state, &reg, PlayerAction::FeedSpell); // Tier 2
    let ev_smk = step_action(&mut smoke_state, &reg, PlayerAction::ReleaseSpell);
    assert!(
        ev_smk
            .iter()
            .any(|e| matches!(e, GameEvent::ForceWorldEffect { displaced_smoke_tiles, .. } if !displaced_smoke_tiles.is_empty())),
        "Force Gust must displace smoke clouds"
    );
    assert!(
        !smoke_state.grid.is_opaque_hazard(spfp.x + 3, spfp.y),
        "swept smoke tile must be cleared from its original position"
    );
}

#[test]
fn test_force_doors_slam_blast_smash_and_village_hostility_and_determinism() {
    let reg = load_reg();
    let mut state = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg).unwrap();
    state.actors[0].set_skill_level(SkillKind::Force, 90);
    let pfp = state.player().unwrap().footprint;
    clear_arena(&mut state, pfp.x, pfp.y, 8);

    // Place a 2-tile linked door at (pfp.x + 3, pfp.y..=pfp.y+1), initially closed & unlocked
    let door_id = 777;
    state.grid.set(
        pfp.x + 3,
        pfp.y,
        TileKind::LinkedDoor {
            door_id,
            open: false,
        },
    );
    state.grid.set(
        pfp.x + 3,
        pfp.y + 1,
        TileKind::LinkedDoor {
            door_id,
            open: false,
        },
    );
    state.doors.insert(
        door_id,
        DoorState {
            door_id,
            locked: false,
            lock_dc: 0,
            key_tag: None,
            hp: 40,
            max_hp: 40,
            broken: false,
            label: "Wooden Door".into(),
            owner_id: None,
        },
    );

    // 1. Blast unlocked closed door open
    step_action(
        &mut state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "force_pulse".into(),
            target_x: pfp.x + 2,
            target_y: pfp.y,
            force_dx: 2,
            force_dy: 0,
        },
    );
    step_action(&mut state, &reg, PlayerAction::ReleaseSpell);
    assert!(matches!(
        state.grid.get(pfp.x + 3, pfp.y),
        Some(TileKind::LinkedDoor { open: true, .. })
    ));

    // 2. Slam open door shut
    step_action(
        &mut state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "force_pulse".into(),
            target_x: pfp.x + 3,
            target_y: pfp.y,
            force_dx: 0,
            force_dy: 0,
        },
    );
    step_action(&mut state, &reg, PlayerAction::ReleaseSpell);
    assert!(matches!(
        state.grid.get(pfp.x + 3, pfp.y),
        Some(TileKind::LinkedDoor { open: false, .. })
    ));

    // 3. Lock the door: Tier 1 cannot smash it, Tier 3 smashes it open!
    state.doors.get_mut(&door_id).unwrap().locked = true;
    step_action(
        &mut state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "force_pulse".into(),
            target_x: pfp.x + 2,
            target_y: pfp.y,
            force_dx: 2,
            force_dy: 0,
        },
    );
    step_action(&mut state, &reg, PlayerAction::ReleaseSpell);
    assert!(
        !state.doors.get(&door_id).unwrap().broken,
        "Tier 1 Force must not smash locked wooden doors"
    );

    step_action(
        &mut state,
        &reg,
        PlayerAction::OpenSpell {
            spell_id: "force_pulse".into(),
            target_x: pfp.x + 2,
            target_y: pfp.y,
            force_dx: 2,
            force_dy: 0,
        },
    );
    step_action(&mut state, &reg, PlayerAction::FeedSpell); // T2
    step_action(&mut state, &reg, PlayerAction::FeedSpell); // T3
    step_action(&mut state, &reg, PlayerAction::ReleaseSpell);
    assert!(
        state.doors.get(&door_id).unwrap().broken,
        "Tier 3 Force must smash through locked wooden doors"
    );

    // 4. Village hostility when shoving townsfolk
    let mut vstate = GameState::new_village_with_preset(42, Some("arcane_pyromancer"), &reg)
        .expect("village should build");
    let v_pfp = vstate.player().unwrap().footprint;
    if let Some(npc_idx) = vstate
        .actors
        .iter()
        .position(|a| !a.is_player && a.disposition != Disposition::Hostile)
    {
        vstate.actors[npc_idx].footprint = Footprint::new(v_pfp.x + 2, v_pfp.y, 2, 2);
        vstate.grid.set(v_pfp.x + 2, v_pfp.y, TileKind::Floor);
        vstate.grid.set(v_pfp.x + 3, v_pfp.y, TileKind::Floor);
        vstate.grid.set(v_pfp.x + 2, v_pfp.y + 1, TileKind::Floor);
        vstate.grid.set(v_pfp.x + 3, v_pfp.y + 1, TileKind::Floor);
        step_action(
            &mut vstate,
            &reg,
            PlayerAction::OpenSpell {
                spell_id: "force_pulse".into(),
                target_x: v_pfp.x + 2,
                target_y: v_pfp.y,
                force_dx: 2,
                force_dy: 0,
            },
        );
        step_action(&mut vstate, &reg, PlayerAction::ReleaseSpell);
        assert_eq!(
            vstate.actors[npc_idx].disposition,
            Disposition::Hostile,
            "shoving a villager with Force Magic must turn them hostile"
        );
    }

    // 5. Bit-for-bit replay & state_hash determinism
    let run_replay = || {
        let mut s = GameState::new_dungeon(42, Some("arcane_pyromancer"), &reg).unwrap();
        let fp = s.player().unwrap().footprint;
        step_action(
            &mut s,
            &reg,
            PlayerAction::OpenSpell {
                spell_id: "force_pulse".into(),
                target_x: fp.x,
                target_y: fp.y - 2,
                force_dx: 0,
                force_dy: -3,
            },
        );
        step_action(&mut s, &reg, PlayerAction::FeedSpell);
        step_action(&mut s, &reg, PlayerAction::ReleaseSpell);
        state_hash(&s)
    };
    assert_eq!(
        run_replay(),
        run_replay(),
        "Force Magic replay must produce identical state_hash"
    );
}
