//! A made-up camp with a medic and a cook, so that no edit of the BN data
//! changes a result.
mod treatment;

use super::super::body::{Profile, Rules};
use super::super::features::tests::{bytes, load, refusal};
use super::super::*;
use super::{choose_part, Limb};
use crate::{
    vehicles::VehicleCatalog, Action, BodyPart, Calendar, Catalog, MapSpec, UseRule, Wave,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

fn data() -> &'static (Catalog, CommunityCatalog) {
    static DATA: OnceLock<(Catalog, CommunityCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let things = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"COMESTIBLE","comestible_type":"FOOD","id":"ration","name":"ration","volume":"250 ml","weight":"100 g","calories":300,"quench":20,"price":100},
            {"type":"COMESTIBLE","comestible_type":"MED","id":"bandages","name":"bandage","volume":"250 ml","weight":"70 g","charges":3,"stack_size":9,
                "price":200,"use_action":{"type":"heal","bandages_power":4,"bleed":0.9,"move_cost":300}},
            {"type":"GENERIC","id":"rag","name":"rag","stackable":true,"volume":"1 ml","weight":"1 g",
                "use_action":{"type":"heal","move_cost":200,"bleed":1,"used_up_item":"rag_bloody"}},
            {"type":"GENERIC","id":"rag_bloody","name":"used rag","volume":"1 ml","weight":"1 g"},
            {"type":"TOOL","id":"medtool","name":"healing tool","volume":"1 ml","weight":"1 g","max_charges":2,"initial_charges":2,"charges_per_use":2,
                "use_action":{"type":"heal","move_cost":150,"limb_power":5,"head_power":0,"torso_power":8}},
            {"type":"GENERIC","id":"harmful","name":"harmful","volume":"1 ml","weight":"1 g",
                "use_action":{"type":"heal","move_cost":1,"limb_power":1,"head_power":-0.25}},
            {"type":"CONTAINER","id":"jar","name":"jar","weight":"10 g","volume":"500 ml","contains":"500 ml","seals":true,"watertight":true},
            {"type":"COMESTIBLE","comestible_type":"MED","id":"cleaner","name":"antiseptic","phase":"liquid","volume":"5 ml","weight":"1 g","charges":2,
                "use_action":{"type":"heal","move_cost":100,"bite":1,"infect":1,"disinfectant_power":4,"effects":[{"id":"pkill1","duration":120}]}},
            {"type":"effect_type","id":"bite","name":["Bite"]},
            {"type":"effect_type","id":"infected","name":["Infection"]},
            {"type":"effect_type","id":"recover","name":["Recovering"]},
            {"type":"mutation","id":"SPECIAL","name":"Special","points":1,"description":"Special treatment","can_only_heal_with":["cleaner"],"can_heal_with":["medtool"]},
            {"type":"COMESTIBLE","comestible_type":"MED","id":"aspirin","name":"aspirin","volume":"250 ml","weight":"1 g","charges":20,"stack_size":200,
                "price":500,"healthy":-1,"use_action":{"type":"consume_drug","activation_message":"ok","effects":[{"id":"pkill1","duration":720}]}},
            {"type":"ARMOR","id":"pack","name":"pack","volume":"2 L","weight":"600 g","covers":["torso"],"coverage":15,"storage":"2 L","price":500},
            {"type":"GENERIC","id":"coin","name":"coin","volume":"10 ml","weight":"10 g","price":100},
            {"type":"GENERIC","id":"pebble","name":"pebble","volume":"10 ml","weight":"10 g","price":10},
            {"type":"GENERIC","id":"anvil","name":"anvil","volume":"20 L","weight":"9 kg","price":10000},
            {"type":"effect_type","id":"bleed","name":["Bleeding"],"rating":"bad","max_intensity":3},
            {"type":"effect_type","id":"bandaged","name":["Bandaged"],"rating":"good","int_dur_factor":"6 h","max_intensity":16,"max_duration":"4 d"},
            {"type":"effect_type","id":"disinfected","name":["Disinfected"],"rating":"good","int_dur_factor":"6 h","max_intensity":16,"max_duration":"4 d"},
            {"type":"effect_type","id":"pkill1","max_duration":"4 m"}
        ]);
        let people = json!([
            {"type":"skill","id":"firstaid","name":{"str":"first aid"}},
            {"type":"faction","id":"camp","name":"camp","likes_u":9,"respects_u":5},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc_class","id":"medic","name":"medic","job_description":"medic",
                "skills":[{"skill":"firstaid","level":{"constant":2}}]},
            {"type":"npc","id":"cook","name_suffix":"cook","class":"helper","faction":"camp"},
            {"type":"npc","id":"bn_resident_7","name_suffix":"Pat","class":"helper","faction":"camp"},
            {"type":"npc","id":"doc","name_suffix":"doc","class":"medic","faction":"camp"}
        ]);
        (
            Catalog::from_json(&things.to_string()).unwrap(),
            CommunityCatalog::from_json(&people.to_string()).unwrap(),
        )
    })
}

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn camp(wave: Option<Wave>) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["..............","..............",".............."],"fill_ter":"t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(&data().0).unwrap(), at(0, 1)).unwrap();
    w.enable_community(&data().1).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    let cars = VehicleCatalog::from_json("[]").unwrap();
    w.enable_vehicles(&cars, Calendar::default()).unwrap();
    w
}

