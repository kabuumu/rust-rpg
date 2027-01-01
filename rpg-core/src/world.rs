use serde::{Deserialize, Serialize};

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
