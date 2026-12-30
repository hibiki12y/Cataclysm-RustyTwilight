//! Lay out a packed profession for the survivor. See
//! `character/gear/packed.rs` for what BN puts inside.
use super::{Item, ItemInstance, Outfit, StartingItem, World};
use crate::{world::items::found, Catalog};

/// The record as it is placed. Food lies beside a package without a factory
/// seal, like the food that a map brings: nobody eats out of a package here.
/// `beside` gets it once for each of the `copies` of the package.
pub(super) fn lay_out(
    data: &Catalog,
    gear: &StartingItem,
    copies: u32,
    beside: &mut Vec<StartingItem>,
) -> StartingItem {
    let mut own = StartingItem {
        contents: Vec::new(),
        ..gear.clone()
    };
    if let Some(vessel) = gear.container.as_deref() {
        found::pour(data, &mut own, vessel);
    }
    let copies = copies.saturating_mul(gear.count);
    let holder = data.item_definition(&gear.id);
    let sealed = holder.is_some_and(found::seals_solids);
    let first = beside.len();
    for child in &gear.contents {
        let child = lay_out(data, child, copies, beside);
        let eaten = data
            .item_definition(&child.id)
            .is_some_and(|def| def.kind == "COMESTIBLE" && !def.liquid);
        if eaten && !sealed {
            beside.push(StartingItem {
                count: child.count.saturating_mul(copies),
                ..child
            });
        } else {
            own.contents.push(child);
        }
    }
    // Taking the food out breaks a seal.
    let opened = holder.and_then(|def| def.unseals_into.as_deref());
    if let Some(id) = opened.filter(|id| beside.len() > first && data.has_item(id)) {
        own.id = id.to_owned();
    }
    own
}

/// Put the straps on the guns. The record keeps them inside, where games
/// before [`crate::gates::ITEMS_GUN_SLINGS`] have them.
pub(super) fn fit_slings(data: &Catalog, gear: &mut StartingItem) {
    let stats = |id: &str| data.gun_mod_stats(data.item_kind(id)?);
    let gun = data.item_kind(&gear.id).and_then(|id| data.gun_stats(id));
    let (slings, rest) = std::mem::take(&mut gear.contents)
        .into_iter()
        .partition(|part| gun.is_some() && stats(&part.id).is_some_and(|part| part.armor));
    gear.gun_mods.extend::<Vec<_>>(slings);
    gear.contents = rest;
    for child in &mut gear.contents {
        fit_slings(data, child);
    }
}

impl Outfit {
    /// Name the pairs that the rules of a save compare.
    pub(super) fn record_pair(&mut self, world: &World<'_>, holder: u64, item: ItemInstance) {
        let data = world.map.catalog();
        let Some(def) = data.definition_for_item(item.kind) else {
            return;
        };
        let device = |kind: Item| {
            world.empty_tool_cell_slot(holder).is_some() && world.tool_takes(holder, kind)
        };
        let pairs = if data.gun_stats(item.kind).is_some() {
            &mut self.issued.holstered
        } else if def.battery.is_some() && device(item.kind) {
            &mut self.issued.device_cells
        } else if data.magazine_stats(item.kind).is_some() && !def.flags.contains("SPEEDLOADER") {
            &mut self.issued.pouched
        } else {
            return;
        };
        if def.battery.is_some() || world.can_holster(holder, item.id) {
            pairs.push((holder, item.id));
        }
    }
}

/// One thing inside another: its holder, its own id and its amount.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackedGear {
    pub holder: u64,
    pub id: u64,
    pub kind: Item,
    /// Charges of a drink, a stack, a cell or a load. None is the default.
    pub amount: Option<u32>,
}

impl World<'_> {
    /// Every item, drink, round, magazine and gun part inside another item,
    /// in the order of the holders.
    pub fn packed_gear(&self) -> Vec<PackedGear> {
        let nested = self.items.nested.batches();
        let mut all: Vec<_> = nested
            .map(|(id, batch)| PackedGear {
                holder: self.items.nested.parent(id).expect("nested item"),
                id,
                kind: batch.kind,
                amount: batch
                    .stored_charges
                    .or(self.items.portions.get(&id).map(|&n| n.into())),
            })
            .collect();
        let outer = self.items.batches();
        let inner = self.items.nested.batches().map(|(id, batch)| (id, *batch));
        for (holder, batch) in outer.chain(inner) {
            let drink = batch.contents.map(|drink| PackedGear {
                holder,
                id: drink.id,
                kind: drink.kind,
                amount: Some(drink.charges.into()),
            });
            all.extend(drink);
        }
        let ammo = &self.items.ammo;
        let fitted = ammo.mods.iter();
        let fitted = fitted.flat_map(|(&gun, parts)| parts.iter().map(move |part| (gun, part)));
        let fitted = fitted.chain(
            ammo.installed
                .iter()
                .map(|(&gun, magazine)| (gun, magazine)),
        );
        all.extend(fitted.map(|(holder, part)| PackedGear {
            holder,
            id: part.id,
            kind: part.batch.kind,
            amount: None,
        }));
        // Rounds have no id of their own.
        all.extend(ammo.loads.iter().map(|(&holder, load)| PackedGear {
            holder,
            id: holder,
            kind: load.ammo,
            amount: Some(load.rounds.into()),
        }));
        all.sort_unstable_by_key(|gear| (gear.holder, gear.id));
        all
    }
}
