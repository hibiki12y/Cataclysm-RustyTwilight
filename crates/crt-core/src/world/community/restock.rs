//! Shops get new goods every three days, for as much money as their faction
//! has. BN restocks when the trade window opens and counts from that visit.
//! Here the clock of the world counts, because looking at goods is no action.
//! A delivery replaces the whole stock (BN `npc::shop_restock`).
use super::super::gates;
use super::features::{Case, Feature};
use super::{Duty, Npc, World, MAX_STOCK};
use crate::{random::Random, Catalog, MOVES_PER_TURN};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// "restock!", so that no other stream of a resident draws the same numbers.
const TAG: u64 = 0x7265_7374_6f63_6b21;
/// Keeps the deliveries of one shop apart. Not the step of [`Random`].
const DELIVERY: u64 = 0xd134_2543_de82_ef95;
/// The 5,000 liters of BN.
const SPACE_ML: i64 = 5_000_000;
/// BN tries for ever and hangs on a group that gives nothing.
const TRIES: u32 = 10_000;
/// Three days in turns.
const DELAY: f32 = 259_200.0;

/// The deliveries of one shop.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Restock {
    /// Drawn once, when the resident came.
    seed: u64,
    /// The clock of the world in moves at which new goods arrive.
    next: u64,
    /// Deliveries since the resident came.
    count: u32,
}

pub(super) const RESTOCK: Feature = Feature {
    name: "restock",
    wave: gates::NPC_TRADE_RESTOCK,
    check: Some(check),
    pass: |w, id, _| w.restock_shop(id),
    ..Feature::NONE
};

/// Three days times `RESTOCK_DELAY_MULT`, cut to whole turns as in BN, in moves.
fn period(data: &Catalog) -> u64 {
    let factor = data.options().number("RESTOCK_DELAY_MULT").unwrap_or(1.0);
    let turns = (DELAY * factor.clamp(0.01, 10.0) as f32) as u64;
    turns * u64::from(MOVES_PER_TURN)
}

/// The cents that a faction of this wealth spends on one delivery.
fn money(wealth: i32) -> i64 {
    ((f64::from(wealth) * 0.0075) as i64).max(0)
}

/// How many pieces of its own currency a shop adds. They cost nothing.
fn pieces(money: i64, price: Option<u32>, rolls: &mut Random) -> u16 {
    let Some(price) = price.filter(|&p| p > 0) else {
        return 0;
    };
    let share = 5 + rolls.below(11) as i64;
    let amount = share.saturating_mul(money) / 100 / i64::from(price);
    u16::try_from(amount).unwrap_or(u16::MAX)
}

/// What one delivery is made of.
struct Order<'a> {
    group: &'a str,
    money: i64,
    currency: Option<&'a str>,
}

