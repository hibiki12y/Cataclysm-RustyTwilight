//! Cash machines, vending machines, slot machines' money and gas stations
//! (`src/iexamine.cpp`: `atm_menu`, `vending`, `slot_machine`, `pay_gas`,
//! `gaspump`). Every entry is a job behind `gates::W_PAYMENT`. The stock of a
//! vending machine and the fuel of a station are the items of the map.

use anyhow::{ensure, Context, Result};

use crate::world::items::cash::{
    CASH_CARD_FEE_CENTS, CASH_CARD_ID, MAX_CASH_CARD_CENTS, MONEY_BUNDLE_CENTS, MONEY_BUNDLE_ID,
};
use crate::{
    gates,
    random::Random,
    world::work::{Answer, Ask, Choice, Finish, Job, Order, Plan, Target, Words, Work, Worker},
    Point, World,
};

/// BN `getGasPricePerLiter` by discount: cents per liter.
const GAS_PRICES: [u64; 4] = [1_400, 1_320, 1_200, 1_000];
const GASOLINE_ID: &str = "gasoline";
const PUMP_NOISE: u8 = 50;
/// BN `to_moves<int>( 5_seconds )` of `pay_gas`.
const PAY_MOVES: u32 = 500;
/// BN charges `to_turns<int>` of 5 and 10 seconds as moves at the ATM and the
/// vending machine.
const SHORT_MOVES: u32 = 5;
const LONG_MOVES: u32 = 10;
const SLOT_PRICE_CENTS: i64 = 1_000;

fn words(ko: impl Into<String>, en: impl Into<String>) -> Words {
    Words::new(ko, en)
}

fn money(cents: i128) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let cents = cents.unsigned_abs();
    format!("{sign}${}.{:02}", cents / 100, cents % 100)
}

fn done(said: Words) -> Result<Finish> {
    Ok(Finish {
        said: vec![said],
        next: None,
    })
}

/// The neighbouring square of the order, if it has this examine action.
fn machine(w: &World<'_>, worker: Worker, target: &Target, action: &str) -> Option<Point> {
    let Target::Square(at) = *target else {
        return None;
    };
    let near = w.player.x.abs_diff(at.x) <= 1 && w.player.y.abs_diff(at.y) <= 1;
    if worker != Worker::Survivor || !w.in_wave(gates::W_PAYMENT) || !near {
        return None;
    }
    let cell = w.map.at(at)?;
    let examine = match cell.furniture {
        Some(furniture) => furniture.site.examine.as_deref(),
        None => cell.terrain.site.examine.as_deref(),
    };
    (examine == Some(action)).then_some(at)
}

fn reach(w: &World<'_>, order: &Order, action: &str) -> Result<Point, Words> {
    machine(w, order.worker, &order.target, action)
        .ok_or_else(|| words("기계가 없습니다.", "There is no machine here."))
}

/// The number that was asked for, or zero before the question.
fn amount_of(order: &Order, most: u64) -> Result<u64, Words> {
    match order.answer {
        Answer::None => Ok(0),
        Answer::Amount(n) if (1..=most).contains(&n) => Ok(n),
        _ => Err(words("수량이 맞지 않습니다.", "That amount will not do.")),
    }
}

fn answered(order: &Order) -> Result<u64> {
    match order.answer {
        Answer::Amount(n) => Ok(n),
        _ => anyhow::bail!("no amount was given"),
    }
}

fn ask(most: u64) -> Ask {
    if most == 0 {
        Ask::Nothing
    } else {
        Ask::Amount { most }
    }
}

fn plan(moves: u32) -> Result<Plan, Words> {
    Ok(Plan { moves, note: None })
}

// --- ATM ---

/// The most that one ATM operation can move, in its own unit.
fn atm_most(w: &World<'_>, pick: &str) -> u64 {
    let bank = u64::try_from(w.bank_balance()).unwrap_or(0);
    let bundle = MONEY_BUNDLE_CENTS as u64;
    match pick {
        "withdraw_card" => w.carried_cash_cards().first().map_or(0, |&(_, has)| {
            bank.min(u64::from(MAX_CASH_CARD_CENTS.saturating_sub(has)))
        }),
        "deposit_card" => w.cash_card_balance(),
        "deposit_cash" => w.carried_money_bundles().into(),
        // BN offers this only for more than one bundle's worth.
        "withdraw_cash" if bank > bundle => bank / bundle,
        _ => 0,
    }
}

