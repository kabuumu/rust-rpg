use crate::grid::{Footprint, TileGrid};

const OCTANTS: [(i32, i32, i32, i32); 8] = [
    (1, 0, 0, 1),
    (0, 1, 1, 0),
    (0, -1, 1, 0),
    (-1, 0, 0, 1),
    (-1, 0, 0, -1),
    (0, -1, -1, 0),
    (0, 1, -1, 0),
    (1, 0, 0, -1),
];

/// Computes deterministic footprint-union shadowcasting FOV across all tiles in `fp`.
pub fn compute_footprint_fov(grid: &TileGrid, fp: Footprint, radius: u32) -> Vec<bool> {
    let mut visible = vec![false; (grid.width * grid.height) as usize];
    for (ox, oy) in fp.tiles() {
        if let Some(idx) = grid.idx(ox, oy) {
            visible[idx] = true;
        }
        for &(xx, xy, yx, yy) in &OCTANTS {
            cast_light(
                grid,
                &mut visible,
                ox,
                oy,
                radius as i32,
                1,
                1.0,
                0.0,
                xx,
                xy,
                yx,
                yy,
            );
        }
    }
    visible
}

#[allow(clippy::too_many_arguments)]
fn cast_light(
    grid: &TileGrid,
    visible: &mut [bool],
    cx: i32,
    cy: i32,
    radius: i32,
    row: i32,
    mut start: f32,
    end: f32,
    xx: i32,
    xy: i32,
    yx: i32,
    yy: i32,
) {
    if start < end {
        return;
    }
    let radius_sq = radius * radius;
    let mut new_start = 0.0f32;

    for j in row..=radius {
        let mut dx = -j - 1;
        let dy = -j;
        let mut blocked = false;

        while dx <= 0 {
            dx += 1;
            let x = cx + dx * xx + dy * xy;
            let y = cy + dx * yx + dy * yy;
            let l_slope = (dx as f32 - 0.5) / (dy as f32 + 0.5);
            let r_slope = (dx as f32 + 0.5) / (dy as f32 - 0.5);

            if start < r_slope {
                continue;
            }
            if end > l_slope {
                break;
            }

            if dx * dx + dy * dy <= radius_sq {
                if let Some(idx) = grid.idx(x, y) {
                    visible[idx] = true;
                }
            }

            let is_opaque = grid.get(x, y).map(|t| t.blocks_sight()).unwrap_or(true);
            if blocked {
                if is_opaque {
                    new_start = r_slope;
                    continue;
                } else {
                    blocked = false;
                    start = new_start;
                }
            } else if is_opaque && j < radius {
                blocked = true;
                cast_light(
                    grid,
                    visible,
                    cx,
                    cy,
                    radius,
                    j + 1,
                    start,
                    l_slope,
                    xx,
                    xy,
                    yx,
                    yy,
                );
                new_start = r_slope;
            }
        }
        if blocked {
            break;
        }
    }
}

/// Checks if any tile in `from` has unobstructed line of sight to any tile in `to`.
pub fn has_line_of_sight(grid: &TileGrid, from: Footprint, to: Footprint) -> bool {
    for (fx, fy) in from.tiles() {
        for (tx, ty) in to.tiles() {
            if bresenham_clear(grid, fx, fy, tx, ty, false) {
                return true;
            }
        }
    }
    false
}

/// Strict line of sight that forbids diagonal peeking around ANY solid wall/pillar/closed-door corner.
pub fn has_strict_line_of_sight(grid: &TileGrid, from: Footprint, to: Footprint) -> bool {
    for (fx, fy) in from.tiles() {
        for (tx, ty) in to.tiles() {
            if bresenham_clear(grid, fx, fy, tx, ty, true) {
                return true;
            }
        }
    }
    false
}

/// Stricter melee cleave path check: checks only the closest-reach tile pairs between `from` and `to`
/// and forbids swinging diagonally around ANY solid wall/pillar/closed-door corner.
pub fn has_melee_cleave_path(grid: &TileGrid, from: Footprint, to: Footprint) -> bool {
    let min_dist = from.edge_distance(to);
    for (fx, fy) in from.tiles() {
        for (tx, ty) in to.tiles() {
            let d = (fx - tx).unsigned_abs().max((fy - ty).unsigned_abs());
            if d == min_dist && bresenham_clear(grid, fx, fy, tx, ty, true) {
                return true;
            }
        }
    }
    false
}

fn bresenham_clear(
    grid: &TileGrid,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    strict_corners: bool,
) -> bool {
    let mut x = x0;
    let mut y = y0;
    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;

    loop {
        if x == x1 && y == y1 {
            return true;
        }
        if !(x == x0 && y == y0) {
            if grid.get(x, y).map(|t| t.blocks_sight()).unwrap_or(true) {
                return false;
            }
        }
        let prev_x = x;
        let prev_y = y;
        let e2 = 2 * err;
        let step_x = e2 >= dy;
        let step_y = e2 <= dx;
        if step_x {
            err += dy;
            x += sx;
        }
        if step_y {
            err += dx;
            y += sy;
        }
        // Prevent diagonal steps from cutting through solid wall corners
        if step_x && step_y {
            let side_x_blocked = grid
                .get(prev_x + sx, prev_y)
                .map(|t| t.blocks_sight())
                .unwrap_or(true);
            let side_y_blocked = grid
                .get(prev_x, prev_y + sy)
                .map(|t| t.blocks_sight())
                .unwrap_or(true);
            if strict_corners {
                if side_x_blocked || side_y_blocked {
                    return false;
                }
            } else if side_x_blocked && side_y_blocked {
                return false;
            }
        }
    }
}
