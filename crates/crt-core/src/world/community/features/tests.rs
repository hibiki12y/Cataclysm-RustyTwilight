//! A small made-up camp, so that no edit of the BN data changes a result.
//! Its drill is a feature like any other, but only the tests have it.
use super::super::*;
use super::{keeper, Feature, Turn};
use crate::{
    vehicles::VehicleCatalog,
    Action, Calendar, Catalog,
    Direction::{East, West},
    MapSpec, Wave, MOVES_PER_TURN,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

/// The resident stands still for some turns, may drop things meanwhile and
/// may lose patience.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::community) struct Drill {
    begun: u64,
    lasted: u64,
    turns_left: u8,
    dropped: Vec<u64>,
    angry: bool,
    /// The resident dies in the pass of the drill.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    doomed: bool,
}

pub(in crate::world::community) const DRILL: Feature = Feature {
    name: "drill",
    wave: 1,
    check: Some(|case| {
        let begun = |n: &Npc| n.features.drill.as_ref().map(|d| d.begun);
        if let Some(start) = case.start.and_then(begun) {
            ensure!(begun(case.npc) == Some(start), "missing or replaced drill");
        }
        if let Some(drill) = &case.npc.features.drill {
            ensure!(
                drill.begun.checked_add(drill.lasted) == Some(case.world.elapsed_moves)
                    && drill.turns_left <= 5,
                "invalid drill"
            );
        }
        Ok(())
    }),
    hostile: |npc| npc.features.drill.as_ref()?.angry.then_some(true),
    gear: |npc, gear| {
        if let Some(drill) = &npc.features.drill {
            gear.carried.retain(|id| !drill.dropped.contains(id));
        }
    },
    pass: |w, id, start| {
        let elapsed = w.elapsed_moves - start;
        if let Some(drill) = &mut w.npc_mut(id).features.drill {
            drill.lasted += elapsed;
            if drill.doomed {
                w.hurt_npc(id, u16::MAX);
            }
        }
    },
    busy: |_, npc| {
        npc.features
            .drill
            .as_ref()
            .is_some_and(|d| d.turns_left > 0)
    },
    act: |w, actor| {
        let npc = w.npc_mut(actor.id);
        let drill = npc.features.drill.as_mut().filter(|d| d.turns_left > 0)?;
        drill.turns_left -= 1;
        npc.moves -= MOVES_PER_TURN;
        Some(Turn::Done)
    },
};

fn begin_drill(w: &mut World<'_>, id: u32) {
    let begun = w.elapsed_moves;
    w.npc_mut(id).features.drill = Some(Drill {
        begun,
        lasted: 0,
        turns_left: 4,
        dropped: Vec::new(),
        angry: false,
        doomed: false,
    });
}

/// Lay down the first thing the resident carries.
fn drop_one(w: &mut World<'_>, id: u32) {
    let npc = w.npc_mut(id);
    let item = npc.gear.as_mut().unwrap().carried.remove(0);
    let drill = npc.features.drill.as_mut().unwrap();
    drill.dropped.push(item);
    let (zone, at) = (npc.zone.clone(), npc.position);
    w.drop_stored_items(&zone, at, [item].into_iter());
}

