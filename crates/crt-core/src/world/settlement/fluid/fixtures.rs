//! Plumbed fixtures, the water purifier, the electric well pump and the rain
//! collector (BN `src/fluid_grid.cpp::process_transformers_at` and
//! `src/iexamine.cpp::fluid_grid_fixture`).
//!
//! The machines and collectors work at the boundaries of their period on the
//! global clock, on every visited floor, as time passes. So time away counts
//! once, and no save keeps a time of the last run. A powered machine is its
//! "on" furniture: the power grid switches it off before this pass when the
//! energy is gone. Only a fixture's assigned liquid is saved.

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{
    network::{omt_at, FluidOmt},
    sources::untreated,
};
use crate::{
    catalog::{FluidRule, FluidTransform},
    fingerprint::Fingerprint,
    gates,
    random::Random,
    world::{
        features::subsystem::Subsystem,
        work::{Choice, Finish, Interruption, Job, Order, Plan, Target, Tool, Words, Work, Worker},
        World,
    },
    Item, Point, MOVES_PER_TURN,
};

const HOSE: &str = "hose";
const TOOLKIT: &str = "plumber_toolkit";
const SECOND: u64 = MOVES_PER_TURN as u64;
/// Charges per turn of BN `proc_weather_sum` for each precipitation class.
const RAIN_PER_TURN: [u64; 5] = [0, 1, 4, 6, 8];

/// The liquid of each assigned fixture, by zone and square.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Fixtures {
    assigned: BTreeMap<String, BTreeMap<u32, String>>,
}

fn words(ko: &str, en: &str) -> Words {
    Words::new(ko, en)
}

pub(super) fn liquid_name(id: &str) -> Words {
    match id {
        "water" => words("물", "water"),
        "water_clean" => words("깨끗한 물", "clean water"),
        _ => words(id, id),
    }
}

fn rule<'a>(world: &'a World<'_>, zone: &str, p: Point) -> Option<&'a FluidRule> {
    world
        .zone_map(zone)?
        .at(p)?
        .furniture?
        .site
        .fluid
        .as_deref()
}

fn square_of(world: &World<'_>, zone: &str, key: u32) -> Option<Point> {
    let width = u32::from(world.zone_map(zone)?.width());
    Some(Point {
        x: (key % width) as u16,
        y: u16::try_from(key / width).ok()?,
    })
}

impl Subsystem for Fixtures {
    fn wave() -> u16 {
        gates::W_FLUID_FIXTURES
    }

    fn pass(world: &mut World<'_>, start: u64) {
        if world.settlement.is_none() {
            return;
        }
        world.prune_fluid_fixtures();
        world.prune_fluid_tanks();
        world.clamp_fluid_stores();
        world.run_fluid_machines(start);
    }

    fn validate(&self, world: &World<'_>, _: &World<'_>) -> Result<()> {
        ensure!(!self.assigned.is_empty(), "empty fluid fixture state");
        for (zone, fixtures) in &self.assigned {
            ensure!(!fixtures.is_empty(), "empty fluid fixture zone");
            let map = world.zone_map(zone).context("unknown fluid fixture zone")?;
            let limit = u32::from(map.width()) * u32::from(map.height());
            for (&key, liquid) in fixtures {
                ensure!(key < limit, "invalid fluid fixture square");
                let p = square_of(world, zone, key).context("fixture outside the map")?;
                ensure!(
                    matches!(rule(world, zone, p), Some(FluidRule::Fixture { liquids }) if liquids.contains(liquid)),
                    "invalid liquid of a fluid fixture"
                );
            }
        }
        Ok(())
    }
}

/// A machine or collector of one floor, in the order that BN runs them.
struct Machine {
    omt: FluidOmt,
    zone: usize,
    key: u32,
    rule: FluidRule,
}

