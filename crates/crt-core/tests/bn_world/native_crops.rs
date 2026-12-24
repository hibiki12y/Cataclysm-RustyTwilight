//! Planted crops of a BN save. The measured BN behaviour is in
//! tests/rusty_twilight/crop_test.cpp. BN switches the needs of an imported
//! survivor on, and thirst kills before one growth step of 432000 s ends, so
//! these worlds import a plant shortly before a boundary and wait there.
use super::*;
use crt_core::{CropStage, WorldSnapshot};

const TURN: i64 = 1_000_000;
const START: i64 = 100_000;
/// One growth step of seed_zucchini at a season of 30 days.
const E: i64 = 432_000;
const CELLAR: &str = "maps/-1.-1.-1/-1.-1.-1.map";

/// A plant square of the fixture, in the submap under the survivor.
struct Plot {
    at: (u16, u16),
    furniture: &'static str,
    items: Vec<Value>,
}

fn seed(id: &str, age: i64) -> Value {
    json!({"typeid":id,"charges":1,"bday":TURN - age,"item_tags":["HIDDEN_ITEM"]})
}

fn plot(at: (u16, u16), furniture: &'static str, age: i64) -> Plot {
    Plot {
        at,
        furniture,
        items: vec![seed("seed_zucchini", age)],
    }
}

fn square((x, y): (u16, u16)) -> Point {
    Point {
        x: 60 + x,
        y: 60 + y,
    }
}

fn edit_json(files: &Files, path: &str, edit: impl FnOnce(&mut Value)) {
    let path = files.0.join(path);
    let text = fs::read_to_string(&path).unwrap();
    let (head, body) = match text.split_once('\n') {
        Some((head, body)) if head.starts_with('#') => (format!("{head}\n"), body.to_owned()),
        _ => (String::new(), text),
    };
    let mut row: Value = serde_json::from_str(&body).unwrap();
    edit(&mut row);
    fs::write(path, format!("{head}{row}")).unwrap();
}

/// The survivor stands on the stairs at (65, 65) with dirt at (66, 66).
/// Nobody attacks: the only resident is in the cellar.
fn field(plots: Vec<Plot>) -> Files {
    let files = native_column();
    edit_json(&files, "test.sav", |save| {
        save["turn"] = json!(TURN);
        save["calendar_start"] = json!(START);
        save["active_monsters"] = json!([]);
    });
    edit_json(&files, MAP, |maps| {
        maps[0]["terrain"] = json!([
            ["t_floor", 65],
            "t_stairs_down",
            ["t_floor", 12],
            "t_dirt",
            ["t_floor", 65]
        ]);
        for plot in plots {
            let (x, y) = plot.at;
            maps[0]["furniture"]
                .as_array_mut()
                .unwrap()
                .push(json!([x, y, plot.furniture]));
            maps[0]["items"].as_array_mut().unwrap().extend([
                json!(x),
                json!(y),
                json!(plot.items),
            ]);
        }
    });
    files
}

/// A settlement without weather, so that no cold day stops sowing.
fn farm(save: &BnSave) -> World<'static> {
    let mut w = save.build_nearby(data()).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_settlement(save.calendar()).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    w
}

fn stage(w: &World<'_>, at: (u16, u16)) -> CropStage {
    w.crop_at(square(at)).unwrap().stage
}

fn furniture(w: &World<'_>, at: (u16, u16)) -> Option<String> {
    let cell = w.map().at(square(at)).unwrap();
    cell.furniture.map(|f| f.id.clone())
}

fn pass(w: &mut World<'_>, moves: u32) {
    let before = w.elapsed_moves();
    w.advance_time(moves).unwrap();
    assert!(w.hp() > 0);
    assert_eq!(w.elapsed_moves(), before + u64::from(moves));
}

fn restored(
    save: &BnSave,
    snapshot: &WorldSnapshot,
    start: fn(&BnSave) -> World<'static>,
) -> World<'static> {
    let mut w = start(save);
    w.restore_snapshot(snapshot, |_| unreachable!()).unwrap();
    w
}

/// The snapshot as it is written to disk.
fn text(snapshot: &WorldSnapshot) -> Value {
    serde_json::to_value(snapshot).unwrap()
}

fn reload(save: &BnSave) -> BnSave {
    serde_json::from_slice(&serde_json::to_vec(save).unwrap()).unwrap()
}

