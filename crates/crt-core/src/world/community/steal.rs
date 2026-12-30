//! The survivor picks a pocket, the "Steal" entry of BN `game::npc_menu` and
//! `avatar_funcs::try_steal_from_npc`. The caller asks "You may be attacked!"
//! first.
use super::{NpcReport, World};
use crate::{random::Random, Item};
use anyhow::{ensure, Context, Result};

/// One thing that a resident has about them and neither wears nor holds.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Pocketed {
    pub kind: Item,
    pub count: u16,
    source: Source,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Source {
    /// A carried item with its own id.
    Carried(u64),
    /// One of the goods that the resident keeps by name.
    Stock(String),
}

/// How an attempt to steal ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Steal {
    Taken,
    /// Failed, and nobody noticed.
    Missed,
    /// Failed, and the resident noticed.
    Caught,
}

/// BN `dice`.
fn dice(rolls: &mut Random, count: u32, sides: i32) -> i32 {
    let sides = sides.max(1) as u64;
    (0..count).map(|_| 1 + rolls.below(sides) as i32).sum()
}

impl World<'_> {
    /// What can be taken from a resident, carried things first.
    pub fn steal_choices(&self, id: u32) -> Vec<Pocketed> {
        let Some(npc) = self.npc(id).filter(|n| !n.hostile && !self.is_ally(n)) else {
            return Vec::new();
        };
        if !self.ownership_enabled() || !self.combat_enabled() || !self.can_accost(id) {
            return Vec::new();
        }
        let carried = npc.gear.iter().flat_map(|g| &g.carried).filter_map(|&id| {
            let item = self.cargo_item(id)?;
            Some(Pocketed {
                kind: item.kind,
                count: item.count,
                source: Source::Carried(id),
            })
        });
        let catalog = self.map.catalog();
        let stock = npc.stock.iter().filter_map(|(name, &count)| {
            let def = catalog.item_definition(name)?;
            Some(Pocketed {
                kind: catalog
                    .item_kind(name)
                    .filter(|_| !def.liquid || self.bottle(name).is_some())?,
                count: count.min(1),
                source: Source::Stock(name.clone()),
            })
        });
        carried.chain(stock).filter(|loot| loot.count > 0).collect()
    }

    /// Try to take `choice` of [`World::steal_choices`]. A refusal changes
    /// nothing.
    pub fn steal_from_resident(&mut self, id: u32, choice: usize) -> Result<Steal> {
        ensure!(self.combat_enabled(), "stealing requires combat");
        let choices = self.steal_choices(id);
        let loot = choices.get(choice).context("they have nothing like that")?;
        let survivor = self.spell_survivor().context("no survivor")?;
        let dexterity = i32::from(survivor.dexterity);
        let armed = self.weapon().is_some();
        let deft =
            self.has_mutation("DEFT") || self.training().is_some_and(|t| t.has_trait("DEFT"));
        let perception = i32::from(self.resident_perception(id));
        let mut next = self.clone();
        let rolls = &mut next.combat_state().rolls;
        let mut mine = dice(rolls, 3, dexterity);
        if !armed {
            mine += dice(rolls, 4, 3);
        }
        if deft {
            mine += dice(rolls, 2, 6);
        }
        let theirs = dice(rolls, 5, perception);
        let result = if mine >= theirs {
            next.lift(id, loot)?;
            Steal::Taken
        } else if mine >= theirs / 2 {
            Steal::Missed
        } else {
            next.anger(id);
            Steal::Caught
        };
        next.invalidate_visibility();
        let cost = next.elapsed_cost(200);
        next.advance_time(cost)?;
        *self = next;
        Ok(result)
    }

    fn lift(&mut self, id: u32, loot: &Pocketed) -> Result<()> {
        let npc = self.npc(id).context("unknown resident")?;
        let (faction, zone) = (npc.faction.clone(), npc.zone.clone());
        ensure!(zone == self.active_zone(), "move closer to interact");
        let taken = match &loot.source {
            &Source::Carried(item) => {
                let npc = self.npc_mut(id);
                if let Some(gear) = &mut npc.gear {
                    gear.carried.retain(|&other| other != item);
                    if gear.ids().next().is_none() {
                        npc.gear = None;
                    }
                }
                self.drop_stored_items(&zone, self.player, std::iter::once(item));
                vec![item]
            }
            Source::Stock(name) => {
                let stock = &mut self.npc_mut(id).stock;
                let held = stock.get_mut(name).context("they have nothing like that")?;
                *held -= 1;
                if *held == 0 {
                    stock.remove(name);
                }
                if self.bottle(name).is_some() {
                    let mut report = NpcReport::default();
                    self.hand_pack(name, &mut report)?;
                    report.received
                } else {
                    let mut made = Vec::new();
                    self.make_product(name, 1, self.player, None, &mut made)?;
                    made
                }
            }
        };
        for item in taken {
            self.mark_resident_goods(&faction, item);
            self.receive_native_supply(item)?;
        }
        self.settle_theft();
        Ok(())
    }
}
