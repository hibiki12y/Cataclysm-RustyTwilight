//! A global special with no prescribed coordinates belongs to the first
//! overmap where it fits, in a stable spiral from the actual starting grid.
//! Only successful placements count. Neither exploration nor a cache hit
//! changes which earlier overmaps have priority.

use super::{add, Arc, BTreeMap, Grid, Pos};

/// One position in the clockwise square spiral used by the start search.
/// Keep a cursor so a distant query need not allocate the intervening area.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
struct Order {
    ring: i32,
    step: i32,
}

impl Order {
    fn at([cx, cy]: Pos, [x, y]: Pos) -> Self {
        let [x, y] = [x - cx, y - cy];
        let ring = x.abs().max(y.abs());
        let step = if x == ring && y > -ring {
            ring + y
        } else if y == ring {
            3 * ring - x
        } else if x == -ring {
            5 * ring - y
        } else {
            7 * ring + x
        };
        Self { ring, step }
    }

    fn next(self) -> Self {
        if self.step == 8 * self.ring {
            Self {
                ring: self.ring + 1,
                step: 1,
            }
        } else {
            Self {
                step: self.step + 1,
                ..self
            }
        }
    }

    fn position(self, center: Pos) -> Pos {
        let Self { ring: r, step: s } = self;
        let offset = if s <= 2 * r {
            [r, s - r]
        } else if s <= 4 * r {
            [3 * r - s, r]
        } else if s <= 6 * r {
            [-r, 5 * r - s]
        } else {
            [s - 7 * r, -r]
        };
        add(center, offset)
    }
}

/// The cache can discard every grid. Keeping only the priority of each
/// successful placement suffices to reproduce an earlier draw on demand.
#[derive(Clone, Debug, Default)]
pub(super) struct Ownership {
    checked: Order,
    owners: BTreeMap<String, Order>,
}

impl Ownership {
    pub(super) fn from_start(start: &Grid) -> Self {
        let mut state = Self::default();
        state.record(Order::default(), start);
        state
    }

    fn record(&mut self, order: Order, grid: &Grid) {
        for id in &grid.unique {
            self.owners.insert(id.clone(), order);
        }
        self.checked = order;
    }

