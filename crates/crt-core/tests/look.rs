//! The look screen of BN: the numbers that it shows and the peek around a corner.
use crt_core::{
    look_bearing, look_condition, look_distance, look_pace, look_verdict, Action, Calendar,
    Catalog, Condition, Direction, Figure, FigureKind, MapSpec, Outcome, Pace, Point, Subject,
    Survivor, Verdict, Wave, World,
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
            {"type":"ammunition_type","id":"test","name":"test","default":"round"},
            {"type":"GUN","id":"pistol","weight":"1 kg","volume":"1 L","ammo":"test","clip_size":4,"skill":"pistol","ranged_damage":{"damage_type":"bullet","amount":10,"armor_multiplier":0.5},"dispersion":280,"sight_dispersion":30,"durability":8},
            {"type":"AMMO","id":"round","ammo_type":"test","weight":"10 g","volume":"1 ml","count":4,"range":14,"damage":{"damage_type":"bullet","amount":31,"armor_penetration":2},"dispersion":60,"recoil":500},
            {"type":"COMESTIBLE","id":"bread","comestible_type":"FOOD","weight":"100 g","volume":"100 ml","calories":200,"quench":-2,"fun":1,"healthy":1,"charges":3},
            {"type":"COMESTIBLE","id":"soup","comestible_type":"FOOD","weight":"100 g","volume":"100 ml","calories":100,"quench":10,"fun":4},
            {"type":"COMESTIBLE","id":"pill","comestible_type":"MED","weight":"1 g","volume":"1 ml","quench":-1,"charges":20,"stackable":true},
            {"type":"COMESTIBLE","id":"loaf","comestible_type":"FOOD","weight":"100 g","volume":"100 ml","calories":84,"fun":1,"spoils_in":"1 minute"},
            {"type":"COMESTIBLE","id":"keeper","comestible_type":"FOOD","weight":"100 g","volume":"100 ml","calories":84,"fun":1,"spoils_in":"2 days"},
            {"type":"mutation","id":"SAPROPHAGE","name":{"str":"Saprophage"},"points":0,"description":"x"},
            {"type":"ammunition_type","id":"odd","name":"odd","default":"odd_round"},
            {"type":"AMMO","id":"odd_round","ammo_type":"odd","weight":"10 g","volume":"1 ml","count":4,"damage":{"damage_type":"bullet","amount":24.8,"armor_penetration":5.5}},
            {"type":"GUN","id":"odd_gun","weight":"1 kg","volume":"1 L","ammo":"odd","clip_size":4,"skill":"pistol","ranged_damage":{"damage_type":"bullet","amount":10.4,"armor_penetration":1.6},"durability":8},
            {"type":"GENERIC","id":"blade","weight":"100 g","volume":"100 ml","cutting":16},
            {"type":"GENERIC","id":"club","weight":"100 g","volume":"100 ml","bashing":6,"cutting":21},
            {"type":"MONSTER","id":"worm","name":"worm","hp":1,"speed":0,"flags":["IMMOBILE"]},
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

/// An empty floor with the survivor in the middle.
fn hall() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec!["........."; 9],"fill_ter":"ground"})).unwrap();
    let d = data();
    let mut world = World::new(spec.build(d).unwrap(), at(4, 4)).unwrap();
    world.set_survivor(Survivor::new(d)).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world
}

/// The squares of the items in the list, in its order.
fn item_squares(world: &World) -> Vec<Point> {
    let gaze = world.gaze();
    let seen = world.items_in_view(&gaze);
    seen.iter().map(|s| s.at).collect()
}

/// BN lists items ring by ring around the eyes, and inside a ring in its own
/// spiral. So the square 2 south-east comes before the one 2 south, though it is
/// farther.
#[test]
fn items_follow_the_search_of_bn() {
    let mut world = hall();
    for to in [at(4, 6), at(6, 6), at(5, 4)] {
        world.place_item_by_id(to, "coin", 1).unwrap();
    }
    assert_eq!(item_squares(&world), [at(5, 4), at(6, 6), at(4, 6)]);
}

/// Two creatures of one attitude stand by distance, whichever came first.
#[test]
fn creatures_of_one_attitude_stand_by_distance() {
    let mut world = hall();
    world.spawn_monster(at(8, 4), "hunter").unwrap();
    world.spawn_monster(at(4, 6), "hunter").unwrap();
    let gaze = world.gaze();
    let seen = world.creatures_in_view(&gaze);
    assert_eq!(seen.iter().map(|s| s.distance).collect::<Vec<_>>(), [2, 4]);
}

/// A corpse is an item in BN, so the list of items in view holds it.
#[test]
fn a_corpse_is_listed_with_the_items() {
    let mut world = hall();
    world.enable_lifecycle(51).unwrap();
    world.spawn_monster(at(5, 4), "worm").unwrap();
    assert_eq!(world.apply(Action::Step(Direction::East)), Outcome::Killed);
    let gaze = world.gaze();
    let seen = world.items_in_view(&gaze);
    assert!(seen
        .iter()
        .any(|s| matches!(s.what, Subject::Body(body) if body.monster == "worm")));
}

