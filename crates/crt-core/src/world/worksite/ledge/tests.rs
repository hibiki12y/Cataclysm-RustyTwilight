//! Two or three floors over the same ground: a ledge, a gap and a rope.
use crate::{
    work::{Order, Target, WorkEnd, Worker},
    Calendar, Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

const GROUND: &str = "frontier/1/0";
const UPPER: &str = "level/1/0/1";
const TOP: &str = "level/1/0/2";
const HERE: Point = Point { x: 1, y: 1 };
const EDGE: Point = Point { x: 2, y: 1 };
const BEYOND: Point = Point { x: 3, y: 1 };
const FLAT: [&str; 3] = [".....", ".....", "....."];
const HOLE: [&str; 3] = [".....", "..a..", "....."];

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn floor(rows: [&str; 3], z: i8) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows, "fill_ter": "t_floor",
        "terrain": {"a": "t_open_air", "w": "t_wall"},
        "furniture": {"b": "f_sandbag_half"},
    }))
    .unwrap();
    let mut map = spec.build(data()).unwrap();
    map.set_elevation(z);
    World::new(map, HERE).unwrap()
}

/// The survivor stands at `HERE` on the last floor of the list. Every floor
/// below it has been visited.
fn tower(wave: Wave, floors: &[[&str; 3]], survivor: Survivor) -> World<'static> {
    let mut w = start(wave, survivor);
    for (z, (rows, id)) in floors.iter().zip([GROUND, UPPER, TOP]).enumerate() {
        w.enter_zone(id, Some(floor(*rows, z as i8))).unwrap();
    }
    w
}

fn start(wave: Wave, survivor: Survivor) -> World<'static> {
    let mut w = floor(FLAT, 0);
    w.enable_wave(wave).unwrap();
    w.set_survivor(survivor).unwrap();
    w.seed_combat(7);
    w.enable_injuries().unwrap();
    w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    w
}

fn survivor() -> Survivor {
    Survivor::new(data())
}

fn give(w: &mut World<'static>, id: &str) -> u64 {
    let kind = data().item_kind(id).unwrap();
    w.give_starting_item(kind).unwrap()
}

fn order(at: Point, pick: &str) -> Order {
    Order {
        worker: Worker::Survivor,
        target: Target::Square(at),
        pick: pick.into(),
        tool: None,
        answer: Default::default(),
    }
}

/// Do a job to its end. Its report must name all the time that passed, also
/// the time of a climb, which the effect of the job spends.
fn run(w: &mut World<'static>, job: &str, at: Point, pick: &str) {
    let before = w.elapsed_moves();
    let report = w.start_work(job, order(at, pick), 100_000).unwrap();
    assert_eq!(report.end, WorkEnd::Finished, "{job}: {report:?}");
    let passed = w.elapsed_moves() - before;
    assert_eq!(u64::from(report.moves), passed, "{job}");
}

/// The reason or the note of one menu line.
fn line(w: &World<'_>, job: &str, at: Point, pick: &str) -> Option<Result<String, String>> {
    w.work_offers(Worker::Survivor, &Target::Square(at))
        .into_iter()
        .find(|offer| offer.job.id == job && offer.order.pick == pick)
        .map(|offer| match offer.plan {
            Ok(plan) => Ok(plan.note.map_or_else(String::new, |w| w.en)),
            Err(why) => Err(why.en),
        })
}

fn health(w: &World<'_>) -> u32 {
    let injuries = w.injuries().unwrap();
    crate::BodyPart::MAIN
        .iter()
        .map(|&p| u32::from(injuries.part(p).hp))
        .sum()
}

