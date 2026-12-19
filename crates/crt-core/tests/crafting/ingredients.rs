//! Use the same item, recipe and workshop loaders as a campaign. The custom
//! reversible ration lets one test recover individually aged ingredients.
use super::*;
use crt_core::{crafting::ItemWork, Freshness, Survivor};
use serde_json::Value;

fn kitchen(enabled: bool) -> World<'static> {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    let data = CATALOG.get_or_init(|| {
        let rows=json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
            {"type":"COMESTIBLE","id":"apple","comestible_type":"FOOD","weight":"100 g","volume":"100 ml","spoils_in":"4 hours","calories":20},
            {"type":"COMESTIBLE","id":"pear","copy-from":"apple","spoils_in":"1 hour"},
            {"type":"COMESTIBLE","id":"jam","copy-from":"apple","spoils_in":"6 hours"},
            {"type":"COMESTIBLE","id":"drink","copy-from":"pear","comestible_type":"DRINK","phase":"liquid","charges":1},
            {"type":"COMESTIBLE","id":"syrup","copy-from":"drink","spoils_in":"2 hours"},
            {"type":"CONTAINER","id":"jar","weight":"10 g","volume":"500 ml","contains":"500 ml","seals":true,"watertight":true},
            {"type":"GENERIC","id":"ration","weight":"10 g","volume":"10 ml"},
            {"type":"recipe","result":"jam","time":"1 s","components":[[["apple",1]],[["pear",1]]],"byproducts":[["pear",1]]},
            {"type":"recipe","result":"syrup","time":"1 s","components":[[["drink",1]]]},
            {"type":"recipe","result":"syrup","id_suffix":"jar","time":"1 s","contained":true,"container":"jar","components":[[["drink",1]]]},
            {"type":"recipe","result":"ration","time":"1 s","reversible":true,"components":[[["apple",1]],[["pear",1]]]},
            {"type":"uncraft","result":"pear","time":"1 s","components":[[["apple",1]]]}
        ]);
        let dir=std::env::temp_dir().join(format!("crt-cooking-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file=dir.join("ingredients.json");
        std::fs::write(&file,rows.to_string()).unwrap();
        let data=Catalog::load_for_mission(&dir).unwrap();
        data.recipe_catalog().unwrap();
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
        data
    });
    let mut w = fresh(data, "t_floor");
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_needs().unwrap();
    w.enable_repair_outcomes(42).unwrap();
    if enabled {
        w.enable_ingredient_age().unwrap();
        assert!(w.enable_ingredient_age().is_err());
    }
    w
}

fn age(w: &World<'_>, id: u64) -> u64 {
    w.food(id).unwrap().age_seconds
}
fn reload(w: &World<'_>) -> World<'static> {
    let mut restored = kitchen(true);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&restored), bytes(w));
    restored
}

/// The younger pear has used more of its shorter shelf life than the apple.
/// Resume during cooking and compare the jam and its shorter-lived byproduct.
#[test]
fn the_largest_fraction_reaches_products_and_byproducts() {
    let mut w = kitchen(true);
    let recipes = w.map().catalog().recipe_catalog().unwrap();
    let apple = w.place_single_by_id(pos(1), "apple").unwrap();
    w.advance_time(30_000).unwrap();
    let pear = w.place_single_by_id(pos(1), "pear").unwrap();
    w.advance_time(19_900).unwrap();
    assert_eq!((age(&w, apple), age(&w, pear)), (499, 199));
    let before = bytes(&w);
    w.craft_preview(recipes, "jam", 1).unwrap();
    assert_eq!(before, bytes(&w));
    let mut split = w.clone();
    split.craft_for(recipes, "jam", 1, 55).unwrap();
    let mut split = reload(&split);
    let result = w.craft(recipes, "jam", 1).unwrap();
    split.craft(recipes, "jam", 1).unwrap();
    assert_eq!(bytes(&split), bytes(&w));
    assert_eq!(age(&w, result.produced[0]), 1200);
    assert_eq!(age(&w, result.byproducts[0]), 200);
    let mut restored = reload(&w);
    restored.advance_time(100).unwrap();
    assert_eq!(age(&restored, result.produced[0]), 1201);
}

