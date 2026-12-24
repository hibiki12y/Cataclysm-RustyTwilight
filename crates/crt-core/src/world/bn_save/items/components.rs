//! Unfinished items: the recipe, the progress and the consumed ingredients.
//!
//! BN keeps them in `craft_data` of an item of type `craft` and the
//! ingredients in `components`, which a finished product has as well. An
//! ingredient that CRT cannot read is left out: the work then asks for a
//! replacement, and the save loads as it did before the work was read.
use super::{Inventory, Row, StartingItem};
use crate::{
    character::{CachedTool, UnfinishedCraft},
    world::bn_save::nearby::{Budget, ImportLimit},
};
use anyhow::Result;
use serde::Deserialize;
use serde_json::Value;
use std::{collections::BTreeMap, mem};

/// Ingredient records of all unfinished items that one importer reads. They
/// have room of their own, so that a save which loads without them still does.
pub(in crate::world::bn_save) const MAX_PARTS: usize = 4096;
const MAX_ID: usize = 256;
const PREPAID: &str = "craft_tools_fully_prepaid";
const NO_RECIPE: &str = "An unfinished item without a readable recipe was kept without its work.";
const LOST_PARTS: &str = "Some ingredients of an unfinished item were omitted.";
const OVERSIZED: &str = "Oversized item variables were omitted.";
const OVER_LIMIT: &str = "Item variables beyond the limit for one save were omitted.";

/// The object that holds the recipe id: the item itself in an old save, which
/// BN reads after `craft_data` and which therefore wins, else `craft_data`.
fn work_of(raw: &Value) -> Option<&Value> {
    let has = |value: &Value| value.get("making").is_some();
    if has(raw) {
        Some(raw)
    } else {
        raw.get("craft_data").filter(|data| has(data))
    }
}

/// An item with work of any kind, whose `components` are ingredients.
pub(super) fn holds_work(raw: &Value) -> bool {
    raw["typeid"] == "craft" && work_of(raw).is_some()
}

fn id_of(value: &Value) -> Option<String> {
    let id = value.as_str()?;
    let fits = !id.is_empty() && id.len() <= MAX_ID && !id.chars().any(char::is_control);
    fits.then(|| id.to_owned())
}

/// The rows of a list that may be missing. None: it is not a list.
fn rows(value: Option<&Value>) -> Option<&[Value]> {
    match value {
        None => Some(&[]),
        Some(list) => list.as_array().map(Vec::as_slice),
    }
}

/// Every number of the work, without the ingredients.
/// None: the id, the batch or a type cannot be kept.
fn numbers(raw: &Value, work: &Value) -> Option<UnfinishedCraft> {
    let recipe = id_of(&work["making"])?;
    // BN raises a negative batch to zero.
    let charges = match raw.get("charges") {
        None => 0,
        Some(n) => i64::deserialize(n).ok()?.max(0),
    };
    let batch = u16::try_from(charges.max(1)).ok()?;
    let full = i64::from(UnfinishedCraft::FULL);
    let counter = raw["item_counter"].as_i64().unwrap_or(0).clamp(0, full) as u32;
    let failure = work["next_failure_point"]
        .as_i64()
        .filter(|n| (0..full).contains(n))
        .map(|n| n as u32);
    let mut needed = BTreeMap::new();
    for used in rows(work.get("comps_used"))? {
        let id = id_of(&used["type"])?;
        let count = used["count"].as_i64()?;
        if count > 0 {
            let total: &mut u32 = needed.entry(id).or_default();
            *total = total.saturating_add(u32::try_from(count).unwrap_or(u32::MAX));
        }
    }
    let mut tools = Vec::new();
    for tool in rows(work.get("cached_tool_selections"))? {
        tools.push(CachedTool {
            id: id_of(&tool["type"])?,
            count: i32::deserialize(&tool["count"]).ok()?,
        });
    }
    let paid = &raw["item_vars"][PREPAID];
    Some(UnfinishedCraft {
        recipe,
        batch,
        counter,
        failure,
        needed,
        parts: Vec::new(),
        tools,
        prepaid: paid == "1" || paid == 1,
    })
}

