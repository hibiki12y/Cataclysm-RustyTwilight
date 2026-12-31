//! Place large sites before small ones. Surface, underground, lake and
//! river origins have independent spacing in BN's overmap generator.
use super::{
    index, inside, points,
    rng::Rng,
    roads,
    sites::{Plan, Sites},
    City, Grid, Land, Pos, SIZE,
};
use std::cmp::Reverse;

const AREA: usize = (SIZE * SIZE) as usize;

impl Plan {
    /// Fixed globally unique sites already have a designated overmap.
    pub(super) fn floating_unique(&self) -> bool {
        self.absolute.is_none() && self.flags.contains("GLOBALLY_UNIQUE")
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Zone {
    Land,
    Underground,
    Lake,
    River,
}

struct Site<'a> {
    plan: &'a Plan,
    zone: Zone,
    area: usize,
}

impl<'a> Site<'a> {
    fn new(plan: &'a Plan) -> Self {
        let cells = plan.requirements();
        let surface = cells.iter().filter(|c| c.at[2] == 0);
        let area = surface.clone().count();
        let zone = if plan.flags.contains("LAKE") {
            Zone::Lake
        } else if plan.flags.contains("RIVER")
            || surface.flat_map(|c| &c.locations).any(|id| id == "water")
        {
            Zone::River
        } else if area == 0 {
            Zone::Underground
        } else {
            Zone::Land
        };
        Self {
            plan,
            zone,
            area: if zone == Zone::Underground {
                cells.len()
            } else {
                area
            },
        }
    }

    fn expected_area(&self, spacing: i32) -> f64 {
        let [min, max] = self.plan.occurrences.map(f64::from);
        let average = if self.plan.flags.contains("UNIQUE") {
            min / max
        } else {
            (min + max) * 0.5
        };
        let margin = if self.zone == Zone::Underground {
            0
        } else {
            spacing.max(0)
        };
        ((self.area as f64).sqrt() + f64::from(margin)).powi(2) * average
    }

    fn quantity(&self, grid: &Grid, rng: &mut Rng, rate: f64) -> i32 {
        let plan = self.plan;
        let [min, max] = plan.occurrences;
        let home = plan.absolute == Some(grid.om);
        let global = plan.flags.contains("GLOBALLY_UNIQUE");
        if global && plan.absolute.is_some() {
            return i32::from(home);
        }
        if global || plan.flags.contains("UNIQUE") {
            return i32::from(home || rng.float(0.0, 1.0) <= f64::from(min) / f64::from(max));
        }
        let lo = f64::from(min);
        let hi = f64::from(max) * if home { 1.0 } else { rate };
        let draw = rng.float(lo, hi.max(lo));
        rng.roll_remainder(draw)
    }
}

/// A single shuffled order is shared by every plan of a zone. A successful
/// placement removes nearby origins without changing the order of the rest.
struct Origins<'a> {
    order: Vec<Pos>,
    used: Vec<bool>,
    excluded: &'a [String],
}

impl<'a> Origins<'a> {
    fn empty(excluded: &'a [String]) -> Self {
        Self {
            order: Vec::new(),
            used: vec![false; AREA],
            excluded,
        }
    }

    fn reserve(&mut self, plan: &Plan, at: Pos, turns: usize, margin: i32) {
        self.used[index(at)] = true;
        if margin < 0 {
            return;
        }
        let mut lo = [SIZE; 2];
        let mut hi = [-1; 2];
        for cell in plan.cells.iter().filter(|cell| cell.at[2] == 0) {
            let p = cell.pos(at, turns);
            if margin == 0 {
                self.used[index(p)] = true;
            } else {
                for i in 0..2 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
            }
        }
        if margin > 0 && hi[0] >= 0 {
            for y in (lo[1] - margin).max(0)..=(hi[1] + margin).min(SIZE - 1) {
                for x in (lo[0] - margin).max(0)..=(hi[0] + margin).min(SIZE - 1) {
                    self.used[index([x, y])] = true;
                }
            }
        }
    }
}