/// A refill must mix the incoming age with the old charges by volume.
/// A packaged result gets a distinct jar and the undiluted ingredient age.
#[test]
fn drinks_use_their_contents_and_mix_only_the_new_portion() {
    for packaged in [false, true] {
        let mut w = kitchen(true);
        let data = w.map().catalog();
        let recipes = data.recipe_catalog().unwrap();
        let cup = w.place_single_by_id(pos(1), "jar").unwrap();
        let liquid = w
            .place_liquid(cup, data.item_kind("drink").unwrap(), 2)
            .unwrap();
        w.advance_time(9_900).unwrap();
        let other = w.place_single_by_id(pos(1), "jar").unwrap();
        let existing = w
            .place_liquid(other, data.item_kind("syrup").unwrap(), 1)
            .unwrap();
        let report = w
            .craft(recipes, if packaged { "syrup_jar" } else { "syrup" }, 1)
            .unwrap();
        assert_eq!(report.consumption.components[0].id, liquid);
        assert_eq!(w.contents(cup).unwrap().charges, 1);
        assert_eq!(age(&w, cup), 100);
        if packaged {
            let jar = w
                .instances()
                .find(|x| w.contents(x.id).is_some_and(|c| c.id == report.produced[0]))
                .unwrap()
                .id;
            assert_ne!(jar, other);
            assert_eq!(age(&w, jar), 200);
            assert_eq!(age(&w, other), 1);
        } else {
            assert_eq!(report.produced, [existing]);
            assert_eq!(w.contents(other).unwrap().charges, 2);
            assert_eq!(age(&w, other), 100);
            w.advance_time(50).unwrap();
            assert_eq!(age(&w, other), 101);
        }
        reload(&w);
    }
}

/// A stored component stays frozen while inside an item. Check both original
/// ages, rejection of impossible ages, and the old campaign's fresh returns.
#[test]
fn disassembly_preserves_individual_ages_and_rejects_tampering() {
    for enabled in [true, false] {
        let mut w = kitchen(enabled);
        let recipes = w.map().catalog().recipe_catalog().unwrap();
        w.place_single_by_id(pos(1), "apple").unwrap();
        w.advance_time(12300).unwrap();
        w.place_single_by_id(pos(1), "pear").unwrap();
        w.advance_time(4000).unwrap();
        let id = w.craft(recipes, "ration", 1).unwrap().produced[0];
        assert_eq!(w.crafted_from(id), Some("ration"));
        w.advance_time(400_000).unwrap();
        let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let mut other = kitchen(!enabled);
        assert!(other
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .is_err());
        if enabled {
            w = reload(&w);
            for invalid in [json!(3601), Value::Null] {
                let mut broken = saved.clone();
                let age = broken
                    .pointer_mut("/zones/0/ground/0/object/provenance/parts/1/0/age_seconds")
                    .unwrap();
                assert_eq!(*age, 41);
                *age = invalid;
                let mut start = kitchen(true);
                let before = bytes(&start);
                assert!(start
                    .restore_snapshot(&serde_json::from_value(broken).unwrap(), |_| unreachable!())
                    .is_err());
                assert_eq!(bytes(&start), before);
            }
        }
        let returned = w.item_work(recipes, id, ItemWork::Dismantle).unwrap();
        let ages: Vec<_> = returned.produced.iter().map(|&id| age(&w, id)).collect();
        assert_eq!(ages, if enabled { vec![164, 41] } else { vec![0, 0] });
        if enabled {
            reload(&w);
        }
    }
}

/// Reject dismantling a spoiled food before using tools, time, or randomness.
#[test]
fn a_spoiled_fruit_cannot_be_turned_into_a_fresh_component() {
    let mut w = kitchen(true);
    let recipes = w.map().catalog().recipe_catalog().unwrap();
    let pear = w.place_single_by_id(pos(1), "pear").unwrap();
    w.advance_time(360100).unwrap();
    assert_eq!(w.food(pear).unwrap().freshness, Freshness::Rotten);
    let before = bytes(&w);
    assert!(w.item_work(recipes, pear, ItemWork::Dismantle).is_err());
    assert_eq!(bytes(&w), before);
}
