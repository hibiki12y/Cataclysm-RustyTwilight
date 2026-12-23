//! Solid items inside containers: put in, take out, limits, weight and saves.

use crt_core::{
    Action::{Pickup, ToggleInstance},
    Calendar, Catalog, MapSpec, NestDenial, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};

const HERE: Point = Point { x: 1, y: 0 };
const EAST: Point = Point { x: 2, y: 0 };
const FAR: Point = Point { x: 4, y: 0 };

/// Weights and volumes are those of BN's data/json/items.
fn catalog() -> Catalog {
    let container = |id: &str, weight: &str, volume: &str, contains: &str, extra: Value| {
        let mut row = json!({"type":"CONTAINER","id":id,"weight":weight,"volume":volume,
            "contains":contains,"seals":true});
        let fields = row.as_object_mut().unwrap();
        for (key, value) in extra.as_object().unwrap() {
            fields.insert(key.clone(), value.clone());
        }
        row
    };
    let mut rows = vec![
        json!({"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["FLAT","TRANSPARENT"]}),
        json!({"type":"terrain","id":"noitem","copy-from":"t_floor","flags":["TRANSPARENT","NOITEM"]}),
        json!({"type":"ARMOR","id":"jacket_leather","covers":["torso"],"coverage":50,"weight":"1 kg","volume":"2 L","storage":"60 L","material_thickness":1}),
        container(
            "bag_canvas",
            "400 g",
            "1000 ml",
            "15 L",
            json!({"rigid":false}),
        ),
        container(
            "bag_zipper",
            "5 g",
            "10 ml",
            "6 L",
            json!({"rigid":false,"watertight":true}),
        ),
        container("box_small", "151 g", "1000 ml", "1000 ml", json!({})),
        container(
            "bottle_plastic",
            "13 g",
            "500 ml",
            "500 ml",
            json!({"watertight":true}),
        ),
        container(
            "bucket",
            "725 g",
            "5000 ml",
            "5000 ml",
            json!({"seals":false,"watertight":true}),
        ),
        container(
            "bag_plastic",
            "5 g",
            "10 ml",
            "6 L",
            json!({"seals":false,"rigid":false}),
        ),
        container(
            "plastic_bag_vac",
            "2 g",
            "10 ml",
            "500 ml",
            json!({"seals":false,"rigid":false,"preserves":true,"unseals_into":"bag_plastic"}),
        ),
        container(
            "disk",
            "10 g",
            "10 ml",
            "1 ml",
            json!({"flags":["DIGITAL_STORAGE"]}),
        ),
        json!({"type":"GENERIC","id":"hammer","weight":"566 g","volume":"350 ml","bashing":8}),
        json!({"type":"GENERIC","id":"screwdriver","weight":"170 g","volume":"40 ml"}),
        json!({"type":"GENERIC","id":"2x4","weight":"2200 g","volume":"4400 ml"}),
        json!({"type":"GENERIC","id":"anvil","weight":"40 kg","volume":"1 L"}),
        json!({"type":"GENERIC","id":"implant","weight":"1 g","volume":"1 ml","flags":["NO_DROP"]}),
        json!({"type":"GENERIC","id":"rocket","weight":"1 kg","volume":"1 L","bashing":1,"flags":["NO_UNWIELD"]}),
        json!({"type":"COMESTIBLE","id":"water_clean","comestible_type":"DRINK","phase":"liquid","weight":"250 g","volume":"250 ml","quench":20}),
        json!({"type":"COMESTIBLE","id":"meat_cooked","comestible_type":"FOOD","calories":90,"weight":"296 g","volume":"250 ml","spoils_in":"2 days"}),
        json!({"type":"COMESTIBLE","id":"aspirin","comestible_type":"MED","charges":20,"stack_size":200,"weight":"1 g","volume":"250 ml"}),
    ];
    rows.push(
        json!({"type":"base_weather","id":"default","spring_temp":18,"summer_temp":18,
        "autumn_temp":18,"winter_temp":18,"base_wind":"0 km/h","base_wind_season_variation":100,
        "temperature_noise_amplitude":0,"temperature_daily_amplitude":0,"weather_types":["clear"]}),
    );
    rows.push(json!({"type":"weather_type","id":"clear","precip":"none"}));
    Catalog::from_json(&Value::Array(rows).to_string()).unwrap()
}

fn bare(data: &Catalog) -> World<'_> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["....."], "fill_ter":"t_floor", "terrain":{}
    }))
    .unwrap();
    World::new(spec.build(data).unwrap(), HERE).unwrap()
}