/// A resident who carries one thing of each of `carried`.
fn add(w: &mut World<'static>, template: &str, place: Point, duty: Duty, carried: &[&str]) -> u32 {
    let id = w.spawn_npc(template, place).unwrap();
    let carried: Vec<_> = carried
        .iter()
        .map(|kind| {
            let item = w.place_single_by_id(at(0, 0), kind).unwrap();
            w.store_cargo(item).unwrap();
            item
        })
        .collect();
    // A new resident has goods of its own.
    let npc = w.npc_mut(id);
    npc.stock.clear();
    npc.duty = duty;
    npc.gear = (!carried.is_empty()).then(|| NpcGear {
        carried,
        ..NpcGear::default()
    });
    id
}

/// `advance_time` takes moves, a hundred to the second.
fn pass(w: &mut World<'_>, seconds: u32) {
    w.advance_time(seconds * 100).unwrap();
}

fn stock(w: &mut World<'_>, id: u32, name: &str, count: u16) {
    w.npc_mut(id).stock.insert(name.to_owned(), count);
}

fn wait(w: &mut World<'_>, turns: u32) {
    for _ in 0..turns {
        w.apply(Action::Wait);
    }
}

fn npc<'w>(w: &'w World<'_>, id: u32) -> &'w Npc {
    w.npc(id).unwrap()
}

fn state(w: &World<'_>, id: u32) -> Value {
    serde_json::to_value(&npc(w, id).features.survival).unwrap()
}

/// What: a resident heals in sleep and not awake, and a part that did not
/// heal gets one point at midnight. Why: BN `regen` and
/// `enforce_minimum_healing`. How: run five-minute ticks with a fresh body.
#[test]
fn residents_heal_asleep_and_get_one_point_a_day() {
    let mut w = camp(Some(Wave::CURRENT));
    let id = add(&mut w, "cook", at(5, 1), Duty::Follow, &[]);
    stock(&mut w, id, "ration", 200);
    w.npc_mut(id).hp = 50;
    for _ in 0..23 {
        w.npc_mut(id).needs.fatigue = 0;
        pass(&mut w, 3600);
    }
    assert_eq!(npc(&w, id).hp, 50, "awake");
    w.npc_mut(id).needs.fatigue = 0;
    pass(&mut w, 3600);
    assert_eq!(npc(&w, id).hp, 51, "midnight");
    // 0.051 HP in each of 400 ticks of sleep are 20 points.
    for _ in 0..200 {
        w.npc_mut(id).needs.fatigue = 1000;
        pass(&mut w, 600);
    }
    let gained = npc(&w, id).hp - 51;
    assert!((10..=34).contains(&gained), "asleep gained {gained}");
}

