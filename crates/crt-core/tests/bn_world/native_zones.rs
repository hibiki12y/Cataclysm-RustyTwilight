//! The zones of `<player>.zones.json`. Every value comes from BN: the test
//! tests/rusty_twilight/ui_zones_test.cpp made these zones there and wrote
//! down the answers. BN's survivor stood at 2408,2408 and ours stands at
//! -7,-7, so all squares move by the same distance.
use super::*;
use crt_core::{
    BlueprintLayout, LootItem, LootZone, MapSpec, ZoneOptions, ZoneSearch, ZoneSquare,
    YOUR_FOLLOWERS,
};
use std::collections::BTreeSet;

const FILE: &str = "test.zones.json";
const SHIFT: i32 = -7 - 2408;

/// The record that BN writes, with the options at the same level.
fn zone(name: &str, kind: &str, [x, y, right, bottom]: [i32; 4], options: Value) -> Value {
    let [x, y, right, bottom] = [x, y, right, bottom].map(|n| n + SHIFT);
    let mut row = json!({
        "name":name,"type":kind,"faction":"your_followers","invert":false,"enabled":true,
        "is_vehicle":false,"dimension":"","start":[x,y,0],"end":[right,bottom,0]
    });
    let fields = row.as_object_mut().unwrap();
    fields.extend(options.as_object().unwrap().clone());
    row
}

fn stored() -> Vec<Value> {
    let none = || json!({});
    vec![
        zone("Kitchen", "LOOT_FOOD", [2405, 2405, 2406, 2406], none()),
        zone("Cellar", "LOOT_PFOOD", [2405, 2407, 2405, 2407], none()),
        zone("Bar", "LOOT_DRINK", [2405, 2408, 2405, 2408], none()),
        zone("Cooler", "LOOT_PDRINK", [2405, 2409, 2405, 2409], none()),
        zone("Woodpile", "LOOT_WOOD", [2405, 2410, 2405, 2410], none()),
        zone(
            "Planks",
            "LOOT_SCRAP_WOOD",
            [2405, 2411, 2405, 2411],
            none(),
        ),
        zone("Morgue", "LOOT_CORPSE", [2411, 2405, 2411, 2405], none()),
        zone(
            "Fruit",
            "LOOT_CUSTOM",
            [2411, 2407, 2411, 2408],
            json!({"mark":"apple"}),
        ),
        zone(
            "Rocks",
            "LOOT_CUSTOM",
            [2411, 2408, 2411, 2409],
            json!({"mark":"rock"}),
        ),
        zone(
            "Field",
            "FARM_PLOT",
            [2409, 2410, 2410, 2411],
            json!({"mark":"wheat","seed":"seed_wheat"}),
        ),
        zone(
            "Bench",
            "CONSTRUCTION_BLUEPRINT",
            [2406, 2409, 2408, 2411],
            json!({"mark":"f_chair","group":"build_chair","index":"constr_chair",
                "layout":"rectangle_border"}),
        ),
        zone(
            "Shed",
            "LOOT_CATEGORIES",
            [2411, 2411, 2411, 2411],
            json!({"categories":["LOOT_WORKSHOP_TOOLS","LOOT_SEEDS"]}),
        ),
        zone("Dump", "LOOT_DUMP", [2408, 2405, 2408, 2405], none()),
        zone(
            "Store",
            "LOOT_FOOD",
            [2409, 2405, 2409, 2405],
            json!({"faction":"free_merchants"}),
        ),
    ]
}

/// The items of the BN test. A liquid lies in a bottle here, because CRT has
/// no loose liquids. The bottle does not keep it fresh. The import takes solid
/// food out of a can, so a sealed can of juice stands for BN's canned beans.
fn goods() -> Value {
    json!([
        {"typeid":"apple","charges":1},
        {"typeid":"bottle_plastic","contents":{"items":[{"typeid":"milk","charges":1}]}},
        {"typeid":"bottle_plastic","contents":{"items":[{"typeid":"cola","charges":1}]}},
        {"typeid":"can_beans","charges":1},
        {"typeid":"can_medium","contents":{"items":[{"typeid":"juice","charges":1}]}},
        {"typeid":"log"},
        {"typeid":"hammer"},
        {"typeid":"seed_wheat","charges":1},
        {"typeid":"rock"},
        {"typeid":"rag"}
    ])
}

