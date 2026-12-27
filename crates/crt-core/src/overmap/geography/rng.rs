//! BN's per-overmap stream. The distributions follow libstdc++ so a shuffle,
//! a building roll and the next road all consume the same draws on any host.

use crate::random::Random;

/// BN mixes signed coordinates as 32-bit words. CRT keeps the high bits of
/// its wider world seeds when starting the first SplitMix64 step.
pub(super) fn rng_seed(
    seed: u64,
    attempt: u32,
    dimension: &str,
    pos: [i32; 3],
    purpose: i32,
) -> u32 {
    let mut state = Random(seed).next();
    let words = [pos[0], pos[1], pos[2], purpose];
    for word in std::iter::once(attempt)
        .chain(dimension.bytes().map(u32::from))
        .chain(words.map(|v| v as u32))
    {
        state = Random(state.wrapping_add(u64::from(word))).next();
    }
    state as u32
}

/// Park-Miller (std::minstd_rand0) produces every value from 1 to M - 1.
const MODULUS: u64 = 2_147_483_647;
const COUNT: u64 = MODULUS - 1;

#[derive(Clone, Debug)]
pub(super) struct Rng(u64);

impl Rng {
    pub(super) fn new(seed: u32) -> Self {
        Self((u64::from(seed) % MODULUS).max(1))
    }

    pub(super) fn overmap(seed: u64, om_x: i32, om_y: i32) -> Self {
        Self::new(rng_seed(seed, 0, "", [om_x, om_y, 0], 0))
    }

    fn draw(&mut self) -> u64 {
        self.0 = self.0 * 16_807 % MODULUS;
        self.0
    }

    /// A draw in 0..bound. The C++ distribution partitions max - min into
    /// equal buckets and rejects the tail, even for a singleton range.
    fn below(&mut self, bound: u64) -> u64 {
        match bound.cmp(&COUNT) {
            std::cmp::Ordering::Less => {
                let width = (COUNT - 1) / bound;
                loop {
                    let value = self.draw() - 1;
                    if value < width * bound {
                        return value / width;
                    }
                }
            }
            std::cmp::Ordering::Equal => self.draw() - 1,
            std::cmp::Ordering::Greater => loop {
                let high = self.below((bound - 1) / COUNT + 1) * COUNT;
                let low = self.draw() - 1;
                if low < bound - high {
                    return high + low;
                }
            },
        }
    }

    pub(super) fn int(&mut self, lo: i32, hi: i32) -> i32 {
        let n = u64::from(lo.abs_diff(hi)) + 1;
        (i64::from(lo.min(hi)) + self.below(n) as i64) as i32
    }

    pub(super) fn index(&mut self, len: usize) -> usize {
        assert!(len > 0);
        self.below(len as u64) as usize
    }

    pub(super) fn one_in(&mut self, n: i32) -> bool {
        n <= 1 || self.int(0, n - 1) == 0
    }

    /// generate_canonical<double> consumes two digits, low first.
    pub(super) fn float(&mut self, lo: f64, hi: f64) -> f64 {
        let base = COUNT as f64;
        let digits = (self.draw() - 1) as f64 + (self.draw() - 1) as f64 * base;
        let unit = (digits / (base * base)).min(1.0 - f64::EPSILON / 2.0);
        unit * (hi - lo).abs() + lo.min(hi)
    }

    pub(super) fn roll_remainder(&mut self, value: f64) -> i32 {
        let fraction = value.fract().abs();
        if fraction > 0.0 && self.float(0.0, 1.0) <= fraction {
            (value.trunc() + value.signum()) as i32
        } else {
            value as i32
        }
    }

    /// BN creates a fresh normal distribution for each roll, discarding the
    /// cached first component of the polar sample.
    pub(super) fn normal(&mut self, mean: f64, sigma: f64) -> f64 {
        if sigma <= 0.0 {
            return mean;
        }
        loop {
            let x = self.float(-1.0, 1.0);
            let y = self.float(-1.0, 1.0);
            let r = x * x + y * y;
            if r > 0.0 && r <= 1.0 {
                return y * (-2.0 * r.ln() / r).sqrt() * sigma + mean;
            }
        }
    }