/// What an ingredient cannot keep: a liquid has no container in a craft, a
/// mission object can no longer be handed in, and work holds no other work.
fn strip(item: &mut StartingItem) {
    item.water_poison = None;
    item.water_marks = Default::default();
    item.mission_uid = None;
    if let Some(mut state) = item.native.take() {
        state.craft = None;
        item.native = state.nonempty();
    }
    for inner in item.contents.iter_mut().chain(&mut item.gun_mods) {
        strip(inner);
    }
}

fn drop_states(item: &mut StartingItem) {
    item.native = None;
    for inner in item.contents.iter_mut().chain(&mut item.gun_mods) {
        drop_states(inner);
    }
}

impl Row<'_> {
    /// A `craft` item with a recipe.
    pub(super) fn unfinished(&self) -> bool {
        self.id == "craft" && work_of(self.raw).is_some()
    }
}

impl Inventory<'_> {
    /// The room for ingredients of a new importer.
    pub(in crate::world::bn_save) fn part_room() -> Budget {
        Budget::of(ImportLimit::CarriedItems, MAX_PARTS)
    }

    /// Fill the state of an unfinished item. Never fails because of the work.
    pub(super) fn read_craft(&mut self, row: &Row<'_>, gear: &mut StartingItem) {
        let craft = work_of(row.raw).and_then(|work| numbers(row.raw, work));
        let Some(mut craft) = craft else {
            self.warnings.insert(NO_RECIPE.into());
            return;
        };
        craft.parts = self.read_parts(row);
        let own = gear.native.take();
        let mut state = own.clone().unwrap_or_default();
        state.craft = Some(Box::new(craft));
        let mut omitted = None;
        // Without the variables of the ingredients before without the work.
        for bare in [false, true] {
            let craft = state.craft.as_mut().expect("just set");
            if bare {
                craft.parts.iter_mut().for_each(drop_states);
            }
            let size = serde_json::to_string(craft).map_or(usize::MAX, |text| text.len());
            omitted = if !state.valid() {
                Some(OVERSIZED)
            } else if let Some(left) = self.state_bytes.checked_sub(size) {
                self.state_bytes = left;
                None
            } else {
                Some(OVER_LIMIT)
            };
            if omitted.is_none() {
                if bare {
                    self.warnings.insert(LOST_PARTS.into());
                }
                gear.native = Some(state);
                return;
            }
        }
        self.warnings.extend(omitted.map(str::to_owned));
        gear.native = own;
    }

    /// Read `components` in the room for ingredients. Records and variables
    /// of the other items keep all of theirs.
    fn read_parts(&mut self, row: &Row<'_>) -> Vec<StartingItem> {
        let Some(children) = rows(row.raw.get("components")) else {
            self.warnings.insert(LOST_PARTS.into());
            return Vec::new();
        };
        let (read, state_bytes) = (self.read, self.state_bytes);
        // A craft inside an ingredient finds no room and cannot take ours.
        let room = mem::replace(&mut self.parts, Budget::of(ImportLimit::CarriedItems, 0));
        let items = mem::replace(&mut self.items, room);
        let mut parts = Vec::with_capacity(children.len().min(MAX_PARTS));
        for child in children {
            let item: Result<StartingItem> = self.item(child, None, row.depth + 1);
            match item {
                Ok(mut item) => {
                    strip(&mut item);
                    parts.push(item);
                }
                Err(_) => {
                    self.warnings.insert(LOST_PARTS.into());
                }
            }
        }
        self.parts = mem::replace(&mut self.items, items);
        (self.read, self.state_bytes) = (read, state_bytes);
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(raw: Value) -> Option<UnfinishedCraft> {
        numbers(&raw, work_of(&raw)?)
    }

    fn with(key: &str, value: Value) -> Value {
        let mut raw = json!({"typeid":"craft","craft_data":{"making":"box"}});
        match key {
            "item_counter" | "charges" => raw[key] = value,
            _ => raw["craft_data"][key] = value,
        }
        raw
    }

    /// What: the progress and the next mistake are read as BN keeps them.
    /// Why: BN writes -1 or a point beyond the end for "never", and leaves
    /// out a progress of zero. How: one value at a time.
    #[test]
    fn progress_and_failure_point_stay_in_range() {
        let counter = |v| read(with("item_counter", v)).unwrap().counter;
        assert_eq!(counter(json!(-5)), 0);
        assert_eq!(counter(json!(10_000_001)), 10_000_000);
        assert_eq!(counter(json!("x")), 0);
        assert_eq!(read(with("making", json!("box"))).unwrap().counter, 0);
        let failure = |v| read(with("next_failure_point", v)).unwrap().failure;
        for never in [json!(-1), json!(i32::MIN), json!(10_000_000), json!(null)] {
            assert_eq!(failure(never), None);
        }
        assert_eq!(failure(json!(0)), Some(0));
        assert_eq!(failure(json!(9_999_999)), Some(9_999_999));
    }

    /// What: the batch is `charges`, at least one. Why: BN raises a negative
    /// value to zero and CRT holds at most 65535. How: the edge values.
    #[test]
    fn the_batch_is_the_charges() {
        let batch = |v| read(with("charges", v)).map(|c| c.batch);
        assert_eq!(read(with("making", json!("box"))).unwrap().batch, 1);
        assert_eq!(batch(json!(0)), Some(1));
        assert_eq!(batch(json!(-3)), Some(1));
        assert_eq!(batch(json!(2)), Some(2));
        assert_eq!(batch(json!(65_535)), Some(65_535));
        assert_eq!(batch(json!(65_536)), None);
    }

    /// What: ingredient counts are added up by type, and tool selections keep
    /// their count for one batch. Why: BN multiplies `comps_used` by the
    /// batch already, and a tool count of 0 means paid. How: mixed rows.
    #[test]
    fn counts_of_ingredients_and_tools() {
        let used = json!([{"type":"rag","count":4},{"type":"rag","count":2},
            {"type":"pot","count":0},{"type":"thread","count":-1}]);
        let craft = read(with("comps_used", used)).unwrap();
        assert_eq!(craft.needed, BTreeMap::from([("rag".into(), 6)]));
        let tools = json!([{"type":"soldering_iron","count":0},{"type":"pan","count":-1},
            {"type":"food_processor","count":40}]);
        let craft = read(with("cached_tool_selections", tools)).unwrap();
        let held: Vec<_> = craft
            .tools
            .iter()
            .map(|t| (t.id.as_str(), t.count))
            .collect();
        assert_eq!(
            held,
            [("soldering_iron", 0), ("pan", -1), ("food_processor", 40)]
        );
        let mut paid = with("making", json!("box"));
        for (value, expected) in [(json!("1"), true), (json!(1), true), (json!("0"), false)] {
            paid["item_vars"][PREPAID] = value;
            assert_eq!(read(paid.clone()).unwrap().prepaid, expected);
        }
    }

    /// What: a recipe id that CRT cannot keep gives no work, and the members
    /// of an old save on the item itself win. Why: BN reads them last. How:
    /// bad ids, then both forms.
    #[test]
    fn the_recipe_comes_from_the_item_or_its_craft_data() {
        for bad in [json!(7), json!(""), json!("x".repeat(257)), json!("a\nb")] {
            assert_eq!(read(with("making", bad)), None);
        }
        assert_eq!(read(json!({"typeid":"craft","craft_data":{}})), None);
        let old = json!({"typeid":"craft","making":"old","comps_used":[{"type":"rag","count":1}]});
        assert_eq!(read(old.clone()).unwrap().needed.len(), 1);
        let mut both = old;
        both["craft_data"] = json!({"making":"new"});
        assert_eq!(read(both).unwrap().recipe, "old");
        assert!(!holds_work(&json!({"typeid":"rag","making":"box"})));
    }
}