fn files(zones: &[Value]) -> Files {
    let files = Files::new();
    edit_native(&files, "test.sav", |save| {
        save["active_monsters"] = json!([]);
    });
    let mut row = map();
    row[0]["items"] = json!([6, 5, goods()]);
    files.map(&row);
    fs::write(files.0.join(FILE), json!(zones).to_string()).unwrap();
    files
}

fn game(zones: &[Value]) -> (BnSave, World<'static>) {
    let save = files(zones).load().unwrap();
    let world = start(&save);
    (save, world)
}

fn square(x: i32, y: i32) -> ZoneSquare {
    let at = [x + SHIFT, y + SHIFT, 0];
    ZoneSquare { map: None, at }
}

fn here() -> ZoneSquare {
    square(2408, 2408)
}

fn named<'w>(world: &'w World, name: &str) -> &'w LootZone {
    let mut zones = world.loot_zones();
    zones.find(|zone| zone.name() == name).expect(name)
}

/// One of the goods, or the vessel that holds it.
fn item(world: &World, kind: &str) -> LootItem {
    let found = world.instances().find(|item| {
        let inside = world.contents(item.id).map(|stack| stack.kind);
        world.item_id(inside.unwrap_or(item.kind)) == kind
    });
    world.loot_item(found.expect(kind).id).unwrap()
}

fn state(world: &World) -> Value {
    serde_json::to_value(world.snapshot().unwrap()).unwrap()
}

/// Read all fourteen zones back. Order, squares, owner, state and options
/// must be those of the file, and only the options of the own kind stay.
#[test]
fn native_zones_keep_their_squares_and_options() {
    let rows = stored();
    let (save, world) = game(&rows);
    assert!(save.warnings().iter().all(|text| !text.contains("zone")));
    let place = |at: &Value| -> [i32; 3] { serde_json::from_value(at.clone()).unwrap() };
    let zones: Vec<_> = world.loot_zones().collect();
    assert_eq!(zones.len(), rows.len());
    for (zone, row) in zones.iter().zip(&rows) {
        assert_eq!(zone.name(), row["name"]);
        assert_eq!(zone.kind(), row["type"]);
        assert_eq!(zone.faction(), row["faction"]);
        assert_eq!(zone.enabled(), row["enabled"]);
        assert_eq!(zone.corners(), [place(&row["start"]), place(&row["end"])]);
        assert_eq!(zone.map(), None);
    }
    let options = |name| named(&world, name).options().clone();
    assert_eq!(options("Kitchen"), ZoneOptions::None);
    assert_eq!(options("Fruit"), ZoneOptions::Filter("apple".into()));
    let plot = ZoneOptions::Plot {
        seed: "seed_wheat".into(),
        mark: "wheat".into(),
    };
    assert_eq!(options("Field"), plot);
    let bench = ZoneOptions::Blueprint {
        group: "build_chair".into(),
        index: "constr_chair".into(),
        mark: "f_chair".into(),
        layout: BlueprintLayout::RectangleBorder,
    };
    assert_eq!(options("Bench"), bench);
    let shed = ["LOOT_WORKSHOP_TOOLS", "LOOT_SEEDS"].map(String::from);
    assert_eq!(options("Shed"), ZoneOptions::Categories(shed.to_vec()));
    let bench = named(&world, "Bench");
    assert!(!bench.contains(&square(2407, 2410)));
    assert_eq!(world.loot_zone_squares(bench).len(), 8);
}

