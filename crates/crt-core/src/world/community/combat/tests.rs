//! The fights of residents, with the numbers that BN gives for made-up
//! weapons and foes. They need the private parts of a resident, so they are
//! here and not in tests/.
use super::*;
use crate::{
    community::{CommunityCatalog, NpcGear},
    vehicles::VehicleCatalog,
    Action, Calendar, Catalog, MapSpec, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::sync::{Arc, OnceLock};

fn data() -> &'static (Catalog, CommunityCatalog) {
    static DATA: OnceLock<(Catalog, CommunityCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let weapon = |id: &str, bash: u16, cut: u16, hit: i32, ml: u32, g: u32, flags: &[&str]| {
            json!({"type":"GENERIC","id":id,"name":id,"symbol":"/","bashing":bash,"cutting":cut,
                "to_hit":hit,"volume":format!("{ml} ml"),"weight":format!("{g} g"),"flags":flags,
                "techniques": if id == "knife" { vec!["RAPID"] } else { vec![] }})
        };
        let foe = |id: &str, hp: u16, diff: u16| {
            json!({"type":"MONSTER","id":id,"name":id,"hp":hp,"speed":100,"attack_cost":100,
                "aggression":100,"vision_night":9,"diff":diff,"flags":["SEES","IMMOBILE"]})
        };
        let things = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            weapon("bat", 26, 0, 3, 1750, 1133, &[]),
            weapon("pipe", 12, 0, 1, 500, 1250, &[]),
            weapon("knife", 2, 18, 1, 500, 558, &["STAB"]),
            weapon("spear", 4, 13, 1, 1750, 898, &["STAB", "REACH_ATTACK"]),
            weapon("pike", 9, 32, 0, 3500, 2500, &["STAB", "POLEARM", "REACH_ATTACK", "REACH3", "ALWAYS_TWOHAND"]),
            weapon("sword", 13, 34, 2, 2750, 1814, &[]),
            weapon("stick", 5, 0, 0, 500, 400, &[]),
            weapon("glued", 12, 0, 1, 500, 1250, &["NO_UNWIELD"]),
            foe("ogre", 40, 300),
            foe("cub", 40, 5),
            foe("log", 200, 0),
        ]);
        let people = json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":9,"respects_u":5},
            {"type":"faction","id":"gang","name":"gang","likes_u":0,"respects_u":0,
                "relations":{"your_followers":{"kill on sight":true}}},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"},
            {"type":"npc","id":"thug","name_suffix":"thug","class":"helper","faction":"gang"}
        ]);
        (
            Catalog::from_json(&things.to_string()).unwrap(),
            CommunityCatalog::from_json(&people.to_string()).unwrap(),
        )
    })
}

fn at(x: u16) -> Point {
    Point { x, y: 1 }
}

struct Setup {
    seed: u64,
    wave: Option<Wave>,
    player: u16,
    resident: u16,
    template: &'static str,
    weapon: Option<&'static str>,
    carried: &'static [&'static str],
    foes: &'static [(&'static str, u16)],
    /// Time and weather, which fields need.
    outdoors: bool,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            seed: 1,
            wave: Some(Wave::CURRENT),
            player: 0,
            resident: 6,
            template: "guard",
            weapon: Some("bat"),
            carried: &[],
            foes: &[],
            outdoors: false,
        }
    }
}

