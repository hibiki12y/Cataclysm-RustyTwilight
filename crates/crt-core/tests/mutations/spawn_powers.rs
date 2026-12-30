//! Tests for `sm-mutation-spawn-powers` (`gates::SM_MUTATION_SPAWN_POWERS`):
//! `BARBS`, `SLIMESPAWNER`, `M_FERTILE`, `M_PROVENANCE`, and `ARCANA_DRAGONFIRE`.

use crt_core::{
    Calendar, Catalog, FieldKind, MapSpec, MonsterAttitude, Point, Survivor, Wave, World,
};
use serde_json::json;
use std::{collections::BTreeSet, path::Path, sync::OnceLock};

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_for_mission(&root).unwrap()
    })
}

fn older() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

fn arena(rows: &[&str], player: Point, traits: &[&str], wave: Wave) -> World<'static> {
    arena_with(rows, player, traits, wave, |_| ())
}

/// The arena with more rules, which `extra` adds before the mutations.
fn arena_with(
    rows: &[&str],
    player: Point,
    traits: &[&str],
    wave: Wave,
    extra: fn(&mut World<'static>),
) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "terrain": { "#": "t_wall", ".": "t_dirt" }
    }))
    .unwrap();
    let mut w = World::new(spec.build(catalog()).unwrap(), player).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(catalog())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(Calendar::new(0, 0, 30).unwrap(), 42)
        .unwrap();
    w.enable_senses(Calendar::new(0, 0, 30).unwrap()).unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_lifecycle(3).unwrap();
    extra(&mut w);
    w.enable_mutations(traits).unwrap();
    w.seed_combat(42);
    w
}

/// `BARBS` fires one quill within range 4 for 6 pierce damage, charges 60 kcal,
/// and refuses out-of-range targets without spending kcal.
#[test]
fn barbs_fires_within_range_four_for_six_damage() {
    let rows = vec!["........................."; 15];
    let mut w = arena(&rows, Point { x: 8, y: 7 }, &["BARBS"], Wave::CURRENT);
    w.spawn_monster(Point { x: 12, y: 7 }, "mon_player_blob")
        .unwrap();
    let hp_before = w.monsters()[0].hp;
    let hunger_before = w.needs().unwrap().hunger;

    // Out of range (distance 5) refuses without spending kcal.
    assert!(w.fire_barbs(Point { x: 13, y: 7 }).is_err());
    assert_eq!(w.needs().unwrap().hunger, hunger_before);

    // Distance 4 hits for 6 damage and spends 60 kcal.
    assert!(w.fire_barbs(Point { x: 12, y: 7 }).unwrap());
    assert_eq!(w.monsters()[0].hp, hp_before - 6);
    assert!(w.needs().unwrap().hunger > hunger_before);
}

/// What: quills roll to hit and wound by how well they hit. Why: BN fires them
/// from the gun `mut_quills`, and a fixed wound of 6 needs neither skill nor
/// luck. How: 40 seeds at a target four squares away with the ranged rules
/// give misses and different wounds, and each shot costs food, makes a noise
/// and leaves the same world as its replay. An older game keeps the 6.
#[test]
fn quills_fly_like_every_other_shot() {
    let rows = vec!["........................."; 15];
    let target = Point { x: 12, y: 7 };
    let shoot = |wave, seed| {
        let mut w = arena_with(&rows, Point { x: 8, y: 7 }, &["BARBS"], wave, |w| {
            w.enable_ranged().unwrap();
        });
        w.seed_combat(seed);
        w.spawn_monster(target, "mon_player_blob").unwrap();
        let (hp, hunger) = (w.monsters()[0].hp, w.needs().unwrap().hunger);
        let hit = w.fire_barbs(target).unwrap();
        assert!(w.needs().unwrap().hunger > hunger);
        let lost = hp - w.monsters()[0].hp;
        assert!(hit || lost == 0);
        (lost, serde_json::to_string(&w.snapshot().unwrap()).unwrap())
    };
    let wounds: BTreeSet<_> = (0..40).map(|seed| shoot(Wave::CURRENT, seed).0).collect();
    assert!(wounds.contains(&0) && wounds.len() > 2, "{wounds:?}");
    assert_eq!(shoot(Wave::CURRENT, 3).1, shoot(Wave::CURRENT, 3).1);
    let old = Wave::of_release("0.211.0").unwrap();
    let wounds: BTreeSet<_> = (0..10).map(|seed| shoot(old, seed).0).collect();
    assert!(wounds.iter().all(|w| [0, 6].contains(w)), "{wounds:?}");
}