/// What: a resident bandages itself without first aid skill and uses one
/// charge. Why: BN `heal_actor` on itself, the level comes from the item and
/// lasts six hours each. How: hurt one below 80 % and wait.
#[test]
fn a_hurt_resident_bandages_itself_with_one_charge() {
    let start = || {
        let mut w = camp(Some(Wave::CURRENT));
        let id = add(&mut w, "cook", at(5, 1), Duty::Follow, &[]);
        stock(&mut w, id, "bandages", 2);
        w
    };
    let mut w = start();
    w.npc_mut(1).hp = 60;
    wait(&mut w, 40);
    assert_eq!(npc(&w, 1).stock["bandages"], 1);
    let saved = state(&w, 1);
    assert_eq!(saved["opened"], json!({"bandages": 2}));
    let dressing = &saved["dressings"]["0"];
    assert_eq!(dressing["bandage_wounds"], 24);
    let left = dressing["bandaged_until"].as_u64().unwrap() - w.elapsed_moves;
    assert!(left > 86_300 * 100 && left <= 86_400 * 100, "{left}");
    // The bandage goes on after a load, in the same way.
    let mut loaded = load(start(), &bytes(&w)).unwrap();
    assert_eq!(bytes(&loaded), bytes(&w));
    for w in [&mut w, &mut loaded] {
        pass(w, 3600);
    }
    assert_eq!(bytes(&loaded), bytes(&w));
    let reason = refusal(start(), &w, "/features/survival/opened/bandages", json!(3));
    assert_eq!(reason, "invalid resident survival state");
    let reason = refusal(
        start(),
        &w,
        "/features/survival/dressings/0/bandage_wounds",
        json!(900),
    );
    assert_eq!(reason, "invalid resident survival state");
    let reason = refusal(start(), &w, "/features/survival/mended", json!(2));
    assert_eq!(reason, "invalid resident survival state");
}

/// What: care for others needs first aid 1. Why: BN `address_needs` treats an
/// ally only with the skill. How: a hurt ally beside a cook and then a medic.
#[test]
fn only_a_resident_with_first_aid_treats_an_ally() {
    for (template, treats) in [("cook", false), ("doc", true)] {
        let mut w = camp(Some(Wave::CURRENT));
        let helper = add(&mut w, template, at(5, 1), Duty::Follow, &["bandages"]);
        let hurt = add(&mut w, "cook", at(8, 1), Duty::Follow, &[]);
        w.npc_mut(hurt).hp = 40;
        wait(&mut w, 60);
        assert_eq!(
            npc(&w, hurt).features.survival.is_some(),
            treats,
            "{template} {}",
            state(&w, hurt)
        );
        // The only bandage of the medic is gone.
        let used = if treats {
            json!({"spent": [1]})
        } else {
            Value::Null
        };
        assert_eq!(state(&w, helper), used, "{template}");
        if treats {
            assert_eq!(state(&w, hurt)["dressings"]["0"]["bandage_wounds"], 44);
        }
    }
}

/// What: a thirsty or hungry resident eats what it has, and thirst grows at a
/// quarter of the survivor's rate. A stranger without food does not starve.
/// Why: BN `consume_food` and `update_body` of NPCs. How: compare needs.
#[test]
fn residents_eat_and_strangers_do_not_starve() {
    let mut w = camp(Some(Wave::CURRENT));
    let mate = add(&mut w, "cook", at(5, 1), Duty::Follow, &["ration"]);
    let stranger = add(&mut w, "cook", at(9, 1), Duty::Guard, &[]);
    pass(&mut w, 3 * 3600);
    // A quarter of one point in each of 36 ticks, rounded at random.
    let thirst = npc(&w, mate).needs.thirst;
    assert!((3..=16).contains(&thirst), "{thirst}");
    // BN eats no ration of 34 units while less than that is missing.
    w.npc_mut(mate).needs.thirst = 200;
    w.npc_mut(mate).needs.stored_kcal = 14_000;
    w.npc_mut(stranger).needs.thirst = 1100;
    pass(&mut w, 300);
    assert!(npc(&w, mate).needs.thirst < 200);
    assert_eq!(npc(&w, mate).gear, None);
    assert_eq!(state(&w, mate)["spent"].as_array().unwrap().len(), 1);
    assert!(npc(&w, stranger).alive());
    assert_eq!(npc(&w, stranger).needs.thirst, 0);
    let again = || {
        let mut w = camp(Some(Wave::CURRENT));
        add(&mut w, "cook", at(5, 1), Duty::Follow, &["ration"]);
        add(&mut w, "cook", at(9, 1), Duty::Guard, &[]);
        w
    };
    assert_eq!(bytes(&load(again(), &bytes(&w)).unwrap()), bytes(&w));
}

