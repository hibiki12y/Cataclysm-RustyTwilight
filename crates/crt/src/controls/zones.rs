//! The zone manager. Its rows are the zones of the player, in the order that
//! decides between two zones on one square, and one row for each kind that a
//! new zone can have. A change counts at once and takes no time.
mod activities;
mod manager;

pub(crate) use activities::ACTIVITIES;
pub(crate) use manager::ZoneView;

use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    work::{Order, Target, Words, WorkEnd, Worker},
    BlueprintLayout, LootZone, ZoneOptions, ZONE_FILTER_LIMIT, ZONE_NAME_LIMIT,
};

use super::{
    panels::{Deed, Step},
    PanelDef, Session,
};
use crate::{
    messages::Message,
    view::{
        marks::Tone,
        zones::{choices, content, data, kinds, matching, CATEGORY, ID, KIND, PLAN, SEED, SORT},
        Language,
    },
};

const NAME: &str = "name";
const FILTER: &str = "filter";

pub(crate) const PANEL: PanelDef = PanelDef {
    id: ID,
    key: Some(')'),
    label: ("구역 관리자", "Zone manager"),
    available: |game| {
        let world = &game.mission.world;
        world.in_wave(2)
            && !game.mission.phase.finished()
            && world.map().catalog().source().is_some()
    },
    open: |_| Step::Free,
    content,
    choose,
};

/// Ask for one of the choices. Typing starts with an empty text.
fn ask(field: &'static str, ko: &'static str, en: &'static str) -> Step {
    Step::Text {
        field,
        label: (ko, en),
        text: String::new(),
        limit: 128,
    }
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    // Sorting works on every unsorted zone, so no row stands for it.
    if *deed == Deed::Act(SORT) {
        return sort(game);
    }
    let zone = game.mission.world.loot_zone(row);
    let Some(zone) = zone.filter(|zone| zone.yours()).cloned() else {
        return create(game, row, deed);
    };
    match deed {
        Deed::Act(key) => act(game, &zone, *key),
        Deed::Area(from, to) => {
            game.mission.world.place_loot_zone(row, *from, *to)?;
            Ok(report(game, row, "구역 옮김", "Zone moved"))
        }
        Deed::Text { field, text } => answer(game, &zone, field, text),
        Deed::Square(from) if game.mission.scenario_world() => {
            manager::move_zone(game, &zone, *from)
        }
        Deed::Square(_) => bail!("a zone needs two corners"),
    }
}

/// Sort until it is done or something stops it. A paused job goes on.
fn sort(game: &mut Session) -> Result<Step> {
    let look = super::rest::Look::new(&game.mission.world);
    let world = &mut game.mission.world;
    let order = Order {
        worker: Worker::Survivor,
        target: Target::Here,
        pick: String::new(),
        tool: None,
        answer: Default::default(),
    };
    let report = world.start_work("sort_loot", order, u32::MAX)?;
    let mut said = report.said;
    let disturbed = report.end == WorkEnd::Disturbed;
    match report.end {
        WorkEnd::Disturbed => said.push(Words::new(
            "방해를 받아 정리를 멈췄습니다.",
            "Something interrupts your sorting.",
        )),
        WorkEnd::Stopped(why) => said.push(why),
        WorkEnd::Finished | WorkEnd::Spent => {}
    }
    let join = |text: fn(&Words) -> &str| said.iter().map(text).collect::<Vec<_>>().join(" ");
    let (ko, en) = (join(|w| &w.ko), join(|w| &w.en));
    game.tell(Message::new(Tone::Good, &ko, &en));
    if disturbed {
        game.ask_about(&look, super::interrupt::Task::Job);
    }
    Ok(Step::Changed)
}

