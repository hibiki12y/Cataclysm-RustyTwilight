//! The BN picker is presentation state. Only a successful craft records a
//! command, using the ordinal in the original, unfiltered list of recipes.

use std::collections::BTreeSet;

use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    crafting::{Recipe, RecipeCatalog, RecipeCategory},
    DamageType, Described, Named,
};
use serde::{Deserialize, Serialize};

use super::{CraftMenu, Entry, Mission, Mode, Session};
use crate::{
    translate::Tongue,
    view::{screen::unprintable, Language},
};

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Browser {
    category: String,
    subcategory: String,
    quantity: bool,
    show_all: bool,
    result: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_filter: Option<String>,
    /// Recipes that nobody has read yet stand above the others.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unread_first: bool,
    /// What the cursor has read in this list. BN sorts a list only when it
    /// opens, so these stay where they were until then.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    passed: BTreeSet<String>,
}

impl Browser {
    fn new(tab: &RecipeCategory) -> Self {
        Self {
            category: tab.id.clone(),
            subcategory: tab.subcategories[0].clone(),
            quantity: false,
            show_all: false,
            result: false,
            previous_filter: None,
            unread_first: false,
            passed: BTreeSet::new(),
        }
    }

    fn tab<'a>(&self, catalog: &'a RecipeCatalog) -> Option<&'a RecipeCategory> {
        catalog
            .categories
            .iter()
            .find(|tab| tab.id == self.category)
    }

    fn switch_tab(&mut self, catalog: &RecipeCatalog, forward: bool) -> Result<()> {
        let tabs = &catalog.categories;
        let index = tabs
            .iter()
            .position(|tab| tab.id == self.category)
            .context("unknown recipe category")?;
        let next = &tabs[cycle(index, tabs.len(), forward)];
        self.category.clone_from(&next.id);
        self.subcategory.clone_from(&next.subcategories[0]);
        Ok(())
    }
}

fn cycle(index: usize, count: usize, forward: bool) -> usize {
    (index + if forward { 1 } else { count - 1 }) % count
}

fn legal_query(s: &str) -> bool {
    s.len() <= 64 && !s.chars().any(unprintable)
}

#[derive(Clone, Copy)]
enum Cmp {
    Eq,
    Gt,
    Ge,
    Lt,
    Le,
}

impl Cmp {
    fn test_i64(self, left: i64, right: i64) -> bool {
        match self {
            Self::Eq => left == right,
            Self::Gt => left > right,
            Self::Ge => left >= right,
            Self::Lt => left < right,
            Self::Le => left <= right,
        }
    }

    fn test(self, left: i32, right: i32) -> bool {
        self.test_i64(i64::from(left), i64::from(right))
    }
}

fn known_filter_prefix(prefix: &str) -> bool {
    matches!(
        prefix,
        "t" | "c"
            | "Q"
            | "s"
            | "p"
            | "r"
            | "m"
            | "q"
            | "b"
            | "dt"
            | "db"
            | "dc"
            | "dp"
            | "pb"
            | "pc"
            | "pbl"
            | "pa"
            | "pf"
            | "pe"
            | "w"
            | "st"
            | "en"
            | "d"
    )
}

type FilterTerm<'a> = (&'a str, &'a str, Option<(Cmp, i32)>);

fn parse_filter_term(term: &str) -> Option<FilterTerm<'_>> {
    let prefix_len = term.bytes().take_while(|b| b.is_ascii_alphabetic()).count();
    if !(1..=3).contains(&prefix_len) {
        return None;
    }
    let (prefix, rest) = term.split_at(prefix_len);
    if !known_filter_prefix(prefix) {
        return None;
    }
    let (txt, tail) = match rest.strip_prefix(':') {
        Some(after_colon) => {
            if let Some((pos, op, op_len)) = find_cmp(after_colon) {
                let rhs = &after_colon[pos + op_len..];
                if let Some(num) = parse_cmp_num(rhs) {
                    return Some((prefix, after_colon[..pos].trim(), Some((op, num))));
                }
            }
            (after_colon.trim(), "")
        }
        None => ("", rest),
    };
    let cmp = if tail.is_empty() {
        None
    } else {
        let (pos, op, op_len) = find_cmp(tail)?;
        if pos != 0 {
            return None;
        }
        let num = parse_cmp_num(&tail[op_len..])?;
        Some((op, num))
    };
    if txt.is_empty() && cmp.is_none() {
        return None;
    }
    Some((prefix, txt, cmp))
}