/// Kinds and portions of the products of a harvest.
fn products(w: &World<'_>, ids: &[u64]) -> Vec<(String, u16)> {
    ids.iter()
        .map(|&id| {
            let item = w.instance(id).unwrap();
            let portions = w.food(id).map_or(1, |food| food.portions);
            (w.item_id(item.kind).to_owned(), portions)
        })
        .collect()
}

/// What: the seed under a plant becomes a crop record, with the fertilizer
/// mark and a warning for what else lay there.
/// Why: the seed must not lie on the ground, and BN fertilizes only a square
/// that holds nothing but its seed.
/// How: import a single seed, a seed with a fertilizer token, one with a rock
/// and one with a second seed, and compare the saved records.
#[test]
fn seed_becomes_a_record() {
    let buried = "Items buried with a planted crop were omitted.";
    let with = |at, extra: Value| Plot {
        at,
        furniture: "f_plant_seed",
        items: vec![seed("seed_zucchini", 0), extra],
    };
    for (extra, warns) in [
        (json!({"typeid":"fertilizer","charges":1}), false),
        (json!({"typeid":"rock"}), true),
        (seed("seed_carrot", 0), true),
    ] {
        let files = field(vec![plot((4, 4), "f_plant_seed", 0), with((6, 4), extra)]);
        let save = files.load().unwrap();
        drop(files);
        assert_eq!(save.warnings().contains(buried), warns);
        let save = reload(&save);
        let rows = serde_json::to_value(&save).unwrap()["nearby"]["extras"]["crops"].clone();
        assert_eq!(
            rows,
            json!([
                [{"x":64,"y":64},{"seed":"seed_zucchini","born":TURN}],
                [{"x":66,"y":64},{"seed":"seed_zucchini","born":TURN,"fertilized":true}]
            ])
        );
        assert_eq!(save.world_info().unwrap()["crops"], 2);
        let w = farm(&save);
        for at in [(4, 4), (6, 4)] {
            assert!(w.items_at(square(at)).is_empty(), "{at:?}");
            assert_eq!(w.crop_at(square(at)).unwrap().seed, "seed_zucchini");
        }
        assert!(w
            .instances()
            .all(|it| !w.item_id(it.kind).starts_with("seed_")));
    }
}

/// What: the import stage is the later of the furniture and the seed's age.
/// Why: BN moves a plant on only when it loads the square, and never back.
/// How: the ages around each boundary, a birthday that BN leaves out, a
/// clamped and a future one, and every furniture stage.
#[test]
fn stage_follows_furniture_and_age() {
    use CropStage::*;
    let stages = [
        "f_plant_seed",
        "f_plant_seedling",
        "f_plant_mature",
        "f_plant_harvest",
    ];
    let ages = [
        ("f_plant_seed", 0, Seed),
        ("f_plant_seed", E - 1, Seed),
        ("f_plant_seed", E, Seedling),
        ("f_plant_seed", 2 * E, Mature),
        ("f_plant_seed", 3 * E - 1, Mature),
        ("f_plant_seed", 3 * E, Harvest),
        ("f_plant_seed", -100, Seed),
        ("f_plant_seed", TURN, Mature),
        (stages[1], 0, Seedling),
        (stages[2], 0, Mature),
        (stages[3], 0, Harvest),
        (stages[1], E, Seedling),
        (stages[2], E, Harvest),
        (stages[2], 2 * E, Mature),
    ];
    for (start, age, expected) in ages {
        let files = field(vec![plot((4, 4), start, age)]);
        let w = farm(&files.load().unwrap());
        assert_eq!(stage(&w, (4, 4)), expected, "{start} {age}");
        assert_eq!(
            furniture(&w, (4, 4)).unwrap(),
            stages[expected as usize],
            "{start} {age}"
        );
    }
    // Without a birthday the seed is as old as the cataclysm.
    for (start, expected) in [(0, Mature), (900_000, Seed)] {
        let files = field(vec![Plot {
            at: (4, 4),
            furniture: "f_plant_seed",
            items: vec![json!({"typeid":"seed_zucchini","charges":1})],
        }]);
        edit_json(&files, "test.sav", |save| {
            save["calendar_start"] = json!(start)
        });
        let w = farm(&files.load().unwrap());
        assert_eq!(stage(&w, (4, 4)), expected, "cataclysm at {start}");
    }
}