/// A survivor with the rules of `wave`, who has pockets after wearing a coat.
fn world_of<'a>(data: &'a Catalog, wave: Wave) -> World<'a> {
    let mut w = bare(data);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_manual_pickup(true);
    w
}

fn world(data: &Catalog) -> World<'_> {
    world_of(data, Wave::CURRENT)
}

fn put(w: &mut World, at: Point, id: &str) -> u64 {
    w.place_single_by_id(at, id).unwrap()
}

fn carry(w: &mut World, id: &str) -> u64 {
    let item = put(w, EAST, id);
    w.apply(Pickup(item));
    assert!(w.instance(item).unwrap().position.is_none(), "{id}");
    item
}

fn wear(w: &mut World) -> u64 {
    let coat = carry(w, "jacket_leather");
    if !w.instance(coat).unwrap().equipped {
        w.apply(ToggleInstance(coat));
    }
    assert!(w.instance(coat).unwrap().equipped);
    coat
}

fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load<'a>(data: &'a Catalog, wave: Wave, saved: &Value) -> anyhow::Result<World<'a>> {
    let mut copy = world_of(data, wave);
    copy.restore_snapshot(&serde_json::from_value(saved.clone())?, |_| Ok(bare(data)))?;
    Ok(copy)
}

fn reload<'a>(data: &'a Catalog, w: &World) -> World<'a> {
    let copy = load(data, Wave::CURRENT, &save(w)).unwrap();
    assert_eq!(save(&copy), save(w));
    copy
}

/// The record of the outer item `id` in a saved world, wherever it lies.
fn take_record(value: &mut Value, id: u64) -> Option<Value> {
    match value {
        Value::Array(list) => {
            if let Some(i) = list.iter().position(|r| r["object"]["id"] == json!(id)) {
                return Some(list.remove(i));
            }
            list.iter_mut().find_map(|v| take_record(v, id))
        }
        Value::Object(map) => map.values_mut().find_map(|v| take_record(v, id)),
        _ => None,
    }
}

fn record(value: &mut Value, id: u64) -> Option<&mut Value> {
    if value["object"]["id"] == json!(id) {
        return Some(value);
    }
    match value {
        Value::Array(list) => list.iter_mut().find_map(|v| record(v, id)),
        Value::Object(map) => map.values_mut().find_map(|v| record(v, id)),
        _ => None,
    }
}

/// Move a carried record into the contents of another, as BN writes a save
/// that no player action of CRT could make.
fn stuff(saved: &mut Value, parent: u64, child: u64) {
    let mut row = take_record(saved, child).expect("child");
    row["object"]["position"] = Value::Null;
    let parent = record(saved, parent).expect("parent");
    let list = parent
        .as_object_mut()
        .unwrap()
        .entry("contents")
        .or_insert(json!([]));
    list.as_array_mut().unwrap().push(row);
}

fn inside(w: &World, id: u64) -> Vec<u64> {
    w.nested(id).map(|item| item.id).collect()
}

fn elapsed(w: &World) -> u64 {
    w.elapsed_moves()
}

struct Tree {
    sack: u64,
    hammer: u64,
    zipper: u64,
    driver: u64,
    bottle: u64,
}

