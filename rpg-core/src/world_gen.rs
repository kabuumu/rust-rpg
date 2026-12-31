use std::collections::BTreeMap;

use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;

use crate::actor::Actor;
use crate::dungeon::{GeneratedSlice, GroundItem};
use crate::grid::{Footprint, TileGrid, TileKind, TileSurface, ZoneId, ZonePortal};
use crate::items::{AccessoryKind, ContentRegistry, HandSlot};
use crate::model_schema::DungeonPropPlacement;
use crate::world::{
    CardinalDir, MacroCell, MacroCoord, MacroTerrain, SiteKind, SubRegionBox, WorldMap, WorldSite,
    ROAD_ANCHOR_MAX, ROAD_ANCHOR_MIN,
};

pub struct GeneratedMacroChunk {
    pub slice: GeneratedSlice,
    pub portals: Vec<ZonePortal>,
    pub sub_regions: Vec<SubRegionBox>,
    pub default_spawn: (i32, i32),
    pub is_outdoor: bool,
}

fn make_prop(
    x: i32,
    y: i32,
    tile_model_id: &str,
    yaw_deg: f32,
    building_id: Option<u16>,
    cutaway_role: Option<&str>,
) -> DungeonPropPlacement {
    DungeonPropPlacement {
        id: 0,
        x,
        y,
        tile_model_id: tile_model_id.to_string(),
        yaw_deg,
        palette_overrides: BTreeMap::new(),
        building_id,
        cutaway_role: cutaway_role.map(str::to_string),
        light_radius: 0.0,
        distractible: false,
        distraction_noise_radius: 0,
        distraction_volume: 0,
        distraction_label: None,
        extinguishable: false,
        extinguished: false,
        hit_count: 0,
        dialogue_id: None,
        interact_label: None,
        cursed_light_radius: None,
    }
}

pub fn find_nearest_free_2x2(grid: &TileGrid, actors: &[Actor], desired: (i32, i32)) -> (i32, i32) {
    let fits = |x: i32, y: i32| -> bool {
        let fp = Footprint::new(x, y, 2, 2);
        if !grid.can_place_footprint(fp) {
            return false;
        }
        !actors.iter().any(|a| a.is_alive() && a.footprint.overlaps(fp))
    };
    if fits(desired.0, desired.1) {
        return desired;
    }
    for radius in 1..14i32 {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx.abs() != radius && dy.abs() != radius {
                    continue;
                }
                let cx = desired.0 + dx;
                let cy = desired.1 + dy;
                if fits(cx, cy) {
                    return (cx, cy);
                }
            }
        }
    }
    desired
}

fn portal_rect_for_dir(dir: CardinalDir, size: i32) -> (i32, i32, u32, u32) {
    match dir {
        CardinalDir::North => (ROAD_ANCHOR_MIN, 0, 4, 2),
        CardinalDir::South => (ROAD_ANCHOR_MIN, size - 2, 4, 2),
        CardinalDir::West => (0, ROAD_ANCHOR_MIN, 2, 4),
        CardinalDir::East => (size - 2, ROAD_ANCHOR_MIN, 2, 4),
    }
}

fn portal_label_for_neighbor(world: &WorldMap, from: MacroCoord, dir: CardinalDir) -> String {
    let next = from.step(dir);
    let prefix = dir.label();
    if let Some(site) = world.site_at(next) {
        format!("{prefix}: {}", site.name)
    } else if let Some(nc) = world.cell(next) {
        format!("{prefix}: {} Road", nc.terrain.label())
    } else {
        format!("{prefix}: Road")
    }
}

fn build_road_portals(world: &WorldMap, cell: &MacroCell, size: i32) -> Vec<ZonePortal> {
    let mut portals = Vec::new();
    for dir in CardinalDir::ALL {
        if !cell.has_road(dir) {
            continue;
        }
        let next = cell.coord.step(dir);
        if !world.in_bounds(next) {
            continue;
        }
        let (x, y, w, h) = portal_rect_for_dir(dir, size);
        let spawn = WorldMap::portal_spawn_for_entry(dir.opposite());
        portals.push(ZonePortal {
            x,
            y,
            w,
            h,
            target_zone: ZoneId::World,
            target_spawn: spawn,
            target_macro: Some((next.x, next.y)),
            opens_overworld: false,
            label: portal_label_for_neighbor(world, cell.coord, dir),
        });
    }
    portals
}

pub fn generate_macro_chunk(
    world: &WorldMap,
    coord: MacroCoord,
    reg: &ContentRegistry,
    next_actor_id: &mut u64,
    next_item_id: &mut u64,
) -> Result<GeneratedMacroChunk, String> {
    let cell = world
        .cell(coord)
        .ok_or_else(|| format!("MacroCoord {:?} out of world bounds", coord))?;
    if let Some(sid) = cell.site_id {
        let site = world
            .site(sid)
            .ok_or_else(|| format!("WorldSite {sid} missing"))?;
        match site.kind {
            SiteKind::Village => {
                generate_procedural_village(world, cell, site, reg, next_actor_id, next_item_id)
            }
            SiteKind::Dungeon => {
                generate_procedural_dungeon(world, cell, site, reg, next_actor_id, next_item_id)
            }
        }
    } else {
        generate_procedural_wilderness(world, cell, reg, next_actor_id, next_item_id)
    }
}

