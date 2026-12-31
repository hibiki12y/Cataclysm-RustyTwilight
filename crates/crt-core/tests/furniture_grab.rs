//! Furniture in hand, as in BN's `grab` and `game::grabbed_furn_move`: a step
//! into the piece pushes it, a step away pulls it, any other step moves it
//! around the survivor. The numbers are those of BN's data.
use crt_core::{
    character::CharacterProfile, Action, Calendar, Catalog, Direction, Direction::*,
    FieldKind::Fire, FurnitureMove as Told, MapSpec, Outcome, Point, Survivor, Wave, World,
    WorldNews,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

/// The survivor stands west of the piece at [`PIECE`].
const ME: Point = Point { x: 4, y: 4 };
const PIECE: Point = Point { x: 5, y: 4 };

const fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

struct Room {
    furniture: &'static str,
    strength: u8,
    wave: Wave,
    /// A square with another terrain.
    odd: Option<(Point, &'static str)>,
    /// Whether a chair stands behind the piece.
    chair: bool,
    /// The rules of fights and traps.
    danger: bool,
}

impl Default for Room {
    fn default() -> Self {
        Self {
            furniture: "f_dresser",
            strength: 12,
            wave: Wave::CURRENT,
            odd: None,
            chair: false,
            danger: false,
        }
    }
}

/// A room of nine by nine squares with one piece of furniture.
fn build(room: &Room) -> World<'static> {
    let mut rows = vec![vec!['.'; 9]; 9];
    rows[usize::from(PIECE.y)][usize::from(PIECE.x)] = 'f';
    if room.chair {
        rows[4][6] = 'c';
    }
    let odd = room.odd.map_or("t_floor", |(p, id)| {
        rows[usize::from(p.y)][usize::from(p.x)] = 'o';
        id
    });
    let rows: Vec<String> = rows.into_iter().map(String::from_iter).collect();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "terrain": {".": "t_floor", "f": "t_floor", "c": "t_floor", "o": odd},
        "furniture": {"f": room.furniture, "c": "f_chair"},
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), ME).unwrap();
    let mut survivor = Survivor::new(data());
    survivor.strength = room.strength;
    w.set_survivor(survivor).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    let profile = CharacterProfile::valley(w.survivor().unwrap(), 15);
    w.enable_training(&profile).unwrap();
    w.enable_wave(room.wave).unwrap();
    let calendar = Calendar::new(0, 12, 14).unwrap();
    w.enable_settlement(calendar).unwrap();
    w.enable_environment(calendar, 42).unwrap();
    w.enable_senses(calendar).unwrap();
    if room.danger {
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_traps(7).unwrap();
        w.enable_trap_deployment(data().recipe_catalog().unwrap())
            .unwrap();
        w.enable_trap_effects(7).unwrap();
    }
    w
}

/// The room with the piece in the hands of the survivor.
fn holding(room: &Room) -> World<'static> {
    let mut w = build(room);
    let taken = w.grab_furniture(PIECE);
    taken.unwrap_or_else(|e| panic!("{}: {e}", room.furniture));
    w.take_news();
    w
}

