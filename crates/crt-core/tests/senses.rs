//! Exercise daylight, local memory and non-visual monster pursuit through
//! normal world actions, including time spent in a different zone.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    Action::{Close, Open, Shout, Step, ToggleLight, Wait},
    Calendar, Catalog,
    Direction::East,
    MapSpec, Outcome, Point, Survivor, Visibility, World,
};
use serde_json::{json, Value};

const HOUR: u32 = 360_000;

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn catalog(day: u16) -> Catalog {
    Catalog::from_json(&json!([
      {"type":"EXTERNAL_OPTION","name":"PLAYER_FATIGUE_RATE","stype":"float","value":5.0},
      {"type":"MAGAZINE","id":"light_battery_cell","ammo_type":"battery","capacity":100,"count":2,"weight":"12 g","volume":"20 ml"},
      {"type":"terrain","id":"ground","name":"ground","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
      {"type":"terrain","id":"indoor","copy-from":"ground","roof":"roof","symbol":"i"},
      {"type":"terrain","id":"light","copy-from":"indoor","light_emitted":120,"symbol":"*"},
      {"type":"terrain","id":"wall","name":"wall","move_cost":0,"symbol":"#","roof":"roof"},
      {"type":"terrain","id":"door","copy-from":"wall","open":"open","symbol":"+"},
      {"type":"terrain","id":"open","copy-from":"indoor","close":"door","symbol":"'"},
      {"type":"furniture","id":"desk","name":"desk","symbol":"d","move_cost_mod":0,"flags":"TRANSPARENT"},
      {"type":"MONSTER","abstract":"predator","hp":100,"speed":100,"melee_dice":2,"melee_dice_sides":1,"aggression":10,"vision_day":day,"vision_night":0},
      {"type":"MONSTER","id":"sees","copy-from":"predator","flags":"SEES"},
      {"type":"MONSTER","id":"hears","copy-from":"predator","flags":"HEARS"},
      {"type":"MONSTER","id":"bat","copy-from":"predator","flags":["HEARS","GOODHEARING"]},
      {"type":"MONSTER","id":"smells","copy-from":"predator","flags":"SMELLS"},
      {"type":"MONSTER","id":"dog","copy-from":"predator","flags":["SMELLS","KEENNOSE"]},
      {"type":"MONSTER","id":"blind","copy-from":"predator","flags":[]}
    ]).to_string()).unwrap()
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| catalog(12))
}

fn bare<'a>(data: &'a Catalog, rows: &[&str]) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":rows,"fill_ter":"ground",
        "terrain":{"#":"wall","+":"door","i":"indoor","*":"light"},
        "furniture":{"d":"desk"}
    }))
    .unwrap();
    World::new(spec.build(data).unwrap(), p(0)).unwrap()
}

fn at<'a>(data: &'a Catalog, row: &str, hour: u8) -> World<'a> {
    let mut w = bare(data, &[row]);
    w.enable_senses(Calendar::new(0, hour, 30).unwrap())
        .unwrap();
    w
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Legacy games still use geometric visibility and have no sensor state in
/// saves. Both new commands must be free rejections when disabled.
#[test]
fn perception_is_optional() {
    let mut w = bare(data(), &["iiiiiiiiiii"]);
    let before = saved(&w);
    assert!(w.can_see(p(10)));
    assert!(before.get("senses").is_none());
    assert_eq!(w.apply(Shout), Outcome::Blocked);
    assert_eq!(w.apply(ToggleLight), Outcome::Blocked);
    assert_eq!(saved(&w), before);
    assert!(!w.can_see(p(11)));
    w.apply(Wait);
    assert!(w.enable_senses(Calendar::default()).is_err());
}

/// Daylight gives way to twilight, then darkness. The glyph at the far
/// end remains known, with no remembered monster or moving object.
#[test]
fn sunset_hides_creatures_but_keeps_terrain_and_furniture() {
    let row = "..........d";
    let mut w = at(data(), row, 19);
    assert_eq!(w.ambient_light(), 100);
    assert_eq!(w.visibility(p(10)), Visibility::Visible);
    w.advance_time(HOUR / 2).unwrap();
    assert_eq!(w.ambient_light(), 51);
    w.advance_time(HOUR / 2).unwrap();
    assert_eq!(w.ambient_light(), 3);
    assert_eq!(w.visibility(p(10)), Visibility::Remembered);
    assert_eq!(w.remembered(p(10)), Some('d'));
    assert_eq!(w.visibility(p(11)), Visibility::Unseen);
    assert!(w.can_see(p(1)));
    let mut night = at(data(), row, 0);
    assert_eq!(night.visibility(p(10)), Visibility::Unseen);
    night.advance_time(24 * HOUR).unwrap();
    assert_eq!(night.visibility(p(10)), Visibility::Remembered);
}