/// What: an imported field grows, is harvested once and a planter and a
/// mushroom rack stay behind.
/// Why: this is what the package promises for the plants of a BN save.
/// How: import each a second before its next step, wait 99 and then 1 move,
/// and harvest the ripe ones with the amounts of BN.
#[test]
fn imported_plants_grow_and_are_harvested_once() {
    use CropStage::*;
    let files = field(vec![
        plot((4, 4), "f_plant_seed", E - 1),
        plot((6, 4), "f_plant_seedling", 2 * E - 1),
        plot((4, 5), "f_plant_mature", 3 * E - 1),
        plot((4, 6), "f_planter_mature", 3 * E - 1),
        Plot {
            at: (5, 6),
            furniture: "f_rack_mushroom_harvest",
            items: vec![seed("mushroom_culture", 0)],
        },
    ]);
    // Ahead of its age the plant keeps the furniture's stage.
    let save = files.load().unwrap();
    let mut w = farm(&save);
    let now = |w: &World<'_>| [(4, 4), (6, 4), (4, 5), (4, 6)].map(|at| stage(w, at));
    assert_eq!(now(&w), [Seed, Seedling, Mature, Mature]);
    pass(&mut w, 99);
    assert_eq!(now(&w), [Seed, Seedling, Mature, Mature]);
    let halfway = w.snapshot().unwrap();
    let mut resumed = restored(&save, &halfway, farm);
    pass(&mut w, 1);
    pass(&mut resumed, 1);
    for w in [&w, &resumed] {
        assert_eq!(now(w), [Seedling, Mature, Harvest, Harvest]);
        assert_eq!(furniture(w, (4, 6)).unwrap(), "f_planter_harvest");
    }
    for (at, left, expected) in [
        (
            (4, 5),
            None,
            [("seed_zucchini", 4), ("zucchini", 1), ("withered", 1)].as_slice(),
        ),
        (
            (4, 6),
            Some("f_planter"),
            &[("seed_zucchini", 4), ("zucchini", 1), ("withered", 1)],
        ),
        (
            (5, 6),
            Some("f_rack_mushroom"),
            &[("mushroom_culture", 1), ("mushroom", 10)],
        ),
    ] {
        let before = w.elapsed_moves();
        let out = w.harvest(square(at), 0).unwrap();
        assert_eq!(w.elapsed_moves(), before + 1000);
        let expected: Vec<_> = expected.iter().map(|&(id, n)| (id.to_owned(), n)).collect();
        assert_eq!(products(&w, &out), expected, "{at:?}");
        assert_eq!(furniture(&w, at).as_deref(), left, "{at:?}");
        assert!(w.crop_at(square(at)).is_none());
        assert!(w.harvest(square(at), 0).is_err());
    }
    let snapshot = w.snapshot().unwrap();
    let mut copy = restored(&save, &snapshot, farm);
    assert_eq!(text(&copy.snapshot().unwrap()), text(&snapshot));
    // A load does not bring a harvested crop back.
    let before = copy.elapsed_moves();
    assert!(copy.harvest(square((4, 5)), 0).is_err());
    assert_eq!(copy.elapsed_moves(), before);
    assert_eq!(text(&copy.snapshot().unwrap()), text(&snapshot));
}

