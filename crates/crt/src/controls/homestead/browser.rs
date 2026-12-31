//! BN groups construction stages into one row. A direction picks the stage
//! that fits that square. Only the final unfiltered blueprint enters replay.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, ensure, Context, Result};
use crt_core::{Described, Direction, Named, Point};
use serde::{Deserialize, Serialize};

use super::{
    direction_for_key, neighbor, takedown, BuildRow, HomesteadInput, HomesteadMenu, Mission, Mode,
    Session,
};
use crate::view::{screen::unprintable, Language};

/// BN's construction_category.json order, with Favorite moved before All.
/// Unrecognized mod categories remain available under All and Others.
pub(crate) const TABS: &[&str] = &[
    "FAVORITE",
    "ALL",
    "CONSTRUCT",
    "WORKSHOP",
    "FURN",
    "DIG",
    "REPAIR",
    "REINFORCE",
    "DECORATE",
    "FARM_WOOD",
    "WINDOWS",
    "RECREATION",
    "OTHER",
];

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Browser {
    tab: usize,
    hide_unavailable: bool,
    placing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_filter: Option<String>,
}

/// The seen squares on which a construction could go.
pub(crate) fn around<'a>(game: &'a Mission) -> impl Iterator<Item = crt_core::Cell<'a>> {
    Direction::ALL
        .into_iter()
        .filter_map(|dir| neighbor(game, dir))
        .filter(|&p| game.world.can_see(p))
        .filter_map(|p| game.world.map().at(p))
}

/// A selectable construction and its possible materials or prior stages.
pub(crate) struct Project<'a> {
    options: Vec<BuildRow<'a>>,
}

impl<'a> BuildRow<'a> {
    fn group(self) -> &'a str {
        let group = match self {
            Self::Build(plan) => &plan.rules.group,
            Self::Takedown(plan) => &plan.group,
        };
        if group.is_empty() {
            self.id()
        } else {
            group
        }
    }

    pub(crate) fn category(self) -> &'a str {
        let category = match self {
            Self::Build(plan) => plan.rules.category.as_str(),
            Self::Takedown(plan) => plan.category.as_str(),
        };
        if TABS.contains(&category) {
            category
        } else {
            "OTHER"
        }
    }

    fn displayed(self) -> bool {
        match self {
            Self::Build(plan) => !plan.rules.hidden,
            Self::Takedown(plan) => !plan.hidden,
        }
    }

    fn matches(self, game: &Mission, field: &str, needle: &str) -> bool {
        let data = game.world.map().catalog();
        let contains = |s: &str| s.to_lowercase().contains(needle);
        let named = |kind, id: &str| {
            contains(id)
                || data
                    .display_name_entry(kind, id)
                    .is_some_and(|(name, _)| contains(name))
                || !needle.is_ascii() && contains(Language::Ko.construction_term(data, kind, id))
        };
        match field {
            "d" => {
                let Self::Build(plan) = self else {
                    return false;
                };
                [
                    (Described::Terrain, &plan.post_terrain),
                    (Described::Furniture, &plan.post_furniture),
                ]
                .into_iter()
                .any(|(kind, id)| {
                    id.as_deref()
                        .and_then(|id| data.description(kind, id))
                        .is_some_and(contains)
                })
            }
            "p" => self
                .skills()
                .keys()
                .next()
                .is_some_and(|id| named(Named::Skill, id)),
            "s" => self.skills().keys().any(|id| named(Named::Skill, id)),
            "c" | "t" | "q" => {
                let Some(req) = game
                    .recipes()
                    .and_then(|recipes| recipes.resolve(self.requirements()).ok())
                else {
                    return false;
                };
                if field == "q" {
                    return req
                        .qualities
                        .iter()
                        .flatten()
                        .any(|q| named(Named::Quality, &q.id));
                }
                let needs = if field == "c" {
                    &req.components
                } else {
                    &req.tools
                };
                needs.iter().flatten().any(|item| {
                    contains(&item.id)
                        || data
                            .item_definition(&item.id)
                            .is_some_and(|def| contains(&def.name))
                        || !needle.is_ascii()
                            && contains(Language::Ko.item_name_by_id(data, &item.id))
                        || (game.scenario_world() || game.imported_world())
                            && contains(
                                crate::translate::Tongue::bundled_korean()
                                    .item_name_by_id(data, &item.id),
                            )
                })
            }
            "" => {
                named(Named::Construction, self.group())
                    || contains(self.id())
                    || self.matches(game, "d", needle)
                    || match self {
                        Self::Build(plan) => plan
                            .post_terrain
                            .as_deref()
                            .and_then(|id| data.terrain(id))
                            .into_iter()
                            .chain(
                                plan.post_furniture
                                    .as_deref()
                                    .and_then(|id| data.furniture(id)),
                            )
                            .any(|obj| {
                                contains(&obj.name)
                                    || !needle.is_ascii()
                                        && contains(Language::Ko.construction_result(obj))
                            }),
                        Self::Takedown(_) => false,
                    }
            }
            _ => false,
        }
    }
}

