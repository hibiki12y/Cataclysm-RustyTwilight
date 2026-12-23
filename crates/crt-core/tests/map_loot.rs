//! Items of a new map get the damage, packaging, charges and amount that BN
//! gives them. The map is drawn before the campaign enters it, so each test
//! walks a campaign into a freshly generated zone.
use crt_core::{Catalog, ItemInstance, MapSpec, Point, Survivor, Wave, World};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path, sync::OnceLock};

const AT: Point = Point { x: 5, y: 5 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn room(data: &Catalog, wave: Option<Wave>) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(12);12],"fill_ter":"t_floor"}))
            .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.seed_combat(42);
    w.enable_combat().unwrap();
    w
}

/// A campaign with the rules for guns, which change what a save accepts.
fn armory(data: &Catalog) -> World<'_> {
    let start = room(data, None);
    let mut w = World::new(start.map().clone(), start.player()).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w.prepare_gun_reliability().unwrap();
    w.enable_repair_outcomes(7).unwrap();
    w.prepare_gun_maintenance().unwrap();
    w.prepare_gun_wear().unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w
}

/// Draw `rules`, the placement keys of a map object.
fn site<'a>(data: &'a Catalog, rules: &Value, seed: u64) -> World<'a> {
    let mut object = json!({"rows":vec![".".repeat(12);12],"fill_ter":"t_floor"});
    object
        .as_object_mut()
        .unwrap()
        .extend(rules.as_object().unwrap().clone());
    let spec: MapSpec = serde_json::from_value(object).unwrap();
    let map = spec.build_populated(data, seed).unwrap();
    World::from_frontier(map, seed, Point { x: 1, y: 1 }).unwrap()
}

/// Draw `rules` and walk a campaign into the new map.
fn visit(data: &Catalog, wave: Option<Wave>, rules: Value, seed: u64) -> World<'_> {
    let mut w = room(data, wave);
    w.enter_zone("site", Some(site(data, &rules, seed)))
        .unwrap();
    w
}

/// One collection of entries, drawn `repeat` times on the test square.
fn group(entries: Value, repeat: u16) -> Value {
    json!({"place_items":[{"item":{"subtype":"collection","entries":entries},
        "x":AT.x,"y":AT.y,"chance":100,"repeat":repeat}]})
}

fn found(w: &World<'_>, id: &str) -> Vec<ItemInstance> {
    w.instances()
        .filter(|it| it.position == Some(AT) && w.item_id(it.kind) == id)
        .collect()
}

fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Save, restore into a new campaign and compare the whole state.
fn resumed<'a>(data: &'a Catalog, w: &World<'a>, rules: Value, seed: u64) -> World<'a> {
    let mut copy = room(data, w.wave());
    let saved = serde_json::from_value(state(w)).unwrap();
    copy.restore_snapshot(&saved, |_| Ok(site(data, &rules, seed)))
        .unwrap();
    assert_eq!(state(&copy), state(w));
    copy
}

fn now() -> Option<Wave> {
    Some(Wave::CURRENT)
}

/// The damage range of an entry must reach the jacket itself. Twenty draws
/// must stay between one and three levels and differ. A save keeps them.
#[test]
fn group_damage_wears_the_real_item() {
    let rules = group(json!([{"item":"jacket_leather","damage":[1,3]}]), 20);
    let w = visit(data(), now(), rules.clone(), 7);
    let coats = found(&w, "jacket_leather");
    assert_eq!(coats.len(), 20);
    let levels: BTreeSet<_> = coats
        .iter()
        .map(|c| w.armor_damage(c.id).unwrap())
        .collect();
    assert!(levels.len() > 1, "{levels:?}");
    assert!(levels.iter().all(|n| (1..=3).contains(n)), "{levels:?}");
    let copy = resumed(data(), &w, rules, 7);
    for coat in coats {
        assert_eq!(copy.armor_damage(coat.id), w.armor_damage(coat.id));
    }
}

/// A suppressor that wears out counts BN's thousandths, and a rifle whole
/// levels. Two levels of map damage must mean the same for both, and the
/// save must accept both numbers.
#[test]
fn damage_uses_the_unit_of_each_item() {
    let rules = group(
        json!([
            {"item":"filter_suppressor","damage":[2,2]},
            {"item":"ar15","damage":[2,2]}
        ]),
        1,
    );
    let mut w = armory(data());
    w.enter_zone("site", Some(site(data(), &rules, 7))).unwrap();
    let mut copy = armory(data());
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| Ok(site(data(), &rules, 7)))
        .unwrap();
    for game in [&w, &copy] {
        let part = found(game, "filter_suppressor")[0];
        assert_eq!(game.gun_mod_damage(part.id), Some((2000, 4000)));
        let gun = found(game, "ar15")[0];
        assert_eq!(game.weapon_condition(gun.id).unwrap().damage, 2);
    }
}

