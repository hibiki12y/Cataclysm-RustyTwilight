//! Read only the ceiling geometry above the connected map. A roof need
//! not have a stair, and inspecting it must not add actors or a new zone.
use super::{Abs, Catalog, Nearby, Run, Source, SUB};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

type Rows = [u16; SUB as usize];
const OPEN: Rows = [(1 << SUB) - 1; SUB as usize];

#[derive(Deserialize)]
struct Ceiling {
    version: u8,
    coordinates: Abs,
    terrain: Vec<Run>,
    #[serde(default)]
    furniture: Vec<(u16, u16, String)>,
}

fn canopy(data: &Catalog, furniture: &[(u16, u16, String)]) -> Result<Rows> {
    let mut mask = [0; SUB as usize];
    for (x, y, id) in furniture {
        ensure!(*x < SUB && *y < SUB, "invalid BN canopy position");
        if data
            .furniture(id)
            .is_some_and(|f| f.flags.contains("SUN_ROOF_ABOVE"))
        {
            mask[*y as usize] |= 1 << x;
        }
    }
    Ok(mask)
}

impl Ceiling {
    fn openings(&self, data: &Catalog) -> Result<Rows> {
        let mut mask = [0; SUB as usize];
        let mut at = 0;
        for run in &self.terrain {
            let (id, count) = match run {
                Run::Single(id) => (id, 1),
                Run::Repeated(id, n) => (id, *n),
            };
            ensure!(
                count > 0 && count <= SUB * SUB - at,
                "invalid BN ceiling run"
            );
            // An unsupported terrain above an inaccessible map is opaque.
            if data
                .terrain(id)
                .is_some_and(|t| t.flags.contains("NO_FLOOR") || t.flags.contains("Z_TRANSPARENT"))
            {
                for i in at..at + count {
                    mask[(i / SUB) as usize] |= 1 << (i % SUB);
                }
            }
            at += count;
        }
        ensure!(at == SUB * SUB, "incomplete BN ceiling");
        Ok(mask)
    }
}

fn submap(area: &Nearby, at: crate::Point) -> Abs {
    let [x, y, z] = area.origin;
    [
        (x + i32::from(at.x)).div_euclid(12),
        (y + i32::from(at.y)).div_euclid(12),
        z,
    ]
}

// A cell is outside if a square in the 3×3 above it is both open and
// outside. Expand each row of the upper submap across its two neighbors.
fn outside([x, y, z]: Abs, light: &BTreeMap<Abs, Rows>) -> Option<Rows> {
    light.get(&[x, y, z + 1])?;
    let mut result = [0; SUB as usize];
    for j in -1_i32..=12 {
        let row = |dx| {
            light
                .get(&[x + dx, y + j.div_euclid(12), z + 1])
                .map_or(0, |rows| rows[j.rem_euclid(12) as usize])
        };
        let center = row(0);
        let spread = center | center >> 1 | center << 1 | row(-1) >> 11 | (row(1) & 1) << 11;
        for k in (j - 1).max(0)..=(j + 1).min(11) {
            result[k as usize] |= spread & OPEN[0];
        }
    }
    Some(result)
}

pub(super) fn read(
    source: &mut Source,
    data: &Catalog,
    start: &mut Nearby,
    floors: &mut [Nearby],
) -> Result<()> {
    let mut requested = BTreeSet::new();
    let mut canopies = BTreeMap::new();
    for area in std::iter::once(&*start)
        .chain(floors.iter())
        .filter(|a| a.origin[2] >= 0)
    {
        for c in &area.chunks {
            let key = submap(area, c.at);
            let [x, y, z] = key;
            canopies.insert(key, canopy(data, &c.furniture)?);
            // Light spreads by at most ten map squares up to OVERMAP_HEIGHT.
            // A single neighboring submap on each side covers that distance.
            for ox in (x - 1).div_euclid(2)..=(x + 1).div_euclid(2) {
                for oy in (y - 1).div_euclid(2)..=(y + 1).div_euclid(2) {
                    if z < 10 {
                        requested.insert([ox, oy, z + 1]);
                    }
                }
            }
        }
    }
    let mut visited = BTreeSet::new();
    let mut light = BTreeMap::new();
    while let Some(key @ [x, y, z]) = requested.pop_first() {
        if !visited.insert(key) {
            continue;
        }
        let path = format!(
            "maps/{}.{}.{z}/{x}.{y}.{z}.map",
            x.div_euclid(32),
            y.div_euclid(32)
        );
        let Some(bytes) = source.read(&path)? else {
            continue;
        };
        let group: Vec<Ceiling> =
            serde_json::from_slice(&bytes).with_context(|| format!("invalid BN ceiling {path}"))?;
        ensure!((1..=4).contains(&group.len()), "invalid BN ceiling group");
        for c in group {
            let [sx, sy, sz] = c.coordinates;
            crate::world::bn_save::version::check(c.version.into(), "submap")?;
            ensure!(
                [sx.div_euclid(2), sy.div_euclid(2), sz] == key,
                "BN ceiling coordinates mismatch"
            );
            let openings = c.openings(data)?;
            ensure!(
                light.insert(c.coordinates, openings).is_none(),
                "duplicate BN ceiling"
            );
            canopies.insert(c.coordinates, canopy(data, &c.furniture)?);
        }
        if z < 10 {
            requested.insert([x, y, z + 1]);
        }
    }
    // A missing higher layer leaves the highest saved openings exposed.
    // A completely absent roof record retains the pre-existing terrain rule.
    let mut keys = light.keys().copied().collect::<Vec<_>>();
    keys.sort_unstable_by_key(|k| std::cmp::Reverse(k[2]));
    // `outside` passes a roof of two squares. Sunlight needs the bare column.
    let mut bare = BTreeMap::new();
    for key @ [x, y, z] in keys {
        let sky = outside(key, &light).unwrap_or(OPEN);
        let above = bare.get(&[x, y, z + 1]).copied().unwrap_or(OPEN);
        let blocked = canopies.get(&[x, y, z - 1]).copied().unwrap_or_default();
        let through = light.get_mut(&key).expect("saved ceiling");
        let mut column = above;
        for i in 0..through.len() {
            column[i] &= through[i] & !blocked[i];
            through[i] &= sky[i] & !blocked[i];
        }
        bare.insert(key, column);
    }
    for area in std::iter::once(start)
        .chain(floors)
        .filter(|a| a.origin[2] >= 0)
    {
        for i in 0..area.chunks.len() {
            let key = submap(area, area.chunks[i].at);
            let sky = outside(key, &light);
            area.chunks[i].sky = sky;
            let [x, y, z] = key;
            let column = bare.get(&[x, y, z + 1]).copied();
            area.chunks[i].bare = column.filter(|&c| sky.is_some_and(|sky| sky != c));
        }
    }
    Ok(())
}
