use crate::actor::{Actor, ActorActionKind, AlertState, AllyOrder, Disposition};
use crate::dialogue::QuestStatus;
use crate::dungeon::GroundItem;
use crate::equipment::AccessorySlot;
use crate::game::{DecalKind, GameState, ZoneSnapshot};
use crate::grid::{DoorState, TileGrid, TileKind, ZoneId, ZonePortal};
use crate::items::ItemInstance;
use crate::model_schema::DungeonPropPlacement;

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

#[inline]
fn mix_opt_str(h: &mut u64, s: Option<&str>) {
    match s {
        Some(v) => {
            mix_bytes(h, &[1]);
            mix_str(h, v);
        }
        None => mix_bytes(h, &[0]),
    }
}

fn mix_item(h: &mut u64, it: &ItemInstance) {
    mix_u64(h, it.instance_id);
    mix_str(h, it.def_id());
    mix_str(h, &it.material_id);
    mix_i32(h, it.durability);
    mix_u64(h, it.quantity as u64);
    mix_opt_str(h, it.custom_name.as_deref());
    mix_opt_str(h, it.quest_tag.as_deref());
    if let Some(oid) = it.owner_id {
        mix_bytes(h, &[1]);
        mix_u64(h, oid);
    } else {
        mix_bytes(h, &[0]);
    }
}

fn mix_grid_and_doors(
    h: &mut u64,
    grid: &TileGrid,
    explored: &[bool],
    doors: &std::collections::BTreeMap<u32, DoorState>,
) {
    mix_u64(h, grid.width as u64);
    mix_u64(h, grid.height as u64);
    for tile in &grid.tiles {
        match *tile {
            TileKind::Floor => mix_bytes(h, &[0]),
            TileKind::Wall => mix_bytes(h, &[1]),
            TileKind::Grate1x1 => mix_bytes(h, &[2]),
            TileKind::Pillar => mix_bytes(h, &[3]),
            TileKind::Rubble => mix_bytes(h, &[4]),
            TileKind::LinkedDoor { door_id, open } => {
                mix_bytes(h, &[5, u8::from(open)]);
                mix_u64(h, door_id as u64);
            }
            TileKind::PropSolid => mix_bytes(h, &[6]),
        }
    }
    mix_u64(h, grid.surfaces.len() as u64);
    for &s in &grid.surfaces {
        mix_bytes(h, &[s as u8]);
    }
    mix_u64(h, grid.building_ids.len() as u64);
    for bid in &grid.building_ids {
        match *bid {
            Some(id) => {
                mix_bytes(h, &[1]);
                mix_u64(h, id as u64);
            }
            None => mix_bytes(h, &[0]),
        }
    }
    mix_u64(h, grid.shadow_tiles.len() as u64);
    for &s in &grid.shadow_tiles {
        mix_bytes(h, &[u8::from(s)]);
    }
    mix_u64(h, explored.len() as u64);
    for &e in explored {
        mix_bytes(h, &[u8::from(e)]);
    }
    mix_u64(h, doors.len() as u64);
    for (did, ds) in doors {
        mix_u64(h, *did as u64);
        mix_bytes(h, &[u8::from(ds.locked), u8::from(ds.broken)]);
        mix_u64(h, ds.lock_dc as u64);
        mix_i32(h, ds.hp);
        mix_i32(h, ds.max_hp);
        mix_opt_str(h, ds.key_tag.as_deref());
        if let Some(oid) = ds.owner_id {
            mix_bytes(h, &[1]);
            mix_u64(h, oid);
        } else {
            mix_bytes(h, &[0]);
        }
    }
}

