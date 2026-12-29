use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use rpg_core::{AlertState, Disposition, GameEvent};
use serde::{Deserialize, Serialize};

/// A single broken simulation invariant reported by the Session Log Invariant Auditor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditViolation {
    pub rule: String,
    pub seq: u64,
    pub tick: u64,
    pub entity: String,
    pub reason: String,
}

/// Summary report returned by `audit_session_jsonl` and `audit_session_file`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditReport {
    pub session_id: String,
    pub turns_audited: usize,
    pub bug_pins: usize,
    pub violations: Vec<AuditViolation>,
}

impl AuditReport {
    pub fn is_clean(&self) -> bool {
        self.violations.is_empty()
    }

    pub fn format_summary(&self) -> String {
        let mut out = format!(
            "Session: {} | Turns: {} | BugPins: {} | Violations: {}",
            if self.session_id.is_empty() {
                "<unknown>"
            } else {
                &self.session_id
            },
            self.turns_audited,
            self.bug_pins,
            self.violations.len()
        );
        for v in &self.violations {
            out.push_str(&format!(
                "\n  [{}] seq={} tick={} entity={}: {}",
                v.rule, v.seq, v.tick, v.entity, v.reason
            ));
        }
        out
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuditedPlayerSnapshot {
    pub pos: (i32, i32),
    pub facing: (i32, i32),
    pub hp: i32,
    pub max_hp: i32,
    pub stamina: i32,
    pub max_stamina: i32,
    #[serde(default)]
    pub stealth_active: bool,
    #[serde(default)]
    pub in_shadow: bool,
    #[serde(default)]
    pub room: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuditedEnemySnapshot {
    pub id: u64,
    pub name: String,
    pub role: String,
    #[serde(default)]
    pub faction: String,
    pub pos: (i32, i32),
    pub facing: (i32, i32),
    pub hp: i32,
    pub max_hp: i32,
    pub alert_state: AlertState,
    pub disposition: Disposition,
    #[serde(default)]
    pub action_kind: String,
}

#[derive(Debug, Clone)]
pub struct AuditedTurn {
    pub line_no: usize,
    pub session_index: usize,
    pub seq: u64,
    pub world_tick_before: u64,
    pub world_tick_after: u64,
    pub action_type: Option<String>,
    pub player: Option<AuditedPlayerSnapshot>,
    pub events: Vec<GameEvent>,
    pub enemies: Vec<AuditedEnemySnapshot>,
}

#[derive(Debug, Clone)]
pub struct ParsedSessionLog {
    pub session_id: String,
    pub turns: Vec<AuditedTurn>,
    pub bug_pins: usize,
    pub parse_violations: Vec<AuditViolation>,
}

#[derive(Deserialize)]
struct RawActionTag {
    #[serde(rename = "type", default)]
    kind: String,
}

#[derive(Deserialize)]
struct RawTurnRecord {
    #[serde(default)]
    session_id: String,
    seq: u64,
    world_tick_before: u64,
    world_tick_after: u64,
    #[serde(default)]
    action: Option<RawActionTag>,
    #[serde(default)]
    player: Option<AuditedPlayerSnapshot>,
    #[serde(default)]
    events: Vec<GameEvent>,
    #[serde(default)]
    enemies: Vec<AuditedEnemySnapshot>,
}

/// Type signature for an extensible invariant rule.
/// Adding a new invariant is as simple as implementing a function with this signature
/// and registering it in `DEFAULT_RULES`.
pub type AuditRuleFn = fn(&ParsedSessionLog, &mut Vec<AuditViolation>);

pub const RULE_LOUD_SOUND_AND_WITNESS: &str = "loud_sound_and_allied_witness_awareness";
pub const RULE_NO_HOSTILE_STALLS: &str = "no_hostile_combat_stalls";
pub const RULE_OPEN_PATH_REACHABILITY: &str = "open_path_reachability";
pub const RULE_CRIME_ACCUSATION_INTEGRITY: &str = "crime_to_accusation_integrity";
pub const RULE_CORE_STATE_SANITY: &str = "core_state_sanity";

/// Registry of universal invariants run on every audited session log.
pub const DEFAULT_RULES: &[(&str, AuditRuleFn)] = &[
    (RULE_LOUD_SOUND_AND_WITNESS, check_loud_sound_and_allied_witness_awareness),
    (RULE_NO_HOSTILE_STALLS, check_no_hostile_combat_stalls),
    (RULE_OPEN_PATH_REACHABILITY, check_open_path_reachability),
    (RULE_CRIME_ACCUSATION_INTEGRITY, check_crime_to_accusation_integrity),
    (RULE_CORE_STATE_SANITY, check_core_state_sanity),
];

/// Parses a JSONL session log into a structured representation for auditing.
pub fn parse_session_jsonl(jsonl: &str) -> ParsedSessionLog {
    let mut session_id = String::new();
    let mut turns: Vec<AuditedTurn> = Vec::new();
    let mut bug_pins = 0usize;
    let mut parse_violations = Vec::new();
    let mut session_index = 0usize;

    for (idx, raw_line) in jsonl.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let val: serde_json::Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                parse_violations.push(AuditViolation {
                    rule: RULE_CORE_STATE_SANITY.to_string(),
                    seq: turns.last().map(|t| t.seq).unwrap_or(0),
                    tick: turns.last().map(|t| t.world_tick_after).unwrap_or(0),
                    entity: format!("line:{line_no}"),
                    reason: format!("Corrupted JSONL line: {e}"),
                });
                continue;
            }
        };
        let Some(rec_type) = val.get("record_type").and_then(|v| v.as_str()) else {
            parse_violations.push(AuditViolation {
                rule: RULE_CORE_STATE_SANITY.to_string(),
                seq: turns.last().map(|t| t.seq).unwrap_or(0),
                tick: turns.last().map(|t| t.world_tick_after).unwrap_or(0),
                entity: format!("line:{line_no}"),
                reason: "Missing record_type field".to_string(),
            });
            continue;
        };

        match rec_type {
            "session_start" => {
                session_index += 1;
                if let Some(sid) = val.get("session_id").and_then(|v| v.as_str()) {
                    session_id = sid.to_string();
                }
            }
            "session_reset" => {
                session_index += 1;
            }
            "bug_pin" => {
                bug_pins += 1;
            }
            "turn" => {
                match serde_json::from_value::<RawTurnRecord>(val) {
                    Ok(raw) => {
                        if session_id.is_empty() && !raw.session_id.is_empty() {
                            session_id = raw.session_id;
                        }
                        turns.push(AuditedTurn {
                            line_no,
                            session_index,
                            seq: raw.seq,
                            world_tick_before: raw.world_tick_before,
                            world_tick_after: raw.world_tick_after,
                            action_type: raw.action.map(|a| a.kind).filter(|k| !k.is_empty()),
                            player: raw.player,
                            events: raw.events,
                            enemies: raw.enemies,
                        });
                    }
                    Err(e) => {
                        parse_violations.push(AuditViolation {
                            rule: RULE_CORE_STATE_SANITY.to_string(),
                            seq: turns.last().map(|t| t.seq).unwrap_or(0),
                            tick: turns.last().map(|t| t.world_tick_after).unwrap_or(0),
                            entity: format!("line:{line_no}"),
                            reason: format!("Malformed turn record: {e}"),
                        });
                    }
                }
            }
            other => {
                parse_violations.push(AuditViolation {
                    rule: RULE_CORE_STATE_SANITY.to_string(),
                    seq: turns.last().map(|t| t.seq).unwrap_or(0),
                    tick: turns.last().map(|t| t.world_tick_after).unwrap_or(0),
                    entity: format!("line:{line_no}"),
                    reason: format!("Unknown record_type '{other}'"),
                });
            }
        }
    }

