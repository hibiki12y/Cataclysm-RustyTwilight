//! The fire of BN `process_fields_in_submap`, one step per second: it burns
//! the items, the furniture and the terrain of its tile, grows, spreads,
//! rises and falls. BN makes no smoke, debris or collapse here.
//!
//! [`Fields`] holds what only needs the map of one floor. The [`World`] half
//! below it burns items, edits tiles and reaches other floors. All draws come
//! from a stream per tile and second, so the length of a wait changes nothing.

use super::{
    kinds::{rolls, rules, shifted, Clock},
    Cloud, FieldKind, Fields,
};
use crate::{
    character::NativeItemState,
    overmap::{LevelCoord, Vertical},
    random::Random,
    world::{
        gates,
        items::has_flag,
        settlement::{index, point},
        World,
    },
    Definition, Item, Map, Point,
};
use FieldKind::{Fire, SoapyWater, Water, Web};

/// BN `eight_dirs_sm`, the order in which a fire looks around.
const EIGHT: [(i32, i32); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];
/// A fire never stores more fuel than one day.
const MOST_FUEL: i64 = -86_400;

/// How a terrain or furniture burns.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Tinder {
    any: bool,
    ash: bool,
    hard: bool,
}

impl Tinder {
    /// `map_data_common_t`: the JSON member `flammable` wins over the flags.
    fn of(def: &Definition) -> Self {
        let flag = |name| def.flags.contains(name);
        let flagged = || {
            ["FLAMMABLE", "FLAMMABLE_ASH", "FLAMMABLE_HARD"]
                .into_iter()
                .any(flag)
        };
        let any = def.site.flammable.unwrap_or_else(flagged);
        Self {
            any,
            ash: any && flag("FLAMMABLE_ASH"),
            hard: any && flag("FLAMMABLE_HARD"),
        }
    }

    fn basic(self) -> bool {
        self.any && !self.ash && !self.hard
    }
}

/// The terrain and the furniture of a tile.
#[derive(Clone, Copy)]
struct Ground {
    terrain: Tinder,
    furniture: Tinder,
    contained: bool,
    open: bool,
    swimmable: bool,
    pit: bool,
    sealed: bool,
}

impl Ground {
    fn at(map: &Map<'_>, p: Point) -> Option<Self> {
        let cell = map.at(p)?;
        Some(Self {
            terrain: Tinder::of(cell.terrain),
            furniture: cell.furniture.map(Tinder::of).unwrap_or_default(),
            contained: has_flag(cell, "FIRE_CONTAINER"),
            open: cell.terrain.flags.contains("NO_FLOOR"),
            swimmable: cell.terrain.flags.contains("SWIMMABLE"),
            pit: cell.terrain.id == "t_pit",
            sealed: has_flag(cell, "SEALED") && !has_flag(cell, "ALLOW_FIELD_EFFECT"),
        })
    }

    fn any(self) -> bool {
        self.terrain.any || self.furniture.any
    }

    fn can_burn(self) -> bool {
        !self.open && !self.contained && self.any()
    }
}

fn lava(map: &Map<'_>, p: Point) -> bool {
    map.at(p).is_some_and(|c| c.terrain.id == "t_lava")
}

/// What a fire takes away from its tile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Char {
    Terrain,
    Furniture,
    FurnitureToAsh,
}

/// What the step of one fire asks the World to do.
#[derive(Default)]
struct Flames {
    burnt: Option<Char>,
    rise: bool,
    fall: bool,
    changed: bool,
}

/// What only the World knows about the tile of a fire.
#[derive(Clone, Copy, Default)]
struct Near {
    items: bool,
    rise: bool,
    fall: bool,
}

/// BN `one_in`, which draws nothing for one or less.
fn one_in(rng: &mut Random, n: u64) -> bool {
    n <= 1 || rng.below(n) == 0
}

/// BN `roll_remainder`: the fraction is the chance of one more.
pub(in crate::world) fn roll_remainder(value: f64, rng: &mut Random) -> i64 {
    let whole = value.trunc();
    let rest = value - whole;
    if rest != 0. && rng.uniform() <= rest.abs() {
        (whole + rest.signum()) as i64
    } else {
        whole as i64
    }
}

impl Fields {
    fn fire(&self, i: u32) -> Option<Cloud> {
        self.cloud(i, Fire)
    }

    /// The highest intensity of the flammable fields on a tile, which all go
    /// when a fire takes them.
    fn puddle(&self, map: &Map<'_>, i: u32) -> Option<u8> {
        let cell = self.cells.get(&i)?;
        cell.iter()
            .filter(|(&kind, _)| rules(map, kind).nature.flammable)
            .map(|(_, cloud)| cloud.intensity)
            .max()
    }

