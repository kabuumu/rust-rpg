use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::game::{step_action, GameEvent, GameState, PlayerAction};
use crate::items::{ContentRegistry, HitZone};
use crate::magic::{compute_spell_damage, compute_spell_tiles};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetOutcomePreview {
    pub actor_id: u64,
    pub actor_name: String,
    pub hp_before: i32,
    pub hp_after: i32,
    pub damage: i32,
    #[serde(default)]
    pub attack_damage: i32,
    #[serde(default)]
    pub bleed_damage: i32,
    pub is_kill: bool,
    pub hit_zone: Option<HitZone>,
    pub from_pos: (i32, i32),
    pub to_pos: (i32, i32),
    pub push_dest: Option<(i32, i32)>,
    pub wall_slam: bool,
    pub wall_slam_damage: i32,
    pub interrupted: bool,
    pub staggered: bool,
    pub is_cleave: bool,
    pub grazed: bool,
    pub friendly_fire: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionPreview {
    pub action_kind: String,
    pub ticks_elapsed: u64,
    pub player_hp_before: i32,
    pub player_hp_after: i32,
    pub player_hp_loss: i32,
    pub player_block_saved: i32,
    pub player_blocked: bool,
    pub player_parried: bool,
    pub player_grazed: bool,
    pub player_dodged: bool,
    pub player_too_slow: bool,
    pub player_from: (i32, i32),
    pub player_dest: (i32, i32),
    pub player_push_dest: Option<(i32, i32)>,
    pub player_wall_slam: bool,
    pub player_hit_zone: Option<HitZone>,
    pub targets: Vec<TargetOutcomePreview>,
    #[serde(default)]
    pub spell_tiles: Vec<(i32, i32)>,
    #[serde(default)]
    pub spell_tier: u8,
    #[serde(default)]
    pub spell_safe_tier: u8,
    #[serde(default)]
    pub spell_overchanneling: bool,
    #[serde(default)]
    pub spell_backlash_damage: i32,
    #[serde(default)]
    pub spell_backlash_stamina: i32,
    #[serde(default)]
    pub spell_detonated: bool,
    #[serde(default)]
    pub spell_detonation_reason: Option<String>,
    #[serde(default)]
    pub spell_direct_damage: i32,
    #[serde(default)]
    pub spell_stamina_cost: i32,
}

/// Pure dry-run preview: clones `state`, executes `action` until the player's next turn,
/// and reports the exact deterministic outcome diff for player and enemies.
pub fn preview_action(
    state: &GameState,
    reg: &ContentRegistry,
    action: &PlayerAction,
) -> ActionPreview {
    let action_kind = match action {
        PlayerAction::Move { .. } => "move",
        PlayerAction::Wait => "block",
        PlayerAction::Attack { .. } => "attack",
        PlayerAction::OpenSpell { .. } => "spell_open",
        PlayerAction::FeedSpell => "spell_feed",
        PlayerAction::ReleaseSpell => "spell_release",
        PlayerAction::CancelSpell => "spell_cancel",
        _ => "other",
    }
    .to_string();

    let Some(p_before) = state.player() else {
        return ActionPreview {
            action_kind,
            ticks_elapsed: 0,
            player_hp_before: 0,
            player_hp_after: 0,
            player_hp_loss: 0,
            player_block_saved: 0,
            player_blocked: false,
            player_parried: false,
            player_grazed: false,
            player_dodged: false,
            player_too_slow: false,
            player_from: (0, 0),
            player_dest: (0, 0),
            player_push_dest: None,
            player_wall_slam: false,
            player_hit_zone: None,
            targets: Vec::new(),
            spell_tiles: Vec::new(),
            spell_tier: 0,
            spell_safe_tier: 0,
            spell_overchanneling: false,
            spell_backlash_damage: 0,
            spell_backlash_stamina: 0,
            spell_detonated: false,
            spell_detonation_reason: None,
            spell_direct_damage: 0,
            spell_stamina_cost: 0,
        };
    };

    let p_id = p_before.id;
    let p_hp_before = p_before.hp;
    let p_stamina_before = p_before.stamina;
    let p_safe_tier = p_before.safe_containment_tier(reg);
    let p_from = (p_before.footprint.x, p_before.footprint.y);
    let tick_before = state.world_tick;

    // Record which active telegraphs overlapped the player BEFORE the action
    let threats_before: Vec<(u64, u64)> = state
        .actors
        .iter()
        .filter(|a| a.is_alive() && !a.is_player)
        .filter_map(|a| {
            let tel = a.telegraph.as_ref()?;
            let overlaps = tel
                .target_tiles
                .iter()
                .any(|&(tx, ty)| p_before.footprint.contains(tx, ty));
            if overlaps {
                Some((a.id, tel.executes_at_tick))
            } else {
                None
            }
        })
        .collect();

    let mut before_actors: BTreeMap<u64, (String, i32, (i32, i32), bool)> = BTreeMap::new();
    for a in &state.actors {
        if !a.is_player {
            before_actors.insert(
                a.id,
                (
                    a.name.clone(),
                    a.hp,
                    (a.footprint.x, a.footprint.y),
                    a.is_staggered_at(tick_before),
                ),
            );
        }
    }

    let mut sim = state.clone();
    let events = step_action(&mut sim, reg, action.clone());
    let ticks_elapsed = sim.world_tick.saturating_sub(tick_before);

    let p_after = sim.player();
    let p_hp_after = p_after.map(|p| p.hp).unwrap_or(0);
    let p_hp_loss = (p_hp_before - p_hp_after).max(0);
    let p_dest = p_after
        .map(|p| (p.footprint.x, p.footprint.y))
        .unwrap_or(p_from);

    let mut player_block_saved = 0i32;
    let mut player_blocked = false;
    let mut player_parried = false;
    let mut player_grazed = false;
    let mut player_wall_slam = false;
    let mut player_push_dest: Option<(i32, i32)> = None;
    let mut player_hit_zone: Option<HitZone> = None;
    let mut executed_threat_ids: Vec<u64> = Vec::new();
    let mut player_hit_by_threat = false;
    let mut pending_push_pos: BTreeMap<u64, (i32, i32)> = BTreeMap::new();
    let mut spell_tiles: Vec<(i32, i32)> = Vec::new();
    let mut spell_tier: u8 = 0;
    let mut spell_overchanneling = false;
    let mut spell_backlash_damage = 0i32;
    let mut spell_backlash_stamina = 0i32;
    let mut spell_detonated = false;
    let mut spell_detonation_reason: Option<String> = None;
    let mut spell_direct_damage = 0i32;
    let mut has_spell_damage = false;

    // Track per-target combat details from events
    struct TargetEvAcc {
        attack_damage: i32,
        hit_zone: Option<HitZone>,
        wall_slam: bool,
        wall_slam_damage: i32,
        interrupted: bool,
        is_cleave: bool,
        grazed: bool,
        friendly_fire: bool,
        push_dest: Option<(i32, i32)>,
    }
    let mut target_acc: BTreeMap<u64, TargetEvAcc> = BTreeMap::new();

    for ev in &events {
        match ev {
            GameEvent::TelegraphExecuted { actor_id, .. } => {
                executed_threat_ids.push(*actor_id);
            }
            GameEvent::AttackResolved {
                attacker_id,
                defender_id,
                outcome,
                ..
            } => {
                if *defender_id == p_id {
                    player_hit_zone = Some(outcome.hit_zone);
                    if outcome.blocked {
                        player_blocked = true;
                        player_block_saved += outcome.block_mitigated;
                    }
                    if outcome.parried {
                        player_parried = true;
                    }
                    if outcome.grazed {
                        player_grazed = true;
                    }
                    if outcome.wall_slam_damage > 0 {
                        player_wall_slam = true;
                    }
                    if outcome.knocked_back && !outcome.blocked && !outcome.parried {
                        if let Some(pos) = pending_push_pos.remove(&p_id) {
                            player_push_dest = Some(pos);
                        }
                    }
                    if threats_before.iter().any(|&(tid, _)| tid == *attacker_id)
                        && !outcome.parried
                    {
                        player_hit_by_threat = true;
                    }
                } else {
                    let acc = target_acc.entry(*defender_id).or_insert(TargetEvAcc {
                        attack_damage: 0,
                        hit_zone: None,
                        wall_slam: false,
                        wall_slam_damage: 0,
                        interrupted: false,
                        is_cleave: false,
                        grazed: false,
                        friendly_fire: false,
                        push_dest: None,
                    });
                    acc.attack_damage += outcome.total_damage;
                    acc.hit_zone = Some(outcome.hit_zone);
                    if outcome.wall_slam_damage > 0 {
                        acc.wall_slam = true;
                        acc.wall_slam_damage += outcome.wall_slam_damage;
                    }
                    if outcome.knocked_back && !outcome.blocked && !outcome.parried {
                        if let Some(pos) = pending_push_pos.remove(defender_id) {
                            acc.push_dest = Some(pos);
                        }
                    }
                    if outcome.interrupted {
                        acc.interrupted = true;
                    }
                    if outcome.is_cleave {
                        acc.is_cleave = true;
                    }
                    if outcome.grazed {
                        acc.grazed = true;
                    }
                    if *attacker_id != p_id {
                        acc.friendly_fire = true;
                    }
                }
            }
            GameEvent::Moved {
                actor_id,
                x,
                y,
                duration_ticks,
                ..
            } => {
                // Record candidate knockback destination; confirmed only when AttackResolved sets `knocked_back`.
                if *duration_ticks == 24 {
                    pending_push_pos.insert(*actor_id, (*x, *y));
                }
            }
            GameEvent::SpellOpened {
                actor_id,
                tier,
                overchanneling,
                ..
            } if *actor_id == p_id => {
                spell_tier = *tier;
                spell_overchanneling = *overchanneling;
            }
            GameEvent::SpellFed {
                actor_id,
                tier,
                overchanneling,
                backlash_damage,
                backlash_stamina,
                ..
            } if *actor_id == p_id => {
                spell_tier = *tier;
                spell_overchanneling = *overchanneling;
                spell_backlash_damage += *backlash_damage;
                spell_backlash_stamina += *backlash_stamina;
            }
            GameEvent::SpellReleased {
                actor_id,
                tier,
                affected_tiles,
                ..
            } if *actor_id == p_id => {
                spell_tier = *tier;
                spell_tiles = affected_tiles.clone();
                has_spell_damage = true;
            }
            GameEvent::SpellDetonated {
                actor_id,
                tier,
                reason,
                affected_tiles,
                ..
            } if *actor_id == p_id => {
                spell_tier = *tier;
                spell_detonated = true;
                spell_overchanneling = true;
                spell_detonation_reason = Some(reason.clone());
                spell_tiles = affected_tiles.clone();
                has_spell_damage = true;
            }
            GameEvent::HazardBurnTick { .. } => {
                has_spell_damage = true;
            }
            _ => {}
        }
    }

    let threatened_executed = threats_before
        .iter()
        .any(|&(tid, _)| executed_threat_ids.contains(&tid));
    let is_move = matches!(action, PlayerAction::Move { .. });
    let player_dodged = is_move
        && threatened_executed
        && !player_hit_by_threat
        && !player_parried
        && !player_blocked;
    let player_too_slow =
        is_move && threatened_executed && player_hit_by_threat && !player_grazed && !player_blocked;

    // Build target diffs for every non-player actor affected by damage, push, or stagger
    let mut targets = Vec::new();
    for a in &sim.actors {
        if a.is_player {
            continue;
        }
        let Some((name, hp_before, from_pos, _was_stag)) = before_actors.get(&a.id) else {
            continue;
        };
        let hp_after = a.hp;
        let damage = (*hp_before - hp_after).max(0);
        let to_pos = (a.footprint.x, a.footprint.y);
        let acc = target_acc.remove(&a.id);
        let staggered = a.is_staggered_at(sim.world_tick);
        let touched = damage > 0
            || acc.is_some()
            || (staggered && !before_actors.get(&a.id).is_some_and(|x| x.3));
        if !touched {
            continue;
        }
        let (
            attack_damage,
            hit_zone,
            wall_slam,
            wall_slam_damage,
            interrupted,
            is_cleave,
            grazed,
            friendly_fire,
            push_dest,
        ) = if let Some(c) = acc {
            (
                c.attack_damage,
                c.hit_zone,
                c.wall_slam,
                c.wall_slam_damage,
                c.interrupted,
                c.is_cleave,
                c.grazed,
                c.friendly_fire,
                c.push_dest,
            )
        } else {
            (0, None, false, 0, false, false, false, false, None)
        };
        let push_dest = push_dest.filter(|&pd| pd != *from_pos && to_pos != *from_pos);
        let (attack_damage, bleed_damage) = if attack_damage == 0 && has_spell_damage {
            (damage, 0)
        } else {
            (attack_damage, (damage - attack_damage).max(0))
        };
        targets.push(TargetOutcomePreview {
            actor_id: a.id,
            actor_name: name.clone(),
            hp_before: *hp_before,
            hp_after,
            damage,
            attack_damage,
            bleed_damage,
            is_kill: hp_after <= 0 && *hp_before > 0,
            hit_zone,
            from_pos: *from_pos,
            to_pos,
            push_dest,
            wall_slam,
            wall_slam_damage,
            interrupted,
            staggered,
            is_cleave,
            grazed,
            friendly_fire,
        });
    }

    // If the action opened or fed a rift without detonating, expose the resulting blast footprint and direct damage.
    if let Some(pa) = sim.player() {
        if let Some(ch) = &pa.channeling {
            if let Some(sp) = reg.magic.spell(&ch.spell_id) {
                if let Some(td) = sp.tier_def(ch.tier) {
                    if spell_tiles.is_empty() {
                        spell_tiles = compute_spell_tiles(
                            &sim.grid,
                            pa.footprint,
                            sp,
                            td,
                            ch.target_x,
                            ch.target_y,
                            ch.aim_dir,
                        );
                    }
                    spell_tier = ch.tier;
                    spell_overchanneling = ch.tier > p_safe_tier;
                    spell_direct_damage = compute_spell_damage(td, pa.effective_arcane_skill(reg));
                }
            }
        }
    } else if spell_direct_damage == 0 {
        if let Some(ch) = &p_before.channeling {
            if let Some(sp) = reg.magic.spell(&ch.spell_id) {
                if let Some(td) = sp.tier_def(ch.tier) {
                    spell_direct_damage = compute_spell_damage(td, p_before.effective_arcane_skill(reg));
                }
            }
        }
    }
    if spell_direct_damage == 0 {
        if let Some(ch) = &p_before.channeling {
            if let Some(sp) = reg.magic.spell(&ch.spell_id) {
                if let Some(td) = sp.tier_def(ch.tier) {
                    spell_direct_damage = compute_spell_damage(td, p_before.effective_arcane_skill(reg));
                }
            }
        }
    }
    let p_stamina_after = sim.player().map(|p| p.stamina).unwrap_or(0);
    let spell_stamina_cost = (p_stamina_before - p_stamina_after).max(0);

    let player_push_dest = player_push_dest.filter(|&pd| pd != p_from && p_dest != p_from);
    ActionPreview {
        action_kind,
        ticks_elapsed,
        player_hp_before: p_hp_before,
        player_hp_after: p_hp_after,
        player_hp_loss: p_hp_loss,
        player_block_saved,
        player_blocked,
        player_parried,
        player_grazed,
        player_dodged,
        player_too_slow,
        player_from: p_from,
        player_dest: p_dest,
        player_push_dest,
        player_wall_slam,
        player_hit_zone,
        targets,
        spell_tiles,
        spell_tier,
        spell_safe_tier: p_safe_tier,
        spell_overchanneling,
        spell_backlash_damage,
        spell_backlash_stamina,
        spell_detonated,
        spell_detonation_reason,
        spell_direct_damage,
        spell_stamina_cost,
    }
}
