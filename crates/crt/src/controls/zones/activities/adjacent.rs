//! Fertilizing and vehicle work have single-target rules. Restrict them to
//! reachable squares in the player's designated zones and pay the normal cost.
use super::*;
use crt_core::{vehicles::VehicleWork, Direction, Point, YOUR_FOLLOWERS};

fn marked(world: &World, at: Point, zone: &str) -> bool {
    world.can_pick_up_at(at)
        && (!world.senses_enabled() || world.can_see(at))
        && world.zone_square(at).is_some_and(|square| {
            world.has_loot_zone(zone, &square, YOUR_FOLLOWERS)
                && !world.has_loot_zone("LOOT_IGNORE", &square, YOUR_FOLLOWERS)
        })
}

pub(super) fn fertilize(world: &World) -> Result<Task, Words> {
    let fertilizer = world
        .instances()
        .filter(|it| it.position.is_none())
        .any(|it| {
            let kind = world.contents(it.id).map_or(it.kind, |stack| stack.kind);
            world
                .item_definition(kind)
                .is_some_and(|def| def.flags.contains("FERTILIZER"))
        });
    if !fertilizer {
        return Err(Words::new(
            "비료가 없습니다.",
            "You don't have any fertilizer.",
        ));
    }
    let here = world.player();
    let plots = std::iter::once(here)
        .chain(
            Direction::ALL
                .into_iter()
                .filter_map(|dir| here.neighbor(dir)),
        )
        .filter(|&at| marked(world, at, "FARM_PLOT"));
    let mut reason = Words::new(
        "손이 닿는 밭에 자라는 작물이 없습니다.",
        "There is no growing plant in a plot within reach.",
    );
    for at in plots {
        for offer in world
            .work_offers(Worker::Survivor, &Target::Square(at))
            .into_iter()
            .filter(|offer| offer.job.id == "crop_fertilize")
        {
            match offer.plan {
                Ok(_) => {
                    return Ok(Task::Work {
                        job: offer.job.id,
                        order: offer.order,
                        ask: offer.ask,
                        note: offer.label,
                    })
                }
                Err(why) => reason = why,
            }
        }
    }
    Err(reason)
}

pub(super) fn vehicle(world: &World, activity: &Activity) -> Result<Task, Words> {
    let repair = matches!(activity.action, Action::Repair);
    let mut parts = Vec::new();
    let catalog = world.map().catalog().vehicle_catalog().ok();
    for vehicle in world.vehicles().filter(|v| {
        v.zone == world.active_zone() && v.speed == 0 && world.vehicle_claimant(v.id).is_none()
    }) {
        for (index, part) in vehicle.parts.iter().enumerate().rev() {
            let Some(at) = vehicle.position(part.offset) else {
                continue;
            };
            if !marked(world, at, activity.zone) {
                continue;
            }
            let Some(def) = catalog.and_then(|c| c.parts().get(&part.part)) else {
                continue;
            };
            let key = if repair { "repair" } else { "removal" };
            if def.requirements.get(key).is_some_and(|v| v.is_object())
                && (!repair || part.hp < def.durability)
            {
                parts.push((vehicle.id, index));
            }
        }
    }
    if parts.is_empty() {
        return Err(Words::new(
            "영역 안에 작업할 수 있는 차량 부품이 닿는 거리에 없습니다.",
            "No suitable vehicle part is within reach in this zone.",
        ));
    }
    Ok(Task::Vehicle { repair, parts })
}

pub(super) fn work_on_vehicle(
    game: &mut Session,
    repair: bool,
    parts: Vec<(u32, usize)>,
) -> Result<()> {
    let recipes = game.mission.recipes().context("missing recipes")?;
    let skills = &game.mission.training().context("missing skills")?.skills;
    // vehicle_work validates tools, skills, supports and materials before
    // committing. Stop after the first success, as part indices may shift.
    let mut next = game.mission.world.clone();
    for (id, index) in parts {
        let work = if repair {
            VehicleWork::Repair(index)
        } else {
            VehicleWork::Remove(index)
        };
        if next.vehicle_work(id, work, recipes, skills).is_ok() {
            game.mission.world = next;
            let (ko, en) = if repair {
                ("차량 부품을 수리했습니다.", "You repaired a vehicle part.")
            } else {
                ("차량 부품을 떼어 냈습니다.", "You removed a vehicle part.")
            };
            game.tell(Message::new(Tone::Good, ko, en));
            return Ok(());
        }
    }
    Err(refused(&Words::new(
        "차량 작업에 실패했습니다. 시동, 도구, 기술과 재료를 확인하세요.",
        "Vehicle work failed. Check the engine, tools, skills and materials.",
    )))
}
