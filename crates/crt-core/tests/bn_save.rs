//! BN character import through the live inventory and native snapshot paths.
use crt_core::{BnSave, BodyPart, Catalog, Item, MapSpec, Point, World};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}
fn fresh() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    let mut world = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    world.set_manual_pickup(true);
    world
}
fn fixture() -> Value {
    let mut save = json!({
        "turn":90062,"player":{"name":"CRT Import","abs_pos":[-300,60,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "base_age":25,"profession":"graffiti_crew","scenario":"evacuee","thirst":30,"fatigue":90,"stamina":7654,"stored_calories":17500,
        "skills":{"melee":{"level":3},"survival":{"level":2}},
        "worn":[{"typeid":"jacket_leather"}],
        "inv":[{"typeid":"bandages","charges":3},{"typeid":"rock","charges":2},{"typeid":"light_battery_cell","contents":{"items":[{"typeid":"battery","charges":63}]}}]
        }
    });
    for part in BodyPart::MAIN {
        save["player"]["body"][part.id()] = json!({"hp_cur":84,"hp_max":84});
    }
    save
}
fn encoded(v: Value) -> String {
    format!("# version 30\n{v}")
}
fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

/// Check the BN v30 schema using a projection of a game::serialize sample.
/// Then also restore the resulting character from a CRT checkpoint.
#[test]
fn inventory_stats_and_injuries_convert_together() {
    let mut source = fixture();
    source["player"]["body"]["torso"]["hp_cur"] = json!(42);
    source["player"]["body"]["leg_l"]["hp_cur"] = json!(0);
    source["player"]["pain"] = json!(15);
    let save = BnSave::parse(&encoded(source), data()).unwrap();
    assert_eq!(save.position(), Some([-300, 60, 0]));
    let t = save.calendar().at(0);
    assert_eq!((t.days, t.hour, t.minute, t.second), (1, 1, 1, 2));
    assert_eq!(save.profile().skills["survival"], 2);
    let mut w = fresh();
    let issued = w.import_bn_save(&save).unwrap();
    assert_eq!(issued.worn.len(), 1);
    assert_eq!(w.survivor().unwrap().melee, 3);
    assert_eq!(w.survivor().unwrap().stamina, 7654);
    assert_eq!(w.hp(), 50);
    assert!(w.injuries().unwrap().part(BodyPart::LegL).fractured);
    assert_eq!(w.injuries().unwrap().pain(), 15);
    assert_eq!(w.needs().unwrap().thirst, 30);
    assert_eq!(w.needs().unwrap().fatigue, 90);
    assert_eq!(w.count(Item::Bandage), 3);
    assert_eq!(
        w.instances()
            .find_map(|it| w.battery(it.id))
            .unwrap()
            .charges,
        63
    );
    w.advance_time(123).unwrap();
    let mut copy = fresh();
    copy.import_bn_save(&save).unwrap();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&copy), bytes(&w));
}

/// A liquid charge stack retains its vessel. A wielded weapon must take
/// priority over other usable items placed in the inventory.
#[test]
fn legacy_header_nested_liquid_and_weapon() {
    let mut source = fixture();
    source["player"]["weapon"] = json!({"typeid":"bat"});
    source["player"]["inv"] =
        json!([{"typeid":"bottle_plastic","contents":[{"typeid":"water_clean","charges":2}]}]);
    let save = BnSave::parse(&format!("# version 29\r\n{source}"), data()).unwrap();
    assert_eq!(save.version(), 29);
    let mut w = fresh();
    w.import_bn_save(&save).unwrap();
    assert_eq!(w.weapon(), Some(Item::Bat));
    let stack = w.instances().find_map(|it| w.contents(it.id)).unwrap();
    assert_eq!(stack.charges, 2);
    assert_eq!(w.item_id(stack.kind), "water_clean");
}

/// Reject truncated input, unsafe counts, unknown ids and invalid health.
/// An attempted second import must also leave the existing world untouched.
#[test]
fn malformed_saves_and_live_destinations_are_rejected() {
    for s in [
        "# version 30\n{",
        "# version 31\n{}",
        "{}",
        "# version 30\n{\"turn\":0}",
    ] {
        assert!(BnSave::parse(s, data()).is_err());
    }
    for (path, value) in [
        ("/player/body/torso/hp_cur", json!(0)),
        ("/player/body/leg_r/hp_max", json!(0)),
        ("/player/inv/0/typeid", json!("unknown_item")),
        ("/player/inv/0/charges", json!(1000000)),
        ("/player/inv/2/contents/items/0/charges", json!(101)),
        ("/player/name", json!("bad\nname")),
        ("/player/skills/melee/level", json!(20)),
    ] {
        let mut v = fixture();
        *v.pointer_mut(path).unwrap() = value;
        assert!(BnSave::parse(&encoded(v), data()).is_err(), "{path}");
    }
    let mut w = fresh();
    let save = BnSave::parse(&encoded(fixture()), data()).unwrap();
    w.import_bn_save(&save).unwrap();
    let before = bytes(&w);
    assert!(w.import_bn_save(&save).is_err());
    assert_eq!(bytes(&w), before);
}