/// A closed door blocks both the fixed lamp's light and scent. Opening
/// and reclosing it must invalidate the cached field and keep the far wall.
#[test]
fn opening_a_door_admits_light_and_scent() {
    let mut w = at(data(), "i+iii*#", 12);
    assert_eq!(w.light_at(p(0)), 0);
    assert_eq!(w.light_at(p(5)), 120);
    assert_eq!(w.scent_at(p(2)), 0);
    assert_eq!(w.visibility(p(5)), Visibility::Unseen);
    assert_eq!(w.apply(Open(East)), Outcome::Opened);
    assert!(w.light_at(p(0)) > 0);
    assert!(w.scent_at(p(2)) > 0);
    assert_eq!(w.visibility(p(5)), Visibility::Visible);
    assert_eq!(w.remembered(p(1)), Some('\''));
    assert_eq!(w.apply(Close(East)), Outcome::Closed);
    assert_eq!(w.scent_at(p(2)), 0);
    assert_eq!(w.light_at(p(0)), 0);
    assert_eq!(w.visibility(p(5)), Visibility::Remembered);
    assert_eq!(w.remembered(p(1)), Some('+'));
    assert_eq!(w.remembered(p(6)), Some('#'));
}

/// BN draws a square without colors when its light is too low. A room behind a
/// closed door stays dim even by day, and so does the inner face of its wall,
/// but a lamp or an open door brings the colors back.
#[test]
fn too_little_light_hides_colors() {
    let dim = |w: &World<'_>| (0..3).map(|x| w.gaze().dim(p(x))).collect::<Vec<_>>();
    let mut room = at(data(), "ii+....", 12);
    assert_eq!(dim(&room), [true; 3]);
    assert_eq!(room.apply(ToggleLight), Outcome::LightOn);
    assert_eq!(dim(&room), [false; 3]);
    assert_eq!(dim(&at(data(), ".......", 12)), [false; 3]);
    assert_eq!(dim(&at(data(), ".......", 0)), [true; 3]);
    assert_eq!(dim(&bare(data(), &["ii+...."])), [false; 3]);
}

/// Daytime vision uses the inherited maximum. At midnight a monster
/// cannot see the same survivor until the portable lamp is turned on.
#[test]
fn a_lamp_reveals_both_the_player_and_a_distant_threat() {
    let mut w = at(data(), "...........", 0);
    w.spawn_monster(p(7), "sees").unwrap();
    assert!(!w.can_see(p(7)));
    w.apply(Wait);
    assert_eq!(w.monsters()[0].position, p(7));
    assert_eq!(w.apply(ToggleLight), Outcome::LightOn);
    assert!(w.light_on() && w.can_see(p(7)));
    assert_eq!(w.monsters()[0].position, p(6));
    assert_eq!(w.apply(ToggleLight), Outcome::LightOff);
    assert_eq!(w.visibility(p(7)), Visibility::Remembered);
    let mut day = at(data(), "...........", 12);
    day.spawn_monster(p(7), "sees").unwrap();
    day.apply(Wait);
    assert_eq!(day.monsters()[0].position, p(6));
}

/// Hearing finds a remote impact even when it leads away from the
/// survivor. Walls attenuate it, the sound ends and a deaf actor stays put.
#[test]
fn hearing_investigates_the_origin_instead_of_the_survivor() {
    for (kind, after) in [("hears", 6), ("blind", 5), ("smells", 4)] {
        let mut w = at(data(), "...........", 0);
        w.spawn_monster(p(5), kind).unwrap();
        w.emit_sound(p(10), 80).unwrap();
        assert_eq!(w.sound_at(p(5)), 65);
        w.apply(Wait);
        assert_eq!(w.monsters()[0].position, p(after), "{kind}");
        w.advance_time(200).unwrap();
        assert_eq!(w.sound_at(p(5)), 0);
    }
    let mut w = at(data(), "..#........", 0);
    w.apply(Shout);
    assert_eq!(w.sound_at(p(0)), 81);
    assert_eq!(w.sound_at(p(5)), 42);
    assert!(w.emit_sound(p(12), 30).is_err());
    assert!(w.emit_sound(p(0), 0).is_err());
}