impl World<'_> {
    /// The goods of one delivery. Empty if the shop has no money. What CRT
    /// cannot sell, such as a liquid without a container, is drawn again like
    /// what does not fit.
    fn delivery(&self, order: &Order<'_>, rolls: &mut Random) -> BTreeMap<String, u16> {
        let catalog = self.map.catalog();
        let mut stock = BTreeMap::new();
        let mut money = order.money;
        if money <= 0 {
            return stock;
        }
        if let Some(currency) = order.currency {
            let amount = pieces(money, self.trade_base(currency), rolls);
            if amount > 0 {
                stock.insert(currency.to_owned(), amount);
            }
        }
        let (mut space, mut count) = (SPACE_ML, 0u32);
        for _ in 0..TRIES {
            if money <= 0 || space <= 0 {
                break;
            }
            let Some(name) = catalog.draw_one(order.group, rolls) else {
                continue;
            };
            let (price, volume) = if let Some(bottle) = self.bottle(&name) {
                (self.market_price(&name, 1).into(), bottle.size().0)
            } else if let Some(price) = self.trade_base(&name) {
                let volume = catalog.item_definition(&name).map_or(0, |d| d.volume_ml);
                (i64::from(price), volume)
            } else {
                continue;
            };
            if volume > space || (stock.len() >= MAX_STOCK && !stock.contains_key(&name)) {
                continue;
            }
            money -= price;
            space -= volume;
            count += 1;
            let held = stock.entry(name).or_insert(0u16);
            *held = held.saturating_add(1);
            // BN draws only from the eleventh item on.
            if count > 10 && rolls.below(100) == 0 {
                break;
            }
        }
        stock
    }

    /// The item group of the resident's class. Without one there is no shop.
    fn shop_group(&self, npc: &Npc) -> Option<&str> {
        let data = &self.community.as_ref()?.data;
        let class = &data.templates().get(&npc.template)?.class;
        let group = data.classes().get(class)?.shop.as_deref()?;
        (group != "EMPTY_GROUP" && self.map.catalog().item_groups.contains(group)).then_some(group)
    }

    /// The delivery that the shop can get now. `None` for the dead, the
    /// hostile, companions and factions without money.
    fn order(&self, id: u32) -> Option<Order<'_>> {
        let npc = self.npc(id)?;
        let c = self.community.as_ref()?;
        let open = npc.alive()
            && !npc.hostile
            && npc.duty == Duty::Guard
            && npc.faction != "your_followers"
            && !c.state.recruited(id);
        let faction = c.state.faction_rule(&c.data, &npc.faction)?;
        let money = money(faction.wealth);
        (open && money > 0).then_some(())?;
        Some(Order {
            group: self.shop_group(npc)?,
            money,
            currency: faction.currency.as_deref(),
        })
    }

    /// Replace the stock with the current delivery, unless nothing comes.
    fn bring_goods(&mut self, id: u32) {
        let Some(state) = self.npc(id).and_then(|n| n.features.restock.as_ref()) else {
            return;
        };
        let stream = u64::from(state.count).wrapping_mul(DELIVERY);
        let mut rolls = Random(state.seed ^ TAG ^ stream);
        let Some(order) = self.order(id) else {
            return;
        };
        let stock = self.delivery(&order, &mut rolls);
        if !stock.is_empty() {
            self.npc_mut(id).stock = stock;
        }
    }

    /// A new resident with a shop has had a delivery, as after the first trade
    /// in BN. A shop without money keeps the goods it came with.
    pub(super) fn open_shop(&mut self, id: u32, seed: u64) {
        let Some(npc) = self.npc(id) else {
            return;
        };
        if self.shop_group(npc).is_none() {
            return;
        }
        let next = self
            .elapsed_moves
            .saturating_add(period(self.map.catalog()));
        self.npc_mut(id).features.restock = Some(Restock {
            seed,
            next,
            count: 0,
        });
        self.bring_goods(id);
    }

    /// An imported shop keeps its saved goods until `due`, the time on the
    /// clock of this world. Without such a time it is due at once.
    pub(super) fn resume_shop(&mut self, id: u32, due: Option<u64>) {
        let longest = self
            .elapsed_moves
            .saturating_add(period(self.map.catalog()));
        let due = due.filter(|&t| t > self.elapsed_moves);
        let Some(state) = self.npc_mut(id).features.restock.as_mut() else {
            return;
        };
        match due {
            Some(due) => state.next = due.min(longest),
            None => self.bring_goods(id),
        }
    }

    /// One delivery for each period that has passed, so that one long wait and
    /// many short ones give the same goods.
    fn restock_shop(&mut self, id: u32) {
        let step = period(self.map.catalog());
        loop {
            let now = self.elapsed_moves;
            let Some(state) = self.npc_mut(id).features.restock.as_mut() else {
                return;
            };
            // The clock of the world stops at its largest value. No further
            // delivery fits behind it.
            let Some(next) = state.next.checked_add(step).filter(|_| now >= state.next) else {
                return;
            };
            state.next = next;
            state.count = state.count.saturating_add(1);
            self.bring_goods(id);
        }
    }

    /// Moves until the shop of a resident gets new goods. `None` without a
    /// shop that restocks.
    pub fn restock_in(&self, id: u32) -> Option<u64> {
        let state = self.npc(id)?.features.restock.as_ref()?;
        self.order(id)?;
        state.next.checked_sub(self.elapsed_moves)
    }
}

/// Every shop of these rules has a clock, and the clock fits the time played.
/// A starting resident has one as in the starting game: a game can get its
/// rules after its first residents. The goods are not drawn again, because
/// trade changes them and leaves no list.
fn check(case: &Case<'_, '_>) -> Result<()> {
    let world = case.world;
    let state = case.npc.features.restock.as_ref();
    let first = case.start.map(|n| n.features.restock.as_ref());
    let shop = first.map_or_else(
        || world.in_wave(gates::NPC_TRADE_RESTOCK) && world.shop_group(case.npc).is_some(),
        |first| first.is_some(),
    );
    ensure!(state.is_some() == shop, "invalid restock");
    let Some(state) = state else {
        return Ok(());
    };
    let (now, step) = (world.elapsed_moves, period(world.map.catalog()));
    let pending = state.next.checked_sub(now);
    let kept = pending.is_some_and(|left| left > 0 && left <= step);
    let since = |count: u32| u64::from(count).checked_mul(step);
    let explained = match first.flatten() {
        Some(first) => {
            let due = state.count.checked_sub(first.count).and_then(since);
            state.seed == first.seed
                && due.and_then(|d| first.next.checked_add(d)) == Some(state.next)
        }
        None => {
            let due = since(state.count).and_then(|d| d.checked_add(step));
            due.and_then(|d| state.next.checked_sub(d))
                .is_some_and(|opened| opened <= now)
        }
    };
    ensure!(kept && explained, "invalid restock");
    Ok(())
}

#[cfg(test)]
mod tests;
