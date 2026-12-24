//! Vending machines, ATMs and gas pumps (`src/iexamine.cpp`: `vending`,
//! `atm`, `pay_gas`, `gaspump`). All operations are gated on `gates::W_PAYMENT`
//! and use deterministic ordering.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::world::items::cash::{
    PumpState, CASH_CARD_FEE_CENTS, CASH_CARD_ID, MAX_CASH_CARD_CENTS, MONEY_BUNDLE_CENTS,
    MONEY_BUNDLE_ID,
};
use crate::{gates, Point, World, MOVES_PER_TURN};

/// BN gas price per liter in cents (`src/iexamine.cpp:5595`, base tier).
pub const GAS_PRICE_PER_LITER_CENTS: u64 = 1_400;
const GASOLINE_ID: &str = "gasoline";
const PUMP_NOISE: u8 = 50;
const INTERACT_MOVES: u32 = 5 * MOVES_PER_TURN;
const TRANSFER_MOVES: u32 = 10 * MOVES_PER_TURN;
const COMBINE_CARD_MOVES: u32 = 10;

/// Operation requested at an ATM tile.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AtmAction {
    /// Buy a new empty cash card for `$10.00` from the bank account.
    PurchaseCard,
    /// Move `cents` from carried cash cards into the bank account.
    DepositCard { cents: u32 },
    /// Move `cents` from the bank account onto the first carried cash card.
    WithdrawCard { cents: u32 },
    /// Deposit `count` carried `money_bundle` items into the bank account.
    DepositBundles { count: u32 },
    /// Withdraw `count` `money_bundle` items from the bank account.
    WithdrawBundles { count: u32 },
    /// Combine balances from all carried cash cards onto the first card.
    CombineCards,
}

/// Snapshot of balances visible at an ATM.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AtmStatus {
    pub bank_cents: i64,
    pub card_cents: u64,
    pub card_count: usize,
    pub bundle_count: u32,
    pub bundle_value_cents: i64,
}

/// One purchasable item inside a vending machine.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct VendingOffer {
    pub item_id: u64,
    pub type_id: String,
    pub name: String,
    pub price_cents: u64,
}

/// Fuel and payment state visible at a gas pump.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct GasPumpStatus {
    pub pump: Point,
    pub price_per_liter_cents: u64,
    pub available_units: u32,
    pub paid_units: u32,
    pub card_cents: u64,
}

