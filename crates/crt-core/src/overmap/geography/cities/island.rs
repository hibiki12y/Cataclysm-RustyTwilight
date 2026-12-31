//! Regional isolated cities. Reserve an uninterrupted lake patch, build the
//! town, then trim temporary land to follow the occupied lots and streets.
use super::super::{index, inside, roads};
use super::{add, coverage, profile, Builder, City, Grid, Land, Pos, Rng, Sites, DIRS, SIZE};
use serde_json::Value;
use std::collections::BTreeSet;

fn setting(row: &Value, key: &str, fallback: i32) -> i32 {
    row[key]
        .as_i64()
        .and_then(|n| i32::try_from(n).ok())
        .filter(|n| *n >= 0)
        .unwrap_or(fallback)
}

fn terrain(name: &str) -> Option<Land> {
    Some(match name {
        "field" | "" => Land::Field,
        "forest" => Land::Forest,
        "forest_thick" => Land::Thick,
        "forest_water" => Land::Swamp,
        "lake_surface" => Land::Lake,
        "lake_shore" => Land::Shore,
        "river_center" => Land::River,
        _ => return None,
    })
}

fn squared(a: Pos, b: Pos) -> i32 {
    (a[0] - b[0]).pow(2) + (a[1] - b[1]).pow(2)
}

/// Native iteration is x first. Shuffle only after filtering by the radius.
fn disk(center: Pos, radius: i32) -> impl Iterator<Item = Pos> {
    let [x, y] = center;
    (x - radius..=x + radius)
        .flat_map(move |i| (y - radius..=y + radius).map(move |j| [i, j]))
        .filter(move |&p| inside(p) && squared(p, center) <= radius * radius)
}

struct Island {
    town: City,
    base: Land,
    land: Land,
    shore: Option<Land>,
    radius: i32,
    extent: i32,
    shore_width: i32,
    land_padding: i32,
    road_padding: i32,
    variance: i32,
    anchors: Vec<Vec<Pos>>,
    waterfront: BTreeSet<Pos>,
}

pub(super) fn generate(grid: &mut Grid, rng: &mut Rng, size: i32, spacing: i32, sites: &Sites) {
    let config = sites.isolated_city();
    if config["enabled"] != true {
        return;
    }
    let minimum = setting(config, "min_city_size", 1);
    let maximum = setting(config, "max_city_size", SIZE / 2).min(SIZE / 2);
    let size = setting(config, "city_size", size).min(maximum);
    if size <= 0 || maximum < minimum {
        return;
    }
    let Some(base) = terrain(config["base_oter"].as_str().unwrap_or("")) else {
        return;
    };
    let Some(land) = terrain(config["land_oter"].as_str().unwrap_or("field")) else {
        return;
    };
    let shore = config["shore_oter"]
        .as_str()
        .filter(|s| !s.is_empty())
        .and_then(terrain);
    let count = coverage(rng, size, setting(config, "city_spacing", spacing));
    let limit = (SIZE as usize * 2).max(count * 200);
    let mut misses = 0;
    let mut placed = 0;
    while placed < count && misses < limit {
        misses += 1;
        let roll = profile(rng, size);
        let size = roll.radius.min(maximum);
        if size < minimum {
            continue;
        }
        let max_radius = SIZE / 2 - 2;
        let min_radius = (size + 3).min(max_radius);
        let radius = setting(config, "island_radius", size * 2 + 5).clamp(min_radius, max_radius);
        let land_padding =
            setting(config, "land_padding", (size / 4 + 3).clamp(4, 5) + 1).min(SIZE);
        let road_padding =
            setting(config, "road_padding", (size / 6 + 1).clamp(1, 2) + 1).min(SIZE);
        let variance = setting(config, "coastline_variance", (radius / 5).clamp(2, 6)).min(SIZE);
        let shore_width = if shore.is_some() {
            setting(config, "shore_width", 2).min(radius)
        } else {
            0
        };
        let extent = (size * 2 + land_padding + shore_width + (variance / 2).max(2))
            .clamp(radius, max_radius);
        let at = [(); 2].map(|_| rng.int(extent + 1, SIZE - extent - 2));
        if grid.get(at) != base || !disk(at, extent).all(|p| grid.get(p) == base) {
            continue;
        }
        let town = City { at, size };
        let mut island = Island {
            town,
            base,
            land,
            shore,
            radius,
            extent,
            shore_width,
            land_padding,
            road_padding,
            variance,
            anchors: Vec::new(),
            waterfront: BTreeSet::new(),
        };
        let mut candidate = grid.clone();
        let mut city = Builder::new(&mut candidate, sites, rng, town);
        for p in disk(at, extent) {
            let outer = squared(p, at) > (extent - 1).pow(2);
            city.grid
                .set(p, if outer { shore.unwrap_or(land) } else { land });
        }
        city.grid.set(at, Land::Road);
        if config["center_oter"]
            .as_str()
            .unwrap_or("road_nesw_manhole")
            == "road_nesw_manhole"
        {
            city.manhole(at);
        }
        let counter = city.rng.int(0, roll.finale_distance.unwrap_or(1));
        city.finale_in =
            (roll.finale_distance.is_some() && sites.has_pool("finales")).then_some(counter);
        if !island.place_anchors(&mut city, config, false) {
            continue;
        }
        city.streets();
        island.trim(&mut city, shore_width.min(1));
        if !island.place_anchors(&mut city, config, true) {
            continue;
        }
        island.connect(city.grid);
        island.trim(&mut city, shore_width);
        if config["register_city"] != false {
            candidate.cities.push(town);
        }
        *grid = candidate;
        placed += 1;
        misses = 0;
    }
}

