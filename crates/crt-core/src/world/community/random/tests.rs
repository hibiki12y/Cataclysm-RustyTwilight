use super::super::*;
use super::{chance, HOUR};
use crate::{gates, Calendar, Catalog, MapSpec, Wave};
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

fn opener_room() -> Result<World<'static>> {
    let things = crate::catalog::checkout::data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".".repeat(48); 48], "fill_ter": "t_floor"
    }))?;
    let mut world = World::new(spec.build(things)?, at(34, 34))?;
    world.enable_wave(Wave::CURRENT)?;
    world.enable_community(&things.community_catalog()?.standard())?;
    world.enable_mission_events(None)?;
    Ok(world)
}

/// Compare the doctor and common-class draws with installed NPC data.
/// Recreate each new class before restoring its name, gear and quest.
#[test]
fn scenario_resident_is_seeded_and_offers_an_opener() -> Result<()> {
    let initial = opener_room()?;
    let mut classes = BTreeSet::new();
    let mut missions = BTreeSet::new();
    for seed in 0..16 {
        let mut world = initial.clone();
        world.start_scenario_resident(seed, None)?;
        let resident = world.npc(1).unwrap();
        let template = &world.community.as_ref().unwrap().data.templates()[&resident.template];
        assert_eq!(resident.template, super::OPENER);
        assert_eq!(resident.position, at(33, 33));
        assert_eq!(resident.faction, "no_faction");
        assert_eq!(resident.duty, Duty::Guard);
        assert_eq!(template.chat, "TALK_SHELTER");
        assert!(!resident.hostile && !resident.name.is_empty());
        let class = &template.class;
        assert!(
            matches!(class.as_str(), "NC_NONE" | "NC_DOCTOR")
                || initial.community.as_ref().unwrap().data.classes()[class].common
        );
        let quest = world.npc_quest(1).unwrap();
        assert!(quest.events.rewards.opener);
        assert!(!quest.uses_mission_route());
        missions.insert(quest.id.clone());
        if classes.insert(class.clone()) {
            let mut loaded = initial.clone();
            loaded.start_scenario_resident(seed, None)?;
            loaded.restore_snapshot(&world.snapshot()?, |_| unreachable!())?;
            assert_eq!(bytes(&world), bytes(&loaded));
        }
    }
    assert!(classes.contains("NC_DOCTOR"));
    assert!(classes.len() > 2, "{classes:?}");
    assert!(missions.len() > 1);
    Ok(())
}

/// Older web saves used a fixed scavenger north of this survivor.
/// Rebuild that start through the scenario dispatcher and restore its snapshot.
#[test]
fn older_shelter_saves_keep_the_original_scavenger() -> Result<()> {
    let mut original = opener_room()?;
    let mut loaded = original.clone();
    original.spawn_npc("NPC_evac_shelter_survivor", at(34, 33))?;
    let characters = loaded.map().catalog().character_catalog()?;
    loaded.apply_scenario_start(
        &characters.scenarios["evacuee"],
        &characters.professions["unemployed"],
        1,
        None,
    )?;
    assert_eq!(bytes(&loaded), bytes(&original));
    loaded.restore_snapshot(&original.snapshot()?, |_| unreachable!())?;
    assert_eq!(bytes(&loaded), bytes(&original));
    Ok(())
}

/// BN checks submaps relative to the overmap tile's northwest corner.
/// Straddle its radius with an unrelated resident and leave the stairs free.
#[test]
fn nearby_resident_suppresses_only_the_extra_opening_npc() -> Result<()> {
    let mut room = opener_room()?;
    let mut near = room.clone();
    near.spawn_npc("NPC_evac_shelter_survivor", at(12, 12))?;
    near.start_scenario_resident(42, None)?;
    assert_eq!(near.npcs().count(), 1);
    room.spawn_npc("NPC_evac_shelter_survivor", at(11, 12))?;
    room.start_scenario_resident(42, Some(at(33, 33)))?;
    room.start_scenario_resident(42, None)?;
    assert_eq!(room.npcs().count(), 2);
    assert_eq!(room.npc(2).unwrap().template, super::OPENER);
    assert_ne!(room.npc(2).unwrap().position, at(33, 33));
    Ok(())
}

