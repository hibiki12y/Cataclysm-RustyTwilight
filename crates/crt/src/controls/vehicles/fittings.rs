//! Rows of the device list for the parts that a survivor works by hand: the
//! heater, cooler and camera switches, farming attachments, the bike rack, the
//! harness, the animal carrier (numbers 81-85) and faulty engines (90-98).

use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    vehicles::{Fitting, FittingKind, FittingRefusal, Vehicle, ENGINE_FAULTS},
    work::{Order, Target, Words, Worker},
    CarrierDenial,
};

use super::{Deed, Device, DeviceRow, Step};
use crate::{
    controls::panels::Said,
    messages::Message,
    mission::Mission,
    view::{marks::Tone, Language},
};

/// The fittings that one device lists: 81 switches comfort parts, 82 farming
/// attachments, 83 the rack, 84 the harness and 85 the carrier.
fn listed(device: u8, kind: FittingKind) -> bool {
    use FittingKind::*;
    match device {
        81 => matches!(kind, Heater | Cooler | Camera),
        82 => matches!(kind, Plow | Planter | Reaper | Scoop),
        83 => kind == BikeRack,
        84 => kind == Harness,
        _ => kind == Carrier,
    }
}

fn mounts<const N: u8>(game: &Mission, v: &Vehicle) -> Vec<Option<usize>> {
    game.world
        .vehicle_fittings(v.id)
        .into_iter()
        .filter(|f| listed(N, f.kind))
        .map(|f| Some(f.part))
        .collect()
}

fn found(game: &Mission, vehicle: u32, part: Option<usize>, device: u8) -> Option<Fitting> {
    game.world
        .vehicle_fittings(vehicle)
        .into_iter()
        .find(|f| Some(f.part) == part && listed(device, f.kind))
}

fn held_animal_name(
    game: &Mission,
    vehicle: u32,
    kind: FittingKind,
    part: usize,
    lang: Language,
    fallback: String,
) -> String {
    let monster = match kind {
        FittingKind::Harness => game.world.harnessed_animal(vehicle, part).and_then(|slot| {
            game.world
                .monsters()
                .iter()
                .find(|m| m.spawn_index() == slot)
        }),
        FittingKind::Carrier => game.world.vehicle_animal(vehicle, part),
        _ => None,
    };
    monster.map_or(fallback, |m| lang.creature_name(&game.world, m).to_owned())
}

fn row<const N: u8>(game: &Mission, v: &Vehicle, part: Option<usize>, lang: Language) -> DeviceRow {
    use FittingKind::*;
    let tr = |ko: &'static str, en: &'static str| lang.text(ko, en).to_owned();
    let Some(f) = found(game, v.id, part, N) else {
        return DeviceRow {
            name: tr("장비", "Fitting"),
            state: tr("없음", "none"),
            detail: String::new(),
            enabled: false,
        };
    };
    let (ko, en) = match f.kind {
        Heater => ("난방기", "Space heater"),
        Cooler => ("냉방기", "Cooler"),
        Camera => ("카메라", "Camera system"),
        Plow => ("쟁기", "Plow"),
        Planter => ("파종기", "Planter"),
        Reaper => ("수확기", "Reaper"),
        Scoop => ("청소 흡입구", "Scoop"),
        BikeRack => ("자전거 거치대", "Bike rack"),
        Harness => ("마구", "Harness"),
        Carrier => ("동물 운반장", "Animal carrier"),
    };
    let (state, detail) = match (f.kind, f.holds) {
        (BikeRack, Some(held)) => (held, tr("실은 차량을 내립니다", "Unloads the vehicle")),
        (BikeRack, None) => (
            tr("비어있음", "empty"),
            tr(
                "옆의 좁은 탈것을 싣습니다",
                "Loads a narrow vehicle beside it",
            ),
        ),
        (Harness, Some(held)) => (
            held_animal_name(game, v.id, f.kind, f.part, lang, held),
            tr("마구를 풉니다", "Unharnesses the animal"),
        ),
        (Harness, None) => (
            tr("비어있음", "empty"),
            tr(
                "옆의 길든 동물을 고릅니다",
                "Choose a tame animal beside you",
            ),
        ),
        (Carrier, Some(held)) => (
            held_animal_name(game, v.id, f.kind, f.part, lang, held),
            tr("풀어 줄 칸을 고릅니다", "Choose where to release"),
        ),
        (Carrier, None) => (
            tr("비어있음", "empty"),
            tr("옆의 동물을 고릅니다", "Choose a creature beside you"),
        ),
        _ if f.on => (tr("켜짐", "on"), String::new()),
        _ => (tr("꺼짐", "off"), String::new()),
    };
    DeviceRow {
        name: lang.text(ko, en).to_owned(),
        state,
        detail,
        enabled: true,
    }
}

fn warn(ko: impl Into<String>, en: impl Into<String>) -> anyhow::Error {
    let (ko, en) = (ko.into(), en.into());
    Said(Message::new(Tone::Warn, &ko, &en)).into()
}

