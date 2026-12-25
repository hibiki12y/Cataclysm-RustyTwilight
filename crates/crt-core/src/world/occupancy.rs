//! Dense active-floor occupancy grids (`opt-sim-loop` `[SAFE-4]`).
//!
//! These structures are transient and never serialized. `FloorIndex` mirrors
//! the full active floor (keeping `ridden_slot()` out of the grid so tie-breaking
//! matches ascending `spawn_index` order on overlap), while `WindowGrid` and
//! `BoxGrid` provide zero-heap stack grids for bounded pursuit, line-of-fire,
//! and special-attack neighborhoods without requiring hooks across `gait.rs`
//! or direct test mutations to `World::zombies`.

use super::World;
use crate::Point;

const EMPTY_SLOT: usize = usize::MAX;
const MONSTER: u8 = 1 << 0;
const NPC: u8 = 1 << 1;
const CROWD: u8 = 1 << 2;
const INLINE_BOX: usize = 25 * 25;

/// Dense active-floor occupancy index for monsters and active-zone alive NPCs.
#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub(in crate::world) struct FloorIndex {
    width: usize,
    height: usize,
    /// Lowest non-ridden `spawn_index` on each tile, or `EMPTY_SLOT`.
    monsters: Vec<usize>,
    /// First active-zone alive NPC ID on each tile, or `0`.
    npcs: Vec<u32>,
}

#[allow(dead_code)]
impl FloorIndex {
    /// Build a full-floor index matching `zombies.iter().position(...)` and
    /// `World::npc_at(...)` on the active floor.
    pub(in crate::world) fn build(world: &World<'_>) -> Self {
        let width = usize::from(world.map.width());
        let height = usize::from(world.map.height());
        let len = width * height;
        let mut monsters = vec![EMPTY_SLOT; len];
        let mut npcs = vec![0u32; len];
        let ridden = world.ridden_slot();
        for z in &world.zombies {
            if Some(z.spawn_index) == ridden {
                continue;
            }
            if let Some(i) = cell_index(width, height, z.position) {
                if monsters[i] == EMPTY_SLOT || z.spawn_index < monsters[i] {
                    monsters[i] = z.spawn_index;
                }
            }
        }
        let zone = world.active_zone();
        for n in world.npcs() {
            if n.alive() && n.zone == zone {
                if let Some(i) = cell_index(width, height, n.position) {
                    if npcs[i] == 0 {
                        npcs[i] = n.id;
                    }
                }
            }
        }
        Self {
            width,
            height,
            monsters,
            npcs,
        }
    }

    /// Lowest `spawn_index` occupying `p`, honoring `ridden_slot()` overlap.
    pub(in crate::world) fn monster_slot_at(&self, world: &World<'_>, p: Point) -> Option<usize> {
        let i = cell_index(self.width, self.height, p)?;
        let grid = (self.monsters[i] != EMPTY_SLOT).then_some(self.monsters[i]);
        let ridden = world.ridden_slot().filter(|&slot| {
            world
                .monster_index(slot)
                .is_some_and(|idx| world.zombies[idx].position == p)
        });
        let result = match (grid, ridden) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        #[cfg(test)]
        debug_assert_eq!(
            result,
            world
                .zombies
                .iter()
                .find(|m| m.position == p)
                .map(|m| m.spawn_index)
        );
        result
    }

    /// Index into `world.zombies` matching `zombies.iter().position(|m| m.position == p)`.
    pub(in crate::world) fn monster_index_at(&self, world: &World<'_>, p: Point) -> Option<usize> {
        let slot = self.monster_slot_at(world, p)?;
        let idx = world.monster_index(slot);
        #[cfg(test)]
        debug_assert_eq!(idx, world.zombies.iter().position(|m| m.position == p));
        idx
    }

    /// Active-zone alive NPC ID at `p`, matching `World::npc_at(p).map(|n| n.id)`.
    pub(in crate::world) fn npc_id_at(&self, p: Point) -> Option<u32> {
        let i = cell_index(self.width, self.height, p)?;
        (self.npcs[i] != 0).then_some(self.npcs[i])
    }
}

fn cell_index(width: usize, height: usize, p: Point) -> Option<usize> {
    let x = usize::from(p.x);
    let y = usize::from(p.y);
    (x < width && y < height).then(|| y * width + x)
}