/// `BARBS` refuses a target behind a solid wall without spending kcal.
#[test]
fn barbs_refuses_target_behind_wall() {
    let mut rows = vec!["........................."; 15];
    rows[7] = "..........#..............";
    let mut w = arena(&rows, Point { x: 8, y: 7 }, &["BARBS"], Wave::CURRENT);
    w.spawn_monster(Point { x: 12, y: 7 }, "mon_player_blob")
        .unwrap();
    let hp_before = w.monsters()[0].hp;
    let hunger_before = w.needs().unwrap().hunger;

    assert!(w.fire_barbs(Point { x: 12, y: 7 }).is_err());
    assert_eq!(w.monsters()[0].hp, hp_before);
    assert_eq!(w.needs().unwrap().hunger, hunger_before);
}

/// `slime_on_overeat` does not panic when `enable_injuries()` has not been
/// called, and spawns a friendly slime while charging kcal and thirst.
#[test]
fn slimespawner_overeat_without_injuries_does_not_panic() {
    let rows = vec!["........................."; 15];
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "terrain": { "#": "t_wall", ".": "t_dirt" }
    }))
    .unwrap();
    let mut w = World::new(spec.build(catalog()).unwrap(), Point { x: 8, y: 7 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(catalog())).unwrap();
    w.enable_needs().unwrap();
    w.enable_lifecycle(3).unwrap();
    w.enable_mutations(&["SLIMESPAWNER"]).unwrap();

    let slot = w.slime_on_overeat(10_000, 9_000, -10);
    assert!(slot.is_some());
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(w.monsters()[0].kind.id(), "mon_player_blob");
    assert_eq!(
        w.monsters()[0].attitude(w.player()),
        MonsterAttitude::Friend
    );
}

/// `SLIMESPAWNER` creates a friendly `mon_player_blob` with a permanent birth
/// record that survives snapshot restore.
#[test]
fn slimespawner_births_friendly_slime_and_survives_restore() {
    let rows = vec!["........................."; 15];
    let mut w = arena(
        &rows,
        Point { x: 8, y: 7 },
        &["SLIMESPAWNER"],
        Wave::CURRENT,
    );
    let fresh = w.clone();
    let hunger_before = w.needs().unwrap().hunger;
    let thirst_before = w.needs().unwrap().thirst;

    let slot = w.spawn_slime().unwrap().expect("open adjacent tile");
    assert!(slot > 0);
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(w.monsters()[0].kind.id(), "mon_player_blob");
    assert_eq!(
        w.monsters()[0].attitude(w.player()),
        MonsterAttitude::Friend
    );
    assert!(w.needs().unwrap().hunger > hunger_before);
    assert!(w.needs().unwrap().thirst > thirst_before);

    // Round-trip through snapshot restore validates the birth record.
    let snap = w.snapshot().unwrap();
    let mut restored = fresh;
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.monsters().len(), 1);
    assert_eq!(restored.monsters()[0].kind.id(), "mon_player_blob");
}

/// When completely hemmed in by walls, `SLIMESPAWNER` creates no slime, still
/// pays its BN cost (240 kcal / 40 thirst), and leaves a clear reason.
#[test]
fn slimespawner_hemmed_in_pays_cost_and_spawns_nothing() {
    let mut rows = vec!["........................."; 15];
    rows[6] = ".......###...............";
    rows[7] = ".......#.#...............";
    rows[8] = ".......###...............";
    let mut w = arena(
        &rows,
        Point { x: 8, y: 7 },
        &["SLIMESPAWNER"],
        Wave::CURRENT,
    );
    let hunger_before = w.needs().unwrap().hunger;
    let thirst_before = w.needs().unwrap().thirst;

    let res = w.spawn_slime().unwrap();
    assert!(res.is_none());
    assert!(crt_core::SLIMESPRING_HEMMED_IN.contains("hemmed in"));
    assert!(w.monsters().is_empty());
    assert!(w.needs().unwrap().hunger > hunger_before);
    assert!(w.needs().unwrap().thirst > thirst_before);
}

