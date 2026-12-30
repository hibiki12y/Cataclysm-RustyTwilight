//! Per-item inventory letter (`invlet`) and favourite mark (`favorite`).
//!
//! Both ride inside [`NativeItemState::vars`](crate::character::NativeItemState::vars)
//! (the `B22:carrier` state), so they follow the physical item id automatically
//! across drop, pickup, zone travel, save, and restore without any new table.

use super::super::World;
use crate::character::NativeItemState;
use crate::{world::gates, Point};
use anyhow::{ensure, Result};

const INVLET_VAR: &str = "invlet";
const FAVORITE_VAR: &str = "favorite";
/// BN `inv_chars`, without the braces and the two characters that close an
/// item list or end an entry in this client.
const SYMBOLS: &str = "!\"#&()*+:=@[\\]^_|";

/// The record of an item without its letter, or None when nothing is left.
pub(super) fn without_letter(state: &NativeItemState) -> Option<NativeItemState> {
    let mut state = state.clone();
    state.vars.remove(INVLET_VAR);
    state.nonempty()
}

/// Whether an item can carry `letter`: BN allows no digit.
pub fn item_letter_allowed(letter: char) -> bool {
    letter.is_ascii_alphabetic() || SYMBOLS.contains(letter)
}

impl World<'_> {
    /// Whether this game has item letters.
    pub fn item_letters_enabled(&self) -> bool {
        self.in_wave(gates::UI_PICKUP_RULES)
    }

    /// Assigned inventory letter for item `id`, if any.
    pub fn item_letter(&self, id: u64) -> Option<char> {
        if !self.in_wave(gates::UI_PICKUP_RULES) {
            return None;
        }
        let text = self.item_state(id)?.vars.get(INVLET_VAR)?;
        let mut chars = text.chars();
        let ch = chars.next()?;
        chars.next().is_none().then_some(ch)
    }

    /// The carried item that has `letter`.
    pub fn lettered_item(&self, letter: char) -> Option<u64> {
        self.instances()
            .filter(|it| it.position.is_none())
            .map(|it| it.id)
            .find(|&id| self.item_letter(id) == Some(letter))
    }

    /// Assign or clear the inventory letter of physical item `id`. As BN
    /// `reassign_item`, a carried item that had the letter takes the old
    /// letter of this one.
    pub fn set_item_letter(&mut self, id: u64, letter: Option<char>) -> Result<()> {
        ensure!(
            self.in_wave(gates::UI_PICKUP_RULES),
            "item letters require the rules of the current wave"
        );
        ensure!(
            letter.map_or(true, item_letter_allowed),
            "invalid inventory letter"
        );
        let old = self.item_letter(id);
        let other = letter
            .and_then(|ch| self.lettered_item(ch))
            .filter(|&other| other != id);
        self.write_letter(id, letter)?;
        if let Some(other) = other {
            self.write_letter(other, old)?;
        }
        Ok(())
    }

    pub(super) fn write_letter(&mut self, id: u64, letter: Option<char>) -> Result<()> {
        self.update_item_state(id, |state| match letter {
            Some(ch) => {
                state.vars.insert(INVLET_VAR.into(), ch.to_string());
            }
            None => {
                state.vars.remove(INVLET_VAR);
            }
        })
    }

    /// Whether physical item `id` is marked as a favourite.
    pub fn item_favorite(&self, id: u64) -> bool {
        self.in_wave(gates::UI_PICKUP_RULES)
            && self
                .item_state(id)
                .and_then(|s| s.vars.get(FAVORITE_VAR))
                .is_some_and(|v| v == "1")
    }

    /// Every favourite of this area, with the square that it lies on. One that
    /// the survivor carries has none. What is inside another item counts too.
    pub fn favorite_items(&self) -> Vec<(u64, Option<Point>)> {
        if !self.in_wave(gates::UI_PICKUP_RULES) {
            return Vec::new();
        }
        self.items
            .native
            .iter()
            .filter(|(_, state)| state.vars.get(FAVORITE_VAR).is_some_and(|v| v == "1"))
            .filter_map(|(&id, _)| {
                let root = self.items.nested.root(id);
                Some((id, self.items.batch(root)?.1.position))
            })
            .collect()
    }

    /// Mark or unmark physical item `id` as a favourite.
    pub fn set_item_favorite(&mut self, id: u64, favorite: bool) -> Result<()> {
        ensure!(
            self.in_wave(gates::UI_PICKUP_RULES),
            "item favourites require the rules of the current wave"
        );
        self.update_item_state(id, |state| {
            if favorite {
                state.vars.insert(FAVORITE_VAR.into(), "1".into());
            } else {
                state.vars.remove(FAVORITE_VAR);
            }
        })
    }

    /// Carried, unequipped items eligible for bulk drop (excludes favourites).
    pub fn bulk_drop_candidates(&self) -> Vec<u64> {
        self.instances()
            .filter(|it| it.position.is_none() && !it.equipped && !self.item_favorite(it.id))
            .map(|it| it.id)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Catalog, MapSpec, Outcome, Point, Wave};
    use serde_json::json;
    use std::{path::Path, sync::OnceLock};

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
        })
    }

    fn yard() -> World<'static> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": ["....."], "fill_ter": "t_floor"})).unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w
    }

    /// What: an assigned letter persists across drop, pickup, and snapshot restore.
    /// Why: letters live on the physical item state so players keep their bindings.
    /// How: assign `'q'` to a rag, drop it, pick it back up, save, and restore.
    #[test]
    fn item_letter_persists_across_drop_pickup_and_save() {
        let mut w = yard();
        let rag = data().item_kind("rag").unwrap();
        let id = w.give_starting_item(rag).unwrap();
        w.set_item_letter(id, Some('q')).unwrap();
        assert_eq!(w.item_letter(id), Some('q'));
        assert!(matches!(
            w.apply(Action::Drop {
                id,
                count: 1,
                position: Point { x: 0, y: 0 },
            }),
            Outcome::Dropped(_)
        ));
        assert_eq!(w.item_letter(id), Some('q'));
        assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
        assert_eq!(w.item_letter(id), Some('q'));

        let saved = w.snapshot().unwrap();
        let mut reloaded = yard();
        reloaded
            .restore_snapshot(&saved, |_| unreachable!())
            .unwrap();
        assert_eq!(reloaded.item_letter(id), Some('q'));
    }

    /// What: favourite items are excluded from bulk-drop candidates and recipe inputs.
    /// Why: players mark gear favourite to protect it from accidental loss.
    /// How: mark one rag favourite and check both `bulk_drop_candidates` and
    /// `check_requirements` before and after adding an un-favourited rag.
    #[test]
    fn favorite_excluded_from_bulk_drop_and_craft_inputs() {
        let recipes = crate::crafting::RecipeCatalog::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap();
        let reqs = crate::crafting::Requirements {
            components: vec![vec![crate::crafting::Component {
                id: "rag".into(),
                count: 1,
                recoverable: false,
            }]],
            ..Default::default()
        };
        let mut w = yard();
        let rag = data().item_kind("rag").unwrap();
        let kept = w.give_starting_item(rag).unwrap();
        w.set_item_favorite(kept, true).unwrap();
        assert!(w.item_favorite(kept));
        assert!(!w.bulk_drop_candidates().contains(&kept));
        assert!(w.check_requirements(&recipes, &reqs, 1).is_err());

        let loose = w.give_starting_item(rag).unwrap();
        assert!(!w.item_favorite(loose));
        assert!(w.bulk_drop_candidates().contains(&loose));
        assert!(w.check_requirements(&recipes, &reqs, 1).is_ok());
    }
}
