//! The look screen of BN: the numbers that it shows and the peek around a corner.
use crt_core::{
    look_bearing, look_condition, look_distance, look_pace, look_verdict, Calendar, Catalog,
    Condition, Direction, Figure, FigureKind, MapSpec, Pace, Point, Survivor, Verdict, Wave, World,
};
use serde_json::json;
use std::sync::OnceLock;

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// BN measures in circles, names eight directions, and lists health and speed
/// in words with fixed limits. Each row is computed by hand from the BN source.
#[test]
fn distances_directions_and_words_follow_bn() {
    let origin = at(20, 20);
    for (dx, dy, far) in [
        (1, 1, 1),
        (1, 2, 2),
        (2, 2, 3),
        (2, 3, 4),
        (3, 4, 5),
        (5, 5, 7),
        (7, 3, 8),
    ] {
        assert_eq!(look_distance(origin, at(20 + dx, 20 + dy)), far);
    }
    use Direction::*;
    for (dx, dy, way) in [
        (5, 2, East),
        (5, 3, SouthEast),
        (4, 2, SouthEast),
        (0, -3, North),
        (-5, -2, West),
    ] {
        let to = at((20 + dx) as u16, (20 + dy) as u16);
        assert_eq!(look_bearing(origin, to), Some(way), "{dx} {dy}");
    }
    assert_eq!(look_bearing(origin, origin), None);
    use Condition::*;
    for (hp, word) in [
        (80, Uninjured),
        (79, Light),
        (64, Light),
        (63, Moderate),
        (48, Moderate),
        (47, Heavy),
        (24, Heavy),
        (23, Severe),
        (8, Severe),
        (7, NearlyDead),
    ] {
        assert_eq!(look_condition(hp, 80), word, "{hp}");
    }
    // Speed against a survivor of speed 100 whose step costs 100.
    for (speed, word) in [
        (150, Pace::MuchFaster),
        (120, Pace::Faster),
        (110, Pace::SlightlyFaster),
        (90, Pace::Equal),
        (85, Pace::SlightlySlower),
        (70, Pace::Slower),
        (40, Pace::MuchSlower),
        (20, Pace::Barely),
    ] {
        assert_eq!(look_pace(speed, false, 100, 100), word, "{speed}");
    }
    assert_eq!(look_pace(70, true, 100, 100), Pace::Faster);
    assert_eq!(look_pace(100, false, 0, 100), Pace::MuchFaster);
}

/// BN calls values closer than 0.1 equal, prefers the smaller weight and the
/// larger damage, and matches a spaced name only with another spaced one.
#[test]
fn a_comparison_follows_bn() {
    let figure = |kind, value| Figure {
        kind,
        spaced: false,
        value,
    };
    let check = |kind, a, b| look_verdict(&figure(kind, a), &[figure(kind, b)]);
    assert_eq!(check(FigureKind::Weight, 1.2, 1.133), Verdict::Equal);
    assert_eq!(check(FigureKind::Weight, 1.3, 1.1), Verdict::Worse);
    assert_eq!(check(FigureKind::Volume, 0.5, 1.75), Verdict::Better);
    assert_eq!(check(FigureKind::Bash, 20.0, 26.0), Verdict::Worse);
    assert_eq!(check(FigureKind::ToHit, -1.0, 3.0), Verdict::Worse);
    assert_eq!(check(FigureKind::Coverage, 85.0, 90.0), Verdict::Plain);
    let spaced = Figure {
        spaced: true,
        ..figure(FigureKind::Cut, 1.0)
    };
    let plain = [figure(FigureKind::Cut, 1.0)];
    assert_eq!(look_verdict(&spaced, &plain), Verdict::Alone);
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let rows = json!([
            {"type":"terrain","id":"ground","name":"ground","move_cost":2,"symbol":".","flags":["TRANSPARENT","FLAT"]},
            {"type":"terrain","id":"wall","name":"wall","move_cost":0,"symbol":"#"},
            {"type":"furniture","id":"crate","name":"crate","symbol":"X","move_cost_mod":-1,"flags":["TRANSPARENT","CONTAINER","SEALED"]},
            {"type":"GENERIC","id":"coin","weight":"1 g","volume":"1 ml"},
            {"type":"mutation","id":"INATTENTIVE","name":{"str":"Inattentive"},"points":-1,"description":"x"},
            {"type":"MONSTER","id":"hunter","name":"hunter","hp":80,"speed":100,"aggression":100,"morale":100,"vision_day":18,"melee_dice":1,"melee_dice_sides":2,"flags":["SEES"]},
            {"type":"MONSTER","id":"grazer","name":"grazer","hp":80,"speed":100,"aggression":-99,"morale":100,"vision_day":18,"melee_dice":1,"melee_dice_sides":2,"flags":["SEES"]}
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    })
}

