//! The batches that the survivor carries, by id and by type. Many rules ask
//! several times a turn for the few items of some types, so the answer must
//! not depend on how much else is in the bag.
use std::collections::{BTreeMap, BTreeSet};

use super::Item;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Carried {
    ids: BTreeSet<u64>,
    kinds: BTreeMap<Item, BTreeSet<u64>>,
}

impl Carried {
    pub(super) fn insert(&mut self, id: u64, kind: Item) {
        self.ids.insert(id);
        self.kinds.entry(kind).or_default().insert(id);
    }

    pub(super) fn remove(&mut self, id: u64, kind: Item) {
        self.ids.remove(&id);
        if let Some(ids) = self.kinds.get_mut(&kind) {
            ids.remove(&id);
            if ids.is_empty() {
                self.kinds.remove(&kind);
            }
        }
    }

    /// The batch became another type in its place.
    pub(super) fn retype(&mut self, id: u64, from: Item, to: Item) {
        self.remove(id, from);
        self.insert(id, to);
    }

    pub(super) fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Whether a carried batch starts with this id.
    pub(super) fn has(&self, id: u64) -> bool {
        self.ids.contains(&id)
    }

    /// Ascending.
    pub(super) fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.ids.iter().copied()
    }

    pub(super) fn kinds(&self) -> impl Iterator<Item = Item> + '_ {
        self.kinds.keys().copied()
    }

    /// The batches of the types that `keep` names, ascending.
    pub(super) fn of(&self, keep: impl Fn(Item) -> bool) -> Vec<u64> {
        let mut found: Vec<u64> = self
            .kinds
            .iter()
            .filter(|&(&kind, _)| keep(kind))
            .flat_map(|(_, ids)| ids.iter().copied())
            .collect();
        found.sort_unstable();
        found
    }
}