/// Options controlling what `WindowGrid::build` marks.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::world) struct WindowOptions {
    /// Only mark monsters with `hp > 0`.
    pub living_only: bool,
    /// When `Some(skip)`, mark `CROWD` on the 8 Chebyshev-1 neighbors of every
    /// monster whose position differs from `skip`.
    pub crowd_exclude: Option<Point>,
}

/// Zero-heap stack occupancy grid covering `[x0, x0 + side) × [y0, y0 + side)`.
pub(in crate::world) struct WindowGrid<const N: usize> {
    x0: u16,
    y0: u16,
    side: usize,
    cells: [u8; N],
}

impl<const N: usize> WindowGrid<N> {
    pub(in crate::world) fn build(
        world: &World<'_>,
        origin: Point,
        radius: u16,
        opts: WindowOptions,
    ) -> Self {
        let side = usize::from(radius) * 2 + 1;
        debug_assert!(side * side <= N);
        let x0 = origin.x.saturating_sub(radius);
        let y0 = origin.y.saturating_sub(radius);
        let mut cells = [0u8; N];
        let x_end = u32::from(x0) + side as u32;
        let y_end = u32::from(y0) + side as u32;
        for z in &world.zombies {
            if opts.living_only && z.hp == 0 {
                continue;
            }
            let zx = u32::from(z.position.x);
            let zy = u32::from(z.position.y);
            if zx >= u32::from(x0) && zx < x_end && zy >= u32::from(y0) && zy < y_end {
                let idx = (zy - u32::from(y0)) as usize * side + (zx - u32::from(x0)) as usize;
                cells[idx] |= MONSTER;
            }
            if opts.crowd_exclude.is_some_and(|skip| z.position != skip) {
                let lx = zx.saturating_sub(1);
                let hx = zx.saturating_add(1);
                let ly = zy.saturating_sub(1);
                let hy = zy.saturating_add(1);
                if hx >= u32::from(x0) && lx < x_end && hy >= u32::from(y0) && ly < y_end {
                    let y_lo = ly.max(u32::from(y0));
                    let y_hi = hy.min(y_end - 1);
                    let x_lo = lx.max(u32::from(x0));
                    let x_hi = hx.min(x_end - 1);
                    for ny in y_lo..=y_hi {
                        let row = (ny - u32::from(y0)) as usize * side;
                        for nx in x_lo..=x_hi {
                            if nx == zx && ny == zy {
                                continue;
                            }
                            cells[row + (nx - u32::from(x0)) as usize] |= CROWD;
                        }
                    }
                }
            }
        }
        let zone = world.active_zone();
        for n in world.npcs() {
            if !n.alive() || n.zone != zone {
                continue;
            }
            let nx = u32::from(n.position.x);
            let ny = u32::from(n.position.y);
            if nx >= u32::from(x0) && nx < x_end && ny >= u32::from(y0) && ny < y_end {
                let idx = (ny - u32::from(y0)) as usize * side + (nx - u32::from(x0)) as usize;
                cells[idx] |= NPC;
            }
        }
        Self {
            x0,
            y0,
            side,
            cells,
        }
    }

    fn flags(&self, p: Point) -> u8 {
        if p.x < self.x0 || p.y < self.y0 {
            return 0;
        }
        let dx = usize::from(p.x - self.x0);
        let dy = usize::from(p.y - self.y0);
        if dx >= self.side || dy >= self.side {
            return 0;
        }
        self.cells[dy * self.side + dx]
    }

    #[cfg(test)]
    pub(in crate::world) fn has_monster(&self, p: Point) -> bool {
        self.flags(p) & MONSTER != 0
    }

    pub(in crate::world) fn has_npc(&self, p: Point) -> bool {
        self.flags(p) & NPC != 0
    }

    pub(in crate::world) fn occupied(&self, p: Point) -> bool {
        self.flags(p) & (MONSTER | NPC) != 0
    }

    pub(in crate::world) fn crowded(&self, p: Point) -> bool {
        self.flags(p) & CROWD != 0
    }
}

/// Occupancy grid over an arbitrary point bounding box (inline up to 25×25).
pub(in crate::world) struct BoxGrid {
    x0: u16,
    y0: u16,
    width: usize,
    height: usize,
    inline: [u8; INLINE_BOX],
    heap: Vec<u8>,
}