/// Show the reason that the rules give.
pub(super) fn said<T>(result: Result<T>) -> Result<T> {
    result.map_err(|error| match error.downcast_ref::<FittingRefusal>() {
        Some(FittingRefusal(words)) => warn(words.ko.as_str(), words.en.as_str()),
        None => error,
    })
}

fn carrier_refusal(why: CarrierDenial) -> anyhow::Error {
    let (ko, en) = match why {
        CarrierDenial::Mounted => ("탈것에 탄 채로는 할 수 없습니다.", "You are mounted."),
        CarrierDenial::TooBig => ("너무 커서 넣을 수 없습니다.", "The creature is too big."),
        CarrierDenial::Bound => ("묶인 동물은 넣을 수 없습니다.", "The creature is bound."),
        CarrierDenial::NoRoom => (
            "풀어 줄 빈칸이 없습니다.",
            "There is no room to release it.",
        ),
        CarrierDenial::Conjured => ("소환된 것은 담을 수 없습니다.", "Conjured things stay out."),
        _ => (
            "옆에 담을 동물이 없습니다.",
            "There is no creature beside you.",
        ),
    };
    warn(ko, en)
}

fn act<const N: u8>(
    game: &mut Mission,
    vehicle: u32,
    part: Option<usize>,
    deed: &Deed,
) -> Result<Step> {
    let f = found(game, vehicle, part, N).context("this fitting is gone")?;
    let from = game.world.player();
    let world = &mut game.world;
    match (f.kind, deed) {
        (FittingKind::BikeRack, Deed::Act('.')) => {
            said(world.use_bike_rack(vehicle, f.part))?;
        }
        (FittingKind::Harness, Deed::Act('.')) if f.holds.is_some() => {
            said(world.unharness_animal(vehicle, f.part))?;
        }
        (FittingKind::Harness, Deed::Act('.')) => return Ok(Step::Square { from }),
        (FittingKind::Harness, Deed::Square(at)) => {
            let animal = world.monsters().iter().find(|m| m.position == *at);
            let Some(slot) = animal.map(|m| m.spawn_index()) else {
                return Err(warn("해당 위치에 대상이 없습니다.", "No creature there."));
            };
            said(world.harness_animal(vehicle, f.part, slot))?;
        }
        (FittingKind::Carrier, Deed::Act('.')) => {
            world
                .vehicle_carrier_targets(vehicle, f.part)
                .map_err(carrier_refusal)?;
            return Ok(Step::Square { from });
        }
        (FittingKind::Carrier, Deed::Square(at)) => {
            let targets = world
                .vehicle_carrier_targets(vehicle, f.part)
                .map_err(carrier_refusal)?;
            if !targets.iter().any(|t| t.at == *at) {
                return Err(warn("그 칸에는 할 수 없습니다.", "Not on that square."));
            }
            said(world.use_vehicle_carrier(vehicle, f.part, *at))?;
        }
        (FittingKind::Heater | FittingKind::Cooler | FittingKind::Camera, Deed::Act('.')) => {
            said(world.toggle_vehicle_comfort(vehicle, f.part))?;
        }
        (
            FittingKind::Plow | FittingKind::Planter | FittingKind::Reaper | FittingKind::Scoop,
            Deed::Act('.'),
        ) => {
            said(world.toggle_vehicle_farming(vehicle, f.part))?;
        }
        _ => bail!("no such action"),
    }
    Ok(Step::Changed)
}

/// BN veh_interact `w`: which ally sits where.
pub(super) const CREW: Device = Device {
    number: 86,
    moving: false,
    mounts: |game, v| {
        let seats = game.world.crew_seats(v.id);
        seats.into_iter().map(Some).collect()
    },
    row: |game, v, part, lang| {
        let held = part.and_then(|part| game.world.seat_crew(v.id, part));
        DeviceRow {
            name: lang.text("승무원 자리", "Crew seat").to_owned(),
            state: held.map_or_else(
                || lang.text("지정 없음", "nobody").to_owned(),
                |n| lang.resident_name(&game.world, &n.name).to_owned(),
            ),
            detail: lang
                .text("누를 때마다 다음 동료를 고릅니다", "Picks the next ally")
                .to_owned(),
            enabled: true,
        }
    },
    act: |game, vehicle, part, deed| {
        if !matches!(deed, Deed::Act('.')) {
            bail!("no such action");
        }
        let part = part.context("a seat is a part")?;
        game.world.assign_next_crew(vehicle, part)?;
        Ok(Step::Changed)
    },
};

/// The words for a catch that failed: the turn passed and the carrier stayed
/// as it was.
pub(super) fn missed(device: u8, deed: &Deed, unchanged: bool) -> Option<Message> {
    let failed = device == CARRIER.number && matches!(deed, Deed::Square(_)) && unchanged;
    failed.then(|| {
        Message::new(
            Tone::Warn,
            "동물이 운반장을 피했습니다.",
            "The creature avoids the carrier.",
        )
    })
}

