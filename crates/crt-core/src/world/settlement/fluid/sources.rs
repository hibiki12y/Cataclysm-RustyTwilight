//! BN iexamine water sources and the finite loose water inside a toilet.
//! Offers never roll poison, withdraw a charge or create a temporary item.
use anyhow::{ensure, Context, Result};

use crate::{
    gates,
    world::{
        items::{LiquidDrop, Marks},
        work::{Choice, Finish, Interruption, Job, Order, Plan, Target, Words, Work, Worker},
        World,
    },
    Direction, Item, Outcome, Point,
};

#[derive(Clone, Copy)]
enum Origin {
    Source,
    Toilet(u64),
    Fixture,
}

#[derive(Clone, Copy)]
struct Supply {
    at: Point,
    kind: Item,
    origin: Origin,
    charges: u32,
}

fn unavailable() -> Words {
    Words::new("액체를 받을 수 없습니다.", "No liquid is available.")
}

impl World<'_> {
    /// Only water lying loose in the toilet counts. BN examines the first
    /// water stack. CRT can split that stack over many single-serving packs.
    fn toilet_packs(&self, at: Point) -> impl Iterator<Item = (u64, u16)> + '_ {
        self.ground_instances_at(at).filter_map(|it| {
            if self.item_id(it.kind) != "water" {
                return None;
            }
            let count = self.pack_charges(it.id)?;
            (count > 0).then_some((it.id, count))
        })
    }

    fn liquid_supply(&self, at: Point) -> Option<Supply> {
        if !self.settlement_enabled()
            || self.hp == 0
            || self.is_riding()
            || !self.can_pick_up_at(at)
        {
            return None;
        }
        let (kind, origin, charges) = match self.examine_action(at)? {
            "toilet" => {
                let kind = self.map.catalog().item_kind("water")?;
                let (first, _) = self.toilet_packs(at).next()?;
                let marks = self.taint_of(first).1;
                let count = self
                    .toilet_packs(at)
                    .filter(|&(id, _)| self.taint_of(id).1 == marks)
                    .fold(0_u32, |n, (_, count)| n.saturating_add(u32::from(count)));
                (kind, Origin::Toilet(first), count)
            }
            "fluid_grid_fixture" => {
                let liquid = self.fixture_assigned_liquid(at)?;
                let (_, count) = self
                    .fixture_liquids(at)
                    .into_iter()
                    .find(|(id, _)| id == liquid)?;
                (
                    self.map.catalog().item_kind(liquid)?,
                    Origin::Fixture,
                    count,
                )
            }
            "water_source" | "clean_water_source" | "liquid_source" => {
                (self.source_liquid(at)?, Origin::Source, u32::MAX)
            }
            _ => return None,
        };
        let def = self.item_definition(kind)?;
        (def.liquid && def.count_by_charges && charges > 0).then_some(Supply {
            at,
            kind,
            origin,
            charges,
        })
    }

    /// The liquid available through this surface, without sampling its quality.
    pub fn examine_liquid(&self, at: Point) -> Option<Item> {
        Some(self.liquid_supply(at)?.kind)
    }
}

fn supply(world: &World<'_>, worker: Worker, target: &Target) -> Option<Supply> {
    let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
        return None;
    };
    world.liquid_supply(at)
}

fn ordered(world: &World<'_>, order: &Order) -> Result<Supply, Words> {
    supply(world, order.worker, &order.target).ok_or_else(unavailable)
}

impl Supply {
    /// A toilet has a one-in-three chance of clean water. Its remaining
    /// portions will be sampled afresh the next time someone draws from it.
    fn quality(self, world: &mut World<'_>, work: &mut Work) -> (u8, Marks) {
        match self.origin {
            Origin::Toilet(first) => {
                let poison = if world.water_sources_enabled() && work.rolls.below(3) != 0 {
                    1 + work.rolls.below(3) as u8
                } else {
                    0
                };
                (poison, world.taint_of(first).1)
            }
            Origin::Source => (world.draw_water_poison(self.at), Marks::default()),
            Origin::Fixture => (0, Marks::default()),
        }
    }

    fn withdraw(self, world: &mut World<'_>, amount: u32) -> Result<()> {
        ensure!(amount > 0 && amount <= self.charges, "not enough liquid");
        match self.origin {
            Origin::Source => {}
            Origin::Fixture => {
                let (_, taken) = world.draw_from_fixture(self.at, amount)?;
                ensure!(taken == amount, "the fixture ran dry");
            }
            Origin::Toilet(first) => {
                let marks = world.taint_of(first).1;
                let packs: Vec<_> = world
                    .toilet_packs(self.at)
                    .filter(|&(id, _)| world.taint_of(id).1 == marks)
                    .collect();
                let mut left = amount;
                for (id, n) in packs {
                    let taken = left.min(u32::from(n));
                    world.consume_material(id, u16::try_from(taken)?);
                    left -= taken;
                    if left == 0 {
                        break;
                    }
                }
                ensure!(left == 0, "the toilet ran dry");
            }
        }
        Ok(())
    }

