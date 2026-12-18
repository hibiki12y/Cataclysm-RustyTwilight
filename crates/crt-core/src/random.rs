//! Platform-independent SplitMix64 streams for reproducible map generation.

#[derive(Clone, Copy, Debug)]
pub(crate) struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Rejection sampling avoids modulo bias. The caller supplies a nonempty range.
    pub fn below(&mut self, bound: u64) -> u64 {
        assert!(bound != 0);
        let min = bound.wrapping_neg() % bound;
        loop {
            let value = self.next();
            if value >= min {
                return value % bound;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pin the reference stream so replays behave identically across platforms and builds.
    #[test]
    fn splitmix64_stream() {
        let mut rng = Random(0);
        assert_eq!(rng.next(), 0xe220_a839_7b1d_cdaf);
        assert_eq!(rng.next(), 0x6e78_9e6a_a1b9_65f4);
        assert_eq!(rng.next(), 0x06c4_5d18_8009_454f);
    }
}