/// A canvas sack with a hammer, a zipper bag around a screwdriver and a
/// bottle of water, all in the pocket. Each put has its BN handling cost:
/// 100 moves and 1 per 20 ml.
fn tree(data: &Catalog) -> (World<'_>, Tree) {
    let mut w = world(data);
    wear(&mut w);
    let sack = carry(&mut w, "bag_canvas");
    let hammer = carry(&mut w, "hammer");
    let zipper = carry(&mut w, "bag_zipper");
    let driver = carry(&mut w, "screwdriver");
    let bottle = put(&mut w, EAST, "bottle_plastic");
    let water = data.item_kind("water_clean").unwrap();
    w.place_liquid(bottle, water, 2).unwrap();
    w.apply(Pickup(bottle));
    for (item, into, moves) in [
        (driver, zipper, 102),
        (hammer, sack, 117),
        (zipper, sack, 102),
        (bottle, sack, 125),
    ] {
        assert_eq!(w.put_in_preview(item, into), Ok(moves));
        let before = elapsed(&w);
        w.put_in(item, into).unwrap();
        assert_eq!(elapsed(&w) - before, u64::from(moves));
    }
    let tree = Tree {
        sack,
        hammer,
        zipper,
        driver,
        bottle,
    };
    (w, tree)
}

/// Acceptance 1 and 4: solids and another container go in with the BN
/// handling cost, keep their ids and come out again. Their weight adds up
/// along the parents and volume counts in a flexible bag only. The save in
/// the middle loads to the same game.
#[test]
fn a_tree_goes_in_and_comes_out_with_its_weight() {
    let data = catalog();
    let (w, t) = tree(&data);
    assert_eq!(inside(&w, t.sack), [t.hammer, t.zipper, t.driver, t.bottle]);
    assert!(w.instance(t.hammer).is_none(), "nested ids do not resolve");
    assert_eq!(w.nested_dimensions(t.zipper), Some((175_000, 50)));
    assert_eq!(w.nested_dimensions(t.bottle), Some((513_000, 500)));
    let sack = w.instance(t.sack).unwrap();
    assert_eq!(w.dimensions(sack), (1_654_000, 1900));
    assert_eq!(w.container_room(t.sack), Some((900, 15_000)));
    let coat = w.instances().find(|it| it.equipped).unwrap();
    assert_eq!(w.load().volume_ml, 1900);
    assert_eq!(w.load().weight_mg, 1_654_000 + w.dimensions(coat).0);

    let mut w = reload(&data, &w);
    assert_eq!(inside(&w, t.sack), [t.hammer, t.zipper, t.driver, t.bottle]);
    let before = elapsed(&w);
    w.take_out(t.driver).unwrap();
    assert_eq!(elapsed(&w) - before, 102);
    assert_eq!(w.instance(t.driver).unwrap().position, None);
    assert_eq!(inside(&w, t.zipper), [] as [u64; 0]);
    assert_eq!(inside(&w, t.sack), [t.hammer, t.zipper, t.bottle]);

    let mut full = tree(&data).0;
    let before = elapsed(&full);
    let report = full.empty_container(t.sack).unwrap();
    assert_eq!((report.moves, elapsed(&full) - before), (344, 344));
    assert_eq!(report.items.len(), 3);
    assert_eq!(inside(&full, t.zipper), [t.driver]);
    assert_eq!(full.count(data.item_kind("hammer").unwrap()), 1);
}

/// A wielded container counts its whole weight and no volume, and a rigid box
/// keeps its own volume whatever is inside.
#[test]
fn rigid_boxes_keep_their_volume() {
    let data = catalog();
    let mut w = world(&data);
    wear(&mut w);
    let small = carry(&mut w, "box_small");
    let hammers = [carry(&mut w, "hammer"), carry(&mut w, "hammer")];
    let before = w.load();
    for hammer in hammers {
        w.put_in(hammer, small).unwrap();
    }
    assert_eq!(w.dimensions(w.instance(small).unwrap()), (1_283_000, 1000));
    assert_eq!(w.load().weight_mg, before.weight_mg);
    assert_eq!(w.load().volume_ml, before.volume_ml - 700);
    assert_eq!(w.count(data.item_kind("hammer").unwrap()), 0);
}

