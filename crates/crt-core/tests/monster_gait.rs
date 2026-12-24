//! BN's monster movement: fences, doors, stumbling, flight after a bite,
//! pushes, footsteps and dangerous fields. Each game has one row or a small
//! yard, and monsters of speed 100 gain 100 moves in each second.
use crt_core::{
    community::CommunityCatalog, Action, Calendar, Catalog, FieldKind, MapSpec, MonsterAttitude,
    Point, Survivor, Wave, World, WorldSnapshot,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let monster = |id: &str, flags: &[&str], extra: Value| {
            let mut all = vec!["SEES", "HEARS"];
            all.extend_from_slice(flags);
            let mut row = json!({"type":"MONSTER","id":id,"hp":100,"speed":100,"aggression":100,
                "morale":100,"vision_day":20,"vision_night":20,"melee_dice":1,"melee_dice_sides":1,
                "default_faction":"pack",
                "flags":all});
            for (key, value) in extra.as_object().unwrap() {
                row[key] = value.clone();
            }
            row
        };
        // Monsters of no faction would fight each other for their mood.
        let mut rows = vec![
            json!({"type":"MONSTER_FACTION","name":"pack","friendly":"pack"}),
            json!({"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".",
                "flags":["TRANSPARENT"],"digging_results":{"result_ter":"t_pit"}}),
            json!({"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".",
                "flags":["TRANSPARENT"],"roof":"t_roof"}),
            json!({"type":"terrain","id":"t_wall","name":"wall","move_cost":0,"symbol":"#","roof":"t_roof"}),
            json!({"type":"terrain","id":"t_screen","name":"screen","move_cost":2,"symbol":"|"}),
            json!({"type":"terrain","id":"t_chainfence","name":"fence","move_cost":0,"symbol":"F",
                "flags":["TRANSPARENT","CLIMBABLE","BURROWABLE"]}),
            json!({"type":"terrain","id":"t_tree","name":"tree","move_cost":0,"symbol":"T",
                "flags":["CLIMBABLE"],"roof":"t_treetop"}),
            json!({"type":"terrain","id":"t_door_c","name":"door","move_cost":0,"symbol":"+",
                "open":"t_door_o"}),
            json!({"type":"terrain","id":"t_door_locked","name":"locked door","move_cost":0,"symbol":"+",
                "flags":["OPENCLOSE_INSIDE"],"open":"t_door_o","roof":"t_roof"}),
            json!({"type":"terrain","id":"t_door_o","name":"open door","move_cost":2,"symbol":"'",
                "flags":["TRANSPARENT"],"close":"t_door_c"}),
            monster("walker", &[], json!({})),
            monster("climber", &["CLIMBS"], json!({"speed":150})),
            monster("flier", &["FLIES", "LOUDMOVES"], json!({})),
            monster("opener", &["CAN_OPEN_DOORS"], json!({"speed":60})),
            monster("digger", &["DIGS"], json!({})),
            monster("mole", &["CAN_DIG", "NO_BREATHE"], json!({})),
            monster("biter", &["HIT_AND_RUN"], json!({})),
            monster("pusher", &["PUSH_MON"], json!({"melee_dice":10,"melee_dice_sides":10})),
            monster("post", &[], json!({"speed":0,"melee_dice":1,"melee_dice_sides":1})),
            monster("loud", &["LOUDMOVES"], json!({})),
            monster("planner", &[], json!({"path_settings":{"max_dist":20}})),
            monster(
                "porter",
                &["CAN_OPEN_DOORS"],
                json!({"path_settings":{"max_dist":20,"allow_open_doors":true}}),
            ),
            monster("rooted", &["CAN_OPEN_DOORS", "STATIONARY"], json!({})),
            monster("stake", &["IMMOBILE"], json!({"speed":0})),
            monster("careful", &["PATH_AVOID_FIRE"], json!({})),
        ];
        rows.push(json!({"type":"terrain","id":"t_window","name":"window","move_cost":0,
            "symbol":"\"","open":"t_door_o"}));
        rows.push(json!({"type":"furniture","id":"f_gate","name":"gate","move_cost_mod":-10,
            "required_str":-1,"symbol":"G","open":"f_gate_o"}));
        rows.push(json!({"type":"furniture","id":"f_gate_o","name":"open gate",
            "move_cost_mod":0,"required_str":-1,"symbol":"g","close":"f_gate"}));
        rows.push(json!({"type":"mutation","id":"GOODHEARING","name":"good hearing",
            "points":1,"hearing_modifier":1.5}));
        rows.push(json!({"type":"effect_type","id":"deaf","name":["dull","ringing","deaf"],
            "max_intensity":3,"int_dur_factor":"100 s","max_duration":"24 h"}));
        rows.push(json!({"type":"MONSTER","id":"sleeper","hp":100,"speed":100,"aggression":0,
            "morale":100,"melee_dice":1,"melee_dice_sides":1,"flags":[]}));
        Catalog::from_json(&Value::from(rows).to_string()).unwrap()
    })
}

