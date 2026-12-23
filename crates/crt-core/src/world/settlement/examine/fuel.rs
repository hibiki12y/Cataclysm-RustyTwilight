//! Refuel and unload the furniture that burns fuel:
//! `iexamine::reload_furniture` of BN.
use super::super::super::World;
use super::tools::square;
use crate::{
    gates,
    work::{Answer, Ask, Choice, Finish, Interruption, Job, Order, Plan, Target, Words, Worker},
    Outcome, Point,
};
use anyhow::{bail, Context};

/// `to_moves( 5_seconds )` for any amount.
const REFUEL_MOVES: u32 = 500;
/// The cost of an ordinary pickup.
const UNLOAD_MOVES: u32 = 100;
const EXAMINE: &str = "reload_furniture";

/// The square, if this furniture is one that the examine action is for.
fn burner(world: &World<'_>, worker: Worker, target: &Target) -> Option<Point> {
    let (Worker::Survivor, &Target::Square(at)) = (worker, target) else {
        return None;
    };
    let furniture = world.map().at(at)?.furniture?;
    (furniture.site.examine.as_deref() == Some(EXAMINE)).then_some(at)
}

fn name<'a>(world: &'a World<'_>, id: &'a str) -> &'a str {
    let data = world.map().catalog();
    data.item_kind(id)
        .and_then(|kind| data.definition_for_item(kind))
        .map_or(id, |def| def.name.as_str())
}

fn plan_refuel(world: &World<'_>, order: &Order) -> Result<Plan, Words> {
    let at = square(order).map_err(|e| Words::new(e.to_string(), e.to_string()))?;
    let fuel = name(world, &order.pick);
    let have = world.fuel_available(at, &order.pick);
    if have == 0 {
        return Err(Words::new(
            format!("넣을 {fuel}이(가) 없습니다."),
            format!("You need some {fuel}."),
        ));
    }
    let room = world.fuel_room(at, &order.pick);
    if room == 0 {
        return Err(Words::new(
            "더 넣을 자리가 없습니다.",
            "There is no room for more.",
        ));
    }
    Ok(Plan {
        moves: REFUEL_MOVES,
        note: None,
    })
}

pub(super) const REFUEL: Job = Job {
    id: "furniture_fuel",
    wave: gates::ITEMS_FURNITURE_TOOLS,
    name: ("연료 넣기", "Refuel"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        let Some(at) = burner(world, worker, target) else {
            return Vec::new();
        };
        world
            .furniture_fuels(at)
            .into_iter()
            .map(|fuel| {
                let most = world
                    .fuel_available(at, fuel)
                    .min(world.fuel_room(at, fuel));
                let text = format!("{most} {}", name(world, fuel));
                Choice {
                    pick: fuel.to_owned(),
                    label: Some(Words::new(text.clone(), text)),
                    ask: match most {
                        0 => Ask::Nothing,
                        most => Ask::Amount { most: most.into() },
                    },
                }
            })
            .collect()
    },
    plan: plan_refuel,
    finish: |world, work| {
        let at = square(&work.order)?;
        let Answer::Amount(amount) = work.order.answer else {
            bail!("how much fuel is missing");
        };
        let fuel = work.order.pick.clone();
        let moved = world.load_fuel(at, &fuel, u32::try_from(amount).unwrap_or(u32::MAX))?;
        let held = world
            .fuel_stacks(at)
            .into_iter()
            .filter(|(_, kind, _)| *kind == fuel)
            .fold(0_u64, |sum, (_, _, n)| sum + u64::from(n));
        let fuel = name(world, &fuel);
        let said = if moved == 0 {
            Words::new(
                format!("넣을 {fuel}이(가) 없습니다."),
                format!("You need some {fuel}."),
            )
        } else {
            Words::new(
                format!("{fuel} {held}개가 들어 있습니다."),
                format!("It contains {held} {fuel}."),
            )
        };
        Ok(Finish {
            said: vec![said],
            next: None,
        })
    },
    ..Job::PLAIN
};

pub(super) const UNLOAD: Job = Job {
    id: "furniture_unload",
    wave: gates::ITEMS_FURNITURE_TOOLS,
    name: ("연료 꺼내기", "Take fuel out"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        let Some(at) = burner(world, worker, target) else {
            return Vec::new();
        };
        world
            .fuel_stacks(at)
            .into_iter()
            .map(|(id, fuel, n)| {
                let text = format!("{n} {}", name(world, fuel));
                Choice {
                    pick: id.to_string(),
                    label: Some(Words::new(text.clone(), text)),
                    ..Choice::default()
                }
            })
            .collect()
    },
    plan: |world, order| {
        let gone = || Words::new("연료가 없습니다.", "The fuel is gone.");
        let id = order.pick.parse().map_err(|_| gone())?;
        match world.fuel_carry(id) {
            Outcome::PickedUp(_) => Ok(Plan {
                moves: UNLOAD_MOVES,
                note: None,
            }),
            Outcome::TooHeavy => Err(Words::new("너무 무겁습니다.", "It is too heavy.")),
            Outcome::NoStorage => Err(Words::new("넣을 곳이 없습니다.", "No room to carry it.")),
            _ => Err(gone()),
        }
    },
    finish: |world, work| {
        let id = work.order.pick.parse().context("invalid fuel stack")?;
        world.unload_fuel(id)?;
        Ok(Finish::default())
    },
    ..Job::PLAIN
};