fn find_cmp(s: &str) -> Option<(usize, Cmp, usize)> {
    let bytes = s.as_bytes();
    for i in 0..bytes.len() {
        let hit = match bytes[i] {
            b'>' if bytes.get(i + 1) == Some(&b'=') => Some((Cmp::Ge, 2)),
            b'<' if bytes.get(i + 1) == Some(&b'=') => Some((Cmp::Le, 2)),
            b'>' => Some((Cmp::Gt, 1)),
            b'<' => Some((Cmp::Lt, 1)),
            b'=' => Some((Cmp::Eq, 1)),
            _ => None,
        };
        if let Some((op, len)) = hit {
            if parse_cmp_num(&s[i + len..]).is_some() {
                return Some((i, op, len));
            }
        }
    }
    None
}

fn parse_cmp_num(s: &str) -> Option<i32> {
    let s = s.trim();
    if s.is_empty() || s.len() > 9 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn query_is_yes(value: &str) -> bool {
    matches!(
        value.to_lowercase().as_str(),
        "y" | "yes" | "true" | "1" | "예"
    )
}

/// Apply comma-separated BN crafting filters in order. A leading minus
/// excludes matching results. Prefixes stay case-sensitive so `Q:` checks
/// required qualities while `q:` checks resulting-item qualities.
fn matches_query(mission: &Mission, recipe: &Recipe, query: &str) -> bool {
    let data = mission.world.map().catalog();
    let recipes = mission.recipes();
    let en = Language::En;
    let ko = Tongue::message_korean();
    query
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .all(|part| {
            let (reject, term) = part
                .strip_prefix('-')
                .map_or((false, part), |s| (true, s.trim()));
            let parsed = parse_filter_term(term);
            let value_lower = parsed.map_or(term, |(_, txt, _)| txt).to_lowercase();
            let value = value_lower.as_str();
            let cmp = parsed.and_then(|(_, _, c)| c);
            let cmp_ok = |n: i32| cmp.map_or(true, |(op, rhs)| op.test(n, rhs));
            let text = |s: &str| value.is_empty() || s.to_lowercase().contains(value);
            let source =
                |id: &str| text(id) || data.item_definition(id).is_some_and(|def| text(&def.name));
            let item = |id: &str| source(id) || text(ko.item_name_by_id(data, id));
            let skill = |id: &str| {
                text(id)
                    || text(en.skill(id))
                    || text(en.named(data, Named::Skill, id))
                    || text(ko.skill(id))
                    || text(ko.named(data, Named::Skill, id))
            };
            let quality = |id: &str| {
                text(id)
                    || text(en.named(data, Named::Quality, id))
                    || text(ko.named(data, Named::Quality, id))
            };
            let def = data.item_definition(&recipe.result);
            let kind = data.item_kind(&recipe.result);
            let num_cmp = |n: i32| cmp.is_some_and(|(op, rhs)| op.test(n, rhs));
            let guard = |hit: DamageType| {
                kind.and_then(|k| mission.world.armor_profile(k))
                    .is_some_and(|p| num_cmp(i32::from(p.resistance(hit, 0))))
            };
            let found = match parsed.map(|(prefix, _, _)| prefix) {
                Some("t") => recipe
                    .requirements
                    .tools
                    .iter()
                    .flatten()
                    .any(|c| item(&c.id) && cmp_ok(c.count)),
                Some("c") => recipe
                    .requirements
                    .components
                    .iter()
                    .flatten()
                    .any(|c| item(&c.id) && cmp_ok(c.count)),
                Some("Q") => recipe
                    .requirements
                    .qualities
                    .iter()
                    .flatten()
                    .any(|q| quality(&q.id) && cmp_ok(i32::from(q.level))),
                Some("q") => recipes.is_some_and(|cat| {
                    cat.qualities(&recipe.result)
                        .any(|(id, level)| quality(id) && cmp_ok(i32::from(level)))
                }),
                Some("b") => recipe
                    .byproducts
                    .iter()
                    .any(|(id, &n)| item(id) && cmp_ok(n.min(i32::MAX as u32) as i32)),
                Some("p") => recipe
                    .skill_used
                    .as_deref()
                    .is_some_and(|id| skill(id) && cmp_ok(i32::from(recipe.difficulty))),
                Some("s") => {
                    recipe
                        .skill_used
                        .as_deref()
                        .is_some_and(|id| skill(id) && cmp_ok(i32::from(recipe.difficulty)))
                        || recipe
                            .required_skills
                            .iter()
                            .any(|(id, &level)| skill(id) && cmp_ok(i32::from(level)))
                }
                Some("r") => {
                    recipes.is_some_and(|cat| cat.is_reversible(&recipe.id)) == query_is_yes(value)
                }
                Some("m") => mission.knows_recipe(&recipe.id) == query_is_yes(value),
                Some("dt") => def.is_some_and(|d| num_cmp(d.bashing + d.cutting)),
                Some("db") => def.is_some_and(|d| num_cmp(d.bashing)),
                Some("dc") => def.is_some_and(|d| {
                    let cut = if d.edge_type() == DamageType::Cut {
                        d.cutting
                    } else {
                        0
                    };
                    num_cmp(cut)
                }),
                Some("dp") => def.is_some_and(|d| {
                    let pierce = if d.edge_type() == DamageType::Stab {
                        d.cutting
                    } else {
                        0
                    };
                    num_cmp(pierce)
                }),
                Some("pb") => guard(DamageType::Bash),
                Some("pc") => guard(DamageType::Cut),
                Some("pbl") => guard(DamageType::Bullet),
                Some("pa") => guard(DamageType::Acid),
                Some("pf") => guard(DamageType::Heat),
                Some("pe") => kind
                    .and_then(|k| mission.world.armor_profile(k))
                    .is_some_and(|p| num_cmp(i32::from(p.environmental_protection(0)))),
                Some("w") => {
                    kind.and_then(|k| mission.world.armor_stats(k)).is_some()
                        && def.is_some_and(|d| num_cmp(i32::from(d.warmth)))
                }
                Some("st") => def.is_some_and(|d| {
                    cmp.is_some_and(|(op, rhs)| {
                        op.test_i64(d.storage_ml as i64, i64::from(rhs) * 1000)
                    })
                }),
                Some("en") => kind
                    .and_then(|k| mission.world.armor_stats(k))
                    .is_some_and(|s| num_cmp(i32::from(s.encumbrance))),
                Some("d") => {
                    en.catalog_description(data, Described::Item, &recipe.result)
                        .is_some_and(|desc| text(&desc))
                        || ko
                            .catalog_description(data, Described::Item, &recipe.result)
                            .is_some_and(|desc| text(&desc))
                }
                _ => {
                    text(&recipe.id)
                        || source(&recipe.result)
                        || text(ko.result_name(&mission.world, recipe))
                }
            };
            found != reject
        })
}

impl CraftMenu {
    pub(crate) const MAX_BATCH: u16 = 50;

    pub(crate) fn browsing(&self) -> bool {
        self.browser.is_some()
    }

    pub(crate) fn recipe_prompt(&self) -> bool {
        self.browsing() && (self.editing || self.inspecting_result())
    }

    pub(crate) fn choosing_batch(&self) -> bool {
        self.browser.as_ref().is_some_and(|b| b.quantity)
    }

    pub(crate) fn inspecting_result(&self) -> bool {
        self.browser.as_ref().is_some_and(|b| b.result)
    }

    pub(crate) fn shows_unavailable(&self) -> bool {
        self.browser.as_ref().is_some_and(|b| b.show_all)
    }

    pub(crate) fn sorts_unread(&self) -> bool {
        self.browser.as_ref().is_some_and(|b| b.unread_first)
    }

    pub(crate) fn selected_tab(&self) -> Option<(&str, &str)> {
        self.browser
            .as_ref()
            .map(|b| (b.category.as_str(), b.subcategory.as_str()))
    }

    pub(crate) fn recipe_choices<'a>(&self, mission: &Mission<'a>) -> Vec<&'a Recipe> {
        if self.shows_unavailable() {
            return mission
                .recipes()
                .into_iter()
                .flat_map(|c| c.recipes.values())
                .collect();
        }
        Self::default().rows(mission)
    }

    pub(crate) fn display_rows<'a>(&self, session: &Session<'a>) -> Vec<&'a Recipe> {
        self.listed(session, false)
    }

    /// How many recipes of this list the player has hidden.
    pub(crate) fn hidden_count(&self, session: &Session) -> usize {
        match &self.browser {
            Some(browser)
                if !session.scenario_controls.hidden_recipes.is_empty()
                    && (browser.subcategory != "CSC_*_HIDDEN" || !self.filter.is_empty()) =>
            {
                self.listed(session, true).len()
            }
            _ => 0,
        }
    }

    /// The recipes that the list shows, or those that it leaves out as hidden.
    fn listed<'a>(&self, session: &Session<'a>, hidden: bool) -> Vec<&'a Recipe> {
        let mission = &session.mission;
        let Some(browser) = &self.browser else {
            return self.rows(mission);
        };
        let prefs = &session.scenario_controls;
        let mut rows = self.recipe_choices(mission);
        let sub = browser.subcategory.as_str();
        let hidden = hidden != (self.filter.is_empty() && sub == "CSC_*_HIDDEN");
        let query = self.filter.trim();
        rows.retain(|recipe| {
            if prefs.hidden_recipes.contains(&recipe.id) != hidden {
                return false;
            }
            if !query.is_empty() {
                return matches_query(mission, recipe, query);
            }
            match sub {
                "CSC_*_FAVORITE" => prefs.favorite_recipes.contains(&recipe.id),
                "CSC_*_HIDDEN" => true,
                "CSC_*_RECENT" => prefs.recent_recipes.contains(&recipe.id),
                _ => {
                    recipe.category == browser.category
                        && (sub == "CSC_ALL" || recipe.subcategory == sub)
                }
            }
        });
        if query.is_empty() && sub == "CSC_*_RECENT" {
            rows.sort_by_key(|r| prefs.recent_recipes.iter().position(|id| id == &r.id));
        } else if !query.is_empty() {
            if let Some(i) = rows.iter().position(|r| r.id.eq_ignore_ascii_case(query)) {
                rows[..=i].rotate_right(1);
            }
        }
        if browser.unread_first && (sub != "CSC_*_RECENT" || !query.is_empty()) {
            rows.sort_by_cached_key(|r| {
                let read = prefs.read_recipes.contains(&r.id) && !browser.passed.contains(&r.id);
                read || !mission.can_follow(&r.id)
            });
        }
        rows
    }

    pub(crate) fn valid_for(&self, session: &Session, mode: Mode) -> bool {
        let Some(browser) = &self.browser else {
            return self.valid(&session.mission, mode);
        };
        let mission = &session.mission;
        if !mission.scenario_world()
            || mission.phase.finished()
            || mode != Mode::Crafting
            || mission.world.current_craft().is_some()
            || self.entry != Entry::None
            || !(1..=Self::MAX_BATCH).contains(&self.batch)
            || (!browser.quantity && self.batch != 1)
            || !legal_query(&self.filter)
            || self.editing != browser.previous_filter.is_some()
            || browser
                .previous_filter
                .as_deref()
                .is_some_and(|text| !legal_query(text))
            || self.editing
                && (browser.quantity || browser.result || self.index != 0 || self.detail != 0)
            || !browser
                .passed
                .is_subset(&session.scenario_controls.read_recipes)
            || !mission
                .recipes()
                .and_then(|c| browser.tab(c))
                .is_some_and(|tab| tab.subcategories.contains(&browser.subcategory))
        {
            return false;
        }
        let rows = self.display_rows(session);
        if let Some(recipe) = rows.get(self.index) {
            self.detail < Self::detail_count(recipe).max(1)
        } else {
            rows.is_empty()
                && self.index == 0
                && self.detail == 0
                && !browser.quantity
                && !browser.result
        }
    }

    fn reset_selection(&mut self) {
        self.index = 0;
        self.detail = 0;
        self.batch = 1;
        if let Some(browser) = &mut self.browser {
            browser.quantity = false;
            browser.result = false;
            browser.passed.clear();
        }
    }

    fn edit_query(&mut self, key: char) -> Result<()> {
        let browser = self.browser.as_mut().context("missing recipe browser")?;
        match key {
            '\n' => {
                self.editing = false;
                browser.previous_filter = None;
            }
            '\u{1b}' => {
                self.editing = false;
                self.filter = browser.previous_filter.take().unwrap_or_default();
            }
            '\u{8}' => {
                self.filter.pop();
            }
            ch if !unprintable(ch) && self.filter.len() + ch.len_utf8() <= 64 => {
                self.filter.push(ch)
            }
            _ => bail!("invalid recipe search"),
        }
        Ok(())
    }
}