/// A corridor of three rows with one resident of strength, dexterity and
/// perception 8, no bravery and no skills.
fn start(setup: &Setup) -> (World<'static>, u32) {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":vec![".".repeat(14); 3],"fill_ter":"t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(&data().0).unwrap(), at(setup.player)).unwrap();
    if let Some(wave) = setup.wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(&data().0)).unwrap();
    w.seed_combat(setup.seed);
    if setup.outdoors {
        let noon = Calendar::new(0, 12, 14).unwrap();
        w.enable_environment(noon, setup.seed).unwrap();
    }
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    let cars = VehicleCatalog::from_json("[]").unwrap();
    w.enable_vehicles(&cars, Calendar::default()).unwrap();
    w.enable_community(&data().1).unwrap();
    let rules = Arc::make_mut(&mut w.community.as_mut().unwrap().data.0);
    for class in rules.classes.values_mut() {
        class.dexterity = super::super::defense::Dexterity::Saved(8);
        class.bravery = Some(0);
    }
    let id = w.spawn_npc(setup.template, at(setup.resident)).unwrap();
    let mut item = |name: &str| {
        let kind = w.map.catalog().item_kind(name).unwrap();
        w.place_ground_stack(at(setup.player), kind, 1).unwrap();
        let item = w.items.last_id;
        w.store_cargo(item).unwrap();
        item
    };
    let gear = NpcGear {
        weapon: setup.weapon.map(&mut item),
        carried: setup.carried.iter().map(|name| item(name)).collect(),
        worn: Vec::new(),
    };
    let npc = w.npc_mut(id);
    npc.strength = 8;
    npc.hp = npc.max_hp();
    let any = gear.ids().next().is_some();
    npc.gear = any.then_some(gear);
    for &(kind, x) in setup.foes {
        w.spawn_monster(at(x), kind).unwrap();
    }
    (w, id)
}

fn bytes(w: &World<'_>) -> String {
    serde_json::to_string(&w.snapshot().unwrap()).unwrap()
}

fn load(setup: &Setup, save: &str) -> anyhow::Result<World<'static>> {
    let (mut w, _) = start(setup);
    w.restore_snapshot(&serde_json::from_str(save)?, |_| unreachable!())?;
    Ok(w)
}

fn turn(w: &mut World<'_>) {
    w.apply(Action::Wait);
}

fn state(w: &World<'_>, id: u32) -> Combat {
    w.npc(id)
        .unwrap()
        .features
        .combat
        .clone()
        .unwrap_or_default()
}

fn held(w: &World<'_>, id: u32) -> Option<String> {
    let item = w.npc(id)?.gear.as_ref()?.weapon?;
    Some(w.item_id(w.cargo_item(item)?.kind).to_owned())
}

/// Two ogres are 30 of danger, and half of the resident's 32.6 plus at most
/// 10 is below that: with any seed the resident runs 5 to 10 turns and at
/// once steps to one of the squares without threat, none of them towards the
/// ogres. The flight goes on after a load.
#[test]
fn a_resident_runs_from_too_much_danger() {
    for seed in 1..=20 {
        let setup = Setup {
            seed,
            foes: &[("ogre", 10), ("ogre", 11)],
            ..Setup::default()
        };
        let (mut w, id) = start(&setup);
        let now = w.elapsed_moves;
        turn(&mut w);
        // A diagonal step needs the moves of a second turn.
        turn(&mut w);
        let after = state(&w, id);
        assert_eq!(after.danger, 30_000, "seed {seed}");
        let until = after.run_until.expect("runs");
        assert!((now + 500..=now + 1100).contains(&until), "{until}");
        let at_now = w.npc(id).unwrap().position;
        assert!(at_now != at(6) && at_now.x <= 6, "seed {seed}: {at_now:?}");
        assert!(matches!(
            w.resident_mood(id),
            Some(ResidentMood::Fleeing(_))
        ));
        let save = bytes(&w);
        let mut loaded = load(&setup, &save).unwrap();
        turn(&mut w);
        turn(&mut loaded);
        assert_eq!(bytes(&w), bytes(&loaded), "seed {seed}");
    }
}

/// One ogre is only 15: the resident never runs but goes to it. A cub is so
/// little that the assessment turns negative, as BN rewrites a low one.
#[test]
fn a_resident_fights_a_danger_below_their_courage() {
    for seed in 1..=20 {
        let (mut w, id) = start(&Setup {
            seed,
            foes: &[("ogre", 10)],
            ..Setup::default()
        });
        for _ in 0..5 {
            turn(&mut w);
            assert_eq!(state(&w, id).run_until, None, "seed {seed}");
        }
        assert_eq!(state(&w, id).danger, 15_000);
        assert_eq!(w.npc(id).unwrap().position.x, 9);
        assert_eq!(w.resident_mood(id), Some(ResidentMood::Fighting));
    }
    let (mut w, id) = start(&Setup {
        foes: &[("cub", 10)],
        ..Setup::default()
    });
    turn(&mut w);
    assert_eq!(state(&w, id).danger, -7_500);
}