    ParsedSessionLog {
        session_id,
        turns,
        bug_pins,
        parse_violations,
    }
}

/// Runs all default invariant rules against a JSONL session log string.
pub fn audit_session_jsonl(jsonl: &str) -> AuditReport {
    audit_session_jsonl_with_rules(jsonl, DEFAULT_RULES)
}

/// Runs a custom slice of invariant rules against a JSONL session log string.
pub fn audit_session_jsonl_with_rules(jsonl: &str, rules: &[(&str, AuditRuleFn)]) -> AuditReport {
    let parsed = parse_session_jsonl(jsonl);
    let mut violations = parsed.parse_violations.clone();
    for (_name, rule_fn) in rules {
        rule_fn(&parsed, &mut violations);
    }
    AuditReport {
        session_id: parsed.session_id,
        turns_audited: parsed.turns.len(),
        bug_pins: parsed.bug_pins,
        violations,
    }
}

/// Reads a `.jsonl` file from disk and audits it against all universal invariants.
pub fn audit_session_file(path: &Path) -> Result<AuditReport, String> {
    let content = fs::read_to_string(path)
        .map_err(|e| format!("Failed to read '{}': {e}", path.display()))?;
    Ok(audit_session_jsonl(&content))
}

fn chebyshev_dist(a: (i32, i32), b: (i32, i32)) -> i32 {
    (a.0 - b.0).abs().max((a.1 - b.1).abs())
}

fn effective_faction(enemy: &AuditedEnemySnapshot) -> String {
    if !enemy.faction.is_empty() {
        return enemy.faction.clone();
    }
    // Backwards-compatible fallback for older session logs without explicit `faction`.
    if let Some((prefix, _)) = enemy.role.split_once('_') {
        prefix.to_string()
    } else {
        enemy.role.clone()
    }
}

fn is_combatant_role(enemy: &AuditedEnemySnapshot) -> bool {
    enemy.disposition == Disposition::Hostile
        || enemy.role.contains("guard")
        || enemy.role.contains("watch")
        || enemy.role.contains("sentry")
        || enemy.role.contains("warden")
        || enemy.role.contains("captain")
        || enemy.role.contains("patrol")
        || enemy.role.contains("bandit")
        || enemy.role.contains("warlord")
}