pub(super) fn generate(grid: &mut Grid, rng: &mut Rng, sites: &Sites, excluded: &[String]) {
    let mut plans: Vec<_> = sites.specials().map(Site::new).collect();
    let mut needed = [0.0; 4];
    let mut locations = Vec::new();
    for site in &plans {
        needed[site.zone as usize] +=
            site.expected_area(grid.special_spacing) * grid.special_density;
        if site.zone == Zone::Land {
            locations.extend(
                site.plan
                    .requirements()
                    .iter()
                    .filter(|c| c.at[2] == 0)
                    .flat_map(|c| c.locations.iter().cloned()),
            );
        }
    }
    locations.sort_unstable();
    locations.dedup();
    plans.sort_by_key(|site| {
        Reverse(
            site.area
                * if site.plan.absolute == Some(grid.om) {
                    1000
                } else {
                    1
                },
        )
    });
    let mut pools: [Origins; 4] = std::array::from_fn(|_| Origins::empty(excluded));
    // The BN pool is filled in column order before the shuffle.
    for x in 0..SIZE {
        for y in 0..SIZE {
            let p = [x, y];
            let land = grid.get(p);
            let zone = match land {
                Land::Lake | Land::Shore => Zone::Lake,
                Land::River => Zone::River,
                _ => Zone::Underground,
            };
            pools[zone as usize].order.push(p);
            if zone == Zone::Underground && sites.matches_for(&locations, land, grid.legacy_region)
            {
                pools[Zone::Land as usize].order.push(p);
            }
        }
    }
    let mut rates = [0.0; 4];
    for (i, pool) in pools.iter_mut().enumerate() {
        rates[i] = grid.special_density * pool.order.len() as f64 / needed[i].max(AREA as f64);
        rng.shuffle(&mut pool.order);
    }
    // River occurrences in the data are tuned to the amount of dry land.
    rates[Zone::River as usize] = rates[Zone::Underground as usize];
    let cities = nearest_cities(grid);
    for site in plans {
        let i = site.zone as usize;
        let quantity = site.quantity(grid, rng, rates[i]);
        if quantity > 0 {
            pools[i].stamp(grid, rng, sites, site.plan, quantity, &cities);
        }
    }
}

/// A scenario can request one missing site even if the normal occurrence
/// roll was zero. Its footprint and city constraints still have to fit.
pub(super) fn place(grid: &mut Grid, rng: &mut Rng, plan: &Plan, sites: &Sites) -> bool {
    if plan.flags.contains("RESTRICTED")
        || plan.flags.contains("GLOBALLY_UNIQUE") && plan.absolute.is_some_and(|om| om != grid.om)
        || (plan.flags.contains("UNIQUE") || plan.flags.contains("GLOBALLY_UNIQUE"))
            && already_placed(grid, plan)
    {
        return false;
    }
    let margin = plan.width().max(1);
    let radius = (SIZE / 2 - margin).max(1);
    let mut origins = Origins::empty(&[]);
    origins.order.extend(points().filter(|[x, y]| {
        let distance = (x - SIZE / 2).abs().max((y - SIZE / 2).abs());
        (margin.min(radius)..=radius).contains(&distance)
    }));
    rng.shuffle(&mut origins.order);
    let cities = nearest_cities(grid);
    let Some((at, turns)) = origins.stamp(grid, rng, sites, plan, 1, &cities) else {
        return false;
    };
    // A requested special is added after the normal underground pass.
    // Grow only the roots it introduced, leaving existing layouts alone.
    let roots = plan.cells.iter().map(|cell| {
        let [x, y] = cell.pos(at, turns);
        [x, y, cell.at[2]]
    });
    super::underground::extend(grid, rng, sites, roots);
    true
}

/// A late placement may look for a procedural room missing from an existing
/// unique structure. Recognize the rotated footprint before adding a copy.
fn already_placed(grid: &Grid, plan: &Plan) -> bool {
    let Some(anchor) = plan.cells.first() else {
        return false;
    };
    plan.rotations().any(|turns| {
        let [dx, dy] = anchor.pos([0, 0], turns);
        let id = anchor.terrain(turns);
        grid.tiles.iter().any(|(&[x, y, z], tile)| {
            z == anchor.at[2]
                && *tile == id
                && plan.cells.iter().all(|cell| {
                    let [u, v] = cell.pos([x - dx, y - dy], turns);
                    grid.tiles.get(&[u, v, cell.at[2]]) == Some(&cell.terrain(turns))
                })
        })
    })
}

