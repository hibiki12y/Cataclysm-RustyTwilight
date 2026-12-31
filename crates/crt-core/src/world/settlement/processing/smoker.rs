//! Smoking racks (`iexamine::smoker_options`, `smoker_activate`,
//! `smoker_finalize`, `smoker_load_food`, `reload_furniture`). The runs are in
//! [`super::mill::Timers`].

use super::mill::{
    carried_charges, check_load, device_of, load_of, loaded, loads, mill_free, moves, name,
    no_device, only, plain, put_in, report, said, set_furniture, square, stock, take_out,
    transform, volume, Device,
};
use crate::work::{Answer, Ask, Choice, Job, Order, Target, Words, Worker};
use crate::world::{gates, World};
use crate::{Item, Point};

const CHARCOAL: &str = "charcoal";

/// BN `sm_rack::MAX_FOOD_VOLUME` and `MAX_FOOD_VOLUME_PORTABLE`.
fn limit_ml(device: Device) -> u64 {
    if device == Device::MetalRack {
        15_000
    } else {
        20_000
    }
}

/// BN `get_charcoal_charges`: 25 for each liter and at least 100.
fn charcoal_for(food_ml: u64) -> u64 {
    (food_ml.saturating_mul(25) / 1000).max(100)
}

fn flagged(world: &World<'_>, kind: Item, flag: &str) -> bool {
    world
        .item_definition(kind)
        .is_some_and(|def| def.flags.contains(flag))
}

fn is_charcoal(world: &World<'_>, kind: Item) -> bool {
    world.item_id(kind) == CHARCOAL
}

fn food_ml(world: &World<'_>, at: Point) -> u64 {
    stock(world, at)
        .into_iter()
        .filter(|&(_, kind, _)| flagged(world, kind, "SMOKABLE") && !is_charcoal(world, kind))
        .map(|(_, kind, n)| volume(world, kind, n))
        .sum()
}

fn charcoal_in(world: &World<'_>, at: Point) -> u64 {
    stock(world, at)
        .into_iter()
        .filter(|&(_, kind, _)| is_charcoal(world, kind))
        .map(|(_, _, n)| u64::from(n))
        .sum()
}

/// The rack holds something that is neither raw food nor fuel.
fn holds_finished(world: &World<'_>, at: Point) -> bool {
    stock(world, at)
        .into_iter()
        .any(|(_, kind, _)| !flagged(world, kind, "SMOKABLE") && !is_charcoal(world, kind))
}

/// What the menu of a smoking rack or a mill shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FoodStation {
    pub mill: bool,
    pub running: bool,
    /// Nothing but fuel is inside.
    pub empty: bool,
    pub free_ml: u64,
    /// Fuel in the rack, and what the food in it needs.
    pub charcoal: u64,
    pub needed: u64,
}

impl World<'_> {
    /// The smoking rack or the mill at `at` within reach of the survivor.
    pub fn food_station(&self, at: Point) -> Option<FoodStation> {
        let (at, device, running) = device_of(self, Worker::Survivor, &Target::Square(at))?;
        let mill = device.mills();
        let empty = !stock(self, at)
            .into_iter()
            .any(|(_, kind, _)| !is_charcoal(self, kind));
        let food = food_ml(self, at);
        Some(FoodStation {
            mill,
            running,
            empty,
            free_ml: match mill {
                true => mill_free(self, at),
                false => limit_ml(device).saturating_sub(food),
            },
            charcoal: charcoal_in(self, at),
            needed: charcoal_for(food),
        })
    }
}

fn finished_first() -> Words {
    Words::new(
        "이미 완성된 물품이 있습니다. 먼저 꺼내세요.",
        "This rack already contains finished items. Remove them first.",
    )
}

fn rack_of(world: &World<'_>, worker: Worker, target: &Target) -> Option<(Point, Device, bool)> {
    device_of(world, worker, target).filter(|(_, device, _)| !device.mills())
}

fn rack(world: &World<'_>, order: &Order) -> Result<(Point, Device, bool), Words> {
    rack_of(world, order.worker, &order.target).ok_or_else(no_device)
}

fn idle_rack(world: &World<'_>, order: &Order) -> Result<(Point, Device), Words> {
    match rack(world, order)? {
        (at, device, false) => Ok((at, device)),
        _ => Err(Words::new(
            "훈연하는 중에는 할 수 없습니다.",
            "Not while it is smoking.",
        )),
    }
}