    fn drain_puddles(&mut self, map: &Map<'_>, i: u32) {
        let Some(cell) = self.cells.get_mut(&i) else {
            return;
        };
        cell.retain(|&kind, _| !rules(map, kind).nature.flammable);
        if cell.is_empty() {
            self.cells.remove(&i);
        }
        self.invalidate_fire();
    }

    pub(in crate::world::environment) fn set(&mut self, i: u32, kind: FieldKind, cloud: Cloud) {
        self.cells.entry(i).or_default().insert(kind, cloud);
        self.invalidate_fire();
    }

    /// `field::add_field` for the stacking type `duration`: more fire on a
    /// burning tile is fuel and not intensity. Lava stays as it is.
    pub(super) fn feed(&mut self, map: &Map<'_>, i: u32, fire: Cloud) {
        if lava(map, point(map, i)) {
            return;
        }
        let life = i64::from(rules(map, Fire).half_life);
        match self.fire(i) {
            Some(_) if fire.age < life => {
                self.change(i, Fire, |c| c.grow_older(fire.age - life));
            }
            Some(_) => {}
            None => self.set(i, Fire, fire),
        }
    }

    /// BN `mod_field_intensity`, by which a burning corpse or a spell adds
    /// fire: the levels rise and the stored fuel stays.
    pub(super) fn raise(&mut self, map: &Map<'_>, i: u32, levels: u8) {
        if lava(map, point(map, i)) {
            return;
        }
        match self.fire(i) {
            Some(_) => self.change(i, Fire, |c| {
                c.intensity = c.intensity.saturating_add(levels).min(3);
            }),
            None => {
                let fire = Cloud {
                    intensity: levels,
                    age: 0,
                };
                self.set(i, Fire, fire);
            }
        }
    }

    /// The rain of one second on the fires that were there when it began. BN
    /// adds it before any field acts, so a newer fire stays a newborn.
    pub(super) fn rain_fires(&mut self, map: &Map<'_>, clock: &Clock) {
        let divisor = i64::from(rules(map, Fire).nature.rain_divisor);
        if clock.rain == 0 || divisor <= 0 {
            return;
        }
        for (&i, cell) in &mut self.cells {
            let p = point(map, i);
            if let Some(fire) = cell.get_mut(&Fire) {
                if map.outdoors(p) && !lava(map, p) {
                    fire.grow_older(clock.rain / divisor);
                }
            }
        }
        self.invalidate_fire();
    }

    /// BN `ignite_fuel_field`. Whether there was a flammable puddle. A new
    /// fire with `start` zero starts as a newborn.
    fn ignite(&mut self, map: &Map<'_>, i: u32, start: i64) -> bool {
        let Some(fuel) = self.puddle(map, i) else {
            return false;
        };
        let level = fuel.clamp(2, 3);
        let age = -600 * i64::from(fuel);
        match self.fire(i) {
            Some(_) => self.change(i, Fire, |c| {
                c.intensity = c.intensity.max(level);
                c.grow_older(age);
            }),
            None => {
                let age = if start == 0 { 0 } else { age };
                let fire = Cloud {
                    intensity: level,
                    age,
                };
                self.set(i, Fire, fire);
            }
        }
        self.drain_puddles(map, i);
        true
    }

    /// The water or soap that would put out a fire on this tile.
    fn douse(&self, map: &Map<'_>, i: u32) -> Option<FieldKind> {
        [Water, SoapyWater].into_iter().find(|&kind| {
            self.cloud(i, kind)
                .is_some_and(|c| c.intensity >= rules(map, kind).levels())
        })
    }

    /// Cap the stored fuel, then let a puddle put the fire out or feed it.
    /// None when it went out.
    fn stoke(&mut self, map: &Map<'_>, i: u32) -> Option<u8> {
        self.change(i, Fire, |c| c.age = c.age.max(MOST_FUEL));
        if let Some(water) = self.douse(map, i) {
            self.change(i, water, |c| c.intensity -= 1);
            if self.cloud(i, water).is_some_and(|c| c.intensity == 0) {
                self.erase(i, water);
            }
            self.change(i, Fire, |c| (c.intensity, c.age) = (0, 0));
            return None;
        }
        let age = self.fire(i)?.age;
        self.ignite(map, i, age);
        Some(self.fire(i)?.intensity)
    }

    /// Whether this fire can do anything but get older. Too much care costs
    /// only time, too little changes results.
    fn alive(&self, map: &Map<'_>, i: u32, near: Near) -> bool {
        let Some(fire) = self.fire(i) else {
            return false;
        };
        let p = point(map, i);
        let Some(tile) = Ground::at(map, p) else {
            return false;
        };
        if fire.age < MOST_FUEL
            || self.douse(map, i).is_some()
            || self.puddle(map, i).is_some()
            || near.items
            || tile.can_burn()
            || near.fall
            || fire.age < 0 && fire.intensity < 3
        {
            return true;
        }
        !tile.contained
            && (near.rise && fire.intensity == 3
                || EIGHT.into_iter().any(|(dx, dy)| {
                    let Some(q) = shifted(map, p, dx, dy) else {
                        return false;
                    };
                    let j = index(map, q);
                    self.fire(j).is_some()
                        || self.cloud(j, Web).is_some()
                        || self.puddle(map, j).is_some()
                        || fire.intensity > 1 && Ground::at(map, q).is_some_and(Ground::any)
                }))
    }

