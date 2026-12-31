//! BN city coverage, branching streets and the lots facing each street.
mod island;
mod transit;

use super::{
    add,
    rng::Rng,
    sites::{Plan, Sites},
    City, Grid, Land, Pos, Tile, DIRS, SIZE,
};

/// Isolated towns are built after the highway pass, without a mainland road.
pub(super) fn isolated(grid: &mut Grid, rng: &mut Rng, size: i32, spacing: i32, sites: &Sites) {
    island::generate(grid, rng, size, spacing, sites);
}

/// Keep tracks and sewer runs out of occupied basements and special sites.
pub(super) fn underground(grid: &mut Grid) {
    transit::generate(grid);
}

/// Reserve a declared underground tunnel stub for a special site (`#438`).
pub(super) fn reserve_link(
    grid: &mut Grid,
    link: &super::sites::Connection,
    origin: Pos,
    turns: usize,
) -> Option<Tile> {
    transit::reserve(grid, link, origin, turns)
}

fn coverage(rng: &mut Rng, size: i32, spacing: i32) -> usize {
    let area = f64::from(SIZE * SIZE) * 0.5_f64.powi(spacing.max(0));
    let footprint = (2.0 * f64::from(size) + 1.0).powi(2) * 0.75;
    rng.roll_remainder(area / footprint) as usize
}

struct Profile {
    radius: i32,
    finale_distance: Option<i32>,
}

fn profile(rng: &mut Rng, size: i32) -> Profile {
    // BN constructs a named city for every attempt, even on occupied land.
    // The English town-name table contains 1,158 entries.
    rng.index(1158);
    let base = rng.int(size - 1, size + 1);
    let (radius, finale_distance) = if rng.one_in(3) {
        (1, None)
    } else if rng.one_in(2) {
        (base * 2 / 3, None)
    } else if rng.one_in(2) {
        (base * 3 / 2, Some(5))
    } else {
        (base * 2, Some(15))
    };
    Profile {
        radius: radius.max(1),
        finale_distance,
    }
}

/// Cities share the world settings unless a region supplies its own values.
pub(super) fn generate(grid: &mut Grid, rng: &mut Rng, size: i32, spacing: i32, sites: &Sites) {
    let setting = |key, fallback| match sites.city_param(key) {
        n if n < 0 => fallback,
        n => n,
    };
    let size = setting("city_size", size);
    if size <= 0 {
        return;
    }
    let count = coverage(rng, size, setting("city_spacing", spacing));
    let mut misses = 0;
    let mut finale_distance = 1;
    while grid.cities.len() < count && misses < SIZE * SIZE {
        misses += 1;
        let profile = profile(rng, size);
        let radius = profile.radius;
        if let Some(range) = profile.finale_distance {
            finale_distance = range;
        }
        if radius > SIZE / 2 {
            continue;
        }
        let at = [
            rng.int(radius - 1, SIZE - radius),
            rng.int(radius - 1, SIZE - radius),
        ];
        if !interior(at) || grid.get(at) != Land::Field {
            continue;
        }
        misses = 0;
        let town = City { at, size: radius };
        let finale = profile.finale_distance.is_some() && sites.has_pool("finales");
        let mut builder = Builder::new(grid, sites, rng, town);
        builder.build(finale, finale_distance);
        grid.cities.push(town);
    }
}

fn interior(p: Pos) -> bool {
    p.into_iter().all(|v| (1..SIZE - 1).contains(&v))
}

fn step([x, y]: Pos, dir: usize, n: i32) -> Pos {
    let [dx, dy] = DIRS[dir];
    [x + n * dx, y + n * dy]
}

/// Survey the entire road before placing a single building. At most two
/// adjacent road tiles may lie off its axis, including diagonals.
fn street_length(grid: &Grid, from: Pos, dir: usize, size: i32) -> i32 {
    let beyond = step(from, dir, size + 2);
    let extra = i32::from(interior(beyond) && grid.get(beyond).road());
    let mut length = 0;
    for distance in 0..=size + extra {
        let p = step(from, dir, distance);
        let land = grid.get(p);
        if !interior(p) || land.water() || land == Land::Building {
            break;
        }
        let mut beside = 0;
        for side in [-1, 1] {
            let neighbor = step(p, (dir + 1) % 4, side);
            for offset in -1..=1 {
                beside += i32::from(grid.get(step(neighbor, dir, offset)) == Land::Road);
            }
        }
        if beside >= 3 {
            break;
        }
        length = distance;
        if distance > 0 && land.road() {
            break;
        }
    }
    length
}

struct Builder<'a> {
    grid: &'a mut Grid,
    sites: &'a Sites,
    rng: &'a mut Rng,
    town: City,
    finale_in: Option<i32>,
    placed: bool,
    written: Vec<Tile>,
    ground: Vec<(Pos, Land)>,
}

impl<'a> Builder<'a> {
    fn new(grid: &'a mut Grid, sites: &'a Sites, rng: &'a mut Rng, town: City) -> Self {
        Self {
            grid,
            sites,
            rng,
            town,
            finale_in: None,
            placed: false,
            written: Vec::new(),
            ground: Vec::new(),
        }
    }

    fn road(&mut self, p: Pos) {
        self.ground.push((p, self.grid.get(p)));
        self.grid.set(p, Land::Road);
    }

    fn manhole(&mut self, [x, y]: Pos) {
        let tile = [x, y, -1];
        if !self.grid.tiles.contains_key(&tile) {
            self.grid.put(tile, "sewer_isolated".into());
            self.written.push(tile);
        }
    }

    fn streets(&mut self) {
        let first = self.rng.index(4);
        for dir in first..first + 4 {
            self.street(self.town.at, dir % 4, self.town.size, 2);
        }
    }

