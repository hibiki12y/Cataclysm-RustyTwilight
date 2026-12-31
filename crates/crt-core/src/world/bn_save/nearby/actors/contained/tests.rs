//! Exercise the same serialized monster and shared item budget as BN.
use super::*;
use crate::catalog::checkout::data as catalog;
use crate::world::bn_save::nearby::{Budget, ImportLimit};
use crate::SpecialAttack;
use serde_json::json;

const TURN: u32 = 7_905_600;

fn occupant() -> Value {
    json!({"typeid":"mon_cat","unique_name":"Hazel","hp":9,"speed":37,
        "pos_abs":[2804,2422,0],"mission_id":2,"friendly":0,
        "last_updated":TURN,"upgrades":false,"mounted_player_id":-1,
        "summon_time_limit":null,"special_attacks":{"scratch":{"enabled":true,"cooldown":8}},
        "no_extra_death_drops":true,"inv":[{"typeid":"rock"}],"armor_item":{"typeid":"bandana"}})
}

fn read(text: &str, remaining: usize) -> Result<ContainedCat> {
    ContainedCat::read(
        text,
        &mut Inventory {
            data: catalog(),
            native_world: true,
            carriers_enabled: false,
            keep_resident_gear: false,
            vehicle_contents_enabled: false,
            flight_enabled: false,
            active_tools_enabled: false,
            emitters_enabled: false,
            suits_enabled: false,
            rebreathers_run: false,
            tailoring_enabled: false,
            import_state: false,
            runs_enabled: false,
            bags_enabled: false,
            ownership: false,
            traps_enabled: false,
            cataclysm: 0,
            turn: TURN,
            warnings: &mut Default::default(),
            items: Budget::of(ImportLimit::WorldItems, remaining),
            read: Budget::new(ImportLimit::ReadRecords),
            state_bytes: usize::MAX,
            parts: Inventory::part_room(),
            owner: None,
            shooting: false,
            carrier_scope: None,
            carrier_path: Vec::new(),
            carried: Vec::new(),
        },
    )
}

/// A cage can travel far beyond its old square. Rebuild the normalized
/// actor on a new map and keep its mission, gear, HP and attack clock.
#[test]
fn contained_json_retains_the_original_actor() {
    let raw = occupant().to_string();
    assert!(read(&raw, 1).is_err());
    let cat = read(&raw, 2).unwrap();
    let normalized: ContainedCat =
        serde_json::from_slice(&serde_json::to_vec(&cat).unwrap()).unwrap();
    assert_eq!(cat, normalized);
    assert!(cat.valid(TURN));
    assert!(!cat.valid(TURN - 1));
    assert_eq!(cat.state.name.as_deref(), Some("Hazel"));
    assert_eq!(cat.state.mission, Some((2, [2804, 2422, 0])));
    let at = Point { x: 7, y: 5 };
    let actor = normalized.actor(catalog(), at, 42).unwrap();
    assert_eq!(actor.position, at);
    assert_eq!(actor.hp, 9);
    assert_eq!(actor.native_speed(), Some(37));
    assert_eq!(actor.special_ready_at(SpecialAttack::Scratch), Some(800));
    assert!(actor.death_loot().is_empty());
    let items = &actor.native.as_ref().unwrap().items;
    assert_eq!(
        items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
        ["rock", "bandana"]
    );
}

/// Reject impossible or nested contents at import time. The byte limit
/// applies before parsing even when the extra bytes would be whitespace.
#[test]
fn contained_json_rejects_unsupported_or_oversized_contents() {
    let text = occupant().to_string();
    assert!(read(
        &format!("{text}{}", " ".repeat(MAX_BYTES + 1 - text.len())),
        2
    )
    .is_err());
    for bad in ["", "null", "[]", "{", "{}"] {
        assert!(read(bad, 2).is_err());
    }
    for (field, value) in [
        ("typeid", json!("mon_dog")),
        ("hp", json!(0)),
        ("hp", json!(13)),
        ("dead", json!(true)),
        ("friendly", json!(10)),
        ("hallucination", json!(true)),
        ("mission_id", json!(-1)),
        ("mounted_player_id", json!(1)),
        ("summon_time_limit", json!(10)),
        ("pos_abs", json!([2804, 2422, 11])),
        ("pos_abs", json!([i32::MIN, 2422, 0])),
        ("last_updated", json!(TURN + 1)),
        ("unique_name", json!("bad\nname")),
        (
            "inv",
            json!([{"typeid":"chicken_cage","item_vars":{"contained_json":"{}"}}]),
        ),
        ("inv", json!([{"typeid":"unknown_cage_item"}])),
        (
            "effects",
            json!({"bleed":{"12":{"eff_type":"bleed","bp":"num_bp","duration":3,"intensity":1}}}),
        ),
        (
            "effects",
            json!({"webbed":{"12":{"eff_type":"webbed","bp":"num_bp","duration":1,"intensity":1}}}),
        ),
    ] {
        let mut row = occupant();
        row[field] = value;
        assert!(read(&row.to_string(), 2).is_err(), "{field}");
    }
}

/// A normalized checkpoint cannot substitute a map source or assign an
/// unrelated animal after the external BN file is no longer available.
#[test]
fn contained_json_rechecks_normalized_identity() {
    let cat = read(&occupant().to_string(), 2).unwrap();
    for (field, value) in [
        ("/hp", json!(0)),
        ("/state/position/x", json!(8)),
        ("/state/mission/0", json!(-1)),
        ("/state/kind", json!("mon_dog")),
        ("/state/evolution/last_updated", json!(TURN + 1)),
    ] {
        let mut copy = serde_json::to_value(&cat).unwrap();
        *copy.pointer_mut(field).unwrap() = value;
        let edited: ContainedCat = serde_json::from_value(copy).unwrap();
        assert!(!edited.valid(TURN), "{field}");
    }
}