/// A profession's teammate occupies a free square but does not replace the
/// scenario survivor. Both keep their own faction and duty.
#[test]
fn profession_team_and_opening_resident_coexist() -> Result<()> {
    let mut world = opener_room()?;
    world.start_profession_followers(&["NC_DOCTOR".into()], 42, None, false)?;
    world.start_scenario_resident(42, None)?;
    let teammate = world.npc(1).unwrap();
    let resident = world.npc(2).unwrap();
    assert_ne!(teammate.position, resident.position);
    assert_eq!(teammate.faction, "your_followers");
    assert_eq!(teammate.duty, Duty::Follow);
    assert_eq!(resident.faction, "no_faction");
    assert_eq!(resident.duty, Duty::Guard);
    Ok(())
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

/// The same start and days under two waves. A Korean player has a name from
/// BN's Korean list for each arrival in a new world only. A world that began
/// before the rule shows the names its player knows. The rule must not change
/// anything else, so the two saves differ in the number of the wave alone, and
/// a restored game gives the same names again.
#[test]
fn arrivals_of_new_worlds_have_a_korean_name_to_show() {
    let play = |wave: u16| {
        let mut w = fresh(2.0, false);
        w.enable_wave(Wave::try_from(wave).unwrap()).unwrap();
        w.enable_mission_events(None).unwrap();
        w.enable_mission_standing(7).unwrap();
        w.start_random_npcs(true, 7).unwrap();
        let start = w.clone();
        hours(&mut w, 120);
        (start, w)
    };
    let (mut loaded, new) = play(gates::NPC_KOREAN_NAMES);
    let (_, old) = play(gates::NPC_KOREAN_NAMES - 1);
    let state = |w: &World<'_>| {
        let mut save: Value = serde_json::from_str(&bytes(w)).unwrap();
        save.as_object_mut().unwrap().remove("wave").expect("wave");
        save
    };
    assert_eq!(state(&new), state(&old));
    loaded
        .restore_snapshot(&new.snapshot().unwrap(), |_| unreachable!())
        .unwrap();

    let list = super::Names::korean();
    let mut shown = BTreeSet::new();
    for npc in new.npcs() {
        assert_eq!(old.korean_resident_name(&npc.name), npc.name);
        let name = new.korean_resident_name(&npc.name);
        let (given, family) = name.split_once(' ').unwrap();
        let male = new.resident_is_man(npc);
        assert!(
            list.given[usize::from(male)].iter().any(|n| n == given),
            "{name}"
        );
        assert!(list.family.iter().any(|n| n == family), "{name}");
        assert_eq!(loaded.korean_resident_name(&npc.name), name);
        assert!(shown.insert(name), "two people are {name}");
    }
    assert!(shown.len() >= 3);
    assert_eq!(new.korean_resident_name("Somebody Else"), "Somebody Else");
}

/// Teammates of a profession and the resident of the first shelter roll their
/// names in other places than later arrivals. They need a Korean name too,
/// each a different one.
#[test]
fn people_of_the_start_have_a_korean_name_too() -> Result<()> {
    let mut world = opener_room()?;
    world.start_profession_followers(&["NC_DOCTOR"; 3].map(String::from), 42, None, false)?;
    world.start_scenario_resident(42, None)?;
    let names: BTreeSet<_> = world
        .npcs()
        .map(|n| world.korean_resident_name(&n.name))
        .collect();
    assert_eq!(names.len(), 4);
    assert!(names.iter().all(|name| !name.is_ascii()), "{names:?}");
    Ok(())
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