impl World<'_> {
    fn fluid_fixture_state(&self) -> Option<&Fixtures> {
        self.features.fluid_fixtures.as_deref()
    }

    /// BN drops the variables of furniture that is gone.
    fn prune_fluid_fixtures(&mut self) {
        let Some(state) = self.fluid_fixture_state() else {
            return;
        };
        let stale: Vec<(String, u32)> = state
            .assigned
            .iter()
            .flat_map(|(zone, rows)| rows.iter().map(move |(&key, id)| (zone, key, id)))
            .filter(|&(zone, key, id)| {
                !square_of(self, zone, key).is_some_and(|p| {
                    matches!(rule(self, zone, p), Some(FluidRule::Fixture { liquids }) if liquids.contains(id))
                })
            })
            .map(|(zone, key, _)| (zone.clone(), key))
            .collect();
        for (zone, key) in stale {
            self.forget_fixture(&zone, key);
        }
    }

    /// A fixture that BN had plumbed already.
    pub(super) fn install_fixture_liquid(&mut self, zone: String, key: u32, liquid: String) {
        self.features
            .fluid_fixtures
            .get_or_insert_with(Default::default)
            .assigned
            .entry(zone)
            .or_default()
            .insert(key, liquid);
    }

    fn forget_fixture(&mut self, zone: &str, key: u32) {
        let Some(state) = &mut self.features.fluid_fixtures else {
            return;
        };
        if let Some(rows) = state.assigned.get_mut(zone) {
            rows.remove(&key);
            if rows.is_empty() {
                state.assigned.remove(zone);
            }
        }
        if state.assigned.is_empty() {
            self.features.fluid_fixtures = None;
        }
    }

    fn run_fluid_machines(&mut self, start: u64) {
        let now = self.elapsed_moves;
        let Some(clock) = self.settlement.as_ref().map(|s| s.calendar) else {
            return;
        };
        // No period of the data is shorter than a minute.
        if !self.in_wave(gates::W_FLUID_NETWORK) || clock.ticks_between(start, now, 60) == 0 {
            return;
        }
        // A parked grid that does not run cannot pay for its machines.
        let parked_power = self.food_temperature_enabled() || self.has_native_networks();
        let zones: Vec<String> = self.visited_zones().map(str::to_owned).collect();
        let mut machines = Vec::new();
        for (zone, name) in zones.iter().enumerate() {
            let powered = parked_power || name == self.active_zone();
            let Some(map) = self.zone_map(name) else {
                continue;
            };
            let Some(site) = self.settlement.as_ref().and_then(|s| s.zones.get(name)) else {
                continue;
            };
            for (&key, rule) in &site.fluid_rules {
                let at = super::super::point(map, key);
                let runs = match rule {
                    FluidRule::Fixture { .. } => false,
                    FluidRule::Transformer { .. } => powered,
                    FluidRule::RainCollector { .. } => map.outdoors(at),
                };
                if runs {
                    machines.push(Machine {
                        omt: omt_at(map, at),
                        zone,
                        key,
                        rule: rule.clone(),
                    });
                }
            }
        }
        // BN takes the inputs from what was stored before the pumps added
        // to it, and so must the machines that change a liquid run first.
        let takes = |t: &&FluidTransform| !t.inputs.is_empty();
        for first in [true, false] {
            for m in &machines {
                let FluidRule::Transformer {
                    seconds,
                    transforms,
                } = &m.rule
                else {
                    continue;
                };
                let ticks = clock.ticks_between(start, now, *seconds);
                if ticks == 0 {
                    continue;
                }
                for t in transforms.iter().filter(|t| takes(t) == first) {
                    self.fluid_transform(m.omt, &t.inputs, &t.outputs, ticks);
                }
            }
        }
        for m in &machines {
            if let FluidRule::RainCollector {
                seconds,
                area_milli_m2,
            } = m.rule
            {
                self.collect_fluid_rain(start, m, seconds, area_milli_m2, &zones[m.zone]);
            }
        }
    }

    /// Each period that ended since `start` catches the rain of that period.
    fn collect_fluid_rain(
        &mut self,
        start: u64,
        machine: &Machine,
        seconds: u64,
        area_milli_m2: u64,
        zone: &str,
    ) {
        let Some((calendar, seed)) = self.environment.as_ref().map(|e| (e.calendar, e.seed)) else {
            return;
        };
        let Some(weight) = self
            .map
            .catalog()
            .item_definition("water")
            .map(|d| d.weight_for(1))
            .filter(|&n| n > 0)
        else {
            return;
        };
        let mut end = calendar.next_tick(start, seconds);
        while let Some(boundary) = end.filter(|&b| b <= self.elapsed_moves) {
            end = boundary.checked_add(seconds * SECOND);
            // One sample per minute, as in BN `sum_conditions`.
            let depth: u64 = (0..seconds / 60)
                .map(|minute| {
                    let at = boundary.saturating_sub((seconds - minute * 60) * SECOND);
                    let w = self.map.catalog().weather_at(calendar, seed, at);
                    if w.rain && !w.acidic {
                        RAIN_PER_TURN[usize::from(w.precipitation.min(4))] * 60
                    } else {
                        0
                    }
                })
                .sum();
            // BN reads the sum as millimetres per hour and takes the charges
            // of one turn at that rate (`rain_charges_for`).
            let charges = (area_milli_m2 * 1000 * depth) as f64 / (3600 * weight) as f64;
            if charges <= 0.0 {
                continue;
            }
            let mut hash = Fingerprint::new();
            hash.record(&(seed, zone, machine.key, boundary))
                .expect("plain data");
            let extra = Random(hash.finish()).uniform() < charges.fract();
            let caught = charges as u32 + u32::from(extra);
            let _ = self.fluid_add_liquid_charges(machine.omt, "water", caught);
        }
    }

    /// The fixture at a square in reach, and the liquids it can give out.
    fn fluid_fixture(&self, p: Point) -> Option<&[String]> {
        if !self.in_wave(gates::W_FLUID_FIXTURES) || !self.in_wave(gates::W_FLUID_NETWORK) {
            return None;
        }
        let near = self.player.x.abs_diff(p.x) <= 1 && self.player.y.abs_diff(p.y) <= 1;
        match rule(self, self.active_zone(), p) {
            Some(FluidRule::Fixture { liquids }) if near && self.settlement.is_some() => {
                Some(liquids)
            }
            _ => None,
        }
    }

    /// The liquids of the connected network that this fixture could give out,
    /// with the whole charges of each.
    pub fn fixture_liquids(&self, p: Point) -> Vec<(String, u32)> {
        let Some(liquids) = self.fluid_fixture(p) else {
            return Vec::new();
        };
        let stats = self.fluid_storage_stats_at(self.fluid_omt_of(p));
        liquids
            .iter()
            .filter_map(|id| {
                let ml = *stats.stored_by_type.get(id)?;
                let def = self.map.catalog().item_definition(id)?;
                let volume = u128::try_from(def.volume_ml).ok().filter(|&n| n > 0)?;
                let n = u128::from(ml) * u128::from(def.stack_size) / volume;
                (n > 0).then(|| (id.clone(), u32::try_from(n).unwrap_or(u32::MAX)))
            })
            .collect()
    }

    /// BN `fluid_grid_assigned_liquid` of the fixture at this square.
    pub fn fixture_assigned_liquid(&self, p: Point) -> Option<&str> {
        let key = super::index(&self.map, p);
        self.fluid_fixture_state()?
            .assigned
            .get(self.active_zone())?
            .get(&key)
            .map(String::as_str)
    }

    /// Plumb the fixture to one liquid of its network. It takes a hose.
    pub fn assign_fixture_liquid(&mut self, p: Point, liquid: &str) -> Result<()> {
        ensure!(
            self.fixture_assigned_liquid(p).is_none()
                && self.fixture_liquids(p).iter().any(|(id, _)| id == liquid),
            "the fixture cannot take this liquid"
        );
        let hose = self.map.catalog().item_kind(HOSE).context("no hose")?;
        ensure!(self.consume(hose), "no hose");
        let zone = self.active_zone().to_owned();
        let key = super::index(&self.map, p);
        self.features
            .fluid_fixtures
            .get_or_insert_with(Default::default)
            .assigned
            .entry(zone)
            .or_default()
            .insert(key, liquid.to_owned());
        Ok(())
    }

    /// Unplumb the fixture and give the hose back at the survivor's feet.
    pub fn unassign_fixture_liquid(&mut self, p: Point) -> Result<()> {
        ensure!(
            self.fluid_fixture(p).is_some() && self.fixture_assigned_liquid(p).is_some(),
            "the fixture is not assigned"
        );
        let hose = self.map.catalog().item_kind(HOSE).context("no hose")?;
        self.place_ground_stack(self.player, hose, 1)?;
        let zone = self.active_zone().to_owned();
        let key = super::index(&self.map, p);
        self.forget_fixture(&zone, key);
        Ok(())
    }

    /// Take up to `charges` of the assigned liquid out of the network through
    /// the fixture at this square, for a rule that uses it on the spot.
    /// Returns the liquid and the charges taken.
    pub fn draw_from_fixture(&mut self, p: Point, charges: u32) -> Result<(String, u32)> {
        ensure!(
            self.fluid_fixture(p).is_some(),
            "no plumbed fixture in reach"
        );
        let liquid = self
            .fixture_assigned_liquid(p)
            .context("the fixture is not assigned")?
            .to_owned();
        let omt = self.fluid_omt_of(p);
        let taken = self.fluid_drain_liquid_charges(omt, &liquid, charges)?;
        ensure!(taken > 0, "the fixture is dry");
        Ok((liquid, taken))
    }

    /// The assigned liquid with the charges that it has now, or why not.
    fn fixture_supply(&self, p: Point) -> Result<(Item, String, u32), Words> {
        if self.fluid_fixture(p).is_none() {
            return Err(words(
                "배관 기구가 닿지 않습니다.",
                "No fixture within reach.",
            ));
        }
        let Some(liquid) = self.fixture_assigned_liquid(p) else {
            return Err(words(
                "먼저 액체를 지정해야 합니다.",
                "Assign a liquid first.",
            ));
        };
        let stored = self.fixture_liquids(p);
        let dry = || words("말라 있습니다.", "It is dry.");
        let &(_, charges) = stored.iter().find(|(id, _)| id == liquid).ok_or_else(dry)?;
        let kind = self.map.catalog().item_kind(liquid).ok_or_else(dry)?;
        Ok((kind, liquid.to_owned(), charges))
    }

    /// The vessel of the order and how many charges go into it.
    fn fixture_fill(&self, order: &Order) -> Result<(u64, Item, u16), Words> {
        let at = fixture_square(order)?;
        let (kind, _, charges) = self.fixture_supply(at)?;
        self.vessel_of_order(order, kind, charges)
    }

    fn fixture_vessels(&self, p: Point) -> Vec<Choice> {
        match self.fixture_supply(p) {
            Ok((kind, liquid, _)) => self.vessel_choices(kind, &liquid),
            Err(_) => Vec::new(),
        }
    }

    /// The vessel that the order picked and how much of `charges` it takes.
    pub(super) fn vessel_of_order(
        &self,
        order: &Order,
        kind: Item,
        charges: u32,
    ) -> Result<(u64, Item, u16), Words> {
        let none = || words("담을 용기가 없습니다.", "You have no room for it.");
        let id: u64 = order.pick.parse().map_err(|_| none())?;
        let reach = self
            .instance(id)
            .is_some_and(|i| i.position.map_or(true, |q| self.can_access_items(q)));
        let room = self.remaining_charges(id, kind);
        let amount = room.min(u16::try_from(charges).unwrap_or(u16::MAX));
        (reach && amount > 0)
            .then_some((id, kind, amount))
            .ok_or_else(none)
    }

    /// A choice for each sort of vessel in reach that takes the liquid.
    pub(super) fn vessel_choices(&self, kind: Item, liquid: &str) -> Vec<Choice> {
        let mut found: Vec<_> = self
            .instances()
            .filter(|i| {
                i.position.map_or(true, |q| self.can_access_items(q))
                    && !self.worn_armor_ids().any(|worn| worn == i.id)
                    && self.remaining_charges(i.id, kind) > 0
            })
            .collect();
        found.sort_by_key(|i| (i.position.is_some(), i.id));
        let mut seen = Vec::new();
        found.retain(|i| {
            let like = (i.kind, self.contents(i.id).map(|s| s.charges));
            let new = !seen.contains(&like);
            seen.push(like);
            new
        });
        let name = liquid_name(liquid);
        found
            .into_iter()
            .map(|i| {
                let vessel = self
                    .item_definition(i.kind)
                    .map_or_else(|| self.item_id(i.kind).to_owned(), |d| d.name.clone());
                Choice {
                    pick: i.id.to_string(),
                    label: Some(words(
                        &format!("{vessel}에 {}", name.ko),
                        &format!("{} into {vessel}", name.en),
                    )),
                    ..Choice::default()
                }
            })
            .collect()
    }
}