/// Distance to a city's edge, measured from its center. When two towns
/// cover the same point, the one generated first owns that point.
fn nearest_cities(grid: &Grid) -> Vec<Option<(usize, i32)>> {
    points()
        .map(|[x, y]| {
            grid.cities
                .iter()
                .enumerate()
                .map(|(i, city)| {
                    let dx = x - city.at[0];
                    let dy = y - city.at[1];
                    let distance = f64::from(dx * dx + dy * dy).sqrt() as i32;
                    (i, (distance - city.size).max(0))
                })
                .min_by_key(|(_, distance)| *distance)
        })
        .collect()
}

impl Origins<'_> {
    fn stamp(
        &mut self,
        grid: &mut Grid,
        rng: &mut Rng,
        sites: &Sites,
        plan: &Plan,
        count: i32,
        nearest: &[Option<(usize, i32)>],
    ) -> Option<(Pos, usize)> {
        let need_city = plan.city_sizes[0] > 0 || plan.city_distance[1] < SIZE;
        let sizes = plan.city_sizes[0]..=plan.city_sizes[1];
        let distances = plan.city_distance[0]..=plan.city_distance[1];
        let valid = grid
            .cities
            .iter()
            .filter(|c| sizes.contains(&c.size))
            .count();
        if plan.cells.is_empty() || need_city && valid == 0 {
            return None;
        }
        let cap = (count as usize).div_ceil(valid.max(1));
        let mut by_city = vec![0; grid.cities.len()];
        let mut placed = 0;
        let mut last = None;
        for i in 0..self.order.len() {
            let at = self.order[i];
            if self.used[index(at)] || !plan.allows_origin(at) {
                continue;
            }
            let town = nearest[index(at)];
            if need_city {
                let Some((id, distance)) = town else { continue };
                let city = grid.cities[id];
                // BN can_belong_to_city applies the city radius to the
                // distance from the edge returned by city::get_distance_from.
                if !sizes.contains(&city.size)
                    || by_city[id] >= cap
                    || !distances.contains(&(distance - city.size))
                {
                    continue;
                }
            }
            let Some(turns) = orientation(grid, rng, sites, plan, at) else {
                continue;
            };
            // Keep the same random draws on unsuccessful attempts regardless
            // of ownership. A grid with no new claims can then be used
            // without generating all the preceding overmaps first.
            if plan.floating_unique() {
                if self.excluded.contains(&plan.id) || grid.unique.contains(&plan.id) {
                    break;
                }
                grid.unique.push(plan.id.clone());
            }
            plan.put(grid, at, turns);
            if grid.codex_w2_b2 && super::mutable::supported_mutable(&plan.id) {
                grid.mutable_roots.push((at, turns, plan.id.clone()));
            }
            let city = town.map(|(id, _)| {
                by_city[id] += 1;
                grid.cities[id]
            });
            connect(grid, plan, at, turns, city);
            self.reserve(plan, at, turns, grid.special_spacing);
            placed += 1;
            last = Some((at, turns));
            if placed >= count {
                break;
            }
        }
        last
    }
}

