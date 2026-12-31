//! Continuous geography on absolute overmap tiles. The world seed selects
//! one horizontal slice of the 3D simplex field for all neighboring maps.

#[derive(Clone, Copy, Debug)]
pub(super) struct Noise {
    z: f32,
}

impl Noise {
    pub(super) fn new(seed: u64) -> Self {
        Self {
            z: (seed % 32_768) as f32,
        }
    }

    pub(super) fn forest(&self, x: i32, y: i32) -> f32 {
        let cover = self.sample::<8>(x, y, 0.03);
        let gaps = self.sample::<12>(x, y, 0.07);
        (cover * cover - 0.5 * gaps.powf(3.0)).max(0.0)
    }

    pub(super) fn floodplain(&self, x: i32, y: i32) -> f32 {
        let value = self.sample::<8>(x, y, 0.05);
        value * value
    }

    pub(super) fn lake(&self, x: i32, y: i32) -> f32 {
        self.sample::<16>(x, y, 0.002).powf(4.0)
    }

    /// Each octave doubles frequency and halves amplitude. The sum of the
    /// weights is 2 - 2^(1-N). BN scales the weighted mean to the unit interval.
    fn sample<const N: usize>(&self, x: i32, y: i32, scale: f32) -> f32 {
        let mut x = x as f32 * scale;
        let mut y = y as f32 * scale;
        let mut z = self.z * scale;
        let mut weight = 1.0;
        let mut total = 0.0;
        for _ in 0..N {
            total += simplex(x, y, z) * weight;
            weight *= 0.5;
            x *= 2.0;
            y *= 2.0;
            z *= 2.0;
        }
        let weights = 2.0 - 2.0 / (1u32 << N) as f32;
        total / weights * 0.5 + 0.5
    }
}

/// Ken Perlin's fixed permutation. Addressing it modulo 256 also covers
/// negative lattice coordinates without duplicating the table.
const PERMUTATION: [u8; 256] = [
    151, 160, 137, 91, 90, 15, 131, 13, 201, 95, 96, 53, 194, 233, 7, 225, 140, 36, 103, 30, 69,
    142, 8, 99, 37, 240, 21, 10, 23, 190, 6, 148, 247, 120, 234, 75, 0, 26, 197, 62, 94, 252, 219,
    203, 117, 35, 11, 32, 57, 177, 33, 88, 237, 149, 56, 87, 174, 20, 125, 136, 171, 168, 68, 175,
    74, 165, 71, 134, 139, 48, 27, 166, 77, 146, 158, 231, 83, 111, 229, 122, 60, 211, 133, 230,
    220, 105, 92, 41, 55, 46, 245, 40, 244, 102, 143, 54, 65, 25, 63, 161, 1, 216, 80, 73, 209, 76,
    132, 187, 208, 89, 18, 169, 200, 196, 135, 130, 116, 188, 159, 86, 164, 100, 109, 198, 173,
    186, 3, 64, 52, 217, 226, 250, 124, 123, 5, 202, 38, 147, 118, 126, 255, 82, 85, 212, 207, 206,
    59, 227, 47, 16, 58, 17, 182, 189, 28, 42, 223, 183, 170, 213, 119, 248, 152, 2, 44, 154, 163,
    70, 221, 153, 101, 155, 167, 43, 172, 9, 129, 22, 39, 253, 19, 98, 108, 110, 79, 113, 224, 232,
    178, 185, 112, 104, 218, 246, 97, 228, 251, 34, 242, 193, 238, 210, 144, 12, 191, 179, 162,
    241, 81, 51, 145, 235, 249, 14, 239, 107, 49, 192, 214, 31, 181, 199, 106, 157, 184, 84, 204,
    176, 115, 121, 50, 45, 127, 4, 150, 254, 138, 236, 205, 93, 222, 114, 67, 29, 24, 72, 243, 141,
    128, 195, 78, 66, 215, 61, 156, 180,
];

fn permute(i: i64) -> i64 {
    i64::from(PERMUTATION[i as usize & 255])
}

/// The twelve edge midpoints of a cube, in groups of four sign combinations.
fn gradient(index: i64, x: f32, y: f32, z: f32) -> f32 {
    let (a, b) = match index % 12 {
        0..=3 => (x, y),
        4..=7 => (x, z),
        _ => (y, z),
    };
    let first = if index & 1 == 0 { a } else { -a };
    let second = if index & 2 == 0 { b } else { -b };
    first + second
}

/// On nonpositive integer boundaries BN takes the lower cell. Keep that
/// convention and use wide indices so distant high octaves cannot overflow.
fn cell(x: f32) -> i64 {
    x as i64 - i64::from(x <= 0.0)
}

fn simplex(x: f32, y: f32, z: f32) -> f32 {
    const STEP: f32 = 1.0 / 6.0;
    let skew = (x + y + z) * (1.0 / 3.0);
    let i = cell(x + skew);
    let j = cell(y + skew);
    let k = cell(z + skew);
    let unskew = (i + j + k) as f32 * STEP;
    let x = x - (i as f32 - unskew);
    let y = y - (j as f32 - unskew);
    let z = z - (k as f32 - unskew);

    let corner = |a: bool, b: bool, c: bool, offset: f32| {
        let (a, b, c) = (i64::from(a), i64::from(b), i64::from(c));
        let dx = x - a as f32 + offset;
        let dy = y - b as f32 + offset;
        let dz = z - c as f32 + offset;
        let falloff = 0.6 - dx * dx - dy * dy - dz * dz;
        if falloff <= 0.0 {
            return 0.0;
        }
        let key = permute(i + a + permute(j + b + permute(k + c)));
        let square = falloff * falloff;
        square * square * gradient(key, dx, dy, dz)
    };

    // Rank axes once. The two intermediate vertices step along the largest
    // axis, then the two largest, with ties resolved in x, y, z order.
    let xy = x >= y;
    let xz = x >= z;
    let yz = y >= z;
    let near = corner(false, false, false, 0.0);
    let first = corner(xy && xz, !xy && yz, !xz && !yz, STEP);
    let second = corner(xy || xz, !xy || yz, !xz || !yz, 2.0 * STEP);
    let far = corner(true, true, true, 3.0 * STEP);
    (near + first + second + far) * 32.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Captured from BN 6643f8feb1's overmap_noise.cpp and simplexnoise.cpp
    /// at absolute tiles on both sides of a boundary and in negative maps.
    #[test]
    fn native_geography_layers() {
        for (seed, x, y, bits) in [
            (0, 0, 0, [0x3e400000, 0x3d800000, 0x3e800000]),
            (0, 179, 178, [0, 0x3e247239, 0x3ecb7b51]),
            (42, 179, 178, [0x3da31bd6, 0x3df62a7a, 0x3e73b106]),
            (42, 180, 178, [0x3d6fa18a, 0x3dece781, 0x3e876bad]),
            (42, -1, 2, [0x3dbeb8a9, 0x3d81899b, 0x3d877e7a]),
            (32767, -179, -181, [0x3ed65f28, 0x3e56cec7, 0x3efb1eaf]),
            (999999999, 6300, -9999, [0x3d558b58, 0x3e1d59cf, 0x3e937092]),
        ] {
            let noise = Noise::new(seed);
            let actual = [noise.forest(x, y), noise.lake(x, y), noise.floodplain(x, y)];
            for (value, expected) in actual.into_iter().zip(bits.map(f32::from_bits)) {
                assert!(
                    (value - expected).abs() < 1e-7,
                    "{seed} ({x}, {y}) {value} != {expected}"
                );
            }
        }
    }
}