fn data() -> &'static (Catalog, CommunityCatalog) {
    static DATA: OnceLock<(Catalog, CommunityCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let things = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"COMESTIBLE","comestible_type":"FOOD","id":"ration","name":"ration","volume":"1 ml","weight":"1 g","calories":300,"quench":20,"price":100},
            {"type":"MONSTER","id":"raider","hp":30,"speed":100,"attack_cost":100,"aggression":100,"vision_night":9,
                "melee_dice":2,"melee_dice_sides":1,"flags":["SEES"]},
            {"type":"MONSTER","id":"bomb","hp":1,"speed":100,"attack_cost":100,"aggression":100,"vision_night":9,
                "size":"TINY","flags":["SEES"],"death_function":["EXPLODE"]},
            {"type":"effect_type","id":"wrapped","name":["Wrapped"],"rating":"good","int_dur_factor":"6 h","max_intensity":16},
            {"type":"effect_type","id":"marked"},
            {"type":"effect_type","id":"rotting","name":["Rot","Deep rot"],"rating":"bad","permanent":true,"int_dur_factor":"8 h","max_intensity":3},
            {"type":"effect_type","id":"brief","max_duration":30},
            {"type":"bionic","id":"cell","name":"cell","description":"made up"},
            {"type":"mutation","id":"HORNED","name":"Horned","points":1,"description":"made up"},
            {"type":"mutation","id":"WEB_WALKER","name":"Web Walker","points":1,"description":"made up"}
        ]);
        let people = json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":9,"respects_u":5},
            {"type":"faction","id":"gang","name":"gang","likes_u":0,"respects_u":0,
                "relations":{"your_followers":{"kill on sight":true}}},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"cook","name_suffix":"cook","class":"helper","faction":"camp"},
            {"type":"npc","id":"clerk","name_suffix":"clerk","class":"helper","faction":"camp","mission_offered":"job"},
            {"type":"npc","id":"debtor","name_suffix":"debtor","class":"helper","faction":"camp","mission_offered":"last_job"},
            {"type":"npc","id":"thug","name_suffix":"thug","class":"helper","faction":"gang"},
            {"type":"mission_definition","id":"job","name":"supply","value":10,
                "goal":"MGOAL_FIND_ITEM","item":"ration","deadline_low":1,"deadline_high":1},
            {"type":"mission_definition","id":"last_job","name":"ransom","value":10,"fail":{"effect":["npc_die"]},
                "goal":"MGOAL_FIND_ITEM","item":"ration","deadline_low":1,"deadline_high":1}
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

fn floor() -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["..............","..............",".............."],"fill_ter":"t_floor"
    }))
    .unwrap();
    World::new(spec.build(&data().0).unwrap(), at(0, 1)).unwrap()
}

pub(in crate::world::community) fn empty_camp() -> World<'static> {
    let mut w = floor();
    w.enable_community(&data().1).unwrap();
    w
}

pub(in crate::world::community) fn bytes(w: &World<'_>) -> String {
    serde_json::to_string(&w.snapshot().unwrap()).unwrap()
}

/// A game with the rules of this release and one companion who has two rations.
pub(in crate::world::community) fn new_game() -> World<'static> {
    let mut w = empty_camp();
    w.enable_wave(Wave::CURRENT).unwrap();
    // Without any vehicle, but saved gear counts as cargo.
    let cars = VehicleCatalog::from_json("[]").unwrap();
    w.enable_vehicles(&cars, Calendar::default()).unwrap();
    let id = w.spawn_npc("cook", at(1, 2)).unwrap();
    let carried = [0, 1].map(|_| w.place_single_by_id(at(0, 0), "ration").unwrap());
    for item in carried {
        w.store_cargo(item).unwrap();
    }
    let npc = w.npc_mut(id);
    npc.duty = Duty::Follow;
    npc.gear = Some(NpcGear {
        carried: carried.into(),
        ..NpcGear::default()
    });
    w
}

pub(in crate::world::community) fn load(
    mut start: World<'static>,
    save: &str,
) -> Result<World<'static>> {
    start.restore_snapshot(&serde_json::from_str(save)?, |_| unreachable!())?;
    Ok(start)
}

/// Load a save after one edit and return the reason why it was refused.
pub(in crate::world::community) fn refusal(
    start: World<'static>,
    save: &World<'_>,
    path: &str,
    value: Value,
) -> String {
    let mut save: Value = serde_json::from_str(&bytes(save)).unwrap();
    let npc = save.pointer_mut("/community/npcs/0").unwrap();
    let (parent, key) = path.rsplit_once('/').unwrap();
    let parent = npc.pointer_mut(parent).unwrap();
    if value.is_null() {
        parent.as_object_mut().unwrap().remove(key).unwrap();
    } else {
        parent[key] = value;
    }
    load(start, &save.to_string()).unwrap_err().to_string()
}

/// Everything a turn of the residents can change, on one line each.
fn ledger(w: &World<'_>) -> Vec<String> {
    let row = |n: &Npc| {
        format!(
            "{} {},{} hp{} moves{} kills{} {:?} thirst{} food{} {:?}",
            n.template,
            n.position.x,
            n.position.y,
            n.hp,
            n.moves,
            n.kills,
            n.duty,
            n.needs.thirst,
            n.food_kcal,
            n.quest.as_ref().map(|q| q.status),
        )
    };
    let camp = w.camp().unwrap();
    let others = format!(
        "hp{} foes{} camp{}/{} trust{}",
        w.hp(),
        w.monsters().len(),
        camp.food_kcal,
        camp.water,
        w.reputation("camp").unwrap().likes
    );
    w.npcs().map(row).chain([others]).collect()
}

