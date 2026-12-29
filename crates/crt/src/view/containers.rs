//! The container lists as list data, and what the game says after an action.
use crt_core::{ItemInstance, NestDenial, NestReport, World};

use super::{grams, marks::Tone, panels::ListPanel, panels::PanelRow, seconds, Language};
use crate::{
    controls::{
        containers::{pair, CONTENTS, PUT_IN},
        PanelMenu, Session,
    },
    messages::Message,
};

fn name<'a>(language: Language, world: &'a World, id: u64) -> &'a str {
    let kind = world.instance(id).map(|it| it.kind).or_else(|| {
        let mut all = world.instances().flat_map(|it| world.nested(it.id));
        all.find(|n| n.id == id).map(|n| n.kind)
    });
    kind.map_or("?", |kind| super::names::said_name(language, world, kind))
}

fn place(language: Language, it: ItemInstance) -> String {
    match (it.position, it.equipped) {
        (Some(_), _) => language.text("바닥", "Floor"),
        (None, true) => language.text("착용", "In use"),
        (None, false) => language.text("소지", "Pack"),
    }
    .to_owned()
}

fn time(language: Language, world: &World, moves: u32) -> String {
    let cost = seconds(world.elapsed_cost(moves).into());
    format!("{cost}{}", language.text("초", "s"))
}

fn denial(language: Language, denial: &NestDenial) -> String {
    let (ko, en) = match denial {
        NestDenial::Full { free_ml, needs_ml } => {
            return language
                .text(
                    &format!("공간이 부족합니다: {free_ml} ml 남음, {needs_ml} ml 필요"),
                    &format!("Not enough space: {free_ml} ml free, {needs_ml} ml needed."),
                )
                .to_owned()
        }
        NestDenial::NoRoom => (
            "소지 공간이 부족합니다.",
            "Your pockets have no room for the larger container.",
        ),
        NestDenial::TooHeavy => ("너무 무겁습니다.", "Too heavy."),
        NestDenial::HandsBusy => (
            "방패 때문에 두 손으로 들 수 없습니다.",
            "You cannot hold it in both hands with this shield.",
        ),
        NestDenial::NoPlace => (
            "여기에는 내려놓을 수 없습니다.",
            "You cannot put it down here.",
        ),
        NestDenial::Bucket => (
            "뚜껑이 없어 들면 쏟아집니다.",
            "It has no lid: the contents would spill.",
        ),
        NestDenial::Unsealable => (
            "한 번 뜯으면 다시 닫을 수 없는 포장입니다.",
            "This package cannot be closed again.",
        ),
        NestDenial::Digital => ("파일만 담는 매체입니다.", "It only holds files."),
        NestDenial::HoldsLiquid => ("안에 액체가 있습니다.", "There is liquid inside."),
        NestDenial::Lit => (
            "불이 붙은 폭발물은 넣을 수 없습니다.",
            "You cannot put a lit explosive in there.",
        ),
        NestDenial::Running => (
            "켜진 도구는 넣을 수 없습니다. 먼저 끄십시오.",
            "It is switched on. Turn it off first.",
        ),
        NestDenial::CannotUnwield => ("손에서 뗄 수 없습니다.", "You cannot let go of it."),
        NestDenial::Theirs => ("다른 사람의 것입니다.", "That belongs to someone else."),
        NestDenial::Busy => ("지금은 할 수 없습니다.", "Not now."),
        _ => ("넣을 수 없습니다.", "That does not go in there."),
    };
    language.text(ko, en).to_owned()
}

/// Reasons that the player can change, so the pair stays in the list.
fn curable(reason: &NestDenial) -> bool {
    matches!(
        reason,
        NestDenial::Full { .. }
            | NestDenial::NoRoom
            | NestDenial::TooHeavy
            | NestDenial::HandsBusy
            | NestDenial::Lit
            | NestDenial::Running
    )
}

