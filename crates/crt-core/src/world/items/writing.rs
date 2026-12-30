//! What is written on a single item: a note, a newspaper, a printed mug.
//!
//! BN rolls the text when it makes the item and keeps its id. Here the id of
//! the physical item, which never changes and is never used again, takes the
//! place of the roll. So nothing new is saved, no random stream moves, and an
//! item in an old save has had its text all along.

use super::World;
use crate::random::Random;

impl World<'_> {
    /// The text that BN `item::info` shows in place of the description. None
    /// for an item with nothing on it, and for one who cannot read.
    pub fn item_writing(&self, id: u64, seed: u64) -> Option<&str> {
        self.map.catalog().snippet(self.item_snippet(id, seed)?)
    }

    /// The BN id of that text.
    pub fn item_snippet(&self, id: u64, seed: u64) -> Option<&str> {
        let item = self.item_id(self.kind_anywhere(id)?);
        let data = self.map.catalog();
        let known = self.item_state(id).and_then(|s| s.snip_id.as_deref());
        let key = Random(seed ^ id.rotate_left(32)).next();
        let snippet = data.snippet_of(item, known, key)?;
        let letters = data
            .item_definition(item)
            .is_some_and(|def| def.flags.contains("SNIPPET_NEEDS_LITERACY"));
        (!letters || !self.illiterate()).then_some(snippet)
    }
}