    fn excluded(&self, order: Order) -> Vec<String> {
        self.owners
            .iter()
            .filter(|(_, &at)| at < order)
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub(super) fn resolve(
        &mut self,
        center: Pos,
        om: Pos,
        mut draw: impl FnMut(Pos, &[String]) -> Arc<Grid>,
    ) -> Arc<Grid> {
        let target = Order::at(center, om);
        let mut candidate = draw(om, &self.excluded(target));
        if target <= self.checked {
            return candidate;
        }
        // Probe the requested grid first. No intervening draws are needed
        // when no unclaimed site fits, even if a mod makes one impossible.
        while self.checked.next() < target {
            if candidate.unique.is_empty() {
                return candidate;
            }
            let next = self.checked.next();
            let prior = draw(next.position(center), &self.excluded(next));
            self.record(next, &prior);
            if candidate
                .unique
                .iter()
                .any(|id| self.owners.contains_key(id))
            {
                // A site lost its lot to an earlier grid. Redraw the whole
                // grid so roads, lower floors and later sites remain coherent.
                candidate = draw(om, &self.excluded(target));
            }
        }
        self.record(target, &candidate);
        candidate
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        overmap, specials, spiral, Geography, Land, PreparedGrid, Rng, ScenarioMap, Shape, Sites,
    };
    use super::*;
    use serde_json::json;

    /// Compare the constant-space cursor with the actual start search across
    /// corners, negative coordinates and the transition between rings.
    #[test]
    fn order_matches_start_search() {
        let center = [-12, 7];
        let mut cursor = Order::default();
        for om in spiral(center, 15) {
            assert_eq!(Order::at(center, om), cursor);
            assert_eq!(cursor.position(center), om);
            cursor = cursor.next();
        }
    }

    const SHAPE: Shape = Shape {
        city_size: 8,
        city_spacing: 4,
        special_spacing: 6,
        special_density: 1.0,
        region_rules: true,
        codex_links: false,
        codex_w2_b1: false,
        codex_w2_b2: false,
    };

    /// What: worlds with other cities do not share overmaps. Why: rooms of a
    /// server share the data and often a seed. How: the same seed and place
    /// with another city size must be drawn again, the first one must not.
    #[test]
    fn another_shape_of_the_world_is_another_overmap() {
        let source = fixture();
        let cities = Shape {
            city_size: 2,
            ..SHAPE
        };
        let first = source.cached(SHAPE, 1, [0, 0], &[], |_| Grid::new(1, [0, 0]));
        let mut drawn = false;
        let other = source.cached(cities, 1, [0, 0], &[], |_| {
            drawn = true;
            Grid::new(1, [0, 0])
        });
        assert!(drawn && !Arc::ptr_eq(&first, &other));
        let again = source.cached(SHAPE, 1, [0, 0], &[], |_| panic!("duplicate draw"));
        assert!(Arc::ptr_eq(&first, &again));
    }

    fn fixture() -> Geography {
        let mut sites = Sites::default();
        sites.add(&json!({"type":"overmap_location","id":"lot","terrains":["field","forest"]}));
        sites.add(&json!({"type":"overmap_location","id":"field","terrains":["field"]}));
        for (id, locations, flags) in [
            ("cabin", "lot", vec!["GLOBALLY_UNIQUE"]),
            ("farm", "field", vec!["GLOBALLY_UNIQUE"]),
            ("shelter", "lot", vec!["UNIQUE"]),
        ] {
            sites.add(&json!({"type":"overmap_special","id":id,"flags":flags,
                "locations":[locations],"occurrences":[1,1],
                "overmaps":[{"point":[0,0,0],"overmap":id}]}));
        }
        Geography {
            sites,
            rules: 0,
            recent: Default::default(),
            legacy: None,
        }
    }

    /// The starting cabin stays put. A farm that did not fit at home is
    /// claimed by the first fitting neighbor even if it is visited last.
    /// Ordinary shelters remain available on each grid.
    #[test]
    fn order_and_cache_eviction_cannot_duplicate_an_owner() {
        let source = fixture();
        let center = [-1200, 500];
        let order = spiral(center, 1);
        let draw = |om: Pos, excluded: &[String]| {
            source.cached(SHAPE, 42, om, excluded, |_| {
                let mut grid = Grid::new(42, om);
                if om == center {
                    grid.land.fill(Land::Forest);
                }
                specials::generate(
                    &mut grid,
                    &mut Rng::overmap(42, om[0], om[1]),
                    &source.sites,
                    excluded,
                );
                grid
            })
        };
        let start = draw(center, &[]);
        assert_eq!(start.unique, ["cabin"]);
        let mut forward = Ownership::from_start(&start);
        let mut expected = BTreeMap::new();
        for &om in &order[1..] {
            let grid = forward.resolve(center, om, draw);
            assert_eq!(grid.unique.iter().any(|id| id == "farm"), om == order[1]);
            assert!(!grid.tiles.values().any(|id| id == "cabin"));
            assert!(grid.tiles.values().any(|id| id == "shelter"));
            expected.insert(om, grid);
        }
        for i in 0..50 {
            source.cached(SHAPE, 99, [i, 0], &[], |_| Grid::new(99, [i, 0]));
        }
        let mut restored = Ownership::from_start(&draw(center, &[]));
        for &om in order[1..].iter().rev() {
            let grid = restored.resolve(center, om, draw);
            assert!(!Arc::ptr_eq(&expected[&om], &grid));
            assert_eq!(grid.tiles, expected[&om].tiles);
            assert_eq!(grid.land, expected[&om].land);
        }
        assert_eq!(forward.owners, restored.owners);
        assert_eq!(
            draw(order[1], &[]).unique.len(),
            2,
            "world claims leaked into start candidates"
        );
    }

    /// A distant mission search with no new eligible site must not draw a
    /// rectangle of intermediate overmaps, even with impossible mod rules.
    #[test]
    fn a_distant_empty_probe_draws_one_overmap() {
        let mut state = Ownership::default();
        let mut calls = 0;
        let target = [400_000, -400_000];
        state.resolve([0, 0], target, |om, _| {
            calls += 1;
            assert_eq!(om, target);
            Arc::new(Grid::new(42, om))
        });
        assert_eq!(calls, 1);
    }

    /// A burst of other requests during a slow draw must leave its shared
    /// slot in place until the result can be reused by the next caller.
    #[test]
    fn an_inflight_draw_survives_cache_pressure() {
        let source = fixture();
        let first = source.cached(SHAPE, 1, [0, 0], &[], |_| {
            for x in 1..=50 {
                source.cached(SHAPE, 1, [x, 0], &[], |_| Grid::new(1, [x, 0]));
            }
            Grid::new(1, [0, 0])
        });
        let next = source.cached(SHAPE, 1, [0, 0], &[], |_| panic!("duplicate draw"));
        assert!(Arc::ptr_eq(&first, &next));
    }

    /// Parallel scenarios can have different claims on the same terrain.
    /// Reuse the base generation but keep both final layouts isolated.
    #[test]
    fn ownership_variants_share_only_the_prepared_grid() {
        let source = fixture();
        let at = [2, -3];
        let raw = source.cached(SHAPE, 1, at, &[], |base| {
            let prepared = base.get_or_init(|| PreparedGrid {
                grid: Grid::new(1, at),
                rng: Rng::new(1),
                trailheads: true,
            });
            let mut grid = prepared.grid.clone();
            grid.put([1, 1, 0], "cabin".into());
            grid
        });
        let excluded = ["cabin".to_owned()];
        let variant = source.cached(SHAPE, 1, at, &excluded, |base| {
            base.get()
                .expect("the same terrain was prepared")
                .grid
                .clone()
        });
        assert_eq!(raw.label([1, 1, 0]), "cabin");
        assert_eq!(variant.label([1, 1, 0]), "field");
        assert!(Arc::ptr_eq(
            &variant,
            &source.cached(SHAPE, 1, at, &excluded, |_| panic!("duplicate variant"))
        ));
        source.cached(SHAPE, 2, at, &[], |base| {
            assert!(base.get().is_none(), "different seeds shared a base");
            Grid::new(2, at)
        });
    }

    /// Starting in the real safe basement keeps the unmodified first
    /// draw. Looking across an overmap edge must not add a second shelter
    /// of that type or alter the starting coordinates on reconstruction.
    #[test]
    fn a_selected_unique_start_keeps_its_original_grid() -> anyhow::Result<()> {
        let data = crate::catalog::checkout::data();
        let characters = data.character_catalog()?;
        let location = characters.start_location("sloc_lmoe_empty").unwrap();
        let source = data.geography()?;
        let mut world = ScenarioMap::find(data, 42, location, false, true)?;
        let home = overmap(world.start);
        let original = source.grid(data, 42, home);
        let safe = "LMOE Shelter Safe";
        assert!(original.unique.iter().any(|id| id == safe));
        assert_eq!(world.grids[&home].tiles, original.tiles);
        let east = add(home, [1, 0]);
        let adjacent = world.grid_at(data, source, east);
        assert!(!adjacent.unique.iter().any(|id| id == safe));
        assert!(!adjacent
            .tiles
            .values()
            .any(|id| id.starts_with("lmoe_under_safe_")));
        let restored = ScenarioMap::find(data, 42, location, false, true)?;
        assert_eq!(restored.start, world.start);
        assert_eq!(restored.fingerprint, world.fingerprint);
        Ok(())
    }
}
