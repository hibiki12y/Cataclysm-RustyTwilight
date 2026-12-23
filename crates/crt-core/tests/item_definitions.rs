//! Verify data-driven item definitions independently of individual placements.

use std::path::Path;

use crt_core::{Catalog, Item};
use serde_json::{json, Value};

fn catalog(items: Vec<Value>) -> anyhow::Result<Catalog> {
    let mut records =
        vec![json!({"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":"."})];
    records.extend(items);
    Catalog::from_json(&serde_json::to_string(&records)?)
}

/// Cross-file references, a duplicate cable and a cross-type template all
/// occur in BN. Confirm their resolved values and the playable weapon subset.
#[test]
fn inherited_items_match_the_bn_checkout() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&path).unwrap();
    assert_eq!(data.item_count(), 6167);
    let ids: Vec<_> = data.item_ids().collect();
    assert_eq!(ids.len(), data.item_count());
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(ids.contains(&"bat") && ids.contains(&"bat_metal_bolted"));
    assert!(!data.has_item("rag_abstract"));
    let get = |id| data.item_definition(id).unwrap();
    let stats = |id| data.weapon_stats(data.item_kind(id).unwrap());
    let bat = get("bat_metal_bolted");
    assert_eq!((bat.weight_mg, bat.volume_ml), (850_000, 1750));
    assert_eq!((bat.bashing, bat.to_hit), (33, 2));
    assert!(bat.techniques.contains("WBLOCK_1") && bat.techniques.contains("BRUTAL"));
    assert_eq!(stats("bat_metal_bolted").unwrap().attack_cost, 107);
    let axe = get("battleaxe_fake");
    assert_eq!((axe.bashing, axe.cutting, axe.to_hit), (16, 4, 0));
    assert!(axe.flags.contains("FRAGILE_MELEE") && !axe.flags.contains("DURABLE_MELEE"));
    let rag = get("disinrag");
    assert_eq!(rag.kind, "COMESTIBLE");
    assert_eq!((rag.weight_mg, rag.volume_ml), (80_000, 250));
    let cable = get("cable_instrument");
    assert_eq!(cable.name, "instrument cable");
    assert_eq!((cable.weight_mg, cable.volume_ml), (45_000, 325));
    assert_eq!(stats("DEBUG_hammer"), stats("hammer"));
    assert_eq!(stats("hammer").unwrap().bashing, 9);
    for id in ["digital_urbex_map", "software", "digital_cooking_show"] {
        assert_eq!(get(id).volume_ml, 1, "{id}");
        assert!(get(id).flags.contains("DIGITAL"));
    }
    // A 45-ton wreck has a bashing field but lies outside CRT's combat bounds.
    assert_eq!(get("broken_uafv_xm246e1").bashing, 20);
    assert!(stats("broken_uafv_xm246e1").is_none());
    assert!(stats("bat_nerf").is_none());
}

/// A forward reference is retried after the original input pass. Direct
/// copies keep the version already loaded, even after its id is redefined.
#[test]
fn copies_observe_the_loaded_parent_and_prefer_concrete_ids() {
    let data = catalog(vec![
        json!({"type":"TOOL","id":"late","copy-from":"forward"}),
        json!({"type":"GENERIC","id":"forward","copy-from":"base"}),
        json!({"type":"GENERIC","abstract":"base","bashing":2}),
        json!({"type":"GENERIC","id":"first","copy-from":"base"}),
        json!({"type":"GENERIC","id":"base","bashing":3}),
        json!({"type":"GENERIC","id":"second","copy-from":"base"}),
        json!({"type":"GENERIC","id":"base","copy-from":"base","relative":{"bashing":1}}),
    ])
    .unwrap();
    assert_eq!(data.item_count(), 5);
    assert_eq!(
        data.item_ids().collect::<Vec<_>>(),
        ["base", "first", "forward", "late", "second"]
    );
    for (id, value) in [
        ("first", 2),
        ("second", 3),
        ("forward", 4),
        ("late", 4),
        ("base", 4),
    ] {
        let item = data.item_kind(id).unwrap();
        assert_eq!(data.item_id(item), id);
        assert_eq!(data.definition_for_item(item).unwrap().bashing, value);
    }
    assert_eq!(data.item_definition("late").unwrap().kind, "TOOL");
}

