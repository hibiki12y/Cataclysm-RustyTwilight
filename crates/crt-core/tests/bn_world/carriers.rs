//! General animal carriers imported from BN inventory, nested bags, and
//! ground stacks (including parked floors). Releasing restores the same
//! creature state as BN without duplicating slots or leaving stale carrier data.
use super::*;
use crt_core::{Action, CarrierOutcome, MonsterAttitude, Outcome, SpecialAttack};

/// Square immediately east of the survivor `(65, 65)` in `native_column()`.
const EAST: Point = Point { x: 66, y: 65 };

fn animal_json(id: &str, name: &str, hp: u16, extra: Value) -> Value {
    let mut row = json!({
        "typeid": id,
        "unique_name": name,
        "hp": hp,
        "moves": -40,
        "pos_abs": [-1, -1, 0],
        "mission_id": -1,
        "friendly": -1,
        "last_updated": 123,
        "upgrades": false,
        "mounted_player_id": -1,
        "summon_time_limit": null,
        "inv": [{"typeid": "rock"}],
        "armor_item": {"typeid": "kevlar_armor_medium_quadruped"},
        "storage_item": {"typeid": "backpack"},
        "effects": {
            "pet": {"12": {"eff_type": "pet", "bp": "num_bp", "duration": 1, "intensity": 1, "permanent": true}},
            "monster_armor": {"12": {"eff_type": "monster_armor", "bp": "num_bp", "duration": 1, "intensity": 1, "permanent": true}},
            "has_bag": {"12": {"eff_type": "has_bag", "bp": "num_bp", "duration": 1, "intensity": 1, "permanent": true}}
        }
    });
    if let Value::Object(more) = extra {
        row.as_object_mut().unwrap().extend(more);
    }
    row
}

fn carrier_item(typeid: &str, animal: &Value) -> Value {
    json!({
        "typeid": typeid,
        "item_vars": {
            "contained_json": animal.to_string(),
            "contained_name": animal["typeid"],
            "name": format!("{typeid} holding {}", animal["typeid"].as_str().unwrap_or("")),
            "weight": "4250000"
        }
    })
}

fn enable_pet_rules(w: &mut World<'_>) {
    w.enable_native_animal_followers().unwrap();
    w.enable_native_pet_leashes().unwrap();
    w.enable_native_pet_orders().unwrap();
    w.enable_native_pet_bags().unwrap();
    w.enable_native_pet_storage().unwrap();
    w.enable_native_pet_stairs().unwrap();
    w.enable_native_pet_armor().unwrap();
}

fn base_world(save: &BnSave) -> World<'static> {
    let mut w = save.build_nearby(data()).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_settlement(save.calendar()).unwrap();
    w.enable_environment(save.calendar(), 81).unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_lifecycle(81).unwrap();
    w.enable_senses(save.calendar()).unwrap();
    w.enable_layered_floors(None).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    w.populate_residents(None, 81).unwrap();
    w.finish_start_observation().unwrap();
    w.enable_mission_dialogue(Some(save)).unwrap();
    w.enable_mission_rewards().unwrap();
    w.enable_mission_payments(81).unwrap();
    w.enable_mission_standing(81).unwrap();
    w.enable_scripted_rewards().unwrap();
    w.enable_companion_rewards(Some(save)).unwrap();
    w.enable_teacher_skills(81).unwrap();
    w.enable_mission_training().unwrap();
    w.enable_private_training().unwrap();
    w.enable_mission_claims().unwrap();
    w.enable_native_tracker(save.native_tracker_cabin(data(), 81).unwrap())
        .unwrap();
    w.enable_native_horde(save.native_horde_forest(data(), 81).unwrap(), 81)
        .unwrap();
    w.enable_native_packs(save.native_pack_sites(data(), 81).unwrap(), 81)
        .unwrap();
    w.enable_native_city_jobs(save.native_city_sites(81), save.native_city_name(81), 81)
        .unwrap();
    w.enable_native_rescue_dogs().unwrap();
    w.enable_native_cat_carriers().unwrap();
    w
}

fn world_with_carriers(save: &BnSave) -> World<'static> {
    let mut w = base_world(save);
    w.enable_native_caged_animals(save).unwrap();
    enable_pet_rules(&mut w);
    w
}

fn resume(save: &BnSave, w: &World) -> World<'static> {
    let mut next = world_with_carriers(save);
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    next
}

