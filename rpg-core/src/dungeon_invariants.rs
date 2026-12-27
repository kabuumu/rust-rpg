use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::actor::{AbilityAllocation, Actor, Disposition};
use crate::dialogue::{DialogueDef, DialogueEffect};
use crate::dungeon::apply_ability_allocation_to_actor;
use crate::fov::has_line_of_sight;
use crate::game::{
    is_footprint_in_shadow_with_props, is_in_vision_cone, GameState,
};
use crate::grid::{Footprint, TileKind, ZoneId};
use crate::items::{AiArchetype, ContentRegistry, SkillKind};

/// Deterministic cardinal multi-tile BFS across a dungeon zone grid.
///
/// - When `passable_locked_doors` is `None`, every `LinkedDoor` tile (open, closed, or locked)
///   is treated as traversable.
/// - When `passable_locked_doors` is `Some(allowed)`, unlocked `LinkedDoor` tiles and locked doors
///   whose `door_id` is in `allowed` are treated as traversable.
/// - Solid walls, pillars, `PropSolid`, out-of-bounds tiles, and undersized grates are impassable.
pub fn dungeon_bfs_reachable(
    state: &GameState,
    start: Footprint,
    passable_locked_doors: Option<&BTreeSet<u32>>,
) -> BTreeSet<(i32, i32)> {
    dungeon_bfs_multi_source(state, &[start], passable_locked_doors, None)
}

/// Deterministic cardinal multi-tile BFS across a dungeon zone grid that refuses to step onto
/// any footprint falling inside a living hostile actor's frontal vision cone.
pub fn dungeon_bfs_reachable_unseen(
    state: &GameState,
    start: Footprint,
    passable_locked_doors: Option<&BTreeSet<u32>>,
) -> BTreeSet<(i32, i32)> {
    let player = state.player();
    let hostiles: Vec<&Actor> = state
        .actors
        .iter()
        .filter(|a| {
            !a.is_player
                && a.is_alive()
                && player.is_some_and(|p| a.is_hostile_to(p))
        })
        .collect();
    dungeon_bfs_multi_source(state, &[start], passable_locked_doors, Some(&hostiles))
}

fn dungeon_bfs_multi_source(
    state: &GameState,
    starts: &[Footprint],
    passable_locked_doors: Option<&BTreeSet<u32>>,
    avoid_hostile_cones: Option<&[&Actor]>,
) -> BTreeSet<(i32, i32)> {
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    let Some(first) = starts.first().copied() else {
        return visited;
    };
    let (w, h) = (first.w, first.h);

    let can_stand = |fp: Footprint| -> bool {
        let tiles_ok = fp.tiles().into_iter().all(|(tx, ty)| {
            match state.grid.get(tx, ty) {
                Some(TileKind::LinkedDoor { door_id, .. }) => match passable_locked_doors {
                    None => true,
                    Some(allowed) => {
                        !state.doors.get(&door_id).is_some_and(|d| d.locked && !d.broken)
                            || allowed.contains(&door_id)
                    }
                },
                Some(tile) => tile.is_passable_for(fp.w, fp.h),
                None => false,
            }
        });
        if !tiles_ok {
            return false;
        }
        if let Some(hostiles) = avoid_hostile_cones {
            for hostile in hostiles {
                if is_in_vision_cone(&state.grid, hostile, fp, hostile.vision_radius) {
                    return false;
                }
            }
        }
        true
    };

    for &st in starts {
        if st.w == w && st.h == h && can_stand(st) && visited.insert((st.x, st.y)) {
            queue.push_back((st.x, st.y));
        }
    }

    while let Some((cx, cy)) = queue.pop_front() {
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let nx = cx + dx;
            let ny = cy + dy;
            if visited.contains(&(nx, ny)) {
                continue;
            }
            let cand = Footprint::new(nx, ny, w, h);
            if can_stand(cand) {
                visited.insert((nx, ny));
                queue.push_back((nx, ny));
            }
        }
    }

    visited
}

fn find_dungeon_boss(state: &GameState) -> Option<&Actor> {
    state
        .actors
        .iter()
        .find(|a| !a.is_player && a.is_alive() && a.role == "dungeon_warlord")
        .or_else(|| {
            state.actors.iter().find(|a| {
                !a.is_player
                    && a.is_alive()
                    && (a.role.contains("warlord") || a.role.contains("boss"))
            })
        })
        .or_else(|| {
            state.actors.iter().find(|a| {
                !a.is_player
                    && a.is_alive()
                    && a.ai_archetype == AiArchetype::TelegraphedBrute
                    && a.footprint.w >= 3
                    && a.footprint.h >= 3
            })
        })
}