/// A camp from before the first wave plays as it always did: a forager, a
/// companion, a clerk whose job runs out and a thug all take their turns. The
/// expected lines were written down before the turns moved into features.
#[test]
fn residents_of_an_earlier_campaign_take_the_same_turns() {
    let mut w = empty_camp();
    let cook = w.spawn_npc("cook", at(1, 1)).unwrap();
    w.interact_npc(cook, NpcAction::Follow).unwrap();
    w.interact_npc(cook, NpcAction::Settle).unwrap();
    let mate = w.spawn_npc("cook", at(1, 0)).unwrap();
    w.interact_npc(mate, NpcAction::Follow).unwrap();
    let clerk = w.spawn_npc("clerk", at(1, 2)).unwrap();
    w.interact_npc(clerk, NpcAction::Accept).unwrap();
    w.place_single_by_id(at(7, 0), "ration").unwrap();
    w.spawn_npc("thug", at(13, 2)).unwrap();
    w.interact_npc(cook, NpcAction::Forage).unwrap();
    w.advance_time(300).unwrap();
    let foraging = ledger(&w);
    let mut loaded = load(empty_camp(), &bytes(&w)).unwrap();
    for w in [&mut w, &mut loaded] {
        w.advance_time(1500).unwrap();
        assert!(!bytes(w).contains("features"));
    }
    assert_eq!(bytes(&loaded), bytes(&w));
    let mut night = w.clone();
    night.advance_time(9_000_000).unwrap();
    w.spawn_monster(at(9, 0), "raider").unwrap();
    for way in [East, East, East, East, West] {
        w.apply(Action::Step(way));
    }
    for _ in 0..4 {
        w.apply(Action::Wait);
    }
    assert_eq!(
        foraging,
        [
            "cook 4,0 hp84 moves58 kills0 Forage thirst0 food0 None",
            "cook 1,0 hp84 moves0 kills0 Follow thirst0 food0 None",
            "clerk 1,2 hp84 moves0 kills0 Guard thirst0 food0 Some(Active)",
            "thug 13,2 hp84 moves0 kills0 Guard thirst0 food0 None",
            "hp100 foes0 camp0/0 trust9",
        ]
    );
    assert_eq!(
        ledger(&night),
        [
            "cook 2,2 hp84 moves0 kills0 Settled thirst280 food0 None",
            "cook 1,0 hp84 moves0 kills0 Follow thirst300 food0 None",
            "clerk 1,2 hp84 moves0 kills0 Guard thirst300 food0 Some(Failed)",
            "thug 13,2 hp84 moves0 kills0 Guard thirst300 food0 None",
            "hp100 foes0 camp0/0 trust6",
        ]
    );
    assert_eq!(
        ledger(&w),
        [
            "cook 2,2 hp84 moves0 kills0 Settled thirst0 food0 None",
            "cook 3,0 hp84 moves0 kills1 Follow thirst0 food0 None",
            "clerk 1,2 hp84 moves0 kills0 Guard thirst0 food0 Some(Active)",
            "thug 4,2 hp84 moves0 kills0 Guard thirst0 food0 None",
            "hp96 foes0 camp300/20 trust9",
        ]
    );
}

/// A companion kills a bomb whose blast takes the player along, or a thug
/// strikes the player down. Only the thug ends the turns of the residents: the
/// second companion walks on after the blast, as in every earlier release.
/// The next second of a player who is revived depends on it. The expected
/// lines were written down before the turns moved into features.
#[test]
fn only_a_blow_against_the_player_ends_the_turns_of_the_others() {
    let mut end = Vec::new();
    for (first, bomb) in [("cook", true), ("thug", false)] {
        let mut w = empty_camp();
        w.enable_lifecycle(5).unwrap();
        w.enable_death_effects().unwrap();
        w.enable_death_spawns().unwrap();
        w.enable_death_blasts().unwrap();
        w.spawn_npc(first, at(1, 1)).unwrap();
        let second = w.spawn_npc("cook", at(5, 0)).unwrap();
        w.npc_mut(second).duty = Duty::Follow;
        if bomb {
            w.spawn_monster(at(2, 1), "bomb").unwrap();
        }
        w.hp = 5;
        w.apply(Action::Wait);
        end.push(format!("player hp{} foes{}", w.hp(), w.monsters().len()));
        end.extend(w.npcs().map(|n| {
            format!(
                "{} {},{} hp{} moves{} kills{}",
                n.template, n.position.x, n.position.y, n.hp, n.moves, n.kills
            )
        }));
    }
    assert_eq!(
        end,
        [
            "player hp0 foes0",
            "cook 1,1 hp84 moves0 kills1",
            "cook 4,0 hp84 moves0 kills0",
            "player hp0 foes0",
            "thug 1,1 hp84 moves0 kills0",
            "cook 5,0 hp84 moves0 kills0"
        ]
    );
}

