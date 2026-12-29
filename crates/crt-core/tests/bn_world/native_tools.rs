//! Running tools and non-food timers imported from BN saves
//! (`tests/rusty_twilight/active_tool_test.cpp`): active tools keep their
//! running state and remaining charges, non-food `item_counter` timers count
//! down from their saved value and end once, and unsupported active tools
//! preserve their state with a warning naming the tool.

use super::*;
use crt_core::{Action, Outcome};

fn save_with_pack(pack: Value) -> BnSave {
    let files = native_column();
    edit_native(&files, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["worn"] = json!([{"typeid": "backpack"}]);
        s["player"]["inv"] = pack;
    });
    files.load().unwrap()
}

fn one(w: &World, kind: &str) -> u64 {
    let found: Vec<_> = w
        .instances()
        .filter(|it| w.item_id(it.kind) == kind)
        .map(|it| it.id)
        .collect();
    assert_eq!(found.len(), 1, "{kind}: {found:?}");
    found[0]
}

fn snapshot_json(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn resume(save: &BnSave, w: &World) -> World<'static> {
    let mut next = layered(save);
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(snapshot_json(&next), snapshot_json(w));
    next
}

/// Checks that imported running tools (`flashlight_on` with a battery cell and
/// `torch_lit` with `turns_active`) keep their running state and remaining
/// charge, survive snapshot round-trip, and drain over time.
#[test]
fn running_tools_import_active_with_charges_and_ticks() {
    let pack = json!([
        {
            "typeid": "flashlight_on",
            "active": true,
            "contents": [
                { "typeid": "light_battery_cell", "charges": 100 }
            ]
        },
        {
            "typeid": "torch_lit",
            "active": true,
            "charges": 5,
            "turns_active": 7
        }
    ]);
    let save = save_with_pack(pack);
    let mut w = layered(&save);
    let flash = one(&w, "flashlight_on");
    let torch = one(&w, "torch_lit");
    assert!(w.tool_running(flash), "flashlight_on should import running");
    assert!(w.tool_running(torch), "torch_lit should import running");
    assert_eq!(w.running_charges(flash), Some(100));
    assert_eq!(w.running_charges(torch), Some(5));
    assert_eq!(w.item_state(torch).and_then(|s| s.running), Some(7));

    let mut again = resume(&save, &w);
    assert!(again.tool_running(flash));
    assert!(again.tool_running(torch));
    assert_eq!(
        again.dimensions(again.instance(flash).unwrap()),
        (350_000, 100)
    );

    // An already running BN lamp also owns its cell. Switching off after
    // restoring it should leave that cell available to Unload.
    let slot = again
        .item_uses()
        .into_iter()
        .find(|it| it.item == flash && it.denial.is_none())
        .unwrap()
        .slot;
    again.use_item(flash, slot).unwrap();
    let again = resume(&save, &again);
    let cell = again.removable_tool_cell(flash).unwrap().0;
    assert_eq!(again.battery(cell).unwrap().charges, 100);
    assert!(again.instance(cell).is_none());
    assert_eq!(
        again.dimensions(again.instance(flash).unwrap()),
        (350_000, 100)
    );

    // Advance 20 seconds: torch (turns_per_charge 20, turns_active 7) hits 27 > 20 and spends 1 charge.
    for _ in 0..20 {
        assert_eq!(w.apply(Action::Wait), Outcome::Waited);
    }
    assert_eq!(w.running_charges(torch), Some(4));
}

/// Checks that imported non-food `item_counter` timers count down from their
/// saved remaining seconds, survive snapshot round-trip, and clear once on
/// expiry.
#[test]
fn non_food_timer_counts_down_and_ends_once() {
    let pack = json!([
        {
            "typeid": "towel_wet",
            "active": true,
            "item_counter": 5
        },
        {
            "typeid": "cig_lit",
            "active": true,
            "item_counter": 12
        }
    ]);
    let save = save_with_pack(pack);
    let mut w = layered(&save);
    let towel = one(&w, "towel_wet");
    let cig = one(&w, "cig_lit");
    assert_eq!(w.item_counter(towel), Some(5));
    assert_eq!(w.item_counter(cig), Some(12));

    for _ in 0..3 {
        assert_eq!(w.apply(Action::Wait), Outcome::Waited);
    }
    assert_eq!(w.item_counter(towel), Some(2));
    assert_eq!(w.item_counter(cig), Some(9));
    let again = resume(&save, &w);
    assert_eq!(again.item_counter(towel), Some(2));
    assert_eq!(again.item_counter(cig), Some(9));

    for _ in 0..4 {
        assert_eq!(w.apply(Action::Wait), Outcome::Waited);
    }
    assert_eq!(w.item_counter(towel), None);
    assert!(
        w.item_state(towel).is_none(),
        "empty item state must be dropped after timer expiry"
    );
    assert_eq!(w.item_counter(cig), Some(5));
}