    /// The neighbors of `p` that take part: the same side of a pit edge.
    fn around<'m>(
        map: &'m Map<'_>,
        p: Point,
        pit: bool,
        first: usize,
    ) -> impl Iterator<Item = (usize, u32, Ground)> + 'm {
        (0..8).filter_map(move |c| {
            let n = (first + c) % 8;
            let (dx, dy) = EIGHT[n];
            let q = shifted(map, p, dx, dy)?;
            let ground = Ground::at(map, q)?;
            (ground.pit == pit).then(|| (n, index(map, q), ground))
        })
    }

    /// The fuel of the tile and everything a fire does to its own floor.
    /// `fuel` is what its items gave, `tinder` which neighbors hold an item
    /// that burns, in the order of [`EIGHT`].
    fn blaze(
        &mut self,
        map: &Map<'_>,
        i: u32,
        fuel: i64,
        tinder: [bool; 8],
        rng: &mut Random,
    ) -> Flames {
        let mut out = Flames::default();
        let p = point(map, i);
        let (Some(tile), Some(fire)) = (Ground::at(map, p), self.fire(i)) else {
            return out;
        };
        let level = fire.intensity;
        let mut added = fuel;
        if tile.can_burn() {
            if tile.swimmable {
                self.change(i, Fire, |c| c.grow_older(240));
            }
            let (terrain, furniture) = (tile.terrain, tile.furniture);
            let destroys = |rng: &mut Random| {
                level > 1 && one_in(rng, 200_u64.saturating_sub(50 * u64::from(level)))
            };
            let burns = 5 - i64::from(level);
            if terrain.basic() || furniture.basic() {
                added += burns;
                if destroys(rng) {
                    out.burnt = Some(if furniture.basic() {
                        Char::Furniture
                    } else {
                        Char::Terrain
                    });
                }
            } else if (terrain.hard || furniture.hard) && one_in(rng, 3) {
                added += 4 - i64::from(level);
                if destroys(rng) {
                    out.burnt = Some(if furniture.hard {
                        Char::Furniture
                    } else {
                        Char::Terrain
                    });
                }
            } else if terrain.ash {
                added += burns;
                out.burnt = destroys(rng).then_some(Char::Terrain);
            } else if furniture.ash {
                added += burns;
                out.burnt = destroys(rng).then_some(Char::FurnitureToAsh);
            }
        }
        if added != 0 {
            self.change(i, Fire, |c| c.grow_older(added.saturating_neg()));
        } else if tile.can_burn() {
            self.change(i, Fire, |c| c.grow_older(10 * i64::from(level)));
        }
        let spreads = !tile.contained;
        out.rise = spreads && level == 3;
        out.fall = tile.open;
        self.gather(map, i, tile, rng, &mut out);
        if spreads {
            self.spread(map, i, tile, tinder, rng, &mut out);
        }
        out
    }

    /// Either the excess fuel flows to the fires around, or the fire grows.
    fn gather(&mut self, map: &Map<'_>, i: u32, tile: Ground, rng: &mut Random, out: &mut Flames) {
        let p = point(map, i);
        let Some(fire) = self.fire(i) else { return };
        let level = fire.intensity;
        if !tile.contained && level > 1 && one_in(rng, 3) {
            let first = rng.below(8) as usize + 1;
            let pit = tile.pit;
            for (_, j, _) in Self::around(map, p, pit, first) {
                let own = self.fire(i).expect("burning tile").age;
                if own >= 0 {
                    break;
                }
                let Some(other) = self.fire(j).filter(|_| !lava(map, point(map, j))) else {
                    continue;
                };
                if other.intensity <= level || other.age > own {
                    if other.intensity < 2 {
                        out.changed = true;
                    }
                    self.change(j, Fire, |c| {
                        if c.intensity < 2 {
                            c.intensity += 1;
                        }
                        c.grow_older(-300);
                    });
                    self.change(i, Fire, |c| c.grow_older(300));
                }
            }
        } else if fire.age < 0 && level < 3 {
            let most = if fire.age < -30_000 {
                3
            } else {
                let fires = EIGHT
                    .into_iter()
                    .filter_map(|(dx, dy)| shifted(map, p, dx, dy))
                    .filter(|&q| !lava(map, q) && self.fire(index(map, q)).is_some())
                    .count();
                let most = 1 + u8::from(fires >= 3) + u8::from(fires >= 7);
                if most < 2 && fire.age < -3000 {
                    2
                } else {
                    most
                }
            };
            if level < most {
                self.change(i, Fire, |c| {
                    c.intensity += 1;
                    c.grow_older(600 * i64::from(c.intensity));
                });
                out.changed = true;
            }
        }
    }

    fn spread(
        &mut self,
        map: &Map<'_>,
        i: u32,
        tile: Ground,
        tinder: [bool; 8],
        rng: &mut Random,
        out: &mut Flames,
    ) {
        let p = point(map, i);
        // Puddles catch at every intensity.
        for (_, j, _) in Self::around(map, p, tile.pit, 0) {
            if self.fire(j).is_none() && self.ignite(map, j, 0) {
                self.change(i, Fire, |c| c.grow_older(60));
                out.changed = true;
            }
        }
        let level = self.fire(i).map_or(0, |c| c.intensity);
        if level == 0 {
            return;
        }
        let first = rng.below(8) as usize + 1;
        for (n, j, there) in Self::around(map, p, tile.pit, first) {
            if self.fire(j).is_some() || one_in(rng, 2 * u64::from(level)) {
                continue;
            }
            let web = self.cloud(j, Web).is_some();
            let mut chance = 25 * (u64::from(level) - 1);
            if web {
                chance = 50 + chance / 2;
            }
            let power = level + u8::from(one_in(rng, 5));
            if 1 + rng.below(100) >= chance || !(there.any() || web) {
                continue;
            }
            let (terrain, furniture) = (there.terrain, there.furniture);
            let age = self.fire(i).expect("burning tile").age;
            let lights = power >= 3 && age < 0 && one_in(rng, 20)
                || power >= 2 && (terrain.basic() || furniture.basic()) && one_in(rng, 2)
                || power >= 2 && (terrain.ash || furniture.ash) && one_in(rng, 2)
                || power >= 3 && (terrain.hard || furniture.hard) && one_in(rng, 5)
                || web
                || tinder[n] && one_in(rng, 5);
            if lights {
                let fire = Cloud {
                    intensity: 1,
                    age: 120,
                };
                self.set(j, Fire, fire);
                self.change(i, Fire, |c| c.grow_older(60));
                if web {
                    self.erase(j, Web);
                }
                out.changed = true;
            }
        }
    }
}

