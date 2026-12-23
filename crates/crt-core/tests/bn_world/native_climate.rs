//! The temperature, wetness and frostbite of each body part of a BN survivor.
//! The values are those of the `set` save of the capture
//! `rusty_twilight_body_climate`, where BN gave every part its own numbers.
use crt_core::{BnSave, BodyTemperature, MapSpec, Point, ThermalPart, World};
use serde_json::{json, Value};

use super::{data, rewind};

const SECOND: u32 = 100;
/// The body parts in the order of BN.
const BN_PARTS: [&str; 12] = [
    "torso", "head", "eyes", "mouth", "arm_l", "arm_r", "hand_l", "hand_r", "leg_l", "leg_r",
    "foot_l", "foot_r",
];

/// Part `i` of BN has 1000 + 500 i for its temperature, 100 i for its
/// frostbite timer and 3 i of water.
fn captured() -> Value {
    let body: serde_json::Map<String, Value> = BN_PARTS
        .iter()
        .enumerate()
        .map(|(i, id)| {
            (
                (*id).into(),
                json!({"hp_cur": 84, "hp_max": 84, "temp_cur": 1000 + 500 * i,
                    "temp_conv": 900 + 500 * i, "frostbite_timer": 100 * i, "wetness": 3 * i}),
            )
        })
        .collect();
    json!({"turn": 43200, "player": {"name": "Climate", "str_max": 8, "dex_max": 8,
        "int_max": 8, "per_max": 8, "stamina": 8000, "body": body,
        "effects": {"frostbite_recovery": {"6": {"eff_type": "frostbite_recovery",
            "duration": 100, "bp": "hand_l", "intensity": 1, "start_turn": 43100}}}}})
}

fn parse(save: &Value) -> BnSave {
    BnSave::parse(&format!("# version 30\n{save}"), data()).unwrap()
}

/// A new campaign of the client: the weather, the import and then the body
/// temperature rules.
fn start(save: &BnSave) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    let mut world = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    world.seed_combat(42);
    world.enable_environment(save.calendar(), 7).unwrap();
    world.import_bn_save(save).unwrap();
    world.enable_thermoregulation().unwrap();
    world
}

fn parts(world: &World<'_>) -> [BodyTemperature; 11] {
    world.exposure().unwrap().parts.unwrap()
}

/// Part, temperature in centi-degrees, percent of wetness, frostbite timer
/// and whether a frostbitten part warms up.
type Row = (ThermalPart, i16, u8, u16, bool);

fn listed(world: &World<'_>) -> Vec<Row> {
    parts(world)
        .map(|p| {
            (
                p.part,
                p.centi_c,
                p.wetness,
                p.frostbite_timer,
                p.recovering,
            )
        })
        .to_vec()
}

/// Checks that the first state holds the values of BN. A unit of BN is 0.002
/// degrees above 27. Water counts against the drench capacity of the part:
/// 3 of the 7 of the head is 42 percent. Only the mouth, hands and feet keep
/// a frostbite timer, and the eyes have no temperature in CRT.
#[test]
fn every_part_starts_with_the_values_of_bn() {
    use ThermalPart::*;
    let world = start(&parse(&captured()));
    assert_eq!(
        listed(&world),
        [
            (Torso, 2900, 0, 0, false),
            (Head, 3000, 42, 0, false),
            (ArmL, 3300, 100, 0, false),
            (ArmR, 3400, 100, 0, false),
            (LegL, 3700, 100, 0, false),
            (LegR, 3800, 100, 0, false),
            (Mouth, 3200, 100, 300, false),
            (HandL, 3500, 100, 600, true),
            (HandR, 3600, 100, 700, false),
            (FootL, 3900, 100, 1000, false),
            (FootR, 4000, 100, 1100, false),
        ]
    );
    let exposure = world.exposure().unwrap();
    assert_eq!((exposure.body_temp_centi_c, exposure.wetness), (2900, 86));
}

