//! The ids that a map may name. Magic can add items and monsters to a catalog
//! after its maps were read. A map that needs one of them stays unavailable,
//! although the check only runs when the map is requested.

use std::ops::Deref;

use crate::{catalog::Late, Catalog};

/// A catalog, with or without the later items and monsters.
#[derive(Clone, Copy)]
pub(crate) struct Known<'a> {
    catalog: &'a Catalog,
    hidden: Option<&'a Late>,
}

impl<'a> Known<'a> {
    /// The ids that existed when the maps were read.
    pub(super) fn at_load(catalog: &'a Catalog) -> Self {
        Self {
            catalog,
            hidden: Some(&catalog.late),
        }
    }

    pub(super) fn has_item(self, id: &str) -> bool {
        self.catalog.has_item(id) && !self.hidden.is_some_and(|late| late.items.contains(id))
    }

    pub(super) fn has_monster(self, id: &str) -> bool {
        self.catalog.has_monster(id) && !self.hidden.is_some_and(|late| late.monsters.contains(id))
    }
}

/// All ids of the catalog.
impl<'a> From<&'a Catalog> for Known<'a> {
    fn from(catalog: &'a Catalog) -> Self {
        Self {
            catalog,
            hidden: None,
        }
    }
}

impl Deref for Known<'_> {
    type Target = Catalog;

    fn deref(&self) -> &Catalog {
        self.catalog
    }
}
