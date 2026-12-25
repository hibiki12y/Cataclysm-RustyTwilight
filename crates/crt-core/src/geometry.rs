//! Local map squares. East increases x and south increases y.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Point {
    pub x: u16,
    pub y: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    NorthWest,
}

impl Direction {
    pub const ALL: [Self; 8] = [
        Self::North,
        Self::NorthEast,
        Self::East,
        Self::SouthEast,
        Self::South,
        Self::SouthWest,
        Self::West,
        Self::NorthWest,
    ];
}

impl Point {
    pub fn neighbor(self, direction: Direction) -> Option<Self> {
        use Direction::*;
        let (dx, dy) = match direction {
            North => (0, -1),
            NorthEast => (1, -1),
            East => (1, 0),
            SouthEast => (1, 1),
            South => (0, 1),
            SouthWest => (-1, 1),
            West => (-1, 0),
            NorthWest => (-1, -1),
        };
        Some(Self {
            x: self.x.checked_add_signed(dx)?,
            y: self.y.checked_add_signed(dy)?,
        })
    }

    /// BN's 2D line_to with initial slope zero. Omit the origin except for a zero-length line.
    pub fn line_to(self, to: Self) -> impl Iterator<Item = Self> {
        let (mut x, mut y) = (i32::from(self.x), i32::from(self.y));
        let (dx, dy) = (i32::from(to.x) - x, i32::from(to.y) - y);
        let (sx, sy) = (dx.signum(), dy.signum());
        let (dx, dy) = (dx.abs(), dy.abs());
        let mut error = 0;
        (0..dx.max(dy).max(1)).map(move |_| {
            // In src/math/line.cpp the minor axis advances only on a strictly positive error.
            let advance_both = dx == dy || error > 0;
            if dx > dy || advance_both {
                x += sx;
            }
            if dy > dx || advance_both {
                y += sy;
            }
            if advance_both {
                error -= dx.max(dy);
            }
            error += dx.min(dy);
            // Both axes stay between the u16 endpoints.
            Self {
                x: x as u16,
                y: y as u16,
            }
        })
    }
}