fn capture_slot(w: &World, id: u64) -> usize {
    let kind = w.instance(id).unwrap().kind;
    w.item_definition(kind)
        .unwrap()
        .uses
        .values()
        .position(|a| a.action == "CAPTURE_MONSTER_ACT")
        .unwrap()
}

fn carrier_files() -> (Files, Value, Value, Value) {
    let chicken = animal_json("mon_chicken", "Nugget", 5, json!({}));
    let cat = animal_json(
        "mon_cat",
        "Whiskers",
        9,
        json!({"special_attacks": {"scratch": {"cooldown": 6, "enabled": true}}}),
    );
    let rabbit = animal_json("mon_rabbit", "Clover", 5, json!({}));
    let files = native_column();
    edit_native(&files, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["worn"] = json!([{"typeid": "backpack"}]);
        s["player"]["weapon"] = carrier_item("petpack", &rabbit);
        s["player"]["inv"] = json!([{
            "typeid": "backpack",
            "contents": {
                "items": [carrier_item("chicken_cage", &chicken)]
            }
        }]);
    });
    let path = files.0.join(MAP);
    let mut row: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    row[0]["items"] = json!([6, 5, [carrier_item("pet_carrier", &cat)]]);
    fs::write(path, row.to_string()).unwrap();
    (files, chicken, cat, rabbit)
}

/// Checks carriers imported from hand (`petpack`), inside a bag (`backpack` ->
/// `chicken_cage`), and on the ground (`pet_carrier` holding a non-quest cat).
/// Why: BN stores all three in `contained_json`, and releasing must restore
/// exact HP, move debt, friendliness, attack clocks, and worn/carried gear.
/// How: import the normalized save, inspect occupants before release, round-trip
/// a snapshot, release all three, and verify unique slots and clean empty shells.
#[test]
fn carriers_import_from_inventory_bag_and_ground_and_release_matching_bn() {
    let (files, _chicken, _cat, _rabbit) = carrier_files();
    let save = files.load().unwrap();
    let normalized: BnSave = serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap();
    normalized.validate().unwrap();
    let start = world_with_carriers(&normalized);
    assert!(start.monsters().is_empty());

    let petpack = start
        .instances()
        .find(|it| start.item_id(it.kind) == "petpack")
        .unwrap()
        .id;
    let bag = start
        .instances()
        .find(|it| start.item_id(it.kind) == "backpack" && !it.equipped)
        .unwrap()
        .id;
    let cage = start
        .nested(bag)
        .find(|it| start.item_id(it.kind) == "chicken_cage")
        .unwrap()
        .id;
    let ground_carrier = start
        .instances()
        .find(|it| start.item_id(it.kind) == "pet_carrier")
        .unwrap()
        .id;

    assert_eq!(start.caged_cat(ground_carrier), None);
    for (id, kind, name, hp) in [
        (petpack, "mon_rabbit", "Clover", 5),
        (cage, "mon_chicken", "Nugget", 5),
        (ground_carrier, "mon_cat", "Whiskers", 9),
    ] {
        let m = start.carried_creature(id).expect("imported occupant");
        assert_eq!(m.kind.id(), kind);
        assert_eq!(m.hp, hp);
        assert_eq!(m.move_debt_hundredths(), 4000);
        assert_eq!(m.attitude(start.player()), MonsterAttitude::Friend);
        assert_eq!(start.pet_display_name(m), Some(name));
    }
    assert_eq!(
        start
            .carried_creature(ground_carrier)
            .unwrap()
            .special_ready_at(SpecialAttack::Scratch),
        Some(600)
    );
    let empty_pack = data().item_definition("petpack").unwrap().weight_for(1);
    assert!(start.dimensions(start.instance(petpack).unwrap()).0 > empty_pack);

    let mut w = resume(&normalized, &start);
    assert_eq!(
        w.pet_display_name(w.carried_creature(petpack).unwrap()),
        Some("Clover")
    );

    // Release Clover from the hand.
    let targets = w.carrier_targets(petpack).unwrap();
    let report = w
        .use_item_at(petpack, capture_slot(&w, petpack), targets[0].at)
        .unwrap();
    assert_eq!(report.outcome, CarrierOutcome::Released);
    assert!(w.carried_creature(petpack).is_none());
    assert_eq!(
        w.monsters()
            .iter()
            .find(|m| m.kind.id() == "mon_rabbit")
            .unwrap()
            .move_debt_hundredths(),
        4000
    );

    // Unload chicken_cage from backpack and release Nugget.
    w.take_out(cage).unwrap();
    let targets = w.carrier_targets(cage).unwrap();
    let report = w
        .use_item_at(cage, capture_slot(&w, cage), targets[0].at)
        .unwrap();
    assert_eq!(report.outcome, CarrierOutcome::Released);
    assert!(w.carried_creature(cage).is_none());

    // Pick up pet_carrier from the ground and release Whiskers.
    assert_eq!(w.instance(ground_carrier).unwrap().position, Some(EAST));
    assert!(matches!(
        w.apply(Action::Pickup(ground_carrier)),
        Outcome::PickedUp(_)
    ));
    let targets = w.carrier_targets(ground_carrier).unwrap();
    let report = w
        .use_item_at(
            ground_carrier,
            capture_slot(&w, ground_carrier),
            targets[0].at,
        )
        .unwrap();
    assert_eq!(report.outcome, CarrierOutcome::Released);
    assert!(w.carried_creature(ground_carrier).is_none());

    assert_eq!(w.monsters().len(), 3);
    for (kind, name, hp) in [
        ("mon_rabbit", "Clover", 5),
        ("mon_chicken", "Nugget", 5),
        ("mon_cat", "Whiskers", 9),
    ] {
        let m = w
            .monsters()
            .iter()
            .find(|m| m.kind.id() == kind)
            .expect("released animal");
        assert_eq!(m.hp, hp);
        if kind == "mon_cat" {
            assert_eq!(m.move_debt_hundredths(), 4000);
        }
        assert_eq!(m.attitude(w.player()), MonsterAttitude::Friend);
        assert_eq!(w.pet_display_name(m), Some(name));
        let armor = w.pet_armor(m).expect("released animal armor");
        assert!(armor.equipped);
        assert_eq!(armor.kind.as_deref(), Some("kevlar_armor_medium_quadruped"));
        let bag = w.pet_bag(m).expect("released animal bag");
        assert!(bag.equipped);
        assert_eq!(bag.kind.as_deref(), Some("backpack"));
    }
    let mut slots: Vec<_> = w.monsters().iter().map(|m| m.slot()).collect();
    slots.sort_unstable();
    slots.dedup();
    assert_eq!(slots.len(), 3);
    assert_eq!(
        w.dimensions(w.instance(petpack).unwrap()).0,
        empty_pack,
        "released carrier returns to empty mass"
    );
    let after = resume(&normalized, &w);
    assert_eq!(after.monsters().len(), 3);
    assert!(after.carried_creature(petpack).is_none());
    assert!(after.carried_creature(cage).is_none());
    assert!(after.carried_creature(ground_carrier).is_none());
}

