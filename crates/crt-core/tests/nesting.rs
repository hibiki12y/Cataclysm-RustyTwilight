//! Solid items inside containers: put in, take out, limits, weight and saves.

use crt_core::{
    vehicles::{Cooling, VehicleAction},
    Action::{EquipPickup, Pickup, ToggleInstance},
    Calendar, Catalog, Direction, MapSpec, NestDenial, Outcome, PickupGear, PickupProblem, Point,
    Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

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
        json!({"type":"ARMOR","id":"shield_wooden","covers":["arm_either","hand_either"],"coverage":90,
            "material_thickness":3,"encumbrance":15,"weight":"3 kg","volume":"3 L","flags":["RESTRICT_HANDS"]}),
        json!({"type":"GENERIC","id":"club_box","copy-from":"box_small","bashing":1,"weight":"3158999 mg","volume":"1 L"}),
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
fn world_of(data: &Catalog, wave: Wave) -> World<'_> {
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
    // A wielded container counts its whole weight and no volume.
    let club = carry(&mut w, "club_box");
    let hammer = carry(&mut w, "hammer");
    w.put_in(hammer, club).unwrap();
    let carried = w.load();
    w.apply(ToggleInstance(club));
    assert_eq!(w.weapon_instance(), Some(club));
    assert_eq!(w.load().weight_mg, carried.weight_mg);
    assert_eq!(w.load().volume_ml, carried.volume_ml - 1000);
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
    let puddle = put(&mut w, EAST, "water_clean");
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
        // The id of the water in the bottle is not an item of its own.
        (loose, sack, NestDenial::Gone),
        (puddle, sack, NestDenial::Liquid),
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
    // An imported item can be lit before the game has registered its fuse.
    w.update_item_state(rock, |s| {
        s.conjured = None;
        s.fuse = Some(5);
    })
    .unwrap();
    assert_eq!(w.put_in_preview(rock, sack), Err(NestDenial::Lit));
    w.update_item_state(rock, |s| s.fuse = None).unwrap();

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

/// Weight and pocket room: a floor item must be liftable in games of release
/// 0.211.0 and older, and a flexible bag must still fit. A survivor may tidy up a full pocket. Taking out puts the
/// item down when the pockets are full, and fails on a square that takes no
/// item, with no change.
#[test]
fn pockets_and_floor_limit_both_directions() {
    let data = catalog();
    let mut w = world_of(&data, Wave::of_release("0.211.0").unwrap());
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

/// BN asks before a filled bucket goes into storage. What: the answers to that
/// question. Why: a pickup used to pour the planks out without a word. How:
/// spill one bucket into a coat with room, take another one in the hands, where
/// it keeps its plank, and stow it, which empties it. A third goes with too
/// little room for its plank, which then stays on the ground.
#[test]
fn a_filled_bucket_is_spilled_or_held() {
    let data = catalog();
    let filled = || {
        let mut w = world(&data);
        wear(&mut w);
        let own = carry(&mut w, "box_small");
        let filler = carry(&mut w, "screwdriver");
        w.put_in(filler, own).unwrap();
        let bucket = put(&mut w, EAST, "bucket");
        let plank = put(&mut w, EAST, "2x4");
        let mut saved = save(&w);
        stuff(&mut saved, bucket, plank);
        let w = load(&data, Wave::CURRENT, &saved).unwrap();
        assert_eq!(inside(&w, bucket), [plank]);
        (w, bucket, plank)
    };
    let (mut w, bucket, plank) = filled();
    assert_eq!(w.pickup_problem(bucket), Some(PickupProblem::Filled));
    assert_eq!(w.pickup_problem(plank), None);
    assert_eq!(w.first_content(bucket), data.item_kind("2x4"));
    let spill = w.apply(EquipPickup(bucket, PickupGear::Spill));
    assert!(matches!(spill, Outcome::PickedUp(_)), "{spill:?}");
    assert!(inside(&w, bucket).is_empty());
    for id in [bucket, plank] {
        assert_eq!(w.instance(id).unwrap().position, None);
    }
    reload(&data, &w);

    let (mut w, bucket, plank) = filled();
    let held = w.apply(EquipPickup(bucket, PickupGear::Wield));
    assert!(matches!(held, Outcome::Wielded(_)), "{held:?}");
    assert_eq!(w.weapon_instance(), Some(bucket));
    let mut w = reload(&data, &w);
    assert_eq!(inside(&w, bucket), [plank]);
    assert!(w.stow_spills(bucket));
    w.apply(ToggleInstance(bucket));
    assert_eq!(w.weapon_instance(), None);
    assert!(inside(&w, bucket).is_empty());
    assert_eq!(w.instance(plank).unwrap().position, Some(HERE));
    reload(&data, &w);

    // Sixty litres of pockets hold the bucket, but not the plank as well.
    let (mut w, bucket, plank) = filled();
    while w.load().volume_ml + 5000 + 4400 <= w.load().storage_ml {
        carry(&mut w, "box_small");
    }
    w.apply(EquipPickup(bucket, PickupGear::Spill));
    assert_eq!(w.instance(bucket).unwrap().position, None);
    assert_eq!(w.instance(plank).unwrap().position, Some(HERE));
    reload(&data, &w);

    // BN disables the choice when the empty bucket does not fit either.
    let (mut w, bucket, _) = filled();
    while w.load().volume_ml + 5000 <= w.load().storage_ml {
        carry(&mut w, "box_small");
    }
    assert_eq!(w.pickup_problem(bucket), Some(PickupProblem::Filled));
    let spill = w.pickup_equip_preview(bucket, PickupGear::Spill);
    assert_eq!(spill, Outcome::NoStorage);
}

/// BN's automatic pickup leaves a filled bucket without a question. Step on
/// one filled and one empty bucket with a rule for buckets: only the empty one
/// may go into the coat, and the other keeps its plank.
#[test]
#[cfg(feature = "test-fixtures")]
fn automatic_pickup_leaves_a_filled_bucket() {
    let data = catalog();
    let mut w = world(&data);
    wear(&mut w);
    let own = carry(&mut w, "box_small");
    let filler = carry(&mut w, "screwdriver");
    w.put_in(filler, own).unwrap();
    let [full, empty] = ["bucket", "bucket"].map(|id| put(&mut w, EAST, id));
    let plank = put(&mut w, EAST, "2x4");
    w.nest_test_item(plank, full);
    w.set_auto_pickup_enabled(true).unwrap();
    w.add_pickup_rule(crt_core::PickupRule {
        pattern: "bucket".into(),
        enabled: true,
        ..Default::default()
    })
    .unwrap();
    let step = w.apply(crt_core::Action::Step(Direction::East));
    assert_eq!(step, Outcome::Moved);
    assert_eq!(w.instance(empty).unwrap().position, None);
    assert_eq!(w.instance(full).unwrap().position, Some(EAST));
    assert_eq!(inside(&w, full), [plank]);
}

/// A package inside another item opens too. A unit test beside the rule fills
/// the count of the opened type, which play cannot do.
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
    let opened = data.item_kind("bag_plastic").unwrap();
    let before = elapsed(&w);
    w.empty_container(pack).unwrap();
    assert_eq!(elapsed(&w) - before, 117);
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
    // Restore into a game that is under way. It must stay as it was.
    let broken = |good: &Value, edit: &dyn Fn(&mut Value)| {
        let mut saved = good.clone();
        edit(&mut saved);
        let mut live = world(&data);
        let before = save(&live);
        let error = serde_json::from_value(saved)
            .map_err(anyhow::Error::from)
            .and_then(|s| live.restore_snapshot(&s, |_| Ok(bare(&data))))
            .expect_err("a bad tree loaded");
        assert_eq!(save(&live), before);
        format!("{error:#}")
    };
    let child = |saved: &mut Value| record(saved, hammer).unwrap().clone();
    type Edit<'a> = &'a dyn Fn(&mut Value);
    let cases: [(&str, &str, Edit); 6] = [
        ("duplicate id", "overlapping or unallocated", &|v| {
            let row = child(v);
            record(v, sack).unwrap()["contents"]
                .as_array_mut()
                .unwrap()
                .push(row);
        }),
        ("id above the last", "overlapping or unallocated", &|v| {
            record(v, hammer).unwrap()["object"]["id"] = json!(9999)
        }),
        ("position", "invalid item inside another", &|v| {
            record(v, hammer).unwrap()["object"]["position"] = json!({"x":1,"y":0})
        }),
        ("count", "invalid item with contents", &|v| {
            record(v, sack).unwrap()["object"]["count"] = json!(2)
        }),
        ("liquid and solids", "invalid item with contents", &|v| {
            stuff(v, bottle, hammer)
        }),
        ("lit", "lit explosive", &|v| {
            record(v, hammer).unwrap()["object"]["native"] = json!({"fuse":5})
        }),
    ];
    for (name, reason, edit) in cases {
        let error = broken(&good, edit);
        assert!(error.contains(reason), "{name}: {error}");
    }

    // 23 bags inside each other load, and one more level does not.
    let mut w = world(&data);
    wear(&mut w);
    let bags: Vec<_> = (0..25).map(|_| carry(&mut w, "bag_zipper")).collect();
    for pair in bags.windows(2).take(23) {
        w.put_in(pair[0], pair[1]).unwrap();
    }
    let deep = save(&w);
    let error = broken(&deep, &|v| stuff(v, bags[0], bags[24]));
    assert!(error.contains("nested too deep"), "{error}");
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

/// Acceptance 6: a game without nested items binds the same item data as
/// before there were any. The number was taken with the code of the trunk at
/// eaf01f50cc, which had no nesting, for this same 0.209.0 game.
#[test]
fn an_earlier_campaign_keeps_its_rules_number() {
    let data = catalog();
    let mut w = world_of(&data, Wave::of_release("0.209.0").unwrap());
    wear(&mut w);
    carry(&mut w, "bag_canvas");
    carry(&mut w, "hammer");
    let bottle = put(&mut w, EAST, "bottle_plastic");
    let water = data.item_kind("water_clean").unwrap();
    w.place_liquid(bottle, water, 1).unwrap();
    w.apply(Pickup(bottle));
    assert_eq!(
        save(&w)["item_rules"],
        json!(13_145_959_737_179_252_793_u64)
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

/// A shield that restricts the hands leaves a wielded container in one hand.
/// A content that makes it two-handed (above 8 * 4 * 113 g) is refused.
#[test]
fn a_shield_keeps_a_wielded_container_light() {
    let data = catalog();
    let mut w = world(&data);
    wear(&mut w);
    let shield = carry(&mut w, "shield_wooden");
    w.apply(ToggleInstance(shield));
    assert!(w.instance(shield).unwrap().equipped);
    let club = carry(&mut w, "club_box");
    let hammer = carry(&mut w, "hammer");
    let driver = carry(&mut w, "screwdriver");
    w.apply(ToggleInstance(club));
    assert_eq!(w.weapon_instance(), Some(club));
    // 3,724,999 mg with the hammer, and 170 g more with the screwdriver.
    w.put_in(hammer, club).unwrap();
    let before = save(&w);
    assert_eq!(w.put_in_preview(driver, club), Err(NestDenial::HandsBusy));
    assert!(w.put_in(driver, club).is_err());
    assert_eq!(save(&w), before);
}

/// A weapon that breaks puts its direct contents on the square of the
/// survivor. A bag among them keeps what is inside, and the save agrees with
/// the floor after they are picked up again.
#[test]
fn a_broken_weapon_spills_its_contents() {
    let data = catalog();
    let mut w = world(&data);
    wear(&mut w);
    let club = carry(&mut w, "club_box");
    let hammer = carry(&mut w, "hammer");
    let bag = carry(&mut w, "bag_zipper");
    let driver = carry(&mut w, "screwdriver");
    w.put_in(driver, bag).unwrap();
    w.put_in(hammer, club).unwrap();
    w.put_in(bag, club).unwrap();
    w.apply(ToggleInstance(club));
    for _ in 0..100 {
        if w.damage_weapon(club) != Some(false) {
            break;
        }
    }
    assert!(w.instance(club).is_none(), "the box did not break");
    for id in [hammer, bag] {
        assert_eq!(w.instance(id).unwrap().position, Some(HERE));
    }
    assert_eq!(inside(&w, bag), [driver]);
    let mut w = reload(&data, &w);
    for id in [hammer, bag] {
        w.apply(Pickup(id));
        assert_eq!(w.instance(id).unwrap().position, None);
    }
    let w = reload(&data, &w);
    assert_eq!(inside(&w, bag), [driver]);
    assert_eq!(w.count(data.item_kind("hammer").unwrap()), 1);
}

/// The whole BN data, for a truck with a cargo box and a fridge.
fn bn() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_for_mission(&root).unwrap()
    })
}

fn yard() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(40);32],"fill_ter":"t_pavement"}))
            .unwrap();
    World::new(spec.build(bn()).unwrap(), Point { x: 9, y: 9 }).unwrap()
}

