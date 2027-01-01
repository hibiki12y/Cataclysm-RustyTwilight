//! BN character import through the live inventory and native snapshot paths.
use crt_core::{BnSave, BodyPart, Catalog, Item, MapSpec, Point, Wave, World};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

#[path = "common/older.rs"]
mod older;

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
/// The same import as 0.208.0 wrote it. In its rules an effect ends in the
/// second in which its time runs out.
fn before_last_turns(raw: Value) -> BnSave {
    let save = BnSave::parse(&encoded(raw), data()).unwrap();
    let mut save = serde_json::to_value(save).unwrap();
    older::rewind(&mut save, "0.208.0");
    serde_json::from_value(save).unwrap()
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
        "# version 30\n[]",
        "# version 30\nfalse",
        "# version 29\n42",
        "# version 29\n\"survivor\"",
        "# version 29\nnull",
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
        ("/player/inv/0/charges", json!(2_147_483_648_i64)),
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

/// Water is stored as a gun load in BN, but remains a drink when loose.
/// Restore a loaded water gun, fire once, then check the remaining charges.
#[test]
fn liquid_gun_load_survives_an_import_and_a_shot() {
    use crt_core::{Action, Outcome};
    for name in ["water", "water_clean"] {
        let mut source = fixture();
        source["player"]["weapon"] = json!({"typeid":"super_soaker","curammo":name,"charges":8});
        let save = BnSave::parse(&encoded(source), data()).unwrap();
        let make = || {
            let mut world = fresh();
            world.import_bn_save(&save).unwrap();
            world
        };
        let mut w = make();
        let water = data().item_kind(name).unwrap();
        let gun = w.wielded_ranged().unwrap();
        assert_eq!((gun.ammo, gun.rounds, gun.capacity), (Some(water), 8, 8));
        assert!(w.instances().all(|it| it.kind != water));
        assert!(data().ammo_stats(water).is_none());
        let mut loaded = make();
        loaded
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(loaded.wielded_ranged(), Some(gun));
        assert_eq!(
            loaded.apply(Action::Shoot(Point { x: 2, y: 0 })),
            Outcome::Fired
        );
        w.restore_snapshot(&loaded.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(w.wielded_ranged().unwrap().rounds, 7);
    }
}

/// A reservoir must never turn into a loose stack in a pocket. Try to
/// unload into a small bottle, then use a jug and reload the checkpoint.
#[test]
fn liquid_gun_load_needs_enough_storage_to_unload() {
    use crt_core::{Action, Outcome};
    for vessel in ["bottle_plastic", "jug_plastic"] {
        let mut source = fixture();
        source["player"]["weapon"] = json!({"typeid":"super_soaker","curammo":"water","charges":8});
        source["player"]["inv"] = json!([{"typeid":vessel}]);
        let save = BnSave::parse(&encoded(source), data()).unwrap();
        let mut w = fresh();
        w.import_bn_save(&save).unwrap();
        let id = w
            .instances()
            .find(|it| w.item_id(it.kind) == vessel)
            .unwrap()
            .id;
        let enough = vessel == "jug_plastic";
        let result = w.apply(Action::Unload);
        assert_eq!(
            result,
            if enough {
                Outcome::Unloaded
            } else {
                Outcome::NoStorage
            }
        );
        let mut loaded = fresh();
        loaded.import_bn_save(&save).unwrap();
        loaded
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        let water = data().item_kind("water").unwrap();
        assert!(loaded.instances().all(|it| it.kind != water));
        assert_eq!(
            loaded.wielded_ranged().unwrap().rounds,
            if enough { 0 } else { 8 }
        );
        assert_eq!(
            loaded.contents(id).map(|s| (s.kind, s.charges)),
            enough.then_some((water, 8))
        );
    }
}

/// A liquid's ammunition slot does not override the gun's caliber or capacity.
/// Try a wrong liquid, a wrong gun and one charge beyond the reservoir.
#[test]
fn liquid_gun_load_checks_caliber_and_capacity() {
    for weapon in [
        json!({"typeid":"super_soaker","curammo":"milk","charges":1}),
        json!({"typeid":"sw629","curammo":"water","charges":1}),
        json!({"typeid":"super_soaker","curammo":"water","charges":9}),
        json!({"typeid":"glockmag","curammo":"water","charges":2}),
    ] {
        let mut source = fixture();
        source["player"]["inv"] = json!([weapon]);
        assert!(BnSave::parse(&encoded(source), data()).is_err(), "{weapon}");
    }
}

/// Read both BN martial art layouts, using the old top-level list when
/// supplied. The no-style sentinel is never a selectable CRT technique.
#[test]
fn imported_styles_keep_only_available_choices() {
    let mut source = fixture();
    source["player"]["martial_arts_data"] = json!({
        "ma_styles":["style_none","style_kicks","style_boxing","style_unknown"],
        "style_selected":"style_boxing", "keep_hands_free":true
    });
    let save = BnSave::parse(&encoded(source.clone()), data()).unwrap();
    assert_eq!(
        save.martial_styles().collect::<Vec<_>>(),
        ["style_boxing", "style_kicks"]
    );
    assert_eq!(save.selected_style(), Some("style_boxing"));
    assert!(save.keep_hands_free());
    assert!(save.warnings().iter().any(|w| w.contains("martial arts")));
    source["player"]["ma_styles"] = json!(["style_kicks"]);
    source["player"]["style_selected"] = json!("style_none");
    let old = BnSave::parse(&format!("# version 29\n{source}"), data()).unwrap();
    assert_eq!(old.martial_styles().collect::<Vec<_>>(), ["style_kicks"]);
    assert_eq!(old.selected_style(), None);
    assert!(!old.keep_hands_free());
    source["player"]["keep_hands_free"] = json!(true);
    let old = BnSave::parse(&format!("# version 29\n{source}"), data()).unwrap();
    assert!(old.keep_hands_free());
}

fn native_powers() -> Value {
    // The native save serializes installed storage twice, along with the
    // complete active trait set and the smaller set of inborn traits.
    let mut v = fixture();
    let p = &mut v["player"];
    p["traits"] = json!(["QUICK"]);
    p["mutations"] = json!({"QUICK": {}, "NIGHTVISION":{"powered":false}, "DEBUG_STORAGE":{}});
    p["my_bionics"] = json!([
        {"id":"bio_power_storage"}, {"id":"bio_power_storage"},
        {"id":"bio_batteries"}, {"id":"bio_flashlight", "powered":true,"charge":1}
    ]);
    p["power_level"] = json!("12 kJ");
    p["max_power_level"] = json!("200 kJ");
    p["magic"] = json!({"mana":613, "spellbook":[{"id":"magic_missile","xp":5332}]});
    p["learned_recipes"] = json!(["cattail_jelly"]);
    v
}

/// Check native power without a second activation fee, drink real purifier,
/// then reload. Only the acquired trait can be removed by the drink.
#[test]
fn prior_traits_and_power_survive_a_real_purification() {
    let save = BnSave::parse(&encoded(native_powers()), data()).unwrap();
    assert_eq!(
        save.learned_recipes().collect::<Vec<_>>(),
        ["cattail_jelly"]
    );
    assert!(save
        .warnings()
        .iter()
        .any(|s| s.contains("--magical-nights")));
    let start = || {
        let mut w = fresh();
        w.import_bn_save(&save).unwrap();
        w
    };
    let mut w = start();
    assert_eq!(
        (w.bionic_capacity_j(), w.bionic_power_j()),
        (200_000, 12_000)
    );
    assert!(w.bionic_active("bio_flashlight"));
    assert!(w.has_mutation("QUICK") && w.has_mutation("NIGHTVISION"));
    assert!(!w.has_mutation("DEBUG_STORAGE") && !w.magic_enabled());
    assert_eq!(w.mutation_effects().night_vision_range, 2.);
    let photo = w.snapshot().unwrap();
    let mut copy = start();
    copy.restore_snapshot(&photo, |_| unreachable!()).unwrap();
    assert_eq!(bytes(&copy), bytes(&w));
    let flask = w
        .place_single_by_id(Point { x: 2, y: 0 }, "flask_glass")
        .unwrap();
    w.place_liquid(flask, data().item_kind("purifier").unwrap(), 1)
        .unwrap();
    assert!(matches!(
        w.apply(crt_core::Action::Consume(flask)),
        crt_core::Outcome::Consumed(_)
    ));
    assert!(w.has_mutation("QUICK") && !w.has_mutation("NIGHTVISION"));
    w.advance_time(100).unwrap();
    assert!(w.bionic_power_j() < 12_000);
    let mut resumed = start();
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&resumed), bytes(&w));
}