/// Score existing connections before checking the footprint. A plan that
/// requires a pre-existing road cannot manufacture one during placement.
fn orientation(grid: &Grid, rng: &mut Rng, sites: &Sites, plan: &Plan, at: Pos) -> Option<usize> {
    let mut choices = [0; 4];
    let mut len = 0;
    let mut highest = 0;
    'rotation: for turns in plan.rotations() {
        let mut score = 0;
        for link in &plan.connections {
            let p @ [x, y] = link.pos(at, turns);
            if !inside(p) {
                continue 'rotation;
            }
            let z = link.at[2];
            let land = grid.get(p);
            let (connected, buildable) = match link.kind.as_str() {
                // A special can use a shared exit, but a new road stub at
                // the border would lead into an unconnected neighboring map.
                "local_road" if z == 0 => (land == Land::Road, roads::road_end(grid, p)),
                "forest_trail" if z == 0 => (land == Land::Trail, land.forest()),
                "sewer_tunnel" | "subway_tunnel" if z < 0 => {
                    let id = grid.label([x, y, z]);
                    (
                        id.starts_with(link.kind.trim_end_matches("_tunnel")),
                        id == "empty_rock",
                    )
                }
                "local_railroad" if z == 0 => (
                    grid.label([x, y, z]).starts_with("railroad"),
                    land != Land::Building,
                ),
                _ => (false, false),
            };
            if connected {
                score += 1;
            } else if link.existing || !buildable {
                continue 'rotation;
            }
        }
        if score > highest {
            highest = score;
            len = 0;
        }
        if score == highest {
            choices[len] = turns;
            len += 1;
        }
    }
    rng.shuffle(&mut choices[..len]);
    choices[..len].iter().copied().find(|&turns| {
        let vacant = |p: Pos, z: i32| {
            p.iter().all(|v| (1..SIZE - 1).contains(v))
                && (-10..=10).contains(&z)
                && !grid.tiles.contains_key(&[p[0], p[1], z])
                && (z != 0 || grid.get(p) != Land::Building)
        };
        plan.requirements().iter().all(|cell| {
            let p = cell.pos(at, turns);
            let z = cell.at[2];
            vacant(p, z)
                && if z == 0 {
                    sites.matches_for(&cell.locations, grid.get(p), grid.legacy_region)
                } else {
                    let id = grid.label([p[0], p[1], z]);
                    matches!(id, "open_air" | "empty_rock")
                        || cell.locations.iter().any(|name| name == id)
                }
        }) && plan
            .cells
            .iter()
            .all(|cell| vacant(cell.pos(at, turns), cell.at[2]))
    })
}

