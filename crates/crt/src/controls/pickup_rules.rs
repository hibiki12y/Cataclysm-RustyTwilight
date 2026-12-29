//! BN's automatic pickup manager. The preview and a real step use the
//! same core matcher. The old rule page and its recorded keys still work.
use anyhow::{bail, ensure, Context, Result};
use crt_core::{gates, Item, ItemInstance, PickupRule, ThiefMode, World};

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
/// Recorded as an individual rule toggle in earlier games.
const TOGGLE: char = 't';
const MODE: char = 'm';
const DELETE: char = 'x';
/// The web client translates BN's s, t, + and - to legal panel actions.
const OPTION: char = 'o';
const TEST: char = 'v';
const HIGHER: char = 'u';
const LOWER: char = 'n';
const ENABLE: char = 'e';
const DISABLE: char = 'd';
const COPY: char = 'c';
const EDIT: char = '.';
/// BN's thief mode: what to do with other people's things.
const THIEF: char = 'h';
/// Opens the page of items, as BN adds a rule from the item itself. A name
/// in Korean matches no data, so this is how a rule gets the id of a type.
const FROM_ITEM: char = 'i';
const ITEMS_PAGE: u64 = 1;
const MATCHES_PAGE: u64 = 2;
/// Row ids of the item page start here, above every rule.
const ITEM_ROWS: u64 = 1 << 32;
/// The text field of a new pattern.
const FIELD: &str = "pattern";
const EDIT_FIELD: &str = "edit";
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

/// The rule that names exactly this type of item.
pub(super) fn rule_of(world: &World, kind: Item) -> Option<usize> {
    let id = world.item_id(kind);
    world.pickup_rules().iter().position(|it| it.pattern == id)
}

impl Session<'_> {
    /// Do what this page does to add the item, or to remove its rule.
    pub(super) fn switch_rule_of(&mut self, it: ItemInstance) -> Result<()> {
        match rule_of(&self.mission.world, it.kind) {
            Some(at) => self.begin(PANEL.id, at as u64 + 1, Deed::Act(DELETE)),
            None => self.begin(PANEL.id, ITEM_ROWS + it.id, Deed::Act('.')),
        }
    }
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
        if game.mission.scenario_world() {
            row.terms.push(world.item_id(it.kind).to_owned());
        } else {
            row.detail = world.item_id(it.kind).to_owned();
        }
        list.rows.push(row);
    }
    list.action('.', tr("추가", "Add"));
    list
}

/// A rule of one type shows the display name of that type.
fn shown(world: &World, language: Language, pattern: &str) -> String {
    world.map().catalog().item_kind(pattern).map_or_else(
        || pattern.to_owned(),
        |kind| kind_name(language, world, kind).to_owned(),
    )
}

fn index(world: &World, row: u64) -> Option<usize> {
    row.checked_sub(1)
        .and_then(|at| usize::try_from(at).ok())
        .filter(|&at| at < world.pickup_rules().len())
}

/// Test the pattern alone, even for an inactive or excluding rule. Catalog
/// order keeps the selected row stable across translations and reloads.
fn matching<'a>(world: &'a World<'_>, pattern: &'a str) -> impl Iterator<Item = Item> + 'a {
    let data = world.map().catalog();
    data.item_ids()
        .filter_map(move |id| data.item_kind(id))
        .filter(move |&kind| world.pickup_rule_matches(pattern, kind))
}

fn preview(world: &World, row: u64, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let mut list = ListPanel::new(PANEL.id, tr("규칙 테스트하기", "Test rule"));
    let Some(index) = index(world, row) else {
        return list;
    };
    let pattern = &world.pickup_rules()[index].pattern;
    list.rows = matching(world, pattern)
        .zip(1_u64..)
        .map(|(kind, n)| {
            let mut row = PanelRow::new(
                n,
                [n.to_string(), kind_name(language, world, kind).to_owned()],
            );
            row.terms.push(world.item_id(kind).to_owned());
            row
        })
        .collect();
    let count = list.rows.len();
    let label = shown(world, language, pattern);
    list.title = format!(
        "{} {count} · {label}",
        tr("일치하는 물품", "Matching items")
    );
    if count == 0 {
        list.empty = Some(tr("일치하는 물품이 없습니다.", "No items match this rule.").into());
    }
    list
}