fn piece(w: &World<'_>, p: Point) -> Option<&'static str> {
    let def = w.map().at(p).unwrap().furniture?;
    Some(data().furniture(&def.id).unwrap().id.as_str())
}

/// What the furniture did during the last action.
fn told(w: &mut World<'_>) -> Vec<Told> {
    w.take_news()
        .into_iter()
        .filter_map(|news| match news {
            WorldNews::Furniture(news) => Some(news.how),
            _ => None,
        })
        .collect()
}

fn step(w: &mut World<'_>, dir: Direction) -> (Outcome, u64) {
    let before = w.elapsed_moves();
    let outcome = w.apply(Action::Step(dir));
    (outcome, w.elapsed_moves() - before)
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Load the save into the same room. It must open and save as the same bytes.
fn reload(w: &World<'_>, room: &Room) -> World<'static> {
    let save = saved(w);
    let mut next = build(room);
    next.restore_snapshot(
        &serde_json::from_value(save.clone()).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(saved(&next), save);
    next
}

fn lie(w: &mut World<'_>, p: Point, id: &str) {
    w.place_item_by_id(p, id, 1).unwrap();
}

fn lying(w: &World<'_>, p: Point) -> Vec<String> {
    let there = w.instances().filter(|it| it.position == Some(p));
    there.map(|it| w.item_id(it.kind).to_owned()).collect()
}

/// A dresser asks for a strength of 8, so each move of it costs 80 moves
/// above the 100 of the walk. The three kinds of step put it where BN does,
/// and it stays in the hand, also after a reload between any two steps.
#[test]
fn a_held_piece_is_pushed_pulled_and_led_around() {
    let room = Room::default();
    let mut w = holding(&room);
    for (dir, me, held, moves) in [
        (East, at(5, 4), at(6, 4), 180),
        (West, at(4, 4), at(5, 4), 180),
        // Sideways only the piece moves.
        (South, at(4, 4), at(5, 5), 80),
        (West, at(4, 4), at(4, 5), 80),
        (North, at(4, 3), at(4, 4), 180),
    ] {
        w = reload(&w, &room);
        let (outcome, time) = step(&mut w, dir);
        let walked = w.player() == me && me != at(4, 4) || matches!(dir, North | East);
        assert_eq!((w.player(), time), (me, moves), "{dir:?}");
        assert_eq!(w.furniture_grab().map(|(p, _)| p), Some(held), "{dir:?}");
        assert_eq!(piece(&w, held), Some("f_dresser"), "{dir:?}");
        if walked {
            assert_eq!(outcome, Outcome::Moved, "{dir:?}");
        }
    }
    let pieces = (0..81).filter(|i| piece(&w, at(i % 9, i / 9)).is_some());
    assert_eq!(pieces.count(), 1);
}

/// A piece that is moved over a corner leaves the reach of the survivor, who
/// lets go of it. One that is fixed to the ground cannot be taken at all.
#[test]
fn a_piece_out_of_reach_is_let_go_of() {
    let mut w = holding(&Room::default());
    step(&mut w, NorthEast);
    assert_eq!(piece(&w, at(6, 3)), Some("f_dresser"));
    assert_eq!(told(&mut w), [Told::Shifted, Told::LetGo]);
    assert!(w.furniture_grab().is_none());
    let mut bed = build(&Room {
        furniture: "f_bed",
        ..Room::default()
    });
    assert!(!bed.furniture_handles()[0].movable);
    assert!(bed.grab_furniture(PIECE).is_err());
}

/// Each obstacle of `canmove` costs 50 moves and moves nothing: a wall,
/// ground that is not flat, another piece, and the edge of the map.
/// Things on the ground stop a piece that has no room for them.
#[test]
fn obstacles_stop_the_piece_at_the_price_of_half_a_second() {
    let beyond = at(6, 4);
    type Change = fn(&mut World<'static>);
    let cases: [(&str, Option<&str>, Change, Told); 5] = [
        ("f_dresser", Some("t_wall"), |_| {}, Told::Collided),
        ("f_dresser", Some("t_pit_shallow"), |_| {}, Told::Collided),
        ("f_dresser", None, |_| {}, Told::Collided),
        (
            "f_table",
            Some("t_floor"),
            |w| lie(w, at(6, 4), "rock"),
            Told::StuffInTheWay,
        ),
        (
            "f_dresser",
            Some("t_floor"),
            |w| {
                for _ in 0..3 {
                    w.apply(Action::Step(East));
                }
                w.take_news();
            },
            Told::Collided,
        ),
    ];
    for (furniture, terrain, change, word) in cases {
        let room = Room {
            furniture,
            odd: terrain.map(|id| (beyond, id)),
            chair: terrain.is_none(),
            ..Room::default()
        };
        let mut w = holding(&room);
        change(&mut w);
        let before = (w.player(), w.furniture_grab().unwrap().0);
        assert_eq!(step(&mut w, East), (Outcome::Blocked, 50), "{terrain:?}");
        assert_eq!((w.player(), w.furniture_grab().unwrap().0), before);
        assert_eq!(told(&mut w), [word], "{furniture} {terrain:?}");
        reload(&w, &room);
    }
}

/// A trap and a creature stop the piece too (`canmove`). A creature on the
/// square that the survivor walks to is attacked first, as without furniture,
/// and the piece stays where it is.
#[test]
fn a_trap_or_a_creature_stops_the_piece() {
    let room = Room {
        danger: true,
        ..Room::default()
    };
    let mut trapped = build(&room);
    let kind = data().item_kind("beartrap").unwrap();
    let tool = trapped.give_starting_item(kind).unwrap();
    trapped.deploy_trap(at(4, 5), tool, false).unwrap();
    trapped.grab_furniture(PIECE).unwrap();
    trapped.take_news();
    let mut haunted = holding(&room);
    haunted.spawn_monster(at(5, 5), "mon_zombie").unwrap();
    // The piece is led south onto the zombie, and then west onto the trap.
    let (outcome, time) = step(&mut haunted, South);
    assert_eq!((outcome, time), (Outcome::Blocked, 50));
    assert_eq!(told(&mut haunted), [Told::Collided]);
    step(&mut trapped, South);
    assert_eq!(told(&mut trapped), [Told::Shifted]);
    assert_eq!(step(&mut trapped, West), (Outcome::Blocked, 50));
    assert_eq!(told(&mut trapped), [Told::Collided]);
    assert_eq!(trapped.furniture_grab().unwrap().0, at(5, 5));

    let mut fight = holding(&room);
    fight.spawn_monster(at(3, 4), "mon_zombie").unwrap();
    let (outcome, _) = step(&mut fight, West);
    assert_ne!(outcome, Outcome::Moved);
    assert_eq!(
        (fight.player(), piece(&fight, PIECE)),
        (ME, Some("f_dresser"))
    );
    assert!(told(&mut fight).is_empty());
}

/// Whoever smashes the held piece leaves the survivor with empty hands and
/// the line of BN `release_avatar_grabbed_furniture_if_destroyed`. Bash the
/// dresser until it breaks; until then the hand stays closed.
#[test]
fn a_smashed_piece_leaves_the_hand() {
    let room = Room {
        strength: 20,
        ..Room::default()
    };
    let mut w = holding(&room);
    for _ in 0..200 {
        assert!(w.furniture_grab().is_some());
        w.bash_at(PIECE).unwrap();
        if piece(&w, PIECE).is_none() {
            break;
        }
    }
    assert_eq!(piece(&w, PIECE), None);
    assert_eq!(told(&mut w), [Told::Destroyed]);
    assert!(w.furniture_grab().is_none());
    reload(&w, &room);
}

/// A container takes its contents along and leaves behind what lay on the new
/// square. Its load makes it heavier: 4 kg ask for one more strength. A
/// table drops what lies on it, and a puddle makes way for either.
#[test]
fn contents_follow_a_container_and_fall_off_a_table() {
    let can = data().item_kind("jerrycan_big").unwrap();
    let kind = data().definition_for_item(can).unwrap();
    let load = u64::try_from(kind.weight_mg).unwrap() / 4_000_000;
    let mut w = holding(&Room {
        strength: 20,
        ..Room::default()
    });
    w.set_auto_pickup_enabled(false).unwrap();
    lie(&mut w, PIECE, "jerrycan_big");
    lie(&mut w, at(6, 4), "rock");
    assert_eq!(step(&mut w, East), (Outcome::Moved, 100 + 10 * (8 + load)));
    assert_eq!(lying(&w, at(6, 4)), ["jerrycan_big"]);
    assert_eq!(lying(&w, PIECE), ["rock"]);
    let mut table = holding(&Room {
        furniture: "f_table",
        ..Room::default()
    });
    table.set_auto_pickup_enabled(false).unwrap();
    lie(&mut table, PIECE, "rock");
    lie(&mut table, at(6, 4), "water");
    assert_eq!(step(&mut table, East).0, Outcome::Moved);
    assert_eq!(lying(&table, PIECE), ["rock"]);
    assert_eq!(lying(&table, at(6, 4)), [""; 0]);
    assert_eq!(told(&mut table), [Told::Spilled]);
}

/// The strength decides. Four points short, the piece does not move at all.
/// Up to three short it takes half a minute, and one try in three fails. Half
/// of the tries only hurt. The same save always gives the same result.
#[test]
fn a_weak_survivor_strains_and_a_weaker_one_fails() {
    let mut seen = Vec::new();
    for strength in [4, 6] {
        let room = Room {
            strength,
            ..Room::default()
        };
        let mut w = build(&room);
        assert_eq!(w.grab_furniture(PIECE).unwrap().how, Told::GrabbedHeavy);
        for _ in 0..40 {
            let before = w.furniture_grab().unwrap().0;
            let mut again = reload(&w, &room);
            let dir = if before == PIECE { South } else { North };
            w.take_news();
            let result = step(&mut w, dir);
            assert_eq!(step(&mut again, dir), result);
            assert_eq!(saved(&again), saved(&w));
            let words = told(&mut w);
            let moved = w.furniture_grab().unwrap().0 != before;
            assert_eq!(moved, words.contains(&Told::Shifted), "{words:?}");
            match words[0] {
                Told::Strained => assert_eq!(words, [Told::Strained]),
                Told::TooHeavy => assert_eq!((strength, moved), (4, false)),
                Told::Heavy => assert!(strength == 6 && result.1 > 3000),
                _ => panic!("{words:?}"),
            }
            seen.extend(words);
        }
    }
    for word in [
        Told::Strained,
        Told::TooHeavy,
        Told::Heavy,
        Told::Failed,
        Told::Shifted,
    ] {
        assert!(seen.contains(&word), "{word:?} never happened");
    }
}

/// What: a boulder that needs a strength of 32 lets anybody move it, however
/// weak, but not without strain.
/// Why: it looks like a mistake and is the rule of BN `grabbed_furn_move`. It
/// asks for the strength only while the extra moves stay at 1,000 or less,
/// which ends with 30. The strain comes before that and spares nobody.
/// How: a survivor with a strength of 1 leads the boulder to and fro. Every
/// try either hurts or moves it for 10 * 32 + 32 * 32 + 100 moves, and pain
/// makes both a little slower.
#[test]
fn the_heaviest_furniture_yields_to_anybody() {
    let mut w = holding(&Room {
        furniture: "f_boulder_large",
        strength: 1,
        ..Room::default()
    });
    let mut strained = 0;
    for _ in 0..40 {
        let before = w.furniture_grab().unwrap().0;
        let pain = w.perceived_pain();
        let dir = if before == PIECE { South } else { North };
        let moves = step(&mut w, dir).1;
        let words = told(&mut w);
        let after = w.furniture_grab().unwrap().0;
        if words == [Told::Strained] {
            strained += 1;
            assert_eq!(after, before);
            assert!((100..200).contains(&moves), "{moves}");
            assert!(w.perceived_pain() > pain);
        } else {
            assert_ne!(after, before, "{words:?}");
            assert!((1444..3000).contains(&moves), "{moves}");
            assert!(words.starts_with(&[Told::Slow]), "{words:?}");
        }
    }
    assert!((5..=35).contains(&strained), "{strained}");
}

/// A small fire rides on a pushed brazier and a larger one stays behind, but
/// any fire follows a pulled one (`map::move_furn` and `game::walk_move`).
#[test]
fn fire_follows_the_brazier() {
    for (dir, level, to, follows) in [
        (East, 1, at(6, 4), true),
        (East, 2, at(6, 4), false),
        (West, 2, ME, true),
    ] {
        let mut w = holding(&Room {
            furniture: "f_brazier",
            ..Room::default()
        });
        w.add_field(PIECE, Fire, level).unwrap();
        w.apply(Action::Step(dir));
        assert_eq!(piece(&w, to), Some("f_brazier"));
        assert_eq!(w.field_at(PIECE, Fire) == 0, follows, "{dir:?} {level}");
        assert_eq!(w.field_at(to, Fire) > 0, follows, "{dir:?} {level}");
    }
}

/// The ids of all furniture in the files of `folder`.
fn ids(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(ids(&path));
        } else if path.extension().is_some_and(|e| e == "json") {
            let file = std::fs::read(&path).unwrap();
            let rows: Value = serde_json::from_slice(&file).unwrap();
            let rows = rows.as_array().cloned().unwrap_or_default();
            let furniture = rows.iter().filter(|row| row["type"] == "furniture");
            found.extend(furniture.filter_map(|row| row["id"].as_str().map(str::to_owned)));
        }
    }
    found.sort();
    found
}

/// Every movable piece of BN is pushed, pulled and led around once, whatever
/// it is: a lamp, a cooker, a rain collector, a gate. None may stay behind,
/// and the game must save and open again. To save time each piece does so
/// after one of the three moves.
#[test]
fn every_movable_piece_moves_and_every_state_opens_again() {
    let mut count = 0;
    for furniture in ids(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")) {
        // `f_region_flower` and its like stand for another piece on a map.
        if furniture.starts_with("f_region_") {
            continue;
        }
        let def = data().furniture(&furniture);
        let Some(def) = def.filter(|def| def.site.required_strength.is_some()) else {
            continue;
        };
        let furniture = def.id.as_str();
        let room = Room {
            furniture,
            strength: 20,
            ..Room::default()
        };
        // The heaviest need more tries. Those from 24 to 30 are too heavy for
        // anybody, and BN lets the ones above go again.
        let budges = !(Some(24)..=Some(30)).contains(&def.site.required_strength);
        let mut w = holding(&room);
        w.set_auto_pickup_enabled(false).unwrap();
        let moves = [(East, at(6, 4)), (West, at(5, 4)), (South, at(5, 5))];
        for (i, (dir, held)) in moves.into_iter().enumerate() {
            for _ in 0..30 {
                step(&mut w, dir);
                if piece(&w, held).is_some() || !budges {
                    break;
                }
            }
            if i == count % 3 {
                w = reload(&w, &room);
            }
            if budges {
                assert!(piece(&w, held).is_some(), "{furniture} {dir:?}");
                let hand = w.furniture_grab().map(|(p, _)| p);
                assert_eq!(hand, Some(held), "{furniture}");
            }
        }
        count += 1;
    }
    assert!(count > 200, "{count}");
}

/// What the survivor remembers of the square that the piece left is gone,
/// because they moved it away themselves (`avatar::clear_memorized_overlay`).
#[test]
fn the_old_square_is_forgotten() {
    let mut w = holding(&Room {
        furniture: "f_bookcase",
        ..Room::default()
    });
    let symbol = data().furniture("f_bookcase").unwrap().symbol;
    assert_eq!(w.remembered(PIECE), Some(symbol));
    step(&mut w, South);
    assert_ne!(w.remembered(PIECE), Some(symbol));
    assert_eq!(w.remembered(at(5, 5)), Some(symbol));
}

/// Games with older rules have no grip: nothing can be taken, and their saves
/// do not mention it. A forged grip on a bed or a missing floor is refused.
#[test]
fn older_games_and_forged_saves_have_no_grip() {
    for release in ["0.210.0", "0.211.0"] {
        let mut w = build(&Room {
            wave: Wave::of_release(release).unwrap(),
            ..Room::default()
        });
        assert!(w.furniture_handles().is_empty());
        assert!(w.grab_furniture(PIECE).is_err());
        assert!(!saved(&w).to_string().contains("\"grip\""));
    }
    let room = Room::default();
    let w = holding(&room);
    let save = saved(&w);
    let forge = |key: &str, value: Value| {
        let mut save = save.clone();
        let grip = find(&mut save, "grip").expect("a saved grip");
        grip[key] = value;
        let snapshot = serde_json::from_value(save).unwrap();
        build(&room)
            .restore_snapshot(&snapshot, |_| anyhow::bail!("one floor"))
            .is_err()
    };
    assert!(forge("furniture", json!("f_bed")));
    assert!(forge("furniture", json!("nothing")));
    assert!(forge("zone", json!("elsewhere")));
    assert!(forge("at", json!({"x": 90, "y": 4})) || forge("at", json!([90, 4])));
}

fn find<'v>(value: &'v mut Value, key: &str) -> Option<&'v mut Value> {
    match value {
        Value::Object(map) => {
            if map.contains_key(key) {
                return map.get_mut(key);
            }
            map.values_mut().find_map(|v| find(v, key))
        }
        Value::Array(list) => list.iter_mut().find_map(|v| find(v, key)),
        _ => None,
    }
}
