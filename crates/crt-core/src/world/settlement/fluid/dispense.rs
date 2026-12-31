//! What BN `iexamine::keg` does with a plumbed tank: drink from it, fill a
//! container, and plumb or unplumb a standing tank. A tank gives out only the
//! liquid that it is assigned to.

use anyhow::{anyhow, Context, Result};

use super::fixtures::liquid_name;
use crate::{
    gates,
    world::{
        settlement::processing::vats::{drink_choice, ANYWAY},
        work::{Choice, Finish, Interruption, Job, Order, Plan, Target, Words, Worker},
        World,
    },
    Item, Outcome, Point,
};

const TOOLKIT: &str = "plumber_toolkit";
/// The keg of BN and its plumbed form, `disconnected_variant` in the data.
const KEG_TANK: &str = "f_standing_tank";
const PLUMBED_TANK: &str = "f_standing_tank_plumbed";
/// The pick of a connection that spoils the clean water.
const MIX: &str = "mix";

/// BN eating moves and then `5_seconds` at the tap.
const SIP_MOVES: u32 = 500;
/// BN `handle_liquid` into a container.
const FILL_MOVES: u32 = 100;

fn words(ko: &str, en: &str) -> Words {
    Words::new(ko, en)
}

impl World<'_> {
    /// The liquid that the tank in reach gives out, with the charges that its
    /// network holds of it, or why it gives nothing.
    fn tank_supply(&self, p: Point) -> Result<(Item, String, u32), Words> {
        if !self.pooled_fluids() || !self.tank_in_reach(p) {
            return Err(words("탱크가 닿지 않습니다.", "No tank within reach."));
        }
        let Some(liquid) = self.fluid_assigned_tank_liquid(p) else {
            return Err(words(
                "먼저 액체를 지정해야 합니다.",
                "Assign a liquid first.",
            ));
        };
        let empty = || words("비어있습니다.", "It is empty.");
        let (held, _) = self.fluid_charges_and_room(self.fluid_omt_of(p), liquid);
        let kind = self.map.catalog().item_kind(liquid).ok_or_else(empty)?;
        (held > 0)
            .then(|| (kind, liquid.to_owned(), held))
            .ok_or_else(empty)
    }

    /// One charge of the tank's liquid as an item in hand.
    fn tank_glass(&mut self, p: Point) -> Result<(u64, bool)> {
        let (kind, liquid, _) = self.tank_supply(p).map_err(|e| anyhow!(e.en))?;
        let omt = self.fluid_omt_of(p);
        self.fluid_drain_liquid_charges(omt, &liquid, 1)?;
        let serving = self.insert_items(kind, 1, None)?;
        self.date_items(&[serving], self.elapsed_moves.into());
        for _ in 1..self.pack_charges(serving).unwrap_or(1) {
            self.spend_portion(serving);
        }
        Ok((serving, false))
    }

    /// BN `keg`, "Have a drink", of a plumbed tank. `consent` answers BN's
    /// "Drink your %s anyway?".
    fn drink_from_tank(&mut self, p: Point, consent: bool) -> Result<()> {
        let mut next = self.clone();
        let (serving, _) = next.tank_glass(p)?;
        next.consume_food(serving, consent)
            .map_err(|refused: Outcome| anyhow!("cannot drink this: {refused:?}"))?;
        *self = next;
        Ok(())
    }

    fn fill_from_tank(&mut self, order: &Order) -> Result<u32> {
        let at = square(order).map_err(|e| anyhow!(e.en))?;
        let (kind, liquid, held) = self.tank_supply(at).map_err(|e| anyhow!(e.en))?;
        if let Some((vehicle, part)) = World::parse_vehicle_pump_pick(&order.pick) {
            anyhow::ensure!(
                self.vehicle_fluid_pump_enabled(),
                "vehicle fluid pumping disabled"
            );
            let mut next = self.clone();
            let taken = next.fill_vehicle_tank(vehicle, part, &liquid, held)?;
            let drained = next.fluid_drain_liquid_charges(next.fluid_omt_of(at), &liquid, taken)?;
            anyhow::ensure!(drained == taken, "the tank ran dry");
            *self = next;
            return Ok(taken);
        }
        let (vessel, kind, amount) = self
            .vessel_of_order(order, kind, held)
            .map_err(|e| anyhow!(e.en))?;
        let mut next = self.clone();
        let before = next.load();
        let taken =
            next.fluid_drain_liquid_charges(next.fluid_omt_of(at), &liquid, u32::from(amount))?;
        let taken = u16::try_from(taken).context("too much liquid")?;
        next.add_liquid(vessel, kind, taken)?;
        next.validate_liquid_load(before)?;
        *self = next;
        Ok(u32::from(taken))
    }
}