pub fn generate_procedural_village(
    world: &WorldMap,
    cell: &MacroCell,
    site: &WorldSite,
    reg: &ContentRegistry,
    next_actor_id: &mut u64,
    next_item_id: &mut u64,
) -> Result<GeneratedMacroChunk, String> {
    let size = world.chunk_size;
    let s = size as i32;
    let mut rng = ChaCha8Rng::seed_from_u64(cell.cell_seed);
    let mut grid = TileGrid::new(size, size, TileKind::Floor);
    let mut props: Vec<DungeonPropPlacement> = Vec::new();
    let mut sub_regions: Vec<SubRegionBox> = Vec::new();

    let style = reg
        .worldgen
        .village_styles
        .iter()
        .find(|st| st.id == site.style_id)
        .unwrap_or(&reg.worldgen.village_styles[0]);

    // Outdoor ground surface based on macro terrain
    let base_surf = match cell.terrain {
        MacroTerrain::Hills => TileSurface::Dirt,
        _ => TileSurface::Grass,
    };
    for y in 0..s {
        for x in 0..s {
            grid.set_surface(x, y, base_surf);
        }
    }

    // Outer perimeter border (keep road openings open!)
    for i in 0..s {
        let in_road = (ROAD_ANCHOR_MIN..=ROAD_ANCHOR_MAX).contains(&i);
        if !(in_road && cell.has_road(CardinalDir::North)) {
            grid.set(i, 0, TileKind::PropSolid);
        }
        if !(in_road && cell.has_road(CardinalDir::South)) {
            grid.set(i, s - 1, TileKind::PropSolid);
        }
        if !(in_road && cell.has_road(CardinalDir::West)) {
            grid.set(0, i, TileKind::PropSolid);
        }
        if !(in_road && cell.has_road(CardinalDir::East)) {
            grid.set(s - 1, i, TileKind::PropSolid);
        }
    }

    // Central cobbled village square
    let sq_r = style.square_radius.clamp(5, 7);
    let mid = s / 2; // 24
    let sq_x0 = mid - sq_r;
    let sq_x1 = mid + sq_r - 1;
    let sq_y0 = mid - sq_r;
    let sq_y1 = mid + sq_r - 1;
    for y in sq_y0..=sq_y1 {
        for x in sq_x0..=sq_x1 {
            grid.set_surface(x, y, TileSurface::Cobble);
        }
    }
    sub_regions.push(SubRegionBox {
        x: sq_x0,
        y: sq_y0,
        w: (sq_x1 - sq_x0 + 1) as u32,
        h: (sq_y1 - sq_y0 + 1) as u32,
        name: format!("{} Square", site.name),
        building_id: None,
    });

    // Dirt roads leading to every road_mask direction
    let paint_road_tile = |grid: &mut TileGrid, x: i32, y: i32| {
        if grid.in_bounds(x, y) {
            grid.set(x, y, TileKind::Floor);
            grid.set_surface(x, y, TileSurface::Dirt);
        }
    };
    if cell.has_road(CardinalDir::North) {
        for y in 0..sq_y0 {
            for x in ROAD_ANCHOR_MIN..=ROAD_ANCHOR_MAX {
                paint_road_tile(&mut grid, x, y);
            }
        }
        for &(lx, ly, yaw) in &[(20, 4, 0.0), (27, 4, 180.0), (20, 12, 0.0), (27, 12, 180.0)] {
            grid.set(lx, ly, TileKind::PropSolid);
            props.push(make_prop(lx, ly, "lantern_post", yaw, None, None));
        }
    }
    if cell.has_road(CardinalDir::South) {
        for y in (sq_y1 + 1)..s {
            for x in ROAD_ANCHOR_MIN..=ROAD_ANCHOR_MAX {
                paint_road_tile(&mut grid, x, y);
            }
        }
        for &(lx, ly, yaw) in &[
            (20, s - 5, 0.0),
            (27, s - 5, 180.0),
            (20, s - 13, 0.0),
            (27, s - 13, 180.0),
        ] {
            grid.set(lx, ly, TileKind::PropSolid);
            props.push(make_prop(lx, ly, "lantern_post", yaw, None, None));
        }
    }
    if cell.has_road(CardinalDir::West) {
        for x in 0..sq_x0 {
            for y in ROAD_ANCHOR_MIN..=ROAD_ANCHOR_MAX {
                paint_road_tile(&mut grid, x, y);
            }
        }
        for &(lx, ly, yaw) in &[(4, 20, 90.0), (4, 27, 270.0), (12, 20, 90.0), (12, 27, 270.0)] {
            grid.set(lx, ly, TileKind::PropSolid);
            props.push(make_prop(lx, ly, "lantern_post", yaw, None, None));
        }
    }
    if cell.has_road(CardinalDir::East) {
        for x in (sq_x1 + 1)..s {
            for y in ROAD_ANCHOR_MIN..=ROAD_ANCHOR_MAX {
                paint_road_tile(&mut grid, x, y);
            }
        }
        for &(lx, ly, yaw) in &[
            (s - 5, 20, 90.0),
            (s - 5, 27, 270.0),
            (s - 13, 20, 90.0),
            (s - 13, 27, 270.0),
        ] {
            grid.set(lx, ly, TileKind::PropSolid);
            props.push(make_prop(lx, ly, "lantern_post", yaw, None, None));
        }
    }

    // Four safe quadrant slots (8x8 buildings, completely clear of central roads 22..=25)
    let mut quad_slots = vec![
        (10, 10, CardinalDir::South), // NW
        (30, 10, CardinalDir::South), // NE
        (10, 30, CardinalDir::North), // SW
        (30, 30, CardinalDir::North), // SE
    ];
    quad_slots.shuffle(&mut rng);
    let b_count = style.building_count.clamp(2, 4);
    let mut ground_items = Vec::new();
    let mut tier1_cons: Vec<&str> = reg
        .consumables
        .values()
        .filter(|c| c.loot_tier == 1)
        .map(|c| c.id.as_str())
        .collect();
    tier1_cons.sort();

    for (bi, &(bx, by, door_side)) in quad_slots.iter().take(b_count).enumerate() {
        let bid = (bi + 1) as u16;
        let bw = 8i32;
        let bh = 8i32;
        for x in bx..(bx + bw) {
            for y in by..(by + bh) {
                let on_edge = x == bx || x == bx + bw - 1 || y == by || y == by + bh - 1;
                if on_edge {
                    grid.set(x, y, TileKind::Wall);
                    grid.set_surface(x, y, TileSurface::PlasterWall);
                } else {
                    grid.set(x, y, TileKind::Floor);
                    grid.set_surface(x, y, TileSurface::WoodFloor);
                }
                grid.set_building_id(x, y, Some(bid));
            }
        }
        let door_id = 100 + bi as u32 + 1;
        let (door_tiles, b_name) = match door_side {
            CardinalDir::South => ([(bx + 3, by + bh - 1), (bx + 4, by + bh - 1)], ""),
            _ => ([(bx + 3, by), (bx + 4, by)], ""),
        };
        let _ = b_name;
        for (dx, dy) in door_tiles {
            grid.set(dx, dy, TileKind::LinkedDoor { door_id, open: false });
            grid.set_surface(dx, dy, TileSurface::WoodFloor);
            grid.set_building_id(dx, dy, Some(bid));
        }
        // Cutaway pitched shingle roof
        props.push(make_prop(bx, by, "cottage_roof", 0.0, Some(bid), Some("roof")));

        let label = if bi == 0 {
            grid.set(bx + 2, by + 2, TileKind::PropSolid);
            props.push(make_prop(bx + 2, by + 2, "cottage_bed", 0.0, Some(bid), None));
            grid.set(bx + 5, by + 2, TileKind::PropSolid);
            props.push(make_prop(bx + 5, by + 2, "cottage_table", 0.0, Some(bid), None));
            grid.set(bx + 2, by + 5, TileKind::PropSolid);
            props.push(make_prop(bx + 2, by + 5, "wood_chest", 90.0, Some(bid), None));
            format!("{} - {}'s Cottage", site.name, site.elder_name)
        } else if bi == 1 {
            grid.set(bx + 4, by + 2, TileKind::PropSolid);
            props.push(make_prop(bx + 4, by + 2, "forge_anvil", 0.0, Some(bid), None));
            grid.set(bx + 5, by + 5, TileKind::PropSolid);
            props.push(make_prop(bx + 5, by + 5, "wood_barrel", 20.0, Some(bid), None));
            grid.set(bx + 2, by + 5, TileKind::PropSolid);
            props.push(make_prop(bx + 2, by + 5, "wood_crate", 0.0, Some(bid), None));
            format!("{} - {}'s Smithy", site.name, site.smith_name)
        } else {
            grid.set(bx + 2, by + 2, TileKind::PropSolid);
            props.push(make_prop(bx + 2, by + 2, "cottage_table", 0.0, Some(bid), None));
            grid.set(bx + 5, by + 5, TileKind::PropSolid);
            props.push(make_prop(bx + 5, by + 5, "wood_barrel", 15.0, Some(bid), None));
            format!("{} - Homestead {}", site.name, bi)
        };
        if bi < 2 {
            if let Some(cid) = tier1_cons.first() {
                let iid = *next_item_id;
                *next_item_id += 1;
                ground_items.push(GroundItem {
                    x: bx + 4,
                    y: by + 4,
                    item: reg.instantiate_consumable(iid, cid, None)?,
                });
            }
        }
        sub_regions.push(SubRegionBox {
            x: bx + 1,
            y: by + 1,
            w: (bw - 2) as u32,
            h: (bh - 2) as u32,
            name: label,
            building_id: Some(bid),
        });
    }

    // Square corners: well + lantern posts
    let well_pos = (sq_x0 + 1, sq_y0 + 1);
    grid.set(well_pos.0, well_pos.1, TileKind::PropSolid);
    props.push(make_prop(well_pos.0, well_pos.1, "village_well", 0.0, None, None));
    for &(lx, ly, yaw) in &[
        (sq_x0, sq_y1, 0.0),
        (sq_x1, sq_y0, 180.0),
        (sq_x1, sq_y1, 180.0),
    ] {
        grid.set(lx, ly, TileKind::PropSolid);
        props.push(make_prop(lx, ly, "lantern_post", yaw, None, None));
    }

    // Perimeter trees / pines / rocks reflecting macro terrain
    let is_near_building_or_road = |x: i32, y: i32| -> bool {
        if (ROAD_ANCHOR_MIN - 2..=ROAD_ANCHOR_MAX + 2).contains(&x)
            || (ROAD_ANCHOR_MIN - 2..=ROAD_ANCHOR_MAX + 2).contains(&y)
        {
            return true;
        }
        if x >= sq_x0 - 2 && x <= sq_x1 + 2 && y >= sq_y0 - 2 && y <= sq_y1 + 2 {
            return true;
        }
        quad_slots.iter().take(b_count).any(|&(bx, by, _)| {
            x >= bx - 2 && x <= bx + 9 && y >= by - 2 && y <= by + 9
        })
    };
    let mut tree_placed = 0usize;
    for y in (2..s - 2).step_by(3) {
        for x in (2..s - 2).step_by(3) {
            if is_near_building_or_road(x, y) {
                continue;
            }
            if rng.gen_bool(style.tree_density.clamp(0.1, 0.7) as f64) {
                let model = match cell.terrain {
                    MacroTerrain::Hills => {
                        if rng.gen_bool(0.55) {
                            "village_pine"
                        } else {
                            "village_tree"
                        }
                    }
                    MacroTerrain::Forest => {
                        if rng.gen_bool(0.65) {
                            "village_pine"
                        } else {
                            "village_tree"
                        }
                    }
                    _ => {
                        if rng.gen_bool(0.45) {
                            "village_pine"
                        } else {
                            "village_tree"
                        }
                    }
                };
                grid.set(x, y, TileKind::PropSolid);
                props.push(make_prop(
                    x,
                    y,
                    model,
                    rng.gen_range(0..360) as f32,
                    None,
                    None,
                ));
                tree_placed += 1;
            }
        }
    }
    if tree_placed < 4 {
        for &(tx, ty) in &[(3, 3), (s - 4, 3), (3, s - 4), (s - 4, s - 4)] {
            if grid.get(tx, ty) == Some(TileKind::Floor) {
                grid.set(tx, ty, TileKind::PropSolid);
                props.push(make_prop(tx, ty, "village_tree", 40.0, None, None));
            }
        }
    }

    // Friendly NPCs with procedural names & site-scoped dialogues
    let mut actors = Vec::new();
    let npc_specs = [
        ("npc_elder", format!("Elder {}", site.elder_name), (mid - 1, mid - 3), (0, 1)),
        ("npc_smith", format!("{} the Smith", site.smith_name), (mid + 2, mid + 1), (-1, 0)),
        ("npc_warden", format!("Warden {}", site.warden_name), (mid - 4, mid + 2), (1, 0)),
    ];
    for (role, display_name, desired, facing) in npc_specs {
        if let Some(cdef) = reg.first_creature_by_role(role) {
            let (nx, ny) = find_nearest_free_2x2(&grid, &actors, desired);
            let id = *next_actor_id;
            *next_actor_id += 1;
            let mut npc = Actor::from_creature_def(id, cdef, nx, ny, next_item_id, reg)?;
            npc.name = display_name;
            npc.dialogue_id = Some(format!("world_npc_{}_{role}", site.id));
            npc.facing = facing;
            actors.push(npc);
        }
    }

    let default_spawn = find_nearest_free_2x2(&grid, &actors, (mid - 1, mid + 1));
    let portals = build_road_portals(world, cell, s);

    Ok(GeneratedMacroChunk {
        slice: GeneratedSlice {
            grid,
            actors,
            ground_items,
            props,
        },
        portals,
        sub_regions,
        default_spawn,
        is_outdoor: true,
    })
}

