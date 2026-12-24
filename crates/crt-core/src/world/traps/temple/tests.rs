use super::*;
use crate::catalog::checkout::data as catalog;
use crate::{
    community::{CommunityCatalog, Duty, NpcAction},
    world::vehicles::VehicleCatalog,
    Action, Calendar, Direction, Map, Outcome, Survivor, TimedEventKind, TrapBlock, TrapPlacement,
    Wave,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const FLOOD: &str = "tr_temple_flood";
const TOGGLE: &str = "tr_temple_toggle";
const SIZE: u16 = 24;
const START: Point = at(1, 1);
const EAST: Point = at(2, 1);
/// With this seed an unseen toggle is avoided on the first step.
const AVOIDS_TOGGLE: u64 = 8_390_876_191_302_672_624;

const fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// A 24x24 level. `tiles` overrides `fill`, `traps` are placed by mapgen.
#[derive(Clone)]
struct Place {
    fill: &'static str,
    tiles: Vec<(Point, &'static str)>,
    traps: Vec<(Point, &'static str)>,
    player: Point,
    monsters: Vec<(Point, &'static str)>,
    seed: u64,
    wave: Option<Wave>,
}

impl Place {
    fn new(traps: &[(Point, &'static str)]) -> Self {
        Self {
            fill: "t_rock_floor",
            tiles: Vec::new(),
            traps: traps.to_vec(),
            player: START,
            monsters: Vec::new(),
            seed: 1,
            wave: Some(Wave::CURRENT),
        }
    }
    fn tile(mut self, p: Point, id: &'static str) -> Self {
        self.tiles.push((p, id));
        self
    }
    fn monster(mut self, p: Point, id: &'static str) -> Self {
        self.monsters.push((p, id));
        self
    }
    fn map(&self) -> Map<'static> {
        let data = catalog();
        let cell = |id: &str| Cell {
            terrain: data.terrain(id).unwrap(),
            furniture: None,
        };
        let mut cells = vec![cell(self.fill); usize::from(SIZE * SIZE)];
        for &(p, id) in &self.tiles {
            cells[usize::from(p.y * SIZE + p.x)] = cell(id);
        }
        let mut map = Map::from_cells(data, SIZE, SIZE, cells);
        for &(position, id) in &self.traps {
            map.initial_traps.push(TrapPlacement { position, id });
        }
        map
    }
    fn world(&self) -> World<'static> {
        let mut w = World::new(self.map(), self.player).unwrap();
        if let Some(wave) = self.wave {
            w.enable_wave(wave).unwrap();
        }
        let noon = Calendar::new(0, 12, 14).unwrap();
        w.seed_combat(42);
        w.set_survivor(Survivor::new(catalog())).unwrap();
        w.enable_settlement(noon).unwrap();
        w.enable_lifecycle(7).unwrap();
        w.enable_senses(noon).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_community(&people()).unwrap();
        static CARS: OnceLock<VehicleCatalog> = OnceLock::new();
        let cars = CARS.get_or_init(|| {
            VehicleCatalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
                .unwrap()
        });
        w.enable_vehicles(cars, noon).unwrap();
        w.enable_traps(self.seed).unwrap();
        for &(p, id) in &self.monsters {
            w.spawn_monster(p, id).unwrap();
        }
        w
    }
    fn reload(&self, w: &World<'_>) -> World<'static> {
        let mut base = self.world();
        base.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(saved(w), saved(&base));
        base
    }
    fn refuses(&self, bad: &Value) -> bool {
        let snapshot = serde_json::from_value(bad.clone()).unwrap();
        self.world()
            .restore_snapshot(&snapshot, |_| unreachable!())
            .is_err()
    }
}

fn people() -> CommunityCatalog {
    CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"friend","name_suffix":"friend","class":"helper","faction":"camp"},
            {"type":"npc","id":"raider","name_suffix":"raider","class":"helper","faction":"camp","attitude":10}
        ])
        .to_string(),
    )
    .unwrap()
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn ter<'a>(w: &World<'a>, p: Point) -> &'a str {
    &w.map.at(p).unwrap().terrain.id
}

fn terrains(w: &World<'_>) -> Vec<String> {
    square(&w.map, START, u16::MAX)
        .map(|p| ter(w, p).to_owned())
        .collect()
}

