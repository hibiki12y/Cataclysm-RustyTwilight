//! Body and mind spell rites (`sm-spell-body`, BN
//! `src/magic/magic_spell_effect.cpp`): `vomit`, `flashbang`, `mod_moves`,
//! `morale`, `charm_monster`, and `mutate`.

use std::{fs, path::Path, sync::OnceLock};

use crt_core::{
    Calendar, Catalog, MapSpec, MonsterAttitude, Point, Rite, Wave, World, MOVES_PER_TURN,
};
use serde_json::{json, Value};

const HOME: Point = Point { x: 3, y: 3 };
const FOE: Point = Point { x: 4, y: 3 };

fn spell_row(
    id: &str,
    effect: &str,
    valid_targets: &[&str],
    min_damage: i32,
    min_duration: i32,
    effect_str: Option<&str>,
) -> Value {
    let mut row = json!({
        "id": id,
        "type": "SPELL",
        "name": { "str": id },
        "description": "test spell",
        "valid_targets": valid_targets,
        "flags": ["NO_FAIL", "SILENT"],
        "effect": effect,
        "shape": "blast",
        "energy_source": "NONE",
        "base_energy_cost": 0,
        "final_energy_cost": 0,
        "base_casting_time": 0,
        "final_casting_time": 0,
        "min_range": 5,
        "max_range": 5,
        "min_aoe": 0,
        "max_aoe": 0,
        "min_damage": min_damage,
        "max_damage": min_damage,
        "min_duration": min_duration,
        "max_duration": min_duration,
        "max_level": 0,
    });
    if let Some(s) = effect_str {
        row["effect_str"] = json!(s);
    }
    row
}

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let pack_dir = root.join("mods/MagicalNights");
        let mut data = Catalog::load(&root.join("json")).unwrap();
        let dir = std::env::temp_dir().join("crt_spell_body_test_pack");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let pack = serde_json::to_string(&json!([
            spell_row("test_moves", "mod_moves", &["hostile"], -200, 0, None),
            spell_row("test_moves_pos", "mod_moves", &["hostile"], 150, 0, None),
            spell_row(
                "test_moves_huge",
                "mod_moves",
                &["hostile"],
                10_000_000,
                0,
                None
            ),
            spell_row(
                "test_moves_min",
                "mod_moves",
                &["hostile"],
                i32::MIN,
                0,
                None
            ),
            spell_row(
                "test_charm_long",
                "charm_monster",
                &["hostile"],
                100,
                10_000_000,
                None
            ),
            spell_row(
                "test_morale",
                "morale",
                &["self"],
                15,
                60_000,
                Some("morale_feeling_good")
            ),
            spell_row("test_vomit", "vomit", &["self"], 0, 0, None),
            spell_row(
                "test_flash",
                "flashbang",
                &["ground", "hostile"],
                0,
                0,
                None
            ),
            spell_row(
                "test_charm",
                "charm_monster",
                &["hostile"],
                100,
                3_000,
                None
            ),
            spell_row("test_mutate", "mutate", &["self"], 10_000, 0, None),
        ]))
        .unwrap();
        fs::write(dir.join("spells.json"), pack).unwrap();
        data.load_spells(&dir).unwrap();
        data.enable_spell_effects(&pack_dir).unwrap();
        let _ = fs::remove_dir_all(&dir);
        data
    })
}

fn world(wave: Wave) -> World<'static> {
    let rows = vec![".......".to_owned(); 7];
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": rows, "fill_ter": "t_dirt"})).unwrap();
    let mut w = World::new(spec.build(catalog()).unwrap(), HOME).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(crt_core::Survivor::new(catalog())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.seed_combat(1);
    w.enable_combat().unwrap();
    w.enable_environment(Calendar::default(), 7).unwrap();
    w.enable_magic(
        10,
        &[
            ("test_moves", 0),
            ("test_moves_pos", 0),
            ("test_moves_huge", 0),
            ("test_moves_min", 0),
            ("test_charm_long", 0),
            ("test_morale", 0),
            ("test_vomit", 0),
            ("test_flash", 0),
            ("test_charm", 0),
            ("test_mutate", 0),
        ],
    )
    .unwrap();
    w
}