pub fn generate_procedural_dungeon(
    world: &WorldMap,
    cell: &MacroCell,
    site: &WorldSite,
    reg: &ContentRegistry,
    next_actor_id: &mut u64,
    next_item_id: &mut u64,
) -> Result<GeneratedMacroChunk, String> {
    let size = world.chunk_size;
    let s = size as i32; // 48
    let mut rng = ChaCha8Rng::seed_from_u64(cell.cell_seed);
    let mut grid = TileGrid::new(size, size, TileKind::Wall);
    let mut props: Vec<DungeonPropPlacement> = Vec::new();
    let mut sub_regions: Vec<SubRegionBox> = Vec::new();

    let style = reg
        .worldgen
        .dungeon_styles
        .iter()
        .find(|st| st.id == site.style_id)
        .unwrap_or(&reg.worldgen.dungeon_styles[0]);

    // Default surface is KeepStone
    for y in 0..s {
        for x in 0..s {
            grid.set_surface(x, y, TileSurface::KeepStone);
        }
    }

    // 3x3 macro sector rooms (each sector interior is 12x12, leaving 3-tile stone walls/border)
    let sector_rect = |sx: i32, sy: i32| -> (i32, i32, i32, i32) {
        let x0 = 3 + sx * 14;
        let y0 = 3 + sy * 14;
        (x0, y0, x0 + 11, y0 + 11)
    };

    // Determine primary entrance sector from road_mask
    let mut entry_dirs: Vec<CardinalDir> = CardinalDir::ALL
        .into_iter()
        .filter(|&d| cell.has_road(d))
        .collect();
    if entry_dirs.is_empty() {
        entry_dirs.push(CardinalDir::South);
    }
    let primary_dir = entry_dirs[0];
    let entry_sector = match primary_dir {
        CardinalDir::North => (1, 0),
        CardinalDir::South => (1, 2),
        CardinalDir::West => (0, 1),
        CardinalDir::East => (2, 1),
    };

    // BFS/random spanning growth inside 3x3 sectors
    let target_rooms = rng
        .gen_range(style.room_count_min..=style.room_count_max)
        .clamp(4, 9);
    let mut rooms: Vec<(i32, i32)> = vec![entry_sector];
    let mut edges: Vec<((i32, i32), (i32, i32))> = Vec::new();
    while rooms.len() < target_rooms {
        let mut candidates: Vec<((i32, i32), (i32, i32))> = Vec::new();
        for &(rx, ry) in &rooms {
            for dir in CardinalDir::ALL {
                let (dx, dy) = dir.delta();
                let nx = rx + dx;
                let ny = ry + dy;
                if (0..=2).contains(&nx) && (0..=2).contains(&ny) && !rooms.contains(&(nx, ny)) {
                    candidates.push(((rx, ry), (nx, ny)));
                }
            }
        }
        if candidates.is_empty() {
            break;
        }
        let pick = candidates[rng.gen_range(0..candidates.len())];
        rooms.push(pick.1);
        edges.push(pick);
    }

    // Ensure every road_mask direction connects into the dungeon room graph
    for &d in &entry_dirs {
        let ds = match d {
            CardinalDir::North => (1, 0),
            CardinalDir::South => (1, 2),
            CardinalDir::West => (0, 1),
            CardinalDir::East => (2, 1),
        };
        if !rooms.contains(&ds) {
            let nearest = *rooms
                .iter()
                .min_by_key(|&&(rx, ry)| (rx - ds.0).abs() + (ry - ds.1).abs())
                .unwrap();
            let mut cur = nearest;
            while cur != ds {
                let next = if cur.0 < ds.0 {
                    (cur.0 + 1, cur.1)
                } else if cur.0 > ds.0 {
                    (cur.0 - 1, cur.1)
                } else if cur.1 < ds.1 {
                    (cur.0, cur.1 + 1)
                } else {
                    (cur.0, cur.1 - 1)
                };
                if !rooms.contains(&next) {
                    rooms.push(next);
                }
                if !edges.contains(&(cur, next)) && !edges.contains(&(next, cur)) {
                    edges.push((cur, next));
                }
                cur = next;
            }
        }
    }

    // Identify farthest room from entry sector as Relic Sanctum / Boss Hall
    let boss_sector = *rooms
        .iter()
        .max_by_key(|&&(rx, ry)| {
            (rx - entry_sector.0).abs() + (ry - entry_sector.1).abs()
        })
        .unwrap();

    // Carve room interiors
    for &(sx, sy) in &rooms {
        let (x0, y0, x1, y1) = sector_rect(sx, sy);
        for y in y0..=y1 {
            for x in x0..=x1 {
                grid.set(x, y, TileKind::Floor);
            }
        }
        // Wide-spaced stone pillars (never blocking center door lanes or 4x4 ogre paths)
        if (sx, sy) == boss_sector {
            for &(px, py) in &[(x1 - 2, y0 + 2), (x0 + 2, y1 - 2), (x1 - 2, y1 - 2)] {
                grid.set(px, py, TileKind::Pillar);
            }
        } else if rng.gen_bool(0.55) {
            for &(px, py) in &[(x0 + 2, y0 + 2), (x1 - 2, y1 - 2)] {
                grid.set(px, py, TileKind::Pillar);
            }
        }
        // Subtle rubble
        if rng.gen_bool(0.7) {
            grid.set(x0 + 1, y1 - 1, TileKind::Rubble);
        }
        let room_name = if (sx, sy) == entry_sector {
            format!("{} - Guardroom", site.name)
        } else if (sx, sy) == boss_sector {
            format!("{} - Relic Sanctum", site.name)
        } else {
            format!("{} - Barracks Wing", site.name)
        };
        sub_regions.push(SubRegionBox {
            x: x0,
            y: y0,
            w: 12,
            h: 12,
            name: room_name,
            building_id: None,
        });
    }

    // Carve 2-tile LinkedDoors between connected room pairs
    let mut next_door_id = 200u32;
    for &(a, b) in &edges {
        let (ax0, ay0, ax1, ay1) = sector_rect(a.0, a.1);
        let (bx0, by0, bx1, by1) = sector_rect(b.0, b.1);
        let did = next_door_id;
        next_door_id += 1;
        if a.0 != b.0 {
            let x_lo = ax1.min(bx1) + 1;
            let x_hi = ax0.max(bx0) - 1;
            let door_y = ay0 + 5; // 2-tile opening: door_y..=door_y+1 (aligned near road center)
            let mid_x = (x_lo + x_hi) / 2;
            for x in x_lo..=x_hi {
                for y in door_y..=(door_y + 1) {
                    if x == mid_x {
                        grid.set(x, y, TileKind::LinkedDoor { door_id: did, open: false });
                    } else {
                        grid.set(x, y, TileKind::Floor);
                    }
                }
            }
            if style.has_grates {
                grid.set(mid_x, ay0 + 2, TileKind::Grate1x1);
                for x in x_lo..=x_hi {
                    if x != mid_x {
                        grid.set(x, ay0 + 2, TileKind::Floor);
                    }
                }
            }
        } else {
            let y_lo = ay1.min(by1) + 1;
            let y_hi = ay0.max(by0) - 1;
            let door_x = ax0 + 5;
            let mid_y = (y_lo + y_hi) / 2;
            for y in y_lo..=y_hi {
                for x in door_x..=(door_x + 1) {
                    if y == mid_y {
                        grid.set(x, y, TileKind::LinkedDoor { door_id: did, open: false });
                    } else {
                        grid.set(x, y, TileKind::Floor);
                    }
                }
            }
            if style.has_grates {
                grid.set(ax0 + 2, mid_y, TileKind::Grate1x1);
                for y in y_lo..=y_hi {
                    if y != mid_y {
                        grid.set(ax0 + 2, y, TileKind::Floor);
                    }
                }
            }
        }
    }

    // Carve road-aligned entrances (outdoor stone/dirt apron connecting cleanly into the entry sector)
    for &d in &entry_dirs {
        match d {
            CardinalDir::North => {
                for y in 0..=4 {
                    for x in ROAD_ANCHOR_MIN..=ROAD_ANCHOR_MAX {
                        grid.set(x, y, TileKind::Floor);
                        grid.set_surface(x, y, if y <= 1 { TileSurface::Dirt } else { TileSurface::KeepStone });
                    }
                }
                props.push(make_prop(22, 2, "gate_arch", 0.0, None, None));
            }
            CardinalDir::South => {
                for y in (s - 7)..s {
                    for x in ROAD_ANCHOR_MIN..=ROAD_ANCHOR_MAX {
                        grid.set(x, y, TileKind::Floor);
                        grid.set_surface(x, y, if y >= s - 2 { TileSurface::Dirt } else { TileSurface::KeepStone });
                    }
                }
                props.push(make_prop(22, s - 3, "gate_arch", 0.0, None, None));
            }
            CardinalDir::West => {
                for x in 0..=4 {
                    for y in ROAD_ANCHOR_MIN..=ROAD_ANCHOR_MAX {
                        grid.set(x, y, TileKind::Floor);
                        grid.set_surface(x, y, if x <= 1 { TileSurface::Dirt } else { TileSurface::KeepStone });
                    }
                }
                grid.set(2, 21, TileKind::PropSolid);
                props.push(make_prop(2, 21, "lantern_post", 90.0, None, None));
                grid.set(2, 26, TileKind::PropSolid);
                props.push(make_prop(2, 26, "lantern_post", 270.0, None, None));
            }
            CardinalDir::East => {
                for x in (s - 7)..s {
                    for y in ROAD_ANCHOR_MIN..=ROAD_ANCHOR_MAX {
                        grid.set(x, y, TileKind::Floor);
                        grid.set_surface(x, y, if x >= s - 2 { TileSurface::Dirt } else { TileSurface::KeepStone });
                    }
                }
                grid.set(s - 3, 21, TileKind::PropSolid);
                props.push(make_prop(s - 3, 21, "lantern_post", 90.0, None, None));
                grid.set(s - 3, 26, TileKind::PropSolid);
                props.push(make_prop(s - 3, 26, "lantern_post", 270.0, None, None));
            }
        }
    }

    // Relic Sanctum pedestal in NW alcove off-axis from every 5..=6 doorway lane
    let (bx0, by0, bx1, by1) = sector_rect(boss_sector.0, boss_sector.1);
    let ped_x = bx0 + 1;
    let ped_y = by0;
    grid.set(ped_x, ped_y, TileKind::PropSolid);
    props.push(make_prop(ped_x, ped_y, "relic_pedestal", 0.0, None, None));

    // Place decorative props in non-entry rooms
    for &(sx, sy) in &rooms {
        if (sx, sy) == entry_sector || (sx, sy) == boss_sector {
            continue;
        }
        let (rx0, ry0, _, _) = sector_rect(sx, sy);
        let decor = ["bone_altar", "crystal_obelisk", "eldritch_spire", "wood_chest"];
        let d_id = decor[rng.gen_range(0..decor.len())];
        grid.set(rx0 + 1, ry0 + 1, TileKind::PropSolid);
        props.push(make_prop(rx0 + 1, ry0 + 1, d_id, 0.0, None, None));
    }

    // Spawn enemies scaled by dungeon danger_band
    let mut actors = Vec::new();
    let spawn_role = |role: &str,
                      x: i32,
                      y: i32,
                      boss_site: Option<u32>,
                      grid: &TileGrid,
                      actors: &mut Vec<Actor>,
                      next_actor_id: &mut u64,
                      next_item_id: &mut u64|
     -> Result<(), String> {
        let Some(cdef) = reg.first_creature_by_role(role) else {
            return Ok(());
        };
        let fp = Footprint::new(x, y, cdef.footprint_w, cdef.footprint_h);
        if !grid.can_place_footprint(fp)
            || actors.iter().any(|a| a.is_alive() && a.footprint.overlaps(fp))
        {
            return Ok(());
        }
        let id = *next_actor_id;
        *next_actor_id += 1;
        let mut actor = Actor::from_creature_def(id, cdef, x, y, next_item_id, reg)?;
        actor.quest_boss_site_id = boss_site;
        actors.push(actor);
        Ok(())
    };

    // Boss room commander (tagged with quest_boss_site_id = Some(site.id))
    let boss_role = if site.danger_band >= 3 {
        "boss"
    } else {
        "captain"
    };
    spawn_role(
        boss_role,
        bx0 + 4,
        by0 + 4,
        Some(site.id),
        &grid,
        &mut actors,
        next_actor_id,
        next_item_id,
    )?;

    // Side & guardroom enemies
    for &(sx, sy) in &rooms {
        let (rx0, ry0, _, _) = sector_rect(sx, sy);
        if (sx, sy) == entry_sector {
            spawn_role("vermin", rx0 + 2, ry0 + 6, None, &grid, &mut actors, next_actor_id, next_item_id)?;
            spawn_role("vermin", rx0 + 8, ry0 + 6, None, &grid, &mut actors, next_actor_id, next_item_id)?;
        } else if (sx, sy) != boss_sector {
            match site.danger_band {
                1 => {
                    spawn_role("vermin", rx0 + 3, ry0 + 4, None, &grid, &mut actors, next_actor_id, next_item_id)?;
                    spawn_role("skirmisher", rx0 + 6, ry0 + 6, None, &grid, &mut actors, next_actor_id, next_item_id)?;
                }
                2 => {
                    spawn_role("skirmisher", rx0 + 4, ry0 + 4, None, &grid, &mut actors, next_actor_id, next_item_id)?;
                    spawn_role("hound", rx0 + 7, ry0 + 7, None, &grid, &mut actors, next_actor_id, next_item_id)?;
                }
                _ => {
                    spawn_role("captain", rx0 + 4, ry0 + 4, None, &grid, &mut actors, next_actor_id, next_item_id)?;
                    spawn_role("goblin", rx0 + 7, ry0 + 7, None, &grid, &mut actors, next_actor_id, next_item_id)?;
                }
            }
        }
    }

    // Ground items: Procedural Quest Relic + data-driven tier loot
    let mut ground_items = Vec::new();
    if let (Some(relic_name), Some(relic_tag)) = (&site.relic_name, &site.relic_quest_tag) {
        let q_tmpl = reg
            .worldgen
            .quest_templates
            .iter()
            .find(|t| t.kind == "FetchRelic")
            .unwrap_or(&reg.worldgen.quest_templates[0]);
        let iid = *next_item_id;
        *next_item_id += 1;
        let mut relic = reg.instantiate_by_id(iid, &q_tmpl.target_item_id, None)?;
        relic.custom_name = Some(relic_name.clone());
        relic.quest_tag = Some(relic_tag.clone());
        ground_items.push(GroundItem {
            x: ped_x,
            y: ped_y + 1,
            item: relic,
        });
    }

    // Loot weapons, armour, accessories, and consumables scaled by danger_band
    let loot_tier = site.danger_band.clamp(1, 3);
    let mut melees: Vec<&str> = reg
        .weapons
        .values()
        .filter(|w| w.droppable && !w.is_ranged && w.hand_slot == HandSlot::MainHand && w.loot_tier <= loot_tier)
        .map(|w| w.id.as_str())
        .collect();
    melees.sort();
    if let Some(wid) = melees.last() {
        let iid = *next_item_id;
        *next_item_id += 1;
        ground_items.push(GroundItem {
            x: bx1 - 1,
            y: by0 + 2,
            item: reg.instantiate_weapon(iid, wid, None)?,
        });
    }
    let mut armours: Vec<&str> = reg
        .armour
        .values()
        .filter(|a| a.loot_tier <= loot_tier)
        .map(|a| a.id.as_str())
        .collect();
    armours.sort();
    if let Some(aid) = armours.get(rng.gen_range(0..armours.len().max(1))) {
        let iid = *next_item_id;
        *next_item_id += 1;
        ground_items.push(GroundItem {
            x: bx0 + 1,
            y: by0 + 2,
            item: reg.instantiate_armour(iid, aid, None)?,
        });
    }
    if let Some(acc_id) = reg
        .accessory_ids_by_kind_tier(AccessoryKind::Ring, loot_tier.min(2))
        .first()
    {
        let iid = *next_item_id;
        *next_item_id += 1;
        ground_items.push(GroundItem {
            x: bx0 + 1,
            y: by1 - 1,
            item: reg.instantiate_accessory(iid, acc_id)?,
        });
    }
    let mut cons: Vec<&str> = reg
        .consumables
        .values()
        .map(|c| c.id.as_str())
        .collect();
    cons.sort();
    if let Some(cid) = cons.first() {
        let (ex0, ey0, _, _) = sector_rect(entry_sector.0, entry_sector.1);
        let iid = *next_item_id;
        *next_item_id += 1;
        ground_items.push(GroundItem {
            x: ex0 + 1,
            y: ey0 + 1,
            item: reg.instantiate_consumable(iid, cid, None)?,
        });
    }

    let default_spawn = WorldMap::portal_spawn_for_entry(primary_dir);
    let default_spawn = find_nearest_free_2x2(&grid, &actors, default_spawn);
    let portals = build_road_portals(world, cell, s);

    Ok(GeneratedMacroChunk {
        slice: GeneratedSlice {
            grid,
            actors,
            ground_items,
            props,
        },
        portals,
        sub_regions,
        default_spawn,
        is_outdoor: false,
    })
}