/// Checks a ground carrier saved on a parked lower floor.
/// Why: `Items::register_ground` offsets incoming ground item IDs, so
/// `pending_carriers` must shift identically or attach to the wrong item.
/// How: place an occupied `pet_carrier` on z = -1, import, descend stairs,
/// pick up the carrier, and release the cat cleanly.
#[test]
fn parked_floor_ground_carrier_survives_zone_id_offset_and_releases() {
    use crt_core::overmap::Vertical;
    let cat = animal_json("mon_cat", "Cellar", 8, json!({}));
    let files = native_column();
    edit_native(&files, "test.sav", |s| s["active_monsters"] = json!([]));
    let lower = files.0.join("maps/-1.-1.-1/-1.-1.-1.map");
    let mut row: Value = serde_json::from_slice(&fs::read(&lower).unwrap()).unwrap();
    row[0]["items"] = json!([6, 5, [carrier_item("pet_carrier", &cat)]]);
    fs::write(lower, row.to_string()).unwrap();

    let save = files.load().unwrap();
    let mut w = world_with_carriers(&save);
    assert!(w.monsters().is_empty());
    let before = resume(&save, &w);
    w.travel_native(Vertical::Down).unwrap();
    let carrier = w
        .instances()
        .find(|it| w.item_id(it.kind) == "pet_carrier")
        .unwrap()
        .id;
    let m = w.carried_creature(carrier).expect("cellar occupant");
    assert_eq!(m.hp, 8);
    assert_eq!(w.pet_display_name(m), Some("Cellar"));
    let pos = w.instance(carrier).unwrap().position.unwrap();
    assert_eq!(pos, EAST);
    assert!(matches!(
        w.apply(Action::Pickup(carrier)),
        Outcome::PickedUp(_)
    ));
    let targets = w.carrier_targets(carrier).unwrap();
    w.use_item_at(carrier, capture_slot(&w, carrier), targets[0].at)
        .unwrap();
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(w.monsters()[0].hp, 8);
    assert!(before.monsters().is_empty());
}

