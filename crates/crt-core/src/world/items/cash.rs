//! Bank account, carried cash cards, money bundles and gas pump payment state.
//! Stored on `Items` and omitted from checkpoints while every value is default.

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{Item, World};
use crate::{gates, Point};

pub(in crate::world) const CASH_CARD_ID: &str = "cash_card";
pub(in crate::world) const MONEY_BUNDLE_ID: &str = "money_bundle";
/// Price of one `money_bundle` in `data/json/items/generic.json` (`400 USD`).
pub(in crate::world) const MONEY_BUNDLE_CENTS: i64 = 40_000;
/// Fee charged by BN's `atm_menu::do_purchase_card` (`$10.00`).
pub(in crate::world) const CASH_CARD_FEE_CENTS: i64 = 1_000;
/// `max_charges` of `cash_card` in `data/json/items/generic.json`.
pub(in crate::world) const MAX_CASH_CARD_CENTS: u32 = 200_000_000;

fn is_zero_i64(value: &i64) -> bool {
    *value == 0
}

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

fn pump_key(pos: Point) -> String {
    format!("{},{}", pos.x, pos.y)
}

fn valid_pump_key(key: &str) -> bool {
    let Some((x, y)) = key.split_once(',') else {
        return false;
    };
    !x.is_empty() && !y.is_empty() && x.parse::<u16>().is_ok() && y.parse::<u16>().is_ok()
}

/// Fuel accounting for a single gas pump square.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(in crate::world) struct PumpState {
    /// Unsold fuel left in the pump tank, in liquid charges (ml).
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub(in crate::world) available: u32,
    /// Fuel already paid for at this pump and waiting to be dispensed (ml).
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub(in crate::world) paid: u32,
}

impl PumpState {
    pub(in crate::world) fn is_empty(self) -> bool {
        self.available == 0 && self.paid == 0
    }
}

/// Saved payment state for ATMs and gas pumps.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(in crate::world) struct Payment {
    /// Bank account balance in cents. Negative values represent debt, as in BN.
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub(in crate::world) bank_cents: i64,
    /// Per-zone pump state keyed by `"x,y"`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(in crate::world) pumps: BTreeMap<String, BTreeMap<String, PumpState>>,
}

impl Payment {
    pub(in crate::world) fn is_empty(&self) -> bool {
        self.bank_cents == 0 && self.pumps.values().all(BTreeMap::is_empty)
    }

    pub(in crate::world) fn validate(&self) -> Result<()> {
        for (zone, pumps) in &self.pumps {
            ensure!(
                !zone.trim().is_empty() && !pumps.is_empty(),
                "invalid payment zone"
            );
            for (key, state) in pumps {
                ensure!(
                    valid_pump_key(key) && !state.is_empty(),
                    "invalid gas pump record"
                );
            }
        }
        Ok(())
    }

    pub(in crate::world) fn pump(&self, zone: &str, pos: Point) -> PumpState {
        self.pumps
            .get(zone)
            .and_then(|pumps| pumps.get(&pump_key(pos)))
            .copied()
            .unwrap_or_default()
    }

    pub(in crate::world) fn set_pump(&mut self, zone: &str, pos: Point, state: PumpState) {
        let key = pump_key(pos);
        if state.is_empty() {
            if let Some(pumps) = self.pumps.get_mut(zone) {
                pumps.remove(&key);
                if pumps.is_empty() {
                    self.pumps.remove(zone);
                }
            }
        } else {
            self.pumps
                .entry(zone.to_owned())
                .or_default()
                .insert(key, state);
        }
    }
}

