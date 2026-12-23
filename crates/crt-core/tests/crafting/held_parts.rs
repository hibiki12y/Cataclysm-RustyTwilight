//! Ingredients that are not fresh from the shelf: worn, charged, fitted,
//! crafted before or half spoiled. A started job holds them with their state,
//! and its save must load again whatever that state is.
use super::*;
use crt_core::{Calendar, Survivor, Wave};
use serde_json::Value;

/// One item for each source of a damage limit, with that limit. A wreck and
/// a gun mod count in thousandths.
const WORN: [(&str, u32); 7] = [
    ("club", 4),
    ("vest", 4),
    ("harness", 4),
    ("spring", 4),
    ("clip", 4),
    ("muffler", 4_000),
    ("broken_toy", 4_000),
];

fn pack() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
            {"type":"MONSTER","id":"mon_toy","hp":5,"speed":50,"death_function":["BROKEN"]},
            {"type":"GENERIC","id":"broken_toy","weight":"1 kg","volume":"1 L"},
            {"type":"GENERIC","id":"club","weight":"1 kg","volume":"1 L","bashing":8},
            {"type":"ARMOR","id":"vest","weight":"1 kg","volume":"1 L","covers":["torso"],"coverage":80,
                "encumbrance":4,"material_thickness":2,"flags":["VARSIZE"]},
            {"type":"PET_ARMOR","id":"harness","weight":"1 kg","volume":"1 L","material_thickness":2,
                "pet_bodytype":"dog","min_pet_vol":"1 L","max_pet_vol":"40 L","flags":["IS_PET_ARMOR"]},
            {"type":"GENERIC","id":"spring","weight":"100 g","volume":"100 ml","material":["iron"]},
            {"type":"MAGAZINE","id":"clip","weight":"100 g","volume":"100 ml","ammo_type":["round"],"capacity":5},
            {"type":"GUNMOD","id":"muffler","weight":"100 g","volume":"100 ml","location":"muzzle",
                "mod_targets":["pistol"],"consume_chance":1,"consume_divisor":1,"flags":["CONSUMABLE"]},
            {"type":"TOOL","id":"lamp","weight":"100 g","volume":"100 ml","max_charges":50,"initial_charges":50},
            {"type":"COMESTIBLE","id":"apple","comestible_type":"FOOD","weight":"100 g","volume":"100 ml",
                "spoils_in":"4 hours","calories":20},
            {"type":"AMMO","id":"ball","ammo_type":"test","weight":"1 g","volume":"1 ml",
                "damage":{"damage_type":"bullet","amount":5}},
            {"type":"GUN","id":"rifle","weight":"1 kg","volume":"1 L","ammo":"test","clip_size":4,
                "skill":"rifle","range":20,"modes":[["AUTO","auto",3]]},
            {"type":"GENERIC","id":"plank","weight":"100 g","volume":"100 ml"},
            {"type":"GENERIC","id":"kit","weight":"100 g","volume":"100 ml"},
            {"type":"GENERIC","id":"box","weight":"1 g","volume":"1 ml"},
            {"type":"recipe","result":"vest","time":"1 s","components":[[["plank",1]]]},
            {"type":"recipe","result":"kit","time":"1 s","reversible":true,"components":[[["plank",2]]]},
            {"type":"recipe","result":"box","id_suffix":"rifle","time":"1 m","components":[[["rifle",1]]]},
            {"type":"recipe","result":"box","time":"1 m",
                "components":[[["vest",1]],[["lamp",1]],[["kit",1]],[["apple",1]],[["spring",2]]]}
        ]);
        for (id, _) in WORN {
            for reversible in [false, true] {
                let suffix = format!("{id}_{reversible}");
                rows.as_array_mut().unwrap().push(json!(
                    {"type":"recipe","result":"box","id_suffix":suffix,"time":"1 m",
                        "reversible":reversible,"components":[[[id,1]]]}
                ));
            }
        }
        let dir = std::env::temp_dir().join(format!("crt-held-parts-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("parts.json");
        std::fs::write(&file, rows.to_string()).unwrap();
        let data = Catalog::load_for_mission(&dir).unwrap();
        data.recipe_catalog().unwrap();
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
        data
    })
}

fn recipes() -> &'static RecipeCatalog {
    pack().recipe_catalog().unwrap()
}

/// An empty room with every rule that lets items wear, fit and spoil.
fn room() -> World<'static> {
    let data = pack();
    let mut w = fresh(data, "t_floor");
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_wave(Wave::of_release("0.209.0").unwrap()).unwrap();
    w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
    w.enable_needs().unwrap();
    w.enable_repair_outcomes(7).unwrap();
    w.enable_tailoring_adjustments().unwrap();
    w.enable_ingredient_age().unwrap();
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w.prepare_gun_reliability().unwrap();
    w.prepare_gun_maintenance().unwrap();
    w.prepare_gun_wear().unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_lifecycle(1).unwrap();
    w.enable_death_effects().unwrap();
    w
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(state: &Value) -> anyhow::Result<World<'static>> {
    let mut w = room();
    w.restore_snapshot(&serde_json::from_value(state.clone())?, |_| unreachable!())?;
    Ok(w)
}