fn weight(world: &World, id: u64) -> String {
    let dimensions = world
        .instance(id)
        .map(|it| world.dimensions(it))
        .or_else(|| world.nested_dimensions(id));
    format!("{} g", grams(dimensions.map_or(0, |d| d.0)))
}

/// One row of the list of contents.
fn entry(
    language: Language,
    world: &World,
    id: u64,
    count: u16,
    depth: u8,
    place: &str,
) -> PanelRow {
    let label = format!(
        "{}{}",
        "  ".repeat(usize::from(depth.min(4))),
        name(language, world, id)
    );
    let room = world.container_room(id);
    let liquid_ml = world.container_liquid_ml(id);
    let inside = world.nested(id).filter(|n| n.depth == 1).count();
    let size = match room {
        Some((used, cap)) => format!("{}/{cap} ml", used.saturating_add(liquid_ml)),
        None if inside > 0 => super::held::count_text(language, inside),
        None => format!("×{count}"),
    };
    let mut row = PanelRow::new(id, [label, size, place.to_owned()]);
    let holds = world.nested(id).next().is_some();
    let mut detail = Vec::new();
    if depth > 0 {
        match world.take_out_preview(id) {
            Ok(report) => {
                let floor = report.items.first().is_some_and(|i| i.2);
                let to = if floor {
                    language.text("바닥으로", "to the floor")
                } else {
                    language.text("가방으로", "to the pack")
                };
                detail.push(format!(
                    "{} · {} · {to}",
                    time(language, world, report.moves),
                    weight(world, id)
                ));
            }
            Err(reason) => {
                row.enabled = holds;
                detail.push(denial(language, &reason));
            }
        }
    }
    if let Some(reason) = world.never_takes_solids(id) {
        detail.push(denial(language, &reason));
    } else if room.is_some() && !holds && world.holds_items(id) {
        let mut text = denial(language, &NestDenial::HoldsLiquid);
        if let Some(stack) = world.contents(id) {
            let liquid = language.item_name_of(world, stack.kind);
            text.push_str(&format!(" ({liquid} ×{})", stack.charges));
        }
        detail.push(text);
    } else if room.is_some() && !holds && depth == 0 {
        let item = name(language, world, id);
        detail.push(
            language
                .text(
                    &format!("{item}: 이미 비어 있습니다"),
                    &format!("The {item} is already empty!"),
                )
                .to_owned(),
        );
    } else if holds && depth == 0 {
        if let Ok(report) = world.empty_preview(id) {
            detail.push(format!(
                "{} {}",
                language.text("비우기", "Empty"),
                time(language, world, report.moves)
            ));
        }
    }
    row.detail = detail.join("   ");
    row
}

pub(crate) fn contents(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let world = &game.mission.world;
    let mut list = ListPanel::new(CONTENTS.id, language.text("용기 내용물", "Containers"));
    let outer: Vec<_> = world
        .instances()
        .filter(|it| it.position.map_or(true, |p| world.can_access_items(p)))
        .filter(|it| {
            world.holds_items(it.id) && world.nested(it.id).next().is_some()
                || world.container_room(it.id).is_some()
        })
        .collect();
    for it in outer {
        let spot = place(language, it);
        list.rows
            .push(entry(language, world, it.id, it.count, 0, &spot));
        for n in world.nested(it.id) {
            list.rows
                .push(entry(language, world, n.id, n.count, n.depth, &spot));
        }
    }
    if list.rows.is_empty() {
        list.title = language
            .text("용기 내용물: 용기가 없습니다", "Containers: none")
            .to_owned();
    }
    list.action('.', language.text("꺼내기", "Take out"));
    list.action('e', language.text("비우기", "Empty"));
    list
}