fn restored(w: &World<'static>, floors: &[[&str; 3]]) -> World<'static> {
    let snapshot = w.snapshot().unwrap();
    let mut fresh = start(Wave::CURRENT, survivor());
    fresh
        .restore_snapshot(&snapshot, |id| {
            let z = [GROUND, UPPER, TOP].iter().position(|&zone| zone == id);
            Ok(z.map_or_else(|| floor(FLAT, 0), |z| floor(floors[z], z as i8)))
        })
        .unwrap();
    fresh
}

/// What: a one square gap is crossed, a weak or spent survivor is refused and
/// a load costs more stamina. Why: BN `jump_over_tile` ties the leap to
/// strength and carried weight. How: an open square between two floor squares.
#[test]
fn a_leap_crosses_a_gap_by_strength_and_load() {
    let floors = [FLAT, HOLE];
    let mut w = tower(Wave::CURRENT, &floors, survivor());
    let light = w.leap_stamina();
    let before = w.survivor().unwrap().stamina;
    run(&mut w, "leap", EDGE, "");
    assert_eq!((w.player(), w.active_zone()), (BEYOND, UPPER));
    assert!(w.survivor().unwrap().stamina < before);

    let mut loaded = tower(Wave::CURRENT, &floors, survivor());
    give(&mut loaded, "anvil");
    assert!(loaded.leap_stamina() > light);

    let weak = Survivor {
        strength: 3,
        ..survivor()
    };
    let weak = tower(Wave::CURRENT, &floors, weak);
    let why = line(&weak, "leap", EDGE, "").unwrap().unwrap_err();
    assert!(why.contains("too weak"), "{why}");
}

/// What: a leap over a low obstacle can end on the ground, hurt. Why: BN rolls
/// a stumble over furniture. How: try at successive moments until the dice of
/// the job trip the survivor.
#[test]
fn a_leap_over_furniture_can_trip() {
    let floors = [FLAT, [".....", "..b..", "....."]];
    let clumsy = Survivor {
        dexterity: 2,
        ..survivor()
    };
    let mut w = tower(Wave::CURRENT, &floors, clumsy);
    let full = health(&w);
    let tripped = (0..40).any(|_| {
        let mut next = w.clone();
        run(&mut next, "leap", EDGE, "");
        let hurt = health(&next) < full;
        w.apply(crate::Action::Wait);
        hurt
    });
    assert!(tripped);
}

/// What: a leap onto open air falls to the floor below. Why: BN allows it
/// after a warning. How: two open squares in a row.
#[test]
fn a_leap_onto_air_falls() {
    let floors = [FLAT, [".....", "..aa.", "....."]];
    let mut w = tower(Wave::CURRENT, &floors, survivor());
    let note = line(&w, "leap", EDGE, "").unwrap().unwrap();
    assert!(note.contains("fall"), "{note}");
    let at = w.elapsed_moves();
    run(&mut w, "leap", EDGE, "");
    assert_eq!((w.player(), w.active_zone()), (BEYOND, GROUND));
    assert!(w.elapsed_moves() > at);
}

/// What: the menu says before the climb whether there is a way back, and the
/// fall hurts as BN's. Why: BN asks before a one way drop. How: the same ledge
/// over open ground, over walls and two storeys high.
#[test]
fn a_climb_down_warns_and_falls_by_the_height() {
    let open = tower(Wave::CURRENT, &[FLAT, HOLE], survivor());
    let note = line(&open, "climb_down", EDGE, "").unwrap().unwrap();
    assert!(note.contains("probably won't"), "{note}");

    let walled = [[".www.", ".....", ".www."], HOLE];
    let mut w = tower(Wave::CURRENT, &walled, survivor());
    let note = line(&w, "climb_down", EDGE, "").unwrap().unwrap();
    assert!(!note.contains("probably"), "{note}");
    let full = health(&w);
    run(&mut w, "climb_down", EDGE, "");
    assert_eq!((w.player(), w.active_zone()), (EDGE, GROUND));
    assert_eq!(health(&w), full, "a climbable face breaks no bones");

    let high = [FLAT, HOLE, HOLE];
    let mut w = tower(Wave::CURRENT, &high, survivor());
    let note = line(&w, "climb_down", EDGE, "").unwrap().unwrap();
    assert!(note.contains("2 stories"), "{note}");
    let full = health(&w);
    run(&mut w, "climb_down", EDGE, "");
    assert_eq!(w.active_zone(), GROUND);
    assert!(health(&w) < full);
}

/// What: a grappling hook is hung on the way down, carries the survivor up
/// again, also after a save, and is pulled up from above. Why: the hung rope
/// is furniture of the lower floor. How: down, save, restore, up, pull.
#[test]
fn a_hook_hangs_carries_up_and_is_pulled_back() {
    let floors = [FLAT, HOLE];
    let mut w = tower(Wave::CURRENT, &floors, survivor());
    give(&mut w, "grapnel");
    let hooks = |w: &World<'_>| {
        w.instances()
            .filter(|it| w.item_id(it.kind) == "grapnel")
            .count()
    };
    let full = health(&w);
    run(&mut w, "climb_down", EDGE, "grapnel");
    assert_eq!(health(&w), full);
    assert_eq!(hooks(&w), 0);
    let hung = |w: &World<'_>| {
        let cell = w.zone_map(GROUND).unwrap().at(EDGE).unwrap();
        cell.furniture.map(|f| f.id.clone())
    };
    assert_eq!(hung(&w).as_deref(), Some("f_rope_up"));

    let mut w = restored(&w, &floors);
    assert_eq!(hung(&w).as_deref(), Some("f_rope_up"));
    run(&mut w, "climb_up", HERE, "");
    assert_eq!((w.player(), w.active_zone()), (HERE, UPPER));

    run(&mut w, "pull_up_rope", EDGE, "");
    assert_eq!(hung(&w), None);
    assert_eq!(hooks(&w), 1);
    assert_eq!(hung(&restored(&w, &floors)), None);
}