/// Compare ordinary and enhanced hearing and smell one step beyond
/// their respective thresholds. Neither actor has a visual fallback.
#[test]
fn keen_noses_and_good_hearing_extend_detection() {
    for (kind, after) in [("hears", 6), ("bat", 5), ("smells", 6), ("dog", 5)] {
        let mut w = at(data(), ".......", 0);
        w.spawn_monster(p(6), kind).unwrap();
        w.emit_sound(p(0), 50).unwrap();
        assert_eq!(w.sound_at(p(6)), 32);
        assert_eq!(w.scent_at(p(6)), 4);
        w.apply(Wait);
        assert_eq!(w.monsters()[0].position, p(after), "{kind}");
    }
}

/// The scent gradient follows connected floor around a corner and never
/// jumps diagonally through two solid neighbors, even with a direct ray.
#[test]
fn scent_has_to_reach_the_other_side() {
    let mut open = bare(data(), &[".#.", "..."]);
    open.enable_senses(Calendar::default()).unwrap();
    assert!(!open.can_see(p(2)));
    assert!(open.scent_at(p(2)) > 0);
    let mut sealed = bare(data(), &[".#.", "#.."]);
    sealed.enable_senses(Calendar::default()).unwrap();
    assert_eq!(sealed.scent_at(p(2)), 0);
    let mut corridor = at(data(), "............", 0);
    for _ in 0..9 {
        corridor.apply(Step(East));
    }
    assert!(corridor.scent_at(p(0)) > 0);
    corridor.advance_time(160 * 100).unwrap();
    assert_eq!(corridor.scent_at(p(0)), 0);
    assert!(corridor.scent_at(corridor.player()) > 0);
}

/// A distant entrance must not reveal the generated starting tile. Park
/// sound and map memory, reload them, then check global expiration.
#[test]
fn crossing_a_frontier_keeps_per_zone_memory_and_sound() {
    let row = "............";
    let mut w = at(data(), row, 0);
    w.apply(Step(East));
    w.apply(Shout);
    w.enter_zone_at("room", Some(bare(data(), &[row])), p(11))
        .unwrap();
    assert_eq!(w.sound_at(p(1)), 0);
    assert_eq!(w.visibility(p(0)), Visibility::Unseen);
    assert_eq!(w.visibility(p(11)), Visibility::Visible);
    let mut copy = at(data(), row, 0);
    copy.restore_snapshot(&serde_json::from_value(saved(&w)).unwrap(), |_| {
        Ok(bare(data(), &[row]))
    })
    .unwrap();
    assert_eq!(saved(&w), saved(&copy));
    for world in [&mut w, &mut copy] {
        world.enter_zone("valley", None).unwrap();
        assert_eq!(world.player(), p(1));
        assert_eq!(world.sound_at(p(1)), 81);
        assert_eq!(world.visibility(p(11)), Visibility::Unseen);
        world.advance_time(HOUR).unwrap();
        assert_eq!(world.sound_at(p(1)), 0);
    }
    assert_eq!(saved(&w), saved(&copy));
}

/// Changed light rules and forged out-of-bounds observations must fail
/// before any time, map or sensory state is installed.
#[test]
fn restoration_checks_clock_vision_and_stimulus_bounds() {
    let spawn = |w: &mut World<'_>| w.spawn_monster(p(5), "sees").unwrap();
    let row = "...........";
    let mut w = at(data(), row, 0);
    spawn(&mut w);
    w.apply(Shout);
    let changed = catalog(8);
    for mut fresh in [at(data(), row, 1), at(&changed, row, 0)] {
        spawn(&mut fresh);
        assert!(fresh
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .is_err());
    }
    let mut target = at(data(), row, 0);
    spawn(&mut target);
    let before = saved(&target);
    for (key, value) in [
        ("memory", json!({"11":"#"})),
        ("trail", json!({"1":300})),
        (
            "sounds",
            json!([{"at":0,"position":{"x":12,"y":0},"volume":10}]),
        ),
    ] {
        let mut bad = saved(&w);
        bad["senses"]["zones"]["valley"][key] = value;
        assert!(target
            .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(saved(&target), before);
    }
}

/// A long sleep crosses an entire bright day. The survivor cannot learn
/// the distant terrain until awake even when the clock passes noon.
#[test]
fn sleeping_does_not_reveal_daylight_tiles() {
    let mut w = at(data(), ".................", 20);
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_needs().unwrap();
    w.advance_time(8 * HOUR).unwrap();
    w.sleep(16 * HOUR).unwrap();
    assert_eq!(w.elapsed_moves(), u64::from(24 * HOUR));
    assert_eq!(w.visibility(p(16)), Visibility::Unseen);
}

/// Read an actual BN roof, fixture and monster. This also catches
/// data-loader mistakes that a synthetic terrain cannot reproduce.
#[test]
fn real_overhead_lights_and_roofs_are_resolved() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&path).unwrap();
    let lamp = data.terrain("t_floor_olight").unwrap();
    assert_eq!(lamp.light_emitted, 120);
    assert_eq!(lamp.roof.as_deref(), Some("t_flat_roof"));
    assert!(data.monster_definition("mon_zombie").unwrap().vision_day > 0);
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[".....L."],"fill_ter":"t_floor","terrain":{"L":"t_floor_olight"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(&data).unwrap(), p(0)).unwrap();
    w.enable_senses(Calendar::new(0, 0, 30).unwrap()).unwrap();
    assert!(w.can_see(p(5)));
    assert_eq!(w.light_at(p(5)), 120);
}

