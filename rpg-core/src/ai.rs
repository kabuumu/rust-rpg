use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use crate::actor::Actor;
use crate::grid::{Footprint, TileGrid};

/// Deterministic footprint-aware A* next step from `mover_fp` toward `goal_fp`.
/// Stops when `edge_distance(goal_fp) <= 1`.
/// Uses `BTreeMap` and lexicographic `(f_score, g_score, y, x)` tie-breaking.
pub fn next_footprint_step(
    grid: &TileGrid,
    mover_id: u64,
    mover_fp: Footprint,
    goal_fp: Footprint,
    actors: &[Actor],
) -> Option<(i32, i32)> {
    next_footprint_step_with_dist(grid, mover_id, mover_fp, goal_fp, actors, 1)
}

/// Deterministic footprint-aware A* next step that reaches exact origin `(goal_fp.x, goal_fp.y)`.
pub fn next_footprint_step_exact(
    grid: &TileGrid,
    mover_id: u64,
    mover_fp: Footprint,
    goal_fp: Footprint,
    actors: &[Actor],
) -> Option<(i32, i32)> {
    next_footprint_step_inner(grid, mover_id, mover_fp, goal_fp, actors, 0, true, None)
}

/// Deterministic footprint-aware A* next step stopping within `stop_dist` edge distance of `goal_fp`.
/// Uses `BTreeMap` and lexicographic `(f_score, g_score, y, x)` tie-breaking.
pub fn next_footprint_step_with_dist(
    grid: &TileGrid,
    mover_id: u64,
    mover_fp: Footprint,
    goal_fp: Footprint,
    actors: &[Actor],
    stop_dist: u32,
) -> Option<(i32, i32)> {
    next_footprint_step_inner(grid, mover_id, mover_fp, goal_fp, actors, stop_dist, false, None)
}

/// Same as `next_footprint_step` but ignores living actors in `ignored_faction` so AI can detect
/// when a teammate is temporarily holding a narrow choke point ahead of them.
pub fn next_footprint_step_ignoring_faction(
    grid: &TileGrid,
    mover_id: u64,
    mover_fp: Footprint,
    goal_fp: Footprint,
    actors: &[Actor],
    ignored_faction: &str,
) -> Option<(i32, i32)> {
    next_footprint_step_inner(
        grid,
        mover_id,
        mover_fp,
        goal_fp,
        actors,
        1,
        false,
        Some(ignored_faction),
    )
}

fn next_footprint_step_inner(
    grid: &TileGrid,
    mover_id: u64,
    mover_fp: Footprint,
    goal_fp: Footprint,
    actors: &[Actor],
    stop_dist: u32,
    exact: bool,
    ignored_faction: Option<&str>,
) -> Option<(i32, i32)> {
    let at_goal = |fp: Footprint| -> bool {
        if exact {
            fp.x == goal_fp.x && fp.y == goal_fp.y
        } else {
            fp.edge_distance(goal_fp) <= stop_dist
        }
    };
    let dist_h = |fp: Footprint| -> i32 {
        if exact {
            (fp.x - goal_fp.x).abs().max((fp.y - goal_fp.y).abs())
        } else {
            fp.edge_distance(goal_fp) as i32
        }
    };

    if at_goal(mover_fp) {
        return None;
    }

    let is_occupied = |fp: Footprint| -> bool {
        actors.iter().any(|a| {
            a.is_alive()
                && a.id != mover_id
                && !ignored_faction.is_some_and(|fac| !fac.is_empty() && a.faction == fac)
                && a.footprint.overlaps(fp)
        })
    };

    let start = (mover_fp.x, mover_fp.y);
    let mut g_score: BTreeMap<(i32, i32), i32> = BTreeMap::new();
    let mut came_from: BTreeMap<(i32, i32), (i32, i32)> = BTreeMap::new();
    let mut open: BinaryHeap<Reverse<(i32, i32, i32, i32)>> = BinaryHeap::new();

    g_score.insert(start, 0);
    let h0 = dist_h(mover_fp) * 10;
    open.push(Reverse((h0, 0, start.1, start.0)));

    let dirs: [(i32, i32); 8] = [
        (1, 0),
        (-1, 0),
        (0, 1),
        (0, -1),
        (1, 1),
        (1, -1),
        (-1, 1),
        (-1, -1),
    ];

    let mut best_goal_node: Option<(i32, i32)> = None;
    let mut expansions = 0usize;

    while let Some(Reverse((_, g, cy, cx))) = open.pop() {
        expansions += 1;
        if expansions > 2400 {
            break;
        }
        let cur = (cx, cy);
        if g > *g_score.get(&cur).unwrap_or(&i32::MAX) {
            continue;
        }
        let cur_fp = Footprint::new(cx, cy, mover_fp.w, mover_fp.h);
        if at_goal(cur_fp) {
            best_goal_node = Some(cur);
            break;
        }

        for &(dx, dy) in &dirs {
            let nx = cx + dx;
            let ny = cy + dy;
            let nfp = Footprint::new(nx, ny, mover_fp.w, mover_fp.h);
            if !grid.can_place_footprint(nfp) {
                continue;
            }
            if is_occupied(nfp) {
                continue;
            }
            // Prevent diagonal corner-cutting through solid walls
            if dx != 0 && dy != 0 {
                let s1 = Footprint::new(cx + dx, cy, mover_fp.w, mover_fp.h);
                let s2 = Footprint::new(cx, cy + dy, mover_fp.w, mover_fp.h);
                if !grid.can_place_footprint(s1) || !grid.can_place_footprint(s2) {
                    continue;
                }
            }
            let next_g = g + if dx != 0 && dy != 0 { 14 } else { 10 };
            if next_g < *g_score.get(&(nx, ny)).unwrap_or(&i32::MAX) {
                g_score.insert((nx, ny), next_g);
                came_from.insert((nx, ny), cur);
                let h = dist_h(nfp) * 10;
                open.push(Reverse((next_g + h, next_g, ny, nx)));
            }
        }
    }

    let mut step_node = best_goal_node?;
    while let Some(&prev) = came_from.get(&step_node) {
        if prev == start {
            return Some((step_node.0 - start.0, step_node.1 - start.1));
        }
        step_node = prev;
    }
    None
}
