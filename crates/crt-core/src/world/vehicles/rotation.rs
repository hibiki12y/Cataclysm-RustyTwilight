//! BN vehicle.cpp, rotation_info and rotate_to_world / rotate_to_local.
//! At the four diagonal headings CRT supports, the gradient is exactly ±1.
//! Shear before swapping and flipping the axes. Undo those steps in reverse
//! order to recover a mount, including empty mounts beside the hull.
use super::FACINGS;
use crate::{world::gates, Direction, Wave};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum MountRotation {
    #[default]
    SquareRing,
    Shear,
}

impl MountRotation {
    pub(crate) fn of(wave: Option<Wave>) -> Self {
        if wave.is_some_and(|w| w.reaches(gates::VEH_DIAGONAL_MOUNTS)) {
            Self::Shear
        } else {
            Self::SquareRing
        }
    }

    pub(crate) fn to_world(self, mount: [i16; 2], facing: Direction) -> (i32, i32) {
        use Direction::*;
        let [x, y] = mount.map(i32::from);
        if self == Self::SquareRing {
            return ring(x, y, facing);
        }
        match facing {
            East => (x, y),
            South => (-y, x),
            West => (-x, -y),
            North => (y, -x),
            SouthEast => (x - y, x),
            SouthWest => (-x - y, x),
            NorthWest => (y - x, -x),
            NorthEast => (x + y, -x),
        }
    }

    pub(super) fn to_mount(self, [x, y]: [i32; 2], facing: Direction) -> Option<[i16; 2]> {
        use Direction::*;
        let (mx, my) = if self == Self::SquareRing {
            let k = FACINGS.iter().position(|&f| f == facing)?;
            ring(x, y, FACINGS[(8 - k) % 8])
        } else {
            match facing {
                East => (x, y),
                SouthEast => (y, y - x),
                South => (y, -x),
                SouthWest => (y, -x - y),
                West => (-x, -y),
                NorthWest => (-y, x - y),
                North => (-y, x),
                NorthEast => (-y, x + y),
            }
        };
        Some([mx.try_into().ok()?, my.try_into().ok()?])
    }
}

/// Before the diagonal mount fix, each square ring advanced by eighths.
/// Keep the exact footprint for those campaigns, including after future turns.
fn ring(x: i32, y: i32, facing: Direction) -> (i32, i32) {
    use Direction::*;
    let r = x.abs().max(y.abs());
    let (a, b) = ((x - y).clamp(-r, r), (x + y).clamp(-r, r));
    match facing {
        East => (x, y),
        SouthEast => (a, b),
        South => (-y, x),
        SouthWest => (-b, a),
        West => (-x, -y),
        NorthWest => (-a, -b),
        North => (y, -x),
        NorthEast => (b, -a),
    }
}