fn triggered(w: &World<'_>) -> Option<(Point, TrapEffect)> {
    w.trap_event()
        .filter(|e| e.outcome == TrapOutcome::Triggered)
        .map(|e| (e.position, e.effect.unwrap()))
}

fn step(w: &mut World<'_>, to: Direction) {
    assert_eq!(w.apply(Action::Step(to)), Outcome::Moved);
}

/// Set off the trap on `p` without letting any time pass.
fn spring(w: &mut World<'static>, p: Point) {
    let trap = w.active_trap(p).expect("a trap");
    w.trigger_trap(p, trap, None, false, w.elapsed_moves);
}

/// A step on the loose tile removes every flood trap of the floor, not the
/// others, and queues exactly one flood that the event system then plays. A
/// second trap stepped on afterwards is gone, so no second event appears.
#[test]
fn the_flood_trap_clears_the_floor_and_floods_once() {
    let deep = [at(12, 12), at(13, 12), at(12, 13), at(13, 13)];
    let mut place = Place::new(&[
        (EAST, FLOOD),
        (at(3, 1), FLOOD),
        (at(9, 9), FLOOD),
        (at(18, 4), FLOOD),
        (at(20, 20), "tr_nailboard"),
    ])
    .tile(at(18, 4), "t_pit");
    for p in deep {
        place = place.tile(p, "t_water_dp");
    }
    let mut w = place.world();
    step(&mut w, Direction::East);
    assert_eq!(triggered(&w), Some((EAST, TrapEffect::Flooding)));
    assert_eq!(w.damage_taken(), 0);
    assert!(w.trap_alert());
    let state = saved(&w);
    let zone = w.active_zone();
    assert_eq!(
        state["traps"]["areas"][zone]["removed"],
        json!([26, 27, 225])
    );
    assert!(w.known_traps().all(|(_, t)| t.id != FLOOD));
    assert!(w.active_trap(at(20, 20)).is_some());
    let [event] = w.timed_events() else {
        panic!("{:?}", w.timed_events())
    };
    assert_eq!(
        (event.kind, event.since, event.until),
        (TimedEventKind::TempleFlood, 0, 3)
    );
    let mut again = w.clone();
    step(&mut again, Direction::East);
    assert_eq!(triggered(&again), None);
    assert_eq!(again.timed_events(), w.timed_events());

    let water = |w: &World<'_>, id: &str| terrains(w).iter().filter(|t| *t == id).count();
    let mut resumed = place.reload(&w);
    for w in [&mut w, &mut resumed] {
        w.advance_time(199).unwrap();
        assert_eq!((water(w, "t_water_dp"), water(w, "t_water_sh")), (4, 0));
        w.advance_time(1).unwrap();
        assert_eq!((water(w, "t_water_dp"), water(w, "t_water_sh")), (4, 12));
        w.advance_time(300).unwrap();
        assert_eq!((water(w, "t_water_dp"), water(w, "t_water_sh")), (16, 20));
    }
    assert_eq!(saved(&w), saved(&resumed));
}