    fn drinkable(self, world: &World<'_>) -> bool {
        match self.origin {
            Origin::Toilet(first) => matches!(world.consume_preview(first), Outcome::Consumed(_)),
            Origin::Source => world.fresh_drink(self.kind).is_some(),
            // The fluid network has its own fixture_drink and fixture_fill.
            Origin::Fixture => false,
        }
    }

    fn fill_target(&self, world: &World<'_>, order: &Order) -> Result<FillTarget, Words> {
        if matches!(self.origin, Origin::Fixture) {
            return Err(unavailable());
        }
        if let Some((vehicle, part)) = World::parse_vehicle_pump_pick(&order.pick) {
            if world.vehicle_fluid_pump_enabled() {
                let liquid = world.item_id(self.kind);
                let ok = world
                    .pump_tanks(liquid)
                    .into_iter()
                    .any(|t| t.vehicle == vehicle && t.part == part);
                if ok {
                    return Ok(FillTarget::Vehicle { vehicle, part });
                }
            }
            return Err(Words::new(
                "담을 차량 탱크가 없습니다.",
                "No compatible vehicle tank in reach.",
            ));
        }
        let (id, _, n) = world.vessel_of_order(order, self.kind, self.charges)?;
        if world
            .instance(id)
            .and_then(|it| it.position)
            .is_some_and(|p| !world.can_pick_up_at(p))
        {
            return Err(unavailable());
        }
        Ok(FillTarget::Vessel { id, amount: n })
    }
}

/// The label of a drink that BN asks about because it is not clean.
pub(super) fn untreated() -> Words {
    Words::new("정화하지 않음", "untreated")
}

impl World<'_> {
    pub(super) fn untreated(&self, kind: Item) -> bool {
        let stats = self.map.catalog().food_stats(kind);
        stats.is_some_and(|stats| stats.unsafe_to_eat)
    }
}

pub(in crate::world) const DRINK: Job = Job {
    id: "source_drink",
    name: ("물 마시기", "Drink from source"),
    wave: gates::W_FLUID_FIXTURES,
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        let Some(source) = supply(world, worker, target).filter(|s| s.drinkable(world)) else {
            return Vec::new();
        };
        vec![Choice {
            label: world.untreated(source.kind).then(untreated),
            ..Choice::default()
        }]
    },
    plan: |world, order| {
        let source = ordered(world, order)?;
        if !source.drinkable(world) {
            return Err(unavailable());
        }
        Ok(Plan {
            moves: world.consume_moves(source.kind),
            note: None,
        })
    },
    finish: |world, work| {
        let source = ordered(world, &work.order)?;
        let (poison, _) = source.quality(world, work);
        match source.origin {
            Origin::Toilet(first) => {
                world.update_item_state(first, |state| state.poison = poison.into())?;
                world
                    .consume_food(first, true)
                    .map_err(|outcome| anyhow::anyhow!("cannot drink this: {outcome:?}"))?;
            }
            Origin::Source => {
                let stats = world
                    .fresh_drink(source.kind)
                    .context("cannot drink this")?;
                world.ingest_serving(source.kind, stats, poison);
            }
            Origin::Fixture => anyhow::bail!("use the fixture to drink"),
        }
        Ok(Finish::default())
    },
    ..Job::PLAIN
};

enum FillTarget {
    Vessel { id: u64, amount: u16 },
    Vehicle { vehicle: u32, part: usize },
}

