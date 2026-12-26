use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::path::PathBuf;
use std::process;

use rpg_core::actor::Actor;
use rpg_core::grid::{DoorState, Footprint, TileKind, TileSurface};
use rpg_core::items::DungeonRoomDef;
use rpg_core::{
    state_hash, step_action, AbilityAllocation, AlertState, ContentRegistry, Disposition,
    GameEvent, GameState, PlayerAction,
};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Policy {
    Brawler,
    Stealth,
    Pacifist,
    Hybrid,
}

impl Policy {
    fn parse(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "brawler" => Ok(Self::Brawler),
            "stealth" => Ok(Self::Stealth),
            "pacifist" => Ok(Self::Pacifist),
            "hybrid" => Ok(Self::Hybrid),
            other => Err(format!(
                "Invalid --policy '{other}' (expected brawler|stealth|pacifist|hybrid)"
            )),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Brawler => "brawler",
            Self::Stealth => "stealth",
            Self::Pacifist => "pacifist",
            Self::Hybrid => "hybrid",
        }
    }
}

#[derive(Debug, Serialize)]
struct BuildInfo {
    strength: u32,
    charisma: u32,
    stealth: u32,
}

#[derive(Debug, Serialize)]
struct PlaytestReport {
    build: BuildInfo,
    policy: String,
    seed: u64,
    completed: bool,
    outcome: String,
    entered_keep: bool,
    max_y_progress: i32,
    min_dist_to_goal: u32,
    moves: u32,
    actions: u32,
    ticks: u64,
    health_lost: i32,
    hp_remaining: i32,
    max_hp: i32,
    heals_used: u32,
    times_spotted: u32,
    times_suspicious: u32,
    stealth_reentries: u32,
    key_items_picked: u32,
    enemies_killed: u32,
    enemies_pacified: u32,
    damage_dealt: i32,
    damage_taken: i32,
    doors_smashed: u32,
    doors_picked: u32,
    doors_unlocked: u32,
    doors_opened: u32,
    dialogue_checks_passed: u32,
    dialogue_checks_failed: u32,
    backstabs: u32,
    interrupts: u32,
    parries: u32,
    state_hash: String,
}

struct SimMemory {
    talked_npcs: BTreeSet<u64>,
    failed_dialogue_npcs: BTreeSet<u64>,
    /// Door IDs where `PickLock` failed in `(door_id, in_shadow)`.
    failed_pick_doors: BTreeSet<(u32, bool)>,
    /// Door IDs where `SmashDoor` failed to reduce HP / was impossible.
    failed_smash_doors: BTreeSet<u32>,
    prev_suspicious_ids: BTreeSet<u64>,
    stealth_retry_cooldown: u32,
    evade_streak: u32,
    spawn_y: i32,
    min_y_reached: i32,
    max_y_reached: i32,
    min_dist_to_goal: u32,
    spawn_room_id: Option<String>,
    spawn_was_outdoor_surface: bool,
    crossed_door_tile: bool,
    entered_keep: bool,
}

impl SimMemory {
    fn new(state: &GameState, reg: &ContentRegistry, goal_pos: Footprint) -> Self {
        let (spawn_y, spawn_dist, spawn_room_id, spawn_was_outdoor_surface) =
            if let Some(p) = state.player() {
                let (cx, cy) = p.footprint.center_f32();
                let room_id = room_containing(reg, cx.round() as i32, cy.round() as i32)
                    .map(|r| r.id.clone());
                let outdoor_surface = is_outdoor_surface(state, p.footprint);
                (
                    p.footprint.y,
                    p.footprint.edge_distance(goal_pos),
                    room_id,
                    outdoor_surface,
                )
            } else {
                (0, u32::MAX, None, false)
            };

        Self {
            talked_npcs: BTreeSet::new(),
            failed_dialogue_npcs: BTreeSet::new(),
            failed_pick_doors: BTreeSet::new(),
            failed_smash_doors: BTreeSet::new(),
            prev_suspicious_ids: BTreeSet::new(),
            stealth_retry_cooldown: 0,
            evade_streak: 0,
            spawn_y,
            min_y_reached: spawn_y,
            max_y_reached: spawn_y,
            min_dist_to_goal: spawn_dist,
            spawn_room_id,
            spawn_was_outdoor_surface,
            crossed_door_tile: false,
            entered_keep: false,
        }
    }

    fn update_progress(&mut self, state: &GameState, reg: &ContentRegistry, goal_pos: Footprint) {
        let Some(p) = state.player() else {
            return;
        };
        let fp = p.footprint;
        if fp.y < self.min_y_reached {
            self.min_y_reached = fp.y;
        }
        if fp.y > self.max_y_reached {
            self.max_y_reached = fp.y;
        }
        let d = fp.edge_distance(goal_pos);
        if d < self.min_dist_to_goal {
            self.min_dist_to_goal = d;
        }

        // Check if standing on/overlapping any door tile.
        let mut on_door = false;
        for dy in 0..(fp.h as i32) {
            for dx in 0..(fp.w as i32) {
                if matches!(
                    state.grid.get(fp.x + dx, fp.y + dy),
                    Some(TileKind::LinkedDoor { .. })
                ) {
                    on_door = true;
                    break;
                }
            }
            if on_door {
                break;
            }
        }
        if on_door {
            self.crossed_door_tile = true;
        }

        let (cx, cy) = fp.center_f32();
        let cur_room = room_containing(reg, cx.round() as i32, cy.round() as i32);
        let left_spawn_room = cur_room.is_some_and(|r| {
            self.spawn_room_id
                .as_deref()
                .is_some_and(|sr| sr != r.id.as_str())
        });
        let moved_closer_to_goal = self.spawn_y.abs_diff(goal_pos.y)
            > fp.y.abs_diff(goal_pos.y) + 2;

        // Entering the keep: either moved from an outdoor surface onto interior floor past a door,
        // or crossed a door tile into a non-spawn room closer to the goal.
        if !self.entered_keep && left_spawn_room {
            if self.crossed_door_tile && moved_closer_to_goal {
                self.entered_keep = true;
            } else if self.spawn_was_outdoor_surface
                && !is_outdoor_surface(state, fp)
                && self.crossed_door_tile
            {
                self.entered_keep = true;
            }
        }
    }

    fn max_y_progress(&self, goal_pos: Footprint) -> i32 {
        if goal_pos.y <= self.spawn_y {
            (self.spawn_y - self.min_y_reached).max(0)
        } else {
            (self.max_y_reached - self.spawn_y).max(0)
        }
    }
}