/// The items of the survivor's floor by the square they lie on, in id order.
type Piles = std::collections::HashMap<Point, Vec<u64>>;

impl<'a> World<'a> {
    /// Whether fire burns fuel by the rules of this game.
    pub(in crate::world) fn burns_fuel(&self) -> bool {
        self.in_wave(gates::W_FIRE_FUEL)
    }

    /// BN has no weather while the survivor is under water or below ground.
    pub(super) fn weather_passes_by(&self) -> bool {
        let z =
            LevelCoord::on_map(self.active_zone(), &self.map).map_or(self.map.elevation(), |c| c.z);
        self.oxygen().is_some() || z < 0
    }

    /// The terrain above, on a visited floor of a layered game.
    fn floor_at(&self, p: Point, dir: Vertical) -> Option<(String, &'a Definition)> {
        if !self.layered_floors_enabled() {
            return None;
        }
        let zone = self.floor_beside(self.active_zone(), dir)?;
        let terrain = self.zone_map(&zone)?.resident(p)?.terrain;
        Some((zone, terrain))
    }

    fn catches_above(&self, p: Point) -> Option<String> {
        let (zone, above) = self.floor_at(p, Vertical::Up)?;
        (above.flags.contains("NO_FLOOR") || Tinder::of(above).any).then_some(zone)
    }

    fn fire_alive(&self, i: u32) -> bool {
        let e = self.environment.as_ref().expect("enabled");
        let p = point(&self.map, i);
        let (Some(tile), Some(fire)) = (Ground::at(&self.map, p), e.here.fire(i)) else {
            return false;
        };
        let near = Near {
            items: !tile.sealed && !self.items_at(p).is_empty(),
            rise: fire.intensity == 3 && self.catches_above(p).is_some(),
            fall: tile.open && self.floor_at(p, Vertical::Down).is_some(),
        };
        e.here.alive(&self.map, i, near)
    }

    /// Whether a fire of this floor has something to do. `loose` leaves the
    /// contained ones out, which cannot reach anybody.
    pub(super) fn any_fire_alive(&self, loose: bool) -> bool {
        let Some(e) = &self.environment else {
            return false;
        };
        e.here.cells.iter().any(|(&i, cell)| {
            let p = point(&self.map, i);
            cell.contains_key(&Fire)
                && !lava(&self.map, p)
                && !(loose && Ground::at(&self.map, p).is_some_and(|g| g.contained))
                && self.fire_alive(i)
        })
    }

    /// One second of every fire among the tiles that held a field when the
    /// second began. `aged` is how far the other floors are settled.
    pub(in crate::world::environment) fn burn_second(
        &mut self,
        clock: &Clock,
        held: &[u32],
        aged: &mut u64,
    ) -> bool {
        self.burn_second_inner(clock, held, Some(aged))
    }

