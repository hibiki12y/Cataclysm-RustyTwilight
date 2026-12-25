//! The list of automatic pickup rules, after BN `auto_pickup.cpp`. It is one
//! page of the shared list screen; walking reads the rules in the core.
use anyhow::{bail, ensure, Context, Result};
use crt_core::{gates, PickupRule, ThiefMode, World};

use super::{
    panels::{Deed, PanelDef, Step},
    PanelMenu, Session,
};
use crate::view::{
    panels::{ListPanel, PanelRow},
    Language,
};

const ADD: char = 'a';
const TOGGLE: char = 't';
const MODE: char = 'm';
const DELETE: char = 'x';
/// BN's thief mode: what to do with other people's things.
const THIEF: char = 'h';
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
#[allow(dead_code)]
pub(crate) fn toggle_favorite(world: &mut World<'_>, id: u64) -> anyhow::Result<()> {
    let next = !world.item_favorite(id);
    world.set_item_favorite(id, next)
}

fn list(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let rules = game.mission.world.pickup_rules();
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
                rule.pattern.clone(),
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
    match deed {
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