impl BoxGrid {
    pub(in crate::world) fn for_points(world: &World<'_>, points: &[Point]) -> Self {
        let Some(&first) = points.first() else {
            return Self {
                x0: 0,
                y0: 0,
                width: 0,
                height: 0,
                inline: [0; INLINE_BOX],
                heap: Vec::new(),
            };
        };
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (first.x, first.x, first.y, first.y);
        for &p in &points[1..] {
            min_x = min_x.min(p.x);
            max_x = max_x.max(p.x);
            min_y = min_y.min(p.y);
            max_y = max_y.max(p.y);
        }
        let width = usize::from(max_x - min_x) + 1;
        let height = usize::from(max_y - min_y) + 1;
        let len = width * height;
        let mut inline = [0u8; INLINE_BOX];
        let mut heap = if len > INLINE_BOX {
            vec![0; len]
        } else {
            Vec::new()
        };
        let slice = if len > INLINE_BOX {
            heap.as_mut_slice()
        } else {
            &mut inline[..len]
        };
        for z in &world.zombies {
            if z.position.x >= min_x
                && z.position.x <= max_x
                && z.position.y >= min_y
                && z.position.y <= max_y
            {
                let idx =
                    usize::from(z.position.y - min_y) * width + usize::from(z.position.x - min_x);
                slice[idx] |= MONSTER;
            }
        }
        let zone = world.active_zone();
        for n in world.npcs() {
            if !n.alive() || n.zone != zone {
                continue;
            }
            if n.position.x >= min_x
                && n.position.x <= max_x
                && n.position.y >= min_y
                && n.position.y <= max_y
            {
                let idx =
                    usize::from(n.position.y - min_y) * width + usize::from(n.position.x - min_x);
                slice[idx] |= NPC;
            }
        }
        Self {
            x0: min_x,
            y0: min_y,
            width,
            height,
            inline,
            heap,
        }
    }

    fn flags(&self, p: Point) -> u8 {
        if p.x < self.x0 || p.y < self.y0 {
            return 0;
        }
        let dx = usize::from(p.x - self.x0);
        let dy = usize::from(p.y - self.y0);
        if dx >= self.width || dy >= self.height {
            return 0;
        }
        let idx = dy * self.width + dx;
        if self.heap.is_empty() {
            self.inline[idx]
        } else {
            self.heap[idx]
        }
    }

    pub(in crate::world) fn has_monster(&self, p: Point) -> bool {
        self.flags(p) & MONSTER != 0
    }