impl Session<'_> {
    /// A pointer selects a stable id in the current recipe list. It never
    /// pays for a craft, even on a repeated click or a stale batch row.
    pub(in crate::controls) fn recipe_pick(&mut self, pick: &str) -> Result<()> {
        let menu = &self.crafting;
        ensure!(
            self.mission.scenario_world()
                && !self.mission.phase.finished()
                && self.mode == Mode::Crafting
                && menu.browsing()
                && !menu.recipe_prompt(),
            "recipe list is closed"
        );
        let catalog = self.mission.recipes().context("missing recipes")?;
        if let Some(value) = pick.strip_prefix("batch/") {
            let (count, id) = value.split_once('/').context("invalid batch")?;
            let count = count.parse::<u16>()?;
            ensure!(
                menu.choosing_batch()
                    && (1..=CraftMenu::MAX_BATCH).contains(&count)
                    && menu
                        .display_rows(self)
                        .get(menu.index)
                        .is_some_and(|r| r.id == id),
                "invalid recipe quantity"
            );
            self.crafting.batch = count;
            self.crafting.detail = 0;
            return Ok(());
        }
        ensure!(!menu.choosing_batch(), "finish choosing the quantity first");
        if let Some(id) = pick.strip_prefix("tab/") {
            let tab = catalog
                .categories
                .iter()
                .find(|c| c.id == id)
                .context("invalid recipe category")?;
            let browser = self.crafting.browser.as_mut().unwrap();
            browser.category.clone_from(&tab.id);
            browser.subcategory.clone_from(&tab.subcategories[0]);
            self.crafting.filter.clear();
            self.crafting.reset_selection();
        } else if let Some(value) = pick.strip_prefix("sub/") {
            let (category, id) = value.split_once('/').context("invalid subcategory")?;
            let tab = menu
                .browser
                .as_ref()
                .and_then(|b| b.tab(catalog))
                .context("missing recipe category")?;
            ensure!(
                menu.filter.is_empty()
                    && category == tab.id
                    && tab.subcategories.iter().any(|s| s == id),
                "invalid recipe subcategory"
            );
            self.crafting.browser.as_mut().unwrap().subcategory = id.to_owned();
            self.crafting.reset_selection();
        } else if let Some(id) = pick.strip_prefix("row/") {
            let index = menu
                .display_rows(self)
                .iter()
                .position(|r| r.id == id)
                .context("recipe is not in this list")?;
            self.crafting.index = index;
            self.crafting.detail = 0;
            self.read_recipe(id);
        } else {
            bail!("unknown recipe choice");
        }
        Ok(())
    }

    fn read_recipe(&mut self, id: &str) {
        if self.mission.can_follow(id) && self.scenario_controls.read_recipes.insert(id.to_owned())
        {
            if let Some(browser) = &mut self.crafting.browser {
                browser.passed.insert(id.to_owned());
            }
        }
    }

    /// Keep the cursor on a recipe that took another place in the list.
    fn follow_recipe(&mut self, id: &str) {
        let rows = self.crafting.display_rows(self);
        if let Some(index) = rows.iter().position(|r| r.id == id) {
            self.crafting.index = index;
        }
    }

    /// Whether `V` can ask before it marks recipes as read.
    pub(crate) fn can_mark_recipes(&self) -> bool {
        self.mode == Mode::Crafting
            && self.crafting.browsing()
            && !self.crafting.recipe_prompt()
            && !self.crafting.choosing_batch()
    }

    /// The recipes that `V` marks: the new ones of this list, or every known
    /// recipe once the list has none.
    fn unread_here(&self) -> Vec<&str> {
        self.crafting
            .display_rows(self)
            .into_iter()
            .map(|recipe| recipe.id.as_str())
            .filter(|id| {
                !self.scenario_controls.read_recipes.contains(*id) && self.mission.can_follow(id)
            })
            .collect()
    }

    pub(crate) fn marks_all_recipes(&self) -> bool {
        self.unread_here().is_empty()
    }

    /// MARK_ALL_RECIPES_READ, after the player said yes.
    pub(crate) fn mark_recipes_read(&mut self) {
        if !self.can_mark_recipes() {
            return;
        }
        let mut ids: Vec<String> = self.unread_here().into_iter().map(Into::into).collect();
        if ids.is_empty() {
            let known = CraftMenu::default().rows(&self.mission);
            ids = known.into_iter().map(|r| r.id.clone()).collect();
        }
        for id in &ids {
            self.read_recipe(id);
        }
    }

    /// Preserve the classic menu for old saves, replays and an interrupted job.
    pub(in crate::controls) fn begin_recipe_browser(&mut self) -> Result<()> {
        self.begin_craft()?;
        if self.mission.world.current_craft().is_none() {
            self.crafting.browser = self
                .mission
                .recipes()
                .and_then(|r| r.categories.first())
                .map(Browser::new);
        }
        Ok(())
    }

    fn switch_subcategory(&mut self, catalog: &RecipeCatalog, forward: bool) -> Result<()> {
        let menu = &self.crafting;
        if menu.choosing_batch() || !menu.filter.is_empty() {
            return Ok(());
        }
        let browser = menu.browser.as_ref().context("missing recipe browser")?;
        let tab = browser.tab(catalog).context("unknown recipe category")?;
        let subs = &tab.subcategories;
        let mut pos = subs
            .iter()
            .position(|s| *s == browser.subcategory)
            .context("unknown recipe subcategory")?;
        for _ in 0..subs.len() {
            pos = cycle(pos, subs.len(), forward);
            self.crafting
                .browser
                .as_mut()
                .unwrap()
                .subcategory
                .clone_from(&subs[pos]);
            if subs[pos] == "CSC_ALL" || !self.crafting.display_rows(self).is_empty() {
                break;
            }
        }
        self.crafting.reset_selection();
        Ok(())
    }

    pub(super) fn browser_key(&mut self, key: char) -> Result<()> {
        if self.crafting.editing {
            return self.crafting.edit_query(key);
        }
        let catalog = self.mission.recipes().context("missing recipes")?;
        if self.crafting.inspecting_result() {
            ensure!(
                matches!(key, 'e' | '\u{1b}' | '.'),
                "close the product details first"
            );
            self.crafting.browser.as_mut().unwrap().result = false;
            return Ok(());
        }
        match key {
            '[' | ']' => {
                self.crafting
                    .browser
                    .as_mut()
                    .unwrap()
                    .switch_tab(catalog, key == ']')?;
                self.crafting.reset_selection();
                return Ok(());
            }
            'h' | 'l' => return self.switch_subcategory(catalog, key == 'l'),
            '/' | '=' | 'u' => {
                let menu = &mut self.crafting;
                menu.reset_selection();
                let browser = menu.browser.as_mut().unwrap();
                match key {
                    '/' => {
                        menu.editing = true;
                        browser.previous_filter = Some(std::mem::take(&mut menu.filter));
                    }
                    '=' => menu.filter.clear(),
                    _ => browser.show_all = !browser.show_all,
                }
                return Ok(());
            }
            _ => {}
        }
        let rows = self.crafting.display_rows(self);
        let menu = &mut self.crafting;
        let recipe = rows.get(menu.index).context("select a recipe")?;
        let browser = menu.browser.as_mut().unwrap();
        match key {
            'j' | 'k' | 's' | 'w' => {
                let down = matches!(key, 'j' | 's');
                if browser.quantity {
                    menu.batch = cycle(
                        usize::from(menu.batch - 1),
                        usize::from(CraftMenu::MAX_BATCH),
                        down,
                    ) as u16
                        + 1;
                } else {
                    menu.index = cycle(menu.index, rows.len(), down);
                    let id = &rows[menu.index].id;
                    self.read_recipe(id);
                }
                self.crafting.detail = 0;
            }
            'a' | 'd' | '{' | '}' => {
                let step = if matches!(key, 'a' | 'd') { 3 } else { 1 };
                menu.detail = if matches!(key, 'a' | '{') {
                    menu.detail.saturating_sub(step)
                } else {
                    (menu.detail + step).min(CraftMenu::detail_count(recipe).saturating_sub(3))
                };
            }
            'b' => {
                browser.quantity = !browser.quantity;
                menu.batch = 1;
                menu.detail = 0;
            }
            'e' => browser.result = true,
            'v' => {
                let id = recipe.id.as_str();
                if self.scenario_controls.read_recipes.remove(id) {
                    browser.passed.remove(id);
                    self.follow_recipe(id);
                } else {
                    self.read_recipe(id);
                }
            }
            'U' => {
                browser.unread_first = !browser.unread_first;
                self.follow_recipe(&recipe.id);
            }
            '*' | '!' => {
                let id = recipe.id.clone();
                let ids = if key == '*' {
                    &mut self.scenario_controls.favorite_recipes
                } else {
                    &mut self.scenario_controls.hidden_recipes
                };
                if !ids.remove(&id) {
                    ids.insert(id);
                }
                menu.detail = 0;
                menu.batch = 1;
                browser.quantity = false;
                let count = self.crafting.display_rows(self).len();
                self.crafting.index = self.crafting.index.min(count.saturating_sub(1));
            }
            '.' => {
                let id = recipe.id.clone();
                let ordinal = CraftMenu::default()
                    .rows(&self.mission)
                    .iter()
                    .position(|r| r.id == id)
                    .context("the recipe is not available")?
                    + 1;
                let batch = menu.batch;
                self.start_selected_craft(id, batch, ordinal)?;
            }
            _ => bail!("choose a recipe or close the browser"),
        }
        Ok(())
    }
}

