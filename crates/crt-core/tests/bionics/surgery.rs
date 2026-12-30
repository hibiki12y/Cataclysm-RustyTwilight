//! Exercise BN's actual operation equipment, CBM difficulties and fuel data.
use super::*;
use crt_core::BodyPart;

fn clinic(seed: u64, int: u8, implants: &[&str], power: u64) -> World<'static> {
    let mut w = setup(data());
    w.seed_combat(seed);
    w.enable_surgery(implants, power, int).unwrap();
    for id in ["autodoc", "autodoc_couch", "anesthetic_kit"] {
        w.place_single_by_id(p(1), id).unwrap();
    }
    w
}
fn reload(source: &World, mut fresh: World<'static>) -> World<'static> {
    fresh
        .restore_snapshot(&source.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(source), saved(&fresh));
    fresh
}

/// An Autodoc needs a couch and enough actual anesthetic charges. Two
/// partly used kits can jointly cover exactly one difficulty-two operation.
#[test]
fn equipment_and_partial_kits_are_atomic() {
    let mut w = setup(data());
    w.seed_combat(4);
    w.enable_surgery(&[], 0, 8).unwrap();
    let cbm = w
        .give_starting_item(data().item_kind("bio_flashlight").unwrap())
        .unwrap();
    let a = w.place_single_by_id(p(1), "anesthetic_kit").unwrap();
    w.set_initial_charge(a, 80).unwrap();
    w.place_single_by_id(p(1), "autodoc").unwrap();
    let before = saved(&w);
    assert!(w.install_bionic(cbm).is_err());
    assert_eq!(before, saved(&w));
    w.place_single_by_id(p(1), "autodoc_couch").unwrap();
    let p1 = w.surgery_preview("bio_flashlight", false).unwrap();
    assert_eq!(
        (p1.chance, p1.anesthesia, p1.available, p1.moves),
        (20, 84, 80, 240_000)
    );
    assert!(p1.station && p1.compatible);
    let before = saved(&w);
    assert!(w.install_bionic(cbm).is_err());
    assert_eq!(before, saved(&w));
    let b = w.place_single_by_id(p(1), "anesthetic_kit").unwrap();
    w.set_initial_charge(b, 4).unwrap();
    assert!(w.install_bionic(cbm).unwrap());
    assert!(w.last_surgery().unwrap().success);
    assert_eq!((w.tool_charges(a), w.tool_charges(b)), (Some(0), Some(0)));
    assert!(w.instance(cbm).is_none());
    assert!(w.has_bionic("bio_flashlight"));
    assert_eq!(w.elapsed_moves(), 240_000);
}

/// A major complication adds a real faulty implant without undoing the
/// installation. Replaying the history rejects altered rolls and free CBMs.
#[test]
fn complications_and_history_are_reproducible() {
    let start = || clinic(7, 8, &["bio_power_storage"], 0);
    let mut w = start();
    let id = carry(&mut w, "bio_flashlight");
    assert!(w.install_bionic(id).unwrap());
    let r = w.last_surgery().unwrap();
    assert!(!r.success && w.has_bionic(&r.id) && w.has_bionic(r.fault.as_deref().unwrap()));
    assert_eq!(r.roll, 95);
    assert_eq!(w.instance(id), None);
    let mut other = reload(&w, start());
    for (path, value) in [
        ("/bionics/surgery/history/0/roll", json!(0)),
        ("/bionics/surgery/history/0/fault", Value::Null),
        ("/bionics/surgery/history/0/end", json!(42)),
        ("/bionics/surgery/rolls", json!(0)),
        ("/bionics/surgery/rules", json!(0)),
        ("/bionics/installed/bio_flashlight", json!(2)),
    ] {
        let mut bad = saved(&w);
        *bad.pointer_mut(path).unwrap() = value;
        let mut fresh = start();
        let before = saved(&fresh);
        assert!(
            fresh
                .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
                .is_err(),
            "{path}"
        );
        assert_eq!(before, saved(&fresh));
    }
    for who in [&mut w, &mut other] {
        let op = who.uninstall_bionic("bio_flashlight").unwrap().unwrap();
        assert!(!op.success && op.damage > 0 && who.has_bionic("bio_flashlight"));
        let head = who.injuries().unwrap().part(BodyPart::Head);
        assert_eq!(head.hp + op.damage, head.max_hp);
    }
    assert_eq!(saved(&w), saved(&other));
    reload(&w, start());
}

/// Successful removal of one original storage unit clamps power. Its
/// unsterilized physical copy cannot immediately be reinstalled after reload.
#[test]
fn removal_returns_one_nonsterile_module() {
    let start = || clinic(4, 20, &["bio_power_storage", "bio_power_storage"], 199_500);
    let mut w = start();
    let r = w.uninstall_bionic("bio_power_storage").unwrap().unwrap();
    assert!(r.success && r.removal);
    assert_eq!(r.anesthesia, 40);
    assert_eq!(
        (w.bionic_power_j(), w.bionic_capacity_j()),
        (100_000, 100_000)
    );
    let id = r.recovered.unwrap();
    assert_eq!(w.instance(id).unwrap().position, Some(w.player()));
    assert!(matches!(w.apply(Pickup(id)), Outcome::PickedUp(_)));
    let mut other = reload(&w, start());
    assert!(other.nonsterile_cbm(id));
    assert!(other.implant_item(id).is_none());
    assert!(other.install_bionic(id).is_err());
    assert_eq!(saved(&w), saved(&other));
}

/// A civilian's failed removal leaves a working device attached. A trained
/// operator with analgesic wiring needs no anesthetic and removes a fault as scrap.
#[test]
fn failure_hurts_the_operated_part_and_faults_return_scrap() {
    let mut w = clinic(7, 8, &["bio_flashlight"], 0);
    let op = w.uninstall_bionic("bio_flashlight").unwrap().unwrap();
    assert_eq!((op.success, op.anesthesia, op.recovered), (false, 80, None));
    assert!(w.has_bionic("bio_flashlight") && op.damage >= 5);
    assert!(w.injuries().unwrap().pain() > 0);
    let mut w = clinic(4, 20, &["bio_painkiller", "bio_ankles"], 0);
    let op = w.uninstall_bionic("bio_ankles").unwrap().unwrap();
    assert_eq!(op.anesthesia, 0);
    let it = w.instance(op.recovered.unwrap()).unwrap();
    assert_eq!(w.item_id(it.kind), "burnt_out_bionic");
    assert!(!w.nonsterile_cbm(it.id));
}

/// A nearby attacker interrupts before any operation rolls or anesthesia
/// charges are spent. The uninstalled physical object remains available.
#[test]
fn attack_interrupts_operation_without_spending_supplies() {
    let mut w = clinic(4, 20, &[], 0);
    let id = carry(&mut w, "bio_flashlight");
    w.spawn_enemy(p(1), crt_core::ZombieKind::Basic).unwrap();
    let start = w.elapsed_moves();
    assert!(!w.install_bionic(id).unwrap());
    assert!(w.elapsed_moves() - start < 240_000 && w.last_surgery().is_none());
    assert!(w.instance(id).is_some() && !w.has_bionic("bio_flashlight"));
    assert_eq!(
        w.surgery_preview("bio_flashlight", false)
            .unwrap()
            .available,
        3000
    );
}

/// Checks that a zombie in sight does not break off an operation: the patient
/// sleeps and the anesthetic is spent before the first cut, as in BN. The
/// zombie stands behind glass that it cannot break. In a game of release
/// 0.211.0 the sight of it still ends the work and spends nothing.
#[test]
fn an_operation_goes_on_while_a_zombie_looks_in() {
    let theatre = |wave| {
        let map: MapSpec = serde_json::from_value(json!({"rows":["...G.........G."],
            "fill_ter":"t_grass","terrain":{"G":"t_reinforced_glass"}}))
        .unwrap();
        let mut w = World::new(map.build(data()).unwrap(), p(0)).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.seed_combat(4);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_mobility(0).unwrap();
        w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
        w.enable_surgery(&[], 0, 20).unwrap();
        for id in ["autodoc", "autodoc_couch", "anesthetic_kit"] {
            w.place_single_by_id(p(1), id).unwrap();
        }
        let id = carry(&mut w, "bio_flashlight");
        w.spawn_enemy(p(4), crt_core::ZombieKind::Basic).unwrap();
        (w, id)
    };
    let left = |w: &World| {
        let kit = |it: &crt_core::ItemInstance| w.item_id(it.kind) == "anesthetic_kit";
        w.tool_charges(w.instances().find(kit).unwrap().id)
    };
    let (mut w, id) = theatre(Wave::CURRENT);
    let start = w.elapsed_moves();
    assert!(w.install_bionic(id).unwrap() && w.has_bionic("bio_flashlight"));
    assert_eq!(w.elapsed_moves() - start, 240_000);
    assert_eq!((left(&w), w.monsters().len()), (Some(3000 - 84), 1));

    let (mut old, id) = theatre(Wave::of_release("0.211.0").unwrap());
    assert!(!old.install_bionic(id).unwrap());
    assert_eq!(left(&old), Some(3000));
}

/// The two installed converters draw whole liquid charges at their own
/// efficiencies. Inherited fuel data, empty bottles and fractional room survive.
#[test]
fn liquid_fuel_conserves_energy_and_physical_containers() {
    for (id, device, unit) in [
        ("chem_ethanol", "bio_ethanol", 12_000),
        ("denat_alcohol", "bio_ethanol", 12_000),
        ("chem_methanol", "bio_ethanol", 7_800),
        ("gasoline", "bio_fuel_cell_gasoline", 8_550),
    ] {
        let start = || clinic(4, 20, &["bio_power_storage", device], 99_999 - 2 * unit);
        let mut w = start();
        let bottle = w.place_single_by_id(p(1), "flask_glass").unwrap();
        let liquid = w
            .place_liquid(bottle, data().item_kind(id).unwrap(), 3)
            .unwrap();
        assert!(w.fuel_bionics(bottle, 1).is_err());
        w.apply(Pickup(bottle));
        assert_eq!(w.liquid_fuel_j(bottle), Some(unit as u32));
        assert_eq!(w.fuel_bionics(bottle, 10).unwrap(), 2);
        assert_eq!(w.bionic_power_j(), 99_999);
        let mut other = reload(&w, start());
        assert_eq!(other.contents(bottle).unwrap().id, liquid);
        assert_eq!(other.contents(bottle).unwrap().charges, 1);
        assert!(other.fuel_bionics(bottle, 1).is_err());
        assert_eq!(saved(&w), saved(&other));
    }
}

/// A grid cable competes with battery charging for the local generator
/// and cannot borrow power from an unlimited scenario charger.
#[test]
fn cable_uses_only_stored_grid_energy() {
    let spec: MapSpec = serde_json::from_value(json!({"rows":[".CBG"],"fill_ter":"t_floor",
        "furniture":{"C":"f_charger","B":"f_battery","G":"f_grid_plut_generator"}}))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), p(0)).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_settlement(Calendar::new(0, 12, 30).unwrap())
        .unwrap();
    w.enable_surgery(&["bio_cable", "bio_power_storage"], 0, 8)
        .unwrap();
    w.set_charger(p(0)).unwrap();
    assert!(w.charge_implant_grid(1).is_err());
    w.advance_time(30_000).unwrap();
    assert_eq!(w.grid().unwrap().stored_kj, 100);
    assert_eq!(w.charge_implant_grid(20).unwrap(), 1);
    assert_eq!(
        (w.grid().unwrap().stored_kj, w.bionic_power_j()),
        (99, 1000)
    );
}

