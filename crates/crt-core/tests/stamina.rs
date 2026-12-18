//! Player attack timing and stamina across paid actions.

use crt_core::{
    Action::{Bandage, Reach, Step, ToggleGear, Wait},
    Catalog,
    Direction::{East, North, NorthWest, SouthEast},
    Item::{Flail, Jacket, Kevlar},
    MapSpec, Outcome, Point, StaminaRules, Survivor, World, ZombieStats,
};
use serde_json::{json, Value};

const GUARD: ZombieStats = ZombieStats {
    hp: 80,
    speed: 100,
    vision_night: 4,
    melee_dice: 1,
    melee_dice_sides: 1,
    attack_cost: 100,
};

fn catalog(extra: Vec<Value>) -> anyhow::Result<Catalog> {
    let mut records = vec![
        json!({"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":"TRANSPARENT"}),
        json!({"type":"GENERIC","id":"2h_flail_wood","weight":"1600 g","volume":"1850 ml",
               "bashing":30,"flags":"REACH_ATTACK"}),
        json!({"type":"ARMOR","id":"jacket_leather","covers":["torso","arms"],"coverage":90,
               "material_thickness":3,"encumbrance":15}),
        json!({"type":"ARMOR","id":"kevlar","covers":"torso","coverage":85,
               "material_thickness":6,"encumbrance":10}),
    ];
    records.extend(extra);
    Catalog::from_json(&serde_json::to_string(&records)?)
}

fn world(data: &Catalog) -> World<'_> {
    let map: MapSpec = serde_json::from_value(json!({
        "rows":["....","...."],"fill_ter":"floor"
    }))
    .unwrap();
    World::new(map.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap()
}

fn stamina(w: &World<'_>) -> u32 {
    w.survivor().unwrap().stamina
}

fn option(name: &str, kind: &str, value: Value) -> Value {
    json!({"type":"EXTERNAL_OPTION","name":name,"stype":kind,"value":value})
}

/// Check each option independently so partial data keeps the omitted defaults.
#[test]
fn only_named_stamina_options_override_defaults() {
    let data = catalog(vec![
        option("PLAYER_MAX_STAMINA", "int", json!(4321)),
        option("PLAYER_BASE_STAMINA_REGEN_RATE", "float", json!(9.0)),
        option("UNRELATED", "string", json!("ignored")),
    ])
    .unwrap();
    assert_eq!(
        data.stamina_rules(),
        StaminaRules {
            maximum: 4321,
            regen: 9,
            walk_burn: 15,
            min_move_cost: 20,
        }
    );
    let survivor = Survivor::new(&data);
    assert_eq!(
        survivor,
        Survivor {
            strength: 8,
            dexterity: 8,
            melee: 0,
            stamina: 4321
        }
    );
    assert!(!survivor.is_winded(data.stamina_rules().maximum));
}

/// Reject ambiguous or unusable settings at load time, including a zero divisor.
#[test]
fn malformed_and_duplicate_stamina_options_name_the_setting() {
    for (name, kind) in [
        ("PLAYER_MAX_STAMINA", "int"),
        ("PLAYER_BASE_STAMINA_REGEN_RATE", "float"),
        ("PLAYER_BASE_STAMINA_BURN_RATE", "int"),
    ] {
        let valid = option(name, kind, json!(3));
        let error = catalog(vec![valid.clone(), valid]).unwrap_err();
        assert!(format!("{error:#}").contains(&format!("duplicate EXTERNAL_OPTION {name}")));
        for value in [
            json!(null),
            json!(0),
            json!(-1),
            json!(1.5),
            json!("3"),
            json!(4294967296_u64),
        ] {
            let error = catalog(vec![option(name, kind, value)]).unwrap_err();
            assert!(format!("{error:#}").contains(name), "{error:#}");
        }
        let error = catalog(vec![option(name, "string", json!(3))]).unwrap_err();
        assert!(format!("{error:#}").contains("stype"), "{error:#}");
    }
}

/// The move floor follows BN's clamp to one. Reject duplicate, malformed or
/// excessive values before any player action can trigger enemy processing.
#[test]
fn minimum_move_cost_is_a_bounded_integer() {
    let setting = |value| option("MIN_MOVE_COST", "int", value);
    for (value, expected) in [(-1, 1), (0, 1), (75, 75), (65535, 65535)] {
        let data = catalog(vec![setting(json!(value))]).unwrap();
        assert_eq!(data.stamina_rules().min_move_cost, expected);
    }
    for rows in [
        vec![setting(json!(1)), setting(json!(1))],
        vec![option("MIN_MOVE_COST", "float", json!(20))],
        vec![setting(json!(65536))],
        vec![setting(json!(1.5))],
        vec![setting(json!(null))],
    ] {
        let error = catalog(rows).unwrap_err();
        assert!(format!("{error:#}").contains("MIN_MOVE_COST"));
    }
}