/// The values of BN's item::effective_dps for every weapon without skills, and
/// the moves of a swing. Better weapons give a greater value.
#[test]
fn weapons_are_valued_as_bn_values_them() {
    let (w, id) = start(&Setup {
        carried: &["pipe", "knife", "spear", "pike", "sword"],
        ..Setup::default()
    });
    let fighter = w.fighter(id);
    let gear = w.npc(id).unwrap().gear.clone().unwrap();
    let mut rated: Vec<(String, f64, u32)> = std::iter::once(None)
        .chain(gear.weapon.map(Some))
        .chain(gear.carried.iter().map(|&i| Some(i)))
        .map(|item| {
            let held = w.held_by_resident(item);
            let name = held.map_or("", |h| w.item_id(h.0)).to_owned();
            let value = w.weapon_value(&fighter, held, item.is_none());
            (name, value, w.attack_moves(&fighter, held))
        })
        .collect();
    rated.sort_by(|a, b| a.0.cmp(&b.0));
    let expected = [
        ("", 0.5178, 56),
        ("bat", 3.0469, 90),
        ("knife", 2.1544, 74),
        ("pike", 3.5321, 154),
        ("pipe", 1.1542, 84),
        ("spear", 1.9652, 87),
        ("sword", 7.7576, 115),
    ];
    for ((name, value, moves), (n, v, m)) in rated.iter().zip(expected) {
        assert_eq!((name.as_str(), *moves), (n, m));
        assert!((value - v).abs() < 0.001, "{n}: {value} != {v}");
    }
}

/// A blow rolls like a melee blow of the survivor: the damage follows the held
/// weapon and not the strength plus two, a swing costs the weapon's moves and
/// a miss is reported. Ten turns give eleven swings of a bat.
#[test]
fn a_blow_uses_the_weapon_and_its_moves() {
    let (mut w, id) = start(&Setup {
        foes: &[("log", 7)],
        ..Setup::default()
    });
    let mut blows = Vec::new();
    for _ in 0..10 {
        turn(&mut w);
        if let Some(report) = w.combat_report() {
            blows.extend(report.attacks.iter().cloned());
        }
    }
    assert!((10..=11).contains(&blows.len()), "{}", blows.len());
    let dealt: Vec<u16> = blows
        .iter()
        .map(|b| b.damage.iter().map(|d| d.dealt).sum())
        .collect();
    for (blow, &dealt) in blows.iter().zip(&dealt) {
        assert_eq!(blow.attacker, Combatant::Resident(id));
        match blow.result {
            HitResult::Hit => assert!((6..=17).contains(&dealt), "{dealt}"),
            HitResult::Critical => assert!((9..=26).contains(&dealt), "{dealt}"),
            _ => assert_eq!(dealt, 0),
        }
    }
    assert!(dealt.iter().any(|&d| d != dealt[0]), "{dealt:?}");
}