fn room_containing(
    reg: &ContentRegistry,
    x: i32,
    y: i32,
) -> Option<&DungeonRoomDef> {
    reg.dungeon
        .rooms
        .iter()
        .find(|r| x >= r.x && x < r.x + r.w as i32 && y >= r.y && y < r.y + r.h as i32)
}

fn is_outdoor_surface(state: &GameState, fp: Footprint) -> bool {
    let (cx, cy) = fp.center_f32();
    let s = state.grid.get_surface(cx.round() as i32, cy.round() as i32);
    s == TileSurface::Grass as u8 || s == TileSurface::Dirt as u8
}

fn resolve_data_dir(explicit: Option<String>) -> PathBuf {
    if let Some(p) = explicit {
        return PathBuf::from(p);
    }
    let local = PathBuf::from("data");
    if local.is_dir() {
        return local;
    }
    let parent = PathBuf::from("../data");
    if parent.is_dir() {
        return parent;
    }
    local
}

fn has_line_of_sight(state: &GameState, from: Footprint, to: Footprint) -> bool {
    let (fcx, fcy) = from.center_f32();
    let (tcx, tcy) = to.center_f32();
    let mut x0 = fcx.floor() as i32;
    let mut y0 = fcy.floor() as i32;
    let x1 = tcx.floor() as i32;
    let y1 = tcy.floor() as i32;

    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;

    loop {
        if x0 == x1 && y0 == y1 {
            return true;
        }
        if let Some(tile) = state.grid.get(x0, y0) {
            if matches!(
                tile,
                TileKind::Wall | TileKind::Pillar | TileKind::LinkedDoor { open: false, .. }
            ) {
                return false;
            }
        } else {
            return false;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            y0 += sy;
        }
    }
}

fn is_in_vision_cone(actor: &Actor, target: Footprint) -> bool {
    let dist = actor.footprint.edge_distance(target);
    if dist > actor.vision_radius {
        return false;
    }
    let (acx, acy) = actor.footprint.center_f32();
    let (tcx, tcy) = target.center_f32();
    let vx = tcx - acx;
    let vy = tcy - acy;
    let (fx, fy) = (actor.facing.0 as f32, actor.facing.1 as f32);
    if fx == 0.0 && fy == 0.0 {
        return true;
    }
    let dot = vx * fx + vy * fy;
    dot >= 0.0
}

fn is_behind_actor(actor: &Actor, observer: Footprint) -> bool {
    let (acx, acy) = actor.footprint.center_f32();
    let (ocx, ocy) = observer.center_f32();
    let vx = ocx - acx;
    let vy = ocy - acy;
    let (fx, fy) = (actor.facing.0 as f32, actor.facing.1 as f32);
    if fx == 0.0 && fy == 0.0 {
        return false;
    }
    // Observer is behind actor if facing dot vector-to-observer < 0
    (vx * fx + vy * fy) < 0.0
}

fn is_spotted_by_hostile(state: &GameState, pfp: Footprint) -> bool {
    state.actors.iter().any(|a| {
        !a.is_player
            && a.hp > 0
            && a.disposition == Disposition::Hostile
            && a.alert_state == AlertState::Alerted
            && a.footprint.edge_distance(pfp) <= a.vision_radius
            && has_line_of_sight(state, a.footprint, pfp)
    })
}

fn player_has_key_tag(state: &GameState, tag: &str) -> bool {
    state.player_has_quest_tag(tag)
}

fn can_pick_door(ds: &DoorState, in_shadow: bool, mem: &SimMemory) -> bool {
    !ds.broken && ds.locked && !mem.failed_pick_doors.contains(&(ds.door_id, in_shadow))
}