/// The import may also come before the weather, or after the body temperature
/// rules. All three orders give the same parts.
#[test]
fn the_order_of_the_setup_does_not_matter() {
    let save = parse(&captured());
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    let fresh = || World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    let expected = listed(&start(&save));
    let mut early = fresh();
    early.import_bn_save(&save).unwrap();
    early.enable_environment(save.calendar(), 7).unwrap();
    early.enable_thermoregulation().unwrap();
    assert_eq!(listed(&early), expected);
    let mut late = fresh();
    late.enable_environment(save.calendar(), 7).unwrap();
    late.enable_thermoregulation().unwrap();
    late.import_bn_save(&save).unwrap();
    assert_eq!(listed(&late), expected);
}

/// Saves 30 seconds in, before the first minute, when temperature and
/// frostbite must still be those of the import. Loads into a second import,
/// plays past the minute in both and compares. A save that changed a value
/// before the first minute is refused.
#[test]
fn a_save_before_the_first_minute_loads_and_goes_on() {
    let save = parse(&captured());
    let mut straight = start(&save);
    straight.advance_time(30 * SECOND).unwrap();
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
    straight.advance_time(90 * SECOND).unwrap();
    resumed.advance_time(90 * SECOND).unwrap();
    assert_ne!(listed(&straight), listed(&start(&save)));
    assert_eq!(
        serde_json::to_vec(&resumed.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&straight.snapshot().unwrap()).unwrap()
    );

    let mut changed: Value = serde_json::from_slice(&stored).unwrap();
    let timer = find(&mut changed, "frostbite_timer").expect("a timer");
    *timer = json!(1);
    let changed = serde_json::from_value(changed).unwrap();
    assert!(start(&save)
        .restore_snapshot(&changed, |_| unreachable!())
        .is_err());
}

/// The first field of this name that is not zero.
fn find<'a>(value: &'a mut Value, key: &str) -> Option<&'a mut Value> {
    match value {
        Value::Object(fields) => fields.iter_mut().find_map(|(name, value)| {
            if name == key && value.as_u64() != Some(0) {
                Some(value)
            } else {
                find(value, key)
            }
        }),
        Value::Array(rows) => rows.iter_mut().find_map(|row| find(row, key)),
        _ => None,
    }
}

/// A save with no body values, or with the normal ones, starts at 37 degrees,
/// dry and without frostbite, and the import keeps no record for it.
#[test]
fn a_save_without_values_starts_with_the_defaults() {
    for body in [
        json!({}),
        json!({"torso": {"hp_cur": 84, "hp_max": 84, "temp_cur": 5000, "wetness": 0}}),
    ] {
        let mut save = captured();
        save["player"]["effects"] = json!({});
        save["player"]["body"] = json!(BN_PARTS
            .iter()
            .map(|id| {
                let mut row = json!({"hp_cur": 84, "hp_max": 84});
                if let Some(more) = body.get(id) {
                    row = more.clone();
                }
                ((*id).to_owned(), row)
            })
            .collect::<serde_json::Map<_, _>>());
        let save = parse(&save);
        assert!(serde_json::to_value(&save)
            .unwrap()
            .get("climate")
            .is_none());
        assert!(parts(&start(&save))
            .iter()
            .all(|p| (p.centi_c, p.wetness, p.frostbite_timer) == (3700, 0, 0)));
    }
}

/// An import that 0.209.0 wrote has no body parts and starts as before. The
/// same parts under those rules, or parts that no import writes, are refused.
#[test]
fn an_earlier_import_keeps_its_start() {
    let stored = serde_json::to_value(parse(&captured())).unwrap();
    let load = |value: &Value| -> anyhow::Result<BnSave> {
        let save: BnSave = serde_json::from_value(value.clone())?;
        save.validate()?;
        Ok(save)
    };
    load(&stored).unwrap();
    let mut old = stored.clone();
    rewind(&mut old, "0.209.0");
    assert!(load(&old).is_err());
    old.as_object_mut().unwrap().remove("climate");
    assert!(parts(&start(&load(&old).unwrap())).iter().all(|p| (
        p.centi_c,
        p.wetness,
        p.frostbite_timer
    ) == (3700, 0, 0)));
    for (field, value) in [
        ("centi_c", json!(1000)),
        ("wetness", json!(101)),
        ("frostbite_timer", json!(1)),
        ("part", json!("head")),
    ] {
        let mut changed = stored.clone();
        changed["climate"][0][field] = value;
        assert!(load(&changed).is_err(), "{field}");
    }
}