/// What has to be true before the fire, and the charcoal that it burns.
fn ready(world: &World<'_>, order: &Order) -> Result<(Point, Device, u64), Words> {
    let (at, device) = idle_rack(world, order)?;
    if holds_finished(world, at) {
        return Err(finished_first());
    }
    let food = food_ml(world, at);
    if !stock(world, at)
        .into_iter()
        .any(|(_, kind, _)| flagged(world, kind, "SMOKABLE"))
    {
        return Err(Words::new(
            "훈제 선반이 비어 있습니다.",
            "This rack is empty.",
        ));
    }
    let have = charcoal_in(world, at);
    if have == 0 {
        return Err(Words::new(
            "선반에 목탄이 들어있지 않습니다.",
            "There is no charcoal in the rack.",
        ));
    }
    if food > limit_ml(device) {
        return Err(Words::new(
            "음식이 너무 많아 연기가 돌지 않습니다.",
            "This rack is overloaded with food, and it blocks the flow of smoke.",
        ));
    }
    let need = charcoal_for(food);
    if have < need {
        return Err(Words::new(
            format!("목탄이 {need}개 필요한데 {have}개뿐입니다."),
            format!("You need at least {need} charcoal, and the rack has {have}."),
        ));
    }
    Ok((at, device, need))
}

/// BN `smoker_finalize`: each raw item with a result becomes as many charges
/// of it. The other items stay.
pub(super) fn finish_smoking(world: &mut World<'_>, at: &Point, start: u64, end: u64) {
    for (id, kind, units) in stock(world, *at) {
        if !flagged(world, kind, "SMOKABLE") {
            continue;
        }
        let into = world
            .item_definition(kind)
            .and_then(|def| def.processed.as_ref()?.smoking_result.clone());
        if let Some(into) = into {
            transform(world, *at, id, &into, units, (start, end));
        }
    }
}

pub(in crate::world::settlement) const INSPECT: Job = Job {
    id: "smoker_inspect",
    wave: gates::ITEMS_FERMENTERS_MILL,
    name: ("훈제 선반 살펴보기", "Inspect smoking rack"),
    choices: |world, worker, target| {
        rack_of(world, worker, target).map_or_else(Vec::new, |_| only())
    },
    plan: |world, order| {
        rack(world, order)?;
        moves(0)
    },
    finish: |world, work| said(report(world, square(&work.order)?)),
    check: |_, work| plain(work),
    ..Job::PLAIN
};

pub(in crate::world::settlement) const LOAD: Job = Job {
    id: "smoker_load",
    wave: gates::ITEMS_FERMENTERS_MILL,
    name: ("훈제 선반에 식품 넣기", "Insert food into smoking rack"),
    choices: |world, worker, target| match rack_of(world, worker, target) {
        Some((at, device, false)) => loads(
            world,
            limit_ml(device).saturating_sub(food_ml(world, at)),
            |world, kind| flagged(world, kind, "SMOKABLE"),
        ),
        _ => Vec::new(),
    },
    plan: |world, order| {
        let (at, device) = idle_rack(world, order)?;
        if holds_finished(world, at) {
            return Err(finished_first());
        }
        let free = limit_ml(device).saturating_sub(food_ml(world, at));
        let (kind, _) = load_of(world, order, free)?;
        if !flagged(world, kind, "SMOKABLE") {
            return Err(Words::new("훈연할 수 없습니다.", "That can't be smoked."));
        }
        moves(100)
    },
    finish: |world, work| {
        let (at, device) = idle_rack(world, &work.order)?;
        let free = limit_ml(device).saturating_sub(food_ml(world, at));
        let (kind, amount) = load_of(world, &work.order, free)?;
        put_in(world, at, kind, amount)?;
        loaded(world, kind, amount)
    },
    check: |_, work| check_load(work),
    ..Job::PLAIN
};