fn can_smash_door(ds: &DoorState, mem: &SimMemory) -> bool {
    !ds.broken && ds.hp > 0 && ds.max_hp > 0 && !mem.failed_smash_doors.contains(&ds.door_id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DoorRouteMode {
    /// Only open unlocked doors or doors for which we already carry the key.
    UnlockedOnly,
    /// Allow planning through locked doors we might still pick or smash (with penalty).
    AllowViableLocked,
    /// Allow planning through any closed door (last-resort diagnostic pathing).
    AllowAnyLocked,
}

fn step_penalty(
    state: &GameState,
    nfp: Footprint,
    avoid_enemies: bool,
    prefer_shadow: bool,
) -> u32 {
    let mut cost = 10u32;

    if prefer_shadow && state.is_footprint_in_shadow(nfp) {
        cost = 7;
    }

    if avoid_enemies {
        for a in &state.actors {
            if a.is_player || a.hp <= 0 || a.disposition != Disposition::Hostile {
                continue;
            }
            let dist = a.footprint.edge_distance(nfp);
            if dist <= 1 {
                cost += 120;
            } else if dist <= a.vision_radius {
                if is_in_vision_cone(a, nfp) && has_line_of_sight(state, a.footprint, nfp) {
                    cost += match a.alert_state {
                        AlertState::Alerted => 110,
                        AlertState::Suspicious => 75,
                        AlertState::Unaware => 45,
                    };
                } else {
                    cost += match a.alert_state {
                        AlertState::Alerted => 40,
                        AlertState::Suspicious => 20,
                        AlertState::Unaware => 10,
                    };
                }
            }
        }
    }

    cost
}

/// Deterministic weighted Dijkstra over the player's actual multi-tile footprint.
/// Returns `(first_dir, total_cost)` toward the cheapest tile where `goal(fp)` is true.
fn dijkstra_next_step<F>(
    state: &GameState,
    reg: &ContentRegistry,
    player: &Actor,
    door_mode: DoorRouteMode,
    mem: &SimMemory,
    avoid_enemies: bool,
    prefer_shadow: bool,
    goal: F,
) -> Option<((i32, i32), u32)>
where
    F: Fn(Footprint) -> bool,
{
    let start = player.footprint;
    if goal(start) {
        return None;
    }

    let dirs = [(0, -1), (0, 1), (-1, 0), (1, 0)];
    let mut best_cost: BTreeMap<(i32, i32), u32> = BTreeMap::new();
    // Min-heap keyed by (cost, tie_break_y, tie_break_x, dir_idx)
    let mut heap: BinaryHeap<Reverse<(u32, i32, i32, usize)>> = BinaryHeap::new();
    let mut first_dirs: BTreeMap<(i32, i32), (i32, i32)> = BTreeMap::new();

    best_cost.insert((start.x, start.y), 0);

    for (di, (dx, dy)) in dirs.iter().enumerate() {
        let nfp = Footprint::new(start.x + dx, start.y + dy, start.w, start.h);
        if let Some(door_cost) =
            footprint_traversal_cost(state, reg, player, nfp, door_mode, mem)
        {
            let step = step_penalty(state, nfp, avoid_enemies, prefer_shadow) + door_cost;
            let key = (nfp.x, nfp.y);
            best_cost.insert(key, step);
            first_dirs.insert(key, (*dx, *dy));
            heap.push(Reverse((step, nfp.y, nfp.x, di)));
        }
    }

    while let Some(Reverse((cost, y, x, _))) = heap.pop() {
        if let Some(&known) = best_cost.get(&(x, y)) {
            if cost > known {
                continue;
            }
        }
        let fp = Footprint::new(x, y, start.w, start.h);
        if goal(fp) {
            return first_dirs.get(&(x, y)).copied().map(|d| (d, cost));
        }
        let fdir = *first_dirs.get(&(x, y)).unwrap();

        for (di, (dx, dy)) in dirs.iter().enumerate() {
            let nx = x + dx;
            let ny = y + dy;
            let nfp = Footprint::new(nx, ny, start.w, start.h);
            let Some(door_cost) =
                footprint_traversal_cost(state, reg, player, nfp, door_mode, mem)
            else {
                continue;
            };
            let next_cost =
                cost + step_penalty(state, nfp, avoid_enemies, prefer_shadow) + door_cost;
            let key = (nx, ny);
            if best_cost.get(&key).is_none_or(|&prev| next_cost < prev) {
                best_cost.insert(key, next_cost);
                first_dirs.insert(key, fdir);
                heap.push(Reverse((next_cost, ny, nx, di)));
            }
        }
    }

    None
}

/// Returns `Some(extra_door_cost)` if `fp` is walkable under `door_mode`, or `None` if blocked.
fn footprint_traversal_cost(
    state: &GameState,
    reg: &ContentRegistry,
    player: &Actor,
    fp: Footprint,
    door_mode: DoorRouteMode,
    mem: &SimMemory,
) -> Option<u32> {
    let mut extra = 0u32;
    for dy in 0..(fp.h as i32) {
        for dx in 0..(fp.w as i32) {
            let x = fp.x + dx;
            let y = fp.y + dy;
            let tile = state.grid.get(x, y)?;
            match tile {
                TileKind::Floor | TileKind::Rubble => {}
                TileKind::Grate1x1 => {
                    if fp.w != 1 || fp.h != 1 {
                        return None;
                    }
                }
                TileKind::Wall | TileKind::Pillar | TileKind::PropSolid => return None,
                TileKind::LinkedDoor { door_id, open } => {
                    if open {
                        continue;
                    }
                    let Some(ds) = state.doors.get(&door_id) else {
                        return None;
                    };
                    if !ds.locked {
                        extra = extra.max(12);
                        continue;
                    }
                    let has_key = ds
                        .key_tag
                        .as_deref()
                        .is_some_and(|t| player_has_key_tag(state, t));
                    if has_key {
                        extra = extra.max(18);
                        continue;
                    }
                    match door_mode {
                        DoorRouteMode::UnlockedOnly => return None,
                        DoorRouteMode::AllowViableLocked => {
                            let in_shadow = state.is_footprint_in_shadow(fp);
                            let eff_stealth = player.effective_stealth(in_shadow, reg);
                            let pick_viable = can_pick_door(ds, in_shadow, mem)
                                && eff_stealth >= ds.lock_dc as i32;
                            let pick_untested = can_pick_door(ds, in_shadow, mem);
                            let smash_viable = can_smash_door(ds, mem);
                            if pick_viable {
                                extra = extra.max(55);
                            } else if smash_viable && player.might_skill >= 35 {
                                extra = extra.max(70);
                            } else if pick_untested || smash_viable {
                                extra = extra.max(110);
                            } else {
                                return None;
                            }
                        }
                        DoorRouteMode::AllowAnyLocked => {
                            extra = extra.max(180);
                        }
                    }
                }
            }
        }
    }
    Some(extra)
}

fn adjacent_closed_door(state: &GameState, player_fp: Footprint) -> Option<u32> {
    let mut best: Option<(u32, u32)> = None;
    for door_id in state.doors.keys() {
        for (tx, ty) in state.grid.door_tiles(*door_id) {
            if matches!(
                state.grid.get(tx, ty),
                Some(TileKind::LinkedDoor { open: false, .. })
            ) {
                let dfp = Footprint::new(tx, ty, 1, 1);
                let dist = player_fp.edge_distance(dfp);
                if dist <= 1 && best.is_none_or(|(bd, _)| dist < bd) {
                    best = Some((dist, *door_id));
                }
            }
        }
    }
    best.map(|(_, id)| id)
}

fn find_heal_item(state: &GameState, reg: &ContentRegistry) -> Option<u64> {
    let player = state.player()?;
    player
        .inventory
        .placements
        .iter()
        .find(|p| {
            reg.consumables
                .get(p.item.def_id())
                .is_some_and(|c| c.heal_hp > 0)
        })
        .map(|p| p.item.instance_id)
}

fn pick_dialogue_choice(state: &GameState, reg: &ContentRegistry) -> Option<String> {
    let choices = state.visible_choices_for_active_dialogue(reg);
    if choices.is_empty() {
        return None;
    }
    let mut best: Option<(i32, &str)> = None;
    for ch in &choices {
        let label_l = ch.label.to_ascii_lowercase();
        let id_l = ch.id.to_ascii_lowercase();
        let mut score = 0i32;
        if let Some(ref sc) = ch.skill_check {
            if sc
                .leverage_flag
                .as_ref()
                .is_some_and(|f| state.world_flags.contains(f))
            {
                score += 120;
            } else {
                score += 55;
            }
        }
        if id_l.contains("watchword")
            || id_l.contains("ledger")
            || id_l.contains("secret")
            || id_l.contains("pass")
            || id_l.contains("unlock")
        {
            score += 95;
        }
        if id_l.contains("persuade")
            || id_l.contains("parley")
            || id_l.contains("ask")
            || id_l.contains("convince")
        {
            score += 50;
        }
        if ch.effect.is_some() {
            score += 25;
        }
        if id_l.contains("attack") || label_l.contains("attack") || label_l.contains("fight") {
            score -= 100;
        }
        if ch.next_node.is_none()
            && ch.skill_check.is_none()
            && ch.effect.is_none()
            && (id_l.contains("leave") || label_l.contains("leave") || label_l.contains("back"))
        {
            score -= 50;
        }
        if best.is_none_or(|(bs, _)| score > bs) {
            best = Some((score, ch.id.as_str()));
        }
    }
    best.map(|(_, id)| id.to_string())
}

fn find_unvisited_dialogue_npc_step(
    state: &GameState,
    reg: &ContentRegistry,
    player: &Actor,
    mem: &SimMemory,
    allow_hostile: bool,
    avoid_enemies: bool,
) -> Option<(i32, i32)> {
    let has_target = state.actors.iter().any(|a| {
        !a.is_player
            && a.hp > 0
            && a.disposition != Disposition::Pacified
            && !mem.talked_npcs.contains(&a.id)
            && !mem.failed_dialogue_npcs.contains(&a.id)
            && reg
                .creatures
                .get(&a.def_id)
                .is_some_and(|c| c.dialogue_id.is_some())
            && (allow_hostile || a.disposition != Disposition::Hostile)
    });
    if !has_target {
        return None;
    }

    dijkstra_next_step(
        state,
        reg,
        player,
        DoorRouteMode::UnlockedOnly,
        mem,
        avoid_enemies,
        avoid_enemies,
        |fp| {
            state.actors.iter().any(|a| {
                !a.is_player
                    && a.hp > 0
                    && a.disposition != Disposition::Pacified
                    && !mem.talked_npcs.contains(&a.id)
                    && !mem.failed_dialogue_npcs.contains(&a.id)
                    && reg
                        .creatures
                        .get(&a.def_id)
                        .is_some_and(|c| c.dialogue_id.is_some())
                    && (allow_hostile || a.disposition != Disposition::Hostile)
                    && fp.edge_distance(a.footprint) <= 2
            })
        },
    )
    .map(|(d, _)| d)
}

fn find_reachable_key_step(
    state: &GameState,
    reg: &ContentRegistry,
    player: &Actor,
    mem: &SimMemory,
    door_mode: DoorRouteMode,
    avoid_enemies: bool,
) -> Option<(i32, i32)> {
    let key_positions: Vec<(i32, i32)> = state
        .ground_items
        .iter()
        .filter(|g| {
            g.item
                .quest_tag
                .as_deref()
                .is_some_and(|t| t != reg.dungeon.goal_tag && !player_has_key_tag(state, t))
        })
        .map(|g| (g.x, g.y))
        .collect();
    if key_positions.is_empty() {
        return None;
    }

    dijkstra_next_step(
        state,
        reg,
        player,
        door_mode,
        mem,
        avoid_enemies,
        avoid_enemies,
        |fp| {
            key_positions
                .iter()
                .any(|&(kx, ky)| fp.edge_distance(Footprint::new(kx, ky, 1, 1)) <= 1)
        },
    )
    .map(|(d, _)| d)
}

fn pick_evade_step(
    state: &GameState,
    player: &Actor,
    enemy: &Actor,
) -> Option<(i32, i32)> {
    let pfp = player.footprint;
    let cur_dist = pfp.edge_distance(enemy.footprint);
    let dirs = [(0, -1), (0, 1), (-1, 0), (1, 0)];
    let mut best: Option<(i32, (i32, i32))> = None;

    for (dx, dy) in dirs {
        let nfp = Footprint::new(pfp.x + dx, pfp.y + dy, pfp.w, pfp.h);
        if !is_immediately_walkable(state, nfp) {
            continue;
        }
        let ndist = nfp.edge_distance(enemy.footprint);
        if ndist < cur_dist {
            continue;
        }
        let mut score = (ndist as i32 - cur_dist as i32) * 20;
        if state.is_footprint_in_shadow(nfp) {
            score += 18;
        }
        if !has_line_of_sight(state, enemy.footprint, nfp) {
            score += 25;
        }
        // Avoid stepping right into another hostile actor.
        for other in &state.actors {
            if other.id == enemy.id || other.is_player || other.hp <= 0 {
                continue;
            }
            if other.disposition == Disposition::Hostile
                && nfp.edge_distance(other.footprint) <= 1
            {
                score -= 50;
            }
        }
        if score > 0 && best.is_none_or(|(bs, _)| score > bs) {
            best = Some((score, (dx, dy)));
        }
    }
    best.map(|(_, d)| d)
}

fn is_immediately_walkable(state: &GameState, fp: Footprint) -> bool {
    for dy in 0..(fp.h as i32) {
        for dx in 0..(fp.w as i32) {
            let x = fp.x + dx;
            let y = fp.y + dy;
            let Some(tile) = state.grid.get(x, y) else {
                return false;
            };
            match tile {
                TileKind::Floor | TileKind::Rubble => {}
                TileKind::Grate1x1 => {
                    if fp.w != 1 || fp.h != 1 {
                        return false;
                    }
                }
                TileKind::LinkedDoor { open: true, .. } => {}
                _ => return false,
            }
        }
    }
    !state.actors.iter().any(|a| {
        !a.is_player && a.hp > 0 && a.footprint.overlaps(fp)
    })
}

fn choose_locked_door_action(
    state: &GameState,
    reg: &ContentRegistry,
    player: &Actor,
    ds: &DoorState,
    policy: Policy,
    mem: &SimMemory,
    has_alternate_route: bool,
) -> Option<PlayerAction> {
    let in_shadow = state.is_footprint_in_shadow(player.footprint);
    let eff_stealth = player.effective_stealth(in_shadow, reg);
    let pick_ok = can_pick_door(ds, in_shadow, mem);
    let smash_ok = can_smash_door(ds, mem);

    match policy {
        Policy::Brawler => {
            if smash_ok {
                return Some(PlayerAction::SmashDoor {
                    door_id: Some(ds.door_id),
                });
            }
            if pick_ok {
                return Some(PlayerAction::PickLock {
                    door_id: Some(ds.door_id),
                });
            }
            None
        }
        Policy::Stealth => {
            if pick_ok && eff_stealth >= ds.lock_dc as i32 {
                return Some(PlayerAction::PickLock {
                    door_id: Some(ds.door_id),
                });
            }
            // If we have an alternate route (key/NPC/unlocked door), detour instead of failing/smashing.
            if has_alternate_route {
                return None;
            }
            if pick_ok {
                return Some(PlayerAction::PickLock {
                    door_id: Some(ds.door_id),
                });
            }
            if smash_ok {
                return Some(PlayerAction::SmashDoor {
                    door_id: Some(ds.door_id),
                });
            }
            None
        }
        Policy::Pacifist => {
            if has_alternate_route {
                return None;
            }
            if pick_ok {
                return Some(PlayerAction::PickLock {
                    door_id: Some(ds.door_id),
                });
            }
            if smash_ok {
                return Some(PlayerAction::SmashDoor {
                    door_id: Some(ds.door_id),
                });
            }
            None
        }
        Policy::Hybrid => {
            if pick_ok && eff_stealth >= ds.lock_dc as i32 {
                return Some(PlayerAction::PickLock {
                    door_id: Some(ds.door_id),
                });
            }
            if smash_ok && player.might_skill >= 35 {
                return Some(PlayerAction::SmashDoor {
                    door_id: Some(ds.door_id),
                });
            }
            if has_alternate_route {
                return None;
            }
            if pick_ok {
                return Some(PlayerAction::PickLock {
                    door_id: Some(ds.door_id),
                });
            }
            if smash_ok {
                return Some(PlayerAction::SmashDoor {
                    door_id: Some(ds.door_id),
                });
            }
            None
        }
    }
}

fn run_sim(
    alloc: AbilityAllocation,
    policy: Policy,
    seed: u64,
    max_steps: u32,
    reg: &ContentRegistry,
) -> PlaytestReport {
    let mut state = match GameState::new_dungeon_with_allocation(seed, alloc, reg) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Failed to initialize dungeon: {err}");
            process::exit(2);
        }
    };

    let goal_pos = Footprint::new(reg.dungeon.goal_pos[0], reg.dungeon.goal_pos[1], 1, 1);
    let initial_max_hp = state.player().map(|p| p.max_hp).unwrap_or(0);
    let mut mem = SimMemory::new(&state, reg, goal_pos);

    let mut moves = 0u32;
    let mut actions = 0u32;
    let mut health_lost = 0i32;
    let mut heals_used = 0u32;
    let mut times_spotted = 0u32;
    let mut times_suspicious = 0u32;
    let mut stealth_reentries = 0u32;
    let mut key_items_picked = 0u32;
    let mut enemies_killed = 0u32;
    let mut enemies_pacified = 0u32;
    let mut damage_dealt = 0i32;
    let mut damage_taken = 0i32;
    let mut doors_smashed = 0u32;
    let mut doors_picked = 0u32;
    let mut doors_unlocked = 0u32;
    let mut doors_opened = 0u32;
    let mut dialogue_checks_passed = 0u32;
    let mut dialogue_checks_failed = 0u32;
    let mut backstabs = 0u32;
    let mut interrupts = 0u32;
    let mut parries = 0u32;

    let mut outcome = "timeout".to_string();
    let mut stuck_counter = 0u32;
    let mut last_pos = state.player().map(|p| (p.footprint.x, p.footprint.y));
    let mut last_tick = state.world_tick;

    // Enable stealth on start for Stealth, and for Hybrid when stealth investment is meaningful.
    let should_start_stealthed = match policy {
        Policy::Stealth => true,
        Policy::Hybrid => state.player().is_some_and(|p| p.stealth_skill >= 25),
        Policy::Brawler | Policy::Pacifist => false,
    };
    if should_start_stealthed {
        let evs = step_action(&mut state, reg, PlayerAction::ToggleStealth);
        actions += 1;
        record_events(
            &evs,
            state.player().map(|p| p.id).unwrap_or(1),
            &mut moves,
            &mut health_lost,
            &mut heals_used,
            &mut times_spotted,
            &mut enemies_killed,
            &mut enemies_pacified,
            &mut damage_dealt,
            &mut damage_taken,
            &mut doors_smashed,
            &mut doors_picked,
            &mut doors_opened,
            &mut dialogue_checks_passed,
            &mut dialogue_checks_failed,
            &mut backstabs,
            &mut interrupts,
            &mut parries,
        );
    }

    for _step in 0..max_steps {
        if state.victory.is_some() {
            outcome = "victory".to_string();
            break;
        }
        let Some(player) = state.player() else {
            outcome = "death".to_string();
            break;
        };
        if player.hp <= 0 {
            outcome = "death".to_string();
            break;
        }

        mem.update_progress(&state, reg, goal_pos);
        if mem.stealth_retry_cooldown > 0 {
            mem.stealth_retry_cooldown -= 1;
        }

        // Track suspicious transitions.
        for a in &state.actors {
            if !a.is_player
                && a.hp > 0
                && a.alert_state == AlertState::Suspicious
                && mem.prev_suspicious_ids.insert(a.id)
            {
                times_suspicious += 1;
            }
        }

        let pid = player.id;
        let hp_ratio = player.hp as f32 / player.max_hp.max(1) as f32;
        let stealth_before = player.stealth_active;
        let in_shadow_before = state.is_footprint_in_shadow(player.footprint);

        let action = if state.active_dialogue.is_some() {
            let npc_id = state.active_dialogue.as_ref().map(|d| d.npc_id);
            if let Some(choice_id) = pick_dialogue_choice(&state, reg) {
                PlayerAction::DialogueReply { choice_id }
            } else {
                if let Some(id) = npc_id {
                    mem.talked_npcs.insert(id);
                }
                PlayerAction::CloseDialogue
            }
        } else if hp_ratio < 0.55 {
            if let Some(heal_id) = find_heal_item(&state, reg) {
                PlayerAction::UseItem { item_id: heal_id }
            } else {
                decide_world_action(&state, reg, policy, goal_pos, &mut mem)
            }
        } else {
            decide_world_action(&state, reg, policy, goal_pos, &mut mem)
        };

        // Snapshot pre-action state for failure tracking.
        let active_npc_before = state.active_dialogue.as_ref().map(|d| d.npc_id);
        let door_before_toggle = match action {
            PlayerAction::ToggleDoor { door_id: Some(did) } => {
                state.doors.get(&did).map(|d| (did, d.locked))
            }
            _ => None,
        };
        let pick_attempt_door = match action {
            PlayerAction::PickLock { door_id: Some(did) } => Some((did, in_shadow_before)),
            _ => None,
        };
        let smash_attempt_door = match action {
            PlayerAction::SmashDoor { door_id: Some(did) } => {
                state.doors.get(&did).map(|d| (did, d.hp))
            }
            _ => None,
        };
        let pick_quest_item_before = match action {
            PlayerAction::PickupItem { instance_id } => state
                .ground_items
                .iter()
                .any(|g| g.item.instance_id == instance_id && g.item.quest_tag.is_some()),
            _ => false,
        };
        let was_stealth_toggle = matches!(action, PlayerAction::ToggleStealth);

        let evs = step_action(&mut state, reg, action);
        actions += 1;

        let mut step_failed_check = false;
        for e in &evs {
            if let GameEvent::ItemPickedUp { .. } = e {
                if pick_quest_item_before {
                    key_items_picked += 1;
                }
            }
            if let GameEvent::SkillCheckResolved {
                succeeded: false, ..
            } = e
            {
                step_failed_check = true;
            }
            if let GameEvent::DoorToggled {
                door_id, open: true, ..
            } = e
            {
                if door_before_toggle == Some((*door_id, true))
                    && state.doors.get(door_id).is_some_and(|d| !d.locked)
                {
                    doors_unlocked += 1;
                }
            }
        }
        if step_failed_check {
            if let Some(id) = active_npc_before {
                mem.failed_dialogue_npcs.insert(id);
                mem.talked_npcs.insert(id);
            }
        }
        if let Some((did, shadow_flag)) = pick_attempt_door {
            let still_locked = state.doors.get(&did).is_some_and(|d| d.locked);
            if still_locked {
                mem.failed_pick_doors.insert((did, shadow_flag));
            }
        }
        if let Some((did, hp_before)) = smash_attempt_door {
            let unchanged = state
                .doors
                .get(&did)
                .is_some_and(|d| !d.broken && d.hp >= hp_before);
            if unchanged {
                mem.failed_smash_doors.insert(did);
            }
        }
        if was_stealth_toggle {
            let stealth_after = state.player().is_some_and(|p| p.stealth_active);
            if !stealth_before && stealth_after {
                stealth_reentries += 1;
            } else if !stealth_before && !stealth_after {
                mem.stealth_retry_cooldown = 4;
            }
        }

        record_events(
            &evs,
            pid,
            &mut moves,
            &mut health_lost,
            &mut heals_used,
            &mut times_spotted,
            &mut enemies_killed,
            &mut enemies_pacified,
            &mut damage_dealt,
            &mut damage_taken,
            &mut doors_smashed,
            &mut doors_picked,
            &mut doors_opened,
            &mut dialogue_checks_passed,
            &mut dialogue_checks_failed,
            &mut backstabs,
            &mut interrupts,
            &mut parries,
        );

        mem.update_progress(&state, reg, goal_pos);

        if state.victory.is_some() {
            outcome = "victory".to_string();
            break;
        }
        if state.player().is_none_or(|p| p.hp <= 0) {
            outcome = "death".to_string();
            break;
        }

        let cur_pos = state.player().map(|p| (p.footprint.x, p.footprint.y));
        if cur_pos == last_pos && state.world_tick == last_tick {
            stuck_counter += 1;
            if stuck_counter >= 12 {
                outcome = "stuck".to_string();
                break;
            }
        } else {
            stuck_counter = 0;
            last_pos = cur_pos;
            last_tick = state.world_tick;
        }
    }

    let (hp_remaining, max_hp) = state
        .player()
        .map(|p| (p.hp.max(0), p.max_hp))
        .unwrap_or((0, initial_max_hp));

    PlaytestReport {
        build: BuildInfo {
            strength: alloc.strength,
            charisma: alloc.charisma,
            stealth: alloc.stealth,
        },
        policy: policy.as_str().to_string(),
        seed,
        completed: state.victory.is_some(),
        outcome,
        entered_keep: mem.entered_keep,
        max_y_progress: mem.max_y_progress(goal_pos),
        min_dist_to_goal: mem.min_dist_to_goal,
        moves,
        actions,
        ticks: state.world_tick,
        health_lost,
        hp_remaining,
        max_hp,
        heals_used,
        times_spotted,
        times_suspicious,
        stealth_reentries,
        key_items_picked,
        enemies_killed,
        enemies_pacified,
        damage_dealt,
        damage_taken,
        doors_smashed,
        doors_picked,
        doors_unlocked,
        doors_opened,
        dialogue_checks_passed,
        dialogue_checks_failed,
        backstabs,
        interrupts,
        parries,
        state_hash: format!("{:016x}", state_hash(&state)),
    }
}

