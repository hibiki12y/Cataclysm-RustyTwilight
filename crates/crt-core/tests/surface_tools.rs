//! Surface handling and personal care tools (`misc-surface-tools`, BN
//! `src/iuse.cpp` & `src/iuse_actor.cpp`): `TOWEL`, `MOP`, `inscribe`,
//! `paint_stuff`, `BLOOD_DRAW`, and `LADDER`. `HAIRKIT` stays with `sm-hygiene`.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    BnSave, BodyPart, Calendar, Catalog, FieldKind, Inscription, MapSpec, Point, TowelOutcome,
    Wave, World, MOVES_PER_TURN,
};
use serde_json::{json, Value};

const HOME: Point = Point { x: 3, y: 3 };
const EAST: Point = Point { x: 4, y: 3 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn world(wave: Option<Wave>) -> World<'static> {
    let rows = vec![".......".to_owned(); 7];
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": rows, "fill_ter": "t_dirt"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HOME).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w
}

fn import_items(w: &mut World<'static>, inv: Value) {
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
            "inv": inv
        }
    });
    for part in BodyPart::MAIN {
        root["player"]["body"][part.id()] = json!({"hp_cur": 84, "hp_max": 84});
    }
    let save = BnSave::parse(&format!("# version 30\n{root}"), data()).unwrap();
    w.import_bn_save(&save).unwrap();
}

fn item_id_by_name(w: &World<'_>, name: &str) -> u64 {
    w.instances()
        .find(|it| it.position.is_none() && w.item_id(it.kind) == name)
        .unwrap()
        .id
}

/// MOP clears liquid/spill fields in the 3x3 area around the survivor and
/// spends 150 moves per cleared tile, leaving non-liquid fields untouched.
#[test]
fn mop_clears_spill_fields_and_spends_150_moves_per_tile() {
    let mut w = world(Some(Wave::CURRENT));
    import_items(&mut w, json!([{"typeid": "mop"}]));
    w.enable_environment(Calendar::default(), 7).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    let mop = item_id_by_name(&w, "mop");

    w.place_field(HOME, FieldKind::Blood.id(), 2).unwrap();
    w.place_field(EAST, FieldKind::Water.id(), 1).unwrap();
    w.place_field(HOME, FieldKind::Smoke.id(), 1).unwrap();

    let before = w.elapsed_moves();
    let mopped = w.use_mop(mop).unwrap();
    assert_eq!(mopped, 2);
    assert_eq!(w.elapsed_moves() - before, 300);
    assert_eq!(w.field_at(HOME, FieldKind::Blood), 0);
    assert_eq!(w.field_at(EAST, FieldKind::Water), 0);
    assert_eq!(w.field_at(HOME, FieldKind::Smoke), 1);
}

/// Inscriptions on items persist in the item's `item_label` variable,
/// graffiti and paint colours on squares persist in `WorldSnapshot::surface_marks`,
/// empty marks are omitted, and earlier-wave saves reject tampered marks.
#[test]
fn inscribe_and_paint_persist_across_snapshot_and_reject_older_wave() {
    let mut w = world(Some(Wave::CURRENT));
    import_items(
        &mut w,
        json!([
            {"typeid": "permanent_marker", "charges": 100},
            {"typeid": "spray_can", "charges": 20},
            {"typeid": "crowbar"}
        ]),
    );
    let marker = item_id_by_name(&w, "permanent_marker");
    let spray = item_id_by_name(&w, "spray_can");
    let crowbar = item_id_by_name(&w, "crowbar");

    // Empty default state is omitted.
    let empty_raw: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(empty_raw.get("surface_marks").is_none());

    // Self-inscription, non-tool items, and control chars are refused.
    assert!(w
        .inscribe_item(marker, marker, Inscription::Label, "nope")
        .is_err());
    assert!(w.inscribe_tile(crowbar, EAST, "BAD").is_err());
    assert!(w.paint_tile(crowbar, EAST, "red").is_err());
    assert!(w.paint_tile(spray, EAST, "red\nblue").is_err());

    w.inscribe_item(marker, crowbar, Inscription::Label, "Mine")
        .unwrap();
    assert_eq!(w.item_inscription(crowbar), Some("Mine"));
    w.inscribe_tile(marker, EAST, "SAFE").unwrap();
    w.paint_tile(spray, EAST, "red").unwrap();

    let snap = w.snapshot().unwrap();
    let mut resumed = world(Some(Wave::CURRENT));
    import_items(
        &mut resumed,
        json!([
            {"typeid": "permanent_marker", "charges": 100},
            {"typeid": "spray_can", "charges": 20},
            {"typeid": "crowbar"}
        ]),
    );
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(resumed.item_inscription(crowbar), Some("Mine"));
    let mark = resumed.tile_mark(EAST).unwrap();
    assert_eq!(mark.text.as_deref(), Some("SAFE"));
    assert_eq!(mark.paint.as_deref(), Some("red"));

    // Pre-wave world rejects surface tool calls and tampered surface_marks.
    let mut old = world(None);
    let mut tampered: Value = serde_json::to_value(&snap).unwrap();
    tampered["surface_marks"] = json!({"tiles": {"valley": {"4,3": {"paint": "red"}}}});
    let parsed: crt_core::WorldSnapshot = serde_json::from_value(tampered).unwrap();
    assert!(old.restore_snapshot(&parsed, |_| unreachable!()).is_err());
}