fn figures(name: &str) -> (World<'static>, Vec<Figure>) {
    let mut world = hall();
    let id = world.place_single_by_id(at(5, 4), name).unwrap();
    let list = world.figures(id);
    (world, list)
}

fn value(list: &[Figure], kind: FigureKind) -> Option<f64> {
    list.iter().find(|f| f.kind == kind).map(|f| f.value)
}

/// Food, medicine and loose rounds have the figures of BN's item info.
#[test]
fn food_medicine_and_rounds_have_their_figures() {
    use FigureKind::*;
    let (_, bread) = figures("bread");
    for (kind, number) in [
        (Calories, 200.0),
        (Quench, -2.0),
        (Enjoyability, 1.0),
        (Healthy, 1.0),
        (Portions, 3.0),
    ] {
        assert_eq!(value(&bread, kind), Some(number), "{kind:?}");
    }
    let (_, pill) = figures("pill");
    assert_eq!(value(&pill, Calories), None);
    assert_eq!(value(&pill, Quench), Some(-1.0));
    assert_eq!(value(&pill, Portions), Some(20.0));
    let (_, round) = figures("round");
    for (kind, number) in [
        (RoundDamage, 31.0),
        (RoundPierce, 2.0),
        (RoundRange, 14.0),
        (RoundDispersion, 60.0),
        (RoundRecoil, 500.0),
    ] {
        assert_eq!(value(&round, kind), Some(number), "{kind:?}");
    }
}

/// BN joins two spaces to `Cut` only after a bashing figure, so a blade with no
/// bashing gets no verdict against a cut that follows one.
#[test]
fn a_first_cut_figure_is_not_spaced() {
    let (_, blade) = figures("blade");
    let (_, club) = figures("club");
    let cut = blade.iter().find(|f| f.kind == FigureKind::Cut).unwrap();
    assert!(!cut.spaced);
    assert_eq!(look_verdict(cut, &club), Verdict::Alone);
}

/// BN shows the dispersion of a gun and its round before the divider, and the
/// armor multipliers when one of them is not 1.
#[test]
fn a_loaded_gun_shows_the_numbers_of_bn() {
    use FigureKind::*;
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["....","...."],"fill_ter":"ground"})).unwrap();
    let d = data();
    let mut world = World::new(spec.build(d).unwrap(), at(0, 0)).unwrap();
    world.set_survivor(Survivor::new(d)).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_ranged().unwrap();
    let kind = |id| d.item_kind(id).unwrap();
    let gun = world.give_starting_item(kind("pistol")).unwrap();
    world.wield_starting_item(gun).unwrap();
    let rounds = world.place_single_by_id(at(1, 0), "round").unwrap();
    world.apply(Action::Pickup(rounds));
    assert_eq!(world.apply(Action::Reload), Outcome::Reloaded);
    let list = world.figures(gun);
    for (kind, number) in [
        (DispersionGun, 280.0),
        (DispersionAmmo, 60.0),
        (DispersionTotal, 340.0),
        (ArmorMultGun, 0.5),
        (ArmorMultAmmo, 1.0),
        (ArmorMultTotal, 0.5),
    ] {
        assert_eq!(value(&list, kind), Some(number), "{kind:?}: {list:?}");
    }
}

/// BN halves the calories of rotten food and makes it unpleasant, unless the
/// survivor is a saprophage. After a wait one of two loaves is rotten.
#[test]
fn rotten_food_shows_its_own_figures() {
    use FigureKind::*;
    for (traits, kcal) in [(&[][..], 42.0), (&["SAPROPHAGE"][..], 84.0)] {
        let mut world = hall();
        world.enable_mutations(traits).unwrap();
        let old = world.place_single_by_id(at(5, 4), "loaf").unwrap();
        for _ in 0..90 {
            world.apply(Action::Wait);
        }
        let new = world.place_single_by_id(at(5, 4), "keeper").unwrap();
        let (rotten, fresh) = (world.figures(old), world.figures(new));
        assert_eq!(value(&rotten, Calories), Some(kcal), "{traits:?}");
        assert_eq!(value(&rotten, Enjoyability), Some(-10.0));
        assert_eq!(value(&fresh, Calories), Some(84.0));
        assert_eq!(value(&fresh, Enjoyability), Some(1.0));
        let joy = fresh.iter().find(|f| f.kind == Enjoyability).unwrap();
        assert_eq!(look_verdict(joy, &rotten), Verdict::Better);
    }
}