impl Island {
    /// Shore sites need both land and water, and so run after the first trim.
    /// A missing mandatory site invalidates this entire candidate island.
    fn place_anchors(&mut self, city: &mut Builder<'_>, config: &Value, shore: bool) -> bool {
        for (key, required) in [("required_specials", true), ("optional_specials", false)] {
            for anchor in config[key].as_array().into_iter().flatten() {
                let location = anchor["placement"].as_str().unwrap_or("land");
                if (location == "shore") != shore
                    || self.town.size < setting(anchor, "min_city_size", 0)
                    || self.town.size > setting(anchor, "max_city_size", i32::MAX)
                    || self.radius < setting(anchor, "min_island_radius", 0)
                    || self.radius > setting(anchor, "max_island_radius", i32::MAX)
                {
                    continue;
                }
                let chance = setting(anchor, "chance", 100);
                if !required
                    && (chance == 0
                        || chance < 100 && city.rng.float(0.0, 100.0) > f64::from(chance))
                {
                    continue;
                }
                let Some(plan) = anchor["special"]
                    .as_str()
                    .and_then(|id| city.sites.plan(id))
                else {
                    if required {
                        return false;
                    }
                    continue;
                };
                let center = self.town.at;
                let radius = match location {
                    "center" => 0,
                    "shore" => (self.radius + plan.width()).min(SIZE),
                    _ => (self.radius - self.shore_width).min(self.town.size + self.land_padding),
                };
                let mut choices = disk(center, radius).collect::<Vec<_>>();
                city.rng.shuffle(&mut choices);
                let found = choices.into_iter().find_map(|p| {
                    if shore {
                        let dx = p[0] - center[0];
                        let dy = p[1] - center[1];
                        let outward = if dx.abs() > dy.abs() {
                            if dx > 0 {
                                1
                            } else {
                                3
                            }
                        } else if dy > 0 {
                            2
                        } else {
                            0
                        };
                        if city.fits(plan, p, outward) {
                            return Some((p, outward));
                        }
                    }
                    let mut turns = [0, 1, 2, 3];
                    let options = &mut turns[plan.rotations()];
                    city.rng.shuffle(options);
                    options
                        .iter()
                        .find(|&&r| city.fits(plan, p, r))
                        .map(|&r| (p, r))
                });
                if let Some((at, turns)) = found {
                    plan.put(city.grid, at, turns);
                    let footprint: Vec<_> = plan
                        .cells
                        .iter()
                        .filter(|c| c.at[2] == 0)
                        .map(|cell| cell.pos(at, turns))
                        .collect();
                    if shore {
                        self.waterfront.extend(footprint.iter().copied());
                    }
                    self.anchors.push(footprint);
                } else if required {
                    return false;
                }
            }
        }
        true
    }