fn atm_plan(w: &World<'_>, order: &Order) -> Result<Plan, Words> {
    reach(w, order, "atm")?;
    let pick = order.pick.as_str();
    match pick {
        "purchase" => {
            if w.bank_balance() < CASH_CARD_FEE_CENTS {
                return Err(words(
                    "카드를 사려면 계좌에 $10가 필요합니다.",
                    "You need $10.00 in your account to buy a card.",
                ));
            }
            plan(LONG_MOVES)
        }
        "combine" => {
            let cards = w.carried_cash_cards();
            if cards.len() < 2 || w.cash_card_balance() == 0 {
                return Err(words(
                    "합칠 현금 카드가 없습니다.",
                    "You have no cash cards to combine.",
                ));
            }
            plan(LONG_MOVES * (cards.len() as u32 - 1))
        }
        _ => {
            let most = atm_most(w, pick);
            if most == 0 {
                return Err(match pick {
                    "withdraw_card" if w.carried_cash_card_count() == 0 => {
                        words("현금 카드가 없습니다.", "You need a cash card.")
                    }
                    "deposit_card" => words(
                        "돈이 든 현금 카드가 없습니다.",
                        "You need a charged cash card.",
                    ),
                    "deposit_cash" => words("맡길 현금이 없습니다.", "You need cash to deposit."),
                    _ => words("계좌의 돈이 모자랍니다.", "Your account lacks the money."),
                });
            }
            amount_of(order, most)?;
            plan(if pick == "withdraw_cash" {
                LONG_MOVES
            } else {
                LONG_MOVES + SHORT_MOVES
            })
        }
    }
}

fn atm_choices(w: &World<'_>, worker: Worker, target: &Target) -> Vec<Choice> {
    if machine(w, worker, target, "atm").is_none() {
        return Vec::new();
    }
    let bank = money(w.bank_balance().into());
    let card = money(w.cash_card_balance().into());
    let bundles = w.carried_money_bundles();
    let row = |pick: &str, ko: String, en: String| Choice {
        pick: pick.into(),
        label: Some(words(ko, en)),
        ask: ask(atm_most(w, pick)),
    };
    vec![
        row(
            "purchase",
            format!("카드 구입 $10 (계좌 {bank})"),
            format!("buy card $10 (bank {bank})"),
        ),
        row(
            "withdraw_card",
            format!("카드로 출금, 센트 (계좌 {bank})"),
            format!("to card, cents (bank {bank})"),
        ),
        row(
            "deposit_card",
            format!("카드에서 입금, 센트 (카드 {card})"),
            format!("from card, cents (card {card})"),
        ),
        row(
            "deposit_cash",
            format!("현금 뭉치 입금 ({bundles}개)"),
            format!("deposit bundles ({bundles})"),
        ),
        row(
            "withdraw_cash",
            format!("현금 뭉치 출금 (계좌 {bank})"),
            format!("get bundles (bank {bank})"),
        ),
        row(
            "combine",
            format!("현금 카드 합치기 (합계 {card})"),
            format!("combine cards (total {card})"),
        ),
    ]
}

impl World<'_> {
    /// One operation of the ATM menu. The plan has checked that it can run.
    fn use_atm(&mut self, pick: &str, amount: u64) -> Result<()> {
        let bank = self.bank_balance();
        let cents = i64::try_from(amount).context("amount overflow")?;
        match pick {
            "purchase" => {
                self.spawn_carried_item(CASH_CARD_ID, Some(0))?;
                self.set_bank_balance(bank - CASH_CARD_FEE_CENTS)?;
            }
            "withdraw_card" => {
                self.deposit_to_first_cash_card(amount)?;
                self.set_bank_balance(bank - cents)?;
            }
            "deposit_card" => {
                self.spend_cash_cards(amount)?;
                self.set_bank_balance(bank.checked_add(cents).context("bank overflow")?)?;
            }
            "deposit_cash" => {
                self.remove_carried_items(MONEY_BUNDLE_ID, amount as usize)?;
                let value = cents
                    .checked_mul(MONEY_BUNDLE_CENTS)
                    .and_then(|value| bank.checked_add(value))
                    .context("bank overflow")?;
                self.set_bank_balance(value)?;
            }
            "withdraw_cash" => {
                for _ in 0..amount {
                    self.spawn_carried_item(MONEY_BUNDLE_ID, None)?;
                }
                self.set_bank_balance(bank - cents * MONEY_BUNDLE_CENTS)?;
            }
            "combine" => {
                let cards = self.carried_cash_cards();
                let (first, mut held) = *cards.first().context("no cash card")?;
                for &(id, charges) in cards.iter().skip(1) {
                    let moved = charges.min(MAX_CASH_CARD_CENTS.saturating_sub(held));
                    if moved > 0 {
                        self.spend_tool_charges(id, moved);
                        held += moved;
                    }
                }
                self.set_cash_card_charges(first, held);
            }
            _ => anyhow::bail!("unknown ATM operation"),
        }
        Ok(())
    }
}