/// A summer day, a survivor and the food clock, so that food ages at a rate
/// that the place decides.
fn summer() -> World<'static> {
    let mut w = yard();
    w.set_manual_pickup(true);
    let calendar = Calendar::new(45, 12, 30).unwrap();
    w.set_survivor(Survivor::new(bn())).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(calendar, 42).unwrap();
    w.enable_food_temperature().unwrap();
    w.enable_vehicles(bn().vehicle_catalog().unwrap(), calendar)
        .unwrap();
    w.enable_vehicle_refrigeration().unwrap();
    w
}

fn resume(w: &World) -> World<'static> {
    let mut copy = summer();
    let saved = serde_json::from_value(save(w)).unwrap();
    copy.restore_snapshot(&saved, |_| Ok(yard())).unwrap();
    assert_eq!(save(&copy), save(w));
    copy
}

/// The saved age of an item: its birth and its temperature corrections.
fn age(w: &World, id: u64) -> (Value, Value) {
    let mut saved = save(w);
    let row = record(&mut saved, id).expect("saved item");
    (
        row["object"]["born_at"].clone(),
        row["object"]["rot_delta"].clone(),
    )
}

/// Acceptance 2 and food: meat in a sack has the same birth and temperature
/// corrections as meat beside the sack: in the pocket, on the floor, on a
/// parked floor, in a cargo box and in a fridge with and without power. The
/// summer makes the corrections differ from zero. Each place is saved and
/// loaded, for one long wait and for short ones. Outside the cargo the meat
/// then comes out.
#[test]
fn nested_food_ages_like_loose_food() {
    #[derive(Clone, Copy, Debug)]
    enum Place {
        Pocket,
        Floor,
        Parked,
        Cargo,
        Fridge,
        Unpowered,
    }
    use Place::*;
    for place in [Pocket, Floor, Parked, Cargo, Fridge, Unpowered] {
        let mut w = summer();
        let cargo = matches!(place, Cargo | Fridge | Unpowered);
        if cargo {
            w.spawn_vehicle("food_truck", Point { x: 14, y: 10 }, Direction::East, 50)
                .unwrap();
        }
        let item =
            |w: &mut World, id: &str| w.give_starting_item(bn().item_kind(id).unwrap()).unwrap();
        let sack = item(&mut w, "bag_canvas");
        let inner = item(&mut w, "meat_cooked");
        let loose = item(&mut w, "meat_cooked");
        w.put_in(inner, sack).unwrap();
        if matches!(place, Floor | Parked) {
            for id in [sack, loose] {
                let drop = crt_core::Action::Drop {
                    id,
                    count: 1,
                    position: w.player(),
                };
                w.apply(drop);
                assert!(w.instance(id).unwrap().position.is_some(), "{place:?}");
            }
        }
        if cargo {
            let name = if matches!(place, Cargo) {
                "box"
            } else {
                "minifridge"
            };
            let part = w.cargo_holds(1);
            let part = part.iter().find(|h| h.name == name).unwrap().part;
            for item in [sack, loose] {
                w.vehicle_action(1, VehicleAction::StoreAt { item, part })
                    .unwrap();
            }
            if !matches!(place, Cargo) {
                w.vehicle_action(1, VehicleAction::ToggleCooling(Cooling::Fridge))
                    .unwrap();
            }
            if matches!(place, Unpowered) {
                let mut saved = save(&w);
                saved["vehicles"]["vehicles"][0]["battery_j"] = json!(100);
                let mut copy = summer();
                copy.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| Ok(yard()))
                    .unwrap();
                w = copy;
            }
        }
        if matches!(place, Parked) {
            w.enter_zone("forest", Some(yard())).unwrap();
        }
        let mut short = w.clone();
        w.advance_time(3600 * 100).unwrap();
        for _ in 0..60 {
            short.advance_time(60 * 100).unwrap();
        }
        let loose_age = age(&w, loose);
        assert_ne!(loose_age.1, Value::Null, "{place:?} has no correction");
        assert_eq!(age(&w, inner), loose_age, "{place:?}");
        assert_eq!(age(&short, inner), age(&short, loose), "{place:?} short");
        assert_eq!(age(&short, inner), loose_age, "{place:?} steps");
        let mut w = if matches!(place, Parked) {
            let mut copy = summer();
            let saved = serde_json::from_value(save(&w)).unwrap();
            copy.restore_snapshot(&saved, |_| Ok(yard())).unwrap();
            assert_eq!(save(&copy), save(&w));
            copy.enter_zone("valley", None).unwrap();
            copy
        } else {
            resume(&w)
        };
        // Cargo is out of reach until it is retrieved, so the meat stays in.
        if cargo {
            assert_eq!(age(&w, inner), loose_age, "{place:?} loaded");
        } else {
            w.take_out(inner).unwrap();
            assert_eq!(age(&w, inner).0, loose_age.0, "{place:?}");
        }
    }
}