    /// One second of fire for a parked zone: skips cross-floor `rise`/`fall`
    /// because the active zone is stashed outside `e.parked` and neighboring
    /// parked zones track their own `parked_at` timestamps.
    pub(in crate::world::environment) fn burn_second_local(
        &mut self,
        clock: &Clock,
        held: &[u32],
    ) -> bool {
        self.burn_second_inner(clock, held, None)
    }

    fn burn_second_inner(
        &mut self,
        clock: &Clock,
        held: &[u32],
        mut aged: Option<&mut u64>,
    ) -> bool {
        let mut changed = false;
        let mut piles = None;
        for &i in held {
            let p = point(&self.map, i);
            let e = self.environment.as_mut().expect("enabled");
            if e.here.fire(i).is_none() || lava(&self.map, p) {
                continue;
            }
            if e.here.fire(i).is_some_and(|c| c.age != 0) && self.fire_alive(i) {
                changed |= self.step_fire(clock, i, &mut piles, aged.as_deref_mut());
            }
            let second = Clock { rain: 0, ..*clock };
            let e = self.environment.as_mut().expect("enabled");
            changed |= e.here.finish(&self.map, &second, i, Fire);
        }
        changed
    }

    fn step_fire(
        &mut self,
        clock: &Clock,
        i: u32,
        piles: &mut Option<Piles>,
        mut aged: Option<&mut u64>,
    ) -> bool {
        let p = point(&self.map, i);
        let e = self.environment.as_mut().expect("enabled");
        let Some(level) = e.here.stoke(&self.map, i) else {
            return true;
        };
        let Some(tile) = Ground::at(&self.map, p) else {
            return false;
        };
        let mut rng = Random(rolls(clock.seed, clock.to, i, Fire).next() ^ 0x6675_656c);
        let mut fuel = 0;
        if !tile.sealed && !self.items_at(p).is_empty() {
            let piles = piles.get_or_insert_with(|| {
                let mut piles = Piles::new();
                for item in self.instances() {
                    if let Some(at) = item.position {
                        piles.entry(at).or_default().push(item.id);
                    }
                }
                piles
            });
            let pile = piles.get(&p).map_or(&[][..], Vec::as_slice);
            fuel = self.burn_items(p, pile, (level, tile.contained), &mut rng);
        }
        if !tile.sealed {
            fuel += self.burn_corpses_at(p, (level, tile.contained), &mut rng);
        }
        let tinder = self.tinder_around(p);
        let e = self.environment.as_mut().expect("enabled");
        let flames = e.here.blaze(&self.map, i, fuel, tinder, &mut rng);
        if let Some(part) = flames.burnt {
            self.burn_away(p, part);
        }
        if flames.rise {
            if let Some(aged) = aged.as_deref_mut() {
                if let Some(zone) = self.catches_above(p) {
                    self.rise(clock, p, &zone, aged);
                }
            }
        }
        if flames.fall {
            if let Some(aged) = aged {
                if let Some((zone, _)) = self.floor_at(p, Vertical::Down) {
                    self.fall(clock, i, &zone, aged, &mut rng);
                }
            }
        }
        flames.changed
    }

    fn burn_away(&mut self, p: Point, part: Char) {
        let data = self.map.catalog();
        let Some(mut cell) = self.map.at(p) else {
            return;
        };
        match part {
            Char::Terrain => match data.terrain("t_dirt") {
                Some(dirt) => cell.terrain = dirt,
                None => return,
            },
            Char::Furniture => cell.furniture = None,
            Char::FurnitureToAsh => match data.furniture("f_ash") {
                Some(ash) => cell.furniture = Some(ash),
                None => return,
            },
        }
        self.burn_tile(p, cell);
    }

    /// The fields of a floor without the player, aged up to this second, so
    /// that a fire written there waits for the next one.
    fn floor_fields(&mut self, clock: &Clock, zone: &str, aged: &mut u64) -> Option<&mut Fields> {
        if self.in_wave(crate::gates::SM_PARKED_FIELDS) {
            self.parked_tick(zone, clock.to * u64::from(crate::MOVES_PER_TURN));
        } else if *aged < clock.to {
            self.settle_parked(Clock {
                from: *aged,
                ..*clock
            });
            *aged = clock.to;
        }
        self.environment
            .as_mut()?
            .parked
            .get_mut(zone)
            .map(std::sync::Arc::make_mut)
    }

    fn rise(&mut self, clock: &Clock, p: Point, zone: &str, aged: &mut u64) {
        let i = index(&self.map, p);
        let Some(fields) = self.floor_fields(clock, zone, aged) else {
            return;
        };
        if fields.fire(i).is_some() {
            fields.change(i, Fire, |c| c.grow_older(-2));
        } else {
            let fire = Cloud {
                intensity: 1,
                age: 0,
            };
            fields.set(i, Fire, fire);
        }
    }