/// The hydraulic boost changes actual carrying capacity and requires
/// the weight implant. Running out of power immediately restores the baseline.
#[test]
fn hydraulics_dependency_and_stat_effects() {
    let mut w = clinic(
        4,
        20,
        &[
            "bio_power_storage",
            "bio_weight",
            "bio_hydraulics",
            "bio_eye_enhancer",
        ],
        20_000,
    );
    let before = saved(&w);
    assert!(w.uninstall_bionic("bio_weight").is_err());
    assert_eq!(before, saved(&w));
    assert_eq!(w.perception(), 10);
    let base = w.load().capacity_mg;
    w.set_bionic("bio_hydraulics", true).unwrap();
    assert_eq!(w.load().capacity_mg, base + 80_000_000);
    w.advance_time(200).unwrap();
    assert_eq!((w.bionic_power_j(), w.load().capacity_mg), (0, base));
    assert!(!w.bionic_active("bio_hydraulics"));
    let w = clinic(
        4,
        20,
        &[
            "bio_power_storage",
            "bio_power_weakness",
            "bio_str_enhancer",
        ],
        75_000,
    );
    assert_eq!(w.load().capacity_mg, 41_000_000);
}

/// Random electrical drains advance only on whole powered seconds.
/// A reload between two partial turns must agree with a single long wait.
#[test]
fn fault_drain_uses_an_independent_clock() {
    let start = || clinic(4, 8, &["bio_power_storage", "bio_drain"], 100_000);
    let mut w = start();
    let mut partial = start();
    partial.advance_time(79_999).unwrap();
    partial = reload(&partial, start());
    partial.advance_time(1_920_001).unwrap();
    w.advance_time(2_000_000).unwrap();
    assert_eq!(saved(&w), saved(&partial));
    assert!(w.bionic_power_j() < 100_000);
}