    fn connect(&self, grid: &mut Grid) {
        for footprint in &self.anchors {
            let mut candidates: Vec<_> = footprint
                .iter()
                .flat_map(|&p| DIRS.map(|d| add(p, d)))
                .filter(|&p| inside(p) && !grid.get(p).water() && grid.get(p) != Land::Building)
                .collect();
            candidates.sort_unstable_by_key(|&p| (squared(p, self.town.at), p));
            candidates.dedup();
            for p in candidates {
                if roads::connect(grid, self.town.at, p) {
                    break;
                }
            }
        }
    }

    /// Coastline irregularity depends only on the center and the tile, so
    /// the two trims agree about the edge of the same cluster of buildings.
    fn adjustment(&self, at: Pos) -> i32 {
        let [x, y] = self.town.at.map(f64::from);
        let [px, py] = at.map(f64::from);
        let angle = (py - y).atan2(px - x);
        let a = 2.0 * angle + x * 0.173 + y * 0.071;
        let b = 5.0 * angle + x * 0.047 - y * 0.139;
        let c = px * 0.37 + py * 0.23 + x * 0.031 + y * 0.211;
        let wobble = a.sin() * 0.55 + b.sin() * 0.35 + c.sin() * 0.10;
        (wobble * f64::from(self.variance)).round() as i32
    }

    fn trim(&self, city: &mut Builder<'_>, width: i32) {
        let grid = &mut city.grid;
        let patch = disk(self.town.at, self.extent).collect::<Vec<_>>();
        let mut buildings = Vec::new();
        let mut roads = Vec::new();
        for &p in &patch {
            if self.waterfront.contains(&p) {
                continue;
            }
            match grid.get(p) {
                Land::Building => buildings.push(p),
                Land::Road => roads.push(p),
                _ => {}
            }
        }
        if buildings.is_empty() {
            buildings.clone_from(&roads);
        }
        let building_min = (self.land_padding - (self.variance / 3).max(2))
            .max(1)
            .min(self.land_padding);
        let road_min = (self.road_padding - 1).max(1).min(self.road_padding);
        let mut retained = vec![false; grid.land.len()];
        let mut protected = vec![false; grid.land.len()];
        for &p in &patch {
            let current = grid.get(p);
            if current != self.land && Some(current) != self.shore {
                continue;
            }
            let closest = |lots: &[Pos]| {
                lots.iter()
                    .map(|&q| squared(p, q))
                    .min()
                    .unwrap_or(i32::MAX)
            };
            let house = closest(&buildings);
            let road = closest(&roads);
            let shift = self.adjustment(p);
            let fixed = house <= building_min.pow(2) || road <= road_min.pow(2);
            if fixed
                || house <= (self.land_padding + shift).max(0).pow(2)
                || road <= (self.road_padding + shift / 2).max(0).pow(2)
            {
                grid.set(p, self.land);
                retained[index(p)] = true;
                protected[index(p)] = fixed;
            } else {
                grid.set(p, self.base);
            }
        }
        // Erode thin unprotected tips in two simultaneous passes.
        for pass in 0..2 {
            let mut carved = Vec::new();
            for &p in &patch {
                if !retained[index(p)] || protected[index(p)] {
                    continue;
                }
                let neighbors = (-1..=1)
                    .flat_map(|dx| (-1..=1).map(move |dy| [dx, dy]))
                    .filter(|&d| d != [0, 0] && retained[index(add(p, d))])
                    .count();
                let chance = match neighbors {
                    0..=2 => 1,
                    3 => 3,
                    4 if pass == 1 => 5,
                    _ => continue,
                };
                if city.rng.one_in(chance) {
                    carved.push(p);
                }
            }
            for p in carved {
                grid.set(p, self.base);
                retained[index(p)] = false;
            }
        }
        if let Some(shore) = self.shore.filter(|_| width > 0) {
            for p in patch {
                let ground = grid.get(p);
                if ground == self.base || ground == shore || self.waterfront.contains(&p) {
                    continue;
                }
                for q in disk(p, width) {
                    if grid.get(q) == self.base {
                        grid.set(q, shore);
                    }
                }
            }
        }
    }
}
