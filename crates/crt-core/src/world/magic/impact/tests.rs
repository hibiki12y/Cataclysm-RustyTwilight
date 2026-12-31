use super::*;
use crate::{
    Action, Calendar, Catalog, Cell, Direction::East, Map, Outcome, Point, Survivor, TrapPlacement,
    WeaponWear,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const ORIGIN: Point = Point { x: 0, y: 0 };
const NEAR: Point = Point { x: 1, y: 0 };
const FAR: Point = Point { x: 15, y: 0 };

fn world(seed: u64, blocks: bool, trap: Option<&'static str>) -> World<'static> {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut data = Catalog::load(&root.join("json")).unwrap();
        let pack = root.join("mods/MagicalNights");
        data.load_spells(&pack.join("Spells")).unwrap();
        data.enable_spell_progression(&pack).unwrap();
        data
    });
    configured(data, seed, blocks, trap)
}

fn configured<'a>(
    data: &'a Catalog,
    seed: u64,
    blocks: bool,
    trap: Option<&'static str>,
) -> World<'a> {
    let floor = Cell {
        terrain: data.terrain("t_floor").unwrap(),
        furniture: None,
    };
    let mut map = Map::from_cells(data, 16, 1, vec![floor; 16]);
    if let Some(id) = trap {
        map.initial_traps.push(TrapPlacement { position: NEAR, id });
    }
    let mut w = World::new(map, ORIGIN).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.seed_combat(seed);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.enable_martial_arts(0, &[]).unwrap();
    w.enable_martial_techniques().unwrap();
    w.enable_martial_selection().unwrap();
    if blocks {
        w.enable_equipment_blocks().unwrap();
    }
    if trap.is_some() {
        w.enable_ranged().unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_traps(56).unwrap();
    } else if data.arcana_enabled() {
        w.enable_magic(20, &[("ice_shield", 15), ("gravity_well", 15)])
            .unwrap();
    } else {
        w.enable_magic(20, &[("fireball", 15), ("gravity_well", 15)])
            .unwrap();
    }
    w.set_weapon_wear(WeaponWear::Always);
    w
}

