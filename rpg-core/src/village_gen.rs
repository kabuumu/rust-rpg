use std::collections::{BTreeMap, BTreeSet, VecDeque};

use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;

use crate::actor::{Actor, AlertState, CharacterCreationSpec, Disposition};
use crate::dungeon::{GeneratedSlice, GeneratedVillage, GroundItem};
use crate::fov::has_line_of_sight;
use crate::game::{GameState, PlaythroughTelemetry};
use crate::grid::{DoorState, Footprint, TileGrid, TileKind, TileSurface, ZoneId, ZonePortal};
use crate::items::{AccessoryKind, ContentRegistry, HitZone, RegionMeta};
use crate::model_schema::DungeonPropPlacement;
use crate::village_invariants::validate_village_invariants;
use crate::world::{CardinalDir, SubRegionBox};

const VILLAGE_SEED_SALT: u64 = 0x5649_4C4C_4147_4531;

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Rect {
    fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    fn expanded(&self, pad: i32) -> Self {
        Self {
            x: self.x - pad,
            y: self.y - pad,
            w: self.w + pad * 2,
            h: self.h + pad * 2,
        }
    }

    fn expanded_dirs(&self, left: i32, right: i32, top: i32, bottom: i32) -> Self {
        Self {
            x: self.x - left,
            y: self.y - top,
            w: self.w + left + right,
            h: self.h + top + bottom,
        }
    }

    fn overlaps(&self, other: Rect) -> bool {
        self.x < other.x + other.w
            && self.x + self.w > other.x
            && self.y < other.y + other.h
            && self.y + self.h > other.y
    }

    fn overlaps_fp(&self, fp: Footprint) -> bool {
        self.overlaps(Rect::new(fp.x, fp.y, fp.w as i32, fp.h as i32))
    }

    fn center(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
}

/// Maps local building coordinates `(u, v)` — where `v = local_h - 1` is the road-facing
/// front wall and `v = 0` is the rear wall — into world tile coordinates for any `CardinalDir`.
#[derive(Debug, Clone, Copy)]
struct BuildingTransform {
    origin_x: i32,
    origin_y: i32,
    local_w: i32,
    local_h: i32,
    facing: CardinalDir,
}

impl BuildingTransform {
    fn world_size(&self) -> (i32, i32) {
        match self.facing {
            CardinalDir::South | CardinalDir::North => (self.local_w, self.local_h),
            CardinalDir::East | CardinalDir::West => (self.local_h, self.local_w),
        }
    }

    fn world_rect(&self) -> Rect {
        let (ww, wh) = self.world_size();
        Rect::new(self.origin_x, self.origin_y, ww, wh)
    }

    fn tile(&self, u: i32, v: i32) -> (i32, i32) {
        match self.facing {
            CardinalDir::South => (self.origin_x + u, self.origin_y + v),
            CardinalDir::North => (
                self.origin_x + (self.local_w - 1 - u),
                self.origin_y + (self.local_h - 1 - v),
            ),
            CardinalDir::East => (
                self.origin_x + v,
                self.origin_y + (self.local_w - 1 - u),
            ),
            CardinalDir::West => (
                self.origin_x + (self.local_h - 1 - v),
                self.origin_y + u,
            ),
        }
    }

    fn dir(&self, du: i32, dv: i32) -> (i32, i32) {
        match self.facing {
            CardinalDir::South => (du, dv),
            CardinalDir::North => (-du, -dv),
            CardinalDir::East => (dv, -du),
            CardinalDir::West => (-dv, du),
        }
    }

    fn yaw_deg(&self, local_yaw: f32) -> f32 {
        let base = match self.facing {
            CardinalDir::South => 0.0,
            CardinalDir::North => 180.0,
            CardinalDir::East => 90.0,
            CardinalDir::West => 270.0,
        };
        (base + local_yaw).rem_euclid(360.0)
    }

    /// Maps a local 2x2 footprint `(u..=u+1, v..=v+1)` to its world-space top-left `(x, y)`.
    fn footprint_2x2(&self, u: i32, v: i32) -> Footprint {
        let pts = [
            self.tile(u, v),
            self.tile(u + 1, v),
            self.tile(u, v + 1),
            self.tile(u + 1, v + 1),
        ];
        let min_x = pts.iter().map(|p| p.0).min().unwrap();
        let min_y = pts.iter().map(|p| p.1).min().unwrap();
        Footprint::new(min_x, min_y, 2, 2)
    }

    /// Maps a local interior box `(u0..=u1, v0..=v1)` to a world-space `SubRegionBox`.
    fn sub_region(
        &self,
        u0: i32,
        v0: i32,
        u1: i32,
        v1: i32,
        name: String,
        building_id: Option<u16>,
    ) -> SubRegionBox {
        let p0 = self.tile(u0, v0);
        let p1 = self.tile(u1, v1);
        let min_x = p0.0.min(p1.0);
        let min_y = p0.1.min(p1.1);
        let max_x = p0.0.max(p1.0);
        let max_y = p0.1.max(p1.1);
        SubRegionBox {
            x: min_x,
            y: min_y,
            w: (max_x - min_x + 1) as u32,
            h: (max_y - min_y + 1) as u32,
            name,
            building_id,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BackDoorSide {
    Rear,
    Left,
    Right,
}

impl BackDoorSide {
    const ALL: [BackDoorSide; 3] = [BackDoorSide::Rear, BackDoorSide::Left, BackDoorSide::Right];

    /// Local door tiles `(u, v)` and exterior `2x2` approach top-left `(u, v)` on the 9x10 Smithy.
    fn local_door_and_approach(self, local_w: i32) -> ([(i32, i32); 2], (i32, i32)) {
        match self {
            BackDoorSide::Rear => ([(3, 0), (4, 0)], (3, -2)),
            BackDoorSide::Left => ([(0, 1), (0, 2)], (-2, 1)),
            BackDoorSide::Right => ([(local_w - 1, 1), (local_w - 1, 2)], (local_w, 1)),
        }
    }

    /// Local shadow alley rectangle `(u0, v0, u1, v1)` outside the locked backroom door.
    fn local_alley_bounds(self, local_w: i32) -> (i32, i32, i32, i32) {
        match self {
            BackDoorSide::Rear => (1, -3, local_w - 2, -1),
            BackDoorSide::Left => (-3, 0, -1, 4),
            BackDoorSide::Right => (local_w, 0, local_w + 2, 4),
        }
    }

    /// Corner for decorative chest inside backroom away from the locked backroom door.
    fn local_backroom_chest(self, local_w: i32) -> (i32, i32) {
        match self {
            BackDoorSide::Rear | BackDoorSide::Right => (1, 1),
            BackDoorSide::Left => (local_w - 2, 1),
        }
    }
}

struct PlacedBuilding {
    front_apron: Footprint,
    door_tiles: Vec<(i32, i32)>,
}

/// Generates a deterministic, invariant-verified procedural Campaign Village for `seed`.
/// Retries up to `reg.village_gen.max_attempts` times using independent deterministic RNG streams
/// without polluting `next_actor_id` or `next_item_id` on failed attempts. Never falls back to a
/// hardcoded layout.
pub fn generate_campaign_village(
    seed: u64,
    reg: &ContentRegistry,
    spec: Option<&CharacterCreationSpec>,
    next_actor_id: &mut u64,
    next_item_id: &mut u64,
) -> Result<GeneratedVillage, String> {
    let max_attempts = reg.village_gen.max_attempts.max(1);
    let mut last_err = String::from("no attempts executed");

    for attempt in 0..max_attempts {
        let attempt_seed = splitmix64(
            seed ^ (attempt as u64)
                .wrapping_add(1)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ VILLAGE_SEED_SALT,
        );
        let mut rng = ChaCha8Rng::seed_from_u64(attempt_seed);
        let mut trial_actor_id = *next_actor_id;
        let mut trial_item_id = *next_item_id;

        match try_generate_village_candidate(
            seed,
            attempt + 1,
            &mut rng,
            reg,
            spec,
            &mut trial_actor_id,
            &mut trial_item_id,
        ) {
            Ok(village) => {
                // Validate candidate through the canonical GameState invariant checker
                let candidate_state = build_validation_state(seed, &village, reg);
                match validate_village_invariants(&candidate_state, reg) {
                    Ok(()) => {
                        *next_actor_id = trial_actor_id;
                        *next_item_id = trial_item_id;
                        return Ok(village);
                    }
                    Err(err) => {
                        last_err = format!("attempt {} failed invariants: {err}", attempt + 1);
                    }
                }
            }
            Err(err) => {
                last_err = format!("attempt {} generation failed: {err}", attempt + 1);
            }
        }
    }

    Err(format!(
        "Failed to generate valid procedural campaign village for seed {seed} after {max_attempts} attempts ({last_err})"
    ))
}

fn build_validation_state(
    seed: u64,
    village: &GeneratedVillage,
    reg: &ContentRegistry,
) -> GameState {
    let total = (village.slice.grid.width * village.slice.grid.height) as usize;
    let mut state = GameState {
        seed,
        turn: 1,
        world_tick: 0,
        last_action_ticks: 0,
        next_actor_id: 1,
        next_item_id: 1,
        rng: ChaCha8Rng::seed_from_u64(seed),
        zone_id: ZoneId::Village,
        run_origin: ZoneId::Village,
        archetype_id: village.archetype_id.clone(),
        character_spec: village.character_spec.clone(),
        starting_weapons: village.starting_weapons.clone(),
        region: RegionMeta {
            region_id: reg.village_gen.region_id.clone(),
            region_name: reg.village_gen.region_name.clone(),
            danger_band: 1,
            world_x: 0,
            world_y: 0,
        },
        grid: village.slice.grid.clone(),
        visible: vec![false; total],
        explored: vec![false; total],
        actors: village.slice.actors.clone(),
        ground_items: village.slice.ground_items.clone(),
        props: village.slice.props.clone(),
        decals: BTreeMap::new(),
        tile_hazards: BTreeMap::new(),
        prop_hp: BTreeMap::new(),
        last_hazard_tick: 0,
        doors: village.doors.clone(),
        world_flags: BTreeSet::new(),
        burned_obstacle_ids: BTreeSet::new(),
        telemetry: PlaythroughTelemetry::default(),
        victory: None,
        portals: village.portals.clone(),
        sub_regions: village.sub_regions.clone(),
        sparring_yard_bounds: village.sparring_yard_bounds,
        default_spawn: village.gate_return_spawn,
        is_outdoor: true,
        cached_zones: BTreeMap::new(),
        overworld_active: false,
        overworld_location_id: reg
            .overworld
            .location_for_zone(ZoneId::Village)
            .map(|l| l.id.clone())
            .unwrap_or_default(),
        overworld_visited: BTreeSet::new(),
        overworld_travel_count: 0,
        quests: BTreeMap::new(),
        village_bounty_gold: 0,
        village_stolen_item_ids: Vec::new(),
        village_stolen_item_origins: BTreeMap::new(),
        active_dialogue: None,
        ally_order: crate::actor::AllyOrder::Follow,
        event_history: Vec::new(),
    };
    state.recompute_fov();
    state
}

#[allow(clippy::too_many_arguments)]
fn try_generate_village_candidate(
    _seed: u64,
    attempt_num: u32,
    rng: &mut ChaCha8Rng,
    reg: &ContentRegistry,
    spec: Option<&CharacterCreationSpec>,
    next_actor_id: &mut u64,
    next_item_id: &mut u64,
) -> Result<GeneratedVillage, String> {
    let cfg = &reg.village_gen;
    let w = cfg.width as i32;
    let h = cfg.height as i32;
    let mut grid = TileGrid::new(cfg.width, cfg.height, TileKind::Floor);
    let mut props: Vec<DungeonPropPlacement> = Vec::new();
    let mut next_prop_id: u32 = 1;
    let mut doors: BTreeMap<u32, DoorState> = BTreeMap::new();
    let mut sub_regions: Vec<SubRegionBox> = Vec::new();

    let push_prop_labeled = |props: &mut Vec<DungeonPropPlacement>,
                             next_prop_id: &mut u32,
                             x: i32,
                             y: i32,
                             model: &str,
                             yaw_deg: f32,
                             building_id: Option<u16>,
                             cutaway_role: Option<&str>,
                             light_radius: f32,
                             interact_label: Option<&str>| {
        let pid = *next_prop_id;
        *next_prop_id += 1;
        props.push(DungeonPropPlacement {
            id: pid,
            x,
            y,
            tile_model_id: model.to_string(),
            yaw_deg,
            palette_overrides: BTreeMap::new(),
            building_id,
            cutaway_role: cutaway_role.map(str::to_string),
            light_radius,
            distractible: false,
            distraction_noise_radius: 0,
            distraction_volume: 0,
            distraction_label: None,
            extinguishable: false,
            extinguished: false,
            hit_count: 0,
            dialogue_id: None,
            interact_label: interact_label.map(str::to_string),
            cursed_light_radius: None,
        });
    };

    let push_prop = |props: &mut Vec<DungeonPropPlacement>,
                     next_prop_id: &mut u32,
                     x: i32,
                     y: i32,
                     model: &str,
                     yaw_deg: f32,
                     building_id: Option<u16>,
                     cutaway_role: Option<&str>,
                     light_radius: f32| {
        push_prop_labeled(
            props,
            next_prop_id,
            x,
            y,
            model,
            yaw_deg,
            building_id,
            cutaway_role,
            light_radius,
            None,
        );
    };

    // Base outdoor grass + outer perimeter walls
    for y in 0..h {
        for x in 0..w {
            grid.set_surface(x, y, TileSurface::Grass);
        }
    }
    for x in 0..w {
        grid.set(x, 0, TileKind::Wall);
        grid.set(x, h - 1, TileKind::Wall);
    }
    for y in 0..h {
        grid.set(0, y, TileKind::Wall);
        grid.set(w - 1, y, TileKind::Wall);
    }

    // =========================================================================
    // 1. Ashwater River & Oakhaven Toll Bridge along northern approach
    // =========================================================================
    let gate_x = rng.gen_range(cfg.gate_x_min..=cfg.gate_x_max);
    // Flowing Ashwater River along the northern edge (y = 1..=2)
    for x in 1..(w - 1) {
        grid.set(x, 1, TileKind::Wall);
        grid.set_surface(x, 1, TileSurface::Water);
        grid.set(x, 2, TileKind::Wall);
        grid.set_surface(x, 2, TileSurface::Water);
    }
    // Stone bridge piers flanking the wide 4-tile timber bridge span
    for x in [gate_x - 2, gate_x + 3] {
        if x >= 1 && x <= w - 2 {
            grid.set(x, 1, TileKind::Wall);
            grid.set_surface(x, 1, TileSurface::KeepStone);
            grid.set(x, 2, TileKind::Wall);
            grid.set_surface(x, 2, TileSurface::KeepStone);
        }
    }
    // Wide 4-tile timber bridge deck spanning the Ashwater River (allows 2x2 defenders & player to maneuver freely)
    for y in 1..=3 {
        for x in (gate_x - 1).max(1)..=(gate_x + 2).min(w - 2) {
            grid.set(x, y, TileKind::Floor);
            grid.set_surface(x, y, TileSurface::WoodFloor);
        }
    }
    // Generous south bridgehead dirt approach (y = 4..=6)
    for y in 4..=6 {
        for x in (gate_x - 3).max(1)..=(gate_x + 4).min(w - 2) {
            grid.set(x, y, TileKind::Floor);
            grid.set_surface(x, y, TileSurface::Dirt);
        }
    }
    // Shadowed reed/willow riverbank flank west of the bridge for stealth/smoke crossing
    for y in 3..=4 {
        for x in (gate_x - 5).max(1)..=(gate_x - 2).max(1) {
            grid.set_shadow(x, y, true);
        }
    }
    push_prop(
        &mut props,
        &mut next_prop_id,
        gate_x,
        2,
        &cfg.gate_arch_model,
        0.0,
        None,
        None,
        0.0,
    );
    if gate_x + 3 <= w - 2 {
        push_prop(
            &mut props,
            &mut next_prop_id,
            gate_x + 3,
            3,
            &cfg.lamp_model,
            0.0,
            None,
            None,
            4.5,
        );
    }

    let portal_x0 = (gate_x - 1).max(1);
    let portal_x1 = (gate_x + 2).min(w - 2);
    let gate_portal = ZonePortal {
        x: portal_x0,
        y: 2,
        w: (portal_x1 - portal_x0 + 1) as u32,
        h: 2,
        target_zone: ZoneId::Dungeon,
        target_spawn: (reg.dungeon.player_spawn[0], reg.dungeon.player_spawn[1]),
        opens_overworld: true,
        label: cfg.gate_label.clone(),
    };
    let gate_return_spawn = (gate_x, 5);
    let gate_return_fp = Footprint::new(gate_return_spawn.0, gate_return_spawn.1, 2, 2);
    let gate_res_x0 = (gate_x - 4).max(1);
    let gate_res_x1 = (gate_x + 5).min(w - 2);
    let gate_reserved = Rect::new(gate_res_x0, 1, gate_res_x1 - gate_res_x0 + 1, 6);

    // Open staging pocket south of bridgehead (y = 7..=11) for Stealth, Ally Hold, or flanking
    let staging_pocket = Rect::new(
        (gate_x - 6).max(2),
        7,
        ((gate_x + 7).min(w - 3) - (gate_x - 6).max(2) + 1).max(4),
        5,
    );

    // =========================================================================
    // 2. Ashwater Bridge Approach Road Buffer, Central Cobbled Square & Wide Spine
    // =========================================================================
    let approach_buffer = rng.gen_range(cfg.approach_road_buffer_min..=cfg.approach_road_buffer_max);
    let village_perimeter_y = (6 + approach_buffer).min(h - 18);
    let lane_w = cfg.road_lane_width.max(3);

    let sq_w = rng.gen_range(cfg.square_w_min..=cfg.square_w_max);
    let sq_h = rng.gen_range(cfg.square_h_min..=cfg.square_h_max);
    let sq_x_min = 14.min((w - sq_w - 4).max(4));
    let sq_x_max = (w - 14 - sq_w).max(sq_x_min);
    let sq_y_min = (village_perimeter_y + 6).min((h - 10 - sq_h).max(village_perimeter_y + 2));
    let sq_y_max = (h - 10 - sq_h).max(sq_y_min);
    let sq_x0 = rng.gen_range(sq_x_min..=sq_x_max);
    let sq_y0 = rng.gen_range(sq_y_min..=sq_y_max);
    let square_rect = Rect::new(sq_x0, sq_y0, sq_w, sq_h);

    let mut road_tiles: BTreeSet<(i32, i32)> = BTreeSet::new();
    let mut village_road_tiles: BTreeSet<(i32, i32)> = BTreeSet::new();
    let mut spine_reserved: BTreeSet<(i32, i32)> = BTreeSet::new();

    for y in square_rect.y..(square_rect.y + square_rect.h) {
        for x in square_rect.x..(square_rect.x + square_rect.w) {
            grid.set_surface(x, y, TileSurface::Cobble);
            road_tiles.insert((x, y));
            village_road_tiles.insert((x, y));
            spine_reserved.insert((x, y));
        }
    }

    let paint_road_tile = |grid: &mut TileGrid,
                           road_tiles: &mut BTreeSet<(i32, i32)>,
                           village_road_tiles: &mut BTreeSet<(i32, i32)>,
                           x: i32,
                           y: i32| {
        if x >= 1
            && x <= w - 2
            && y >= 1
            && y <= h - 2
            && matches!(grid.get(x, y), Some(TileKind::Floor))
        {
            if grid.get_surface(x, y) == TileSurface::Grass as u8 {
                grid.set_surface(x, y, TileSurface::Dirt);
            }
            road_tiles.insert((x, y));
            if y >= village_perimeter_y {
                village_road_tiles.insert((x, y));
            }
        }
    };

    // North approach road from Ashwater Bridgehead (y=4..=6) down into Oakhaven Square.
    // Keep bridgehead (y=4..=6) spine_reserved narrow (gate_x-1..=gate_x+1) so Dren & Footpad
    // stand cleanly on the bridge flanks, then widen to full `lane_w` (4 tiles) along the approach road.
    let bend_y_min = 12.min((village_perimeter_y - lane_w - 1).max(7));
    let bend_y_max = (village_perimeter_y - lane_w - 1).max(bend_y_min);
    let bend_y = rng.gen_range(bend_y_min..=bend_y_max);
    let entry_x_min = square_rect.x + 1;
    let entry_x_max = (square_rect.x + square_rect.w - lane_w - 1).max(entry_x_min);
    let entry_x = rng.gen_range(entry_x_min..=entry_x_max);
    let leg1_x0 = (gate_x - 1).max(2);
    let leg1_x1 = (leg1_x0 + lane_w - 1).min(w - 3);

    // Bridgehead connector (y = 4..=6)
    for y in 4..=6 {
        for x in (gate_x - 1).max(1)..=(gate_x + 1).min(w - 2) {
            paint_road_tile(&mut grid, &mut road_tiles, &mut village_road_tiles, x, y);
            spine_reserved.insert((x, y));
        }
    }
    // Leg 1: south from bridgehead through staging pocket to bend_y (`lane_w` tiles wide)
    for y in 7..=(bend_y + lane_w - 1) {
        for x in leg1_x0..=leg1_x1 {
            paint_road_tile(&mut grid, &mut road_tiles, &mut village_road_tiles, x, y);
            spine_reserved.insert((x, y));
        }
    }
    // Horizontal elbow from Leg 1 to Leg 2 (`lane_w` tiles tall)
    let hx0 = leg1_x0.min(entry_x);
    let hx1 = leg1_x1.max(entry_x + lane_w - 1);
    for y in bend_y..=(bend_y + lane_w - 1) {
        for x in hx0..=hx1 {
            paint_road_tile(&mut grid, &mut road_tiles, &mut village_road_tiles, x, y);
            spine_reserved.insert((x, y));
        }
    }
    // Leg 2: south from bend_y through the village entrance into Oakhaven Square (`lane_w` tiles wide)
    let leg2_x0 = entry_x;
    let leg2_x1 = (entry_x + lane_w - 1).min(w - 3);
    for y in bend_y..=square_rect.y {
        for x in leg2_x0..=leg2_x1 {
            paint_road_tile(&mut grid, &mut road_tiles, &mut village_road_tiles, x, y);
            spine_reserved.insert((x, y));
        }
    }

    // Secondary 3-tile-wide village street branches radiating from the square (inside village perimeter)
    let branch_w = (lane_w - 1).max(3);
    let mut branch_dirs = vec![CardinalDir::West, CardinalDir::East, CardinalDir::South];
    branch_dirs.shuffle(rng);
    let num_branches = rng.gen_range(2..=3);
    for &bdir in branch_dirs.iter().take(num_branches) {
        match bdir {
            CardinalDir::West => {
                let by_max = (square_rect.y + square_rect.h - branch_w).max(square_rect.y);
                let by = rng.gen_range(square_rect.y..=by_max);
                let bx_end = rng.gen_range(4..=(square_rect.x - 3).max(4));
                for x in bx_end..square_rect.x {
                    for y in by..(by + branch_w) {
                        paint_road_tile(&mut grid, &mut road_tiles, &mut village_road_tiles, x, y);
                    }
                }
            }
            CardinalDir::East => {
                let by_max = (square_rect.y + square_rect.h - branch_w).max(square_rect.y);
                let by = rng.gen_range(square_rect.y..=by_max);
                let start_x = square_rect.x + square_rect.w;
                let bx_end = rng.gen_range((start_x + 3).min(w - 5)..=(w - 5).max(start_x));
                for x in start_x..=bx_end {
                    for y in by..(by + branch_w) {
                        paint_road_tile(&mut grid, &mut road_tiles, &mut village_road_tiles, x, y);
                    }
                }
            }
            CardinalDir::South => {
                let bx_max = (square_rect.x + square_rect.w - branch_w).max(square_rect.x + 1);
                let bx = rng.gen_range((square_rect.x + 1).min(bx_max)..=bx_max);
                let start_y = square_rect.y + square_rect.h;
                let by_end = rng.gen_range((start_y + 3).min(h - 5)..=(h - 5).max(start_y));
                for y in start_y..=by_end {
                    for x in bx..(bx + branch_w) {
                        paint_road_tile(&mut grid, &mut road_tiles, &mut village_road_tiles, x, y);
                    }
                }
            }
            CardinalDir::North => {}
        }
    }

    sub_regions.push(SubRegionBox {
        x: 1,
        y: 1,
        w: (w - 2) as u32,
        h: (village_perimeter_y - 1).max(1) as u32,
        name: "Ashwater Bridge Road".to_string(),
        building_id: None,
    });
    sub_regions.push(SubRegionBox {
        x: square_rect.x,
        y: square_rect.y,
        w: square_rect.w as u32,
        h: square_rect.h as u32,
        name: cfg.region_name.clone(),
        building_id: None,
    });

    // =========================================================================
    // 2b. Optional Militia Sparring Yard (10x10 walkable interior, 12x12 fenced exterior)
    //     Placed inside the village perimeter near the northern exit toward the bridge road.
    // =========================================================================
    let mut placed_buildings: Vec<PlacedBuilding> = Vec::new();
    let mut placed_building_rects: Vec<Rect> = Vec::new();
    let mut reserved_rects: Vec<Rect> = vec![gate_reserved, staging_pocket];
    let mut used_facings: BTreeSet<CardinalDir> = BTreeSet::new();

    let overlaps_spine = |r: Rect| -> bool {
        for y in r.y..(r.y + r.h) {
            for x in r.x..(r.x + r.w) {
                if spine_reserved.contains(&(x, y)) {
                    return true;
                }
            }
        }
        false
    };

    let yard_inner_w = cfg.sparring_yard_inner_w.max(10);
    let yard_inner_h = cfg.sparring_yard_inner_h.max(10);
    let yard_ext_w = yard_inner_w + 2;
    let yard_ext_h = yard_inner_h + 2;
    let mut yard_candidates: Vec<(i32, Rect, CardinalDir, Footprint)> = Vec::new();

    for yy in village_perimeter_y..=(h - 3 - yard_ext_h) {
        for yx in 3..=(w - 3 - yard_ext_w) {
            let ext = Rect::new(yx, yy, yard_ext_w, yard_ext_h);
            if ext.overlaps(gate_reserved)
                || ext.overlaps(staging_pocket)
                || ext.overlaps(square_rect.expanded(1))
                || overlaps_spine(ext)
            {
                continue;
            }
            // Choose the entrance side facing closest to the main village road / square
            let road_cx = (leg2_x0 + leg2_x1) / 2;
            let road_cy = square_rect.center().1;
            let yc = ext.center();
            let preferred_sides = if (road_cx - yc.0).abs() >= (road_cy - yc.1).abs() {
                if road_cx >= yc.0 {
                    [CardinalDir::East, CardinalDir::South, CardinalDir::North, CardinalDir::West]
                } else {
                    [CardinalDir::West, CardinalDir::South, CardinalDir::North, CardinalDir::East]
                }
            } else if road_cy >= yc.1 {
                [CardinalDir::South, CardinalDir::East, CardinalDir::West, CardinalDir::North]
            } else {
                [CardinalDir::North, CardinalDir::East, CardinalDir::West, CardinalDir::South]
            };
            let Some((open_side, ent_apron)) = preferred_sides.into_iter().find_map(|side| {
                let apron = match side {
                    CardinalDir::South => Footprint::new(yx + yard_ext_w / 2 - 1, yy + yard_ext_h, 2, 2),
                    CardinalDir::North => Footprint::new(yx + yard_ext_w / 2 - 1, yy - 2, 2, 2),
                    CardinalDir::East => Footprint::new(yx + yard_ext_w, yy + yard_ext_h / 2 - 1, 2, 2),
                    CardinalDir::West => Footprint::new(yx - 2, yy + yard_ext_h / 2 - 1, 2, 2),
                };
                if apron.x >= 2
                    && apron.y >= village_perimeter_y
                    && apron.x + apron.w as i32 <= w - 2
                    && apron.y + apron.h as i32 <= h - 2
                {
                    Some((side, apron))
                } else {
                    None
                }
            }) else {
                continue;
            };
            // Favor northern village edge beside the road leading out to Ashwater Bridge
            let north_dist = (yy - village_perimeter_y).abs();
            let road_dx = (yc.0 - road_cx).abs();
            let score = north_dist * 3 + road_dx * 2;
            yard_candidates.push((score, ext, open_side, ent_apron));
        }
    }
    if yard_candidates.is_empty() {
        return Err("no valid Militia Sparring Yard placement found".into());
    }
    yard_candidates.sort_by_key(|c| (c.0, c.1.x, c.1.y));
    let yard_top = yard_candidates.len().clamp(1, 16);
    let (_, yard_ext_rect, yard_open_side, yard_entrance_apron) =
        yard_candidates[rng.gen_range(0..yard_top)];
    let sparring_yard_inner = Rect::new(
        yard_ext_rect.x + 1,
        yard_ext_rect.y + 1,
        yard_inner_w,
        yard_inner_h,
    );
    let sparring_yard_bounds = Some((
        sparring_yard_inner.x,
        sparring_yard_inner.y,
        sparring_yard_inner.w,
        sparring_yard_inner.h,
    ));

    // Carve 10x10 walkable dirt ring + fenced perimeter with a 4-tile-wide open entrance
    for y in sparring_yard_inner.y..(sparring_yard_inner.y + sparring_yard_inner.h) {
        for x in sparring_yard_inner.x..(sparring_yard_inner.x + sparring_yard_inner.w) {
            grid.set(x, y, TileKind::Floor);
            grid.set_surface(x, y, TileSurface::Dirt);
        }
    }
    let open_span_x0 = yard_ext_rect.x + yard_ext_w / 2 - 2;
    let open_span_x1 = open_span_x0 + 3;
    let open_span_y0 = yard_ext_rect.y + yard_ext_h / 2 - 2;
    let open_span_y1 = open_span_y0 + 3;
    for y in yard_ext_rect.y..(yard_ext_rect.y + yard_ext_rect.h) {
        for x in yard_ext_rect.x..(yard_ext_rect.x + yard_ext_rect.w) {
            let is_top = y == yard_ext_rect.y;
            let is_bot = y == yard_ext_rect.y + yard_ext_rect.h - 1;
            let is_left = x == yard_ext_rect.x;
            let is_right = x == yard_ext_rect.x + yard_ext_rect.w - 1;
            if !(is_top || is_bot || is_left || is_right) {
                continue;
            }
            let in_opening = match yard_open_side {
                CardinalDir::North => is_top && x >= open_span_x0 && x <= open_span_x1,
                CardinalDir::South => is_bot && x >= open_span_x0 && x <= open_span_x1,
                CardinalDir::West => is_left && y >= open_span_y0 && y <= open_span_y1,
                CardinalDir::East => is_right && y >= open_span_y0 && y <= open_span_y1,
            };
            if in_opening {
                grid.set(x, y, TileKind::Floor);
                grid.set_surface(x, y, TileSurface::Dirt);
                road_tiles.insert((x, y));
                village_road_tiles.insert((x, y));
            } else {
                grid.set(x, y, TileKind::PropSolid);
                grid.set_surface(x, y, TileSurface::Dirt);
                let yaw = if (is_left || is_right) && !(is_top || is_bot) {
                    90.0
                } else {
                    0.0
                };
                push_prop(
                    &mut props,
                    &mut next_prop_id,
                    x,
                    y,
                    &cfg.fence_model,
                    yaw,
                    None,
                    None,
                    0.0,
                );
            }
        }
    }
    // Paint entrance threshold and place a diegetic wooden signpost right beside the yard gate
    for (tx, ty) in yard_entrance_apron.tiles() {
        paint_road_tile(&mut grid, &mut road_tiles, &mut village_road_tiles, tx, ty);
    }
    let yard_sign_pos = match yard_open_side {
        CardinalDir::South => (open_span_x0 - 1, yard_ext_rect.y + yard_ext_rect.h),
        CardinalDir::North => (open_span_x0 - 1, yard_ext_rect.y - 1),
        CardinalDir::East => (yard_ext_rect.x + yard_ext_rect.w, open_span_y0 - 1),
        CardinalDir::West => (yard_ext_rect.x - 1, open_span_y0 - 1),
    };
    if yard_sign_pos.0 >= 2
        && yard_sign_pos.0 <= w - 3
        && yard_sign_pos.1 >= village_perimeter_y
        && yard_sign_pos.1 <= h - 3
        && grid.get(yard_sign_pos.0, yard_sign_pos.1) == Some(TileKind::Floor)
        && !spine_reserved.contains(&yard_sign_pos)
    {
        grid.set(yard_sign_pos.0, yard_sign_pos.1, TileKind::PropSolid);
        push_prop_labeled(
            &mut props,
            &mut next_prop_id,
            yard_sign_pos.0,
            yard_sign_pos.1,
            &cfg.signpost_model,
            0.0,
            None,
            None,
            0.0,
            Some(&cfg.sparring_yard_name),
        );
    }
    sub_regions.push(SubRegionBox {
        x: sparring_yard_inner.x,
        y: sparring_yard_inner.y,
        w: sparring_yard_inner.w as u32,
        h: sparring_yard_inner.h as u32,
        name: cfg.sparring_yard_name.clone(),
        building_id: None,
    });
    // Reserve buffer around the Sparring Yard and entrance apron
    reserved_rects.push(yard_ext_rect.expanded_dirs(2, 2, 2, 2));
    reserved_rects.push(Rect::new(
        yard_entrance_apron.x - 1,
        yard_entrance_apron.y - 1,
        4,
        4,
    ));

    // =========================================================================
    // 3. Place Buildings: Smithy (guaranteed stealth heist), Quest Hall, Apothecary, 1-2 Fillers
    //    All strictly inside `y >= village_perimeter_y` with asymmetric roof-occluded spacing
    //    and exterior front yards.
    // =========================================================================
    let road_dist_grid = compute_manhattan_dist_grid(w, h, &village_road_tiles);
    let min_dist_to_road = |tx: i32, ty: i32| -> i32 {
        if tx < 0 || ty < 0 || tx >= w || ty >= h {
            999
        } else {
            road_dist_grid[(ty * w + tx) as usize]
        }
    };

    let pad_n = cfg.building_pad_north;
    let pad_s = cfg.building_pad_south;
    let pad_w = cfg.building_pad_west;
    let pad_e = cfg.building_pad_east;
    let yard_front = cfg.yard_depth_front;

    let front_yard_rect_for = |tf: &BuildingTransform| -> Rect {
        let p0 = tf.tile(1, tf.local_h);
        let p1 = tf.tile(tf.local_w - 2, tf.local_h + yard_front - 1);
        let x0 = p0.0.min(p1.0);
        let y0 = p0.1.min(p1.1);
        let x1 = p0.0.max(p1.0);
        let y1 = p0.1.max(p1.1);
        Rect::new(x0, y0, x1 - x0 + 1, y1 - y0 + 1)
    };

    let clears_existing_buildings = |b_rect: Rect, existing: &[Rect]| -> bool {
        let cand_roof_guard = b_rect.expanded_dirs(pad_w, pad_e, pad_n, pad_s);
        existing.iter().all(|er| {
            let er_roof_guard = er.expanded_dirs(pad_w, pad_e, pad_n, pad_s);
            !cand_roof_guard.overlaps(*er) && !er_roof_guard.overlaps(b_rect)
        })
    };

    // --- 3a. Shop / Smithy (local 9x10, with solid partition + locked backroom door + shadowed alley) ---
    let smithy_lw = 9;
    let smithy_lh = 10;
    let mut smithy_candidates: Vec<(i32, BuildingTransform, BackDoorSide, Footprint, Rect, Footprint)> =
        Vec::new();

    for facing in CardinalDir::ALL {
        let (ww, wh) = match facing {
            CardinalDir::South | CardinalDir::North => (smithy_lw, smithy_lh),
            CardinalDir::East | CardinalDir::West => (smithy_lh, smithy_lw),
        };
        for oy in village_perimeter_y..=(h - 3 - wh) {
            for ox in 3..=(w - 3 - ww) {
                let tf = BuildingTransform {
                    origin_x: ox,
                    origin_y: oy,
                    local_w: smithy_lw,
                    local_h: smithy_lh,
                    facing,
                };
                let b_rect = tf.world_rect();
                if b_rect.overlaps(gate_reserved)
                    || overlaps_spine(b_rect)
                    || reserved_rects.iter().any(|r| b_rect.overlaps(*r))
                    || !clears_existing_buildings(b_rect, &placed_building_rects)
                {
                    continue;
                }
                let fy_rect = front_yard_rect_for(&tf);
                if fy_rect.x < 2
                    || fy_rect.y < village_perimeter_y
                    || fy_rect.x + fy_rect.w > w - 2
                    || fy_rect.y + fy_rect.h > h - 2
                    || fy_rect.overlaps(gate_reserved)
                    || fy_rect.overlaps(yard_ext_rect)
                {
                    continue;
                }
                let front_apron = tf.footprint_2x2(3, smithy_lh);
                let front_rect = Rect::new(front_apron.x, front_apron.y, 2, 2);
                if front_rect.x < 2
                    || front_rect.y < village_perimeter_y
                    || front_rect.x + front_rect.w > w - 2
                    || front_rect.y + front_rect.h > h - 2
                    || front_rect.overlaps(gate_reserved)
                    || reserved_rects.iter().any(|r| front_rect.overlaps(*r))
                {
                    continue;
                }
                let f_dist = min_dist_to_road(front_apron.x, front_apron.y);
                let c = b_rect.center();
                let c_dist = min_dist_to_road(c.0, c.1);
                if f_dist > 11 || f_dist >= c_dist {
                    continue;
                }

                // Require at least one 2-tile flank around the building so the back alley connects
                let has_flank = ox >= 3 || (ox + ww) <= w - 3 || oy >= village_perimeter_y + 2 || (oy + wh) <= h - 3;
                if !has_flank {
                    continue;
                }

                for back_side in BackDoorSide::ALL {
                    let (_, (au, av)) = back_side.local_door_and_approach(smithy_lw);
                    let approach_fp = tf.footprint_2x2(au, av);
                    let approach_rect = Rect::new(approach_fp.x, approach_fp.y, 2, 2);
                    if approach_rect.x < 2
                        || approach_rect.y < village_perimeter_y
                        || approach_rect.x + approach_rect.w > w - 2
                        || approach_rect.y + approach_rect.h > h - 2
                    {
                        continue;
                    }
                    if approach_rect.overlaps(gate_reserved)
                        || approach_rect.overlaps(square_rect)
                        || approach_rect.overlaps(yard_ext_rect)
                        || overlaps_spine(approach_rect)
                    {
                        continue;
                    }
                    let sq_c = square_rect.center();
                    let alley_sq_dist = (approach_fp.x - sq_c.0).abs() + (approach_fp.y - sq_c.1).abs();
                    if alley_sq_dist < 8 {
                        continue;
                    }

                    let (lu0, lv0, lu1, lv1) = back_side.local_alley_bounds(smithy_lw);
                    let p0 = tf.tile(lu0, lv0);
                    let p1 = tf.tile(lu1, lv1);
                    let ax0 = p0.0.min(p1.0).max(1);
                    let ay0 = p0.1.min(p1.1).max(village_perimeter_y);
                    let ax1 = p0.0.max(p1.0).min(w - 2);
                    let ay1 = p0.1.max(p1.1).min(h - 2);
                    let alley_rect = Rect::new(ax0, ay0, ax1 - ax0 + 1, ay1 - ay0 + 1);
                    if alley_rect.overlaps(yard_ext_rect) || alley_rect.overlaps(square_rect) {
                        continue;
                    }

                    let score = f_dist * 3 - alley_sq_dist;
                    smithy_candidates.push((
                        score,
                        tf,
                        back_side,
                        front_apron,
                        alley_rect,
                        approach_fp,
                    ));
                }
            }
        }
    }

    if smithy_candidates.is_empty() {
        return Err("no valid Smithy placement found".into());
    }
    // Group by facing so all 4 orientations have fair selection probability
    let mut smithy_by_facing: BTreeMap<CardinalDir, Vec<_>> = BTreeMap::new();
    for cand in smithy_candidates {
        smithy_by_facing.entry(cand.1.facing).or_default().push(cand);
    }
    let mut available_facings: Vec<CardinalDir> = smithy_by_facing.keys().copied().collect();
    available_facings.shuffle(rng);
    let chosen_smithy_facing = available_facings[0];
    let mut bucket = smithy_by_facing.remove(&chosen_smithy_facing).unwrap();
    bucket.sort_by_key(|c| (c.0, c.1.origin_x, c.1.origin_y));
    let top_n = bucket.len().clamp(1, 18);
    let (_, smithy_tf, smithy_back_side, smithy_front_apron, smithy_alley_rect, smithy_approach_fp) =
        bucket[rng.gen_range(0..top_n)];

    used_facings.insert(smithy_tf.facing);
    let smithy_world_rect = smithy_tf.world_rect();
    placed_building_rects.push(smithy_world_rect);
    reserved_rects.push(smithy_world_rect.expanded_dirs(pad_w, pad_e, pad_n, pad_s));
    let smithy_front_yard = front_yard_rect_for(&smithy_tf);
    reserved_rects.push(smithy_front_yard);
    reserved_rects.push(Rect::new(
        smithy_front_apron.x,
        smithy_front_apron.y,
        2,
        2,
    ));
    reserved_rects.push(smithy_alley_rect);
    // Paint Greta's front forge yard (dirt work apron with cobble threshold)
    for y in smithy_front_yard.y..(smithy_front_yard.y + smithy_front_yard.h) {
        for x in smithy_front_yard.x..(smithy_front_yard.x + smithy_front_yard.w) {
            if grid.get_building_id(x, y).is_none()
                && grid.get(x, y) == Some(TileKind::Floor)
                && grid.get_surface(x, y) == TileSurface::Grass as u8
            {
                grid.set_surface(x, y, TileSurface::Dirt);
            }
        }
    }
    for (fx, fy) in smithy_front_apron.tiles() {
        if grid.get_building_id(fx, fy).is_none() && grid.get(fx, fy) == Some(TileKind::Floor) {
            grid.set_surface(fx, fy, TileSurface::Cobble);
        }
    }

    // Carve Smithy (building_id = 2)
    let smithy_bid = 2u16;
    let smithy_front_door_id = 102u32;
    let smithy_back_door_id = 103u32;
    for v in 0..smithy_lh {
        for u in 0..smithy_lw {
            let (wx, wy) = smithy_tf.tile(u, v);
            let is_outer = u == 0 || u == smithy_lw - 1 || v == 0 || v == smithy_lh - 1;
            let is_partition = v == 4;
            if is_outer || is_partition {
                grid.set(wx, wy, TileKind::Wall);
                grid.set_surface(wx, wy, TileSurface::PlasterWall);
            } else {
                grid.set(wx, wy, TileKind::Floor);
                grid.set_surface(wx, wy, TileSurface::WoodFloor);
                if v <= 3 {
                    grid.set_shadow(wx, wy, true);
                }
            }
            grid.set_building_id(wx, wy, Some(smithy_bid));
        }
    }
    let mut smithy_door_tiles = Vec::new();
    for u in [3, 4] {
        let (dx, dy) = smithy_tf.tile(u, smithy_lh - 1);
        grid.set(
            dx,
            dy,
            TileKind::LinkedDoor {
                door_id: smithy_front_door_id,
                open: false,
            },
        );
        grid.set_surface(dx, dy, TileSurface::WoodFloor);
        grid.set_building_id(dx, dy, Some(smithy_bid));
        smithy_door_tiles.push((dx, dy));
    }
    let (back_door_local, _) = smithy_back_side.local_door_and_approach(smithy_lw);
    let mut back_door_world_tiles = Vec::new();
    for (u, v) in back_door_local {
        let (dx, dy) = smithy_tf.tile(u, v);
        grid.set(
            dx,
            dy,
            TileKind::LinkedDoor {
                door_id: smithy_back_door_id,
                open: false,
            },
        );
        grid.set_surface(dx, dy, TileSurface::WoodFloor);
        grid.set_building_id(dx, dy, Some(smithy_bid));
        smithy_door_tiles.push((dx, dy));
        back_door_world_tiles.push((dx, dy));
    }
    // Front sales room fixtures & counters
    let smithy_fixtures = [
        (4, 5, cfg.table_model.as_str(), 90.0),
        (5, 8, cfg.table_model.as_str(), 0.0),
        (7, 5, cfg.anvil_model.as_str(), 0.0),
        (7, 8, cfg.barrel_model.as_str(), 20.0),
    ];
    for (u, v, model, yaw) in smithy_fixtures {
        let (fx, fy) = smithy_tf.tile(u, v);
        grid.set(fx, fy, TileKind::PropSolid);
        push_prop(
            &mut props,
            &mut next_prop_id,
            fx,
            fy,
            model,
            smithy_tf.yaw_deg(yaw),
            Some(smithy_bid),
            None,
            0.0,
        );
    }
    // Backroom chest away from locked backroom door
    let (cu, cv) = smithy_back_side.local_backroom_chest(smithy_lw);
    let (cx, cy) = smithy_tf.tile(cu, cv);
    grid.set(cx, cy, TileKind::PropSolid);
    push_prop(
        &mut props,
        &mut next_prop_id,
        cx,
        cy,
        &cfg.chest_model,
        smithy_tf.yaw_deg(0.0),
        Some(smithy_bid),
        None,
        0.0,
    );
    // Overhead front sales room light (non-solid)
    let (slx, sly) = smithy_tf.tile(4, 6);
    push_prop(
        &mut props,
        &mut next_prop_id,
        slx,
        sly,
        &cfg.smithy_lamp_model,
        0.0,
        Some(smithy_bid),
        None,
        cfg.smithy_front_lamp_radius,
    );
    // Cutaway roof
    let sr = smithy_tf.world_rect();
    push_prop(
        &mut props,
        &mut next_prop_id,
        sr.x,
        sr.y,
        &cfg.roof_model,
        0.0,
        Some(smithy_bid),
        Some("roof"),
        0.0,
    );
    // Paint & shadow exterior stealth alley around locked backroom door
    for y in smithy_alley_rect.y..(smithy_alley_rect.y + smithy_alley_rect.h) {
        for x in smithy_alley_rect.x..(smithy_alley_rect.x + smithy_alley_rect.w) {
            if grid.get_building_id(x, y).is_none()
                && matches!(grid.get(x, y), Some(TileKind::Floor))
            {
                grid.set_surface(x, y, TileSurface::Dirt);
                grid.set_shadow(x, y, true);
            }
        }
    }
    sub_regions.push(smithy_tf.sub_region(
        1,
        5,
        smithy_lw - 2,
        smithy_lh - 2,
        cfg.smithy_front_name.clone(),
        Some(smithy_bid),
    ));
    sub_regions.push(smithy_tf.sub_region(
        1,
        1,
        smithy_lw - 2,
        3,
        cfg.smithy_backroom_name.clone(),
        Some(smithy_bid),
    ));
    sub_regions.push(SubRegionBox {
        x: smithy_alley_rect.x,
        y: smithy_alley_rect.y,
        w: smithy_alley_rect.w as u32,
        h: smithy_alley_rect.h as u32,
        name: cfg.smithy_alley_name.clone(),
        building_id: None,
    });
    placed_buildings.push(PlacedBuilding {
        front_apron: smithy_front_apron,
        door_tiles: smithy_door_tiles,
    });

    // Helper for placing rectangular road-facing buildings (Quest Hall, Apothecary, Filler Cottages)
    let pick_building_placement = |local_w: i32,
                                   local_h: i32,
                                   door_u: i32,
                                   require_front_yard: bool,
                                   reserved: &[Rect],
                                   existing_buildings: &[Rect],
                                   used_f: &BTreeSet<CardinalDir>,
                                   rng: &mut ChaCha8Rng|
     -> Option<(BuildingTransform, Footprint)> {
        let mut by_facing: BTreeMap<CardinalDir, Vec<(i32, BuildingTransform, Footprint)>> =
            BTreeMap::new();
        for facing in CardinalDir::ALL {
            let (ww, wh) = match facing {
                CardinalDir::South | CardinalDir::North => (local_w, local_h),
                CardinalDir::East | CardinalDir::West => (local_h, local_w),
            };
            for oy in village_perimeter_y..=(h - 3 - wh) {
                for ox in 3..=(w - 3 - ww) {
                    let tf = BuildingTransform {
                        origin_x: ox,
                        origin_y: oy,
                        local_w,
                        local_h,
                        facing,
                    };
                    let b_rect = tf.world_rect();
                    if overlaps_spine(b_rect)
                        || reserved.iter().any(|r| b_rect.overlaps(*r))
                        || !clears_existing_buildings(b_rect, existing_buildings)
                    {
                        continue;
                    }
                    if require_front_yard {
                        let fy_rect = front_yard_rect_for(&tf);
                        if fy_rect.x < 2
                            || fy_rect.y < village_perimeter_y
                            || fy_rect.x + fy_rect.w > w - 2
                            || fy_rect.y + fy_rect.h > h - 2
                            || fy_rect.overlaps(gate_reserved)
                            || fy_rect.overlaps(yard_ext_rect)
                            || existing_buildings.iter().any(|er| fy_rect.overlaps(*er))
                        {
                            continue;
                        }
                    }
                    let front_apron = tf.footprint_2x2(door_u, local_h);
                    let f_rect = Rect::new(front_apron.x, front_apron.y, 2, 2);
                    if f_rect.x < 2
                        || f_rect.y < village_perimeter_y
                        || f_rect.x + f_rect.w > w - 2
                        || f_rect.y + f_rect.h > h - 2
                        || reserved.iter().any(|r| f_rect.overlaps(*r))
                    {
                        continue;
                    }
                    let f_dist = min_dist_to_road(front_apron.x, front_apron.y);
                    let c = b_rect.center();
                    let c_dist = min_dist_to_road(c.0, c.1);
                    if f_dist > 11 || f_dist >= c_dist {
                        continue;
                    }
                    by_facing
                        .entry(facing)
                        .or_default()
                        .push((f_dist, tf, front_apron));
                }
            }
        }
        if by_facing.is_empty() {
            return None;
        }
        // Prefer an unused facing for rich N/S/E/W diversity, otherwise pick uniformly among valid facings
        let unused: Vec<CardinalDir> = by_facing
            .keys()
            .copied()
            .filter(|f| !used_f.contains(f))
            .collect();
        let chosen_facing = if !unused.is_empty() && rng.gen_bool(0.8) {
            unused[rng.gen_range(0..unused.len())]
        } else {
            let all_f: Vec<CardinalDir> = by_facing.keys().copied().collect();
            all_f[rng.gen_range(0..all_f.len())]
        };
        let mut bucket = by_facing.remove(&chosen_facing).unwrap();
        bucket.sort_by_key(|c| (c.0, c.1.origin_x, c.1.origin_y));
        let top_n = bucket.len().clamp(1, 14);
        let (_, tf, apron) = bucket[rng.gen_range(0..top_n)];
        Some((tf, apron))
    };

    // --- 3b. Quest-Giver's Hall (building_id = 1, local 8x8) ---
    let (hall_tf, hall_apron) = pick_building_placement(
        8,
        8,
        3,
        true,
        &reserved_rects,
        &placed_building_rects,
        &used_facings,
        rng,
    )
    .ok_or_else(|| "no valid Quest-Giver's Hall placement found".to_string())?;
    used_facings.insert(hall_tf.facing);
    let hall_world_rect = hall_tf.world_rect();
    placed_building_rects.push(hall_world_rect);
    reserved_rects.push(hall_world_rect.expanded_dirs(pad_w, pad_e, pad_n, pad_s));
    let hall_front_yard = front_yard_rect_for(&hall_tf);
    reserved_rects.push(hall_front_yard);
    reserved_rects.push(Rect::new(hall_apron.x, hall_apron.y, 2, 2));
    // Paint Mayor Aldric's cobbled hall forecourt
    for y in hall_front_yard.y..(hall_front_yard.y + hall_front_yard.h) {
        for x in hall_front_yard.x..(hall_front_yard.x + hall_front_yard.w) {
            if grid.get_building_id(x, y).is_none() && grid.get(x, y) == Some(TileKind::Floor) {
                grid.set_surface(x, y, TileSurface::Cobble);
            }
        }
    }

    let hall_bid = 1u16;
    let hall_door_id = 101u32;
    let mut hall_door_tiles = Vec::new();
    for v in 0..8 {
        for u in 0..8 {
            let (wx, wy) = hall_tf.tile(u, v);
            let is_wall = u == 0 || u == 7 || v == 0 || v == 7;
            if is_wall {
                grid.set(wx, wy, TileKind::Wall);
                grid.set_surface(wx, wy, TileSurface::PlasterWall);
            } else {
                grid.set(wx, wy, TileKind::Floor);
                grid.set_surface(wx, wy, TileSurface::WoodFloor);
            }
            grid.set_building_id(wx, wy, Some(hall_bid));
        }
    }
    for u in [3, 4] {
        let (dx, dy) = hall_tf.tile(u, 7);
        grid.set(
            dx,
            dy,
            TileKind::LinkedDoor {
                door_id: hall_door_id,
                open: false,
            },
        );
        grid.set_surface(dx, dy, TileSurface::WoodFloor);
        grid.set_building_id(dx, dy, Some(hall_bid));
        hall_door_tiles.push((dx, dy));
    }
    for (u, v, model, yaw, light) in [
        (1, 1, cfg.bed_model.as_str(), 0.0, 0.0),
        (6, 1, cfg.chest_model.as_str(), 90.0, 0.0),
        (1, 5, cfg.table_model.as_str(), 0.0, 0.0),
        (6, 5, cfg.lamp_model.as_str(), 0.0, cfg.indoor_lamp_radius),
    ] {
        let (fx, fy) = hall_tf.tile(u, v);
        grid.set(fx, fy, TileKind::PropSolid);
        push_prop(
            &mut props,
            &mut next_prop_id,
            fx,
            fy,
            model,
            hall_tf.yaw_deg(yaw),
            Some(hall_bid),
            None,
            light,
        );
    }
    let hr = hall_tf.world_rect();
    push_prop(
        &mut props,
        &mut next_prop_id,
        hr.x,
        hr.y,
        &cfg.roof_model,
        0.0,
        Some(hall_bid),
        Some("roof"),
        0.0,
    );
    sub_regions.push(hall_tf.sub_region(
        1,
        1,
        6,
        6,
        cfg.quest_hall_name.clone(),
        Some(hall_bid),
    ));
    doors.insert(
        hall_door_id,
        DoorState {
            door_id: hall_door_id,
            locked: false,
            lock_dc: 0,
            key_tag: None,
            hp: 40,
            max_hp: 40,
            broken: false,
            label: format!("{} Door", cfg.quest_hall_name),
            owner_id: None,
        },
    );
    placed_buildings.push(PlacedBuilding {
        front_apron: hall_apron,
        door_tiles: hall_door_tiles,
    });

    // --- 3c. Healer's Apothecary (building_id = 3, local 8x7) ---
    let (apoth_tf, apoth_apron) = pick_building_placement(
        8,
        7,
        3,
        true,
        &reserved_rects,
        &placed_building_rects,
        &used_facings,
        rng,
    )
    .ok_or_else(|| "no valid Healer's Apothecary placement found".to_string())?;
    used_facings.insert(apoth_tf.facing);
    let apoth_world_rect = apoth_tf.world_rect();
    placed_building_rects.push(apoth_world_rect);
    reserved_rects.push(apoth_world_rect.expanded_dirs(pad_w, pad_e, pad_n, pad_s));
    let apoth_front_yard = front_yard_rect_for(&apoth_tf);
    reserved_rects.push(apoth_front_yard);
    reserved_rects.push(Rect::new(apoth_apron.x, apoth_apron.y, 2, 2));
    // Paint Sister Maren's front porch path while keeping flanking herb-garden grass border
    for (ax, ay) in apoth_apron.tiles() {
        if grid.get_building_id(ax, ay).is_none()
            && grid.get(ax, ay) == Some(TileKind::Floor)
            && grid.get_surface(ax, ay) == TileSurface::Grass as u8
        {
            grid.set_surface(ax, ay, TileSurface::Dirt);
        }
    }

    let apoth_bid = 3u16;
    let apoth_door_id = 104u32;
    let mut apoth_door_tiles = Vec::new();
    for v in 0..7 {
        for u in 0..8 {
            let (wx, wy) = apoth_tf.tile(u, v);
            let is_wall = u == 0 || u == 7 || v == 0 || v == 6;
            if is_wall {
                grid.set(wx, wy, TileKind::Wall);
                grid.set_surface(wx, wy, TileSurface::PlasterWall);
            } else {
                grid.set(wx, wy, TileKind::Floor);
                grid.set_surface(wx, wy, TileSurface::WoodFloor);
            }
            grid.set_building_id(wx, wy, Some(apoth_bid));
        }
    }
    for u in [3, 4] {
        let (dx, dy) = apoth_tf.tile(u, 6);
        grid.set(
            dx,
            dy,
            TileKind::LinkedDoor {
                door_id: apoth_door_id,
                open: false,
            },
        );
        grid.set_surface(dx, dy, TileSurface::WoodFloor);
        grid.set_building_id(dx, dy, Some(apoth_bid));
        apoth_door_tiles.push((dx, dy));
    }
    for (u, v, model, yaw, light) in [
        (1, 1, cfg.bed_model.as_str(), 0.0, 0.0),
        (6, 1, cfg.table_model.as_str(), 0.0, 0.0),
        (1, 4, cfg.barrel_model.as_str(), 15.0, 0.0),
        (6, 4, cfg.lamp_model.as_str(), 0.0, cfg.indoor_lamp_radius),
    ] {
        let (fx, fy) = apoth_tf.tile(u, v);
        grid.set(fx, fy, TileKind::PropSolid);
        push_prop(
            &mut props,
            &mut next_prop_id,
            fx,
            fy,
            model,
            apoth_tf.yaw_deg(yaw),
            Some(apoth_bid),
            None,
            light,
        );
    }
    let ar = apoth_tf.world_rect();
    push_prop(
        &mut props,
        &mut next_prop_id,
        ar.x,
        ar.y,
        &cfg.roof_model,
        0.0,
        Some(apoth_bid),
        Some("roof"),
        0.0,
    );
    sub_regions.push(apoth_tf.sub_region(
        1,
        1,
        6,
        5,
        cfg.apothecary_name.clone(),
        Some(apoth_bid),
    ));
    doors.insert(
        apoth_door_id,
        DoorState {
            door_id: apoth_door_id,
            locked: false,
            lock_dc: 0,
            key_tag: None,
            hp: 40,
            max_hp: 40,
            broken: false,
            label: "Apothecary Door".to_string(),
            owner_id: None,
        },
    );
    placed_buildings.push(PlacedBuilding {
        front_apron: apoth_apron,
        door_tiles: apoth_door_tiles,
    });

    // --- 3d. 1-2 Filler Cottages / Sheds (local 6x6) ---
    let filler_target = rng.gen_range(cfg.filler_building_min..=cfg.filler_building_max);
    let mut filler_names = cfg.filler_names.clone();
    filler_names.shuffle(rng);
    let mut filler_placed = 0usize;
    for fi in 0..filler_target {
        let Some((f_tf, f_apron)) = pick_building_placement(
            6,
            6,
            2,
            false,
            &reserved_rects,
            &placed_building_rects,
            &used_facings,
            rng,
        ) else {
            break;
        };
        used_facings.insert(f_tf.facing);
        let f_world_rect = f_tf.world_rect();
        placed_building_rects.push(f_world_rect);
        reserved_rects.push(f_world_rect.expanded_dirs(pad_w, pad_e, pad_n, pad_s));
        reserved_rects.push(Rect::new(f_apron.x, f_apron.y, 2, 2));

        let f_bid = 4 + fi as u16;
        let f_door_id = 105 + fi as u32;
        let f_name = filler_names[fi % filler_names.len()].clone();
        let mut f_door_tiles = Vec::new();
        for v in 0..6 {
            for u in 0..6 {
                let (wx, wy) = f_tf.tile(u, v);
                let is_wall = u == 0 || u == 5 || v == 0 || v == 5;
                if is_wall {
                    grid.set(wx, wy, TileKind::Wall);
                    grid.set_surface(wx, wy, TileSurface::PlasterWall);
                } else {
                    grid.set(wx, wy, TileKind::Floor);
                    grid.set_surface(wx, wy, TileSurface::WoodFloor);
                }
                grid.set_building_id(wx, wy, Some(f_bid));
            }
        }
        for u in [2, 3] {
            let (dx, dy) = f_tf.tile(u, 5);
            grid.set(
                dx,
                dy,
                TileKind::LinkedDoor {
                    door_id: f_door_id,
                    open: false,
                },
            );
            grid.set_surface(dx, dy, TileSurface::WoodFloor);
            grid.set_building_id(dx, dy, Some(f_bid));
            f_door_tiles.push((dx, dy));
        }
        for (u, v, model) in [
            (1, 1, cfg.table_model.as_str()),
            (4, 1, cfg.barrel_model.as_str()),
        ] {
            let (px, py) = f_tf.tile(u, v);
            grid.set(px, py, TileKind::PropSolid);
            push_prop(
                &mut props,
                &mut next_prop_id,
                px,
                py,
                model,
                f_tf.yaw_deg(0.0),
                Some(f_bid),
                None,
                0.0,
            );
        }
        let fr = f_tf.world_rect();
        push_prop(
            &mut props,
            &mut next_prop_id,
            fr.x,
            fr.y,
            &cfg.roof_model,
            0.0,
            Some(f_bid),
            Some("roof"),
            0.0,
        );
        sub_regions.push(f_tf.sub_region(1, 1, 4, 4, f_name.clone(), Some(f_bid)));
        doors.insert(
            f_door_id,
            DoorState {
                door_id: f_door_id,
                locked: false,
                lock_dc: 0,
                key_tag: None,
                hp: 40,
                max_hp: 40,
                broken: false,
                label: format!("{f_name} Door"),
                owner_id: None,
            },
        );
        placed_buildings.push(PlacedBuilding {
            front_apron: f_apron,
            door_tiles: f_door_tiles,
        });
        filler_placed += 1;
    }
    if filler_placed < cfg.filler_building_min {
        return Err(format!(
            "placed only {filler_placed} filler buildings (min {})",
            cfg.filler_building_min
        ));
    }

    // Collect every LinkedDoor tile for doorway apron protection
    let all_door_tiles: Vec<(i32, i32)> = placed_buildings
        .iter()
        .flat_map(|b| b.door_tiles.iter().copied())
        .collect();

    // Paint 2-wide dirt spurs connecting every building's front door apron and the Sparring Yard
    // entrance cleanly to the road/square
    for b in &placed_buildings {
        if let Some(path) = bfs_outdoor_2x2_path(&grid, b.front_apron, |fp| {
            fp.tiles().into_iter().any(|t| village_road_tiles.contains(&t))
        }) {
            for fp in path {
                for (tx, ty) in fp.tiles() {
                    paint_road_tile(&mut grid, &mut road_tiles, &mut village_road_tiles, tx, ty);
                }
            }
        }
    }
    if let Some(path) = bfs_outdoor_2x2_path(&grid, yard_entrance_apron, |fp| {
        fp.tiles().into_iter().any(|t| village_road_tiles.contains(&t))
    }) {
        for fp in path {
            for (tx, ty) in fp.tiles() {
                paint_road_tile(&mut grid, &mut road_tiles, &mut village_road_tiles, tx, ty);
            }
        }
    }

    // =========================================================================
    // 3e. Approach Road Wooden Fences & Bridge Direction Signpost
    //     Keeps the 4-tile walkable lane + staging pocket (y=7..=11) completely open.
    // =========================================================================
    let mut try_place_approach_fence = |fx: i32, fy: i32, yaw: f32| {
        if fx < 2 || fx > w - 3 || fy < 12 || fy >= village_perimeter_y - 1 {
            return;
        }
        if grid.get(fx, fy) != Some(TileKind::Floor)
            || grid.get_building_id(fx, fy).is_some()
            || road_tiles.contains(&(fx, fy))
            || spine_reserved.contains(&(fx, fy))
            || staging_pocket.overlaps(Rect::new(fx, fy, 1, 1))
            || yard_ext_rect.expanded(1).overlaps(Rect::new(fx, fy, 1, 1))
            || smithy_alley_rect.overlaps(Rect::new(fx, fy, 1, 1))
        {
            return;
        }
        grid.set(fx, fy, TileKind::PropSolid);
        push_prop(
            &mut props,
            &mut next_prop_id,
            fx,
            fy,
            &cfg.fence_model,
            yaw,
            None,
            None,
            0.0,
        );
    };
    // Fence runs flanking Leg 1 (above elbow), the horizontal elbow, and Leg 2 (below elbow)
    for y in 12..(bend_y - 1) {
        if (y - 12) % 6 == 5 {
            continue;
        }
        try_place_approach_fence(leg1_x0 - 1, y, 90.0);
        try_place_approach_fence(leg1_x1 + 1, y, 90.0);
    }
    for x in hx0..=hx1 {
        if (x - hx0) % 6 == 5 {
            continue;
        }
        if x < leg1_x0 || x > leg1_x1 {
            try_place_approach_fence(x, bend_y - 1, 0.0);
        }
        if x < leg2_x0 || x > leg2_x1 {
            try_place_approach_fence(x, bend_y + lane_w, 0.0);
        }
    }
    for y in (bend_y + lane_w + 1)..(village_perimeter_y - 1) {
        if (y - bend_y) % 6 == 5 {
            continue;
        }
        try_place_approach_fence(leg2_x0 - 1, y, 90.0);
        try_place_approach_fence(leg2_x1 + 1, y, 90.0);
    }
    // Wooden road signpost at the village edge pointing north toward Ashwater Bridge / Ironcrown Ridge
    let mut signpost_positions: Vec<(i32, i32)> = vec![yard_sign_pos];
    let road_sign_candidates = [
        (leg2_x1 + 1, village_perimeter_y - 1),
        (leg2_x0 - 1, village_perimeter_y - 1),
        (leg2_x1 + 1, village_perimeter_y - 2),
        (leg2_x0 - 1, village_perimeter_y - 2),
    ];
    for (sx, sy) in road_sign_candidates {
        if sx >= 2
            && sx <= w - 3
            && sy >= 12
            && sy < village_perimeter_y
            && grid.get(sx, sy) == Some(TileKind::Floor)
            && grid.get_building_id(sx, sy).is_none()
            && !road_tiles.contains(&(sx, sy))
            && !spine_reserved.contains(&(sx, sy))
        {
            grid.set(sx, sy, TileKind::PropSolid);
            push_prop_labeled(
                &mut props,
                &mut next_prop_id,
                sx,
                sy,
                &cfg.signpost_model,
                0.0,
                None,
                None,
                0.0,
                Some("North: Ashwater Bridge"),
            );
            signpost_positions.push((sx, sy));
            break;
        }
    }

    // =========================================================================
    // 4. Safe Player Spawn strictly inside Village Perimeter on Public Road / Central Square
    // =========================================================================
    let is_near_any_door = |fp: Footprint, min_dist: u32| -> bool {
        all_door_tiles
            .iter()
            .any(|&(dx, dy)| fp.edge_distance(Footprint::new(dx, dy, 1, 1)) < min_dist)
    };

    let mut spawn_candidates: Vec<(i32, i32)> = Vec::new();
    for y in village_perimeter_y..(h - 2) {
        for x in 2..(w - 2) {
            let fp = Footprint::new(x, y, 2, 2);
            if !grid.can_place_footprint(fp) {
                continue;
            }
            if fp
                .tiles()
                .into_iter()
                .any(|(tx, ty)| grid.get_building_id(tx, ty).is_some())
            {
                continue;
            }
            if fp.overlaps(gate_portal.footprint())
                || fp.overlaps(gate_return_fp)
                || yard_ext_rect.overlaps_fp(fp)
                || smithy_alley_rect.overlaps_fp(fp)
                || fp.edge_distance(smithy_approach_fp) <= 2
            {
                continue;
            }
            if is_near_any_door(fp, 2) {
                continue;
            }
            let on_village_road = fp.tiles().into_iter().all(|t| village_road_tiles.contains(&t));
            if on_village_road {
                spawn_candidates.push((x, y));
            }
        }
    }
    if spawn_candidates.is_empty() {
        return Err("no safe road player spawn found".into());
    }
    let player_spawn = spawn_candidates[rng.gen_range(0..spawn_candidates.len())];
    let player_fp = Footprint::new(player_spawn.0, player_spawn.1, 2, 2);

    // =========================================================================
    // 5. Functional Street Lamps (with strict stealth-alley exclusion buffer)
    // =========================================================================
    let lamp_exclusion_r = cfg.street_lamp_radius + cfg.street_lamp_alley_buffer;
    let lamp_exclusion_sq = lamp_exclusion_r * lamp_exclusion_r;
    let outside_alley_lamp_buffer = |lx: i32, ly: i32| -> bool {
        smithy_approach_fp.tiles().into_iter().all(|(ax, ay)| {
            let dx = (lx - ax) as f32;
            let dy = (ly - ay) as f32;
            dx * dx + dy * dy > lamp_exclusion_sq
        }) && back_door_world_tiles.iter().all(|&(bx, by)| {
            let dx = (lx - bx) as f32;
            let dy = (ly - by) as f32;
            dx * dx + dy * dy > lamp_exclusion_sq
        })
    };

    let yard_center_fp = Footprint::new(
        sparring_yard_inner.x + sparring_yard_inner.w / 2 - 1,
        sparring_yard_inner.y + sparring_yard_inner.h / 2 - 1,
        2,
        2,
    );

    let check_core_connectivity = |g: &TileGrid| -> bool {
        let reach = bfs_outdoor_2x2_all(g, player_fp);
        if !reach.contains(&(gate_return_spawn.0, gate_return_spawn.1)) {
            return false;
        }
        if !reach.contains(&(smithy_approach_fp.x, smithy_approach_fp.y)) {
            return false;
        }
        if !reach.contains(&(yard_center_fp.x, yard_center_fp.y)) {
            return false;
        }
        placed_buildings
            .iter()
            .all(|b| reach.contains(&(b.front_apron.x, b.front_apron.y)))
    };

    let preserves_connectivity_fast = |g: &TileGrid, cx: i32, cy: i32| -> bool {
        is_locally_open_5x5(g, cx, cy) || check_core_connectivity(g)
    };

    if !check_core_connectivity(&grid) {
        return Err("base village layout lacks full 2x2 connectivity".into());
    }

    // Recompute Manhattan distance grid after adding front-door spurs
    let final_road_dist = compute_manhattan_dist_grid(w, h, &road_tiles);
    let final_dist_to_road = |tx: i32, ty: i32| -> i32 {
        if tx < 0 || ty < 0 || tx >= w || ty >= h {
            999
        } else {
            final_road_dist[(ty * w + tx) as usize]
        }
    };

    let mut lamp_candidates: Vec<(i32, i32)> = Vec::new();
    for y in 12..(h - 2) {
        for x in 2..(w - 2) {
            if grid.get(x, y) != Some(TileKind::Floor) || grid.get_building_id(x, y).is_some() {
                continue;
            }
            let tfp = Footprint::new(x, y, 1, 1);
            if tfp.overlaps(player_fp)
                || tfp.overlaps(gate_portal.footprint())
                || tfp.overlaps(gate_return_fp)
                || yard_ext_rect.overlaps_fp(tfp)
                || yard_entrance_apron.overlaps(tfp)
                || smithy_alley_rect.overlaps_fp(tfp)
                || placed_buildings
                    .iter()
                    .any(|b| tfp.overlaps(b.front_apron))
                || is_near_any_door(tfp, 2)
                || !outside_alley_lamp_buffer(x, y)
            {
                continue;
            }
            // Place lamps along edges of the cobbled square or road spine (outside the road surface)
            let near_road = !road_tiles.contains(&(x, y)) && final_dist_to_road(x, y) <= 2;
            if near_road {
                lamp_candidates.push((x, y));
            }
        }
    }
    lamp_candidates.shuffle(rng);

    let lamp_target = rng.gen_range(cfg.street_lamp_min..=cfg.street_lamp_max);
    let mut placed_lamps: Vec<(i32, i32)> = Vec::new();
    for (lx, ly) in lamp_candidates {
        if placed_lamps.len() >= lamp_target {
            break;
        }
        if placed_lamps
            .iter()
            .any(|&(ox, oy)| (ox - lx).abs() + (oy - ly).abs() < 7)
        {
            continue;
        }
        grid.set(lx, ly, TileKind::PropSolid);
        if preserves_connectivity_fast(&grid, lx, ly) {
            let yaw = if rng.gen_bool(0.5) { 0.0 } else { 180.0 };
            push_prop(
                &mut props,
                &mut next_prop_id,
                lx,
                ly,
                &cfg.lamp_model,
                yaw,
                None,
                None,
                cfg.street_lamp_radius,
            );
            placed_lamps.push((lx, ly));
        } else {
            grid.set(lx, ly, TileKind::Floor);
        }
    }
    if placed_lamps.len() < cfg.street_lamp_min {
        return Err(format!(
            "placed only {} street lamps (min {})",
            placed_lamps.len(),
            cfg.street_lamp_min
        ));
    }

    // =========================================================================
    // 6. Decorative Props (Village Well in Square, Crates/Barrels, Perimeter & Roadside Trees)
    // =========================================================================
    let can_place_decor = |g: &TileGrid, x: i32, y: i32| -> bool {
        if g.get(x, y) != Some(TileKind::Floor) || g.get_building_id(x, y).is_some() {
            return false;
        }
        let tfp = Footprint::new(x, y, 1, 1);
        !tfp.overlaps(player_fp)
            && !tfp.overlaps(gate_portal.footprint())
            && !tfp.overlaps(gate_return_fp)
            && !yard_ext_rect.overlaps_fp(tfp)
            && !yard_entrance_apron.overlaps(tfp)
            && !smithy_alley_rect.overlaps_fp(tfp)
            && !placed_buildings.iter().any(|b| tfp.overlaps(b.front_apron))
            && !is_near_any_door(tfp, 2)
            && signpost_positions
                .iter()
                .all(|&(sx, sy)| (sx - x).abs().max((sy - y).abs()) >= 2)
    };

    // Village well on the cobbled square
    let mut well_candidates: Vec<(i32, i32)> = Vec::new();
    for y in (square_rect.y + 1)..(square_rect.y + square_rect.h - 1) {
        for x in (square_rect.x + 1)..(square_rect.x + square_rect.w - 1) {
            if can_place_decor(&grid, x, y) {
                well_candidates.push((x, y));
            }
        }
    }
    well_candidates.shuffle(rng);
    for (wx, wy) in well_candidates {
        grid.set(wx, wy, TileKind::PropSolid);
        if preserves_connectivity_fast(&grid, wx, wy) {
            push_prop(
                &mut props,
                &mut next_prop_id,
                wx,
                wy,
                &cfg.well_model,
                0.0,
                None,
                None,
                0.0,
            );
            break;
        } else {
            grid.set(wx, wy, TileKind::Floor);
        }
    }

    // Decorative crates / barrels near buildings & roadside shoulders (kept clear of roads & staging pocket)
    let decor_target = rng.gen_range(cfg.decor_prop_count_min..=cfg.decor_prop_count_max);
    let mut decor_candidates: Vec<(i32, i32)> = Vec::new();
    for y in 12..(h - 2) {
        for x in 2..(w - 2) {
            if !can_place_decor(&grid, x, y)
                || road_tiles.contains(&(x, y))
                || final_dist_to_road(x, y) < 2
                || gate_reserved.overlaps(Rect::new(x, y, 1, 1))
                || staging_pocket.overlaps(Rect::new(x, y, 1, 1))
            {
                continue;
            }
            let adjacent_to_wall = [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().any(|(dx, dy)| {
                grid.get(x + dx, y + dy) == Some(TileKind::Wall)
                    && grid.get_building_id(x + dx, y + dy).is_some()
            });
            let near_approach_fence = y < village_perimeter_y && final_dist_to_road(x, y) <= 3;
            if adjacent_to_wall || near_approach_fence {
                decor_candidates.push((x, y));
            }
        }
    }
    decor_candidates.shuffle(rng);
    let mut decor_placed = 0usize;
    for (dx, dy) in decor_candidates {
        if decor_placed >= decor_target {
            break;
        }
        grid.set(dx, dy, TileKind::PropSolid);
        if preserves_connectivity_fast(&grid, dx, dy) {
            let model = &cfg.decor_models[rng.gen_range(0..cfg.decor_models.len())];
            let yaw = [0.0, 15.0, 30.0, 90.0][rng.gen_range(0..4)];
            push_prop(
                &mut props,
                &mut next_prop_id,
                dx,
                dy,
                model,
                yaw,
                None,
                None,
                0.0,
            );
            decor_placed += 1;
        } else {
            grid.set(dx, dy, TileKind::Floor);
        }
    }

    // Perimeter, roadside & grassy trees / pines (kept clear of roads, bridgehead & staging pocket)
    let tree_target = rng.gen_range(cfg.tree_count_min..=cfg.tree_count_max);
    let mut tree_candidates: Vec<(i32, i32)> = Vec::new();
    for y in 4..(h - 1) {
        for x in 1..(w - 1) {
            if !can_place_decor(&grid, x, y)
                || road_tiles.contains(&(x, y))
                || grid.get_surface(x, y) != TileSurface::Grass as u8
                || gate_reserved.overlaps(Rect::new(x, y, 1, 1))
                || staging_pocket.overlaps(Rect::new(x, y, 1, 1))
            {
                continue;
            }
            if final_dist_to_road(x, y) >= 2 {
                tree_candidates.push((x, y));
            }
        }
    }
    tree_candidates.shuffle(rng);
    let mut trees_placed = 0usize;
    for (tx, ty) in tree_candidates {
        if trees_placed >= tree_target {
            break;
        }
        grid.set(tx, ty, TileKind::PropSolid);
        if preserves_connectivity_fast(&grid, tx, ty) {
            let model = &cfg.tree_models[rng.gen_range(0..cfg.tree_models.len())];
            let yaw = [0.0, 30.0, 75.0, 120.0, 210.0][rng.gen_range(0..5)];
            push_prop(
                &mut props,
                &mut next_prop_id,
                tx,
                ty,
                model,
                yaw,
                None,
                None,
                0.0,
            );
            trees_placed += 1;
        } else {
            grid.set(tx, ty, TileKind::Floor);
        }
    }

    if !check_core_connectivity(&grid) {
        return Err("decorated village layout failed final 2x2 connectivity check".into());
    }

    // =========================================================================
    // 7. Actors: Player, Quest-Giver, Shopkeeper (+ Procedural Stock), Healer, Watchman
    // =========================================================================
    let mut actors: Vec<Actor> = Vec::new();
    let mut ground_items: Vec<GroundItem> = Vec::new();

    // Player
    let base_role = reg.progression.base_creature_role.as_str();
    let player_def = reg
        .first_creature_by_role(base_role)
        .or_else(|| reg.first_creature_by_role("player"))
        .ok_or_else(|| {
            format!("No playable base creature with role '{base_role}' or 'player' in creatures.toml")
        })?;
    let pid = *next_actor_id;
    *next_actor_id += 1;
    let mut player = Actor::from_creature_def(
        pid,
        player_def,
        player_spawn.0,
        player_spawn.1,
        next_item_id,
        reg,
    )?;
    let default_spec = CharacterCreationSpec::level1_default(reg);
    let active_spec = spec.unwrap_or(&default_spec);
    let norm_spec = player.apply_character_creation_spec(active_spec, next_item_id, reg)?;
    let archetype_id = norm_spec.label_id();
    let starting_weapons = norm_spec.starting_weapons.clone();
    player.facing = (0, -1);
    player.alert_state = AlertState::Unaware;
    actors.push(player);

    // Quest-Giver inside Quest-Giver's Hall at local (3, 2) facing front door (0, 1)
    let qg_def = reg
        .first_creature_by_role(&cfg.quest_giver_role)
        .ok_or_else(|| format!("Missing creature role '{}'", cfg.quest_giver_role))?;
    let qg_fp = hall_tf.footprint_2x2(3, 2);
    let qg_id = *next_actor_id;
    *next_actor_id += 1;
    let mut qg = Actor::from_creature_def(qg_id, qg_def, qg_fp.x, qg_fp.y, next_item_id, reg)?;
    qg.facing = hall_tf.dir(0, 1);
    qg.disposition = Disposition::Friendly;
    qg.alert_state = AlertState::Unaware;
    qg.watches_property = false;
    actors.push(qg);

    // Shopkeeper inside Smithy front room at local (5, 6) facing display items (-1, 0)
    let sk_def = reg
        .first_creature_by_role(&cfg.shopkeeper_role)
        .ok_or_else(|| format!("Missing creature role '{}'", cfg.shopkeeper_role))?;
    let sk_fp = smithy_tf.footprint_2x2(5, 6);
    let shopkeeper_id = *next_actor_id;
    *next_actor_id += 1;
    let mut sk = Actor::from_creature_def(
        shopkeeper_id,
        sk_def,
        sk_fp.x,
        sk_fp.y,
        next_item_id,
        reg,
    )?;
    sk.facing = smithy_tf.dir(-1, 0);
    sk.disposition = Disposition::Friendly;
    sk.alert_state = AlertState::Unaware;
    sk.is_merchant = true;
    sk.watches_property = true;
    sk.patrol_waypoints = vec![(sk_fp.x, sk_fp.y)];

    // Procedural build-balanced shop stock (zero hardcoded item IDs, strict single-authority ownership)
    populate_procedural_shop_stock(
        rng,
        reg,
        &smithy_tf,
        &mut sk,
        &mut ground_items,
        next_item_id,
    )?;
    actors.push(sk);

    // Register Smithy doors now that shopkeeper_id is known
    let backroom_lock_dc =
        rng.gen_range(cfg.smithy_backroom_lock_dc_min..=cfg.smithy_backroom_lock_dc_max);
    doors.insert(
        smithy_front_door_id,
        DoorState {
            door_id: smithy_front_door_id,
            locked: false,
            lock_dc: 0,
            key_tag: None,
            hp: 40,
            max_hp: 40,
            broken: false,
            label: "Smithy Front Door".to_string(),
            owner_id: None,
        },
    );
    doors.insert(
        smithy_back_door_id,
        DoorState {
            door_id: smithy_back_door_id,
            locked: true,
            lock_dc: backroom_lock_dc,
            key_tag: None,
            hp: 45,
            max_hp: 45,
            broken: false,
            label: "Smithy Backroom Door".to_string(),
            owner_id: Some(shopkeeper_id),
        },
    );

    // Healer inside Apothecary at local (3, 2) facing front door (0, 1)
    let h_def = reg
        .first_creature_by_role(&cfg.healer_role)
        .ok_or_else(|| format!("Missing creature role '{}'", cfg.healer_role))?;
    let h_fp = apoth_tf.footprint_2x2(3, 2);
    let h_id = *next_actor_id;
    *next_actor_id += 1;
    let mut healer = Actor::from_creature_def(h_id, h_def, h_fp.x, h_fp.y, next_item_id, reg)?;
    healer.facing = apoth_tf.dir(0, 1);
    healer.disposition = Disposition::Friendly;
    healer.alert_state = AlertState::Unaware;
    healer.watches_property = false;
    actors.push(healer);

    // =========================================================================
    // 8. Neutral Watchman Patrol (strictly inside village perimeter, 3-5 waypoints,
    //    mutually reachable, doorway-clear, tick-0 zero LOS onto shop's stealth alley,
    //    anchored beside the Sparring Yard with automatic fallback)
    // =========================================================================
    let outdoor_reach = bfs_outdoor_2x2_all(&grid, player_fp);
    let mut patrol_pool: Vec<(i32, i32)> = outdoor_reach
        .iter()
        .copied()
        .filter(|&(x, y)| {
            if y < village_perimeter_y {
                return false;
            }
            let fp = Footprint::new(x, y, 2, 2);
            if !grid.can_place_footprint(fp) {
                return false;
            }
            if fp
                .tiles()
                .into_iter()
                .any(|(tx, ty)| grid.get_building_id(tx, ty).is_some())
            {
                return false;
            }
            if fp.overlaps(gate_portal.footprint())
                || fp.overlaps(gate_return_fp)
                || fp.overlaps(player_fp)
                || yard_ext_rect.overlaps_fp(fp)
                || smithy_alley_rect.overlaps_fp(fp)
                || fp.edge_distance(smithy_approach_fp) <= 2
            {
                return false;
            }
            if is_near_any_door(fp, 2) {
                return false;
            }
            fp.tiles().into_iter().any(|t| village_road_tiles.contains(&t))
        })
        .collect();

    if patrol_pool.len() < cfg.watchman_waypoints_min {
        return Err("insufficient doorway-clear road tiles for Watchman patrol".into());
    }

    // Tick-0 start waypoint must have ZERO LOS onto the locked backroom door AND shadowed approach
    let mut start_pool: Vec<(i32, i32)> = patrol_pool
        .iter()
        .copied()
        .filter(|&(x, y)| {
            let fp = Footprint::new(x, y, 2, 2);
            if fp.edge_distance(player_fp) < 2 {
                return false;
            }
            let sees_approach = has_line_of_sight(&grid, fp, smithy_approach_fp);
            let sees_door = back_door_world_tiles
                .iter()
                .any(|&(dx, dy)| has_line_of_sight(&grid, fp, Footprint::new(dx, dy, 1, 1)));
            !sees_approach && !sees_door
        })
        .collect();

    if start_pool.is_empty() {
        return Err("no tick-0 stealth-alley-clear Watchman start waypoint found".into());
    }
    // Prefer anchoring Watchman Bram near the Sparring Yard entrance while preserving seed diversity;
    // falls back cleanly to any valid village-interior LOS-clear start waypoint if Smithy alley LOS conflicts.
    let mut near_yard_starts: Vec<(i32, i32)> = start_pool
        .iter()
        .copied()
        .filter(|&(x, y)| Footprint::new(x, y, 2, 2).edge_distance(yard_entrance_apron) <= 7)
        .collect();
    let w_start_choice = if !near_yard_starts.is_empty() {
        near_yard_starts.shuffle(rng);
        near_yard_starts[0]
    } else {
        start_pool.shuffle(rng);
        start_pool[0]
    };
    let wp_target = rng.gen_range(cfg.watchman_waypoints_min..=cfg.watchman_waypoints_max);
    let mut waypoints: Vec<(i32, i32)> = vec![w_start_choice];

    patrol_pool.shuffle(rng);
    let mut spacing = cfg.watchman_min_waypoint_spacing;
    while waypoints.len() < wp_target && spacing >= 2 {
        for &(cx, cy) in &patrol_pool {
            if waypoints.len() >= wp_target {
                break;
            }
            let cfp = Footprint::new(cx, cy, 2, 2);
            let far_enough = waypoints
                .iter()
                .all(|&(wx, wy)| cfp.edge_distance(Footprint::new(wx, wy, 2, 2)) >= spacing);
            if far_enough {
                waypoints.push((cx, cy));
            }
        }
        spacing -= 1;
    }
    if waypoints.len() < cfg.watchman_waypoints_min {
        return Err(format!(
            "selected only {} Watchman waypoints (min {})",
            waypoints.len(),
            cfg.watchman_waypoints_min
        ));
    }

    let w_def = reg
        .first_creature_by_role(&cfg.watchman_role)
        .ok_or_else(|| format!("Missing creature role '{}'", cfg.watchman_role))?;
    let w_id = *next_actor_id;
    *next_actor_id += 1;
    let w_start = waypoints[0];
    let mut watch = Actor::from_creature_def(w_id, w_def, w_start.0, w_start.1, next_item_id, reg)?;
    let dx0 = (waypoints[1].0 - w_start.0).signum();
    let dy0 = (waypoints[1].1 - w_start.1).signum();
    watch.facing = if dx0 != 0 {
        (dx0, 0)
    } else if dy0 != 0 {
        (0, dy0)
    } else {
        (1, 0)
    };
    watch.disposition = Disposition::Friendly;
    watch.alert_state = AlertState::Unaware;
    watch.watches_property = true;
    watch.patrol_waypoints = waypoints;
    watch.patrol_index = 0;
    watch.patrol_dir = 1;
    watch.patrol_wait_until_tick = 0;
    watch.patrol_scan_step = 0;
    actors.push(watch);

    // --- Ironcrown Bridge Tollmen guarding the Ashwater Bridge ---
    let place_bridge_bandit = |role_opt: Option<&str>,
                               pref_positions: &[(i32, i32)],
                               facing: (i32, i32),
                               actors: &mut Vec<Actor>,
                               next_actor_id: &mut u64,
                               next_item_id: &mut u64|
     -> Result<(), String> {
        let Some(role) = role_opt else {
            return Ok(());
        };
        let cdef = reg
            .first_creature_by_role(role)
            .ok_or_else(|| format!("Missing creature role '{role}'"))?;
        let keeps_village_connected = |cand_fp: Footprint| -> bool {
            let mut visited = BTreeSet::new();
            let mut q = VecDeque::new();
            visited.insert((player_spawn.0, player_spawn.1));
            q.push_back(player_spawn);
            while let Some((cx, cy)) = q.pop_front() {
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let nx = cx + dx;
                    let ny = cy + dy;
                    if visited.contains(&(nx, ny)) {
                        continue;
                    }
                    let nfp = Footprint::new(nx, ny, 2, 2);
                    if nfp.overlaps(cand_fp)
                        || nfp.overlaps(gate_portal.footprint())
                        || !grid.can_place_footprint(nfp)
                        || actors.iter().any(|a| !a.is_player && a.patrol_waypoints.is_empty() && a.footprint.overlaps(nfp))
                    {
                        continue;
                    }
                    visited.insert((nx, ny));
                    q.push_back((nx, ny));
                }
            }
            visited.contains(&(gate_return_spawn.0, gate_return_spawn.1))
                && visited.contains(&(smithy_approach_fp.x, smithy_approach_fp.y))
                && placed_buildings
                    .iter()
                    .all(|b| visited.contains(&(b.front_apron.x, b.front_apron.y)))
        };
        let is_valid_bandit_spot = |bx: i32, by: i32| -> bool {
            let fp = Footprint::new(bx, by, cdef.footprint_w, cdef.footprint_h);
            grid.can_place_footprint(fp)
                && !fp.overlaps(gate_portal.footprint())
                && !fp.overlaps(gate_return_fp)
                && fp.tiles().into_iter().all(|(tx, ty)| {
                    grid.get_building_id(tx, ty).is_none()
                        && !spine_reserved.contains(&(tx, ty))
                        && !grid.is_shadow(tx, ty)
                })
                && !placed_buildings.iter().any(|b| {
                    b.front_apron.overlaps(fp)
                        || b.door_tiles
                            .iter()
                            .any(|&(dx, dy)| fp.edge_distance(Footprint::new(dx, dy, 1, 1)) < 2)
                })
                && !actors.iter().any(|a| {
                    a.footprint.overlaps(fp)
                        || a.patrol_waypoints
                            .iter()
                            .any(|&(wx, wy)| Footprint::new(wx, wy, a.footprint.w, a.footprint.h).overlaps(fp))
                })
                && keeps_village_connected(fp)
        };
        let mut chosen = pref_positions
            .iter()
            .copied()
            .find(|&(bx, by)| is_valid_bandit_spot(bx, by));
        if chosen.is_none() {
            let mut best: Option<(i32, (i32, i32))> = None;
            for by in 4..=5 {
                for bx in (gate_x - 4).max(1)..=(gate_x + 4).min(w - 3) {
                    if is_valid_bandit_spot(bx, by) {
                        let d = (bx - gate_x).abs() + (by - 4).abs();
                        if best.is_none_or(|(bd, _)| d < bd) {
                            best = Some((d, (bx, by)));
                        }
                    }
                }
            }
            chosen = best.map(|(_, pos)| pos);
        }
        if let Some((bx, by)) = chosen {
            let bid = *next_actor_id;
            *next_actor_id += 1;
            let mut bandit = Actor::from_creature_def(bid, cdef, bx, by, next_item_id, reg)?;
            bandit.facing = facing;
            bandit.disposition = Disposition::Neutral;
            bandit.alert_state = AlertState::Unaware;
            actors.push(bandit);
        }
        Ok(())
    };

    place_bridge_bandit(
        cfg.bridge_tollkeeper_role.as_deref(),
        &[
            (gate_x - 2, 4),
            (gate_x - 2, 5),
            (gate_x - 3, 4),
            (gate_x + 2, 4),
        ],
        (0, 1),
        &mut actors,
        next_actor_id,
        next_item_id,
    )?;
    place_bridge_bandit(
        cfg.bridge_guard_role.as_deref(),
        &[
            (gate_x + 2, 4),
            (gate_x + 2, 5),
            (gate_x + 3, 4),
            (gate_x - 2, 5),
        ],
        (0, 1),
        &mut actors,
        next_actor_id,
        next_item_id,
    )?;

    Ok(GeneratedVillage {
        slice: GeneratedSlice {
            grid,
            actors,
            ground_items,
            props,
        },
        doors,
        portals: vec![gate_portal],
        sub_regions,
        sparring_yard_bounds,
        archetype_id,
        character_spec: Some(norm_spec),
        starting_weapons,
        player_spawn,
        gate_return_spawn,
        attempts_used: attempt_num,
    })
}

/// Fast local openness check: if every tile in the 5x5 neighborhood around `(cx, cy)` (excluding
/// `(cx, cy)` itself) is open outdoor `Floor`, placing a single `1x1` solid prop at `(cx, cy)`
/// cannot disconnect any `2x2` outdoor path (the surrounding 2-wide ring stays fully navigable).
fn is_locally_open_5x5(grid: &TileGrid, cx: i32, cy: i32) -> bool {
    let w = grid.width as i32;
    let h = grid.height as i32;
    if cx < 2 || cy < 2 || cx >= w - 2 || cy >= h - 2 {
        return false;
    }
    for dy in -2..=2 {
        for dx in -2..=2 {
            if dx == 0 && dy == 0 {
                continue;
            }
            let tx = cx + dx;
            let ty = cy + dy;
            if grid.get(tx, ty) != Some(TileKind::Floor) || grid.get_building_id(tx, ty).is_some() {
                return false;
            }
        }
    }
    true
}

/// Populates the Smithy's front displays, sealed backroom vault, and virtual merchant stock
/// purely from `ContentRegistry` attributes (zero hardcoded item IDs) while enforcing single-
/// authority ownership and build-balanced playstyle coverage on every seed.
fn populate_procedural_shop_stock(
    rng: &mut ChaCha8Rng,
    reg: &ContentRegistry,
    smithy_tf: &BuildingTransform,
    shopkeeper: &mut Actor,
    ground_items: &mut Vec<GroundItem>,
    next_item_id: &mut u64,
) -> Result<(), String> {
    let cfg = &reg.village_gen;
    let shop_id = shopkeeper.id;

    // Collect attribute-filtered pools in canonical sorted order before shuffling with `rng`
    let mut heavy_weapons: Vec<&str> = reg
        .weapons
        .values()
        .filter(|w| w.droppable && w.base_value > 0 && w.min_strength >= cfg.heavy_strength_min)
        .map(|w| w.id.as_str())
        .collect();
    heavy_weapons.sort();

    let mut heavy_armour: Vec<&str> = reg
        .armour
        .values()
        .filter(|a| a.base_value > 0 && a.min_strength >= cfg.heavy_strength_min)
        .map(|a| a.id.as_str())
        .collect();
    heavy_armour.sort();

    let mut low_noise_armour: Vec<&str> = reg
        .armour
        .values()
        .filter(|a| {
            a.base_value > 0 && a.min_strength == 0 && a.base_noise <= cfg.low_noise_armour_max
        })
        .map(|a| a.id.as_str())
        .collect();
    low_noise_armour.sort();

    let mut stealth_tools: Vec<&str> = reg
        .accessories
        .values()
        .filter(|a| a.base_value > 0 && a.stealth_bonus > 0)
        .map(|a| a.id.as_str())
        .collect();
    stealth_tools.sort();

    let mut social_accessories: Vec<&str> = reg
        .accessories
        .values()
        .filter(|a| a.base_value > 0 && a.persuasion_bonus > 0)
        .map(|a| a.id.as_str())
        .collect();
    social_accessories.sort();

    let mut high_value_stealth_or_utility: Vec<&str> = reg
        .accessories
        .values()
        .filter(|a| a.base_value >= 35)
        .map(|a| a.id.as_str())
        .collect();
    high_value_stealth_or_utility.sort();

    let mut general_accessories: Vec<&str> = reg
        .accessories
        .values()
        .filter(|a| a.base_value > 0 && a.loot_tier > 0)
        .map(|a| a.id.as_str())
        .collect();
    general_accessories.sort();

    let mut stealth_or_ranged_weapons: Vec<&str> = reg
        .weapons
        .values()
        .filter(|w| w.droppable && w.base_value > 0 && (w.backstab_bonus_mult > 0.0 || w.is_ranged))
        .map(|w| w.id.as_str())
        .collect();
    stealth_or_ranged_weapons.sort();

    let mut all_sellable_weapons: Vec<&str> = reg
        .weapons
        .values()
        .filter(|w| w.droppable && w.base_value > 0)
        .map(|w| w.id.as_str())
        .collect();
    all_sellable_weapons.sort();

    let mut healing_consumables: Vec<&str> = reg
        .consumables
        .values()
        .filter(|c| c.base_value > 0 && c.heal_hp > 0)
        .map(|c| c.id.as_str())
        .collect();
    healing_consumables.sort();

    let mut ammo_ids: Vec<&str> = reg
        .ammo
        .values()
        .filter(|a| a.base_value > 0)
        .map(|a| a.id.as_str())
        .collect();
    ammo_ids.sort();

    heavy_weapons.shuffle(rng);
    heavy_armour.shuffle(rng);
    low_noise_armour.shuffle(rng);
    stealth_tools.shuffle(rng);
    social_accessories.shuffle(rng);
    high_value_stealth_or_utility.shuffle(rng);
    general_accessories.shuffle(rng);
    stealth_or_ranged_weapons.shuffle(rng);
    all_sellable_weapons.shuffle(rng);
    healing_consumables.shuffle(rng);
    ammo_ids.shuffle(rng);

    // -------------------------------------------------------------------------
    // A. Sealed Backroom Vault (1-2 high-value owned physical items)
    //    Always includes >= 1 high-value low-STR (min_strength == 0) item so a
    //    stealth build can steal & immediately equip it, plus optional 2nd vault prize.
    // -------------------------------------------------------------------------
    let vault_count = rng.gen_range(cfg.smithy_backroom_loot_min..=cfg.smithy_backroom_loot_max);
    let mut vault_defs: Vec<&str> = Vec::new();
    // Slot 1: high-value stealth/utility accessory (always min_strength == 0)
    if let Some(&id) = stealth_tools
        .iter()
        .find(|&&a| {
            reg.accessories
                .get(a)
                .is_some_and(|d| d.slot_kind == AccessoryKind::Cloak)
        })
        .or_else(|| high_value_stealth_or_utility.first())
    {
        vault_defs.push(id);
    }
    if vault_count >= 2 {
        // Slot 2: vary between a heavy STR weapon, high-tier plate armour, or high-value accessory
        let roll = rng.gen_range(0..3u32);
        let second = match roll {
            0 => heavy_weapons.first().copied(),
            1 => heavy_armour
                .iter()
                .find(|&&a| {
                    reg.armour
                        .get(a)
                        .is_some_and(|d| d.base_value >= 48)
                })
                .copied()
                .or_else(|| heavy_armour.first().copied()),
            _ => high_value_stealth_or_utility
                .iter()
                .find(|&&a| !vault_defs.contains(&a))
                .copied(),
        };
        if let Some(id) = second {
            vault_defs.push(id);
        }
    }

    let mut backroom_slots = vec![(3, 2), (5, 2), (4, 3), (6, 2), (2, 3)];
    backroom_slots.shuffle(rng);
    for (idx, def_id) in vault_defs.iter().enumerate() {
        let (u, v) = backroom_slots[idx % backroom_slots.len()];
        let (gx, gy) = smithy_tf.tile(u, v);
        let iid = *next_item_id;
        *next_item_id += 1;
        let mut item = reg.instantiate_by_id(iid, def_id, None)?;
        item.owner_id = Some(shop_id);
        ground_items.push(GroundItem { x: gx, y: gy, item });
    }

    // -------------------------------------------------------------------------
    // B. Front Sales Room Display Items (3-5 owned physical items in Shopkeeper's LOS)
    //    Every tile in front_slots lies directly in front of Shopkeeper (5, 6) facing (-1, 0).
    // -------------------------------------------------------------------------
    let display_count = rng.gen_range(cfg.smithy_front_display_min..=cfg.smithy_front_display_max);
    let mut display_defs: Vec<&str> = Vec::new();
    // Guarantee >= 1 low-STR display item so any build can legally buy & equip from the floor
    if let Some(&id) = stealth_tools
        .iter()
        .find(|&&a| !vault_defs.contains(&a))
        .or_else(|| social_accessories.first())
        .or_else(|| stealth_or_ranged_weapons.first())
    {
        display_defs.push(id);
    }
    // Add a heavy STR weapon (distinct from vault if possible)
    if let Some(&id) = heavy_weapons
        .iter()
        .find(|&&w| !vault_defs.contains(&w))
        .or_else(|| heavy_weapons.first())
    {
        display_defs.push(id);
    }
    // Add a heavy STR armour upgrade
    if let Some(&id) = heavy_armour
        .iter()
        .find(|&&a| !vault_defs.contains(&a))
        .or_else(|| heavy_armour.first())
    {
        display_defs.push(id);
    }
    // Fill remaining front display slots with varied persuasion/ranged/low-noise gear
    let mut display_extras: Vec<&str> = Vec::new();
    if let Some(&id) = social_accessories.first() {
        display_extras.push(id);
    }
    if let Some(&id) = stealth_or_ranged_weapons.first() {
        display_extras.push(id);
    }
    if let Some(&id) = low_noise_armour.first() {
        display_extras.push(id);
    }
    if let Some(&id) = general_accessories.first() {
        display_extras.push(id);
    }
    display_extras.shuffle(rng);
    for id in display_extras {
        if display_defs.len() >= display_count {
            break;
        }
        if !display_defs.contains(&id) && !vault_defs.contains(&id) {
            display_defs.push(id);
        }
    }

    let mut front_slots = vec![(2, 6), (2, 7), (3, 5), (2, 5), (3, 7)];
    front_slots.shuffle(rng);
    for (idx, def_id) in display_defs.iter().enumerate() {
        let (u, v) = front_slots[idx % front_slots.len()];
        let (gx, gy) = smithy_tf.tile(u, v);
        let iid = *next_item_id;
        *next_item_id += 1;
        let mut item = reg.instantiate_by_id(iid, def_id, None)?;
        item.owner_id = Some(shop_id);
        ground_items.push(GroundItem { x: gx, y: gy, item });
    }

    // Track all def_ids already represented physically so virtual stock covers all guarantees cleanly
    let mut covered: BTreeSet<&str> = BTreeSet::new();
    for &id in vault_defs.iter().chain(display_defs.iter()) {
        covered.insert(id);
    }

    let mut push_stock = |def_id: &str| -> Result<(), String> {
        let iid = *next_item_id;
        *next_item_id += 1;
        let mut item = reg.instantiate_by_id(iid, def_id, None)?;
        item.owner_id = Some(shop_id);
        shopkeeper.shop_stock.push(item);
        Ok(())
    };

    // -------------------------------------------------------------------------
    // C. Guaranteed Build-Balanced Virtual Stock (single-authority separate instances)
    // -------------------------------------------------------------------------
    // 1. Heavy STR weapon & armour (guarantee >= 1 additional heavy armour piece of varied zone)
    if !covered.iter().any(|&id| heavy_weapons.contains(&id)) {
        if let Some(&id) = heavy_weapons.first() {
            push_stock(id)?;
            covered.insert(id);
        }
    }
    if let Some(&id) = heavy_armour
        .iter()
        .find(|&&a| {
            !covered.contains(a)
                && reg
                    .armour
                    .get(a)
                    .is_some_and(|d| matches!(d.zone, HitZone::Torso | HitZone::Head | HitZone::Legs))
        })
        .or_else(|| heavy_armour.iter().find(|&&a| !covered.contains(a)))
        .or_else(|| heavy_armour.first())
    {
        push_stock(id)?;
        covered.insert(id);
    }

    // 2. Stealth/lockpicking tools, ammo, and low-noise cloth/stealth gear
    if !covered.iter().any(|&id| stealth_tools.contains(&id)) {
        if let Some(&id) = stealth_tools.first() {
            push_stock(id)?;
            covered.insert(id);
        }
    }
    // Always stock at least 1 stealth tool in accessible stock/display even if cloak is in vault
    let has_accessible_stealth_tool = display_defs.iter().any(|id| stealth_tools.contains(id));
    if !has_accessible_stealth_tool {
        if let Some(&id) = stealth_tools
            .iter()
            .find(|&&a| !vault_defs.contains(&a))
            .or_else(|| stealth_tools.first())
        {
            push_stock(id)?;
            covered.insert(id);
        }
    }
    if !covered.iter().any(|&id| low_noise_armour.contains(&id)) {
        if let Some(&id) = low_noise_armour.first() {
            push_stock(id)?;
            covered.insert(id);
        }
    }
    if !covered
        .iter()
        .any(|&id| stealth_or_ranged_weapons.contains(&id))
    {
        if let Some(&id) = stealth_or_ranged_weapons.first() {
            push_stock(id)?;
            covered.insert(id);
        }
    }
    let ammo_bundles = rng.gen_range(1..=3usize);
    for i in 0..ammo_bundles {
        if let Some(&aid) = ammo_ids.get(i % ammo_ids.len().max(1)) {
            push_stock(aid)?;
        }
    }

    // 3. Persuasion/social accessory & healing consumables
    if !covered.iter().any(|&id| social_accessories.contains(&id)) {
        if let Some(&id) = social_accessories.first() {
            push_stock(id)?;
            covered.insert(id);
        }
    }
    // At least 2 healing consumables, varied mix across seeds
    for &cid in &healing_consumables {
        let count = rng.gen_range(1..=2usize);
        for _ in 0..count {
            push_stock(cid)?;
        }
    }

    // 4. Seed-varied extra stock items across weapons, armour, accessories
    let extra_count = rng.gen_range(cfg.shop_stock_extra_min..=cfg.shop_stock_extra_max);
    let mut extra_pool: Vec<&str> = Vec::new();
    extra_pool.extend(all_sellable_weapons.iter().copied());
    extra_pool.extend(heavy_armour.iter().copied());
    extra_pool.extend(low_noise_armour.iter().copied());
    extra_pool.extend(general_accessories.iter().copied());
    extra_pool.shuffle(rng);
    let mut extras_added = 0usize;
    for id in extra_pool {
        if extras_added >= extra_count {
            break;
        }
        if !covered.contains(id) {
            push_stock(id)?;
            covered.insert(id);
            extras_added += 1;
        }
    }

    Ok(())
}

/// Multi-source cardinal BFS computing exact Manhattan distance to the nearest tile in `sources`.
fn compute_manhattan_dist_grid(w: i32, h: i32, sources: &BTreeSet<(i32, i32)>) -> Vec<i32> {
    let mut dist = vec![999i32; (w * h) as usize];
    let mut queue = VecDeque::new();
    for &(sx, sy) in sources {
        if sx >= 0 && sy >= 0 && sx < w && sy < h {
            dist[(sy * w + sx) as usize] = 0;
            queue.push_back((sx, sy));
        }
    }
    while let Some((cx, cy)) = queue.pop_front() {
        let cd = dist[(cy * w + cx) as usize];
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let nx = cx + dx;
            let ny = cy + dy;
            if nx >= 0 && ny >= 0 && nx < w && ny < h {
                let idx = (ny * w + nx) as usize;
                if dist[idx] > cd + 1 {
                    dist[idx] = cd + 1;
                    queue.push_back((nx, ny));
                }
            }
        }
    }
    dist
}

/// Outdoor-only 2x2 BFS (never enters buildings or crosses doors).
fn bfs_outdoor_2x2_all(grid: &TileGrid, start: Footprint) -> BTreeSet<(i32, i32)> {
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    let can_stand = |fp: Footprint| -> bool {
        grid.can_place_footprint(fp)
            && fp
                .tiles()
                .into_iter()
                .all(|(tx, ty)| grid.get_building_id(tx, ty).is_none())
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

/// Shortest outdoor 2x2 path from `start` to any footprint satisfying `goal`.
fn bfs_outdoor_2x2_path<F>(grid: &TileGrid, start: Footprint, goal: F) -> Option<Vec<Footprint>>
where
    F: Fn(Footprint) -> bool,
{
    let can_stand = |fp: Footprint| -> bool {
        grid.can_place_footprint(fp)
            && fp
                .tiles()
                .into_iter()
                .all(|(tx, ty)| grid.get_building_id(tx, ty).is_none())
    };
    if !can_stand(start) {
        return None;
    }
    if goal(start) {
        return Some(vec![start]);
    }
    let mut parent: BTreeMap<(i32, i32), (i32, i32)> = BTreeMap::new();
    let mut queue = VecDeque::new();
    parent.insert((start.x, start.y), (start.x, start.y));
    queue.push_back((start.x, start.y));

    let mut found = None;
    while let Some((cx, cy)) = queue.pop_front() {
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let nx = cx + dx;
            let ny = cy + dy;
            if parent.contains_key(&(nx, ny)) {
                continue;
            }
            let cand = Footprint::new(nx, ny, start.w, start.h);
            if !can_stand(cand) {
                continue;
            }
            parent.insert((nx, ny), (cx, cy));
            if goal(cand) {
                found = Some((nx, ny));
                break;
            }
            queue.push_back((nx, ny));
        }
        if found.is_some() {
            break;
        }
    }

    let mut cur = found?;
    let mut out = Vec::new();
    while cur != (start.x, start.y) {
        out.push(Footprint::new(cur.0, cur.1, start.w, start.h));
        cur = parent[&cur];
    }
    out.push(start);
    out.reverse();
    Some(out)
}