/// An upgrade kit requires a matching port and uses the kit's own lower
/// difficulty. Completion replaces the base port exactly once after a reload.
#[test]
fn cable_upgrade_preserves_its_physical_source() {
    let mut without = clinic(4, 20, &[], 0);
    let kit = carry(&mut without, "bio_cable_upgrade");
    assert!(without.install_bionic(kit).is_err());
    assert!(without.instance(kit).is_some());
    let start = || clinic(4, 20, &["bio_cable"], 0);
    let mut w = start();
    let id = carry(&mut w, "bio_cable_upgrade");
    assert_eq!(
        w.surgery_preview("bio_cable_upgrade", false)
            .unwrap()
            .difficulty,
        7
    );
    assert_eq!(
        w.surgery_preview("bio_cable_mkII", false)
            .unwrap()
            .difficulty,
        9
    );
    assert!(w.install_bionic(id).unwrap());
    assert!(w.has_bionic("bio_cable_mkII") && !w.has_bionic("bio_cable"));
    assert_eq!(
        w.last_surgery().unwrap().source.as_deref(),
        Some("bio_cable_upgrade")
    );
    reload(&w, start());
}

/// A physical Autodoc and couch remain on the map when walking onto the
/// supply shelf. Its lighter, consumable anesthesia kit can be picked up.
#[test]
fn automatic_pickup_leaves_the_operating_station_in_place() {
    let start = || clinic(4, 8, &[], 0);
    let mut w = start();
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert!(w.at_autodoc());
    assert_eq!(w.items_at(p(1)).len(), 2);
    assert_eq!(w.count(data().item_kind("anesthetic_kit").unwrap()), 1);
    assert_eq!(w.load().weight_mg, 100_000);
    reload(&w, start());
}

/// Two adjacent furniture tiles are a working clinic without loose tools.
/// Lack of a couch or anesthesia should still block the very same procedure.
#[test]
fn real_autodoc_furniture_and_couch_are_recognized() {
    let spec: MapSpec = serde_json::from_value(json!({"rows":[".A",".C"],"fill_ter":"t_floor",
        "furniture":{"A":"f_autodoc","C":"f_autodoc_couch"}}))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), p(0)).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_surgery(&["bio_painkiller"], 0, 20).unwrap();
    let id = w
        .give_starting_item(data().item_kind("bio_flashlight").unwrap())
        .unwrap();
    assert!(w.at_autodoc());
    assert!(w.install_bionic(id).unwrap());
    assert_eq!(w.last_surgery().unwrap().anesthesia, 0);
}