/// BN asks for the prerequisite of an implant at the operation only, so a
/// character can arrive with Hydraulic Muscles and without the alloy plating
/// (`bio_weight`) that they need. Import one, use it, save and load, and
/// check that a save cannot add another implant that lacks its own.
#[test]
fn an_implant_without_its_prerequisite_comes_along() {
    let mut raw = native_powers();
    raw["player"]["my_bionics"] = json!([{"id":"bio_power_storage"}, {"id":"bio_hydraulics"}]);
    raw["player"]["max_power_level"] = json!("100 kJ");
    raw["player"]["power_level"] = json!("90 kJ");
    let begin = |raw: &Value| {
        let save = BnSave::parse(&encoded(raw.clone()), data()).unwrap();
        let mut w = fresh();
        w.import_bn_save(&save).unwrap();
        w
    };
    let mut w = begin(&raw);
    assert!(w.has_bionic("bio_hydraulics") && !w.has_bionic("bio_weight"));
    w.set_bionic("bio_hydraulics", true).unwrap();
    w.advance_time(100).unwrap();
    let mut copy = begin(&raw);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert!(copy.bionic_active("bio_hydraulics"));
    assert_eq!(bytes(&copy), bytes(&w));

    // The exception belongs to the start of this game.
    let photo = w.snapshot().unwrap();
    raw["player"]["my_bionics"] = json!([{"id":"bio_power_storage"}]);
    assert!(begin(&raw)
        .restore_snapshot(&photo, |_| unreachable!())
        .is_err());
    assert!(fresh_with_implants(&["bio_power_storage", "bio_hydraulics"]).is_err());
}

/// BN counts the slots of a body part at the operation only, and only with the
/// option `CBM_SLOTS_ENABLED`. Import legs with more implants than the slots of
/// CRT allow, save and load. A body with room has no limit now either, and
/// keeps it in games of release 0.211.0 and older.
#[test]
fn a_crowded_body_comes_along() {
    let legs = [
        "bio_jointservo",
        "bio_str_enhancer",
        "bio_dex_enhancer",
        "bio_speed",
    ];
    let begin = |ids: &[&str], wave: Wave| {
        let mut raw = native_powers();
        raw["player"]["my_bionics"] = ids.iter().map(|id| json!({"id":id})).collect();
        raw["player"]["max_power_level"] = json!("0 kJ");
        raw["player"]["power_level"] = json!("0 kJ");
        let save = BnSave::parse(&encoded(raw), data()).unwrap();
        let mut save = serde_json::to_value(save).unwrap();
        save["wave"] = json!(wave);
        let save: BnSave = serde_json::from_value(save).unwrap();
        let mut w = fresh();
        w.enable_wave(wave).unwrap();
        w.import_bn_save(&save).unwrap();
        w
    };
    for (wave, limited) in [
        (Wave::CURRENT, false),
        (Wave::of_release("0.211.0").unwrap(), true),
    ] {
        let w = begin(&legs, wave);
        assert!(w.bionic_slots_used("leg_l") > data().bionic_slots("leg_l"));
        assert!(!w.bionic_slots_limited());
        let mut copy = begin(&legs, wave);
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(bytes(&copy), bytes(&w));
        assert_eq!(begin(&legs[..1], wave).bionic_slots_limited(), limited);
    }
}

fn fresh_with_implants(ids: &[&str]) -> anyhow::Result<()> {
    let mut w = fresh();
    w.set_survivor(crt_core::Survivor::new(data()))?;
    w.enable_surgery(ids, 0, 8)
}

/// A prior implant must fit the actual slots. Reject duplicate switches,
/// malformed charges and conflicting knowledge before granting equipment.
#[test]
fn reject_invalid_powers_and_conflicting_lessons() {
    for (key, value) in [
        (
            "my_bionics",
            json!([{"id":"bio_power_storage"},{"id":"bio_flashlight"},{"id":"bio_flashlight"}]),
        ),
        (
            "my_bionics",
            json!(vec![json!({"id":"bio_power_storage"}); 4097]),
        ),
        ("power_level", json!("201 kJ")),
        ("max_power_level", json!("11 kJ")),
        ("power_level", json!("4294967295 kJ")),
        ("power_level", json!("-1 J")),
        ("power_level", json!("12 JUNK")),
        (
            "magic",
            json!({"mana":10,"spellbook":[{"id":"a","xp":2},{"id":"a","xp":0}]}),
        ),
        ("magic", json!({"mana":10,"spellbook":[{"id":"a","xp":-1}]})),
        ("learned_recipes", json!(["cattail_jelly", "cattail_jelly"])),
    ] {
        let mut v = native_powers();
        v["player"][key] = value;
        assert!(BnSave::parse(&encoded(v), data()).is_err(), "{key}");
    }
    let save = BnSave::parse(&encoded(native_powers()), data()).unwrap();
    let mut w = fresh();
    let before = bytes(&w);
    for (key, value) in [
        ("active", json!(["bio_ethanol"])),
        ("power_j", json!(201_000)),
        ("spells", json!({"magic_missile": 5332})),
        ("recipes", json!(["not_a_recipe"])),
        ("mutations", json!(["DEBUG_STORAGE"])),
        ("mutations", json!(["QUICK"])),
        ("mutations", json!(["missing_mutation"])),
    ] {
        let mut copy = serde_json::to_value(&save).unwrap();
        copy["progress"][key] = value;
        let bad: BnSave = serde_json::from_value(copy).unwrap();
        assert!(w.import_bn_save(&bad).is_err(), "{key}");
        assert_eq!(before, bytes(&w));
    }
}

/// Verify that pre-upgrade checkpoints still use the old ability setup.
/// Neither a missing mod nor an old import may manufacture a spell book.
#[test]
fn earlier_normalized_imports_do_not_gain_new_abilities() {
    let save = BnSave::parse(&encoded(native_powers()), data()).unwrap();
    let mut old = serde_json::to_value(save).unwrap();
    old.as_object_mut().unwrap().remove("progress");
    let old: BnSave = serde_json::from_value(old).unwrap();
    let mut w = fresh();
    w.import_bn_save(&old).unwrap();
    assert!(!old.includes_progress());
    assert!(old.learned_recipes().next().is_none());
    assert!(!w.mutations_enabled() && !w.bionics_enabled() && !w.magic_enabled());
}

/// Compare the zero-turn checkpoint against XP between two BN thresholds.
/// Loading must neither round up a level nor allow fabricated points or mana.
#[test]
fn native_spell_progress_is_the_baseline_for_restore() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let mut catalog = Catalog::load_for_mission(&root.join("json")).unwrap();
    let pack = root.join("mods/MagicalNights");
    catalog.load_spells(&pack.join("Spells")).unwrap();
    catalog.enable_spell_progression(&pack).unwrap();
    let source = BnSave::parse(&encoded(native_powers()), &catalog).unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(&catalog).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.import_bn_save(&source).unwrap();
    assert_eq!(w.mana(), 613);
    let progress = w.spell_progress("magic_missile").unwrap();
    assert_eq!((progress.xp, progress.next), (5332, Some(6632)));
    let pristine = bytes(&w);
    for (path, altered) in [
        ("/magic/progression/xp/magic_missile", json!(5331)),
        ("/magic/progression/xp/magic_missile", json!(5333)),
        ("/magic/mana", json!(614)),
        ("/mutations/imported", json!([])),
        ("/mutations/imported", json!(["NIGHTVISION3"])),
        ("/bionics/power", json!(13_000)),
    ] {
        let mut copy: Value = serde_json::from_slice(&pristine).unwrap();
        *copy.pointer_mut(path).unwrap() = altered;
        let snapshot = serde_json::from_value(copy).unwrap();
        assert!(
            w.restore_snapshot(&snapshot, |_| unreachable!()).is_err(),
            "{path}"
        );
        assert_eq!(bytes(&w), pristine);
    }
}