fn fixture_square(order: &Order) -> Result<Point, Words> {
    match order.target {
        Target::Square(at) => Ok(at),
        _ => Err(words(
            "배관 기구가 닿지 않습니다.",
            "No fixture within reach.",
        )),
    }
}

fn square(work: &Work) -> Result<Point> {
    match work.order.target {
        Target::Square(at) => Ok(at),
        _ => anyhow::bail!("fluid fixture job without a square"),
    }
}

/// The survivor's choices at a fixture in reach.
fn at_fixture(world: &World<'_>, worker: Worker, target: &Target) -> Option<Point> {
    match (worker, target) {
        (Worker::Survivor, &Target::Square(at)) => world.fluid_fixture(at).map(|_| at),
        _ => None,
    }
}

pub(in crate::world) const DRINK: Job = Job {
    id: "fixture_drink",
    wave: gates::W_FLUID_FIXTURES,
    name: ("기구에서 마시기", "Drink from fixture"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| match at_fixture(world, worker, target) {
        Some(at) if world.fixture_assigned_liquid(at).is_some() => {
            let supply = world.fixture_supply(at).ok();
            let unclean = supply.is_some_and(|(kind, _, _)| world.untreated(kind));
            vec![Choice {
                label: unclean.then(untreated),
                ..Choice::default()
            }]
        }
        _ => Vec::new(),
    },
    plan: |world, order| {
        let at = fixture_square(order)?;
        let (kind, _, _) = world.fixture_supply(at)?;
        if world.fresh_drink(kind).is_none() {
            return Err(words("지금은 마실 수 없습니다.", "You cannot drink now."));
        }
        Ok(Plan {
            moves: world.consume_moves(kind),
            ..Plan::default()
        })
    },
    finish: |world, work| {
        let at = square(work)?;
        let (kind, _, _) = world
            .fixture_supply(at)
            .map_err(|e| anyhow::anyhow!(e.en))?;
        let stats = world.fresh_drink(kind).context("cannot drink this")?;
        world.draw_from_fixture(at, 1)?;
        world.ingest_serving(kind, stats, 0);
        Ok(Finish::default())
    },
    ..Job::PLAIN
};

pub(in crate::world) const FILL: Job = Job {
    id: "fixture_fill",
    wave: gates::W_FLUID_FIXTURES,
    name: ("기구에서 받기", "Fill from fixture"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| match at_fixture(world, worker, target) {
        Some(at) => world.fixture_vessels(at),
        None => Vec::new(),
    },
    plan: |world, order| {
        world.fixture_fill(order)?;
        // BN `handle_liquid` into a container.
        Ok(Plan {
            moves: 100,
            ..Plan::default()
        })
    },
    finish: |world, work| {
        let at = square(work)?;
        let (vessel, kind, amount) = world
            .fixture_fill(&work.order)
            .map_err(|e| anyhow::anyhow!(e.en))?;
        let before = world.load();
        let (_, taken) = world.draw_from_fixture(at, u32::from(amount))?;
        world.add_liquid(vessel, kind, u16::try_from(taken)?)?;
        world.validate_liquid_load(before)?;
        Ok(Finish::default())
    },
    ..Job::PLAIN
};

pub(in crate::world) const ASSIGN: Job = Job {
    id: "fixture_assign",
    wave: gates::W_FLUID_FIXTURES,
    name: ("기구 액체 지정", "Assign fixture"),
    tools: &[Tool::Item(TOOLKIT)],
    interruption: Interruption::Restart,
    choices: |world, worker, target| match at_fixture(world, worker, target) {
        Some(at) if world.fixture_assigned_liquid(at).is_none() => world
            .fixture_liquids(at)
            .into_iter()
            .map(|(id, _)| Choice {
                label: Some(liquid_name(&id)),
                pick: id,
                ..Choice::default()
            })
            .collect(),
        _ => Vec::new(),
    },
    plan: |world, _| {
        let hose = world.map.catalog().item_kind(HOSE);
        if !hose.is_some_and(|hose| world.count(hose) > 0) {
            return Err(words("호스가 필요합니다.", "You need a hose."));
        }
        Ok(Plan::default())
    },
    finish: |world, work| {
        world.assign_fixture_liquid(square(work)?, &work.order.pick)?;
        Ok(Finish::default())
    },
    ..Job::PLAIN
};

pub(in crate::world) const UNASSIGN: Job = Job {
    id: "fixture_unassign",
    wave: gates::W_FLUID_FIXTURES,
    name: ("기구 설정 해제", "Unassign fixture"),
    tools: &[Tool::Item(TOOLKIT)],
    interruption: Interruption::Restart,
    choices: |world, worker, target| match at_fixture(world, worker, target) {
        Some(at) if world.fixture_assigned_liquid(at).is_some() => vec![Choice::default()],
        _ => Vec::new(),
    },
    finish: |world, work| {
        world.unassign_fixture_liquid(square(work)?)?;
        Ok(Finish::default())
    },
    ..Job::PLAIN
};
