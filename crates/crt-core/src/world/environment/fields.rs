//! Sparse, finite plumes. Diffusion transfers existing intensity. A closed
//! door prevents spread, and a fire must find flammable fuel to ignite.

mod fire;
pub(in crate::world) use fire::roll_remainder;
mod kinds;
pub(in crate::world::environment) use kinds::Clock;
mod spill;

use super::{
    ensure, index, point, BTreeMap, Deserialize, Environment, FieldKind, Point, Random, Result,
    Serialize, Weather, World, SECOND,
};
use crate::world::items::has_flag;
use crate::world::senses::{Optics, FIXED};
use crate::{Direction, Map};
use FieldKind::{Fire, Smoke};

/// Which fields give light. Before rule wave 1 only fire and electricity did,
/// whatever a mod wrote for the others.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum Glow {
    Classic,
    All,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Cloud {
    pub(super) intensity: u8,
    pub(in crate::world::environment) age: i64,
}

impl Cloud {
    fn advance(&mut self, seconds: u64, life: u32) {
        self.age = self
            .age
            .saturating_add(i64::try_from(seconds).unwrap_or(i64::MAX));
        if self.age < 0 {
            return;
        }
        let lost = self.age / i64::from(life);
        self.age %= i64::from(life);
        self.intensity = self.intensity.saturating_sub(lost.min(3) as u8);
    }
}

/// One ordinary second plus BN underwater_age_speedup. Fire has an
/// additional four-minute loss each turn in map::process_fields_in_submap.
fn fast_rate(map: &Map<'_>, p: Point, kind: FieldKind) -> u64 {
    if !kind.classic() {
        return 0;
    }
    let bonus = u64::from(map.catalog().climate.fields[&kind].underwater_age)
        + if kind == Fire { 240 } else { 0 };
    if bonus != 0 && map.at(p).is_some_and(|c| has_flag(c, "SWIMMABLE")) {
        1 + bonus
    } else {
        u64::from(kind == FieldKind::Electricity)
    }
}

/// The rules of this game that change how the classic kinds age.
#[derive(Clone, Copy)]
pub(super) struct Habits {
    pub(super) hazards: bool,
    /// Fire burns fuel: it steps by the second on its own, see `fire.rs`.
    pub(super) fuel: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Fields {
    pub(super) cells: BTreeMap<u32, BTreeMap<FieldKind, Cloud>>,
    /// Cached count of cells containing `FieldKind::Fire` for parked zones.
    /// Recomputed when parking and after parked ticks; `None` while active or
    /// right after deserializing.
    fire_tiles: Option<u32>,
}

impl Serialize for Fields {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        self.cells.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Fields {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let cells = BTreeMap::<u32, BTreeMap<FieldKind, Cloud>>::deserialize(deserializer)?;
        Ok(Self {
            cells,
            fire_tiles: None,
        })
    }
}

impl Fields {
    pub(super) fn invalidate_fire(&mut self) {
        self.fire_tiles = None;
    }

    pub(super) fn refresh_fire(&mut self) {
        let count = self
            .cells
            .values()
            .filter(|c| c.contains_key(&Fire))
            .count() as u32;
        self.fire_tiles = Some(count);
    }

    pub(super) fn has_fire_cached(&self) -> bool {
        match self.fire_tiles {
            Some(n) => n > 0,
            None => self
                .cells
                .values()
                .any(|row| row.contains_key(&FieldKind::Fire)),
        }
    }

    pub(super) fn has_fire(&self) -> bool {
        self.fire_tiles.map_or_else(
            || self.cells.values().any(|c| c.contains_key(&Fire)),
            |n| n > 0,
        )
    }
    pub(super) fn new(map: &Map<'_>, fuel: bool) -> Self {
        let mut fields = Self::default();
        for y in 0..map.height() {
            for x in 0..map.width() {
                let p = Point { x, y };
                if map.at(p).is_some_and(|cell| cell.terrain.id == "t_lava") {
                    fields.add(index(map, p), Fire, 3);
                }
            }
        }
        // Initial placements are applied once, before this zone is parked.
        // Like field::add_field, duplicate intensities stack on the first cloud.
        for f in map.initial_fields() {
            if !f.kind.classic() {
                let cloud = Cloud {
                    intensity: f.intensity,
                    age: i64::from(f.age),
                };
                fields.stack(map, f.position, f.kind, cloud);
                continue;
            }
            if fuel && f.kind == Fire {
                let cloud = Cloud {
                    intensity: f.intensity,
                    age: i64::from(f.age),
                };
                fields.feed(map, index(map, f.position), cloud);
                continue;
            }
            let life = map.catalog().climate.fields[&f.kind].half_life;
            let intensity = f.intensity.saturating_sub((f.age / life).min(3) as u8);
            if intensity == 0 {
                continue;
            }
            let cloud = fields
                .cells
                .entry(index(map, f.position))
                .or_default()
                .entry(f.kind)
                .or_insert(Cloud {
                    intensity: 0,
                    age: i64::from(f.age % life),
                });
            cloud.intensity = (cloud.intensity + intensity).min(3);
        }
        if let Some(initial) = &map.conditions {
            for f in &initial.fields {
                fields
                    .cells
                    .entry(index(map, f.position))
                    .or_default()
                    .insert(
                        f.kind,
                        Cloud {
                            intensity: f.intensity,
                            age: i64::from(f.age),
                        },
                    );
            }
        }
        fields
    }