/// A native feline eye requires the original night vision trait. Upgrade
/// that trait with a real drink and reopen the result with the same seed.
#[test]
fn imported_prerequisite_can_upgrade_without_breaking_the_slot() {
    let mut v = fixture();
    v["player"]["mutations"] = json!({"FEL_EYE":{}, "NIGHTVISION":{}});
    let save = BnSave::parse(&encoded(v), data()).unwrap();
    let start = |seed| {
        let mut w = fresh();
        w.seed_combat(seed);
        w.import_bn_save(&save).unwrap();
        w
    };
    let (seed, w) = (0..128)
        .find_map(|seed| {
            let mut w = start(seed);
            let flask = w
                .place_single_by_id(Point { x: 2, y: 0 }, "flask_glass")
                .unwrap();
            w.place_liquid(flask, data().item_kind("mutagen_beast").unwrap(), 1)
                .unwrap();
            assert!(matches!(
                w.apply(crt_core::Action::Consume(flask)),
                crt_core::Outcome::Consumed(_)
            ));
            w.has_mutation("NIGHTVISION2").then_some((seed, w))
        })
        .expect("select the direct upgrade");
    assert!(w.has_mutation("FEL_EYE") && !w.has_mutation("NIGHTVISION"));
    let mut copy = start(seed);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&copy), bytes(&w));
    let mut lost: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    lost["mutations"]["acquired"] = json!([]);
    lost["mutations"]["imported"] = json!(["FEL_EYE"]);
    let bad = serde_json::from_value(lost).unwrap();
    assert!(start(seed)
        .restore_snapshot(&bad, |_| unreachable!())
        .is_err());
}

/// A debug trait can occur in both native trait sets. Omit it on input
/// and reject a hand-edited CRT profile before it changes the survivor.
#[test]
fn inborn_debug_traits_do_not_bypass_progress_checks() {
    let mut v = native_powers();
    v["player"]["traits"] = json!(["QUICK", "DEBUG_STORAGE"]);
    let save = BnSave::parse(&encoded(v), data()).unwrap();
    assert!(!save.profile().traits.contains("DEBUG_STORAGE"));
    assert!(save.warnings().iter().any(|s| s.contains("debug")));
    let mut changed = serde_json::to_value(&save).unwrap();
    changed["profile"]["traits"] = json!(["QUICK", "DEBUG_STORAGE"]);
    let bad: BnSave = serde_json::from_value(changed).unwrap();
    let mut w = fresh();
    let before = bytes(&w);
    assert!(w.import_bn_save(&bad).is_err());
    assert_eq!(before, bytes(&w));
}

/// BN imports can contain acquired mutations without individual dose events.
/// Keep inborn traits and known prerequisites intact while replaying the cure.
#[test]
fn smart_shot_removes_only_imported_leaves() {
    let mut v = fixture();
    v["player"]["traits"] = json!(["QUICK"]);
    v["player"]["mutations"] = json!({"QUICK":{}, "NIGHTVISION":{}, "FEL_EYE":{}});
    let save = BnSave::parse(&encoded(v), data()).unwrap();
    let start = || {
        let mut w = fresh();
        w.import_bn_save(&save).unwrap();
        w.enable_mutation_progression().unwrap();
        w.enable_mutation_powers().unwrap();
        w.enable_smart_purification().unwrap();
        let shot = w
            .give_starting_item(data().item_kind("purifier_smart_shot").unwrap())
            .unwrap();
        (w, shot)
    };
    let (mut w, shot) = start();
    assert_eq!(w.purification_targets(), ["FEL_EYE"]);
    let before = bytes(&w);
    assert!(w.purify_mutation(shot, "QUICK").is_err());
    assert!(w.purify_mutation(shot, "NIGHTVISION").is_err());
    assert_eq!(bytes(&w), before);
    w.purify_mutation(shot, "FEL_EYE").unwrap();
    assert!(w.has_mutation("QUICK") && w.has_mutation("NIGHTVISION"));
    assert_eq!(w.purification_targets(), ["NIGHTVISION"]);
    let (mut copy, _) = start();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&copy), bytes(&w));
    let mut forged: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    forged["mutations"]["imported"] = json!([]);
    let (mut fresh, _) = start();
    assert!(fresh
        .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(bytes(&fresh), before);
}

/// Preserve the native body dose and a full suit through character import.
/// Old profile rules keep their earlier equipment and exposure behavior.
#[test]
fn sealed_suit_is_equipped_before_the_first_exposure() {
    let mut body = fixture();
    body["player"]["worn"] = json!([{"typeid":"hazmat_suit"}]);
    for bad in [json!(-1), json!(65536), json!("9")] {
        body["player"]["radiation"] = bad;
        assert!(BnSave::parse(&encoded(body.clone()), data()).is_err());
    }
    body["player"]["radiation"] = json!(37);
    let import = BnSave::parse(&encoded(body), data()).unwrap();
    assert_eq!(import.radiation(), Some(37));
    let mut old = fresh();
    assert!(old.import_bn_save(&import).unwrap().worn.is_empty());
    let mut w = fresh();
    w.prepare_radiation_gear().unwrap();
    assert_eq!(w.import_bn_save(&import).unwrap().worn.len(), 1);
    assert!(w.snapshot().is_err());
    w.enable_environment(import.calendar(), 42).unwrap();
    w.enable_radiation(import.radiation().unwrap()).unwrap();
    assert_eq!(
        w.radiation_protection(),
        crt_core::RadiationProtection::Immune
    );
    assert_eq!(w.exposure().unwrap().radiation, 37);
    w.snapshot().unwrap();
}

fn wounded() -> Value {
    let mut raw = fixture();
    let p = &mut raw["player"];
    p["focus_pool"] = json!(73);
    p["skills"]["electronics"] = json!({"level":2,"exercise":232});
    p["skills"]["cooking"] = json!({"level":0,"exercise":42});
    p["worn"][0]["damaged"] = json!(2000);
    p["weapon"] = json!({"typeid":"bat","damaged":3000});
    p["effects"] = json!({
        "bleed":{"4":{"eff_type":"bleed","duration":123,"bp":"arm_l","intensity":2,"start_turn":0}},
        "bite":{"8":{"eff_type":"bite","duration":543,"bp":"leg_l","intensity":1,"start_turn":0}},
        "infected":{"5":{"eff_type":"infected","duration":234,"bp":"arm_r","intensity":1,"start_turn":0}},
        "bandaged":{"9":{"eff_type":"bandaged","duration":27001,"bp":"leg_r","intensity":2,"start_turn":0}},
        "downed":{"12":{"eff_type":"downed","duration":2,"bp":"num_bp","intensity":1,"start_turn":0}}
    });
    raw
}

/// A real version-30 save uses distinct clocks for wounds and dressings.
/// Exercise the normal treatment, training, equipment and restore paths.
#[test]
fn native_wounds_gear_and_training_continue_on_the_world_clock() {
    use crt_core::{Action, CombatCondition, Outcome};
    let save = BnSave::parse(&encoded(wounded()), data()).unwrap();
    let start = || {
        let mut w = fresh();
        w.import_bn_save(&save).unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        save.apply_combat_conditions(&mut w).unwrap();
        w
    };
    let mut w = start();
    let coat = w.armor_instance().unwrap();
    assert_eq!(w.armor_damage(coat), Some(2));
    let bat = w.instances().find(|it| it.kind == Item::Bat).unwrap().id;
    assert_eq!(w.weapon_condition(bat).unwrap().damage, 3);
    assert_eq!(w.training().unwrap().focus, 73);
    assert_eq!(w.training().unwrap().practice["electronics"], 232);
    assert_eq!(w.training().unwrap().practice["cooking"], 42);
    assert_eq!(w.combat_conditions()[&CombatCondition::Downed], 200);
    assert_eq!(w.injuries().unwrap().part(BodyPart::ArmL).bleeding, 2);
    w.advance_time(101).unwrap();
    let parts = w.injuries().unwrap();
    assert_eq!(parts.part(BodyPart::ArmL).bleed_seconds, 122);
    assert_eq!(parts.part(BodyPart::LegR).bandage_seconds, 27000);
    assert_eq!(parts.part(BodyPart::LegL).wound_seconds, 544);
    assert!(parts.part(BodyPart::LegL).bitten);
    assert_eq!(parts.part(BodyPart::ArmR).wound_seconds, 235);
    assert!(parts.part(BodyPart::ArmR).infected);
    assert_eq!(w.combat_conditions()[&CombatCondition::Downed], 99);
    let mut copy = start();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&copy), bytes(&w));
    copy.advance_time(99).unwrap();
    assert!(copy.combat_conditions().is_empty());
    assert_eq!(copy.apply(Action::Treat(BodyPart::ArmL)), Outcome::Bandaged);
    assert_eq!(copy.count(Item::Bandage), 2);
    assert!(copy.injuries().unwrap().part(BodyPart::ArmL).bandaged);
    copy.practice("cooking", 10000, 8);
    assert_eq!(copy.skill("cooking"), 1);
    let mut after = start();
    after
        .restore_snapshot(&copy.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&after), bytes(&copy));
}