#[cfg(test)]
mod issue_tests {
    use crate::{
        client::{
            tests::{shelter, Table},
            Command, Input,
        },
        controls::Session,
    };

    fn search(desk: &mut Table, game: &mut Session<'static>, text: &str) {
        desk.press(Input::Char('/'), game);
        desk.done(Command::Text { text: text.into() }, game);
        desk.press(Input::Enter, game);
    }

    /// What: crafting filters `p:`, `s:`, and `Q:` match visible English and
    /// Korean skill/quality display names (case-insensitively) as well as IDs,
    /// preserving exclusions and combined filters without advancing time.
    /// Why: issue #300 showed players copying visible names from recipe details
    /// got zero matches.
    /// How: open crafting in the shelter and query `sheet` via IDs, EN/KO names,
    /// exclusions, and combined filters.
    #[test]
    fn recipe_filters_match_visible_skill_and_quality_names() {
        let mut game = shelter();
        let before = game.mission.world.elapsed_moves();
        let mut desk = Table::new(&game);
        desk.done(Command::Action { id: "craft".into() }, &mut game);

        let ids = |desk: &mut Table, game: &mut Session<'static>, query: &str| {
            search(desk, game, query);
            game.crafting
                .display_rows(game)
                .into_iter()
                .map(|r| r.id.clone())
                .collect::<Vec<_>>()
        };