pub(in crate::world::settlement) const FUEL: Job = Job {
    id: "smoker_fuel",
    wave: gates::ITEMS_FERMENTERS_MILL,
    name: ("목탄 보충하기", "Reload with charcoal"),
    choices: |world, worker, target| match rack_of(world, worker, target) {
        Some((_, _, false)) => {
            let kind = world.map().catalog().item_kind(CHARCOAL);
            let most = kind.map_or(0, |kind| carried_charges(world, kind));
            vec![Choice {
                pick: CHARCOAL.to_owned(),
                label: None,
                ask: Ask::Amount { most: most.max(1) },
            }]
        }
        _ => Vec::new(),
    },
    plan: |world, order| {
        idle_rack(world, order)?;
        if order.pick != CHARCOAL {
            return Err(no_device());
        }
        load_of(world, order, u64::MAX)?;
        moves(500)
    },
    finish: |world, work| {
        let (at, _) = idle_rack(world, &work.order)?;
        let (kind, amount) = load_of(world, &work.order, u64::MAX)?;
        put_in(world, at, kind, amount)?;
        loaded(world, kind, amount)
    },
    check: |_, work| check_load(work),
    ..Job::PLAIN
};

pub(in crate::world::settlement) const START: Job = Job {
    id: "smoker_start",
    wave: gates::ITEMS_FERMENTERS_MILL,
    name: ("불 붙이고 훈연 시작하기", "Light up and start smoking"),
    choices: |world, worker, target| match rack_of(world, worker, target) {
        Some((_, _, false)) => only(),
        _ => Vec::new(),
    },
    plan: |world, order| {
        ready(world, order)?;
        moves(0)
    },
    finish: |world, work| {
        let (at, device, mut need) = ready(world, &work.order)?;
        if !world.take_fire(1) {
            return said(Words::new(
                "불을 붙일 도구가 없습니다.",
                "You have no fire source.",
            ));
        }
        for (id, kind, units) in stock(world, at) {
            if !is_charcoal(world, kind) || need == 0 {
                continue;
            }
            let burnt = u64::from(units).min(need);
            need -= burnt;
            if burnt == u64::from(units) {
                world.dismiss_item(id);
            } else {
                world.set_pack_charges(id, u16::try_from(u64::from(units) - burnt)?);
            }
        }
        set_furniture(world, at, device.furniture(true));
        world.begin_run(at, device);
        said(Words::new(
            "선반 아래에 조그만 불을 피우자 연기를 내뿜기 시작합니다.",
            "You light a small fire under the rack and it starts to smoke.",
        ))
    },
    check: |_, work| plain(work),
    ..Job::PLAIN
};

pub(in crate::world::settlement) const UNLOAD: Job = Job {
    id: "smoker_unload",
    wave: gates::ITEMS_FERMENTERS_MILL,
    name: (
        "훈제 선반에서 물품 빼내기",
        "Remove items from smoking rack",
    ),
    choices: |world, worker, target| match rack_of(world, worker, target) {
        Some((at, _, false))
            if stock(world, at)
                .into_iter()
                .any(|(_, kind, _)| !is_charcoal(world, kind)) =>
        {
            only()
        }
        _ => Vec::new(),
    },
    plan: |world, order| {
        idle_rack(world, order)?;
        moves(100)
    },
    finish: |world, work| {
        let (at, _) = idle_rack(world, &work.order)?;
        take_out(world, at, |world, kind| !is_charcoal(world, kind));
        said(Words::new(
            "훈제 선반에서 꺼냈습니다.",
            "You remove the items from the rack.",
        ))
    },
    check: |_, work| plain(work),
    ..Job::PLAIN
};

pub(in crate::world::settlement) const RAKE: Job = Job {
    id: "smoker_rake",
    wave: gates::ITEMS_FERMENTERS_MILL,
    name: ("훈제 선반에서 목탄 꺼내기", "Rake out charcoal"),
    choices: |world, worker, target| match rack_of(world, worker, target) {
        Some((at, _, _)) if charcoal_in(world, at) > 0 => only(),
        _ => Vec::new(),
    },
    plan: |world, order| {
        rack(world, order)?;
        moves(100)
    },
    finish: |world, work| {
        let (at, _, _) = rack(world, &work.order)?;
        take_out(world, at, is_charcoal);
        let kind = world.map().catalog().item_kind(CHARCOAL);
        let name = kind.map_or_else(String::new, |kind| name(world, kind));
        said(Words::new(
            format!("{name}을(를) 꺼냈습니다."),
            format!("You remove the {name} from the rack."),
        ))
    },
    check: |_, work| plain(work),
    ..Job::PLAIN
};

