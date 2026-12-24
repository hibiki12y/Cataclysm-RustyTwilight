//! World spell rites (`sm-spell-world`, BN
//! `src/magic/magic_spell_effect.cpp`): `explosion`, `bash`, `map`,
//! `timed_event`, `summon_vehicle` and `translocate`.

use std::{fs, path::Path, sync::OnceLock};

use crt_core::{
    mods::ModIndex, vehicles::VehicleWork, Calendar, Catalog, MapSpec, Point, TimedEventKind,
    TranslocatorLocation, Wave, World,
};
use serde_json::{json, Value};

const HOME: Point = Point { x: 2, y: 4 };
const AIM: Point = Point { x: 7, y: 4 };
const FAR: Point = Point { x: 11, y: 1 };
const GATE: Point = Point { x: 2, y: 5 };

fn spell_row(id: &str, effect: &str, targets: &[&str], damage: i32, aoe: i32) -> Value {
    json!({
        "id": id,
        "type": "SPELL",
        "name": { "str": id },
        "description": "test spell",
        "valid_targets": targets,
        "flags": ["NO_FAIL", "NO_LEGS", "NO_HANDS"],
        "effect": effect,
        "shape": "blast",
        "energy_source": "NONE",
        "base_energy_cost": 0,
        "final_energy_cost": 0,
        "base_casting_time": 100,
        "final_casting_time": 100,
        "min_range": 8,
        "max_range": 8,
        "min_aoe": aoe,
        "max_aoe": aoe,
        "min_damage": damage,
        "max_damage": damage,
        "max_level": 0,
    })
}

fn lasting(mut row: Value, moves: u32, effect_str: &str) -> Value {
    row["min_duration"] = json!(moves);
    row["max_duration"] = json!(moves);
    row["effect_str"] = json!(effect_str);
    row
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut data = ModIndex::discover(&root.join("mods"))
            .unwrap()
            .resolve(&["MagicalNights"])
            .unwrap()
            .load_for_mission()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("crt_spell_world_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let cart = |id| {
            lasting(
                spell_row(id, "summon_vehicle", &["ground"], 0, 0),
                1_000,
                "shopping_cart",
            )
        };
        let mut forever = cart("test_cart_forever");
        forever["flags"] = json!(["NO_FAIL", "NO_LEGS", "NO_HANDS", "PERMANENT"]);
        let rows = json!([
            spell_row("test_blast", "explosion", &["ground", "hostile"], 2_000, 8),
            spell_row("test_bash", "bash", &["ground"], 400, 1),
            spell_row("test_map", "map", &["self"], 0, 2),
            lasting(
                spell_row("test_dim", "timed_event", &["self"], 0, 0),
                3_000,
                "dim"
            ),
            spell_row("test_gate", "translocate", &["self"], 0, 0),
            cart("test_cart"),
            forever,
        ]);
        fs::write(dir.join("spells.json"), rows.to_string()).unwrap();
        data.load_spells(&dir).unwrap();
        data.enable_spell_effects(&root.join("mods/MagicalNights"))
            .unwrap();
        let _ = fs::remove_dir_all(&dir);
        data
    })
}

fn spec() -> MapSpec {
    let mut rows = vec![".............".to_owned(); 9];
    rows[4] = ".......w.....".to_owned();
    rows[5] = "..G..........".to_owned();
    serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "terrain": { "w": "t_window_no_curtains" },
        "furniture": { "G": "f_magiclysm_translocator_gate" }
    }))
    .unwrap()
}

fn world(wave: Wave) -> World<'static> {
    let noon = Calendar::new(0, 12, 14).unwrap();
    let mut w = World::new(spec().build(data()).unwrap(), HOME).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(crt_core::Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.seed_combat(3);
    w.enable_combat().unwrap();
    w.enable_settlement(noon).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), noon)
        .unwrap();
    w
}

fn caster(wave: Wave) -> World<'static> {
    let mut w = world(wave);
    let known = [
        "test_blast",
        "test_bash",
        "test_map",
        "test_dim",
        "test_cart",
        "test_cart_forever",
        "test_gate",
    ]
    .map(|id| (id, 0));
    w.enable_magic(20, &known).unwrap();
    w
}

fn current() -> World<'static> {
    caster(Wave::CURRENT)
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn resume(snapshot: &Value) -> anyhow::Result<World<'static>> {
    let mut copy = current();
    copy.restore_snapshot(&serde_json::from_value(snapshot.clone())?, |zone| {
        anyhow::bail!("unexpected zone {zone}")
    })?;
    Ok(copy)
}

fn terrain(w: &World<'_>, p: Point) -> String {
    w.map().at(p).unwrap().terrain.id.clone()
}

/// An older campaign cannot learn any of these spells, so none of the new
/// rules can run in it, and its save has none of the new state.
#[test]
fn older_campaigns_cannot_cast_world_rites() {
    let older = Wave::of_release("0.209.0").unwrap();
    for id in [
        "test_blast",
        "test_bash",
        "test_map",
        "test_dim",
        "test_cart",
    ] {
        let mut w = world(older);
        assert!(w.enable_magic(20, &[(id, 0)]).is_err(), "{id}");
    }
}

