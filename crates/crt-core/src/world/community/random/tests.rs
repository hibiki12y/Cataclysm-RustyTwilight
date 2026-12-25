use super::super::*;
use super::{chance, HOUR};
use crate::{Calendar, Catalog, MapSpec, Wave};
use serde_json::{json, Value};
use std::sync::OnceLock;

fn data(density: f64) -> &'static (Catalog, CommunityCatalog) {
    static OFTEN: OnceLock<(Catalog, CommunityCatalog)> = OnceLock::new();
    static NEVER: OnceLock<(Catalog, CommunityCatalog)> = OnceLock::new();
    let cell = if density > 0.0 { &OFTEN } else { &NEVER };
    cell.get_or_init(|| {
        let things = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"terrain","id":"t_wall","name":"wall","symbol":"#","move_cost":0},
            {"type":"COMESTIBLE","comestible_type":"FOOD","id":"ration","name":"ration","volume":"1 ml","weight":"1 g","calories":300,"quench":20,"price":100},
            {"type":"EXTERNAL_OPTION","name":"NPC_DENSITY","stype":"float","value":density}
        ]);
        let people = json!([
            {"type":"faction","id":"no_faction","name":"none","likes_u":0,"respects_u":0},
            {"type":"npc_class","id":"NC_NONE","name":"nobody","job_description":"nobody"},
            {"type":"npc_class","id":"NC_COWBOY","name":"cowboy","job_description":"rides","bonus_str":{"rng":[1,3]}},
            {"type":"npc_class","id":"NC_HIDDEN","name":"hidden","job_description":"no","common":false},
            {"type":"mission_definition","id":"MEAL","name":"meal","value":10,"origins":["ORIGIN_ANY_NPC"],
                "goal":"MGOAL_FIND_ITEM","item":"ration"},
            {"type":"mission_definition","id":"OTHER","name":"other","value":10,
                "goal":"MGOAL_FIND_ITEM","item":"ration"}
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

/// A room with a wall that hides its eastern half.
fn fresh(density: f64, wave: bool) -> World<'static> {
    let (things, people) = data(density);
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["......#......","......#......","............."],"fill_ter":"t_floor",
        "terrain":{"#":"t_wall"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(things).unwrap(), at(0, 0)).unwrap();
    w.enable_community(people).unwrap();
    if wave {
        w.enable_wave(Wave::CURRENT).unwrap();
    }
    let cars = crate::vehicles::VehicleCatalog::from_json("[]").unwrap();
    w.enable_vehicles(&cars, Calendar::default()).unwrap();
    w
}

fn started(chosen: bool) -> World<'static> {
    let mut w = fresh(2.0, true);
    // A campaign keeps a journal of its missions, which a restore replays.
    w.enable_mission_events(None).unwrap();
    w.enable_mission_standing(7).unwrap();
    w.start_random_npcs(chosen, 7).unwrap();
    w
}

fn bytes(w: &World<'_>) -> String {
    serde_json::to_string(&w.snapshot().unwrap()).unwrap()
}

fn load(save: &str) -> Result<World<'static>> {
    let mut w = started(true);
    w.restore_snapshot(&serde_json::from_str(save)?, |_| unreachable!())?;
    Ok(w)
}

fn hours(w: &mut World<'_>, n: u64) {
    for _ in 0..n {
        w.advance_time(HOUR as u32).unwrap();
    }
}

/// Without the option nobody comes and the save says nothing about them.
#[test]
fn nobody_arrives_while_the_option_is_off() {
    let mut w = started(false);
    assert!(!w.random_npcs_enabled());
    hours(&mut w, 72);
    assert_eq!(w.npcs().count(), 0);
    assert!(!bytes(&w).contains("random"));
}

/// BN's chance for one hour: `density / 24`, then less the more people there
/// are beyond 56 times the density.
#[test]
fn the_chance_of_an_hour_follows_the_density() {
    assert_eq!(chance(0, 0.1), 0.1 / 24.0);
    assert_eq!(chance(0, 48.0), 1.0);
    assert_eq!(chance(112, 1.0), 1.0 / 48.0);
    assert_eq!(chance(0, 0.0), 0.0);
    let mut none = fresh(0.0, true);
    none.start_random_npcs(true, 7).unwrap();
    hours(&mut none, 72);
    assert_eq!(none.npcs().count(), 0);
}

/// People come on the hour, out of sight, with a common class, a name, a
/// faction and one mission of their own.
#[test]
fn people_arrive_out_of_sight_with_a_mission() {
    let mut w = started(true);
    hours(&mut w, 120);
    let people: Vec<_> = w.npcs().cloned().collect();
    assert!(people.len() >= 3, "{}", people.len());
    let data = &w.community.as_ref().unwrap().data;
    for npc in &people {
        assert!(!w.can_see(npc.position), "{:?}", npc.position);
        let template = &data.templates()[&npc.template];
        assert_ne!(template.class, "NC_HIDDEN");
        assert_eq!(npc.faction, format!("solo_{}", npc.name));
        assert_eq!(npc.quest.as_ref().unwrap().id, "MEAL");
        assert!(w.reputation(&npc.faction).is_some());
        assert!(!npc.hostile);
    }
    let names: BTreeSet<_> = people.iter().map(|n| &n.name).collect();
    assert_eq!(names.len(), people.len());
}

