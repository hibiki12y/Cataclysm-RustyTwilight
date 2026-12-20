//! Exercise the BN pet and friendly-creature menus through a real imported
//! map, including the distinction between the species and the given name.
use super::*;
use crt_core::{
    overmap::Vertical::{Down, Up},
    Direction::{East, South, SouthEast},
    WorldSnapshot,
};

fn saved(rows: Value) -> BnSave {
    let files = Files::new();
    actors(&files, rows);
    whistles(&files);
    files.load().unwrap()
}

fn legacy(s: &BnSave) -> World<'static> {
    let mut w = trained(s);
    w.enable_native_animal_followers().unwrap();
    w.enable_native_pet_leashes().unwrap();
    w
}

fn game(s: &BnSave) -> World<'static> {
    let mut w = legacy(s);
    w.enable_native_pet_orders().unwrap();
    w
}

fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn restored(s: &BnSave, w: &World<'_>) -> World<'static> {
    let mut copy = game(s);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&copy), state(w));
    copy
}

fn pet() -> Value {
    json!({"typeid":"mon_dog","unique_name":"Cedar","pos_abs":[-6,-7,0],"friendly":-1,"hp":21,
         "effects":{"pet":{"12":{"bp":"num_bp","eff_type":"pet","duration":1,"permanent":true,"intensity":1}}}})
}

fn drone() -> Value {
    json!({"typeid":"mon_manhack","unique_name":"West","pos_abs":[-7,-6,0],"friendly":-1,"hp":8})
}

/// The width limit is measured in screen cells. A new name changes the
/// live label only, and typing the source name removes the local override.
#[test]
fn pet_orders_keep_native_identity_and_accept_twenty_cells() {
    let s = saved(json!([pet()]));
    let mut w = game(&s);
    assert_eq!(w.pet_display_name(&w.monsters()[0]), Some("Cedar"));
    assert!(w.can_rename_pet(East) && !w.can_order_pet(East));
    let before = state(&w);
    for name in [
        "",
        "  ",
        "a\nb",
        "a\u{1b}[1mb",
        "\u{0301}",
        "가나다라마바사아자차카",
        "123456789012345678901",
    ] {
        assert!(w.rename_pet(East, name).is_err(), "{name:?}");
    }
    assert!(w.toggle_pet_orders(East).is_err());
    assert!(w.rename_pet(South, "Other").is_err());
    assert_eq!(state(&w), before);
    for name in [
        "12345678901234567890",
        "가나다라마바사아자차",
        "e\u{301}cho",
    ] {
        w.rename_pet(East, name).unwrap();
        w = restored(&s, &w);
        let m = &w.monsters()[0];
        assert_eq!(m.pet_nickname(), Some(name));
        assert_eq!(w.pet_display_name(m), Some(name));
        assert_eq!(w.mission_monster_name(m), Some("Cedar"));
        assert_eq!(w.elapsed_moves(), 0);
    }
    w.rename_pet(East, "Cedar").unwrap();
    assert_eq!(w.monsters()[0].pet_nickname(), None);
    assert_eq!(state(&w), before);
}

/// BN's friendly menu allows a name without a pet effect. The manhack
/// accepts individual orders, while only the dog responds to a whistle.
#[test]
fn pet_orders_keep_whistle_and_direct_commands_independent() {
    let mut dog = pet();
    dog["effects"] = json!({});
    let s = saved(json!([dog,drone(),{"typeid":"mon_manhack","pos_abs":[-6,-6,0],"hp":8}]));
    let mut w = game(&s);
    assert!(w.can_rename_pet(East) && w.can_rename_pet(South));
    assert!(w.pet_leash(&w.monsters()[0]).is_none());
    assert!(w.can_order_pet(South) && !w.can_order_pet(East));
    assert!(!w.can_order_pet(SouthEast) && !w.can_rename_pet(SouthEast));
    w.rename_pet(East, "River").unwrap();
    w.rename_pet(South, "별").unwrap();
    assert!(w.toggle_pet_orders(South).unwrap());
    assert!(!w.monsters()[0].is_docile());
    let mut w = restored(&s, &w);
    assert_eq!(w.blow_dog_whistle(held(&w, "dog_whistle")).unwrap(), 1);
    assert!(w.monsters()[0].is_docile() && w.monsters()[1].is_docile());
    assert!(!w.toggle_pet_orders(South).unwrap());
    let w = restored(&s, &w);
    assert!(w.monsters()[0].is_docile());
    assert!(!w.monsters()[1].is_docile() && !w.monsters()[2].is_docile());
    assert_eq!(w.pet_display_name(&w.monsters()[0]), Some("River"));
    assert_eq!(w.pet_display_name(&w.monsters()[1]), Some("별"));
    assert_eq!(w.elapsed_moves(), 0);
}