/// Leave the lamp one movement point from exhaustion, reload, then
/// replace the charge from one physical light cell without consuming it.
#[test]
fn lamp_power_survives_a_save_and_uses_only_a_compatible_cell() {
    let row = "iiiiiiiiii";
    let mut w = at(data(), row, 0);
    assert_eq!(w.lamp_seconds(), 10_000);
    assert_eq!(w.apply(ToggleLight), Outcome::LightOn);
    w.advance_time(999_899).unwrap();
    assert_eq!(w.lamp_seconds(), 1);
    let mut loaded = at(data(), row, 0);
    loaded
        .restore_snapshot(
            &serde_json::from_value(saved(&w)).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(saved(&loaded), saved(&w));
    loaded.advance_time(1).unwrap();
    assert!(!loaded.light_on());
    assert_eq!(loaded.visibility(p(7)), Visibility::Remembered);
    assert_eq!(loaded.apply(ToggleLight), Outcome::BatteryEmpty);
    assert_eq!(loaded.elapsed_moves(), 1_000_000);
    let cell = loaded
        .place_single_by_id(p(1), "light_battery_cell")
        .unwrap();
    assert_eq!(loaded.apply(ToggleLight), Outcome::BatteryEmpty);
    loaded.apply(crt_core::Action::Pickup(cell));
    assert_eq!(loaded.apply(ToggleLight), Outcome::LightOn);
    assert_eq!(loaded.lamp_seconds(), 199);
    assert_eq!(loaded.battery(cell).unwrap().charges, 0);
}

/// The guide prices every footstep. Its simulation needs movement and injuries
/// but can skip remapping the route and propagating noise after every step.
#[test]
fn route_previews_do_not_track_senses() {
    let w = at(data(), "......", 12);
    let mut trial = w.navigation_copy();
    assert!(!trial.senses_enabled());
    trial.apply(Step(East));
    assert_eq!(trial.player(), p(1));
    assert_eq!(w.player(), p(0));
    assert!(w.senses_enabled());
    assert_eq!(w.visibility(p(1)), Visibility::Visible);
}

/// Compare the cached field of view to the original map's line tracer in
/// full daylight. A door changes not only its own tile but every ray through it.
#[test]
fn cached_sight_uses_exact_map_lines_after_door_changes() {
    let mut w = bare(
        data(),
        &[".+.....#..", "...#......", ".#.......#", "....#...#."],
    );
    w.enable_senses(Calendar::new(15, 12, 30).unwrap()).unwrap();
    for action in [Wait, Open(East), Close(East)] {
        w.apply(action);
        for x in 0..w.map().width() {
            for y in 0..w.map().height() {
                let at = Point { x, y };
                assert_eq!(
                    w.can_see(at),
                    w.map().sees(w.player(), at),
                    "{action:?} {at:?}"
                );
            }
        }
    }
    assert_eq!(
        w.sound_at(Point {
            x: w.map().width(),
            y: 0
        }),
        0
    );
    assert_eq!(w.scent_at(Point { x: 0, y: u16::MAX }), 0);
}

fn lamp_data(power: u16, shift_ids: bool) -> Catalog {
    let flag = format!("LIGHT_{power}");
    let mut rows = vec![
        json!({"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT","roof":"roof"}),
        json!({"type":"terrain","id":"t_wall","name":"wall","move_cost":0,"symbol":"#","roof":"roof"}),
        json!({"type":"GENERIC","abstract":"lamp","weight":"5 g","volume":"25 ml","flags":[flag]}),
        json!({"type":"GENERIC","id":"beacon","copy-from":"lamp"}),
        json!({"type":"GENERIC","id":"covered","copy-from":"lamp","delete":{"flags":[flag]}}),
        json!({"type":"GENERIC","id":"ember","copy-from":"lamp","extend":{"flags":["LITCIG"]}}),
        json!({"type":"GENERIC","id":"broken","flags":["LIGHT_0","LIGHT_-1","LIGHT_bad"]}),
        json!({"type":"TOOL","id":"powered","flags":[flag]}),
    ];
    if shift_ids {
        rows.push(json!({"type":"GENERIC","id":"aardvark"}));
    }
    Catalog::from_json(&Value::Array(rows).to_string()).unwrap()
}

fn room<'a>(data: &'a Catalog, row: &str) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[row],"fill_ter":"t_floor","terrain":{"#":"t_wall"}
    }))
    .unwrap();
    World::new(spec.build(data).unwrap(), p(0)).unwrap()
}