/// TOWEL does nothing when dry, refuses already-wet towels, and converts a
/// fresh towel when drying or cleaning effects.
#[test]
fn towel_rejects_wet_and_handles_dry_survivor() {
    let mut w = world(Some(Wave::CURRENT));
    import_items(
        &mut w,
        json!([{"typeid": "towel"}, {"typeid": "towel_wet"}]),
    );
    let dry_towel = item_id_by_name(&w, "towel");
    let wet_towel = item_id_by_name(&w, "towel_wet");

    assert_eq!(w.use_towel(wet_towel).unwrap(), TowelOutcome::AlreadyWet);
    assert_eq!(w.use_towel(dry_towel).unwrap(), TowelOutcome::AlreadyDry);
}

/// TOWEL cleans `slimed`, converts `towel` to `towel_soiled` via `retype`,
/// spends 50 moves, and round-trips through snapshot restore.
#[test]
fn towel_cleans_slimed_converts_and_restores() {
    let mut w = world(Some(Wave::CURRENT));
    import_items(&mut w, json!([{"typeid": "towel"}]));
    let towel = item_id_by_name(&w, "towel");
    w.take_dose(crt_core::Dose {
        id: "slimed",
        seconds: 60,
        part: None,
        intensity: 0,
    })
    .unwrap();

    let before = w.elapsed_moves();
    assert_eq!(w.use_towel(towel).unwrap(), TowelOutcome::CleanedEffects);
    assert_eq!(w.elapsed_moves() - before, 50);
    assert_eq!(w.item_id(w.instance(towel).unwrap().kind), "towel_soiled");

    let snap = w.snapshot().unwrap();
    let mut resumed = world(Some(Wave::CURRENT));
    import_items(&mut resumed, json!([{"typeid": "towel"}]));
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(
        resumed.item_id(resumed.instance(towel).unwrap().kind),
        "towel_soiled"
    );
    // BN gives it the WET flag with no time left: it is clean on the next turn.
    assert_eq!(resumed.use_towel(towel).unwrap(), TowelOutcome::AlreadyWet);
    resumed.apply(crt_core::Action::Wait);
    assert_eq!(
        resumed.item_id(resumed.instance(towel).unwrap().kind),
        "towel"
    );
}

/// BLOOD_DRAW fills the test tube of the kit with the survivor's own blood, as
/// BN does without a body, at the cost of thirst, and refuses a full tube.
#[test]
fn blood_draw_fills_the_kit_and_refuses_a_full_one() {
    let mut w = world(Some(Wave::CURRENT));
    import_items(&mut w, json!([{"typeid": "vacutainer"}]));
    let kit = item_id_by_name(&w, "vacutainer");
    let thirst = w.needs().unwrap().thirst;

    assert!(!w.can_draw_corpse_blood());
    assert!(w.draw_blood(kit, true).is_err(), "no body here");
    let drawn = w.draw_blood(kit, false).unwrap();
    assert!(!drawn.from_corpse);
    let contents = w.contents(kit).unwrap();
    assert_eq!(w.item_id(contents.kind), "blood");
    assert_eq!(contents.charges, 1);
    assert!(w.needs().unwrap().thirst >= thirst + 10);

    assert!(w.draw_blood(kit, false).is_err(), "full");
}