fn spec(rows: &[&str]) -> MapSpec {
    serde_json::from_value(json!({"rows":rows,"fill_ter":"t_dirt","terrain":{
        "#":"t_wall","F":"t_chainfence","T":"t_tree","+":"t_door_c","L":"t_door_locked",
        "_":"t_floor","|":"t_screen","W":"t_window"},"furniture":{"G":"f_gate"}}))
    .unwrap()
}

/// A game with the survivor at `player`. `wave` picks the rules.
fn bare(rows: &[&str], player: Point, wave: Option<Wave>) -> World<'static> {
    let mut w = World::new(spec(rows).build(data()).unwrap(), player).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.seed_combat(7);
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_lifecycle(3).unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_advanced_tactics().unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w
}

fn game(rows: &[&str], player: Point, monsters: &[(Point, &str)]) -> World<'static> {
    let mut w = bare(rows, player, Some(Wave::CURRENT));
    for &(at, id) in monsters {
        w.spawn_monster(at, id).unwrap();
    }
    w
}

fn at(w: &World<'_>, i: usize) -> Point {
    w.monsters()[i].position
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// `monsters` are the starting population, as the game began with it.
fn load(rows: &[&str], player: Point, monsters: &[(Point, &str)], saved: &Value) -> World<'static> {
    let saved: WorldSnapshot = serde_json::from_value(saved.clone()).unwrap();
    let mut w = game(rows, player, monsters);
    w.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    w
}

/// A climber pays 150 to get on a fence and (150+100)/2 to leave it, a flier
/// 100 each way, and a walker or a roofed tree stops them. The speeds give
/// exactly one step per second, so the squares show the prices.
#[test]
fn only_climbers_and_fliers_cross_a_fence() {
    let rows = [".....F..."];
    let mut w = game(&rows, p(0, 0), &[(p(6, 0), "climber")]);
    w.advance_time(100).unwrap();
    assert_eq!(at(&w, 0), p(5, 0));
    assert_eq!(w.climbing(&w.monsters()[0]), Some(false));
    let saved = save(&w);
    let mut copy = load(&rows, p(0, 0), &[(p(6, 0), "climber")], &saved);
    for w in [&mut w, &mut copy] {
        w.advance_time(100).unwrap();
        assert_eq!(at(w, 0), p(4, 0));
    }
    assert_eq!(save(&copy), save(&w));

    let mut w = game(&rows, p(0, 0), &[(p(6, 0), "flier")]);
    w.advance_time(200).unwrap();
    assert_eq!(at(&w, 0), p(4, 0));

    for (rows, id) in [(".....F...", "walker"), (".....T...", "climber")] {
        let mut w = game(&[rows], p(0, 0), &[(p(6, 0), id)]);
        for _ in 0..20 {
            w.advance_time(100).unwrap();
            assert!(at(&w, 0).x > 5, "{id} passed {rows}");
        }
    }
}