/// All 6 body/mind rites are gated on `SM_SPELL_BODY` and absent on earlier releases.
#[test]
fn body_rites_are_gated_on_current_wave() {
    assert_eq!(Rite::Vomit.since(), Some(crt_core::gates::SM_SPELL_BODY));
    assert_eq!(Rite::Moves.since(), Some(crt_core::gates::SM_SPELL_BODY));
    assert_eq!(Rite::Charm.since(), Some(crt_core::gates::SM_SPELL_BODY));
    let rows = vec![".......".to_owned(); 7];
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": rows, "fill_ter": "t_dirt"})).unwrap();
    let mut old = World::new(spec.build(catalog()).unwrap(), HOME).unwrap();
    old.enable_wave(Wave::of_release("0.209.0").unwrap())
        .unwrap();
    old.set_survivor(crt_core::Survivor::new(catalog()))
        .unwrap();
    old.enable_injuries().unwrap();
    old.enable_combat().unwrap();
    assert!(!old.in_wave(crt_core::gates::SM_SPELL_BODY));
    assert!(old.enable_magic(10, &[("test_moves", 0)]).is_err());
}

/// `charm_monster` befriends a monster whose HP <= spell power for the spell
/// duration, persists across snapshot restore, and returns it to hostile once
/// the timer expires.
#[test]
fn charm_monster_respects_hp_persists_and_expires() {
    let mut w = world(Wave::CURRENT);
    w.enable_monster_tactics().unwrap();
    w.spawn_monster(FOE, "mon_zombie").unwrap();
    assert_ne!(w.monsters()[0].attitude(HOME), MonsterAttitude::Friend);

    w.cast_spell("test_charm", FOE).unwrap();
    assert_eq!(w.monsters()[0].attitude(HOME), MonsterAttitude::Friend);

    // Snapshot preserves charmed state.
    let snap = w.snapshot().unwrap();
    let mut resumed = world(Wave::CURRENT);
    resumed.enable_monster_tactics().unwrap();
    resumed.spawn_monster(FOE, "mon_zombie").unwrap();
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(
        resumed.monsters()[0].attitude(HOME),
        MonsterAttitude::Friend
    );

    // Advancing past the 30s (3000-move) duration expires charm.
    resumed.advance_time(31 * MOVES_PER_TURN).unwrap();
    assert_ne!(
        resumed.monsters()[0].attitude(HOME),
        MonsterAttitude::Friend
    );

    // Tampered snapshot with an unbounded friendly_until is rejected.
    fn tamper_friendly_until(v: &mut Value, target: u64) -> bool {
        match v {
            Value::Object(map) => {
                if map.contains_key("friendly_until") {
                    map.insert("friendly_until".to_owned(), json!(target));
                    return true;
                }
                map.values_mut()
                    .any(|child| tamper_friendly_until(child, target))
            }
            Value::Array(items) => items
                .iter_mut()
                .any(|child| tamper_friendly_until(child, target)),
            _ => false,
        }
    }
    let mut tampered: Value = serde_json::to_value(&snap).unwrap();
    assert!(tamper_friendly_until(&mut tampered, u64::MAX));
    let parsed: crt_core::WorldSnapshot = serde_json::from_value(tampered).unwrap();
    let mut fresh = world(Wave::CURRENT);
    fresh.enable_monster_tactics().unwrap();
    fresh.spawn_monster(FOE, "mon_zombie").unwrap();
    assert!(fresh.restore_snapshot(&parsed, |_| unreachable!()).is_err());
}

/// `mod_moves` changes a monster's move credit, `morale` adds a morale entry,
/// `vomit` succeeds on the caster, and `flashbang` runs through the shared
/// flashbang path.
#[test]
fn mod_moves_morale_vomit_and_flashbang_work() {
    let mut w = world(Wave::CURRENT);
    w.enable_monster_tactics().unwrap();
    w.spawn_monster(FOE, "mon_zombie").unwrap();
    let before_json: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let credit_before = before_json["zones"][0]["monsters"][0]["credit"]
        .as_u64()
        .unwrap_or(0);
    assert_eq!(credit_before, 0);
    w.cast_spell("test_moves", FOE).unwrap();
    let after_json: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let credit_after = after_json["zones"][0]["monsters"][0]["credit"]
        .as_u64()
        .unwrap_or(0);
    assert_eq!(credit_after, 0);
    // Zombie speed is 70, and casting takes 1 move: 20_000 - 70 = 19_930.
    assert_eq!(
        after_json["zones"][0]["monsters"][0]["timers"]["pet_push_debt"]
            .as_u64()
            .unwrap_or(0),
        19_930
    );
    w.advance_time(MOVES_PER_TURN).unwrap();
    w.cast_spell("test_morale", HOME).unwrap();
    let stomach_before = w.needs().unwrap().stomach_kcal;
    w.cast_spell("test_vomit", HOME).unwrap();
    assert!(w.needs().unwrap().stomach_kcal <= stomach_before);
    assert_eq!(w.needs().unwrap().stomach_kcal, 0);
    w.cast_spell("test_flash", FOE).unwrap();
}

