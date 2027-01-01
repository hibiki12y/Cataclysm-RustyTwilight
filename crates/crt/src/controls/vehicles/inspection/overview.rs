//! The middle pane lists the actual mounted equipment and its current use.
//! The lower instruments describe the whole vehicle, including upper decks.
use super::*;
use crt_core::vehicles::{PropulsionMode, VehicleOverview};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(super) struct Group {
    pub(super) heading: String,
    pub(super) lines: Vec<String>,
}

fn fuel_name<'a>(world: &'a World, lang: Language, id: &'a str) -> &'a str {
    match id {
        "muscle" => lang.text("근력", "muscle"),
        "wind" => lang.text("바람", "wind"),
        "animal" => lang.text("동물", "animal"),
        _ => lang.item_name_by_id(world.map().catalog(), id),
    }
}

pub(super) fn groups(
    world: &World,
    v: &Vehicle,
    ov: &VehicleOverview,
    lang: Language,
) -> Vec<Group> {
    let tr = |ko, en| lang.text(ko, en);
    let mut groups = Vec::new();
    let mut add = |heading: String, lines: Vec<String>| {
        if !lines.is_empty() {
            groups.push(Group { heading, lines });
        }
    };
    let stats = &ov.performance;
    let engines = ov
        .engines
        .iter()
        .zip(world.vehicle_engines(v.id))
        .map(|((part, watts, working, fuel), engine)| {
            let name = lang.vehicle_part_name(world, part);
            let enabled = if !working {
                tr("고장", "broken")
            } else if engine.enabled {
                tr("사용", "enabled")
            } else {
                tr("미사용", "disabled")
            };
            let fuel = fuel
                .as_deref()
                .map(|id| fuel_name(world, lang, id))
                .unwrap_or("—");
            format!(
                "{name} · {:.1} kW · {fuel} · {enabled}",
                f64::from(*watts) / 1000.0
            )
        })
        .collect();
    add(
        format!(
            "{} {} {:.1} kW · {} {:.1} kW",
            tr("엔진:", "Engines:"),
            tr("안전", "Safe"),
            stats.safe_watts as f64 / 1000.0,
            tr("최대", "Max"),
            stats.max_watts as f64 / 1000.0
        ),
        engines,
    );
    let mut tanks = Vec::new();
    let mut batteries = Vec::new();
    let mut seats = Vec::new();
    let mut turrets = Vec::new();
    let items = world.map().catalog();
    let Ok(data) = items.vehicle_catalog() else {
        return groups;
    };
    for deck in world.decks(v.id) {
        for (index, part) in deck.parts.iter().enumerate() {
            let Some(def) = data.parts().get(&part.part) else {
                continue;
            };
            let name = || lang.vehicle_part_name(world, &part.part);
            if def.flags.contains("FLUIDTANK")
                || def.flags.contains("REACTOR")
                || part.fuel.is_some()
            {
                let contents = match part.fuel.as_deref().filter(|_| part.charges > 0) {
                    Some(id) => {
                        let fuel = fuel_name(world, lang, id);
                        match items
                            .item_definition(id)
                            .filter(|it| it.liquid && it.stack_size > 0)
                        {
                            Some(it) => {
                                let ml = f64::from(part.charges) * it.volume_ml as f64
                                    / f64::from(it.stack_size);
                                format!("{fuel} · {:.2} L", ml / 1000.0)
                            }
                            None => format!("{fuel} ×{}", part.charges),
                        }
                    }
                    None => tr("비어 있음", "empty").to_owned(),
                };
                tanks.push(format!("{} · {contents}", name()));
            }
            if let Some(cell) = items.item_definition(&def.item).and_then(|it| it.battery) {
                let health = 100 * u32::from(part.hp) / u32::from(def.durability.max(1));
                batteries.push(format!(
                    "{} · {} kJ · {} {health}%",
                    name(),
                    cell.capacity,
                    tr("내구도", "Durability")
                ));
            }
            if def.flags.contains("SEAT") {
                let [x, y] = part.offset;
                let who = if part.hp == 0 {
                    tr("고장", "broken")
                } else if let Some(n) = world.seat_crew(deck.id, index) {
                    lang.resident_name(world, &n.name)
                } else if world.boarded_vehicle().is_some_and(|b| b.id == deck.id)
                    && deck.position(part.offset) == Some(world.player())
                {
                    tr("나", "you")
                } else {
                    tr("지정 없음", "unassigned")
                };
                seats.push(format!("{} ({y:+},{:+}) · {who}", name(), -i32::from(x)));
            }
        }
        for turret in world
            .vehicle_turrets(deck.id)
            .into_iter()
            .filter_map(|t| world.turret(t))
        {
            let gun = lang.item_name_of(world, turret.gun);
            let ammo = turret
                .ammo
                .or_else(|| turret.liquids.first().copied())
                .map_or(tr("비어 있음", "empty"), |kind| {
                    lang.item_name_of(world, kind)
                });
            turrets.push(format!("{gun} · {ammo} ×{}", turret.rounds));
        }
    }
    add(tr("저장 탱크", "Tanks").into(), tanks);
    // The simulation pools charge across cells. A part's remaining HP
    // describes only its condition, even with a single installed battery.
    let mut power = format!(
        "{} {:+} W",
        tr("배터리:", "Batteries:"),
        stats.battery_watts
    );
    if let Some(total) = world.vehicle_capacity(v.id).filter(|&n| n > 0) {
        let percent = 100 * world.vehicle_charge(v.id) / total;
        power.push_str(&format!(" · {} {percent}%", tr("충전량", "Charge")));
    }
    add(power, batteries);
    add(
        tr("포탑 · 탄약 및 수량", "Turrets · Ammo and quantity").into(),
        turrets,
    );
    add(tr("좌석 · 승무원", "Seats · Crew").into(), seats);
    groups
}