/// BN looks around before the trap acts, so a second flood trap that the
/// same step removes is still searched for: it costs a draw of the trap dice.
#[test]
fn the_search_comes_before_the_flood() {
    let rolls = |traps: &[(Point, &'static str)]| {
        let mut place = Place::new(traps);
        // Out of doors, so that noon lets the survivor see that far.
        place.fill = "t_dirt";
        let mut w = place.world();
        step(&mut w, Direction::East);
        assert_eq!(triggered(&w), Some((EAST, TrapEffect::Flooding)));
        saved(&w)["traps"]["rolls"].clone()
    };
    assert_ne!(
        rolls(&[(EAST, FLOOD)]),
        rolls(&[(EAST, FLOOD), (at(7, 1), FLOOD)])
    );
}

/// Row 5 holds red rock and floor, then green, then blue. Each colour
/// underfoot swaps only the next one, a second step swaps it back, and the
/// change survives a save. The toggle stays secret, and it can be avoided.
#[test]
fn the_toggle_swaps_the_next_colour() {
    const ROW: [&str; 6] = [
        "t_rock_red",
        "t_floor_red",
        "t_rock_green",
        "t_floor_green",
        "t_rock_blue",
        "t_floor_blue",
    ];
    let swapped = |i: usize| {
        let mut row = ROW;
        row.swap(i, i + 1);
        row
    };
    for (underfoot, after, changes) in [
        ("t_floor_red", swapped(2), 2),
        ("t_floor_green", swapped(4), 2),
        ("t_floor_blue", swapped(0), 2),
        ("t_rock_floor", ROW, 0),
    ] {
        let mut place = Place::new(&[(EAST, TOGGLE)]).tile(EAST, underfoot);
        for (x, id) in (1..).zip(ROW) {
            place = place.tile(at(x, 5), id);
        }
        let row = |w: &World<'_>| {
            (1..=6)
                .map(|x| ter(w, at(x, 5)).to_owned())
                .collect::<Vec<_>>()
        };
        let edits = |w: &World<'_>| {
            saved(w)["settlement"]["zones"][w.active_zone()]["changes"]
                .as_object()
                .map_or(0, serde_json::Map::len)
        };
        let mut w = place.world();
        step(&mut w, Direction::East);
        assert_eq!(triggered(&w), Some((EAST, TrapEffect::RockShift)));
        assert_eq!(row(&w), after, "{underfoot}");
        assert_eq!(ter(&w, EAST), underfoot);
        assert_eq!(edits(&w), changes);
        assert_eq!(w.known_traps().count(), 0);
        let mut resumed = place.reload(&w);
        assert_eq!(terrains(&resumed), terrains(&w));
        for w in [&mut w, &mut resumed] {
            step(w, Direction::West);
            step(w, Direction::East);
            assert_eq!(triggered(w), Some((EAST, TrapEffect::RockShift)));
            assert_eq!(row(w), ROW);
            assert_eq!(edits(w), 0);
        }
        assert_eq!(saved(&w), saved(&resumed));
    }
    let mut place = Place::new(&[(EAST, TOGGLE)]).tile(EAST, "t_floor_red");
    place = place.tile(at(4, 5), "t_floor_green");
    place.seed = AVOIDS_TOGGLE;
    let mut w = place.world();
    step(&mut w, Direction::East);
    assert_eq!(w.trap_event(), None);
    assert_eq!(ter(&w, at(4, 5)), "t_floor_green");
    assert_eq!(w.known_traps().count(), 0);
}

fn room() -> Place {
    Place::new(&[(EAST, TOGGLE)]).tile(EAST, "t_floor_red")
}

/// A monster, an immobile one or a resident on floor that turns to rock
/// moves to the nearest free square, and the save still loads.
#[test]
fn rock_pushes_creatures_to_the_nearest_free_square() {
    const FROM: Point = at(4, 3);
    let place = room().tile(FROM, "t_floor_green");
    for kind in ["mon_zombie", "mon_triffid_heart", "friend"] {
        let place = if kind == "friend" {
            place.clone()
        } else {
            place.clone().monster(FROM, kind)
        };
        let mut w = place.world();
        let resident = (kind == "friend").then(|| w.spawn_npc(kind, FROM).unwrap());
        spring(&mut w, EAST);
        let to = resident.map_or_else(
            || w.monsters()[0].position,
            |id| w.npc(id).unwrap().position,
        );
        assert_eq!((ter(&w, FROM), to), ("t_rock_green", at(3, 2)), "{kind}");
        place.reload(&w);
    }
    let mut far = room();
    for y in 7..=17 {
        for x in 7..=17 {
            let id = if (x, y) == (12, 12) {
                "t_floor_green"
            } else {
                "t_rock_red"
            };
            far = far.tile(at(x, y), id);
        }
    }
    let far = far.monster(at(12, 12), "mon_zombie");
    let mut w = far.world();
    spring(&mut w, EAST);
    assert_eq!(w.monsters()[0].position, at(10, 6));
    assert_eq!(ter(&w, at(12, 12)), "t_rock_green");
    far.reload(&w);
}