fn pickers(allow: bool, duty: Duty) -> World<'static> {
    let mut w = camp(Some(Wave::CURRENT));
    let id = add(&mut w, "cook", at(5, 1), duty, &[]);
    let pack = w.place_single_by_id(at(0, 0), "pack").unwrap();
    w.store_cargo(pack).unwrap();
    let npc = w.npc_mut(id);
    npc.gear.get_or_insert_with(Default::default).worn = vec![pack];
    if allow {
        let mut rules = Rules::default();
        rules.on.insert(AllyRule::AllowPickUp);
        npc.features.profile = Some(Box::new(Profile {
            rules: Some(rules),
            ..Profile::default()
        }));
    }
    w
}

/// What: who picks up, and what. Why: BN `find_item` asks allies for the rule,
/// takes only what is worth more than 20 and fits weight and volume. How:
/// lay down a coin, a pebble and an anvil near a follower and a stranger.
#[test]
fn pickup_needs_the_rule_for_allies_and_keeps_the_limits() {
    for (allow, duty, takes) in [
        (false, Duty::Follow, false),
        (true, Duty::Follow, true),
        (false, Duty::Guard, true),
    ] {
        let mut w = pickers(allow, duty);
        let [coin, pebble, anvil] =
            ["coin", "pebble", "anvil"].map(|kind| w.place_single_by_id(at(8, 1), kind).unwrap());
        wait(&mut w, 20);
        let carried = &npc(&w, 1).gear.as_ref().unwrap().carried;
        assert_eq!(carried.contains(&coin), takes, "{allow} {duty:?}");
        assert!(!carried.contains(&pebble) && !carried.contains(&anvil));
        if takes {
            assert_eq!(state(&w, 1)["found"], json!([coin]));
            let loaded = load(pickers(allow, duty), &bytes(&w)).unwrap();
            assert_eq!(bytes(&loaded), bytes(&w));
            let reason = refusal(
                pickers(allow, duty),
                &w,
                "/features/survival/found",
                json!([coin, coin]),
            );
            // The gear no longer matches what the feature repeats.
            assert_eq!(reason, "invalid NPC statistics");
        }
    }
}

/// What: damage gives pain, pain fades and a painkiller is taken at 15. Why:
/// BN `apply_damage`, `regen` and `address_needs`. How: hurt a resident.
#[test]
fn pain_is_felt_saved_and_treated() {
    let start = || {
        let mut w = camp(Some(Wave::CURRENT));
        let id = add(&mut w, "cook", at(5, 1), Duty::Follow, &[]);
        stock(&mut w, id, "aspirin", 1);
        w
    };
    let mut w = start();
    w.hurt_npc(1, 40);
    // A fifth of a bash and half of the damage.
    assert_eq!(w.resident_pain(1), (28, 0));
    assert_eq!(bytes(&load(start(), &bytes(&w)).unwrap()), bytes(&w));
    wait(&mut w, 30);
    assert_eq!(state(&w, 1)["opened"], json!({"aspirin": 19}));
    assert!(state(&w, 1)["doses"]["pkill1"].is_object());
    let mut loaded = load(start(), &bytes(&w)).unwrap();
    for w in [&mut w, &mut loaded] {
        pass(w, 900);
    }
    assert_eq!(bytes(&loaded), bytes(&w));
    let (pain, _) = w.resident_pain(1);
    assert!(pain < 28, "{pain}");
    let reason = refusal(start(), &w, "/features/survival/painkiller", json!("x"));
    assert!(!reason.is_empty());
}

/// What: a campaign from before this release has none of it. Why: released
/// saves replay unchanged. How: the same hurt resident without the wave.
#[test]
fn an_earlier_campaign_does_not_change() {
    for wave in [None, Wave::of_release("0.209.0")] {
        let mut w = camp(wave);
        let id = add(&mut w, "cook", at(5, 1), Duty::Follow, &["bandages"]);
        stock(&mut w, id, "aspirin", 1);
        w.hurt_npc(id, 40);
        w.place_single_by_id(at(8, 1), "coin").unwrap();
        wait(&mut w, 40);
        pass(&mut w, 86_400);
        assert!(!bytes(&w).contains("survival"));
        assert_eq!(npc(&w, id).stock["aspirin"], 1);
        assert_eq!(npc(&w, id).hp, 44);
    }
}