    /// libstdc++ packs two consecutive Fisher-Yates swaps into one draw
    /// when the largest pair of ranges fits in the engine's output.
    pub(super) fn shuffle<T>(&mut self, values: &mut [T]) {
        let n = values.len();
        if n < 2 {
            return;
        }
        if (COUNT - 1) / (n as u64) < n as u64 {
            for i in 1..n {
                values.swap(i, self.index(i + 1));
            }
            return;
        }
        let mut i = 1;
        if n & 1 == 0 {
            values.swap(i, self.index(2));
            i += 1;
        }
        while i < n {
            let pair = self.index((i + 1) * (i + 2));
            values.swap(i, pair / (i + 2));
            values.swap(i + 1, pair % (i + 2));
            i += 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Captured from BN 6643f8feb1's rng_seed.cpp, including a non-ASCII
    /// dimension and negative coordinates to pin the conversion to bytes.
    #[test]
    fn location_seeds() {
        assert_eq!(rng_seed(42, 0, "", [0; 3], 0), 3_710_245_574);
        assert_eq!(rng_seed(42, 0, "", [-1, 2, 0], 0), 3_842_069_483);
        assert_eq!(rng_seed(42, 0, "", [-1, 2, 0], 2), 1_269_641_167);
        assert_eq!(
            rng_seed(0xffff_ffff, 3, "portal/섬", [-180, 179, -2], 4),
            1_303_511_400
        );
        assert_ne!(
            rng_seed(42, 0, "", [0; 3], 0),
            rng_seed(42 + (1 << 32), 0, "", [0; 3], 0)
        );
    }

    /// Run the same mixed sequence as the native C++ probe. Checking the
    /// next raw number also detects an accidentally cached normal sample.
    #[test]
    fn native_distributions() {
        let mut rng = Rng::overmap(42, 0, 0);
        assert_eq!(rng.int(5, -3), 3);
        assert_eq!(rng.int(10, 10), 10);
        assert_eq!(rng.index(32_400), 11_824);
        assert_eq!(rng.float(2.0, 0.0), 1.1614161293440592);
        assert!((rng.normal(30.0, 50.0) - 78.7921607059109).abs() < 1e-12);
        assert!((rng.normal(20.0, 80.0) - 69.08939604302475).abs() < 1e-12);
        assert_eq!(rng.int(i32::MIN, i32::MAX), -1_684_317_476);
        assert_eq!(rng.draw(), 1_953_132_883);
    }

    /// Certain events and integer rounding skip draws in BN. Interleave
    /// them with fractional cases and compare the remaining stream.
    #[test]
    fn conditional_draws() {
        let mut rng = Rng::new(42);
        assert_eq!(rng.normal(90.0, 0.0), 90.0);
        assert_eq!(
            [0, 1, 2, 3, 4].map(|n| rng.one_in(n)),
            [true, true, true, false, false]
        );
        let values = [0.0, 9.0, 9.34, -2.5, 1.25, -8.9, 0.5];
        assert_eq!(
            values.map(|x| rng.roll_remainder(x)),
            [0, 9, 9, -2, 1, -9, 0]
        );
        assert_eq!(rng.draw(), 970_724_117);
    }

    /// Compare odd, even and overmap-sized candidate lists against
    /// std::shuffle, including the large-list fallback beyond 46,340.
    #[test]
    fn candidate_order() {
        for (size, first, last, next) in [
            (7, [4, 6, 5, 2], 3, 2_112_036_905),
            (160, [25, 85, 63, 101], 17, 750_533_332),
            (32_400, [4143, 25101, 16870, 15939], 14_807, 1_572_009_364),
            (50_000, [47279, 8658, 29019, 21158], 9554, 354_890_778),
        ] {
            let mut rng = Rng::overmap(42, 0, 0);
            let mut candidates: Vec<_> = (0..size).collect();
            rng.shuffle(&mut candidates);
            assert_eq!(candidates[..4], first);
            assert_eq!(candidates[size - 1], last);
            assert_eq!(rng.draw(), next);
        }
    }
}