    /// Place any kind. Only a classic field starts its life again.
    fn put(&mut self, map: &Map<'_>, p: Point, kind: FieldKind, intensity: u8, fuel: bool) {
        if fuel && kind == Fire {
            self.feed(map, index(map, p), Cloud { intensity, age: 0 });
        } else if kind.classic() {
            self.add(index(map, p), kind, intensity);
        } else {
            self.stack(map, p, kind, Cloud { intensity, age: 0 });
        }
    }

    /// BN `mod_field_intensity`: more of a field that keeps its age.
    pub(super) fn pour(&mut self, map: &Map<'_>, p: Point, kind: FieldKind, intensity: u8) {
        self.stack(map, p, kind, Cloud { intensity, age: 0 });
    }

    pub(super) fn add(&mut self, i: u32, kind: FieldKind, intensity: u8) {
        let cloud = self
            .cells
            .entry(i)
            .or_default()
            .entry(kind)
            .or_insert(Cloud {
                intensity: 0,
                age: 0,
            });
        cloud.intensity = (cloud.intensity + intensity).min(3);
        cloud.age = 0;
        self.invalidate_fire();
    }

    pub(super) fn validate(&self, map: &Map<'_>, world: &World<'_>) -> Result<()> {
        let hazards = world.hazard_fields_enabled();
        let abilities = world.mutation_powers_enabled() || hazards;
        let sprinklers = world.trap_scripts_enabled();
        let deaths = world.death_effects_enabled();
        // From rule wave 1 on every kind may lie on any map.
        let all = world.in_wave(1);
        for kind in [FieldKind::Web, FieldKind::FungalHaze] {
            if !(all
                || abilities
                || deaths && kind == FieldKind::FungalHaze
                || map.conditions.as_ref().is_some_and(|s| s.allows(kind)))
            {
                ensure!(
                    !self.cells.values().any(|cell| cell.contains_key(&kind)),
                    "mutation fields require active mutation rules or an imported source"
                );
            }
        }
        let len = u32::from(map.width()) * u32::from(map.height());
        for (&i, cell) in &self.cells {
            ensure!(i < len && !cell.is_empty(), "invalid field location");
            for (k, c) in cell {
                if !k.classic() {
                    ensure!(
                        all && (1..=map.catalog().climate.fields[k].levels())
                            .contains(&c.intensity)
                            && i32::try_from(c.age).is_ok(),
                        "invalid field state"
                    );
                    continue;
                }
                let source = || {
                    map.conditions
                        .as_ref()
                        .and_then(|s| s.field(point(map, i), *k))
                };
                ensure!(
                    (all || *k != FieldKind::Water || sprinklers)
                        && (all
                            || !k.companion_field()
                            || world.native_companion_actions_enabled()
                            || deaths && *k == FieldKind::Bile)
                        && (all
                            || *k != FieldKind::FungicidalGas
                            || world.fungal_monsters_enabled())
                        && (all
                            || hazards
                            || !k.requires_arcana()
                            || map.catalog().arcana_enabled()
                            || *k == FieldKind::Electricity && source().is_some()
                            || *k == FieldKind::Acid && (sprinklers || deaths))
                        && (1..=3).contains(&c.intensity)
                        && (*k == Fire && world.burns_fuel() && i32::try_from(c.age).is_ok()
                            || (0..i64::from(map.catalog().climate.fields[k].half_life))
                                .contains(&c.age)
                            || source().is_some_and(|f| {
                                // Native fire can be fuelled beyond turn zero.
                                // An already mature field keeps its exact age
                                // only until the first simulation tick.
                                let loaded = i64::from(f.age);
                                (loaded..0).contains(&c.age) || loaded == c.age
                            })),
                    "invalid field state"
                );
            }
        }
        Ok(())
    }

    /// Sparks use a two-second half-life, much shorter than a weather tick.
    pub(super) fn age_electricity(&mut self, life: u32, seconds: u64) -> bool {
        let mut changed = false;
        self.cells.retain(|_, row| {
            if let Some(cloud) = row.get_mut(&FieldKind::Electricity) {
                let previous = cloud.intensity;
                cloud.advance(seconds, life);
                changed |= previous != cloud.intensity;
                if cloud.intensity == 0 {
                    row.remove(&FieldKind::Electricity);
                }
            }
            !row.is_empty()
        });
        if changed {
            self.invalidate_fire();
        }
        changed
    }