/// BN rounds the damage of a round when it prints it, but keeps a penetration
/// and the total damage of a gun in an int, which cuts the fraction.
#[test]
fn fractions_of_damage_and_penetration_follow_bn() {
    use FigureKind::*;
    let (_, round) = figures("odd_round");
    assert_eq!(
        value(&round, RoundDamage).map(|v| format!("{v:.0}")),
        Some("25".into())
    );
    assert_eq!(value(&round, RoundPierce), Some(5.0));
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["....","...."],"fill_ter":"ground"})).unwrap();
    let d = data();
    let mut world = World::new(spec.build(d).unwrap(), at(0, 0)).unwrap();
    world.set_survivor(Survivor::new(d)).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_ranged().unwrap();
    let kind = |id| d.item_kind(id).unwrap();
    let gun = world.give_starting_item(kind("odd_gun")).unwrap();
    world.give_starting_item(kind("odd_round")).unwrap();
    world.wield_starting_item(gun).unwrap();
    assert_eq!(world.apply(Action::Reload), Outcome::Reloaded);
    let list = world.figures(gun);
    for (kind, number) in [
        (ShotTotal, 35.0),
        (PierceGun, 1.0),
        (PierceAmmo, 5.0),
        (PierceTotal, 6.0),
    ] {
        assert_eq!(value(&list, kind), Some(number), "{kind:?}: {list:?}");
    }
}

/// A peek is kept only after its moves are paid, so a save that names a peeked
/// square at the start of the game is refused. The same edit after one turn
/// loads.
#[test]
fn a_save_with_an_unpaid_peek_is_refused() {
    for (turns, loads) in [(0, false), (1, true)] {
        let mut world = room(Wave::CURRENT);
        for _ in 0..turns {
            world.apply(Action::Wait);
        }
        let mut saved = serde_json::to_value(world.snapshot().unwrap()).unwrap();
        assert!(edit(&mut saved, &json!({"x":3,"y":5})), "{saved}");
        let saved = serde_json::from_value(saved).unwrap();
        let restored = room(Wave::CURRENT).restore_snapshot(&saved, |_| panic!("one zone"));
        assert_eq!(restored.is_ok(), loads, "{restored:?}");
    }
}

/// Add the peeked square to the part of a save that holds the last action.
fn edit(value: &mut serde_json::Value, square: &serde_json::Value) -> bool {
    let Some(map) = value.as_object_mut() else {
        return false;
    };
    if map.contains_key("stopped_running") {
        map.insert("peeked".into(), square.clone());
        return true;
    }
    map.values_mut().any(|v| edit(v, square))
}

/// Zero-clone `SightPass` backing `Gaze` after a peek must match an unpeeked
/// world standing at the peek corner across darkness, fire glow, traps, items,
/// monsters, and `monster_look.sees_you`.
#[test]
fn sight_pass_matches_unpeeked_world_at_corner() {
    let d = Box::leak(Box::new(
        Catalog::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap(),
    ));
    let rows = [
        "#######", "##.#..#", "##.#o.#", "##.#..#", "#..#..#", "#.....#", "#######",
    ];
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "terrain": {"#": "t_wall", "o": "t_open_air"}
    }))
    .unwrap();
    let build = |start: Point, monsters: &[Point]| {
        let mut w = World::new(spec.build(d).unwrap(), start).unwrap();
        w.set_survivor(Survivor::new(d)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_traps(7).unwrap();
        let night = Calendar::new(0, 0, 91).unwrap();
        w.enable_environment(night, 11).unwrap();
        w.enable_senses(night).unwrap();
        w.add_field(at(5, 3), crt_core::FieldKind::Fire, 2).unwrap();
        w.place_item_by_id(at(5, 2), "hammer", 1).unwrap();
        for &m in monsters {
            w.spawn_monster(m, "mon_zombie").unwrap();
        }
        w
    };
    let mut peeked = build(at(2, 4), &[at(5, 1), at(5, 4)]);
    peeked.peek(at(3, 5)).unwrap();
    let positions: Vec<Point> = peeked.monsters().iter().map(|m| m.position).collect();
    let reference = build(at(3, 5), &positions);
    let gaze = peeked.gaze();
    let ref_gaze = reference.gaze();
    assert_eq!(gaze.from(), at(3, 5));
    assert_eq!(gaze.blind(), ref_gaze.blind());
    assert_eq!(gaze.max_sight_range(), ref_gaze.max_sight_range());
    for y in 0..7 {
        for x in 0..7 {
            let p = at(x, y);
            assert_eq!(gaze.sees(p), reference.can_see(p), "sees {p:?}");
            assert_eq!(
                gaze.sees_items(p),
                gaze.sees(p) && gaze.can_look_into(p),
                "sees_items {p:?}"
            );
            assert_eq!(
                gaze.known_trap(p).map(|t| t.id.as_str()),
                reference.known_trap(p).map(|t| t.id.as_str()),
                "known_trap {p:?}"
            );
            assert_eq!(
                gaze.dangerous_trap(p),
                reference.dangerous_trap(p),
                "dangerous_trap {p:?}"
            );
        }
    }
    for (pm, rm) in peeked.monsters().iter().zip(reference.monsters()) {
        assert_eq!(pm.position, rm.position);
        assert_eq!(
            gaze.sees_creature(pm),
            reference.can_see_monster(rm),
            "sees_creature {:?}",
            pm.position
        );
        assert_eq!(
            peeked.monster_look(&gaze, pm).sees_you,
            reference.monster_look(&ref_gaze, rm).sees_you,
            "sees_you {:?}",
            pm.position
        );
    }
    assert!(
        peeked
            .monsters()
            .iter()
            .any(|m| peeked.monster_look(&gaze, m).sees_you),
        "expected at least one monster seeing the peek corner"
    );
}
