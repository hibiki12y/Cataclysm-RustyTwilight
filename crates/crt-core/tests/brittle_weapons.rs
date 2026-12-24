//! Brittle weapons (glass / `SHATTERS`) shatter by strength and volume with
//! noise, spilled contents, and cuts to wielder and target; `HURT_WHEN_WIELDED`
//! items cut the wielding hand(s) with 2/3 chance. All rolls come from a
//! separate deterministic stream so existing combat replays stay unchanged.

use crt_core::{
    Action, BodyPart, Calendar, Catalog, Direction, MapSpec, Outcome, Point, Survivor, Wave,
    WeaponWear, World,
};
use serde_json::json;
use std::path::Path;
use std::sync::OnceLock;

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let rows = json!([
            {"type": "terrain", "id": "t_floor", "name": "floor", "symbol": ".", "move_cost": 2,
                "flags": ["TRANSPARENT"]},
            {"type": "MONSTER", "id": "bag", "name": "punching bag", "hp": 500, "speed": 100,
                "dodge": 0, "melee_dice": 0, "aggression": -5, "morale": 100,
                "flags": ["SEES", "IMMOBILE"]},
            {"type": "item", "id": "pebble", "type": "GENERIC", "name": "pebble",
                "volume": "50 ml", "weight": "50 g", "price": 1},
            {"type": "GENERIC", "id": "glass_jug", "name": "glass jug",
                "material": ["glass"], "volume": "1000 ml", "weight": "500 g",
                "container_data": {"contains": "500 ml"}, "rigid": true,
                "bashing": 4, "cutting": 0, "to_hit": 5, "price": 10},
            {"type": "item", "id": "ceramic_vase", "type": "GENERIC", "name": "ceramic vase",
                "material": ["clay"], "volume": "1000 ml", "weight": "500 g",
                "bashing": 4, "cutting": 0, "to_hit": 5, "price": 10,
                "flags": ["SHATTERS"]},
            {"type": "item", "id": "sharp_1h", "type": "GENERIC", "name": "sharp shard",
                "material": ["steel"], "volume": "250 ml", "weight": "250 g",
                "bashing": 1, "cutting": 6, "to_hit": 5, "price": 10,
                "flags": ["HURT_WHEN_WIELDED"]},
            {"type": "item", "id": "sharp_2h", "type": "GENERIC", "name": "saw ring",
                "material": ["steel"], "volume": "1500 ml", "weight": "1000 g",
                "bashing": 1, "cutting": 8, "to_hit": 5, "price": 10,
                "flags": ["HURT_WHEN_WIELDED", "ALWAYS_TWOHAND"]},
            {"type": "item", "id": "iron_pipe", "type": "GENERIC", "name": "iron pipe",
                "material": ["steel"], "volume": "1000 ml", "weight": "1000 g",
                "bashing": 10, "cutting": 0, "to_hit": 5, "price": 10},
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    })
}

fn setup(wave: Option<Wave>, seed: u64, weapon: &str, strength: u8) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["....."], "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), at(1, 0)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    let mut survivor = Survivor::new(data());
    survivor.strength = strength;
    survivor.dexterity = 14;
    survivor.melee = 6;
    w.set_survivor(survivor).unwrap();
    w.seed_combat(seed);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
    w.set_weapon_wear(WeaponWear::Off);
    w.spawn_monster(at(2, 0), "bag").unwrap();
    let item = data().item_kind(weapon).unwrap();
    let id = w.give_starting_item(item).unwrap();
    w.wield_starting_item(id).unwrap();
    w
}

/// Glass and `SHATTERS` weapons break with probability rising with strength,
/// emit volume-70 noise, destroy the weapon, cut the wielding arm, and deal
/// extra cut damage to the target.
#[test]
fn glass_and_shatters_weapons_break_with_noise_and_cuts() {
    for weapon in ["glass_jug", "ceramic_vase"] {
        let mut broke = 0;
        let mut heard = false;
        for seed in 0..80 {
            let mut w = setup(Some(Wave::CURRENT), seed, weapon, 10);
            let before_hp = w.monsters()[0].hp;
            let outcome = w.apply(Action::Step(Direction::East));
            assert_eq!(outcome, Outcome::Hit);
            if w.weapon().is_none() {
                broke += 1;
                assert_eq!(w.last_weapon_wear().map(|e| e.destroyed), Some(true));
                if w.sound_at(at(1, 0)) >= 70 {
                    heard = true;
                }
                assert!(w.monsters()[0].hp < before_hp);
            }
        }
        assert!(broke > 0, "{weapon} should shatter at least once");
        assert!(heard, "{weapon} shatter should emit noise");
    }
}