/// What: a meal or medication on another floor never leaks a deed onto the
/// active floor, even at coordinates that are visible here. Why: `live` runs
/// for all floors and `can_see` only checks the active floor. How: put a
/// hungry resident at the same coordinates in another zone and run a tick.
#[test]
fn deeds_from_another_floor_are_not_told() {
    let mut w = camp(Some(Wave::CURRENT));
    let id = add(&mut w, "cook", at(1, 1), Duty::Follow, &[]);
    stock(&mut w, id, "ration", 2);
    w.npc_mut(id).zone = "other_floor".to_owned();
    w.npc_mut(id).needs.stored_kcal = 14_000;
    w.npc_mut(id).needs.thirst = 200;
    pass(&mut w, 300);
    assert!(npc(&w, id).needs.thirst < 200, "{:?}", npc(&w, id).needs);
    assert!(w.resident_deeds().is_empty(), "{:?}", w.resident_deeds());
}

/// What: part choice follows BN's head-first order and vital bonus, and
/// damage spoils a bandage before carrying the remainder to disinfectant.
/// Why: BN `heal_actor::use_healing_item` and `reduce_healing_effect`.
/// How: call `choose_part` on tie cases and `resident_harmed` on dressed parts.
#[test]
fn care_part_priority_and_dressing_spoilage() {
    let heal = data()
        .0
        .item_definition("bandages")
        .unwrap()
        .uses
        .values()
        .find_map(|a| match &a.rule {
            UseRule::Heal(h) => Some(&**h),
            _ => None,
        })
        .unwrap();
    let limb = |part, hp| Limb {
        part,
        hp,
        max: 84,
        bleed: 0,
        bite: 0,
        infected: 0,
        bandaged: false,
        disinfected: false,
    };
    assert_eq!(
        choose_part(&[limb(BodyPart::Torso, 10), limb(BodyPart::Head, 10)], heal),
        Some(BodyPart::Head)
    );
    assert_eq!(
        choose_part(&[limb(BodyPart::Torso, 20), limb(BodyPart::ArmL, 5)], heal),
        Some(BodyPart::ArmL)
    );
    assert_eq!(
        choose_part(&[limb(BodyPart::Torso, 20), limb(BodyPart::ArmL, 10)], heal),
        Some(BodyPart::Torso)
    );

    let mut w = camp(Some(Wave::CURRENT));
    let id = add(&mut w, "cook", at(5, 1), Duty::Follow, &[]);
    w.npc_mut(id).hp = 60;
    w.keep_dressing(id, BodyPart::Torso, false, 86_400);
    w.resident_harmed(id, BodyPart::Torso, 10);
    let left = npc(&w, id).features.survival.as_ref().unwrap().dressings[&0]
        .left(false, w.elapsed_moves)
        .unwrap();
    assert_eq!(left, 43_200);

    w.keep_dressing(id, BodyPart::Torso, false, 80_000);
    w.keep_dressing(id, BodyPart::Torso, true, 86_400);
    w.resident_harmed(id, BodyPart::Torso, 25);
    let row = npc(&w, id).features.survival.as_ref().unwrap().dressings[&0];
    assert_eq!(row.left(false, w.elapsed_moves), None);
    assert_eq!(row.left(true, w.elapsed_moves), Some(64_800));
}

/// What: a resident refuses dirty or poisoned carried meals while still
/// eating a clean one. Why: BN `b-tainted-food` forbids residents from taking
/// dirty or poisoned food. How: taint one carried ration as dirty and another
/// as poisoned, verify neither is chosen, then confirm a clean ration is eaten.
#[test]
fn a_resident_refuses_dirty_and_poisoned_meals() {
    let mut w = camp(Some(Wave::CURRENT));
    let dirty = w.place_single_by_id(at(0, 0), "ration").unwrap();
    w.set_taint(
        dirty,
        0,
        crate::world::items::Marks {
            dirty: true,
            ..Default::default()
        },
    )
    .unwrap();
    w.store_cargo(dirty).unwrap();
    let poisoned = w.place_single_by_id(at(0, 0), "ration").unwrap();
    w.set_taint(poisoned, 2, crate::world::items::Marks::default())
        .unwrap();
    w.store_cargo(poisoned).unwrap();
    let id = w.spawn_npc("cook", at(5, 1)).unwrap();
    let npc_mut = w.npc_mut(id);
    npc_mut.stock.clear();
    npc_mut.duty = Duty::Follow;
    npc_mut.gear = Some(NpcGear {
        carried: vec![dirty, poisoned],
        ..NpcGear::default()
    });
    npc_mut.needs.stored_kcal = 14_000;
    npc_mut.needs.thirst = 200;
    pass(&mut w, 300);
    assert_eq!(npc(&w, id).gear.as_ref().unwrap().carried.len(), 2);

    let clean = w.place_single_by_id(at(0, 0), "ration").unwrap();
    w.store_cargo(clean).unwrap();
    w.npc_mut(id).gear.as_mut().unwrap().carried.push(clean);
    w.npc_mut(id).needs.stored_kcal = 14_000;
    w.npc_mut(id).needs.thirst = 200;
    pass(&mut w, 300);
    let left = &npc(&w, id).gear.as_ref().unwrap().carried;
    assert_eq!(left, &vec![dirty, poisoned]);
}