/// Acceptance 1: the volume limit, also of a container that grows with its
/// content, and the cycle ban. BN has neither check, so the numbers are those
/// of CRT: equality fits.
#[test]
fn a_container_takes_no_more_than_it_holds() {
    let data = catalog();
    let mut w = world(&data);
    wear(&mut w);
    let small = carry(&mut w, "box_small");
    let hammers: Vec<_> = (0..3).map(|_| carry(&mut w, "hammer")).collect();
    w.put_in(hammers[0], small).unwrap();
    w.put_in(hammers[1], small).unwrap();
    let full = NestDenial::Full {
        free_ml: 300,
        needs_ml: 350,
    };
    assert_eq!(w.put_in_preview(hammers[2], small), Err(full));
    let before = save(&w);
    assert!(w.put_in(hammers[2], small).is_err());
    assert_eq!(save(&w), before);

    let two = carry(&mut w, "box_small");
    let bottles = [
        carry(&mut w, "bottle_plastic"),
        carry(&mut w, "bottle_plastic"),
    ];
    for bottle in bottles {
        w.put_in(bottle, two).unwrap();
    }
    assert_eq!(w.container_room(two), Some((1000, 1000)));

    // The zipper bag has room, but the box around it does not.
    let outer = carry(&mut w, "box_small");
    let bag = carry(&mut w, "bag_zipper");
    w.put_in(bag, outer).unwrap();
    let more: Vec<_> = (0..3).map(|_| carry(&mut w, "hammer")).collect();
    w.put_in(more[0], bag).unwrap();
    w.put_in(more[1], bag).unwrap();
    assert_eq!(
        w.put_in_preview(more[2], bag),
        Err(NestDenial::Full {
            free_ml: 290,
            needs_ml: 350
        })
    );
    w.take_out(bag).unwrap();
    assert!(w.put_in_preview(more[2], bag).is_ok());

    assert_eq!(w.put_in_preview(bag, bag), Err(NestDenial::Inside));
    let sack = carry(&mut w, "bag_canvas");
    w.put_in(bag, sack).unwrap();
    assert_eq!(w.put_in_preview(sack, bag), Err(NestDenial::Inside));
}

/// Acceptance 1: an item may be 23 levels down and no further. The deepest
/// chain that the rule allows saves and loads.
#[test]
fn nesting_stops_before_level_24() {
    let data = catalog();
    let mut w = world(&data);
    wear(&mut w);
    let bags: Vec<_> = (0..25).map(|_| carry(&mut w, "bag_zipper")).collect();
    for pair in bags.windows(2).take(23) {
        w.put_in(pair[0], pair[1]).unwrap();
    }
    let top = bags[23];
    assert_eq!(w.nested(top).map(|it| it.depth).max(), Some(23));
    assert_eq!(w.put_in_preview(top, bags[24]), Err(NestDenial::TooDeep));
    assert_eq!(reload(&data, &w).nested(top).count(), 23);
}