fn reload(w: &World<'_>) -> World<'static> {
    let new = load(&save(w)).unwrap();
    assert_eq!(bytes(&new), bytes(w));
    new
}

/// Every saved item or held part of this kind, wherever it is.
fn find<'v>(state: &'v mut Value, kind: &str, out: &mut Vec<&'v mut Value>) {
    if state["kind"] == kind && state.get("damage").is_some() {
        return out.push(state);
    }
    match state {
        Value::Array(list) => list.iter_mut().for_each(|v| find(v, kind, out)),
        Value::Object(map) => map.values_mut().for_each(|v| find(v, kind, out)),
        _ => {}
    }
}

fn change(state: &mut Value, kind: &str, key: &str, value: Value) {
    let mut found = Vec::new();
    find(state, kind, &mut found);
    assert!(!found.is_empty(), "no {kind}");
    for item in found {
        item[key] = value.clone();
    }
}

/// What the save says about each loose or held `kind`, without its place.
fn states(w: &World<'_>, kind: &str) -> Vec<Value> {
    let mut state = save(w);
    let mut found = Vec::new();
    find(&mut state, kind, &mut found);
    found
        .into_iter()
        .map(|item| {
            json!([
                item["damage"],
                item["charges"],
                item["alterations"],
                item.get("provenance").or(item.get("prior")),
                item.get("native").or(item["own"].get("native")),
            ])
        })
        .collect()
}

/// Break one item of each kind as far as its own loader allows. A job that
/// holds it, the item after the job was abandoned and the history of the
/// finished box must all load again. One more point of damage is refused for
/// the part just as for the loose item.
#[test]
fn worn_ingredients_of_every_kind_survive_a_save() {
    for (kind, max) in WORN {
        let mut w = room();
        w.place_item_by_id(pos(1), kind, 1).unwrap();
        let mut state = save(&w);
        change(&mut state, kind, "damage", json!(max + 1));
        assert!(load(&state).is_err(), "{kind}");
        change(&mut state, kind, "damage", json!(max));
        let worn = load(&state).unwrap();
        for reversible in [false, true] {
            let recipe = format!("box_{kind}_{reversible}");
            let mut w = worn.clone();
            w.craft_for(recipes(), &recipe, 1, 100).unwrap();
            assert_eq!(w.instances().count(), 0, "{recipe}");
            assert_eq!(states(&w, kind)[0][0], max, "{recipe}");
            let mut state = save(&w);
            let mut w = reload(&w);
            change(&mut state, kind, "damage", json!(max + 1));
            let error = load(&state).err().unwrap().to_string();
            assert_eq!(error, "invalid crafted component state", "{recipe}");

            let mut stopped = w.clone();
            stopped.cancel_craft().unwrap().unwrap();
            assert_eq!(states(&stopped, kind), states(&worn, kind), "{recipe}");
            reload(&stopped);

            assert!(w.craft(recipes(), &recipe, 1).unwrap().completed);
            assert_eq!(states(&w, kind).len(), usize::from(reversible), "{recipe}");
            reload(&w);
        }
    }
}

/// One job takes a fitted vest, a half empty lamp, a kit with a history of
/// its own, an old apple and a worn and a new spring. Save and load after
/// every 700 moves and compare with work without a break. Abandoned work
/// gives back the same objects, and the apple did not age inside the job.
/// The vest and the apple also carry a name that the survivor gave them.
#[test]
fn a_job_keeps_the_whole_state_of_its_ingredients() {
    const KINDS: [&str; 5] = ["vest", "lamp", "kit", "apple", "spring"];
    let mut w = room();
    w.place_item_by_id(pos(1), "plank", 3).unwrap();
    w.craft(recipes(), "kit", 1).unwrap();
    // New clothing is made to measure.
    w.craft(recipes(), "vest", 1).unwrap();
    for kind in ["lamp", "apple", "spring"] {
        w.place_single_by_id(pos(1), kind).unwrap();
    }
    let mut state = save(&w);
    change(&mut state, "vest", "damage", json!(2));
    change(&mut state, "lamp", "charges", json!(23));
    change(&mut state, "spring", "damage", json!(3));
    let mut start = load(&state).unwrap();
    start.place_single_by_id(pos(1), "spring").unwrap();
    start.advance_time(1_000_000).unwrap();
    for (kind, name) in [("vest", "Ada"), ("apple", "Eve")] {
        let ids = start
            .instances()
            .filter(|it| start.item_id(it.kind) == kind);
        let id = ids.map(|it| it.id).next().unwrap();
        start
            .update_item_state(id, |s| {
                s.vars.insert("item_label".into(), name.into());
            })
            .unwrap();
    }
    let age = |w: &World<'_>| {
        let apple = w.instances().find(|it| w.item_id(it.kind) == "apple");
        w.food(apple.unwrap().id).unwrap().age_seconds
    };
    let old = age(&start);
    assert!(old > 9_000, "{old}");
    let before = KINDS.map(|kind| states(&start, kind));
    assert_eq!(before[0][0][2]["fitted"], true, "{before:?}");
    assert_eq!(before[1][0][1], 23, "{before:?}");
    assert_eq!(before[2][0][3]["recipe"], "kit", "{before:?}");
    for (kind, name) in [(0, "Ada"), (3, "Eve")] {
        assert_eq!(before[kind][0][4]["vars"]["item_label"], name);
    }

    let mut whole = start.clone();
    assert!(whole.craft(recipes(), "box", 1).unwrap().completed);
    let mut pieces = start.clone();
    while !pieces
        .craft_for(recipes(), "box", 1, 700)
        .unwrap()
        .completed
    {
        pieces = reload(&pieces);
        assert_eq!(pieces.instances().count(), 0);
        assert_eq!(KINDS.map(|kind| states(&pieces, kind)), before);
    }
    assert_eq!(bytes(&pieces), bytes(&whole));

    let mut w = start;
    w.craft_for(recipes(), "box", 1, 3_000).unwrap();
    let mut w = reload(&w);
    w.cancel_craft().unwrap().unwrap();
    assert_eq!(KINDS.map(|kind| states(&w, kind)), before);
    assert_eq!(age(&w), old);
    reload(&w);
}