impl World<'_> {
    fn check_payment_reach(&self, at: Point) -> Result<()> {
        ensure!(
            self.in_wave(gates::W_PAYMENT),
            "payment rules are not active in this world"
        );
        let dx = self.player.x.abs_diff(at.x);
        let dy = self.player.y.abs_diff(at.y);
        ensure!(dx.max(dy) <= 1, "target machine is out of reach");
        ensure!(self.map.at(at).is_some(), "target machine is off the map");
        Ok(())
    }

    fn is_atm(&self, at: Point) -> bool {
        self.map
            .at(at)
            .is_some_and(|cell| cell.terrain.id == "t_atm")
    }

    fn is_vending(&self, at: Point) -> bool {
        self.map.at(at).is_some_and(|cell| {
            cell.furniture.is_some_and(|f| {
                matches!(
                    f.id.as_str(),
                    "f_vending_c" | "f_vending_o" | "f_vending_reinforced"
                )
            })
        })
    }

    fn is_gas_pump(&self, at: Point) -> bool {
        self.map.at(at).is_some_and(|cell| {
            matches!(cell.terrain.id.as_str(), "t_gas_pump" | "t_gas_pump_a")
                || cell.furniture.is_some_and(|f| f.id == "f_gas_pump_console")
        })
    }

    /// Inspect balances at an adjacent ATM.
    pub fn atm_status(&self, at: Point) -> Result<AtmStatus> {
        self.check_payment_reach(at)?;
        ensure!(self.is_atm(at), "no ATM at {at:?}");
        Ok(AtmStatus {
            bank_cents: self.bank_balance(),
            card_cents: self.cash_card_balance(),
            card_count: self.carried_cash_card_count(),
            bundle_count: self.carried_money_bundles(),
            bundle_value_cents: MONEY_BUNDLE_CENTS,
        })
    }

    /// Perform an ATM operation with BN fees and elapsed time.
    pub fn use_atm(&mut self, at: Point, action: AtmAction) -> Result<AtmStatus> {
        let status = self.atm_status(at)?;
        let elapsed = match action {
            AtmAction::PurchaseCard => {
                ensure!(
                    status.bank_cents >= CASH_CARD_FEE_CENTS,
                    "need $10.00 in bank account to purchase a cash card"
                );
                self.spawn_carried_item(CASH_CARD_ID, Some(0))?;
                let next = status.bank_cents - CASH_CARD_FEE_CENTS;
                self.set_bank_balance(next)?;
                INTERACT_MOVES + INTERACT_MOVES
            }
            AtmAction::DepositCard { cents } => {
                ensure!(cents > 0, "deposit amount must be positive");
                ensure!(
                    status.card_cents >= u64::from(cents),
                    "insufficient funds on cash cards"
                );
                self.spend_cash_cards(u64::from(cents))?;
                let next = status
                    .bank_cents
                    .checked_add(i64::from(cents))
                    .context("bank balance overflow")?;
                self.set_bank_balance(next)?;
                TRANSFER_MOVES + INTERACT_MOVES
            }
            AtmAction::WithdrawCard { cents } => {
                ensure!(cents > 0, "withdrawal amount must be positive");
                ensure!(status.card_count > 0, "no cash card carried");
                ensure!(
                    status.bank_cents >= i64::from(cents),
                    "insufficient funds in bank account"
                );
                self.deposit_to_first_cash_card(u64::from(cents))?;
                self.set_bank_balance(status.bank_cents - i64::from(cents))?;
                TRANSFER_MOVES + INTERACT_MOVES
            }
            AtmAction::DepositBundles { count } => {
                ensure!(count > 0, "bundle count must be positive");
                ensure!(status.bundle_count >= count, "not enough money bundles");
                self.remove_carried_items(MONEY_BUNDLE_ID, count as usize)?;
                let value = i64::from(count)
                    .checked_mul(MONEY_BUNDLE_CENTS)
                    .context("bank balance overflow")?;
                let next = status
                    .bank_cents
                    .checked_add(value)
                    .context("bank balance overflow")?;
                self.set_bank_balance(next)?;
                TRANSFER_MOVES + INTERACT_MOVES
            }
            AtmAction::WithdrawBundles { count } => {
                ensure!(count > 0, "bundle count must be positive");
                let value = i64::from(count)
                    .checked_mul(MONEY_BUNDLE_CENTS)
                    .context("withdrawal overflow")?;
                ensure!(
                    status.bank_cents >= value,
                    "insufficient funds in bank account"
                );
                for _ in 0..count {
                    self.spawn_carried_item(MONEY_BUNDLE_ID, None)?;
                }
                self.set_bank_balance(status.bank_cents - value)?;
                INTERACT_MOVES + INTERACT_MOVES
            }
            AtmAction::CombineCards => {
                let cards = self.carried_cash_cards();
                ensure!(cards.len() >= 2, "need at least two cash cards to combine");
                let (dst, mut dst_charges) = cards[0];
                let mut moved_cards = 0_u32;
                for (src, src_charges) in cards.into_iter().skip(1) {
                    if src_charges == 0 {
                        continue;
                    }
                    let room = MAX_CASH_CARD_CENTS.saturating_sub(dst_charges);
                    let transfer = src_charges.min(room);
                    if transfer == 0 {
                        break;
                    }
                    self.spend_tool_charges(src, transfer);
                    dst_charges += transfer;
                    moved_cards += 1;
                }
                self.set_cash_card_charges(dst, dst_charges);
                moved_cards * COMBINE_CARD_MOVES
            }
        };
        if elapsed > 0 {
            self.advance_time(elapsed)?;
        }
        self.atm_status(at)
    }

    /// List purchasable items on an adjacent vending machine tile.
    pub fn vending_offers(&self, at: Point) -> Result<Vec<VendingOffer>> {
        self.check_payment_reach(at)?;
        ensure!(self.is_vending(at), "no vending machine at {at:?}");
        let mut offers: Vec<VendingOffer> = self
            .instances()
            .filter(|it| it.position == Some(at))
            .filter_map(|it| {
                let def = self.item_definition(it.kind)?;
                let price_cents = def.price.max(0) as u64;
                Some(VendingOffer {
                    item_id: it.id,
                    type_id: def.id.clone(),
                    name: def.name.clone(),
                    price_cents,
                })
            })
            .collect();
        offers.sort_by_key(|offer| offer.item_id);
        Ok(offers)
    }

    /// Buy an item from an adjacent vending machine with carried cash cards.
    /// Returns the remaining total balance across carried cash cards.
    pub fn buy_vending(&mut self, at: Point, item_id: u64) -> Result<u64> {
        let offers = self.vending_offers(at)?;
        let offer = offers
            .into_iter()
            .find(|o| o.item_id == item_id)
            .context("item not available in vending machine")?;
        let balance = self.cash_card_balance();
        ensure!(
            balance >= offer.price_cents,
            "insufficient funds on cash cards"
        );
        let mut next = self.clone();
        next.spend_cash_cards(offer.price_cents)?;
        next.take_ground_item_to_inventory(item_id)?;
        next.advance_time(INTERACT_MOVES)?;
        *self = next;
        Ok(self.cash_card_balance())
    }

    /// Initialize or update unsold fuel available at a gas pump square.
    pub fn set_pump_fuel(&mut self, at: Point, available_units: u32) -> Result<()> {
        ensure!(
            self.in_wave(gates::W_PAYMENT),
            "payment rules are not active in this world"
        );
        ensure!(self.map.at(at).is_some(), "pump is off the map");
        let mut state = self.pump_state(at);
        state.available = available_units;
        self.set_pump_state(at, state);
        Ok(())
    }

    /// Inspect an adjacent gas pump.
    pub fn gas_pump_status(&self, at: Point) -> Result<GasPumpStatus> {
        self.check_payment_reach(at)?;
        ensure!(self.is_gas_pump(at), "no gas pump at {at:?}");
        let state = self.pump_state(at);
        Ok(GasPumpStatus {
            pump: at,
            price_per_liter_cents: GAS_PRICE_PER_LITER_CENTS,
            available_units: state.available,
            paid_units: state.paid,
            card_cents: self.cash_card_balance(),
        })
    }

    /// Prepay for `liters` of gasoline (1 liter = 1000 ml units) using carried
    /// cash cards, reserving those units from the pump's available supply.
    pub fn pay_gas_pump(&mut self, at: Point, liters: u32) -> Result<GasPumpStatus> {
        let status = self.gas_pump_status(at)?;
        ensure!(liters > 0, "fuel amount must be positive");
        let units = liters.checked_mul(1000).context("fuel amount overflow")?;
        ensure!(
            status.available_units >= units,
            "gas pump does not have enough fuel"
        );
        let cost = u64::from(liters)
            .checked_mul(status.price_per_liter_cents)
            .context("fuel price overflow")?;
        ensure!(
            status.card_cents >= cost,
            "insufficient funds on cash cards"
        );
        self.spend_cash_cards(cost)?;
        let next = PumpState {
            available: status.available_units - units,
            paid: status
                .paid_units
                .checked_add(units)
                .context("paid fuel overflow")?,
        };
        self.set_pump_state(at, next);
        self.noise(at, PUMP_NOISE, self.elapsed_moves);
        self.advance_time(INTERACT_MOVES)?;
        self.gas_pump_status(at)
    }

    /// Dispense prepaid gasoline into `container_id`, bounded by paid fuel,
    /// `max_units` and remaining container capacity. Returns units dispensed.
    pub fn dispense_gas(&mut self, at: Point, container_id: u64, max_units: u32) -> Result<u32> {
        let status = self.gas_pump_status(at)?;
        ensure!(max_units > 0, "dispense amount must be positive");
        ensure!(status.paid_units > 0, "no prepaid fuel remaining");
        let host = self
            .instance(container_id)
            .context("container not accessible")?;
        ensure!(
            host.position.map_or(true, |pos| self.can_access_items(pos)),
            "container is out of reach"
        );
        ensure!(
            self.item_definition(host.kind)
                .is_some_and(|def| def.container.is_some()),
            "target is not a container"
        );
        let gasoline = self
            .map
            .catalog()
            .item_kind(GASOLINE_ID)
            .context("missing gasoline item")?;
        let room = u32::from(self.remaining_charges(container_id, gasoline));
        ensure!(room > 0, "container has no room for gasoline");
        let amount = status.paid_units.min(max_units).min(room);
        let amount_u16 = u16::try_from(amount).context("dispense amount exceeds container")?;
        if let Some(existing) = self.contents(container_id) {
            ensure!(
                existing.kind == gasoline,
                "container holds a different liquid"
            );
            self.top_up_vessel(container_id, amount_u16);
        } else {
            self.fill_empty_vessel(container_id, gasoline, amount_u16)?;
        }
        let next = PumpState {
            available: status.available_units,
            paid: status.paid_units - amount,
        };
        self.set_pump_state(at, next);
        Ok(amount)
    }

    /// Refund any undispensed prepaid fuel back to the pump and credit the
    /// survivor's first carried cash card.
    pub fn refund_gas_pump(&mut self, at: Point) -> Result<GasPumpStatus> {
        let status = self.gas_pump_status(at)?;
        ensure!(status.paid_units > 0, "no prepaid fuel to refund");
        ensure!(self.carried_cash_card_count() > 0, "no cash card carried");
        let refund_cents = u64::from(status.paid_units) * status.price_per_liter_cents / 1000;
        self.deposit_to_first_cash_card(refund_cents)?;
        let next = PumpState {
            available: status
                .available_units
                .checked_add(status.paid_units)
                .context("pump tank overflow")?,
            paid: 0,
        };
        self.set_pump_state(at, next);
        self.noise(at, PUMP_NOISE, self.elapsed_moves);
        self.advance_time(INTERACT_MOVES)?;
        self.gas_pump_status(at)
    }

    /// Format a compact, localized readout of items, prices and balances for
    /// an adjacent payment machine.
    pub fn format_payment_status(&self, at: Point, ko: bool) -> Option<String> {
        if let Ok(atm) = self.atm_status(at) {
            return Some(if ko {
                format!(
                    "은행: ${:.2} / 카드: ${:.2} ({}장) / 현금 뭉치: {}",
                    atm.bank_cents as f64 / 100.0,
                    atm.card_cents as f64 / 100.0,
                    atm.card_count,
                    atm.bundle_count
                )
            } else {
                format!(
                    "Bank: ${:.2} / Card: ${:.2} ({}) / Bundles: {}",
                    atm.bank_cents as f64 / 100.0,
                    atm.card_cents as f64 / 100.0,
                    atm.card_count,
                    atm.bundle_count
                )
            });
        }
        if let Ok(offers) = self.vending_offers(at) {
            let balance = self.cash_card_balance() as f64 / 100.0;
            let mut lines = vec![if ko {
                format!("자판기 (잔액: ${balance:.2})")
            } else {
                format!("Vending (Balance: ${balance:.2})")
            }];
            for offer in offers {
                lines.push(format!(
                    "- {} (${:.2})",
                    offer.name,
                    offer.price_cents as f64 / 100.0
                ));
            }
            return Some(lines.join("\n"));
        }
        if let Ok(pump) = self.gas_pump_status(at) {
            return Some(if ko {
                format!(
                    "주유기: L당 ${:.2} / 남음: {}ml / 결제됨: {}ml / 카드: ${:.2}",
                    pump.price_per_liter_cents as f64 / 100.0,
                    pump.available_units,
                    pump.paid_units,
                    pump.card_cents as f64 / 100.0
                )
            } else {
                format!(
                    "Gas pump: ${:.2}/L / Left: {}ml / Paid: {}ml / Card: ${:.2}",
                    pump.price_per_liter_cents as f64 / 100.0,
                    pump.available_units,
                    pump.paid_units,
                    pump.card_cents as f64 / 100.0
                )
            });
        }
        None
    }
}