fn decide_world_action(
    state: &GameState,
    reg: &ContentRegistry,
    policy: Policy,
    goal_pos: Footprint,
    mem: &mut SimMemory,
) -> PlayerAction {
    let player = state.player().expect("player checked alive");
    let pfp = player.footprint;
    let avoid_enemies = matches!(policy, Policy::Stealth)
        || (policy == Policy::Hybrid && player.stealth_active);

    // 1. Pick up goal item or nearby quest keys immediately.
    if let Some(gi) = state.ground_items.iter().find(|g| {
        let gfp = Footprint::new(g.x, g.y, 1, 1);
        pfp.edge_distance(gfp) <= 1 && g.item.quest_tag.is_some()
    }) {
        return PlayerAction::PickupItem {
            instance_id: gi.item.instance_id,
        };
    }

    // 2. Real stealth re-entry when unspotted and not adjacent to a hostile actor.
    let adjacent_hostile = state
        .actors
        .iter()
        .filter(|a| {
            !a.is_player
                && a.hp > 0
                && a.disposition == Disposition::Hostile
                && pfp.edge_distance(a.footprint) <= 1
        })
        .min_by_key(|a| a.hp);

    let wants_stealth = match policy {
        Policy::Stealth => true,
        Policy::Hybrid => player.stealth_skill >= 25 && !is_spotted_by_hostile(state, pfp),
        Policy::Brawler | Policy::Pacifist => false,
    };
    if wants_stealth
        && !player.stealth_active
        && mem.stealth_retry_cooldown == 0
        && adjacent_hostile.is_none()
        && !is_spotted_by_hostile(state, pfp)
    {
        return PlayerAction::ToggleStealth;
    }

    // 2.5 Dodge out of massive brute telegraphed sweeps (e.g. Warlord Varek) when a safe tile exists.
    let in_brute_telegraph = state.actors.iter().any(|a| {
        !a.is_player
            && a.is_alive()
            && a.footprint.w >= 3
            && a.telegraph.as_ref().is_some_and(|tel| {
                tel.target_tiles
                    .iter()
                    .any(|&(tx, ty)| pfp.contains(tx, ty))
            })
    });
    if in_brute_telegraph {
        let mut danger = BTreeSet::new();
        for a in &state.actors {
            if !a.is_player && a.is_alive() && a.footprint.w >= 3 {
                if let Some(tel) = &a.telegraph {
                    for &tile in &tel.target_tiles {
                        danger.insert(tile);
                    }
                }
            }
        }
        let escape = [
            (-1, 0), (1, 0), (0, -1), (0, 1),
            (-1, -1), (1, -1), (-1, 1), (1, 1),
        ]
        .into_iter()
        .filter(|&(dx, dy)| {
            let nfp = pfp.shifted(dx, dy);
            state.grid.can_place_footprint(nfp)
                && state.is_footprint_free(nfp, Some(player.id))
        })
        .min_by_key(|&(dx, dy)| {
            let nfp = pfp.shifted(dx, dy);
            nfp.tiles().iter().filter(|t| danger.contains(t)).count()
        });
        if let Some((dx, dy)) = escape {
            let next_ov = pfp
                .shifted(dx, dy)
                .tiles()
                .iter()
                .filter(|t| danger.contains(t))
                .count();
            if next_ov == 0 {
                return PlayerAction::Move { dx, dy };
            }
        }
    }

    // 3. Talk to unvisited dialogue NPCs (dist <= 2 for Friendly/Neutral, dist <= 6 + LOS for non-Alerted Hostile).
    if matches!(policy, Policy::Pacifist | Policy::Hybrid) {
        let spotted = state.is_player_spotted();
        if let Some(npc) = state.actors.iter().find(|a| {
            let max_r = if a.disposition == Disposition::Hostile {
                6
            } else {
                2
            };
            let hostile_ok = a.disposition != Disposition::Hostile
                || (!spotted
                    && a.alert_state != AlertState::Alerted
                    && has_line_of_sight(state, pfp, a.footprint));
            !a.is_player
                && a.hp > 0
                && a.disposition != Disposition::Pacified
                && !mem.talked_npcs.contains(&a.id)
                && !mem.failed_dialogue_npcs.contains(&a.id)
                && reg
                    .creatures
                    .get(&a.def_id)
                    .is_some_and(|c| c.dialogue_id.is_some())
                && pfp.edge_distance(a.footprint) <= max_r
                && hostile_ok
                && (policy == Policy::Pacifist
                    || a.disposition != Disposition::Hostile
                    || player.persuasion_skill >= 38)
        }) {
            mem.talked_npcs.insert(npc.id);
            return PlayerAction::TalkTo { target_id: npc.id };
        }
    }

    // 4. Handle adjacent hostile enemies.
    if let Some(enemy) = adjacent_hostile {
        mem.evade_streak = mem.evade_streak.saturating_add(1);
        let can_talk = matches!(policy, Policy::Pacifist | Policy::Hybrid)
            && !mem.talked_npcs.contains(&enemy.id)
            && !mem.failed_dialogue_npcs.contains(&enemy.id)
            && reg
                .creatures
                .get(&enemy.def_id)
                .is_some_and(|c| c.dialogue_id.is_some())
            && (policy == Policy::Pacifist || player.persuasion_skill >= 38);
        if can_talk {
            mem.talked_npcs.insert(enemy.id);
            return PlayerAction::TalkTo { target_id: enemy.id };
        }

        // Backstab opportunity: stealthed and target is unaware or facing away.
        if player.stealth_active
            && (enemy.alert_state != AlertState::Alerted || is_behind_actor(enemy, pfp))
            && policy != Policy::Pacifist
        {
            mem.evade_streak = 0;
            return PlayerAction::Attack {
                target_id: enemy.id,
            };
        }

        // Tactical evasion for Stealth (and low-HP Hybrid) when alerted and an escape tile exists.
        let low_hp = (player.hp as f32 / player.max_hp.max(1) as f32) < 0.65;
        let should_try_evade = match policy {
            Policy::Stealth => mem.evade_streak <= 2 && (low_hp || enemy.hp > player.hp / 2),
            Policy::Hybrid => mem.evade_streak <= 2 && low_hp && player.stealth_skill > player.might_skill,
            Policy::Pacifist => mem.evade_streak <= 4,
            Policy::Brawler => false,
        };
        if should_try_evade {
            if let Some((dx, dy)) = pick_evade_step(state, player, enemy) {
                return PlayerAction::Move { dx, dy };
            }
        }

        if policy != Policy::Pacifist {
            mem.evade_streak = 0;
            return PlayerAction::Attack {
                target_id: enemy.id,
            };
        }
    } else {
        mem.evade_streak = 0;
    }

    // 5. Open / unlock / pick / smash adjacent closed doors intelligently.
    if let Some(door_id) = adjacent_closed_door(state, pfp) {
        if let Some(ds) = state.doors.get(&door_id) {
            if !ds.locked {
                return PlayerAction::ToggleDoor {
                    door_id: Some(door_id),
                };
            }
            let has_key = ds
                .key_tag
                .as_deref()
                .is_some_and(|t| player_has_key_tag(state, t));
            if has_key {
                return PlayerAction::ToggleDoor {
                    door_id: Some(door_id),
                };
            }
            let has_npc_route = matches!(policy, Policy::Pacifist | Policy::Hybrid)
                && find_unvisited_dialogue_npc_step(
                    state,
                    reg,
                    player,
                    mem,
                    policy == Policy::Pacifist,
                    avoid_enemies,
                )
                .is_some();
            let has_key_route = find_reachable_key_step(
                state,
                reg,
                player,
                mem,
                DoorRouteMode::UnlockedOnly,
                avoid_enemies,
            )
            .is_some();
            let has_unlocked_goal_route = dijkstra_next_step(
                state,
                reg,
                player,
                DoorRouteMode::UnlockedOnly,
                mem,
                avoid_enemies,
                avoid_enemies,
                |fp| fp.edge_distance(goal_pos) <= 1,
            )
            .is_some();
            let has_alt_route = has_npc_route || has_key_route || has_unlocked_goal_route;

            if let Some(act) =
                choose_locked_door_action(state, reg, player, ds, policy, mem, has_alt_route)
            {
                return act;
            }
        }
    }

    // 6. Navigate toward reachable unvisited dialogue NPCs first (Pacifist always, Hybrid when persuasion >= 35).
    if policy == Policy::Pacifist
        || (policy == Policy::Hybrid && player.persuasion_skill >= 35)
    {
        if let Some((dx, dy)) = find_unvisited_dialogue_npc_step(
            state,
            reg,
            player,
            mem,
            policy == Policy::Pacifist,
            avoid_enemies,
        ) {
            return PlayerAction::Move { dx, dy };
        }
    }

    // 7. Route toward unlocked goal path first (avoids banging head on locked doors when an entry is open).
    if let Some((dx, dy)) = dijkstra_next_step(
        state,
        reg,
        player,
        DoorRouteMode::UnlockedOnly,
        mem,
        avoid_enemies,
        avoid_enemies,
        |fp| fp.edge_distance(goal_pos) <= 1,
    )
    .map(|(d, _)| d)
    {
        return PlayerAction::Move { dx, dy };
    }

    // 8. Route toward reachable quest keys we don't own yet.
    if let Some((dx, dy)) = find_reachable_key_step(
        state,
        reg,
        player,
        mem,
        DoorRouteMode::UnlockedOnly,
        avoid_enemies,
    ) {
        return PlayerAction::Move { dx, dy };
    }

    // 9. Route toward goal allowing viable locked doors (pickable/smashable).
    if let Some((dx, dy)) = dijkstra_next_step(
        state,
        reg,
        player,
        DoorRouteMode::AllowViableLocked,
        mem,
        avoid_enemies,
        avoid_enemies,
        |fp| fp.edge_distance(goal_pos) <= 1,
    )
    .map(|(d, _)| d)
    {
        return PlayerAction::Move { dx, dy };
    }

    // 10. Key detour allowing viable locked doors.
    if let Some((dx, dy)) = find_reachable_key_step(
        state,
        reg,
        player,
        mem,
        DoorRouteMode::AllowViableLocked,
        avoid_enemies,
    ) {
        return PlayerAction::Move { dx, dy };
    }

    // 11. Last-resort: route toward goal allowing any locked door (in case a fallback action works).
    if let Some((dx, dy)) = dijkstra_next_step(
        state,
        reg,
        player,
        DoorRouteMode::AllowAnyLocked,
        mem,
        false,
        false,
        |fp| fp.edge_distance(goal_pos) <= 1,
    )
    .map(|(d, _)| d)
    {
        return PlayerAction::Move { dx, dy };
    }

    // 12. Fallback: pick up any adjacent ground item or wait.
    if let Some(gi) = state.ground_items.iter().find(|g| {
        let gfp = Footprint::new(g.x, g.y, 1, 1);
        pfp.edge_distance(gfp) <= 1
    }) {
        return PlayerAction::PickupItem {
            instance_id: gi.item.instance_id,
        };
    }
    PlayerAction::Wait
}