pub(super) const ATM: Job = Job {
    id: "atm",
    wave: gates::W_PAYMENT,
    name: ("ATM", "ATM"),
    choices: atm_choices,
    plan: atm_plan,
    finish: |w: &mut World<'_>, work: &mut Work| {
        let amount = match work.order.pick.as_str() {
            "purchase" | "combine" => 0,
            _ => answered(&work.order)?,
        };
        w.use_atm(&work.order.pick, amount)?;
        let bank = money(w.bank_balance().into());
        done(words(
            format!("계좌 잔액은 {bank}입니다."),
            format!("Your account now holds {bank}."),
        ))
    },
    ..Job::PLAIN
};

// --- Vending machine ---

impl World<'_> {
    /// BN `item::price( false )`: what a thing and all in it were worth.
    fn vending_price(&self, id: u64) -> u64 {
        let Some(item) = self.instance(id) else {
            return 0;
        };
        let units = |name: Option<u16>| u64::from(name.unwrap_or(1));
        let price = |kind, charges: u64| {
            self.item_definition(kind).map_or(0, |def| {
                let cents = u64::try_from(def.price).unwrap_or(0);
                if def.count_by_charges {
                    cents * charges / u64::from(def.stack_size.max(1))
                } else {
                    cents
                }
            })
        };
        let mut total = price(item.kind, units(self.pack_charges(id)));
        if let Some(stack) = self.contents(id) {
            total += price(stack.kind, stack.charges.into());
        }
        let inside: Vec<u64> = self.nested(id).map(|it| it.id).collect();
        total
            + inside
                .into_iter()
                .map(|id| self.vending_price(id))
                .sum::<u64>()
    }

    /// What the machine on this square holds, one row for each name: the first
    /// item, the name, the price and the number of such items.
    fn vending_stock(&self, at: Point) -> Vec<(u64, String, u64, usize)> {
        let mut here: Vec<_> = self
            .instances()
            .filter(|it| it.position == Some(at))
            .collect();
        here.sort_by_key(|it| it.id);
        let mut rows: Vec<(u64, String, u64, usize)> = Vec::new();
        for item in here {
            let Some(def) = self.item_definition(item.kind) else {
                continue;
            };
            let price = self.vending_price(item.id);
            if self.in_wave(gates::W_VENDING_EMPTY_WRAPPERS)
                && price == 0
                && def.container.is_some()
                && self.contents(item.id).is_none()
                && self.nested(item.id).next().is_none()
            {
                continue;
            }
            let name = match self.contents(item.id) {
                Some(stack) => {
                    let liquid = self.item_definition(stack.kind);
                    let liquid = liquid.map_or("", |def| def.name.as_str());
                    format!("{} ({liquid})", def.name)
                }
                None => def.name.clone(),
            };
            match rows.iter_mut().find(|r| r.1 == name && r.2 == price) {
                Some(row) => row.3 += 1,
                None => rows.push((item.id, name, price, 1)),
            }
        }
        rows
    }
}

fn vending_row(w: &World<'_>, order: &Order) -> Result<(u64, String, u64, usize), Words> {
    let at = reach(w, order, "vending")?;
    let stock = w.vending_stock(at);
    if stock.is_empty() {
        return Err(words(
            "이 자판기는 비어있습니다.",
            "The vending machine is empty.",
        ));
    }
    stock
        .into_iter()
        .find(|row| row.0.to_string() == order.pick)
        .ok_or_else(|| words("다 팔렸습니다.", "That is sold out."))
}