fn mix_actors(h: &mut u64, actors: &[Actor]) {
    let mut actor_indices: Vec<usize> = (0..actors.len()).collect();
    actor_indices.sort_by_key(|&i| actors[i].id);
    mix_u64(h, actor_indices.len() as u64);
    for idx in actor_indices {
        let a = &actors[idx];
        mix_u64(h, a.id);
        mix_str(h, &a.def_id);
        mix_i32(h, a.footprint.x);
        mix_i32(h, a.footprint.y);
        mix_u64(h, a.footprint.w as u64);
        mix_u64(h, a.footprint.h as u64);
        mix_i32(h, a.facing.0);
        mix_i32(h, a.facing.1);
        mix_i32(h, a.hp);
        mix_i32(h, a.max_hp);
        mix_i32(h, a.stamina);
        mix_i32(h, a.max_stamina);
        mix_u64(h, a.next_act_tick);
        mix_u64(h, a.last_status_tick);
        mix_u64(h, a.last_attack_tick.unwrap_or(u64::MAX));
        mix_u64(h, a.last_parry_tick);
        mix_u64(h, a.last_attacker_id.unwrap_or(u64::MAX));
        mix_u64(h, a.last_attacked_tick);
        mix_bytes(
            h,
            &[match a.action_kind {
                ActorActionKind::Idle => 0,
                ActorActionKind::Move => 1,
                ActorActionKind::Attack => 2,
                ActorActionKind::Windup => 3,
                ActorActionKind::Guard => 4,
                ActorActionKind::Stagger => 5,
                ActorActionKind::Equip => 6,
                ActorActionKind::Interact => 7,
                ActorActionKind::Wait => 8,
                ActorActionKind::Channel => 9,
                ActorActionKind::Dive => 10,
                ActorActionKind::StandUp => 11,
            }],
        );
        mix_u64(h, a.action_start_tick);
        mix_u64(h, a.action_end_tick);
        mix_str(h, &a.stance_id);
        mix_u64(h, a.bleed_turns as u64);
        mix_u64(h, a.active_patron_effects.len() as u64);
        for eid in &a.active_patron_effects {
            mix_str(h, eid);
        }
        mix_u64(h, a.stagger_until_tick);
        mix_u64(h, a.off_balance_until_tick);
        mix_u64(h, a.winded_until_tick);
        mix_bytes(
            h,
            &[
                u8::from(a.is_prone),
                u8::from(a.stepped_back_since_attack),
                u8::from(a.shield_advancing),
                u8::from(a.is_player_ally),
            ],
        );
        if let Some(oz) = a.ally_origin_zone {
            mix_bytes(
                h,
                &[
                    1,
                    match oz {
                        ZoneId::Village => 1,
                        ZoneId::Dungeon => 4,
                        ZoneId::Shrine => 5,
                    },
                ],
            );
        } else {
            mix_bytes(h, &[0]);
        }
        if let Some((hx, hy)) = a.ally_home_pos {
            mix_bytes(h, &[1]);
            mix_i32(h, hx);
            mix_i32(h, hy);
        } else {
            mix_bytes(h, &[0]);
        }
        mix_opt_str(h, a.ally_home_faction.as_deref());
        mix_opt_str(h, a.ally_recruited_flag.as_deref());
        mix_opt_str(h, a.ally_fallen_flag.as_deref());
        mix_opt_str(h, a.ally_returned_flag.as_deref());
        mix_u64(h, a.combat_skill as u64);
        mix_u64(h, a.might_skill as u64);
        mix_u64(h, a.stealth_skill as u64);
        mix_u64(h, a.persuasion_skill as u64);
        mix_u64(h, a.character_level as u64);
        mix_u64(h, a.skill_ups_toward_level as u64);
        mix_u64(h, a.skills.len() as u64);
        for (sk, sp) in &a.skills {
            mix_u64(h, *sk as u64);
            mix_u64(h, sp.level as u64);
            mix_u64(h, sp.xp as u64);
        }
        mix_u64(h, a.perception_skill as u64);
        mix_u64(h, a.raw_strength as u64);
        mix_u64(h, a.gold as u64);
        mix_bytes(
            h,
            &[
                u8::from(a.is_merchant),
                u8::from(a.service_revoked),
                u8::from(a.watches_property),
            ],
        );
        let mut stock_items: Vec<_> = a.shop_stock.iter().collect();
        stock_items.sort_by_key(|it| it.instance_id);
        mix_u64(h, stock_items.len() as u64);
        for it in stock_items {
            mix_item(h, it);
        }
        mix_bytes(
            h,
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
            mix_bytes(h, &[1]);
            mix_i32(h, sx);
            mix_i32(h, sy);
        } else {
            mix_bytes(h, &[0]);
        }
        mix_u64(h, a.suspicious_wait_until_tick);
        mix_u64(h, a.investigated_corpse_ids.len() as u64);
        for &cid in &a.investigated_corpse_ids {
            mix_u64(h, cid);
        }
        mix_u64(h, a.noise_awareness as u64);
        mix_u64(h, a.last_noise_heard_tick);
        mix_u64(h, a.patrol_index as u64);
        mix_u64(h, a.patrol_dir as u64);
        mix_u64(h, a.patrol_wait_until_tick);
        mix_u64(h, a.patrol_scan_step as u64);
        mix_u64(h, a.challenge_until_tick);
        if let Some(pa) = &a.pending_attack {
            mix_bytes(h, &[1, u8::from(pa.resolved), u8::from(pa.is_backstab)]);
            mix_u64(h, pa.start_tick);
            mix_u64(h, pa.impact_tick);
            mix_u64(h, pa.end_tick);
            mix_opt_str(h, pa.ammo_def_id.as_deref());
            mix_u64(h, pa.target_ids.len() as u64);
            for &tid in &pa.target_ids {
                mix_u64(h, tid);
            }
        } else {
            mix_bytes(h, &[0]);
        }
        if let Some(di) = &a.death_info {
            mix_bytes(h, &[1]);
            mix_u64(h, di.death_tick);
            mix_u64(h, di.impact_tick);
            mix_f32(h, di.impulse_dir[0]);
            mix_f32(h, di.impulse_dir[1]);
            mix_f32(h, di.impact_force);
            mix_str(h, di.hit_zone.label());
            mix_u64(h, di.attacker_id.unwrap_or(u64::MAX));
        } else {
            mix_bytes(h, &[0]);
        }
        mix_u64(h, a.known_spells.len() as u64);
        for sp in &a.known_spells {
            mix_str(h, sp);
        }
        if let Some(ch) = &a.channeling {
            mix_bytes(h, &[1]);
            mix_str(h, &ch.spell_id);
            mix_bytes(h, &[ch.tier, ch.overchannel_steps]);
            mix_i32(h, ch.target_x);
            mix_i32(h, ch.target_y);
            mix_i32(h, ch.aim_dir.0);
            mix_i32(h, ch.aim_dir.1);
            mix_i32(h, ch.force_dx);
            mix_i32(h, ch.force_dy);
        } else {
            mix_bytes(h, &[0]);
        }
        if let Some(tel) = &a.telegraph {
            mix_bytes(h, &[1]);
            mix_u64(h, tel.executes_at_tick);
            mix_i32(h, tel.stagger_power);
            mix_str(h, &tel.shape);
            mix_str(h, &tel.weapon_def_id);
            mix_str(h, &tel.stance_id);
            if let Some((px, py)) = tel.push_dir {
                mix_bytes(h, &[1]);
                mix_i32(h, px);
                mix_i32(h, py);
            } else {
                mix_bytes(h, &[0]);
            }
            mix_u64(h, tel.push_tiles as u64);
            mix_u64(h, tel.recovery_ticks as u64);
            mix_bytes(h, &[u8::from(tel.is_ranged)]);
            mix_u64(h, tel.target_tiles.len() as u64);
            for &(tx, ty) in &tel.target_tiles {
                mix_i32(h, tx);
                mix_i32(h, ty);
            }
        } else {
            mix_bytes(h, &[0]);
        }

        // Hash equipped items with explicit slot bindings
        if let Some(ref mh) = a.equipment.main_hand {
            mix_bytes(h, &[1]);
            mix_item(h, mh);
        } else {
            mix_bytes(h, &[0]);
        }
        if let Some(ref oh) = a.equipment.off_hand {
            mix_bytes(h, &[1]);
            mix_item(h, oh);
        } else {
            mix_bytes(h, &[0]);
        }
        mix_u64(h, a.equipment.armour.len() as u64);
        for (&zone, it) in &a.equipment.armour {
            mix_str(h, zone.label());
            mix_item(h, it);
        }
        mix_u64(h, a.equipment.accessories.len() as u64);
        for (&slot, it) in &a.equipment.accessories {
            mix_bytes(
                h,
                &[match slot {
                    AccessorySlot::Cloak => 0,
                    AccessorySlot::Neck => 1,
                    AccessorySlot::Belt => 2,
                    AccessorySlot::RingLeft => 3,
                    AccessorySlot::RingRight => 4,
                    AccessorySlot::Focus => 5,
                }],
            );
            mix_item(h, it);
        }

        mix_bytes(h, &[a.inventory.width, a.inventory.height]);
        let mut inv_placements: Vec<_> = a.inventory.placements.iter().collect();
        inv_placements.sort_by_key(|p| p.item.instance_id);
        mix_u64(h, inv_placements.len() as u64);
        for p in inv_placements {
            mix_bytes(h, &[p.x, p.y, p.w, p.h]);
            mix_item(h, &p.item);
        }
    }
}