    /// Fast decay uses elapsed seconds, including on parked floors. Rain
    /// and ordinary outdoor ageing stay on the shared weather tick.
    pub(super) fn age_hazards(&mut self, map: &Map<'_>, seconds: u64, fuel: bool) -> bool {
        let mut changed = false;
        self.cells.retain(|&i, row| {
            let p = point(map, i);
            row.retain(|&kind, cloud| {
                if fuel && kind == Fire {
                    return true;
                }
                let rate = fast_rate(map, p, kind);
                if rate == 0 {
                    return true;
                }
                let previous = cloud.intensity;
                cloud.advance(
                    rate.saturating_mul(seconds),
                    map.catalog().climate.fields[&kind].half_life,
                );
                changed |= previous != cloud.intensity;
                cloud.intensity != 0
            });
            !row.is_empty()
        });
        if changed {
            self.invalidate_fire();
        }
        changed
    }

    pub(super) fn age(&mut self, map: &Map<'_>, minutes: u64, rain: u8, habits: Habits) -> bool {
        let Habits { hazards, fuel } = habits;
        let mut changed = false;
        self.cells.retain(|&i, row| {
            let cell = map.at(point(map, i)).expect("field tile");
            let outside = map.outdoors(point(map, i));
            row.retain(|kind, c| {
                if !kind.classic()
                    || *kind == FieldKind::Electricity
                    || *kind == Fire && (fuel || cell.terrain.id == "t_lava")
                {
                    return true;
                }
                let rules = &map.catalog().climate.fields[kind];
                let mut rate = if hazards && fast_rate(map, point(map, i), *kind) > 0 {
                    0
                } else {
                    60u64
                };
                if outside {
                    rate += u64::from(rules.outdoor_age);
                    if *kind == Fire {
                        rate += u64::from(rain) * 120;
                    }
                }
                let previous = c.intensity;
                c.advance(rate.saturating_mul(minutes), rules.half_life);
                changed |= previous != c.intensity;
                c.intensity > 0
            });
            !row.is_empty()
        });
        if changed {
            self.invalidate_fire();
        }
        changed
    }

    pub(super) fn tick(
        &mut self,
        map: &Map<'_>,
        weather: &Weather,
        rng: &mut Random,
        habits: Habits,
    ) -> bool {
        if self.cells.is_empty() {
            return false;
        }
        let mut changed = self.age(
            map,
            1,
            if weather.rain {
                weather.precipitation
            } else {
                0
            },
            habits,
        );
        let mut births = Vec::new();
        for (&i, cell) in &mut self.cells {
            let p = point(map, i);
            for (kind, c) in cell.iter_mut().filter(|(kind, _)| kind.classic()) {
                let fire = *kind == Fire;
                if fire {
                    if habits.fuel {
                        continue;
                    }
                    let tile = map.at(p).expect("field square");
                    if !has_flag(tile, "SUPPRESS_SMOKE") {
                        births.push((i, Smoke, 1));
                    }
                    if has_flag(tile, "FIRE_CONTAINER") {
                        continue;
                    }
                }
                let chance = if fire {
                    15
                } else {
                    map.catalog().climate.fields[kind].spread
                };
                if c.intensity < 2 || rng.below(100) >= u64::from(chance) {
                    continue;
                }
                let offset = rng.below(4) as usize;
                for step in 0..4 {
                    let d = [
                        Direction::North,
                        Direction::East,
                        Direction::South,
                        Direction::West,
                    ][(offset + step) % 4];
                    let Some(q) = p.neighbor(d) else { continue };
                    let Some(tile) = map.at(q) else { continue };
                    if fire {
                        if !["FLAMMABLE", "FLAMMABLE_ASH", "FLAMMABLE_HARD"]
                            .iter()
                            .any(|s| has_flag(tile, s))
                        {
                            continue;
                        }
                    } else if tile.move_cost().is_none() {
                        continue;
                    }
                    births.push((index(map, q), *kind, 1));
                    c.intensity -= 1;
                    break;
                }
            }
        }
        for (i, k, n) in births {
            self.add(i, k, n);
            changed = true;
        }
        changed
    }
}

/// What the fields of a square do to light.
#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct Air {
    /// How much denser they make the air. Nothing passes 0.
    pub(in crate::world) veil: f32,
    pub(in crate::world) glow: u8,
    /// The light that they set, whatever shines there.
    pub(in crate::world) shade: Option<f32>,
}

impl Environment {
    pub(in crate::world) fn unobscured(&self, map: &Map<'_>, from: Point, to: Point) -> bool {
        self.here.unobscured(map, from, to)
    }

    /// Active-floor field cells emitting positive light under `glow`, collected once per pass.
    pub(in crate::world) fn glowing_fields(&self, map: &Map<'_>, glow: Glow) -> Vec<(Point, u8)> {
        self.here.glowing(map, glow)
    }

    /// Field light reaching `to` from pre-filtered [`Self::glowing_fields`].
    pub(in crate::world) fn light_from(
        &self,
        map: &Map<'_>,
        glowing: &[(Point, u8)],
        to: Point,
        optics: Optics,
    ) -> u8 {
        self.here.light_from(map, glowing, to, optics)
    }