pub(super) const VENDING: Job = Job {
    id: "vending",
    wave: gates::W_PAYMENT,
    name: ("자판기", "Vending"),
    choices: |w, worker, target| {
        let Some(at) = machine(w, worker, target, "vending") else {
            return Vec::new();
        };
        let mut rows: Vec<Choice> = w
            .vending_stock(at)
            .into_iter()
            .map(|(id, name, price, count)| {
                let price = money(price.into());
                let label = format!("{price} {name} x{count}");
                Choice {
                    pick: id.to_string(),
                    label: Some(words(label.clone(), label)),
                    ask: Ask::Nothing,
                }
            })
            .collect();
        if rows.is_empty() {
            rows.push(Choice::default());
        }
        rows
    },
    plan: |w, order| {
        let (_, _, price, _) = vending_row(w, order)?;
        let held = w.cash_card_balance();
        if held == 0 && price > 0 {
            return Err(words(
                "물건을 구매하려면 현금이나 현금카드가 있어야 합니다.",
                "You need some money on a cash card to buy things.",
            ));
        }
        if held < price {
            let held = money(held.into());
            return Err(words(
                format!("카드의 돈이 모자랍니다. (카드 {held})"),
                format!("Not enough money on your cards. ({held})"),
            ));
        }
        plan(SHORT_MOVES)
    },
    finish: |w: &mut World<'_>, work: &mut Work| {
        let (id, name, price, _) = vending_row(w, &work.order).map_err(anyhow::Error::new)?;
        w.spend_cash_cards(price)?;
        w.take_ground_item_to_inventory(id)?;
        let held = money(w.cash_card_balance().into());
        done(words(
            format!("{name}을(를) 샀습니다. 카드 잔액 {held}."),
            format!("You buy the {name}. Cards hold {held}."),
        ))
    },
    ..Job::PLAIN
};

// --- Slot machine ---

/// BN plays with the money of the account, not of a card.
pub(super) const SLOT: Job = Job {
    id: "slot_machine",
    wave: gates::W_PAYMENT,
    name: ("슬롯머신 $10", "Slot machine $10"),
    choices: |w, worker, target| {
        if machine(w, worker, target, "slot_machine").is_none() {
            return Vec::new();
        }
        let bank = money(w.bank_balance().into());
        vec![Choice {
            pick: String::new(),
            label: Some(words(format!("계좌 {bank}"), format!("bank {bank}"))),
            ask: Ask::Nothing,
        }]
    },
    plan: |w, order| {
        reach(w, order, "slot_machine")?;
        if w.bank_balance() < SLOT_PRICE_CENTS {
            return Err(words(
                "시작하려면 $10가 필요합니다.",
                "You need $10 to play.",
            ));
        }
        plan(0)
    },
    finish: |w: &mut World<'_>, work: &mut Work| {
        let (won, said) = slot_roll(&mut work.rolls);
        let bank = w.bank_balance() - SLOT_PRICE_CENTS + won;
        w.set_bank_balance(bank)?;
        let bank = money(bank.into());
        done(words(
            format!("{} 계좌 {bank}.", said.0),
            format!("{} Bank {bank}.", said.1),
        ))
    },
    ..Job::PLAIN
};

/// The payout table of `iexamine::slot_machine`.
fn slot_roll(rolls: &mut Random) -> (i64, (&'static str, &'static str)) {
    if rolls.below(5) == 0 {
        (1_000, ("체리 셋! $10.", "Three cherries: $10 back!"))
    } else if rolls.below(20) == 0 {
        (5_000, ("종 셋! $50.", "Three bells: you win $50!"))
    } else if rolls.below(50) == 0 {
        (20_000, ("별 셋! $200.", "Three stars: you win $200!"))
    } else if rolls.below(1_000) == 0 {
        (300_000, ("잭팟! $3000!", "JACKPOT!  You win $3000!"))
    } else {
        (0, ("졌습니다.", "No win."))
    }
}

// --- Gas station ---