/// Acceptance 3: a player can put no solid into a bucket, a package that
/// opens for good or a digital medium, and the refusal names the reason. The
/// other refusals change nothing either.
#[test]
fn refusals_name_their_reason_and_change_nothing() {
    let data = catalog();
    let mut w = world(&data);
    wear(&mut w);
    let hammer = carry(&mut w, "hammer");
    let rock = carry(&mut w, "screwdriver");
    let sack = carry(&mut w, "bag_canvas");
    let bucket = carry(&mut w, "bucket");
    let pack = carry(&mut w, "plastic_bag_vac");
    let disk = carry(&mut w, "disk");
    let implant = put(&mut w, EAST, "implant");
    let bottle = put(&mut w, EAST, "bottle_plastic");
    let water = data.item_kind("water_clean").unwrap();
    let loose = w.place_liquid(bottle, water, 1).unwrap();
    let away = put(&mut w, FAR, "hammer");
    let coat = w.instances().find(|it| it.equipped).unwrap().id;
    let before = save(&w);
    for (item, into, reason) in [
        (hammer, rock, NestDenial::NotContainer),
        (hammer, bucket, NestDenial::Bucket),
        (hammer, pack, NestDenial::Unsealable),
        (hammer, disk, NestDenial::Digital),
        (hammer, bottle, NestDenial::HoldsLiquid),
        (implant, sack, NestDenial::CannotDrop),
        (coat, sack, NestDenial::Worn),
        (away, sack, NestDenial::OutOfReach),
        (999, sack, NestDenial::Gone),
        (loose, sack, NestDenial::Gone),
    ] {
        assert_eq!(
            w.put_in_preview(item, into),
            Err(reason.clone()),
            "{reason:?}"
        );
        assert!(w.put_in(item, into).is_err(), "{reason:?}");
    }
    assert_eq!(save(&w), before);
    w.update_item_state(rock, |s| s.conjured = Some(100))
        .unwrap();
    assert_eq!(w.put_in_preview(rock, sack), Err(NestDenial::Conjured));

    let rocket = carry(&mut w, "rocket");
    w.apply(ToggleInstance(rocket));
    assert_eq!(w.weapon_instance(), Some(rocket));
    assert_eq!(
        w.put_in_preview(rocket, sack),
        Err(NestDenial::CannotUnwield)
    );
    assert_eq!(w.weapon_instance(), Some(rocket));

    // A wielded item with no such flag leaves the hand.
    w.apply(ToggleInstance(rocket));
    w.apply(ToggleInstance(hammer));
    assert_eq!(w.weapon_instance(), Some(hammer));
    w.put_in(hammer, sack).unwrap();
    assert_eq!(w.weapon_instance(), None);
    // With solids inside, a bottle takes no drink.
    let other = put(&mut w, EAST, "bottle_plastic");
    let driver = carry(&mut w, "screwdriver");
    w.put_in(driver, other).unwrap();
    assert_eq!(w.remaining_charges(other, water), 0);
}

/// Weight and pocket room: a floor item must be liftable and a flexible bag
/// must still fit. A survivor may tidy up a full pocket. Taking out puts the
/// item down when the pockets are full, and fails on a square that takes no
/// item, with no change.
#[test]
fn pockets_and_floor_limit_both_directions() {
    let data = catalog();
    let mut w = world(&data);
    let coat = wear(&mut w);
    let sack = carry(&mut w, "bag_canvas");
    for _ in 0..13 {
        carry(&mut w, "2x4");
    }
    assert_eq!(w.load().storage_ml, 60_000);
    let floor = put(&mut w, EAST, "2x4");
    assert_eq!(w.put_in_preview(floor, sack), Err(NestDenial::NoRoom));
    let heavy = put(&mut w, EAST, "anvil");
    assert_eq!(w.put_in_preview(heavy, sack), Err(NestDenial::TooHeavy));
    let _ = coat;
    let mut full = world(&data);
    wear(&mut full);
    let box_small = carry(&mut full, "box_small");
    let hammer = carry(&mut full, "hammer");
    full.put_in(hammer, box_small).unwrap();
    for _ in 0..13 {
        carry(&mut full, "2x4");
    }
    carry(&mut full, "bag_canvas");
    carry(&mut full, "hammer");
    carry(&mut full, "hammer");
    assert!(full.load().volume_ml + 350 > full.load().storage_ml);
    full.take_out(hammer).unwrap();
    assert_eq!(full.instance(hammer).unwrap().position, Some(HERE));

    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["N...."], "fill_ter":"t_floor", "terrain":{"N":"noitem"}
    }))
    .unwrap();
    let here = Point { x: 0, y: 0 };
    let mut n = World::new(spec.build(&data).unwrap(), here).unwrap();
    n.set_survivor(Survivor::new(&data)).unwrap();
    n.enable_wave(Wave::CURRENT).unwrap();
    n.set_manual_pickup(true);
    // The survivor's own square takes no item, so supplies lie beside it.
    let beside = Point { x: 1, y: 0 };
    let near = |n: &mut World, id: &str| {
        let item = put(n, beside, id);
        n.apply(Pickup(item));
        assert!(n.instance(item).unwrap().position.is_none(), "{id}");
        item
    };
    let coat = near(&mut n, "jacket_leather");
    if !n.instance(coat).unwrap().equipped {
        n.apply(ToggleInstance(coat));
    }
    let small = near(&mut n, "box_small");
    let hammer = near(&mut n, "hammer");
    n.put_in(hammer, small).unwrap();
    for _ in 0..13 {
        near(&mut n, "2x4");
    }
    for _ in 0..5 {
        near(&mut n, "hammer");
    }
    assert!(n.load().volume_ml + 350 > n.load().storage_ml);
    let before = save(&n);
    assert_eq!(n.take_out_preview(hammer), Err(NestDenial::NoPlace));
    assert!(n.take_out(hammer).is_err());
    assert_eq!(save(&n), before);
}

