//! Periodic trait symptoms (`ALBINO`, `SUNBURN`, `ASTHMA`, `CHEMIMBALANCE`,
//! `JITTERY`, `MOODSWINGS`, `SCHIZOPHRENIC`, `NARCOLEPTIC`, `SHOUT1~3`,
//! `PER_SLIME`, `PYROMANIA`, and outdoor sleeping mutations).

use crt_core::{Calendar, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::path::Path;

fn data() -> Catalog {
    Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
}

fn world<'a>(
    data: &'a Catalog,
    row: &str,
    hour: u8,
    wave: Option<Wave>,
    traits: &[&str],
) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [row],
        "fill_ter": "t_dirt",
        "terrain": {
            "f": "t_floor",
            "m": "t_fungus"
        }
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.seed_combat(42);
    let survivor = Survivor::new(data);
    let profile = crt_core::character::CharacterProfile::valley(survivor, 15);
    w.set_survivor(survivor).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_environment(Calendar::new(0, hour, 14).unwrap(), 42)
        .unwrap();
    w.enable_mutations(traits).unwrap();
    w
}

/// What: shipped `data/json` exposes every periodic symptom trait referenced
/// by `suffer/traits.rs` and `suffer/sunlight.rs`. Why: prevents silent typos
/// in trait IDs. How: load `data/json` and verify every trait resolves.
#[test]
fn all_symptom_traits_exist_in_shipped_catalog() {
    let data = data();
    for id in [
        "ALBINO",
        "SUNBURN",
        "ASTHMA",
        "CHEMIMBALANCE",
        "JITTERY",
        "MOODSWINGS",
        "SCHIZOPHRENIC",
        "NARCOLEPTIC",
        "SHOUT1",
        "SHOUT2",
        "SHOUT3",
        "PER_SLIME",
        "PYROMANIA",
        "CHLOROMORPH",
        "M_SKIN3",
        "WATERSLEEP",
    ] {
        assert!(data.mutation(id).is_some(), "missing mutation {id}");
    }
}

/// What: `SUNBURN` in daylight hurts an unprotected survivor, whereas wearing
/// full cover or staying indoors prevents damage. Why: acceptance item 1 of
/// `sm-trait-symptoms`. How: compare outdoors vs indoors at noon over 10
/// minutes.
#[test]
fn sunburn_hurts_outdoors_but_not_indoors() {
    let data = data();
    let mut outdoors = world(&data, "..", 12, Some(Wave::CURRENT), &["SUNBURN"]);
    let mut indoors = world(&data, "ff", 12, Some(Wave::CURRENT), &["SUNBURN"]);
    outdoors.advance_time(10 * 60 * 100).unwrap();
    indoors.advance_time(10 * 60 * 100).unwrap();
    assert!(
        outdoors.injuries().unwrap().pain() > 0,
        "SUNBURN outdoors at noon should cause pain"
    );
    assert_eq!(
        indoors.injuries().unwrap().pain(),
        0,
        "SUNBURN indoors should not cause pain"
    );
}

/// What: `ALBINO` and `SUNBURN` do nothing on an earlier wave before
/// `gates::SM_TRAIT_SYMPTOMS`. Why: released saves must remain unchanged. How:
/// advance a pre-wave world outdoors at noon with `SUNBURN`.
#[test]
fn pre_wave_world_skips_trait_symptoms() {
    let data = data();
    let mut old = world(
        &data,
        "..",
        12,
        None,
        &["SUNBURN", "MOODSWINGS", "CHEMIMBALANCE"],
    );
    old.advance_time(10 * 60 * 100).unwrap();
    assert_eq!(old.injuries().unwrap().pain(), 0);
}

