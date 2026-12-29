//! BN's "Execute which action?" list. A normal use row already has the
//! correct preview, physical id and follow-up prompts for that action.

use std::collections::BTreeMap;

use crate::{
    controls::{
        uses::actions::{candidates, repair, BINDINGS, PANEL},
        PanelMenu, Session,
    },
    view::{
        panels::{ListPanel, PanelRow},
        Language,
    },
};

/// Disabled key bindings have no physical item. Keep their ids outside
/// normal use rows and below the tag for a gear subpage.
const UNAVAILABLE: u64 = 1 << 51;

pub(crate) fn list(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    if let Some(page) = menu.pages.last() {
        if repair::is_page(&game.mission.world, page.key) {
            return repair_list(game, page.key, language);
        }
        let mut page = super::list(game, menu, language);
        page.id = PANEL.id;
        return page;
    }

    let world = &game.mission.world;
    let uses = world.item_uses();
    let mut list = super::main_list(game, menu, language, &uses);
    list.id = PANEL.id;
    if menu.cursor.is_none() {
        list.title = language
            .text("어떤 행동을 하시겠습니까?", "Execute which action?")
            .into();
    }
    let mapped = candidates(game, &uses, &list.rows);

    // Job actors do not have ordinary use-item rows. Include them before
    // sorting so a player and a viewer agree even in different languages.
    let add_jobs = |list: &mut ListPanel, language: Language| {
        for choice in mapped
            .values()
            .filter(|c| c.action == "firestarter" || repair::actor(c.action))
        {
            let Some(item) = world.instance(choice.item) else {
                continue;
            };
            let name = language.item_name_of(world, item.kind);
            let Some((_, _, ko, en)) = BINDINGS.into_iter().find(|b| b.0 == choice.action) else {
                continue;
            };
            let label = language
                .lookup_inline(en, None, None)
                .unwrap_or(language.text(ko, en));
            let mut row = PanelRow::new(choice.row, [name.to_owned(), label.into()]);
            row.detail = if choice.action == "firestarter" {
                language.text(
                    "불을 붙일 물건이 있는 인접한 칸을 선택하세요.",
                    "Choose an adjacent square with something to light.",
                )
            } else {
                language.text("수리할 물품을 선택하세요.", "Choose an item to repair.")
            }
            .into();
            list.rows.push(row);
        }
    };
    add_jobs(&mut list, language);

    // Keyboard navigation, the player and other viewers must agree on
    // order. Use the player's translated action names in all three places.
    let player = game.export_language();
    let player_rows = (language != player).then(|| {
        let mut rows = super::main_list(game, menu, player, &uses);
        add_jobs(&mut rows, player);
        rows
    });
    let names: BTreeMap<_, _> = player_rows
        .as_ref()
        .unwrap_or(&list)
        .rows
        .iter()
        .filter(|row| mapped.contains_key(&row.id))
        .map(|row| (row.id, row.cells[1].clone()))
        .collect();
    list.rows.retain(|row| mapped.contains_key(&row.id));
    list.rows.sort_by(|a, b| names[&a.id].cmp(&names[&b.id]));
    for row in &mut list.rows {
        let choice = mapped[&row.id];
        row.terms.push(choice.action.to_owned());
        if let Some(it) = world.instance(choice.item) {
            row.terms.push(world.item_id(it.kind).to_owned());
            row.terms
                .push(crate::view::names::korean_item_alias(world, it.kind).to_owned());
        }
        row.cells.swap(0, 1);
        row.cells.truncate(2);
        if choice.required > 0 {
            row.cells
                .push(format!("({}/{})", choice.required, choice.remaining));
        }
    }

    let mut unavailable = Vec::new();
    for (id, key, ko, en) in BINDINGS {
        if let Some(row) = list
            .rows
            .iter_mut()
            .find(|row| mapped[&row.id].action == id)
        {
            row.shortcut = Some(key);
            row.cells[0] = format!("[{key}] {}", row.cells[0]);
        } else {
            let label = |lang: Language| {
                lang.lookup_inline(en, None, None)
                    .unwrap_or(lang.text(ko, en))
            };
            let mut row = PanelRow::new(
                UNAVAILABLE + u64::from(key),
                [format!("[{key}] {}", label(language)), "-".into()],
            );
            row.enabled = false;
            row.shortcut = Some(key);
            row.terms.push(id.into());
            row.detail = language
                .text(
                    "이 행동을 할 수 있는 물품이 없습니다.",
                    "You do not have an item that can perform this action.",
                )
                .into();
            unavailable.push((label(player), row));
        }
    }
    unavailable.sort_by_key(|(name, _)| *name);
    list.rows
        .extend(unavailable.into_iter().map(|(_, row)| row));
    if mapped.is_empty() {
        list.title = language
            .text(
                "등록된 행동을 할 수 있는 물품이 없습니다.",
                "You don't have any items with registered uses!",
            )
            .into();
    }
    if mapped.is_empty() || menu.row.is_some_and(|id| !mapped.contains_key(&id)) {
        list.actions.clear();
    }
    list
}

/// Each row is one workshop attempt. Show both the chance of improving
/// the target and the risk of damage before the player confirms it.
fn repair_list(game: &Session, key: u64, language: Language) -> ListPanel {
    use crt_core::crafting::Adjustment;
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let mut list = ListPanel::new(
        PANEL.id,
        tr("어떤 물품을 수리할까요?", "Repair which item?"),
    );
    for work in repair::available(game)
        .into_iter()
        .filter(|work| work.tool.row == key)
    {
        let Some(item) = world.instance(work.target) else {
            continue;
        };
        let Some(chance) = game.mission.repair_preview(work.target) else {
            continue;
        };
        let action = match chance.tailoring.map(|t| t.action) {
            None => tr("수리", "Repair"),
            Some(Adjustment::Refit) => tr("치수 맞춤", "Refit"),
            Some(Adjustment::Downsize) => tr("치수 줄이기", "Downsize"),
            Some(Adjustment::Upsize) => tr("치수 늘리기", "Upsize"),
            Some(Adjustment::Reinforce) => tr("보강", "Reinforce"),
        };
        let name = language.item_name_of(world, item.kind);
        let material = language.item_name_by_id(world.map().catalog(), &chance.material);
        let mut row = PanelRow::new(
            work.row(),
            [
                name.to_owned(),
                action.into(),
                format!("#{id}", id = work.target),
            ],
        );
        row.terms.push(world.item_id(item.kind).to_owned());
        row.detail = format!(
            "{} {:.1}%   {} {:.1}%   {material} ×{}",
            tr("성공", "Success"),
            f32::from(chance.success) / 100.,
            tr("손상", "Damage"),
            f32::from(chance.damage) / 100.,
            chance.needed
        );
        list.rows.push(row);
    }
    list.action('.', tr("시도", "Attempt"));
    list
}