/// What: a long rope stays as terrain. Why: BN leaves `t_rope_up`. How: climb
/// down with it and read the landing.
#[test]
fn a_long_rope_stays_behind() {
    let mut w = tower(Wave::CURRENT, &[FLAT, HOLE], survivor());
    give(&mut w, "rope_30");
    run(&mut w, "climb_down", EDGE, "rope_30");
    assert_eq!(w.map().at(EDGE).unwrap().terrain.id, "t_rope_up");
    assert!(w.instances().all(|it| w.item_id(it.kind) != "rope_30"));
}

/// What: an unknown floor below is refused with its reason and costs nothing.
/// Why: a rule must not invent a floor. How: an upper floor alone.
#[test]
fn an_unseen_floor_below_is_refused_with_a_reason() {
    let mut w = floor(FLAT, 0);
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(survivor()).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enter_zone(UPPER, Some(floor(HOLE, 1))).unwrap();
    let why = line(&w, "climb_down", EDGE, "").unwrap().unwrap_err();
    assert!(why.contains("never seen"), "{why}");
    let before = w.snapshot().unwrap();
    assert!(w.start_work("climb_down", order(EDGE, ""), 1000).is_err());
    assert_eq!(
        serde_json::to_value(w.snapshot().unwrap()).unwrap(),
        serde_json::to_value(before).unwrap()
    );
}

/// What: an older campaign has none of these jobs. Why: released saves replay
/// unchanged. How: the same tower in wave 0.209.0.
#[test]
fn an_older_campaign_has_no_ledge_jobs() {
    let old = Wave::of_release("0.209.0").unwrap();
    let mut w = tower(old, &[FLAT, HOLE], survivor());
    for job in ["leap", "climb_down"] {
        assert!(line(&w, job, EDGE, "").is_none(), "{job}");
        assert!(w.start_work(job, order(EDGE, ""), 1000).is_err(), "{job}");
    }
}