/// Checks import-time refusals for invalid species, malformed/oversized JSON,
/// nested carriers, oversized creatures, non-carrier holders, quest tags on
/// general carriers, non-empty contents, and pre-feature waves.
/// Why: broken carrier payloads must fail the entire import safely rather
/// than dropping creatures or corrupting item state.
#[test]
fn carrier_import_rejects_bad_species_json_size_and_nested_carriers() {
    let bad_cases: Vec<(&str, Value)> = vec![
        (
            "unknown species",
            carrier_item(
                "pet_carrier",
                &animal_json("mon_no_such_beast", "X", 5, json!({})),
            ),
        ),
        (
            "broken json",
            json!({"typeid": "pet_carrier", "item_vars": {"contained_json": "{broken"}}),
        ),
        (
            "non-string json",
            json!({"typeid": "pet_carrier", "item_vars": {"contained_json": 123}}),
        ),
        (
            "oversized json",
            json!({"typeid": "pet_carrier", "item_vars": {"contained_json": " ".repeat(256 * 1024 + 1)}}),
        ),
        (
            "nested carrier",
            carrier_item(
                "pet_carrier",
                &animal_json(
                    "mon_cat",
                    "Nest",
                    8,
                    json!({"inv": [{"typeid": "chicken_cage", "item_vars": {"contained_json": "{}"}}]}),
                ),
            ),
        ),
        (
            "oversized creature",
            carrier_item(
                "chicken_cage",
                &animal_json("mon_cow", "Big", 10, json!({})),
            ),
        ),
        (
            "non-carrier item",
            carrier_item("backpack", &animal_json("mon_cat", "Bad", 8, json!({}))),
        ),
        (
            "mission on non-quest carrier",
            carrier_item(
                "pet_carrier",
                &animal_json("mon_cat", "Quest", 8, json!({"mission_id": 7})),
            ),
        ),
        (
            "occupied carrier with contents",
            json!({
                "typeid": "pet_carrier",
                "item_vars": {"contained_json": animal_json("mon_cat", "Full", 8, json!({})).to_string()},
                "contents": {"items": [{"typeid": "rock"}]}
            }),
        ),
        (
            "name without json",
            json!({"typeid": "pet_carrier", "item_vars": {"contained_name": "Ghost"}}),
        ),
    ];
    for (label, item) in bad_cases {
        let files = native_column();
        edit_native(&files, "test.sav", |s| {
            s["active_monsters"] = json!([]);
            s["player"]["inv"] = json!([item]);
        });
        assert!(files.load().is_err(), "{label} must be refused");
    }

    // Older wave (before ANIMAL_CARRIER_IMPORT) must keep refusing non-quest carriers.
    let (files, ..) = carrier_files();
    let save = files.load().unwrap();
    let mut raw = serde_json::to_value(&save).unwrap();
    rewind(&mut raw, "0.209.0");
    let old: BnSave = serde_json::from_value(raw).unwrap();
    assert!(old.validate().is_err());
    assert!(old.build_nearby(data()).is_err());
}

/// Checks normalized `BnSave` tampering after the original BN files are gone.
/// Why: `validate` and `build_nearby` must reject duplicate slots, invalid
/// species/size, quest mission IDs, or zero HP in `carried_animals`.
#[test]
fn carrier_import_rechecks_normalized_records() {
    let (files, ..) = carrier_files();
    let save = files.load().unwrap();
    let base = serde_json::to_value(&save).unwrap();
    assert_eq!(base["carried_animals"].as_array().unwrap().len(), 3);

    for (ptr, val) in [
        ("/carried_animals/0/animal/hp", json!(0)),
        ("/carried_animals/0/animal/state/kind", json!("mon_cow")),
        (
            "/carried_animals/0/place",
            base["carried_animals"][1]["place"].clone(),
        ),
    ] {
        let mut copy = base.clone();
        *copy.pointer_mut(ptr).unwrap() = val;
        let edited: BnSave = serde_json::from_value(copy).unwrap();
        assert!(
            edited.validate().is_err() || edited.build_nearby(data()).is_err(),
            "{ptr} must be refused"
        );
    }
    let mut copy = base.clone();
    copy["carried_animals"][0]["animal"]["state"]["mission"] = json!([7, [0, 0, 0]]);
    let edited: BnSave = serde_json::from_value(copy).unwrap();
    assert!(
        edited.validate().is_err() || edited.build_nearby(data()).is_err(),
        "mission on carried animal must be refused"
    );
}