/// A room with a wall that hides `T` from the survivor, but not from the
/// corner south of the wall. `X` is hidden from the corner.
fn room(wave: Wave) -> World<'static> {
    let rows = [
        "#######", "##.#..#", "##.#..#", "##.#..#", "#..#..#", "#.....#", "#######",
    ];
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":rows,"fill_ter":"ground","terrain":{"#":"wall"}}))
            .unwrap();
    let d = data();
    let mut world = World::new(spec.build(d).unwrap(), at(2, 4)).unwrap();
    world.set_survivor(Survivor::new(d)).unwrap();
    world.enable_wave(wave).unwrap();
    world
        .enable_senses(Calendar::new(0, 12, 30).unwrap())
        .unwrap();
    world
}

/// A peek leaves the survivor in place, takes 200 moves once and moves only
/// the eyes. The save keeps it, and the next action ends it.
#[test]
fn a_peek_moves_the_eyes_and_not_the_survivor() {
    let target = at(5, 3);
    let mut world = room(Wave::CURRENT);
    assert!(!world.can_see(target));
    let before = world.elapsed_moves();
    let cost = u64::from(world.elapsed_cost(200));
    world.peek(at(3, 5)).unwrap();
    assert_eq!(world.peeked(), Some(at(3, 5)));
    assert_eq!(world.player(), at(2, 4));
    assert_eq!(world.elapsed_moves() - before, cost);
    assert!(!world.can_see(target), "rules see from the survivor");
    let gaze = world.gaze();
    assert_eq!(gaze.from(), at(3, 5));
    assert!(gaze.sees(target));
    drop(gaze);

    let saved = world.snapshot().unwrap();
    let text = serde_json::to_value(&saved).unwrap();
    assert!(text.to_string().contains("peeked"));

    world.apply(crt_core::Action::Wait);
    assert_eq!(world.peeked(), None);
    let after = serde_json::to_value(world.snapshot().unwrap()).unwrap();
    assert!(!after.to_string().contains("peeked"));
}

/// Where BN does not allow a peek, and in a campaign from before this rule,
/// nothing changes at all.
#[test]
fn a_refused_peek_changes_nothing() {
    let older = Wave::of_release("0.209.0").unwrap();
    for (wave, to) in [
        (Wave::CURRENT, at(2, 4)),
        (Wave::CURRENT, at(2, 2)),
        // The wall beside the survivor.
        (Wave::CURRENT, at(3, 4)),
        (older, at(3, 5)),
    ] {
        let mut world = room(wave);
        let before = serde_json::to_value(world.snapshot().unwrap()).unwrap();
        assert!(world.peek_block(to).is_some(), "{to:?}");
        assert!(world.peek(to).is_err(), "{to:?}");
        let after = serde_json::to_value(world.snapshot().unwrap()).unwrap();
        assert_eq!(before, after);
    }
}

/// Creatures are listed hostile first and then by distance. An inattentive
/// survivor gets the order by distance alone, as BN does.
#[test]
fn hostile_creatures_come_first_unless_inattentive() {
    let order = |traits: &[&str]| {
        let mut world = room(Wave::CURRENT);
        world.enable_mutations(traits).unwrap();
        world.spawn_monster(at(2, 3), "grazer").unwrap();
        world.spawn_monster(at(2, 1), "hunter").unwrap();
        let gaze = world.gaze();
        let seen = world.creatures_in_view(&gaze);
        seen.iter().map(|s| s.distance).collect::<Vec<_>>()
    };
    assert_eq!(order(&[]), [3, 1]);
    assert_eq!(order(&["INATTENTIVE"]), [1, 3]);
}

/// Acceptance 2. A sealed container in plain sight keeps its contents to
/// itself, and the same item beside it on the floor is listed.
#[test]
fn a_sealed_container_hides_its_items() {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["#####", "#.X.#", "#...#", "#####"],
        "fill_ter":"ground",
        "terrain":{"#":"wall","X":"ground"},
        "furniture":{"X":"crate"}
    }))
    .unwrap();
    let d = data();
    let mut world = World::new(spec.build(d).unwrap(), at(1, 2)).unwrap();
    world.set_survivor(Survivor::new(d)).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.place_item_by_id(at(2, 1), "coin", 1).unwrap();
    assert!(world.items_in_view(&world.gaze()).is_empty());
    world.place_item_by_id(at(3, 1), "coin", 1).unwrap();
    assert_eq!(world.items_in_view(&world.gaze()).len(), 1);
}