    fn fall(&mut self, clock: &Clock, i: u32, zone: &str, aged: &mut u64, rng: &mut Random) {
        let e = self.environment.as_ref().expect("enabled");
        let Some(own) = e.here.fire(i).map(|c| c.intensity) else {
            return;
        };
        let Some(fields) = self.floor_fields(clock, zone, aged) else {
            return;
        };
        let lose = match fields.fire(i).map(|c| c.intensity) {
            None => {
                let fire = Cloud {
                    intensity: 1,
                    age: 0,
                };
                fields.set(i, Fire, fire);
                true
            }
            Some(below) => {
                let mut most = own.max(below);
                if most < 3 && own == below {
                    most += 1;
                }
                let lose = below < 3 || one_in(rng, 10);
                fields.change(i, Fire, |c| c.intensity = most);
                lose
            }
        };
        if lose {
            let e = self.environment.as_mut().expect("enabled");
            e.here
                .change(i, Fire, |c| c.intensity = c.intensity.saturating_sub(1));
        }
    }

    /// Which neighbors hold something that burns.
    fn tinder_around(&self, p: Point) -> [bool; 8] {
        EIGHT.map(|(dx, dy)| shifted(&self.map, p, dx, dy).is_some_and(|q| self.tinder_on(q)))
    }

    fn tinder_on(&self, p: Point) -> bool {
        let data = self.map.catalog();
        self.items_at(p).iter().any(|&(kind, _)| {
            data.definition_for_item(kind)
                .is_some_and(|def| data.flammable(def, 0))
        })
    }

    /// An incendiary cloud lights the tile `p`: once for fuel of the tile,
    /// once for items that burn, and then the puddles.
    pub(super) fn spark(&mut self, p: Point) {
        let Some(tile) = Ground::at(&self.map, p) else {
            return;
        };
        let item = self.tinder_on(p);
        let i = index(&self.map, p);
        let e = self.environment.as_mut().expect("enabled");
        let fire = Cloud {
            intensity: 1,
            age: 0,
        };
        for burns in [tile.any(), item] {
            if burns {
                e.here.feed(&self.map, i, fire);
            }
        }
        e.here.ignite(&self.map, i, 0);
        self.invalidate_visibility();
    }

    /// The fire that a cutting torch leaves in goods: BN's `add_field` with
    /// an intensity of 1 and an age of 10 minutes.
    pub(in crate::world) fn torch_fire(&mut self, p: Point) {
        if self.environment.is_none() || self.map.at(p).is_none() {
            return;
        }
        let i = index(&self.map, p);
        let e = self.environment.as_mut().expect("enabled");
        let fire = Cloud {
            intensity: 1,
            age: 600,
        };
        e.here.feed(&self.map, i, fire);
        self.invalidate_visibility();
    }

    /// Lit explosives stay with their timer, and bodies with their own rules.
    fn fireproof(&self, id: u64) -> bool {
        self.item_state(id).is_some_and(|s| s.corpse.is_some())
            || self
                .saved_ranged()
                .iter()
                .flat_map(|state| &state.explosives)
                .any(|bomb| bomb.item == Some(id))
    }

    /// The units of a pile as BN stacks: equal packs of a type that counts by
    /// charges are one.
    pub(in crate::world) fn stacks(&self, pile: &[u64]) -> Vec<(Item, Vec<u64>)> {
        type Key = (Item, Option<NativeItemState>, (u32, i128, i128));
        let mut out: Vec<(Item, Vec<u64>)> = Vec::new();
        let mut packs: Vec<(Key, usize)> = Vec::new();
        for &id in pile {
            let Some(item) = self.instance(id) else {
                continue;
            };
            if self.fireproof(id) {
                continue;
            }
            let charged = self
                .item_definition(item.kind)
                .is_some_and(|def| def.count_by_charges);
            if !charged {
                out.push((item.kind, vec![id]));
                continue;
            }
            let key = (
                item.kind,
                self.item_state(id).cloned(),
                self.burn_stack_key(id),
            );
            match packs.iter().find(|(known, _)| *known == key) {
                Some(&(_, n)) => out[n].1.push(id),
                None => {
                    packs.push((key, out.len()));
                    out.push((item.kind, vec![id]));
                }
            }
        }
        out
    }