/// Without a free square the floor under a creature stays floor. The floor
/// under the survivor, a camp or a vehicle stays floor too: rock there would
/// make the save unreadable.
#[test]
fn some_floor_never_turns_to_rock() {
    let (from, other) = (at(3, 1), at(5, 5));
    for resident in [false, true] {
        let mut place = room()
            .tile(START, "t_floor_green")
            .tile(from, "t_floor_green");
        place.fill = "t_rock";
        // The survivor has stepped onto the toggle.
        place.player = EAST;
        if !resident {
            place = place.monster(from, "mon_triffid_heart");
        }
        let mut w = place.world();
        if resident {
            w.spawn_npc("friend", from).unwrap();
        }
        spring(&mut w, EAST);
        assert_eq!(ter(&w, START), "t_rock_green");
        assert_eq!(ter(&w, from), "t_floor_green");
        place.reload(&w);
    }
    let from = at(1, 2);
    let place = room()
        .tile(from, "t_floor_green")
        .tile(other, "t_floor_green");
    for stays in [true, false] {
        let mut w = place.world();
        let id = w.spawn_npc("friend", from).unwrap();
        w.npc_mut(id).duty = Duty::Follow;
        w.interact_npc(id, NpcAction::Settle).unwrap();
        assert_eq!(w.camp().unwrap().position, from);
        if !stays {
            w.npc_mut(id).position = at(8, 8);
        }
        spring(&mut w, EAST);
        assert_eq!(ter(&w, from), "t_floor_green");
        assert_eq!(ter(&w, other), "t_rock_green");
        place.reload(&w);
    }
    let mut w = place.world();
    w.spawn_vehicle("swivel_chair", from, Direction::East, 0)
        .unwrap();
    spring(&mut w, EAST);
    assert_eq!(ter(&w, from), "t_floor_green");
    assert_eq!(ter(&w, other), "t_rock_green");
    place.reload(&w);
}

/// Monsters and residents walk over both traps: no tile, trap, event or
/// trap die changes. The survivor is out of search range.
#[test]
fn only_the_survivor_sets_the_traps_off() {
    let trap = at(12, 12);
    for id in [FLOOD, TOGGLE] {
        let mut place = Place::new(&[(trap, id)])
            .tile(trap, "t_floor_red")
            .tile(at(20, 20), "t_floor_green");
        place.player = at(1, 1);
        let mut w = place.world();
        w.spawn_monster(trap, "mon_zombie").unwrap();
        let resident = w.spawn_npc("raider", at(13, 13)).unwrap();
        w.npc_mut(resident).position = trap;
        w.zombies[0].position = at(16, 16);
        let before = saved(&w);
        // The resident stands on the trap, then the monster.
        w.advance_time(100).unwrap();
        w.npc_mut(resident).position = at(14, 8);
        w.zombies[0].position = trap;
        w.on_monster_trap(0, w.elapsed_moves);
        let after = saved(&w);
        assert_eq!(after["traps"], before["traps"], "{id}");
        assert_eq!(ter(&w, at(20, 20)), "t_floor_green");
        assert!(w.timed_events().is_empty());
    }
}

/// A restored report must fit its trap: effects on the wrong trap or on a
/// monster, a fired trap without an effect, and a flood that left its trap.
#[test]
fn damaged_reports_are_refused() {
    let flood = Place::new(&[(EAST, FLOOD)]);
    let toggle = room();
    for (place, wrong) in [(&flood, "rock_shift"), (&toggle, "flooding")] {
        let mut w = place.world();
        step(&mut w, Direction::East);
        assert!(triggered(&w).is_some());
        let good = saved(&w);
        assert!(!place.refuses(&good));
        for (key, value) in [("effect", json!(wrong)), ("monster", json!("mon_zombie"))] {
            let mut bad = good.clone();
            bad["traps"]["last"][key] = value;
            assert!(place.refuses(&bad), "{wrong} {key}");
        }
        let mut bad = good.clone();
        bad["traps"]["last"]
            .as_object_mut()
            .unwrap()
            .remove("effect");
        assert!(place.refuses(&bad), "{wrong} no effect");
        if wrong == "rock_shift" {
            let mut bad = good.clone();
            bad["traps"]["areas"][w.active_zone()]["removed"] = json!([]);
            assert!(place.refuses(&bad));
        }
    }
    let mut old = flood.clone();
    old.wave = Wave::of_release("0.209.0");
    let mut w = old.world();
    step(&mut w, Direction::East);
    let mut bad = saved(&w);
    let zone = w.active_zone();
    bad["traps"]["areas"][zone]["removed"] = json!([26]);
    bad["traps"]["last"] = json!({"position":{"x":2,"y":1},"id":FLOOD,"outcome":"triggered",
        "monster":null,"recovered":0,"effect":"flooding"});
    assert!(old.refuses(&bad));
}