/// Beside a foe the resident takes the better of the carried weapons, which
/// costs 15 moves with empty hands, and strikes with it the next second. The
/// change stays after a load, and a dead resident drops both once and keeps no
/// combat state.
#[test]
fn a_resident_takes_the_best_weapon_and_keeps_no_state_when_dead() {
    let setup = Setup {
        weapon: None,
        carried: &["pipe", "bat"],
        foes: &[("log", 7)],
        ..Setup::default()
    };
    let (mut w, id) = start(&setup);
    turn(&mut w);
    assert_eq!(held(&w, id).as_deref(), Some("bat"));
    assert_eq!(w.npc(id).unwrap().moves, 85);
    assert_eq!(w.combat_report(), None);
    let save = bytes(&w);
    let mut loaded = load(&setup, &save).unwrap();
    assert_eq!(held(&loaded, id).as_deref(), Some("bat"));
    turn(&mut w);
    turn(&mut loaded);
    assert_eq!(bytes(&w), bytes(&loaded));
    assert!(w.combat_report().is_some());

    let hp = w.npc(id).unwrap().hp;
    w.hurt_part(id, BodyPart::Torso, hp);
    assert_eq!(w.npc(id).unwrap().features.combat, None);
    let dropped = bytes(&w);
    assert_eq!(bytes(&load(&setup, &dropped).unwrap()), dropped);
}

/// A spear reaches two squares: the resident changes to it at that distance,
/// for 30 moves, and strikes from there. A weapon of bash 5 is no weapon, and
/// one that cannot be put away stays in the hand.
#[test]
fn a_resident_weighs_only_what_they_can_fight_with() {
    let setup = Setup {
        carried: &["spear"],
        foes: &[("log", 9)],
        ..Setup::default()
    };
    let (mut w, id) = start(&setup);
    turn(&mut w);
    assert_eq!(w.npc(id).unwrap().position.x, 7);
    assert_eq!(held(&w, id).as_deref(), Some("bat"));
    turn(&mut w);
    assert_eq!(held(&w, id).as_deref(), Some("spear"));
    turn(&mut w);
    assert_eq!(w.npc(id).unwrap().position.x, 7);
    assert!(w.combat_report().is_some());

    for (weapon, carried) in [(None, &["stick"]), (Some("glued"), &["sword"])] {
        let (mut w, id) = start(&Setup {
            weapon,
            carried,
            foes: &[("log", 7)],
            ..Setup::default()
        });
        turn(&mut w);
        assert_eq!(held(&w, id).as_deref(), weapon);
    }
}

/// A hostile resident beside the survivor strikes with their weapon: blows
/// miss, are dodged, land on a part or are critical. Every turn the save loads
/// and goes on as the game without a load.
#[test]
fn a_hostile_resident_fights_the_survivor_the_same_after_every_load() {
    let mut results = std::collections::BTreeSet::new();
    for seed in [1, 4, 9] {
        let setup = Setup {
            seed,
            player: 5,
            template: "thug",
            ..Setup::default()
        };
        let (mut w, _) = start(&setup);
        let mut loaded = load(&setup, &bytes(&w)).unwrap();
        for n in 0..30 {
            turn(&mut w);
            turn(&mut loaded);
            let save = bytes(&w);
            assert_eq!(save, bytes(&loaded), "seed {seed} turn {n}");
            loaded = load(&setup, &save).unwrap();
            for blow in w.combat_report().iter().flat_map(|r| &r.attacks) {
                let landed = matches!(blow.result, HitResult::Hit | HitResult::Critical);
                assert_eq!(blow.part.is_some(), landed);
                results.insert(format!("{:?}", blow.result));
            }
            if w.hp == 0 {
                break;
            }
        }
    }
    assert!(results.len() >= 3, "{results:?}");
}

/// A fire near a resident without any foe makes them step away for 5 turns.
#[test]
fn a_resident_shies_from_a_fire() {
    let setup = Setup {
        outdoors: true,
        ..Setup::default()
    };
    let (mut w, id) = start(&setup);
    let now = w.elapsed_moves;
    w.add_field(at(8), FieldKind::Fire, 1).unwrap();
    turn(&mut w);
    // The clock stands at the end of the second when residents act.
    assert_eq!(state(&w, id).shy_until, Some(now + 100 + 500));
    assert_eq!(state(&w, id).threat, [0; 8]);
    assert_ne!(w.npc(id).unwrap().position, at(6));
    assert_eq!(w.resident_mood(id), Some(ResidentMood::AvoidingFire));
    let save = bytes(&w);
    let mut loaded = load(&setup, &save).unwrap();
    assert_eq!(bytes(&loaded), save);
    turn(&mut w);
    turn(&mut loaded);
    assert_eq!(bytes(&w), bytes(&loaded));
}

