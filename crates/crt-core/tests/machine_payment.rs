//! Vending machines, ATMs and gas pumps (`w-payment`, BN `src/iexamine.cpp`:
//! `vending`, `atm`, `pay_gas`, `gaspump`). Tests cover cash card debit, ATM
//! fees/times, gas pump prepayment/dispensing/refund limits, KO/EN status
//! formatting, snapshot persistence, and pre-wave rejection.

use std::{path::Path, sync::OnceLock};

use crt_core::{AtmAction, BnSave, Catalog, MapSpec, Point, Wave, World, MOVES_PER_TURN};
use serde_json::{json, Value};

const HOME: Point = Point { x: 3, y: 3 };
const MACHINE: Point = Point { x: 4, y: 3 };
const CONTAINER_SPOT: Point = Point { x: 2, y: 3 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn world(terrain_id: &str, furniture_id: Option<&str>, wave: Option<Wave>) -> World<'static> {
    let mut rows = vec![".......".to_owned(); 7];
    rows[3] = "....T..".into();
    let mut terrain = serde_json::Map::new();
    terrain.insert("T".into(), json!(terrain_id));
    let mut furniture = serde_json::Map::new();
    if let Some(id) = furniture_id {
        furniture.insert("T".into(), json!(id));
    }
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "terrain": terrain,
        "furniture": furniture,
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HOME).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w
}

fn give_cash_card(w: &mut World<'static>, cents: u32) -> u64 {
    let mut root = json!({
        "turn": 0,
        "player": {
            "name": "Tester",
            "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
            "base_age": 25,
            "thirst": 0,
            "fatigue": 0,
            "stamina": 10_000,
            "stored_calories": 17_500,
            "worn": [{"typeid": "backpack"}],
            "inv": [{"typeid": "cash_card", "charges": cents}]
        }
    });
    for part in crt_core::BodyPart::MAIN {
        root["player"]["body"][part.id()] = json!({"hp_cur": 84, "hp_max": 84});
    }
    let save = BnSave::parse(&format!("# version 30\n{root}"), data()).unwrap();
    w.import_bn_save(&save).unwrap();
    w.instances()
        .find(|it| w.item_id(it.kind) == "cash_card")
        .unwrap()
        .id
}