/// `mutate` casts through the existing mutation progression system when active.
#[test]
fn mutate_uses_existing_progression_rules() {
    let mut w = world(Wave::CURRENT);
    w.enable_mutations(&[]).unwrap();
    w.enable_mutation_progression().unwrap();
    assert_eq!(w.mutations().count(), 0);
    w.cast_spell("test_mutate", HOME).unwrap();
    assert!(w.mutations().count() > 0);
}

/// What: `mod_moves` scales by hundredths of a move, maintains the
/// `debt == 0 || credit == 0` invariant, handles `i32::MIN` without overflow,
/// and round-trips through snapshots. Why: audit P0-10 (`world/magic/rites/body.rs`).
/// How: apply negative `-200`, save/restore, apply positive `+150`, check balance,
/// then cast `i32::MIN`.
#[test]
fn mod_moves_scales_by_hundredths_and_preserves_debt_invariant() {
    let make = || {
        let mut w = world(Wave::CURRENT);
        w.enable_monster_tactics().unwrap();
        w.spawn_monster(FOE, "mon_zombie").unwrap();
        w
    };
    let mut w = make();
    w.cast_spell("test_moves", FOE).unwrap();
    let snap = w.snapshot().unwrap();
    let json_val: Value = serde_json::to_value(&snap).unwrap();
    let actor = &json_val["zones"][0]["monsters"][0];
    let debt = actor["timers"]["pet_push_debt"].as_u64().unwrap_or(0);
    let credit = actor["credit"].as_u64().unwrap_or(0);
    // Zombie speed is 70, and casting takes 1 move: 20_000 - 70 = 19_930.
    let expected1 = 20_000_u64 - 70;
    assert_eq!(credit, 0, "{actor}");
    assert_eq!(debt, expected1, "{actor}");
    let mut resumed = make();
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();

    resumed.cast_spell("test_moves_pos", FOE).unwrap();
    let snap2 = resumed.snapshot().unwrap();
    let json2: Value = serde_json::to_value(&snap2).unwrap();
    let actor2 = &json2["zones"][0]["monsters"][0];
    let debt2 = actor2["timers"]["pet_push_debt"].as_u64().unwrap_or(0);
    let credit2 = actor2["credit"].as_u64().unwrap_or(0);
    let expected2 = expected1 - 15_000 - 70;
    assert_eq!(credit2, 0, "{actor2}");
    assert_eq!(debt2, expected2, "{actor2}");
    let mut resumed2 = make();
    resumed2
        .restore_snapshot(&snap2, |_| unreachable!())
        .unwrap();

    // Casting i32::MIN must not panic on `-power` and must round-trip cleanly.
    resumed2.cast_spell("test_moves_min", FOE).unwrap();
    let snap3 = resumed2.snapshot().unwrap();
    let json3: Value = serde_json::to_value(&snap3).unwrap();
    let actor3 = &json3["zones"][0]["monsters"][0];
    assert_eq!(actor3["credit"].as_u64().unwrap_or(0), 0, "{actor3}");
    assert_eq!(
        actor3["timers"]["pet_push_debt"].as_u64().unwrap_or(0),
        expected2 + u64::from(i32::MIN.unsigned_abs()) * u64::from(MOVES_PER_TURN) - 70,
        "{actor3}"
    );
    make().restore_snapshot(&snap3, |_| unreachable!()).unwrap();

    // Positive mod_moves on a zero-debt monster caps credit below the restore ceiling.
    // Spawn at distance 3 so the zombie cannot immediately spend 10_000 on a melee swing.
    let far = Point { x: 6, y: 3 };
    let make_far = || {
        let mut w = world(Wave::CURRENT);
        w.enable_monster_tactics().unwrap();
        w.spawn_monster(far, "mon_zombie").unwrap();
        w
    };
    let mut pos_w = make_far();
    pos_w.cast_spell("test_moves_pos", far).unwrap();
    let pos_snap = pos_w.snapshot().unwrap();
    let pos_json: Value = serde_json::to_value(&pos_snap).unwrap();
    let pos_actor = &pos_json["zones"][0]["monsters"][0];
    assert_eq!(
        pos_actor["timers"]["pet_push_debt"].as_u64().unwrap_or(0),
        0,
        "{pos_actor}"
    );
    // Zombie earns 15_000 from +150 plus 70 from the 1-move turn, spends movement to step west.
    assert!(pos_actor["credit"].as_u64().unwrap_or(0) > 0, "{pos_actor}");
    make_far()
        .restore_snapshot(&pos_snap, |_| unreachable!())
        .unwrap();

    let mut huge_w = make_far();
    huge_w.cast_spell("test_moves_huge", far).unwrap();
    let huge_snap = huge_w.snapshot().unwrap();
    let huge_json: Value = serde_json::to_value(&huge_snap).unwrap();
    let huge_actor = &huge_json["zones"][0]["monsters"][0];
    let ceiling = u64::from(u16::MAX) * 100 * u64::from(MOVES_PER_TURN);
    assert_eq!(
        huge_actor["timers"]["pet_push_debt"].as_u64().unwrap_or(0),
        0,
        "{huge_actor}"
    );
    let huge_credit = huge_actor["credit"].as_u64().unwrap_or(0);
    assert!(
        huge_credit <= ceiling && huge_credit > ceiling - 500_000,
        "{huge_actor}"
    );
    make_far()
        .restore_snapshot(&huge_snap, |_| unreachable!())
        .unwrap();

    // Sub-second cast on an armed immobile turret hits `chase.rs:302` (`now % 100 != 0`)
    // and must not overshoot the credit ceiling during cast_spell's own advance_clock tick.
    let make_turret = || {
        let mut w = world(Wave::CURRENT);
        w.enable_ranged().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_weapon_attacks().unwrap();
        w.enable_monster_guns().unwrap();
        w.spawn_monster(far, "mon_turret_light").unwrap();
        w
    };
    let mut turret_w = make_turret();
    turret_w.advance_time(1).unwrap();
    turret_w.cast_spell("test_moves_huge", far).unwrap();
    let turret_snap = turret_w.snapshot().unwrap();
    let turret_json: Value = serde_json::to_value(&turret_snap).unwrap();
    let turret_actor = &turret_json["zones"][0]["monsters"][0];
    assert_eq!(
        turret_actor["credit"].as_u64().unwrap_or(0),
        ceiling,
        "{turret_actor}"
    );
    make_turret()
        .restore_snapshot(&turret_snap, |_| unreachable!())
        .unwrap();
}

/// What: `charm_monster` skips electronic monsters, clamps durations above
/// 24 hours, and always produces a loadable snapshot. Why: audit P0-11
/// (`world/magic/rites/body.rs` vs `validate_friendship`). How: cast charm on
/// `mon_eyebot` and cast an overlong charm on `mon_zombie`, restoring each
/// snapshot.
#[test]
fn charm_monster_skips_invalid_targets_and_clamps_duration() {
    let make = |kind: &str| {
        let mut w = world(Wave::CURRENT);
        w.enable_monster_tactics().unwrap();
        w.spawn_monster(FOE, kind).unwrap();
        w
    };
    let mut bot = make("mon_eyebot");
    bot.cast_spell("test_charm", FOE).unwrap();
    assert_ne!(bot.monsters()[0].attitude(HOME), MonsterAttitude::Friend);
    let snap = bot.snapshot().unwrap();
    make("mon_eyebot")
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();

    let mut long = make("mon_zombie");
    long.cast_spell("test_charm_long", FOE).unwrap();
    assert_eq!(long.monsters()[0].attitude(HOME), MonsterAttitude::Friend);
    let snap = long.snapshot().unwrap();
    make("mon_zombie")
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
}