/// Two filters share one square. The question without a kind takes the last
/// zone there, and the question with a kind takes the first, so only the
/// apple may lie on it.
#[test]
fn native_queries_choose_the_same_zones() {
    let (_, world) = game(&stored());
    let shared = square(2411, 2408);
    assert_eq!(world.loot_zone_at(&shared).unwrap().name(), "Rocks");
    let first = world.loot_zone_of("LOOT_CUSTOM", &shared).unwrap();
    assert_eq!(first.name(), "Fruit");
    let from = here();
    let search = ZoneSearch::new(&from);
    let near =
        |kind: &str, goods: &str| world.loot_squares_near(kind, search, Some(&item(&world, goods)));
    let apples = BTreeSet::from([square(2411, 2407), shared.clone()]);
    assert_eq!(near("LOOT_CUSTOM", "apple"), apples);
    assert_eq!(
        near("LOOT_CUSTOM", "rock"),
        BTreeSet::from([square(2411, 2409)])
    );
    // The store belongs to the merchants.
    let kitchen = world.loot_squares_near("LOOT_FOOD", search, None);
    assert_eq!(kitchen.len(), 4);
    let merchants = ZoneSearch {
        faction: "free_merchants",
        ..search
    };
    let store = world.loot_squares_near("LOOT_FOOD", merchants, None);
    assert_eq!(store, BTreeSet::from([square(2409, 2405)]));
    assert!(world.has_loot_zone("LOOT_SEEDS", &square(2411, 2411), YOUR_FOLLOWERS));

    let morgue = |x, z| {
        let mut from = square(2411 - x, 2405);
        from.at[2] = z;
        world.loot_zone_near("LOOT_CORPSE", ZoneSearch::new(&from), None)
    };
    assert!(morgue(10, 0) && !morgue(11, 0) && !morgue(1, 1));
}

/// BN looked for a place for each item five times and switched off some
/// zones in between. The hammer went to a zone in a cart, which CRT does not
/// read yet, so its first answer is the shed. After the last step only the
/// filters, the field and the store were left.
#[test]
fn native_items_find_the_same_kind_of_zone() {
    let (_, mut world) = game(&stored());
    let kept = world.clone();
    let table = [
        ("apple", ["CUSTOM", "CUSTOM", "PFOOD", "FOOD", "DUMP", ""]),
        ("milk", ["PDRINK", "DRINK", "PFOOD", "FOOD", "DUMP", ""]),
        ("cola", ["DRINK", "DRINK", "FOOD", "FOOD", "DUMP", ""]),
        ("can_beans", ["PFOOD", "PFOOD", "PFOOD", "FOOD", "DUMP", ""]),
        ("juice", ["DRINK", "DRINK", "FOOD", "FOOD", "DUMP", ""]),
        ("log", ["WOOD", "SCRAP_WOOD", "DUMP", "DUMP", "DUMP", ""]),
        (
            "hammer",
            [
                "WORKSHOP_TOOLS",
                "WORKSHOP_TOOLS",
                "DUMP",
                "DUMP",
                "DUMP",
                "",
            ],
        ),
        ("seed_wheat", ["SEEDS", "SEEDS", "DUMP", "DUMP", "DUMP", ""]),
        ("rock", ["CUSTOM", "CUSTOM", "DUMP", "DUMP", "DUMP", ""]),
        ("rag", ["DUMP", "DUMP", "DUMP", "DUMP", "DUMP", ""]),
    ];
    let stages: [&[&str]; 6] = [
        &[],
        &["Fruit", "Woodpile", "Morgue", "Cooler"],
        &["Bar", "Planks", "Shed", "Rocks"],
        &["Cellar"],
        &["Kitchen"],
        &["Dump"],
    ];
    for (stage, off) in stages.into_iter().enumerate() {
        for name in off {
            let id = named(&world, name).id();
            world.enable_loot_zone(id, false).unwrap();
        }
        for (kind, expected) in &table {
            let found = world.loot_zone_for(&item(&world, kind), &here());
            let expected = expected[stage];
            let expected = (!expected.is_empty()).then(|| format!("LOOT_{expected}"));
            assert_eq!(found, expected, "{kind} in step {stage}");
        }
    }
    // The search for an item looks at other floors, unlike the plain one.
    let mut above = here();
    above.at[2] = 1;
    let apple = item(&kept, "apple");
    let found = kept.loot_zone_for(&apple, &above);
    assert_eq!(found.as_deref(), Some("LOOT_CUSTOM"));
}