/// A normalized start can be decoded without the BN parser. Invalid health
/// ratios, counts or survival ranges must leave the receiver untouched.
#[test]
fn normalized_imports_are_validated_before_equipping() {
    let save = BnSave::parse(&encoded(fixture()), data()).unwrap();
    let mut w = fresh();
    let before = bytes(&w);
    for (path, value) in [
        ("/health/0/1", json!(0)),
        ("/profile/items/0/count", json!(u32::MAX)),
        ("/profile/skills/melee", json!(64)),
        ("/profile/start_day", json!(0)),
        ("/stomach_kcal", json!(i32::MAX)),
        ("/fatigue", json!(i32::MAX)),
        ("/name", json!("bad\nname")),
    ] {
        let mut copy = serde_json::to_value(&save).unwrap();
        *copy.pointer_mut(path).unwrap() = value;
        let bad: BnSave = serde_json::from_value(copy).unwrap();
        assert!(w.import_bn_save(&bad).is_err(), "{path}");
        assert_eq!(before, bytes(&w));
    }
}

/// A magazine installed in the BN save must keep its original identity,
/// whether it is empty or partially loaded. Recheck after a CRT snapshot.
#[test]
fn detachable_magazines_keep_their_rounds_and_holder() {
    for rounds in [0, 7] {
        let mut source = fixture();
        let mut magazine = json!({"typeid":"glockmag"});
        if rounds > 0 {
            magazine["contents"] = json!({"items":[{"typeid":"9mm","charges":rounds}]});
        }
        source["player"]["weapon"] = json!({"typeid":"glock_19","contents":{"items":[magazine]}});
        let save = BnSave::parse(&encoded(source), data()).unwrap();
        let mut world = fresh();
        let issued = world.import_bn_save(&save).unwrap();
        let loaded = world.wielded_ranged().unwrap();
        assert_eq!(loaded.magazine, data().item_kind("glockmag"));
        assert_eq!(loaded.rounds, rounds);
        assert_eq!(loaded.magazine_id, Some(issued.installed[0]));
        assert_eq!(
            loaded.ammo,
            (rounds > 0).then(|| data().item_kind("9mm").unwrap())
        );
        let mut after = fresh();
        after.import_bn_save(&save).unwrap();
        after
            .restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(loaded, after.wielded_ranged().unwrap());
        assert_eq!(bytes(&world), bytes(&after));
    }
}

/// BN stores loaded integral guns with curammo. A bad caliber, a missing
/// stack size or an excessive load must never issue extra loose rounds.
#[test]
fn integral_and_detachable_loads_validate_before_import() {
    let mut source = fixture();
    source["player"]["weapon"] = json!({"typeid":"remington_870","curammo":"shot_00","charges":3});
    let save = BnSave::parse(&encoded(source.clone()), data()).unwrap();
    let mut world = fresh();
    world.import_bn_save(&save).unwrap();
    let loaded = world.wielded_ranged().unwrap();
    assert_eq!(loaded.magazine, None);
    assert_eq!(loaded.ammo, data().item_kind("shot_00"));
    assert_eq!(loaded.rounds, 3);
    for item in [
        json!({"typeid":"remington_870","curammo":"9mm","charges":2}),
        json!({"typeid":"glock_19","contents":[{"typeid":"m9mag"}]}),
        json!({"typeid":"glockmag","contents":[{"typeid":"9mm"}]}),
        json!({"typeid":"glockmag","contents":[{"typeid":"9mm","charges":16}]}),
        json!({"typeid":"glock_19","contents":[{"typeid":"glockmag"},{"typeid":"glockmag"}]}),
    ] {
        source["player"]["weapon"] = item;
        assert!(
            BnSave::parse(&encoded(source.clone()), data()).is_err(),
            "{source}"
        );
    }
}

/// Read both BN martial art layouts, using the old top-level list when
/// supplied. The no-style sentinel is never a selectable CRT technique.
#[test]
fn imported_styles_keep_only_available_choices() {
    let mut source = fixture();
    source["player"]["martial_arts_data"] = json!({
        "ma_styles":["style_none","style_kicks","style_boxing","style_unknown"],
        "style_selected":"style_boxing"
    });
    let save = BnSave::parse(&encoded(source.clone()), data()).unwrap();
    assert_eq!(
        save.martial_styles().collect::<Vec<_>>(),
        ["style_boxing", "style_kicks"]
    );
    assert_eq!(save.selected_style(), Some("style_boxing"));
    assert!(save.warnings().iter().any(|w| w.contains("martial arts")));
    source["player"]["ma_styles"] = json!(["style_kicks"]);
    source["player"]["style_selected"] = json!("style_none");
    let old = BnSave::parse(&format!("# version 29\n{source}"), data()).unwrap();
    assert_eq!(old.martial_styles().collect::<Vec<_>>(), ["style_kicks"]);
    assert_eq!(old.selected_style(), None);
}