/// The row of a kind has the id that its zone will get.
fn create(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let world = &game.mission.world;
    let data = data(game).context("no zone data")?;
    let mut kinds = kinds(data).into_iter();
    let kind = kinds.find(|kind| world.next_loot_zone(&kind.id) == row);
    let kind = kind.context("no such zone")?.id.clone();
    match deed {
        Deed::Act('e') if game.mission.scenario_world() => Ok(manager::name()),
        Deed::Text { field, text } if field == manager::CREATE && game.mission.scenario_world() => {
            manager::named_zone(game, &kind, text)
        }
        Deed::Act('.') => Ok(Step::Area {
            from: world.player(),
        }),
        Deed::Area(from, to) => {
            let world = &mut game.mission.world;
            let id = world.add_loot_zone(&kind, *from, *to)?;
            Ok(report(game, id, "새 구역", "New zone"))
        }
        _ => bail!("choose the squares of the new zone first"),
    }
}

fn act(game: &mut Session, zone: &LootZone, key: char) -> Result<Step> {
    let id = zone.id();
    let scenario = game.mission.scenario_world();
    let world = &mut game.mission.world;
    Ok(match key {
        'm' if scenario => Step::Square {
            from: world
                .loot_zone_area(zone)
                .map_or(world.player(), |[at, _]| at),
        },
        '.' => {
            let area = world.loot_zone_area(zone);
            let from = area.map_or(world.player(), |[corner, _]| corner);
            Step::Area { from }
        }
        'e' => Step::Text {
            field: NAME,
            label: ("구역 이름", "Zone name"),
            text: zone.name().to_owned(),
            limit: ZONE_NAME_LIMIT,
        },
        't' => ask(KIND, "구역 종류", "Kind of zone"),
        'o' => match zone.options() {
            ZoneOptions::None => bail!("this kind of zone has no options"),
            ZoneOptions::Filter(text) => Step::Text {
                field: FILTER,
                label: ("물품 거르개", "Item filter"),
                text: text.clone(),
                limit: ZONE_FILTER_LIMIT,
            },
            ZoneOptions::Plot { .. } => ask(SEED, "씨앗 (비우면 없음)", "Seed (empty for none)"),
            ZoneOptions::Blueprint { .. } => ask(PLAN, "지을 것", "What to build"),
            ZoneOptions::Categories(_) => ask(CATEGORY, "넣거나 뺄 종류", "Kind to add or remove"),
        },
        'l' => {
            let mut options = zone.options().clone();
            let ZoneOptions::Blueprint { layout, .. } = &mut options else {
                bail!("only a blueprint has a layout");
            };
            let all = BlueprintLayout::ALL;
            let next = all.iter().position(|other| other == layout).unwrap_or(0) + 1;
            *layout = all[next % all.len()];
            world.set_loot_zone_options(id, options)?;
            report(game, id, "청사진 모양 바꿈", "Layout changed")
        }
        'a' if zone.enabled() => {
            world.enable_loot_zone(id, false)?;
            report(game, id, "구역 끔", "Zone off")
        }
        'a' => {
            world.enable_loot_zone(id, true)?;
            report(game, id, "구역 켬", "Zone on")
        }
        // Nothing happens at the end of the list.
        'i' | 'n' if scenario => {
            if !manager::reorder(world, id, key == 'i')? {
                return Ok(Step::Free);
            }
            report(game, id, "구역 순서 바꿈", "Zone moved in the list")
        }
        'u' | 'd' if !world.move_loot_zone(id, key == 'u')? => Step::Free,
        'u' | 'd' => report(game, id, "구역 순서 바꿈", "Zone moved in the list"),
        'x' => {
            let text = message(game, zone, "구역 지움", "Zone deleted");
            game.mission.world.remove_loot_zone(id)?;
            game.tell(text);
            Step::Changed
        }
        _ => bail!("no such action"),
    })
}

