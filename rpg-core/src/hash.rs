use crate::actor::{AlertState, Disposition};
use crate::dialogue::QuestStatus;
use crate::game::GameState;
use crate::grid::{TileKind, ZoneId};

const FNV_OFFSET: u64 = 0xcbf29ce484222325;
const FNV_PRIME: u64 = 0x100000001b3;

#[inline]
fn mix_bytes(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h ^= b as u64;
        *h = h.wrapping_mul(FNV_PRIME);
    }
}

#[inline]
fn mix_u64(h: &mut u64, v: u64) {
    mix_bytes(h, &v.to_le_bytes());
}

#[inline]
fn mix_i32(h: &mut u64, v: i32) {
    mix_bytes(h, &v.to_le_bytes());
}

#[inline]
fn mix_f32(h: &mut u64, v: f32) {
    let canonical = if v == 0.0 { 0.0f32 } else { v };
    mix_bytes(h, &canonical.to_bits().to_le_bytes());
}

#[inline]
fn mix_str(h: &mut u64, s: &str) {
    mix_u64(h, s.len() as u64);
    mix_bytes(h, s.as_bytes());
}

/// Canonical 64-bit FNV-1a state hash for deterministic replay verification.
pub fn state_hash(state: &GameState) -> u64 {
    let mut h = FNV_OFFSET;
    mix_u64(&mut h, state.seed);
    mix_u64(&mut h, state.turn);
    mix_u64(&mut h, state.world_tick);
    mix_u64(&mut h, state.last_action_ticks);
    mix_u64(&mut h, state.next_actor_id);
    mix_u64(&mut h, state.next_item_id);
    mix_u64(&mut h, state.next_attack_id);
    mix_u64(&mut h, state.rng.get_stream());
    mix_u64(&mut h, state.rng.get_word_pos() as u64);
    mix_bytes(
        &mut h,
        &[match state.zone_id {
            ZoneId::Keep => 0,
            ZoneId::Village => 1,
            ZoneId::Frontier => 2,
            ZoneId::World => 3,
            ZoneId::Dungeon => 4,
        }],
    );
    mix_str(&mut h, &state.archetype_id);
    if let Some(alloc) = state.ability_allocation {
        mix_bytes(&mut h, &[1]);
        mix_u64(&mut h, alloc.strength as u64);
        mix_u64(&mut h, alloc.charisma as u64);
        mix_u64(&mut h, alloc.stealth as u64);
    } else {
        mix_bytes(&mut h, &[0]);
    }
    mix_u64(&mut h, state.starting_weapons.len() as u64);
    for wid in &state.starting_weapons {
        mix_str(&mut h, wid);
    }

    mix_u64(&mut h, state.grid.width as u64);
    mix_u64(&mut h, state.grid.height as u64);
    for tile in &state.grid.tiles {
        match *tile {
            TileKind::Floor => mix_bytes(&mut h, &[0]),
            TileKind::Wall => mix_bytes(&mut h, &[1]),
            TileKind::Grate1x1 => mix_bytes(&mut h, &[2]),
            TileKind::Pillar => mix_bytes(&mut h, &[3]),
            TileKind::Rubble => mix_bytes(&mut h, &[4]),
            TileKind::LinkedDoor { door_id, open } => {
                mix_bytes(&mut h, &[5, u8::from(open)]);
                mix_u64(&mut h, door_id as u64);
            }
            TileKind::PropSolid => mix_bytes(&mut h, &[6]),
        }
    }

    for &s in &state.grid.shadow_tiles {
        mix_bytes(&mut h, &[u8::from(s)]);
    }

    mix_u64(&mut h, state.doors.len() as u64);
    for (did, ds) in &state.doors {
        mix_u64(&mut h, *did as u64);
        mix_bytes(&mut h, &[u8::from(ds.locked), u8::from(ds.broken)]);
        mix_u64(&mut h, ds.lock_dc as u64);
        mix_i32(&mut h, ds.hp);
        mix_i32(&mut h, ds.max_hp);
        if let Some(ref kt) = ds.key_tag {
            mix_str(&mut h, kt);
        }
    }

    mix_u64(&mut h, state.world_flags.len() as u64);
    for fl in &state.world_flags {
        mix_str(&mut h, fl);
    }

    mix_u64(&mut h, state.telemetry.enemies_killed as u64);
    mix_u64(&mut h, state.telemetry.npcs_killed as u64);
    mix_u64(&mut h, state.telemetry.doors_smashed as u64);
    mix_u64(&mut h, state.telemetry.locks_picked as u64);
    mix_u64(&mut h, state.telemetry.times_spotted as u64);
    mix_u64(&mut h, state.telemetry.attacks_made as u64);
    mix_i32(&mut h, state.telemetry.damage_dealt);
    mix_u64(&mut h, state.telemetry.persuasions_succeeded as u64);
    mix_u64(&mut h, state.telemetry.backstabs_landed as u64);
    mix_u64(&mut h, state.telemetry.rooms_visited.len() as u64);
    for r in &state.telemetry.rooms_visited {
        mix_str(&mut h, r);
    }

    if let Some(ref v) = state.victory {
        mix_bytes(&mut h, &[1]);
        mix_str(&mut h, &v.archetype_id);
        mix_str(&mut h, &v.goal_item_name);
        mix_u64(&mut h, v.world_tick);
    } else {
        mix_bytes(&mut h, &[0]);
    }

    let mut actor_indices: Vec<usize> = (0..state.actors.len()).collect();
    actor_indices.sort_by_key(|&i| state.actors[i].id);
    mix_u64(&mut h, actor_indices.len() as u64);
    for idx in actor_indices {
        let a = &state.actors[idx];
        mix_u64(&mut h, a.id);
        mix_str(&mut h, &a.def_id);
        mix_i32(&mut h, a.footprint.x);
        mix_i32(&mut h, a.footprint.y);
        mix_u64(&mut h, a.footprint.w as u64);
        mix_u64(&mut h, a.footprint.h as u64);
        mix_i32(&mut h, a.hp);
        mix_i32(&mut h, a.stamina);
        mix_u64(&mut h, a.next_act_tick);
        mix_u64(&mut h, a.last_status_tick);
        mix_u64(&mut h, a.last_attack_tick.unwrap_or(u64::MAX));
        mix_str(&mut h, &a.stance_id);
        mix_u64(&mut h, a.bleed_turns as u64);
        mix_u64(&mut h, a.stagger_until_tick);
        mix_u64(&mut h, a.might_skill as u64);
        mix_u64(&mut h, a.stealth_skill as u64);
        mix_u64(&mut h, a.persuasion_skill as u64);
        mix_u64(&mut h, a.perception_skill as u64);
        mix_bytes(
            &mut h,
            &[
                u8::from(a.attackable_by_player),
                match a.disposition {
                    Disposition::Friendly => 0,
                    Disposition::Neutral => 1,
                    Disposition::Hostile => 2,
                    Disposition::Pacified => 3,
                },
                match a.alert_state {
                    AlertState::Unaware => 0,
                    AlertState::Suspicious => 1,
                    AlertState::Alerted => 2,
                },
                u8::from(a.stealth_active),
                u8::from(a.challenged_player),
            ],
        );
        if let Some((sx, sy)) = a.suspicious_target {
            mix_bytes(&mut h, &[1]);
            mix_i32(&mut h, sx);
            mix_i32(&mut h, sy);
        } else {
            mix_bytes(&mut h, &[0]);
        }
        mix_u64(&mut h, a.suspicious_wait_until_tick);
        mix_u64(&mut h, a.investigated_corpse_ids.len() as u64);
        for &cid in &a.investigated_corpse_ids {
            mix_u64(&mut h, cid);
        }
        mix_u64(&mut h, a.noise_awareness as u64);
        mix_u64(&mut h, a.last_noise_heard_tick);
        mix_u64(&mut h, a.patrol_index as u64);
        mix_u64(&mut h, a.patrol_dir as u64);
        mix_u64(&mut h, a.patrol_wait_until_tick);
        mix_u64(&mut h, a.patrol_scan_step as u64);
        mix_u64(&mut h, a.challenge_until_tick);
        if let Some(pa) = &a.pending_attack {
            mix_bytes(&mut h, &[1, u8::from(pa.resolved)]);
            mix_u64(&mut h, pa.attack_id);
            mix_u64(&mut h, pa.start_tick);
            mix_u64(&mut h, pa.impact_tick);
            mix_u64(&mut h, pa.end_tick);
            mix_u64(&mut h, pa.target_ids.len() as u64);
            for &tid in &pa.target_ids {
                mix_u64(&mut h, tid);
            }
        } else {
            mix_bytes(&mut h, &[0]);
        }
        if let Some(di) = &a.death_info {
            mix_bytes(&mut h, &[1]);
            mix_u64(&mut h, di.death_tick);
            mix_u64(&mut h, di.impact_tick);
            mix_f32(&mut h, di.impulse_dir[0]);
            mix_f32(&mut h, di.impulse_dir[1]);
            mix_f32(&mut h, di.impact_force);
            mix_str(&mut h, di.hit_zone.label());
            mix_u64(&mut h, di.attacker_id.unwrap_or(u64::MAX));
        } else {
            mix_bytes(&mut h, &[0]);
        }
        if let Some(tel) = &a.telegraph {
            mix_bytes(&mut h, &[1]);
            mix_u64(&mut h, tel.executes_at_tick);
            mix_u64(&mut h, tel.target_tiles.len() as u64);
            for &(tx, ty) in &tel.target_tiles {
                mix_i32(&mut h, tx);
                mix_i32(&mut h, ty);
            }
        } else {
            mix_bytes(&mut h, &[0]);
        }

        let mut eq_items = a.equipment.all_items();
        eq_items.sort_by_key(|i| i.instance_id);
        mix_u64(&mut h, eq_items.len() as u64);
        for it in eq_items {
            mix_u64(&mut h, it.instance_id);
            mix_i32(&mut h, it.durability);
            mix_u64(&mut h, it.quantity as u64);
            if let Some(ref cn) = it.custom_name {
                mix_str(&mut h, cn);
            }
            if let Some(ref qt) = it.quest_tag {
                mix_str(&mut h, qt);
            }
        }

        mix_bytes(&mut h, &[a.inventory.width, a.inventory.height]);
        let mut inv_placements: Vec<_> = a.inventory.placements.iter().collect();
        inv_placements.sort_by_key(|p| p.item.instance_id);
        mix_u64(&mut h, inv_placements.len() as u64);
        for p in inv_placements {
            mix_u64(&mut h, p.item.instance_id);
            mix_bytes(&mut h, &[p.x, p.y, p.w, p.h]);
            mix_i32(&mut h, p.item.durability);
            mix_u64(&mut h, p.item.quantity as u64);
            if let Some(ref cn) = p.item.custom_name {
                mix_str(&mut h, cn);
            }
            if let Some(ref qt) = p.item.quest_tag {
                mix_str(&mut h, qt);
            }
        }
    }

    let mut g_indices: Vec<usize> = (0..state.ground_items.len()).collect();
    g_indices.sort_by_key(|&i| state.ground_items[i].item.instance_id);
    mix_u64(&mut h, g_indices.len() as u64);
    for idx in g_indices {
        let g = &state.ground_items[idx];
        mix_i32(&mut h, g.x);
        mix_i32(&mut h, g.y);
        mix_u64(&mut h, g.item.instance_id);
        mix_u64(&mut h, g.item.quantity as u64);
    }

    let mut p_indices: Vec<usize> = (0..state.props.len()).collect();
    p_indices.sort_by_key(|&i| {
        let pr = &state.props[i];
        (pr.id, pr.x, pr.y)
    });
    mix_u64(&mut h, p_indices.len() as u64);
    for idx in p_indices {
        let pr = &state.props[idx];
        mix_u64(&mut h, pr.id as u64);
        mix_i32(&mut h, pr.x);
        mix_i32(&mut h, pr.y);
        mix_str(&mut h, &pr.tile_model_id);
        mix_bytes(
            &mut h,
            &[
                u8::from(pr.distractible),
                u8::from(pr.extinguishable),
                u8::from(pr.extinguished),
            ],
        );
        mix_u64(&mut h, pr.distraction_noise_radius as u64);
        mix_u64(&mut h, pr.distraction_volume as u64);
        mix_u64(&mut h, pr.hit_count as u64);
        mix_f32(&mut h, pr.effective_light_radius());
    }

    mix_u64(&mut h, state.decals.len() as u64);
    for (&(dx, dy), &kind) in &state.decals {
        mix_i32(&mut h, dx);
        mix_i32(&mut h, dy);
        mix_bytes(&mut h, &[kind as u8]);
    }

    mix_u64(&mut h, state.quests.len() as u64);
    for (qid, &qst) in &state.quests {
        mix_str(&mut h, qid);
        mix_bytes(
            &mut h,
            &[match qst {
                QuestStatus::NotStarted => 0,
                QuestStatus::Active => 1,
                QuestStatus::Completed => 2,
            }],
        );
    }

    if let Some(dlg) = &state.active_dialogue {
        mix_bytes(&mut h, &[1]);
        mix_u64(&mut h, dlg.npc_id);
        mix_str(&mut h, &dlg.dialogue_id);
        mix_str(&mut h, &dlg.node_id);
    } else {
        mix_bytes(&mut h, &[0]);
    }

    if let Some(world) = &state.world {
        mix_bytes(&mut h, &[1]);
        mix_i32(&mut h, world.current_cell.x);
        mix_i32(&mut h, world.current_cell.y);
        mix_u64(&mut h, state.cached_chunks.len() as u64);
        for site in &world.sites {
            mix_u64(&mut h, site.id as u64);
            mix_bytes(&mut h, &[u8::from(site.boss_defeated)]);
        }
        for cell in &world.cells {
            mix_bytes(
                &mut h,
                &[u8::from(cell.discovered) | (u8::from(cell.visited) << 1)],
            );
        }
    } else {
        mix_bytes(&mut h, &[0]);
    }

    h
}
