use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::actor::Disposition;
use crate::fov::{has_line_of_sight, has_strict_line_of_sight};
use crate::game::{can_enemy_see_player_with_props, merchant_catalog_items, GameState};
use crate::grid::{Footprint, TileKind, TileSurface, ZoneId};
use crate::items::{
    compute_buy_price, compute_sell_price, ContentRegistry, ItemKind, SkillKind,
};

/// Seed-independent structural & economic fingerprint of a generated Village layout.
/// Intentionally excludes `state.seed` so diversity measurements capture true variation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct VillageLayoutFingerprint {
    pub gate_pos: (i32, i32),
    pub player_spawn: (i32, i32),
    /// Sorted per-building `(min_x, min_y, max_x, max_y, sorted_door_tiles, facing_tag)`.
    pub buildings: Vec<(i32, i32, i32, i32, Vec<(i32, i32)>, char)>,
    pub watchman_patrol: Vec<(i32, i32)>,
    pub backroom_door_tiles: Vec<(i32, i32)>,
    pub backroom_lock_dc: u32,
    /// Sorted multiset of sellable item definition IDs in the village merchant's catalog.
    pub shop_stock_multiset: Vec<String>,
}

/// Computes a seed-independent layout & stock fingerprint for diversity verification.
pub fn village_layout_fingerprint(state: &GameState) -> VillageLayoutFingerprint {
    let gate_pos = state
        .portals
        .iter()
        .find(|p| p.target_zone == ZoneId::Dungeon)
        .map(|p| (p.x, p.y))
        .unwrap_or((-1, -1));
    let player_spawn = state
        .player()
        .map(|p| (p.footprint.x, p.footprint.y))
        .unwrap_or((-1, -1));

    let mut b_bounds: BTreeMap<u16, (i32, i32, i32, i32)> = BTreeMap::new();
    let mut b_doors: BTreeMap<u16, Vec<(i32, i32)>> = BTreeMap::new();
    for y in 0..state.grid.height as i32 {
        for x in 0..state.grid.width as i32 {
            if let Some(bid) = state.grid.get_building_id(x, y) {
                b_bounds
                    .entry(bid)
                    .and_modify(|(x0, y0, x1, y1)| {
                        *x0 = (*x0).min(x);
                        *y0 = (*y0).min(y);
                        *x1 = (*x1).max(x);
                        *y1 = (*y1).max(y);
                    })
                    .or_insert((x, y, x, y));
                if matches!(state.grid.get(x, y), Some(TileKind::LinkedDoor { .. })) {
                    b_doors.entry(bid).or_default().push((x, y));
                }
            }
        }
    }

    let mut buildings = Vec::new();
    for (bid, (x0, y0, x1, y1)) in b_bounds {
        let mut d_tiles = b_doors.remove(&bid).unwrap_or_default();
        d_tiles.sort();
        // Determine primary unlocked front-door wall orientation ('N', 'S', 'E', 'W')
        let front_tile = d_tiles
            .iter()
            .copied()
            .find(|&(dx, dy)| {
                if let Some(TileKind::LinkedDoor { door_id, .. }) = state.grid.get(dx, dy) {
                    !state.doors.get(&door_id).is_some_and(|d| d.locked)
                } else {
                    false
                }
            })
            .or_else(|| d_tiles.first().copied());
        let facing = match front_tile {
            Some((_, dy)) if dy == y0 => 'N',
            Some((_, dy)) if dy == y1 => 'S',
            Some((dx, _)) if dx == x0 => 'W',
            Some((dx, _)) if dx == x1 => 'E',
            _ => '?',
        };
        buildings.push((x0, y0, x1, y1, d_tiles, facing));
    }
    buildings.sort();

    let watchman_patrol = state
        .actors
        .iter()
        .find(|a| !a.is_player && a.is_alive() && a.role == "npc_watchman")
        .map(|w| w.patrol_waypoints.clone())
        .unwrap_or_default();

    let shop_id = state
        .actors
        .iter()
        .find(|a| !a.is_player && a.is_alive() && a.is_merchant)
        .map(|a| a.id);

    let (backroom_door_tiles, backroom_lock_dc) = shop_id
        .and_then(|sid| {
            state
                .doors
                .values()
                .find(|d| d.locked && d.owner_id == Some(sid))
                .map(|d| {
                    let mut tiles = state.grid.door_tiles(d.door_id);
                    tiles.sort();
                    (tiles, d.lock_dc)
                })
        })
        .unwrap_or_default();

    let mut shop_stock_multiset: Vec<String> = shop_id
        .map(|sid| {
            merchant_catalog_items(state, sid)
                .into_iter()
                .map(|(it, _)| it.def_id().to_string())
                .collect()
        })
        .unwrap_or_default();
    shop_stock_multiset.sort();

    VillageLayoutFingerprint {
        gate_pos,
        player_spawn,
        buildings,
        watchman_patrol,
        backroom_door_tiles,
        backroom_lock_dc,
        shop_stock_multiset,
    }
}