fn connect(grid: &mut Grid, plan: &Plan, at: Pos, turns: usize, city: Option<City>) {
    for link in &plan.connections {
        if grid.codex_links
            && link.at[2] < 0
            && matches!(link.kind.as_str(), "sewer_tunnel" | "subway_tunnel")
        {
            super::cities::reserve_link(grid, link, at, turns);
            continue;
        }
        if link.at[2] != 0 || link.kind != "local_road" {
            continue;
        }
        let end = link.pos(at, turns);
        let land = grid.get(end);
        // An earlier connection for this same special may have built a
        // bridge next to this one since orientation was selected.
        if land.road() || !roads::road_end(grid, end) {
            continue;
        }
        if city.is_some_and(|c| roads::connect(grid, c.at, end)) {
            continue;
        }
        // When there is no way to town, try the nearest road segments.
        let distance = |p: &Pos| (p[0] - end[0]).pow(2) + (p[1] - end[1]).pow(2);
        let mut roads: Vec<_> = points().filter(|&p| grid.get(p) == Land::Road).collect();
        if roads.len() > 11 {
            roads.select_nth_unstable_by_key(11, |p| (distance(p), *p));
            roads.truncate(11);
        }
        roads.sort_unstable_by_key(|p| (distance(p), *p));
        if !roads.into_iter().any(|p| roads::connect(grid, p, end)) && link.from.is_some() {
            grid.set(end, Land::Road);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::checkout::data;
    use serde_json::json;

    /// Keep the entrance of a north-facing trailhead on this map unless
    /// its road already continues across the shared northern boundary.
    #[test]
    fn special_can_only_join_existing_roads_at_the_boundary() {
        let sites = &data().geography().unwrap().sites;
        let mut plan = sites.plan("trailhead_basic").unwrap().clone();
        plan.rotate = false;
        let mut grid = Grid::new(42, [0, 0]);
        let mut rng = Rng::new(42);
        assert_eq!(orientation(&grid, &mut rng, sites, &plan, [80, 2]), Some(0));
        assert_eq!(orientation(&grid, &mut rng, sites, &plan, [80, 1]), None);
        grid.set([80, 0], Land::Road);
        assert_eq!(orientation(&grid, &mut rng, sites, &plan, [80, 1]), Some(0));
    }

    /// Give the real shelter a single wilderness lot at the end of a road.
    /// A village is too small. A town qualifies and all floors face the road.
    #[test]
    fn shelter_rotates_the_whole_column_towards_the_existing_road() {
        let sites = &data().geography().unwrap().sites;
        let shelter = sites.plan("Evac Shelter").unwrap();
        let mut grid = Grid::new(42, [0, 0]);
        let mut rng = Rng::new(42);
        grid.land.fill(Land::Lake);
        grid.cities.push(City {
            at: [90, 90],
            size: 3,
        });
        for x in 90..=100 {
            grid.set([x, 90], Land::Road);
        }
        grid.set([101, 90], Land::Field);
        assert!(!place(&mut grid, &mut rng, shelter, sites));
        assert!(grid.tiles.is_empty());
        grid.cities[0].size = 4;
        grid.put([101, 90, -1], "sewer_ns".into());
        assert!(!place(&mut grid, &mut rng, shelter, sites));
        grid.tiles.clear();
        assert!(place(&mut grid, &mut rng, shelter, sites));
        assert_eq!(grid.label([101, 90, 0]), "shelter_west");
        assert_eq!(grid.label([101, 90, -1]), "shelter_under_west");
        assert_eq!(grid.label([101, 90, 1]), "shelter_roof_west");
        assert_eq!(grid.get([100, 90]), Land::Road);
    }

    /// A fixed occurrence count and two eligible towns require two lots
    /// per town. Spacing applies to reserved origins across the entire pool.
    #[test]
    fn counts_are_shared_between_towns_and_preserve_the_spacing() {
        let mut sites = Sites::default();
        sites.add(&json!({"type":"overmap_location", "id":"field", "terrains":["field"]}));
        sites.add(&json!({
            "type":"overmap_special", "id":"huts", "locations":["field"], "occurrences":[4,4],
            "city_sizes":[4,4], "city_distance":[2,15],
            "overmaps":[{"point":[0,0,0],"overmap":"hut_north"}]
        }));
        let mut grid = Grid::new(43, [0, 0]);
        grid.cities = vec![
            City {
                at: [40, 40],
                size: 4,
            },
            City {
                at: [140, 140],
                size: 4,
            },
        ];
        generate(&mut grid, &mut Rng::new(43), &sites, &[]);
        let huts = grid.tiles.keys().collect::<Vec<_>>();
        assert_eq!(huts.len(), 4);
        assert_eq!(huts.iter().filter(|p| p[0] < SIZE / 2).count(), 2);
        for (i, a) in huts.iter().enumerate() {
            for b in &huts[..i] {
                assert!((a[0] - b[0]).abs().max((a[1] - b[1]).abs()) > grid.special_spacing);
            }
        }
    }

    /// A missing start may request a rare site on its home overmap. It
    /// cannot override a different absolute location or a restricted plan.
    #[test]
    fn explicit_placement_respects_restrictions_and_absolute_uniqueness() {
        let mut sites = Sites::default();
        sites.add(&json!({"type":"overmap_location", "id":"field", "terrains":["field"]}));
        sites.add(&json!({
            "type":"overmap_special", "id":"home", "locations":["field"], "flags":["GLOBALLY_UNIQUE"],
            "absolute_spawn_loc":{"x":0,"y":1}, "overmap_origin":[30,40,0],
            "overmaps":[{"point":[0,0,0],"overmap":"home"}]
        }));
        let plan = sites.plan("home").unwrap();
        let mut rng = Rng::new(23);
        let mut grid = Grid::new(23, [0, 0]);
        assert!(!place(&mut grid, &mut rng, plan, &sites));
        grid.om = [0, 1];
        let mut restricted = plan.clone();
        restricted.flags.insert("RESTRICTED".into());
        assert!(!place(&mut grid, &mut rng, &restricted, &sites));
        assert!(place(&mut grid, &mut rng, plan, &sites));
        assert_eq!(grid.label([30, 40, 0]), "home");
    }

    /// A missing escape chamber cannot justify a second copy of an ice
    /// lab that already exists on this overmap, even after its rooms grew.
    #[test]
    fn late_placement_keeps_unique_labs_unique() {
        let sites = &data().geography().unwrap().sites;
        let plan = sites.plan("Ice Lab").unwrap();
        let mut grid = Grid::new(42, [0, 0]);
        let mut rng = Rng::new(42);
        assert!(place(&mut grid, &mut rng, plan, sites));
        let layout = grid.tiles.clone();
        assert!(!place(&mut grid, &mut rng, plan, sites));
        assert_eq!(grid.tiles, layout);
    }

    /// Underground specials (`Mine Entrance`, `Central Lab`) reserve and link
    /// declared `subway_tunnel`/`sewer_tunnel` stubs when `codex_links`
    /// (`W_CODEX_MAPGEN_FIXES`) is enabled (`#438`), while keeping pre-gate
    /// overmaps unchanged (`empty_rock`).
    #[test]
    fn codex_438_underground_specials_preserve_declared_tunnel_links() {
        let catalog = data();
        let geo = catalog.geography().unwrap();
        let plan = geo.sites.plan("Mine Entrance").unwrap();
        let link = plan
            .connections
            .iter()
            .find(|c| c.kind == "subway_tunnel")
            .expect("mine subway_tunnel");
        for turns in 0..4 {
            let mut old_grid = Grid::new(42, [0, 0]);
            connect(&mut old_grid, plan, [80, 80], turns, None);
            let outlet = link.pos([80, 80], turns);
            assert_eq!(old_grid.label([outlet[0], outlet[1], -2]), "empty_rock");

            let mut new_grid = Grid::new(42, [0, 0]);
            new_grid.codex_links = true;
            connect(&mut new_grid, plan, [80, 80], turns, None);
            assert!(
                new_grid
                    .label([outlet[0], outlet[1], -2])
                    .starts_with("subway_"),
                "turns={turns}: expected subway stub at {outlet:?}"
            );
        }

        // Verify real Central Lab depot on seed 301 at [0, -1] gets an adjacent subway tile.
        let old = geo.grid_excluding(catalog, 301, [0, -1], &[], true, false, false, false);
        let new = geo.grid_excluding(catalog, 301, [0, -1], &[], true, true, false, false);
        let depot = old
            .tiles
            .iter()
            .find_map(|(&tile, id)| (id == "central_lab_train_depot").then_some(tile))
            .expect("central lab depot");
        let adj = |grid: &Grid| {
            [(0, -1), (1, 0), (0, 1), (-1, 0)]
                .into_iter()
                .filter(|&(dx, dy)| {
                    grid.label([depot[0] + dx, depot[1] + dy, depot[2]])
                        .starts_with("subway_")
                })
                .count()
        };
        assert_eq!(adj(&old), 0, "pre-gate must keep depot unlinked");
        assert!(
            adj(&new) >= 1,
            "expected subway link next to depot {depot:?}"
        );
    }

    /// Island Cove keeps `cave_underground` at B1 instead of letting nested
    /// `island_column_center` overwrite it with `empty_rock` under
    /// `codex_w2_b2` (`#475`), while preserving B2-B5 rock and pre-gate saves.
    #[test]
    fn codex_475_island_cove_preserves_b1_cave_above_deeper_rock() {
        let sites = &data().geography().unwrap().sites;
        let plan = sites.plan("Island Cove").unwrap();
        let mut old_grid = Grid::new(301, [0, 0]);
        plan.put(&mut old_grid, [80, 80], 0);
        assert_eq!(old_grid.label([80, 80, -1]), "empty_rock");

        let mut new_grid = Grid::new(301, [0, 0]);
        new_grid.codex_w2_b2 = true;
        plan.put(&mut new_grid, [80, 80], 0);
        assert_eq!(new_grid.label([80, 80, 0]), "cave");
        assert_eq!(new_grid.label([80, 80, -1]), "cave_underground");
        for z in -5..=-2 {
            assert_eq!(new_grid.label([80, 80, z]), "empty_rock");
        }
    }
}