/// Every stored value is checked on a load: a time beyond the longest effect,
/// numbers out of range, a grip that differs from the gear, state of the dead,
/// an empty state and an unknown field are refused.
#[test]
fn a_damaged_combat_state_is_refused() {
    let setup = Setup {
        weapon: Some("pike"),
        foes: &[("log", 9)],
        ..Setup::default()
    };
    let (mut w, id) = start(&setup);
    turn(&mut w);
    assert!(state(&w, id).debt > 0, "{:?}", state(&w, id));
    let good = bytes(&w);
    assert_eq!(bytes(&load(&setup, &good).unwrap()), good);
    let now = w.elapsed_moves;
    for (field, value) in [
        ("run_until", json!(now + 1001)),
        ("shy_until", json!(now + 501)),
        ("danger", json!(-15_001)),
        ("threat", json!([-1, 0, 0, 0, 0, 0, 0, 0])),
        ("debt", json!(100_001)),
        ("grip", json!({"item": 999})),
        ("grip", json!("fists")),
        ("mood", json!(1)),
        ("", json!({})),
    ] {
        let mut save: Value = serde_json::from_str(&good).unwrap();
        let npc = save.pointer_mut("/community/npcs/0/features").unwrap();
        let combat = npc["combat"].as_object_mut().expect("saved");
        if field.is_empty() {
            npc["combat"] = value;
        } else {
            combat.insert(field.into(), value);
        }
        assert!(load(&setup, &save.to_string()).is_err(), "{field}");
    }
}

/// A campaign of an earlier release keeps its rules: strength plus two at
/// every blow, no flight, no weapon change and no new state in the save.
#[test]
fn an_earlier_release_fights_as_before() {
    for wave in [
        None,
        Wave::of_release("0.208.0"),
        Wave::of_release("0.209.0"),
    ] {
        let setup = Setup {
            wave,
            weapon: None,
            carried: &["bat"],
            foes: &[("log", 7), ("ogre", 10), ("ogre", 11)],
            ..Setup::default()
        };
        let (mut w, id) = start(&setup);
        if wave.is_none() {
            // The first releases had no saved gear rules for residents.
            w.npc_mut(id).gear = None;
        }
        turn(&mut w);
        turn(&mut w);
        assert_eq!(w.npc(id).unwrap().features.combat, None, "{wave:?}");
        assert_eq!(held(&w, id), None);
        assert_eq!(w.npc(id).unwrap().position, at(6));
        let damage: Vec<u16> = w
            .combat_report()
            .iter()
            .flat_map(|r| &r.attacks)
            .flat_map(|a| &a.damage)
            .map(|d| d.raw)
            .collect();
        assert!(damage.iter().all(|&d| d == 10), "{wave:?} {damage:?}");
        assert!(!bytes(&w).contains("\"combat\":{\"d"));
    }
}