impl World<'_> {
    /// BN numbers the pumps within 12 squares of the console row by row.
    pub(super) fn gas_pumps(&self, console: Point) -> Vec<Point> {
        let mut pumps = Vec::new();
        for y in console.y.saturating_sub(12)..=console.y.saturating_add(12) {
            for x in console.x.saturating_sub(12)..=console.x.saturating_add(12) {
                let at = Point { x, y };
                let pump = self.map.at(at).is_some_and(|cell| {
                    matches!(cell.terrain.id.as_str(), "t_gas_pump" | "t_gas_pump_a")
                });
                if pump {
                    pumps.push(at);
                }
            }
        }
        pumps
    }

    /// The liquid packs that lie on this square: id, kind and charges.
    fn loose_liquid_at(&self, at: Point) -> Vec<(u64, crate::Item, u32)> {
        let mut packs: Vec<_> = self
            .instances()
            .filter(|it| it.position == Some(at))
            .filter(|it| self.item_definition(it.kind).is_some_and(|d| d.liquid))
            .map(|it| {
                let charges = self.pack_charges(it.id).map_or(0, u32::from);
                (it.id, it.kind, charges)
            })
            .collect();
        packs.sort_by_key(|pack| pack.0);
        packs
    }

    pub(super) fn fuel_units(&self, at: Point) -> u32 {
        self.loose_liquid_at(at)
            .into_iter()
            .filter(|&(_, kind, _)| self.item_id(kind) == GASOLINE_ID)
            .map(|pack| pack.2)
            .sum()
    }

    /// BN `getNearFilledGasTank`: the closest tank with fuel within 24
    /// squares, else the closest tank.
    pub(super) fn gas_tank(&self, console: Point) -> Option<Point> {
        let mut best: Option<((bool, u16), Point)> = None;
        for y in console.y.saturating_sub(24)..=console.y.saturating_add(24) {
            for x in console.x.saturating_sub(24)..=console.x.saturating_add(24) {
                let at = Point { x, y };
                if !self
                    .map
                    .at(at)
                    .is_some_and(|cell| cell.terrain.id == "t_gas_tank")
                {
                    continue;
                }
                let far = console.x.abs_diff(x).max(console.y.abs_diff(y));
                let key = (self.fuel_units(at) == 0, far);
                if best.map_or(true, |(held, _)| key < held) {
                    best = Some((key, at));
                }
            }
        }
        best.map(|(_, at)| at)
    }

    /// The price per liter with the best discount card that is carried.
    fn gas_price(&self) -> u64 {
        let discount = self
            .instances()
            .filter(|it| it.position.is_none())
            .filter_map(|it| self.item_definition(it.kind))
            .filter(|def| def.flags.contains("GAS_DISCOUNT"))
            .flat_map(|def| def.flags.iter())
            .filter_map(|flag| flag.strip_prefix("DISCOUNT_VALUE_")?.parse::<usize>().ok())
            .max()
            .unwrap_or(0);
        GAS_PRICES[discount.min(3)]
    }

    /// Use up `amount` of the packs of the pump.
    fn take_from_pump(&mut self, pump: Point, kind: crate::Item, amount: u32) -> Result<()> {
        let mut left = amount;
        for (id, found, charges) in self.loose_liquid_at(pump) {
            if found == kind && left > 0 {
                let taken = charges.min(left);
                self.consume_material(id, u16::try_from(taken)?);
                left -= taken;
            }
        }
        Ok(())
    }

    /// Move charges of the liquid packs of one square to another one.
    fn move_liquid(&mut self, from: Point, to: Point, kind: crate::Item, units: u32) -> Result<()> {
        let mut left = units;
        for (id, found, charges) in self.loose_liquid_at(from) {
            if left == 0 {
                break;
            }
            if found == kind {
                let taken = charges.min(left);
                self.consume_material(id, u16::try_from(taken)?);
                left -= taken;
            }
        }
        ensure!(left == 0, "not enough liquid");
        let mut left = units;
        while left > 0 {
            let pack = left.min(u32::from(u16::MAX));
            self.place_loose_liquid(to, kind, u16::try_from(pack)?, None)?;
            left -= pack;
        }
        Ok(())
    }

    /// Move all gasoline from the nearest filled tank to `pump` (BN `HACK_GAS`).
    pub(super) fn route_all_gas_to_pump(&mut self, console: Point, pump: Point) -> Result<bool> {
        let Some(tank) = self.gas_tank(console) else {
            return Ok(false);
        };
        let units = self.fuel_units(tank);
        if units == 0 {
            return Ok(false);
        }
        let fuel = self
            .map
            .catalog()
            .item_kind(GASOLINE_ID)
            .context("missing gasoline")?;
        self.move_liquid(tank, pump, fuel, units)?;
        self.noise(console, 40, self.elapsed_moves);
        Ok(true)
    }

    /// Prepay for `liters`: the fuel goes from the tank into the pump.
    fn pay_gas_pump(&mut self, console: Point, pump: Point, liters: u32) -> Result<u64> {
        let tank = self.gas_tank(console).context("no gas tank")?;
        let cost = u64::from(liters) * self.gas_price();
        let fuel = self
            .map
            .catalog()
            .item_kind(GASOLINE_ID)
            .context("missing gasoline")?;
        self.spend_cash_cards(cost)?;
        self.move_liquid(
            tank,
            pump,
            fuel,
            liters.checked_mul(1_000).context("too much")?,
        )?;
        self.noise(console, PUMP_NOISE, self.elapsed_moves);
        Ok(cost)
    }

    /// The fuel that is left in the pump goes back, its price onto a card.
    fn refund_gas_pump(&mut self, console: Point, pump: Point) -> Result<u64> {
        let tank = self.gas_tank(console).context("no gas tank")?;
        let units = self.fuel_units(pump);
        let refund = u64::from(units) * self.gas_price() / 1_000;
        let fuel = self
            .map
            .catalog()
            .item_kind(GASOLINE_ID)
            .context("missing gasoline")?;
        self.deposit_to_first_cash_card(refund)?;
        self.move_liquid(pump, tank, fuel, units)?;
        self.noise(console, PUMP_NOISE, self.elapsed_moves);
        Ok(refund)
    }

    /// Pour the liquid of the pump into a carried vessel or the tank of a
    /// vehicle in reach. BN may spill some.
    fn dispense_gas(&mut self, pump: Point, pick: &str, rolls: &mut Random) -> Result<Words> {
        let &(_, kind, _) = self.loose_liquid_at(pump).first().context("empty pump")?;
        let held: u32 = self
            .loose_liquid_at(pump)
            .into_iter()
            .filter(|pack| pack.1 == kind)
            .map(|pack| pack.2)
            .sum();
        let def = self.item_definition(kind).context("unknown fuel")?;
        let name = def.name.clone();
        let dexterity = u64::from(self.spell_survivor().map_or(8, |s| s.dexterity));
        if rolls.below(10 + dexterity) == 0 {
            // BN spills up to eight liters divided by the dexterity.
            let liter = 1_000 * u64::from(def.stack_size) / (def.volume_ml.max(1) as u64);
            let most = (liter.max(1) * 8 / dexterity.max(1)).max(1);
            let spilled = u32::try_from(1 + rolls.below(most))?.min(held);
            self.move_liquid(pump, self.player, kind, spilled)?;
            return Ok(words(
                format!("실수로 {name}을(를) 흘렸습니다."),
                format!("You accidentally spill the {name}."),
            ));
        }
        if let Some((vehicle, part)) = tank_pick(pick) {
            let id = self.item_id(kind).to_owned();
            let amount = self.fill_vehicle_tank(vehicle, part, &id, held)?;
            self.take_from_pump(pump, kind, amount)?;
            return Ok(words(
                format!("차량에 {name} {amount}만큼 넣었습니다."),
                format!("You refill the vehicle with {amount} of {name}."),
            ));
        }
        let vessel = pick.parse().context("no vessel")?;
        let room = u32::from(self.remaining_charges(vessel, kind));
        let amount = u16::try_from(held.min(room))?;
        ensure!(amount > 0, "no room in the vessel");
        self.take_from_pump(pump, kind, amount.into())?;
        if self.contents(vessel).is_some() {
            self.top_up_vessel(vessel, amount);
        } else {
            self.fill_empty_vessel(vessel, kind, amount)?;
        }
        Ok(words(
            format!("{name} {amount}만큼 담았습니다."),
            format!("You fill {amount} of {name}."),
        ))
    }
}