fn equip(w: &mut World<'_>, name: &str) -> u64 {
    let item = w.map().catalog().item_kind(name).unwrap();
    let id = w.give_starting_item(item).unwrap();
    assert_eq!(w.toggle_instance(id), Outcome::Worn(item));
    id
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// A distant explosion and repeated previews must leave the next shield roll
/// untouched. Compare a nearby blast across a restart and reject forged sources.
#[test]
fn only_an_actual_hit_can_wear_the_casters_shield() {
    let fresh = world(1, true, None);
    let mut w = fresh.clone();
    let id = equip(&mut w, "shield_riot");
    let before = saved(&w);
    w.preview_spell("fireball", NEAR).unwrap();
    w.spell_targets("fireball", FAR).unwrap();
    assert_eq!(before, saved(&w));
    let distant = w.cast_spell("fireball", FAR).unwrap();
    assert!(distant.success);
    assert_eq!(distant.self_damage, 0);
    assert_eq!(w.armor_damage(id), Some(0));
    assert!(w.combat_report().is_none());
    assert_eq!(before["streams"], saved(&w)["streams"]);
    let mut copy = fresh.clone();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    let blast = w.cast_spell("fireball", NEAR).unwrap();
    assert_eq!(blast, copy.cast_spell("fireball", NEAR).unwrap());
    assert_eq!(saved(&w), saved(&copy));
    let report = w.combat_report().unwrap();
    assert_eq!(report.attacks.len(), 1);
    let hit = &report.attacks[0];
    assert_eq!(hit.spell.as_deref(), Some("fireball"));
    assert_eq!(hit.source, AttackSource::Projectile);
    assert_eq!(hit.part, Some(BodyPart::Torso));
    assert_eq!(hit.damage[0].dealt, blast.self_damage);
    assert_eq!(hit.block.as_ref().unwrap().id, id);
    assert_eq!(report.armor_damage.len(), 1);
    assert_eq!(w.armor_damage(id), Some(1));
    let after = saved(&w);
    let mut recipient = fresh.clone();
    recipient
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(after, saved(&recipient));
    for (key, value) in [
        ("spell", Value::Null),
        ("spell", json!("gravity_well")),
        ("source", json!("trap")),
        ("source", json!("melee")),
        ("part", json!("eyes")),
    ] {
        let mut bad = after.clone();
        bad["combat"]["report"]["attacks"][0][key] = value;
        assert!(
            fresh
                .clone()
                .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
                .is_err(),
            "{key}"
        );
    }
}

/// Gravity Well uses target_attack. A hit on the strapped arm only gets
/// ordinary armor, while other limbs can be intercepted once or missed.
#[test]
fn spells_use_one_layer_on_the_shield_arm_and_one_roll_elsewhere() {
    use BodyPart::*;
    for (seed, part, caught, blocked) in [
        (0, Head, true, 6),
        (2, ArmL, false, 8),
        (3, LegL, true, 6),
        (20, Torso, false, 0),
    ] {
        let mut w = world(seed, true, None);
        let id = equip(&mut w, "shield_riot");
        let before = saved(&w);
        let spell = w.cast_spell("gravity_well", ORIGIN).unwrap();
        assert!(spell.success);
        let hit = &w.combat_report().unwrap().attacks[0];
        assert_eq!(hit.part, Some(part));
        assert_eq!(hit.block.is_some(), caught);
        assert_eq!(hit.damage[0].blocked, blocked);
        assert_eq!(w.last_hit_blocked(), blocked);
        assert_eq!(w.blocked_damage(), blocked);
        assert_eq!(hit.damage[0].dealt, spell.self_damage);
        assert_eq!(
            w.injuries().unwrap().part(part).max_hp - w.injuries().unwrap().part(part).hp,
            spell.self_damage
        );
        if caught {
            assert_eq!(hit.block.as_ref().unwrap().prevented, blocked);
            assert_eq!(w.armor_damage(id), Some(1));
        }
        let after = saved(&w);
        assert_eq!(
            before["streams"]["shields"] == after["streams"]["shields"],
            part == ArmL
        );
        assert_eq!(before["arts"]["guarded"], after["arts"]["guarded"]);
    }
}

/// Pre-blocking saves always took spell damage on the torso. Even a worn
/// shield must leave the old location and interception streams unchanged.
#[test]
fn old_spell_saves_keep_torso_damage() {
    let mut w = world(0, false, None);
    let id = equip(&mut w, "shield_wooden");
    let before = saved(&w);
    let mut copy = world(0, false, None);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    let blast = w.cast_spell("gravity_well", NEAR).unwrap();
    assert_eq!(copy.cast_spell("gravity_well", NEAR).unwrap(), blast);
    assert_eq!(saved(&w), saved(&copy));
    assert_eq!(w.armor_damage(id), Some(0));
    assert!(w.combat_report().is_none());
    let part = w.injuries().unwrap().part(BodyPart::Torso);
    assert_eq!(part.max_hp - part.hp, blast.self_damage);
    assert!(blast.self_damage > 0);
    let after = saved(&w);
    for key in ["shields", "hits"] {
        assert_eq!(before["streams"][key], after["streams"][key]);
    }
}

/// A spell-powered spear snare uses projectile defense even without a
/// spellbook. A shotgun trap bypasses the active shield as in trapfunc.cpp.
#[test]
fn spell_traps_and_shotgun_traps_use_distinct_defenses() {
    for (trap, spell) in [
        ("tr_snare_spear", Some("spell_trap_snare_spear")),
        ("tr_shotgun_1", None),
    ] {
        let mut fresh = world(1, true, Some(trap));
        let mut w = fresh.clone();
        let id = equip(&mut w, "shield_riot");
        let before = saved(&w);
        assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
        let hit = &w.combat_report().unwrap().attacks[0];
        assert_eq!(hit.source, AttackSource::Trap);
        assert_eq!(hit.spell.as_deref(), spell);
        assert_eq!(hit.block.is_some(), spell.is_some());
        assert_eq!(w.armor_damage(id), Some(u32::from(spell.is_some())));
        let after = saved(&w);
        assert_eq!(
            before["streams"]["shields"] == after["streams"]["shields"],
            spell.is_none()
        );
        fresh
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(after, saved(&fresh));
    }
}

/// A saved interception must use the actual shield and its resistance.
/// A second copy in the pack cannot take credit for the same blow.
#[test]
fn reported_shield_must_match_the_hit_and_armor_wear() {
    let fresh = world(1, true, None);
    let mut w = fresh.clone();
    let id = equip(&mut w, "shield_riot");
    let spare = w.give_starting_item(w.instance(id).unwrap().kind).unwrap();
    let bat = w.give_starting_item(crate::Item::Bat).unwrap();
    w.cast_spell("gravity_well", ORIGIN).unwrap();
    let original = saved(&w);
    let attack = &original["combat"]["report"]["attacks"][0];
    assert_eq!(attack["block"]["id"], id);
    assert_eq!(attack["part"], "torso");
    let reject = |bad: Value| {
        let mut copy = fresh.clone();
        assert!(copy
            .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(saved(&copy), saved(&fresh));
    };
    for (path, value) in [
        ("/combat/report/attacks/0/part", json!("arm_l")),
        ("/combat/report/attacks/0/damage/0/raw", json!(65535)),
        ("/combat/report/armor", json!([])),
        ("/combat/report/attacks/0/block/id", json!(spare)),
        ("/combat/report/armor/0/0", json!(bat)),
        ("/combat/report/armor/0/2", json!(3)),
        ("/combat/report/armor/0/1", json!("shield_wooden")),
        ("/inventory/carried/0/object/damage", json!(0)),
    ] {
        let mut bad = original.clone();
        *bad.pointer_mut(path).unwrap() = value;
        reject(bad);
    }
    let mut bad = original.clone();
    bad["inventory"]["last_id"] = json!(bat + 1);
    bad["combat"]["report"]["attacks"][0]["block"]["id"] = json!(bat + 1);
    reject(bad);
    let mut bad = original.clone();
    bad["inventory"]["worn"] = json!([]);
    bad["inventory"]["shield_side"] = Value::Null;
    reject(bad);
    let mut bad = original;
    let attack = &mut bad["combat"]["report"]["attacks"][0];
    attack["damage"][0]["blocked"] = json!(30);
    attack["block"]["prevented"] = json!(30);
    reject(bad);
}

/// Missing a catch leaves an ordinary self-hit in the report. The spell
/// identity remains required even when no block record is available.
#[test]
fn self_projectiles_require_a_spell_even_without_a_block() {
    let mut fresh = world(20, true, None);
    let mut w = fresh.clone();
    equip(&mut w, "shield_riot");
    w.cast_spell("gravity_well", ORIGIN).unwrap();
    assert!(w.combat_report().unwrap().attacks[0].block.is_none());
    let mut bad = saved(&w);
    bad["combat"]["report"]["attacks"][0]["spell"] = Value::Null;
    assert!(fresh
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .is_err());
}

/// A spell resolves before its time cost. Arrange for the conjured shield to
/// expire one move after the hit and restore the record after it has vanished.
#[test]
fn a_conjured_shield_can_expire_during_the_same_cast() {
    let data = crate::catalog::checkout::arcana();
    let mut fresh = configured(data, 3, true, None);
    let mut w = fresh.clone();
    assert!(w.cast_spell("ice_shield", ORIGIN).unwrap().success);
    let id = w.shield_instance().unwrap();
    let remaining = w.conjuration(id).unwrap().seconds * 100 - (w.elapsed_moves() % 100) as u32;
    w.advance_time(remaining - 1).unwrap();
    assert_eq!(w.shield_instance(), Some(id));
    w.cast_spell("gravity_well", ORIGIN).unwrap();
    let report = w.combat_report().unwrap();
    assert_eq!(report.attacks[0].block.as_ref().unwrap().id, id);
    assert!(!report.armor_damage[0].destroyed);
    assert!(w.instance(id).is_none());
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&fresh), saved(&w));
}