/// LADDER places `f_ladder` on an empty adjacent square, consumes the ladder
/// item, spends 5 seconds, and refuses occupied squares.
#[test]
fn ladder_places_furniture_consumes_item_and_spends_5_seconds() {
    let mut w = world(Some(Wave::CURRENT));
    w.enable_settlement(Calendar::default()).unwrap();
    let ladder = w.place_single_by_id(EAST, "stepladder").unwrap();

    let before = w.elapsed_moves();
    w.place_ladder(ladder, EAST).unwrap();
    assert_eq!(w.elapsed_moves() - before, u64::from(5 * MOVES_PER_TURN));
    assert_eq!(w.map().at(EAST).unwrap().furniture.unwrap().id, "f_ladder");
    assert!(w.instance(ladder).is_none());
}

/// What: painting a ground stack charges one paint unit and 30 moves per
/// painted item, stops cleanly where charges end, refuses `COMESTIBLE`
/// `bandages`, and persists across snapshot restore. Why: non-bandage stacks
/// yield one id per unit and isolate each painted copy, while `Item::Bandage`
/// is `COMESTIBLE` and excluded by BN `item_painter::can_paint`. How: drop 3
/// crowbars and paint with 2 charges, then confirm a 3-count bandage batch is
/// not paintable.
#[test]
fn paint_items_handles_stacked_items_partial_charges_and_restores() {
    let mut w = world(Some(Wave::CURRENT));
    import_items(
        &mut w,
        json!([
            {"typeid": "spray_can", "charges": 2},
            {"typeid": "crowbar"},
            {"typeid": "crowbar"},
            {"typeid": "crowbar"}
        ]),
    );
    let spray = item_id_by_name(&w, "spray_can");
    let bars: Vec<u64> = w
        .instances()
        .filter(|it| w.item_id(it.kind) == "crowbar")
        .map(|it| it.id)
        .collect();
    assert_eq!(bars.len(), 3);
    for &id in &bars {
        w.apply(crt_core::Action::Drop {
            id,
            count: 1,
            position: EAST,
        });
    }
    let before = w.elapsed_moves();
    assert_eq!(w.paint_items(spray, EAST, "blue").unwrap(), 2);
    assert_eq!(w.elapsed_moves() - before, 60);
    let painted: Vec<bool> = bars
        .iter()
        .map(|&id| w.item_tint(id) == Some("blue"))
        .collect();
    assert_eq!(painted, vec![true, true, false]);

    let snap = w.snapshot().unwrap();
    let mut resumed = world(Some(Wave::CURRENT));
    import_items(
        &mut resumed,
        json!([
            {"typeid": "spray_can", "charges": 2},
            {"typeid": "crowbar"},
            {"typeid": "crowbar"},
            {"typeid": "crowbar"}
        ]),
    );
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(
        bars.iter()
            .map(|&id| resumed.item_tint(id))
            .collect::<Vec<_>>(),
        vec![Some("blue"), Some("blue"), None]
    );

    // Bandages have `type: "COMESTIBLE"` so BN `item_painter::can_paint`
    // excludes them even though they share one batch id for `count > 1`.
    let mut b = world(Some(Wave::CURRENT));
    import_items(
        &mut b,
        json!([
            {"typeid": "spray_can", "charges": 3},
            {"typeid": "bandages", "charges": 3}
        ]),
    );
    let can = item_id_by_name(&b, "spray_can");
    let band = item_id_by_name(&b, "bandages");
    assert_eq!(b.instance(band).unwrap().count, 3);
    b.apply(crt_core::Action::Drop {
        id: band,
        count: 3,
        position: EAST,
    });
    assert!(!b.paintable_items(EAST).contains(&band));
    let t0 = b.elapsed_moves();
    assert!(b.paint_items(can, EAST, "red").is_err());
    assert_eq!(b.elapsed_moves(), t0);
    assert_eq!(b.item_tint(band), None);
}

/// Both cans list Configure even without a battery. Earlier replays must
/// still see only the original actions, so check their release separately.
#[test]
fn painting_tools_offer_configuration_before_spending_a_charge() {
    for (wave, expected) in [
        (Wave::of_release("0.283.0").unwrap(), false),
        (Wave::CURRENT, true),
    ] {
        let mut w = world(Some(wave));
        for name in ["spray_can", "super_spray_can", "crowbar"] {
            let id = w
                .give_starting_item(data().item_kind(name).unwrap())
                .unwrap();
            let listed = w.item_uses().into_iter().any(|row| {
                row.item == id && row.action.action == "paint_stuff_cfg" && row.denial.is_none()
            });
            assert_eq!(listed, expected && name != "crowbar", "{name}");
        }
    }
}