    /// A large city rerolls its streets if none of the first central lots
    /// can hold its landmark. An abandoned layout must leave no extra floors.
    fn build(&mut self, finale: bool, distance: i32) {
        for attempt in 1..=1500 {
            self.road(self.town.at);
            self.manhole(self.town.at);
            let count = self.rng.int(0, distance);
            self.finale_in = finale.then_some(count);
            self.streets();
            if !finale || self.placed || attempt == 1500 {
                break;
            }
            // A street can enter an earlier intersection. Undo ground
            // changes in reverse so the first terrain wins, even on retries.
            for (p, land) in self.ground.drain(..).rev() {
                self.grid.set(p, land);
            }
            for tile in self.written.drain(..) {
                self.grid.tiles.remove(&tile);
            }
        }
    }

    /// Branches alternate between narrow and wide blocks. Draw both lengths
    /// before building the left branch, which can itself start more streets.
    fn street(&mut self, from: Pos, dir: usize, size: i32, width: i32) {
        let length = street_length(self.grid, from, dir, size);
        if length == 0 {
            return;
        }
        for n in 1..=length {
            self.road(step(from, dir, n));
        }
        let next_width = if width == 2 { self.rng.int(3, 5) } else { 2 };
        let mut last_branch = 0;
        let left = (dir + 3) % 4;
        let right = (dir + 1) % 4;
        for n in 1..=length {
            let at = step(from, dir, n);
            if size - n >= 2 && n - last_branch > width {
                last_branch = n;
                let lengths = [left, right].map(|_| (size - self.rng.int(1, 3)).max(2));
                self.street(at, left, lengths[0], next_width);
                self.street(at, right, lengths[1], next_width);
                if self.rng.one_in(8) && DIRS.iter().all(|&d| self.grid.get(add(at, d)).road()) {
                    self.manhole(at);
                }
            }
            let attempt = self.finale_in == Some(0);
            if let Some(ref mut count) = self.finale_in {
                if *count > 0 {
                    *count -= 1;
                }
            }
            for side in [left, right] {
                if self.rng.one_in(4) {
                    continue;
                }
                if attempt && self.finale_in.is_some() {
                    self.placed = self.lot(at, left, true);
                    self.finale_in = None;
                } else {
                    self.lot(at, side, false);
                }
            }
        }

        let turn_length = size - self.rng.int(1, 3);
        if turn_length >= 2 && size == length {
            let end = step(from, dir, length);
            let turn = if self.rng.one_in(2) { right } else { left };
            self.street(end, turn, turn_length, 2);
            if self.rng.one_in(5) {
                self.street(end, (turn + 2) % 4, turn_length, next_width);
            }
        }
    }

    fn lot(&mut self, road: Pos, side: usize, finale: bool) -> bool {
        let at = add(road, DIRS[side]);
        let turns = (side + 2) % 4;
        let dx = at[0] - self.town.at[0];
        let dy = at[1] - self.town.at[1];
        let distance = (((dx * dx + dy * dy) as f32).sqrt() * 100.0 / self.town.size as f32) as i32;
        for _ in 0..10 {
            let pool = self.pool(distance, finale);
            let Some(plan) = self.sites.pick(pool, self.rng) else {
                return false;
            };
            if self.fits(plan, at, turns) {
                for cell in &plan.cells {
                    let p @ [x, y] = cell.pos(at, turns);
                    if cell.at[2] == 0 {
                        self.ground.push((p, self.grid.get(p)));
                    }
                    self.written.push([x, y, cell.at[2]]);
                }
                plan.put(self.grid, at, turns);
                for connection in &plan.connections {
                    if let Some(tile) = transit::reserve(self.grid, connection, at, turns) {
                        self.written.push(tile);
                    }
                }
                return true;
            }
        }
        false
    }

    /// BN draws all three radii for every attempt, including landmarks.
    fn pool(&mut self, distance: i32, finale: bool) -> &'static str {
        let mut radius = |key, spread| {
            let mean = self.sites.city_param(key);
            let sigma = self.sites.city_param(spread);
            (self.rng.normal(f64::from(mean), f64::from(sigma)) as i32).max(mean)
        };
        let shops = radius("shop_radius", "shop_sigma");
        let apartments = radius("apartment_radius", "apartment_sigma");
        let parks = radius("park_radius", "park_sigma");
        let urban = self.town.size > 10;
        if finale {
            "finales"
        } else if distance < shops {
            if urban {
                "urban_shops"
            } else {
                "shops"
            }
        } else if distance < parks {
            "parks"
        } else if urban && distance < apartments {
            "urban_houses"
        } else {
            "houses"
        }
    }

    fn fits(&self, plan: &Plan, at: Pos, turns: usize) -> bool {
        let vacant = |cell: &super::sites::Cell| {
            let [x, y] = cell.pos(at, turns);
            let z = cell.at[2];
            let p = [x, y];
            interior(p)
                && (-10..=10).contains(&z)
                && !self.grid.tiles.contains_key(&[x, y, z])
                && (z != 0
                    || (!self.grid.get(p).road()
                        && self.grid.get(p) != Land::Building
                        && !super::roads::reserved_approach(self.grid, p)))
                && !(z < 0 && matches!(self.grid.get(p), Land::Lake | Land::Shore))
        };
        plan.requirements().iter().all(|cell| {
            vacant(cell)
                && (cell.at[2] != 0
                    || self.sites.matches_for(
                        &cell.locations,
                        self.grid.get(cell.pos(at, turns)),
                        self.grid.legacy_region,
                    ))
        }) && plan.cells.iter().all(vacant)
    }
}

#[cfg(test)]
mod tests;