/// Rule 1: Loud Sound & Allied Witness Awareness
/// - High-volume blasts/spells (`volume >= 60`) must not be silently ignored by living
///   guards/combatants inside the sound's propagation area.
/// - Faction allies within sight or close earshot (`<= 6` tiles) of an ally taking hostile
///   damage or dying must not remain completely `Unaware`.
fn check_loud_sound_and_allied_witness_awareness(
    log: &ParsedSessionLog,
    violations: &mut Vec<AuditViolation>,
) {
    const LOUD_VOLUME_THRESHOLD: u32 = 60;
    const CLOSE_WITNESS_DIST: i32 = 6;

    let mut prev_enemies: BTreeMap<u64, AuditedEnemySnapshot> = BTreeMap::new();
    let mut prev_session: Option<usize> = None;

    for turn in &log.turns {
        if prev_session != Some(turn.session_index) {
            prev_enemies.clear();
            prev_session = Some(turn.session_index);
        }

        let cur_by_id: BTreeMap<u64, &AuditedEnemySnapshot> =
            turn.enemies.iter().map(|e| (e.id, e)).collect();

        // Map actor_id -> sees_player on this turn, and track actors that were already
        // Suspicious/Alerted during this turn (e.g. alerted by an alarm just before NoiseEmitted,
        // then cooled down later in the same turn).
        let mut sees_player_ids: BTreeSet<u64> = BTreeSet::new();
        let mut was_aware_during_turn: BTreeSet<u64> = BTreeSet::new();
        for ev in &turn.events {
            if let GameEvent::EnemyPerceptionEvaluated {
                actor_id,
                sees_player,
                alert_before,
                ..
            } = ev
            {
                if *sees_player {
                    sees_player_ids.insert(*actor_id);
                }
                if *alert_before != AlertState::Unaware {
                    was_aware_during_turn.insert(*actor_id);
                }
            }
        }

        // (a) Loud sound awareness
        let is_casual_move_noise = turn.action_type.as_deref() == Some("Move");
        for ev in &turn.events {
            if let GameEvent::NoiseEmitted {
                tick,
                origin_x,
                origin_y,
                radius,
                volume,
                tiles,
                heard_by,
                reactions,
                is_distraction,
                ..
            } = ev
            {
                if *volume < LOUD_VOLUME_THRESHOLD {
                    continue;
                }
                let heard_set: BTreeSet<u64> = heard_by.iter().copied().collect();
                let reaction_by_id: BTreeMap<u64, (u32, bool)> = reactions
                    .iter()
                    .map(|r| (r.actor_id, (r.received_volume, r.turned)))
                    .collect();
                let tile_set: BTreeSet<(i32, i32)> = tiles.iter().copied().collect();
                let origin_i = (origin_x.round() as i32, origin_y.round() as i32);

                for enemy in &turn.enemies {
                    if !is_combatant_role(enemy) || enemy.disposition == Disposition::Pacified {
                        continue;
                    }
                    // Friendly village watchmen and neutral bridge guards intentionally ignore
                    // casual player footsteps; still strictly enforce hostile blasts/distractions.
                    if is_casual_move_noise
                        && !*is_distraction
                        && enemy.disposition != Disposition::Hostile
                    {
                        continue;
                    }
                    if enemy.alert_state != AlertState::Unaware
                        || was_aware_during_turn.contains(&enemy.id)
                    {
                        continue;
                    }
                    if heard_set.contains(&enemy.id) {
                        continue;
                    }
                    let inside_sound = if !tile_set.is_empty() {
                        // Check the actor's anchor tile and 2x2 footprint neighborhood against
                        // the actual LOS-attenuated propagated noise tiles.
                        (0..=1).any(|dx| {
                            (0..=1).any(|dy| {
                                tile_set.contains(&(enemy.pos.0 + dx, enemy.pos.1 + dy))
                            })
                        })
                    } else {
                        let dx = enemy.pos.0 as f32 - *origin_x;
                        let dy = enemy.pos.1 as f32 - *origin_y;
                        (dx * dx + dy * dy).sqrt() <= *radius as f32
                    };

                    if !inside_sound {
                        continue;
                    }

                    match reaction_by_id.get(&enemy.id) {
                        None => {
                            // Combatant was inside the propagated noise area yet never evaluated
                            // in `reactions` or `heard_by` (silently deaf).
                            violations.push(AuditViolation {
                                rule: RULE_LOUD_SOUND_AND_WITNESS.to_string(),
                                seq: turn.seq,
                                tick: *tick,
                                entity: format!("actor#{} ({})", enemy.id, enemy.name),
                                reason: format!(
                                    "Combatant at {:?} remained Unaware inside loud noise (volume={}, radius={}, origin={:?}) and was absent from both heard_by and reactions",
                                    enemy.pos, volume, radius, origin_i
                                ),
                            });
                        }
                        Some(&(received_volume, false)) if received_volume >= LOUD_VOLUME_THRESHOLD => {
                            // Received volume exceeded the maximum possible turn threshold (60)
                            // yet the combatant failed to turn or alert.
                            violations.push(AuditViolation {
                                rule: RULE_LOUD_SOUND_AND_WITNESS.to_string(),
                                seq: turn.seq,
                                tick: *tick,
                                entity: format!("actor#{} ({})", enemy.id, enemy.name),
                                reason: format!(
                                    "Combatant at {:?} received loud volume={} (>= {}) from noise at {:?} yet failed to turn and remained Unaware",
                                    enemy.pos, received_volume, LOUD_VOLUME_THRESHOLD, origin_i
                                ),
                            });
                        }
                        Some(_) => {
                            // Legitimate distance/LOS attenuation: actor heard the rumble and
                            // accumulated noise_awareness, but received_volume < turn threshold.
                        }
                    }
                }
            }
        }

        // (b) Allied witness awareness when an ally takes hostile damage or dies
        let mut harmed_allies: Vec<(u64, String, String, (i32, i32), u64, &str)> = Vec::new();
        for ev in &turn.events {
            match ev {
                GameEvent::AttackResolved {
                    tick,
                    defender_id,
                    defender_name,
                    outcome,
                    ..
                } if outcome.total_damage > 0 => {
                    if let Some(snap) = cur_by_id
                        .get(defender_id)
                        .copied()
                        .or_else(|| prev_enemies.get(defender_id))
                    {
                        harmed_allies.push((
                            *defender_id,
                            defender_name.clone(),
                            effective_faction(snap),
                            snap.pos,
                            *tick,
                            "took hostile melee/ranged damage",
                        ));
                    }
                }
                GameEvent::ActorDied {
                    tick,
                    actor_id,
                    actor_name,
                    ..
                } => {
                    if let Some(snap) = prev_enemies.get(actor_id) {
                        harmed_allies.push((
                            *actor_id,
                            actor_name.clone(),
                            effective_faction(snap),
                            snap.pos,
                            *tick,
                            "died",
                        ));
                    }
                }
                GameEvent::HazardBurnTick {
                    tick,
                    actor_id,
                    actor_name,
                    damage,
                    ..
                } if *damage > 0 => {
                    if let Some(snap) = cur_by_id
                        .get(actor_id)
                        .copied()
                        .or_else(|| prev_enemies.get(actor_id))
                    {
                        harmed_allies.push((
                            *actor_id,
                            actor_name.clone(),
                            effective_faction(snap),
                            snap.pos,
                            *tick,
                            "took hazard burn damage",
                        ));
                    }
                }
                _ => {}
            }
        }

        // Also detect HP drops from spells (SpellReleased/SpellDetonated do not carry per-victim IDs)
        let spell_hit_tick = turn.events.iter().find_map(|ev| match ev {
            GameEvent::SpellReleased { tick, hits, .. } if *hits > 0 => Some(*tick),
            GameEvent::SpellDetonated { tick, hits, .. } if *hits > 0 => Some(*tick),
            _ => None,
        });
        if let Some(tick) = spell_hit_tick {
            for enemy in &turn.enemies {
                if let Some(prev) = prev_enemies.get(&enemy.id) {
                    if enemy.hp < prev.hp
                        && !harmed_allies.iter().any(|(id, ..)| *id == enemy.id)
                    {
                        harmed_allies.push((
                            enemy.id,
                            enemy.name.clone(),
                            effective_faction(enemy),
                            enemy.pos,
                            tick,
                            "took hostile spell damage",
                        ));
                    }
                }
            }
        }

        let mut flagged_witness_pairs: BTreeSet<(u64, u64)> = BTreeSet::new();
        for (victim_id, victim_name, victim_faction, victim_pos, tick, verb) in &harmed_allies {
            if victim_faction.is_empty() {
                continue;
            }
            for ally in &turn.enemies {
                if ally.id == *victim_id || ally.disposition == Disposition::Pacified {
                    continue;
                }
                if ally.alert_state != AlertState::Unaware {
                    continue;
                }
                if effective_faction(ally) != *victim_faction {
                    continue;
                }
                let dist = chebyshev_dist(ally.pos, *victim_pos);
                let witnessed = dist <= CLOSE_WITNESS_DIST || sees_player_ids.contains(&ally.id);
                if witnessed && flagged_witness_pairs.insert((ally.id, *victim_id)) {
                    violations.push(AuditViolation {
                        rule: RULE_LOUD_SOUND_AND_WITNESS.to_string(),
                        seq: turn.seq,
                        tick: *tick,
                        entity: format!("actor#{} ({})", ally.id, ally.name),
                        reason: format!(
                            "Same-faction ally ('{}') at {:?} remained Unaware after {} (actor#{}) {} at {:?} (dist={})",
                            victim_faction, ally.pos, victim_name, victim_id, verb, victim_pos, dist
                        ),
                    });
                }
            }
        }

        prev_enemies.clear();
        for e in &turn.enemies {
            prev_enemies.insert(e.id, e.clone());
        }
    }
}

fn is_idle_or_wait_decision(decision: &str) -> bool {
    let lower = decision.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "wait"
            | "idle"
            | "hold_cover"
            | "neutral_post_idle"
            | "pacified_idle"
            | "patrol_dwell_scan"
            | "investigate_scan"
            | "challenge_wait"
    )
}

