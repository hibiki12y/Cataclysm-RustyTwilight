//! Work that BN keeps inside an item of type `craft`.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{NativeItemState, StartingItem};

/// The state of one unfinished item. It belongs to one physical item.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UnfinishedCraft {
    /// BN recipe id. It may be unknown to this catalog.
    pub recipe: String,
    pub batch: u16,
    /// Ten-millionths of the work, 0 to [`Self::FULL`].
    pub counter: u32,
    /// The counter at which the next mistake happens, below [`Self::FULL`].
    /// None: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<u32>,
    /// `comps_used`: what the job needs in total, by item id.
    pub needed: BTreeMap<String, u32>,
    /// What is left of it, in the order of BN.
    pub parts: Vec<StartingItem>,
    /// `cached_tool_selections`, in the order of BN.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<CachedTool>,
    /// `craft_tools_fully_prepaid`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prepaid: bool,
}

/// A tool that BN selected. `count` is for one batch, as BN wrote it: above 0
/// charges, 0 paid, below 0 only needed.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CachedTool {
    pub id: String,
    pub count: i32,
}

const MAX_TEXT: usize = 256;
const MAX_NEEDED: usize = 512;
const MAX_TOOLS: usize = 128;
const MAX_COPIES: u64 = u16::MAX as u64;
/// Charges of all rows together, far above what a recipe of BN needs. It
/// bounds the number of stacks that a job makes of them.
const MAX_CHARGES: u64 = 1 << 30;

impl UnfinishedCraft {
    /// `item_counter` of a finished craft.
    pub const FULL: u32 = 10_000_000;

    /// The share that BN shows in the name of the item.
    pub fn percent(&self) -> u32 {
        self.counter / 100_000
    }

    pub(crate) fn valid(&self) -> bool {
        let (mut copies, mut charges) = (0, 0);
        !self.recipe.is_empty()
            && self.recipe.len() <= MAX_TEXT
            && self.batch > 0
            && self.counter <= Self::FULL
            && self.failure.map_or(true, |at| at < Self::FULL)
            && self.needed.len() <= MAX_NEEDED
            && self
                .needed
                .iter()
                .all(|(id, &n)| !id.is_empty() && id.len() <= MAX_TEXT && n > 0)
            && self.tools.len() <= MAX_TOOLS
            && self.tools.iter().all(|tool| tool.id.len() <= MAX_TEXT)
            && self
                .parts
                .iter()
                .all(|part| Self::valid_part(part, &mut copies, &mut charges))
    }

    /// A part, with everything inside it, holds no other craft.
    fn valid_part(part: &StartingItem, copies: &mut u64, charges: &mut u64) -> bool {
        *copies = copies.saturating_add(u64::from(part.count));
        let held = u64::from(part.count) * u64::from(part.charges.unwrap_or(0));
        *charges = charges.saturating_add(held);
        part.count > 0
            && *copies <= MAX_COPIES
            && *charges <= MAX_CHARGES
            && part.native.as_ref().map_or(true, Self::valid_state)
            && part
                .contents
                .iter()
                .chain(&part.gun_mods)
                .all(|inner| Self::valid_part(inner, copies, charges))
    }

    fn valid_state(state: &NativeItemState) -> bool {
        // The part becomes an item again, so it needs a state that an item
        // may have.
        state.craft.is_none() && state.valid()
    }

    /// The text of the ids and the variables, for the size limit of a state.
    /// Every copy of a row gets its own variables.
    pub(crate) fn text_bytes(&self) -> usize {
        fn part(it: &StartingItem) -> usize {
            let vars = it.native.iter().flat_map(|s| &s.vars);
            let vars: usize = vars.map(|(k, v)| k.len() + v.len()).sum();
            let inner = it.contents.iter().chain(&it.gun_mods).map(part);
            inner.fold(
                it.id
                    .len()
                    .saturating_add(vars.saturating_mul(it.count as usize)),
                usize::saturating_add,
            )
        }
        let parts = self.parts.iter().map(part);
        parts.fold(self.recipe.len(), usize::saturating_add)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn craft() -> UnfinishedCraft {
        UnfinishedCraft {
            recipe: "box".into(),
            batch: 1,
            counter: 0,
            failure: None,
            needed: BTreeMap::new(),
            parts: Vec::new(),
            tools: Vec::new(),
            prepaid: false,
        }
    }

    /// What: values that no BN save writes are refused. Why: a save can be
    /// edited by hand. How: change one field at a time.
    #[test]
    fn a_craft_has_bounded_values() {
        assert!(craft().valid());
        let changed = |change: fn(&mut UnfinishedCraft)| {
            let mut it = craft();
            change(&mut it);
            it.valid()
        };
        assert!(!changed(|c| c.batch = 0));
        assert!(!changed(|c| c.recipe.clear()));
        assert!(!changed(|c| c.counter = UnfinishedCraft::FULL + 1));
        assert!(!changed(|c| c.failure = Some(UnfinishedCraft::FULL)));
        assert!(changed(|c| c.counter = UnfinishedCraft::FULL));
        assert!(!changed(|c| {
            c.needed.insert("plank".into(), 0);
        }));
        assert!(!changed(|c| c.parts.push(StartingItem::default())));
        let row = |count, charges, native| StartingItem {
            id: "glue".into(),
            count,
            charges,
            native,
            ..Default::default()
        };
        let with = |part: StartingItem| {
            let mut it = craft();
            it.parts = vec![part];
            it
        };
        assert!(with(row(1, Some(72_000), None)).valid());
        assert!(!with(row(65_535, Some(u32::MAX), None)).valid());
        // States that no item may have.
        let fuse = NativeItemState {
            fuse: Some(0),
            ..Default::default()
        };
        assert!(!with(row(1, None, Some(fuse))).valid());
        let unnamed = NativeItemState {
            vars: [(String::new(), "x".into())].into(),
            ..Default::default()
        };
        assert!(!with(row(1, None, Some(unnamed))).valid());
        // Each copy counts its variables.
        let long = NativeItemState {
            vars: [("note".into(), "x".repeat(100))].into(),
            ..Default::default()
        };
        assert!(with(row(1_000, None, Some(long))).text_bytes() > 100_000);
    }

    /// What: no part may hide a second craft. Why: the parts come back as
    /// items without any check. How: nest a craft state in contents.
    #[test]
    fn a_part_holds_no_craft() {
        let inner = StartingItem {
            id: "craft".into(),
            count: 1,
            native: Some(NativeItemState {
                craft: Some(Box::new(craft())),
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut outer = craft();
        outer.parts = vec![StartingItem {
            id: "jar".into(),
            count: 1,
            contents: vec![inner],
            ..Default::default()
        }];
        assert!(!outer.valid());
    }
}