/// Opening costs no moves and the next decision walks on. A monster of speed
/// 60 therefore opens in the first second and waits for its step. A locked
/// door opens only to an opener whose nine squares are all under a roof.
#[test]
fn openers_open_doors_and_locked_ones_from_inside() {
    let rows = [".....+..."];
    let mut w = game(&rows, p(0, 0), &[(p(6, 0), "opener")]);
    // The door is solid, so the survivor is only a sound.
    w.emit_sound(p(0, 0), 200).unwrap();
    w.advance_time(100).unwrap();
    assert_eq!(w.map().at(p(5, 0)).unwrap().terrain.id, "t_door_o");
    assert_eq!(at(&w, 0), p(6, 0));
    w.advance_time(100).unwrap();
    assert_eq!(at(&w, 0), p(5, 0));

    for (rows, open) in [(".....L...", false), ("_____L___", true)] {
        let mut w = game(&[rows], p(0, 0), &[(p(6, 0), "opener")]);
        w.emit_sound(p(0, 0), 200).unwrap();
        w.advance_time(200).unwrap();
        let door = &w.map().at(p(5, 0)).unwrap().terrain.id;
        assert_eq!(door == "t_door_o", open, "{rows}");
    }
}

/// A DIGS monster stays on ground that can be dug. A CAN_DIG monster goes
/// underground with its first dirt step, then enters the burrowable fence for
/// (100+0)/2 and is above ground there. Both states survive a save.
#[test]
fn burrowers_keep_to_their_ground() {
    let mut w = game(&[".....__.."], p(0, 0), &[(p(7, 0), "digger")]);
    for _ in 0..10 {
        w.advance_time(100).unwrap();
        assert!(at(&w, 0).x > 6);
    }
    let rows = ["....F..."];
    let mut w = game(&rows, p(0, 0), &[(p(6, 0), "mole")]);
    w.advance_time(100).unwrap();
    assert_eq!(at(&w, 0), p(5, 0));
    assert!(w.burrowed(&w.monsters()[0]));
    let copy = load(&rows, p(0, 0), &[(p(6, 0), "mole")], &save(&w));
    assert!(copy.burrowed(&copy.monsters()[0]));
    // Two halves: onto the fence, which ends the digging, and off it again.
    w.advance_time(100).unwrap();
    assert_eq!(at(&w, 0), p(3, 0));
    assert!(w.burrowed(&w.monsters()[0]));
    assert_eq!(w.monsters()[0].move_debt_hundredths(), 0);
}

/// HIT_AND_RUN flees for the rest of the turn of its blow and the five next
/// turns, and comes back. The flight is saved in the middle and both games go
/// on alike.
#[test]
fn a_biter_keeps_away_after_each_blow() {
    let rows = ["............"];
    let mut w = game(&rows, p(0, 0), &[(p(1, 0), "biter")]);
    w.advance_time(100).unwrap();
    let flee = |w: &World<'_>| w.monsters()[0].attitude(w.player()) == MonsterAttitude::Flee;
    assert!(flee(&w));
    assert_eq!(w.monsters()[0].retreat_until(), Some(600));
    w.advance_time(200).unwrap();
    assert_eq!(at(&w, 0), p(3, 0));
    let mut copy = load(&rows, p(0, 0), &[(p(1, 0), "biter")], &save(&w));
    for w in [&mut w, &mut copy] {
        w.advance_time(300).unwrap();
        assert!(flee(w), "still the fifth turn after the blow");
        w.advance_time(100).unwrap();
        assert!(!flee(w));
        assert_eq!(w.monsters()[0].retreat_until(), None);
    }
    assert_eq!(save(&copy), save(&w));
}