/// What: a checkpoint keeps every stage, also of a crop on a parked floor,
/// and the harvested square can be tilled and sown again.
/// Why: the settled stage, not the BN age, is what a restore must rebuild.
/// How: restore at once and after waiting, take the stairs, then harvest,
/// till, sow and smash on the dirt square with a reload after each step.
#[test]
fn checkpoints_keep_imported_crops() {
    use crt_core::overmap::Vertical;
    use CropStage::*;
    let files = field(vec![
        plot((4, 4), "f_plant_seed", 0),
        plot((6, 4), "f_plant_seedling", E),
        plot((4, 5), "f_plant_mature", 2 * E),
        plot((6, 6), "f_plant_harvest", 3 * E),
        plot((4, 6), "f_plant_seed", 0),
    ]);
    edit_json(&files, CELLAR, |maps| {
        maps[0]["furniture"]
            .as_array_mut()
            .unwrap()
            .push(json!([4, 4, "f_plant_seed"]));
        maps[0]["items"] = json!([4, 4, [seed("seed_zucchini", E - 10)]]);
    });
    let save = files.load().unwrap();
    drop(files);
    let save = reload(&save);
    let mut w = layered(&save);
    let first = w.snapshot().unwrap();
    assert_eq!(
        text(&restored(&save, &first, layered).snapshot().unwrap()),
        text(&first)
    );
    pass(&mut w, 2000);
    let later = w.snapshot().unwrap();
    let mut resumed = restored(&save, &later, layered);
    assert_eq!(text(&resumed.snapshot().unwrap()), text(&later));
    for w in [&mut w, &mut resumed] {
        let now = [(4, 4), (6, 4), (4, 5), (6, 6)].map(|at| stage(w, at));
        assert_eq!(now, [Seed, Seedling, Mature, Harvest]);
        w.travel_native(Vertical::Down).unwrap();
        assert_eq!(stage(w, (4, 4)), Seedling);
    }

    let mut w = farm(&save);
    let dirt = square((6, 6));
    let out = w.harvest(dirt, 0).unwrap();
    let mut seed_id = None;
    for id in out {
        let kind = w.instance(id).unwrap().kind;
        if w.item_id(kind) == "seed_zucchini" {
            seed_id = Some(id);
        }
    }
    let check = |w: &World<'static>| {
        let snapshot = w.snapshot().unwrap();
        let copy = restored(&save, &snapshot, farm);
        assert_eq!(text(&copy.snapshot().unwrap()), text(&snapshot));
    };
    check(&w);
    let smashed = square((4, 6));
    assert!(w.bash_at(smashed).unwrap());
    assert!(w.crop_at(smashed).is_none());
    check(&w);
    // Debris would keep the soil from being tilled, so sow on the harvest
    // square after its products are gone.
    for it in w.instances().collect::<Vec<_>>() {
        if it.position == Some(dirt) {
            w.apply(crt_core::Action::Pickup(it.id));
        }
    }
    w.till(dirt).unwrap();
    w.sow(dirt, seed_id.unwrap()).unwrap();
    let sown = w.crop_at(dirt).unwrap();
    assert!(sown.before.is_none());
    assert_eq!(sown.stage, Seed);
    check(&w);
}

/// What: forged or damaged crop records are refused.
/// Why: nobody may change the age, seed or poison of an imported crop, or
/// drop the record to get the plant for free.
/// How: edit the crop map of a snapshot taken at the start, one way at a time.
#[test]
fn damaged_crop_records_are_refused() {
    let files = field(vec![plot((4, 4), "f_plant_seed", 0)]);
    let save = files.load().unwrap();
    let snapshot = serde_json::to_value(farm(&save).snapshot().unwrap()).unwrap();
    let damages: [fn(&mut Value); 6] = [
        |crop| crop["before"]["age"] = json!(5),
        |crop| crop["before"]["taint"] = json!({"poison":1}),
        |crop| crop["seed"] = json!("seed_carrot"),
        |crop| crop["planted_at"] = json!(1),
        |crop| {
            crop.as_object_mut().unwrap().remove("before");
        },
        |crop| *crop = Value::Null,
    ];
    for (n, damage) in damages.into_iter().enumerate() {
        let mut broken = snapshot.clone();
        let crops = broken["settlement"]["zones"]["valley"]["crops"]
            .as_object_mut()
            .unwrap();
        let key = crops.keys().next().unwrap().clone();
        damage(&mut crops[&key]);
        if crops[&key].is_null() {
            crops.remove(&key);
        }
        let broken: WorldSnapshot = serde_json::from_value(broken).unwrap();
        let mut w = farm(&save);
        let clean = w.snapshot().unwrap();
        let error = w.restore_snapshot(&broken, |_| unreachable!()).unwrap_err();
        assert!(
            format!("{error:#}").ends_with("BN crop changed"),
            "damage {n}: {error:#}"
        );
        assert_eq!(text(&w.snapshot().unwrap()), text(&clean));
    }
}