/// A campaign without the gate behaves as before: the traps are inert, and
/// its save loads and writes the same bytes.
#[test]
fn an_earlier_campaign_is_unchanged() {
    for wave in [None, Wave::of_release("0.209.0")] {
        for id in [FLOOD, TOGGLE] {
            let mut place = room().tile(at(4, 5), "t_floor_green");
            place.traps = vec![(EAST, id)];
            place.wave = wave;
            let mut w = place.world();
            let before = saved(&w);
            step(&mut w, Direction::East);
            assert_eq!(triggered(&w), None);
            assert_eq!(saved(&w)["traps"]["rolls"], before["traps"]["rolls"]);
            assert_eq!(ter(&w, at(4, 5)), "t_floor_green");
            assert!(w.timed_events().is_empty());
            let bytes = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
            let resumed = place.reload(&w);
            assert_eq!(
                serde_json::to_vec(&resumed.snapshot().unwrap()).unwrap(),
                bytes
            );
        }
    }
}

/// A flood that cannot be queued leaves the trap, and the survivor learns
/// nothing about it.
#[test]
fn a_full_event_queue_leaves_the_flood_trap() {
    let mut w = Place::new(&[(EAST, FLOOD)]).world();
    for _ in 0..256 {
        w.schedule_event(TimedEventKind::ArtifactLight, 1000)
            .unwrap();
    }
    let before = saved(&w);
    spring(&mut w, EAST);
    assert_eq!(saved(&w), before);
    assert!(w.active_trap(EAST).is_some());
    assert_eq!(w.timed_events().len(), 256);
}

/// Placing a trap on an unseen temple trap sets it off with no avoidance
/// roll and keeps the tool; a toggle then reads the touched square, never
/// closing over the survivor. A known flood trap refuses, as does an older
/// campaign.
#[test]
fn placing_a_trap_sets_off_an_unseen_temple_trap() {
    let green = at(8, 8);
    let setup = |id: &'static str, wave: Option<Wave>| {
        let mut place = Place::new(&[(EAST, id)])
            .tile(START, "t_floor_green")
            .tile(green, "t_floor_green")
            .tile(EAST, "t_floor_red");
        place.wave = wave;
        let mut w = place.world();
        w.enable_trap_deployment(catalog().recipe_catalog().unwrap())
            .unwrap();
        // Forget what the first look around found.
        let key = crate::world::settlement::index(&w.map, EAST);
        w.trap_area_mut().known.retain(|(k, _)| *k != key);
        let kind = w.map.catalog().item_kind("board_trap").unwrap();
        w.insert_items(kind, 1, None).unwrap();
        let tool = w.instances().find(|i| i.position.is_none()).unwrap().id;
        (place, w, tool)
    };
    for (id, effect) in [
        (FLOOD, TrapEffect::Flooding),
        (TOGGLE, TrapEffect::RockShift),
    ] {
        let (_, mut w, tool) = setup(id, Some(Wave::CURRENT));
        assert!(w.trap_choices(EAST).iter().any(|r| r.blocked.is_none()));
        assert_eq!(w.deploy_trap(EAST, tool, false).unwrap(), None);
        assert_eq!(triggered(&w), Some((EAST, effect)));
        assert!(w.instance(tool).is_some());
        assert_eq!(w.elapsed_moves, 0);
        assert_eq!(ter(&w, START), "t_floor_green");
        if id == TOGGLE {
            assert_eq!(ter(&w, green), "t_rock_green");
        }
        let snapshot = w.snapshot().unwrap();
        let (place, ..) = setup(id, Some(Wave::CURRENT));
        let mut base = place.world();
        base.enable_trap_deployment(catalog().recipe_catalog().unwrap())
            .unwrap();
        base.restore_snapshot(&snapshot, |_| unreachable!())
            .unwrap();
    }
    let (_, mut w, tool) = setup(FLOOD, Some(Wave::CURRENT));
    let trap = w.active_trap(EAST).unwrap();
    let key = crate::world::settlement::index(&w.map, EAST);
    w.trap_area_mut().remember(key, trap);
    assert!(w
        .trap_choices(EAST)
        .iter()
        .all(|r| r.blocked == Some(TrapBlock::Occupied)));
    assert!(w.deploy_trap(EAST, tool, false).is_err());
    let (_, mut old, tool) = setup(TOGGLE, Wave::of_release("0.209.0"));
    let before = saved(&old);
    assert!(old.deploy_trap(EAST, tool, false).is_err());
    assert_eq!(saved(&old), before);
}