/// Check the mirrored key and body id, incompatible stages and the live
/// catalog limits before any damaged item or effect can enter the world.
#[test]
fn malformed_native_actors_do_not_partly_equip_the_world() {
    for (path, val) in [
        ("/player/effects/bite/8/bp", json!("arm_r")),
        ("/player/effects/bleed/4/eff_type", json!("bite")),
        ("/player/effects/bleed/4/intensity", json!(4)),
        ("/player/skills/electronics/exercise", json!(900)),
        ("/player/weapon/damaged", json!(999999)),
    ] {
        let mut raw = wounded();
        *raw.pointer_mut(path).unwrap() = val;
        assert!(BnSave::parse(&encoded(raw), data()).is_err(), "{path}");
    }
    let save = BnSave::parse(&encoded(wounded()), data()).unwrap();
    let mut w = fresh();
    let initial = bytes(&w);
    for (path, val) in [
        ("/actors/focus", json!(401)),
        ("/actors/exercise/cooking", json!(100)),
        ("/profile/items/0/damage", json!(99999)),
        ("/actors/wounds/0/seconds", json!(0)),
    ] {
        let mut v = serde_json::to_value(&save).unwrap();
        *v.pointer_mut(path).unwrap() = val;
        let bad: BnSave = serde_json::from_value(v).unwrap();
        assert!(w.import_bn_save(&bad).is_err(), "{path}");
        assert_eq!(initial, bytes(&w));
    }
}

/// BN can start with a full factory-sealed drink even though the empty
/// can is not resealable. Check both the nested stack and the refill rule.
#[test]
fn native_factory_seal_retains_soda_without_permitting_refills() {
    use crt_core::{Action, Outcome};
    let mut raw = fixture();
    raw["player"]["inv"] =
        json!([{"typeid":"can_drink","contents":{"items":[{"typeid":"colamdew","charges":1}]}}]);
    let save = BnSave::parse(&encoded(raw.clone()), data()).unwrap();
    let make = || {
        let mut w = fresh();
        w.import_bn_save(&save).unwrap();
        w
    };
    let w = make();
    let can = w
        .instances()
        .find(|it| w.item_id(it.kind) == "can_drink")
        .unwrap()
        .id;
    let soda = w.contents(can).unwrap();
    assert_eq!(w.item_id(soda.kind), "colamdew");
    assert_eq!(soda.charges, 1);
    let mut copy = make();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(copy.contents(can), Some(soda));
    assert_eq!(
        copy.apply(Action::ConsumeAnyway(can)),
        Outcome::Consumed(soda.kind)
    );
    assert_eq!(copy.contents(can), None);
    assert_eq!(copy.remaining_charges(can, soda.kind), 0);
    raw["player"]["inv"][0]["contents"]["items"][0]["charges"] = json!(2);
    assert!(BnSave::parse(&encoded(raw), data()).is_err());
}

/// Source rot predates CRT turn zero. A preserving jar must pause its
/// contents until the first withdrawal, retain the lid's item id and mix
/// the transferred serving's age with an existing half bottle.
#[test]
fn native_inventory_ages_food_and_opens_actual_vessels() {
    use crt_core::{Action, Freshness, Outcome};
    let mut source = fixture();
    source["player"]["worn"] = json!([{"typeid":"backpack"}]);
    source["player"]["inv"] = json!([
        {"typeid":"apple","charges":1,"active":true,"rot":579600},
        {"typeid":"jar_glass_sealed","contents":{"items":[{"typeid":"milk","charges":2,"rot":25200}]}},
        {"typeid":"bottle_plastic","contents":{"items":[{"typeid":"milk","charges":1,"rot":79200}]}},
        {"typeid":"aspirin","charges":7},
        {"typeid":"light_battery_cell","contents":{"items":[{"typeid":"battery","charges":17,"item_tags":["IRREMOVABLE"]}]}}
    ]);
    let save = BnSave::parse(&encoded(source), data()).unwrap();
    let make = || {
        let mut w = fresh();
        w.import_bn_save(&save).unwrap();
        w
    };
    let mut w = make();
    let id = |name: &str| {
        w.instances()
            .find(|it| w.item_id(it.kind) == name)
            .unwrap()
            .id
    };
    let fruit = id("apple");
    let jar = id("jar_glass_sealed");
    let bottle = id("bottle_plastic");
    assert_eq!(w.pack_charges(id("aspirin")), Some(7));
    assert_eq!(w.battery(id("light_battery_cell")).unwrap().charges, 17);
    assert_eq!(w.food(fruit).unwrap().freshness, Freshness::Rotten);
    assert_eq!(w.apply(Action::Consume(fruit)), Outcome::MealNeedsConsent);
    assert_eq!(w.elapsed_moves(), 0);
    w.advance_time(40000).unwrap();
    let before = w.contents(jar).unwrap();
    assert_eq!(w.food(jar).unwrap().age_seconds, 25200);
    assert_eq!(w.food(bottle).unwrap().age_seconds, 79600);
    assert_eq!(w.food(bottle).unwrap().freshness, Freshness::GoingBad);
    let mut resumed = make();
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&resumed), bytes(&w));
    assert_eq!(
        resumed.apply(Action::Pour {
            from: jar,
            to: bottle
        }),
        Outcome::Poured(before.kind)
    );
    let after = (resumed.elapsed_moves() - 40000) / 100;
    assert_eq!(resumed.food(bottle).unwrap().age_seconds, 52400 + after);
    assert_eq!(resumed.food(jar).unwrap().age_seconds, 25200 + after);
    assert_eq!(resumed.contents(jar).unwrap().id, before.id);
    assert_eq!(
        resumed.item_id(resumed.instance(jar).unwrap().kind),
        "jar_glass"
    );
    assert_eq!(resumed.remaining_charges(jar, before.kind), 1);
    assert_eq!(
        resumed.count(data().item_kind("jar_glass_sealed").unwrap()),
        0
    );
    assert_eq!(resumed.count(data().item_kind("jar_glass").unwrap()), 1);
    let mut reloaded = make();
    reloaded
        .restore_snapshot(&resumed.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&reloaded), bytes(&resumed));
}

/// BN can give fresh food a head start. Reload while the bonus is still
/// active, then cross zero and mix one sealed serving with older milk.
#[test]
fn native_inventory_keeps_negative_rot_through_reload_and_pouring() {
    use crt_core::{Action, Freshness, Outcome};
    let mut source = fixture();
    source["player"]["worn"] = json!([{"typeid":"backpack"}]);
    source["player"]["inv"] = json!([
        {"typeid":"apple","rot":-12},
        {"typeid":"jar_glass_sealed","contents":{"items":[{"typeid":"milk","charges":2,"rot":-40}]}},
        {"typeid":"bottle_plastic","contents":{"items":[{"typeid":"milk","charges":1,"rot":80}]}}
    ]);
    let save = BnSave::parse(&encoded(source), data()).unwrap();
    let save: BnSave = serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap();
    // A plain profession has no BN clock to restore.
    let mut profile = save.profile().clone();
    profile.items.retain(|it| it.id == "apple");
    assert!(fresh().equip_profile(&profile).is_err());
    profile.items[0].rot_seconds = None;
    fresh().equip_profile(&profile).unwrap();
    let make = || {
        let mut w = fresh();
        w.import_bn_save(&save).unwrap();
        w
    };
    let mut w = make();
    let id = |name: &str| {
        w.instances()
            .find(|it| w.item_id(it.kind) == name)
            .unwrap()
            .id
    };
    let fruit = id("apple");
    let jar = id("jar_glass_sealed");
    let bottle = id("bottle_plastic");
    let apple = w.food(fruit).unwrap();
    assert_eq!(apple.freshness, Freshness::Fresh);
    assert_eq!(
        apple.remaining_seconds(),
        Some(apple.stats.spoils_seconds + 12)
    );
    w.advance_time(800).unwrap();
    let mut resumed = make();
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&resumed), bytes(&w));
    resumed.advance_time(600).unwrap();
    assert_eq!(resumed.food(fruit).unwrap().age_seconds, 2);
    let milk = resumed.contents(jar).unwrap().kind;
    assert_eq!(
        resumed.apply(Action::Pour {
            from: jar,
            to: bottle
        }),
        Outcome::Poured(milk)
    );
    let after = (resumed.elapsed_moves() - 1400) / 100;
    assert_eq!(
        resumed.food(bottle).unwrap().age_seconds,
        (80 + 14 - 40) / 2 + after
    );
    let mut copy = make();
    copy.restore_snapshot(&resumed.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&copy), bytes(&resumed));
    copy.advance_time(4_000).unwrap();
    assert_eq!(copy.food(jar).unwrap().age_seconds, after);
}

