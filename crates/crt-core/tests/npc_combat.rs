//! What a player sees of the fights of residents, through the public API:
//! their blows in the combat report and fights that go on after a load.
use crt_core::{
    community::CommunityCatalog, Action, Catalog, Combatant, HitResult, MapSpec, Point, Survivor,
    Wave, World,
};
use serde_json::json;
use std::sync::OnceLock;

fn data() -> &'static (Catalog, CommunityCatalog) {
    static DATA: OnceLock<(Catalog, CommunityCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let things = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,
                "flags":["TRANSPARENT"]}
        ]);
        let people = json!([
            {"type":"faction","id":"gang","name":"gang","likes_u":0,"respects_u":0,
                "relations":{"your_followers":{"kill on sight":true}}},
            {"type":"npc_class","id":"NC_THUG","name":"thug","job_description":"A thug."},
            {"type":"npc","id":"thug","name_suffix":"thug","class":"NC_THUG","faction":"gang"}
        ]);
        (
            Catalog::from_json(&things.to_string()).unwrap(),
            CommunityCatalog::from_json(&people.to_string()).unwrap(),
        )
    })
}

/// A thug beside the survivor.
fn start(seed: u64, wave: Option<Wave>) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "fill_ter":"t_floor","rows":["........"],"terrain":{}
    }))
    .unwrap();
    let mut w = World::new(spec.build(&data().0).unwrap(), Point { x: 2, y: 0 }).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(&data().0)).unwrap();
    w.seed_combat(seed);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_community(&data().1).unwrap();
    w.spawn_npc("thug", Point { x: 3, y: 0 }).unwrap();
    w
}

fn bytes(w: &World<'_>) -> String {
    serde_json::to_string(&w.snapshot().unwrap()).unwrap()
}

/// The blows of residents in the last turn, as (result, raw damage).
fn blows(w: &World<'_>) -> Vec<(HitResult, u16)> {
    w.combat_report()
        .iter()
        .flat_map(|r| &r.attacks)
        .filter(|a| matches!(a.attacker, Combatant::Resident(_)))
        .map(|a| (a.result, a.damage.iter().map(|d| d.raw).sum()))
        .collect()
}

/// Misses, dodges, hits and critical hits of a resident are reported, their
/// damage varies with the rolls, and after every turn the save loads with the
/// report and continues as the game that was never saved.
#[test]
fn resident_blows_are_rolled_reported_and_survive_a_load() {
    let mut results = Vec::new();
    let mut damage = std::collections::BTreeSet::new();
    for seed in 1..=8 {
        let mut w = start(seed, Some(Wave::CURRENT));
        let mut resumed = start(seed, Some(Wave::CURRENT));
        for turn in 0..25 {
            w.apply(Action::Wait);
            resumed.apply(Action::Wait);
            let save = bytes(&w);
            assert_eq!(bytes(&resumed), save, "seed {seed} turn {turn}");
            resumed = start(seed, Some(Wave::CURRENT));
            resumed
                .restore_snapshot(&serde_json::from_str(&save).unwrap(), |_| unreachable!())
                .unwrap();
            assert_eq!(blows(&resumed), blows(&w));
            for (result, raw) in blows(&w) {
                if !results.contains(&result) {
                    results.push(result);
                }
                if raw > 0 {
                    damage.insert(raw);
                }
            }
        }
    }
    for result in [
        HitResult::Hit,
        HitResult::Miss,
        HitResult::Dodge,
        HitResult::Critical,
    ] {
        assert!(results.contains(&result), "{results:?}");
    }
    assert!(damage.len() > 2, "{damage:?}");
}

/// A campaign of an earlier release keeps the old blow of a resident: it
/// always lands and always for the same number.
#[test]
fn an_earlier_campaign_keeps_the_fixed_blow() {
    for wave in [None, Wave::of_release("0.209.0")] {
        let mut w = start(1, wave);
        let mut seen = Vec::new();
        for _ in 0..10 {
            w.apply(Action::Wait);
            seen.extend(blows(&w));
        }
        assert!(!seen.is_empty(), "{wave:?}");
        assert!(seen.iter().all(|&b| b.0 == HitResult::Hit && b.1 == seen[0].1), "{wave:?} {seen:?}");
    }
}
