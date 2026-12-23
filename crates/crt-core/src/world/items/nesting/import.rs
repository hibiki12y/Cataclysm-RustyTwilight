//! The contents of a BN save stay where BN had them. BN limits none of them
//! at load: an overfull vessel, a sheath, a tool or a gun keeps its items.

use anyhow::{ensure, Context, Result};

use super::Nests;
use crate::{character::StartingItem, gates, world::World, Item, ItemDefinition};

/// Whether a row of a BN save can stay inside `holder`. CRT keeps one liquid
/// in a vessel and nothing beside it, and a stack holds nothing. A body keeps
/// no items in CRT, and a lit fuse burns only outside.
pub(in crate::world) fn stays_inside(
    holder: &ItemDefinition,
    child: &ItemDefinition,
    row: &StartingItem,
) -> bool {
    let loose_liquid = child.liquid && child.count_by_charges && row.container.is_none();
    !holder.count_by_charges
        && !holder.flags.contains("CORPSE")
        && !loose_liquid
        && row.native.as_ref().map_or(true, |s| s.fuse.is_none())
}

impl Nests {
    /// Take the items of a floor that was built apart, with all ids moved.
    pub(in crate::world::items) fn append_shifted(&mut self, other: Self, offset: u64) {
        self.items
            .extend(other.items.into_iter().map(|(id, mut nested)| {
                nested.parent += offset;
                if let Some(liquid) = &mut nested.batch.contents {
                    liquid.id += offset;
                }
                (id + offset, nested)
            }));
        self.inside
            .extend(other.inside.into_iter().map(|(parent, mut list)| {
                list.iter_mut().for_each(|id| *id += offset);
                (parent + offset, list)
            }));
    }
}

impl World<'_> {
    /// Whether no item at all can have this object inside: a liquid without a
    /// vessel, or a lit explosive. A restore refuses both there.
    pub(in crate::world::items) fn bound_outside(&self, id: u64) -> bool {
        let loose_liquid = self
            .instance(id)
            .and_then(|it| self.item_definition(it.kind))
            .is_some_and(|d| d.liquid && d.count_by_charges);
        loose_liquid || self.item_state(id).is_some_and(|s| s.fuse.is_some())
    }

    /// Move an object that was just placed on the ground into `parent`, which
    /// lies on the ground too. A BN save has no limits, so none are checked.
    pub(in crate::world::items) fn nest_starting_item(
        &mut self,
        parent: u64,
        child: u64,
    ) -> Result<()> {
        ensure!(parent != child, "an item inside itself");
        self.items.isolate(parent);
        self.items.isolate(child);
        let mut batch = self.items.batches.remove(&child).context("nested item")?;
        let at = batch.position.take().context("nested item on the ground")?;
        self.items
            .remove_ground(at, batch.kind, u32::from(batch.count));
        self.items.nested.insert(parent, child, batch);
        Ok(())
    }

    /// Weight and volume that the direct contents add, by the rules of
    /// item::weight and item::volume. A gun weighs only its parts and its
    /// magazine, which CRT counts apart. A flexible item grows by its
    /// contents, and a magazine sticks out of its well. False before the
    /// rules of this package.
    pub(in crate::world) fn add_bn_contents(
        &self,
        id: u64,
        kind: Item,
        size: &mut (u64, u64),
    ) -> bool {
        if !self.in_wave(gates::ITEMS_NESTED_STORAGE_IMPORT) {
            return false;
        }
        let data = self.map.catalog();
        let def = self.item_definition(kind);
        let gun = data.gun_stats(kind).is_some();
        let flexible = def.is_some_and(|d| d.flexible);
        let mut magazine = def.map(|d| d.magazine_well_ml);
        for &child in self.items.nested.children(id) {
            let Some((weight, volume)) = self.nested_dimensions(child) else {
                continue;
            };
            if !gun {
                size.0 = size.0.saturating_add(weight);
            }
            if flexible {
                size.1 = size.1.saturating_add(volume);
            }
            // BN asks only the first magazine inside.
            let is_magazine = self.items.nested.get(child).is_some_and(|b| {
                data.magazine_stats(b.kind).is_some()
                    || self
                        .item_definition(b.kind)
                        .is_some_and(|d| d.battery.is_some())
            });
            if is_magazine && !gun {
                if let Some(well) = magazine.take() {
                    size.1 = size.1.saturating_add(volume.saturating_sub(well));
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a liquid beside other things, the contents of a stack or of a
    /// body, and a lit fuse leave their holder. Ask each case on its own.
    #[test]
    fn a_row_stays_inside_unless_crt_cannot_hold_it() {
        let item = || ItemDefinition::default();
        let row = StartingItem::default();
        assert!(stays_inside(&item(), &item(), &row));
        let mut body = item();
        body.flags.insert("CORPSE".into());
        assert!(!stays_inside(&body, &item(), &row));
        let mut stack = item();
        stack.count_by_charges = true;
        assert!(!stays_inside(&stack, &item(), &row));
        let mut water = stack;
        water.liquid = true;
        assert!(!stays_inside(&item(), &water, &row));
        let lit = StartingItem {
            native: Some(crate::character::NativeItemState {
                fuse: Some(Default::default()),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(!stays_inside(&item(), &item(), &lit));
    }
}