impl World<'_> {
    /// The tank of `id` next to a survivor with the plumber's tools.
    fn plumbing_tank(&self, at: Point, id: &str) -> bool {
        self.pooled_fluids()
            && self
                .work_square(at)
                .ok()
                .and_then(|c| c.furniture)
                .is_some_and(|f| f.id == id)
            && self
                .map
                .catalog()
                .item_kind(TOOLKIT)
                .is_some_and(|k| self.count(k) > 0)
    }

    /// Whether the liquid of the keg would spoil the clean water of the grid.
    fn plumbing_would_mix(&self, at: Point) -> bool {
        self.keg_liquid(at)
            .is_some_and(|id| self.fluid_would_contaminate(self.fluid_omt_of(at), &id))
    }

    /// BN "Add to fluid grid": the liquid of the keg goes into the network.
    /// What finds no room stays on the square.
    fn plumb_keg(&mut self, at: Point) -> Result<()> {
        let content = self.drain_keg(at);
        self.set_vessel_furniture(at, PLUMBED_TANK);
        let Some((liquid, charges)) = content else {
            return Ok(());
        };
        let omt = self.fluid_omt_of(at);
        let added = if self.fluid_assign_tank_liquid(at, &liquid).is_ok() {
            self.fluid_add_liquid_charges(omt, &liquid, charges)?
        } else {
            0
        };
        let kind = self.map.catalog().item_kind(&liquid).context("no liquid")?;
        let mut left = charges - added;
        while left > 0 {
            let part = u16::try_from(left).unwrap_or(u16::MAX);
            left -= u32::from(part);
            // As in BN, liquid without room is lost.
            let _ = self.drop_loose_liquid(at, kind, part, None);
        }
        Ok(())
    }
}

fn square(order: &Order) -> Result<Point, Words> {
    match order.target {
        Target::Square(at) => Ok(at),
        _ => Err(words("탱크가 닿지 않습니다.", "No tank within reach.")),
    }
}

/// The square that the survivor examines, if a tank there gives out liquid.
fn source(world: &World<'_>, worker: Worker, target: &Target) -> Option<(Point, String, u32)> {
    let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
        return None;
    };
    let (_, liquid, held) = world.tank_supply(at).ok()?;
    Some((at, liquid, held))
}

pub(in crate::world) const DRINK: Job = Job {
    id: "tank_drink",
    wave: gates::W_FLUID_NETWORK,
    name: ("탱크에서 마시기", "Drink from tank"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        let Some((at, liquid, held)) = source(world, worker, target) else {
            return Vec::new();
        };
        let drinkable = world
            .map
            .catalog()
            .item_kind(&liquid)
            .is_some_and(|k| world.map.catalog().food_stats(k).is_some());
        if !drinkable {
            return Vec::new();
        }
        let name = liquid_name(&liquid);
        let mut choice = drink_choice(
            String::new(),
            world
                .serving_doubts(|w| w.tank_glass(at))
                .unwrap_or_default(),
        );
        let label = choice.label.take().unwrap_or_else(|| words("", ""));
        choice.label = Some(words(
            &format!("{held} {}{}", name.ko, label.ko),
            &format!("{held} {}{}", name.en, label.en),
        ));
        vec![choice]
    },
    plan: |world, order| {
        let at = square(order)?;
        let (kind, _, _) = world.tank_supply(at)?;
        world.serving_doubts(|w| w.tank_glass(at))?;
        Ok(Plan {
            moves: world.consume_moves(kind) + SIP_MOVES,
            ..Plan::default()
        })
    },
    finish: |world, work| {
        let at = square(&work.order).map_err(|e| anyhow!(e.en))?;
        world.drink_from_tank(at, work.order.pick == ANYWAY)?;
        Ok(Finish::default())
    },
    ..Job::PLAIN
};