/// Acceptance 2: a save may hold overfull containers, contents in an item
/// without a slot, buckets, packages and digital media. All load, keep their
/// bytes and let the player take the items out. A package that opens for good
/// becomes its opened type, and a filled bucket in the pack spills.
#[test]
fn a_save_keeps_what_no_player_could_put_there() {
    let data = catalog();
    let mut w = world(&data);
    wear(&mut w);
    let parents: Vec<_> = ["box_small", "hammer", "bucket", "plastic_bag_vac", "disk"]
        .map(|id| carry(&mut w, id))
        .into();
    let children: Vec<Vec<_>> = [2, 1, 1, 1, 1]
        .iter()
        .map(|&n| (0..n).map(|_| carry(&mut w, "2x4")).collect())
        .collect();
    // A save binds the data of packages only once something is nested, so the
    // world that the edit starts from needs one nested item of its own.
    let own = carry(&mut w, "box_small");
    let filler = carry(&mut w, "screwdriver");
    w.put_in(filler, own).unwrap();
    let mut saved = save(&w);
    for (&parent, list) in parents.iter().zip(&children) {
        for &child in list {
            stuff(&mut saved, parent, child);
        }
    }
    let mut w = load(&data, Wave::CURRENT, &saved).unwrap();
    assert_eq!(save(&w), saved);
    for (&parent, list) in parents.iter().zip(&children) {
        assert_eq!(inside(&w, parent), *list);
    }
    assert_eq!(w.container_room(parents[0]), Some((8800, 1000)));
    assert_eq!(w.dimensions(w.instance(parents[1]).unwrap()).0, 2_766_000);
    assert_eq!(
        w.put_in_preview(parents[0], parents[1]),
        Err(NestDenial::NotContainer)
    );
    w.take_out(children[1][0]).unwrap();
    assert!(w.instance(children[1][0]).is_some());

    // The bucket goes into a sack and comes out: its contents spill on the
    // square of the survivor, because BN spills a bucket that is picked up.
    let sack = carry(&mut w, "bag_canvas");
    w.put_in(parents[2], sack).unwrap();
    w.take_out(parents[2]).unwrap();
    assert_eq!(inside(&w, parents[2]), [] as [u64; 0]);
    assert_eq!(w.instance(children[2][0]).unwrap().position, Some(HERE));

    let before = elapsed(&w);
    w.take_out(children[3][0]).unwrap();
    assert_eq!(elapsed(&w) - before, 300, "BN caps the volume part at 200");
    let opened = data.item_kind("bag_plastic").unwrap();
    assert_eq!(w.instance(parents[3]).unwrap().kind, opened);
    reload(&data, &w);
}

