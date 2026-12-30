//! A garment is one physical item even when it covers several body parts.

use crt_core::{
    character::CharacterOptions, Action, BodyPart, Calendar, Catalog, Direction, Item, MapSpec,
    Outcome, Point, Side, Survivor, Wave, WearDenial, World,
};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

const START: Point = Point { x: 0, y: 0 };
const SUPPLIES: Point = Point { x: 1, y: 0 };

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        Catalog::load_for_mission(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}

fn create<'a>(data: &'a Catalog, ids: &[&str], manual: bool) -> World<'a> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), START).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.set_manual_pickup(manual);
    for id in ids {
        w.place_single_by_id(SUPPLIES, id).unwrap();
    }
    if !manual {
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    }
    w
}

fn dress(w: &mut World, id: u64) {
    let kind = w.instance(id).unwrap().kind;
    assert_eq!(w.apply(Action::ToggleInstance(id)), Outcome::Worn(kind));
}

/// A shirt, pants and helmet share the regular layer on different body
/// parts. The vest and jacket add storage and burden only where they fit.
#[test]
fn clothing_projects_only_its_own_encumbrance_and_pockets() {
    let data = catalog();
    let items = [
        "striped_shirt",
        "striped_pants",
        "helmet_army",
        "jacket_leather",
        "kevlar",
        "striped_shirt",
    ];
    for order in [[1, 2, 3, 4, 5], [5, 4, 3, 2, 1]] {
        let mut w = create(data, &items, false);
        let weight = w.load().weight_mg;
        for id in order {
            dress(&mut w, id);
        }
        assert_eq!(w.armor(), Some(Item::Jacket));
        assert_eq!(w.armor_instance(), Some(4));
        assert_eq!(w.worn_armor_ids().count(), 5);
        assert_eq!(w.load().weight_mg, weight);
        let mut storage = 0;
        for (i, &name) in items[..5].iter().enumerate() {
            let kind = data.item_kind(name).unwrap();
            assert_eq!(w.armor_damage(i as u64 + 1), Some(0));
            storage += data.definition_for_item(kind).unwrap().storage_ml;
        }
        assert_eq!(w.load().storage_ml, storage);
        assert_eq!(w.load().volume_ml, w.dimensions(w.instance(6).unwrap()).1);
        assert_eq!(w.protection(), 19);
        assert_eq!(w.clothing_encumbrance(BodyPart::LegL), 5);
        assert_eq!(w.clothing_encumbrance(BodyPart::LegR), 5);
        let shirt = w.armor_stats(w.instance(1).unwrap().kind).unwrap();
        assert_eq!(
            w.arm_encumbrance(Side::Left),
            15 + u32::from(shirt.encumbrance)
        );
        assert_eq!(
            w.clothing_encumbrance(BodyPart::Torso),
            25 + u32::from(shirt.encumbrance)
        );
        let old = w.load();
        dress(&mut w, 6);
        assert!(!w.instance(1).unwrap().equipped);
        assert!((2..=6).all(|id| w.instance(id).unwrap().equipped));
        assert_eq!(w.load(), old);
        assert_eq!(
            w.apply(Action::ToggleInstance(4)),
            Outcome::Removed(Item::Jacket)
        );
        assert_eq!(w.armor(), data.item_kind("striped_shirt"));
        assert_eq!(
            w.apply(Action::ToggleInstance(6)),
            Outcome::Removed(data.item_kind("striped_shirt").unwrap())
        );
        assert_eq!(w.armor(), Some(Item::Kevlar));
        assert!(!w.jacket_equipped());
    }
}