/// PUSH_MON gets past a weaker monster. A push moves the victim aside or, if
/// no square works, swaps the two. A step costs 100 and the price is
/// max(100, 200 - 10 * margin) = 100, so a push that moves the victim leaves
/// a debt of 100 and a trample none. Without advanced tactics nobody pushes.
#[test]
fn a_pusher_clears_its_way_and_pays_twice() {
    let rows = ["#########", ".........", "#########"];
    let (mut moved, mut trampled) = (0, 0);
    for seed in 0..60 {
        let mut w = bare(&rows, p(0, 1), Some(Wave::CURRENT));
        w.seed_combat(seed);
        w.spawn_monster(p(5, 1), "pusher").unwrap();
        w.spawn_monster(p(4, 1), "post").unwrap();
        w.advance_time(100).unwrap();
        if at(&w, 0) != p(4, 1) {
            continue;
        }
        let debt = w.monsters()[0].move_debt_hundredths();
        if at(&w, 1) == p(5, 1) {
            trampled += 1;
            assert_eq!(debt, 0);
            // The victim pays the 100 of the square that it left.
            assert_eq!(w.monsters()[1].move_debt_hundredths(), 100 * 100);
        } else {
            moved += 1;
            assert_eq!(debt, 100 * 100);
            assert_eq!(w.monsters()[1].down_until(), 300, "from 100: two turns");
        }
        let copy = load(
            &rows,
            p(0, 1),
            &[(p(5, 1), "pusher"), (p(4, 1), "post")],
            &save(&w),
        );
        assert_eq!(save(&copy), save(&w));
    }
    assert!(moved > 0 && trampled > 0, "{moved} {trampled}");
}

/// A walking monster out of sight is heard and marked near its square. The
/// mark is not its square's name and is saved. A flier makes no sound, even
/// with LOUDMOVES.
#[test]
fn footsteps_mark_an_unseen_walker() {
    let rows = ["...|...."];
    let mut w = game(&rows, p(0, 0), &[(p(6, 0), "loud")]);
    w.emit_sound(p(0, 0), 200).unwrap();
    w.advance_time(100).unwrap();
    assert_eq!(at(&w, 0), p(5, 0));
    let marks: Vec<_> = w.footfalls().collect();
    assert_eq!(marks.len(), 1);
    assert!(!w.can_see(marks[0]));
    assert!(w.sound_at(w.player()) > 15);
    let copy = load(&rows, p(0, 0), &[(p(6, 0), "loud")], &save(&w));
    assert_eq!(copy.footfalls().collect::<Vec<_>>(), marks);
    w.advance_time(200).unwrap();

    let mut w = game(&rows, p(0, 0), &[(p(6, 0), "flier")]);
    w.emit_sound(p(0, 0), 200).unwrap();
    w.advance_time(100).unwrap();
    assert_eq!(w.footfalls().count(), 0);
}

/// BN's `is_deaf` counts the deaf effect as well as gear, and a weaker one
/// takes its share of every sound. The walker of the last test makes a step of
/// the same loudness for a healthy, a half deaf and a deaf survivor.
#[test]
fn deafness_quiets_the_footsteps() {
    let heard = |seconds: u32| {
        let mut w = bare(&["...|...."], p(0, 0), Some(Wave::CURRENT));
        // The states of the survivor rest on the rules of needs and illness.
        w.enable_needs().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.spawn_monster(p(6, 0), "loud").unwrap();
        w.emit_sound(p(0, 0), 200).unwrap();
        if seconds > 0 {
            w.deafen(seconds).unwrap();
        }
        w.advance_time(100).unwrap();
        assert_eq!(at(&w, 0), p(5, 0));
        let saved = save(&w);
        let step = saved.pointer("/senses/zones/valley/steps/0/heard");
        step.map(|n| n.as_u64().unwrap())
    };
    let (whole, dull) = (heard(0).unwrap(), heard(200).unwrap());
    assert!(dull < whole, "{dull} {whole}");
    assert_eq!(heard(500), None);
}

/// A monster with nothing to do stumbles one second in ten. Over 300 seconds
/// it moves about 30 times, and never in a game without the rules.
#[test]
fn idle_monsters_stumble() {
    let rows = [".........", ".........", ".........", "........."];
    for (wave, range) in [(Some(Wave::CURRENT), 10..60), (None, 0..1)] {
        let mut w = bare(&rows, p(0, 0), wave);
        w.spawn_monster(p(5, 2), "sleeper").unwrap();
        let mut steps = 0;
        for _ in 0..300 {
            let before = at(&w, 0);
            w.advance_time(100).unwrap();
            steps += u32::from(at(&w, 0) != before);
        }
        assert!(range.contains(&steps), "{steps}");
    }
}