/// ATM purchases a cash card for $10.00 (10s), deposits/withdraws card cents
/// (15s), deposits/withdraws $400 money bundles, combines cards (10 moves per
/// source card), and persists bank balance across snapshot restore.
#[test]
fn atm_fees_timings_and_snapshot_persistence() {
    let mut w = world("t_atm", None, Some(Wave::CURRENT));
    give_cash_card(&mut w, 5_000);
    w.set_bank_balance(100_000).unwrap();

    // Deposit $30.00 from cash card -> bank $1030.00, card $20.00, +15s.
    let before = w.elapsed_moves();
    let s = w
        .use_atm(MACHINE, AtmAction::DepositCard { cents: 3_000 })
        .unwrap();
    assert_eq!((s.bank_cents, s.card_cents), (103_000, 2_000));
    assert_eq!(w.elapsed_moves() - before, u64::from(15 * MOVES_PER_TURN));

    // Purchase a new cash card -> -$10.00 fee, +1 card, +10s.
    let before = w.elapsed_moves();
    let s = w.use_atm(MACHINE, AtmAction::PurchaseCard).unwrap();
    assert_eq!((s.bank_cents, s.card_count), (102_000, 2));
    assert_eq!(w.elapsed_moves() - before, u64::from(10 * MOVES_PER_TURN));
    // Verify quantities.carried is not double-counted.
    let carried_cards: u32 = w
        .inventory()
        .filter(|&(kind, _)| w.item_id(kind) == "cash_card")
        .map(|(_, count)| count)
        .sum();
    assert_eq!(carried_cards, 2);

    // Withdraw $50.00 onto first cash card -> bank $970.00, card $70.00, +15s.
    let before = w.elapsed_moves();
    let s = w
        .use_atm(MACHINE, AtmAction::WithdrawCard { cents: 5_000 })
        .unwrap();
    assert_eq!((s.bank_cents, s.card_cents), (97_000, 7_000));
    assert_eq!(w.elapsed_moves() - before, u64::from(15 * MOVES_PER_TURN));

    // Withdraw 1 money bundle ($400.00) -> bank $570.00, 1 bundle, +10s.
    let before = w.elapsed_moves();
    let s = w
        .use_atm(MACHINE, AtmAction::WithdrawBundles { count: 1 })
        .unwrap();
    assert_eq!((s.bank_cents, s.bundle_count), (57_000, 1));
    assert_eq!(w.elapsed_moves() - before, u64::from(10 * MOVES_PER_TURN));
    let carried_bundles: u32 = w
        .inventory()
        .filter(|&(kind, _)| w.item_id(kind) == "money_bundle")
        .map(|(_, count)| count)
        .sum();
    assert_eq!(carried_bundles, 1);

    // Deposit 1 money bundle back -> bank $970.00, 0 bundles, +15s.
    let before = w.elapsed_moves();
    let s = w
        .use_atm(MACHINE, AtmAction::DepositBundles { count: 1 })
        .unwrap();
    assert_eq!((s.bank_cents, s.bundle_count), (97_000, 0));
    let carried_bundles: u32 = w
        .inventory()
        .filter(|&(kind, _)| w.item_id(kind) == "money_bundle")
        .map(|(_, count)| count)
        .sum();
    assert_eq!(carried_bundles, 0);
    assert_eq!(w.elapsed_moves() - before, u64::from(15 * MOVES_PER_TURN));

    // KO/EN status output includes balances.
    let en = w.format_payment_status(MACHINE, false).unwrap();
    let ko = w.format_payment_status(MACHINE, true).unwrap();
    assert!(en.contains("Bank: $970.00") && en.contains("Card: $70.00"));
    assert!(ko.contains("은행: $970.00") && ko.contains("카드: $70.00"));

    // Snapshot persistence.
    let snap = w.snapshot().unwrap();
    let raw: Value = serde_json::to_value(&snap).unwrap();
    assert_eq!(raw["payment"]["bank_cents"], 97_000);
    let mut resumed = world("t_atm", None, Some(Wave::CURRENT));
    give_cash_card(&mut resumed, 5_000);
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(resumed.bank_balance(), 97_000);
    assert_eq!(resumed.cash_card_balance(), 7_000);
}

/// Vending machine lists items with prices, deducts cash card balance on
/// purchase, moves the item into inventory, spends 5 seconds, and rejects
/// unaffordable purchases without changing state.
#[test]
fn vending_purchase_deducts_cash_card_and_moves_item() {
    let mut w = world("t_dirt", Some("f_vending_c"), Some(Wave::CURRENT));
    let item_id = w.place_single_by_id(MACHINE, "cola").unwrap();
    let offers = w.vending_offers(MACHINE).unwrap();
    assert_eq!(offers.len(), 1);
    let price = offers[0].price_cents;
    assert!(price > 0);

    give_cash_card(&mut w, (price as u32) + 250);

    let en = w.format_payment_status(MACHINE, false).unwrap();
    let ko = w.format_payment_status(MACHINE, true).unwrap();
    assert!(en.contains("Vending") && en.contains(&format!("${:.2}", price as f64 / 100.0)));
    assert!(ko.contains("자판기") && ko.contains(&format!("${:.2}", price as f64 / 100.0)));

    let before = w.elapsed_moves();
    let remaining = w.buy_vending(MACHINE, item_id).unwrap();
    assert_eq!(remaining, 250);
    assert_eq!(w.elapsed_moves() - before, u64::from(5 * MOVES_PER_TURN));
    assert!(w.vending_offers(MACHINE).unwrap().is_empty());
    assert!(w.instance(item_id).unwrap().position.is_none());

    // Refused unaffordable purchase leaves cash card balance and stock untouched.
    let expensive = w.place_single_by_id(MACHINE, "crowbar").unwrap();
    assert!(w.buy_vending(MACHINE, expensive).is_err());
    assert_eq!(w.cash_card_balance(), 250);
    assert_eq!(w.vending_offers(MACHINE).unwrap().len(), 1);

    // Snapshot keeps updated card balance.
    let snap = w.snapshot().unwrap();
    let mut resumed = world("t_dirt", Some("f_vending_c"), Some(Wave::CURRENT));
    resumed.place_single_by_id(MACHINE, "cola").unwrap();
    give_cash_card(&mut resumed, (price as u32) + 250);
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(resumed.cash_card_balance(), 250);
}