impl<'a> Project<'a> {
    pub(crate) fn group(&self) -> &'a str {
        self.options[0].group()
    }

    pub(crate) fn stages(&self) -> &[BuildRow<'a>] {
        &self.options
    }

    /// Preview and execution use the same checks. A hidden neighbor must
    /// never disclose its furniture through the set of offered directions.
    pub(crate) fn at(&self, game: &Mission, direction: Direction) -> Option<BuildRow<'a>> {
        let target = neighbor(game, direction).filter(|&p| game.world.can_see(p))?;
        self.at_visible(game, target)
    }

    fn at_visible(&self, game: &Mission, target: Point) -> Option<BuildRow<'a>> {
        let skills = &game.training()?.skills;
        let recipes = game.recipes()?;
        // BN's place_construction assigns the last matching stage to a tile.
        self.options.iter().rev().copied().find(|row| {
            game.world
                .construction_preview(target, row.id(), skills, recipes)
                .is_ok()
        })
    }

    pub(crate) fn ready(&self, game: &Mission) -> bool {
        Direction::ALL
            .into_iter()
            .any(|dir| self.at(game, dir).is_some())
    }

    fn matches(&self, game: &Mission, query: &str) -> bool {
        query
            .split(',')
            .map(str::trim)
            .filter(|term| !term.is_empty())
            .all(|term| {
                let (negative, term) = term
                    .strip_prefix('-')
                    .map_or((false, term), |t| (true, t.trim()));
                let (field, value) = term.split_once(':').unwrap_or(("", term));
                let value = value.trim();
                value.is_empty()
                    || self
                        .options
                        .iter()
                        .any(|row| row.matches(game, field, value))
                        != negative
            })
    }
}

pub(in crate::controls) fn valid_favorites(game: &Mission, favorites: &BTreeSet<String>) -> bool {
    if favorites.is_empty() {
        return true;
    }
    let groups: BTreeSet<_> = HomesteadMenu::default()
        .rows(game)
        .into_iter()
        .filter(|row| row.displayed())
        .map(BuildRow::group)
        .collect();
    favorites.iter().all(|id| groups.contains(id.as_str()))
}

fn legal_query(text: &str) -> bool {
    text.chars().count() <= 100 && !text.chars().any(unprintable)
}

impl HomesteadMenu {
    pub(crate) fn browsing(&self) -> bool {
        self.browser.is_some()
    }

    pub(crate) fn construction_prompt(&self) -> bool {
        self.browser
            .as_ref()
            .is_some_and(|b| b.placing || self.editing)
    }

    pub(crate) fn placing(&self) -> bool {
        self.browser.as_ref().is_some_and(|b| b.placing)
    }

    pub(crate) fn ready_only(&self) -> bool {
        self.browser.as_ref().is_some_and(|b| b.hide_unavailable)
    }