/// Dirty gear and broken rot values are refused; tainted food is covered by
/// bn_world/native_taint.rs. Old campaigns retain their seal semantics.
#[test]
fn native_inventory_hazards_and_legacy_seals_are_checked() {
    use crt_core::{Action, Outcome};
    for item in [
        json!({"typeid":"bandages","charges":3,"item_tags":["DIRTY"]}),
        json!({"typeid":"chem_hydrogen_peroxide","charges":3,"item_tags":["HIDDEN_POISON"]}),
        json!({"typeid":"apple","rot":-2147483649_i64}),
        json!({"typeid":"apple","rot":2147483648_u64}),
    ] {
        let mut source = fixture();
        source["player"]["inv"] = json!([item]);
        assert!(BnSave::parse(&encoded(source), data()).is_err(), "{item}");
    }
    let mut dirty_liquid = fixture();
    dirty_liquid["player"]["inv"] =
        json!([{"typeid":"chem_hydrogen_peroxide","charges":3,"item_tags":["DIRTY"]}]);
    let parsed_liquid = BnSave::parse(&encoded(dirty_liquid), data()).unwrap();
    assert!(parsed_liquid
        .warnings()
        .iter()
        .any(|w| w.contains("non-food contamination")));
    let mut raw = fixture();
    raw["player"]["inv"] =
        json!([{"typeid":"can_drink","contents":{"items":[{"typeid":"colamdew","charges":1}]}}]);
    let parsed = BnSave::parse(&encoded(raw), data()).unwrap();
    for native in [false, true] {
        let mut saved = serde_json::to_value(&parsed).unwrap();
        if !native {
            older::rewind(&mut saved, "0.68.0");
        }
        let save: BnSave = serde_json::from_value(saved).unwrap();
        let mut w = fresh();
        w.import_bn_save(&save).unwrap();
        let can = w
            .instances()
            .find(|it| w.item_id(it.kind) == "can_drink")
            .unwrap()
            .id;
        let soda = w.contents(can).unwrap();
        assert_eq!(
            w.apply(Action::ConsumeAnyway(can)),
            Outcome::Consumed(soda.kind)
        );
        assert_eq!(
            w.item_id(w.instance(can).unwrap().kind),
            if native {
                "can_drink_unsealed"
            } else {
                "can_drink"
            }
        );
        let mut resumed = fresh();
        resumed.import_bn_save(&save).unwrap();
        resumed
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(bytes(&resumed), bytes(&w));
    }
}

/// The opened form of an aluminum can can hold its existing drink but
/// cannot be refilled. Empty factory containers migrate just as in BN.
#[test]
fn native_inventory_opened_can_keeps_its_last_serving() {
    let mut source = fixture();
    source["player"]["inv"] = json!([
        {"typeid":"can_drink_unsealed","contents":{"items":[{"typeid":"milk","charges":1,"rot":6543}]}},
        {"typeid":"jar_glass_sealed"}
    ]);
    let save = BnSave::parse(&encoded(source), data()).unwrap();
    let mut w = fresh();
    w.import_bn_save(&save).unwrap();
    let can = w
        .instances()
        .find(|it| w.item_id(it.kind) == "can_drink_unsealed")
        .unwrap()
        .id;
    let opened = w.contents(can).unwrap();
    assert_eq!(w.food(can).unwrap().age_seconds, 6543);
    assert!(!w.food(can).unwrap().preserved);
    assert_eq!(w.remaining_charges(can, opened.kind), 0);
    assert!(w.instances().any(|it| w.item_id(it.kind) == "jar_glass"));
    let mut restored = fresh();
    restored.import_bn_save(&save).unwrap();
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&restored), bytes(&w));
}