/// A shattering weapon spills its contained item onto the survivor's square
/// before the weapon is consumed.
#[test]
fn shattering_container_spills_contents_on_ground() {
    let pebble = data().item_kind("pebble").unwrap();
    let jug = data().item_kind("glass_jug").unwrap();
    let mut spilled = false;
    for seed in 0..80 {
        let mut w = setup(Some(Wave::CURRENT), seed, "glass_jug", 10);
        let jug_id = w.weapon_instance().unwrap();
        let pebble_id = w.give_starting_item(pebble).unwrap();
        w.put_in(pebble_id, jug_id).unwrap();
        assert_eq!(w.weapon(), Some(jug));
        w.apply(Action::Step(Direction::East));
        if w.weapon().is_none() {
            assert!(
                w.instances()
                    .any(|it| it.kind == pebble && it.position == Some(at(1, 0))),
                "pebble should spill onto survivor's square"
            );
            spilled = true;
            break;
        }
    }
    assert!(spilled, "glass jug should shatter and spill contents");
}

/// `HURT_WHEN_WIELDED` cuts the right hand (~2/3 chance) for 1H weapons and
/// both hands for 2H weapons.
#[test]
fn hurt_when_wielded_cuts_right_hand_or_both_for_two_handed() {
    let mut cuts_1h = 0;
    for seed in 0..90 {
        let mut w = setup(Some(Wave::CURRENT), seed, "sharp_1h", 8);
        let arm_l_before = w.injuries().unwrap().part(BodyPart::ArmL).hp;
        let arm_r_before = w.injuries().unwrap().part(BodyPart::ArmR).hp;
        w.apply(Action::Step(Direction::East));
        let injuries = w.injuries().unwrap();
        if injuries.part(BodyPart::ArmR).hp < arm_r_before {
            cuts_1h += 1;
            assert_eq!(arm_r_before - injuries.part(BodyPart::ArmR).hp, 6);
            assert_eq!(injuries.part(BodyPart::ArmL).hp, arm_l_before);
        }
    }
    assert!((40..=80).contains(&cuts_1h), "1H cuts: {cuts_1h}/90");

    let mut cuts_2h = 0;
    for seed in 0..90 {
        let mut w = setup(Some(Wave::CURRENT), seed, "sharp_2h", 8);
        let arm_l_before = w.injuries().unwrap().part(BodyPart::ArmL).hp;
        let arm_r_before = w.injuries().unwrap().part(BodyPart::ArmR).hp;
        w.apply(Action::Step(Direction::East));
        let injuries = w.injuries().unwrap();
        if injuries.part(BodyPart::ArmR).hp < arm_r_before {
            cuts_2h += 1;
            assert_eq!(arm_r_before - injuries.part(BodyPart::ArmR).hp, 8);
            assert_eq!(arm_l_before - injuries.part(BodyPart::ArmL).hp, 8);
        }
    }
    assert!((40..=80).contains(&cuts_2h), "2H cuts: {cuts_2h}/90");
}

/// Core `data/json` defines exactly 5 `HURT_WHEN_WIELDED` items.
#[test]
fn core_catalog_has_five_hurt_when_wielded_items() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let full = Catalog::load(&root).unwrap();
    let mut ids: Vec<_> = full
        .item_definitions()
        .filter(|def| def.flags.contains("HURT_WHEN_WIELDED"))
        .map(|def| def.id.as_str())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids.len(), 5, "{ids:?}");
}

/// Earlier waves never shatter glass or cut wielding hands, and non-brittle
/// weapons produce identical combat state across waves.
#[test]
fn earlier_waves_do_not_trigger_brittle_effects() {
    let old_wave = Wave::of_release("0.209.0").unwrap();
    for seed in 0..20 {
        let mut w = setup(Some(old_wave), seed, "glass_jug", 20);
        w.apply(Action::Step(Direction::East));
        assert!(w.weapon().is_some(), "seed {seed} should not shatter");
        assert!(w.last_weapon_wear().is_none());

        let mut h = setup(Some(old_wave), seed, "sharp_2h", 8);
        let arm_r = h.injuries().unwrap().part(BodyPart::ArmR).hp;
        h.apply(Action::Step(Direction::East));
        assert_eq!(h.injuries().unwrap().part(BodyPart::ArmR).hp, arm_r);
    }

    // Separate RNG stream: non-brittle iron pipe snapshot matches exactly.
    let mut cur = setup(Some(Wave::CURRENT), 42, "iron_pipe", 10);
    let mut old = setup(Some(old_wave), 42, "iron_pipe", 10);
    cur.apply(Action::Step(Direction::East));
    old.apply(Action::Step(Direction::East));
    assert_eq!(cur.monsters()[0].hp, old.monsters()[0].hp);
    assert_eq!(
        serde_json::to_value(cur.snapshot().unwrap()).unwrap()["streams"],
        serde_json::to_value(old.snapshot().unwrap()).unwrap()["streams"]
    );
}
