use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::game::{step_action, GameEvent, GameState, PlayerAction};
use crate::items::{ContentRegistry, HitZone, SkillKind};
use crate::magic::{
    compute_school_backlash, compute_spell_damage_at_distance, compute_spell_tiles_scaled,
    distance_attenuation_multipliers,
};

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
    #[serde(default)]
    pub actor_collision: bool,
    #[serde(default)]
    pub shoved_into_hazard: bool,
    pub interrupted: bool,
    pub staggered: bool,
    pub is_cleave: bool,
    pub grazed: bool,
    pub friendly_fire: bool,
    #[serde(default)]
    pub recoiled: bool,
    #[serde(default)]
    pub off_balance: bool,
    #[serde(default)]
    pub winded: bool,
    #[serde(default)]
    pub prone: bool,
    #[serde(default)]
    pub flanked: bool,
    #[serde(default)]
    pub opening_hit: bool,
    #[serde(default)]
    pub shielded_front: bool,
    #[serde(default)]
    pub cqc_pressured: bool,
    #[serde(default)]
    pub guard_crushed: bool,
    #[serde(default)]
    pub stamina_drained: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectedTelegraph {
    pub actor_id: u64,
    pub actor_name: String,
    pub attack_name: String,
    pub tiles: Vec<(i32, i32)>,
    pub is_ranged: bool,
    pub is_crushing: bool,
    pub ticks_until: u64,
    pub is_new: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionPreview {
    pub action_kind: String,
    pub ticks_elapsed: u64,
    pub player_hp_before: i32,
    pub player_hp_after: i32,
    pub player_hp_loss: i32,
    #[serde(default)]
    pub player_stamina_before: i32,
    #[serde(default)]
    pub player_stamina_after: i32,
    #[serde(default)]
    pub player_stamina_cost: i32,
    #[serde(default)]
    pub player_stamina_delta: i32,
    pub player_block_saved: i32,
    pub player_blocked: bool,
    pub player_parried: bool,
    #[serde(default)]
    pub player_guard_crushed: bool,
    pub player_grazed: bool,
    pub player_dodged: bool,
    pub player_too_slow: bool,
    pub player_from: (i32, i32),
    pub player_dest: (i32, i32),
    pub player_push_dest: Option<(i32, i32)>,
    pub player_wall_slam: bool,
    #[serde(default)]
    pub player_wall_slam_damage: i32,
    #[serde(default)]
    pub player_is_prone_before: bool,
    #[serde(default)]
    pub player_is_prone_after: bool,
    #[serde(default)]
    pub player_lands_prone: bool,
    #[serde(default)]
    pub player_knocked_prone_by_hit: bool,
    #[serde(default)]
    pub player_incoming_hits: u32,
    #[serde(default)]
    pub player_stood_up: bool,
    #[serde(default)]
    pub is_trade: bool,
    #[serde(default)]
    pub projected_telegraphs: Vec<ProjectedTelegraph>,
    #[serde(default)]
    pub parry_recoil_target_id: Option<u64>,
    #[serde(default)]
    pub parry_recoil_wall_slam: bool,
    #[serde(default)]
    pub parry_recoil_dest: Option<(i32, i32)>,
    #[serde(default)]
    pub shield_recoil_target_id: Option<u64>,
    #[serde(default)]
    pub equip_load_tier: String,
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
    #[serde(default)]
    pub spell_shaping_strain: u32,
    #[serde(default)]
    pub spell_is_directional: bool,
    #[serde(default)]
    pub spell_out_of_reach: bool,
    #[serde(default)]
    pub spell_max_reach: u32,
    #[serde(default)]
    pub spell_origin_dist: u32,
    #[serde(default)]
    pub spell_min_breakthrough_tier: u8,
    #[serde(default)]
    pub spell_is_unformed: bool,
    #[serde(default)]
    pub spell_is_kinetic: bool,
    #[serde(default)]
    pub spell_backlash_stagger_ticks: u64,
    #[serde(default)]
    pub spell_swept_flame_tiles: Vec<(i32, i32)>,
    #[serde(default)]
    pub spell_displaced_smoke_tiles: Vec<(i32, i32)>,
    #[serde(default)]
    pub spell_affected_doors: Vec<u32>,
    #[serde(default)]
    pub spell_projected_targets: Vec<TargetOutcomePreview>,
}

/// Pure dry-run preview: clones `state`, executes `action` until the player's next turn,
/// and reports the exact deterministic outcome diff for player and enemies.
pub fn preview_action(
    state: &GameState,
    reg: &ContentRegistry,
    action: &PlayerAction,
) -> ActionPreview {
    let mut action_kind = match action {
        PlayerAction::Move { .. } => "move",
        PlayerAction::SwapWithAlly { .. } => "swap",
        PlayerAction::Dive { .. } => "dive",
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
            player_stamina_before: 0,
            player_stamina_after: 0,
            player_stamina_cost: 0,
            player_stamina_delta: 0,
            player_block_saved: 0,
            player_blocked: false,
            player_parried: false,
            player_guard_crushed: false,
            player_grazed: false,
            player_dodged: false,
            player_too_slow: false,
            player_from: (0, 0),
            player_dest: (0, 0),
            player_push_dest: None,
            player_wall_slam: false,
            player_wall_slam_damage: 0,
            player_is_prone_before: false,
            player_is_prone_after: false,
            player_lands_prone: false,
            player_knocked_prone_by_hit: false,
            player_incoming_hits: 0,
            player_stood_up: false,
            is_trade: false,
            projected_telegraphs: Vec::new(),
            parry_recoil_target_id: None,
            parry_recoil_wall_slam: false,
            parry_recoil_dest: None,
            shield_recoil_target_id: None,
            equip_load_tier: "Light".to_string(),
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
            spell_shaping_strain: 0,
            spell_is_directional: false,
            spell_out_of_reach: false,
            spell_max_reach: 0,
            spell_origin_dist: 0,
            spell_min_breakthrough_tier: 1,
            spell_is_unformed: false,
            spell_is_kinetic: false,
            spell_backlash_stagger_ticks: 0,
            spell_swept_flame_tiles: Vec::new(),
            spell_displaced_smoke_tiles: Vec::new(),
            spell_affected_doors: Vec::new(),
            spell_projected_targets: Vec::new(),
        };
    };

    let p_id = p_before.id;
    let p_hp_before = p_before.hp;
    let p_stamina_before = p_before.stamina;
    let p_is_prone_before = p_before.is_prone;
    let equip_load_tier = p_before.equip_load_tier(reg).label().to_string();
    let active_spell_id: Option<&str> = match action {
        PlayerAction::OpenSpell { spell_id, .. } => Some(spell_id.as_str()),
        _ => p_before.channeling.as_ref().map(|c| c.spell_id.as_str()),
    };
    let spell_skill = active_spell_id
        .map(|sid| p_before.spell_skill(sid, reg))
        .unwrap_or(SkillKind::Arcane);
    let spell_is_kinetic = active_spell_id
        .and_then(|sid| reg.magic.spell(sid))
        .is_some_and(|sp| sp.kinetic);
    let spell_max_reach = p_before.max_spell_reach_for_skill(spell_skill, reg);
    let (
        mut p_safe_tier,
        mut spell_shaping_strain,
        mut spell_is_directional,
        mut spell_origin_dist,
        mut spell_out_of_reach,
        mut spell_min_breakthrough_tier,
    ) = match action {
        PlayerAction::OpenSpell {
            spell_id,
            target_x,
            target_y,
            force_dx,
            force_dy,
        } => {
            let dist = p_before
                .footprint
                .edge_distance(crate::grid::Footprint::new(*target_x, *target_y, 1, 1));
            let has_force = *force_dx != 0 || *force_dy != 0;
            let max_t = reg
                .magic
                .spell(spell_id)
                .map(|s| s.max_tier().min(reg.magic.containment.max_tier))
                .unwrap_or(reg.magic.containment.max_tier);
            (
                p_before.safe_containment_tier_for_skill(spell_skill, dist, has_force, reg),
                p_before.shaping_strain_for(dist, has_force, reg),
                has_force,
                dist,
                dist > spell_max_reach,
                p_before.min_breakthrough_tier_for_skill(spell_skill, dist, max_t, reg),
            )
        }
        _ => {
            if let Some(ch) = &p_before.channeling {
                let dist = p_before
                    .footprint
                    .edge_distance(crate::grid::Footprint::new(ch.target_x, ch.target_y, 1, 1));
                let has_force = ch.has_directional_force();
                let max_t = reg
                    .magic
                    .spell(&ch.spell_id)
                    .map(|s| s.max_tier().min(reg.magic.containment.max_tier))
                    .unwrap_or(reg.magic.containment.max_tier);
                (
                    p_before.safe_containment_tier_for_skill(spell_skill, dist, has_force, reg),
                    p_before.shaping_strain_for(dist, has_force, reg),
                    has_force,
                    dist,
                    false,
                    p_before.min_breakthrough_tier_for_skill(spell_skill, dist, max_t, reg),
                )
            } else {
                (p_before.safe_containment_tier(reg), 0, false, 0, false, 1)
            }
        }
    };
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
    let mut player_guard_crushed = false;
    let mut player_grazed = false;
    let mut player_wall_slam = false;
    let mut player_wall_slam_damage = 0i32;
    let mut player_incoming_hits = 0u32;
    let mut player_knocked_prone_by_hit = false;
    let mut player_push_dest: Option<(i32, i32)> = None;
    let mut player_hit_zone: Option<HitZone> = None;
    let mut parry_recoil_target_id: Option<u64> = None;
    let mut parry_recoil_wall_slam = false;
    let mut parry_recoil_dest: Option<(i32, i32)> = None;
    let mut shield_recoil_target_id: Option<u64> = None;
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
    let mut spell_swept_flame_tiles: Vec<(i32, i32)> = Vec::new();
    let mut spell_displaced_smoke_tiles: Vec<(i32, i32)> = Vec::new();
    let mut spell_affected_doors: Vec<u32> = Vec::new();

    // Track per-target combat details from events
    struct TargetEvAcc {
        attack_damage: i32,
        hit_zone: Option<HitZone>,
        wall_slam: bool,
        wall_slam_damage: i32,
        actor_collision: bool,
        shoved_into_hazard: bool,
        interrupted: bool,
        is_cleave: bool,
        grazed: bool,
        friendly_fire: bool,
        push_dest: Option<(i32, i32)>,
        recoiled: bool,
        flanked: bool,
        opening_hit: bool,
        shielded_front: bool,
        cqc_pressured: bool,
        guard_crushed: bool,
        stamina_drained: i32,
    }
    let mut target_acc: BTreeMap<u64, TargetEvAcc> = BTreeMap::new();

    for ev in &events {
        match ev {
            GameEvent::ActorSwapped {
                actor_a_id,
                actor_b_id,
                ..
            } if *actor_a_id == p_id || *actor_b_id == p_id => {
                action_kind = "swap".to_string();
            }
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
                    if outcome.guard_crushed {
                        player_guard_crushed = true;
                    }
                    if outcome.grazed {
                        player_grazed = true;
                    }
                    if outcome.wall_slam_damage > 0 {
                        player_wall_slam = true;
                        player_wall_slam_damage += outcome.wall_slam_damage;
                    }
                    if outcome.total_damage > 0 {
                        player_incoming_hits += 1;
                    }
                    if outcome.defender_prone_applied {
                        player_knocked_prone_by_hit = true;
                    }
                    if outcome.knocked_back && (!outcome.blocked || outcome.guard_crushed) && !outcome.parried {
                        if let Some(pos) = pending_push_pos.remove(&p_id) {
                            player_push_dest = Some(pos);
                        }
                    }
                    if outcome.attacker_recoiled && *attacker_id != p_id {
                        let rpos = pending_push_pos.remove(attacker_id);
                        if outcome.parried {
                            parry_recoil_target_id = Some(*attacker_id);
                            parry_recoil_dest = rpos;
                            if outcome.attacker_recoil_wall_slam > 0 {
                                parry_recoil_wall_slam = true;
                            }
                        } else {
                            shield_recoil_target_id = Some(*attacker_id);
                        }
                        let acc = target_acc.entry(*attacker_id).or_insert(TargetEvAcc {
                            attack_damage: 0,
                            hit_zone: None,
                            wall_slam: false,
                            wall_slam_damage: 0,
                            actor_collision: false,
                            shoved_into_hazard: false,
                            interrupted: false,
                            is_cleave: false,
                            grazed: false,
                            friendly_fire: false,
                            push_dest: None,
                            recoiled: false,
                            flanked: false,
                            opening_hit: false,
                            shielded_front: false,
                            cqc_pressured: false,
                            guard_crushed: false,
                            stamina_drained: 0,
                        });
                        acc.recoiled = true;
                        if let Some(pos) = rpos {
                            acc.push_dest = Some(pos);
                        }
                        if outcome.attacker_recoil_wall_slam > 0 {
                            acc.wall_slam = true;
                            acc.wall_slam_damage += outcome.attacker_recoil_wall_slam;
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
                        actor_collision: false,
                        shoved_into_hazard: false,
                        interrupted: false,
                        is_cleave: false,
                        grazed: false,
                        friendly_fire: false,
                        push_dest: None,
                        recoiled: false,
                        flanked: false,
                        opening_hit: false,
                        shielded_front: false,
                        cqc_pressured: false,
                        guard_crushed: false,
                        stamina_drained: 0,
                    });
                    acc.attack_damage += outcome.total_damage;
                    acc.hit_zone = Some(outcome.hit_zone);
                    if outcome.wall_slam_damage > 0 {
                        acc.wall_slam = true;
                        acc.wall_slam_damage += outcome.wall_slam_damage;
                    }
                    if outcome.knocked_back && (!outcome.blocked || outcome.guard_crushed) && !outcome.parried {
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
                    if outcome.flanked {
                        acc.flanked = true;
                    }
                    if outcome.opening_hit {
                        acc.opening_hit = true;
                    }
                    if outcome.shielded_front {
                        acc.shielded_front = true;
                    }
                    if outcome.cqc_pressured {
                        acc.cqc_pressured = true;
                    }
                    if outcome.guard_crushed {
                        acc.guard_crushed = true;
                    }
                    acc.stamina_drained += outcome.defender_stamina_drained;
                    let atk_is_ally = state
                        .actors
                        .iter()
                        .find(|x| x.id == *attacker_id)
                        .is_some_and(|x| x.is_player_ally);
                    let def_is_friendly = state
                        .actors
                        .iter()
                        .find(|x| x.id == *defender_id)
                        .is_some_and(|x| x.is_player_ally || x.disposition == crate::actor::Disposition::Friendly);
                    // Friendly fire is either player/ally hitting a friendly/ally, or a hostile
                    // hitting another hostile (e.g. an ogre sweeping a bandit). An ally attacking
                    // a hostile enemy (or a hostile enemy attacking an ally) is normal combat.
                    if ((*attacker_id == p_id || atk_is_ally) && def_is_friendly)
                        || (*attacker_id != p_id && !atk_is_ally && !def_is_friendly)
                    {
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
            GameEvent::ForceActorPushed {
                actor_id,
                from_x,
                from_y,
                to_x,
                to_y,
                wall_slam,
                wall_slam_damage,
                collided_with_actor_id,
                shoved_into_hazard,
                interrupted,
                ..
            } => {
                has_spell_damage = true;
                if *actor_id != p_id {
                    let acc = target_acc.entry(*actor_id).or_insert(TargetEvAcc {
                        attack_damage: 0,
                        hit_zone: None,
                        wall_slam: false,
                        wall_slam_damage: 0,
                        actor_collision: false,
                        shoved_into_hazard: false,
                        interrupted: false,
                        is_cleave: false,
                        grazed: false,
                        friendly_fire: false,
                        push_dest: None,
                        recoiled: false,
                        flanked: false,
                        opening_hit: false,
                        shielded_front: false,
                        cqc_pressured: false,
                        guard_crushed: false,
                        stamina_drained: 0,
                    });
                    if (*to_x, *to_y) != (*from_x, *from_y) {
                        acc.push_dest = Some((*to_x, *to_y));
                    }
                    if *wall_slam {
                        acc.wall_slam = true;
                        acc.wall_slam_damage += *wall_slam_damage;
                    }
                    if collided_with_actor_id.is_some() {
                        acc.actor_collision = true;
                    }
                    if *shoved_into_hazard {
                        acc.shoved_into_hazard = true;
                    }
                    if *interrupted {
                        acc.interrupted = true;
                    }
                }
                if let Some(other_id) = collided_with_actor_id {
                    if *other_id != p_id {
                        let oacc = target_acc.entry(*other_id).or_insert(TargetEvAcc {
                            attack_damage: 0,
                            hit_zone: None,
                            wall_slam: false,
                            wall_slam_damage: 0,
                            actor_collision: false,
                            shoved_into_hazard: false,
                            interrupted: false,
                            is_cleave: false,
                            grazed: false,
                            friendly_fire: false,
                            push_dest: None,
                            recoiled: false,
                            flanked: false,
                            opening_hit: false,
                            shielded_front: false,
                            cqc_pressured: false,
                            guard_crushed: false,
                            stamina_drained: 0,
                        });
                        oacc.actor_collision = true;
                    }
                }
            }
            GameEvent::ForceWorldEffect {
                swept_flame_tiles,
                displaced_smoke_tiles,
                affected_door_ids,
                ..
            } => {
                spell_swept_flame_tiles = swept_flame_tiles.clone();
                spell_displaced_smoke_tiles = displaced_smoke_tiles.clone();
                spell_affected_doors = affected_door_ids.clone();
            }
            _ => {}
        }
    }

    let threatened_executed = threats_before
        .iter()
        .any(|&(tid, _)| executed_threat_ids.contains(&tid));
    let is_evasion_move = matches!(action, PlayerAction::Move { .. } | PlayerAction::Dive { .. });
    let player_dodged = is_evasion_move
        && threatened_executed
        && !player_hit_by_threat
        && !player_parried
        && !player_blocked;
    let player_too_slow = is_evasion_move
        && threatened_executed
        && player_hit_by_threat
        && !player_grazed
        && !player_blocked;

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
        let off_balance = a.is_off_balance_at(sim.world_tick);
        let winded = a.is_winded_at(sim.world_tick, reg);
        let prone = a.is_prone;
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
            actor_collision,
            shoved_into_hazard,
            interrupted,
            is_cleave,
            grazed,
            friendly_fire,
            push_dest,
            recoiled,
            flanked,
            opening_hit,
            shielded_front,
            cqc_pressured,
            guard_crushed,
            stamina_drained,
        ) = if let Some(c) = acc {
            (
                c.attack_damage,
                c.hit_zone,
                c.wall_slam,
                c.wall_slam_damage,
                c.actor_collision,
                c.shoved_into_hazard,
                c.interrupted,
                c.is_cleave,
                c.grazed,
                c.friendly_fire,
                c.push_dest,
                c.recoiled,
                c.flanked,
                c.opening_hit,
                c.shielded_front,
                c.cqc_pressured,
                c.guard_crushed,
                c.stamina_drained,
            )
        } else {
            (
                0, None, false, 0, false, false, false, false, false, false, None, false, false,
                false, false, false, false, 0,
            )
        };
        let friendly_fire = friendly_fire
            || (has_spell_damage
                && damage > 0
                && (a.is_player_ally || a.disposition == crate::actor::Disposition::Friendly));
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
            actor_collision,
            shoved_into_hazard,
            interrupted,
            staggered,
            is_cleave,
            grazed,
            friendly_fire,
            recoiled,
            off_balance,
            winded,
            prone,
            flanked,
            opening_hit,
            shielded_front,
            cqc_pressured,
            guard_crushed,
            stamina_drained,
        });
    }

    // If the action opened or fed a rift without detonating, expose the resulting attenuated blast footprint and damage.
    let mut spell_is_unformed = false;
    let mut spell_backlash_stagger_ticks = 0u64;
    let mut spell_projected_targets: Vec<TargetOutcomePreview> = Vec::new();
    if let Some(pa) = sim.player() {
        if let Some(ch) = &pa.channeling {
            if let Some(sp) = reg.magic.spell(&ch.spell_id) {
                if let Some(td) = sp.tier_def(ch.tier) {
                    let sc = reg.magic.school(&sp.school_id);
                    let sk = sc.map(|s| s.skill).unwrap_or(SkillKind::Arcane);
                    let dist = pa
                        .footprint
                        .edge_distance(crate::grid::Footprint::new(ch.target_x, ch.target_y, 1, 1));
                    let eff_sk = pa.effective_magic_skill(sk, reg);
                    let (_, spread_mult) =
                        distance_attenuation_multipliers(dist, eff_sk, &reg.magic.attenuation);
                    if spell_tiles.is_empty() {
                        spell_tiles = compute_spell_tiles_scaled(
                            &sim.grid,
                            pa.footprint,
                            sp,
                            td,
                            ch.target_x,
                            ch.target_y,
                            ch.aim_dir,
                            ch.force_dx,
                            ch.force_dy,
                            spread_mult,
                        );
                    }
                    let has_force = ch.has_directional_force();
                    let max_t = sp.max_tier().min(reg.magic.containment.max_tier);
                    p_safe_tier = pa.safe_containment_tier_for_skill(sk, dist, has_force, reg);
                    spell_shaping_strain = pa.shaping_strain_for(dist, has_force, reg);
                    spell_is_directional = has_force;
                    spell_origin_dist = dist;
                    spell_out_of_reach = false;
                    spell_min_breakthrough_tier =
                        pa.min_breakthrough_tier_for_skill(sk, dist, max_t, reg);
                    spell_tier = ch.tier;
                    spell_is_unformed = ch.tier < spell_min_breakthrough_tier;
                    spell_overchanneling = ch.tier > p_safe_tier;
                    if spell_overchanneling {
                        let (_, _, stag) = compute_school_backlash(
                            ch.tier,
                            p_safe_tier,
                            sc,
                            &reg.magic.containment,
                        );
                        spell_backlash_stagger_ticks = stag;
                    }
                    spell_direct_damage = if spell_is_unformed {
                        0
                    } else {
                        compute_spell_damage_at_distance(td, eff_sk, dist, &reg.magic.attenuation)
                    };
                }
            }
        }
    }
    if spell_direct_damage == 0 && !spell_is_unformed {
        if let Some(ch) = &p_before.channeling {
            if let Some(sp) = reg.magic.spell(&ch.spell_id) {
                if let Some(td) = sp.tier_def(ch.tier) {
                    let sk = p_before.spell_skill(&ch.spell_id, reg);
                    let dist = p_before
                        .footprint
                        .edge_distance(crate::grid::Footprint::new(ch.target_x, ch.target_y, 1, 1));
                    let max_t = sp.max_tier().min(reg.magic.containment.max_tier);
                    let req = p_before.min_breakthrough_tier_for_skill(sk, dist, max_t, reg);
                    spell_min_breakthrough_tier = req;
                    if ch.tier < req {
                        spell_is_unformed = true;
                    } else {
                        spell_direct_damage = compute_spell_damage_at_distance(
                            td,
                            p_before.effective_magic_skill(sk, reg),
                            dist,
                            &reg.magic.attenuation,
                        );
                    }
                }
            }
        }
    }
    // For kinetic OpenSpell / FeedSpell previews (while aiming or hovering Feed), dry-run ReleaseSpell
    // on the post-open/post-feed state to project exact knockback landing tiles, slams, flame waves, smoke, and doors
    // without mutating `targets` (preserving strict 1:1 preview_action <-> step_action parity).
    if spell_is_kinetic
        && matches!(action, PlayerAction::OpenSpell { .. } | PlayerAction::FeedSpell)
        && !spell_out_of_reach
        && !spell_detonated
        && !spell_is_unformed
        && sim.player().is_some_and(|p| p.is_alive() && p.channeling.is_some())
    {
        let rel_prev = preview_action(&sim, reg, &PlayerAction::ReleaseSpell);
        spell_projected_targets = rel_prev.targets;
        spell_swept_flame_tiles = rel_prev.spell_swept_flame_tiles;
        spell_displaced_smoke_tiles = rel_prev.spell_displaced_smoke_tiles;
        spell_affected_doors = rel_prev.spell_affected_doors;
    }
    let p_stamina_after = sim.player().map(|p| p.stamina).unwrap_or(0);
    let p_is_prone_after = sim.player().is_some_and(|p| p.is_prone);
    let player_lands_prone = !p_is_prone_before && p_is_prone_after;
    let player_stood_up = p_is_prone_before && !p_is_prone_after;
    let player_stamina_cost = (p_stamina_before - p_stamina_after).max(0);
    let player_stamina_delta = p_stamina_after - p_stamina_before;
    let spell_stamina_cost = player_stamina_cost;
    let is_trade = matches!(action, PlayerAction::Attack { .. }) && p_hp_loss > 0;

    let prior_tel_ids: std::collections::BTreeSet<(u64, u64)> = state
        .actors
        .iter()
        .filter_map(|a| {
            if a.is_alive() && !a.is_player {
                a.telegraph.as_ref().map(|t| (a.id, t.executes_at_tick))
            } else {
                None
            }
        })
        .collect();
    let mut projected_telegraphs: Vec<ProjectedTelegraph> = Vec::new();
    for a in &sim.actors {
        if !a.is_alive() || a.is_player {
            continue;
        }
        if let Some(ref tel) = a.telegraph {
            if tel.target_tiles.is_empty() {
                continue;
            }
            let is_new = !prior_tel_ids.contains(&(a.id, tel.executes_at_tick));
            projected_telegraphs.push(ProjectedTelegraph {
                actor_id: a.id,
                actor_name: a.name.clone(),
                attack_name: tel.attack_name.clone(),
                tiles: tel.target_tiles.clone(),
                is_ranged: tel.is_ranged,
                is_crushing: crate::combat::is_crushing_attack(tel.stagger_power, reg),
                ticks_until: tel.executes_at_tick.saturating_sub(sim.world_tick),
                is_new,
            });
        }
    }

    let player_push_dest = player_push_dest.filter(|&pd| pd != p_from && p_dest != p_from);
    ActionPreview {
        action_kind,
        ticks_elapsed,
        player_hp_before: p_hp_before,
        player_hp_after: p_hp_after,
        player_hp_loss: p_hp_loss,
        player_stamina_before: p_stamina_before,
        player_stamina_after: p_stamina_after,
        player_stamina_cost,
        player_stamina_delta,
        player_block_saved,
        player_blocked,
        player_parried,
        player_guard_crushed,
        player_grazed,
        player_dodged,
        player_too_slow,
        player_from: p_from,
        player_dest: p_dest,
        player_push_dest,
        player_wall_slam,
        player_wall_slam_damage,
        player_is_prone_before: p_is_prone_before,
        player_is_prone_after: p_is_prone_after,
        player_lands_prone,
        player_knocked_prone_by_hit,
        player_incoming_hits,
        player_stood_up,
        is_trade,
        projected_telegraphs,
        parry_recoil_target_id,
        parry_recoil_wall_slam,
        parry_recoil_dest,
        shield_recoil_target_id,
        equip_load_tier,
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
        spell_shaping_strain,
        spell_is_directional,
        spell_out_of_reach,
        spell_max_reach,
        spell_origin_dist,
        spell_min_breakthrough_tier,
        spell_is_unformed,
        spell_is_kinetic,
        spell_backlash_stagger_ticks,
        spell_swept_flame_tiles,
        spell_displaced_smoke_tiles,
        spell_affected_doors,
        spell_projected_targets,
    }
}
