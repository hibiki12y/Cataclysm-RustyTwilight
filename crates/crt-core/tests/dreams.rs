//! Mutation dreams: loading all 94 BN records from `data/json/dreams.json`,
//! verifying category/strength indexing, and verifying that sleeping in a new
//! wave records a dream deterministically in `last_dream` while older waves
//! omit it.
use std::{collections::BTreeSet, path::Path, sync::OnceLock};

use crt_core::{Calendar, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::{json, Value};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn bare(wave: Wave, seed: u64) -> World<'static> {
    let data = data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["...", "...", "..."],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), seed)
        .unwrap();
    w.enable_mutations(&[]).unwrap();
    w.enable_mutation_progression().unwrap();
    w
}

/// All 94 dreams from BN's `data/json/dreams.json` load across 25 categories
/// and strength bands 1..=4, with non-empty messages and stable indexes.
#[test]
fn catalog_loads_all_94_bn_dreams_by_category_and_strength() {
    let dreams = data().dreams();
    assert_eq!(dreams.len(), 94);
    let categories: BTreeSet<&str> = dreams.iter().map(|d| d.category.as_str()).collect();
    assert_eq!(categories.len(), 25);
    let strengths: BTreeSet<u8> = dreams.iter().map(|d| d.strength).collect();
    assert_eq!(strengths, BTreeSet::from([1, 2, 3, 4]));
    for (idx, dream) in dreams.iter().enumerate() {
        assert!(!dream.category.is_empty());
        assert!(!dream.messages.is_empty());
        for (msg_idx, text) in dream.messages.iter().enumerate() {
            assert!(!text.is_empty());
            let (found, found_text) = data()
                .dream(u16::try_from(idx).unwrap(), u16::try_from(msg_idx).unwrap())
                .unwrap();
            assert_eq!(found, dream);
            assert_eq!(found_text, text);
        }
    }
    let lizard_1 = data().dreams_for("LIZARD", 1);
    assert_eq!(lizard_1.len(), 1);
    assert!(lizard_1[0].1.messages[0].contains("lizards"));
}

/// A saved dream from an older wave is omitted, and a tampered dream index or
/// future timestamp is rejected on restore.
#[test]
fn last_dream_is_omitted_before_its_wave_and_validated_on_restore() {
    let old = bare(Wave::of_release("0.209.0").unwrap(), 1);
    assert!(old.last_dream().is_none());
    let old_json = serde_json::to_value(old.snapshot().unwrap()).unwrap();
    assert!(old_json
        .get("features")
        .and_then(|f| f.get("last_dream"))
        .is_none());

    let fresh = bare(Wave::CURRENT, 1);
    let mut value: Value = serde_json::to_value(fresh.snapshot().unwrap()).unwrap();
    assert!(value
        .get("features")
        .and_then(|f| f.get("last_dream"))
        .is_none());

    // Valid dream round-trips through snapshot restore.
    value["features"]["last_dream"] = json!({"at": 0, "dream": 0, "message": 0});
    let snap = serde_json::from_value(value.clone()).unwrap();
    let mut restored = bare(Wave::CURRENT, 1);
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    let dream = restored.last_dream().unwrap();
    assert_eq!(dream.at, 0);
    assert_eq!(dream.category, "LIZARD");
    assert_eq!(dream.strength, 1);
    assert_eq!(dream.dream, 0);
    assert_eq!(dream.message, 0);

    // Out-of-range dream index is rejected.
    let mut bad = value.clone();
    bad["features"]["last_dream"]["dream"] = json!(999);
    let bad_snap = serde_json::from_value(bad).unwrap();
    let mut restored = bare(Wave::CURRENT, 1);
    assert!(restored
        .restore_snapshot(&bad_snap, |_| unreachable!())
        .is_err());

    // Out-of-range message index is rejected.
    let mut bad = value.clone();
    bad["features"]["last_dream"]["message"] = json!(99);
    let bad_snap = serde_json::from_value(bad).unwrap();
    let mut restored = bare(Wave::CURRENT, 1);
    assert!(restored
        .restore_snapshot(&bad_snap, |_| unreachable!())
        .is_err());

    // Future timestamp is rejected.
    let mut bad = value;
    bad["features"]["last_dream"]["at"] = json!(500);
    let bad_snap = serde_json::from_value(bad).unwrap();
    let mut restored = bare(Wave::CURRENT, 1);
    assert!(restored
        .restore_snapshot(&bad_snap, |_| unreachable!())
        .is_err());
}