/// What: seeds that make the old import fail or that are not food work, and
/// the harvest of a poisoned culture.
/// Why: a poisoned mushroom culture stopped the whole import, and BN's
/// fungal_seeds are ammunition with seed data.
/// How: import both, then harvest them.
#[test]
fn poisoned_and_fungal_seeds() {
    let mut culture = seed("mushroom_culture", 0);
    culture["poison"] = json!(5);
    culture["item_tags"] = json!(["HIDDEN_ITEM", "HIDDEN_POISON"]);
    let files = field(vec![
        Plot {
            at: (4, 4),
            furniture: "f_plant_harvest",
            items: vec![culture],
        },
        Plot {
            at: (6, 4),
            furniture: "f_plant_harvest",
            items: vec![seed("fungal_seeds", 0)],
        },
    ]);
    let save = files.load().unwrap();
    let mut w = farm(&save);
    let taint = w.crop_at(square((4, 4))).unwrap().before.unwrap().taint;
    assert_eq!((taint.poison, taint.hidden_poison), (5, true));
    let before = w.elapsed_moves();
    assert_eq!(
        w.harvest(square((6, 4)), 0).unwrap_err().to_string(),
        "this plant has no ordinary harvest"
    );
    assert_eq!(w.elapsed_moves(), before);
    // The fruit and the seed keep the poison and the flag of the culture.
    let fruit = w.harvest(square((4, 4)), 0).unwrap();
    let snapshot = w.snapshot().unwrap();
    let saved = text(&snapshot);
    let mut tainted = Vec::new();
    let mut queue = vec![&saved];
    while let Some(value) = queue.pop() {
        match value {
            Value::Object(map) => {
                let harvested = fruit.iter().any(|&id| value["id"] == id);
                if harvested && value["native"]["poison"] == 5 {
                    tainted.push(value);
                }
                queue.extend(map.values());
            }
            Value::Array(rows) => queue.extend(rows),
            _ => {}
        }
    }
    assert!(!tainted.is_empty(), "{saved}");
    for object in tainted {
        assert_eq!(object["native"]["marks"], json!({"hidden_poison": true}));
    }
    assert_eq!(
        text(&restored(&save, &snapshot, farm).snapshot().unwrap()),
        saved
    );
}

/// What: the raw rows of a plant square are checked, and BN's plant without a
/// seed disappears.
/// Why: the seed rows are taken away before the area's own checks see them.
/// How: import spoiled squares and compare the errors.
#[test]
fn raw_plant_squares_are_checked() {
    let load = |items: Value| {
        let files = field(vec![Plot {
            at: (4, 4),
            furniture: "f_plant_seed",
            items: items.as_array().unwrap().clone(),
        }]);
        files.load()
    };
    for (items, expected) in [
        (
            json!([{"typeid":"seed_zucchini","bday":"new"}]),
            "invalid BN birthday",
        ),
        (
            json!([{"typeid":"seed_zucchini","bday":1.5}]),
            "invalid BN birthday",
        ),
        (
            json!([{"typeid":"no_such_item"},{"typeid":"seed_zucchini"}]),
            "unknown BN item no_such_item",
        ),
    ] {
        let error = format!("{:#}", load(items).unwrap_err());
        assert!(error.contains(expected), "{error}");
    }
    let save = load(json!([{"typeid":"rock"}])).unwrap();
    assert!(save
        .warnings()
        .contains("Plants without a seed were removed."));
    let w = farm(&save);
    assert!(w.crop_at(square((4, 4))).is_none());
    assert!(w.items_at(square((4, 4))).is_empty());
    assert_eq!(furniture(&w, (4, 4)), None);
}

/// What: a damaged normalized import is refused.
/// Why: a saved import is loaded without the BN world.
/// How: spoil the stage, the records and the rules of a valid one.
#[test]
fn damaged_imports_are_refused() {
    let files = field(vec![plot((4, 4), "f_plant_seed", 2 * E)]);
    let saved = serde_json::to_value(files.load().unwrap()).unwrap();
    let error = |import: Value| {
        let save: BnSave = serde_json::from_value(import).unwrap();
        let error = save
            .validate()
            .and_then(|()| save.build_nearby(data()).map(drop));
        error.unwrap_err().to_string()
    };
    let mut unsettled = saved.clone();
    for chunk in unsettled["nearby"]["chunks"].as_array_mut().unwrap() {
        for row in chunk["furniture"].as_array_mut().unwrap() {
            if row[2] == "f_plant_mature" {
                row[2] = json!("f_plant_seed");
            }
        }
    }
    assert_eq!(error(unsettled), "invalid BN crop stage");
    let mut seedless = saved.clone();
    seedless["nearby"].as_object_mut().unwrap().remove("extras");
    assert_eq!(error(seedless), "BN plant without a seed");
    let mut unknown = saved.clone();
    unknown["nearby"]["extras"]["crops"][0][1]["seed"] = json!("no_such_seed");
    assert_eq!(error(unknown), "unknown BN seed");
    let mut doubled = saved.clone();
    let row = doubled["nearby"]["extras"]["crops"][0].clone();
    doubled["nearby"]["extras"]["crops"]
        .as_array_mut()
        .unwrap()
        .push(row);
    assert_eq!(error(doubled), "invalid or duplicate BN crop");
    // A seed without a birthday is as old as this copy of the calendar start.
    for start in [None, Some(0), Some(i64::MIN)] {
        let mut moved = saved.clone();
        match start {
            Some(start) => moved["cataclysm"] = json!(start),
            None => {
                moved.as_object_mut().unwrap().remove("cataclysm");
            }
        }
        assert_eq!(error(moved), "invalid BN calendar start", "{start:?}");
    }
    let mut older = saved.clone();
    rewind(&mut older, "0.209.0");
    assert_eq!(error(older), "BN crops need newer rules");
}