/// The sound behind a wall is a goal out of sight, so a species with path
/// settings plans a way round through the gap. One without them stays.
#[test]
fn a_planner_goes_round_a_wall() {
    let rows = [".....#.....", ".....#.....", ".....#.....", "..........."];
    for (id, gets_past) in [("planner", true), ("walker", false)] {
        let mut w = game(&rows, p(0, 0), &[(p(8, 0), id)]);
        let mut passed = false;
        for _ in 0..40 {
            w.emit_sound(p(2, 0), 200).unwrap();
            w.advance_time(100).unwrap();
            passed |= at(&w, 0).x < 5;
        }
        assert_eq!(passed, gets_past, "{id}");
    }
}

/// PATH_AVOID_FIRE keeps a monster out of flames that BN's name for the flag
/// did not stop before. A game without the rules walks in as it did.
#[test]
fn flags_named_as_bn_saves_them_avoid_fire() {
    for (wave, enters) in [(Some(Wave::CURRENT), false), (None, true)] {
        let mut w = World::new(spec(&["......"]).build(data()).unwrap(), p(0, 0)).unwrap();
        w.seed_combat(7);
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_mobility(2).unwrap();
        w.enable_environment(Calendar::default(), 1).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_radiation(0).unwrap();
        w.enable_hazard_fields().unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.spawn_monster(p(3, 0), "careful").unwrap();
        w.add_field(p(2, 0), FieldKind::Fire, 1).unwrap();
        w.apply(Action::Wait);
        assert_eq!(at(&w, 0) == p(2, 0), enters, "{wave:?}");
    }
}

/// A stunned monster does not pursue. It stumbles one second in ten, so over
/// 200 seconds it moves about 20 times. The stun is written into the save,
/// which keeps the longest one of BN.
#[test]
fn stunned_monsters_stumble() {
    let rows = [".........", ".........", ".........", "........."];
    let start = [(p(8, 3), "walker")];
    let mut saved = save(&game(&rows, p(0, 0), &start));
    // A monster with a timer shows the whole record of the timers.
    let mut bitten = game(&["............"], p(0, 0), &[(p(1, 0), "biter")]);
    bitten.advance_time(100).unwrap();
    let mut timers = save(&bitten)["zones"][0]["monsters"][0]["timers"].clone();
    timers.as_object_mut().unwrap().remove("state");
    timers.as_object_mut().unwrap().remove("struck_until");
    timers["stunned_until"] = json!(255 * 100);
    saved["zones"][0]["monsters"][0]["timers"] = timers;
    let mut w = load(&rows, p(0, 0), &start, &saved);
    let mut steps = 0;
    for _ in 0..200 {
        let before = at(&w, 0);
        w.advance_time(100).unwrap();
        steps += u32::from(at(&w, 0) != before);
    }
    assert!((5..45).contains(&steps), "{steps}");
}

/// Without the advanced tactics PUSH_MON pushes nobody: the pusher stays
/// behind the monster that fills the corridor.
#[test]
fn pushing_needs_the_advanced_tactics() {
    let rows = ["#########", ".........", "#########"];
    let mut w = World::new(spec(&rows).build(data()).unwrap(), p(0, 1)).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.seed_combat(7);
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_lifecycle(3).unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.spawn_monster(p(5, 1), "pusher").unwrap();
    w.spawn_monster(p(4, 1), "post").unwrap();
    for _ in 0..20 {
        w.advance_time(100).unwrap();
        assert!(at(&w, 0).x > 4);
        assert_eq!(at(&w, 1), p(4, 1));
    }
}

