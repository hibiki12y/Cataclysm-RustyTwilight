//! The numbers of the chores, without a world.

/// `ACTIVITY_SEARCH_DISTANCE`: how far zones are looked for, in squares.
pub(super) const RANGE: u32 = 60;
/// `zone_manager::MAX_DISTANCE`: how near a source lets the menu offer sorting.
pub(super) const MENU_RANGE: u32 = 10;

/// The moves to move one stack: 100 to pick up, 100 to put down, and 100
/// times the distance by the share of the free pockets that it fills, at
/// most 500. An item that does not fit in the free room counts as a full load.
pub(super) fn carry_moves(free_ml: u64, volume_ml: u64, distance: u16) -> u32 {
    let share = if free_ml > volume_ml {
        volume_ml as f64 / free_ml as f64
    } else {
        1.0
    };
    let moves = 200 + (100.0 * f64::from(distance) * share) as u64;
    u32::try_from(moves.min(500)).expect("capped")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cost of one stack follows BN: cut to whole moves, a full load when
    /// the item does not fit the free room, and never above 500. Each row is
    /// free room, volume and distance in squares.
    #[test]
    fn carrying_costs_what_bn_counts() {
        for (free, volume, distance, moves) in [
            (10_000, 500, 10, 250),
            (10_000, 250, 3, 207),
            (10_000, 10_000, 10, 500),
            (15_000, 1_250, 10, 283),
            (15_000, 350, 5, 211),
            (15_000, 50_000, 2, 400),
            (0, 0, 4, 500),
            (15_000, 0, 9, 200),
            (15_000, 350, 0, 200),
        ] {
            assert_eq!(
                carry_moves(free, volume, distance),
                moves,
                "{free} {volume}"
            );
        }
    }
}