pub fn generate_procedural_wilderness(
    world: &WorldMap,
    cell: &MacroCell,
    reg: &ContentRegistry,
    next_actor_id: &mut u64,
    next_item_id: &mut u64,
) -> Result<GeneratedMacroChunk, String> {
    let size = world.chunk_size;
    let s = size as i32;
    let mid = s / 2;
    let mut rng = ChaCha8Rng::seed_from_u64(cell.cell_seed);
    let mut grid = TileGrid::new(size, size, TileKind::Floor);
    let mut props: Vec<DungeonPropPlacement> = Vec::new();

    let base_surf = match cell.terrain {
        MacroTerrain::Hills => TileSurface::Dirt,
        MacroTerrain::Marsh => TileSurface::Dirt,
        _ => TileSurface::Grass,
    };
    for y in 0..s {
        for x in 0..s {
            grid.set_surface(x, y, base_surf);
        }
    }

    // Perimeter boundary (keep road edges completely clear)
    for i in 0..s {
        let in_road = (ROAD_ANCHOR_MIN..=ROAD_ANCHOR_MAX).contains(&i);
        if !(in_road && cell.has_road(CardinalDir::North)) {
            grid.set(i, 0, TileKind::PropSolid);
        }
        if !(in_road && cell.has_road(CardinalDir::South)) {
            grid.set(i, s - 1, TileKind::PropSolid);
        }
        if !(in_road && cell.has_road(CardinalDir::West)) {
            grid.set(0, i, TileKind::PropSolid);
        }
        if !(in_road && cell.has_road(CardinalDir::East)) {
            grid.set(s - 1, i, TileKind::PropSolid);
        }
    }

    // Carve road network to match cell.road_mask
    if cell.road_mask != 0 {
        for y in (mid - 2)..=(mid + 1) {
            for x in (mid - 2)..=(mid + 1) {
                grid.set_surface(x, y, TileSurface::Cobble);
            }
        }
        if cell.has_road(CardinalDir::North) {
            for y in 0..mid {
                for x in ROAD_ANCHOR_MIN..=ROAD_ANCHOR_MAX {
                    grid.set(x, y, TileKind::Floor);
                    grid.set_surface(x, y, TileSurface::Dirt);
                }
            }
        }
        if cell.has_road(CardinalDir::South) {
            for y in mid..s {
                for x in ROAD_ANCHOR_MIN..=ROAD_ANCHOR_MAX {
                    grid.set(x, y, TileKind::Floor);
                    grid.set_surface(x, y, TileSurface::Dirt);
                }
            }
        }
        if cell.has_road(CardinalDir::West) {
            for x in 0..mid {
                for y in ROAD_ANCHOR_MIN..=ROAD_ANCHOR_MAX {
                    grid.set(x, y, TileKind::Floor);
                    grid.set_surface(x, y, TileSurface::Dirt);
                }
            }
        }
        if cell.has_road(CardinalDir::East) {
            for x in mid..s {
                for y in ROAD_ANCHOR_MIN..=ROAD_ANCHOR_MAX {
                    grid.set(x, y, TileKind::Floor);
                    grid.set_surface(x, y, TileSurface::Dirt);
                }
            }
        }
        // Crossroads lanterns
        grid.set(mid - 3, mid - 3, TileKind::PropSolid);
        props.push(make_prop(mid - 3, mid - 3, "lantern_post", 0.0, None, None));
        grid.set(mid + 2, mid + 2, TileKind::PropSolid);
        props.push(make_prop(mid + 2, mid + 2, "lantern_post", 180.0, None, None));
    }

    // Biome nature scatter
    let density = match cell.terrain {
        MacroTerrain::Forest => 0.42,
        MacroTerrain::Hills => 0.25,
        MacroTerrain::Marsh => 0.30,
        MacroTerrain::Meadow => 0.16,
    };
    for y in (3..s - 3).step_by(3) {
        for x in (3..s - 3).step_by(3) {
            let on_road = (ROAD_ANCHOR_MIN - 2..=ROAD_ANCHOR_MAX + 2).contains(&x)
                || (ROAD_ANCHOR_MIN - 2..=ROAD_ANCHOR_MAX + 2).contains(&y);
            if on_road {
                continue;
            }
            if rng.gen_bool(density) {
                if cell.terrain == MacroTerrain::Hills && rng.gen_bool(0.35) {
                    grid.set(x, y, TileKind::Pillar);
                } else {
                    let model = if rng.gen_bool(0.55) {
                        "village_pine"
                    } else {
                        "village_tree"
                    };
                    grid.set(x, y, TileKind::PropSolid);
                    props.push(make_prop(
                        x,
                        y,
                        model,
                        rng.gen_range(0..360) as f32,
                        None,
                        None,
                    ));
                }
            } else if rng.gen_bool(0.15) {
                grid.set(x, y, TileKind::Rubble);
            }
        }
    }

    // 1-2 roaming enemies spawned away from border portals
    let mut actors = Vec::new();
    let role = match cell.danger_band {
        1 => "vermin",
        2 => "skirmisher",
        _ => "goblin",
    };
    if let Some(cdef) = reg.first_creature_by_role(role) {
        let spots = [(10, 10), (s - 12, s - 12), (10, s - 12)];
        let count = if cell.danger_band >= 2 { 2 } else { 1 };
        for &(ex, ey) in spots.iter().take(count) {
            let (sx, sy) = find_nearest_free_2x2(&grid, &actors, (ex, ey));
            let id = *next_actor_id;
            *next_actor_id += 1;
            actors.push(Actor::from_creature_def(id, cdef, sx, sy, next_item_id, reg)?);
        }
    }

    let name = if cell.road_mask != 0 {
        format!("{} Road ({},{})", cell.terrain.label(), cell.coord.x, cell.coord.y)
    } else {
        format!("{} Wilds ({},{})", cell.terrain.label(), cell.coord.x, cell.coord.y)
    };
    let sub_regions = vec![SubRegionBox {
        x: 0,
        y: 0,
        w: size,
        h: size,
        name,
        building_id: None,
    }];
    let default_spawn = find_nearest_free_2x2(&grid, &actors, (mid - 1, mid - 1));
    let portals = build_road_portals(world, cell, s);

    Ok(GeneratedMacroChunk {
        slice: GeneratedSlice {
            grid,
            actors,
            ground_items: Vec::new(),
            props,
        },
        portals,
        sub_regions,
        default_spawn,
        is_outdoor: true,
    })
}