pub(super) fn instruments(
    world: &World,
    v: &Vehicle,
    ov: &VehicleOverview,
    lang: Language,
    summary: &mut Vec<String>,
) {
    let tr = |ko, en| lang.text(ko, en);
    let stats = &ov.performance;
    let kmh = |cms: u32| (f64::from(cms) * 0.036).round();
    let ground = world.vehicle_propulsion_mode(v.base()) != Some(PropulsionMode::Boat);
    let airborne = world
        .flight_sheet(v.base())
        .is_some_and(|sheet| sheet.flying);
    if ground && !airborne {
        summary.push(format!(
            "{} {}/{} km/h",
            tr("안전/최고 속도:", "Safe/Top Speed:"),
            kmh(stats.safe_speed),
            kmh(stats.top_speed)
        ));
        summary.push(format!(
            "{} {} km/h/s",
            tr("가속도:", "Acceleration:"),
            kmh(stats.acceleration)
        ));
    }
    if let Some((drag, safe, top, acceleration)) = stats.water.filter(|_| !airborne) {
        summary.push(format!(
            "{} {}/{} km/h",
            tr("수상 안전/최고 속도:", "Water Safe/Top Speed:"),
            kmh(safe),
            kmh(top)
        ));
        summary.push(format!(
            "{} {} km/h/s",
            tr("수상 가속도:", "Water Acceleration:"),
            kmh(acceleration)
        ));
        summary.push(format!("{} {drag:.2}", tr("물 저항:", "Water drag:")));
    }
    summary.push(format!(
        "{} {:.2}",
        tr("공기 저항:", "Air drag:"),
        stats.air_drag
    ));
    if ground {
        summary.push(format!(
            "{} {:.2}",
            tr("구름 저항:", "Rolling drag:"),
            stats.rolling_drag
        ));
    }
    summary.push(format!(
        "{} {}",
        tr("정지 저항:", "Static drag:"),
        stats.static_drag
    ));
    summary.push(format!(
        "{} {}%",
        tr("비포장 성능:", "Offroad:"),
        stats.offroad
    ));
    let status = match stats.damage_percent {
        0 if ov.most_damaged.is_none() => tr("완벽함", "perfect"),
        0..=4 => tr("거의 새것", "like new"),
        5..=32 => tr("찌그러짐", "dented"),
        33..=65 => tr("많이 손상됨", "battered"),
        66..=99 => tr("대파됨", "wrecked"),
        _ => tr("파괴됨", "destroyed"),
    };
    summary.push(format!("{} {status}", tr("상태:", "Status:")));
    for (id, (left, total)) in &stats.fuel {
        let name = fuel_name(world, lang, id);
        let percent = left * 100 / total;
        summary.push(format!("{} {name} {percent}%", tr("연료:", "Fuel:")));
    }
}