/// A save cannot give a flight, a push lock or a heard step that the game
/// could not have made, and a refused restore changes nothing.
#[test]
fn forged_movement_state_is_refused() {
    let rows = ["............"];
    let start = [(p(1, 0), "biter")];
    let mut w = game(&rows, p(0, 0), &start);
    w.advance_time(100).unwrap();
    let good = save(&w);
    let slot = "/zones/0/monsters/0/timers/state";
    for (key, value) in [
        ("retreat", json!({"until": 100 + 3601 * 100 + 1})),
        ("shoved", json!({"until": 100 + 200 + 1})),
    ] {
        let mut wrong = good.clone();
        wrong.pointer_mut(slot).unwrap()[key] = value;
        let wrong: WorldSnapshot = serde_json::from_value(wrong).unwrap();
        let mut target = game(&rows, p(0, 0), &start);
        let before = save(&target);
        assert!(
            target.restore_snapshot(&wrong, |_| unreachable!()).is_err(),
            "{key}"
        );
        assert_eq!(save(&target), before);
    }
    let rows = ["...|...."];
    let start = [(p(6, 0), "loud")];
    let mut w = game(&rows, p(0, 0), &start);
    w.emit_sound(p(0, 0), 200).unwrap();
    w.advance_time(100).unwrap();
    let good = save(&w);
    for (key, value) in [("heard", json!(0)), ("at", json!(101))] {
        let mut wrong = good.clone();
        wrong
            .pointer_mut("/senses/zones/valley/steps/0")
            .expect("a heard step")[key] = value;
        let wrong: WorldSnapshot = serde_json::from_value(wrong).unwrap();
        let mut target = game(&rows, p(0, 0), &start);
        assert!(
            target.restore_snapshot(&wrong, |_| unreachable!()).is_err(),
            "{key}"
        );
    }
}