    /// Sorted cell indices of fields on one floor that block sight.
    /// Empty when no field on that floor is opaque (including thin smoke).
    pub(in crate::world) fn opaque_cells(&self, id: &str, active: bool, map: &Map<'_>) -> Vec<u32> {
        let fields = if active {
            Some(&self.here)
        } else {
            self.parked.get(id).map(std::sync::Arc::as_ref)
        };
        let Some(fields) = fields.filter(|f| !f.cells.is_empty()) else {
            return Vec::new();
        };
        let rules = &map.catalog().climate.fields;
        fields
            .cells
            .iter()
            .filter_map(|(&i, row)| {
                row.iter()
                    .any(|(k, c)| rules[k].opaque[usize::from(c.intensity - 1)])
                    .then_some(i)
            })
            .collect()
    }

    /// Whether the smoke of one floor lets a look pass this square.
    pub(in crate::world) fn clear_on(
        &self,
        id: &str,
        active: bool,
        map: &Map<'_>,
        p: Point,
    ) -> bool {
        let fields = if active {
            Some(&self.here)
        } else {
            self.parked.get(id).map(std::sync::Arc::as_ref)
        };
        fields
            .and_then(|f| f.cells.get(&index(map, p)))
            .map_or(true, |row| {
                row.iter().all(|(k, c)| {
                    !map.catalog().climate.fields[k].opaque[usize::from(c.intensity - 1)]
                })
            })
    }

    /// How each square with fields changes the light, on this floor or a
    /// parked one.
    pub(in crate::world) fn airs<'w>(
        &'w self,
        id: &str,
        active: bool,
        map: &'w Map<'_>,
    ) -> impl Iterator<Item = (Point, Air)> + 'w {
        let fields = if active {
            Some(&self.here)
        } else {
            self.parked.get(id).map(std::sync::Arc::as_ref)
        };
        let cells = fields.into_iter().flat_map(|f| &f.cells);
        cells.map(|(&i, row)| {
            let clear = Air {
                veil: 1.,
                glow: 0,
                shade: None,
            };
            let air = row.iter().fold(clear, |air, (kind, c)| {
                let rules = &map.catalog().climate.fields[kind];
                let level = usize::from(c.intensity - 1);
                Air {
                    veil: air.veil * rules.veil[level],
                    glow: air.glow.max(rules.light[level]),
                    shade: rules.shade[level].or(air.shade),
                }
            });
            (point(map, i), air)
        })
    }

    /// Light from a parked floor uses its current fire and smoke density.
    pub(in crate::world) fn parked_glowing_fields(
        &self,
        id: &str,
        map: &Map<'_>,
        glow: Glow,
    ) -> Vec<(Point, u8)> {
        self.parked
            .get(id)
            .map_or_else(Vec::new, |f| f.glowing(map, glow))
    }

    /// Apply the parked area's smoke to the prefiltered light sources.
    pub(in crate::world) fn parked_light_pass<'w>(
        &'w self,
        id: &str,
        map: &'w Map<'w>,
        sources: &'w [(Point, u8)],
        optics: Optics,
    ) -> impl Fn(Point) -> u8 + 'w {
        let fields = self.parked.get(id);
        move |p| fields.map_or(0, |f| f.light_from(map, sources, p, optics))
    }

    /// A single query for light through a floor opening.
    pub(in crate::world) fn parked_light(
        &self,
        id: &str,
        map: &Map<'_>,
        at: Point,
        glow: Glow,
        optics: Optics,
        incident: impl FnOnce(&dyn Fn(Point) -> bool) -> u8,
    ) -> u8 {
        let Some(fields) = self.parked.get(id) else {
            return incident(&|_| true);
        };
        let clear = |from| fields.unobscured(map, from, at);
        incident(&clear).max(fields.light(map, at, glow, optics))
    }
}

impl Fields {
    pub(super) fn unobscured(&self, map: &Map<'_>, from: Point, to: Point) -> bool {
        self.cells.is_empty()
            || from.line_to(to).take_while(|&p| p != to).all(|p| {
                self.cells.get(&index(map, p)).map_or(true, |row| {
                    row.iter().all(|(k, c)| {
                        !map.catalog().climate.fields[k].opaque[usize::from(c.intensity - 1)]
                    })
                })
            })
    }

    fn glowing(&self, map: &Map<'_>, glow: Glow) -> Vec<(Point, u8)> {
        self.cells
            .iter()
            .filter_map(|(&i, row)| {
                let power = row
                    .iter()
                    .filter(|(&k, _)| {
                        glow == Glow::All || matches!(k, Fire | FieldKind::Electricity)
                    })
                    .map(|(k, c)| {
                        map.catalog().climate.fields[k].light[usize::from(c.intensity - 1)]
                    })
                    .max()
                    .filter(|&n| n > 0)?;
                Some((point(map, i), power))
            })
            .collect()
    }

    fn light_from(&self, map: &Map<'_>, glowing: &[(Point, u8)], to: Point, optics: Optics) -> u8 {
        glowing.iter().fold(0, |most, &(p, power)| {
            let light = optics.lamp(power.into(), optics.shape.between(p, to), FIXED);
            if light > most && map.sees(p, to) && self.unobscured(map, p, to) {
                light
            } else {
                most
            }
        })
    }