/// The vehicle and its tank that a row of the pump names.
fn tank_pick(pick: &str) -> Option<(u32, usize)> {
    let (vehicle, part) = pick.strip_prefix("veh/")?.split_once('/')?;
    Some((vehicle.parse().ok()?, part.parse().ok()?))
}

/// The tanks in reach with room for what the pump holds.
fn tank_rows(w: &World<'_>, at: Point) -> Vec<(String, String)> {
    let Some(&(_, kind, _)) = w.loose_liquid_at(at).first() else {
        return Vec::new();
    };
    w.pump_tanks(w.item_id(kind))
        .into_iter()
        .map(|t| (format!("veh/{}/{}", t.vehicle, t.part), t.name))
        .collect()
}

/// The console, the pump of this pick and whether it is a refund.
fn gas_order(w: &World<'_>, order: &Order) -> Result<(Point, Point, bool), Words> {
    let console = reach(w, order, "pay_gas")?;
    let pumps = w.gas_pumps(console);
    if pumps.is_empty() {
        return Err(words("주유기가 없습니다.", "No gas pumps found!"));
    }
    if w.gas_tank(console).is_none() {
        return Err(words("연료 탱크가 없습니다.", "No gas tank found!"));
    }
    let (kind, number) = order.pick.split_once('/').unwrap_or_default();
    let pump = number
        .parse::<usize>()
        .ok()
        .and_then(|n| pumps.get(n.checked_sub(1)?))
        .ok_or_else(|| words("그 주유기가 없습니다.", "There is no such pump."))?;
    Ok((console, *pump, kind == "refund"))
}