/// Combining three numeric syntaxes on a field chooses relative first, then
/// proportional. Convert dimensions before arithmetic and truncate signed values.
#[test]
fn numeric_edits_use_base_units_and_tag_edits_are_ordered() {
    let data = catalog(vec![
        json!({"type":"GENERIC","abstract":"base","symbol":"|","weight":100,"volume":4,
               "bashing":7,"cutting":5,"to_hit":-3, "flags":["A","B"],"techniques":"BLOCK"}),
        json!({"type":"GENERIC","id":"club","copy-from":"base","name":{"str_sp":"clubs"},
               "weight":2, "bashing":300, "cutting":200,
               "relative":{"weight":"-1 g 5 mg","bashing":2},
               "proportional":{"weight":2,"volume":1.5,"bashing":3,"cutting":0.5,"to_hit":0.5},
               "extend":{"flags":["C","D"]},"delete":{"flags":["A","C"]},"techniques":[]}),
        json!({"type":"GENERIC","id":"new","copy-from":"club","flags":"REACH_ATTACK","relative":{"volume":"-250 ml"}}),
    ])
    .unwrap();
    let club = data.item_definition("club").unwrap();
    assert_eq!(club.name, "clubs");
    assert_eq!(club.symbol, '|');
    assert_eq!((club.weight_mg, club.volume_ml), (99_005, 1500));
    assert_eq!((club.bashing, club.cutting, club.to_hit), (9, 2, -1));
    assert_eq!(
        club.flags.iter().map(String::as_str).collect::<Vec<_>>(),
        ["B", "D"]
    );
    assert!(club.techniques.is_empty());
    let new = data.item_definition("new").unwrap();
    assert_eq!(new.volume_ml, 1250);
    assert_eq!(new.flags.len(), 1);
    assert_eq!(
        data.weapon_stats(data.item_kind("new").unwrap())
            .unwrap()
            .reach,
        2
    );
}

/// Strict built-in slots are parsed after full inheritance, including existing
/// armor, treatment and charge fields that a derived item need not repeat.
#[test]
fn mission_slots_are_checked_after_inheritance() {
    let data = catalog(vec![
        json!({"type":"GENERIC","id":"bat","copy-from":"stick","relative":{"bashing":3}}),
        json!({"type":"GENERIC","abstract":"stick","weight":"600 g","volume":"1 L","bashing":10}),
        json!({"type":"ARMOR","abstract":"vest","material_thickness":2,"covers":"torso","coverage":65}),
        json!({"type":"ARMOR","id":"kevlar","copy-from":"vest","proportional":{"material_thickness":2}}),
        json!({"type":"COMESTIBLE","abstract":"pack","charges":5,"use_action":{"type":"heal","bandages_power":2,"move_cost":123}}),
        json!({"type":"COMESTIBLE","id":"bandages","copy-from":"pack"}),
        json!({"type":"MAGAZINE","abstract":"cell","capacity":280}),
        json!({"type":"MAGAZINE","id":"medium_battery_cell","copy-from":"cell"}),
    ])
    .unwrap();
    assert_eq!(data.item_count(), 4);
    assert_eq!(data.item_kind("bat"), Some(Item::Bat));
    assert_eq!(data.bat_damage(), Some(13));
    assert_eq!(data.weapon_stats(Item::Bat).unwrap().attack_cost, 91);
    let vest = data.armor_stats(Item::Kevlar).unwrap();
    assert_eq!((vest.protection, vest.coverage), (4, 65));
    assert_eq!(data.battery_capacity(), Some(280));
    let pack = data.bandage().unwrap();
    assert_eq!((pack.charges, pack.power, pack.move_cost), (5, 2, 123));
}

/// Distinguish mistyped parents from cycles and reject abstract spawn targets.
/// A child waiting for a cycle should not be reported as the cycle's origin.
#[test]
fn unresolved_items_report_the_failed_reference() {
    let child = json!({"type":"GENERIC","id":"child","copy-from":"a"});
    let a = json!({"type":"GENERIC","abstract":"a","copy-from":"b"});
    let b = json!({"type":"TOOL","id":"b","copy-from":"a"});
    let missing = catalog(vec![child.clone(), a.clone()]).unwrap_err();
    assert!(
        format!("{missing:#}").contains("a missing item parent b"),
        "{missing:#}"
    );
    let cycle = catalog(vec![child, a, b]).unwrap_err();
    assert!(
        format!("{cycle:#}").contains("cycle involving a"),
        "{cycle:#}"
    );
    let unknown = catalog(vec![
        json!({"type":"GENERIC","abstract":"template"}),
        json!({"type":"item_group","id":"loot","items":[["template",100]]}),
    ])
    .unwrap_err();
    assert!(
        format!("{unknown:#}").contains("unknown item template"),
        "{unknown:#}"
    );
}