    fn light(&self, map: &Map<'_>, to: Point, glow: Glow, optics: Optics) -> u8 {
        self.light_from(map, &self.glowing(map, glow), to, optics)
    }
}

impl World<'_> {
    pub(in crate::world) fn field_glow(&self) -> Glow {
        if self.in_wave(1) {
            Glow::All
        } else {
            Glow::Classic
        }
    }

    /// Each addition is bounded to the intensities in field_type.json.
    pub fn add_field(&mut self, p: Point, kind: FieldKind, intensity: u8) -> Result<()> {
        // Water, bile and milk once needed the rule that spills them.
        let spilled = kind == FieldKind::Water || kind.companion_field();
        ensure!(
            self.older_field(kind) || self.in_wave(1) && (spilled || !kind.classic()),
            "{} needs a rule that this game does not use",
            kind.id()
        );
        self.lay_field(p, kind, intensity)
    }

    /// BN `mod_field_intensity`: add to a field and keep its age. A new one
    /// starts at age zero. Exhaust smoke piles up this way.
    pub(in crate::world) fn thicken_field(
        &mut self,
        p: Point,
        kind: FieldKind,
        by: u8,
    ) -> Result<()> {
        ensure!(
            self.hp > 0 && self.map.at(p).is_some(),
            "invalid place for a field"
        );
        let Some(e) = &mut self.environment else {
            anyhow::bail!("environment disabled")
        };
        let new = Cloud {
            intensity: by,
            age: 0,
        };
        e.here.stack(&self.map, p, kind, new);
        self.invalidate_visibility();
        self.observe();
        Ok(())
    }

    /// BN `spell::create_field`: thicken a field on several squares. A new one
    /// starts with the given age, which is below zero for a longer life.
    pub(in crate::world) fn cast_fields(&mut self, kind: FieldKind, cells: &[(Point, u8, i64)]) {
        let Some(e) = self.environment.as_mut().filter(|_| !cells.is_empty()) else {
            return;
        };
        for &(p, intensity, age) in cells {
            e.here.stack(&self.map, p, kind, Cloud { intensity, age });
        }
        self.invalidate_visibility();
        self.observe();
    }

    /// BN `resolve_firestarter_use`: the flammable fields of the square turn
    /// into a fire that holds their fuel. Without any, the new fire starts
    /// ten minutes old. A fire that broke out meanwhile takes the fuel.
    pub(in crate::world) fn light_fire(&mut self, p: Point) {
        let i = index(&self.map, p);
        let Some(e) = &mut self.environment else {
            return;
        };
        let mut fuel = 0;
        if let Some(cell) = e.here.cells.get_mut(&i) {
            cell.retain(|&kind, cloud| {
                let flammable = self.map.catalog().climate.fields[&kind].nature.flammable;
                if flammable {
                    fuel = fuel.max(cloud.intensity);
                }
                !flammable
            });
            if cell.is_empty() {
                e.here.cells.remove(&i);
            }
            e.here.invalidate_fire();
        }
        let (intensity, age) = match fuel {
            0 => (1, 600),
            n => (n.clamp(2, 3), -600 * i64::from(n)),
        };
        e.here.feed(&self.map, i, Cloud { intensity, age });
        self.invalidate_visibility();
        self.observe();
    }

    /// `map::move_furn` of a pushed piece: a fire of intensity one goes with
    /// it and keeps its age. A stronger one stays, unless the piece is pulled
    /// (`game::walk_move`).
    pub(in crate::world) fn carry_fire(&mut self, from: Point, to: Point, pulled: bool) {
        if let Some(fire) = self.lift_fire(from, pulled) {
            self.set_down_fire(to, fire);
        }
    }

    /// The same between two visited areas.
    pub(in crate::world) fn carry_fire_across(
        &mut self,
        (zone, from): (&str, Point),
        (next, to): (&str, Point),
        pulled: bool,
    ) {
        let lifted = if zone == self.active_zone() {
            self.lift_fire(from, pulled)
        } else {
            self.with_parked_area(zone, |world| world.lift_fire(from, pulled))
                .flatten()
        };
        let Some(fire) = lifted else {
            return;
        };
        if next == self.active_zone() {
            self.set_down_fire(to, fire);
        } else {
            self.with_parked_area(next, |world| world.set_down_fire(to, fire));
        }
    }

    fn lift_fire(&mut self, from: Point, pulled: bool) -> Option<Cloud> {
        if !self.in_wave(crate::gates::ITEMS_FIRESTARTING) {
            return None;
        }
        let old = index(&self.map, from);
        let e = self.environment.as_mut()?;
        let fire = e
            .here
            .cloud(old, Fire)
            .filter(|c| pulled || c.intensity == 1)?;
        e.here.erase(old, Fire);
        e.here.invalidate_fire();
        self.invalidate_visibility();
        Some(fire)
    }

    fn set_down_fire(&mut self, to: Point, fire: Cloud) {
        let new = index(&self.map, to);
        if let Some(e) = &mut self.environment {
            e.here.cells.entry(new).or_default().insert(Fire, fire);
            e.here.invalidate_fire();
            self.invalidate_visibility();
        }
    }

    pub(in crate::world) fn lay_field(
        &mut self,
        p: Point,
        kind: FieldKind,
        intensity: u8,
    ) -> Result<()> {
        ensure!(
            self.hp > 0 && self.map.at(p).is_some(),
            "invalid place for a field"
        );
        let highest = self.map.catalog().field_levels(kind);
        ensure!(
            (1..=highest).contains(&intensity),
            "{} has no intensity {intensity}. Its highest intensity is {highest}",
            kind.id()
        );
        let fuel = self.burns_fuel();
        let Some(e) = &mut self.environment else {
            anyhow::bail!("environment disabled")
        };
        e.here.put(&self.map, p, kind, intensity, fuel);
        if kind == FieldKind::Web {
            if let Some(id) = self.npc_at(p).map(|n| n.id) {
                self.enter_resident_web(id);
            }
        }
        self.invalidate_visibility();
        self.observe();
        Ok(())
    }

    /// The fields that the rules from before wave 1 can create.
    fn older_field(&self, kind: FieldKind) -> bool {
        kind.classic()
            && (kind != FieldKind::Water || self.trap_scripts_enabled())
            && (!kind.companion_field() || self.native_companion_actions_enabled())
            && (kind != FieldKind::FungicidalGas || self.fungal_monsters_enabled())
            && (self.hazard_fields_enabled()
                || !kind.requires_arcana()
                || self.arcana_enabled()
                || kind == FieldKind::Acid && self.trap_scripts_enabled())
            && (self.hazard_fields_enabled()
                || self.mutation_powers_enabled()
                || !matches!(kind, FieldKind::Web | FieldKind::FungalHaze))
    }

    /// Batch version of [`Self::add_field`]: checks rules/bounds once and runs
    /// visibility observation once for the whole area.
    pub(in crate::world) fn add_field_area(
        &mut self,
        kind: FieldKind,
        cells: Vec<(Point, u8)>,
    ) -> Result<()> {
        if cells.is_empty() {
            return Ok(());
        }
        let spilled = kind == FieldKind::Water || kind.companion_field();
        ensure!(
            self.older_field(kind) || self.in_wave(1) && (spilled || !kind.classic()),
            "{} needs a rule that this game does not use",
            kind.id()
        );
        let highest = self.map.catalog().field_levels(kind);
        ensure!(self.hp > 0, "invalid place for a field");
        ensure!(self.environment.is_some(), "environment disabled");
        for &(p, intensity) in &cells {
            ensure!(self.map.at(p).is_some(), "invalid place for a field");
            ensure!(
                (1..=highest).contains(&intensity),
                "{} has no intensity {intensity}. Its highest intensity is {highest}",
                kind.id()
            );
        }
        self.put_field_area(kind, cells);
        Ok(())
    }

    /// Place a whole area using BN's `add_field` stacking (`Fields::put`),
    /// which feeds duration on burning squares instead of raising intensity.
    pub(in crate::world) fn put_field_area(&mut self, kind: FieldKind, cells: Vec<(Point, u8)>) {
        if cells.is_empty() {
            return;
        }
        let fuel = self.burns_fuel();
        let e = self
            .environment
            .as_mut()
            .expect("fields require an environment");
        for (p, intensity) in cells {
            e.here.put(&self.map, p, kind, intensity, fuel);
        }
        if kind == FieldKind::Web {
            self.resolve_resident_webs();
        }
        self.invalidate_visibility();
        self.observe();
    }

    /// Place a whole area at once so fog never blocks its own far edge.
    pub(in crate::world) fn place_field_area(&mut self, kind: FieldKind, cells: Vec<(Point, u8)>) {
        if cells.is_empty() {
            return;
        }
        let fuel = self.burns_fuel();
        let e = self
            .environment
            .as_mut()
            .expect("fields require an environment");
        for (p, intensity) in cells {
            if fuel && kind == FieldKind::Fire {
                e.here.raise(&self.map, index(&self.map, p), intensity);
            } else {
                e.here.put(&self.map, p, kind, intensity, fuel);
            }
        }
        if kind == FieldKind::Web {
            self.resolve_resident_webs();
        }
        self.invalidate_visibility();
        self.observe();
    }

    pub(in crate::world) fn clear_implant_gases(&mut self) {
        let Some(e) = &mut self.environment else {
            return;
        };
        let mut changed = false;
        e.here.cells.retain(|&i, cell| {
            let p = point(&self.map, i);
            if self.player.x.abs_diff(p.x).max(self.player.y.abs_diff(p.y)) <= 5
                && self.map.sees(self.player, p)
            {
                for kind in [Smoke, FieldKind::ToxicGas, FieldKind::FungalHaze] {
                    if let Some(cloud) = cell.get_mut(&kind) {
                        changed = true;
                        cloud.intensity -= 1;
                        if cloud.intensity == 0 {
                            cell.remove(&kind);
                        }
                    }
                }
            }
            !cell.is_empty()
        });
        if changed {
            e.here.invalidate_fire();
            self.invalidate_visibility();
        }
    }

    pub(in crate::world) fn weave_web(&mut self, intensity: u8) {
        if let Some(e) = &mut self.environment {
            e.here
                .add(index(&self.map, self.player), FieldKind::Web, intensity);
            self.invalidate_visibility();
        }
    }

    /// Take the web of the survivor's square away.
    pub(in crate::world) fn clear_web(&mut self) {
        let at = index(&self.map, self.player);
        if let Some(e) = &mut self.environment {
            if let Some(row) = e.here.cells.get_mut(&at) {
                row.remove(&FieldKind::Web);
                if row.is_empty() {
                    e.here.cells.remove(&at);
                }
                e.here.invalidate_fire();
                self.invalidate_visibility();
            }
        }
    }

    /// Clear all liquid/spill fields on `p` (BN `map::mop_spills`). Returns
    /// `true` if at least one spill field was removed.
    pub(in crate::world) fn mop_spills_at(&mut self, p: Point) -> bool {
        const SPILLS: &[FieldKind] = &[
            FieldKind::Water,
            FieldKind::Acid,
            FieldKind::AcidWater,
            FieldKind::Bile,
            FieldKind::Milk,
            FieldKind::Blood,
            FieldKind::BloodVeggy,
            FieldKind::BloodInsect,
            FieldKind::BloodInvertebrate,
            FieldKind::Slime,
            FieldKind::Sap,
            FieldKind::Sludge,
            FieldKind::GibsFlesh,
            FieldKind::GibsVeggy,
            FieldKind::GibsInsect,
            FieldKind::GibsInvertebrate,
        ];
        let Some(e) = &mut self.environment else {
            return false;
        };
        let at = index(&self.map, p);
        let Some(row) = e.here.cells.get_mut(&at) else {
            return false;
        };
        let before = row.len();
        for kind in SPILLS {
            row.remove(kind);
        }
        let cleared = row.len() < before;
        if row.is_empty() {
            e.here.cells.remove(&at);
        }
        if cleared {
            e.here.invalidate_fire();
            self.invalidate_visibility();
        }
        cleared
    }

    pub(in crate::world) fn mutation_bloom(&mut self) {
        let p = self.player;
        let e = self.environment.as_mut().expect("enabled");
        for y in p.y.saturating_sub(2)..=p.y.saturating_add(2).min(self.map.height() - 1) {
            for x in p.x.saturating_sub(2)..=p.x.saturating_add(2).min(self.map.width() - 1) {
                let intensity = 1 + e.rolls.below(2) as u8;
                e.here.add(
                    index(&self.map, Point { x, y }),
                    FieldKind::FungalHaze,
                    intensity,
                );
            }
        }
        self.noise(p, 50, self.elapsed_moves);
        self.invalidate_visibility();
    }
    /// BN remove_all clears every local field before new equipment is installed.
    pub(in crate::world) fn clear_mission_fields(&mut self, p: Point) {
        if let Some(e) = &mut self.environment {
            e.here.cells.remove(&index(&self.map, p));
            e.here.invalidate_fire();
            self.invalidate_visibility();
        }
    }

    /// Remove a single field kind from `p` (e.g. fire/smoke suppressed by fungal haze).
    pub(in crate::world) fn clear_field(&mut self, p: Point, kind: FieldKind) {
        let i = index(&self.map, p);
        if let Some(e) = &mut self.environment {
            if let Some(row) = e.here.cells.get_mut(&i) {
                row.remove(&kind);
                if row.is_empty() {
                    e.here.cells.remove(&i);
                }
                e.here.invalidate_fire();
                self.invalidate_visibility();
            }
        }
    }

    /// BN's bash takes a web off the square before anything else breaks.
    pub(in crate::world) fn remove_web(&mut self, p: Point) {
        self.remove_field(p, FieldKind::Web);
    }

    /// Remove a single field kind from `p`, clearing the tile entry if empty.
    pub(in crate::world) fn remove_field(&mut self, p: Point, kind: FieldKind) {
        let i = index(&self.map, p);
        if let Some(e) = &mut self.environment {
            if let Some(row) = e.here.cells.get_mut(&i) {
                if row.remove(&kind).is_some() {
                    if row.is_empty() {
                        e.here.cells.remove(&i);
                    }
                    e.here.invalidate_fire();
                    self.invalidate_visibility();
                }
            }
        }
    }

    pub(in crate::world) fn reduce_fire(&mut self, p: Point) {
        let i = index(&self.map, p);
        let here = &mut self.environment.as_mut().expect("enabled").here;
        here.invalidate_fire();
        let cells = &mut here.cells;
        let row = cells.get_mut(&i).expect("fire square");
        let cloud = row.get_mut(&Fire).expect("checked fire");
        cloud.intensity -= 1;
        if cloud.intensity == 0 {
            row.remove(&Fire);
        }
        if row.is_empty() {
            cells.remove(&i);
        }
        self.invalidate_visibility();
        self.observe();
    }

    pub(in crate::world) fn unsafe_stair_field(&self, id: &str, map: &Map<'_>, p: Point) -> bool {
        self.environment
            .as_ref()
            .and_then(|e| e.parked.get(id))
            .and_then(|area| area.cells.get(&index(map, p)))
            .is_some_and(|fields| {
                fields.iter().any(|(kind, c)| {
                    let rules = &map.catalog().climate.fields[kind];
                    *kind != FieldKind::Fog && (kind.classic() || rules.harms(c.intensity))
                })
            })
    }

    pub fn fields_at(&self, p: Point) -> impl Iterator<Item = (FieldKind, u8)> + '_ {
        self.environment
            .as_ref()
            .and_then(|e| {
                self.map.at(p)?;
                e.here.cells.get(&index(&self.map, p))
            })
            .into_iter()
            .flatten()
            .map(|(&k, c)| (k, c.intensity))
    }
    /// Seconds accumulated toward the next intensity loss. A missing cloud has no age.
    pub fn field_age_at(&self, p: Point, kind: FieldKind) -> Option<u32> {
        self.signed_field_age_at(p, kind)
            .map(|age| age.max(0) as u32)
    }
    /// Negative seconds delay the first decay of a fuelled native field.
    pub fn signed_field_age_at(&self, p: Point, kind: FieldKind) -> Option<i64> {
        self.map.at(p)?;
        self.environment
            .as_ref()?
            .here
            .cells
            .get(&index(&self.map, p))?
            .get(&kind)
            .map(|c| c.age)
    }
    pub fn field_at(&self, p: Point, kind: FieldKind) -> u8 {
        self.fields_at(p)
            .find_map(|(k, n)| (k == kind).then_some(n))
            .unwrap_or(0)
    }
}