fn night<'a>(data: &'a Catalog, row: &str) -> World<'a> {
    let mut world = room(data, row);
    world
        .enable_senses(Calendar::new(0, 0, 30).unwrap())
        .unwrap();
    world
}

/// Load the two real open lamps, their covered forms and a battery tool.
/// Moving the same object into inventory must switch the emission point.
#[test]
fn passive_lights_use_the_real_open_atomic_lamps() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&root).unwrap();
    for (name, power) in [
        ("atomic_lamp", 20),
        ("atomic_light", 8),
        ("atomic_lamp_off", 0),
        ("atomic_light_off", 0),
        ("flashlight_on", 0),
    ] {
        let mut w = night(&data, ".........");
        let id = w.place_single_by_id(p(1), name).unwrap();
        assert_eq!(w.light_at(p(0)), 0, "{name}");
        w.enable_passive_lights().unwrap();
        assert_eq!(w.light_at(p(1)), power, "{name}");
        assert_eq!(w.light_at(p(0)), power * 4 / 5, "{name}");
        assert_eq!(
            w.apply(crt_core::Action::Pickup(id)),
            Outcome::PickedUp(data.item_kind(name).unwrap())
        );
        assert_eq!(w.light_at(p(0)), power, "{name}");
        assert!(!w.light_on());
        assert_eq!(w.lamp_seconds(), 10_000);
    }
}

/// Keep the survivor stationary. Only the dropped lamp can reveal the fifth
/// square. Upon pickup its glyph must remain in memory after reloading.
#[test]
fn passive_lights_move_with_items_and_refresh_memory() {
    use crt_core::Action::{Drop, Pickup};
    let data = lamp_data(40, false);
    let kind = data.item_kind("beacon").unwrap();
    let mut w = night(&data, ".........");
    let id = w.place_single_by_id(p(1), "beacon").unwrap();
    w.enable_passive_lights().unwrap();
    assert_eq!(w.apply(Pickup(id)), Outcome::PickedUp(kind));
    assert_eq!(w.light_at(p(0)), 40);
    w.enter_zone_at("hall", Some(room(&data, ".........")), p(0))
        .unwrap();
    assert_eq!(w.visibility(p(5)), Visibility::Unseen);
    assert_eq!(
        w.apply(Drop {
            id,
            count: 1,
            position: p(1)
        }),
        Outcome::Dropped(kind)
    );
    assert_eq!(w.light_at(p(0)), 32);
    assert_eq!(w.visibility(p(5)), Visibility::Visible);
    assert_eq!(w.remembered(p(5)), Some('.'));
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.light_at(p(0)), 0);
    assert_eq!(w.visibility(p(5)), Visibility::Remembered);

    let mut fresh = night(&data, ".........");
    fresh.place_single_by_id(p(1), "beacon").unwrap();
    fresh.enable_passive_lights().unwrap();
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| Ok(room(&data, ".........")))
        .unwrap();
    assert_eq!(saved(&fresh), saved(&w));
    fresh.enter_zone("hall", None).unwrap();
    assert_eq!(fresh.light_at(p(0)), 32);
    assert_eq!(fresh.apply(Pickup(id)), Outcome::PickedUp(kind));
    assert_eq!(fresh.visibility(p(5)), Visibility::Remembered);
    assert_eq!(fresh.light_at(p(0)), 40);
}