/// Whole liters that the cards can pay and the tank holds.
fn liters_for_sale(w: &World<'_>, console: Point) -> u64 {
    let stock = w.gas_tank(console).map_or(0, |tank| w.fuel_units(tank));
    (w.cash_card_balance() / w.gas_price()).min(u64::from(stock / 1_000))
}

pub(super) const GAS_PAY: Job = Job {
    id: "pay_gas",
    wave: gates::W_PAYMENT,
    name: ("주유 계산대", "AutoGas"),
    choices: |w, worker, target| {
        let Some(console) = machine(w, worker, target, "pay_gas") else {
            return Vec::new();
        };
        let price = money(w.gas_price().into());
        let most = liters_for_sale(w, console);
        let mut rows = Vec::new();
        for n in 1..=w.gas_pumps(console).len() {
            rows.push(Choice {
                pick: format!("buy/{n}"),
                label: Some(words(
                    format!("{n}번 주유기 결제, L ({price}/L)"),
                    format!("buy at pump {n}, L ({price}/L)"),
                )),
                ask: ask(most),
            });
            rows.push(Choice {
                pick: format!("refund/{n}"),
                label: Some(words(
                    format!("{n}번 주유기 환불"),
                    format!("refund pump {n}"),
                )),
                ask: Ask::Nothing,
            });
        }
        if rows.is_empty() {
            rows.push(Choice::default());
        }
        rows
    },
    plan: |w, order| {
        let (console, pump, refund) = gas_order(w, order)?;
        if refund {
            if w.carried_cash_card_count() == 0 {
                return Err(words("현금 카드가 없습니다.", "You need a cash card."));
            }
            if w.fuel_units(pump) == 0 {
                return Err(words(
                    "펌프에 연료가 없어 환불받을 수 없습니다.",
                    "Unable to refund, no fuel in pump.",
                ));
            }
            return plan(PAY_MOVES);
        }
        if w.gas_tank(console).map_or(0, |tank| w.fuel_units(tank)) < 1_000 {
            return Err(words(
                "이 주유소는 연료가 떨어졌습니다.",
                "This station is out of fuel.",
            ));
        }
        let most = liters_for_sale(w, console);
        if most == 0 {
            return Err(words(
                "현금 부족, 현금 카드를 충전해 주세요.",
                "Not enough money, please refill your cash card.",
            ));
        }
        amount_of(order, most)?;
        let mut p = plan(PAY_MOVES)?;
        if w.illiterate() {
            p.note = Some(words(
                "글을 몰라서 화면을 읽을 수가 없습니다.",
                "You're illiterate, and can't read the screen.",
            ));
        }
        Ok(p)
    },
    finish: |w: &mut World<'_>, work: &mut Work| {
        let (console, pump, refund) = gas_order(w, &work.order).map_err(anyhow::Error::new)?;
        let said = if refund {
            w.refund_gas_pump(console, pump)?;
            ("환불했습니다.", "Refunded.")
        } else {
            let liters = u32::try_from(answered(&work.order)?)?;
            w.pay_gas_pump(console, pump, liters)?;
            (
                "꿀렁꿀렁, 주유기가 찼습니다.",
                "Glug glug: the pump is filled.",
            )
        };
        let held = money(w.cash_card_balance().into());
        done(words(
            format!("{} 카드 잔액 {held}.", said.0),
            format!("{} Cards hold {held}.", said.1),
        ))
    },
    ..Job::PLAIN
};

/// The pump square of the order, if fuel can lie on it.
fn pump(w: &World<'_>, worker: Worker, target: &Target) -> Option<Point> {
    machine(w, worker, target, "gaspump")
}

/// The carried vessels with room for what the pump holds, and as in BN those
/// that stand in reach.
fn vessels(w: &World<'_>, at: Point) -> Vec<(u64, String)> {
    let Some(&(_, kind, _)) = w.loose_liquid_at(at).first() else {
        return Vec::new();
    };
    w.instances()
        .filter(|it| {
            it.position.map_or(true, |p| {
                w.in_wave(gates::ITEMS_FILL_BUCKETS) && w.can_access_items(p)
            }) && w.remaining_charges(it.id, kind) > 0
        })
        .filter_map(|it| Some((it.id, w.item_definition(it.kind)?.name.clone())))
        .collect()
}