/// One layer takes half the paint. Give the survivor three crowbars and
/// three charges, then verify the layer after a reload and a solvent wash.
#[test]
fn painter_keeps_the_other_layer_and_rounds_once_for_the_whole_stack() {
    use crt_core::PaintLayer;
    let setup = || {
        let mut world = world(Some(Wave::CURRENT));
        import_items(
            &mut world,
            json!([
                {"typeid":"spray_can", "charges": 3},
                {"typeid":"chipper"},
                {"typeid":"crowbar"}, {"typeid":"crowbar"}, {"typeid":"crowbar"}
            ]),
        );
        world
    };
    let mut w = setup();
    let spray = item_id_by_name(&w, "spray_can");
    let brush = item_id_by_name(&w, "chipper");
    let bars: Vec<_> = w
        .instances()
        .filter(|it| w.item_id(it.kind) == "crowbar")
        .map(|it| it.id)
        .collect();
    for &id in &bars {
        w.apply(crt_core::Action::Drop {
            id,
            count: 1,
            position: EAST,
        });
    }
    let then = w.elapsed_moves();
    w.configure_paint_layer(spray, PaintLayer::Background)
        .unwrap();
    assert!(w
        .configure_paint_color(spray, 0x622625ff)
        .unwrap_err()
        .to_string()
        .contains("cannot change color"));
    assert_eq!(w.elapsed_moves(), then);
    assert_eq!(w.tool_charges(spray), Some(3));
    w.paint_tile(spray, EAST, "blue").unwrap();
    assert!(w
        .paint_tile(spray, EAST, "blue")
        .unwrap_err()
        .to_string()
        .contains("already that color"));
    assert_eq!(w.paint_items(spray, EAST, "blue").unwrap(), 3);
    assert_eq!(w.tool_charges(spray), Some(0));
    assert_eq!(w.elapsed_moves() - then, 120);
    w.configure_paint_layer(spray, PaintLayer::Foreground)
        .unwrap();
    assert!(w
        .paint_tile(spray, EAST, "red")
        .unwrap_err()
        .to_string()
        .contains("no charges"));
    let mut loaded = setup();
    loaded
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(loaded.painter_layer(spray), PaintLayer::Foreground);
    assert_eq!(
        loaded.tile_mark(EAST).unwrap().paint_layers(),
        (None, Some("blue"))
    );
    for &id in &bars {
        assert_eq!(loaded.item_paint_layers(id), (None, Some("blue")));
    }
    loaded.paint_tile(brush, EAST, "").unwrap();
    assert!(loaded.tile_mark(EAST).is_none());
    assert_eq!(loaded.paint_items(brush, EAST, "").unwrap(), 3);
    assert_eq!(loaded.item_paint_layers(bars[0]), (None, None));
}

/// A named color belongs to one physical prototype. Restore it with a
/// different foreground on the floor and reject an unknown swatch.
#[test]
fn paint_color_and_layer_follow_the_tool_through_a_save() {
    use crt_core::PaintLayer;
    let setup = || {
        let mut w = world(Some(Wave::CURRENT));
        for name in ["super_spray_can", "super_spray_can", "spray_can"] {
            w.give_starting_item(data().item_kind(name).unwrap())
                .unwrap();
        }
        w
    };
    let mut w = setup();
    let cans: Vec<_> = w
        .instances()
        .filter(|it| w.item_id(it.kind) == "super_spray_can")
        .map(|it| it.id)
        .collect();
    let first = cans[0];
    let spray = item_id_by_name(&w, "spray_can");
    assert_eq!(w.painter_config(first), Some(true));
    assert_eq!(data().paint_color_name("#622625"), Some("Cataclysm Red"));
    assert!(w
        .configure_paint_color(first, 0x12345678)
        .unwrap_err()
        .to_string()
        .contains("unknown paint color"));
    assert_eq!(w.painter_color(first), None);
    w.configure_paint_color(first, 0x622625ff).unwrap();
    w.configure_paint_layer(first, PaintLayer::Background)
        .unwrap();
    assert_eq!(w.elapsed_moves(), 0);
    w.paint_tile(spray, EAST, "blue").unwrap();
    w.configure_paint_layer(spray, PaintLayer::Foreground)
        .unwrap();
    w.paint_tile(spray, EAST, "red").unwrap();
    let mut restored = setup();
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(restored.painter_layer(first), PaintLayer::Background);
    assert_eq!(restored.painter_color(first), Some("#622625ff"));
    assert_eq!(restored.item_tint(first), restored.painter_color(first));
    assert_eq!(restored.painter_color(cans[1]), None);
    assert_eq!(
        restored.tile_mark(EAST).unwrap().paint_layers(),
        (Some("red"), Some("blue"))
    );
}