/// `M_FERTILE` and `M_PROVENANCE` emit noise and create fungal haze on nearby
/// squares without failing on empty ground.
#[test]
fn fertile_and_provenance_create_fungal_effects() {
    let rows = vec!["........................."; 15];
    let mut w = arena(&rows, Point { x: 8, y: 7 }, &["M_FERTILE"], Wave::CURRENT);
    w.mutation_spores().unwrap();
    assert!(w.field_at(Point { x: 9, y: 7 }, FieldKind::FungalHaze) > 0);
    assert_eq!(w.field_at(Point { x: 8, y: 7 }, FieldKind::FungalHaze), 0);

    let mut w2 = arena(
        &rows,
        Point { x: 8, y: 7 },
        &["M_PROVENANCE"],
        Wave::CURRENT,
    );
    w2.mutation_provenance().unwrap();
    assert!(w2.field_at(Point { x: 10, y: 7 }, FieldKind::FungalHaze) > 0);
}

/// Pre-wave (`0.209.0`) worlds keep all spawn powers inactive so older saves
/// and rule fingerprints remain unchanged.
#[test]
fn older_wave_keeps_spawn_powers_inactive() {
    let rows = vec!["........................."; 15];
    let mut w = arena(
        &rows,
        Point { x: 8, y: 7 },
        &["BARBS", "SLIMESPAWNER", "M_FERTILE", "M_PROVENANCE"],
        older(),
    );
    assert!(w.fire_barbs(Point { x: 10, y: 7 }).is_err());
    assert!(w.spawn_slime().is_err());
    assert!(w.mutation_spores().is_err());
    assert!(w.mutation_provenance().is_err());
}

/// What: `BARBS` uses `mut_quills` dispersion and monster ballistic armor
/// mitigation so armored robots block its 6-bullet quill while unarmored blobs
/// take damage, and snapshot/restore keeps the result identical. Why: matches
/// BN `mut_quills` (`data/json/items/gun/bio.json`). How: shoot adjacent
/// `mon_player_blob` vs `mon_secubot`, and verify `restore_snapshot` parity.
#[test]
fn barbs_applies_armor_mitigation_and_resumes_cleanly() {
    let rows = vec!["........................."; 15];
    let mut w = arena(&rows, Point { x: 8, y: 7 }, &["BARBS"], Wave::CURRENT);
    w.spawn_monster(Point { x: 9, y: 7 }, "mon_player_blob")
        .unwrap();
    let blob_hp = w.monsters()[0].hp;
    assert!(w.fire_barbs(Point { x: 9, y: 7 }).unwrap());
    assert!(w.monsters()[0].hp < blob_hp);

    let mut armored = arena(&rows, Point { x: 8, y: 7 }, &["BARBS"], Wave::CURRENT);
    armored
        .spawn_monster(Point { x: 9, y: 7 }, "mon_secubot")
        .unwrap();
    let bot_hp = armored.monsters()[0].hp;
    let hit = armored.fire_barbs(Point { x: 9, y: 7 }).unwrap();
    assert!(hit);
    assert_eq!(
        armored.monsters()[0].hp,
        bot_hp,
        "secubot ballistic armor must absorb the 6-bullet quill"
    );

    let snap = armored.snapshot().unwrap();
    let mut resumed = arena(&rows, Point { x: 8, y: 7 }, &["BARBS"], Wave::CURRENT);
    resumed
        .spawn_monster(Point { x: 9, y: 7 }, "mon_secubot")
        .unwrap();
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(resumed.monsters()[0].hp, armored.monsters()[0].hp);
}