/// Invalid and late edits must leave both a legacy world and a live survivor unchanged.
#[test]
fn profile_is_optional_and_validated_before_play() {
    let data = catalog(vec![]).unwrap();
    let mut w = world(&data);
    let fresh = Survivor::new(&data);
    for invalid in [
        Survivor {
            strength: 0,
            ..fresh
        },
        Survivor {
            strength: 21,
            ..fresh
        },
        Survivor {
            dexterity: 0,
            ..fresh
        },
        Survivor {
            dexterity: 21,
            ..fresh
        },
        Survivor { melee: 11, ..fresh },
        Survivor {
            stamina: 10_001,
            ..fresh
        },
    ] {
        assert!(w.set_survivor(invalid).is_err());
        assert_eq!(w.survivor(), None);
    }
    assert_eq!(
        (
            w.attack_cost(),
            w.attack_cost_for(Some(Flail)),
            w.stamina_cost()
        ),
        (100, 120, 0)
    );
    w.set_survivor(Survivor {
        stamina: 0,
        ..fresh
    })
    .unwrap();
    assert_eq!(w.apply(Wait), Outcome::Waited);
    assert!(w.set_survivor(fresh).is_err());
    assert_eq!(stamina(&w), 20);
}

/// The fatigue multiplier starts below a quarter and applies only to the base half.
/// Even the fastest trained survivor pays the BN movement and stamina floors.
#[test]
fn fatigue_and_skill_apply_to_different_parts_of_the_swing() {
    let data = catalog(vec![]).unwrap();
    let fresh = Survivor::new(&data);
    for (stamina, moves, winded) in [
        (10_000, 56, false),
        (2500, 56, false),
        (2499, 56, true),
        (1250, 72, true),
        (0, 88, true),
    ] {
        let s = Survivor { stamina, ..fresh };
        assert_eq!(s.is_winded(10_000), winded);
        assert_eq!(s.attack_cost(None, None, 10_000), moves);
        assert_eq!(s.stamina_cost(None, None), 50);
    }
    let trained = Survivor {
        strength: 20,
        dexterity: 20,
        melee: 10,
        ..fresh
    };
    assert_eq!(trained.attack_cost(None, None, 10_000), 25);
    assert_eq!(trained.stamina_cost(None, None), 50);
}

/// Only a heavy swing that could use one hand earns a speed bonus. Pin the exact
/// integer weight threshold and the flag override without changing base speed.
#[test]
fn two_handed_requirement_uses_strength_mass_and_flags() {
    for (weight, flags, cost) in [
        ("1016999 mg", json!([]), 90),
        ("1017000 mg", json!([]), 102),
        ("1016999 mg", json!(["ALWAYS_TWOHAND"]), 102),
    ] {
        let data = catalog(vec![
            json!({"type":"GENERIC","id":"bat","bashing":1,"flags":flags,
            "weight":weight,"volume":"1875 ml"}),
        ])
        .unwrap();
        let weak = Survivor {
            strength: 2,
            ..Survivor::new(&data)
        };
        let bat = data.weapon_stats(crt_core::Item::Bat).unwrap();
        assert_eq!(bat.attack_cost, 111);
        assert_eq!(weak.attack_cost(Some(bat), None, 10_000), cost);
    }
}

/// Two 56-move attacks cross one turn. Failed actions between them spend nothing
/// and the guard never gets a full turn before the killing blow.
#[test]
fn adjacent_hits_share_fractional_turns_and_failures_are_free() {
    let data = catalog(vec![]).unwrap();
    let mut w = world(&data);
    w.set_survivor(Survivor::new(&data)).unwrap();
    w.spawn_zombie(Point { x: 1, y: 0 }, GUARD).unwrap();
    assert_eq!(w.apply(Step(East)), Outcome::Hit);
    assert_eq!((w.elapsed_moves(), stamina(&w)), (56, 9950));
    for (action, outcome) in [
        (Step(North), Outcome::Blocked),
        (Bandage, Outcome::NoBandage),
        (Reach(East), Outcome::NoTarget),
        (ToggleGear(Flail), Outcome::MissingGear(Flail)),
    ] {
        assert_eq!(w.apply(action), outcome);
        assert_eq!((w.elapsed_moves(), stamina(&w)), (56, 9950));
    }
    assert_eq!(w.apply(Step(East)), Outcome::Killed);
    assert_eq!((w.elapsed_moves(), stamina(&w), w.hp()), (112, 9920, 100));
    assert_eq!(w.apply(Wait), Outcome::Waited);
    assert_eq!(stamina(&w), 9940);
}

/// A single point cannot pay for a full punch. A killing blow at zero stamina
/// still crosses one turn and earns recovery after the depleted charge.
#[test]
fn depletion_clamps_before_turn_recovery() {
    let data = catalog(vec![]).unwrap();
    let mut w = world(&data);
    w.set_survivor(Survivor {
        stamina: 1,
        ..Survivor::new(&data)
    })
    .unwrap();
    w.spawn_zombie(Point { x: 1, y: 0 }, GUARD).unwrap();
    assert_eq!(w.apply(Step(East)), Outcome::Hit);
    assert_eq!((w.elapsed_moves(), stamina(&w)), (87, 0));
    assert_eq!(w.apply(Step(East)), Outcome::Killed);
    assert_eq!((w.elapsed_moves(), stamina(&w)), (175, 20));
}