/// Milk fills its default jug, clean water the canteen that the entry names,
/// and cola a sealed can. None of it may lie on the floor without a vessel.
#[test]
fn liquids_come_in_their_vessel() {
    let rules = group(
        json!([
            {"item":"milk"},
            {"item":"water_clean","container-item":"canteen","charges":[2,2]},
            {"item":"cola"}
        ]),
        1,
    );
    let w = visit(data(), now(), rules.clone(), 3);
    for (vessel, liquid, charges) in [
        ("jug_plastic", "milk", None),
        ("canteen", "water_clean", Some(2)),
        ("can_drink", "cola", None),
    ] {
        assert!(found(&w, liquid).is_empty(), "{liquid}");
        let [it] = found(&w, vessel)[..] else {
            panic!("no {vessel}")
        };
        let stack = w.contents(it.id).unwrap();
        assert_eq!(w.item_id(stack.kind), liquid);
        // Without a range the liquid fills the vessel.
        let full = {
            let slot = data().item_definition(vessel).unwrap().container.unwrap();
            let def = data().item_definition(liquid).unwrap();
            def.volume_for(stack.charges + 1) > slot.capacity_ml
        };
        assert!(charges.map_or(full, |n| n == stack.charges), "{vessel}");
    }
    resumed(data(), &w, rules, 3);
}

/// Solids have no room inside another item yet. The jacket, its backpack and
/// the candle that the entry puts in must lie side by side, and crackers
/// beside the box that BN packs them in. Bandages stay one pack of uses.
#[test]
fn packed_solids_lie_beside_their_package() {
    let rules = group(
        json!([
            {"item":"jacket_leather","container-item":"backpack","contents-item":["candle"]},
            {"item":"crackers"},
            {"item":"bandages"}
        ]),
        1,
    );
    let w = visit(data(), now(), rules.clone(), 2);
    for id in [
        "jacket_leather",
        "backpack",
        "candle",
        "crackers",
        "box_small",
    ] {
        assert_eq!(found(&w, id).len(), 1, "{id}");
    }
    let uses = found(&w, "bandages").iter().map(|b| b.count).sum::<u16>();
    assert_eq!(uses, 3);
    resumed(data(), &w, rules, 2);
}

/// The charges range must set the load of a candle and the size of a snack,
/// and must stay inside its bounds. A tool keeps at most its capacity.
#[test]
fn charges_reach_tools_and_food() {
    let rules = group(
        json!([
            {"item":"candle","charges":[10,60]},
            {"item":"matches","charges":[500,900]},
            {"item":"chips","charges":[1,2]}
        ]),
        12,
    );
    let w = visit(data(), now(), rules.clone(), 11);
    let loads: BTreeSet<_> = found(&w, "candle")
        .iter()
        .map(|c| w.tool_charges(c.id).unwrap())
        .collect();
    assert!(loads.len() > 1 && loads.iter().all(|n| (10..=60).contains(n)));
    assert!(found(&w, "matches")
        .iter()
        .all(|m| w.tool_charges(m.id) == Some(20)));
    let eaten = found(&w, "chips");
    assert!(!eaten.is_empty() && eaten.len() < 12);
    resumed(data(), &w, rules, 11);
}

/// Three draws of nails on one square form one pile with the sum of their
/// charges, as map::add_item_or_charges does. Damaged jackets stay apart.
#[test]
fn equal_stacks_on_a_square_become_one() {
    let rules = group(
        json!([
            {"item":"223","charges":[10,10]},
            {"item":"223","charges":[7,7]},
            {"item":"jacket_leather","damage":[1,3]}
        ]),
        3,
    );
    let mut w = visit(data(), now(), rules.clone(), 5);
    w.enable_ranged().unwrap();
    let [pile] = found(&w, "223")[..] else {
        panic!("rounds lie apart")
    };
    assert_eq!(w.loose_rounds(pile.id), Some(51));
    assert_eq!(found(&w, "jacket_leather").len(), 3);
}