/// An interrupted repair of a bat that goes into a sack is saved and loaded.
/// It cannot go on inside the sack, and goes on with the work done after the
/// bat comes out.
#[test]
fn a_nested_workshop_job_is_saved_and_goes_on() {
    use crt_core::{character::CharacterProfile, crafting::ItemWork, Item};
    let data = bn();
    let recipes = data.recipe_catalog().unwrap();
    let mut start = yard();
    let mut profile = CharacterProfile::valley(Survivor::new(data), 0);
    profile.skills.insert("fabrication".into(), 6);
    start.set_survivor(profile.survivor(data)).unwrap();
    start.enable_wave(Wave::CURRENT).unwrap();
    start.enable_training(&profile).unwrap();
    start.enable_repair_outcomes(61).unwrap();
    start.set_manual_pickup(true);
    let mut w = start.clone();
    let bat = w.give_starting_item(Item::Bat).unwrap();
    let beside = Point { x: 10, y: 9 };
    let kit = w.place_single_by_id(beside, "misc_repairkit").unwrap();
    w.set_initial_charge(kit, 50).unwrap();
    w.place_item_by_id(beside, "splinter", 6).unwrap();
    let jacket = w.place_single_by_id(beside, "jacket_leather").unwrap();
    let sack = w.place_single_by_id(beside, "bag_canvas").unwrap();
    w.apply(Pickup(jacket));
    if !w.instance(jacket).unwrap().equipped {
        w.apply(ToggleInstance(jacket));
    }
    for _ in 0..2 {
        assert_eq!(w.damage_weapon(bat), Some(false));
    }
    w.apply(Pickup(sack));
    let first = w
        .item_work_for(recipes, bat, ItemWork::Repair, 999, &Default::default())
        .unwrap();
    assert!(!first.completed);
    w.put_in(bat, sack).unwrap();
    let mut copy = start.clone();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&copy), save(&w));
    assert!(copy.item_work(recipes, bat, ItemWork::Repair).is_err());
    copy.take_out(bat).unwrap();
    let end = copy.item_work(recipes, bat, ItemWork::Repair).unwrap();
    assert_eq!((end.moves, end.completed), (1, true));
}