/// When a new suit covers both the shirt and trousers, capacity must be
/// checked for both displaced pieces before either one is taken off.
#[test]
fn overlapping_suit_checks_storage_before_replacing_two_garments() {
    let data=Catalog::from_json(&json!([
        {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
        {"type":"ARMOR","id":"shirt","covers":"torso","material_thickness":1,"coverage":90,"weight":"250 g","volume":"500 ml","storage":"200 ml"},
        {"type":"ARMOR","id":"pants","copy-from":"shirt","covers":"legs","storage":"300 ml"},
        {"type":"ARMOR","id":"suit","copy-from":"shirt","covers":["torso","legs"],"storage":"900 ml"},
        {"type":"ARMOR","id":"coat","copy-from":"shirt","flags":["OUTER"],"storage":"100 ml"}
    ]).to_string()).unwrap();
    let mut w = create(&data, &["shirt", "pants", "suit", "coat"], true);
    for id in 1..=3 {
        assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    }
    assert_eq!(w.worn_armor_ids().collect::<Vec<_>>(), [1, 2]);
    let before = w.load();
    assert_eq!((before.storage_ml, before.volume_ml), (500, 500));
    let now = w.elapsed_moves();
    assert_eq!(w.gear_change(3), Outcome::NoStorage);
    assert_eq!(w.apply(Action::ToggleInstance(3)), Outcome::NoStorage);
    assert_eq!(w.elapsed_moves(), now);
    assert_eq!(w.load(), before);
    assert!(matches!(w.apply(Action::Pickup(4)), Outcome::PickedUp(_)));
    assert!(w.instance(4).unwrap().equipped);
    dress(&mut w, 3);
    assert_eq!(w.worn_armor_ids().collect::<Vec<_>>(), [4, 3]);
    assert_eq!((w.load().storage_ml, w.load().volume_ml), (1000, 1000));
    assert_eq!(
        w.apply(Action::Drop {
            id: 4,
            count: 1,
            position: START
        }),
        Outcome::NoStorage
    );
    assert!(w.instance(4).unwrap().equipped);
}

/// Equip the middle unit of a three-copy ground batch and drop it. The
/// remaining copies must still have separate, usable ids after splitting.
#[test]
fn armor_in_a_batch_keeps_the_selected_number_after_a_drop() {
    let mut w = create(catalog(), &[], true);
    w.place_item_by_id(SUPPLIES, "striped_pants", 3).unwrap();
    assert!(matches!(w.apply(Action::Pickup(2)), Outcome::PickedUp(_)));
    assert_eq!(w.worn_armor_ids().collect::<Vec<_>>(), [2]);
    assert_eq!(w.armor_instance(), None);
    assert!(matches!(
        w.apply(Action::Drop {
            id: 2,
            count: 1,
            position: START
        }),
        Outcome::Dropped(_)
    ));
    assert_eq!(w.worn_armor_ids().count(), 0);
    assert_eq!(w.instance(2).unwrap().position, Some(START));
    for id in [1, 3] {
        assert_eq!(w.instance(id).unwrap().position, Some(SUPPLIES));
        assert!(!w.instance(id).unwrap().equipped);
    }
}

/// A zero-bash blade is a melee weapon under the new rules only. Wear
/// follows the actual blade while swapping copies or dropping it on the floor.
#[test]
fn a_pure_stabbing_weapon_tracks_its_own_wear() {
    let data = catalog();
    let scalpel = data.item_kind("scalpel").unwrap();
    assert!(data.weapon_stats(scalpel).is_none());
    let mut w = create(data, &["scalpel", "scalpel"], false);
    assert_eq!(
        w.apply(Action::ToggleInstance(2)),
        Outcome::Wielded(scalpel)
    );
    assert_eq!(w.weapon_stats(scalpel).unwrap().bashing, 0);
    assert!(w.wear_chance(scalpel).is_some());
    assert_eq!(w.damage_weapon(2), Some(false));
    assert_eq!(w.weapon_condition(2).unwrap().level, 1);
    assert_eq!(w.weapon_condition(1).unwrap().level, 0);
    assert_eq!(
        w.apply(Action::Drop {
            id: 2,
            count: 1,
            position: START
        }),
        Outcome::Dropped(scalpel)
    );
    assert_eq!(
        w.apply(Action::ToggleGear(scalpel)),
        Outcome::Wielded(scalpel)
    );
    assert_eq!(w.weapon_instance(), Some(1));
    assert_eq!(w.weapon_condition(2).unwrap().damage, 1);
}

/// What: a survivor of a new game layers gloves across starting gear, manual
/// wearing, reordering and snapshot restore, while released waves keep the
/// single glove slot. Why: `layered_gloves` previously required an imported
/// inventory, leaving new soldiers with unworn tactical gloves and displacing
/// liners when worn. How: dress a `soldier` with thermoregulation enabled in
/// `Wave::CURRENT`, `0.210.0` and `0.213.0`, toggle and reorder the gloves, verify
/// `MAX_WORN_PER_TYPE`, and round-trip a snapshot.
#[test]
fn new_games_layer_gloves_while_released_waves_keep_the_single_slot() {
    let data = catalog();
    let characters = data.character_catalog().unwrap();
    let options = CharacterOptions {
        scenario: "evacuee".to_owned(),
        profession: "soldier".to_owned(),
        freeform: true,
        ..Default::default()
    };
    let profile = characters.create(data, &options, 42).unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    let setup = |wave: Wave| {
        let mut w = World::new(spec.build(data).unwrap(), START).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_manual_pickup(true);
        w.set_survivor(profile.survivor(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_environment(Calendar::default(), 42).unwrap();
        w.enable_thermoregulation().unwrap();
        w.equip_profile(&profile).unwrap();
        w
    };
    let find = |w: &World<'_>, name: &str| {
        w.instances()
            .find(|it| w.item_id(it.kind) == name)
            .unwrap()
            .id
    };

    let mut w = setup(Wave::CURRENT);
    let liner = find(&w, "gloves_liner");
    let outer = find(&w, "gloves_tactical");
    assert!(w.instance(liner).unwrap().equipped);
    assert!(w.instance(outer).unwrap().equipped);
    assert_eq!(w.gloves_instance(), Some(outer));
    let both_burden = w.hand_encumbrance(Side::Left);
    assert!(both_burden > 0);

    // Removing and re-wearing the outer pair keeps the liner worn.
    let outer_kind = w.instance(outer).unwrap().kind;
    assert_eq!(
        w.apply(Action::ToggleInstance(outer)),
        Outcome::Removed(outer_kind)
    );
    assert!(w.instance(liner).unwrap().equipped);
    assert!(!w.instance(outer).unwrap().equipped);
    assert_eq!(w.gloves_instance(), Some(liner));
    assert!(w.hand_encumbrance(Side::Left) < both_burden);
    assert_eq!(
        w.apply(Action::ToggleInstance(outer)),
        Outcome::Worn(outer_kind)
    );
    assert!(w.instance(liner).unwrap().equipped);
    assert!(w.instance(outer).unwrap().equipped);
    assert_eq!(w.gloves_instance(), Some(outer));
    assert_eq!(w.hand_encumbrance(Side::Left), both_burden);

    // Reordering and snapshot restore keep both pairs and the chosen order.
    let liner_pos = w.armor_order().iter().position(|&id| id == liner).unwrap();
    let outer_pos = w.armor_order().iter().position(|&id| id == outer).unwrap();
    assert!(liner_pos < outer_pos);
    while w.gloves_instance() != Some(liner) {
        assert!(w.move_armor(liner, true));
    }
    let mut restored = setup(Wave::CURRENT);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_vec(&restored.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
    );
    assert_eq!(restored.gloves_instance(), Some(liner));
    assert!(restored.instance(outer).unwrap().equipped);

    // BN allows two pairs of the same glove type, and refuses a third.
    let extra1 = w.place_single_by_id(SUPPLIES, "gloves_tactical").unwrap();
    let extra2 = w.place_single_by_id(SUPPLIES, "gloves_tactical").unwrap();
    assert_eq!(
        w.apply(Action::Pickup(extra1)),
        Outcome::PickedUp(outer_kind)
    );
    assert_eq!(
        w.apply(Action::Pickup(extra2)),
        Outcome::PickedUp(outer_kind)
    );
    assert_eq!(
        w.apply(Action::ToggleInstance(extra1)),
        Outcome::Worn(outer_kind)
    );
    assert_eq!(w.wear_denial(extra2), Some(WearDenial::OnlyOne));
    assert_eq!(w.apply(Action::ToggleInstance(extra2)), Outcome::Blocked);

    // Released waves keep the single glove slot for games that are no import.
    for release in ["0.210.0", "0.213.0"] {
        let mut old = setup(Wave::of_release(release).unwrap());
        let old_liner = find(&old, "gloves_liner");
        let old_outer = find(&old, "gloves_tactical");
        assert!(old.instance(old_liner).unwrap().equipped);
        assert!(!old.instance(old_outer).unwrap().equipped);
        assert_eq!(old.gloves_instance(), Some(old_liner));
        assert_eq!(
            old.apply(Action::ToggleInstance(old_outer)),
            Outcome::Worn(outer_kind)
        );
        assert!(!old.instance(old_liner).unwrap().equipped);
        assert!(old.instance(old_outer).unwrap().equipped);
        assert_eq!(old.gloves_instance(), Some(old_outer));
    }
}