/// Errors must identify the bad item and field, including inherited edits that
/// would otherwise silently overflow, erase tags or inject control characters.
#[test]
fn invalid_item_edits_report_context() {
    for (key, edit) in [
        ("weight", json!({"relative":{"weight":"-2 kg"}})),
        ("weight", json!({"weight":""})),
        ("volume", json!({"proportional":{"volume":1e100}})),
        ("bashing", json!({"relative":{"bashing":i64::MAX}})),
        ("cutting", json!({"proportional":{"cutting":1}})),
        ("to_hit", json!({"proportional":{"to_hit":0}})),
        ("flags", json!({"flags":[],"delete":{"flags":["A"]}})),
        (
            "techniques",
            json!({"techniques":"B","extend":{"techniques":"A"}}),
        ),
        ("name", json!({"name":{"str":"x\ny"}})),
        ("symbol", json!({"symbol":"\u{1b}"})),
        ("volume", json!({"flags":"DIGITAL","volume":"0 ml"})),
    ] {
        let mut item = json!({"type":"GENERIC","id":"bad_item","copy-from":"base"});
        item.as_object_mut()
            .unwrap()
            .extend(edit.as_object().unwrap().clone());
        let err = catalog(vec![
            json!({"type":"GENERIC","abstract":"base","bashing":1,"volume":"1 L","weight":"1 kg"}),
            item,
        ])
        .unwrap_err();
        let message = format!("{err:#}");
        assert!(
            message.contains("bad_item") && message.contains("entry 3") && message.contains(key),
            "{message}"
        );
    }
}

/// A stand-alone pack can be inspected without a map. An omitted volume
/// defaults to 1 ml, while an explicit zero on a digital book must be rejected.
#[test]
fn standalone_digital_items_keep_a_positive_volume() {
    let software = json!({"type":"GENERIC","id":"file","flags":"DIGITAL"});
    let book = json!({"type":"BOOK","id":"scan","copy-from":"file"});
    let data = Catalog::from_json(&json!([software, book]).to_string()).unwrap();
    assert_eq!(data.terrains().len(), 0);
    assert_eq!(data.item_count(), 2);
    assert_eq!(data.item_definition("scan").unwrap().volume_ml, 1);
    for zero in [json!(0), json!("0 ml")] {
        let mut invalid = book.clone();
        invalid["volume"] = zero;
        let error = Catalog::from_json(&json!([software, invalid]).to_string()).unwrap_err();
        assert!(
            format!("{error:#}").contains("scan digital item volume"),
            "{error:#}"
        );
    }
}

/// BN looks a name up with the context of its own `name` object. Load a
/// parent with one and children that replace or omit the name: none may keep
/// the context of the parent. The context is no part of the saved rules.
#[test]
fn a_name_context_stays_with_its_own_name() {
    let data = catalog(vec![
        json!({"type":"GENERIC","id":"parent","name":{"str":"pike","ctxt":"weapon"}}),
        json!({"type":"GENERIC","id":"unnamed","copy-from":"parent"}),
        json!({"type":"GENERIC","id":"plain","copy-from":"parent","name":"pole"}),
        json!({"type":"GENERIC","id":"own","copy-from":"parent",
               "name":{"str":"sling","ctxt":"belt"}}),
    ])
    .unwrap();
    for (id, name, context) in [
        ("parent", "pike", Some("weapon")),
        ("unnamed", "unnamed", None),
        ("plain", "pole", None),
        ("own", "sling", Some("belt")),
    ] {
        let def = data.item_definition(id).unwrap();
        assert_eq!(
            (def.name.as_str(), def.name_context.as_deref()),
            (name, context)
        );
        let saved = serde_json::to_value(def).unwrap();
        assert!(saved.get("name_context").is_none(), "{id}");
    }
}