/// Deterministic cardinal 2x2 (or actor-sized) BFS across a zone grid where unlocked
/// `LinkedDoor` tiles and any door IDs listed in `passable_locked_doors` are treated as openable.
pub fn village_bfs_reachable(
    state: &GameState,
    start: Footprint,
    passable_locked_doors: &BTreeSet<u32>,
) -> BTreeSet<(i32, i32)> {
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();

    let can_stand = |fp: Footprint| -> bool {
        fp.tiles().into_iter().all(|(tx, ty)| {
            match state.grid.get(tx, ty) {
                Some(TileKind::LinkedDoor { door_id, .. }) => {
                    !state.doors.get(&door_id).is_some_and(|d| d.locked)
                        || passable_locked_doors.contains(&door_id)
                }
                Some(tile) => tile.is_passable_for(fp.w, fp.h),
                None => false,
            }
        })
    };

    if !can_stand(start) {
        return visited;
    }
    visited.insert((start.x, start.y));
    queue.push_back((start.x, start.y));

    while let Some((cx, cy)) = queue.pop_front() {
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let nx = cx + dx;
            let ny = cy + dy;
            if visited.contains(&(nx, ny)) {
                continue;
            }
            let cand = Footprint::new(nx, ny, start.w, start.h);
            if can_stand(cand) {
                visited.insert((nx, ny));
                queue.push_back((nx, ny));
            }
        }
    }

    visited
}

/// Outdoor-only cardinal multi-tile BFS (never enters buildings or crosses doors).
fn village_bfs_outdoor(state: &GameState, start: Footprint) -> BTreeSet<(i32, i32)> {
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    let can_stand = |fp: Footprint| -> bool {
        state.grid.can_place_footprint(fp)
            && fp
                .tiles()
                .into_iter()
                .all(|(tx, ty)| state.grid.get_building_id(tx, ty).is_none())
    };
    if !can_stand(start) {
        return visited;
    }
    visited.insert((start.x, start.y));
    queue.push_back((start.x, start.y));
    while let Some((cx, cy)) = queue.pop_front() {
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let nx = cx + dx;
            let ny = cy + dy;
            if visited.contains(&(nx, ny)) {
                continue;
            }
            let cand = Footprint::new(nx, ny, start.w, start.h);
            if can_stand(cand) {
                visited.insert((nx, ny));
                queue.push_back((nx, ny));
            }
        }
    }
    visited
}