    pub(crate) fn construction_tab(&self) -> &'static str {
        if self.filter.is_empty() {
            TABS[self.browser.as_ref().expect("construction menu").tab]
        } else {
            "FILTER"
        }
    }

    pub(crate) fn projects<'a>(&self, session: &Session<'a>) -> Vec<Project<'a>> {
        let game = &session.mission;
        let data = game.world.map().catalog();
        let tab = self.construction_tab();
        let mut grouped = BTreeMap::<_, Project>::new();
        for row in Self::default()
            .rows(game)
            .into_iter()
            .filter(|r| r.displayed())
        {
            let group = row.group();
            if match tab {
                "ALL" | "FILTER" => true,
                "FAVORITE" => session.scenario_controls.favorite_builds.contains(group),
                _ => row.category() == tab,
            } {
                grouped
                    .entry(group)
                    .or_insert_with(|| Project {
                        options: Vec::new(),
                    })
                    .options
                    .push(row);
            }
        }
        // All projects share the same eight candidate sites. Test visibility
        // just once per tile when toggling the availability filter.
        let sites = self.ready_only().then(|| {
            Direction::ALL
                .into_iter()
                .filter_map(|dir| neighbor(game, dir))
                .filter(|&p| game.world.can_see(p))
                .collect::<Vec<_>>()
        });
        let query = self.filter.to_lowercase();
        let mut rows: Vec<_> = grouped
            .into_values()
            .filter(|project| {
                (query.is_empty() || project.matches(game, &query))
                    && sites.as_ref().map_or(true, |sites| {
                        sites.iter().any(|&p| project.at_visible(game, p).is_some())
                    })
            })
            .collect();
        for project in &mut rows {
            project.options.sort_unstable_by_key(|row| row.id());
        }
        // Stable ordering keeps selected indices independent of a language switch.
        rows.sort_by_cached_key(|p| {
            data.display_name_entry(Named::Construction, p.group())
                .map_or(p.group(), |(name, _)| name)
                .to_lowercase()
        });
        rows
    }

    pub(crate) fn valid_for(&self, session: &Session, mode: Mode) -> bool {
        let Some(browser) = &self.browser else {
            return self.valid(&session.mission, mode);
        };
        let game = &session.mission;
        if mode != Mode::Homestead
            || !game.scenario_world()
            || !game.world.settlement_enabled()
            || game.phase.finished()
            || game.training().is_none()
            || game.recipes().is_none()
            || self.input != HomesteadInput::Build
            || self.underfoot
            || self.destination.is_some()
            || self.number.is_some()
            || self.confirm
            || neighbor(game, self.target).is_none()
            || browser.tab >= TABS.len()
            || !legal_query(&self.filter)
            || self.editing != browser.previous_filter.is_some()
            || browser
                .previous_filter
                .as_deref()
                .is_some_and(|old| !legal_query(old))
            || self.editing && (browser.placing || self.index != 0 || self.detail != 0)
        {
            return false;
        }
        let rows = self.projects(session);
        if let Some(project) = rows.get(self.index) {
            self.detail < project.stages().len() && (!browser.placing || project.ready(game))
        } else {
            rows.is_empty() && self.index == 0 && self.detail == 0 && !browser.placing
        }
    }

    fn reset_project(&mut self) {
        self.index = 0;
        self.detail = 0;
    }

    fn edit_construction(&mut self, key: char) -> Result<()> {
        let browser = self.browser.as_mut().expect("construction editor");
        match key {
            '\n' | '\u{1b}' => {
                let previous = browser.previous_filter.take().expect("editing");
                if key == '\u{1b}' {
                    self.filter = previous;
                }
                self.editing = false;
            }
            '\u{8}' => {
                self.filter.pop();
            }
            ch if !unprintable(ch) && self.filter.chars().count() < 100 => self.filter.push(ch),
            _ => bail!("invalid construction search"),
        }
        Ok(())
    }
}