/// A corpse has a zone of its own before its category counts. Kill a zombie
/// beside the survivor and ask for its body.
#[test]
fn native_corpses_belong_to_the_morgue() {
    let files = files(&stored());
    actors(
        &files,
        json!([{"typeid":"mon_zombie","pos_abs":[-8,-6,0],"hp":1,
        "effects":{"bleed":{"12":{"bp":"num_bp","eff_type":"bleed","duration":100,"intensity":3}}}}]),
    );
    let mut world = tactical(&files.load().unwrap());
    for _ in 0..100 {
        if !world.monsters().is_empty() {
            world.advance_time(100).unwrap();
        }
    }
    let body = world.loot_corpse(world.corpses().next().unwrap()).unwrap();
    let place = |world: &World| world.loot_zone_for(&body, &here());
    assert_eq!(place(&world).as_deref(), Some("LOOT_CORPSE"));
    assert!(world.filter_matches("zombie corpse", &body));
    let morgue = named(&world, "Morgue").id();
    world.enable_loot_zone(morgue, false).unwrap();
    assert_eq!(place(&world).as_deref(), Some("LOOT_DUMP"));
}

/// Do in CRT what the BN test did in its zone manager, then compare with the
/// file that BN saved after it.
#[test]
fn edits_leave_the_same_list_as_native_edits() {
    let (save, mut world) = game(&stored());
    let id = |world: &World, name| named(world, name).id();
    let at = |x: i32, y: i32| {
        let local = |n: i32| u16::try_from(n - 2408 + 65).unwrap();
        Point {
            x: local(x),
            y: local(y),
        }
    };
    let kitchen = id(&world, "Kitchen");
    world.rename_loot_zone(kitchen, "Pantry").unwrap();
    let morgue = id(&world, "Morgue");
    world
        .place_loot_zone(morgue, at(2411, 2405), at(2410, 2405))
        .unwrap();
    let rocks = id(&world, "Rocks");
    assert!(world.move_loot_zone(rocks, true).unwrap());
    let field = id(&world, "Field");
    world.retype_loot_zone(field, "NO_AUTO_PICKUP").unwrap();
    let dump = id(&world, "Dump");
    world.remove_loot_zone(dump).unwrap();

    let names: Vec<_> = world.loot_zones().map(LootZone::name).collect();
    let expected = [
        "Pantry", "Cellar", "Bar", "Cooler", "Woodpile", "Planks", "Morgue", "Rocks", "Fruit",
        "Field", "Bench", "Shed", "Store",
    ];
    assert_eq!(names, expected);
    let corners = [square(2410, 2405).at, square(2411, 2405).at];
    assert_eq!(named(&world, "Morgue").corners(), corners);
    assert_eq!(named(&world, "Field").options(), &ZoneOptions::None);
    let shared = square(2411, 2408);
    let custom = world.loot_zone_of("LOOT_CUSTOM", &shared).unwrap();
    assert_eq!(custom.name(), "Rocks");
    assert_eq!(world.loot_zone_for(&item(&world, "rag"), &here()), None);

    // Saving keeps the edits, and the zones of the import do not come back.
    let saved = state(&world);
    let mut copy = start(&save);
    let snapshot = serde_json::from_value(saved.clone()).unwrap();
    copy.restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(state(&copy), saved);
    assert!(copy.loot_zone(dump).is_none());
    let new = copy.add_loot_zone("LOOT_DUMP", at(2408, 2405), at(2408, 2405));
    assert!(world
        .loot_zones()
        .all(|zone| Some(&zone.id()) != new.as_ref().ok()));
    assert!(new.unwrap() > dump);
}

