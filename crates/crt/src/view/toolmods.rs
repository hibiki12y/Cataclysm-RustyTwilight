//! The list of tool modifications as list data, and what the game says after
//! one is fitted or taken out.
use crt_core::{Item, ToolModDenial, ToolModJob, ToolModOffer, ToolModReport, World};

use super::{marks::Tone, panels::ListPanel, panels::PanelRow, seconds, Language};
use crate::{
    controls::{
        toolmods::{row, PANEL},
        PanelMenu, Session,
    },
    messages::Message,
};

fn name<'a>(language: Language, world: &'a World, kind: Item) -> &'a str {
    language.item_name_of(world, kind)
}

fn denial(language: Language, denial: ToolModDenial) -> String {
    let (ko, en) = match denial {
        ToolModDenial::HoldsCell => (
            "전지가 든 공구에는 달 수 없습니다.",
            "Take the cell out of the tool first.",
        ),
        ToolModDenial::Running => ("먼저 공구를 끄십시오.", "Turn the tool off first."),
        ToolModDenial::Charged { rechargeable: true } => (
            "충전식 내장 전지는 뺄 수 없습니다.",
            "You can't unload a rechargeable tool.",
        ),
        ToolModDenial::Charged { .. } => (
            "내장 충전량을 뺄 수 없습니다.",
            "You can't unload this tool.",
        ),
        ToolModDenial::Conjured => (
            "소환한 물건은 개조할 수 없습니다.",
            "Conjured items cannot be modified.",
        ),
        ToolModDenial::NoScrewdriver => {
            ("나사를 돌릴 공구가 필요합니다.", "You need a screwdriver.")
        }
        ToolModDenial::WeakScrewdriver(n) => {
            return language
                .text(
                    &format!("나사 공구에 충전량이 {n} 필요합니다."),
                    &format!("Your screwdriver needs {n} charges."),
                )
                .to_owned()
        }
        ToolModDenial::NoRoom => (
            "떼어 낸 개조를 둘 곳이 없습니다.",
            "There is no room for the mod.",
        ),
    };
    language.text(ko, en).to_owned()
}

fn detail(language: Language, world: &World, offer: &ToolModOffer) -> String {
    if let Some(reason) = offer.denial {
        return denial(language, reason);
    }
    let cost = seconds(world.elapsed_cost(offer.moves).into());
    let unit = language.text("초", "s");
    let mut lines = vec![match offer.job {
        ToolModJob::Fit { .. } => language
            .text(
                &format!("영구 장착: 다시 뗄 수 없습니다. {cost}{unit}"),
                &format!("Permanent: it cannot be removed. {cost}{unit}"),
            )
            .to_owned(),
        ToolModJob::Remove => language
            .text("개조를 떼어 냅니다.", "Take the modification off.")
            .to_owned(),
    }];
    let n = offer.lost_charge;
    if n > 0 {
        lines.push(
            language
                .text(
                    &format!("먼저 충전량 {n}을 버립니다."),
                    &format!("Its {n} charges are lost first."),
                )
                .to_owned(),
        );
    }
    lines.join("   ")
}

pub(crate) fn content(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let world = &game.mission.world;
    let mut list = ListPanel::new(PANEL.id, language.text("공구 개조", "Tool modifications"));
    let recipes = game.mission.recipes();
    for offer in recipes.map_or_else(Vec::new, |r| world.toolmod_offers(r)) {
        let Some(id) = row(offer.tool, offer.job) else {
            continue;
        };
        let state = match (offer.denial, offer.job) {
            (Some(_), _) => language.text("불가", "No"),
            (None, ToolModJob::Fit { .. }) => language.text("장착", "Fit"),
            (None, ToolModJob::Remove) => language.text("분리", "Remove"),
        };
        let cells = [
            name(language, world, offer.kind).to_owned(),
            name(language, world, offer.part).to_owned(),
            state.to_owned(),
        ];
        let mut entry = PanelRow::new(id, cells);
        entry.enabled = offer.denial.is_none();
        entry.detail = detail(language, world, &offer);
        list.rows.push(entry);
    }
    if list.rows.is_empty() {
        list.title = language
            .text(
                "공구 개조: 맞는 도구가 없습니다",
                "Tool modifications: none fit",
            )
            .to_owned();
    }
    list.action('.', language.text("실행", "Do it"));
    list
}

pub(crate) fn done(world: &World, report: &ToolModReport) -> Message {
    let ko_tool = name(Language::Ko, world, report.tool);
    let ko_part = name(Language::Ko, world, report.part);
    let en_tool = name(Language::En, world, report.tool);
    let en_part = name(Language::En, world, report.part);
    let (ko, en) = match report.job {
        ToolModJob::Fit { .. } => (
            format!("개조를 달았습니다: {ko_part} → {ko_tool}"),
            format!("You fit the {en_part} to the {en_tool}."),
        ),
        ToolModJob::Remove if report.dropped => (
            format!("개조를 떼어 바닥에 놓았습니다: {ko_part}"),
            format!("You take off the {en_part} and put it down."),
        ),
        ToolModJob::Remove => (
            format!("개조를 떼었습니다: {ko_part}"),
            format!("You take the {en_part} off the {en_tool}."),
        ),
    };
    Message::new(Tone::Good, &ko, &en)
}
