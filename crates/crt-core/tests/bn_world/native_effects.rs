//! Effects without behaviour that a BN save brings. The rows and the times
//! are those of the capture `rusty_twilight_survivor_effects`.
use crt_core::{BnSave, MapSpec, Point, World};
use serde_json::{json, Value};

use super::{data, rewind};

const SECOND: u32 = 100;
const KEPT: &str = "Some effects are kept without their behaviour.";
const OMITTED: &str = "Unsupported temporary effects were omitted.";

fn row(id: &str, part: u8, name: &str, duration: u32, intensity: u16) -> (String, Value) {
    let key = part.to_string();
    let mut body = serde_json::Map::new();
    body.insert(
        key,
        json!({"eff_type": id, "duration": duration, "bp": name, "intensity": intensity,
            "start_turn": 43200}),
    );
    (id.into(), body.into())
}

/// The effects of the survivor right after BN added them.
fn captured() -> Value {
    let rows = [
        row("took_flumed", 12, "num_bp", 600, 1),
        row("took_prozac", 12, "num_bp", 60, 1),
        row("attention", 12, "num_bp", 3600, 3),
        row("disinfected", 0, "torso", 3600, 1),
        row("lying_down", 12, "num_bp", 1, 1),
        row("dermatik", 0, "torso", 1, 1),
        row("sleep_deprived", 12, "num_bp", 960, 3),
        row("hallu", 12, "num_bp", 30, 1),
        row("grabbed", 4, "arm_l", 40, 2),
        row("beartrap", 8, "leg_l", 1, 1),
    ];
    let effects: serde_json::Map<String, Value> = rows.into_iter().collect();
    json!({"turn": 43200, "player": {"name": "Dormant", "str_max": 8, "dex_max": 8,
        "int_max": 8, "per_max": 8, "stamina": 8000, "effects": effects}})
}

fn parsed() -> BnSave {
    BnSave::parse(&format!("# version 30\n{}", captured()), data()).unwrap()
}

fn start(save: &BnSave) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    let mut world = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    world.seed_combat(42);
    world.import_bn_save(save).unwrap();
    world
}

/// Id, part, intensity and the seconds left; permanent effects have none.
fn listed(world: &World<'_>) -> Vec<(String, String, u16, Option<u32>)> {
    world
        .dormant_effects()
        .map(|e| {
            (
                e.id.to_owned(),
                e.part.to_owned(),
                e.intensity,
                e.remaining_seconds,
            )
        })
        .collect()
}

fn entry(
    id: &str,
    part: &str,
    intensity: u16,
    left: Option<u32>,
) -> (String, String, u16, Option<u32>) {
    (id.into(), part.into(), intensity, left)
}

/// Import the captured rows. CRT has no behaviour for these, so each one must
/// show its id, part, level and time. Prozac is missing, because the mood
/// ledger already plays it.
#[test]
fn effects_without_behaviour_keep_their_four_values() {
    let save = parsed();
    assert!(save.warnings().contains(KEPT));
    assert!(!save.warnings().contains(OMITTED));
    let world = start(&save);
    assert_eq!(
        listed(&world),
        [
            entry("attention", "num_bp", 3, Some(3600)),
            entry("beartrap", "leg_l", 1, None),
            entry("dermatik", "torso", 1, None),
            entry("disinfected", "torso", 1, Some(3600)),
            entry("grabbed", "arm_l", 2, Some(40)),
            entry("hallu", "num_bp", 1, Some(30)),
            entry("lying_down", "num_bp", 1, Some(1)),
            entry("sleep_deprived", "num_bp", 3, None),
            entry("took_flumed", "num_bp", 1, Some(600)),
        ]
    );
    let names: Vec<_> = world.dormant_effects().map(|e| e.name).collect();
    assert_eq!(names[1], Some("Stuck in beartrap"));
    assert_eq!(names[4], Some("Grabbed"));
}