fn answer(game: &mut Session, zone: &LootZone, field: &str, text: &str) -> Result<Step> {
    let id = zone.id();
    if field == NAME {
        if text == zone.name() {
            return Ok(Step::Free);
        }
        game.mission.world.rename_loot_zone(id, text)?;
        return Ok(report(game, id, "구역 이름 바꿈", "Zone renamed"));
    }
    let options = match (field, zone.options()) {
        (FILTER, ZoneOptions::Filter(old)) if old == text => return Ok(Step::Free),
        (FILTER, ZoneOptions::Filter(_)) => ZoneOptions::Filter(text.to_owned()),
        (SEED, ZoneOptions::Plot { .. }) if text.is_empty() => ZoneOptions::new(zone.kind()),
        _ => {
            ensure!(!text.trim().is_empty(), "type a part of the name");
            let mut found = matching(choices(game, zone, field), text).into_iter();
            let choice = found.next().context("nothing has this name")?.id;
            if choice != text {
                // Complete the text first. Then the history has the id, and
                // another name in a later release cannot change its meaning.
                return Ok(completed(field, choice));
            }
            match (field, zone.options()) {
                (KIND, _) if choice == zone.kind() => return Ok(Step::Free),
                (KIND, _) => {
                    game.mission.world.retype_loot_zone(id, &choice)?;
                    return Ok(report(game, id, "구역 종류 바꿈", "Zone kind changed"));
                }
                (SEED, _) => {
                    let options = game.mission.world.plot_options(&choice);
                    options.context("not a seed")?
                }
                (PLAN, ZoneOptions::Blueprint { layout, .. }) => {
                    let plan = data(game).and_then(|data| data.blueprint(&choice));
                    plan.context("no such construction")?.options(*layout)
                }
                (CATEGORY, ZoneOptions::Categories(set)) => {
                    ZoneOptions::Categories(toggled(game, set, choice))
                }
                _ => bail!("another kind of zone"),
            }
        }
    };
    let world = &mut game.mission.world;
    world.set_loot_zone_options(id, options)?;
    Ok(report(game, id, "구역 옵션 바꿈", "Zone options changed"))
}

/// The same field with the id of the best choice in it.
fn completed(field: &str, text: String) -> Step {
    let step = match field {
        SEED => ask(SEED, "Enter: 이 씨앗", "Enter: this seed"),
        PLAN => ask(PLAN, "Enter: 이것 짓기", "Enter: build this"),
        CATEGORY => ask(CATEGORY, "Enter: 넣기/빼기", "Enter: add or remove"),
        _ => ask(KIND, "Enter: 이 종류", "Enter: this kind"),
    };
    match step {
        Step::Text {
            field,
            label,
            limit,
            ..
        } => Step::Text {
            field,
            label,
            limit: limit.max(text.len()),
            text,
        },
        step => step,
    }
}

/// A group stands for all its kinds: it adds what is missing, and removes
/// them only when none is.
fn toggled(game: &Session, set: &[String], choice: String) -> Vec<String> {
    let mut groups = data(game).into_iter().flat_map(|data| data.groups());
    let members = groups
        .find(|group| group.id == choice)
        .map_or_else(|| vec![choice.clone()], |group| group.members.clone());
    let complete = members.iter().all(|id| set.contains(id));
    let mut kinds = set.to_vec();
    kinds.retain(|id| !members.contains(id));
    if !complete {
        kinds.extend(members);
    }
    kinds
}

fn message(game: &Session, zone: &LootZone, ko: &str, en: &str) -> Message {
    let text = |language: Language, what| format!("{what}: {}", language.zone_title(game, zone));
    let (ko, en) = (text(Language::Ko, ko), text(Language::En, en));
    Message::new(Tone::Good, &ko, &en).for_zone(zone.id())
}

fn report(game: &mut Session, id: u64, ko: &str, en: &str) -> Step {
    if let Some(zone) = game.mission.world.loot_zone(id) {
        let text = message(game, zone, ko, en);
        game.tell(text);
    }
    Step::Changed
}

#[cfg(test)]
mod tests;