/// Put somebody next to the survivor, as if they had walked up.
fn bring(w: &mut World<'_>, id: u32) {
    w.npc_mut(id).position = at(1, 0);
}

/// Three hours or more bring several people. One dies, one joins the survivor
/// and takes their mission. The save restores them all, and playing on from it
/// gives the same bytes as playing on without it. The same actions from the
/// start give them again.
#[test]
fn arrivals_survive_saving_loading_and_replaying() {
    let play = || {
        let mut w = started(true);
        hours(&mut w, 120);
        assert!(w.npcs().count() >= 3);
        w.hurt_npc(1, u16::MAX);
        bring(&mut w, 2);
        w.interact_npc(2, NpcAction::Accept).unwrap();
        w.interact_npc(2, NpcAction::Follow).unwrap();
        w.advance_time(100).unwrap();
        w
    };
    let mut w = play();
    assert_eq!(bytes(&play()), bytes(&w));
    let save = bytes(&w);
    let mut loaded = load(&save).unwrap();
    assert_eq!(bytes(&loaded), save);
    assert!(!loaded.npc(1).unwrap().alive());
    assert_eq!(loaded.npc(2).unwrap().duty, Duty::Follow);
    for w in [&mut w, &mut loaded] {
        hours(w, 48);
    }
    assert_eq!(bytes(&loaded), bytes(&w));
    assert_eq!(bytes(&load(&bytes(&w)).unwrap()), bytes(&w));
}

/// A save cannot rename an arrival, change who they were built from, when
/// they came or what they want, or drop the record of them.
#[test]
fn a_save_cannot_change_who_arrived() {
    let mut w = started(true);
    hours(&mut w, 120);
    let save: Value = serde_json::from_str(&bytes(&w)).unwrap();
    let born = "/community/random/born/0";
    for (path, key, value) in [
        (born, "seed", json!(1)),
        (born, "class", json!("NC_HIDDEN")),
        (born, "created", json!(HOUR * 10_000)),
        (born, "npc", json!(2)),
        ("/community/random", "density", json!(9000)),
        ("/community/npcs/0", "name", json!("Somebody Else")),
        ("/community/npcs/0", "faction", json!("no_faction")),
        ("/community", "random", Value::Null),
    ] {
        let mut save = save.clone();
        let parent = save.pointer_mut(path).unwrap().as_object_mut().unwrap();
        if value.is_null() {
            parent.remove(key);
        } else {
            parent.insert(key.into(), value);
        }
        assert!(load(&save.to_string()).is_err(), "{path} {key}");
    }
    assert!(load(&save.to_string()).is_ok());

    // Zero density can never produce an arrival, even if a save forges one.
    let mut zero_w = fresh(0.0, true);
    zero_w.enable_mission_events(None).unwrap();
    zero_w.enable_mission_standing(7).unwrap();
    zero_w.start_random_npcs(true, 7).unwrap();
    let mut zero_save = save;
    zero_save["community"]["random"]["density"] = json!(0);
    assert!(zero_w
        .restore_snapshot(
            &serde_json::from_value(zero_save).unwrap(),
            |_| unreachable!()
        )
        .is_err());
}

/// Games from before this rule keep their turns and cannot turn it on.
#[test]
fn an_earlier_game_has_no_arrivals() {
    let mut w = fresh(2.0, false);
    assert!(w.start_random_npcs(true, 7).is_err());
    w.start_random_npcs(false, 7).unwrap();
    hours(&mut w, 72);
    assert_eq!(w.npcs().count(), 0);
}

/// The names, classes, missions and factions of the checkout give whole
/// people, and a saved game with them loads again.
#[test]
fn the_checkout_gives_whole_people() {
    let things = crate::catalog::checkout::data();
    let people = things.community_catalog().unwrap().standard();
    let start = || {
        let row = format!("{}#{}", ".".repeat(10), ".".repeat(60));
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":vec![row; 20],"fill_ter":"t_floor","terrain":{"#":"t_wall"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(things).unwrap(), at(0, 0)).unwrap();
        w.enable_community(&people).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        let cars = crate::vehicles::VehicleCatalog::from_json("[]").unwrap();
        w.enable_vehicles(&cars, Calendar::default()).unwrap();
        w.start_random_npcs(true, 3).unwrap();
        // Far above any real setting, so that somebody comes every hour.
        let community = w.community.as_mut().unwrap();
        community.state.random.as_mut().unwrap().density = 48_000;
        w
    };
    let mut w = start();
    hours(&mut w, 40);
    let count = w.npcs().count();
    assert!(count >= 20, "{count}");
    let data = &w.community.as_ref().unwrap().data;
    let mut classes = BTreeSet::new();
    let mut jobs = BTreeSet::new();
    for npc in w.npcs() {
        assert!(data
            .classes()
            .contains_key(&data.templates()[&npc.template].class));
        classes.insert(&data.templates()[&npc.template].class);
        jobs.extend(npc.quest.as_ref().map(|q| q.id.as_str()));
    }
    assert!(classes.len() > 3, "{classes:?}");
    assert_eq!(
        jobs,
        BTreeSet::from([
            "MISSION_GET_FLAG",
            "MISSION_GET_INHALER",
            "MISSION_GET_RECORD_ACCOUNTING"
        ])
    );
    let save = bytes(&w);
    let mut loaded = start();
    loaded
        .restore_snapshot(&serde_json::from_str(&save).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&loaded), save);
}