/// What: an import of an earlier release keeps its seeds on the ground.
/// Why: an earlier campaign must load and save as before.
/// How: make such an import from a seed on a plain square that then gets
/// plant furniture, rewind it, and restore a checkpoint of it.
#[test]
fn earlier_imports_keep_their_ground_seeds() {
    let files = field(vec![Plot {
        at: (4, 4),
        furniture: "f_chair",
        items: vec![seed("seed_zucchini", 5 * E)],
    }]);
    let mut import = serde_json::to_value(files.load().unwrap()).unwrap();
    for chunk in import["nearby"]["chunks"].as_array_mut().unwrap() {
        for row in chunk["furniture"].as_array_mut().unwrap() {
            if row[0] == 4 && row[1] == 4 {
                row[2] = json!("f_plant_seed");
            }
        }
    }
    rewind(&mut import, "0.209.0");
    let save: BnSave = serde_json::from_value(import).unwrap();
    let mut w = farm(&save);
    assert!(w.crop_at(square((4, 4))).is_none());
    assert_eq!(w.items_at(square((4, 4))).len(), 1);
    assert_eq!(furniture(&w, (4, 4)).unwrap(), "f_plant_seed");
    pass(&mut w, 100);
    let snapshot = w.snapshot().unwrap();
    assert_eq!(
        text(&restored(&save, &snapshot, farm).snapshot().unwrap()),
        text(&snapshot)
    );
}

/// What: a plant of a rack, of fungal seeds and of a marloss seed grows.
/// Why: the other tests import these only when they are ripe already.
/// How: import each a move before its first step, wait, reload and ask for
/// the harvest of each.
#[test]
fn racks_and_special_seeds_grow() {
    use CropStage::*;
    // mushroom_culture and both special seeds take 14 days for three steps.
    let step = 2 * E;
    let files = field(vec![
        Plot {
            at: (4, 4),
            furniture: "f_rack_mushroom_mature",
            items: vec![seed("mushroom_culture", 3 * step - 1)],
        },
        Plot {
            at: (6, 4),
            furniture: "f_plant_mature",
            items: vec![seed("fungal_seeds", 3 * step - 1)],
        },
        Plot {
            at: (4, 5),
            furniture: "f_plant_mature",
            items: vec![seed("marloss_seed", 3 * step - 1)],
        },
    ]);
    let save = files.load().unwrap();
    let mut w = farm(&save);
    let now = |w: &World<'_>| [(4, 4), (6, 4), (4, 5)].map(|at| stage(w, at));
    assert_eq!(now(&w), [Mature; 3]);
    pass(&mut w, 100);
    assert_eq!(now(&w), [Harvest; 3]);
    let snapshot = w.snapshot().unwrap();
    let mut w = restored(&save, &snapshot, farm);
    assert_eq!(now(&w), [Harvest; 3]);
    for at in [(6, 4), (4, 5)] {
        assert_eq!(
            w.harvest(square(at), 0).unwrap_err().to_string(),
            "this plant has no ordinary harvest"
        );
    }
    let out = w.harvest(square((4, 4)), 0).unwrap();
    assert!(!out.is_empty());
    assert_eq!(furniture(&w, (4, 4)).unwrap(), "f_rack_mushroom");
}