impl World<'_> {
    pub(in crate::world) fn payment_snapshot(&self) -> Option<Payment> {
        self.in_wave(gates::W_PAYMENT)
            .then_some(&self.items.payment)
            .filter(|payment| !payment.is_empty())
            .cloned()
    }

    pub(in crate::world) fn restore_payment(&mut self, saved: Option<&Payment>) -> Result<()> {
        let Some(payment) = saved else {
            self.items.payment = Payment::default();
            return Ok(());
        };
        ensure!(
            self.in_wave(gates::W_PAYMENT),
            "payment state requires wave rules"
        );
        payment.validate()?;
        self.items.payment = payment.clone();
        Ok(())
    }

    /// Survivor's bank account balance in cents.
    pub fn bank_balance(&self) -> i64 {
        self.items.payment.bank_cents
    }

    /// Set the survivor's bank account balance in cents.
    pub fn set_bank_balance(&mut self, cents: i64) -> Result<()> {
        ensure!(
            self.in_wave(gates::W_PAYMENT),
            "payment rules are not active in this world"
        );
        self.items.payment.bank_cents = cents;
        Ok(())
    }

    pub(in crate::world) fn pump_state(&self, pos: Point) -> PumpState {
        self.items.payment.pump(self.active_zone(), pos)
    }

    pub(in crate::world) fn set_pump_state(&mut self, pos: Point, state: PumpState) {
        let zone = self.active_zone().to_owned();
        self.items.payment.set_pump(&zone, pos, state);
    }

    /// Carried cash cards in debit order: wielded card first, then lowest
    /// physical id, excluding conjured items.
    pub(in crate::world) fn carried_cash_cards(&self) -> Vec<(u64, u32)> {
        let wielded = self.weapon_instance();
        let mut cards: Vec<_> = self
            .instances()
            .filter(|it| {
                it.position.is_none()
                    && self.conjured_seconds(it.id).is_none()
                    && self.item_id(it.kind) == CASH_CARD_ID
            })
            .filter_map(|it| Some((it.id, self.tool_charges(it.id)?)))
            .collect();
        cards.sort_by_key(|&(id, _)| (Some(id) != wielded, id));
        cards
    }

    /// Total cents stored across all carried cash cards.
    pub fn cash_card_balance(&self) -> u64 {
        self.carried_cash_cards()
            .into_iter()
            .map(|(_, charges)| u64::from(charges))
            .sum()
    }

    /// Number of carried cash cards.
    pub fn carried_cash_card_count(&self) -> usize {
        self.carried_cash_cards().len()
    }

    /// Number of carried `money_bundle` items.
    pub fn carried_money_bundles(&self) -> u32 {
        self.instances()
            .filter(|it| it.position.is_none() && self.item_id(it.kind) == MONEY_BUNDLE_ID)
            .count() as u32
    }

    /// Debit `cents` across carried cash cards in debit order.
    pub(in crate::world) fn spend_cash_cards(&mut self, cents: u64) -> Result<()> {
        let cards = self.carried_cash_cards();
        let total: u64 = cards.iter().map(|&(_, charges)| u64::from(charges)).sum();
        ensure!(total >= cents, "insufficient funds on cash cards");
        let mut due = cents;
        for (id, charges) in cards {
            if due == 0 {
                break;
            }
            let spent = u64::from(charges).min(due);
            self.spend_tool_charges(id, spent as u32);
            due -= spent;
        }
        Ok(())
    }

    /// Add `cents` onto a specific carried cash card, respecting `max_charges`.
    pub(in crate::world) fn add_cash_card_charges(&mut self, id: u64, cents: u32) -> Result<()> {
        let current = self.tool_charges(id).context("missing cash card")?;
        let next = current
            .checked_add(cents)
            .filter(|&n| n <= MAX_CASH_CARD_CENTS)
            .context("cash card balance limit exceeded")?;
        self.items.isolate(id).stored_charges = Some(next);
        Ok(())
    }

    /// Set the balance stored on a carried cash card directly.
    pub(in crate::world) fn set_cash_card_charges(&mut self, id: u64, cents: u32) {
        self.items.isolate(id).stored_charges = Some(cents);
    }

    /// Deposit `cents` onto the first carried cash card (wielded, else lowest id).
    pub(in crate::world) fn deposit_to_first_cash_card(&mut self, cents: u64) -> Result<()> {
        let cards = self.carried_cash_cards();
        let &(id, _) = cards.first().context("no cash card carried")?;
        let cents = u32::try_from(cents).context("cash card amount too large")?;
        self.add_cash_card_charges(id, cents)
    }

    /// Create a single carried item by definition id with optional explicit
    /// tool charges.
    pub(in crate::world) fn spawn_carried_item(
        &mut self,
        id: &str,
        stored_charges: Option<u32>,
    ) -> Result<u64> {
        let item = self
            .map
            .catalog()
            .item_kind(id)
            .context("unknown item id")?;
        let spawned = self.insert_items(item, 1, None)?;
        if let Some(charges) = stored_charges {
            self.items.isolate(spawned).stored_charges = Some(charges);
        }
        Ok(spawned)
    }

    /// Remove `count` carried units matching definition id `id`.
    pub(in crate::world) fn remove_carried_items(&mut self, id: &str, count: usize) -> Result<()> {
        let mut ids: Vec<u64> = self
            .instances()
            .filter(|it| it.position.is_none() && self.item_id(it.kind) == id)
            .map(|it| it.id)
            .collect();
        ids.sort_unstable();
        ensure!(ids.len() >= count, "not enough {id} carried");
        for target in ids.into_iter().take(count) {
            self.dismiss_item(target);
        }
        Ok(())
    }

    /// Move a ground item instance into the survivor's inventory.
    pub(in crate::world) fn take_ground_item_to_inventory(&mut self, id: u64) -> Result<()> {
        let item = self.instance(id).context("item is not on the ground")?;
        let pos = item.position.context("item is not on the ground")?;
        let kind: Item = item.kind;
        if self.limited_inventory() {
            ensure!(!self.needs_container(kind), "item requires a container");
            let load = self.load();
            let (weight, volume) = self.dimensions(item);
            ensure!(
                load.can_lift(weight, self.dangerous_pickups),
                "item is too heavy"
            );
            ensure!(
                load.can_store(weight, volume, self.dangerous_pickups),
                "not enough storage space"
            );
        }
        self.items.isolate(id);
        self.items.remove_ground(pos, kind, 1);
        let batch = self.items.batches.get_mut(&id).context("missing item")?;
        batch.position = None;
        self.items.quantities.entry(kind).or_default().carried += 1;
        Ok(())
    }
}