/// A package inside another item opens too, and no more opened packages than
/// the count of a type can hold.
#[test]
fn a_nested_package_opens_when_emptied() {
    let data = catalog();
    let mut w = world(&data);
    wear(&mut w);
    let sack = carry(&mut w, "bag_canvas");
    let pack = carry(&mut w, "plastic_bag_vac");
    let hammer = carry(&mut w, "hammer");
    w.put_in(pack, sack).unwrap();
    let mut saved = save(&w);
    stuff(&mut saved, pack, hammer);
    let mut w = load(&data, Wave::CURRENT, &saved).unwrap();
    let before = elapsed(&w);
    w.empty_container(pack).unwrap();
    assert_eq!(elapsed(&w) - before, 117);
    let opened = data.item_kind("bag_plastic").unwrap();
    assert_eq!(
        w.nested(sack).map(|it| it.kind).collect::<Vec<_>>(),
        [opened]
    );
    reload(&data, &w);
}

/// Acceptance 2: the shape of a saved tree is still checked. Each bad record
/// is refused and the world that loads it stays as it was.
#[test]
fn a_bad_tree_is_refused() {
    let data = catalog();
    let mut w = world(&data);
    wear(&mut w);
    let sack = carry(&mut w, "bag_canvas");
    let hammer = carry(&mut w, "hammer");
    let bottle = put(&mut w, EAST, "bottle_plastic");
    w.place_liquid(bottle, data.item_kind("water_clean").unwrap(), 1)
        .unwrap();
    w.apply(Pickup(bottle));
    w.put_in(hammer, sack).unwrap();
    let good = save(&w);
    let broken = |edit: &dyn Fn(&mut Value)| {
        let mut saved = good.clone();
        edit(&mut saved);
        load(&data, Wave::CURRENT, &saved)
            .err()
            .map(|e| format!("{e:#}"))
    };
    let child = |saved: &mut Value| record(saved, hammer).unwrap().clone();
    for (name, edit) in [
        (
            "duplicate id",
            &(|v: &mut Value| {
                let row = child(v);
                record(v, sack).unwrap()["contents"]
                    .as_array_mut()
                    .unwrap()
                    .push(row);
            }) as &dyn Fn(&mut Value),
        ),
        ("id above the last", &|v| {
            record(v, hammer).unwrap()["object"]["id"] = json!(9999)
        }),
        ("position", &|v| {
            record(v, hammer).unwrap()["object"]["position"] = json!({"x":1,"y":0})
        }),
        ("count", &|v| {
            record(v, sack).unwrap()["object"]["count"] = json!(2)
        }),
        ("liquid and solids", &|v| stuff(v, bottle, hammer)),
        ("lit", &|v| {
            record(v, hammer).unwrap()["object"]["native"] = json!({"fuse":5})
        }),
    ] {
        assert!(broken(edit).is_some(), "{name} loaded");
    }
}

/// Acceptance 6: a campaign of 0.209.0 has no nested items. The action is
/// refused without a change, its save has no contents key, and a save that
/// has one does not load.
#[test]
fn an_earlier_campaign_does_not_change() {
    let data = catalog();
    let older = Wave::of_release("0.209.0").unwrap();
    let mut w = world_of(&data, older);
    wear(&mut w);
    let sack = carry(&mut w, "bag_canvas");
    let hammer = carry(&mut w, "hammer");
    let before = save(&w);
    assert_eq!(w.put_in_preview(hammer, sack), Err(NestDenial::Busy));
    assert!(w.put_in(hammer, sack).is_err());
    assert_eq!(save(&w), before);
    assert!(!before.to_string().contains("\"contents\""));
    let again = load(&data, older, &before).unwrap();
    assert_eq!(save(&again), before);
    let mut saved = before.clone();
    stuff(&mut saved, sack, hammer);
    let error = format!("{:#}", load(&data, older, &saved).unwrap_err());
    assert!(
        error.contains("items inside items need the rules"),
        "{error}"
    );
}