/// What: duplicate plant rows, ground items on a crop square, a `before` of
/// null and too many items are refused.
/// Why: the import takes seed rows away before the other checks see them.
/// How: spoil a raw save, a normalized import and a snapshot.
#[test]
fn crop_rows_and_item_limit_are_checked() {
    for (rows, expected) in [
        ("furniture", "invalid or duplicate BN furniture"),
        ("items", "invalid or duplicate BN stack"),
    ] {
        let files = field(vec![plot((4, 4), "f_plant_seed", 0)]);
        edit_json(&files, MAP, |maps| {
            let extra = match rows {
                "furniture" => vec![json!([4, 4, "f_plant_seed"])],
                _ => vec![json!(4), json!(4), json!([{"typeid":"rock"}])],
            };
            maps[0][rows].as_array_mut().unwrap().extend(extra);
        });
        let error = format!("{:#}", files.load().unwrap_err());
        assert!(error.contains(expected), "{error}");
    }

    let files = field(vec![plot((4, 4), "f_plant_seed", 0)]);
    let save = files.load().unwrap();
    let saved = serde_json::to_value(&save).unwrap();
    let check = |import: Value| {
        let save: BnSave = serde_json::from_value(import).unwrap();
        save.validate().map_err(|e| e.to_string())
    };
    let crop_at = saved["nearby"]["extras"]["crops"][0][0].clone();
    let mut covered = saved.clone();
    covered["nearby"]["ground"]
        .as_array_mut()
        .unwrap()
        .push(json!([crop_at, saved["nearby"]["ground"][0][1].clone()]));
    assert_eq!(check(covered), Err("invalid or duplicate BN crop".into()));

    // Fill the ground up to the limit, then count without the crop. A few
    // items are not on the ground: people and the bicycle carry some.
    let ground = saved["nearby"]["ground"].as_array().unwrap();
    let lying: usize = ground.iter().map(|r| r[1].as_array().unwrap().len()).sum();
    let most = (1 << 18) - lying;
    let filled = |rocks: usize| {
        let mut import = saved.clone();
        let stack = import["nearby"]["ground"][0][1].as_array_mut().unwrap();
        let item = stack[0].clone();
        stack.extend(vec![item; rocks]);
        import
    };
    let error = "The BN world has more than 262144 items";
    let over = (most - 16..=most)
        .rev()
        .take_while(|&rocks| check(filled(rocks)) == Err(error.into()))
        .last()
        .unwrap();
    assert_eq!(check(filled(over - 1)), Ok(()));
    let mut without = filled(over);
    without["nearby"].as_object_mut().unwrap().remove("extras");
    assert_eq!(check(without), Ok(()));

    let snapshot = serde_json::to_value(farm(&save).snapshot().unwrap()).unwrap();
    let mut empty = snapshot;
    let crops = empty["settlement"]["zones"]["valley"]["crops"]
        .as_object_mut()
        .unwrap();
    crops.values_mut().next().unwrap()["before"] = Value::Null;
    assert!(serde_json::from_value::<WorldSnapshot>(empty).is_err());
}

/// What: a poisoned culture that the survivor sows himself.
/// Why: the crop must hold the taint until the harvest, also over a save.
/// How: carry it, sow it on a tree trunk, then save and load.
#[test]
fn a_sown_culture_keeps_its_taint() {
    let files = field(Vec::new());
    edit_json(&files, "test.sav", |save| {
        save["player"]["worn"] = json!([{"typeid":"backpack"}]);
        save["player"]["inv"] = json!([{"typeid":"mushroom_culture","charges":1,"poison":5,
            "item_tags":["HIDDEN_POISON"]}]);
    });
    edit_json(&files, MAP, |maps| maps[0]["terrain"][3] = json!("t_trunk"));
    let save = files.load().unwrap();
    let mut w = farm(&save);
    let culture = w
        .instances()
        .find(|it| w.item_id(it.kind) == "mushroom_culture")
        .unwrap()
        .id;
    w.sow(square((6, 6)), culture).unwrap();
    let taint = w.crop_at(square((6, 6))).unwrap().taint;
    assert_eq!(
        (taint.poison, taint.hidden_poison, taint.hidden_hallu),
        (5, true, false)
    );
    let snapshot = w.snapshot().unwrap();
    let copy = restored(&save, &snapshot, farm);
    assert_eq!(copy.crop_at(square((6, 6))).unwrap().taint, taint);
    assert_eq!(text(&copy.snapshot().unwrap()), text(&snapshot));
}
