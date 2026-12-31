use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

use crate::dialogue::{
    DialogueChoiceDef, DialogueCondition, DialogueDef, DialogueEffect, DialogueNodeDef, QuestDef,
    QuestObjective, QuestStatus,
};
use crate::items::ContentRegistry;

pub const WORLD_CHUNK_SIZE: u32 = 48;
pub const ROAD_ANCHOR_MIN: i32 = 22;
pub const ROAD_ANCHOR_MAX: i32 = 25;

pub const ROAD_NORTH: u8 = 1;
pub const ROAD_EAST: u8 = 2;
pub const ROAD_SOUTH: u8 = 4;
pub const ROAD_WEST: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CardinalDir {
    North,
    East,
    South,
    West,
}

impl CardinalDir {
    pub const ALL: [CardinalDir; 4] = [
        CardinalDir::North,
        CardinalDir::East,
        CardinalDir::South,
        CardinalDir::West,
    ];

    pub fn bit(self) -> u8 {
        match self {
            CardinalDir::North => ROAD_NORTH,
            CardinalDir::East => ROAD_EAST,
            CardinalDir::South => ROAD_SOUTH,
            CardinalDir::West => ROAD_WEST,
        }
    }

    pub fn opposite(self) -> CardinalDir {
        match self {
            CardinalDir::North => CardinalDir::South,
            CardinalDir::East => CardinalDir::West,
            CardinalDir::South => CardinalDir::North,
            CardinalDir::West => CardinalDir::East,
        }
    }

    pub fn delta(self) -> (i32, i32) {
        match self {
            CardinalDir::North => (0, -1),
            CardinalDir::East => (1, 0),
            CardinalDir::South => (0, 1),
            CardinalDir::West => (-1, 0),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CardinalDir::North => "N",
            CardinalDir::East => "E",
            CardinalDir::South => "S",
            CardinalDir::West => "W",
        }
    }