/// A campaign without the wave keeps the plain pursuit: the fence and the
/// wall stop as before, nobody pushes or flees, and nothing new is saved. The
/// squares, the credit and both random streams below were recorded with the
/// source from before these rules, across a save in the middle.
#[test]
fn earlier_campaigns_do_not_change() {
    let rows = ["..........", "....F.....", "..........", "......#..."];
    let start = [
        (p(2, 1), "biter"),
        (p(8, 1), "climber"),
        (p(7, 3), "walker"),
        (p(5, 2), "pusher"),
    ];
    let mut w = bare(&rows, p(0, 0), None);
    for (at, id) in start {
        w.spawn_monster(at, id).unwrap();
    }
    let run = |w: &mut World<'static>, turns: std::ops::Range<u32>| {
        turns
            .map(|turn| {
                w.advance_time(if turn % 2 == 0 { 70 } else { 130 })
                    .unwrap();
                let squares = w.monsters().iter().map(|m| (m.position.x, m.position.y));
                squares.collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    let first = run(&mut w, 0..4);
    assert_eq!(
        first,
        [
            [(2, 1), (7, 1), (7, 3), (5, 2)],
            [(1, 1), (5, 1), (7, 3), (3, 2)],
            [(1, 1), (5, 1), (7, 3), (3, 2)],
            [(1, 1), (3, 0), (7, 3), (2, 1)],
        ]
    );
    let saved: WorldSnapshot = serde_json::from_value(save(&w)).unwrap();
    let mut w = bare(&rows, p(0, 0), None);
    for (at, id) in start {
        w.spawn_monster(at, id).unwrap();
    }
    w.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    let rest = run(&mut w, 4..12);
    assert_eq!(rest[0], [(1, 1), (2, 0), (7, 3), (2, 1)]);
    assert_eq!(rest[1], [(1, 1), (1, 0), (7, 3), (1, 2)]);
    assert_eq!(rest[7], [(1, 1), (1, 0), (7, 3), (0, 1)]);
    let saved = save(&w);
    assert_eq!(saved["combat"]["rolls"], 12_722_868_088_643_346_471_u64);
    assert_eq!(saved["combat"]["armor"], 7_021_795_094_451_679_849_u64);
    let monsters = &saved["zones"][0]["monsters"];
    assert_eq!(monsters[1]["credit"], 5800);
    for m in monsters.as_array().unwrap() {
        assert!(m["timers"].is_null());
    }
}

/// BN charges the victim of every trample, an immobile one too, and sets no
/// bound on what pushes add up to (monmove.cpp 2825-2840). In a corridor the
/// victim beside the survivor cannot be moved aside, so the two swap and the
/// victim owes the 100 moves of its square. A save with that debt, or with
/// the debt of several pushes, loads.
#[test]
fn the_debt_of_pushes_survives_a_save() {
    let rows = ["#########", ".........", "#########"];
    let start = [(p(2, 1), "pusher"), (p(1, 1), "stake")];
    let w = (0..60)
        .find_map(|seed| {
            let mut w = bare(&rows, p(0, 1), Some(Wave::CURRENT));
            w.seed_combat(seed);
            for (at, id) in start {
                w.spawn_monster(at, id).unwrap();
            }
            w.advance_time(100).unwrap();
            (at(&w, 0) == p(1, 1)).then_some(w)
        })
        .expect("some seed tramples");
    assert_eq!(w.monsters()[1].move_debt_hundredths(), 100 * 100);
    let mut saved = save(&w);
    assert_eq!(save(&load(&rows, p(0, 1), &start, &saved)), saved);
    saved["zones"][0]["monsters"][1]["timers"]["pet_push_debt"] = json!(80_000);
    assert_eq!(save(&load(&rows, p(0, 1), &start, &saved)), saved);
}

/// A pusher whose push succeeds pays for it even if the square stays taken:
/// the monster before it pushed on into an immobile one, which does not move
/// (monmove.cpp 2788-2799).
#[test]
fn a_push_down_a_chain_is_paid_although_nobody_moves() {
    let rows = ["#########", ".........", "#########"];
    let mut paid = 0;
    for seed in 0..200 {
        let mut w = bare(&rows, p(0, 1), Some(Wave::CURRENT));
        w.seed_combat(seed);
        w.spawn_monster(p(5, 1), "pusher").unwrap();
        w.spawn_monster(p(4, 1), "pusher").unwrap();
        w.spawn_monster(p(3, 1), "stake").unwrap();
        w.advance_time(100).unwrap();
        if at(&w, 0) == p(5, 1) && at(&w, 1) == p(4, 1) && at(&w, 2) == p(3, 1) {
            paid += u32::from(w.monsters()[0].move_debt_hundredths() > 0);
        }
    }
    assert!(paid > 0);
}

/// The survivor of the flight tests stands at `player`, a hostile resident
/// west of a biter.
fn with_thug(rows: &[&str], player: Point, thug: Point, biter: Point) -> World<'static> {
    let people = json!([
        {"type":"faction","id":"gang","name":"gang","likes_u":0,"respects_u":0,
            "relations":{"your_followers":{"kill on sight":true}}},
        {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
        {"type":"npc","id":"thug","name_suffix":"thug","class":"helper","faction":"gang"}
    ]);
    let people: &'static CommunityCatalog = Box::leak(Box::new(
        CommunityCatalog::from_json(&people.to_string()).unwrap(),
    ));
    let mut w = bare(rows, player, Some(Wave::CURRENT));
    w.enable_community(people).unwrap();
    w.spawn_npc("thug", thug).unwrap();
    w.spawn_monster(biter, "biter").unwrap();
    w
}

/// A blow at a resident starts the flight as one at the survivor does
/// (monster.cpp 2629-2631), and the biter gets away from its victim although
/// it does not sense the survivor behind the wall (monmove.cpp 661-681).
#[test]
fn a_biter_keeps_away_from_a_resident_too() {
    let mut w = with_thug(&[".#........"], p(0, 0), p(2, 0), p(3, 0));
    w.advance_time(100).unwrap();
    assert_eq!(w.monsters()[0].retreat_until(), Some(600));
    for x in [4, 5, 6] {
        w.advance_time(100).unwrap();
        assert_eq!(at(&w, 0), p(x, 0));
    }
}

/// A resident nearer than the survivor in sight is what the biter gets away
/// from, although that step leads towards the survivor.
#[test]
fn a_biter_flees_the_nearer_resident_towards_the_survivor() {
    let mut w = with_thug(&[".........."], p(8, 0), p(2, 0), p(3, 0));
    w.advance_time(100).unwrap();
    assert_eq!(w.monsters()[0].retreat_until(), Some(600));
    w.advance_time(100).unwrap();
    assert_eq!(at(&w, 0), p(4, 0));
}