        let p_id = ids(&mut desk, &mut game, "p:tailor");
        assert!(p_id.contains(&"sheet".to_owned()));
        assert_eq!(ids(&mut desk, &mut game, "p:Tailoring"), p_id);
        assert_eq!(ids(&mut desk, &mut game, "p:재봉"), p_id);

        let s_id = ids(&mut desk, &mut game, "s:tailor");
        assert!(s_id.contains(&"sheet".to_owned()));
        assert_eq!(ids(&mut desk, &mut game, "s:Tailoring"), s_id);
        assert_eq!(ids(&mut desk, &mut game, "s:재봉"), s_id);

        let q_id = ids(&mut desk, &mut game, "Q:CUT");
        assert!(q_id.contains(&"sheet".to_owned()));
        assert_eq!(ids(&mut desk, &mut game, "Q:cutting"), q_id);
        assert_eq!(ids(&mut desk, &mut game, "Q:절단"), q_id);

        let combo = ids(&mut desk, &mut game, "p:Tailoring,Q:절단");
        assert!(combo.contains(&"sheet".to_owned()));
        let excluded = ids(&mut desk, &mut game, "p:Tailoring,-Q:cutting");
        assert!(!excluded.contains(&"sheet".to_owned()));
        assert_eq!(game.mission.world.elapsed_moves(), before);
        assert_eq!(game.commands(), "");
    }

    /// What: crafting filter supports case-sensitive `Q:` (required quality)
    /// vs `q:` (resulting-item quality), numeric comparison operators
    /// (`=`, `>`, `<`, `>=`, `<=`), and the BN prefixes `r:`, `b:`,
    /// `dt`/`db`/`dc`/`dp`, `pb`/`pc`/`pbl`/`pa`/`pf`/`pe`, `w`, `st`, `en`,
    /// and `d:` (#526).
    /// Why: `matches_query` previously lowercased the whole query, matched `q:`
    /// against required qualities, ignored numeric operators, and dropped 10
    /// BN filter prefixes.
    /// How: show unavailable recipes in the shelter and assert exact hits and
    /// exclusions across each prefix family without advancing time.
    #[test]
    fn recipe_filters_support_case_sensitive_qualities_ops_and_bn_prefixes() {
        let mut game = shelter();
        let before = game.mission.world.elapsed_moves();
        let mut desk = Table::new(&game);
        desk.done(Command::Action { id: "craft".into() }, &mut game);
        desk.press(Input::Char('u'), &mut game);

        let ids = |desk: &mut Table, game: &mut Session<'static>, query: &str| {
            search(desk, game, query);
            game.crafting
                .display_rows(game)
                .into_iter()
                .map(|r| r.id.clone())
                .collect::<Vec<_>>()
        };

        let req_sew = ids(&mut desk, &mut game, "Q:sewing>=1");
        assert!(!req_sew.is_empty());
        {
            let data = game.mission.world.map().catalog();
            assert!(req_sew.iter().all(|id| {
                game.mission
                    .recipes()
                    .and_then(|c| c.get(id))
                    .is_some_and(|r| {
                        r.requirements.qualities.iter().flatten().any(|q| {
                            q.level >= 1
                                && (q.id.contains("SEW")
                                    || crate::view::Language::En
                                        .named(data, crt_core::Named::Quality, &q.id)
                                        .to_lowercase()
                                        .contains("sewing"))
                        })
                    })
            }));
        }

        let res_cut = ids(&mut desk, &mut game, "q:cutting");
        assert!(!res_cut.is_empty());
        let q_cut = ids(&mut desk, &mut game, "Q:cutting");
        let rev = ids(&mut desk, &mut game, "r:yes");
        let non_rev = ids(&mut desk, &mut game, "r:no");
        let high_dt = ids(&mut desk, &mut game, "dt>15");
        let recipes = game.mission.recipes().unwrap();
        let data = game.mission.world.map().catalog();
        assert!(res_cut.iter().all(|id| {
            let r = recipes.get(id).unwrap();
            recipes.qualities(&r.result).any(|(q, _)| {
                q.contains("CUT")
                    || crate::view::Language::En
                        .named(data, crt_core::Named::Quality, q)
                        .to_lowercase()
                        .contains("cutting")
            })
        }));
        assert_ne!(res_cut, q_cut);
        assert!(!rev.is_empty());
        assert!(!non_rev.is_empty());
        assert!(rev.iter().all(|id| recipes.is_reversible(id)));
        assert!(non_rev.iter().all(|id| !recipes.is_reversible(id)));
        assert!(!high_dt.is_empty());
        assert!(high_dt.iter().all(|id| {
            let r = recipes.get(id).unwrap();
            data.item_definition(&r.result)
                .is_some_and(|d| d.bashing + d.cutting > 15)
        }));

        assert!(!ids(&mut desk, &mut game, "db>10").is_empty());
        assert!(!ids(&mut desk, &mut game, "dc>10").is_empty());
        assert!(!ids(&mut desk, &mut game, "dp>5").is_empty());
        assert!(!ids(&mut desk, &mut game, "pb>5").is_empty());
        assert!(!ids(&mut desk, &mut game, "pc>5").is_empty());
        assert!(!ids(&mut desk, &mut game, "pbl>1").is_empty());
        assert!(!ids(&mut desk, &mut game, "pa>1").is_empty());
        assert!(!ids(&mut desk, &mut game, "pf>1").is_empty());
        assert!(!ids(&mut desk, &mut game, "pe>=1").is_empty());
        assert!(!ids(&mut desk, &mut game, "w<=20").is_empty());
        assert!(!ids(&mut desk, &mut game, "st>=15").is_empty());
        assert!(!ids(&mut desk, &mut game, "en<=1").is_empty());
        assert!(!ids(&mut desk, &mut game, "b:cracklins").is_empty());
        assert!(!ids(&mut desk, &mut game, "d:easy reach").is_empty());
        assert!(!ids(&mut desk, &mut game, "p:tailoring=1").is_empty());
        assert!(!ids(&mut desk, &mut game, "s:tailoring>=1,-r:yes").is_empty());
        assert_eq!(game.mission.world.elapsed_moves(), before);
        assert_eq!(game.commands(), "");
    }
}