pub(crate) fn put_list(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let world = &game.mission.world;
    let mut list = ListPanel::new(PUT_IN.id, language.text("용기에 넣기", "Put into"));
    let piles = world.nest_piles();
    let mut containers = Vec::new();
    for &(first, next) in &piles {
        containers.extend(world.container_room(first).map(|_| (first, next)));
        containers.extend(
            world
                .nested(first)
                .filter(|n| world.container_room(n.id).is_some())
                .map(|n| (n.id, None)),
        );
    }
    for &(item, second) in &piles {
        for &(into, next) in &containers {
            // Two equal boxes of one pile: the first goes into the second.
            let into = match (item == into, next.or(second)) {
                (true, Some(next)) => next,
                (true, None) => continue,
                (false, _) => into,
            };
            let Some(row) = pair(item, into) else {
                continue;
            };
            let outcome = match world.put_in_obstacle(item, into) {
                Some(reason) => Err(reason),
                None => world.put_in_preview(item, into),
            };
            if outcome.as_ref().is_err_and(|r| !curable(r)) {
                continue;
            }
            let (used, capacity) = world.container_room(into).unwrap_or_default();
            let volume = world.instance(item).map_or(0, |it| world.dimensions(it).1);
            let cells = [
                name(language, world, item).to_owned(),
                format!("→ {}", name(language, world, into)),
                format!("{} ml", capacity.saturating_sub(used)),
            ];
            let mut entry = PanelRow::new(row, cells);
            entry.enabled = outcome.is_ok();
            entry.detail = match &outcome {
                Ok(moves) => format!(
                    "{}   {used} + {volume} / {capacity} ml",
                    time(language, world, *moves)
                ),
                Err(reason) => denial(language, reason),
            };
            list.rows.push(entry);
        }
    }
    if list.rows.is_empty() {
        list.title = language
            .text("용기에 넣기: 넣을 것이 없습니다", "Put into: nothing fits")
            .to_owned();
    }
    list.action('.', language.text("넣기", "Put in"));
    list
}

pub(crate) fn stowed(world: &World, report: &NestReport) -> Message {
    let ko_item = report
        .items
        .first()
        .map_or("?", |i| name(Language::Ko, world, i.0));
    let ko_into = name(Language::Ko, world, report.container);
    let en_item = report
        .items
        .first()
        .map_or("?", |i| name(Language::En, world, i.0));
    let en_into = name(Language::En, world, report.container);
    Message::new(
        Tone::Good,
        &format!("용기에 넣었습니다: {ko_item} → {ko_into}"),
        &format!("You put the {en_item} in the {en_into}."),
    )
}

pub(crate) fn taken(world: &World, report: &NestReport, emptied: bool) -> Message {
    let ko_container = name(Language::Ko, world, report.container);
    let en_container = name(Language::En, world, report.container);
    if emptied {
        let count = report.items.len();
        let floor = report.items.iter().filter(|i| i.2).count();
        let (ko, en) = if floor > 0 {
            (
                format!(", {floor}개는 바닥"),
                format!(", {floor} on the ground"),
            )
        } else {
            Default::default()
        };
        return Message::new(
            Tone::Good,
            &format!("비웠습니다: {ko_container} ({count}개{ko})"),
            &format!("You empty the {en_container} ({count} items{en})."),
        );
    }
    let Some(&(id, _, floor)) = report.items.first() else {
        return Message::new(Tone::Good, "꺼냈습니다.", "Taken out.");
    };
    let ko_item = name(Language::Ko, world, id);
    let en_item = name(Language::En, world, id);
    if floor {
        Message::new(
            Tone::Good,
            &format!("자리가 없어 바닥에 내려놓았습니다: {ko_item}"),
            &format!("No room: you put the {en_item} on the ground."),
        )
    } else {
        Message::new(
            Tone::Good,
            &format!("가방에 넣었습니다: {ko_item}"),
            &format!("You put the {en_item} in your inventory."),
        )
    }
}

/// The line of a vessel with solids inside, for the item list.
pub(crate) fn solids_label(language: Language, world: &World, id: u64) -> Option<String> {
    let count = world.nested(id).filter(|n| n.depth == 1).count();
    let (used, capacity) = world.container_room(id)?;
    (count > 0).then(|| {
        format!(
            "{}   {used}/{capacity}ml",
            language.text(&format!("내용물 {count}개"), &format!("{count} items"))
        )
    })
}
