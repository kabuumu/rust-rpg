use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub enum ZoneId {
    Village,
    Keep,
    Frontier,
    World,
    Dungeon,
    Shrine,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoorState {
    pub door_id: u32,
    pub locked: bool,
    pub lock_dc: u32,
    #[serde(default)]
    pub key_tag: Option<String>,
    pub hp: i32,
    pub max_hp: i32,
    #[serde(default)]
    pub broken: bool,
    pub label: String,
    #[serde(default)]
    pub owner_id: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum TileSurface {
    Default = 0,
    Cobble = 1,
    Grass = 2,
    Dirt = 3,
    WoodFloor = 4,
    KeepStone = 5,
    PlasterWall = 6,
    Water = 7,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZonePortal {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub target_zone: ZoneId,
    pub target_spawn: (i32, i32),
    #[serde(default)]
    pub target_macro: Option<(i32, i32)>,
    #[serde(default)]
    pub opens_overworld: bool,
    pub label: String,
}

impl ZonePortal {
    pub fn footprint(&self) -> Footprint {
        Footprint::new(self.x, self.y, self.w, self.h)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TileKind {
    Floor,
    Wall,
    Grate1x1,
    Pillar,
    Rubble,
    LinkedDoor { door_id: u32, open: bool },
    PropSolid,
}

impl TileKind {
    pub fn blocks_sight(self) -> bool {
        match self {
            TileKind::Wall | TileKind::Pillar => true,
            TileKind::LinkedDoor { open, .. } => !open,
            TileKind::Floor | TileKind::Grate1x1 | TileKind::Rubble | TileKind::PropSolid => false,
        }
    }

    pub fn is_passable_for(self, actor_w: u32, actor_h: u32) -> bool {
        match self {
            TileKind::Floor | TileKind::Rubble => true,
            TileKind::Wall | TileKind::Pillar | TileKind::PropSolid => false,
            TileKind::Grate1x1 => actor_w <= 1 && actor_h <= 1,
            TileKind::LinkedDoor { open, .. } => open,
        }
    }
}

/// Axis-aligned multi-tile footprint in 0.5m grid coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Footprint {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Footprint {
    pub fn new(x: i32, y: i32, w: u32, h: u32) -> Self {
        Self { x, y, w, h }
    }

    pub fn shifted(self, dx: i32, dy: i32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: self.w,
            h: self.h,
        }
    }

    pub fn tiles(self) -> Vec<(i32, i32)> {
        let mut out = Vec::with_capacity((self.w * self.h) as usize);
        for dy in 0..(self.h as i32) {
            for dx in 0..(self.w as i32) {
                out.push((self.x + dx, self.y + dy));
            }
        }
        out
    }

    pub fn contains(self, tx: i32, ty: i32) -> bool {
        tx >= self.x && tx < self.x + self.w as i32 && ty >= self.y && ty < self.y + self.h as i32
    }

    pub fn overlaps(self, other: Footprint) -> bool {
        let ax2 = self.x + self.w as i32;
        let ay2 = self.y + self.h as i32;
        let bx2 = other.x + other.w as i32;
        let by2 = other.y + other.h as i32;
        self.x < bx2 && ax2 > other.x && self.y < by2 && ay2 > other.y
    }

    pub fn center_f32(self) -> (f32, f32) {
        (
            self.x as f32 + self.w as f32 * 0.5,
            self.y as f32 + self.h as f32 * 0.5,
        )
    }

    /// Exact edge-to-edge Chebyshev distance between two multi-tile footprints.
    /// Adjacent footprints have distance 1; overlapping footprints have distance 0.
    pub fn edge_distance(self, other: Footprint) -> u32 {
        let ax1 = self.x;
        let ay1 = self.y;
        let ax2 = self.x + self.w as i32 - 1;
        let ay2 = self.y + self.h as i32 - 1;

        let bx1 = other.x;
        let by1 = other.y;
        let bx2 = other.x + other.w as i32 - 1;
        let by2 = other.y + other.h as i32 - 1;

        let dx = if ax2 < bx1 {
            bx1 - ax2
        } else if bx2 < ax1 {
            ax1 - bx2
        } else {
            0
        };
        let dy = if ay2 < by1 {
            by1 - ay2
        } else if by2 < ay1 {
            ay1 - by2
        } else {
            0
        };
        dx.max(dy) as u32
    }

    /// Exact integer squared Euclidean edge-to-edge distance between two multi-tile footprints.
    /// Avoids floating-point drift for circular noise/hearing checks.
    pub fn edge_distance_sq(self, other: Footprint) -> u32 {
        let ax1 = self.x;
        let ay1 = self.y;
        let ax2 = self.x + self.w as i32 - 1;
        let ay2 = self.y + self.h as i32 - 1;

        let bx1 = other.x;
        let by1 = other.y;
        let bx2 = other.x + other.w as i32 - 1;
        let by2 = other.y + other.h as i32 - 1;

        let dx = if ax2 < bx1 {
            bx1 - ax2
        } else if bx2 < ax1 {
            ax1 - bx2
        } else {
            0
        };
        let dy = if ay2 < by1 {
            by1 - ay2
        } else if by2 < ay1 {
            ay1 - by2
        } else {
            0
        };
        (dx * dx + dy * dy) as u32
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TileGrid {
    pub width: u32,
    pub height: u32,
    pub tiles: Vec<TileKind>,
    pub building_ids: Vec<Option<u16>>,
    pub surfaces: Vec<u8>,
    #[serde(default)]
    pub shadow_tiles: Vec<bool>,
    #[serde(default)]
    pub opaque_hazard_tiles: Vec<bool>,
    #[serde(default)]
    pub dynamic_lit_tiles: Vec<bool>,
}

impl TileGrid {
    pub fn new(width: u32, height: u32, fill: TileKind) -> Self {
        let count = (width * height) as usize;
        Self {
            width,
            height,
            tiles: vec![fill; count],
            building_ids: vec![None; count],
            surfaces: vec![TileSurface::Default as u8; count],
            shadow_tiles: vec![false; count],
            opaque_hazard_tiles: vec![false; count],
            dynamic_lit_tiles: vec![false; count],
        }
    }

    pub fn in_bounds(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as u32) < self.width && (y as u32) < self.height
    }

    pub fn idx(&self, x: i32, y: i32) -> Option<usize> {
        if self.in_bounds(x, y) {
            Some((y as u32 * self.width + x as u32) as usize)
        } else {
            None
        }
    }

    pub fn get(&self, x: i32, y: i32) -> Option<TileKind> {
        self.idx(x, y).map(|i| self.tiles[i])
    }

    pub fn set(&mut self, x: i32, y: i32, kind: TileKind) {
        if let Some(i) = self.idx(x, y) {
            self.tiles[i] = kind;
        }
    }

    pub fn get_building_id(&self, x: i32, y: i32) -> Option<u16> {
        self.idx(x, y).and_then(|i| self.building_ids[i])
    }

    pub fn set_building_id(&mut self, x: i32, y: i32, id: Option<u16>) {
        if let Some(i) = self.idx(x, y) {
            self.building_ids[i] = id;
        }
    }

    pub fn get_surface(&self, x: i32, y: i32) -> u8 {
        self.idx(x, y).map(|i| self.surfaces[i]).unwrap_or(0)
    }

    pub fn set_surface(&mut self, x: i32, y: i32, surface: TileSurface) {
        if let Some(i) = self.idx(x, y) {
            self.surfaces[i] = surface as u8;
        }
    }

    pub fn is_shadow(&self, x: i32, y: i32) -> bool {
        self.idx(x, y)
            .and_then(|i| self.shadow_tiles.get(i).copied())
            .unwrap_or(false)
    }

    pub fn set_shadow(&mut self, x: i32, y: i32, shadow: bool) {
        if let Some(i) = self.idx(x, y) {
            let need = (self.width * self.height) as usize;
            if self.shadow_tiles.len() < need {
                self.shadow_tiles.resize(need, false);
            }
            self.shadow_tiles[i] = shadow;
        }
    }

    pub fn is_opaque_hazard(&self, x: i32, y: i32) -> bool {
        self.idx(x, y)
            .and_then(|i| self.opaque_hazard_tiles.get(i).copied())
            .unwrap_or(false)
    }

    pub fn is_dynamically_lit(&self, x: i32, y: i32) -> bool {
        self.idx(x, y)
            .and_then(|i| self.dynamic_lit_tiles.get(i).copied())
            .unwrap_or(false)
    }

    /// True if terrain OR an opaque environmental hazard (such as smoke) blocks sight at `(x, y)`.
    pub fn blocks_sight_at(&self, x: i32, y: i32) -> bool {
        self.get(x, y).map(|t| t.blocks_sight()).unwrap_or(true) || self.is_opaque_hazard(x, y)
    }

    pub fn can_place_footprint(&self, fp: Footprint) -> bool {
        for (tx, ty) in fp.tiles() {
            match self.get(tx, ty) {
                Some(kind) if kind.is_passable_for(fp.w, fp.h) => {}
                _ => return false,
            }
        }
        true
    }

    /// Doorway auto-nudge for multi-tile actors moving cardinally `(dx, dy)`.
    /// If direct `(x+dx, y+dy)` is terrain-blocked, checks +/-1 perpendicular slide so an
    /// off-axis 2×2 actor glides cleanly into a 2-tile doorway without clipping walls.
    pub fn try_auto_nudge<F>(
        &self,
        fp: Footprint,
        dx: i32,
        dy: i32,
        is_actor_free: F,
    ) -> Option<Footprint>
    where
        F: Fn(Footprint) -> bool,
    {
        if (fp.w <= 1 && fp.h <= 1) || (dx != 0 && dy != 0) || (dx == 0 && dy == 0) {
            return None;
        }
        let direct = fp.shifted(dx, dy);
        if self.can_place_footprint(direct) {
            return None;
        }

        // Check that at least one tile on the leading edge of `direct` is open,
        // so we only nudge around doorway corners rather than sliding along solid walls.
        let mut leading_has_open = false;
        if dx != 0 {
            let lead_x = if dx > 0 { fp.x + fp.w as i32 } else { fp.x - 1 };
            for off_y in 0..(fp.h as i32) {
                if let Some(t) = self.get(lead_x, fp.y + off_y) {
                    if t.is_passable_for(fp.w, fp.h) {
                        leading_has_open = true;
                        break;
                    }
                }
            }
        } else {
            let lead_y = if dy > 0 { fp.y + fp.h as i32 } else { fp.y - 1 };
            for off_x in 0..(fp.w as i32) {
                if let Some(t) = self.get(fp.x + off_x, lead_y) {
                    if t.is_passable_for(fp.w, fp.h) {
                        leading_has_open = true;
                        break;
                    }
                }
            }
        }
        if !leading_has_open {
            return None;
        }

        let perps: [(i32, i32); 2] = if dx != 0 {
            [(0, -1), (0, 1)]
        } else {
            [(-1, 0), (1, 0)]
        };

        for (px, py) in perps {
            let side = fp.shifted(px, py);
            let nudged = fp.shifted(dx + px, dy + py);
            if self.can_place_footprint(side)
                && self.can_place_footprint(nudged)
                && is_actor_free(side)
                && is_actor_free(nudged)
            {
                return Some(nudged);
            }
        }
        None
    }

    pub fn door_tiles(&self, door_id: u32) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        for y in 0..(self.height as i32) {
            for x in 0..(self.width as i32) {
                if let Some(TileKind::LinkedDoor { door_id: id, .. }) = self.get(x, y) {
                    if id == door_id {
                        out.push((x, y));
                    }
                }
            }
        }
        out
    }

    /// Atomically opens or closes all tiles sharing `door_id`.
    /// Refuses to close if any living actor footprint overlaps a tile of this door.
    pub fn toggle_linked_door(
        &mut self,
        door_id: u32,
        actor_footprints: &[Footprint],
    ) -> Result<bool, String> {
        let coords = self.door_tiles(door_id);
        if coords.is_empty() {
            return Err(format!("No linked door with id {door_id}"));
        }
        let currently_open = matches!(
            self.get(coords[0].0, coords[0].1),
            Some(TileKind::LinkedDoor { open: true, .. })
        );
        let target_open = !currently_open;
        if !target_open {
            for &(tx, ty) in &coords {
                if actor_footprints.iter().any(|fp| fp.contains(tx, ty)) {
                    return Err("Cannot close door while an actor stands in the doorway".into());
                }
            }
        }
        for (tx, ty) in coords {
            self.set(
                tx,
                ty,
                TileKind::LinkedDoor {
                    door_id,
                    open: target_open,
                },
            );
        }
        Ok(target_open)
    }

    /// Finds the nearest linked door adjacent (edge distance <= 1) to `fp`.
    pub fn adjacent_door_id(&self, fp: Footprint) -> Option<u32> {
        for ty in (fp.y - 1)..=(fp.y + fp.h as i32) {
            for tx in (fp.x - 1)..=(fp.x + fp.w as i32) {
                if let Some(TileKind::LinkedDoor { door_id, .. }) = self.get(tx, ty) {
                    return Some(door_id);
                }
            }
        }
        None
    }
}