/// A BN save can bring a conjured shield whose spell the survivor never
/// learned. Let it vanish during the cast that it blocked and load the
/// record. The same block by a shield that was never conjured is refused.
#[test]
fn an_imported_conjured_shield_can_vanish_after_its_block() {
    let start = |turns: Option<u32>| {
        let mut w = world(3, true, None);
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        let id = equip(&mut w, "shield_riot");
        if turns.is_some() {
            w.update_item_state(id, |s| s.conjured = turns).unwrap();
        }
        (w, id)
    };
    let (fresh, id) = start(Some(2));
    let mut w = fresh.clone();
    w.advance_time(199).unwrap();
    assert_eq!(w.shield_instance(), Some(id));
    assert!(w.cast_spell("gravity_well", ORIGIN).unwrap().success);
    let block = w.combat_report().unwrap().attacks[0].block.as_ref();
    assert_eq!(block.unwrap().id, id);
    assert!(w.instance(id).is_none());
    let mut copy = fresh;
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&copy), saved(&w));
    for turns in [None, Some(900)] {
        let (mut other, _) = start(turns);
        assert!(other
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .is_err());
    }
}

/// A later action replaces the report before it moves the equipment. Even
/// dropping a wielded weapon for zero moves must produce a restorable state.
#[test]
fn equipment_changes_clear_the_previous_block() {
    use crate::{Item, Side};
    let fresh = world(3, true, None);
    let mut w = fresh.clone();
    let shield = equip(&mut w, "shield_riot");
    let kind = w.instance(shield).unwrap().kind;
    let bat = w.give_starting_item(Item::Bat).unwrap();
    assert_eq!(
        w.apply(Action::ToggleInstance(bat)),
        Outcome::Wielded(Item::Bat)
    );
    w.cast_spell("gravity_well", ORIGIN).unwrap();
    assert_eq!(
        w.combat_report().unwrap().attacks[0]
            .block
            .as_ref()
            .unwrap()
            .id,
        shield
    );
    for (action, expected) in [
        (
            Action::SetShieldSide(shield, Side::Right),
            Outcome::ShieldSide(Side::Right),
        ),
        (Action::ToggleInstance(shield), Outcome::Removed(kind)),
        (
            Action::Drop {
                id: shield,
                count: 1,
                position: ORIGIN,
            },
            Outcome::Dropped(kind),
        ),
        (
            Action::Drop {
                id: bat,
                count: 1,
                position: ORIGIN,
            },
            Outcome::Dropped(Item::Bat),
        ),
    ] {
        let mut next = w.clone();
        assert_eq!(next.apply(action), expected);
        if expected == Outcome::Dropped(Item::Bat) {
            assert_eq!(next.elapsed_moves(), w.elapsed_moves());
        }
        assert!(next.combat_report().is_none());
        let mut copy = fresh.clone();
        copy.restore_snapshot(&next.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(saved(&copy), saved(&next));
    }
}

/// The record of a spell that hits its caster holds the damage, and loading
/// compares it with the most the abilities allow. Cast one with an
/// intelligence of 100 beyond what 20 could do, survive it and reload.
#[test]
fn a_brilliant_caster_can_reload_after_hitting_himself() {
    let start = || {
        let mut w = world(20, true, None);
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.survivor.as_mut().unwrap().strength = 100;
        w.resize_mutation_health();
        w.magic = None;
        w.enable_magic(100, &[("gravity_well", 2)]).unwrap();
        w
    };
    let mut w = start();
    let spell = w.cast_spell("gravity_well", ORIGIN).unwrap();
    assert!(spell.success && w.hp() > 0);
    let raw = w.combat_report().unwrap().attacks[0].damage[0].raw;
    assert!(raw > 218, "{raw}");
    let mut copy = start();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&copy), saved(&w));
    let mut bad = saved(&w);
    bad["combat"]["report"]["attacks"][0]["damage"][0]["raw"] = json!(2000);
    assert!(start()
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .is_err());
}