fn rated(options: &[(&str, f64)]) -> Catalog {
    let mut rows = json!([
        {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
        {"type":"TOOL","id":"saw","name":"saw","weight":"1 kg","volume":"1 L"},
        {"type":"BOOK","id":"novel","name":"novel","weight":"1 kg","volume":"1 L"},
        {"type":"GENERIC","id":"doll","category":"toys","name":"doll","weight":"1 kg","volume":"1 L"}
    ]);
    rows.as_array_mut().unwrap().extend(options.iter().map(
        |(name, value)| json!({"type":"EXTERNAL_OPTION","name":name,"stype":"float","value":value}),
    ));
    Catalog::from_json(&rows.to_string()).unwrap()
}

/// Compare the amounts of the same map under different options. The global
/// rate scales everything, and a category rate only its own category, whether
/// the data names the category or BN derives it from the type.
#[test]
fn spawn_rates_scale_the_amounts() {
    let rules = group(
        json!([{"item":"saw"},{"item":"novel"},{"item":"doll"}]),
        200,
    );
    let count = |options: &[(&str, f64)]| {
        let data = rated(options);
        let w = visit(&data, now(), rules.clone(), 9);
        ["saw", "novel", "doll"].map(|id| found(&w, id).iter().map(|i| i.count).sum::<u16>())
    };
    assert_eq!(count(&[]), [200; 3]);
    assert_eq!(count(&[("ITEM_SPAWNRATE", 0.0)]), [0; 3]);
    assert_eq!(count(&[("ITEM_SPAWNRATE", 2.0)]), [400; 3]);
    let half = count(&[("ITEM_SPAWNRATE", 0.5)]);
    assert!(half.iter().all(|n| (70..130).contains(n)), "{half:?}");
    assert_eq!(
        count(&[("SPAWN_RATE_tools", 0.0), ("SPAWN_RATE_toys", 3.0)]),
        [0, 200, 600]
    );
    let books = count(&[("SPAWN_RATE_books", 0.25)]);
    assert!(books[0] == 200 && (25..80).contains(&books[1]), "{books:?}");
}

/// A certain jmapgen_spawn_item ignores the global rate in BN, but not the
/// rate of its category. A bare item in place_items obeys only the global one.
#[test]
fn single_item_rules_choose_their_rates() {
    let at = |rule: Value| {
        let mut row = json!({"x":AT.x,"y":AT.y});
        row.as_object_mut()
            .unwrap()
            .extend(rule.as_object().unwrap().clone());
        json!([row])
    };
    let single = json!({"place_item":at(json!({"item":"saw","amount":4}))});
    let bare = json!({"place_items":at(json!({"item":"saw","chance":100}))});
    for (name, value, one, other) in [
        ("ITEM_SPAWNRATE", 0.0, 4, 0),
        ("SPAWN_RATE_tools", 0.0, 0, 1),
        ("SPAWN_RATE_tools", 2.0, 8, 1),
    ] {
        let data = rated(&[(name, value)]);
        let count = |rules: &Value| {
            let w = visit(&data, now(), rules.clone(), 1);
            found(&w, "saw").iter().map(|i| i.count).sum::<u16>()
        };
        assert_eq!(
            (count(&single), count(&bare)),
            (one, other),
            "{name} {value}"
        );
    }
}

/// A campaign of 0.208.0 and one without a wave must find the bare items of
/// the generated map, unit by unit, with no new state and no rates.
#[test]
fn earlier_campaigns_keep_the_bare_loot() {
    let rules = group(
        json!([
            {"item":"jacket_leather","damage":[1,3]},
            {"item":"milk"},
            {"item":"candle","charges":[10,60]},
            {"item":"223","charges":[10,10]}
        ]),
        4,
    );
    for wave in [None, Some(Wave::of_release("0.208.0").unwrap())] {
        let w = visit(data(), wave, rules.clone(), 7);
        for id in ["jacket_leather", "milk", "candle", "223"] {
            let all = found(&w, id);
            assert_eq!(all.iter().map(|i| i.count).sum::<u16>(), 4, "{id}");
            for it in all {
                assert_eq!(w.armor_damage(it.id).unwrap_or(0), 0);
                assert_eq!(w.tool_charges(it.id).unwrap_or(100), 100);
                assert!(w.contents(it.id).is_none());
            }
        }
        assert!(found(&w, "jug_plastic").is_empty());
        resumed(data(), &w, rules.clone(), 7);
    }
}

/// What a sweep saw. A skipped map was not checked.
struct Sweep {
    worn: usize,
    filled: usize,
    skipped: usize,
}

/// Enter every `step`-th real map with a new campaign, save there and load
/// the save. Count the damaged objects and the full vessels.
fn sweep(step: usize) -> Sweep {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (data, maps) = Catalog::load_with_maps(&root).unwrap();
    let base = armory(&data);
    let mut seen = Sweep {
        worn: 0,
        filled: 0,
        skipped: 0,
    };
    for (n, id) in maps.ids().enumerate().step_by(step) {
        let open = || World::from_sector(maps.build_populated(&data, id, n as u64)?, n as u64);
        let mut w = base.clone();
        if !open().is_ok_and(|site| w.enter_zone("site", Some(site)).is_ok()) {
            seen.skipped += 1;
            continue;
        }
        let mut copy = base.clone();
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| open())
            .unwrap_or_else(|e| panic!("{id}: {e:#}"));
        assert_eq!(state(&copy), state(&w), "{id}");
        for it in w.instances() {
            seen.worn += usize::from(w.armor_damage(it.id).is_some_and(|n| n > 0));
            seen.filled += usize::from(w.contents(it.id).is_some());
        }
    }
    seen
}

/// Real item groups combine rules that no small example has. A save on a
/// sample of real maps must load again. Damaged clothing is too rare on maps
/// for this sample, so only the full sweep below asks for it.
#[test]
fn real_maps_can_be_saved_with_their_new_loot() {
    let seen = sweep(40);
    assert!(seen.filled > 0);
    // Every map of the sample can be built and entered.
    assert_eq!(seen.skipped, 0);
}

/// The same check for every indexed map.
#[test]
#[ignore = "extended save sweep of all indexed maps"]
fn all_real_maps_can_be_saved_with_their_new_loot() {
    let Sweep {
        worn,
        filled,
        skipped,
    } = sweep(1);
    assert!(worn > 0 && filled > 0, "{worn} {filled}");
    // 25 indexed maps cannot be built on their own. More would leave maps
    // without this check.
    assert!(skipped <= 25, "{skipped}");
}