/// Validates all structural, spawn safety, walkability, unobstructed NPC talk access,
/// patrol clearance & tick-0 stealth-alley LOS, Smithy partition & shadowed heist,
/// single-authority stock, and build-balanced playstyle invariants for any Village zone.
pub fn validate_village_invariants(state: &GameState, reg: &ContentRegistry) -> Result<(), String> {
    if state.zone_id != ZoneId::Village {
        return Err(format!(
            "validate_village_invariants expects ZoneId::Village, got {:?}",
            state.zone_id
        ));
    }
    let cfg = &reg.village_gen;

    let player = state
        .player()
        .ok_or_else(|| "Village state missing player actor".to_string())?;
    if !player.is_alive() {
        return Err("Player must be alive at Village spawn".to_string());
    }
    let p_fp = player.footprint;
    if p_fp.w != 2 || p_fp.h != 2 {
        return Err(format!(
            "Village player must have 2x2 footprint, got {}x{}",
            p_fp.w, p_fp.h
        ));
    }
    if !state.grid.can_place_footprint(p_fp) {
        return Err(format!(
            "Player spawn footprint ({},{},{}x{}) is not walkable",
            p_fp.x, p_fp.y, p_fp.w, p_fp.h
        ));
    }
    if !state.is_footprint_free(p_fp, Some(player.id)) {
        return Err(format!(
            "Player spawn footprint ({},{}) overlaps another living actor",
            p_fp.x, p_fp.y
        ));
    }

    // 1. Required cast presence, valid footprints, pairwise non-overlap
    let find_role = |role: &str| -> Result<&crate::actor::Actor, String> {
        state
            .actors
            .iter()
            .find(|a| !a.is_player && a.is_alive() && a.role == role)
            .ok_or_else(|| format!("Village missing required living actor with role '{role}'"))
    };
    let quest_giver = find_role(&cfg.quest_giver_role)?;
    let shopkeeper = find_role(&cfg.shopkeeper_role)?;
    if !shopkeeper.is_merchant {
        return Err("Village npc_shopkeeper must have is_merchant == true".to_string());
    }
    if !shopkeeper.watches_property {
        return Err("Village npc_shopkeeper must have watches_property == true".to_string());
    }
    let healer = find_role(&cfg.healer_role)?;
    let watchman = find_role(&cfg.watchman_role)?;
    let wp_len = watchman.patrol_waypoints.len();
    if wp_len < cfg.watchman_waypoints_min || wp_len > cfg.watchman_waypoints_max {
        return Err(format!(
            "Village watchman must define {}..={} patrol waypoints, got {}",
            cfg.watchman_waypoints_min, cfg.watchman_waypoints_max, wp_len
        ));
    }
    let cast = [quest_giver, shopkeeper, healer, watchman];
    for (i, actor) in cast.iter().enumerate() {
        if !state.grid.can_place_footprint(actor.footprint) {
            return Err(format!(
                "Village NPC '{}' ({}) at ({},{}) sits on non-walkable tile",
                actor.name, actor.role, actor.footprint.x, actor.footprint.y
            ));
        }
        for other in cast.iter().skip(i + 1) {
            if actor.footprint.overlaps(other.footprint) {
                return Err(format!(
                    "Village NPCs '{}' and '{}' overlap",
                    actor.name, other.name
                ));
            }
        }
    }

    // 2. Every LinkedDoor in tiles has metadata in state.doors (and vice versa) + building roofs
    let mut tile_door_ids: BTreeSet<u32> = BTreeSet::new();
    let mut all_door_tiles: Vec<(u32, i32, i32)> = Vec::new();
    let mut building_ids: BTreeSet<u16> = BTreeSet::new();
    for y in 0..state.grid.height as i32 {
        for x in 0..state.grid.width as i32 {
            if let Some(bid) = state.grid.get_building_id(x, y) {
                building_ids.insert(bid);
            }
            if let Some(TileKind::LinkedDoor { door_id, .. }) = state.grid.get(x, y) {
                tile_door_ids.insert(door_id);
                all_door_tiles.push((door_id, x, y));
            }
        }
    }
    let min_buildings = 3 + cfg.filler_building_min;
    if building_ids.len() < min_buildings {
        return Err(format!(
            "Village must contain at least {min_buildings} distinct buildings (3 core + filler), found {}",
            building_ids.len()
        ));
    }
    for &bid in &building_ids {
        let has_roof = state
            .props
            .iter()
            .any(|p| p.building_id == Some(bid) && p.cutaway_role.as_deref() == Some("roof"));
        if !has_roof {
            return Err(format!(
                "Village building #{bid} is missing a cutaway roof prop"
            ));
        }
    }
    for &did in &tile_door_ids {
        if !state.doors.contains_key(&did) {
            return Err(format!(
                "Village LinkedDoor #{did} present in grid tiles is missing from state.doors"
            ));
        }
    }
    for &did in state.doors.keys() {
        if !tile_door_ids.contains(&did) {
            return Err(format!(
                "Village state.doors entry #{did} has no LinkedDoor tiles in state.grid"
            ));
        }
    }

    // 3. Keep Road Gate portal presence & safe return landing + spawn safety
    let dungeon_portal = state
        .portals
        .iter()
        .find(|p| p.target_zone == ZoneId::Dungeon)
        .ok_or_else(|| "Village missing ZonePortal leading to ZoneId::Dungeon".to_string())?;
    let portal_fp = dungeon_portal.footprint();
    let return_fp = Footprint::new(state.default_spawn.0, state.default_spawn.1, 2, 2);
    if !state.grid.can_place_footprint(return_fp)
        || return_fp.overlaps(portal_fp)
        || !(2..=3).contains(&return_fp.edge_distance(portal_fp))
        || return_fp
            .tiles()
            .into_iter()
            .any(|(tx, ty)| state.grid.get_building_id(tx, ty).is_some())
    {
        return Err(format!(
            "Village return spawn ({},{}) must be a walkable outdoor 2x2 tile cleanly south of Keep Gate portal ({},{})",
            return_fp.x, return_fp.y, portal_fp.x, portal_fp.y
        ));
    }

    // Tick-0 player spawn safety (not on portals, door aprons, indoors, or off-road)
    if state.world_tick == 0 {
        if state.portals.iter().any(|p| p_fp.overlaps(p.footprint())) {
            return Err("Player spawn overlaps a ZonePortal".to_string());
        }
        if p_fp
            .tiles()
            .into_iter()
            .any(|(tx, ty)| state.grid.get_building_id(tx, ty).is_some())
        {
            return Err("Player spawn must be outdoors on the village road/square".to_string());
        }
        for &(did, dx, dy) in &all_door_tiles {
            if p_fp.edge_distance(Footprint::new(dx, dy, 1, 1)) < 2 {
                return Err(format!(
                    "Player spawn ({},{}) sits on door #{did} apron at ({dx},{dy})",
                    p_fp.x, p_fp.y
                ));
            }
        }
        let on_road_surface = p_fp.tiles().into_iter().all(|(tx, ty)| {
            let s = state.grid.get_surface(tx, ty);
            s == TileSurface::Cobble as u8
                || s == TileSurface::Dirt as u8
                || s == TileSurface::KeepStone as u8
        });
        if !on_road_surface {
            return Err(format!(
                "Player spawn ({},{}) must lie on a public road or cobbled square",
                p_fp.x, p_fp.y
            ));
        }
    }

    // 4. 2x2 Walkability BFS from player spawn (unlocked doors openable, locked doors impassable)
    let no_locked = BTreeSet::new();
    let reachable = village_bfs_reachable(state, p_fp, &no_locked);

    let can_overlap = |target: Footprint| -> bool {
        reachable
            .iter()
            .any(|&(rx, ry)| Footprint::new(rx, ry, p_fp.w, p_fp.h).overlaps(target))
    };
    if !can_overlap(portal_fp) {
        return Err("No valid 2x2 path from player spawn to Keep Road Gate portal".to_string());
    }
    if !reachable.contains(&(return_fp.x, return_fp.y)) {
        return Err("No valid 2x2 path from player spawn to Keep Gate return landing".to_string());
    }

    // 4b. Expanded Oakhaven Separation, Village-Perimeter Bounds & 10x10 Sparring Yard Invariants
    let min_perimeter_y = 6 + cfg.approach_road_buffer_min;
    if cfg.approach_road_buffer_min >= 15 {
        // Every building tile must sit past the approach road buffer (>= 15 tiles south of bridgehead)
        let mut min_building_y = i32::MAX;
        for y in 0..state.grid.height as i32 {
            for x in 0..state.grid.width as i32 {
                if state.grid.get_building_id(x, y).is_some() {
                    min_building_y = min_building_y.min(y);
                }
            }
        }
        if min_building_y < min_perimeter_y {
            return Err(format!(
                "Village building tile at y={min_building_y} intrudes into the approach road buffer (must be >= {min_perimeter_y})"
            ));
        }
        if state.world_tick == 0 && p_fp.y < min_perimeter_y {
            return Err(format!(
                "Player spawn ({},{}) must lie inside village perimeter (y >= {min_perimeter_y}), not on bridge approach road",
                p_fp.x, p_fp.y
            ));
        }
        for &(wx, wy) in &watchman.patrol_waypoints {
            if wy < min_perimeter_y {
                return Err(format!(
                    "Watchman patrol waypoint ({wx},{wy}) intrudes onto bridge approach road (must have y >= {min_perimeter_y})"
                ));
            }
        }

        // Verify bridge guards (Toll-Sergeant Dren & Footpad) sit far outside Oakhaven central square
        // and Mayor Aldric's doorstep (outside vision/aggro range and >= 15 tiles from buildings).
        let square_box = state
            .sub_regions
            .iter()
            .find(|sr| sr.name == cfg.region_name);
        for guard in state.actors.iter().filter(|a| {
            !a.is_player
                && a.is_alive()
                && (cfg.bridge_tollkeeper_role.as_deref() == Some(a.role.as_str())
                    || cfg.bridge_guard_role.as_deref() == Some(a.role.as_str()))
        }) {
            let guard_bottom_y = guard.footprint.y + guard.footprint.h as i32 - 1;
            if min_building_y - guard_bottom_y < 15 {
                return Err(format!(
                    "Bridge guard '{}' at y={} is only {} tiles north of village buildings (need >= 15)",
                    guard.name,
                    guard.footprint.y,
                    min_building_y - guard_bottom_y
                ));
            }
            if let Some(sq) = square_box {
                let sq_fp = Footprint::new(sq.x, sq.y, sq.w, sq.h);
                let sq_dist = guard.footprint.edge_distance(sq_fp);
                if sq_dist <= guard.vision_radius.max(14) {
                    return Err(format!(
                        "Bridge guard '{}' is too close to Oakhaven central square (edge_distance={sq_dist}, vision={})",
                        guard.name, guard.vision_radius
                    ));
                }
            }
            let hall_dist = guard.footprint.edge_distance(quest_giver.footprint);
            if hall_dist <= guard.vision_radius.max(14) {
                return Err(format!(
                    "Bridge guard '{}' is too close to {} (edge_distance={hall_dist})",
                    guard.name, quest_giver.name
                ));
            }
        }
    }

    // Militia Sparring Yard: >= 10x10 walkable interior, 2x2 reachable, and > 14 tiles from bridge guards
    let Some((sy_x, sy_y, sy_w, sy_h)) = state.sparring_yard_bounds else {
        return Err("Village missing sparring_yard_bounds for Militia Sparring Yard".to_string());
    };
    if sy_w < cfg.sparring_yard_inner_w || sy_h < cfg.sparring_yard_inner_h {
        return Err(format!(
            "Militia Sparring Yard interior {}x{} smaller than configured {}x{}",
            sy_w, sy_h, cfg.sparring_yard_inner_w, cfg.sparring_yard_inner_h
        ));
    }
    for y in sy_y..(sy_y + sy_h) {
        for x in sy_x..(sy_x + sy_w) {
            if state.grid.get(x, y) != Some(TileKind::Floor)
                || state.grid.get_building_id(x, y).is_some()
            {
                return Err(format!(
                    "Militia Sparring Yard interior tile ({x},{y}) must be open outdoor Floor"
                ));
            }
        }
    }
    let yard_center_fp = Footprint::new(sy_x + sy_w / 2 - 1, sy_y + sy_h / 2 - 1, 2, 2);
    if !reachable.contains(&(yard_center_fp.x, yard_center_fp.y)) {
        return Err("Militia Sparring Yard center is not 2x2 reachable from player spawn".to_string());
    }
    let yard_fp = Footprint::new(sy_x, sy_y, sy_w as u32, sy_h as u32);
    for guard in state.actors.iter().filter(|a| {
        !a.is_player
            && a.is_alive()
            && (cfg.bridge_tollkeeper_role.as_deref() == Some(a.role.as_str())
                || cfg.bridge_guard_role.as_deref() == Some(a.role.as_str()))
    }) {
        let yard_dist = guard.footprint.edge_distance(yard_fp);
        if yard_dist <= 14 {
            return Err(format!(
                "Militia Sparring Yard is only {yard_dist} tiles from bridge guard '{}' (must be > 14 outside vision/noise/alarm radii)",
                guard.name
            ));
        }
    }

    // Unobstructed conversation/trade access with clear LOS inside each core building
    for (label, npc) in [
        ("Quest-Giver", quest_giver),
        ("Shopkeeper", shopkeeper),
        ("Healer", healer),
    ] {
        let npc_bid = state
            .grid
            .get_building_id(npc.footprint.x, npc.footprint.y)
            .ok_or_else(|| {
                format!(
                    "Village {label} '{}' at ({},{}) must stand inside their building",
                    npc.name, npc.footprint.x, npc.footprint.y
                )
            })?;
        let has_talk_spot = reachable.iter().any(|&(rx, ry)| {
            let fp = Footprint::new(rx, ry, p_fp.w, p_fp.h);
            fp.edge_distance(npc.footprint) <= 2
                && !fp.overlaps(npc.footprint)
                && state.is_footprint_free(fp, Some(player.id))
                && fp
                    .tiles()
                    .into_iter()
                    .all(|(tx, ty)| state.grid.get_building_id(tx, ty) == Some(npc_bid))
                && has_line_of_sight(&state.grid, fp, npc.footprint)
        });
        if !has_talk_spot {
            return Err(format!(
                "No reachable unobstructed interior 2x2 conversation spot with LOS for {label} '{}'",
                npc.name
            ));
        }
    }

    // 5. Patrol Doorway Clearance & Mutual Reachability
    for actor in &state.actors {
        if actor.is_player
            || !actor.is_alive()
            || actor.disposition == Disposition::Hostile
            || actor.patrol_waypoints.len() < 2
        {
            continue;
        }
        let first_wp = actor.patrol_waypoints[0];
        let wp0_fp = Footprint::new(first_wp.0, first_wp.1, actor.footprint.w, actor.footprint.h);
        let wp_reach = village_bfs_outdoor(state, wp0_fp);
        for &(wx, wy) in &actor.patrol_waypoints {
            let wp_fp = Footprint::new(wx, wy, actor.footprint.w, actor.footprint.h);
            if !state.grid.can_place_footprint(wp_fp) {
                return Err(format!(
                    "Patrol waypoint ({wx},{wy}) for '{}' is not walkable",
                    actor.name
                ));
            }
            if wp_fp
                .tiles()
                .into_iter()
                .any(|(tx, ty)| state.grid.get_building_id(tx, ty).is_some())
            {
                return Err(format!(
                    "Patrol waypoint ({wx},{wy}) for '{}' lies inside a building",
                    actor.name
                ));
            }
            if state.portals.iter().any(|p| wp_fp.overlaps(p.footprint())) {
                return Err(format!(
                    "Patrol waypoint ({wx},{wy}) for '{}' overlaps a ZonePortal",
                    actor.name
                ));
            }
            if !wp_reach.contains(&(wx, wy)) {
                return Err(format!(
                    "Patrol waypoint ({wx},{wy}) for '{}' is not mutually reachable from start ({},{})",
                    actor.name, first_wp.0, first_wp.1
                ));
            }
            for &(did, dx, dy) in &all_door_tiles {
                let d_fp = Footprint::new(dx, dy, 1, 1);
                let dist = wp_fp.edge_distance(d_fp);
                if dist < 2 {
                    return Err(format!(
                        "Patrol waypoint ({wx},{wy}) for '{}' intrudes on doorway #{did} apron at ({dx},{dy}) (edge_distance={dist} < 2)",
                        actor.name
                    ));
                }
            }
        }
    }

    // 6. Shop / Smithy Stealth Heist, Partition LOS, Lamp Exclusion Buffer & Tick-0 Watchman Clearance
    let shop_id = shopkeeper.id;
    let smithy_bid = state
        .grid
        .get_building_id(shopkeeper.footprint.x, shopkeeper.footprint.y)
        .ok_or_else(|| "Shopkeeper must stand inside a building with building_id".to_string())?;
    let has_smithy_counters = state.props.iter().any(|p| {
        p.building_id == Some(smithy_bid)
            && state.grid.get(p.x, p.y) == Some(TileKind::PropSolid)
    });
    if !has_smithy_counters {
        return Err("Shop / Smithy is missing solid counter/fixture props".to_string());
    }

    let backroom_door = state
        .doors
        .values()
        .find(|d| d.locked && d.owner_id == Some(shop_id) && d.lock_dc > 0)
        .ok_or_else(|| {
            "Village shop missing a locked owned backroom door (locked && owner_id == Some(shop_id) && lock_dc > 0)"
                .to_string()
        })?;
    if backroom_door.lock_dc < cfg.smithy_backroom_lock_dc_min
        || backroom_door.lock_dc > cfg.smithy_backroom_lock_dc_max
    {
        return Err(format!(
            "Shop backroom door lock_dc {} outside configured range {}..={}",
            backroom_door.lock_dc, cfg.smithy_backroom_lock_dc_min, cfg.smithy_backroom_lock_dc_max
        ));
    }
    let backroom_door_id = backroom_door.door_id;
    let backroom_tiles = state.grid.door_tiles(backroom_door_id);
    if backroom_tiles.is_empty() {
        return Err(format!(
            "Locked shop backroom door #{backroom_door_id} has no grid tiles"
        ));
    }

    // Player spawn must not sit in the shop's stealth alley
    if state.world_tick == 0
        && backroom_tiles
            .iter()
            .any(|&(dx, dy)| p_fp.edge_distance(Footprint::new(dx, dy, 1, 1)) <= 2)
    {
        return Err("Player spawn lies inside the shop's stealth back alley".to_string());
    }

    let exterior_approaches: Vec<Footprint> = reachable
        .iter()
        .map(|&(rx, ry)| Footprint::new(rx, ry, p_fp.w, p_fp.h))
        .filter(|fp| {
            fp.tiles()
                .into_iter()
                .all(|(tx, ty)| state.grid.get_building_id(tx, ty).is_none())
                && backroom_tiles
                    .iter()
                    .any(|&(dx, dy)| fp.edge_distance(Footprint::new(dx, dy, 1, 1)) == 1)
        })
        .collect();
    if exterior_approaches.is_empty() {
        return Err(format!(
            "No valid 2x2 exterior path from player spawn to locked shop backroom door #{backroom_door_id}"
        ));
    }

    // Verify street-lamp exclusion buffer: at least one exterior approach is in shadow AND
    // strictly outside every light-emitting prop's light pool (and unseen at tick 0 by Watchman & Shopkeeper)
    let is_outside_all_lamp_pools = |fp: Footprint| -> bool {
        fp.tiles().into_iter().all(|(tx, ty)| {
            state.props.iter().all(|prop| {
                let eff_r = prop.effective_light_radius();
                if eff_r <= 0.0 {
                    return true;
                }
                let dx = (tx - prop.x) as f32;
                let dy = (ty - prop.y) as f32;
                if dx * dx + dy * dy > eff_r * eff_r {
                    return true;
                }
                // Outdoor street lamps must never cover the approach even by raw radius;
                // indoor lamps must be blocked by solid walls (no LOS).
                prop.building_id.is_some()
                    && !has_line_of_sight(
                        &state.grid,
                        Footprint::new(prop.x, prop.y, 1, 1),
                        Footprint::new(tx, ty, 1, 1),
                    )
            })
        })
    };

    let shadowed_approaches: Vec<Footprint> = exterior_approaches
        .iter()
        .copied()
        .filter(|&fp| state.is_footprint_in_shadow(fp) && is_outside_all_lamp_pools(fp))
        .collect();
    if shadowed_approaches.is_empty() {
        return Err(format!(
            "Locked shop backroom door #{backroom_door_id} has no shadowed 2x2 exterior approach outside street-lamp light pools"
        ));
    }

    if state.world_tick == 0 {
        let watchman_sees_door = backroom_tiles
            .iter()
            .any(|&(dx, dy)| has_line_of_sight(&state.grid, watchman.footprint, Footprint::new(dx, dy, 1, 1)));
        if watchman_sees_door {
            return Err(format!(
                "Watchman at ({},{}) has tick-0 line of sight onto locked shop backroom door #{backroom_door_id}",
                watchman.footprint.x, watchman.footprint.y
            ));
        }
        let has_unseen_shadow_approach = shadowed_approaches.iter().any(|&fp| {
            !has_line_of_sight(&state.grid, watchman.footprint, fp)
                && !has_line_of_sight(&state.grid, shopkeeper.footprint, fp)
        });
        if !has_unseen_shadow_approach {
            return Err(format!(
                "No shadowed exterior approach to locked backroom door #{backroom_door_id} is free of tick-0 Watchman/Shopkeeper LOS"
            ));
        }
    }

    let mut with_backroom_unlocked = BTreeSet::new();
    with_backroom_unlocked.insert(backroom_door_id);
    let reachable_with_backroom = village_bfs_reachable(state, p_fp, &with_backroom_unlocked);

    // Unbroken Smithy front-room / backroom LOS partition check
    let mut smithy_front_tiles: BTreeSet<(i32, i32)> = BTreeSet::new();
    for &(rx, ry) in &reachable {
        let fp = Footprint::new(rx, ry, p_fp.w, p_fp.h);
        for (tx, ty) in fp.tiles() {
            if state.grid.get_building_id(tx, ty) == Some(smithy_bid)
                && matches!(state.grid.get(tx, ty), Some(TileKind::Floor))
            {
                smithy_front_tiles.insert((tx, ty));
            }
        }
    }
    let mut smithy_back_tiles: BTreeSet<(i32, i32)> = BTreeSet::new();
    for &(rx, ry) in &reachable_with_backroom {
        if reachable.contains(&(rx, ry)) {
            continue;
        }
        let fp = Footprint::new(rx, ry, p_fp.w, p_fp.h);
        for (tx, ty) in fp.tiles() {
            if state.grid.get_building_id(tx, ty) == Some(smithy_bid)
                && matches!(state.grid.get(tx, ty), Some(TileKind::Floor))
                && !smithy_front_tiles.contains(&(tx, ty))
            {
                smithy_back_tiles.insert((tx, ty));
            }
        }
    }
    if smithy_front_tiles.is_empty() || smithy_back_tiles.is_empty() {
        return Err(format!(
            "Smithy must have non-empty walkable front room ({}) and locked backroom ({})",
            smithy_front_tiles.len(),
            smithy_back_tiles.len()
        ));
    }
    for &(bx, by) in &smithy_back_tiles {
        let b_fp = Footprint::new(bx, by, 1, 1);
        if has_line_of_sight(&state.grid, shopkeeper.footprint, b_fp) {
            return Err(format!(
                "Smithy partition broken: Shopkeeper has LOS to backroom tile ({bx},{by})"
            ));
        }
        for &(fx, fy) in &smithy_front_tiles {
            if has_line_of_sight(&state.grid, Footprint::new(fx, fy, 1, 1), b_fp) {
                return Err(format!(
                    "Smithy partition broken: front tile ({fx},{fy}) has LOS to backroom tile ({bx},{by})"
                ));
            }
        }
    }

    let catalog = merchant_catalog_items(state, shop_id);
    let catalog_phys_ids: BTreeSet<u64> = catalog
        .iter()
        .filter(|(_, is_phys)| *is_phys)
        .map(|(it, _)| it.instance_id)
        .collect();

    // At least one owned physical front display item visible to Shopkeeper (preserving witnessed theft)
    let mut witness_probe_player = player.clone();
    witness_probe_player.stealth_active = false;
    let has_witnessed_front_display = state.ground_items.iter().any(|g| {
        if g.item.owner_id != Some(shop_id) {
            return false;
        }
        let g_fp = Footprint::new(g.x, g.y, 1, 1);
        reachable.iter().any(|&(rx, ry)| {
            let fp = Footprint::new(rx, ry, p_fp.w, p_fp.h);
            if fp.edge_distance(g_fp) > 1
                || fp.overlaps(shopkeeper.footprint)
                || !state.grid.can_place_footprint(fp)
            {
                return false;
            }
            witness_probe_player.footprint = fp;
            has_strict_line_of_sight(&state.grid, shopkeeper.footprint, fp)
                && can_enemy_see_player_with_props(
                    &state.grid,
                    &state.props,
                    shopkeeper,
                    &witness_probe_player,
                    reg,
                )
        })
    });
    if !has_witnessed_front_display {
        return Err(
            "Shop front sales room has no owned physical display item visible to the Shopkeeper"
                .to_string(),
        );
    }

    // 1-2 high-value owned physical items sealed behind the locked backroom door
    let backroom_owned_items: Vec<u64> = state
        .ground_items
        .iter()
        .filter(|g| g.item.owner_id == Some(shop_id))
        .filter(|g| {
            let g_fp = Footprint::new(g.x, g.y, 1, 1);
            let reachable_before = reachable
                .iter()
                .any(|&(rx, ry)| Footprint::new(rx, ry, p_fp.w, p_fp.h).edge_distance(g_fp) <= 1);
            let reachable_after = reachable_with_backroom
                .iter()
                .any(|&(rx, ry)| Footprint::new(rx, ry, p_fp.w, p_fp.h).edge_distance(g_fp) <= 1);
            !reachable_before && reachable_after
        })
        .map(|g| g.item.instance_id)
        .collect();

    if backroom_owned_items.len() < cfg.smithy_backroom_loot_min
        || backroom_owned_items.len() > cfg.smithy_backroom_loot_max
    {
        return Err(format!(
            "Locked shop backroom door #{backroom_door_id} must seal {}..={} physical owned items, found {}",
            cfg.smithy_backroom_loot_min,
            cfg.smithy_backroom_loot_max,
            backroom_owned_items.len()
        ));
    }
    if !backroom_owned_items
        .iter()
        .all(|id| catalog_phys_ids.contains(id))
    {
        return Err(format!(
            "Physical owned backroom items behind door #{backroom_door_id} do not all appear in merchant_catalog_items"
        ));
    }

    // 7. Single-Authority Stock, Global Item Uniqueness, CHA Pricing Parity & Build-Balanced Coverage
    let mut seen_ids: BTreeSet<u64> = BTreeSet::new();
    let mut record_id = |id: u64, where_found: &str| -> Result<(), String> {
        if !seen_ids.insert(id) {
            return Err(format!(
                "Duplicate ItemInstance ID {id} found in {where_found}"
            ));
        }
        Ok(())
    };
    for a in &state.actors {
        for it in a.inventory.iter_items() {
            record_id(it.instance_id, &format!("actor '{}' inventory", a.name))?;
        }
        for it in a.equipment.all_items() {
            record_id(it.instance_id, &format!("actor '{}' equipment", a.name))?;
        }
        for it in &a.shop_stock {
            record_id(it.instance_id, &format!("actor '{}' shop_stock", a.name))?;
        }
    }
    for g in &state.ground_items {
        record_id(
            g.item.instance_id,
            &format!("ground_items at ({},{})", g.x, g.y),
        )?;
    }

    let persuasion = player.skill_value(SkillKind::Persuasion, reg);
    for merchant in state.actors.iter().filter(|a| a.is_alive() && a.is_merchant) {
        let phys_ids: BTreeSet<u64> = state
            .ground_items
            .iter()
            .filter(|g| g.item.owner_id == Some(merchant.id))
            .map(|g| g.item.instance_id)
            .collect();
        let stock_ids: BTreeSet<u64> = merchant.shop_stock.iter().map(|i| i.instance_id).collect();
        let cat = merchant_catalog_items(state, merchant.id);

        let mut cat_counts: BTreeMap<u64, (usize, bool)> = BTreeMap::new();
        for (it, is_phys) in &cat {
            let entry = cat_counts.entry(it.instance_id).or_insert((0, *is_phys));
            entry.0 += 1;
            let base = it.base_value(reg);
            if base > 0 {
                let buy = compute_buy_price(base, persuasion);
                let sell = compute_sell_price(base, persuasion);
                if buy == 0 || sell == 0 {
                    return Err(format!(
                        "Merchant '{}' item {} (base={base}) computed zero CHA price (buy={buy}, sell={sell})",
                        merchant.name, it.instance_id
                    ));
                }
            }
        }
        for &pid in &phys_ids {
            match cat_counts.get(&pid) {
                Some(&(1, true)) => {}
                other => {
                    return Err(format!(
                        "Owned physical item {pid} must appear exactly once in merchant '{}' catalog as physical; got {other:?}",
                        merchant.name
                    ));
                }
            }
        }
        for &sid in &stock_ids {
            match cat_counts.get(&sid) {
                Some(&(1, false)) => {}
                other => {
                    return Err(format!(
                        "Back-stock item {sid} must appear exactly once in merchant '{}' catalog as non-physical; got {other:?}",
                        merchant.name
                    ));
                }
            }
        }
        if cat.len() != phys_ids.len() + stock_ids.len() {
            return Err(format!(
                "Merchant '{}' catalog length {} != physical {} + back-stock {}",
                merchant.name,
                cat.len(),
                phys_ids.len(),
                stock_ids.len()
            ));
        }
    }

    // Build-balanced stock guarantees on the Shopkeeper's catalog (checked at tick 0 before player purchases)
    if state.world_tick == 0 {
        let mut has_heavy_weapon = false;
        let mut has_heavy_armour = false;
        let mut has_stealth_tool = false;
        let mut has_ammo = false;
        let mut has_low_noise_armour = false;
        let mut has_social_acc = false;
        let mut has_healing = false;
        for (it, _) in &catalog {
            match &it.kind {
                ItemKind::Weapon(def_id) => {
                    if reg
                        .weapons
                        .get(def_id)
                        .is_some_and(|w| w.min_strength >= cfg.heavy_strength_min)
                    {
                        has_heavy_weapon = true;
                    }
                }
                ItemKind::Armour(def_id) => {
                    if let Some(a) = reg.armour.get(def_id) {
                        if a.min_strength >= cfg.heavy_strength_min {
                            has_heavy_armour = true;
                        }
                        if a.min_strength == 0 && a.base_noise <= cfg.low_noise_armour_max {
                            has_low_noise_armour = true;
                        }
                    }
                }
                ItemKind::Accessory(def_id) => {
                    if let Some(a) = reg.accessories.get(def_id) {
                        if a.stealth_bonus > 0 {
                            has_stealth_tool = true;
                        }
                        if a.persuasion_bonus > 0 {
                            has_social_acc = true;
                        }
                    }
                }
                ItemKind::Ammo(_) => {
                    has_ammo = true;
                }
                ItemKind::Consumable(def_id) => {
                    if reg.consumables.get(def_id).is_some_and(|c| c.heal_hp > 0) {
                        has_healing = true;
                    }
                }
                ItemKind::Key(_) => {}
            }
        }
        for (ok, desc) in [
            (has_heavy_weapon, "heavy Strength weapon (min_strength >= 6)"),
            (has_heavy_armour, "heavy Strength armour (min_strength >= 6)"),
            (has_stealth_tool, "stealth/lockpicking tool accessory"),
            (has_ammo, "ammo bundle"),
            (has_low_noise_armour, "low-noise cloth/stealth armour"),
            (has_social_acc, "persuasion/social accessory"),
            (has_healing, "healing consumable"),
        ] {
            if !ok {
                return Err(format!(
                    "Shopkeeper stock missing required playstyle category: {desc}"
                ));
            }
        }
    }

    Ok(())
}

/// Panics with a diagnostic message if any Village invariant fails.
pub fn assert_village_invariants(state: &GameState, reg: &ContentRegistry) {
    if let Err(err) = validate_village_invariants(state, reg) {
        panic!("Village invariant failure (seed={}): {err}", state.seed);
    }
}
