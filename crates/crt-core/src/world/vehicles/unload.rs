//! Solid fuel from the vehicle plan, after BN `act_vehicle_unload_fuel`.
//! The fuel type is chosen once for the whole vehicle, never by screen row.
use super::{bunker_capacity, generators::charges_per_item, World};
use crate::{character::StartingItem, world::items::ItemDrop, Outcome};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

impl World<'_> {
    /// Both the menu and the transfer see the same working stores on every
    /// deck. Count a partly spent charge only as fuel still in the reactor.
    fn solid_fuel_stores(&self, id: u32) -> impl Iterator<Item = (u32, usize, &str, u32)> {
        let items = self.map.catalog();
        self.decks(id).flat_map(move |deck| {
            let data = self.parts_data();
            deck.parts
                .iter()
                .enumerate()
                .filter_map(move |(index, part)| {
                    let fuel = part.fuel.as_deref()?;
                    if part.hp == 0
                        || fuel == "battery"
                        || !items
                            .item_definition(fuel)
                            .is_some_and(|it| !it.liquid && it.count_by_charges)
                    {
                        return None;
                    }
                    let def = data.part_def(part);
                    if self.reactor_room(def, fuel).is_none()
                        && bunker_capacity(items, data, def, fuel) == 0
                    {
                        return None;
                    }
                    let remaining = part
                        .charges
                        .saturating_sub(u32::from(part.systems.generator.partial_charge()));
                    Some((deck.id, index, fuel, remaining))
                })
        })
    }

    /// Removable charges by fuel id. Batteries, liquid tanks, turret rounds
    /// and incomplete plutonium cells do not belong in this menu.
    pub fn vehicle_solid_fuels(&self, id: u32) -> BTreeMap<String, u32> {
        let mut totals = BTreeMap::<String, u64>::new();
        if !self.can_service_vehicle(id) {
            return BTreeMap::new();
        }
        for (_, _, fuel, remaining) in self.solid_fuel_stores(id) {
            *totals.entry(fuel.to_owned()).or_default() += u64::from(remaining);
        }
        totals
            .into_iter()
            .filter_map(|(fuel, charges)| {
                let count = u32::try_from(charges / charges_per_item(&fuel)).ok()?;
                (count > 0).then_some((fuel, count))
            })
            .collect()
    }

    /// Unload into the pack or at the survivor's feet, as a single operation.
    /// A rejected drop cannot leave a second copy in the bunker.
    pub fn unload_vehicle_fuel(&mut self, id: u32, fuel: &str) -> Result<u32> {
        let count = *self
            .vehicle_solid_fuels(id)
            .get(fuel)
            .context("no such solid fuel")?;
        let mut next = self.clone();
        let mut left = u64::from(count) * charges_per_item(fuel);
        for (deck, index, kind, remaining) in self.solid_fuel_stores(id) {
            if kind != fuel {
                continue;
            }
            let taken = left.min(u64::from(remaining)) as u32;
            next.vehicle_mut(deck).parts[index].remove_charges(taken);
            left -= u64::from(taken);
            if left == 0 {
                break;
            }
        }
        ensure!(left == 0, "fuel amount changed");
        let stack = StartingItem {
            id: fuel.to_owned(),
            count: 1,
            charges: Some(count),
            ..Default::default()
        };
        let spilled: Vec<_> = next
            .place_bn_stack(next.player, &[stack])?
            .into_iter()
            .filter(|&item| !matches!(next.pickup(item), Outcome::PickedUp(_)))
            .collect();
        ensure!(
            spilled.is_empty()
                || next.settle_overflowing(next.player, &spilled, false) != ItemDrop::Refused,
            "no room for the unloaded fuel"
        );
        *self = next;
        Ok(count)
    }
}