const fn fitting<const N: u8>(moving: bool) -> Device {
    Device {
        number: N,
        moving,
        mounts: mounts::<N>,
        row: row::<N>,
        act: act::<N>,
    }
}

pub(super) const COMFORT: Device = fitting::<81>(true);
pub(super) const FARMING: Device = fitting::<82>(true);
pub(super) const BIKE_RACK: Device = fitting::<83>(false);
pub(super) const HARNESS: Device = fitting::<84>(false);
pub(super) const CARRIER: Device = fitting::<85>(false);

/// The job of `crt_core` that mends an engine fault.
const MEND: &str = "mend_vehicle_fault";

/// Device ids 90 through 98 are the nine engine faults, not reactor fuel.
pub(super) fn is_fault(device: u8) -> bool {
    (90..90 + ENGINE_FAULTS.len() as u8).contains(&device)
}

fn faulty<const N: usize>(game: &Mission, v: &Vehicle) -> Vec<Option<usize>> {
    let fault = ENGINE_FAULTS[N].id;
    (0..v.parts.len())
        .filter(|&i| {
            game.world
                .vehicle_part_faults(v.id, i)
                .is_some_and(|f| f.contains(fault))
        })
        .map(Some)
        .collect()
}

fn fault_row<const N: usize>(
    game: &Mission,
    _: &Vehicle,
    _: Option<usize>,
    lang: Language,
) -> DeviceRow {
    let fault = &ENGINE_FAULTS[N];
    let need = fault
        .components
        .first()
        .and_then(|&id| game.world.map().catalog().item_kind(id))
        .map(|kind| crate::view::turret_name(lang, game, kind));
    let tool = match fault.quality {
        "SCREW" => lang.text("스크류드라이버", "screwdriver"),
        "SCREW_FINE" => lang.text("정밀 드라이버", "fine screwdriver"),
        "WRENCH" => lang.text("렌치", "wrench"),
        _ => lang.text("정밀 렌치", "fine wrench"),
    };
    let skills: Vec<String> = fault
        .skills
        .iter()
        .map(|&(skill, level)| {
            let ko = if skill == "electronics" {
                "전자공학"
            } else {
                "기계공학"
            };
            format!("{} {level}", lang.text(ko, skill))
        })
        .collect();
    let mut needs = vec![tool.to_owned()];
    needs.extend(need);
    needs.extend(skills);
    DeviceRow {
        name: lang.text(fault.name_ko, fault.name_en).to_owned(),
        state: format!("{}{}", fault.time_seconds / 60, lang.text("분", " min")),
        detail: needs.join(", "),
        enabled: true,
    }
}

fn mend<const N: usize>(
    game: &mut Mission,
    vehicle: u32,
    part: Option<usize>,
    deed: &Deed,
) -> Result<Step> {
    if !matches!(deed, Deed::Act('.')) {
        bail!("no such action");
    }
    let part = part.context("an engine is a part")?;
    let v = game.world.vehicle(vehicle).context("unknown vehicle")?;
    let at = v.parts.get(part).and_then(|p| v.position(p.offset));
    let order = Order {
        worker: Worker::Survivor,
        target: Target::Square(at.context("no such engine")?),
        pick: ENGINE_FAULTS[N].id.into(),
        tool: None,
        answer: Default::default(),
    };
    // BN's activity: danger stops it, and the same row goes on with the rest.
    let report = game
        .world
        .start_work(MEND, order, u32::MAX)
        .map_err(|error| match error.downcast_ref::<Words>() {
            Some(words) => warn(words.ko.as_str(), words.en.as_str()),
            None => error,
        })?;
    ensure!(report.moves > 0, "the work did not start");
    Ok(Step::Changed)
}

/// The words for a mend that a disturbance stopped.
pub(super) fn paused_mend(game: &Mission, device: u8) -> Option<Message> {
    let paused = game.world.current_work().is_some_and(|w| w.job == MEND);
    (is_fault(device) && paused).then(|| {
        Message::new(
            Tone::Warn,
            "수리가 중단되었습니다. 다시 고르면 이어 합니다.",
            "Mending interrupted. Choose it again.",
        )
    })
}

const fn fault<const N: usize>() -> Device {
    Device {
        number: 90 + N as u8,
        moving: false,
        mounts: faulty::<N>,
        row: fault_row::<N>,
        act: mend::<N>,
    }
}

pub(super) const BELT: Device = fault::<0>();
pub(super) const GLOW_PLUG: Device = fault::<1>();
pub(super) const IMMOBILISER: Device = fault::<2>();
pub(super) const DIESEL_PUMP: Device = fault::<3>();
pub(super) const AIR_FILTER: Device = fault::<4>();
pub(super) const FUEL_FILTER: Device = fault::<5>();
pub(super) const FUEL_PUMP: Device = fault::<6>();
pub(super) const WATER_PUMP: Device = fault::<7>();
pub(super) const STARTER: Device = fault::<8>();

#[cfg(test)]
mod tests;