    /// One second of fire for the items of a tile, in seconds of fuel. At
    /// most twice the intensity of stacks are destroyed.
    fn burn_items(
        &mut self,
        p: Point,
        pile: &[u64],
        (level, contained): (u8, bool),
        rng: &mut Random,
    ) -> i64 {
        let data = self.map.catalog();
        let mut fuel = 0_f32;
        let mut destroyed = 0;
        let mut made = Vec::new();
        for (kind, ids) in self.stacks(pile) {
            if destroyed >= 2 * u32::from(level) {
                break;
            }
            let Some(def) = data.definition_for_item(kind) else {
                continue;
            };
            let heat = data.scorch(def, level, contained);
            fuel += match heat.smothers {
                Some([low, high]) => {
                    let drawn = low + rng.below(u64::from(high - low) + 1) as u32;
                    (heat.fuel - drawn as f32) * heat.stack
                }
                None => heat.fuel,
            };
            if heat.burn <= 0. {
                continue;
            }
            let (lost_mg, gone) = if def.count_by_charges {
                self.burn_charges(def, &ids, heat.burn, rng)
            } else {
                self.burn_unit(def, ids[0], p, heat.burn, rng)
            };
            destroyed += u32::from(gone);
            if lost_mg > 0 {
                made.extend(data.burn_products(def, lost_mg));
            }
        }
        for (kind, n) in made {
            self.drop_burn_product(p, kind, n, false);
        }
        roll_remainder(f64::from(fuel), rng)
    }

    /// The charges that a stack loses: their mass, and whether none is left.
    fn burn_charges(
        &mut self,
        def: &crate::ItemDefinition,
        ids: &[u64],
        burn: f32,
        rng: &mut Random,
    ) -> (u64, bool) {
        let held: u64 = ids
            .iter()
            .map(|&id| u64::from(self.pack_charges(id).unwrap_or(0)))
            .sum();
        let data = self.map.catalog();
        let loss = roll_remainder(data.burnt_charges(def, burn), rng);
        let lost = u64::try_from(loss).unwrap_or(0).min(held);
        let mut left = lost;
        for &id in ids {
            let n = u64::from(self.pack_charges(id).unwrap_or(0)).min(left);
            if n > 0 {
                self.consume_material(id, n as u16);
                left -= n;
            }
        }
        if lost > 0 {
            self.invalidate_visibility();
        }
        (def.weight_for(1).saturating_mul(lost), lost == held)
    }