/// Acceptance 5: a container with solids is never used up as material or
/// counted as a component. A vessel with liquid is consumed by kind as before.
#[test]
fn a_filled_container_is_not_material() {
    use crt_core::crafting::{Component, RecipeCatalog, Requirements};
    let data = catalog();
    let mut w = world(&data);
    wear(&mut w);
    let small = carry(&mut w, "box_small");
    let hammer = carry(&mut w, "hammer");
    let kind = data.item_kind("box_small").unwrap();
    let recipes = RecipeCatalog::default();
    let need = Requirements {
        components: vec![vec![Component {
            id: "box_small".into(),
            count: 1,
            recoverable: true,
        }]],
        ..Default::default()
    };
    assert!(w.check_requirements(&recipes, &need, 1).is_ok());
    w.put_in(hammer, small).unwrap();
    assert!(w.check_requirements(&recipes, &need, 1).is_err());
    assert!(!w.consume(kind), "a filled box is not consumed");
    w.take_out(hammer).unwrap();
    assert!(w.consume(kind));
    let bottle = put(&mut w, EAST, "bottle_plastic");
    let water = data.item_kind("water_clean").unwrap();
    w.place_liquid(bottle, water, 1).unwrap();
    w.apply(Pickup(bottle));
    assert!(w.consume(data.item_kind("bottle_plastic").unwrap()));
}

/// A rest of a pack keeps its charges, weight and rounded volume through the
/// sack, the save and back: 7 of 20 aspirin are 7 g and 9 ml.
#[test]
fn a_part_pack_keeps_its_charges() {
    let data = catalog();
    let mut w = world(&data);
    wear(&mut w);
    let sack = carry(&mut w, "bag_canvas");
    let pills = carry(&mut w, "aspirin");
    let mut saved = save(&w);
    record(&mut saved, pills).unwrap()["loose"] = json!(7);
    let mut w = load(&data, Wave::CURRENT, &saved).unwrap();
    w.put_in(pills, sack).unwrap();
    assert_eq!(w.nested_dimensions(pills), Some((7_000, 9)));
    let mut w = reload(&data, &w);
    w.take_out(pills).unwrap();
    assert_eq!(w.pack_charges(pills), Some(7));
    assert_eq!(w.dimensions(w.instance(pills).unwrap()), (7_000, 9));
}

/// Food in a sack rots like loose food in the same place, in the pocket and on
/// the ground, for one long wait and for many short ones.
#[test]
fn nested_food_ages_like_loose_food() {
    let data = catalog();
    let start = |ground: bool| {
        let mut w = bare(&data);
        w.seed_combat(42);
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        let time = Calendar::new(0, 12, 14).unwrap();
        w.enable_environment(time, 42).unwrap();
        w.enable_settlement(time).unwrap();
        w.enable_food_temperature().unwrap();
        let sack = put(&mut w, EAST, "bag_canvas");
        let meat = [
            put(&mut w, EAST, "meat_cooked"),
            put(&mut w, EAST, "meat_cooked"),
        ];
        if !ground {
            w.apply(Pickup(sack));
            w.apply(Pickup(meat[0]));
            w.apply(Pickup(meat[1]));
        }
        w.put_in(meat[0], sack).unwrap();
        (w, meat)
    };
    for ground in [false, true] {
        let (mut long, meat) = start(ground);
        let mut short = long.clone();
        long.advance_time(3600 * 100).unwrap();
        for _ in 0..60 {
            short.advance_time(60 * 100).unwrap();
        }
        let age = |w: &mut World| {
            w.take_out(meat[0]).unwrap();
            let ages = meat.map(|id| w.food(id).unwrap().age_seconds);
            assert_eq!(ages[0], ages[1], "ground {ground}");
            ages[0]
        };
        assert_eq!(age(&mut long), age(&mut short));
    }
}
