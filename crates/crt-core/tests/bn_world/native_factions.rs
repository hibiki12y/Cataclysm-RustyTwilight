//! Imported BN faction `food_supply` and `relations` survive round-trip;
//! relations pointing to undefined factions warn and are omitted; existing
//! `likes_u`/`respects_u`/`power` remain unchanged.
use super::*;

const UNDEFINED: &str = "A faction relation pointing to an undefined faction was omitted.";

fn files(factions: Value) -> Files {
    let f = Files::new();
    f.write(
        "master.gsav",
        json!({
            "active_missions": [{
                "uid": 7, "type_id": "MISSION_GET_ANTIBIOTICS",
                "npc_id": 2, "player_id": 1, "status": "in_progress", "deadline": 923
            }],
            "factions": factions
        }),
    );
    f
}

/// What: `food_supply` (including negative) and `relations` (including reset
/// all-`false` maps) survive import and checkpoint JSON round-trip while
/// undefined faction relations warn and are omitted and `likes_u`/`respects_u`
/// stay unchanged. Why: acceptance items 1–3 of `b-faction-records`.
#[test]
fn native_factions_keep_food_supply_and_relations() {
    let f = files(json!([
        {
            "id": "free_merchants",
            "likes_u": 15,
            "respects_u": 10,
            "power": 100,
            "known_by_u": true,
            "food_supply": 4321,
            "relations": {
                "old_guard": { "kill on sight": true, "watch your back": false },
                "free_merchants": { "kill on sight": false }
            }
        },
        {
            "id": "old_guard",
            "likes_u": -5,
            "respects_u": 20,
            "power": 200,
            "known_by_u": true,
            "food_supply": -7,
            "relations": {
                "crt_missing_faction": { "kill on sight": true, "knows your voice": true }
            }
        }
    ]));
    let save = f.load().unwrap();
    assert!(save.warnings().iter().any(|w| w == UNDEFINED));

    let raw = serde_json::to_value(&save).unwrap();
    let rec = &raw["missions"]["faction_records"];
    assert_eq!(rec["free_merchants"]["food_supply"], 4321);
    assert_eq!(
        rec["free_merchants"]["relations"]["old_guard"]["kill on sight"],
        true
    );
    assert_eq!(
        rec["free_merchants"]["relations"]["free_merchants"]["kill on sight"],
        false
    );
    assert_eq!(rec["old_guard"]["food_supply"], -7);
    assert!(rec["old_guard"].get("relations").is_none());

    // Existing standing fields remain unchanged.
    assert_eq!(raw["missions"]["factions"]["free_merchants"]["likes"], 15);
    assert_eq!(raw["missions"]["factions"]["free_merchants"]["respect"], 10);
    assert_eq!(raw["missions"]["factions"]["old_guard"]["likes"], -5);

    // Round-trip through JSON preserves exact state.
    let copy: BnSave = serde_json::from_value(raw.clone()).unwrap();
    copy.validate().unwrap();
    assert_eq!(
        serde_json::to_value(&copy).unwrap()["missions"]["faction_records"],
        *rec
    );

    // Pre-wave (0.209.0) save carrying faction_records must be rejected.
    let mut old = raw;
    rewind(&mut old, "0.209.0");
    let old: BnSave = serde_json::from_value(old).unwrap();
    assert!(old.validate().is_err());
}

/// What: a save without `food_supply` or `relations` omits `faction_records`
/// completely. Why: empty state omitted and released saves unchanged.
#[test]
fn native_factions_without_extra_fields_omit_faction_records() {
    let f = files(json!([
        {
            "id": "free_merchants",
            "likes_u": 15,
            "respects_u": 10,
            "power": 100,
            "known_by_u": true
        }
    ]));
    let save = f.load().unwrap();
    assert!(!save.warnings().iter().any(|w| w == UNDEFINED));
    let raw = serde_json::to_value(&save).unwrap();
    assert!(raw["missions"].get("faction_records").is_none());
}