/// What: a living survivor hit by `mon_feral_fpf_boss`'s `fpf_boss_shockwave`
/// must reload from a snapshot while wrong damage types, excess raw damage,
/// and other non-attack spells stay rejected.
/// Why: `#503` (`P1`) — `fpf_boss_shockwave` carries both `extra_effects` and
/// `effect_str`, so `catalog/magic.rs` clears `spell.effect`, causing
/// `validate_spell_hit` to reject the heat hit written by `shockwave()`.
/// How: record a valid heat hit (`16`, inside `12..=18`) with
/// `Wave::CURRENT`, round-trip `snapshot`/`restore_snapshot`, and tamper with
/// `kind`, `raw`, and `spell`.
#[test]
fn fpf_boss_shockwave_hit_restores_and_rejects_forged_damage() {
    let start = || {
        let mut w = world(7, true, None);
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w
    };
    let mut w = start();
    let spell = w.spell("fpf_boss_shockwave").unwrap();
    assert_eq!(spell.effect, None);
    w.monster_spell_hit_player(
        "mon_feral_fpf_boss",
        spell,
        DamageUnit {
            kind: crate::DamageType::Heat,
            amount: 16,
            penetration: 0,
        },
    );
    let snap = w.snapshot().unwrap();
    let good = saved(&w);
    let mut copy = start();
    copy.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(saved(&copy), good);
    for (path, value) in [
        ("/combat/report/attacks/0/damage/0/kind", json!("cut")),
        ("/combat/report/attacks/0/damage/0/raw", json!(19)),
        (
            "/combat/report/attacks/0/spell",
            json!("fpf_boss_shockwave_teleport"),
        ),
    ] {
        let mut bad = good.clone();
        *bad.pointer_mut(path).unwrap() = value.clone();
        assert!(
            start()
                .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
                .is_err(),
            "{path} = {value}"
        );
    }
}