/// BN removes an effect of N turns on turn N + 1: lying_down after 2 turns,
/// hallu after 31, grabbed after 41. Wait those times and compare with the
/// BN saves after 10 and 100 turns. Permanent effects stay.
#[test]
fn time_ends_them_as_bn_does_and_permanent_ones_stay() {
    let save = parsed();
    let mut world = start(&save);
    let mut passed = 0;
    let mut pass_to = |world: &mut World<'static>, second: u32| {
        world.advance_time((second - passed) * SECOND).unwrap();
        passed = second;
        listed(world)
    };
    let has = |list: &[(String, String, u16, Option<u32>)], id: &str| {
        list.iter().find(|e| e.0 == id).map(|e| e.3)
    };
    let one = pass_to(&mut world, 1);
    assert_eq!(has(&one, "lying_down"), Some(Some(0)));
    assert_eq!(has(&pass_to(&mut world, 2), "lying_down"), None);
    let ten = pass_to(&mut world, 10);
    assert_eq!(has(&ten, "hallu"), Some(Some(20)));
    assert_eq!(has(&ten, "grabbed"), Some(Some(30)));
    assert_eq!(has(&ten, "took_flumed"), Some(Some(590)));
    assert_eq!(has(&ten, "disinfected"), Some(Some(3590)));
    assert_eq!(has(&pass_to(&mut world, 30), "hallu"), Some(Some(0)));
    assert_eq!(has(&pass_to(&mut world, 31), "hallu"), None);
    assert_eq!(has(&pass_to(&mut world, 41), "grabbed"), None);
    let late = pass_to(&mut world, 100);
    assert_eq!(
        late,
        [
            entry("attention", "num_bp", 3, Some(3500)),
            entry("beartrap", "leg_l", 1, None),
            entry("dermatik", "torso", 1, None),
            entry("disinfected", "torso", 1, Some(3500)),
            entry("sleep_deprived", "num_bp", 3, None),
            entry("took_flumed", "num_bp", 1, Some(500)),
        ]
    );
}

/// Save halfway, load into a second import and go on. The list and the save
/// must be the same as without the break, and the import itself must survive
/// being written to the checkpoint.
#[test]
fn a_save_and_resume_in_the_middle_changes_nothing() {
    let save = parsed();
    let mut straight = start(&save);
    straight.advance_time(20 * SECOND).unwrap();
    let stored = serde_json::to_vec(&straight.snapshot().unwrap()).unwrap();
    let again: BnSave = serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap();
    let mut resumed = start(&again);
    resumed
        .restore_snapshot(
            &serde_json::from_slice(&stored).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(listed(&resumed), listed(&straight));
    straight.advance_time(20 * SECOND).unwrap();
    resumed.advance_time(20 * SECOND).unwrap();
    assert_eq!(listed(&resumed), listed(&straight));
    assert_eq!(
        serde_json::to_vec(&resumed.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&straight.snapshot().unwrap()).unwrap()
    );
}

/// An import of 0.209.0 has no list. It loads and lists nothing. The same list
/// under the old rules, or a list that no import writes, is refused.
#[test]
fn earlier_imports_have_no_list_and_damaged_ones_are_refused() {
    let current = serde_json::to_value(parsed()).unwrap();
    assert!(current["actors"]["dormant"].is_array());
    let mut old = current.clone();
    rewind(&mut old, "0.209.0");
    let refused = |raw: Value| {
        serde_json::from_value::<BnSave>(raw).map_or(true, |save| {
            let spec: MapSpec =
                serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
            let mut world = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
            world.import_bn_save(&save).is_err()
        })
    };
    assert!(old["actors"].get("dormant").is_none());
    let mut forged = old.clone();
    forged["actors"]["dormant"] = current["actors"]["dormant"].clone();
    assert!(refused(forged));
    let save: BnSave = serde_json::from_value(old).unwrap();
    let mut world = start(&save);
    assert!(listed(&world).is_empty());
    world.advance_time(10 * SECOND).unwrap();
    assert!(listed(&world).is_empty());
    let mut swapped = current.clone();
    swapped["actors"]["dormant"]
        .as_array_mut()
        .unwrap()
        .swap(0, 1);
    assert!(refused(swapped));
    let mut twice = current;
    let first = twice["actors"]["dormant"][0].clone();
    twice["actors"]["dormant"]
        .as_array_mut()
        .unwrap()
        .insert(0, first);
    assert!(refused(twice));
}