pub(in crate::world) const FILL: Job = Job {
    id: "source_fill",
    name: ("보관용기에 따르기", "Pour into a container"),
    wave: gates::W_FLUID_FIXTURES,
    interruption: Interruption::Restart,
    choices: |world, worker, target| match supply(world, worker, target) {
        Some(s) if !matches!(s.origin, Origin::Fixture) => {
            let liquid = world.item_id(s.kind);
            let mut choices = world.vessel_choices(s.kind, liquid);
            choices.extend(world.vehicle_pump_choices(liquid));
            choices
        }
        _ => Vec::new(),
    },
    plan: |world, order| {
        let source = ordered(world, order)?;
        let target = source.fill_target(world, order)?;
        let portions = match (world.examine_action(source.at), target) {
            (Some("water_source"), FillTarget::Vessel { amount, .. }) => u32::from(amount),
            _ => 1,
        };
        Ok(Plan {
            moves: 100 * portions,
            note: None,
        })
    },
    finish: |world, work| {
        let source = ordered(world, &work.order)?;
        match source.fill_target(world, &work.order)? {
            FillTarget::Vessel {
                id: vessel,
                amount: n,
            } => {
                let before = world.load();
                let empty = world.contents(vessel).is_none();
                let (poison, marks) = source.quality(world, work);
                source.withdraw(world, n.into())?;
                world.add_liquid(vessel, source.kind, n)?;
                if empty {
                    world.taint_liquid(vessel, poison, marks);
                }
                world.validate_liquid_load(before)?;
            }
            FillTarget::Vehicle { vehicle, part } => {
                let (poison, marks) = source.quality(world, work);
                let liquid = world.item_id(source.kind).to_owned();
                let mut incoming = crate::world::vehicles::TankLiquid::fresh(
                    world.map.catalog(),
                    &liquid,
                    world.tank_turn(),
                );
                if let Some(meta) = incoming.as_mut() {
                    meta.poison = poison;
                    meta.marks = marks;
                }
                let offer = source.charges.min(u32::from(u16::MAX));
                let taken =
                    world.fill_vehicle_tank_with_liquid(vehicle, part, &liquid, offer, incoming)?;
                source.withdraw(world, taken)?;
            }
        }
        Ok(Finish::default())
    },
    ..Job::PLAIN
};

/// A finite supply can be emptied onto a square in reach. Do not let an
/// infinite source create an arbitrary number of recoverable water charges.
fn destinations(world: &World<'_>, source: Supply) -> Vec<(Point, Choice)> {
    use Direction::*;
    if matches!(source.origin, Origin::Source) || source.charges > u32::from(u16::MAX) {
        return Vec::new();
    }
    [
        ("8", Some(North), "북쪽", "north"),
        ("9", Some(NorthEast), "북동쪽", "northeast"),
        ("6", Some(East), "동쪽", "east"),
        ("3", Some(SouthEast), "남동쪽", "southeast"),
        ("2", Some(South), "남쪽", "south"),
        ("1", Some(SouthWest), "남서쪽", "southwest"),
        ("4", Some(West), "서쪽", "west"),
        ("7", Some(NorthWest), "북서쪽", "northwest"),
        ("5", None, "발밑", "here"),
    ]
    .into_iter()
    .filter_map(|(key, dir, ko, en)| {
        let at = match dir {
            Some(dir) => world.player().neighbor(dir)?,
            None => world.player(),
        };
        (at != source.at && world.can_drop_at(at)).then(|| {
            (
                at,
                Choice {
                    pick: key.into(),
                    label: Some(Words::new(ko, en)),
                    ..Choice::default()
                },
            )
        })
    })
    .collect()
}

fn destination(world: &World<'_>, order: &Order) -> Result<(Supply, Point), Words> {
    let source = ordered(world, order)?;
    let (at, _) = destinations(world, source)
        .into_iter()
        .find(|(_, choice)| choice.pick == order.pick)
        .ok_or_else(|| Words::new("그곳에 쏟을 수 없습니다!", "You can't pour there!"))?;
    Ok((source, at))
}

pub(in crate::world) const POUR: Job = Job {
    id: "source_pour",
    name: ("바닥에 붓기", "Pour on the ground"),
    wave: gates::W_FLUID_FIXTURES,
    interruption: Interruption::Restart,
    choices: |world, worker, target| match supply(world, worker, target) {
        Some(source) => destinations(world, source)
            .into_iter()
            .map(|(_, choice)| choice)
            .collect(),
        None => Vec::new(),
    },
    plan: |world, order| {
        destination(world, order)?;
        Ok(Plan {
            moves: 100,
            note: None,
        })
    },
    ready: |world, work| destination(world, &work.order).map(drop),
    finish: |world, work| {
        let (source, at) = destination(world, &work.order)?;
        let (poison, marks) = source.quality(world, work);
        let amount = u16::try_from(source.charges)?;
        source.withdraw(world, source.charges)?;
        let before = world.last_item_id();
        let result = world.drop_loose_liquid(at, source.kind, amount, None)?;
        ensure!(
            result != LiquidDrop::Refused,
            "the liquid has nowhere to go"
        );
        let after = world.last_item_id();
        if result == LiquidDrop::Placed && after > before {
            world.spill_taint(before + 1..=after, poison, marks);
        }
        Ok(Finish::default())
    },
    ..Job::PLAIN
};