fn mix_ground_and_props(
    h: &mut u64,
    ground_items: &[GroundItem],
    props: &[DungeonPropPlacement],
    decals: &std::collections::BTreeMap<(i32, i32), DecalKind>,
) {
    let mut g_indices: Vec<usize> = (0..ground_items.len()).collect();
    g_indices.sort_by_key(|&i| ground_items[i].item.instance_id);
    mix_u64(h, g_indices.len() as u64);
    for idx in g_indices {
        let g = &ground_items[idx];
        mix_i32(h, g.x);
        mix_i32(h, g.y);
        mix_item(h, &g.item);
    }

    let mut p_indices: Vec<usize> = (0..props.len()).collect();
    p_indices.sort_by_key(|&i| {
        let pr = &props[i];
        (pr.id, pr.x, pr.y)
    });
    mix_u64(h, p_indices.len() as u64);
    for idx in p_indices {
        let pr = &props[idx];
        mix_u64(h, pr.id as u64);
        mix_i32(h, pr.x);
        mix_i32(h, pr.y);
        mix_str(h, &pr.tile_model_id);
        mix_bytes(
            h,
            &[
                u8::from(pr.distractible),
                u8::from(pr.extinguishable),
                u8::from(pr.extinguished),
            ],
        );
        mix_u64(h, pr.distraction_noise_radius as u64);
        mix_u64(h, pr.distraction_volume as u64);
        mix_u64(h, pr.hit_count as u64);
        mix_f32(h, pr.effective_light_radius());
    }

    mix_u64(h, decals.len() as u64);
    for (&(dx, dy), &kind) in decals {
        mix_i32(h, dx);
        mix_i32(h, dy);
        mix_bytes(h, &[kind as u8]);
    }
}