/// Negative timestamps are allowed only for native, perishable contents
/// and must fit BN's rot clock. Test the source and live checkpoint paths.
#[test]
fn native_inventory_rejects_impossible_clocks_atomically() {
    let mut input = fixture();
    input["player"]["inv"] =
        json!([{"typeid":"apple","rot":1312},{"typeid":"aspirin","charges":7}]);
    let save = BnSave::parse(&encoded(input), data()).unwrap();
    let mut w = fresh();
    w.import_bn_save(&save).unwrap();
    let initial = bytes(&w);
    assert!(!std::str::from_utf8(&initial)
        .unwrap()
        .contains("freshness_bonus_moves"));
    for (kind, age, bonus) in [
        ("apple", 1_i64, 0_i64),
        ("apple", -214748364800, 0),
        ("aspirin", -100, 0),
        ("apple", 0, -1),
        ("apple", 0, 214748364801),
        ("apple", -100, 100),
        ("aspirin", 0, 100),
    ] {
        let mut bad: Value = serde_json::from_slice(&initial).unwrap();
        let obj = bad["inventory"]["carried"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .map(|row| &mut row["object"])
            .find(|obj| obj["kind"] == kind)
            .unwrap();
        obj["born_at"] = json!(age);
        obj["freshness_bonus_moves"] = json!(bonus);
        assert!(w
            .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(bytes(&w), initial);
    }
    let mut legacy = serde_json::to_value(&save).unwrap();
    older::rewind(&mut legacy, "0.68.0");
    assert!(serde_json::from_value::<BnSave>(legacy)
        .unwrap()
        .validate()
        .is_err());
    let mut forged = serde_json::to_value(&save).unwrap();
    let med = forged["profile"]["items"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|it| it["id"] == "aspirin")
        .unwrap();
    med["rot_seconds"] = json!(10);
    let mut empty = fresh();
    let before = bytes(&empty);
    assert!(empty
        .import_bn_save(&serde_json::from_value(forged).unwrap())
        .is_err());
    assert_eq!(before, bytes(&empty));
}

/// BN omits the charge field when an integral tool is dry. A fresh
/// catalog tool would have 500 units. Check both saved balances, reject a
/// timer on an unlit grenade and keep a filled medicine jar sealed around its
/// contents. A lit grenade is accepted, with a note about its fuse.
#[test]
fn native_inventory_empty_tools_never_refill_during_import() {
    let mut source = fixture();
    source["player"]["worn"] = json!([{"typeid":"backpack"}]);
    source["player"]["inv"] = json!([{"typeid":"soldering_ethanol"},{"typeid":"soldering_ethanol","charges":31},
        {"typeid":"jar_glass_sealed","contents":{"items":[{"typeid":"aspirin","charges":7}]}},
        {"typeid":"grenade"}]);
    let save = BnSave::parse(&encoded(source.clone()), data()).unwrap();
    let mut w = fresh();
    w.import_bn_save(&save).unwrap();
    let balances = |w: &World| {
        w.instances()
            .filter(|it| w.item_id(it.kind) == "soldering_ethanol")
            .map(|it| w.tool_charges(it.id).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(balances(&w), vec![0, 31]);
    let jar = w
        .instances()
        .find(|it| w.item_id(it.kind) == "jar_glass_sealed")
        .unwrap();
    let inside: Vec<_> = w.nested(jar.id).map(|it| w.item_id(it.kind)).collect();
    assert_eq!(inside, ["aspirin"]);
    assert!(!w.instances().any(|it| w.item_id(it.kind) == "aspirin"));
    // An import with the rules of an earlier release places the medicine
    // beside the jar.
    let mut earlier = serde_json::to_value(&save).unwrap();
    older::rewind(&mut earlier, "0.209.0");
    let mut apart = fresh();
    apart
        .import_bn_save(&serde_json::from_value(earlier).unwrap())
        .unwrap();
    let med = apart
        .instances()
        .find(|it| apart.item_id(it.kind) == "aspirin")
        .unwrap();
    assert_eq!(apart.pack_charges(med.id), Some(7));
    let mut copy = fresh();
    copy.import_bn_save(&save).unwrap();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(balances(&copy), vec![0, 31]);
    source["player"]["inv"] = json!([{"typeid":"grenade_act","active":true,"charges":3}]);
    let lit = BnSave::parse(&encoded(source.clone()), data()).unwrap();
    assert!(lit.warnings().iter().any(|s| s.contains("remaining fuse")));
    for unsafe_item in [
        json!({"typeid":"grenade_act","item_counter":3}),
        json!({"typeid":"bottle_plastic","item_tags":["DIRTY"],"contents":{"items":[{"typeid":"water_clean","charges":1}]}}),
    ] {
        source["player"]["inv"] = json!([unsafe_item]);
        assert!(
            BnSave::parse(&encoded(source.clone()), data()).is_err(),
            "{unsafe_item}"
        );
    }
}

/// Import a real preserving jar and a bottle with different amounts of
/// prior rot. A partial-second save before opening must keep the sealed age
/// fixed, then mix it with the exposed milk at the actual ambient rate.
#[test]
fn native_temperature_applies_only_after_unsealing_and_preserves_imported_rot() {
    use crt_core::{Action, Outcome};
    let mut source = fixture();
    source["player"]["worn"] = json!([{"typeid":"backpack"}]);
    source["player"]["inv"] = json!([
        {"typeid":"jar_glass_sealed","contents":{"items":[{"typeid":"milk","charges":2,"rot":25200}]}},
        {"typeid":"bottle_plastic","contents":{"items":[{"typeid":"milk","charges":1,"rot":79200}]}},
        {"typeid":"apple","rot":-600}
    ]);
    let save = BnSave::parse(&encoded(source), data()).unwrap();
    let make = || {
        let mut w = fresh();
        w.import_bn_save(&save).unwrap();
        w.enable_environment(save.calendar(), 42).unwrap();
        w.enable_food_temperature().unwrap();
        w
    };
    let mut game = make();
    let id = |name: &str| {
        game.instances()
            .find(|it| game.item_id(it.kind) == name)
            .unwrap()
            .id
    };
    let jar = id("jar_glass_sealed");
    let bottle = id("bottle_plastic");
    let apple = id("apple");
    let child = game.contents(jar).unwrap();
    let rate = u64::from(game.food(bottle).unwrap().temperature.unwrap().rot_per_hour);
    assert_ne!(rate, 3600);
    let before = game.food(jar).unwrap();
    assert!(before.preserved);
    assert_eq!(before.temperature.unwrap().rot_per_hour, 0);
    assert_eq!(before.remaining_seconds(), None);
    game.advance_time(5117).unwrap();
    assert_eq!(game.food(jar), Some(before));
    let fruit = game.food(apple).unwrap();
    assert_eq!(fruit.freshness, crt_core::Freshness::Fresh);
    assert_eq!(
        fruit.remaining_seconds(),
        ((fruit.stats.spoils_seconds + 600 - 5117 * rate / 360000) * 3600).checked_div(rate)
    );
    assert_eq!(
        game.food(bottle).unwrap().age_seconds,
        79200 + 5117 * rate / 360000
    );
    let mut resumed = make();
    resumed
        .restore_snapshot(&game.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    for w in [&mut game, &mut resumed] {
        assert_eq!(
            w.apply(Action::Pour {
                from: jar,
                to: bottle
            }),
            Outcome::Poured(child.kind)
        );
        let after = w.elapsed_moves() - 5117;
        assert_eq!(w.item_id(w.instance(jar).unwrap().kind), "jar_glass");
        assert_eq!(w.contents(jar).unwrap().id, child.id);
        assert!(!w.food(jar).unwrap().preserved);
        assert_eq!(
            w.food(jar).unwrap().age_seconds,
            25200 + after * rate / 360000
        );
        assert_eq!(
            w.food(bottle).unwrap().age_seconds,
            52200 + (5117 + 2 * after) * rate / 720000
        );
    }
    assert_eq!(bytes(&game), bytes(&resumed));
    let mut copy = make();
    copy.restore_snapshot(&game.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&game), bytes(&copy));
}

fn afflicted() -> Value {
    let mut raw = fixture();
    raw["player"]["effects"] = json!({
        "webbed":{"12":{"eff_type":"webbed","bp":"num_bp","duration":1,"intensity":2}},
        "blind":{"2":{"eff_type":"blind","bp":"eyes","duration":2,"intensity":1,"start_turn":5}},
        "invisibility":{"12":{"eff_type":"invisibility","bp":12,"duration":3,"intensity":1}},
        "fungus":{"12":{"eff_type":"fungus","bp":"num_bp","duration":123,"intensity":3}},
        "corroding":{
            "6":{"eff_type":"corroding","bp":"hand_l","duration":9,"intensity":2},
            "11":{"eff_type":"corroding","bp":11,"duration":30,"intensity":5}
        }
    });
    raw
}

/// Sight timers must retain fractional turns after restoring. A web and
/// infection persist, while the left hand and right foot corrode separately.
#[test]
fn imported_effects_keep_distinct_clocks_across_a_snapshot() {
    use crt_core::{FieldKind, ThermalPart};
    let source = BnSave::parse(&encoded(afflicted()), data()).unwrap();
    assert!(source.includes_imported_effects());
    assert!(source.has_fungal_duration());
    assert!(source
        .warnings()
        .iter()
        .any(|s| s.starts_with("Corrosion intensity")));
    assert!(!source
        .warnings()
        .iter()
        .any(|s| s.starts_with("Fungal infection")));
    assert!(!source
        .warnings()
        .iter()
        .any(|s| s.contains("temporary effects")));
    let start = || {
        let mut w = fresh();
        w.import_bn_save(&source).unwrap();
        w.enable_environment(source.calendar(), 9).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.add_field(w.player(), FieldKind::Web, 2).unwrap();
        w.enable_web_fields().unwrap();
        w.enable_senses(source.calendar()).unwrap();
        w
    };
    let mut w = start();
    assert_eq!(w.webbed(), 3);
    assert_eq!(w.field_at(w.player(), FieldKind::Web), 0);
    assert_eq!(w.exposure().unwrap().fungal_penalty, 10);
    assert_eq!(w.corrosion_seconds(ThermalPart::HandL), 9);
    assert_eq!(w.corrosion_seconds(ThermalPart::ArmL), 0);
    let beyond = Point { x: 3, y: 0 };
    assert!(!w.can_see(beyond));
    assert!(w.remembered(beyond).is_none());
    w.advance_time(199).unwrap();
    assert_eq!(w.native_blind_moves(), 1);
    assert_eq!(w.native_invisible_moves(), 101);
    let mut restored = start();
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&restored), bytes(&w));
    restored.advance_time(1).unwrap();
    assert!(restored.can_see(beyond));
    assert!(restored.remembered(beyond).is_some());
    assert_eq!(restored.native_invisible_moves(), 100);
    restored.advance_time(700).unwrap();
    assert_eq!(restored.native_invisible_moves(), 0);
    assert_eq!(restored.webbed(), 3);
    assert_eq!(restored.corrosion_seconds(ThermalPart::HandL), 0);
    assert_eq!(restored.corrosion_seconds(ThermalPart::FootR), 21);
    assert_eq!(restored.exposure().unwrap().fungal_penalty, 10);
    let mut wrong = serde_json::to_value(restored.snapshot().unwrap()).unwrap();
    assert_eq!(wrong["imported_effects"]["fungus"], 3);
    assert_eq!(wrong["imported_effects"]["fungus_seconds"], 123);
    wrong["imported_effects"]["shared"]["blind"] = json!(1);
    let wrong = serde_json::from_value(wrong).unwrap();
    assert!(start()
        .restore_snapshot(&wrong, |_| unreachable!())
        .is_err());
}

/// Validate both native records and the normalized checkpoint. An expired
/// effect is harmless, while permanent blindness, which has no behaviour, must
/// be kept and reported.
#[test]
fn imported_effects_validate_clocks_intensities_and_body_parts() {
    for (key, value) in [
        ("/webbed/12/intensity", json!(4)),
        ("/webbed/12/duration", json!(-1)),
        ("/blind/2/intensity", json!(2)),
        ("/blind/2/duration", json!(1801)),
        ("/invisibility/12/intensity", json!(0)),
        ("/invisibility/12/duration", json!(2147483648_u32)),
        ("/fungus/12/intensity", json!(4)),
        ("/corroding/6/intensity", json!(6)),
        ("/corroding/11/duration", json!(31)),
    ] {
        let mut raw = afflicted();
        *raw["player"]["effects"].pointer_mut(key).unwrap() = value;
        assert!(BnSave::parse(&encoded(raw), data()).is_err(), "{key}");
    }
    let mut raw = afflicted();
    raw["player"]["effects"]["blind"]["12"] = json!({
        "eff_type":"blind","bp":"num_bp","duration":1,"intensity":1
    });
    assert!(BnSave::parse(&encoded(raw.clone()), data()).is_err());
    raw["player"]["effects"]["blind"]["12"]["duration"] = json!(0);
    raw["player"]["effects"]["blind"]["2"]["permanent"] = json!(true);
    raw["player"]["effects"]["webbed"]["12"]["permanent"] = json!(true);
    let save = BnSave::parse(&format!("# version 29\n{raw}"), data()).unwrap();
    let mut w = fresh();
    w.import_bn_save(&save).unwrap();
    assert_eq!(w.native_blind_moves(), 0);
    assert!(save
        .warnings()
        .contains("Some effects are kept without their behaviour."));
    assert!(w
        .dormant_effects()
        .any(|e| e.id == "blind" && e.remaining_seconds.is_none()));
    let normalized = serde_json::to_value(save).unwrap();
    for (key, value) in [
        ("/shared/webbed", json!(4)),
        ("/shared/blind", json!(1801)),
        ("/fungus", json!(4)),
        ("/invisible", json!(u32::MAX)),
        ("/corrosion/6", json!(1)),
        ("/corrosion/10", json!(31)),
    ] {
        let mut raw = normalized.clone();
        *raw["actors"]["effects"].pointer_mut(key).unwrap() = value;
        let invalid: BnSave = serde_json::from_value(raw).unwrap();
        let mut target = fresh();
        let before = bytes(&target);
        assert!(target.import_bn_save(&invalid).is_err(), "{key}");
        assert_eq!(bytes(&target), before);
    }
}

fn glove_owner(worn: &[&str]) -> Value {
    let mut raw = fixture();
    raw["player"]["worn"] = worn.iter().map(|id| json!({"typeid": id})).collect();
    raw["player"]["inv"] = json!([]);
    raw
}

/// As in the client, weather is ready when the survivor dresses, but
/// extremity gear only gets its thermal stats after the BN import.
fn with_gloves(save: &BnSave) -> World<'static> {
    let mut w = fresh();
    w.enable_wave(save.wave().unwrap()).unwrap();
    w.enable_environment(save.calendar(), 42).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_thermoregulation().unwrap();
    w
}

fn resume_gloves(save: &BnSave, w: &World) -> World<'static> {
    let mut restored = with_gloves(save);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&restored), bytes(w));
    restored
}