/// What: a slanted vehicle wall blocks adjacent `can_walk` and `way_to`, so
/// a resident never treats the wall-separated tile as directly reachable.
/// Why: returning `Some(at)` at distance 1 across a `vehicle_wall` would make
/// `look_after` loop on `Turn::Done`. How: place a rotated two-board vehicle
/// and check `can_walk` and `way_to` across its slanted wall.
#[test]
fn a_vehicle_wall_blocks_adjacent_can_walk_and_way_to() {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[
            "..............",
            "..............",
            "..............",
            ".............."
        ],
        "fill_ter":"t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(&data().0).unwrap(), at(0, 3)).unwrap();
    w.enable_community(&data().1).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    let cars = VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"f","item":"coin","location":"structure",
                "symbol":"+","durability":100,"flags":["MOUNTABLE","INITIAL_PART"]},
            {"type":"vehicle_part","id":"board","item":"coin","location":"center",
                "symbol":"+","durability":100,"flags":["OBSTACLE"]},
            {"type":"vehicle_part","id":"seat","item":"coin","location":"center",
                "symbol":"#","durability":100,"flags":["SEAT","BOARDABLE"]},
            {"type":"vehicle","id":"wall","name":"wall","parts":[
                {"x":0,"y":0,"parts":["f","board"]},
                {"x":1,"y":0,"parts":["f","board"]},
                {"x":1,"y":1,"parts":["f","seat"]}
            ]}
        ])
        .to_string(),
    )
    .unwrap();
    w.enable_vehicles(&cars, Calendar::default()).unwrap();
    w.spawn_vehicle("wall", at(5, 1), crate::Direction::SouthEast, 0)
        .unwrap();
    let (near, far) = (at(5, 2), at(6, 1));
    assert!(w.vehicle_wall(near, far));
    assert!(!w.can_walk(near, far));
    assert_ne!(w.way_to(near, far), Some(far));
    assert_ne!(w.way_to(near, far), Some(near));
}

/// A resident who arrived in play has no starting inventory in the receiving
/// world. Check a real meal and refuse losses of live or unissued items.
#[test]
fn late_resident_can_spend_its_own_meal_and_reload() {
    let start = || camp(Some(Wave::CURRENT));
    let mut w = start();
    pass(&mut w, 1);
    let id = add(&mut w, "cook", at(5, 1), Duty::Follow, &["ration", "coin"]);
    let gear = npc(&w, id).gear.as_ref().unwrap();
    let (ration, coin) = (gear.carried[0], gear.carried[1]);
    w.npc_mut(id).needs.thirst = 200;
    w.npc_mut(id).needs.stored_kcal = 14_000;
    pass(&mut w, 300);
    assert_eq!(state(&w, id)["spent"], json!([ration]));
    assert_eq!(bytes(&load(start(), &bytes(&w)).unwrap()), bytes(&w));
    for bad in [0, coin, w.last_item_id() + 1] {
        assert_eq!(
            refusal(start(), &w, "/features/survival/spent", json!([bad])),
            "invalid resident survival state"
        );
    }
}