fn find_goal_pos_on_ground(state: &GameState, goal_tag: &str) -> Option<(i32, i32)> {
    state
        .ground_items
        .iter()
        .find(|g| g.item.quest_tag.as_deref() == Some(goal_tag))
        .map(|g| (g.x, g.y))
}

fn collect_dialogue_effects<'a>(effect: &'a DialogueEffect, out: &mut Vec<&'a DialogueEffect>) {
    match effect {
        DialogueEffect::Multiple { effects } => {
            for sub in effects {
                collect_dialogue_effects(sub, out);
            }
        }
        other => out.push(other),
    }
}

fn dialogue_unlock_doors(def: &DialogueDef) -> BTreeSet<u32> {
    let mut doors = BTreeSet::new();
    for node in &def.nodes {
        for choice in &node.choices {
            if let Some(ref eff) = choice.effect {
                let mut flat = Vec::new();
                collect_dialogue_effects(eff, &mut flat);
                for leaf in flat {
                    if let DialogueEffect::UnlockDoor { door_id } = leaf {
                        doors.insert(*door_id);
                    }
                }
            }
        }
    }
    doors
}

fn dialogue_set_flags(def: &DialogueDef) -> BTreeSet<String> {
    let mut flags = BTreeSet::new();
    for node in &def.nodes {
        for choice in &node.choices {
            if let Some(ref eff) = choice.effect {
                let mut flat = Vec::new();
                collect_dialogue_effects(eff, &mut flat);
                for leaf in flat {
                    if let DialogueEffect::SetFlag { flag } = leaf {
                        flags.insert(flag.clone());
                    }
                }
            }
        }
    }
    flags
}

fn validate_boss_dialogue_dc(
    boss_name: &str,
    def: &DialogueDef,
    max_cha_persuasion: u32,
    errors: &mut Vec<String>,
) -> BTreeSet<String> {
    let mut leverage_flags = BTreeSet::new();
    let mut leveraged_checks: Vec<(String, u32, u32)> = Vec::new();

    for node in &def.nodes {
        for choice in &node.choices {
            let Some(ref check) = choice.skill_check else {
                continue;
            };
            if check.skill != SkillKind::Persuasion {
                continue;
            }
            if let Some(ref flag) = check.leverage_flag {
                let eff_dc = check.dc.saturating_sub(check.leverage_reduction);
                leverage_flags.insert(flag.clone());
                leveraged_checks.push((choice.id.clone(), eff_dc, check.dc));
            }
        }
    }

    if leveraged_checks.is_empty() {
        errors.push(format!(
            "Boss '{boss_name}' dialogue '{}' defines no leveraged Persuasion skill_check",
            def.id
        ));
    } else {
        for (choice_id, eff_dc, raw_dc) in &leveraged_checks {
            if max_cha_persuasion < *eff_dc {
                errors.push(format!(
                    "Max-CHA effective Persuasion ({max_cha_persuasion}) fails to beat leveraged boss choice '{choice_id}' DC {eff_dc} (raw {raw_dc}) on '{boss_name}'"
                ));
            }
        }
    }

    leverage_flags
}

fn max_cha_effective_persuasion(reg: &ContentRegistry) -> Result<u32, String> {
    let cfg = &reg.dungeon.ability_allocation;
    let alloc = AbilityAllocation::new(0, cfg.max_per_ability, 0);
    let base_role = cfg.base_creature_role.as_str();
    let player_def = reg
        .first_creature_by_role(base_role)
        .or_else(|| reg.first_creature_by_role("player"))
        .ok_or_else(|| {
            format!("Missing playable base creature with role '{base_role}' or 'player'")
        })?;
    let mut next_item_id = 1u64;
    let mut actor = Actor::from_creature_def(1, player_def, 0, 0, &mut next_item_id, reg)?;
    apply_ability_allocation_to_actor(&mut actor, alloc, &mut next_item_id, reg)?;
    Ok(actor.skill_value(SkillKind::Persuasion, reg))
}