/// The saved row of a loose item. State of a gun is beside the object.
fn record<'v>(state: &'v mut Value, kind: &str) -> Option<&'v mut Value> {
    if state["object"]["kind"] == kind {
        return Some(state);
    }
    match state {
        Value::Array(list) => list.iter_mut().find_map(|v| record(v, kind)),
        Value::Object(map) => map.values_mut().find_map(|v| record(v, kind)),
        _ => None,
    }
}

/// A dirty rifle on automatic goes into a job. The abandoned job must give
/// back the same rifle and not a clean one on its first mode. Dirt beyond the
/// limit of a rifle on the floor is refused inside the job too.
#[test]
fn a_gun_keeps_its_dirt_and_its_mode_inside_a_job() {
    let mut w = room();
    w.place_item_by_id(pos(1), "rifle", 1).unwrap();
    let mut state = save(&w);
    let dirt = |n: u32| json!({"dirt":n,"blackpowder":false,"unlubricated":true,"spent":false});
    let record = record(&mut state, "rifle").unwrap();
    record["gun_condition"] = dirt(300);
    record["fire_mode"] = json!("AUTO");
    let gun = |w: &World<'_>| {
        let id = w.instances().next().unwrap().id;
        let mode = w.fire_mode(id).unwrap().to_owned();
        (w.gun_condition(id).unwrap().dirt, mode)
    };
    let mut w = load(&state).unwrap();
    let before = gun(&w);
    assert_eq!(before, (300, "AUTO".to_owned()));
    w.craft_for(recipes(), "box_rifle", 1, 100).unwrap();
    assert_eq!(w.instances().count(), 0);
    let mut bad = save(&w);
    change(
        &mut bad,
        "rifle",
        "own",
        json!({"gun_condition":dirt(10_001)}),
    );
    assert!(load(&bad).is_err());
    let mut w = reload(&w);
    w.cancel_craft().unwrap().unwrap();
    assert_eq!(gun(&w), before);
    reload(&w);
}

/// A save can only hold what the game itself can write. Edit the state of a
/// held vest and check that a wrong value stops the load, as it does for a
/// vest on the floor. The unchanged save still loads.
#[test]
fn a_job_refuses_state_that_its_ingredient_cannot_have() {
    let mut w = room();
    let id = w.place_single_by_id(pos(1), "vest").unwrap();
    w.update_item_state(id, |s| {
        s.vars.insert("item_label".into(), "Ada".into());
    })
    .unwrap();
    w.craft_for(recipes(), "box_vest_false", 1, 100).unwrap();
    let state = save(&w);
    load(&state).unwrap();
    for own in [
        json!({}),
        json!(null),
        json!({"unknown":1}),
        json!({"native":{"vars":{"":"x"}}}),
        json!({"native":{"conjured":5}}),
        json!({"native":{"magazine":{"vars":{"item_label":"Clip"}}}}),
        json!({"robot":{"damage":5,"friendly":true}}),
        json!({"gas_mask":{"active":true,"absorbed":0}}),
        json!({"relic_turn":0}),
        json!({"gun_condition":{"dirt":5,"blackpowder":false,"unlubricated":false,"spent":false}}),
        json!({"fire_mode":"AUTO"}),
    ] {
        let mut state = state.clone();
        change(&mut state, "vest", "own", own.clone());
        assert!(load(&state).is_err(), "{own}");
    }
}