/// A building of 24×24 squares can turn when it is made. Its zones turn with
/// it. The square in its middle and all zones outside stay.
#[test]
fn zones_turn_with_their_building_as_in_bn() {
    let mut rows = stored();
    let books = |name, area| zone(name, "LOOT_BOOKS", area, json!({}));
    rows.push(books("Barn", [2342, 2343, 2345, 2344]));
    rows.push(books("Yard", [2348, 2348, 2355, 2355]));
    let (_, straight) = game(&rows);
    let mut turned = straight.clone();
    turned.rotate_loot_zones(&square(2340, 2340), 1);
    let barn = [square(2359, 2342).at, square(2360, 2345).at];
    assert_eq!(named(&turned, "Barn").corners(), barn);
    for (old, new) in straight.loot_zones().zip(turned.loot_zones()) {
        assert!(old == new || old.name() == "Barn");
    }
    turned.rotate_loot_zones(&square(2340, 2340), 3);
    assert_eq!(turned.loot_zones().next(), straight.loot_zones().next());
    let barn = [square(2342, 2343).at, square(2345, 2344).at];
    assert_eq!(named(&turned, "Barn").corners(), barn);
}

/// A farm plot can name a seed that lies in a zone for seeds or in the bag.
/// The wheat lies beside the survivor, so mark its square and take it.
#[test]
fn a_farm_plot_knows_the_seeds_at_hand() {
    let (_, mut world) = game(&stored());
    let seed = world
        .instances()
        .find(|item| world.item_id(item.kind) == "seed_wheat")
        .unwrap();
    let at = seed.position.unwrap();
    assert!(world.plot_seeds().is_empty());
    let zone = world.add_loot_zone("LOOT_SEEDS", at, at).unwrap();
    assert_eq!(world.plot_seeds(), BTreeSet::from(["seed_wheat"]));
    world.enable_loot_zone(zone, false).unwrap();
    assert!(world.plot_seeds().is_empty());
    let wheat = named(&world, "Field").options().clone();
    assert_eq!(world.plot_options("seed_wheat"), Some(wheat));
    assert_eq!(world.plot_options("rock"), None);
}

/// The filter language of BN: names, categories, materials, qualities, parts,
/// skills, several terms and exclusions.
#[test]
fn filters_read_the_same_terms() {
    let (_, world) = game(&[]);
    for (filter, kind, takes) in [
        ("", "rag", true),
        ("{HAM}mer", "hammer", true),
        ("apple,rock", "rock", true),
        ("apple,-rock", "rock", false),
        ("-apple,-rag", "rock", true),
        ("-apple,-rag", "rag", false),
        ("-apple", "apple", false),
        (",", "apple", false),
        (":apple", "apple", false),
        ("c:food", "apple", true),
        ("c:tools", "hammer", true),
        ("c:food", "hammer", false),
        ("m:steel", "hammer", true),
        ("M:steel", "hammer", false),
        ("m:cotton", "rag", true),
        ("q:hammering", "hammer", true),
        ("q:hammering", "apple", false),
        ("b:c:tools;m:steel", "hammer", true),
        ("b:c:tools;m:stone", "hammer", false),
        ("d:plank", "log", false),
        ("k:survival", "hammer", false),
        ("n:mine", "hammer", false),
        ("z:hammer", "hammer", true),
        ("cola", "cola", true),
        ("c:food", "cola", true),
        ("(fresh)", "apple", true),
    ] {
        let item = item(&world, kind);
        assert_eq!(
            world.filter_matches(filter, &item),
            takes,
            "{filter} {kind}"
        );
    }
}

/// BN wrote other forms before, and a zone can name things that this game
/// does not have. The first are read, and the others leave a warning.
#[test]
fn old_and_foreign_zone_records_are_handled() {
    let old = json!({"name":"Old","type":"LOOT_FOOD","invert":false,"enabled":true,
        "start_x":-8,"start_y":-9,"start_z":0,"end_x":-7,"end_y":-9,"end_z":0});
    let mut plan = zone(
        "Plan",
        "CONSTRUCTION_BLUEPRINT",
        [2406, 2409, 2408, 2411],
        json!({"group":"build_chair","mark":"f_chair","index":17}),
    );
    plan.as_object_mut().unwrap().remove("is_vehicle");
    let area = [2405, 2405, 2405, 2405];
    let rows = [
        old,
        plan,
        zone("Other", "NONE", area, json!({})),
        zone("Far", "LOOT_FOOD", area, json!({"dimension":"dream"})),
        zone("Cart", "LOOT_FOOD", area, json!({"is_vehicle":true})),
        zone(
            "Mixed",
            "LOOT_CATEGORIES",
            area,
            json!({"categories":["LOOT_FOOD","NONE"]}),
        ),
    ];
    let (save, world) = game(&rows);
    let names: Vec<_> = world.loot_zones().map(LootZone::name).collect();
    assert_eq!(names, ["Old", "Plan", "Mixed"]);
    let old = named(&world, "Old");
    assert!(old.yours());
    assert_eq!(old.corners(), [[-8, -9, 0], [-7, -9, 0]]);
    let ZoneOptions::Blueprint { index, layout, .. } = named(&world, "Plan").options() else {
        panic!("blueprint options");
    };
    assert_eq!(index, "constr_chair");
    assert_eq!(*layout, BlueprintLayout::RectangleFill);
    let mixed = ZoneOptions::Categories(vec!["LOOT_FOOD".into()]);
    assert_eq!(named(&world, "Mixed").options(), &mixed);
    for text in [
        "type NONE",
        "another dimension",
        "vehicle zone",
        "categories",
    ] {
        assert!(
            save.warnings().iter().any(|line| line.contains(text)),
            "{text}"
        );
    }
}