/// Rule 2: No Hostile Combat Stalls
/// A `Hostile` combatant who actively sees the player should not stall idly in `Wait`/idle
/// across consecutive turns (`>= 2`) when not staggered/winding up.
fn check_no_hostile_combat_stalls(
    log: &ParsedSessionLog,
    violations: &mut Vec<AuditViolation>,
) {
    let mut stall_streak: BTreeMap<u64, u32> = BTreeMap::new();
    let mut prev_session: Option<usize> = None;

    for turn in &log.turns {
        if prev_session != Some(turn.session_index) {
            stall_streak.clear();
            prev_session = Some(turn.session_index);
        }

        // Track per-actor perception timeline within the turn so an earlier non-seeing
        // decision is never polluted by a later seeing perception on the same turn.
        let mut perception_by_actor: BTreeMap<u64, Vec<(u64, bool)>> = BTreeMap::new();
        for ev in &turn.events {
            if let GameEvent::EnemyPerceptionEvaluated {
                tick,
                actor_id,
                sees_player,
                ..
            } = ev
            {
                perception_by_actor
                    .entry(*actor_id)
                    .or_default()
                    .push((*tick, *sees_player));
            }
        }
        let sees_player_at_tick = |actor_id: u64, decision_tick: u64| -> bool {
            let Some(samples) = perception_by_actor.get(&actor_id) else {
                return false;
            };
            // Prefer exact tick match; otherwise use the most recent perception at or before decision_tick.
            if let Some(&(_, sees)) = samples.iter().rev().find(|&&(t, _)| t == decision_tick) {
                return sees;
            }
            samples
                .iter()
                .rev()
                .find(|&&(t, _)| t <= decision_tick)
                .map(|&(_, sees)| sees)
                .unwrap_or(false)
        };

        let action_kinds: BTreeMap<u64, &str> = turn
            .enemies
            .iter()
            .map(|e| (e.id, e.action_kind.as_str()))
            .collect();

        let mut decided_this_turn: BTreeSet<u64> = BTreeSet::new();
        for ev in &turn.events {
            if let GameEvent::EnemyDecisionMade {
                tick,
                actor_id,
                actor_name,
                disposition,
                decision,
                reason,
                ..
            } = ev
            {
                decided_this_turn.insert(*actor_id);
                let ak = action_kinds.get(actor_id).copied().unwrap_or("");
                let incapacitated = ak.eq_ignore_ascii_case("Stagger")
                    || ak.eq_ignore_ascii_case("Windup")
                    || reason.contains("stagger")
                    || reason.contains("windup")
                    || reason.contains("challenge_grace")
                    || reason.contains("first_sight_challenge")
                    || reason.contains("squad_defers_to_leader");

                if *disposition == Disposition::Hostile
                    && sees_player_at_tick(*actor_id, *tick)
                    && is_idle_or_wait_decision(decision)
                    && !incapacitated
                {
                    let count = stall_streak.entry(*actor_id).or_insert(0);
                    *count += 1;
                    if *count == 2 {
                        violations.push(AuditViolation {
                            rule: RULE_NO_HOSTILE_STALLS.to_string(),
                            seq: turn.seq,
                            tick: *tick,
                            entity: format!("actor#{} ({})", actor_id, actor_name),
                            reason: format!(
                                "Hostile combatant actively sees player but stalled in '{}' (reason='{}') for {} consecutive turns",
                                decision, reason, count
                            ),
                        });
                    }
                } else {
                    stall_streak.remove(actor_id);
                }
            }
        }

        // Prune dead or absent actors from streaks
        let living: BTreeSet<u64> = turn.enemies.iter().map(|e| e.id).collect();
        stall_streak.retain(|id, _| living.contains(id));
    }
}

/// Rule 3: Open-Path Reachability
/// Alerted or Hostile combatants should not repeatedly fail pathing (`target_unreachable`)
/// across consecutive turns (`>= 2`).
fn check_open_path_reachability(
    log: &ParsedSessionLog,
    violations: &mut Vec<AuditViolation>,
) {
    let mut unreachable_streak: BTreeMap<u64, u32> = BTreeMap::new();
    let mut prev_session: Option<usize> = None;

    for turn in &log.turns {
        if prev_session != Some(turn.session_index) {
            unreachable_streak.clear();
            prev_session = Some(turn.session_index);
        }

        for ev in &turn.events {
            if let GameEvent::EnemyDecisionMade {
                tick,
                actor_id,
                actor_name,
                alert_state,
                disposition,
                decision,
                reason,
                pos,
                ..
            } = ev
            {
                let active_combatant =
                    *alert_state == AlertState::Alerted || *disposition == Disposition::Hostile;
                if active_combatant && reason.contains("unreachable") {
                    let count = unreachable_streak.entry(*actor_id).or_insert(0);
                    *count += 1;
                    if *count == 2 {
                        violations.push(AuditViolation {
                            rule: RULE_OPEN_PATH_REACHABILITY.to_string(),
                            seq: turn.seq,
                            tick: *tick,
                            entity: format!("actor#{} ({})", actor_id, actor_name),
                            reason: format!(
                                "Alerted/Hostile combatant at {:?} repeatedly failed pathing (decision='{}', reason='{}') for {} consecutive turns",
                                pos, decision, reason, count
                            ),
                        });
                    }
                } else {
                    unreachable_streak.remove(actor_id);
                }
            }
        }

        let living: BTreeSet<u64> = turn.enemies.iter().map(|e| e.id).collect();
        unreachable_streak.retain(|id, _| living.contains(id));
    }
}

/// Rule 4: Crime-to-Accusation Integrity
/// Crime-specific confrontations (such as accusing the player of stealing from Greta's smithy)
/// must never trigger unless a matching crime event actually occurred earlier in the session.
fn check_crime_to_accusation_integrity(
    log: &ParsedSessionLog,
    violations: &mut Vec<AuditViolation>,
) {
    let mut theft_occurred = false;
    let mut arson_occurred = false;
    let mut prev_session: Option<usize> = None;

    for turn in &log.turns {
        if prev_session != Some(turn.session_index) {
            theft_occurred = false;
            arson_occurred = false;
            prev_session = Some(turn.session_index);
        }

        for ev in &turn.events {
            match ev {
                GameEvent::TheftCaught { .. } => {
                    theft_occurred = true;
                }
                GameEvent::PropBurned { .. } => {
                    arson_occurred = true;
                }
                GameEvent::DialogueStarted {
                    tick,
                    npc_id,
                    npc_name,
                    node_id,
                } => {
                    let lower = node_id.to_ascii_lowercase();
                    if (lower.contains("confront_theft") || lower.contains("theft_accuse"))
                        && !theft_occurred
                    {
                        violations.push(AuditViolation {
                            rule: RULE_CRIME_ACCUSATION_INTEGRITY.to_string(),
                            seq: turn.seq,
                            tick: *tick,
                            entity: format!("npc#{} ({})", npc_id, npc_name),
                            reason: format!(
                                "Theft accusation dialogue '{}' triggered without any prior TheftCaught event in session",
                                node_id
                            ),
                        });
                    }
                    if (lower.contains("confront_arson") || lower.contains("arson_accuse"))
                        && !arson_occurred
                    {
                        violations.push(AuditViolation {
                            rule: RULE_CRIME_ACCUSATION_INTEGRITY.to_string(),
                            seq: turn.seq,
                            tick: *tick,
                            entity: format!("npc#{} ({})", npc_id, npc_name),
                            reason: format!(
                                "Arson accusation dialogue '{}' triggered without any prior PropBurned event in session",
                                node_id
                            ),
                        });
                    }
                }
                _ => {}
            }
        }
    }
}