/// Windows and furniture doors open like doors. A stationary monster opens
/// them too: BN bars it from walking only (monmove.cpp 1455-1472).
#[test]
fn windows_gates_and_stationary_openers() {
    for (rows, id, x) in [
        (".....W...", "opener", 6),
        (".....G...", "opener", 6),
        (".....+...", "rooted", 6),
    ] {
        let mut w = game(&[rows], p(0, 0), &[(p(x, 0), id)]);
        for _ in 0..3 {
            w.emit_sound(p(0, 0), 200).unwrap();
            w.advance_time(100).unwrap();
        }
        let cell = w.map().at(p(5, 0)).unwrap();
        assert!(cell.move_cost().is_some(), "{rows} {id}");
        assert_eq!(at(&w, 0).x < 6, id == "opener", "{rows} {id}");
    }
}

/// A planner does not count on a door that opens from the inside only
/// (pathfinding.cpp 803-814). It takes the open way round instead.
#[test]
fn a_planner_outside_goes_round_a_locked_door() {
    let rows = [".....L.....", ".....#.....", ".....#.....", "..........."];
    let mut w = game(&rows, p(0, 0), &[(p(8, 0), "porter")]);
    let mut passed = false;
    for _ in 0..40 {
        w.emit_sound(p(2, 0), 200).unwrap();
        w.advance_time(100).unwrap();
        passed |= at(&w, 0).x < 5;
    }
    assert!(passed);
}

/// A planned way stays while another monster stands in it, and is planned
/// again at once when its next square is no longer beside the monster (BN
/// monmove.cpp 1232-1238, 1731-1747). Both states are saved.
#[test]
fn a_route_outlives_an_interruption() {
    let rows = [".....#.....", ".....#.....", ".....#.....", "..........."];
    let goal = |w: &mut World<'static>, steps| {
        for _ in 0..steps {
            w.emit_sound(p(2, 0), 200).unwrap();
            w.advance_time(100).unwrap();
        }
    };
    let route = "/zones/0/monsters/0/timers/state/route";

    let start = [(p(8, 0), "planner"), (p(5, 3), "stake")];
    let mut w = game(&rows, p(0, 0), &start);
    goal(&mut w, 12);
    let saved = save(&w);
    let squares = saved.pointer(route).unwrap()["squares"].as_array().unwrap();
    assert!(!squares.is_empty());
    assert_eq!(save(&load(&rows, p(0, 0), &start, &saved)), saved);

    let start = [(p(8, 0), "planner")];
    let mut w = game(&rows, p(0, 0), &start);
    goal(&mut w, 3);
    let mut saved = save(&w);
    let squares = saved.pointer_mut(route).unwrap()["squares"]
        .as_array_mut()
        .unwrap();
    assert!(squares.len() > 2);
    squares.drain(..2);
    let mut w = load(&rows, p(0, 0), &start, &saved);
    let mut passed = false;
    for _ in 0..30 {
        goal(&mut w, 1);
        passed |= at(&w, 0).x < 5;
    }
    assert!(passed);
}

/// A step has a volume of 50, or 60 with LOUDMOVES, and every square takes 3.
/// Twelve squares away only the loud one passes the threshold, or the plain
/// one with good hearing.
#[test]
fn loud_steps_and_good_ears_carry_further() {
    let rows = ["...|.........."];
    for (id, good_ears, marks) in [
        ("walker", false, 0),
        ("loud", false, 1),
        ("walker", true, 1),
    ] {
        let mut w = game(&rows, p(0, 0), &[(p(13, 0), id)]);
        if good_ears {
            w.enable_needs().unwrap();
            w.enable_mutations(&["GOODHEARING"]).unwrap();
            w.enable_mutation_progression().unwrap();
            assert_eq!(w.mutation_modifiers().hearing_modifier, 1.5);
        }
        w.emit_sound(p(0, 0), 200).unwrap();
        w.advance_time(100).unwrap();
        assert_eq!(at(&w, 0), p(12, 0));
        assert_eq!(w.footfalls().count(), marks, "{id} {good_ears}");
    }
}