/// Two residents of an earlier campaign die while a day passes: one of thirst
/// and one because a job with a deadly end ran out. Both leave what they
/// carried on their square, and each failed job costs trust once. The expected
/// lines were written down before these rules moved into features.
#[test]
fn residents_of_an_earlier_campaign_die_as_they_did() {
    let start = || {
        let mut w = empty_camp();
        let cars = VehicleCatalog::from_json("[]").unwrap();
        w.enable_vehicles(&cars, Calendar::default()).unwrap();
        for (kind, x) in [("cook", 3), ("debtor", 1), ("clerk", 5)] {
            let id = w.spawn_npc(kind, at(x, 2)).unwrap();
            let item = w.place_single_by_id(at(0, 0), "ration").unwrap();
            w.store_cargo(item).unwrap();
            w.npc_mut(id).gear = Some(NpcGear {
                carried: vec![item],
                ..NpcGear::default()
            });
        }
        w.npc_mut(1).needs.thirst = 1100;
        w.enable_mission_events(None).unwrap();
        w
    };
    let mut w = start();
    for x in [0, 4] {
        w.player = at(x, 1);
        let id = if x == 0 { 2 } else { 3 };
        w.interact_npc(id, NpcAction::Accept).unwrap();
    }
    w.advance_time(9_000_000).unwrap();
    let mut end: Vec<_> = w
        .npcs()
        .map(|n| {
            let job = n.quest.as_ref().map(|q| q.status);
            format!("{} hp{} {:?} {:?}", n.template, n.hp, n.needs.death, job)
        })
        .collect();
    end.extend(
        w.instances()
            .filter_map(|it| Some((it.id, it.position?)))
            .map(|(id, p)| format!("ration {id} at {},{}", p.x, p.y)),
    );
    end.push(format!("trust{}", w.reputation("camp").unwrap().likes));
    assert_eq!(bytes(&load(start(), &bytes(&w)).unwrap()), bytes(&w));
    assert_eq!(
        end,
        [
            "cook hp0 Some(Dehydration) None",
            "debtor hp0 None Some(Failed)",
            "clerk hp84 None Some(Failed)",
            "ration 1 at 3,2",
            "ration 2 at 1,2",
            "trust3"
        ]
    );
}

/// A companion on a drill lets the player walk away and follows afterwards.
/// Saving and loading after every step must lead to the same game, bytes
/// included, as playing on. A game without a drill never mentions one.
#[test]
fn a_feature_takes_turns_and_continues_after_a_load() {
    let mut plain = new_game();
    let mut w = new_game();
    begin_drill(&mut w, 1);
    for (step, stands) in [(1, 1), (2, 1), (3, 1), (4, 1), (5, 2)] {
        if step == 2 {
            drop_one(&mut w, 1);
        }
        let mut loaded = load(new_game(), &bytes(&w)).unwrap();
        for w in [&mut w, &mut loaded, &mut plain] {
            w.apply(Action::Step(East));
        }
        assert_eq!(bytes(&loaded), bytes(&w));
        assert_eq!(w.npc(1).unwrap().position.x, stands, "step {step}");
    }
    let drill = w.npc(1).unwrap().features.drill.as_ref().unwrap();
    assert_eq!((drill.turns_left, drill.lasted), (0, w.elapsed_moves));
    assert_eq!(
        w.instance(drill.dropped[0]).unwrap().position,
        Some(at(1, 2))
    );
    assert!(plain.npc(1).unwrap().position.x > 2);
    assert!(!bytes(&plain).contains("features"));
}