    pub(in crate::world) fn has_npc(&self, p: Point) -> bool {
        self.flags(p) & NPC != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{community::CommunityCatalog, Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;
    use std::path::Path;

    fn test_world(size: u16, player: Point) -> World<'static> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Box::leak(Box::new(Catalog::load(&root).unwrap()));
        let people = Box::leak(Box::new(CommunityCatalog::load(&root).unwrap()));
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec![".".repeat(usize::from(size)); usize::from(size)],
            "fill_ter": "t_pavement"
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), player).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_lifecycle(11).unwrap();
        w.enable_community(people).unwrap();
        w
    }

    /// What: `FloorIndex` matches linear `zombies.iter().position(...)` and
    /// `npc_at` including `ridden_slot()` overlap with both lower- and
    /// higher-`spawn_index` co-occupants, dead NPCs, and parked-zone NPCs.
    /// Why: guards `[SAFE-4]` tie-breaking parity with flat `Vec<Monster>`.
    /// How: build a small world with overlapping monsters on `player`, set
    /// `mounts.slot`, compare `FloorIndex` queries across every tile.
    #[test]
    fn floor_index_handles_ridden_overlap_and_npcs() {
        let mut w = test_world(8, Point { x: 2, y: 2 });
        let day = crate::Calendar::default();
        w.enable_mobility(0).unwrap();
        w.enable_environment(day, 9).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_web_fields().unwrap();
        w.enable_animal_mounts(175).unwrap();
        w.spawn_monster(Point { x: 1, y: 2 }, "mon_zombie").unwrap(); // slot 0
        w.spawn_monster(Point { x: 3, y: 2 }, "mon_dog").unwrap(); // slot 1
        w.zombies[0].position = Point { x: 2, y: 2 };
        w.zombies[1].position = Point { x: 2, y: 2 };
        w.spawn_monster(Point { x: 4, y: 3 }, "mon_zombie").unwrap(); // slot 2
        w.spawn_npc("survivor_camper", Point { x: 5, y: 5 })
            .unwrap();
        w.spawn_npc("survivor_camper", Point { x: 6, y: 5 })
            .unwrap();
        w.hurt_npc(2, u16::MAX);
        // Check both ridden slot > co-occupant (1 vs 0) and ridden slot < co-occupant (0 vs 1).
        for ridden in [Some(0), Some(1), None] {
            w.set_ridden_slot_for_test(ridden);
            let index = FloorIndex::build(&w);
            for y in 0..8u16 {
                for x in 0..8u16 {
                    let p = Point { x, y };
                    assert_eq!(
                        index.monster_index_at(&w, p),
                        w.zombies.iter().position(|m| m.position == p),
                        "ridden={ridden:?} at {p:?}"
                    );
                    assert_eq!(
                        index.npc_id_at(p),
                        w.npc_at(p).map(|n| n.id),
                        "npc mismatch at {p:?}"
                    );
                }
            }
        }
        // Ridden slot parked away from `player` must not falsely occupy `player`.
        w.zombies[0].position = Point { x: 1, y: 2 };
        w.zombies[1].position = Point { x: 3, y: 2 };
        w.set_ridden_slot_for_test(Some(2));
        let index = FloorIndex::build(&w);
        assert_eq!(index.monster_slot_at(&w, w.player), None);
        assert_eq!(index.monster_index_at(&w, w.player), None);
        assert_eq!(index.monster_index_at(&w, Point { x: 4, y: 3 }), Some(2));
    }

    /// What: `WindowGrid` matches linear monster, active-NPC, and `CROWD`
    /// neighbor scans at map edges and interior coordinates, including monsters
    /// sitting one tile outside the search window.
    /// Why: guards `chase.rs` and `fungi.rs` occupancy replacements.
    /// How: populate corner and interior actors, build `WindowGrid::<{13*13}>`
    /// at `(0, 0)` and `(8, 8)`, and compare every cell in the window.
    #[test]
    fn window_grid_matches_linear_scans_and_edge_bounds() {
        let mut w = test_world(16, Point { x: 15, y: 15 });
        for &(x, y) in &[(0, 0), (1, 1), (7, 8), (15, 8), (8, 9)] {
            w.spawn_monster(Point { x, y }, "mon_zombie").unwrap();
        }
        w.spawn_npc("survivor_camper", Point { x: 2, y: 0 })
            .unwrap();
        w.spawn_npc("survivor_camper", Point { x: 9, y: 8 })
            .unwrap();
        for origin in [Point { x: 0, y: 0 }, Point { x: 8, y: 8 }] {
            let skip = Point { x: 8, y: 9 };
            let grid = WindowGrid::<{ 13 * 13 }>::build(
                &w,
                origin,
                6,
                WindowOptions {
                    living_only: false,
                    crowd_exclude: Some(skip),
                },
            );
            for y in 0..16u16 {
                for x in 0..16u16 {
                    let p = Point { x, y };
                    if origin.x.abs_diff(x).max(origin.y.abs_diff(y)) > 6 {
                        continue;
                    }
                    assert_eq!(
                        grid.has_monster(p),
                        w.zombies.iter().any(|z| z.position == p),
                        "origin={origin:?} p={p:?}"
                    );
                    assert_eq!(
                        grid.has_npc(p),
                        w.npc_at(p).is_some(),
                        "origin={origin:?} p={p:?}"
                    );
                    assert_eq!(
                        grid.crowded(p),
                        w.zombies.iter().any(|z| z.position != skip
                            && z.position.x.abs_diff(p.x).max(z.position.y.abs_diff(p.y)) == 1),
                        "crowd origin={origin:?} p={p:?}"
                    );
                }
            }
        }
    }

    /// What: `BoxGrid` heap fallback (>25×25) matches linear monster and NPC
    /// scans across a long shot line.
    /// Why: guards `line_of_fire.rs::shot_line` on sniper-length shots.
    /// How: build a 32×32 map, span `(0, 0)..=(30, 30)`, and compare every point.
    #[test]
    fn box_grid_matches_linear_scans_for_long_line() {
        let mut w = test_world(32, Point { x: 0, y: 0 });
        w.spawn_monster(Point { x: 10, y: 10 }, "mon_zombie")
            .unwrap();
        w.spawn_npc("survivor_camper", Point { x: 20, y: 20 })
            .unwrap();
        let line: Vec<Point> = (0..=30u16).map(|i| Point { x: i, y: i }).collect();
        let grid = BoxGrid::for_points(&w, &line);
        for &p in &line {
            assert_eq!(
                grid.has_monster(p),
                w.zombies.iter().any(|z| z.position == p)
            );
            assert_eq!(grid.has_npc(p), w.npc_at(p).is_some());
        }
    }
}