/// `explosion` and `bash` break terrain with the rules of blasts and blows.
/// Cast each at a window and look at the square afterwards.
#[test]
fn explosion_and_bash_break_terrain() {
    for spell in ["test_blast", "test_bash"] {
        let mut w = current();
        assert_eq!(terrain(&w, AIM), "t_window_no_curtains");
        w.cast_spell(spell, AIM).unwrap();
        assert_ne!(terrain(&w, AIM), "t_window_no_curtains", "{spell}");
    }
}

/// Both also break glass items. Twenty bottles lie on the target square, so
/// the even chance of each cannot keep all of them.
#[test]
fn explosion_and_bash_break_items() {
    for spell in ["test_blast", "test_bash"] {
        let mut w = current();
        let at = Point { x: 6, y: 4 };
        for _ in 0..20 {
            w.place_item_by_id(at, "bottle_glass", 1).unwrap();
        }
        let before: u32 = w.items_at(at).iter().map(|&(_, n)| n).sum();
        w.cast_spell(spell, at).unwrap();
        let after: u32 = w.items_at(at).iter().map(|&(_, n)| n).sum();
        assert!(after < before, "{spell}: {before} -> {after}");
    }
}

/// `map` lights up the map to its radius, which BN counts in overmap squares:
/// a far square that was never seen is remembered after the cast.
#[test]
fn map_spell_reveals_squares_behind_walls() {
    let mut rows = vec![".............".to_owned(); 9];
    for row in &mut rows {
        row.replace_range(9..10, "#");
    }
    let spec: MapSpec = serde_json::from_value(
        json!({ "rows": rows, "fill_ter": "t_floor", "terrain": { "#": "t_wall" } }),
    )
    .unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HOME).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(crt_core::Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_combat().unwrap();
    w.enable_senses(noon).unwrap();
    w.enable_magic(20, &[("test_map", 0)]).unwrap();
    assert_eq!(w.remembered(FAR), None);
    w.cast_spell("test_map", HOME).unwrap();
    assert!(w.remembered(FAR).is_some());
}

/// `timed_event` uses the event list of the world, for the spell's duration,
/// and the event survives a save in the middle of it.
#[test]
fn timed_event_spell_schedules_an_event() {
    let mut w = current();
    w.cast_spell("test_dim", HOME).unwrap();
    let event = &w.timed_events()[0];
    assert_eq!(event.kind, TimedEventKind::Dim);
    assert_eq!(event.until - event.since, 30);
    let mut copy = resume(&saved(&w)).unwrap();
    assert_eq!(copy.timed_events(), w.timed_events());
    for _ in 0..40 {
        copy.apply(crt_core::Action::Wait);
    }
    assert!(copy.timed_events().is_empty());
}

fn wait(w: &mut World<'_>, turns: u32) {
    for _ in 0..turns {
        w.apply(crt_core::Action::Wait);
    }
}

/// `summon_vehicle` puts a vehicle down and takes it away when the time is
/// over, also after a save in the middle. The record stays and is no longer
/// a vehicle of the world, and that state saves and loads again.
#[test]
fn summoned_vehicle_leaves_when_its_time_is_over() {
    let mut w = current();
    w.cast_spell("test_cart", Point { x: 7, y: 2 }).unwrap();
    let id = w.vehicles().next().expect("a cart").id;
    assert_eq!(w.conjured_moves_left(id), Some(1_000));
    wait(&mut w, 4);
    assert_eq!(w.conjured_moves_left(id), Some(600));
    let mut copy = resume(&saved(&w)).unwrap();
    assert_eq!(copy.conjured_moves_left(id), Some(600));
    wait(&mut copy, 5);
    assert_eq!(copy.vehicles().count(), 1);
    wait(&mut copy, 1);
    assert_eq!(copy.vehicles().count(), 0);
    let after = resume(&saved(&copy)).unwrap();
    assert_eq!(after.vehicles().count(), 0);
}

/// A permanent one stays, and no conjured vehicle can be taken apart.
#[test]
fn conjured_vehicle_cannot_be_worked_on() {
    let mut w = current();
    w.cast_spell("test_cart_forever", Point { x: 4, y: 4 })
        .unwrap();
    let id = w.vehicles().next().expect("a cart").id;
    wait(&mut w, 30);
    assert_eq!(w.vehicles().count(), 1);
    assert_eq!(w.conjured_moves_left(id), None);
    let error = w
        .vehicle_work(
            id,
            VehicleWork::Remove(0),
            &Default::default(),
            &Default::default(),
        )
        .unwrap_err();
    assert!(error.to_string().contains("conjured"), "{error}");
}

/// `translocate` goes only to a gate that the survivor registered. A plain
/// cast and a cast at an unknown gate change nothing.
#[test]
fn translocate_takes_only_a_registered_gate() {
    let mut w = current();
    let zone = w.active_zone().to_owned();
    let gate = TranslocatorLocation {
        zone,
        position: GATE,
    };
    let before = saved(&w);
    assert!(w.cast_spell("test_gate", HOME).is_err());
    assert!(w.cast_translocation("test_gate", &gate).is_err());
    assert_eq!(saved(&w), before);
    w.register_translocator(GATE, "home").unwrap();
    w.cast_translocation("test_gate", &gate).unwrap();
    assert_eq!(w.player(), GATE);
    let copy = resume(&saved(&w)).unwrap();
    assert_eq!(copy.player(), GATE);
}