fn mix_portals(h: &mut u64, portals: &[ZonePortal]) {
    mix_u64(h, portals.len() as u64);
    for pt in portals {
        mix_i32(h, pt.x);
        mix_i32(h, pt.y);
        mix_u64(h, pt.w as u64);
        mix_u64(h, pt.h as u64);
        mix_bytes(
            h,
            &[match pt.target_zone {
                ZoneId::Village => 1,
                ZoneId::Dungeon => 4,
                ZoneId::Shrine => 5,
            }],
        );
        mix_i32(h, pt.target_spawn.0);
        mix_i32(h, pt.target_spawn.1);
        mix_bytes(h, &[u8::from(pt.opens_overworld)]);
        mix_str(h, &pt.label);
    }
}

fn mix_opt_rect(h: &mut u64, r: Option<(i32, i32, i32, i32)>) {
    if let Some((x, y, w, hh)) = r {
        mix_bytes(h, &[1]);
        mix_i32(h, x);
        mix_i32(h, y);
        mix_i32(h, w);
        mix_i32(h, hh);
    } else {
        mix_bytes(h, &[0]);
    }
}

fn mix_zone_snapshot(h: &mut u64, snap: &ZoneSnapshot) {
    mix_grid_and_doors(h, &snap.grid, &snap.explored, &snap.doors);
    mix_actors(h, &snap.actors);
    mix_ground_and_props(h, &snap.ground_items, &snap.props, &snap.decals);
    mix_portals(h, &snap.portals);
    mix_opt_rect(h, snap.sparring_yard_bounds);
    mix_i32(h, snap.default_spawn.0);
    mix_i32(h, snap.default_spawn.1);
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
    mix_u64(&mut h, state.rng.get_stream());
    mix_u64(&mut h, state.rng.get_word_pos() as u64);
    mix_bytes(
        &mut h,
        &[
            match state.zone_id {
                ZoneId::Village => 1,
                ZoneId::Dungeon => 4,
                ZoneId::Shrine => 5,
            },
            match state.run_origin {
                ZoneId::Village => 1,
                ZoneId::Dungeon => 4,
                ZoneId::Shrine => 5,
            },
        ],
    );
    mix_str(&mut h, &state.archetype_id);
    if let Some(ref spec) = state.character_spec {
        mix_bytes(&mut h, &[1]);
        if let Some(ref pid) = spec.preset_id {
            mix_str(&mut h, pid);
        }
        if let Some(ref kid) = spec.kit_id {
            mix_str(&mut h, kid);
        }
        mix_u64(&mut h, spec.skills.len() as u64);
        for (&sk, &lvl) in &spec.skills {
            mix_str(&mut h, &format!("{sk:?}"));
            mix_u64(&mut h, lvl as u64);
        }
        mix_u64(&mut h, spec.magic_schools.len() as u64);
        for sid in &spec.magic_schools {
            mix_str(&mut h, sid);
        }
    } else {
        mix_bytes(&mut h, &[0]);
    }
    mix_u64(&mut h, state.starting_weapons.len() as u64);
    for wid in &state.starting_weapons {
        mix_str(&mut h, wid);
    }

    mix_grid_and_doors(&mut h, &state.grid, &state.explored, &state.doors);
    mix_portals(&mut h, &state.portals);
    mix_opt_rect(&mut h, state.sparring_yard_bounds);
    mix_i32(&mut h, state.default_spawn.0);
    mix_i32(&mut h, state.default_spawn.1);

    mix_u64(&mut h, state.world_flags.len() as u64);
    for fl in &state.world_flags {
        mix_str(&mut h, fl);
    }

    mix_u64(&mut h, state.telemetry.enemies_killed as u64);
    mix_u64(&mut h, state.telemetry.npcs_killed as u64);
    mix_u64(&mut h, state.telemetry.mortal_kills as u64);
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

    mix_actors(&mut h, &state.actors);
    mix_ground_and_props(&mut h, &state.ground_items, &state.props, &state.decals);
    mix_u64(&mut h, state.last_hazard_tick);
    mix_u64(&mut h, state.tile_hazards.len() as u64);
    for (&(hx, hy), list) in &state.tile_hazards {
        mix_i32(&mut h, hx);
        mix_i32(&mut h, hy);
        mix_u64(&mut h, list.len() as u64);
        for hz in list {
            mix_str(&mut h, &hz.hazard_id);
            mix_bytes(&mut h, &[hz.intensity, u8::from(hz.is_player_sourced)]);
            mix_u64(&mut h, hz.remaining_ticks);
            mix_u64(&mut h, hz.source_actor_id.unwrap_or(u64::MAX));
        }
    }
    mix_u64(&mut h, state.prop_hp.len() as u64);
    for (&pid, &hp) in &state.prop_hp {
        mix_u64(&mut h, pid as u64);
        mix_i32(&mut h, hp);
    }
    mix_u64(&mut h, state.burned_obstacle_ids.len() as u64);
    for key in &state.burned_obstacle_ids {
        mix_str(&mut h, key);
    }

    mix_u64(&mut h, state.cached_zones.len() as u64);
    for (&zid, snap) in &state.cached_zones {
        mix_bytes(
            &mut h,
            &[match zid {
                ZoneId::Village => 1,
                ZoneId::Dungeon => 4,
                ZoneId::Shrine => 5,
            }],
        );
        mix_zone_snapshot(&mut h, snap);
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

    mix_u64(&mut h, state.village_bounty_gold as u64);
    mix_u64(&mut h, state.village_stolen_item_ids.len() as u64);
    for &iid in &state.village_stolen_item_ids {
        mix_u64(&mut h, iid);
    }
    mix_u64(&mut h, state.village_stolen_item_origins.len() as u64);
    for (&iid, &(ox, oy)) in &state.village_stolen_item_origins {
        mix_u64(&mut h, iid);
        mix_i32(&mut h, ox);
        mix_i32(&mut h, oy);
    }

    if let Some(dlg) = &state.active_dialogue {
        mix_bytes(&mut h, &[1]);
        mix_u64(&mut h, dlg.npc_id);
        mix_str(&mut h, &dlg.dialogue_id);
        mix_str(&mut h, &dlg.node_id);
    } else {
        mix_bytes(&mut h, &[0]);
    }

    mix_bytes(&mut h, &[u8::from(state.overworld_active)]);
    mix_str(&mut h, &state.overworld_location_id);
    mix_u64(&mut h, state.overworld_travel_count as u64);
    mix_u64(&mut h, state.overworld_visited.len() as u64);
    for loc_id in &state.overworld_visited {
        mix_str(&mut h, loc_id);
    }

    mix_bytes(
        &mut h,
        &[match state.ally_order {
            AllyOrder::Follow => 0,
            AllyOrder::Hold => 1,
        }],
    );

    h
}