impl World<'_> {
    /// Monster turns precede the physical ageing pass for a long action.
    /// Project the same cloud without mutating it or consuming any RNG.
    pub(super) fn projected_fields(
        &self,
        p: Point,
        elapsed: u64,
    ) -> impl Iterator<Item = (FieldKind, u8)> + '_ {
        let e = self.environment.as_ref().expect("hazard fields");
        let fuel = self.burns_fuel();
        e.here
            .cells
            .get(&index(&self.map, p))
            .into_iter()
            .flatten()
            .filter_map(move |(&kind, &cloud)| {
                let mut next = cloud;
                let rate = if fuel && kind == Fire {
                    0
                } else {
                    fast_rate(&self.map, p, kind)
                };
                if rate > 0 && elapsed > 0 {
                    next.advance(
                        rate.saturating_mul(elapsed),
                        self.map.catalog().climate.fields[&kind].half_life,
                    );
                }
                (next.intensity > 0).then_some((kind, next.intensity))
            })
    }

    /// Moving through a burning or toxic square damages monsters too.
    /// Preserve reverse spawn order even if deaths change the population.
    pub(in crate::world) fn field_damage_to_monsters(&mut self, second: u64, first_second: u64) {
        if self
            .environment
            .as_ref()
            .map_or(true, |e| e.here.cells.is_empty())
        {
            return;
        }
        for slot in self.monster_slots().into_iter().rev() {
            let Some(i) = self.monster_index(slot) else {
                continue;
            };
            let actor = &self.zombies[i];
            let p = actor.position;
            let def = actor
                .definition
                .or_else(|| self.monster_definition(actor.kind));
            let mut damage = 0;
            for (kind, n) in self.fields_at(p) {
                let (ty, amount) = match kind {
                    Fire => (crate::DamageType::Heat, 4 * u16::from(n)),
                    FieldKind::Acid => (crate::DamageType::Acid, 2 * u16::from(n)),
                    FieldKind::Electricity => {
                        // Monster turns for a long action run before field ageing.
                        // Account for sparks already lost in the preceding turns.
                        let age = u64::from(self.field_age_at(p, kind).expect("active field"))
                            + (second - first_second - 1);
                        let life = self.map.catalog().climate.fields[&kind].half_life;
                        let n = n.saturating_sub((age / u64::from(life)).min(3) as u8);
                        (crate::DamageType::Electric, 2 * u16::from(n))
                    }
                    FieldKind::ToxicGas
                        if second % 5 == 0
                            && !def.is_some_and(|d| d.flags.contains("NO_BREATHE")) =>
                    {
                        (crate::DamageType::Biological, 2 * u16::from(n))
                    }
                    _ => continue,
                };
                let after = self.monster_defenses(actor).map_or(amount, |stats| {
                    if stats.immune(ty) {
                        0
                    } else {
                        u32::from(amount).saturating_sub(stats.resistance(ty)) as u16
                    }
                });
                damage += after;
            }
            self.apply_monster_hit(i, u32::from(damage), self.field_credit());
        }
    }
}