#[allow(clippy::too_many_arguments)]
fn record_events(
    events: &[GameEvent],
    player_id: u64,
    moves: &mut u32,
    health_lost: &mut i32,
    heals_used: &mut u32,
    times_spotted: &mut u32,
    enemies_killed: &mut u32,
    enemies_pacified: &mut u32,
    damage_dealt: &mut i32,
    damage_taken: &mut i32,
    doors_smashed: &mut u32,
    doors_picked: &mut u32,
    doors_opened: &mut u32,
    dialogue_checks_passed: &mut u32,
    dialogue_checks_failed: &mut u32,
    backstabs: &mut u32,
    interrupts: &mut u32,
    parries: &mut u32,
) {
    for ev in events {
        match ev {
            GameEvent::Moved { actor_id, .. } if *actor_id == player_id => {
                *moves += 1;
            }
            GameEvent::AttackResolved {
                attacker_id,
                defender_id,
                outcome,
                ..
            } => {
                if *attacker_id == player_id {
                    *damage_dealt += outcome.total_damage;
                    if outcome.backstab {
                        *backstabs += 1;
                    }
                    if outcome.interrupted {
                        *interrupts += 1;
                    }
                }
                if *defender_id == player_id {
                    *damage_taken += outcome.total_damage;
                    *health_lost += outcome.total_damage;
                    if outcome.parried {
                        *parries += 1;
                    }
                }
            }
            GameEvent::ActorDied { actor_id, .. } if *actor_id != player_id => {
                *enemies_killed += 1;
            }
            GameEvent::ActorPacified { actor_id, .. } if *actor_id != player_id => {
                *enemies_pacified += 1;
            }
            GameEvent::DoorDamaged { broken: true, .. } => {
                *doors_smashed += 1;
            }
            GameEvent::DoorLockPicked { .. } => {
                *doors_picked += 1;
            }
            GameEvent::DoorToggled { open: true, .. } => {
                *doors_opened += 1;
            }
            GameEvent::PlayerSpotted { .. } => {
                *times_spotted += 1;
            }
            GameEvent::SkillCheckResolved { succeeded, .. } => {
                if *succeeded {
                    *dialogue_checks_passed += 1;
                } else {
                    *dialogue_checks_failed += 1;
                }
            }
            GameEvent::ItemUsed { hp_restored, .. } if *hp_restored > 0 => {
                *heals_used += 1;
            }
            _ => {}
        }
    }
}

