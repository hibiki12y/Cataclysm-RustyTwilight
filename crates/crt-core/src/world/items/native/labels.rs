//! Recipes that are stored on a digital reader, BN
//! `digital_recipe_references` and the old `EIPC_RECIPES` variable.
//!
//! An import leaves the files of a device as loose items, so the device keeps
//! a copy of what they offer in its own [`NativeItemState`]. Label and note
//! are plain variables of that state and need no rule here.
use super::super::{super::World, Batch};
use crate::{
    character::{NativeItemState, StartingItem},
    crafting::{Guide, Recipe, RecipeCatalog},
    world::gates,
};
use anyhow::Result;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The variable that a BN save writes on a digital file.
const FILE_RECIPES: &str = "DIGITAL_RECIPES";
/// The fixed list of a file that BN has not initialized yet.
const PLANNED_RECIPES: &str = "digital_recipes";
/// The variable of tablets from older BN versions.
const DEVICE_RECIPES: &str = "EIPC_RECIPES";

/// A recipe and the skill level that the file names. `None` stands for the
/// difficulty of the recipe.
type Offer = (String, Option<i32>);

/// The entries of BN's JSON list. An entry without an id, or without a level
/// where BN requires one, offers nothing.
fn offers(text: &str, level_needed: bool) -> Vec<Offer> {
    let rows: Vec<Value> = serde_json::from_str(text).unwrap_or_default();
    rows.iter()
        .filter_map(|row| {
            let id = row["id"].as_str().filter(|id| !id.is_empty())?;
            let level = row["skill_level"]
                .as_i64()
                .and_then(|n| i32::try_from(n).ok());
            (level.is_some() || !level_needed).then(|| (id.to_owned(), level))
        })
        .collect()
}

/// BN `item::get_available_recipes` reads only the names that a comma closes,
/// and nothing before the first comma.
fn legacy(text: &str) -> impl Iterator<Item = &str> {
    let rest = text.find(',').map_or("", |at| &text[at + 1..]);
    let closed = rest.rfind(',').map_or("", |at| &rest[..at]);
    closed.split(',').filter(|id| !id.is_empty())
}

/// The lower of two levels. A named level wins over the difficulty.
fn keep(map: &mut BTreeMap<String, Option<i32>>, (id, level): Offer) {
    let old = map.entry(id).or_insert(level);
    *old = match (*old, level) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
}

/// One thing in reach that offers recipes without being a book.
pub(in crate::world) struct Source<'w> {
    kind: &'w str,
    recipes: Vec<(&'w str, Option<i32>)>,
    books: Vec<&'w str>,
}

impl<'a> World<'a> {
    /// Whether this game reads recipes from digital devices.
    pub(in crate::world) fn device_recipes(&self) -> bool {
        self.recipe_learning() && self.in_wave(gates::B_ITEM_LABELS)
    }

    /// Whether work on `recipe` can have started without knowing it.
    pub fn startable_from_source(&self, recipe: &Recipe) -> bool {
        self.recipe_learning()
            && (!recipe.book_learn.is_empty() || self.in_wave(gates::B_ITEM_LABELS))
    }

    /// Whether the survivor has memorized `id`, a recipe of no paper book,
    /// from work that a reader started. The reader may be gone by now.
    pub fn recalled_from_reader(&self, id: &str) -> bool {
        let workshop = self.items.workshop.as_ref();
        workshop.is_some_and(|w| w.recalled.contains(id))
    }

    /// Whether a saved guide can have been given for `recipe`.
    pub fn guide_fits(&self, recipes: &RecipeCatalog, recipe: &Recipe, guide: &Guide) -> bool {
        let required = recipes.chapter(&guide.book).map_or(0, |c| c.required);
        recipe.book_level(&guide.book, required) == Some(guide.level)
            || self.device_recipes()
                && self
                    .map()
                    .catalog()
                    .item_definition(&guide.book)
                    .is_some_and(|d| d.flags.contains("DIGITAL_READER"))
    }

    /// Record on the device `id` what the file `child` offers.
    pub(in crate::world) fn record_digital_file(
        &mut self,
        id: u64,
        child: &StartingItem,
    ) -> Result<()> {
        if !self.in_wave(gates::B_ITEM_LABELS) {
            return Ok(());
        }
        let data = self.map.catalog();
        let device = self
            .instance(id)
            .and_then(|it| data.definition_for_item(it.kind));
        let Some(file) = data.item_definition(&child.id) else {
            return Ok(());
        };
        if !file.flags.contains("DIGITAL")
            || !device.is_some_and(|d| d.flags.contains("DIGITAL_READER"))
        {
            return Ok(());
        }
        let mut state = self.item_state(id).cloned().unwrap_or_default();
        if file.kind == "BOOK" {
            state.books.insert(child.id.clone());
        } else {
            let var = |name: &str| {
                let own = child.native.as_ref().and_then(|s| s.vars.get(name));
                own.or_else(|| file.item_vars.get(name))
            };
            let list = match var(FILE_RECIPES) {
                Some(text) => offers(text, true),
                None => var(PLANNED_RECIPES).map_or_else(Vec::new, |t| offers(t, false)),
            };
            for offer in list {
                keep(&mut state.recipes, offer);
            }
        }
        // A list that no save could hold is left out.
        if !state.valid() || self.item_state(id) == Some(&state) {
            return Ok(());
        }
        self.update_item_state(id, |new| *new = state)
    }