/// A docile drone stays beside its owner and leaves a one-HP enemy
/// untouched. Re-enable combat and let its ordinary melee turn finish.
#[test]
fn pet_orders_change_actual_drone_combat_after_restore() {
    let s = saved(json!([drone(),{"typeid":"mon_zombie","pos_abs":[-6,-6,0],"hp":1,"speed":1}]));
    let mut w = game(&s);
    w.toggle_pet_orders(South).unwrap();
    w.advance_time(100).unwrap();
    assert_eq!(w.monsters().len(), 2);
    assert_eq!(w.monsters()[1].hp, 1);
    let mut w = restored(&s, &w);
    assert!(!w.toggle_pet_orders(South).unwrap());
    w.advance_time(100).unwrap();
    let w = restored(&s, &w);
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(w.monsters()[0].kind.id(), "mon_manhack");
}

/// A parked pet keeps the new label while the survivor is downstairs.
/// The original identity remains available even after the BN files close.
#[test]
fn pet_orders_survive_stairs_without_editing_the_original_name() {
    let files = native_column();
    actors(&files, json!([pet()]));
    let s = files.load().unwrap();
    drop(files);
    let mut w = game(&s);
    w.rename_pet(East, "구름").unwrap();
    w.travel_native(Down).unwrap();
    assert!(!w.can_rename_pet(East));
    let mut w = restored(&s, &w);
    w.travel_native(Up).unwrap();
    let w = restored(&s, &w);
    let m = &w.monsters()[0];
    assert_eq!(w.mission_monster_name(m), Some("Cedar"));
    assert_eq!(w.pet_display_name(m), Some("구름"));
}

/// Reject a hidden control, a spoofed owner and a cross-version snapshot.
/// A failed load must not modify the target world.
#[test]
fn pet_orders_reject_forged_names_and_mixed_revisions() {
    let s = saved(json!([pet(),{"typeid":"mon_manhack","pos_abs":[-7,-6,0],"hp":8}]));
    let mut w = game(&s);
    let mut old = legacy(&s);
    assert!(!old.can_rename_pet(East));
    assert!(old.rename_pet(East, "New").is_err());
    assert!(w.enable_native_pet_orders().is_err());
    w.rename_pet(East, "New").unwrap();
    assert!(old
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert!(w
        .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    let before = state(&w);
    for (index, name) in [
        (0, "\u{7}"),
        (0, "Cedar"),
        (0, " "),
        (0, "123456789012345678901"),
        (1, "Not friendly"),
    ] {
        let mut raw = before.clone();
        let row = &mut raw["zones"][0]["monsters"][index];
        if row.get("timers").is_none() {
            row["timers"] = json!({"ready":{}, "holding_until":0});
        }
        row["timers"]["nickname"] = json!(name);
        let forged: WorldSnapshot = serde_json::from_value(raw).unwrap();
        assert!(
            w.restore_snapshot(&forged, |_| unreachable!()).is_err(),
            "{index} {name:?}"
        );
        assert_eq!(state(&w), before);
    }
    let mut raw = before;
    raw["zones"][0]["monsters"][0]["timers"]["nickname"] = Value::Null;
    assert!(serde_json::from_value::<WorldSnapshot>(raw).is_err());
}

/// A BN manhack can already be docile without being a pet or a whistle
/// target. Import that order and reverse it without affecting the dog.
#[test]
fn pet_orders_import_a_docile_friendly_manhack_without_a_pet_effect() {
    let mut m = drone();
    m["effects"] = json!({"docile":{"12":{"eff_type":"docile","bp":"num_bp","duration":1,
        "intensity":1,"permanent":true}}});
    let s = saved(json!([m, pet()]));
    let mut w = game(&s);
    assert!(w.monsters()[0].is_docile());
    assert!(!w.monsters()[1].is_docile());
    w = restored(&s, &w);
    assert!(!w.toggle_pet_orders(South).unwrap());
    assert!(w.monsters().iter().all(|m| !m.is_docile()));
    assert_eq!(w.elapsed_moves(), 0);
}

/// Keep editing and commit checks distinct. An incomplete name can still
/// be edited, and zero-width accents cannot bypass the native byte limit.
#[test]
fn pet_orders_editor_rejects_control_and_overlong_input() {
    for name in [
        "",
        "  ",
        "\u{0301}",
        "가나다라마바사아자차",
        "12345678901234567890",
    ] {
        assert!(World::valid_pet_name_input(name), "{name:?}");
    }
    for name in [
        "a\nb",
        "a\u{7}b",
        "가나다라마바사아자차1",
        "123456789012345678901",
    ] {
        assert!(!World::valid_pet_name_input(name), "{name:?}");
    }
    let marks = "\u{0301}".repeat(128);
    assert!(World::valid_pet_name_input(&marks));
    assert!(!World::valid_pet_name_input(&format!("a{marks}")));
}