/// Time counts for a resident on a floor the player has left, and a drill
/// from the start of the game cannot be missing from a later save.
#[test]
fn a_feature_sees_the_time_pass_and_its_start() {
    let start = || {
        let mut w = new_game();
        w.npc_mut(1).duty = Duty::Guard;
        begin_drill(&mut w, 1);
        w
    };
    let mut w = start();
    w.enter_zone("away", Some(floor())).unwrap();
    w.advance_time(50_000).unwrap();
    let drill = w.npc(1).unwrap().features.drill.as_ref().unwrap();
    assert_eq!((drill.turns_left, drill.lasted), (4, w.elapsed_moves));
    let mut w = start();
    w.advance_time(100).unwrap();
    load(start(), &bytes(&w)).unwrap();
    let error = refusal(start(), &w, "/features", Value::Null);
    assert_eq!(error, "missing or replaced drill");
}

/// A save may differ from the starting residents only where the state of a
/// feature says so. Try each difference with and without that state, a state
/// that does not fit the clock, and one that no known feature has.
#[test]
fn a_save_explains_every_change_of_a_resident() {
    let mut calm = new_game();
    begin_drill(&mut calm, 1);
    calm.advance_time(100).unwrap();
    let mut w = calm.clone();
    drop_one(&mut w, 1);
    let npc = w.npc_mut(1);
    npc.features.drill.as_mut().unwrap().angry = true;
    npc.hostile = true;
    load(new_game(), &bytes(&w)).unwrap();
    for (path, value, reason) in [
        (
            "/features/drill/angry",
            json!(false),
            "invalid NPC statistics",
        ),
        (
            "/features/drill/dropped",
            json!([]),
            "invalid NPC statistics",
        ),
        ("/hostile", json!(false), "invalid NPC statistics"),
        ("/features", Value::Null, "invalid NPC statistics"),
        ("/features/drill/lasted", json!(99), "invalid drill"),
        ("/features/drill/turns_left", json!(6), "invalid drill"),
        ("/features/march", json!({}), "unknown field `march`"),
    ] {
        let error = refusal(new_game(), &w, path, value);
        assert!(error.contains(reason), "{path}: {error}");
    }
    for (path, value) in [("/hostile", json!(true)), ("/gear", Value::Null)] {
        let error = refusal(new_game(), &calm, path, value);
        assert_eq!(error, "invalid NPC statistics", "{path}");
    }
}

/// Whoever adds a field to `Features` and forgets its row, the wave or the
/// check must notice here, not when players load their saves. The names come
/// from the reader, which lists every field when it meets an unknown one.
#[test]
fn every_state_has_a_row_that_checks_it() {
    let error = serde_json::from_value::<Features>(json!({ "?": 0 })).unwrap_err();
    let text = error.to_string();
    let fields: Vec<_> = text.split('`').skip(3).step_by(2).collect();
    assert!(fields.contains(&"drill"), "{text}");
    for field in fields {
        assert_eq!(keeper(field).unwrap().name, field);
    }
    // No row at all, one without a check and one without a wave.
    for name in ["march", "brawl", "needs"] {
        let error = keeper(name).err().unwrap().to_string();
        assert!(error.contains("no row with a wave and a check"), "{error}");
    }
}

/// New state belongs to new games. A save of an earlier release that suddenly
/// contains some was edited, so refuse it instead of playing by other rules.
#[test]
fn an_earlier_game_has_no_state_of_a_later_wave() {
    let start = || {
        let mut w = empty_camp();
        w.spawn_npc("cook", at(1, 1)).unwrap();
        w
    };
    let mut w = start();
    begin_drill(&mut w, 1);
    let error = load(start(), &bytes(&w)).unwrap_err().to_string();
    assert_eq!(error, "resident state drill needs the rules of wave 1");
}

/// The job pass runs before the features that come after it in the list. One
/// of them can still kill, as the drill does here, so the clock must end the
/// talk and the jobs of the dead at its end. Without that the save is refused.
/// How: a resident with an accepted job dies in the drill, then save and load.
#[test]
fn a_death_after_the_job_pass_fails_the_job() {
    let mut w = floor();
    w.enable_wave(crate::Wave::CURRENT).unwrap();
    w.enable_community(&data().1).unwrap();
    let id = w.spawn_npc("clerk", at(1, 1)).unwrap();
    let initial = w.clone();
    w.interact_npc(id, NpcAction::Accept).unwrap();
    begin_drill(&mut w, id);
    w.npc_mut(id).features.drill.as_mut().unwrap().doomed = true;
    w.advance_time(100).unwrap();
    assert!(!w.npc(id).unwrap().alive());
    let job = w.npc(id).unwrap().quest.as_ref().unwrap();
    assert_eq!(job.status, QuestStatus::Failed);
    let mut next = initial;
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
}
