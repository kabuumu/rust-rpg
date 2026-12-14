use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use crate::actor::Actor;
use crate::grid::{Footprint, TileGrid};

/// Deterministic footprint-aware A* next step from `mover_fp` toward `goal_fp`.
/// Uses `BTreeMap` and lexicographic `(f_score, g_score, y, x)` tie-breaking.
pub fn next_footprint_step(
    grid: &TileGrid,
    mover_id: u64,
    mover_fp: Footprint,
    goal_fp: Footprint,
    actors: &[Actor],
) -> Option<(i32, i32)> {
    if mover_fp.edge_distance(goal_fp) <= 1 {
        return None;
    }

    let is_occupied = |fp: Footprint| -> bool {
        actors
            .iter()
            .any(|a| a.is_alive() && a.id != mover_id && a.footprint.overlaps(fp))
    };

    let start = (mover_fp.x, mover_fp.y);
    let mut g_score: BTreeMap<(i32, i32), i32> = BTreeMap::new();
    let mut came_from: BTreeMap<(i32, i32), (i32, i32)> = BTreeMap::new();
    let mut open: BinaryHeap<Reverse<(i32, i32, i32, i32)>> = BinaryHeap::new();

    g_score.insert(start, 0);
    let h0 = mover_fp.edge_distance(goal_fp) as i32;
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
        if expansions > 850 {
            break;
        }
        let cur = (cx, cy);
        if g > *g_score.get(&cur).unwrap_or(&i32::MAX) {
            continue;
        }
        let cur_fp = Footprint::new(cx, cy, mover_fp.w, mover_fp.h);
        if cur_fp.edge_distance(goal_fp) <= 1 {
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
                let h = nfp.edge_distance(goal_fp) as i32 * 10;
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