/// BN wears liners under tactical gloves. Restore both physical items,
/// change their order, then take the outer pair off and put it back on.
#[test]
fn imported_gloves_keep_both_layers_after_dressing_and_resume() {
    use crt_core::{Action, Outcome, Side};
    let raw = glove_owner(&["gloves_liner", "gloves_tactical", "backpack"]);
    let save = BnSave::parse(&encoded(raw), data()).unwrap();
    let w = with_gloves(&save);
    let find = |name| {
        w.worn_armor_ids()
            .find(|&id| w.item_id(w.instance(id).unwrap().kind) == name)
            .unwrap()
    };
    let liner = find("gloves_liner");
    let outer = find("gloves_tactical");
    let mut w = resume_gloves(&save, &w);
    let burden = w.hand_encumbrance(Side::Left);
    assert_eq!(w.gloves_instance(), Some(outer));
    assert!(w.move_armor(liner, true));
    let mut w = resume_gloves(&save, &w);
    assert_eq!(w.gloves_instance(), Some(liner));
    let item = w.instance(liner).unwrap().kind;
    assert_eq!(
        w.apply(Action::ToggleInstance(liner)),
        Outcome::Removed(item)
    );
    let mut w = resume_gloves(&save, &w);
    assert_eq!(w.gloves_instance(), Some(outer));
    assert!(w.hand_encumbrance(Side::Left) < burden);
    assert_eq!(w.apply(Action::ToggleInstance(liner)), Outcome::Worn(item));
    let w = resume_gloves(&save, &w);
    assert_eq!(w.gloves_instance(), Some(outer));
    assert_eq!(w.hand_encumbrance(Side::Left), burden);
    assert!(w.instance(liner).unwrap().equipped);
}

/// A single glove pair before boots must keep its place on reload. A
/// repeated physical id or a forged layer order must still fail to load.
#[test]
fn imported_gloves_before_boots_preserve_and_validate_worn_ids() {
    let raw = glove_owner(&["gloves_tactical", "boots_combat", "webbing_belt"]);
    let save = BnSave::parse(&encoded(raw), data()).unwrap();
    let w = with_gloves(&save);
    let w = resume_gloves(&save, &w);
    let glove = w.gloves_instance().unwrap();
    assert_eq!(w.worn_armor_ids().next(), Some(glove));
    for (field, value) in [
        ("worn", json!([glove, glove])),
        ("layer_order", json!([glove, glove])),
        ("shield_side", json!(crt_core::Side::Left)),
    ] {
        let mut invalid = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        invalid["inventory"][field] = value;
        let invalid = serde_json::from_value(invalid).unwrap();
        assert!(with_gloves(&save)
            .restore_snapshot(&invalid, |_| unreachable!())
            .is_err());
    }
}

/// What: a new game and an import layer gloves, waves 3 to 6 layer
/// gloves only in imports, and wave 1 keeps the single glove slot everywhere.
/// Why: issue #150 enabled layered gloves for new games at `ITEMS_LAYERED_GLOVES`
/// without altering released non-imports or older saves. How: dress a fencing
/// gauntlet, leather gloves and wooden shield across imported and local worlds
/// at current, `0.213.0`, `0.210.0` and `0.208.0` waves, and check worn counts and
/// preferred shield side.
#[test]
fn imported_gloves_keep_the_legacy_slot_outside_current_imports() {
    use crt_core::Side;
    let raw = glove_owner(&[
        "gauntlet_fencing_l",
        "gloves_leather",
        "shield_wooden",
        "backpack",
    ]);
    let old = before_last_turns(raw.clone());
    let current = BnSave::parse(&encoded(raw), data()).unwrap();
    let mut wave3_raw = serde_json::to_value(&current).unwrap();
    older::rewind(&mut wave3_raw, "0.210.0");
    let wave3_import: BnSave = serde_json::from_value(wave3_raw).unwrap();
    let mut local_current = fresh();
    local_current.enable_wave(Wave::CURRENT).unwrap();
    local_current.equip_profile(current.profile()).unwrap();
    for w in [
        resume_gloves(&current, &with_gloves(&current)),
        resume_gloves(&wave3_import, &with_gloves(&wave3_import)),
        local_current,
    ] {
        assert_eq!(w.worn_armor_ids().count(), 4);
        assert_eq!(w.shield_side(), Some(Side::Right));
    }
    let released = |release| {
        let mut w = fresh();
        w.enable_wave(Wave::of_release(release).unwrap()).unwrap();
        w.equip_profile(current.profile()).unwrap();
        w
    };
    for w in [
        released("0.210.0"),
        released("0.213.0"),
        resume_gloves(&old, &with_gloves(&old)),
    ] {
        let glove = w.gloves_instance().unwrap();
        assert_eq!(
            w.item_id(w.instance(glove).unwrap().kind),
            "gauntlet_fencing_l"
        );
        assert_eq!(w.worn_armor_ids().count(), 3);
    }
}