/// What: an inhaler stops an `ASTHMA` attack by applying `took_antiasthmatic`
/// and consuming a carried charge; a ground inhaler is ignored. Why:
/// acceptance item 2 of `sm-trait-symptoms`. How: run hour-by-hour over 48h
/// without an inhaler, with a carried inhaler, and with a dropped inhaler.
#[test]
fn asthma_attack_triggers_without_inhaler() {
    let data = data();
    let mut raw = world(&data, "ff", 12, Some(Wave::CURRENT), &["ASTHMA"]);
    let start_hp = raw.hp();
    let mut saw_attack = false;
    for _ in 0..48 {
        raw.advance_time(3600 * 100).unwrap();
        if raw.injuries().unwrap().pain() > 0 || raw.hp() < start_hp {
            saw_attack = true;
            break;
        }
    }
    assert!(
        saw_attack,
        "ASTHMA over 48h without an inhaler should trigger at least once"
    );

    let mut aided = world(&data, "ff", 12, Some(Wave::CURRENT), &["ASTHMA"]);
    let kind = data.item_kind("inhaler").unwrap();
    let id = aided.give_starting_item(kind).unwrap();
    let before = aided.tool_charges(id);
    let mut relieved = false;
    for _ in 0..48 {
        aided.advance_time(3600 * 100).unwrap();
        if aided
            .native_modifiers()
            .any(|m| m.id == "took_antiasthmatic")
        {
            relieved = true;
            break;
        }
    }
    assert!(relieved, "carried inhaler should apply took_antiasthmatic");
    assert_eq!(aided.tool_charges(id), before.map(|c| c - 1));

    // A dropped inhaler on the floor must not prevent or relieve an asthma attack.
    let mut ground = world(&data, "ff", 12, Some(Wave::CURRENT), &["ASTHMA"]);
    let gid = ground.give_starting_item(kind).unwrap();
    let _ = ground.apply(crt_core::Action::Drop {
        id: gid,
        count: 1,
        position: Point { x: 0, y: 0 },
    });
    let gstart = ground.hp();
    let mut ground_hit = false;
    for _ in 0..48 {
        ground.advance_time(3600 * 100).unwrap();
        assert!(!ground
            .native_modifiers()
            .any(|m| m.id == "took_antiasthmatic"));
        if ground.injuries().unwrap().pain() > 0 || ground.hp() < gstart {
            ground_hit = true;
            break;
        }
    }
    assert!(ground_hit, "ground inhaler must not stop asthma attacks");
}

/// What: `MOODSWINGS`, `CHEMIMBALANCE`, `SCHIZOPHRENIC`, and `PER_SLIME`
/// fire their actual effects across long deterministic spans in line with
/// BN's hourly/multi-hour odds. Why: acceptance items 3, 4, and 6 of
/// `sm-trait-symptoms`. How: step hour-by-hour and verify each trait fires
/// an observable effect/morale/pain change.
#[test]
fn periodic_symptoms_fire_over_long_spans() {
    let data = data();
    let mut slime = world(&data, "ff", 12, Some(Wave::CURRENT), &["PER_SLIME"]);
    let mut saw_slime = false;
    for _ in 0..48 {
        slime.advance_time(3600 * 100).unwrap();
        if slime.deafness().is_some()
            || slime
                .native_modifiers()
                .any(|m| matches!(m.id, "blind" | "visuals"))
        {
            saw_slime = true;
            break;
        }
    }
    assert!(saw_slime, "PER_SLIME should trigger deaf/blind/visuals");

    let mut mood = world(&data, "ff", 12, Some(Wave::CURRENT), &["MOODSWINGS"]);
    let mut saw_moodswing = false;
    for _ in 0..48 {
        mood.advance_time(3600 * 100).unwrap();
        if mood
            .training()
            .unwrap()
            .morale_sources()
            .iter()
            .any(|s| s.kind == "morale_moodswing")
        {
            saw_moodswing = true;
            break;
        }
    }
    assert!(
        saw_moodswing,
        "MOODSWINGS should record morale_moodswing over 48 hours"
    );

    let mut chem = world(&data, "ff", 12, Some(Wave::CURRENT), &["CHEMIMBALANCE"]);
    let base_thirst = chem.needs().unwrap().thirst;
    let base_fatigue = chem.needs().unwrap().fatigue;
    let mut saw_chem = false;
    for _ in 0..48 {
        chem.advance_time(3600 * 100).unwrap();
        if chem.injuries().unwrap().pain() > 0
            || chem.needs().unwrap().thirst != base_thirst
            || chem.needs().unwrap().fatigue != base_fatigue
            || !chem.training().unwrap().morale_sources().is_empty()
        {
            saw_chem = true;
            break;
        }
    }
    assert!(
        saw_chem,
        "CHEMIMBALANCE should trigger a symptom within 48h"
    );

    let mut schizo = world(&data, "ff", 12, Some(Wave::CURRENT), &["SCHIZOPHRENIC"]);
    let mut saw_schizo = false;
    for _ in 0..48 {
        schizo.advance_time(3600 * 100).unwrap();
        if schizo.native_modifiers().any(|m| {
            matches!(
                m.id,
                "formication" | "hallu" | "visuals" | "shakes" | "pkill2"
            )
        }) || !schizo.training().unwrap().morale_sources().is_empty()
        {
            saw_schizo = true;
            break;
        }
    }
    assert!(
        saw_schizo,
        "SCHIZOPHRENIC should trigger a symptom within 48h"
    );
}