/// Preview the same flail with two armor choices. Torso encumbrance slows the
/// swing, arm encumbrance drains stamina, and actual reach attacks pay both.
#[test]
fn equipped_armor_changes_previews_and_reach_costs() {
    let data = catalog(vec![]).unwrap();
    let mut w = world(&data);
    w.set_survivor(Survivor::new(&data)).unwrap();
    for item in [Flail, Jacket, Kevlar] {
        w.place_item(Point { x: 1, y: 0 }, item, 1).unwrap();
    }
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    let preview = |w: &World<'_>| {
        (
            w.attack_cost_for(Some(Flail)),
            w.stamina_cost_for(Some(Flail)),
        )
    };
    assert_eq!(preview(&w), (99, 150));
    assert_eq!(w.apply(ToggleGear(Kevlar)), Outcome::Worn(Kevlar));
    assert_eq!(preview(&w), (108, 150));
    assert_eq!(w.apply(ToggleGear(Jacket)), Outcome::Worn(Jacket));
    assert_eq!(preview(&w), (112, 210));
    assert_eq!(w.apply(ToggleGear(Flail)), Outcome::Wielded(Flail));
    assert_eq!((w.attack_cost(), w.stamina_cost()), (112, 210));
    w.spawn_zombie(Point { x: 3, y: 0 }, GUARD).unwrap();
    assert_eq!(w.apply(Reach(North)), Outcome::NoTarget);
    assert_eq!((w.elapsed_moves(), stamina(&w)), (400, 10_000));
    assert_eq!(w.apply(Reach(East)), Outcome::Hit);
    assert_eq!((w.elapsed_moves(), stamina(&w)), (512, 9810));
    assert_eq!(w.apply(Reach(East)), Outcome::Killed);
    assert_eq!((w.elapsed_moves(), stamina(&w)), (624, 9620));
}

/// Walking uses the current stamina fraction and retains the diagonal remainder.
/// Character::run_cost turns 142 base moves into 141. The third step crosses two turns.
#[test]
fn walking_uses_catalog_rates_and_turn_boundaries() {
    let data = catalog(vec![
        option("PLAYER_MAX_STAMINA", "int", json!(400)),
        option("PLAYER_BASE_STAMINA_REGEN_RATE", "float", json!(7)),
        option("PLAYER_BASE_STAMINA_BURN_RATE", "int", json!(13)),
    ])
    .unwrap();
    let mut w = world(&data);
    w.set_survivor(Survivor {
        stamina: 200,
        ..Survivor::new(&data)
    })
    .unwrap();
    for (direction, elapsed, expected) in [
        (SouthEast, 141, 194),
        (NorthWest, 282, 188),
        (SouthEast, 423, 189),
    ] {
        assert_eq!(w.apply(Step(direction)), Outcome::Moved);
        assert_eq!((w.elapsed_moves(), stamina(&w)), (elapsed, expected));
    }
}

/// External preview callers can construct fields that game data rejects. Large
/// products and out-of-range skills must not wrap or panic before validation.
#[test]
fn arbitrary_preview_values_keep_costs_bounded() {
    let data = catalog(vec![]).unwrap();
    let fresh = Survivor::new(&data);
    let invalid = Survivor {
        melee: u8::MAX,
        ..fresh
    };
    assert!(invalid.validate(&data).is_err());
    assert_eq!(invalid.attack_cost(None, None, 0), 56);

    let mut heavy = data.weapon_stats(Flail).unwrap();
    heavy.attack_cost = u32::MAX;
    heavy.always_two_handed = true;
    let tired = Survivor {
        stamina: 0,
        ..fresh
    };
    assert_eq!(tired.attack_cost(Some(heavy), None, u32::MAX), u32::MAX);
}

/// Even the largest supported rates must recover only to the stamina cap.
/// A diagonal uses more than 100 moves and would overflow a u32 burn product.
#[test]
fn extreme_rates_saturate_before_being_stored() {
    let data = catalog(vec![
        option("PLAYER_MAX_STAMINA", "int", json!(u32::MAX)),
        option("PLAYER_BASE_STAMINA_REGEN_RATE", "float", json!(u32::MAX)),
        option("PLAYER_BASE_STAMINA_BURN_RATE", "int", json!(u32::MAX)),
    ])
    .unwrap();
    let mut w = world(&data);
    let fresh = Survivor::new(&data);
    assert_eq!(fresh.walk_cost(142, data.stamina_rules()), u32::MAX);
    w.set_survivor(fresh).unwrap();
    assert_eq!(w.apply(Step(SouthEast)), Outcome::Moved);
    assert_eq!(stamina(&w), u32::MAX);
    assert_eq!(w.apply(Wait), Outcome::Waited);
    assert_eq!(stamina(&w), u32::MAX);
}