fn shield_owner() -> Value {
    let mut raw = fixture();
    let p = &mut raw["player"];
    p["worn"] = json!([
        {"typeid":"shield_riot","damaged":2000,"item_vars":{"lateral":"2"}},
        {"typeid":"backpack"}
    ]);
    p["weapon"] = json!({"typeid":"greatclub_wood"});
    p["inv"] = json!([{"typeid":"shield_riot"}]);
    raw
}

/// A worn shield keeps the saved arm and damage. An incompatible weapon
/// stays in the pack, and changing sides must survive a later restore.
#[test]
fn imported_shield_follows_the_worn_copy_and_keeps_both_hands_consistent() {
    use crt_core::{Action, Outcome, Side};
    let save = BnSave::parse(&encoded(shield_owner()), data()).unwrap();
    let start = || {
        let mut w = fresh();
        w.prepare_shields().unwrap();
        w.import_bn_save(&save).unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_weapon_attacks().unwrap();
        w.enable_martial_arts(0, &[]).unwrap();
        w.enable_martial_techniques().unwrap();
        w.enable_martial_selection().unwrap();
        w.enable_equipment_blocks().unwrap();
        w
    };
    let mut w = start();
    let shield = w.shield_instance().unwrap();
    let spare = w
        .instances()
        .find(|it| w.item_id(it.kind) == "shield_riot" && it.id != shield)
        .unwrap()
        .id;
    let club = w
        .instances()
        .find(|it| w.item_id(it.kind) == "greatclub_wood")
        .unwrap()
        .id;
    assert_eq!(w.shield_side(), Some(Side::Right));
    assert_eq!(w.blocking_instance(), Some(shield));
    assert_eq!(w.armor_damage(shield), Some(2));
    assert_eq!(w.armor_damage(spare), Some(0));
    assert!(!w.instance(spare).unwrap().equipped);
    assert_eq!(w.instance(club).unwrap().position, None);
    assert!(w.is_two_handed(club));
    assert_eq!(w.weapon_instance(), None);
    assert_eq!(w.apply(Action::ToggleInstance(club)), Outcome::HandsBusy);
    assert_eq!(w.elapsed_moves(), 0);
    assert_eq!(w.shield_instance(), Some(shield));
    assert_eq!(
        w.apply(Action::SetShieldSide(shield, Side::Left)),
        Outcome::ShieldSide(Side::Left)
    );
    let mut other = start();
    other
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(other.shield_side(), Some(Side::Left));
    assert_eq!(bytes(&other), bytes(&w));
    assert_eq!(start().shield_side(), Some(Side::Right));
}

/// BN stores a string enum in item_vars. Preserve a left assignment,
/// default an unspecified side, and reject malformed or misplaced sides.
#[test]
fn imported_shield_validates_native_and_saved_sides() {
    use crt_core::Side;
    for (vars, side) in [
        (json!({"lateral":"1"}), Some(Side::Left)),
        (json!({"lateral":"2"}), Some(Side::Right)),
        (json!({"lateral":"0"}), None),
        (json!({"note":"unrelated"}), None),
    ] {
        let mut source = shield_owner();
        source["player"]["worn"][0]["item_vars"] = vars;
        let save = BnSave::parse(&format!("# version 29\n{source}"), data()).unwrap();
        assert_eq!(save.profile().items[0].shield_side, side);
        let mut w = fresh();
        w.prepare_shields().unwrap();
        w.import_bn_save(&save).unwrap();
        assert_eq!(w.shield_side(), Some(side.unwrap_or(Side::Left)));
    }
    let mut source = shield_owner();
    source["player"]["worn"][0]
        .as_object_mut()
        .unwrap()
        .remove("item_vars");
    let legacy = BnSave::parse(&encoded(source), data()).unwrap();
    let normalized = serde_json::to_value(legacy).unwrap();
    assert!(normalized["profile"]["items"][0]
        .get("shield_side")
        .is_none());
    assert_eq!(
        serde_json::to_value(serde_json::from_value::<BnSave>(normalized.clone()).unwrap())
            .unwrap(),
        normalized
    );
    for bad in [
        json!("3"),
        json!("-1"),
        json!("right"),
        json!(2),
        json!(true),
        Value::Null,
    ] {
        let mut source = shield_owner();
        source["player"]["worn"][0]["item_vars"]["lateral"] = bad.clone();
        assert!(BnSave::parse(&encoded(source), data()).is_err(), "{bad}");
    }
    for index in [1, 2, 3] {
        let mut forged = normalized.clone();
        forged["profile"]["items"][index]["shield_side"] = json!("right");
        let invalid: BnSave = serde_json::from_value(forged).unwrap();
        let mut w = fresh();
        w.prepare_shields().unwrap();
        assert!(w.import_bn_save(&invalid).is_err(), "{index}");
        assert!(w.instances().next().is_none());
    }
}

/// The original armor catalog already contains both wooden shields. Import
/// their saved arms and distinguish the targe that allows a two-handed club.
#[test]
fn wooden_shields_import_their_side_and_hand_restrictions() {
    use crt_core::Side;
    for (name, allows_club) in [("shield_wooden", false), ("shield_targe_wooden", true)] {
        let mut raw = shield_owner();
        raw["player"]["worn"][0]["typeid"] = json!(name);
        let save = BnSave::parse(&encoded(raw.clone()), data()).unwrap();
        assert_eq!(
            save.profile().items[0].shield_side,
            Some(Side::Right),
            "{name}"
        );
        let mut w = fresh();
        w.prepare_shields().unwrap();
        w.import_bn_save(&save).unwrap();
        let shield = w.shield_instance().unwrap();
        assert_eq!(w.item_id(w.instance(shield).unwrap().kind), name);
        assert_eq!(w.shield_side(), Some(Side::Right));
        assert_eq!(w.armor_damage(shield), Some(2));
        let club = w
            .instances()
            .find(|it| w.item_id(it.kind) == "greatclub_wood")
            .unwrap();
        assert_eq!(club.position, None);
        assert_eq!(
            w.weapon_instance(),
            allows_club.then_some(club.id),
            "{name}"
        );

        raw["player"]["worn"][0]["item_vars"]["lateral"] = json!("3");
        assert!(BnSave::parse(&encoded(raw), data()).is_err(), "{name}");
    }
}

#[path = "bn_save/body_state.rs"]
mod body_state;

#[path = "bn_save/disease.rs"]
mod disease;

/// A battered fist weapon has a physical weight but no volume in the source
/// JSON. Restore the saved hand and wear only after new rules are prepared.
#[test]
fn martial_conditions_import_worn_brass_knuckles() {
    let mut source = fixture();
    source["player"]["weapon"] = json!({"typeid":"knuckle_brass","damage":1000});
    let save = BnSave::parse(&encoded(source), data()).unwrap();
    let mut w = fresh();
    w.prepare_fist_weapons().unwrap();
    w.import_bn_save(&save).unwrap();
    let id = w.weapon_instance().unwrap();
    assert_eq!(w.item_id(w.weapon().unwrap()), "knuckle_brass");
    assert_eq!(w.weapon_condition(id).unwrap().level, 1);
    assert!(w.snapshot().is_err());
}

#[path = "bn_save/modifiers.rs"]
mod modifiers;

#[path = "bn_save/parasites.rs"]
mod parasites;

#[path = "bn_save/fungal_patients.rs"]
mod fungal_patients;

#[path = "bn_save/spore_routes.rs"]
mod spore_routes;

/// What: an imported game counts days_since_cataclysm from BN's
/// `calendar_start`, as calendar::start_of_cataclysm does. Why: the calendar of
/// an import begins on the day of the save, far from the cataclysm. How: a
/// save 40 days and a bit after its cataclysm, which itself came 60 days after
/// turn zero.
#[test]
fn an_import_counts_days_from_the_start_of_its_cataclysm() {
    const DAY: u32 = 86_400;
    let mut raw = fixture();
    raw["turn"] = json!(100 * DAY + 5000);
    raw["calendar_start"] = json!(60 * DAY);
    let save = BnSave::parse(&encoded(raw), data()).unwrap();
    let mut world = fresh();
    world.import_bn_save(&save).unwrap();
    world.enable_senses(save.calendar()).unwrap();
    assert_eq!(world.days_since_cataclysm(), Some(40));
}