/// A bandage given to a late companion belongs to the handover record.
/// Spending the final charge must erase that entry without a second loss.
#[test]
fn late_resident_spends_handed_over_medicine_once() {
    let start = || {
        let mut w = camp(Some(Wave::CURRENT));
        let pack = w.insert_items(crate::Item::Bandage, 1, None).unwrap();
        (w, pack)
    };
    let (mut w, pack) = start();
    pass(&mut w, 1);
    let id = add(&mut w, "cook", at(1, 1), Duty::Follow, &["pack"]);
    let gear = w.npc_mut(id).gear.as_mut().unwrap();
    gear.worn = std::mem::take(&mut gear.carried);
    w.give_companion(id, pack, Handover::Carry).unwrap();
    assert!(npc(&w, id)
        .features
        .kit
        .as_ref()
        .unwrap()
        .got
        .contains(&pack));
    let mut w = load(start().0, &bytes(&w)).unwrap();
    w.npc_mut(id).hp = 40;
    wait(&mut w, 40);
    assert!(w.cargo_item(pack).is_none());
    assert!(npc(&w, id).features.kit.is_none());
    assert!(state(&w, id)["spent"].is_null());
    assert_eq!(state(&w, id)["dressings"]["0"]["bandage_wounds"], 44);
    assert_eq!(bytes(&load(start().0, &bytes(&w)).unwrap()), bytes(&w));
}

/// What: companions cannot drink from a canteen separated by a closed door or
/// solid concrete wall on `W_COMPANION_WATER_REACH`, while open paths still
/// quench thirst and pre-gate waves keep legacy behavior. Why: #356 drained
/// unreachable canteens across walls and closed doors. How: build 14x5 rooms
/// with open floor, a closed door, and a walled pocket containing a canteen.
#[test]
fn companion_water_requires_open_path_on_current_wave() {
    let catalog = Catalog::from_json(
        &json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"terrain","id":"t_concrete_wall","name":"concrete wall","symbol":"#","move_cost":0},
            {"type":"terrain","id":"t_door_c","name":"closed door","symbol":"+","move_cost":0,"open":"t_floor"},
            {"type":"CONTAINER","id":"canteen","name":"canteen","weight":"100 g","volume":"1500 ml","contains":"1500 ml","watertight":true},
            {"type":"COMESTIBLE","comestible_type":"DRINK","id":"water_clean","name":"clean water","phase":"liquid","volume":"250 ml","weight":"250 g","quench":50,"charges":1}
        ])
        .to_string(),
    )
    .unwrap();
    let run = |wave: Wave, rows: [&str; 5], npc_at: Point, bottle_at: Point| {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows,
            "fill_ter": "t_floor",
            "terrain": { "#": "t_concrete_wall", "+": "t_door_c" }
        }))
        .unwrap();
        let mut w = World::new(spec.build(&catalog).unwrap(), at(0, 0)).unwrap();
        w.enable_community(&data().1).unwrap();
        w.enable_wave(wave).unwrap();
        let cars = VehicleCatalog::from_json("[]").unwrap();
        w.enable_vehicles(&cars, Calendar::default()).unwrap();
        let id = w.spawn_npc("cook", npc_at).unwrap();
        w.npc_mut(id).duty = Duty::Follow;
        w.npc_mut(id).needs.thirst = 152;
        let bottle = w.place_single_by_id(bottle_at, "canteen").unwrap();
        let clean = catalog.item_kind("water_clean").unwrap();
        let _ = w.place_liquid(bottle, clean, 6).unwrap();
        pass(&mut w, 300);
        let left = w.contents(bottle).map_or(0, |l| l.charges);
        (w.npc(id).unwrap().needs.thirst, left)
    };
    let open = [
        "..............",
        "..............",
        "..............",
        "..............",
        "..............",
    ];
    let door = [
        "....#.........",
        "....#.........",
        "....+.........",
        "....#.........",
        "....#.........",
    ];
    let sealed = [
        "....#####.....",
        "....#...#.....",
        "....#...#.....",
        "....#...#.....",
        "....#####.....",
    ];
    let legacy = Wave::of_release("0.243.0").unwrap();
    // Open floor works on both current and legacy waves.
    assert_eq!(run(Wave::CURRENT, open, at(2, 2), at(6, 2)), (102, 5));
    // Closed door and sealed room block drinking on current wave.
    assert_eq!(run(Wave::CURRENT, door, at(2, 2), at(6, 2)), (152, 6));
    assert_eq!(run(Wave::CURRENT, sealed, at(2, 2), at(6, 2)), (152, 6));
    // Legacy waves keep the pre-gate behavior intact.
    assert_eq!(run(legacy, sealed, at(2, 2), at(6, 2)), (102, 5));
}