pub(super) const GAS_PUMP: Job = Job {
    id: "gas_pump",
    wave: gates::W_PAYMENT,
    name: ("주유기에서 담기", "Take from the pump"),
    choices: |w, worker, target| {
        let Some(at) = pump(w, worker, target) else {
            return Vec::new();
        };
        let vessels = vessels(w, at)
            .into_iter()
            .map(|(id, name)| (id.to_string(), name));
        let mut rows: Vec<Choice> = vessels
            .chain(tank_rows(w, at))
            .map(|(pick, name)| Choice {
                pick,
                label: Some(words(name.clone(), name)),
                ask: Ask::Nothing,
            })
            .collect();
        if rows.is_empty() {
            rows.push(Choice::default());
        }
        rows
    },
    plan: |w, order| {
        let at = pump(w, order.worker, &order.target)
            .ok_or_else(|| words("주유기가 없습니다.", "There is no pump here."))?;
        if w.loose_liquid_at(at).is_empty() {
            return Err(words("매진되었습니다.", "Out of order."));
        }
        // BN `u.moves -= 1000` for a vehicle and 100 for a vessel.
        if tank_rows(w, at).iter().any(|t| t.0 == order.pick) {
            return plan(1000);
        }
        if !vessels(w, at).iter().any(|v| v.0.to_string() == order.pick) {
            return Err(words(
                "연료를 담을 용기나 차량이 필요합니다.",
                "You need a container or a vehicle.",
            ));
        }
        plan(100)
    },
    ready: |w, work| {
        let at = pump(w, work.order.worker, &work.order.target)
            .ok_or_else(|| words("주유기가 없습니다.", "There is no pump here."))?;
        if w.loose_liquid_at(at).is_empty() {
            return Err(words("매진되었습니다.", "Out of order."));
        }
        if !tank_rows(w, at).iter().any(|t| t.0 == work.order.pick)
            && !vessels(w, at)
                .iter()
                .any(|v| v.0.to_string() == work.order.pick)
        {
            return Err(words(
                "연료를 담을 용기나 차량이 필요합니다.",
                "You need a container or a vehicle.",
            ));
        }
        Ok(())
    },
    finish: |w: &mut World<'_>, work: &mut Work| {
        let at = pump(w, work.order.worker, &work.order.target).context("the pump is gone")?;
        done(w.dispense_gas(at, &work.order.pick, &mut work.rolls)?)
    },
    vehicle: |order| tank_pick(&order.pick).map(|(vehicle, _)| vehicle),
    ..Job::PLAIN
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MapSpec, Survivor, Wave};

    /// What: vending machines must omit zero-priced empty unpacked containers
    /// (`bag_plastic`, `box_small`, `bag_zipper_small`) left beside snacks by
    /// `items::found::separate_with`, while keeping snacks, priced containers,
    /// and pre-gate `0.248.0` listings unchanged.
    /// Why: reproduces #343 (`case429-v249vd-vending_ui.png`).
    /// How: place `bag_plastic`, `box_small`, `bag_zipper_small`, and `chips2`
    /// on a `f_vending_c` tile and inspect `vending_stock`.
    #[test]
    fn vending_hides_zero_dollar_empty_wrappers() {
        let (data, _) = crate::catalog::checkout::checkout();
        let make = |wave: Wave| {
            let spec: MapSpec = serde_json::from_value(serde_json::json!({
                "rows": [".v."],
                "fill_ter": "t_floor",
                "terrain": { ".": "t_floor" },
                "furniture": { "v": "f_vending_c" },
            }))
            .unwrap();
            let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            let at = Point { x: 1, y: 0 };
            for id in ["bag_plastic", "box_small", "bag_zipper_small", "chips2"] {
                let kind = data.item_kind(id).unwrap();
                w.place_item(at, kind, 1).unwrap();
            }
            w
        };
        let at = Point { x: 1, y: 0 };
        let cur = make(Wave::CURRENT);
        let stock = cur.vending_stock(at);
        let names: Vec<_> = stock.iter().map(|r| r.1.as_str()).collect();
        assert_eq!(names.len(), 1, "{stock:?}");
        assert!(stock[0].2 > 0, "{stock:?}");

        let old = make(Wave::of_release("0.248.0").unwrap());
        assert_eq!(old.vending_stock(at).len(), 4);
    }
}