pub(in crate::world) const FILL: Job = Job {
    id: "tank_fill",
    wave: gates::W_FLUID_NETWORK,
    name: ("탱크에서 받기", "Fill from tank"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| match source(world, worker, target) {
        Some((_, liquid, _)) => match world.map.catalog().item_kind(&liquid) {
            Some(kind) => {
                let mut choices = world.vessel_choices(kind, &liquid);
                choices.extend(world.vehicle_pump_choices(&liquid));
                choices
            }
            None => Vec::<Choice>::new(),
        },
        None => Vec::new(),
    },
    plan: |world, order| {
        let at = square(order)?;
        let (kind, liquid, held) = world.tank_supply(at)?;
        if let Some((vehicle, part)) = World::parse_vehicle_pump_pick(&order.pick) {
            if !world.vehicle_fluid_pump_enabled()
                || !world
                    .pump_tanks(&liquid)
                    .into_iter()
                    .any(|t| t.vehicle == vehicle && t.part == part)
            {
                return Err(words(
                    "담을 차량 탱크가 없습니다.",
                    "No compatible vehicle tank in reach.",
                ));
            }
        } else {
            world.vessel_of_order(order, kind, held)?;
        }
        Ok(Plan {
            moves: FILL_MOVES,
            ..Plan::default()
        })
    },
    finish: |world, work| {
        world.fill_from_tank(&work.order)?;
        Ok(Finish::default())
    },
    ..Job::PLAIN
};

pub(in crate::world) const CONNECT: Job = Job {
    id: "tank_connect",
    wave: gates::W_FLUID_NETWORK,
    name: ("수도망에 추가", "Add to fluid grid"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| match (worker, target) {
        (Worker::Survivor, &Target::Square(at)) if world.plumbing_tank(at, KEG_TANK) => {
            vec![if world.plumbing_would_mix(at) {
                Choice {
                    pick: MIX.to_owned(),
                    label: Some(words(
                        "그래도 (깨끗한 물이 오염됩니다)",
                        "anyway (spoils the clean water)",
                    )),
                    ..Choice::default()
                }
            } else {
                Choice::default()
            }]
        }
        _ => Vec::new(),
    },
    plan: |world, order| {
        let at = square(order)?;
        let mix = order.pick == MIX;
        if !world.plumbing_tank(at, KEG_TANK) || mix != world.plumbing_would_mix(at) {
            return Err(words("지금은 할 수 없습니다.", "You can't do that now."));
        }
        Ok(Plan::default())
    },
    finish: |world, work| {
        let at = square(&work.order).map_err(|e| anyhow!(e.en))?;
        world.plumb_keg(at)?;
        Ok(Finish::default())
    },
    ..Job::PLAIN
};

pub(in crate::world) const DISCONNECT: Job = Job {
    id: "tank_disconnect",
    wave: gates::W_FLUID_NETWORK,
    name: ("수도망에서 제거", "Disconnect from fluid grid"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| match (worker, target) {
        (Worker::Survivor, &Target::Square(at)) if world.plumbing_tank(at, PLUMBED_TANK) => {
            vec![Choice::default()]
        }
        _ => Vec::new(),
    },
    plan: |world, order| {
        let at = square(order)?;
        if !world.plumbing_tank(at, PLUMBED_TANK) {
            return Err(words("지금은 할 수 없습니다.", "You can't do that now."));
        }
        if !world.fluid_tank_is_removable(at) {
            return Err(words(
                "다른 탱크에 담을 수 없습니다.",
                "The other tanks cannot hold its liquid.",
            ));
        }
        Ok(Plan::default())
    },
    finish: |world, work| {
        let at = square(&work.order).map_err(|e| anyhow!(e.en))?;
        world.fluid_release_tank(at)?;
        world.set_vessel_furniture(at, KEG_TANK);
        Ok(Finish::default())
    },
    ..Job::PLAIN
};
