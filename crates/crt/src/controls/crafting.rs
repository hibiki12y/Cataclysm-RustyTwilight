//! Browse only recipes known to the survivor. Paid actions record the
//! unfiltered recipe number so replay does not depend on a search or viewport.

mod browser;
#[cfg(test)]
mod tests;

use anyhow::{bail, ensure, Context, Result};
use crt_core::crafting::Recipe;
use serde::{Deserialize, Serialize};

use super::{interrupt::Task, rest::Look, Mode, Notice, Session};
use crate::{messages::Told, mission::Mission};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Entry {
    #[default]
    None,
    Recipe,
    BatchStart,
    Batch,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct CraftMenu {
    pub filter: String,
    pub editing: bool,
    pub index: usize,
    pub batch: u16,
    pub detail: usize,
    entry: Entry,
    #[serde(skip_serializing_if = "Option::is_none")]
    browser: Option<browser::Browser>,
}

impl Default for CraftMenu {
    fn default() -> Self {
        Self {
            filter: String::new(),
            editing: false,
            index: 0,
            batch: 1,
            detail: 0,
            entry: Entry::None,
            browser: None,
        }
    }
}

impl CraftMenu {
    pub fn valid(&self, mission: &Mission, mode: Mode) -> bool {
        if mode != Mode::Crafting {
            return *self == Self::default();
        }
        if self.browser.is_some() || mission.recipes().is_none() || mission.phase.finished() {
            return false;
        }
        let shape = self.filter.len() <= 64
            && !self.filter.chars().any(crate::view::screen::unprintable)
            && self.batch > 0
            && (!self.editing
                || (self.entry == Entry::None && self.index == 0 && self.detail == 0))
            && (self.entry != Entry::BatchStart || self.batch == 1);
        if !shape {
            return false;
        }
        let active = mission.world.current_craft().is_some();
        if active
            && *self
                != (Self {
                    detail: self.detail,
                    ..Self::default()
                })
        {
            return false;
        }
        let rows = self.rows(mission);
        match rows.get(self.index) {
            Some(recipe) => self.detail < Self::detail_count(recipe).max(1),
            None => {
                !active
                    && rows.is_empty()
                    && self.index == 0
                    && self.detail == 0
                    && self.entry == Entry::None
            }
        }
    }

    pub fn detail_count(recipe: &Recipe) -> usize {
        Self::requirement_count(&recipe.requirements) + recipe.required_skills.len()
    }

    pub(super) fn requirement_count(req: &crt_core::crafting::Requirements) -> usize {
        req.components
            .iter()
            .chain(&req.tools)
            .map(Vec::len)
            .sum::<usize>()
            + req.qualities.iter().map(Vec::len).sum::<usize>()
    }

    pub fn entering_batch(&self) -> bool {
        matches!(self.entry, Entry::BatchStart | Entry::Batch)
    }

    pub fn rows<'a>(&self, mission: &Mission<'a>) -> Vec<&'a Recipe> {
        let Some(catalog) = mission.recipes() else {
            return Vec::new();
        };
        if let Some(job) = mission.world.current_craft() {
            return catalog.get(&job.recipe).into_iter().collect();
        }
        let data = mission.world.map().catalog();
        let query = &self.filter;
        let query_lower = query.to_lowercase();
        let ko = crate::translate::Tongue::message_korean();
        // Empty in games that cannot craft from a book.
        let guided = mission.world.guided_recipes(catalog);
        let from_book = |recipe: &Recipe| guided.contains(recipe.id.as_str());
        let mut rows: Vec<_> = catalog
            .recipes
            .values()
            .filter(|recipe| {
                (mission.knows_recipe(&recipe.id) || from_book(recipe))
                    && (query.is_empty()
                        || recipe.id.to_lowercase().contains(&query_lower)
                        || data
                            .item_definition(&recipe.result)
                            .is_some_and(|def| def.name.to_lowercase().contains(&query_lower))
                        || ko
                            .item_name_by_id(data, &recipe.result)
                            .to_lowercase()
                            .contains(&query_lower))
            })
            .collect();
        // An exact search for a recipe must not select a different variant
        // whose id happens to contain the query earlier in catalog order.
        if !query.is_empty() {
            if let Some(i) = rows.iter().position(|r| r.id.eq_ignore_ascii_case(query)) {
                rows[..=i].rotate_right(1);
            }
        }
        rows
    }

    fn digit(&mut self, digit: u16, len: usize) -> Result<()> {
        match self.entry {
            Entry::BatchStart | Entry::Batch => {
                let before = if self.entry == Entry::Batch {
                    self.batch
                } else {
                    0
                };
                self.batch = before
                    .checked_mul(10)
                    .and_then(|n| n.checked_add(digit))
                    .filter(|&n| n > 0)
                    .context("invalid crafting batch")?;
                self.entry = Entry::Batch;
            }
            Entry::None | Entry::Recipe => {
                let before = if self.entry == Entry::Recipe {
                    self.index + 1
                } else {
                    0
                };
                let number = before * 10 + usize::from(digit);
                ensure!((1..=len).contains(&number), "invalid recipe number");
                self.index = number - 1;
                self.detail = 0;
                self.entry = Entry::Recipe;
            }
        }
        Ok(())
    }
}