/// A damaged file refuses the whole import instead of losing zones, and a
/// link must not lead to a file outside the save.
#[test]
fn damaged_zone_files_refuse_the_import() {
    let area = [2405, 2405, 2405, 2405];
    for change in [
        json!({"start":[1,2]}),
        json!({"end":[1,2,11]}),
        json!({"start":[2_000_000_001,2,0]}),
        json!({"enabled":1}),
        json!({"type":7}),
        json!({"faction":""}),
        json!({"mark":["apple"]}),
    ] {
        let files = files(&[zone("Bad", "LOOT_CUSTOM", area, change.clone())]);
        let error = files.load().unwrap_err();
        assert!(
            format!("{error:#}").contains("BN zone 0"),
            "{change} {error:#}"
        );
    }
    let files = files(&[]);
    let path = files.0.join(FILE);
    for text in ["{}", "[", "null"] {
        fs::write(&path, text).unwrap();
        assert!(files.load().is_err(), "{text}");
    }
    fs::remove_file(&path).unwrap();
    files.load().unwrap();
    #[cfg(unix)]
    {
        fs::write(files.0.join("target"), "[]").unwrap();
        std::os::unix::fs::symlink(files.0.join("target"), &path).unwrap();
        assert!(files.load().is_err());
    }
}

/// A character can go into a world that CRT made. The squares of its zones do
/// not exist there, so the zones stay behind and the game can be saved.
#[test]
fn a_character_without_its_world_leaves_its_zones() {
    let (save, native) = game(&stored());
    let spec = json!({"fill_ter":"t_floor","rows":["....."]});
    let spec: MapSpec = serde_json::from_value(spec).unwrap();
    let map = spec.build(data()).unwrap();
    let mut world = World::new(map, Point { x: 2, y: 0 }).unwrap();
    world.import_bn_save(&save).unwrap();
    assert_eq!(world.loot_zones().count(), 0);
    assert_eq!(native.loot_zones().count(), 14);
}

/// An import that an earlier release wrote has no zones and stays the same.
/// If one is added by hand, the older rules refuse it.
#[test]
fn imports_of_earlier_waves_have_no_zones() {
    let (none, _) = game(&[]);
    assert!(serde_json::to_value(&none)
        .unwrap()
        .get("loot_zones")
        .is_none());
    let (save, _) = game(&stored());
    let mut raw = serde_json::to_value(&save).unwrap();
    rewind(&mut raw, "0.208.0");
    let mixed: BnSave = serde_json::from_value(raw.clone()).unwrap();
    assert!(format!("{:#}", mixed.validate().unwrap_err()).contains("wave 2"));
    raw.as_object_mut().unwrap().remove("loot_zones").unwrap();
    let old: BnSave = serde_json::from_value(raw).unwrap();
    let mut world = start(&old);
    world.advance_time(100).unwrap();
    assert!(state(&world).get("loot_zones").is_none());
    let at = Point { x: 65, y: 65 };
    assert!(world.add_loot_zone("LOOT_FOOD", at, at).is_err());
}
