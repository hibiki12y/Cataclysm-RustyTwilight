//! BN item::effective_dps, shared by the survivor's item card and NPCs.
//! Damage pairs are (ordinary, critical), first at full speed and then
//! with the reduced damage of Rapid Strike. Misses cost the full time.

/// Hits in 10000 blows for an accuracy of -20..=20 against the defense.
const HITS: [u16; 41] = [
    0, 1, 2, 3, 7, 13, 26, 47, 82, 139, 228, 359, 548, 808, 1151, 1587, 2119, 2743, 3446, 4207,
    5000, 5793, 6554, 7257, 7881, 8413, 8849, 9192, 9452, 9641, 9772, 9861, 9918, 9953, 9974, 9987,
    9993, 9997, 9998, 9999, 10000,
];

/// BN cuts the difference towards zero before it looks it up.
fn chance(accuracy: f64) -> f64 {
    f64::from(HITS[((accuracy as i32).clamp(-20, 20) + 20) as usize])
}

/// Expected damage per second against one body.
pub(in crate::world) fn effective_dps(
    accuracy: f64,
    dodge: f64,
    cost: u32,
    critical: [f64; 2],
    hits: [(f64, f64); 2],
    rapid: bool,
) -> f64 {
    let all = chance(accuracy - dodge);
    let high = chance(accuracy - 1.5 * dodge) * all / 10000.0;
    let low = (all - high).max(0.0);
    let crits = (low * critical[0] + high * critical[1]).min(all);
    let moves = f64::from(cost);
    let mut time = (10000.0 - all) * moves;
    let mut damage = 0.0;
    for (strikes, crit) in [(crits, 1), (all - crits, 0)] {
        let full = if crit == 1 { hits[0].1 } else { hits[0].0 };
        let quick = if crit == 1 { hits[1].1 } else { hits[1].0 };
        if rapid {
            time += strikes * moves * (0.5 + 0.33);
            damage += strikes * (0.5 * full + 0.5 * quick);
        } else {
            time += strikes * moves;
            damage += strikes * full;
        }
    }
    damage * 100.0 / time
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table of BN is a normal distribution: it starts at 0, has half of
    /// the hits at an even chance and ends at all of them.
    #[test]
    fn the_hit_table_is_the_one_of_bn() {
        assert_eq!([HITS[0], HITS[20], HITS[40]], [0, 5000, 10000]);
        assert!(HITS.windows(2).all(|w| w[0] <= w[1]));
    }
}