    /// Whether the device `id` can show its files: BN `digital_reader_ready`.
    fn reader_ready(&self, id: u64, batch: &Batch) -> bool {
        let Some(def) = self.item_definition(batch.kind) else {
            return false;
        };
        // [`World::power`] knows only outer items. A reader in a container
        // has its own charges or those of the cell in it.
        let level = self.power(id).map(|(_, level)| level).or_else(|| {
            let cell = self.items.ammo.installed.get(&id);
            (def.tool_capacity > 0)
                .then(|| {
                    let first = def.tool_initial.min(def.tool_capacity);
                    batch.stored_charges.unwrap_or(first)
                })
                .or_else(|| {
                    self.inner_power(id, self.tool_cells(id)?, def.charges_per_use)
                        .map(|(_, level)| level)
                })
                .or_else(|| cell?.batch.stored_charges)
        });
        matches!(def.kind.as_str(), "TOOL" | "TOOL_ARMOR")
            && def.flags.contains("DIGITAL_READER")
            && def.flags.contains("DIGITAL_STORAGE")
            && !def.flags.contains("MC_ENCRYPTED")
            && (def.charges_per_use == 0 || level.is_some_and(|n| n >= def.charges_per_use))
    }

    /// The devices and old tablets that crafting can reach, carried, worn or
    /// on the ground, also inside a container.
    pub(in crate::world) fn recipe_devices(&self, recipes: &RecipeCatalog) -> Vec<Source<'_>> {
        if !self.device_recipes() {
            return Vec::new();
        }
        let states = self.items.native.0.iter();
        states
            .filter_map(|(&id, state)| self.recipe_source(recipes, id, state))
            .collect()
    }

    fn recipe_source<'w>(
        &'w self,
        recipes: &RecipeCatalog,
        id: u64,
        state: &'w NativeItemState,
    ) -> Option<Source<'w>> {
        let old = state.vars.get(DEVICE_RECIPES);
        if state.recipes.is_empty() && state.books.is_empty() && old.is_none() {
            return None;
        }
        let inside = || self.items.nested.get(id).copied();
        let batch = self.items.batch(id).map(|(_, b)| b).or_else(inside)?;
        let (_, outer) = self.items.batch(self.items.nested.root(id))?;
        if !self.within_reach(outer.position, false) {
            return None;
        }
        let kind = self.item_id(batch.kind);
        let mut source = Source {
            kind,
            recipes: Vec::new(),
            books: Vec::new(),
        };
        if self.reader_ready(id, &batch) {
            let files = state.recipes.iter();
            source
                .recipes
                .extend(files.map(|(id, &level)| (id.as_str(), level)));
            source.books.extend(state.books.iter().map(String::as_str));
        }
        // BN asks an old tablet for neither power nor a password.
        if let Some(old) = old.filter(|_| !recipes.is_book(kind)) {
            source.recipes.extend(legacy(old).map(|id| (id, None)));
        }
        Some(source)
    }

    /// The book or device that offers the recipe, as BN joins them: the lowest
    /// level counts, with the same quirk as between two books.
    pub(in crate::world) fn guide_from(
        &self,
        recipes: &RecipeCatalog,
        recipe: &Recipe,
        books: &[&str],
        devices: &[Source<'_>],
    ) -> Option<Guide> {
        let skill = recipe.skill_used.as_ref().map_or(0, |s| self.skill(s));
        let mut best = recipes.guide(recipe, books, skill);
        for device in devices {
            let files = device.recipes.iter().filter_map(|&(id, level)| {
                let need = level.unwrap_or(i32::from(recipe.difficulty));
                (id == recipe.id && i32::from(skill) >= need)
                    .then(|| u8::try_from(need).unwrap_or(recipe.difficulty))
            });
            let books = device.books.iter().filter_map(|book| {
                let required = recipes.chapter(book).map_or(0, |c| c.required);
                recipe.book_level(book, required).filter(|&n| n <= skill)
            });
            for level in files.chain(books) {
                if best
                    .as_ref()
                    .map_or(true, |old| level < old.level.max(recipe.difficulty))
                {
                    best = Some(Guide {
                        book: device.kind.to_owned(),
                        level,
                    });
                }
            }
        }
        best
    }

    /// The ids of all recipes that a book or device in reach offers now.
    pub fn guided_recipes<'r>(&self, recipes: &'r RecipeCatalog) -> BTreeSet<&'r str> {
        let books = self.books_in_reach(recipes);
        let devices = self.recipe_devices(recipes);
        if books.is_empty() && devices.is_empty() {
            return BTreeSet::new();
        }
        let all = recipes.recipes.values();
        all.filter(|r| self.guide_from(recipes, r, &books, &devices).is_some())
            .map(|r| r.id.as_str())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BN reads an old list only between commas, and a file list only with a
    /// level, while a list that was never initialized takes the difficulty.
    #[test]
    fn lists_are_read_as_bn_reads_them() {
        let old = |text| legacy(text).collect::<Vec<_>>();
        assert_eq!(old(",brew_mead,"), ["brew_mead"]);
        assert_eq!(old(",a,,b,c"), ["a", "b"]);
        assert_eq!(old("a,b,"), ["b"]);
        assert!(old("brew_mead,").is_empty() && old("brew_mead").is_empty());
        let text = r#"[{"id":"a","skill_level":7},{"id":"b"},{"skill_level":1}]"#;
        assert_eq!(offers(text, true), [("a".to_owned(), Some(7))]);
        assert_eq!(offers(text, false)[1], ("b".to_owned(), None));
        assert!(offers("not json", false).is_empty());
        let mut map = BTreeMap::new();
        for level in [None, Some(6), Some(3), Some(5), None] {
            keep(&mut map, ("a".to_owned(), level));
        }
        assert_eq!(map["a"], Some(3));
    }
}