/// What: leaping over a closed bashable window warns, smashes the window into
/// a broken frame, and crosses to the far side. Why: BN `jump_over_tile`
/// allows crashing through windows with sufficient strength. How: place
/// `t_window` at `EDGE`, verify the warning note, leap with STR 12, and check
/// position and terrain across save/resume.
#[test]
fn a_leap_can_crash_through_a_closed_window() {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", "..w..", "....."],
        "fill_ter": "t_floor",
        "terrain": {"w": "t_window"}
    }))
    .unwrap();
    let mut map = spec.build(data()).unwrap();
    map.set_elevation(0);
    let mut w = World::new(map, HERE).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    let strong = Survivor {
        strength: 12,
        ..survivor()
    };
    w.set_survivor(strong).unwrap();
    w.seed_combat(7);
    w.enable_injuries().unwrap();
    w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    let note = line(&w, "leap", EDGE, "").unwrap().unwrap();
    assert!(note.contains("window"), "{note}");
    let mut broken = false;
    for _ in 0..10 {
        let mut try_w = w.clone();
        let report = try_w.start_work("leap", order(EDGE, ""), 100_000).unwrap();
        assert_eq!(report.end, WorkEnd::Finished);
        if try_w.player() == BEYOND {
            assert_ne!(try_w.map().at(EDGE).unwrap().terrain.id, "t_window");
            broken = true;
            let snap = try_w.snapshot().unwrap();
            let mut resumed = World::new(spec.build(data()).unwrap(), HERE).unwrap();
            resumed.enable_wave(Wave::CURRENT).unwrap();
            resumed.set_survivor(strong).unwrap();
            resumed.enable_injuries().unwrap();
            resumed
                .enable_settlement(Calendar::new(0, 12, 14).unwrap())
                .unwrap();
            resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
            assert_eq!(resumed.player(), BEYOND);
            assert_ne!(resumed.map().at(EDGE).unwrap().terrain.id, "t_window");
            break;
        }
        w.apply(crate::Action::Wait);
    }
    assert!(broken);
}

/// What: the parts of BN's ledge menu and when each is there. Why: the client
/// builds `iexamine::ledge` from these answers alone. How: look east from the
/// same square over plain floor, over air above open ground, beside walls that
/// can be climbed, two storeys high, and with a hook in the hand and hung.
#[test]
fn the_menu_of_a_ledge_follows_its_conditions() {
    use crate::Direction::East;
    let asks = |w: &World<'_>| w.ledge_question(EDGE).map(|words| words.en);
    let offered = |w: &World<'_>| -> Vec<_> {
        let offers = w.examine_offers(EDGE);
        offers.iter().map(|o| o.job.id).collect()
    };
    let solid = tower(Wave::CURRENT, &[FLAT, FLAT], survivor());
    assert_eq!(solid.ledge_ahead(East), None);
    let ground = tower(Wave::CURRENT, &[HOLE], survivor());
    assert_eq!(ground.ledge_ahead(East), None, "BN keeps the ground solid");

    let open = tower(Wave::CURRENT, &[FLAT, HOLE], survivor());
    assert_eq!(open.ledge_ahead(East), Some(EDGE));
    let ids = offered(&open);
    assert!(
        ids.contains(&"leap") && ids.contains(&"climb_down"),
        "{ids:?}"
    );
    assert!(!ids.contains(&"pull_up_rope"), "{ids:?}");
    assert_eq!(open.ledge_pick(EDGE), "");
    let question = asks(&open).expect("no way back");
    assert!(
        question.starts_with("You probably won't be able to get"),
        "{question}"
    );

    let walled = [[".www.", ".....", ".www."], HOLE];
    let walled = tower(Wave::CURRENT, &walled, survivor());
    assert_eq!(asks(&walled), None, "the wall leads up again");
    let high = tower(Wave::CURRENT, &[FLAT, HOLE, HOLE], survivor());
    assert_eq!(
        asks(&high).as_deref(),
        Some("Looks like 2 stories.  Jump down?")
    );

    let mut hook = tower(Wave::CURRENT, &[FLAT, HOLE], survivor());
    give(&mut hook, "grapnel");
    assert_eq!((hook.ledge_pick(EDGE), asks(&hook)), ("grapnel", None));
    assert!(hook.ledge_rope(EDGE).is_none());
    run(&mut hook, "climb_down", EDGE, "grapnel");
    run(&mut hook, "climb_up", HERE, "");
    assert_eq!(hook.ledge_rope(EDGE).map(|f| &*f.id), Some("f_rope_up"));
    assert!(offered(&hook).contains(&"pull_up_rope"));
}