    pub fn from_delta(dx: i32, dy: i32) -> Option<CardinalDir> {
        match (dx, dy) {
            (0, -1) => Some(CardinalDir::North),
            (1, 0) => Some(CardinalDir::East),
            (0, 1) => Some(CardinalDir::South),
            (-1, 0) => Some(CardinalDir::West),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MacroCoord {
    pub x: i32,
    pub y: i32,
}

impl MacroCoord {
    pub fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub fn manhattan(self, other: MacroCoord) -> i32 {
        (self.x - other.x).abs() + (self.y - other.y).abs()
    }

    pub fn chebyshev(self, other: MacroCoord) -> i32 {
        (self.x - other.x).abs().max((self.y - other.y).abs())
    }

    pub fn to_global(self, local_x: i32, local_y: i32, chunk_size: u32) -> GlobalTileCoord {
        let cs = chunk_size as i64;
        GlobalTileCoord {
            x: self.x as i64 * cs + local_x as i64,
            y: self.y as i64 * cs + local_y as i64,
        }
    }

    pub fn step(self, dir: CardinalDir) -> MacroCoord {
        let (dx, dy) = dir.delta();
        MacroCoord::new(self.x + dx, self.y + dy)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct GlobalTileCoord {
    pub x: i64,
    pub y: i64,
}

impl GlobalTileCoord {
    pub fn from_global(gx: i64, gy: i64, chunk_size: u32) -> (MacroCoord, i32, i32) {
        let cs = chunk_size as i64;
        let mx = gx.div_euclid(cs) as i32;
        let my = gy.div_euclid(cs) as i32;
        let lx = gx.rem_euclid(cs) as i32;
        let ly = gy.rem_euclid(cs) as i32;
        (MacroCoord::new(mx, my), lx, ly)
    }
}

pub fn compass_direction(from: MacroCoord, to: MacroCoord) -> &'static str {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    if dx == 0 && dy == 0 {
        return "here";
    }
    let ns = if dy < 0 {
        "North"
    } else if dy > 0 {
        "South"
    } else {
        ""
    };
    let ew = if dx > 0 {
        "East"
    } else if dx < 0 {
        "West"
    } else {
        ""
    };
    match (ns, ew) {
        ("North", "East") => "Northeast",
        ("North", "West") => "Northwest",
        ("South", "East") => "Southeast",
        ("South", "West") => "Southwest",
        ("North", "") => "North",
        ("South", "") => "South",
        ("", "East") => "East",
        ("", "West") => "West",
        _ => "nearby",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MacroTerrain {
    Meadow,
    Forest,
    Hills,
    Marsh,
}

impl MacroTerrain {
    pub fn label(self) -> &'static str {
        match self {
            MacroTerrain::Meadow => "Meadow",
            MacroTerrain::Forest => "Forest",
            MacroTerrain::Hills => "Hills",
            MacroTerrain::Marsh => "Marsh",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SiteKind {
    Village,
    Dungeon,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubRegionBox {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub name: String,
    pub building_id: Option<u16>,
}

impl SubRegionBox {
    pub fn contains(&self, tx: i32, ty: i32) -> bool {
        tx >= self.x && tx < self.x + self.w as i32 && ty >= self.y && ty < self.y + self.h as i32
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldSite {
    pub id: u32,
    pub kind: SiteKind,
    pub name: String,
    pub coord: MacroCoord,
    pub danger_band: u8,
    pub style_id: String,
    pub is_starting_site: bool,
    pub elder_name: String,
    pub smith_name: String,
    pub warden_name: String,
    pub relic_name: Option<String>,
    pub relic_quest_tag: Option<String>,
    pub boss_title: Option<String>,
    pub boss_defeated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroCell {
    pub coord: MacroCoord,
    pub terrain: MacroTerrain,
    pub elevation: u8,
    pub road_mask: u8,
    pub site_id: Option<u32>,
    pub danger_band: u8,
    pub discovered: bool,
    pub visited: bool,
    pub cell_seed: u64,
}

impl MacroCell {
    pub fn has_road(&self, dir: CardinalDir) -> bool {
        (self.road_mask & dir.bit()) != 0
    }

    pub fn add_road(&mut self, dir: CardinalDir) {
        self.road_mask |= dir.bit();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldMap {
    pub seed: u64,
    pub width: i32,
    pub height: i32,
    pub chunk_size: u32,
    pub current_cell: MacroCoord,
    pub starting_site_id: u32,
    pub cells: Vec<MacroCell>,
    pub sites: Vec<WorldSite>,
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e3779b97f4a7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}

pub fn derive_cell_seed(world_seed: u64, x: i32, y: i32) -> u64 {
    let hx = (x as u32 as u64).wrapping_mul(0x517cc1b727220a95);
    let hy = (y as u32 as u64).wrapping_mul(0x9e3779b97f4a7c15);
    splitmix64(world_seed ^ hx ^ hy)
}

#[derive(Eq, PartialEq)]
struct AStarNode {
    cost: i32,
    est: i32,
    coord: MacroCoord,
}

impl Ord for AStarNode {
    fn cmp(&self, other: &Self) -> Ordering {
        (other.est, other.cost, other.coord.y, other.coord.x).cmp(&(
            self.est,
            self.cost,
            self.coord.y,
            self.coord.x,
        ))
    }
}

impl PartialOrd for AStarNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl WorldMap {
    pub fn in_bounds(&self, c: MacroCoord) -> bool {
        c.x >= 0 && c.y >= 0 && c.x < self.width && c.y < self.height
    }

    pub fn cell_idx(&self, c: MacroCoord) -> Option<usize> {
        if self.in_bounds(c) {
            Some((c.y * self.width + c.x) as usize)
        } else {
            None
        }
    }

    pub fn cell(&self, c: MacroCoord) -> Option<&MacroCell> {
        self.cell_idx(c).map(|i| &self.cells[i])
    }

    pub fn cell_mut(&mut self, c: MacroCoord) -> Option<&mut MacroCell> {
        self.cell_idx(c).map(|i| &mut self.cells[i])
    }

    pub fn site(&self, id: u32) -> Option<&WorldSite> {
        self.sites.iter().find(|s| s.id == id)
    }

    pub fn site_mut(&mut self, id: u32) -> Option<&mut WorldSite> {
        self.sites.iter_mut().find(|s| s.id == id)
    }

    pub fn site_at(&self, c: MacroCoord) -> Option<&WorldSite> {
        let sid = self.cell(c)?.site_id?;
        self.site(sid)
    }

    pub fn portal_spawn_for_entry(from_dir: CardinalDir) -> (i32, i32) {
        match from_dir {
            CardinalDir::North => (23, 3),
            CardinalDir::South => (23, 43),
            CardinalDir::West => (3, 23),
            CardinalDir::East => (43, 23),
        }
    }

    pub fn generate(seed: u64, reg: &ContentRegistry) -> Result<Self, String> {
        let wg = &reg.worldgen;
        let width = wg.world.macro_width;
        let height = wg.world.macro_height;
        let chunk_size = wg.world.chunk_size;
        let village_count = wg.world.village_count;
        let dungeon_count = wg.world.dungeon_count;
        let min_spacing = wg.world.min_site_spacing.max(2);
        let mut rng = ChaCha8Rng::seed_from_u64(splitmix64(seed ^ 0xA11CE_5EED));

        // 1. Deterministic coarse terrain field
        let mut cells = Vec::with_capacity((width * height) as usize);
        let phase_x = rng.gen_range(0..1000) as f32;
        let phase_y = rng.gen_range(0..1000) as f32;
        for y in 0..height {
            for x in 0..width {
                let fx = x as f32 + phase_x;
                let fy = y as f32 + phase_y;
                let n1 = (fx * 0.62).sin() * (fy * 0.54).cos();
                let n2 = ((fx + fy) * 0.37).sin() * 0.5;
                let hval = (n1 + n2 + 1.5) / 3.0; // ~0..1
                let mval = ((fx * 0.41).cos() - (fy * 0.49).sin() + 2.0) / 4.0;
                let terrain = if hval > 0.66 {
                    MacroTerrain::Hills
                } else if mval < 0.30 && hval < 0.46 {
                    MacroTerrain::Marsh
                } else if mval > 0.52 {
                    MacroTerrain::Forest
                } else {
                    MacroTerrain::Meadow
                };
                let elevation = (hval * 10.0).round().clamp(0.0, 9.0) as u8;
                cells.push(MacroCell {
                    coord: MacroCoord::new(x, y),
                    terrain,
                    elevation,
                    road_mask: 0,
                    site_id: None,
                    danger_band: 1,
                    discovered: false,
                    visited: false,
                    cell_seed: derive_cell_seed(seed, x, y),
                });
            }
        }

        let mut world = Self {
            seed,
            width,
            height,
            chunk_size,
            current_cell: MacroCoord::new(1, height / 2),
            starting_site_id: 0,
            cells,
            sites: Vec::new(),
        };

        // 2. Site placement: Starting village + other villages + dungeons
        let mut occupied: Vec<MacroCoord> = Vec::new();
        let mut used_village_names = BTreeSet::new();
        let mut used_dungeon_names = BTreeSet::new();
        let mut used_elders = BTreeSet::new();
        let mut used_smiths = BTreeSet::new();
        let mut used_wardens = BTreeSet::new();
        let mut used_relics = BTreeSet::new();

        let start_x = rng.gen_range(1..=(width / 3).max(1));
        let start_y = rng.gen_range((height / 3).max(1)..=(2 * height / 3).min(height - 2));
        let start_coord = MacroCoord::new(start_x, start_y);
        if let Some(c) = world.cell_mut(start_coord) {
            c.terrain = MacroTerrain::Meadow;
            c.danger_band = 1;
        }
        world.current_cell = start_coord;
        occupied.push(start_coord);

        let pick_unique_pair = |rng: &mut ChaCha8Rng,
                                a: &[String],
                                b: &[String],
                                joiner: &str,
                                used: &mut BTreeSet<String>|
         -> String {
            for require_unique_first in [true, false] {
                for _ in 0..64 {
                    let pa = &a[rng.gen_range(0..a.len())];
                    if require_unique_first
                        && used.iter().any(|u| u.starts_with(pa.as_str()))
                    {
                        continue;
                    }
                    let pb = &b[rng.gen_range(0..b.len())];
                    let cand = format!("{pa}{joiner}{pb}");
                    if used.insert(cand.clone()) {
                        return cand;
                    }
                }
            }
            let fallback = format!("{}{joiner}{} {}", a[0], b[0], used.len() + 1);
            used.insert(fallback.clone());
            fallback
        };

        let pick_unique_single =
            |rng: &mut ChaCha8Rng, list: &[String], used: &mut BTreeSet<String>| -> String {
                for _ in 0..48 {
                    let cand = list[rng.gen_range(0..list.len())].clone();
                    if used.insert(cand.clone()) {
                        return cand;
                    }
                }
                let cand = format!("{} {}", list[0], used.len() + 1);
                used.insert(cand.clone());
                cand
            };

        let pick_coord = |rng: &mut ChaCha8Rng,
                          occupied: &[MacroCoord],
                          min_d: i32,
                          prefer_near: Option<MacroCoord>,
                          max_dist: i32|
         -> MacroCoord {
            for spacing in (2..=min_d).rev() {
                for _ in 0..160 {
                    let x = rng.gen_range(1..(width - 1));
                    let y = rng.gen_range(1..(height - 1));
                    let c = MacroCoord::new(x, y);
                    if occupied.iter().any(|o| o.manhattan(c) < spacing) {
                        continue;
                    }
                    if let Some(near) = prefer_near {
                        let d = c.manhattan(near);
                        if d < 2 || d > max_dist {
                            continue;
                        }
                    }
                    return c;
                }
            }
            // Deterministic fallback scan
            for y in 1..(height - 1) {
                for x in 1..(width - 1) {
                    let c = MacroCoord::new(x, y);
                    if !occupied.contains(&c) {
                        return c;
                    }
                }
            }
            MacroCoord::new(1, 1)
        };

        // Starting Village (Site 0)
        {
            let v_style = &wg.village_styles[rng.gen_range(0..wg.village_styles.len())];
            let name = pick_unique_pair(
                &mut rng,
                &wg.naming.village_prefixes,
                &wg.naming.village_suffixes,
                "",
                &mut used_village_names,
            );
            let elder = pick_unique_single(&mut rng, &wg.naming.elder_names, &mut used_elders);
            let smith = pick_unique_single(&mut rng, &wg.naming.smith_names, &mut used_smiths);
            let warden = pick_unique_single(&mut rng, &wg.naming.warden_names, &mut used_wardens);
            world.sites.push(WorldSite {
                id: 0,
                kind: SiteKind::Village,
                name,
                coord: start_coord,
                danger_band: 1,
                style_id: v_style.id.clone(),
                is_starting_site: true,
                elder_name: elder,
                smith_name: smith,
                warden_name: warden,
                relic_name: None,
                relic_quest_tag: None,
                boss_title: None,
                boss_defeated: false,
            });
            if let Some(c) = world.cell_mut(start_coord) {
                c.site_id = Some(0);
            }
        }

        // Additional Villages
        for vi in 1..village_count {
            let sid = world.sites.len() as u32;
            let coord = pick_coord(&mut rng, &occupied, min_spacing, None, width + height);
            occupied.push(coord);
            let v_style = &wg.village_styles[(vi + rng.gen_range(0..wg.village_styles.len())) % wg.village_styles.len()];
            let name = pick_unique_pair(
                &mut rng,
                &wg.naming.village_prefixes,
                &wg.naming.village_suffixes,
                "",
                &mut used_village_names,
            );
            let elder = pick_unique_single(&mut rng, &wg.naming.elder_names, &mut used_elders);
            let smith = pick_unique_single(&mut rng, &wg.naming.smith_names, &mut used_smiths);
            let warden = pick_unique_single(&mut rng, &wg.naming.warden_names, &mut used_wardens);
            let band = if vi == 1 { 1 } else { 2 };
            if let Some(c) = world.cell_mut(coord) {
                c.site_id = Some(sid);
                c.danger_band = band;
                if c.terrain == MacroTerrain::Marsh {
                    c.terrain = MacroTerrain::Meadow;
                }
            }
            world.sites.push(WorldSite {
                id: sid,
                kind: SiteKind::Village,
                name,
                coord,
                danger_band: band,
                style_id: v_style.id.clone(),
                is_starting_site: false,
                elder_name: elder,
                smith_name: smith,
                warden_name: warden,
                relic_name: None,
                relic_quest_tag: None,
                boss_title: None,
                boss_defeated: false,
            });
        }

        // Dungeons (Band 1 near start, Band 2 mid, Band 3 frontier)
        for di in 0..dungeon_count {
            let sid = world.sites.len() as u32;
            let (near, max_d, band) = match di {
                0 => (Some(start_coord), 5, 1u8),
                1 => (None, width + height, 2u8),
                _ => (None, width + height, 3u8),
            };
            let coord = pick_coord(&mut rng, &occupied, min_spacing, near, max_d);
            occupied.push(coord);
            let d_style = &wg.dungeon_styles[(di + rng.gen_range(0..wg.dungeon_styles.len())) % wg.dungeon_styles.len()];
            let name = pick_unique_pair(
                &mut rng,
                &wg.naming.dungeon_adjectives,
                &wg.naming.dungeon_nouns,
                " ",
                &mut used_dungeon_names,
            );
            let relic = pick_unique_pair(
                &mut rng,
                &wg.naming.relic_adjectives,
                &wg.naming.relic_nouns,
                "-",
                &mut used_relics,
            );
            let boss_title = match band {
                1 => "Bandit Captain",
                2 => "Warlord Captain",
                _ => "Ironclad Hill Ogre",
            };
            if let Some(c) = world.cell_mut(coord) {
                c.site_id = Some(sid);
                c.danger_band = band;
            }
            world.sites.push(WorldSite {
                id: sid,
                kind: SiteKind::Dungeon,
                name,
                coord,
                danger_band: band,
                style_id: d_style.id.clone(),
                is_starting_site: false,
                elder_name: String::new(),
                smith_name: String::new(),
                warden_name: String::new(),
                relic_name: Some(relic),
                relic_quest_tag: Some(format!("world_relic_{sid}")),
                boss_title: Some(boss_title.to_string()),
                boss_defeated: false,
            });
        }

        // 3. Assign danger bands across wilderness cells by distance from starting village
        for cell in &mut world.cells {
            if cell.site_id.is_none() {
                let d = cell.coord.manhattan(start_coord);
                cell.danger_band = if d <= 3 {
                    1
                } else if d <= 6 {
                    2
                } else {
                    3
                };
            }
        }

        // 4. Connect all sites via Prim MST + 1 loop road using deterministic A*
        let mut connected: BTreeSet<u32> = BTreeSet::new();
        let mut remaining: BTreeSet<u32> = world.sites.iter().map(|s| s.id).collect();
        if let Some(&first) = remaining.iter().next() {
            remaining.remove(&first);
            connected.insert(first);
        }
        while !remaining.is_empty() {
            let mut best: Option<(i32, u32, u32)> = None;
            for &cid in &connected {
                let c_coord = world.site(cid).unwrap().coord;
                for &rid in &remaining {
                    let r_coord = world.site(rid).unwrap().coord;
                    let d = c_coord.manhattan(r_coord);
                    if best.is_none_or(|(bd, bc, br)| (d, cid, rid) < (bd, bc, br)) {
                        best = Some((d, cid, rid));
                    }
                }
            }
            let (_, from_id, to_id) = best.unwrap();
            let from_c = world.site(from_id).unwrap().coord;
            let to_c = world.site(to_id).unwrap().coord;
            world.carve_road(from_c, to_c);
            remaining.remove(&to_id);
            connected.insert(to_id);
        }

        // Extra loop road between the two farthest villages for richer frontier navigation
        let village_ids: Vec<u32> = world
            .sites
            .iter()
            .filter(|s| s.kind == SiteKind::Village)
            .map(|s| s.id)
            .collect();
        if village_ids.len() >= 2 {
            let a = world.site(village_ids[0]).unwrap().coord;
            let b = world.site(village_ids[village_ids.len() - 1]).unwrap().coord;
            world.carve_road(a, b);
        }

        // 5. Discover all named sites + starting village neighborhood
        let site_coords: Vec<MacroCoord> = world.sites.iter().map(|s| s.coord).collect();
        for coord in site_coords {
            if let Some(c) = world.cell_mut(coord) {
                c.discovered = true;
            }
        }
        for c in &mut world.cells {
            if c.road_mask != 0 && c.coord.manhattan(start_coord) <= 2 {
                c.discovered = true;
            }
        }
        if let Some(sc) = world.cell_mut(start_coord) {
            sc.discovered = true;
            sc.visited = true;
        }
        for dir in CardinalDir::ALL {
            let nb = start_coord.step(dir);
            if let Some(nc) = world.cell_mut(nb) {
                nc.discovered = true;
            }
        }

        Ok(world)
    }

    fn carve_road(&mut self, from: MacroCoord, to: MacroCoord) {
        let Some(path) = self.find_macro_path(from, to) else {
            return;
        };
        for pair in path.windows(2) {
            let a = pair[0];
            let b = pair[1];
            let Some(dir) = CardinalDir::from_delta(b.x - a.x, b.y - a.y) else {
                continue;
            };
            if let Some(ca) = self.cell_mut(a) {
                ca.add_road(dir);
            }
            if let Some(cb) = self.cell_mut(b) {
                cb.add_road(dir.opposite());
            }
        }
    }

    pub fn find_macro_path(&self, from: MacroCoord, to: MacroCoord) -> Option<Vec<MacroCoord>> {
        if !self.in_bounds(from) || !self.in_bounds(to) {
            return None;
        }
        let mut open = BinaryHeap::new();
        let mut came_from: BTreeMap<MacroCoord, MacroCoord> = BTreeMap::new();
        let mut g_score: BTreeMap<MacroCoord, i32> = BTreeMap::new();

        g_score.insert(from, 0);
        open.push(AStarNode {
            cost: 0,
            est: from.manhattan(to),
            coord: from,
        });

        while let Some(cur) = open.pop() {
            if cur.coord == to {
                let mut path = vec![to];
                let mut step = to;
                while let Some(&prev) = came_from.get(&step) {
                    path.push(prev);
                    step = prev;
                }
                path.reverse();
                return Some(path);
            }
            let best_g = g_score.get(&cur.coord).copied().unwrap_or(i32::MAX);
            if cur.cost > best_g {
                continue;
            }
            for dir in CardinalDir::ALL {
                let next = cur.coord.step(dir);
                let Some(nc) = self.cell(next) else {
                    continue;
                };
                let step_cost = if nc.road_mask != 0 {
                    1
                } else {
                    match nc.terrain {
                        MacroTerrain::Meadow => 2,
                        MacroTerrain::Forest => 3,
                        MacroTerrain::Hills => 4,
                        MacroTerrain::Marsh => 5,
                    }
                };
                let tent_g = cur.cost + step_cost;
                if tent_g < g_score.get(&next).copied().unwrap_or(i32::MAX) {
                    came_from.insert(next, cur.coord);
                    g_score.insert(next, tent_g);
                    open.push(AStarNode {
                        cost: tent_g,
                        est: tent_g + next.manhattan(to),
                        coord: next,
                    });
                }
            }
        }
        None
    }

    pub fn nearby_site_summary(&self, site_id: u32) -> String {
        let Some(src) = self.site(site_id) else {
            return String::new();
        };
        let mut others: Vec<&WorldSite> = self.sites.iter().filter(|s| s.id != site_id).collect();
        others.sort_by_key(|s| (src.coord.manhattan(s.coord), s.id));
        others
            .into_iter()
            .take(3)
            .map(|s| format!("{} ({})", s.name, compass_direction(src.coord, s.coord)))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn fill_template(tmpl: &str, vars: &[(&str, &str)]) -> String {
    let mut out = tmpl.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

/// Generates procedural quests and per-village NPC dialogues referencing the world's generated names.
pub fn generate_world_quests_and_dialogues(
    world: &WorldMap,
    reg: &ContentRegistry,
) -> (BTreeMap<String, QuestDef>, BTreeMap<String, DialogueDef>) {
    let mut quests = BTreeMap::new();
    let mut dialogues = BTreeMap::new();
    let dt = &reg.worldgen.dialogue_templates;

    let villages: Vec<&WorldSite> = world
        .sites
        .iter()
        .filter(|s| s.kind == SiteKind::Village)
        .collect();
    let dungeons: Vec<&WorldSite> = world
        .sites
        .iter()
        .filter(|s| s.kind == SiteKind::Dungeon)
        .collect();

    if villages.is_empty() || dungeons.is_empty() {
        return (quests, dialogues);
    }

    let find_tmpl = |kind: &str| {
        reg.worldgen
            .quest_templates
            .iter()
            .find(|t| t.kind == kind)
            .or_else(|| reg.worldgen.quest_templates.first())
            .expect("worldgen.toml has quest templates")
    };

    let fetch_tmpl = find_tmpl("FetchRelic");
    let dispatch_tmpl = find_tmpl("DeliverParcel");
    let boss_tmpl = find_tmpl("ClearBoss");

    let start_v = villages[0];
    let mut nearest_dungeons = dungeons.clone();
    nearest_dungeons.sort_by_key(|d| (start_v.coord.manhattan(d.coord), d.id));
    let first_d = nearest_dungeons[0];

    // Track per-village quest attachments for dialogue wiring
    let mut elder_quest: BTreeMap<u32, String> = BTreeMap::new();
    let mut warden_quest: BTreeMap<u32, String> = BTreeMap::new();
    let mut dispatch_target_quests: BTreeMap<u32, Vec<String>> = BTreeMap::new();

    // 1. Starting Village Elder -> FetchRelic from nearest Dungeon
    if let Some(relic_tag) = &first_d.relic_quest_tag {
        let qid = format!("wq_relic_{}_{}", start_v.id, first_d.id);
        let relic_name = first_d.relic_name.as_deref().unwrap_or("Sun-Relic");
        let dir = compass_direction(start_v.coord, first_d.coord);
        let reward = fetch_tmpl.reward_item_ids[0].clone();
        let vars = [
            ("village", start_v.name.as_str()),
            ("dungeon", first_d.name.as_str()),
            ("elder", start_v.elder_name.as_str()),
            ("relic", relic_name),
            ("direction", dir),
        ];
        quests.insert(
            qid.clone(),
            QuestDef {
                id: qid.clone(),
                title: fill_template(&fetch_tmpl.title_template, &vars),
                giver_role: "npc_elder".to_string(),
                target_item_id: fetch_tmpl.target_item_id.clone(),
                reward_item_id: reward,
                summary_active: fill_template(&fetch_tmpl.summary_active_template, &vars),
                summary_ready: fill_template(&fetch_tmpl.summary_ready_template, &vars),
                summary_completed: fill_template(&fetch_tmpl.summary_completed_template, &vars),
                objective: Some(QuestObjective::FetchTaggedItem {
                    quest_tag: relic_tag.clone(),
                }),
                source_site_id: Some(start_v.id),
                target_site_id: Some(first_d.id),
            },
        );
        elder_quest.insert(start_v.id, qid);
    }

    // 2. Starting Village Warden -> DeliverParcel (talk to second Village's Elder)
    if villages.len() >= 2 {
        let target_v = villages[1];
        let qid = format!("wq_dispatch_{}_{}", start_v.id, target_v.id);
        let dir = compass_direction(start_v.coord, target_v.coord);
        let reward = dispatch_tmpl.reward_item_ids[0].clone();
        let vars = [
            ("village", start_v.name.as_str()),
            ("target_village", target_v.name.as_str()),
            ("target_elder", target_v.elder_name.as_str()),
            ("warden", start_v.warden_name.as_str()),
            ("direction", dir),
        ];
        quests.insert(
            qid.clone(),
            QuestDef {
                id: qid.clone(),
                title: fill_template(&dispatch_tmpl.title_template, &vars),
                giver_role: "npc_warden".to_string(),
                target_item_id: dispatch_tmpl.target_item_id.clone(),
                reward_item_id: reward,
                summary_active: fill_template(&dispatch_tmpl.summary_active_template, &vars),
                summary_ready: fill_template(&dispatch_tmpl.summary_ready_template, &vars),
                summary_completed: fill_template(&dispatch_tmpl.summary_completed_template, &vars),
                objective: Some(QuestObjective::TalkToSiteNpc {
                    site_id: target_v.id,
                    npc_role: "npc_elder".to_string(),
                }),
                source_site_id: Some(start_v.id),
                target_site_id: Some(target_v.id),
            },
        );
        warden_quest.insert(start_v.id, qid.clone());
        dispatch_target_quests
            .entry(target_v.id)
            .or_default()
            .push(qid);
    }

    // 3. Second Village Elder -> ClearBoss of Dungeon 1 (or fallback dungeon)
    if villages.len() >= 2 {
        let v2 = villages[1];
        let d2 = nearest_dungeons.get(1).copied().unwrap_or(first_d);
        let qid = format!("wq_boss_{}_{}", v2.id, d2.id);
        let dir = compass_direction(v2.coord, d2.coord);
        let boss_title = d2.boss_title.as_deref().unwrap_or("Commander");
        let reward = boss_tmpl.reward_item_ids[0].clone();
        let vars = [
            ("village", v2.name.as_str()),
            ("dungeon", d2.name.as_str()),
            ("elder", v2.elder_name.as_str()),
            ("boss_title", boss_title),
            ("direction", dir),
        ];
        quests.insert(
            qid.clone(),
            QuestDef {
                id: qid.clone(),
                title: fill_template(&boss_tmpl.title_template, &vars),
                giver_role: "npc_elder".to_string(),
                target_item_id: boss_tmpl.target_item_id.clone(),
                reward_item_id: reward,
                summary_active: fill_template(&boss_tmpl.summary_active_template, &vars),
                summary_ready: fill_template(&boss_tmpl.summary_ready_template, &vars),
                summary_completed: fill_template(&boss_tmpl.summary_completed_template, &vars),
                objective: Some(QuestObjective::ClearSiteBoss { site_id: d2.id }),
                source_site_id: Some(v2.id),
                target_site_id: Some(d2.id),
            },
        );
        elder_quest.insert(v2.id, qid);
    }

    // 4. Third Village Elder -> FetchRelic of Dungeon 2
    if villages.len() >= 3 {
        let v3 = villages[2];
        let d3 = nearest_dungeons
            .get(2)
            .copied()
            .unwrap_or(nearest_dungeons[nearest_dungeons.len() - 1]);
        if let Some(relic_tag) = &d3.relic_quest_tag {
            let qid = format!("wq_relic_{}_{}", v3.id, d3.id);
            let relic_name = d3.relic_name.as_deref().unwrap_or("Sun-Relic");
            let dir = compass_direction(v3.coord, d3.coord);
            let reward = fetch_tmpl.reward_item_ids[1 % fetch_tmpl.reward_item_ids.len()].clone();
            let vars = [
                ("village", v3.name.as_str()),
                ("dungeon", d3.name.as_str()),
                ("elder", v3.elder_name.as_str()),
                ("relic", relic_name),
                ("direction", dir),
            ];
            quests.insert(
                qid.clone(),
                QuestDef {
                    id: qid.clone(),
                    title: fill_template(&fetch_tmpl.title_template, &vars),
                    giver_role: "npc_elder".to_string(),
                    target_item_id: fetch_tmpl.target_item_id.clone(),
                    reward_item_id: reward,
                    summary_active: fill_template(&fetch_tmpl.summary_active_template, &vars),
                    summary_ready: fill_template(&fetch_tmpl.summary_ready_template, &vars),
                    summary_completed: fill_template(&fetch_tmpl.summary_completed_template, &vars),
                    objective: Some(QuestObjective::FetchTaggedItem {
                        quest_tag: relic_tag.clone(),
                    }),
                    source_site_id: Some(v3.id),
                    target_site_id: Some(d3.id),
                },
            );
            elder_quest.insert(v3.id, qid);
        }
    }

    // Generate procedural dialogues for every village's Elder, Smith, and Warden
    for v in &villages {
        let nearby = world.nearby_site_summary(v.id);
        let other_v = villages
            .iter()
            .find(|ov| ov.id != v.id)
            .copied()
            .unwrap_or(v);
        let mut sorted_d = dungeons.clone();
        sorted_d.sort_by_key(|d| (v.coord.manhattan(d.coord), d.id));
        let local_d = sorted_d[0];
        let local_dir = compass_direction(v.coord, local_d.coord);

        // --- ELDER ---
        let mut elder_nodes = Vec::new();
        if let Some(dispatch_ids) = dispatch_target_quests.get(&v.id) {
            for dqid in dispatch_ids {
                if let Some(dq) = quests.get(dqid) {
                    let src_name = dq
                        .source_site_id
                        .and_then(|sid| world.site(sid))
                        .map(|s| s.name.as_str())
                        .unwrap_or("the frontier");
                    elder_nodes.push(DialogueNodeDef {
                        id: format!("dispatch_turn_in_{dqid}"),
                        text: fill_template(
                            &dt.elder_dispatch_turn_in,
                            &[("village", src_name), ("target_village", v.name.as_str())],
                        ),
                        entry_condition: Some(DialogueCondition::QuestStatus {
                            quest_id: dqid.clone(),
                            status: QuestStatus::Active,
                        }),
                        choices: vec![
                            DialogueChoiceDef {
                                id: format!("complete_{dqid}"),
                                label: format!("Here is the dispatch from {src_name}."),
                                next_node: Some("healed_note".to_string()),
                                condition: None,
                                effect: Some(DialogueEffect::CompleteQuest {
                                    quest_id: dqid.clone(),
                                }),
                                skill_check: None,
                            },
                            DialogueChoiceDef {
                                id: "bye_dispatch".to_string(),
                                label: "I will speak with you more shortly.".to_string(),
                                next_node: None,
                                condition: None,
                                effect: None,
                                skill_check: None,
                            },
                        ],
                    });
                }
            }
        }

        if let Some(qid) = elder_quest.get(&v.id) {
            let q = quests.get(qid).unwrap();
            let t_site = q
                .target_site_id
                .and_then(|sid| world.site(sid))
                .unwrap_or(local_d);
            let t_dir = compass_direction(v.coord, t_site.coord);
            let relic_name = t_site.relic_name.as_deref().unwrap_or("Sun-Relic");
            let boss_title = t_site.boss_title.as_deref().unwrap_or("Commander");
            let vars = [
                ("village", v.name.as_str()),
                ("dungeon", t_site.name.as_str()),
                ("elder", v.elder_name.as_str()),
                ("relic", relic_name),
                ("boss_title", boss_title),
                ("direction", t_dir),
                ("nearby_sites", nearby.as_str()),
            ];
            let is_boss = matches!(q.objective, Some(QuestObjective::ClearSiteBoss { .. }));
            if is_boss {
                elder_nodes.push(DialogueNodeDef {
                    id: "turn_in".to_string(),
                    text: fill_template(&dt.elder_boss_turn_in, &vars),
                    entry_condition: Some(DialogueCondition::BossDefeatedAndQuestNotCompleted {
                        quest_id: qid.clone(),
                        target_site_id: t_site.id,
                    }),
                    choices: vec![DialogueChoiceDef {
                        id: "complete_elder_q".to_string(),
                        label: format!("The {boss_title} of {} is slain.", t_site.name),
                        next_node: Some("completed_thanks".to_string()),
                        condition: None,
                        effect: Some(DialogueEffect::CompleteQuest {
                            quest_id: qid.clone(),
                        }),
                        skill_check: None,
                    }],
                });
            } else {
                let tag = match &q.objective {
                    Some(QuestObjective::FetchTaggedItem { quest_tag }) => quest_tag.clone(),
                    _ => String::new(),
                };
                elder_nodes.push(DialogueNodeDef {
                    id: "turn_in".to_string(),
                    text: fill_template(&dt.elder_turn_in, &vars),
                    entry_condition: Some(DialogueCondition::HasQuestTagAndNotCompleted {
                        quest_id: qid.clone(),
                        quest_tag: tag,
                    }),
                    choices: vec![DialogueChoiceDef {
                        id: "complete_elder_q".to_string(),
                        label: format!("Here is the {relic_name} from {}.", t_site.name),
                        next_node: Some("completed_thanks".to_string()),
                        condition: None,
                        effect: Some(DialogueEffect::CompleteQuest {
                            quest_id: qid.clone(),
                        }),
                        skill_check: None,
                    }],
                });
            }
            elder_nodes.push(DialogueNodeDef {
                id: "completed_thanks".to_string(),
                text: fill_template(&dt.elder_completed, &vars),
                entry_condition: Some(DialogueCondition::QuestStatus {
                    quest_id: qid.clone(),
                    status: QuestStatus::Completed,
                }),
                choices: vec![
                    DialogueChoiceDef {
                        id: "elder_heal_post".to_string(),
                        label: "Tend my wounds, Elder.".to_string(),
                        next_node: Some("healed_note".to_string()),
                        condition: None,
                        effect: Some(DialogueEffect::HealPlayer),
                        skill_check: None,
                    },
                    DialogueChoiceDef {
                        id: "bye_post".to_string(),
                        label: format!("Stay safe in {}.", v.name),
                        next_node: None,
                        condition: None,
                        effect: None,
                        skill_check: None,
                    },
                ],
            });
            elder_nodes.push(DialogueNodeDef {
                id: "active_check".to_string(),
                text: fill_template(
                    if is_boss {
                        &dt.elder_boss_active
                    } else {
                        &dt.elder_active
                    },
                    &vars,
                ),
                entry_condition: Some(DialogueCondition::QuestStatus {
                    quest_id: qid.clone(),
                    status: QuestStatus::Active,
                }),
                choices: vec![
                    DialogueChoiceDef {
                        id: "elder_heal_active".to_string(),
                        label: "Tend my wounds before I head back out.".to_string(),
                        next_node: Some("healed_note".to_string()),
                        condition: None,
                        effect: Some(DialogueEffect::HealPlayer),
                        skill_check: None,
                    },
                    DialogueChoiceDef {
                        id: "bye_active".to_string(),
                        label: format!("Heading {t_dir} toward {}.", t_site.name),
                        next_node: None,
                        condition: None,
                        effect: None,
                        skill_check: None,
                    },
                ],
            });
            elder_nodes.push(DialogueNodeDef {
                id: "intro".to_string(),
                text: fill_template(
                    if is_boss {
                        &dt.elder_boss_intro
                    } else {
                        &dt.elder_intro
                    },
                    &vars,
                ),
                entry_condition: None,
                choices: vec![
                    DialogueChoiceDef {
                        id: "accept_quest".to_string(),
                        label: if is_boss {
                            format!("I will purge {}.", t_site.name)
                        } else {
                            format!("I'll retrieve the {relic_name}.")
                        },
                        next_node: Some("accepted".to_string()),
                        condition: None,
                        effect: Some(DialogueEffect::AcceptQuest {
                            quest_id: qid.clone(),
                        }),
                        skill_check: None,
                    },
                    DialogueChoiceDef {
                        id: "decline".to_string(),
                        label: format!("I need to look around {} first.", v.name),
                        next_node: None,
                        condition: None,
                        effect: None,
                        skill_check: None,
                    },
                ],
            });
            elder_nodes.push(DialogueNodeDef {
                id: "accepted".to_string(),
                text: format!(
                    "Open your map [M] and follow the road {t_dir} to {}. Return to {} when it is done.",
                    t_site.name, v.name
                ),
                entry_condition: None,
                choices: vec![DialogueChoiceDef {
                    id: "accepted_bye".to_string(),
                    label: "I leave at once.".to_string(),
                    next_node: None,
                    condition: None,
                    effect: None,
                    skill_check: None,
                }],
            });
        } else {
            elder_nodes.push(DialogueNodeDef {
                id: "intro".to_string(),
                text: fill_template(
                    &dt.elder_completed,
                    &[("village", v.name.as_str()), ("nearby_sites", nearby.as_str())],
                ),
                entry_condition: None,
                choices: vec![
                    DialogueChoiceDef {
                        id: "elder_heal_free".to_string(),
                        label: "Tend my wounds, Elder.".to_string(),
                        next_node: Some("healed_note".to_string()),
                        condition: None,
                        effect: Some(DialogueEffect::HealPlayer),
                        skill_check: None,
                    },
                    DialogueChoiceDef {
                        id: "bye_free".to_string(),
                        label: "Farewell.".to_string(),
                        next_node: None,
                        condition: None,
                        effect: None,
                        skill_check: None,
                    },
                ],
            });
        }
        elder_nodes.push(DialogueNodeDef {
            id: "healed_note".to_string(),
            text: format!("Clean linen and warm willow-bark. Safe travels from {}.", v.name),
            entry_condition: None,
            choices: vec![DialogueChoiceDef {
                id: "healed_bye".to_string(),
                label: "Thank you, Elder.".to_string(),
                next_node: None,
                condition: None,
                effect: None,
                skill_check: None,
            }],
        });

        dialogues.insert(
            format!("world_npc_{}_npc_elder", v.id),
            DialogueDef {
                id: format!("world_npc_{}_npc_elder", v.id),
                speaker_title: format!("Elder {} - {} Reeve", v.elder_name, v.name),
                on_open_flag: None,
                hail_bark: None,
                heal_message: None,
                heal_full_message: None,
                nodes: elder_nodes,
            },
        );

        // --- SMITH ---
        let s_vars = [
            ("village", v.name.as_str()),
            ("dungeon", local_d.name.as_str()),
            ("direction", local_dir),
            ("nearby_sites", nearby.as_str()),
        ];
        dialogues.insert(
            format!("world_npc_{}_npc_smith", v.id),
            DialogueDef {
                id: format!("world_npc_{}_npc_smith", v.id),
                speaker_title: format!("{} - {} Blacksmith", v.smith_name, v.name),
                on_open_flag: None,
                hail_bark: None,
                heal_message: None,
                heal_full_message: None,
                nodes: vec![
                    DialogueNodeDef {
                        id: "smith_intro".to_string(),
                        text: fill_template(&dt.smith_intro, &s_vars),
                        entry_condition: None,
                        choices: vec![
                            DialogueChoiceDef {
                                id: "ask_tips".to_string(),
                                label: format!("Any tips for fighting inside {}?", local_d.name),
                                next_node: Some("smith_tips".to_string()),
                                condition: None,
                                effect: None,
                                skill_check: None,
                            },
                            DialogueChoiceDef {
                                id: "ask_roads".to_string(),
                                label: "What lies along the roads from here?".to_string(),
                                next_node: Some("smith_roads".to_string()),
                                condition: None,
                                effect: None,
                                skill_check: None,
                            },
                            DialogueChoiceDef {
                                id: "smith_bye".to_string(),
                                label: "Keep the forge hot.".to_string(),
                                next_node: None,
                                condition: None,
                                effect: None,
                                skill_check: None,
                            },
                        ],
                    },
                    DialogueNodeDef {
                        id: "smith_tips".to_string(),
                        text: fill_template(&dt.smith_tips, &s_vars),
                        entry_condition: None,
                        choices: vec![DialogueChoiceDef {
                            id: "smith_tips_bye".to_string(),
                            label: "Solid advice.".to_string(),
                            next_node: None,
                            condition: None,
                            effect: None,
                            skill_check: None,
                        }],
                    },
                    DialogueNodeDef {
                        id: "smith_roads".to_string(),
                        text: fill_template(&dt.smith_roads, &s_vars),
                        entry_condition: None,
                        choices: vec![DialogueChoiceDef {
                            id: "smith_roads_bye".to_string(),
                            label: "Thanks.".to_string(),
                            next_node: None,
                            condition: None,
                            effect: None,
                            skill_check: None,
                        }],
                    },
                ],
            },
        );

        // --- WARDEN ---
        let mut warden_nodes = Vec::new();
        if let Some(wqid) = warden_quest.get(&v.id) {
            let wq = quests.get(wqid).unwrap();
            let tv = wq
                .target_site_id
                .and_then(|sid| world.site(sid))
                .unwrap_or(other_v);
            let w_dir = compass_direction(v.coord, tv.coord);
            let w_vars = [
                ("village", v.name.as_str()),
                ("target_village", tv.name.as_str()),
                ("target_elder", tv.elder_name.as_str()),
                ("direction", w_dir),
            ];
            warden_nodes.push(DialogueNodeDef {
                id: "warden_done".to_string(),
                text: fill_template(&dt.warden_completed, &w_vars),
                entry_condition: Some(DialogueCondition::QuestStatus {
                    quest_id: wqid.clone(),
                    status: QuestStatus::Completed,
                }),
                choices: vec![DialogueChoiceDef {
                    id: "w_done_bye".to_string(),
                    label: "Safe watches, Warden.".to_string(),
                    next_node: None,
                    condition: None,
                    effect: None,
                    skill_check: None,
                }],
            });
            warden_nodes.push(DialogueNodeDef {
                id: "warden_active".to_string(),
                text: fill_template(&dt.warden_active, &w_vars),
                entry_condition: Some(DialogueCondition::QuestStatus {
                    quest_id: wqid.clone(),
                    status: QuestStatus::Active,
                }),
                choices: vec![DialogueChoiceDef {
                    id: "w_act_bye".to_string(),
                    label: format!("Heading to {}.", tv.name),
                    next_node: None,
                    condition: None,
                    effect: None,
                    skill_check: None,
                }],
            });
            warden_nodes.push(DialogueNodeDef {
                id: "warden_intro".to_string(),
                text: fill_template(&dt.warden_intro, &w_vars),
                entry_condition: None,
                choices: vec![
                    DialogueChoiceDef {
                        id: "accept_dispatch".to_string(),
                        label: format!("I will carry word to {}.", tv.name),
                        next_node: Some("warden_active".to_string()),
                        condition: None,
                        effect: Some(DialogueEffect::AcceptQuest {
                            quest_id: wqid.clone(),
                        }),
                        skill_check: None,
                    },
                    DialogueChoiceDef {
                        id: "w_bye".to_string(),
                        label: "Maybe later.".to_string(),
                        next_node: None,
                        condition: None,
                        effect: None,
                        skill_check: None,
                    },
                ],
            });
        } else {
            let o_dir = compass_direction(v.coord, other_v.coord);
            warden_nodes.push(DialogueNodeDef {
                id: "warden_intro".to_string(),
                text: format!(
                    "Roads out of {} stay watched. {} lies to the {o_dir}, and {} lies {local_dir}. Check [M] for the full frontier map.",
                    v.name, other_v.name, local_d.name
                ),
                entry_condition: None,
                choices: vec![DialogueChoiceDef {
                    id: "w_bye".to_string(),
                    label: "Good to know.".to_string(),
                    next_node: None,
                    condition: None,
                    effect: None,
                    skill_check: None,
                }],
            });
        }
        dialogues.insert(
            format!("world_npc_{}_npc_warden", v.id),
            DialogueDef {
                id: format!("world_npc_{}_npc_warden", v.id),
                speaker_title: format!("Warden {} - {} Watch", v.warden_name, v.name),
                on_open_flag: None,
                hail_bark: None,
                heal_message: None,
                heal_full_message: None,
                nodes: warden_nodes,
            },
        );
    }

    (quests, dialogues)
}