impl Session<'_> {
    pub(in crate::controls) fn begin_construction(&mut self) -> Result<()> {
        self.begin_homestead()?;
        self.homestead.input = HomesteadInput::Build;
        self.homestead.browser = Some(Browser {
            tab: 1,
            hide_unavailable: false,
            placing: false,
            previous_filter: None,
        });
        Ok(())
    }

    /// Pointer picks use the same category and project ids as the displayed
    /// list. A stale click can never select an unrelated blueprint or build.
    pub(in crate::controls) fn construction_pick(&mut self, id: &str) -> Result<()> {
        ensure!(
            self.mission.scenario_world()
                && !self.mission.phase.finished()
                && self.mode == Mode::Homestead
                && self.homestead.browsing()
                && !self.homestead.construction_prompt(),
            "construction list is closed"
        );
        if let Some(tab) = id.strip_prefix("tab/") {
            let tab = TABS
                .iter()
                .position(|&t| t == tab)
                .context("invalid construction tab")?;
            let browser = self.homestead.browser.as_mut().expect("construction list");
            browser.tab = tab;
            self.homestead.filter.clear();
            self.homestead.reset_project();
        } else if let Some(group) = id.strip_prefix("project/") {
            let index = self
                .homestead
                .projects(self)
                .iter()
                .position(|p| p.group() == group)
                .context("construction is not in this list")?;
            self.homestead.index = index;
            self.homestead.detail = 0;
        } else {
            bail!("unknown construction choice");
        }
        self.homestead.blocked = false;
        Ok(())
    }

    pub(super) fn construction_key(&mut self, key: char) -> Result<()> {
        self.homestead.blocked = false;
        if self.homestead.editing {
            return self.homestead.edit_construction(key);
        }
        if self.homestead.placing() {
            if key == '\u{1b}' {
                self.homestead.browser.as_mut().expect("placing").placing = false;
                return Ok(());
            }
            let dir = direction_for_key(key).context("choose an adjacent square")?;
            let choices = self.homestead.projects(self);
            let project = choices.get(self.homestead.index).context("no project")?;
            let Some(plan) = project.at(&self.mission, dir) else {
                self.homestead.blocked = true;
                bail!("cannot build in that direction");
            };
            // Execute via the original build command so the result, cost,
            // interruption and replay remain identical to the other clients.
            let chosen = HomesteadMenu {
                input: HomesteadInput::Build,
                index: takedown::number(&self.mission, plan.id())?,
                target: dir,
                ..Default::default()
            };
            let browser = std::mem::replace(&mut self.homestead, chosen);
            if let Err(error) = self.homestead_key('.') {
                self.homestead = browser;
                self.homestead.blocked = true;
                return Err(error);
            }
            return Ok(());
        }
        let prefs = &self.scenario_controls.favorite_builds;
        let choices = self.homestead.projects(self);
        let menu = &mut self.homestead;
        let selected = choices.get(menu.index);
        let browser = menu.browser.as_mut().expect("construction browser");
        match key {
            '/' | 'f' => {
                browser.previous_filter = Some(menu.filter.clone());
                menu.editing = true;
                menu.reset_project();
            }
            '!' => {
                menu.filter.clear();
                menu.reset_project();
            }
            '[' | ']' | 'h' | 'l' | '4' | '6' if !menu.filter.is_empty() => {
                // BN's filter mode has one tab until reset.
            }
            '[' | ']' | 'h' | 'l' | '4' | '6' => {
                let n = TABS.len();
                let add = if matches!(key, '[' | 'h' | '4') {
                    n - 1
                } else {
                    1
                };
                browser.tab = (browser.tab + add) % n;
                menu.reset_project();
            }
            'k' | 'j' | '8' | '2' if !choices.is_empty() => {
                let n = choices.len();
                let add = if matches!(key, 'k' | '8') { n - 1 } else { 1 };
                menu.index = (menu.index + add) % n;
                menu.detail = 0;
            }
            'a' => menu.detail = menu.detail.saturating_sub(1),
            'd' => {
                if let Some(row) = selected {
                    menu.detail = (menu.detail + 1).min(row.stages().len() - 1);
                }
            }
            ';' => {
                browser.hide_unavailable = !browser.hide_unavailable;
                menu.reset_project();
            }
            '*' => {
                let group = selected.context("no project to favorite")?.group();
                if prefs.contains(group) {
                    self.scenario_controls.favorite_builds.remove(group);
                    if menu.construction_tab() == "FAVORITE" {
                        menu.index = menu.index.min(choices.len().saturating_sub(2));
                        menu.detail = 0;
                    }
                } else {
                    self.scenario_controls
                        .favorite_builds
                        .insert(group.to_owned());
                }
            }
            '.' => {
                let row = selected.context("no matching construction")?;
                if !row.ready(&self.mission) {
                    menu.blocked = true;
                    bail!("cannot construct here");
                }
                browser.placing = true;
            }
            '>' | '-' if self.mission.world.current_build().is_some() => {
                // The legacy commands prioritize unfinished map sites over
                // the survivor's own job. Pick a free direction so the job
                // named in this menu is the one performed on replay too.
                let target = Direction::ALL
                    .into_iter()
                    .find(|&target| {
                        neighbor(&self.mission, target).is_some_and(|p| {
                            !self.mission.world.can_see(p)
                                || self.mission.world.build_site(p).is_none()
                        })
                    })
                    .context("all nearby squares have unfinished construction")?;
                let browser = std::mem::replace(
                    menu,
                    HomesteadMenu {
                        target,
                        ..Default::default()
                    },
                );
                let result = self.homestead_key(key);
                if result.is_err() {
                    self.homestead = browser;
                }
                return result;
            }
            _ => bail!("choose a project or category"),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::{
            tests::{assert_same, campaign, shelter, Table},
            Command, Input, Refused,
        },
        controls::{
            panels::tests::{frames, reload, replayed},
            step_key,
        },
    };

    fn open() -> Command {
        Command::Action {
            id: "construct".into(),
        }
    }

    /// Select actual commands from the bounded web sheet. A click received
    /// after changing category or entering a prompt must not select or build.
    #[test]
    fn scenario_construction_pointer_picks_are_local_to_the_open_list() {
        let mut game = shelter();
        let mut table = Table::new(&game);
        let view = crate::view::View {
            language: Language::En,
            color: false,
        };
        assert!(view.construction_sheet(&game).is_none());
        table.done(open(), &mut game);
        let sheet = serde_json::to_value(view.construction_sheet(&game)).unwrap();
        assert_eq!(sheet["rows"].as_array().unwrap().len(), 51);
        assert!(sheet["total"].as_u64().unwrap() > 51);
        let row: Command = serde_json::from_value(sheet["rows"][4]["pick"].clone()).unwrap();
        let pace = serde_json::json!(["Construction speed 100%", 2]);
        assert_eq!(sheet["details"]["pace"], pace);
        // The text of the first project follows BN's order and colours.
        let lines = sheet["details"]["requirements"].as_array().unwrap();
        assert_eq!(lines[0][0][0], "Origin: 'Bright Nights'");
        assert_eq!(lines[1][0][0], "Stage/Variant #1: ");
        assert_eq!(lines[1][1][1], 9);
        assert!(lines.contains(&serde_json::json!([["Tools required:", 7]])));
        assert!(lines.contains(&serde_json::json!([["> ", 7], ["NONE", 2]])));
        let favorites = serde_json::from_value(sheet["tabs"][0]["pick"].clone()).unwrap();
        table.done(row.clone(), &mut game);
        assert_eq!(game.homestead.index, 4);
        table.done(favorites, &mut game);
        assert_eq!(game.homestead.construction_tab(), "FAVORITE");
        table.refused(row.clone(), &mut game, Refused::NotNow);
        table.press(Input::Char('/'), &mut game);
        table.done(
            Command::Text {
                text: "작업./2".into(),
            },
            &mut game,
        );
        assert!(game.editing());
        assert_eq!(game.homestead.filter, "작업./2");
        table.refused(row.clone(), &mut game, Refused::NotNow);
        table.done(Command::Key { key: '\n' }, &mut game);
        assert!(!game.editing());
        table.press(Input::Esc, &mut game);
        table.refused(row, &mut game, Refused::NotNow);
        assert!(view.construction_sheet(&game).is_none());
        assert!(game.commands().is_empty());
        assert_eq!(game.mission.world.elapsed_moves(), 0);
    }

    /// What: BN's note of a construction and the Korean names. Why: CRT did
    /// not read `pre_note`, wrote a line that BN has not and kept the names in
    /// English without a loaded catalog. How: look up the crafting spot, which
    /// has a note and may be marked in the dark, in both languages.
    #[test]
    fn scenario_construction_shows_the_note_and_korean_names() {
        let mut game = shelter();
        let mut table = Table::new(&game);
        table.done(open(), &mut game);
        table.press(Input::Char('/'), &mut game);
        table.type_keys("crafting_spot", &mut game);
        table.press(Input::Enter, &mut game);
        for (language, name, label, note) in [
            (
                Language::En,
                "Make crafting spot",
                "Annotation: ",
                "Mark a spot for crafting.",
            ),
            (
                crate::translate::Tongue::bundled_korean(),
                "제작 장소 꾸리기",
                "주석: ",
                "한 장소를 제작소로 지",
            ),
        ] {
            let view = crate::view::View {
                language,
                color: false,
            };
            let sheet = serde_json::to_value(view.construction_sheet(&game)).unwrap();
            assert_eq!(sheet["details"]["name"], name);
            let lines = sheet["details"]["requirements"].as_array().unwrap();
            let line = lines.iter().find(|line| line[0][0] == label).unwrap();
            assert!(line[1][0].as_str().unwrap().starts_with(note), "{line}");
            assert_eq!(line[1][1], 6);
            let text = sheet["details"]["requirements"].to_string();
            assert!(!text.contains("not needed") && !text.contains("어두워도"));
        }
    }

    /// Exercise the actual scenario action, search editor, category switches
    /// and persistent favorites. A legacy replay still starts in Inspect.
    #[test]
    fn scenario_construction_opens_the_list_and_keeps_preferences() {
        let mut old = campaign(Default::default(), None);
        let mut table = Table::new(&old);
        table.refused(open(), &mut old, Refused::NotNow);
        table.press(Input::Char('|'), &mut old);
        assert_eq!(old.homestead.input, HomesteadInput::Inspect);
        assert!(!old.homestead.browsing());

        let mut game = shelter();
        let mut table = Table::new(&game);
        table.done(open(), &mut game);
        assert_eq!(game.homestead.input, HomesteadInput::Build);
        assert_eq!(game.homestead.construction_tab(), "ALL");
        let projects = game.homestead.projects(&game);
        assert!(projects.len() > 50);
        let unique: BTreeSet<_> = projects.iter().map(Project::group).collect();
        assert_eq!(unique.len(), projects.len());
        assert!(frames(&game).iter().any(|s| s.contains("CONSTRUCTION")));
        table.press(Input::Down, &mut game);
        assert_eq!(game.homestead.index, 1);
        table.press(Input::Up, &mut game);
        table.press(Input::Right, &mut game);
        assert_eq!(game.homestead.construction_tab(), "CONSTRUCT");
        table.type_keys("/constr_chair", &mut game);
        assert!(game.editing());
        assert_same(&game, &reload(&game), "construction editor");
        table.press(Input::Enter, &mut game);
        assert_eq!(game.homestead.construction_tab(), "FILTER");
        let group = game.homestead.projects(&game)[0].group();
        table.press(Input::Char('*'), &mut game);
        assert!(game.scenario_controls.favorite_builds.contains(group));
        table.type_keys("/no_match", &mut game);
        assert!(game.homestead.projects(&game).is_empty());
        table.press(Input::Esc, &mut game);
        assert_eq!(game.homestead.filter, "constr_chair");
        table.press(Input::Char('!'), &mut game);
        assert_eq!(game.homestead.construction_tab(), "CONSTRUCT");
        table.press(Input::Esc, &mut game);
        let mut game = reload(&game);
        table.done(open(), &mut game);
        table.press(Input::Left, &mut game);
        assert_eq!(game.homestead.construction_tab(), "FAVORITE");
        let favorites = game.homestead.projects(&game);
        assert_eq!(favorites.len(), 1);
        assert_eq!(favorites[0].group(), group);
        assert_same(&game, &reload(&game), "favorite building");
        table.press(Input::Char('*'), &mut game);
        assert!(game.homestead.projects(&game).is_empty());
        assert!(game.commands().is_empty());
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        assert_same(&game, &reload(&game), "empty favorites");
    }

    /// Choose a material-free BN construction in the real shelter. Enter
    /// asks for a site. Only a direction changes terrain, including on replay.
    #[test]
    fn scenario_construction_waits_for_a_site_then_replays_the_same_plan() {
        let mut game = shelter();
        let mut table = Table::new(&game);
        table.done(open(), &mut game);
        table.type_keys("/constr_crafting_spot", &mut game);
        table.press(Input::Enter, &mut game);
        table.press(Input::Char(';'), &mut game);
        let projects = game.homestead.projects(&game);
        assert_eq!(projects.len(), 1);
        let project = &projects[0];
        assert_eq!(project.group(), "make_crafting_spot");
        let direction = Direction::ALL
            .into_iter()
            .find(|&dir| project.at(&game.mission, dir).is_some())
            .unwrap();
        let target = game.mission.world.player().neighbor(direction).unwrap();
        table.press(Input::Enter, &mut game);
        assert!(game.homestead.placing());
        assert!(!crate::view::screen::scrollable(&game));
        assert!(game.commands().is_empty());
        assert!(frames(&game).iter().any(|s| s.contains("Where to build?")));
        let mut game = reload(&game);
        table.press(Input::Esc, &mut game);
        assert!(game.homestead.browsing() && !game.homestead.placing());
        table.press(Input::Enter, &mut game);
        table.press(Input::Char(step_key(direction)), &mut game);
        assert_eq!(game.mode, Mode::Move);
        assert!(game
            .commands()
            .starts_with(&format!("|{}b*", step_key(direction))));
        let cell = game.mission.world.map().at(target).unwrap();
        assert_eq!(cell.furniture.unwrap().id, "f_ground_crafting_spot");
        assert_same(&game, &reload(&game), "finished construction");
        assert_same(&game, &replayed(&game), "construction replay");
    }

    /// Match actual tools and components, then reject corrupt tabs, missing
    /// projects and forged favorite groups before the first frame is drawn.
    #[test]
    fn scenario_construction_validates_selected_projects_and_filter_terms() {
        let mut game = shelter();
        let mut table = Table::new(&game);
        table.done(open(), &mut game);
        table.type_keys("/c:nail,q:hammer", &mut game);
        table.press(Input::Enter, &mut game);
        assert!(!game.homestead.projects(&game).is_empty());
        assert_same(&game, &reload(&game), "filtered requirements");
        let matches = |game: &Session| {
            game.homestead
                .projects(game)
                .iter()
                .map(|p| p.group().to_owned())
                .collect::<BTreeSet<_>>()
        };
        let nails = matches(&game);
        table.press(Input::Char('!'), &mut game);
        table.press(Input::Char('/'), &mut game);
        table.done(
            Command::Text {
                text: "c:못,q:hammer".into(),
            },
            &mut game,
        );
        table.press(Input::Enter, &mut game);
        assert!(!nails.is_disjoint(&matches(&game)));
        assert_same(&game, &reload(&game), "Korean construction component");
        let mut invalid = game.homestead.clone();
        invalid.index = usize::MAX;
        assert!(!invalid.valid_for(&game, game.mode));
        invalid.index = 0;
        invalid.browser.as_mut().unwrap().tab = TABS.len();
        assert!(!invalid.valid_for(&game, game.mode));
        game.scenario_controls
            .favorite_builds
            .insert("missing_construction".into());
        assert!(game.scenario_controls.validate(&game.mission).is_err());
    }
}