/// Checks: `prepare_ledge_below` draws unvisited lower floors beneath a real
/// `sloc_church` (`Z=5`) steeple window before ledge climb/leap checks, keeps
/// pre-gate waves unchanged, and produces saves that pass validation and
/// reload cleanly via `redraw_native_areas`.
#[test]
fn prepare_ledge_below_draws_unvisited_church_floors() {
    use crate::{overmap::ScenarioStart, Action, Direction};

    let (data, maps) = crate::catalog::checkout::checkout();
    let chars = data.character_catalog().unwrap();
    let location = chars.start_location("sloc_church").unwrap();
    let make = |wave: Wave| {
        let (mut w, _) = World::new_scenario(
            data,
            maps,
            ScenarioStart {
                seed: 42,
                location,
                bordered: false,
                map_extra: None,
                survivor: Survivor::new(data),
                wave,
            },
        )
        .unwrap();
        w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
            .unwrap();
        w.enable_injuries().unwrap();
        w.enable_lifecycle(42).unwrap();
        w
    };
    let walk_to_ledge = |w: &mut World<'static>| -> Point {
        use std::collections::{BTreeMap, VecDeque};
        let start = w.player();
        let active = w.active_zone().to_owned();
        let map = w.map();
        let mut parent = BTreeMap::new();
        let mut queue = VecDeque::from([start]);
        let mut found = None;
        'search: while let Some(p) = queue.pop_front() {
            for dir in Direction::ALL {
                let Some(n) = p.neighbor(dir) else {
                    continue;
                };
                if w.open_air(&active, n) {
                    found = Some((p, n));
                    break 'search;
                }
                if !parent.contains_key(&n)
                    && n != start
                    && map.at(n).is_some_and(|c| c.move_cost().is_some())
                {
                    parent.insert(n, (p, dir));
                    queue.push_back(n);
                }
            }
        }
        let (stand, edge) = found.expect("church steeple has an adjacent open-air ledge");
        let mut steps = Vec::new();
        let mut cur = stand;
        while cur != start {
            let (prev, dir) = parent[&cur];
            steps.push(dir);
            cur = prev;
        }
        steps.reverse();
        for dir in steps {
            w.apply(Action::Step(dir));
        }
        assert_eq!(w.player(), stand);
        edge
    };

    // Pre-gate waves (`0.238.0`, wave 31 < OPEN) keep the old refusal.
    let pre_wave = Wave::of_release("0.238.0").unwrap();
    let mut pre = make(pre_wave);
    let pre_edge = walk_to_ledge(&mut pre);
    assert!(pre.elevation() > 0, "expected church steeple start");
    pre.prepare_ledge_below(maps, pre_edge).unwrap();
    assert_eq!(pre.visited_zones().count(), 1);
    assert!(line(&pre, "climb_down", pre_edge, "").unwrap().is_err());

    // Current wave draws unvisited lower floors so climb_down works and reloads cleanly.
    let mut w = make(Wave::CURRENT);
    let start_z = w.elevation();
    assert!(start_z > 0, "expected church steeple start");
    let edge = walk_to_ledge(&mut w);
    assert!(line(&w, "climb_down", edge, "").unwrap().is_err());

    w.prepare_ledge_below(maps, edge).unwrap();
    assert!(w.visited_zones().count() > 1);
    assert!(line(&w, "climb_down", edge, "").unwrap().is_ok());
    w.validate_native_floors().unwrap();
    w.validate_vehicle_zones().unwrap();

    let report = w
        .start_work("climb_down", order(edge, ""), 100_000)
        .unwrap();
    assert!(
        matches!(report.end, WorkEnd::Finished | WorkEnd::Disturbed),
        "{report:?}"
    );
    assert!(
        report.said.iter().any(|s| s.en == "You climb down."),
        "{report:?}"
    );
    let landed_z = w.elevation();
    assert!(landed_z < start_z);
    w.validate_native_floors().unwrap();

    let snap = w.snapshot().unwrap();
    let mut fresh = make(Wave::CURRENT);
    fresh.redraw_native_areas(&snap, maps).unwrap();
    fresh
        .restore_snapshot(&snap, |id| anyhow::bail!("unexpected zone {id}"))
        .unwrap();
    assert_eq!(fresh.elevation(), landed_z);
    fresh.validate_native_floors().unwrap();
    fresh.validate_vehicle_zones().unwrap();
}