impl Session<'_> {
    pub(super) fn begin_craft(&mut self) -> Result<()> {
        ensure!(
            self.mission.recipes().is_some() && !self.mission.phase.finished(),
            "crafting is unavailable"
        );
        self.cancel();
        self.mode = Mode::Crafting;
        Ok(())
    }

    fn record_craft(&mut self, command: &str, told: Told) {
        self.cancel();
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        self.commands.push_str(command);
        self.commit(told);
    }

    fn start_selected_craft(&mut self, id: String, batch: u16, ordinal: usize) -> Result<()> {
        let look = Look::new(&self.mission.world);
        self.mission.craft(&id, batch)?;
        if self.mission.scenario_world() {
            self.scenario_controls.remember_recipe(id, batch);
        }
        self.ask_about(&look, Task::Craft);
        self.record_craft(&format!("+{ordinal}*{batch}."), Told::Result);
        Ok(())
    }

    pub(super) fn craft_key(&mut self, key: char) -> Result<()> {
        if self.crafting.browser.is_some() {
            return self.browser_key(key);
        }
        if self.crafting.editing {
            match key {
                '.' | '/' => self.crafting.editing = false,
                '\u{8}' => {
                    self.crafting.filter.pop();
                }
                ch if !crate::view::screen::unprintable(ch)
                    && self.crafting.filter.len() + ch.len_utf8() <= 64 =>
                {
                    self.crafting.filter.push(ch);
                }
                _ => bail!("invalid recipe search"),
            }
            return Ok(());
        }
        if key == '+' {
            self.cancel();
            return Ok(());
        }
        if matches!(key, 'a' | 'd') {
            let rows = self.crafting.rows(&self.mission);
            let recipe = rows.get(self.crafting.index).context("select a recipe")?;
            let len = CraftMenu::detail_count(recipe).max(1);
            self.crafting.detail =
                (self.crafting.detail + if key == 'a' { len - 1 } else { 1 }) % len;
            self.crafting.entry = Entry::None;
            return Ok(());
        }
        if let Some(job) = self.mission.world.current_craft() {
            match key {
                '>' => {
                    let (id, batch) = (job.recipe.clone(), job.batch);
                    let look = Look::new(&self.mission.world);
                    self.mission.craft(&id, batch)?;
                    self.ask_about(&look, Task::Craft);
                    self.record_craft("+>", Told::Result);
                }
                'x' => {
                    let spilled = self.mission.world.craft_spills();
                    self.mission.world.cancel_craft()?;
                    self.mission.clear_work_reports();
                    self.record_craft("+x", Told::Setting);
                    // Older games replay without the words.
                    if self.mission.world.in_wave(2) {
                        self.announce(Notice::CraftAbandoned { spilled });
                    }
                }
                _ => bail!("resume with > or abandon with x"),
            }
            return Ok(());
        }
        let menu = &mut self.crafting;
        let rows = menu.rows(&self.mission);
        let len = rows.len();
        match key {
            '/' => {
                *menu = CraftMenu {
                    editing: true,
                    ..Default::default()
                };
            }
            'j' | 's' | 'k' | 'w' if len > 0 => {
                menu.index =
                    (menu.index + if matches!(key, 'k' | 'w') { len - 1 } else { 1 }) % len;
                menu.detail = 0;
                menu.entry = Entry::None;
            }
            '0'..='9' if len > 0 => menu.digit(key as u16 - '0' as u16, len)?,
            '\u{8}' if menu.entering_batch() => {
                if menu.entry == Entry::BatchStart {
                    menu.entry = Entry::None;
                } else if menu.batch < 10 {
                    menu.batch = 1;
                    menu.entry = Entry::BatchStart;
                } else {
                    menu.batch /= 10;
                }
            }
            '*' if len > 0 => {
                menu.entry = Entry::BatchStart;
                menu.batch = 1;
            }
            '[' | ']' if len > 0 => {
                menu.batch = if key == '[' {
                    menu.batch.saturating_sub(1).max(1)
                } else {
                    menu.batch.saturating_add(1)
                };
                menu.entry = Entry::None;
            }
            '.' => {
                ensure!(menu.entry != Entry::BatchStart, "enter a quantity");
                let recipe = rows.get(menu.index).context("no matching recipe")?;
                let id = recipe.id.clone();
                let batch = menu.batch;
                let ordinal = if menu.filter.is_empty() {
                    menu.index
                } else {
                    CraftMenu::default()
                        .rows(&self.mission)
                        .iter()
                        .position(|r| r.id == id)
                        .context("unknown recipe")?
                } + 1;
                self.start_selected_craft(id, batch, ordinal)?;
            }
            _ => bail!("choose a recipe or close with +"),
        }
        Ok(())
    }
}