/// Gas pump prepays using cash cards at BN's base $14.00/L, dispenses fuel
/// bounded by container capacity and paid units, refunds undispensed fuel,
/// and persists pump remaining/paid fuel across snapshot restore.
#[test]
fn gas_pump_prepay_dispense_refund_and_persistence() {
    let mut w = world("t_gas_pump", None, Some(Wave::CURRENT));
    give_cash_card(&mut w, 5_000);
    w.set_pump_fuel(MACHINE, 5_000).unwrap();

    // Cannot prepay more liters than pump holds.
    assert!(w.pay_gas_pump(MACHINE, 6).is_err());

    // Prepay 2 liters ($28.00 = 2800 cents), leaving 3000ml available and 2000ml paid.
    let status = w.pay_gas_pump(MACHINE, 2).unwrap();
    assert_eq!(status.available_units, 3_000);
    assert_eq!(status.paid_units, 2_000);
    assert_eq!(status.card_cents, 2_200);

    // Snapshot keeps pump state.
    let snap = w.snapshot().unwrap();
    let mut resumed = world("t_gas_pump", None, Some(Wave::CURRENT));
    give_cash_card(&mut resumed, 5_000);
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    let after = resumed.gas_pump_status(MACHINE).unwrap();
    assert_eq!((after.available_units, after.paid_units), (3_000, 2_000));

    // Unreachable container is refused without spending paid fuel.
    let far_bottle = resumed
        .place_single_by_id(Point { x: 0, y: 0 }, "bottle_plastic")
        .unwrap();
    assert!(resumed.dispense_gas(MACHINE, far_bottle, 1_000).is_err());
    assert_eq!(resumed.gas_pump_status(MACHINE).unwrap().paid_units, 2_000);

    // Dispense into a reachable bottle (bounded by bottle capacity).
    let bottle = resumed
        .place_single_by_id(CONTAINER_SPOT, "bottle_plastic")
        .unwrap();
    let dispensed = resumed.dispense_gas(MACHINE, bottle, 2_000).unwrap();
    assert!(dispensed > 0 && dispensed <= 2_000);
    let mid = resumed.gas_pump_status(MACHINE).unwrap();
    assert_eq!(mid.paid_units, 2_000 - dispensed);

    // Refund remaining prepaid fuel.
    let refunded = resumed.refund_gas_pump(MACHINE).unwrap();
    assert_eq!(refunded.paid_units, 0);
    assert_eq!(refunded.available_units, 5_000 - dispensed);
    assert!(refunded.card_cents > 2_200);
}

/// Default payment state is omitted from snapshots, and earlier-wave worlds
/// reject payment operations and tampered payment state.
#[test]
fn empty_payment_state_is_omitted_and_earlier_wave_is_rejected() {
    let w = world("t_atm", None, Some(Wave::CURRENT));
    let snap = w.snapshot().unwrap();
    let raw: Value = serde_json::to_value(&snap).unwrap();
    assert!(raw.get("payment").is_none());

    let mut old = world("t_atm", None, None);
    assert!(old.atm_status(MACHINE).is_err());
    assert!(old.set_bank_balance(100).is_err());

    let mut tampered = raw;
    tampered["payment"] = json!({"bank_cents": 500});
    let parsed: crt_core::WorldSnapshot = serde_json::from_value(tampered).unwrap();
    assert!(old.restore_snapshot(&parsed, |_| unreachable!()).is_err());
}