/// Inheritance can remove light or select a processed item. Even a large
/// stack of lamps on the far side of a wall must not light the player.
#[test]
fn passive_lights_filter_nonconstant_sources_and_respect_walls() {
    let data = lamp_data(40, false);
    let mut w = night(&data, "..#......");
    for id in ["covered", "ember", "broken", "powered"] {
        w.place_single_by_id(p(1), id).unwrap();
    }
    w.place_item_by_id(p(3), "beacon", u16::MAX.into()).unwrap();
    w.enable_passive_lights().unwrap();
    assert_eq!(w.light_at(p(3)), 40);
    assert_eq!(w.light_at(p(1)), 0);
    assert_eq!(w.light_at(p(0)), 0);
    assert!(w.remembered(p(3)).is_none());
}

/// Alter only the catalog's compact indices, then the actual light rule.
/// The former must reload and the latter must fail without changing state.
#[test]
fn passive_lights_hash_stable_ids_and_leave_legacy_rules_untouched() {
    let data = lamp_data(40, false);
    let shifted = lamp_data(40, true);
    let changed = lamp_data(41, false);
    assert_ne!(data.item_kind("beacon"), shifted.item_kind("beacon"));
    let mut w = room(&data, ".........");
    assert!(w.enable_passive_lights().is_err());
    w.enable_senses(Calendar::new(0, 0, 30).unwrap()).unwrap();
    let old = w.snapshot().unwrap();
    let mut legacy = night(&changed, ".........");
    legacy.restore_snapshot(&old, |_| unreachable!()).unwrap();
    w.enable_passive_lights().unwrap();
    let current = w.snapshot().unwrap();
    let bytes = saved(&w);
    assert!(w.enable_passive_lights().is_err());
    assert!(w.restore_snapshot(&old, |_| unreachable!()).is_err());
    assert_eq!(saved(&w), bytes);
    let mut copy = night(&shifted, ".........");
    copy.enable_passive_lights().unwrap();
    copy.restore_snapshot(&current, |_| unreachable!()).unwrap();
    assert_eq!(saved(&copy), bytes);
    let mut other = night(&changed, ".........");
    other.enable_passive_lights().unwrap();
    let before = saved(&other);
    assert!(other
        .restore_snapshot(&current, |_| unreachable!())
        .is_err());
    assert_eq!(saved(&other), before);
    legacy.apply(Wait);
    assert!(legacy.enable_passive_lights().is_err());
}

/// What: a prone step must keep showing its own quiet sound (`tiles() == 1`,
/// not silence `3`) even when the 5-second step outlasts `ACOUSTIC_WINDOW`
/// and another noise lands later in the same action. Why: BN keeps the
/// action's peak volume (`u.volume`) instead of pruning it mid-action.
/// How: step east while prone with `enable_environment` and `enable_mobility`,
/// check `sound_level(before)` alone and after a quiet noise at `before + 350`.
#[test]
fn prone_step_reports_its_own_sound_in_tiles() {
    let mut w = at(data(), "iiiiiiiiiii", 8);
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_environment(Calendar::new(0, 8, 30).unwrap(), 42)
        .unwrap();
    w.enable_mobility(0).unwrap();
    w.set_posture(crt_core::Posture::Prone).unwrap();
    let before = w.elapsed_moves();
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert!(w.elapsed_moves() - before >= 500);
    let level = w.sound_level(before);
    assert_eq!(level.tiles(), 1, "bare prone step got {level:?}");
    // Save/reload right after a prone step preserves the action sound.
    let snap = w.snapshot().unwrap();
    let mut restored = at(data(), "iiiiiiiiiii", 8);
    restored.enable_wave(crt_core::Wave::CURRENT).unwrap();
    restored.set_survivor(Survivor::new(data())).unwrap();
    restored
        .enable_environment(Calendar::new(0, 8, 30).unwrap(), 42)
        .unwrap();
    restored.enable_mobility(0).unwrap();
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.sound_level(before).tiles(), 1);
    // Also simulate a quiet noise arriving > ACOUSTIC_WINDOW (300) into the 5s prone step.
    let before2 = w.elapsed_moves();
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    w.emit_sound(p(10), 1).unwrap();
    let level2 = w.sound_level(before2);
    assert_eq!(
        level2.tiles(),
        1,
        "prone step after late quiet noise got {level2:?}"
    );
    // Waiting afterward resets back to silence (3) with no bleed from the prone step.
    let before_wait = w.elapsed_moves();
    assert_eq!(w.apply(Wait), Outcome::Waited);
    assert_eq!(w.sound_level(before_wait).tiles(), 3);
}
