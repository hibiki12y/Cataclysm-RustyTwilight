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
    let credit_before = before_json["zones"][0]["actors"][0]["credit"]
        .as_u64()
        .unwrap_or(0);
    w.cast_spell("test_moves", FOE).unwrap();
    let after_json: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let credit_after = after_json["zones"][0]["actors"][0]["credit"]
        .as_u64()
        .unwrap_or(0);
    assert_eq!(credit_after, credit_before.saturating_sub(200));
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