fn main() {
    let mut strength: Option<u32> = None;
    let mut charisma: Option<u32> = None;
    let mut stealth: Option<u32> = None;
    let mut policy_arg = "hybrid".to_string();
    let mut seed: u64 = 42;
    let mut max_steps: u32 = 1200;
    let mut data_arg: Option<String> = None;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--strength" => {
                strength = args.get(i + 1).and_then(|v| v.parse().ok());
                i += 1;
            }
            "--charisma" => {
                charisma = args.get(i + 1).and_then(|v| v.parse().ok());
                i += 1;
            }
            "--stealth" => {
                stealth = args.get(i + 1).and_then(|v| v.parse().ok());
                i += 1;
            }
            "--policy" => {
                if let Some(v) = args.get(i + 1) {
                    policy_arg = v.clone();
                }
                i += 1;
            }
            "--seed" => {
                if let Some(v) = args.get(i + 1) {
                    seed = v.parse().unwrap_or_else(|_| {
                        eprintln!("Invalid --seed value: {v}");
                        process::exit(1);
                    });
                }
                i += 1;
            }
            "--max-steps" => {
                if let Some(v) = args.get(i + 1) {
                    max_steps = v.parse().unwrap_or_else(|_| {
                        eprintln!("Invalid --max-steps value: {v}");
                        process::exit(1);
                    });
                }
                i += 1;
            }
            "--data-dir" => {
                data_arg = args.get(i + 1).cloned();
                i += 1;
            }
            other => {
                eprintln!("Unknown argument: {other}");
                eprintln!("Usage: playtest_sim --strength N --charisma N --stealth N --policy <brawler|stealth|pacifist|hybrid> --seed N [--max-steps N] [--data-dir path]");
                process::exit(1);
            }
        }
        i += 1;
    }

    let policy = Policy::parse(&policy_arg).unwrap_or_else(|e| {
        eprintln!("{e}");
        process::exit(1);
    });
    let data_dir = resolve_data_dir(data_arg);
    let reg = ContentRegistry::load_from_dir(&data_dir).unwrap_or_else(|e| {
        eprintln!("Failed to load data from {}: {e}", data_dir.display());
        process::exit(1);
    });
    let cfg = &reg.dungeon.ability_allocation;
    let alloc = AbilityAllocation::new(
        strength.unwrap_or(cfg.default_strength),
        charisma.unwrap_or(cfg.default_charisma),
        stealth.unwrap_or(cfg.default_stealth),
    );
    if let Err(err) = alloc.validate(cfg) {
        eprintln!("{err}");
        process::exit(1);
    }

    let report = run_sim(alloc, policy, seed, max_steps, &reg);
    println!("{}", serde_json::to_string(&report).unwrap());
}