/// Both the scenario manager and the compact BN import menu control this
/// option. The starting pickup policy still decides what an empty list does.
fn switchable_panel(world: &World, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let rules = world.pickup_rules();
    let enabled = world.auto_pickup_enabled();
    let title = if !enabled {
        tr("자동 줍기 꺼짐", "Auto pickup OFF")
    } else if !world.manual_pickup() && !rules.iter().any(|rule| rule.enabled) {
        tr("자동 줍기 켜짐 · 모든 물품", "Auto pickup ON · all items")
    } else if rules.iter().any(|rule| rule.enabled && !rule.exclude) {
        tr(
            "자동 줍기 켜짐 · 포함 규칙 적용",
            "Auto pickup ON · included items",
        )
    } else {
        tr(
            "자동 줍기 켜짐 · 포함 규칙 없음",
            "Auto pickup ON · no include rules",
        )
    };
    let mut list = ListPanel::new(PANEL.id, title);
    list.switched = Some(enabled);
    let toggle = if enabled {
        tr("자동 줍기 끄기", "Turn off auto pickup")
    } else {
        tr("자동 줍기 켜기", "Turn on auto pickup")
    };
    list.whole_action(OPTION, toggle);
    list
}

fn manager(world: &World, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let rules = world.pickup_rules();
    let mut list = switchable_panel(world, language);
    if rules.is_empty() {
        list.empty = Some(tr("규칙을 추가하세요.", "Add a rule to get started.").into());
    }
    for (rule, id) in rules.iter().zip(1_u64..) {
        let mode = if rule.exclude {
            tr("제외", "Exclude")
        } else {
            tr("포함", "Include")
        };
        let state = if rule.enabled {
            tr("활성", "Enabled")
        } else {
            tr("비활성", "Disabled")
        };
        let mut row = PanelRow::new(
            id,
            [
                id.to_string(),
                shown(world, language, &rule.pattern),
                mode.into(),
                state.into(),
            ],
        );
        row.terms.push(rule.pattern.clone());
        row.tone = (!rule.enabled).then_some(crate::view::marks::Tone::Muted);
        row.detail = tr(
            "여러 규칙에 일치하면 아래쪽 규칙을 따릅니다.",
            "When several rules match, the last one wins.",
        )
        .into();
        list.rows.push(row);
    }
    list.whole_action(ADD, tr("규칙 추가", "Add rule"));
    list.whole_action(FROM_ITEM, tr("물품에서 추가", "Add from item"));
    if index(world, menu.row.unwrap_or(1)).is_some() {
        list.action(EDIT, tr("규칙 편집", "Edit rule"));
        list.action(MODE, tr("포함/제외", "Include/exclude"));
        list.action(ENABLE, tr("활성화", "Enable"));
        list.action(DISABLE, tr("비활성화", "Disable"));
        list.action(COPY, tr("복사", "Copy"));
        list.action(DELETE, tr("삭제", "Remove"));
        list.action(HIGHER, tr("우선순위 높이기", "Raise priority"));
        list.action(LOWER, tr("우선순위 낮추기", "Lower priority"));
        list.action(TEST, tr("규칙 테스트하기", "Test rule"));
    }
    list
}