/// Validates all 3-pillar (Combat, Stealth, Diplomacy), spawn safety, patrol, and prop
/// invariants that can be verified directly from a `GameState`.
pub fn validate_dungeon_invariants(state: &GameState) -> Result<(), Vec<String>> {
    let mut errors: Vec<String> = Vec::new();

    if state.zone_id != ZoneId::Dungeon {
        errors.push(format!(
            "validate_dungeon_invariants expects ZoneId::Dungeon, got {:?}",
            state.zone_id
        ));
        return Err(errors);
    }

    let Some(player) = state.player() else {
        errors.push("Dungeon state missing player actor".to_string());
        return Err(errors);
    };
    if !player.is_alive() {
        errors.push("Player must be alive in Dungeon".to_string());
    }
    let p_fp = player.footprint;
    if p_fp.w != 2 || p_fp.h != 2 {
        errors.push(format!(
            "Dungeon player must have 2x2 footprint, got {}x{}",
            p_fp.w, p_fp.h
        ));
    }

    // -------------------------------------------------------------------------
    // 1. Spawn Safety
    // -------------------------------------------------------------------------
    if !state.grid.can_place_footprint(p_fp) {
        errors.push(format!(
            "Player spawn footprint ({},{},{}x{}) is not 2x2-walkable",
            p_fp.x, p_fp.y, p_fp.w, p_fp.h
        ));
    }

    for (i, a) in state.actors.iter().enumerate() {
        if !a.is_alive() {
            continue;
        }
        if !state.grid.can_place_footprint(a.footprint) {
            errors.push(format!(
                "Living actor '{}' ({}) at ({},{},{}x{}) sits on non-walkable terrain",
                a.name, a.role, a.footprint.x, a.footprint.y, a.footprint.w, a.footprint.h
            ));
        }
        for b in state.actors.iter().skip(i + 1) {
            if b.is_alive() && a.footprint.overlaps(b.footprint) {
                errors.push(format!(
                    "Living actors '{}' and '{}' overlap at ({},{}) / ({},{})",
                    a.name, b.name, a.footprint.x, a.footprint.y, b.footprint.x, b.footprint.y
                ));
            }
        }
        if state.world_tick == 0
            && !a.is_player
            && a.is_hostile_to(player)
            && has_line_of_sight(&state.grid, a.footprint, p_fp)
        {
            errors.push(format!(
                "Spawn safety violated: hostile '{}' at ({},{}) has line-of-sight to player spawn ({},{}) on tick 0",
                a.name, a.footprint.x, a.footprint.y, p_fp.x, p_fp.y
            ));
        }
    }

    for g in &state.ground_items {
        if !state.grid.can_place_footprint(Footprint::new(g.x, g.y, 1, 1)) {
            errors.push(format!(
                "Ground item '{}' (id={}) at ({},{}) rests on non-walkable tile",
                g.item.def_id(),
                g.item.instance_id,
                g.x,
                g.y
            ));
        }
    }

    // -------------------------------------------------------------------------
    // 2. Combat Spine Reachability (Spawn -> Boss -> Goal/Vault objective)
    // -------------------------------------------------------------------------
    let reachable_all_doors = dungeon_bfs_reachable(state, p_fp, None);
    let boss = find_dungeon_boss(state);
    if boss.is_none() {
        errors.push("Combat spine violated: dungeon missing living boss actor".to_string());
    }

    let goal_pos = find_goal_pos_on_ground(state, "dungeon_goal");
    if goal_pos.is_none() && !state.player_has_quest_tag("dungeon_goal") {
        errors.push(
            "Combat spine violated: dungeon missing goal/vault objective item (quest_tag='dungeon_goal')"
                .to_string(),
        );
    }

    if let Some(boss_actor) = boss {
        let boss_adj: Vec<Footprint> = reachable_all_doors
            .iter()
            .map(|&(rx, ry)| Footprint::new(rx, ry, p_fp.w, p_fp.h))
            .filter(|fp| {
                !fp.overlaps(boss_actor.footprint)
                    && fp.edge_distance(boss_actor.footprint) <= 1
            })
            .collect();
        if boss_adj.is_empty() {
            errors.push(format!(
                "Combat spine violated: no 2x2 path (traversing doors) from player spawn ({},{}) to boss '{}' at ({},{})",
                p_fp.x, p_fp.y, boss_actor.name, boss_actor.footprint.x, boss_actor.footprint.y
            ));
        } else if let Some((gx, gy)) = goal_pos {
            let from_boss = dungeon_bfs_multi_source(state, &boss_adj, None, None);
            let goal_fp = Footprint::new(gx, gy, 1, 1);
            let reaches_goal = from_boss.iter().any(|&(rx, ry)| {
                let fp = Footprint::new(rx, ry, p_fp.w, p_fp.h);
                fp.overlaps(goal_fp) || fp.edge_distance(goal_fp) <= 1
            });
            if !reaches_goal {
                errors.push(format!(
                    "Combat spine violated: no 2x2 path (traversing doors) from boss '{}' at ({},{}) to goal objective at ({gx},{gy})",
                    boss_actor.name, boss_actor.footprint.x, boss_actor.footprint.y
                ));
            }
        }
    }

    // -------------------------------------------------------------------------
    // 3. Stealth Route Affordance & Door Metadata Bijection
    // -------------------------------------------------------------------------
    let mut tile_door_counts: BTreeMap<u32, usize> = BTreeMap::new();
    for y in 0..state.grid.height as i32 {
        for x in 0..state.grid.width as i32 {
            if let Some(TileKind::LinkedDoor { door_id, .. }) = state.grid.get(x, y) {
                *tile_door_counts.entry(door_id).or_insert(0) += 1;
            }
        }
    }
    for (&did, &tile_count) in &tile_door_counts {
        match state.doors.get(&did) {
            None => errors.push(format!(
                "LinkedDoor #{did} present in grid tiles is missing metadata in state.doors"
            )),
            Some(meta) => {
                if meta.door_id != did {
                    errors.push(format!(
                        "state.doors key #{did} has mismatched DoorState.door_id={}",
                        meta.door_id
                    ));
                }
                if meta.max_hp == 0 {
                    errors.push(format!("LinkedDoor #{did} has invalid max_hp == 0"));
                }
                if tile_count < 2 {
                    errors.push(format!(
                        "LinkedDoor #{did} has only {tile_count} grid tile(s); 2x2 actors require >= 2"
                    ));
                }
            }
        }
    }
    for (&did, meta) in &state.doors {
        if !tile_door_counts.contains_key(&did) {
            errors.push(format!(
                "state.doors entry #{did} ('{}') has no LinkedDoor tiles in state.grid",
                meta.label
            ));
        }
        if meta.locked && meta.lock_dc == 0 {
            errors.push(format!(
                "Locked door #{did} ('{}') must have positive lock_dc",
                meta.label
            ));
        }
    }

    let no_locked = BTreeSet::new();
    let reachable_unlocked = dungeon_bfs_reachable(state, p_fp, Some(&no_locked));

    let flanking_doors: Vec<u32> = state
        .doors
        .values()
        .filter(|d| d.locked && d.lock_dc > 0 && d.key_tag.is_none())
        .map(|d| d.door_id)
        .collect();
    if flanking_doors.is_empty() {
        errors.push(
            "Stealth affordance violated: dungeon must have at least one locked flanking/postern door (locked && lock_dc > 0 && key_tag.is_none())"
                .to_string(),
        );
    } else {
        let any_reachable_flank = flanking_doors.iter().any(|&did| {
            let d_tiles = state.grid.door_tiles(did);
            reachable_all_doors.iter().any(|&(rx, ry)| {
                let fp = Footprint::new(rx, ry, p_fp.w, p_fp.h);
                d_tiles
                    .iter()
                    .any(|&(dx, dy)| fp.edge_distance(Footprint::new(dx, dy, 1, 1)) <= 1)
            })
        });
        if !any_reachable_flank {
            errors.push(
                "Stealth affordance violated: no locked flanking/postern door is 2x2-reachable from player spawn"
                    .to_string(),
            );
        }

        // Check shadow or brazier-extinguishable approach to at least one locked flanking door
        let extinguished_props: Vec<_> = state
            .props
            .iter()
            .map(|p| {
                let mut cloned = p.clone();
                if cloned.extinguishable {
                    cloned.extinguished = true;
                    cloned.light_radius = 0.0;
                }
                cloned
            })
            .collect();
        let has_shadow_or_brazier_approach = flanking_doors.iter().any(|&did| {
            let d_tiles = state.grid.door_tiles(did);
            reachable_all_doors.iter().any(|&(rx, ry)| {
                let fp = Footprint::new(rx, ry, p_fp.w, p_fp.h);
                let adjacent_to_door = d_tiles
                    .iter()
                    .any(|&(dx, dy)| fp.edge_distance(Footprint::new(dx, dy, 1, 1)) <= 1);
                adjacent_to_door
                    && (state.is_footprint_in_shadow(fp)
                        || is_footprint_in_shadow_with_props(
                            &state.grid,
                            &extinguished_props,
                            fp,
                        ))
            })
        });
        if !has_shadow_or_brazier_approach {
            errors.push(
                "Stealth affordance violated: no locked flanking/postern door has a shadow or brazier-extinguishable 2x2 approach"
                    .to_string(),
            );
        }
    }

    let has_extinguishable_light = state
        .props
        .iter()
        .any(|p| p.extinguishable && (p.light_radius > 0.0 || p.extinguished));
    if !has_extinguishable_light {
        errors.push(
            "Stealth affordance violated: dungeon has no extinguishable light-emitting prop (e.g. brazier)"
                .to_string(),
        );
    }

    // -------------------------------------------------------------------------
    // 4. Diplomacy Route Affordance & Scoped Factions
    // -------------------------------------------------------------------------
    let unseen_unlocked = dungeon_bfs_reachable_unseen(state, p_fp, Some(&no_locked));
    let unseen_all_doors = dungeon_bfs_reachable_unseen(state, p_fp, None);

    let non_hostile_informants: Vec<&Actor> = state
        .actors
        .iter()
        .filter(|a| {
            !a.is_player
                && a.is_alive()
                && a.disposition != Disposition::Hostile
                && a.dialogue_id.is_some()
        })
        .collect();
    if non_hostile_informants.is_empty() {
        errors.push(
            "Diplomacy affordance violated: dungeon has no living non-hostile dialogue informant/contact"
                .to_string(),
        );
    } else {
        let reaches_contact_without_locked = non_hostile_informants.iter().any(|npc| {
            unseen_unlocked.iter().any(|&(rx, ry)| {
                Footprint::new(rx, ry, p_fp.w, p_fp.h).edge_distance(npc.footprint) <= 2
            })
        });
        if !reaches_contact_without_locked {
            errors.push(
                "Diplomacy affordance violated: no non-hostile dialogue contact is reachable via 2x2 BFS without crossing a hostile vision cone or locked door"
                    .to_string(),
            );
        }

        let friendly_informants: Vec<&Actor> = non_hostile_informants
            .iter()
            .copied()
            .filter(|a| a.disposition == Disposition::Friendly)
            .collect();
        if !friendly_informants.is_empty() {
            let reaches_friendly_unseen = friendly_informants.iter().any(|npc| {
                unseen_all_doors.iter().any(|&(rx, ry)| {
                    Footprint::new(rx, ry, p_fp.w, p_fp.h).edge_distance(npc.footprint) <= 2
                })
            });
            if !reaches_friendly_unseen {
                errors.push(
                    "Diplomacy affordance violated: no Friendly informant is reachable via 2x2 BFS without crossing a hostile vision cone"
                        .to_string(),
                );
            }
        }
    }

    // Scoped faction IDs: no empty hostile factions, no non-boss sharing boss faction, >= 2 squad factions
    let boss_id = boss.map(|b| b.id);
    let boss_faction = boss.map(|b| b.faction.as_str()).unwrap_or("");
    let mut non_boss_squad_factions: BTreeSet<&str> = BTreeSet::new();
    for a in &state.actors {
        if a.is_player || !a.is_alive() {
            continue;
        }
        let is_boss = boss_id == Some(a.id);
        let is_hostile_or_guard = a.disposition == Disposition::Hostile
            || (a.disposition == Disposition::Neutral && a.dialogue_id.is_some());
        if !is_hostile_or_guard {
            continue;
        }
        if a.faction.trim().is_empty() {
            errors.push(format!(
                "Faction integrity violated: actor '{}' ({}) has empty faction ID",
                a.name, a.role
            ));
            continue;
        }
        if !is_boss {
            if !boss_faction.is_empty() && a.faction == boss_faction {
                errors.push(format!(
                    "Faction scoping violated: non-boss actor '{}' ({}) shares boss faction '{}' (risk of accidental global/boss pacification)",
                    a.name, a.role, boss_faction
                ));
            }
            if a.dialogue_id.is_some() || a.patrol_waypoints.len() >= 1 {
                non_boss_squad_factions.insert(a.faction.as_str());
            }
        }
    }
    if non_boss_squad_factions.len() < 2 {
        errors.push(format!(
            "Faction scoping violated: expected >= 2 distinct scoped hostile/guard squad factions, found {:?}",
            non_boss_squad_factions
        ));
    }

    if state.world_tick == 0 {
        for flag in &state.world_flags {
            if flag == "boss_persuaded" || flag.ends_with("_pacified") {
                errors.push(format!(
                    "Diplomacy integrity violated: accidental pacification flag '{flag}' already set on tick 0"
                ));
            }
        }
    }

    if let Some(boss_actor) = boss {
        match boss_actor.dialogue_id.as_deref() {
            None => errors.push(format!(
                "Diplomacy affordance violated: boss '{}' has no dialogue_id for parley",
                boss_actor.name
            )),
            Some(did) => {
                if let Some(def) = state.dynamic_dialogues.get(did) {
                    let base_max_cha = AbilityAllocation::new(0, 10, 0)
                        .derived_stats()
                        .persuasion_skill;
                    let _ = validate_boss_dialogue_dc(&boss_actor.name, def, base_max_cha, &mut errors);
                }
            }
        }
    }

    // -------------------------------------------------------------------------
    // 5. Patrol & Prop Integrity
    // -------------------------------------------------------------------------
    for a in &state.actors {
        if a.is_player || !a.is_alive() || a.patrol_waypoints.is_empty() {
            continue;
        }
        let mut prev_wp: Option<Footprint> = None;
        for &(wx, wy) in &a.patrol_waypoints {
            let wp_fp = Footprint::new(wx, wy, a.footprint.w, a.footprint.h);
            if !state.grid.can_place_footprint(wp_fp) {
                errors.push(format!(
                    "Patrol integrity violated: waypoint ({wx},{wy}) for '{}' ({}x{}) is not walkable",
                    a.name, a.footprint.w, a.footprint.h
                ));
            }
            for (tx, ty) in wp_fp.tiles() {
                match state.grid.get(tx, ty) {
                    Some(TileKind::Wall | TileKind::Pillar | TileKind::PropSolid) => {
                        errors.push(format!(
                            "Patrol integrity violated: waypoint ({wx},{wy}) for '{}' overlaps solid tile at ({tx},{ty})",
                            a.name
                        ));
                    }
                    Some(TileKind::LinkedDoor { door_id, .. }) => {
                        errors.push(format!(
                            "Patrol integrity violated: waypoint ({wx},{wy}) for '{}' sits on LinkedDoor #{door_id} at ({tx},{ty})",
                            a.name
                        ));
                    }
                    None => {
                        errors.push(format!(
                            "Patrol integrity violated: waypoint ({wx},{wy}) for '{}' is out of bounds at ({tx},{ty})",
                            a.name
                        ));
                    }
                    _ => {}
                }
            }
            if let Some(prev) = prev_wp {
                // Verify consecutive waypoints are mutually reachable without crossing walls or closed doors
                let leg_reach = dungeon_bfs_reachable(state, prev, Some(&no_locked));
                if !leg_reach.contains(&(wp_fp.x, wp_fp.y)) {
                    errors.push(format!(
                        "Patrol integrity violated: '{}' cannot traverse from waypoint ({},{}) to ({},{})",
                        a.name, prev.x, prev.y, wp_fp.x, wp_fp.y
                    ));
                }
            }
            prev_wp = Some(wp_fp);
        }
    }

    // Check every light-emitting / extinguishable prop
    for prop in &state.props {
        if !state.grid.in_bounds(prop.x, prop.y) {
            errors.push(format!(
                "Prop integrity violated: prop #{} ('{}') at ({},{}) is out of bounds",
                prop.id, prop.tile_model_id, prop.x, prop.y
            ));
        }
        if !prop.light_radius.is_finite() || prop.light_radius < 0.0 {
            errors.push(format!(
                "Prop integrity violated: prop #{} ('{}') has invalid light_radius={}",
                prop.id, prop.tile_model_id, prop.light_radius
            ));
        }
        if prop.extinguished {
            if prop.light_radius != 0.0 || prop.effective_light_radius() != 0.0 {
                errors.push(format!(
                    "Prop integrity violated: extinguished prop #{} ('{}') must have light_radius == 0.0 and effective_light_radius() == 0.0 (got {}, {})",
                    prop.id, prop.tile_model_id, prop.light_radius, prop.effective_light_radius()
                ));
            }
        } else {
            if prop.extinguishable && prop.light_radius <= 0.0 {
                errors.push(format!(
                    "Prop integrity violated: lit extinguishable prop #{} ('{}') must have positive light_radius (got {})",
                    prop.id, prop.tile_model_id, prop.light_radius
                ));
            }
            if prop.light_radius > 0.0 {
                if prop.effective_light_radius() != prop.light_radius {
                    errors.push(format!(
                        "Prop integrity violated: lit prop #{} ('{}') effective_light_radius()={} != light_radius={}",
                        prop.id, prop.tile_model_id, prop.effective_light_radius(), prop.light_radius
                    ));
                }
                let mut sim_ext = prop.clone();
                sim_ext.extinguished = true;
                if sim_ext.effective_light_radius() != 0.0 {
                    errors.push(format!(
                        "Prop integrity violated: prop #{} ('{}') effective_light_radius() did not become 0.0 when extinguished",
                        prop.id, prop.tile_model_id
                    ));
                }
            }
        }
    }

    // Ensure at least one reachable door exists if the dungeon has doors
    if !state.doors.is_empty() && reachable_unlocked.is_empty() {
        errors.push("Player spawn has zero unlocked reachable tiles".to_string());
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Extends `validate_dungeon_invariants` with `ContentRegistry`-backed verification:
/// - `reg.dungeon.goal_pos` matches the Vault objective & is reachable from the Boss.
/// - Max-CHA (`CHA 10`) effective Persuasion (including CHA loadout accessories) beats every
///   leveraged boss Persuasion DC in `dialogues.toml`.
/// - A non-hostile informant reachable via vision-cone-avoiding `2x2` BFS (expanding doors
///   unlocked by reachable non-hostile contacts) supplies a `leverage_flag` used by the boss.
pub fn validate_dungeon_invariants_with_registry(
    state: &GameState,
    reg: &ContentRegistry,
) -> Result<(), Vec<String>> {
    let mut errors = match validate_dungeon_invariants(state) {
        Ok(()) => Vec::new(),
        Err(e) => e,
    };

    if state.zone_id != ZoneId::Dungeon {
        return Err(errors);
    }
    let Some(player) = state.player() else {
        return Err(errors);
    };
    let p_fp = player.footprint;

    // Verify reg.dungeon.goal_pos agrees with on-ground goal item & is walkable
    let [gx, gy] = reg.dungeon.goal_pos;
    if !state.grid.can_place_footprint(Footprint::new(gx, gy, 1, 1)) {
        errors.push(format!(
            "reg.dungeon.goal_pos ({gx},{gy}) is not 1x1-walkable"
        ));
    }
    if let Some((item_x, item_y)) = find_goal_pos_on_ground(state, &reg.dungeon.goal_tag) {
        if (item_x, item_y) != (gx, gy) {
            errors.push(format!(
                "Goal item '{}' at ({item_x},{item_y}) does not match reg.dungeon.goal_pos ({gx},{gy})",
                reg.dungeon.goal_tag
            ));
        }
    }

    // Max-CHA effective persuasion vs leveraged boss DC
    let max_cha_persuasion = match max_cha_effective_persuasion(reg) {
        Ok(v) => Some(v),
        Err(e) => {
            errors.push(format!("Failed computing max-CHA effective Persuasion: {e}"));
            None
        }
    };

    let mut boss_leverage_flags = BTreeSet::new();
    if let Some(boss) = find_dungeon_boss(state) {
        if let Some(did) = boss.dialogue_id.as_deref() {
            match state.get_dialogue_def(did, reg) {
                None => errors.push(format!(
                    "Boss '{}' dialogue_id '{did}' not found in ContentRegistry",
                    boss.name
                )),
                Some(def) => {
                    if let Some(max_p) = max_cha_persuasion {
                        boss_leverage_flags =
                            validate_boss_dialogue_dc(&boss.name, def, max_p, &mut errors);
                    }
                }
            }
        }
    }

    // Verify diplomacy leverage reachability: starting from unlocked doors only, iteratively
    // unlock doors granted by non-hostile dialogue contacts reachable without crossing hostile
    // vision cones, and confirm a reachable informant grants one of the boss's leverage flags.
    if !boss_leverage_flags.is_empty() {
        let mut unlocked_via_diplomacy: BTreeSet<u32> = BTreeSet::new();
        let mut granted_flags: BTreeSet<String> = state.world_flags.clone();

        loop {
            let unseen = dungeon_bfs_reachable_unseen(state, p_fp, Some(&unlocked_via_diplomacy));
            let prev_doors = unlocked_via_diplomacy.len();
            let prev_flags = granted_flags.len();

            for npc in &state.actors {
                if npc.is_player
                    || !npc.is_alive()
                    || npc.disposition == Disposition::Hostile
                {
                    continue;
                }
                let Some(did) = npc.dialogue_id.as_deref() else {
                    continue;
                };
                let can_talk = unseen.iter().any(|&(rx, ry)| {
                    Footprint::new(rx, ry, p_fp.w, p_fp.h).edge_distance(npc.footprint) <= 2
                });
                if !can_talk {
                    continue;
                }
                if let Some(def) = state.get_dialogue_def(did, reg) {
                    unlocked_via_diplomacy.extend(dialogue_unlock_doors(def));
                    granted_flags.extend(dialogue_set_flags(def));
                }
            }

            if unlocked_via_diplomacy.len() == prev_doors && granted_flags.len() == prev_flags {
                break;
            }
        }

        let supplies_boss_leverage = boss_leverage_flags
            .iter()
            .any(|fl| granted_flags.contains(fl));
        if !supplies_boss_leverage {
            errors.push(format!(
                "Diplomacy leverage chain broken: no non-hostile informant reachable without crossing hostile vision cones grants any boss leverage flag in {:?}",
                boss_leverage_flags
            ));
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Panics with a formatted diagnostic report if any Dungeon invariant fails.
pub fn assert_dungeon_invariants(state: &GameState) {
    if let Err(errs) = validate_dungeon_invariants(state) {
        panic!(
            "Dungeon invariant failure (seed={}, {} issue(s)):\n - {}",
            state.seed,
            errs.len(),
            errs.join("\n - ")
        );
    }
}

/// Panics with a formatted diagnostic report if any Dungeon or registry-backed invariant fails.
pub fn assert_dungeon_invariants_with_registry(state: &GameState, reg: &ContentRegistry) {
    if let Err(errs) = validate_dungeon_invariants_with_registry(state, reg) {
        panic!(
            "Dungeon invariant failure with registry (seed={}, {} issue(s)):\n - {}",
            state.seed,
            errs.len(),
            errs.join("\n - ")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn load_reg() -> ContentRegistry {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let data_dir = manifest_dir.parent().unwrap().join("data");
        ContentRegistry::load_from_dir(&data_dir).expect("load data/*.toml")
    }

    #[test]
    fn test_ironcrown_keep_seed42_passes_all_3_pillar_invariants() {
        let reg = load_reg();
        for alloc in [
            AbilityAllocation::new(10, 0, 0),
            AbilityAllocation::new(0, 10, 0),
            AbilityAllocation::new(0, 0, 10),
            AbilityAllocation::new(4, 3, 3),
        ] {
            let state = GameState::new_dungeon_with_allocation(42, alloc, &reg)
                .expect("generate Ironcrown Keep seed 42");
            assert_dungeon_invariants(&state);
            assert_dungeon_invariants_with_registry(&state, &reg);
        }
    }

    #[test]
    fn test_dungeon_validator_catches_broken_invariants() {
        let reg = load_reg();
        let base = GameState::new_dungeon_with_allocation(42, AbilityAllocation::new(4, 3, 3), &reg)
            .expect("generate Ironcrown Keep");
        assert!(validate_dungeon_invariants(&base).is_ok());

        // 1. Extinguished prop with non-zero light_radius must fail
        let mut bad_prop = base.clone();
        if let Some(brazier) = bad_prop.props.iter_mut().find(|p| p.extinguishable) {
            brazier.extinguished = true;
            // Deliberately forget to zero light_radius
        }
        let prop_errs = validate_dungeon_invariants(&bad_prop).unwrap_err();
        assert!(
            prop_errs.iter().any(|e| e.contains("extinguished prop")),
            "expected extinguished prop error, got {prop_errs:?}"
        );

        // 2. Non-boss actor sharing boss faction must fail scoped faction check
        let mut bad_faction = base.clone();
        let boss_fac = find_dungeon_boss(&bad_faction).unwrap().faction.clone();
        if let Some(guard) = bad_faction
            .actors
            .iter_mut()
            .find(|a| !a.is_player && a.role != "dungeon_warlord" && a.disposition == Disposition::Hostile)
        {
            guard.faction = boss_fac;
        }
        let fac_errs = validate_dungeon_invariants(&bad_faction).unwrap_err();
        assert!(
            fac_errs.iter().any(|e| e.contains("Faction scoping violated")),
            "expected faction scoping error, got {fac_errs:?}"
        );

        // 3. Patrol waypoint placed on a LinkedDoor tile must fail
        let mut bad_patrol = base.clone();
        let door_tile = bad_patrol.grid.door_tiles(1)[0];
        if let Some(patroller) = bad_patrol
            .actors
            .iter_mut()
            .find(|a| !a.is_player && !a.patrol_waypoints.is_empty())
        {
            patroller.patrol_waypoints.push(door_tile);
        }
        let pat_errs = validate_dungeon_invariants(&bad_patrol).unwrap_err();
        assert!(
            pat_errs.iter().any(|e| e.contains("Patrol integrity violated")),
            "expected patrol waypoint error, got {pat_errs:?}"
        );

        // 4. Accidental global pacification flag on tick 0 must fail
        let mut bad_flag = base.clone();
        bad_flag.world_flags.insert("boss_persuaded".to_string());
        let flag_errs = validate_dungeon_invariants(&bad_flag).unwrap_err();
        assert!(
            flag_errs.iter().any(|e| e.contains("accidental pacification flag")),
            "expected accidental pacification flag error, got {flag_errs:?}"
        );
    }
}