    fn burn_unit(
        &mut self,
        def: &crate::ItemDefinition,
        id: u64,
        p: Point,
        burn: f32,
        rng: &mut Random,
    ) -> (u64, bool) {
        let before = self.burnt(id);
        let added = roll_remainder(f64::from(burn), rng).clamp(0, i64::from(i32::MAX));
        let burnt = (i64::from(before) + added).min(i64::from(i32::MAX)) as u32;
        let data = self.map.catalog();
        if u64::from(burnt) >= data.burn_limit(def) {
            let Some(item) = self.instance(id) else {
                return (0, false);
            };
            let (mut mass, _) = self.physical_dimensions(id, item.kind, item.count, None);
            // BN `weight(false)` has a magazine outside a gun without rounds.
            if data.gun_stats(item.kind).is_none() {
                if let Some((round, n)) = self.magazine_load(id) {
                    let rounds = data.item_definition(self.item_id(round));
                    mass = mass.saturating_sub(rounds.map_or(0, |d| d.weight_for(n)));
                }
            }
            self.destroy_burnt_item(id, p);
            return (mass, true);
        }
        if burnt != before {
            // A loose liquid takes no record; fire never gives it one.
            let _ = self.update_item_state(id, |state| state.burnt = burnt);
        }
        (0, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, MapSpec, Wave};
    use std::{path::Path, sync::OnceLock};

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load(&root).unwrap()
        })
    }

    const HERE: Point = Point { x: 2, y: 2 };

    fn floor(here: &str) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": [".....", ".....", "..x..", ".....", "....."],
            "fill_ter": "t_rock_floor",
            "terrain": {".": "t_rock_floor", "x": here},
        }))
        .unwrap();
        let map = spec.build(data()).unwrap();
        let mut world = World::new(map, Point { x: 0, y: 0 }).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.enable_settlement(Calendar::default()).unwrap();
        world.enable_environment(Calendar::default(), 9).unwrap();
        world
    }

    fn fire(world: &World<'_>, p: Point) -> (u8, i64) {
        let age = world.signed_field_age_at(p, Fire).unwrap_or(0);
        (world.field_at(p, Fire), age)
    }

    /// A fire that can do nothing is skipped by the full step. The test gives
    /// a lone fire its stored fuel: it only gets older, and a store of more
    /// than a day is cut to a day first.
    #[test]
    fn a_lone_fire_only_gets_older() {
        for (age, next) in [(-600, -599), (-1800, -1799), (-90_000, -86_399)] {
            let mut world = floor("t_rock_floor");
            let i = index(&world.map, HERE);
            let e = world.environment.as_mut().unwrap();
            e.here.set(i, Fire, Cloud { intensity: 3, age });
            assert_eq!(world.any_fire_alive(false), age < MOST_FUEL);
            world.advance_time(100).unwrap();
            assert_eq!(fire(&world, HERE), (3, next));
        }
    }

    /// The five rows of an incendiary spark on a tile that did not burn: what
    /// is there decides the intensity and the stored fuel.
    #[test]
    fn a_spark_lights_what_is_there() {
        for (terrain, paper, oil, expected) in [
            ("t_wall_wood", false, 0, (1, 0)),
            ("t_floor", true, 0, (1, -1800)),
            ("t_rock_floor", false, 1, (2, 0)),
            ("t_floor", false, 3, (3, -1800)),
            ("t_floor", true, 1, (2, -2400)),
            ("t_rock_floor", false, 0, (0, 0)),
        ] {
            let mut world = floor(terrain);
            if paper {
                world.place_item_by_id(HERE, "paper", 1).unwrap();
            }
            if oil > 0 {
                world.place_field(HERE, "fd_oil", oil).unwrap();
            }
            world.spark(HERE);
            assert_eq!(fire(&world, HERE), expected, "{terrain} {paper} {oil}");
            assert_eq!(world.field_at(HERE, FieldKind::Oil), 0);
        }
    }

    /// The three kinds of fuel and the override of the JSON member.
    #[test]
    fn tiles_burn_by_their_flags() {
        let tinder = |id| Tinder::of(data().terrain(id).unwrap());
        assert!(tinder("t_wall_wood").basic());
        assert!(tinder("t_floor").hard && !tinder("t_floor").basic());
        assert!(tinder("t_door_c").ash);
        assert!(!tinder("t_rock_floor").any);
    }

    /// BN raises a fire from a burning corpse or a spell with
    /// `mod_field_intensity`: more levels, the same stored fuel. The test
    /// places such an area on a burning tile and on a free one.
    #[test]
    fn a_released_fire_raises_the_fire_there() {
        let mut world = floor("t_rock_floor");
        world.add_field(HERE, Fire, 1).unwrap();
        world.advance_time(500).unwrap();
        assert_eq!(fire(&world, HERE), (1, 5));
        let beside = Point { x: 3, y: 2 };
        world.place_field_area(Fire, vec![(HERE, 2), (beside, 2)]);
        assert_eq!(fire(&world, HERE), (3, 5));
        assert_eq!(fire(&world, beside), (2, 0));
    }

    /// How often one second of fire takes a tile of each kind of fuel: BN
    /// draws one in 200 - 50 I, after one in 3 for the hard kind. The test
    /// runs the fire step of one tile many times and counts what burns away.
    #[test]
    fn each_kind_of_fuel_burns_away_at_its_rate() {
        const TRIES: u32 = 60_000;
        for (terrain, chair, level, parts) in [
            (
                "t_wall_wood",
                false,
                2,
                [(Char::Terrain, 600), (Char::FurnitureToAsh, 0)],
            ),
            (
                "t_door_c",
                false,
                3,
                [(Char::Terrain, 1200), (Char::FurnitureToAsh, 0)],
            ),
            (
                "t_floor",
                false,
                2,
                [(Char::Terrain, 200), (Char::FurnitureToAsh, 0)],
            ),
            (
                "t_floor",
                false,
                3,
                [(Char::Terrain, 400), (Char::FurnitureToAsh, 0)],
            ),
            // A failed roll for the hard floor falls through to the chair.
            (
                "t_floor",
                true,
                2,
                [(Char::Terrain, 200), (Char::FurnitureToAsh, 400)],
            ),
        ] {
            let mut world = floor(terrain);
            if chair {
                let mut cell = world.map.at(HERE).unwrap();
                cell.furniture = data().furniture("f_chair");
                world.burn_tile(HERE, cell);
                assert!(world.map.at(HERE).unwrap().furniture.is_some());
            }
            let i = index(&world.map, HERE);
            let mut rng = Random(7);
            let mut burnt = Vec::new();
            for _ in 0..TRIES {
                let e = world.environment.as_mut().unwrap();
                e.here.cells.clear();
                let fire = Cloud {
                    intensity: level,
                    age: 0,
                };
                e.here.set(i, Fire, fire);
                let flames = e.here.blaze(&world.map, i, 0, [false; 8], &mut rng);
                burnt.extend(flames.burnt);
            }
            for (part, expected) in parts {
                let n = burnt.iter().filter(|&&p| p == part).count();
                assert!(
                    n.abs_diff(expected) <= expected / 7,
                    "{terrain} {chair} {level} {part:?} {n}"
                );
            }
        }
    }

    /// `roll_remainder` draws only for a fraction, also the tiny one that
    /// the `f32` of charcoal leaves.
    #[test]
    fn only_a_fraction_draws() {
        let mut rng = Random(1);
        assert_eq!(roll_remainder(3., &mut rng), 3);
        assert_eq!(rng, Random(1));
        let charcoal = data().item_definition("charcoal").unwrap();
        let burn = data().scorch(charcoal, 1, true).burn;
        let loss = data().burnt_charges(charcoal, burn);
        assert!(loss < 1. && loss > 0.999_999, "{loss}");
        roll_remainder(loss, &mut rng);
        assert_ne!(rng, Random(1));
    }
}