fn list(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    if let Some(page) = menu.pages.last() {
        if page.key == ITEMS_PAGE {
            return items(game, language);
        }
        if page.key == MATCHES_PAGE && game.mission.scenario_world() {
            return preview(world, page.row, language);
        }
    }
    if game.mission.scenario_world() {
        return manager(world, menu, language);
    }
    let rules = world.pickup_rules();
    let mut list = if game.mission.bn_world().is_some() {
        switchable_panel(world, language)
    } else {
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
        ListPanel::new(PANEL.id, title)
    };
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
                shown(world, language, &rule.pattern),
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

impl PanelMenu {
    /// Only a live rule can own an edit or a test page. Restoring a
    /// result must never treat its catalog position as a rule number.
    pub(super) fn valid_pickup_rules(&self, game: &Session) -> bool {
        if self.id != PANEL.id || !game.mission.scenario_world() {
            return true;
        }
        if self.cursor.is_some() {
            return false;
        }
        let world = &game.mission.world;
        let row = self.row.unwrap_or(0);
        let edit = self.edit.as_ref().filter(|edit| !edit.is_filter());
        match self.pages.as_slice() {
            [] => {
                (row == 0 || index(world, row).is_some())
                    && edit.map_or(true, |edit| {
                        edit.limit == LIMIT
                            && edit.field == if row == 0 { FIELD } else { EDIT_FIELD }
                    })
            }
            [page] if page.key == ITEMS_PAGE && page.row == 0 => {
                edit.is_none()
                    && (row == 0 || items(game, Language::En).rows.iter().any(|it| it.id == row))
            }
            [page] if page.key == MATCHES_PAGE => {
                let Some(source) = index(world, page.row) else {
                    return false;
                };
                let rule = &world.pickup_rules()[source];
                edit.is_none() && (row == 0 || row <= matching(world, &rule.pattern).count() as u64)
            }
            _ => false,
        }
    }
}

/// BN keeps the changed rule selected. The replay records the original
/// row so that moving a rule never changes which one the command refers to.
pub(super) fn next_row(world: &World, row: u64, deed: &Deed) -> u64 {
    let last = world.pickup_rules().len() as u64;
    match deed {
        Deed::Text { field, text } if field == FIELD && !text.trim().is_empty() => last + 1,
        Deed::Act(COPY) => last + 1,
        Deed::Act(DELETE) => row.min(last.saturating_sub(1)),
        // BN MOVE_RULE_UP ('+') increases priority. The last matching rule wins.
        Deed::Act(HIGHER) => row.saturating_add(1).min(last),
        Deed::Act(LOWER) => row.saturating_sub(1).max(1),
        _ => row,
    }
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let scenario = game.mission.scenario_world();
    let has_option = scenario || game.mission.bn_world().is_some();
    let world = &mut game.mission.world;
    let selected = index(world, row);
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
        Deed::Act(OPTION) if has_option && row == 0 => {
            world.set_auto_pickup_enabled(!world.auto_pickup_enabled())?;
            Ok(Step::Changed)
        }
        Deed::Act(EDIT) if scenario => {
            let rule = &world.pickup_rules()[selected.context("no such rule")?];
            Ok(Step::Text {
                field: EDIT_FIELD,
                label: ("규칙 편집 (*, ?)", "Edit rule (*, ?)"),
                text: rule.pattern.clone(),
                limit: LIMIT,
            })
        }
        Deed::Text { field, text } if scenario && field == EDIT_FIELD => {
            let mut rules = world.pickup_rules().to_vec();
            let rule = &mut rules[selected.context("no such rule")?];
            let pattern = text.trim();
            if pattern.is_empty() || pattern == rule.pattern {
                return Ok(Step::Free);
            }
            rule.pattern = pattern.into();
            world.set_pickup_rules(rules)?;
            Ok(Step::Changed)
        }
        Deed::Act(TEST) if scenario => {
            selected.context("no such rule")?;
            Ok(Step::Page(MATCHES_PAGE))
        }
        Deed::Act(COPY) if scenario => {
            let rule = world.pickup_rules()[selected.context("no such rule")?].clone();
            world.add_pickup_rule(rule)?;
            Ok(Step::Changed)
        }
        Deed::Act(key @ (ENABLE | DISABLE)) if scenario => {
            let i = selected.context("no such rule")?;
            if world.pickup_rules()[i].enabled == (*key == ENABLE) {
                return Ok(Step::Free);
            }
            world.toggle_pickup_rule(i)?;
            Ok(Step::Changed)
        }
        Deed::Act(HIGHER | LOWER) if scenario => {
            let from = selected.context("no such rule")?;
            let to = index(world, next_row(world, row, deed)).context("no such rule")?;
            if from == to {
                return Ok(Step::Free);
            }
            let mut rules = world.pickup_rules().to_vec();
            rules.swap(from, to);
            world.set_pickup_rules(rules)?;
            Ok(Step::Changed)
        }
        Deed::Act(FROM_ITEM) => Ok(Step::Page(ITEMS_PAGE)),
        Deed::Act(ADD) => Ok(Step::Text {
            field: FIELD,
            label: ("물품 이름 (*, ?)", "Item name (*, ?)"),
            text: String::new(),
            limit: LIMIT,
        }),
        Deed::Text { field, text } if field == FIELD => {
            let pattern = text.trim();
            if scenario && pattern.is_empty() {
                return Ok(Step::Free);
            }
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
            world.remove_pickup_rule(selected.context("no such rule")?)?;
            Ok(Step::Changed)
        }
        Deed::Act(TOGGLE) => {
            world.toggle_pickup_rule(selected.context("no such rule")?)?;
            Ok(Step::Changed)
        }
        Deed::Act(MODE) => {
            let index = selected.context("no such rule")?;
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
