//! Survivor fire rules (`sm-ablaze`, BN `eff_fun_onfire`, rolling/dousing,
//! water extinguishing, and burning outer garments).

use std::{path::Path, sync::OnceLock};

use crt_core::{
    Action, BnSave, BodyPart, Catalog, Direction, MapSpec, Outcome, Point, Wave, World,
};
use serde_json::{json, Value};

const HOME: Point = Point { x: 3, y: 3 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn world(terrain: &str, wave: Option<Wave>) -> World<'static> {
    let mut rows = vec![".......".to_owned(); 7];
    rows[3] = "...T...".into();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "terrain": { "T": terrain },
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HOME).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w
}

fn import_player(w: &mut World<'static>, worn: Value) {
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
            "worn": worn,
            "inv": []
        }
    });
    for part in BodyPart::MAIN {
        root["player"]["body"][part.id()] = json!({"hp_cur": 84, "hp_max": 84});
    }
    let save = BnSave::parse(&format!("# version 30\n{root}"), data()).unwrap();
    w.import_bn_save(&save).unwrap();
}

/// Per-part `onfire` persists across snapshot restore, standing douses 5s, and
/// rolling douses faster (`dur / 2 + 2`).
#[test]
fn onfire_persists_and_douses_faster_when_rolling() {
    let mut w = world("t_dirt", Some(Wave::CURRENT));
    import_player(&mut w, json!([]));
    w.ignite_part(BodyPart::Torso, 30).unwrap();
    w.ignite_part(BodyPart::ArmL, 12).unwrap();
    assert!(w.on_fire());
    assert_eq!(w.part_on_fire(BodyPart::Torso), Some(30));

    let snap = w.snapshot().unwrap();
    let mut resumed = world("t_dirt", Some(Wave::CURRENT));
    import_player(&mut resumed, json!([]));
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(resumed.part_on_fire(BodyPart::Torso), Some(30));
    assert_eq!(resumed.part_on_fire(BodyPart::ArmL), Some(12));

    // Standing removes 5s from each burning part.
    let removed_standing = resumed.douse_flames_turn(false).unwrap();
    assert_eq!(removed_standing, 10);
    assert_eq!(resumed.part_on_fire(BodyPart::Torso), Some(25));
    assert_eq!(resumed.part_on_fire(BodyPart::ArmL), Some(7));

    // Rolling removes `dur / 2 + 2` from each burning part (faster than 5s on torso).
    let removed_rolling = resumed.douse_flames_turn(true).unwrap();
    assert!(removed_rolling > 10);
    assert_eq!(resumed.part_on_fire(BodyPart::Torso), Some(11));
}

/// Standing in shallow water extinguishes every burning body part immediately.
#[test]
fn water_extinguishes_onfire_immediately() {
    let mut w = world("t_water_sh", Some(Wave::CURRENT));
    import_player(&mut w, json!([]));
    w.ignite_part(BodyPart::Torso, 30).unwrap();
    assert!(w.extinguish_in_water().unwrap());
    assert!(!w.on_fire());
}

/// A hot blow scorches the garment: it gains burn and gives off fuel that
/// sets the part alight. BN burns it up only after many such blows. Earlier
/// waves refuse `SM_ABLAZE`.
#[test]
fn outer_clothing_burns_and_old_wave_refuses() {
    let mut w = world("t_dirt", Some(Wave::CURRENT));
    import_player(&mut w, json!([{"typeid": "tshirt"}]));
    let fuel = w.burn_outer_clothing(BodyPart::Torso, 20).unwrap();
    assert!(fuel >= 1);
    assert!(w.part_on_fire(BodyPart::Torso).unwrap() > fuel);
    assert!(burnt(&w, "tshirt").unwrap() >= 1);
    for _ in 0..20 {
        w.burn_outer_clothing(BodyPart::Torso, 20).unwrap();
    }
    assert_eq!(burnt(&w, "tshirt"), None, "it burns up in the end");

    let mut old = world("t_dirt", Some(Wave::of_release("0.209.0").unwrap()));
    assert!(old.ignite_part(BodyPart::Torso, 10).is_err());
}

fn burnt(w: &World, id: &str) -> Option<u32> {
    let item = w.instances().find(|it| w.item_id(it.kind) == id)?;
    Some(w.burnt(item.id))
}

/// Standing douse of a 4s fire completely extinguishes it. BN counts the
/// flames before the turn, so more than 3s of them still drop the survivor.
#[test]
fn standing_douse_puts_out_a_short_fire_and_still_rolls() {
    let mut w = world("t_dirt", Some(Wave::CURRENT));
    import_player(&mut w, json!([]));
    w.ignite_part(BodyPart::Torso, 4).unwrap();
    let removed = w.douse_flames_turn(false).unwrap();
    assert_eq!(removed, 4);
    assert!(!w.on_fire());
    assert!(w.native_modifiers().any(|e| e.id == "downed"));
    w.ignite_part(BodyPart::ArmL, 3).unwrap();
    assert_eq!(w.douse_flames_turn(false).unwrap(), 3);
}

/// When an inner garment has a higher spawn ID than an outer garment,
/// `burn_outer_clothing` selects and burns the outermost layer covering `part`.
#[test]
fn burn_outer_clothing_picks_outermost_layer_over_spawn_id() {
    let mut w = world("t_dirt", Some(Wave::CURRENT));
    import_player(&mut w, json!([{"typeid": "hoodie"}, {"typeid": "tshirt"}]));
    w.burn_outer_clothing(BodyPart::Torso, 20).unwrap();
    assert!(burnt(&w, "hoodie").unwrap() >= 1);
    assert_eq!(burnt(&w, "tshirt"), Some(0), "the inner shirt is covered");
}

/// A `0.209.0` snapshot tampered to carry `onfire` is rejected by
/// `restore_snapshot` because `onfire` is gated on `SM_ABLAZE`.
#[test]
fn old_wave_snapshot_with_onfire_is_rejected() {
    let mut w = world("t_dirt", Some(Wave::CURRENT));
    import_player(&mut w, json!([]));
    w.ignite_part(BodyPart::Torso, 10).unwrap();
    let snap = w.snapshot().unwrap();
    let mut doc: Value = serde_json::to_value(&snap).unwrap();
    assert!(doc.get("wave").is_some(), "snapshot must carry wave field");
    doc["wave"] = json!(Wave::of_release("0.209.0").unwrap());
    let tampered = serde_json::from_value(doc).unwrap();

    let mut old = world("t_dirt", Some(Wave::of_release("0.209.0").unwrap()));
    assert!(
        old.restore_snapshot(&tampered, |_| unreachable!()).is_err(),
        "0.209.0 snapshot carrying onfire must be rejected"
    );
}

/// A burning survivor walks on, taking harm each turn, and steps into
/// shallow water. The steps themselves, not rules that the test calls, do
/// both.
#[test]
fn flames_hurt_on_the_way_until_water_puts_them_out() {
    let mut w = world("t_water_sh", Some(Wave::CURRENT));
    import_player(&mut w, json!([]));
    w.enable_mobility(0).unwrap();
    assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    w.ignite_part(BodyPart::Torso, 30).unwrap();
    let whole = torso(&w);
    assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    assert!(torso(&w) < whole, "the flames did no harm");
    assert!(w.on_fire());
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    assert!(!w.on_fire());
}

fn torso(w: &World) -> u16 {
    w.injuries().unwrap().part(BodyPart::Torso).hp
}