/// Rule 5: Core State Sanity
/// Flags impossible states:
/// - Duplicate, skipped, or regressed turn `seq` numbers.
/// - Backwards `world_tick`.
/// - Negative or out-of-bounds vitals (`hp < 0`, `hp > max_hp`, `max_hp <= 0`, `stamina < 0`, `stamina > max_stamina`, or living enemy with `hp <= 0`).
/// - Dead actors still taking actions on subsequent turns or ticks after their death.
fn check_core_state_sanity(log: &ParsedSessionLog, violations: &mut Vec<AuditViolation>) {
    let mut prev_session: Option<usize> = None;
    let mut expected_seq: u64 = 1;
    let mut prev_tick_after: u64 = 0;
    // actor_id -> (death_seq, death_tick, actor_name)
    let mut dead_actors: BTreeMap<u64, (u64, u64, String)> = BTreeMap::new();

    for turn in &log.turns {
        if prev_session != Some(turn.session_index) {
            prev_session = Some(turn.session_index);
            expected_seq = 1;
            prev_tick_after = 0;
            dead_actors.clear();
        }

        // 1. Sequence monotonicity
        if turn.seq != expected_seq {
            violations.push(AuditViolation {
                rule: RULE_CORE_STATE_SANITY.to_string(),
                seq: turn.seq,
                tick: turn.world_tick_before,
                entity: "session".to_string(),
                reason: format!(
                    "Turn sequence corrupted: expected seq={}, got seq={}",
                    expected_seq, turn.seq
                ),
            });
            expected_seq = turn.seq.saturating_add(1);
        } else {
            expected_seq += 1;
        }

        // 2. World tick monotonicity
        if turn.world_tick_after < turn.world_tick_before {
            violations.push(AuditViolation {
                rule: RULE_CORE_STATE_SANITY.to_string(),
                seq: turn.seq,
                tick: turn.world_tick_after,
                entity: "session".to_string(),
                reason: format!(
                    "world_tick went backwards within turn: before={} > after={}",
                    turn.world_tick_before, turn.world_tick_after
                ),
            });
        }
        if turn.world_tick_before < prev_tick_after {
            violations.push(AuditViolation {
                rule: RULE_CORE_STATE_SANITY.to_string(),
                seq: turn.seq,
                tick: turn.world_tick_before,
                entity: "session".to_string(),
                reason: format!(
                    "world_tick regressed across turns: prev_after={} > before={}",
                    prev_tick_after, turn.world_tick_before
                ),
            });
        }
        prev_tick_after = turn.world_tick_after;

        // 3. Player vitals bounds
        if let Some(ref p) = turn.player {
            if p.max_hp <= 0 || p.hp < 0 || p.hp > p.max_hp {
                violations.push(AuditViolation {
                    rule: RULE_CORE_STATE_SANITY.to_string(),
                    seq: turn.seq,
                    tick: turn.world_tick_after,
                    entity: "player".to_string(),
                    reason: format!("Out-of-bounds player HP: {}/{}", p.hp, p.max_hp),
                });
            }
            if p.max_stamina < 0 || p.stamina < 0 || p.stamina > p.max_stamina {
                violations.push(AuditViolation {
                    rule: RULE_CORE_STATE_SANITY.to_string(),
                    seq: turn.seq,
                    tick: turn.world_tick_after,
                    entity: "player".to_string(),
                    reason: format!(
                        "Out-of-bounds player stamina: {}/{}",
                        p.stamina, p.max_stamina
                    ),
                });
            }
        }

        // 4. Living enemy vitals bounds
        for e in &turn.enemies {
            if e.max_hp <= 0 || e.hp <= 0 || e.hp > e.max_hp {
                violations.push(AuditViolation {
                    rule: RULE_CORE_STATE_SANITY.to_string(),
                    seq: turn.seq,
                    tick: turn.world_tick_after,
                    entity: format!("actor#{} ({})", e.id, e.name),
                    reason: format!("Out-of-bounds living enemy HP: {}/{}", e.hp, e.max_hp),
                });
            }
        }

        // 5. Dead actors still taking actions
        // Zone transitions (OverworldTraveled) load a different actor table, so clear local deaths.
        let mut zone_changed = false;
        for ev in &turn.events {
            if matches!(ev, GameEvent::OverworldTraveled { .. }) {
                zone_changed = true;
            }
            if let GameEvent::ActorDied {
                tick,
                actor_id,
                actor_name,
                ..
            } = ev
            {
                dead_actors
                    .entry(*actor_id)
                    .or_insert((turn.seq, *tick, actor_name.clone()));
            }
        }

        for ev in &turn.events {
            let actor_action = match ev {
                GameEvent::Moved { tick, actor_id, .. } => Some((*actor_id, *tick, "Moved")),
                GameEvent::AttackStarted {
                    tick, attacker_id, ..
                } => Some((*attacker_id, *tick, "AttackStarted")),
                GameEvent::EnemyDecisionMade { tick, actor_id, .. } => {
                    Some((*actor_id, *tick, "EnemyDecisionMade"))
                }
                GameEvent::SpellOpened { tick, actor_id, .. } => {
                    Some((*actor_id, *tick, "SpellOpened"))
                }
                GameEvent::TelegraphStarted { tick, actor_id, .. } => {
                    Some((*actor_id, *tick, "TelegraphStarted"))
                }
                _ => None,
            };
            if let Some((actor_id, tick, ev_kind)) = actor_action {
                if let Some((death_seq, death_tick, name)) = dead_actors.get(&actor_id) {
                    if turn.seq > *death_seq || tick > *death_tick {
                        violations.push(AuditViolation {
                            rule: RULE_CORE_STATE_SANITY.to_string(),
                            seq: turn.seq,
                            tick,
                            entity: format!("actor#{} ({})", actor_id, name),
                            reason: format!(
                                "Dead actor (died seq={}, tick={}) emitted '{}' at seq={}, tick={}",
                                death_seq, death_tick, ev_kind, turn.seq, tick
                            ),
                        });
                    }
                }
            }
        }

        if zone_changed {
            dead_actors.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn session_start_line() -> String {
        json!({
            "record_type": "session_start",
            "session_id": "test_session",
            "timestamp_unix_secs": 1000,
            "seed": 42,
            "zone": "village"
        })
        .to_string()
    }

    fn turn_line(
        seq: u64,
        tick_before: u64,
        tick_after: u64,
        events: serde_json::Value,
        enemies: serde_json::Value,
    ) -> String {
        json!({
            "record_type": "turn",
            "session_id": "test_session",
            "seq": seq,
            "world_tick_before": tick_before,
            "world_tick_after": tick_after,
            "state_hash_after": "0000000000000000",
            "action": { "type": "Wait" },
            "player": {
                "pos": [10, 10],
                "facing": [0, -1],
                "hp": 90,
                "max_hp": 100,
                "stamina": 80,
                "max_stamina": 100,
                "stealth_active": false,
                "in_shadow": false,
                "room": "Test Square"
            },
            "events": events,
            "enemies": enemies
        })
        .to_string()
    }

    #[test]
    fn clean_session_log_passes_all_invariants() {
        let log = [
            session_start_line(),
            turn_line(
                1,
                0,
                60,
                json!([
                    {
                        "type": "NoiseEmitted",
                        "tick": 30,
                        "origin_x": 10.0,
                        "origin_y": 10.0,
                        "radius": 10,
                        "volume": 80,
                        "tiles": [[10, 10], [12, 10]],
                        "heard_by": [2],
                        "reactions": [{"actor_id": 2, "received_volume": 75, "turned": true}],
                        "is_distraction": false
                    }
                ]),
                json!([
                    {
                        "id": 2,
                        "name": "Bridge Guard",
                        "role": "ironcrown_guard",
                        "faction": "ironcrown",
                        "pos": [12, 10],
                        "facing": [-1, 0],
                        "hp": 60,
                        "max_hp": 60,
                        "alert_state": "Alerted",
                        "disposition": "Hostile",
                        "action_kind": "Move"
                    }
                ]),
            ),
            json!({
                "record_type": "bug_pin",
                "session_id": "test_session",
                "seq": 1,
                "world_tick": 60,
                "note": "looks good"
            })
            .to_string(),
        ]
        .join("\n");

        let report = audit_session_jsonl(&log);
        assert!(report.is_clean(), "expected clean report, got: {}", report.format_summary());
        assert_eq!(report.turns_audited, 1);
        assert_eq!(report.bug_pins, 1);
    }

    #[test]
    fn negative_catches_loud_sound_ignored_by_guard() {
        let log = [
            session_start_line(),
            turn_line(
                1,
                0,
                60,
                json!([
                    {
                        "type": "NoiseEmitted",
                        "tick": 20,
                        "origin_x": 10.0,
                        "origin_y": 10.0,
                        "radius": 12,
                        "volume": 90,
                        "tiles": [[10, 10], [12, 10]],
                        "heard_by": [],
                        "reactions": [],
                        "is_distraction": false
                    }
                ]),
                json!([
                    {
                        "id": 7,
                        "name": "Ironcrown Sentry",
                        "role": "dungeon_sentry",
                        "faction": "ironcrown",
                        "pos": [12, 10],
                        "facing": [0, 1],
                        "hp": 50,
                        "max_hp": 50,
                        "alert_state": "Unaware",
                        "disposition": "Hostile",
                        "action_kind": "Idle"
                    }
                ]),
            ),
        ]
        .join("\n");

        let report = audit_session_jsonl(&log);
        assert!(
            report
                .violations
                .iter()
                .any(|v| v.rule == RULE_LOUD_SOUND_AND_WITNESS && v.entity.contains("actor#7")),
            "expected loud sound violation for actor#7, got: {}",
            report.format_summary()
        );
    }

    #[test]
    fn negative_catches_high_received_volume_not_turning_guard() {
        let log = [
            session_start_line(),
            turn_line(
                1,
                0,
                60,
                json!([
                    {
                        "type": "NoiseEmitted",
                        "tick": 20,
                        "origin_x": 10.0,
                        "origin_y": 10.0,
                        "radius": 12,
                        "volume": 90,
                        "tiles": [[10, 10], [12, 10]],
                        "heard_by": [],
                        "reactions": [{"actor_id": 8, "received_volume": 72, "turned": false}],
                        "is_distraction": false
                    }
                ]),
                json!([
                    {
                        "id": 8,
                        "name": "Ironcrown Footpad",
                        "role": "village_bridge_guard",
                        "faction": "ironcrown_bridge",
                        "pos": [12, 10],
                        "facing": [0, 1],
                        "hp": 30,
                        "max_hp": 30,
                        "alert_state": "Unaware",
                        "disposition": "Neutral",
                        "action_kind": "Idle"
                    }
                ]),
            ),
        ]
        .join("\n");

        let report = audit_session_jsonl(&log);
        assert!(
            report
                .violations
                .iter()
                .any(|v| v.rule == RULE_LOUD_SOUND_AND_WITNESS && v.entity.contains("actor#8")),
            "expected high received_volume non-turn violation for actor#8, got: {}",
            report.format_summary()
        );
    }

    #[test]
    fn negative_catches_allied_witness_staying_unaware() {
        let log = [
            session_start_line(),
            turn_line(
                1,
                0,
                50,
                json!([]),
                json!([
                    {
                        "id": 10,
                        "name": "Guard A",
                        "role": "ironcrown_guard",
                        "faction": "ironcrown",
                        "pos": [14, 10],
                        "facing": [0, 1],
                        "hp": 50,
                        "max_hp": 50,
                        "alert_state": "Unaware",
                        "disposition": "Hostile",
                        "action_kind": "Idle"
                    },
                    {
                        "id": 11,
                        "name": "Guard B",
                        "role": "ironcrown_guard",
                        "faction": "ironcrown",
                        "pos": [17, 10],
                        "facing": [0, 1],
                        "hp": 50,
                        "max_hp": 50,
                        "alert_state": "Unaware",
                        "disposition": "Hostile",
                        "action_kind": "Idle"
                    }
                ]),
            ),
            turn_line(
                2,
                50,
                100,
                json!([
                    {
                        "type": "ActorDied",
                        "tick": 75,
                        "actor_id": 10,
                        "actor_name": "Guard A",
                        "dropped_count": 1,
                        "impact_tick": 75,
                        "impulse_dir": [1.0, 0.0],
                        "impact_force": 5.0,
                        "hit_zone": "Torso"
                    }
                ]),
                json!([
                    {
                        "id": 11,
                        "name": "Guard B",
                        "role": "ironcrown_guard",
                        "faction": "ironcrown",
                        "pos": [17, 10],
                        "facing": [0, 1],
                        "hp": 50,
                        "max_hp": 50,
                        "alert_state": "Unaware",
                        "disposition": "Hostile",
                        "action_kind": "Idle"
                    }
                ]),
            ),
        ]
        .join("\n");

        let report = audit_session_jsonl(&log);
        assert!(
            report
                .violations
                .iter()
                .any(|v| v.rule == RULE_LOUD_SOUND_AND_WITNESS && v.entity.contains("actor#11")),
            "expected allied witness violation for actor#11, got: {}",
            report.format_summary()
        );
    }

    #[test]
    fn negative_catches_hostile_combat_stall() {
        let stall_events = |tick: u64| {
            json!([
                {
                    "type": "EnemyPerceptionEvaluated",
                    "tick": tick,
                    "actor_id": 5,
                    "actor_name": "Gatehouse Warden",
                    "role": "dungeon_warden",
                    "pos": [15, 10],
                    "facing": [-1, 0],
                    "alert_before": "Alerted",
                    "alert_after": "Alerted",
                    "player_pos": [10, 10],
                    "dist_to_player": 5,
                    "player_in_shadow": false,
                    "player_stealth_active": false,
                    "player_eff_stealth": 0,
                    "enemy_perception_skill": 25,
                    "vision_range": 14,
                    "sees_player": true,
                    "corpse_spotted_id": null,
                    "heard_noise": false,
                    "noise_awareness": 0,
                    "reason": "sight"
                },
                {
                    "type": "EnemyDecisionMade",
                    "tick": tick,
                    "actor_id": 5,
                    "actor_name": "Gatehouse Warden",
                    "role": "dungeon_warden",
                    "pos": [15, 10],
                    "hp": 80,
                    "max_hp": 80,
                    "alert_state": "Alerted",
                    "disposition": "Hostile",
                    "ai_archetype": "TacticalSoldier",
                    "decision": "Wait",
                    "target_pos": [10, 10],
                    "target_actor_id": 1,
                    "dist_to_target": 5,
                    "reason": "idle_stall"
                }
            ])
        };
        let enemy = json!([
            {
                "id": 5,
                "name": "Gatehouse Warden",
                "role": "dungeon_warden",
                "faction": "ironcrown",
                "pos": [15, 10],
                "facing": [-1, 0],
                "hp": 80,
                "max_hp": 80,
                "alert_state": "Alerted",
                "disposition": "Hostile",
                "action_kind": "Idle"
            }
        ]);

        let log = [
            session_start_line(),
            turn_line(1, 0, 60, stall_events(50), enemy.clone()),
            turn_line(2, 60, 120, stall_events(110), enemy),
        ]
        .join("\n");

        let report = audit_session_jsonl(&log);
        assert!(
            report
                .violations
                .iter()
                .any(|v| v.rule == RULE_NO_HOSTILE_STALLS && v.entity.contains("actor#5")),
            "expected hostile stall violation, got: {}",
            report.format_summary()
        );
    }

    #[test]
    fn negative_catches_repeated_target_unreachable() {
        let unreachable_ev = |tick: u64| {
            json!([
                {
                    "type": "EnemyDecisionMade",
                    "tick": tick,
                    "actor_id": 9,
                    "actor_name": "Bridge Guard",
                    "role": "ironcrown_guard",
                    "pos": [18, 6],
                    "hp": 60,
                    "max_hp": 60,
                    "alert_state": "Alerted",
                    "disposition": "Hostile",
                    "ai_archetype": "TacticalSoldier",
                    "decision": "hold_cover",
                    "target_pos": null,
                    "target_actor_id": 1,
                    "dist_to_target": null,
                    "reason": "target_unreachable"
                }
            ])
        };
        let enemy = json!([
            {
                "id": 9,
                "name": "Bridge Guard",
                "role": "ironcrown_guard",
                "faction": "ironcrown",
                "pos": [18, 6],
                "facing": [0, 1],
                "hp": 60,
                "max_hp": 60,
                "alert_state": "Alerted",
                "disposition": "Hostile",
                "action_kind": "Idle"
            }
        ]);

        let log = [
            session_start_line(),
            turn_line(1, 0, 60, unreachable_ev(50), enemy.clone()),
            turn_line(2, 60, 120, unreachable_ev(110), enemy),
        ]
        .join("\n");

        let report = audit_session_jsonl(&log);
        assert!(
            report
                .violations
                .iter()
                .any(|v| v.rule == RULE_OPEN_PATH_REACHABILITY && v.entity.contains("actor#9")),
            "expected open_path_reachability violation, got: {}",
            report.format_summary()
        );
    }

    #[test]
    fn negative_catches_false_theft_accusation_without_crime() {
        let log = [
            session_start_line(),
            turn_line(
                1,
                0,
                60,
                json!([
                    {
                        "type": "DialogueStarted",
                        "tick": 40,
                        "npc_id": 3,
                        "npc_name": "Watchman Bram",
                        "node_id": "watch_confront_theft"
                    }
                ]),
                json!([]),
            ),
        ]
        .join("\n");

        let report = audit_session_jsonl(&log);
        assert!(
            report
                .violations
                .iter()
                .any(|v| v.rule == RULE_CRIME_ACCUSATION_INTEGRITY && v.entity.contains("npc#3")),
            "expected crime_to_accusation_integrity violation, got: {}",
            report.format_summary()
        );
    }

    #[test]
    fn negative_catches_corrupted_vitals_seq_and_dead_actor_acting() {
        let bad_vitals_turn = json!({
            "record_type": "turn",
            "session_id": "test_session",
            "seq": 1,
            "world_tick_before": 0,
            "world_tick_after": 60,
            "state_hash_after": "0000000000000000",
            "action": { "type": "Wait" },
            "player": {
                "pos": [10, 10],
                "facing": [0, -1],
                "hp": -5,
                "max_hp": 100,
                "stamina": 120,
                "max_stamina": 100,
                "stealth_active": false,
                "in_shadow": false,
                "room": "Test"
            },
            "events": [
                {
                    "type": "ActorDied",
                    "tick": 30,
                    "actor_id": 4,
                    "actor_name": "Rat",
                    "dropped_count": 0,
                    "impact_tick": 30,
                    "impulse_dir": [1.0, 0.0],
                    "impact_force": 1.0,
                    "hit_zone": "Torso"
                }
            ],
            "enemies": []
        })
        .to_string();

        // Duplicate seq=1 AND dead actor#4 moving!
        let zombie_turn = turn_line(
            1,
            60,
            120,
            json!([
                {
                    "type": "Moved",
                    "tick": 90,
                    "actor_id": 4,
                    "from_x": 5,
                    "from_y": 5,
                    "x": 6,
                    "y": 5,
                    "duration_ticks": 30,
                    "nudged": false
                }
            ]),
            json!([]),
        );

        let log = [session_start_line(), bad_vitals_turn, zombie_turn].join("\n");
        let report = audit_session_jsonl(&log);
        let sanity_reasons: Vec<&str> = report
            .violations
            .iter()
            .filter(|v| v.rule == RULE_CORE_STATE_SANITY)
            .map(|v| v.reason.as_str())
            .collect();
        assert!(
            sanity_reasons.iter().any(|r| r.contains("Out-of-bounds player HP")),
            "expected player HP violation: {sanity_reasons:?}"
        );
        assert!(
            sanity_reasons.iter().any(|r| r.contains("Out-of-bounds player stamina")),
            "expected player stamina violation: {sanity_reasons:?}"
        );
        assert!(
            sanity_reasons.iter().any(|r| r.contains("Turn sequence corrupted")),
            "expected sequence corruption violation: {sanity_reasons:?}"
        );
        assert!(
            sanity_reasons.iter().any(|r| r.contains("Dead actor")),
            "expected dead actor acting violation: {sanity_reasons:?}"
        );
    }

    #[test]
    fn neutral_and_friendly_npcs_ignore_casual_move_noise_but_react_to_blasts() {
        let make_turn = |seq: u64, action_type: &str, vol: u32| {
            json!({
                "record_type": "turn",
                "session_id": "test_session",
                "seq": seq,
                "world_tick_before": (seq - 1) * 60,
                "world_tick_after": seq * 60,
                "state_hash_after": "0000000000000000",
                "action": { "type": action_type },
                "player": {
                    "pos": [16, 10],
                    "facing": [0, -1],
                    "hp": 100,
                    "max_hp": 100,
                    "stamina": 100,
                    "max_stamina": 100,
                    "stealth_active": false,
                    "in_shadow": false,
                    "room": "Oakhaven Village Square"
                },
                "events": [
                    {
                        "type": "NoiseEmitted",
                        "tick": (seq - 1) * 60,
                        "origin_x": 16.0,
                        "origin_y": 10.0,
                        "radius": 7,
                        "volume": vol,
                        "tiles": [[14, 8], [15, 8], [16, 10]],
                        "heard_by": [],
                        "reactions": [],
                        "is_distraction": false
                    }
                ],
                "enemies": [
                    {
                        "id": 5,
                        "name": "Watchman Bram",
                        "role": "npc_watchman",
                        "faction": "village_watch",
                        "pos": [14, 8],
                        "facing": [1, 0],
                        "hp": 96,
                        "max_hp": 96,
                        "alert_state": "Unaware",
                        "disposition": "Friendly",
                        "action_kind": "Wait"
                    },
                    {
                        "id": 7,
                        "name": "Ironcrown Footpad",
                        "role": "village_bridge_guard",
                        "faction": "ironcrown_bridge",
                        "pos": [14, 8],
                        "facing": [0, 1],
                        "hp": 30,
                        "max_hp": 30,
                        "alert_state": "Unaware",
                        "disposition": "Neutral",
                        "action_kind": "Wait"
                    }
                ]
            })
            .to_string()
        };

        // Casual Move footsteps should not false-positive on Friendly/Neutral village actors
        let move_log = [session_start_line(), make_turn(1, "Move", 100)].join("\n");
        let move_report = audit_session_jsonl(&move_log);
        assert!(
            move_report
                .violations
                .iter()
                .all(|v| v.rule != RULE_LOUD_SOUND_AND_WITNESS),
            "Friendly/Neutral NPCs should not be flagged for ignoring casual Move footsteps: {:?}",
            move_report.violations
        );

        // Non-move blast (e.g. CastSpell) MUST still catch deaf combatants
        let blast_log = [session_start_line(), make_turn(1, "CastSpell", 100)].join("\n");
        let blast_report = audit_session_jsonl(&blast_log);
        assert!(
            blast_report
                .violations
                .iter()
                .any(|v| v.rule == RULE_LOUD_SOUND_AND_WITNESS),
            "Non-move blast must still flag deaf combatants"
        );
    }

    #[test]
    fn first_sight_challenge_and_per_tick_perception_do_not_false_positive_as_stall() {
        let challenge_turn = turn_line(
            1,
            0,
            100,
            json!([
                {
                    "type": "EnemyPerceptionEvaluated",
                    "tick": 20,
                    "actor_id": 12,
                    "actor_name": "Ironcrown Captain",
                    "role": "dungeon_captain",
                    "pos": [24, 22],
                    "facing": [-1, 0],
                    "alert_before": "Unaware",
                    "alert_after": "Unaware",
                    "player_pos": [28, 31],
                    "dist_to_player": 8,
                    "player_in_shadow": false,
                    "player_stealth_active": false,
                    "player_eff_stealth": 0,
                    "enemy_perception_skill": 34,
                    "vision_range": 10,
                    "sees_player": false,
                    "corpse_spotted_id": null,
                    "heard_noise": false,
                    "noise_awareness": 0,
                    "reason": "outside_cone"
                },
                {
                    "type": "EnemyDecisionMade",
                    "tick": 20,
                    "actor_id": 12,
                    "actor_name": "Ironcrown Captain",
                    "role": "dungeon_captain",
                    "pos": [24, 22],
                    "hp": 44,
                    "max_hp": 44,
                    "alert_state": "Unaware",
                    "disposition": "Hostile",
                    "ai_archetype": "TacticalSoldier",
                    "decision": "patrol_dwell_scan",
                    "target_pos": [24, 22],
                    "target_actor_id": null,
                    "dist_to_target": 0,
                    "reason": "scanning_at_waypoint"
                },
                {
                    "type": "EnemyPerceptionEvaluated",
                    "tick": 70,
                    "actor_id": 12,
                    "actor_name": "Ironcrown Captain",
                    "role": "dungeon_captain",
                    "pos": [24, 22],
                    "facing": [1, 1],
                    "alert_before": "Unaware",
                    "alert_after": "Suspicious",
                    "player_pos": [28, 31],
                    "dist_to_player": 8,
                    "player_in_shadow": false,
                    "player_stealth_active": false,
                    "player_eff_stealth": 0,
                    "enemy_perception_skill": 34,
                    "vision_range": 10,
                    "sees_player": true,
                    "corpse_spotted_id": null,
                    "heard_noise": false,
                    "noise_awareness": 0,
                    "reason": "challenge_grace"
                },
                {
                    "type": "EnemyDecisionMade",
                    "tick": 70,
                    "actor_id": 12,
                    "actor_name": "Ironcrown Captain",
                    "role": "dungeon_captain",
                    "pos": [24, 22],
                    "hp": 44,
                    "max_hp": 44,
                    "alert_state": "Suspicious",
                    "disposition": "Hostile",
                    "ai_archetype": "TacticalSoldier",
                    "decision": "challenge_wait",
                    "target_pos": [28, 31],
                    "target_actor_id": 1,
                    "dist_to_target": 8,
                    "reason": "first_sight_challenge"
                }
            ]),
            json!([
                {
                    "id": 12,
                    "name": "Ironcrown Captain",
                    "role": "dungeon_captain",
                    "faction": "ironcrown_garrison",
                    "pos": [24, 22],
                    "facing": [1, 1],
                    "hp": 44,
                    "max_hp": 44,
                    "alert_state": "Suspicious",
                    "disposition": "Hostile",
                    "action_kind": "Wait"
                }
            ]),
        );

        let log = [session_start_line(), challenge_turn].join("\n");
        let report = audit_session_jsonl(&log);
        assert!(
            report
                .violations
                .iter()
                .all(|v| v.rule != RULE_NO_HOSTILE_STALLS),
            "Legitimate patrol_dwell_scan -> first_sight_challenge must not false-positive as stall: {:?}",
            report.violations
        );
    }
}
