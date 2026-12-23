//! Mission hand-ins and barter operate on real carried or adjacent objects.
//! Reports can consume a wielded objective. Worn or loaded items stay put.
use super::{Item, World};
use crate::Freshness;
use anyhow::{ensure, Context, Result};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transfer {
    Sale,
    Report,
    Scenario,
}

impl World<'_> {
    pub(in crate::world) fn trade_base(&self, name: &str) -> Option<u32> {
        let def = self.map.catalog().item_definition(name)?;
        let price = u32::try_from(def.price_postapoc.unwrap_or(def.price)).ok()?;
        (price > 0
            && !def.liquid
            && !def.flags.contains("NO_DROP")
            && !def.flags.contains("TRADER_AVOID"))
        .then_some(price)
    }

    /// A container with something in it is neither sold nor handed in: a
    /// stock and a mission count types, so the contents would be lost.
    fn transferable(&self, id: u64, purpose: Transfer) -> bool {
        !self.holds_items(id) && self.fit_for_transfer(id, purpose)
    }

    /// Everything that a transfer asks of an item except that it is empty.
    fn fit_for_transfer(&self, id: u64, purpose: Transfer) -> bool {
        self.instance(id).is_some_and(|it| {
            // BN includes the primary weapon in a quest's crafting inventory.
            // With no pockets, picking up a trade writ puts it in the hand.
            let in_hand = purpose == Transfer::Report
                && self.weapon_instance() == Some(id)
                && self.mission_chains_enabled()
                && !self
                    .item_definition(it.kind)
                    .is_some_and(|d| d.flags.contains("NO_UNWIELD"));
            (!it.equipped || in_hand)
                && self.conjured_seconds(id).is_none()
                && (!self.vehicle_assembly_enabled()
                    || self.item_id(it.kind) != "generic_folded_vehicle")
                && !self.needs_container(it.kind)
                && it.position.map_or(true, |p| self.can_access_items(p))
        }) && self.caged_cat(id).is_none()
            && !self.items.ammo.loads.contains_key(&id)
            && !self.items.ammo.has_attachments(id)
            && !self.tool_running(id)
            && !self
                .food_for_npc(id)
                .is_some_and(|f| f.freshness == Freshness::Rotten)
    }

    pub(in crate::world) fn trader_item(&self, id: u64) -> Option<&str> {
        self.ware(id).filter(|_| !self.holds_items(id))
    }

    /// Whether the item would be bought if it held nothing.
    pub(in crate::world) fn sellable_when_empty(&self, id: u64) -> bool {
        self.holds_items(id)
            && self
                .ware(id)
                .is_some_and(|name| self.trade_base(name).is_some())
    }

    /// The type that a sale of this item would add to a stock, whatever is
    /// inside it.
    fn ware(&self, id: u64) -> Option<&str> {
        let item = self.instance(id)?;
        let batch = self.items.batch(id)?.1;
        let def = self.item_definition(item.kind)?;
        if item.position.is_some()
            || !self.fit_for_transfer(id, Transfer::Sale)
            || batch.damage != 0
            || self
                .food_for_npc(id)
                .is_some_and(|f| f.stats.spoils_seconds > 0)
            || self.items.portions.contains_key(&id)
            || (item.kind == Item::Bandage && item.count != def.default_charges)
            || batch
                .stored_charges
                .is_some_and(|n| n != def.battery.map_or(def.tool_initial, |b| b.initial))
        {
            return None;
        }
        Some(&def.id)
    }

    pub(in crate::world) fn remove_sale(&mut self, id: u64) -> Result<()> {
        ensure!(self.trader_item(id).is_some(), "not an unworn whole item");
        let count = self.items.isolate(id).count;
        for _ in 0..count {
            self.items.consume_one(id);
        }
        Ok(())
    }

    /// A single physical objective uses the same eligibility rules as
    /// hand-in, including carried gear and accessible adjacent squares.
    pub(in crate::world) fn can_hand_in_object(&self, name: &str) -> bool {
        self.instances()
            .any(|it| self.item_id(it.kind) == name && self.transferable(it.id, Transfer::Report))
    }

    pub(in crate::world) fn hand_in(&mut self, name: &str, remaining: u32) -> Result<()> {
        self.deliver_items(name, remaining, Transfer::Report)
            .map(drop)
    }

    /// A scenario without a giver consumes one carried item. Nearby shelves
    /// are valid for a deliberate NPC hand-in, but never for auto-completion.
    pub(in crate::world) fn deliver_carried_item(&mut self, name: &str) -> Result<u64> {
        self.deliver_items(name, 1, Transfer::Scenario)
    }

    fn deliver_items(&mut self, name: &str, mut remaining: u32, purpose: Transfer) -> Result<u64> {
        let carried = purpose == Transfer::Scenario;
        let kind = self
            .map
            .catalog()
            .item_kind(name)
            .context("unknown quest item")?;
        if self.item_definition(kind).is_some_and(|def| def.liquid) {
            let containers: Vec<_> = self
                .instances()
                .filter(|it| {
                    !it.equipped
                        && it
                            .position
                            .map_or(true, |p| !carried && self.can_access_items(p))
                })
                .filter_map(|it| {
                    let stack = self.contents(it.id)?;
                    (stack.kind == kind
                        && !self
                            .food_for_npc(it.id)
                            .is_some_and(|f| f.freshness == Freshness::Rotten))
                    .then_some((it.id, stack.charges))
                })
                .collect();
            for (id, charges) in containers {
                let given = u32::from(charges).min(remaining);
                self.remove_liquid_portions(id, given as u16);
                remaining -= given;
                if remaining == 0 {
                    return Ok(id);
                }
            }
            anyhow::bail!("need {remaining} more {name}")
        }
        let mut ids: Vec<_> = self
            .instances()
            .filter(|it| {
                it.kind == kind
                    && (!carried || it.position.is_none())
                    && self.transferable(it.id, purpose)
            })
            .map(|it| it.id)
            .collect();
        // Spend any spare copies before taking the last item from the hand.
        if let Some(wielded) = self.weapon_instance() {
            ids.sort_by_key(|&id| id == wielded);
        }
        for id in ids {
            let charges = self.pack_charges(id).unwrap_or(1);
            let given = u32::from(charges).min(remaining) as u16;
            if given == charges && self.weapon_instance() == Some(id) {
                self.items.equip_weapon(None);
                self.reset_aim();
                self.invalidate_visibility();
            }
            self.consume_material(id, given);
            remaining -= u32::from(given);
            if remaining == 0 {
                return Ok(id);
            }
        }
        anyhow::bail!("need {remaining} more {name}")
    }
}