/// An imported resident keeps the bravery of the BN save, which is a signed
/// char there, and BN reads all four members of the personality or none.
#[test]
fn an_imported_resident_keeps_the_saved_bravery() {
    let dir = std::env::temp_dir().join(format!("crt-bravery-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
    let write = |file: &str, row: Value| {
        std::fs::write(dir.join(file), format!("# version 30\n{row}")).unwrap();
    };
    write(
        "test.sav",
        json!({"turn":123,"player":{"id":1,"name":"Explorer","abs_pos":[-7,-7,0],
            "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000},
            "active_monsters":[]}),
    );
    let person = |id: u32, personality: Value| {
        json!({"name":format!("Neighbor {id}"),"id":id,"abs_pos":[-6 - i64::from(id),-7,0],
            "my_fac":"no_faction","myclass":"NC_SCAVENGER","attitude":1,"str_max":9,
            "personality":personality,"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR"},
            "inv":[{"typeid":"hammer"}],"body":{"torso":{"hp_cur":43,"hp_max":87}}})
    };
    let all = |bravery: i64| json!({"aggression":0,"bravery":bravery,"collector":0,"altruism":0});
    write(
        "o.-1.-1",
        json!({"layers":vec![json!([["field",32399],["house_01",1]]);21],
            "npcs":[person(2, all(15)), person(3, all(-11)), person(4, all(200)),
                person(5, json!({"aggression":0,"bravery":9})),
                person(6, json!({"bravery":9,"collector":0,"altruism":0}))]}),
    );
    std::fs::write(
        dir.join("maps/-1.-1.0/-1.-1.0.map"),
        json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",144]],
            "furniture":[],"items":[],"vehicles":[]}])
        .to_string(),
    )
    .unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let catalog = Catalog::load(&root).unwrap();
    let save = crate::BnSave::load_world(&dir.join("test.sav"), &catalog);
    std::fs::remove_dir_all(&dir).unwrap();
    let save = save.unwrap();
    let mut w = save.build_nearby(&catalog).unwrap();
    w.import_bn_save(&save).unwrap();
    w.enable_vehicles(catalog.vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    let bravery: Vec<(String, i32)> = w
        .npcs()
        .map(|n| (n.name.clone(), w.bravery_of(n.id)))
        .collect();
    let expected = [15, -11, -56, 0, 0];
    assert_eq!(bravery.len(), 5, "{bravery:?}");
    for (name, value) in bravery {
        let id: usize = name.strip_prefix("Neighbor ").unwrap().parse().unwrap();
        assert_eq!(value, expected[id - 2], "{name}");
    }
}

/// A reach weapon cannot strike through a slanted vehicle wall, neither at
/// distance 1 nor across two squares (npcmove.cpp `clear_shot_reach`).
#[test]
fn a_reach_weapon_cannot_strike_through_a_vehicle_wall() {
    let (catalog, people) = data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": vec!["......"; 6], "fill_ter": "t_floor"})).unwrap();
    let mut w = World::new(spec.build(catalog).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(catalog)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_community(people).unwrap();
    let part = |id: &str, flags: &[&str]| {
        json!({"type":"vehicle_part","id":id,"item":"steel_chunk","location":"center",
            "symbol":"+","durability":100,"flags":flags})
    };
    let vehicles = VehicleCatalog::from_json(
        &json!([
            part("f", &["MOUNTABLE", "INITIAL_PART"]),
            part("board", &["OBSTACLE"]),
            {"type":"vehicle","id":"wall","name":"wall","parts":[
                {"x":0,"y":0,"parts":["f","board"]},
                {"x":1,"y":0,"parts":["f","board"]},
                {"x":1,"y":1,"parts":["f"]}
            ]}
        ])
        .to_string(),
    )
    .unwrap();
    w.enable_vehicles(&vehicles, Calendar::default()).unwrap();
    w.spawn_vehicle("wall", Point { x: 2, y: 2 }, crate::Direction::East, 0)
        .unwrap();
    w.vehicle_mut(1).facing = crate::Direction::SouthEast;
    w.refresh_vehicle_sight();
    let (near, far) = (Point { x: 2, y: 3 }, Point { x: 3, y: 2 });
    assert!(w.vehicle_wall(near, far));
    assert!(!w.clear_reach(near, far, true));
    assert!(!w.clear_reach(Point { x: 1, y: 4 }, far, true));
    assert!(w.clear_reach(Point { x: 0, y: 0 }, Point { x: 2, y: 0 }, true));
}

/// A companion counts the survivor beside them as help: BN takes half of the
/// survivor's strength off the danger before the factor of a tenth.
#[test]
fn a_companion_counts_the_survivor_as_help() {
    let (mut w, id) = start(&Setup {
        player: 5,
        foes: &[("ogre", 10), ("ogre", 11)],
        ..Setup::default()
    });
    w.npc_mut(id).duty = Duty::Follow;
    turn(&mut w);
    assert_eq!(state(&w, id).danger, 28_496);
}
