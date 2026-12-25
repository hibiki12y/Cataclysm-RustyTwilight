//! The list of automatic pickup rules, after BN `auto_pickup.cpp`. It is one
//! page of the shared list screen; walking reads the rules in the core.
use anyhow::{bail, ensure, Context, Result};
use crt_core::{gates, PickupRule, ThiefMode, World};

use super::{
    panels::{Deed, PanelDef, Step},
    PanelMenu, Session,
};
use crate::view::{
    gear::kind_name,
    panels::{ListPanel, PanelRow},
    Language,
};

const ADD: char = 'a';
const TOGGLE: char = 't';
const MODE: char = 'm';
const DELETE: char = 'x';
/// BN's thief mode: what to do with other people's things.
const THIEF: char = 'h';
/// Opens the page of items, as BN adds a rule from the item itself. A name
/// in Korean matches no data, so this is how a rule gets the id of a type.
const FROM_ITEM: char = 'i';
const ITEMS_PAGE: u64 = 1;
/// Row ids of the item page start here, above every rule.
const ITEM_ROWS: u64 = 1 << 32;
/// The text field of a new pattern.
const FIELD: &str = "pattern";
/// Bytes of one pattern, as the core accepts them.
const LIMIT: usize = 128;

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "pickup-rules",
    key: None,
    label: ("자동 줍기", "Auto pickup"),
    available: |game| {
        game.mission.world.in_wave(gates::UI_PICKUP_RULES) && !game.mission.phase.finished()
    },
    open: |_| Step::Free,
    content: list,
    choose,
};

/// Build a rule line prefix: `[+]` include, `[-]` exclude, `[ ]` disabled.
fn rule_badge(rule: &PickupRule) -> &'static str {
    if !rule.enabled {
        "[ ]"
    } else if rule.exclude {
        "[-]"
    } else {
        "[+]"
    }
}

/// Toggle the favourite mark on physical item `id`.
pub(crate) fn toggle_favorite(world: &mut World<'_>, id: u64) -> anyhow::Result<()> {
    let next = !world.item_favorite(id);
    world.set_item_favorite(id, next)
}

/// The types in the bag and on the own square, one row each.
fn items(game: &Session, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let mut list = ListPanel::new(PANEL.id, tr("규칙에 넣을 물품", "Item for a rule"));
    let mut seen = std::collections::BTreeSet::new();
    let near = world.player();
    for it in world.instances() {
        if it.position.is_some_and(|at| at != near) || !seen.insert(world.item_id(it.kind)) {
            continue;
        }
        let name = kind_name(language, world, it.kind).to_owned();
        let mut row = PanelRow::new(ITEM_ROWS + it.id, [name, String::new(), String::new()]);
        row.detail = world.item_id(it.kind).to_owned();
        list.rows.push(row);
    }
    list.action('.', tr("추가", "Add"));
    list
}

fn list(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    if menu.pages.last().is_some_and(|page| page.key == ITEMS_PAGE) {
        return items(game, language);
    }
    let world = &game.mission.world;
    let rules = world.pickup_rules();
    // A rule of one type shows the name of the type.
    let shown = |pattern: &str| {
        let kind = world.map().catalog().item_kind(pattern);
        kind.map_or_else(
            || pattern.to_owned(),
            |kind| kind_name(language, world, kind).to_owned(),
        )
    };
    let title = if rules.iter().any(|rule| rule.enabled) {
        tr(
            "자동 줍기: 포함 규칙만 줍습니다",
            "Auto pickup: only included items",
        )
    } else {
        tr(
            "자동 줍기: 규칙 없음, 모두 줍습니다",
            "Auto pickup: no rule, takes all",
        )
    };
    let mut list = ListPanel::new(PANEL.id, title);
    list.rows = rules
        .iter()
        .zip(1u64..)
        .map(|(rule, id)| {
            let kind = if !rule.enabled {
                tr("꺼짐", "off")
            } else if rule.exclude {
                tr("제외", "exclude")
            } else {
                tr("포함", "include")
            };
            let cells = [
                rule_badge(rule).to_owned(),
                shown(&rule.pattern),
                kind.to_owned(),
            ];
            let mut row = PanelRow::new(id, cells);
            row.detail = format!(
                "{kind} {}: {}",
                rule.pattern,
                tr("뒤의 규칙이 우선합니다.", "a later rule wins.")
            );
            row
        })
        .collect();
    list.whole_action(ADD, tr("추가 (*, ?)", "Add (*, ?)"));
    if game.mission.world.ownership_enabled() {
        let mode = match game.mission.world.thief_mode() {
            ThiefMode::Ask => tr("남의 것: 물어보기", "Theirs: ask"),
            ThiefMode::Never => tr("남의 것: 안 가짐", "Theirs: never"),
            ThiefMode::Always => tr("남의 것: 가짐", "Theirs: take"),
        };
        list.whole_action(THIEF, mode);
    }
    list.whole_action(FROM_ITEM, tr("물품에서", "From item"));
    if !rules.is_empty() {
        list.action(TOGGLE, tr("켜기/끄기", "On/off"));
        list.action(MODE, tr("포함/제외", "In/out"));
        list.action(DELETE, tr("삭제", "Delete"));
    }
    list
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let world = &mut game.mission.world;
    let index = row
        .checked_sub(1)
        .and_then(|at| usize::try_from(at).ok())
        .filter(|&at| at < world.pickup_rules().len());
    if let Some(item) = row.checked_sub(ITEM_ROWS) {
        ensure!(matches!(deed, Deed::Act('.')), "no such action");
        let kind = world.instance(item).context("no such item")?.kind;
        let pattern = world.item_id(kind).to_owned();
        world.add_pickup_rule(PickupRule {
            pattern,
            exclude: false,
            enabled: true,
        })?;
        return Ok(Step::Changed);
    }
    match deed {
        Deed::Act(FROM_ITEM) => Ok(Step::Page(ITEMS_PAGE)),
        Deed::Act(ADD) => Ok(Step::Text {
            field: FIELD,
            label: ("물품 이름 (*, ?)", "Item name (*, ?)"),
            text: String::new(),
            limit: LIMIT,
        }),
        Deed::Text { field, text } if field == FIELD => {
            let pattern = text.trim();
            ensure!(!pattern.is_empty(), "no pattern");
            world.add_pickup_rule(PickupRule {
                pattern: pattern.to_owned(),
                exclude: false,
                enabled: true,
            })?;
            Ok(Step::Changed)
        }
        Deed::Act(THIEF) => {
            let next = match world.thief_mode() {
                ThiefMode::Ask => ThiefMode::Never,
                ThiefMode::Never => ThiefMode::Always,
                ThiefMode::Always => ThiefMode::Ask,
            };
            world.set_thief_mode(next)?;
            Ok(Step::Changed)
        }
        Deed::Act(DELETE) => {
            world.remove_pickup_rule(index.context("no such rule")?)?;
            Ok(Step::Changed)
        }
        Deed::Act(TOGGLE) => {
            world.toggle_pickup_rule(index.context("no such rule")?)?;
            Ok(Step::Changed)
        }
        Deed::Act(MODE) => {
            let index = index.context("no such rule")?;
            let mut rules = world.pickup_rules().to_vec();
            rules[index].exclude = !rules[index].exclude;
            world.set_pickup_rules(rules)?;
            Ok(Step::Changed)
        }
        _ => bail!("no such action"),
    }
}

#[cfg(test)]
#[path = "pickup_rules_tests.rs"]
mod tests;