pub(in crate::world::settlement) const QUENCH: Job = Job {
    id: "smoker_quench",
    wave: gates::ITEMS_FERMENTERS_MILL,
    name: ("목탄에 붙은 불 끄기", "Quench burning charcoal"),
    choices: |world, worker, target| match rack_of(world, worker, target) {
        Some((_, _, true)) => only(),
        _ => Vec::new(),
    },
    plan: |world, order| match rack(world, order)? {
        (_, _, true) => moves(0),
        _ => Err(no_device()),
    },
    finish: |world, work| {
        let (at, device, _) = rack(world, &work.order)?;
        set_furniture(world, at, device.furniture(false));
        world.end_run(at);
        said(Words::new(
            "훈연을 멈췄습니다.",
            "You stop the smoking process.",
        ))
    },
    check: |_, work| {
        anyhow::ensure!(work.order.answer == Answer::None, "answer to a question");
        plain(work)
    },
    ..Job::PLAIN
};

#[cfg(test)]
mod tests {
    use super::super::mill::set_furniture;
    use super::super::mill::tests::{act, charges, give, hours, yard, AT};
    use crate::Wave;

    /// What: a rack keeps BN's charcoal and food limits and makes smoked food
    /// after six hours, also over a save. Why: acceptance of the package.
    /// How: load meat and fuel through the jobs, then fire it with a lighter.
    #[test]
    fn smoker_keeps_its_limits_and_smokes_after_six_hours() {
        for (furniture, most) in [("f_smoking_rack", 80), ("f_metal_smoking_rack", 60)] {
            let mut w = yard(furniture, Wave::CURRENT);
            give(&mut w, "meat", 100);
            assert!(act(&mut w, "smoker_load", "meat", most + 1).starts_with("refused"));
            act(&mut w, "smoker_load", "meat", most);
            assert_eq!(u64::from(charges(&w, AT, "meat")), most);
            assert!(act(&mut w, "smoker_start", "", 0).contains("no charcoal"));
        }

        let mut w = yard("", Wave::CURRENT);
        let mut fresh = w.clone();
        set_furniture(&mut w, AT, "f_smoking_rack");
        // BN sets a starting charge before the first turn alone.
        let lighter = w
            .give_starting_item(w.map().catalog().item_kind("lighter").unwrap())
            .unwrap();
        w.set_initial_charge(lighter, 20).unwrap();
        give(&mut w, "meat", 4);
        give(&mut w, "charcoal", 150);
        act(&mut w, "smoker_load", "meat", 4);
        act(&mut w, "smoker_fuel", "charcoal", 99);
        assert!(act(&mut w, "smoker_start", "", 0).contains("at least 100"));
        act(&mut w, "smoker_fuel", "charcoal", 31);
        assert_eq!(charges(&w, AT, "charcoal"), 130);
        let mut dark = w.clone();
        dark.dismiss_item(lighter);
        assert!(act(&mut dark, "smoker_start", "", 0).contains("fire source"));
        act(&mut w, "smoker_start", "", 0);
        assert_eq!(charges(&w, AT, "charcoal"), 30);
        assert!(act(&mut w, "smoker_load", "meat", 1).starts_with("refused"));

        hours(&mut w, 1);
        let saved = w.snapshot().unwrap();
        fresh
            .restore_snapshot(&saved, |_| anyhow::bail!("no zone"))
            .unwrap();
        hours(&mut fresh, 4);
        assert_eq!(charges(&fresh, AT, "meat_smoked"), 0);
        hours(&mut fresh, 1);
        assert_eq!(charges(&fresh, AT, "meat_smoked"), 4);
        assert_eq!(charges(&fresh, AT, "meat"), 0);
        assert!(fresh.features.mill_smoker.is_none());

        // Smoked meat is SMOKABLE again for BN. Anything else blocks the fire.
        let rock = fresh.map().catalog().item_kind("rock").unwrap();
        fresh.insert_items(rock, 1, Some(AT)).unwrap();
        assert!(act(&mut fresh, "smoker_start", "", 0).contains("finished"));
        act(&mut fresh, "smoker_unload", "", 0);
        act(&mut fresh, "smoker_rake", "", 0);
        let feet = fresh.player();
        assert_eq!(charges(&fresh, feet, "meat_smoked"), 4);
        assert_eq!(charges(&fresh, feet, "charcoal"), 30);
    }
}