/// Checks that an active runnable tool carrying `item_counter > 0` imports
/// with both `running` and `counter` preserved instead of turning it off.
#[test]
fn active_tool_with_counter_keeps_both_running_and_counter() {
    let pack = json!([
        {
            "typeid": "torch_lit",
            "active": true,
            "charges": 5,
            "turns_active": 7,
            "item_counter": 11
        }
    ]);
    let save = save_with_pack(pack);
    let w = layered(&save);
    let torch = one(&w, "torch_lit");
    assert!(w.tool_running(torch), "torch_lit should remain running");
    assert_eq!(w.item_state(torch).and_then(|s| s.running), Some(7));
    assert_eq!(w.item_counter(torch), Some(11));
    let again = resume(&save, &w);
    assert!(again.tool_running(torch));
    assert_eq!(again.item_counter(torch), Some(11));
}

/// Checks that active tools without a CRT rule preserve their state and record
/// a warning containing the tool's name.
#[test]
fn unsupported_active_tool_preserves_state_and_warns_by_name() {
    let pack = json!([
        {
            "typeid": "geiger_on",
            "active": true,
            "contents": [
                { "typeid": "light_battery_cell", "charges": 50 }
            ]
        },
        {
            "typeid": "mp3_on",
            "active": true,
            "contents": [
                { "typeid": "light_battery_cell", "charges": 50 }
            ]
        }
    ]);
    let save = save_with_pack(pack);
    let warnings = save
        .warnings()
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        warnings.contains("geiger counter"),
        "expected warning naming geiger counter: {warnings}"
    );
    assert!(
        warnings.contains("mp3 player"),
        "expected warning naming mp3 player: {warnings}"
    );
    let w = layered(&save);
    assert_eq!(
        w.item_id(w.instance(one(&w, "geiger_on")).unwrap().kind),
        "geiger_on"
    );
    assert_eq!(
        w.item_id(w.instance(one(&w, "mp3_on")).unwrap().kind),
        "mp3_on"
    );
}

/// Checks that a tampered snapshot carrying `native.counter` under an earlier
/// release (`0.209.0`) is refused by `restore_snapshot`.
#[test]
fn earlier_wave_rejects_counter_snapshot() {
    let save = save_with_pack(json!([{ "typeid": "towel_wet" }]));
    let w = layered(&save);
    let mut old_save = serde_json::to_value(&save).unwrap();
    rewind(&mut old_save, "0.209.0");
    let old_save: BnSave = serde_json::from_value(old_save).unwrap();

    // A tampered 0.209.0 snapshot carrying `native.counter` must fail restore.
    let mut tampered = snapshot_json(&w);
    tampered["wave"] = serde_json::to_value(Wave::of_release("0.209.0").unwrap()).unwrap();
    let mut injected = false;
    fn inject(value: &mut Value, injected: &mut bool) {
        if *injected {
            return;
        }
        match value {
            Value::Object(map) => {
                if map.get("kind").and_then(Value::as_str) == Some("towel_wet") {
                    map.insert("native".to_owned(), json!({ "counter": 10 }));
                    *injected = true;
                    return;
                }
                for v in map.values_mut() {
                    inject(v, injected);
                }
            }
            Value::Array(items) => {
                for v in items {
                    inject(v, injected);
                }
            }
            _ => {}
        }
    }
    inject(&mut tampered, &mut injected);
    assert!(injected, "failed to locate towel_wet in snapshot");
    let snapshot: crt_core::WorldSnapshot = serde_json::from_value(tampered).unwrap();
    let mut fresh = layered(&old_save);
    assert!(fresh
        .restore_snapshot(&snapshot, |_| unreachable!())
        .is_err());
}

/// Checks that a suit that ran in BN keeps running: power armor that a carried
/// UPS feeds and an exo-suit with its own charges. Worn items of a BN-shaped
/// save are imported, saved and resumed, and then take power over a minute.
#[test]
fn a_running_suit_of_bn_stays_on() {
    for suit in ["power_armor_exo_1_on", "exosuit_military_on"] {
        let files = native_column();
        edit_native(&files, "test.sav", |s| {
            s["active_monsters"] = json!([]);
            s["player"]["worn"] = json!([
                {"typeid": "backpack"},
                {"typeid": suit, "active": true, "charges": 100}
            ]);
            if suit.starts_with("power") {
                s["player"]["worn"][1]
                    .as_object_mut()
                    .unwrap()
                    .remove("charges");
            }
            s["player"]["inv"] = json!([{"typeid": "adv_UPS_off", "charges": 500}]);
        });
        let save = files.load().unwrap();
        let w = layered(&save);
        let id = one(&w, suit);
        assert!(w.tool_running(id), "{suit}: {:?}", save.warnings());
        let mut w = resume(&save, &w);
        let power = |w: &World| w.available_ups_charges() + w.tool_charges(id).unwrap_or_default();
        let before = power(&w);
        for _ in 0..60 {
            assert_eq!(w.apply(Action::Wait), Outcome::Waited);
        }
        assert!(w.tool_running(id), "{suit}");
        assert!(power(&w) < before, "{suit}: {} of {before}", power(&w));
    }
}
