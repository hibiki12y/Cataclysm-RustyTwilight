//! Extended CBMs use the BN catalog, physical charges and the normal clock.
use crt_core::{
    Action, BnSave, BodyPart, Calendar, Catalog, Direction, FieldKind, MapSpec, Outcome, Point,
    Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut d = Catalog::load_for_mission(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap();
        d.enable_implant_rules();
        d
    })
}
fn p(x: u16) -> Point {
    Point { x, y: 0 }
}
fn blank() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..............."],"fill_ter":"t_floor"})).unwrap();
    World::new(spec.build(data()).unwrap(), p(0)).unwrap()
}
fn start(ids: &[&str], power: u64) -> World<'static> {
    start_in(None, ids, power)
}
fn start_in(wave: Option<Wave>, ids: &[&str], power: u64) -> World<'static> {
    let mut w = blank();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(data())).unwrap();
    w.seed_combat(4);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    w.enable_surgery(ids, power, 20).unwrap();
    w
}
fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn resume(mut w: World<'static>, source: &World) -> World<'static> {
    w.restore_snapshot(&source.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&w), save(source));
    w
}

/// The sheet counts nine points per razor hand. Switch CQB on and off to
/// verify that the five-level floor affects both combat ratings without training.
#[test]
fn combat_ratings_follow_razors_and_cqb() {
    let mut w = start_in(
        Some(Wave::CURRENT),
        &["bio_razors", "bio_power_storage_mkII", "bio_cqb"],
        100_000,
    );
    let dodge = w.effective_dodge();
    assert_eq!(w.empty_hand_base_damage(), 18);
    w.set_bionic("bio_cqb", true).unwrap();
    assert_eq!(w.empty_hand_base_damage(), 23);
    assert_eq!(w.effective_dodge(), dodge + 5.);
    w.set_bionic("bio_cqb", false).unwrap();
    assert_eq!(w.empty_hand_base_damage(), 18);
    assert_eq!(w.effective_dodge(), dodge);
}

/// A physical cell loses only the requested charges, and switching a loaded
/// generator never grants power before its first crossed second.
#[test]
fn charged_cells_and_tanks_are_independent() {
    let make = || start(&["bio_power_storage", "bio_batteries"], 0);
    let mut w = make();
    let id = w
        .give_starting_item(data().item_kind("light_battery_cell").unwrap())
        .unwrap();
    w.set_initial_charge(id, 12).unwrap();
    assert!(w.set_bionic("bio_batteries", true).is_err());
    assert_eq!(w.fuel_bionics(id, 8).unwrap(), 8);
    assert_eq!(w.battery(id).unwrap().charges, 4);
    assert_eq!(w.implant_fuel().unwrap()["battery"], 8);
    w.set_bionic("bio_batteries", true).unwrap();
    assert_eq!(w.bionic_power_j(), 0);
    let mut w = resume(make(), &w);
    w.advance_time(100).unwrap();
    assert_eq!(w.bionic_power_j(), 0);
    w.advance_time(300).unwrap();
    assert_eq!(w.bionic_power_j(), 3000);
    let mut copy = resume(make(), &w);
    w.advance_time(600).unwrap();
    for _ in 0..6 {
        copy.advance_time(100).unwrap();
    }
    assert_eq!(w.bionic_power_j(), 8000);
    assert!(!w.bionic_active("bio_batteries"));
    assert!(w.implant_fuel().unwrap().is_empty());
    assert_eq!(save(&w), save(&copy));
    let mut bad = save(&w);
    bad["bionics"]["devices"]["fuel"]["battery"] = json!(2001);
    assert!(make()
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .is_err());
}

/// An exothermic generator preserves the next portion if the reserve is
/// almost full, and does not duplicate the flask or its remaining liquid.
#[test]
fn ethanol_heat_and_full_bank() {
    let make = || start(&["bio_power_storage", "bio_ethanol"], 80000);
    let mut w = make();
    let flask = w.place_single_by_id(p(1), "flask_glass").unwrap();
    let liquid = w
        .place_liquid(flask, data().item_kind("chem_ethanol").unwrap(), 5)
        .unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(flask)),
        Outcome::PickedUp(_)
    ));
    assert_eq!(w.fuel_bionics(flask, 3).unwrap(), 3);
    w.set_bionic("bio_ethanol", true).unwrap();
    w.advance_time(300).unwrap();
    assert_eq!(w.bionic_power_j(), 92000);
    assert_eq!(w.implant_fuel().unwrap()["chem_ethanol"], 2);
    assert!(!w.bionic_active("bio_ethanol"));
    assert_eq!(w.contents(flask).unwrap().id, liquid);
    assert_eq!(w.contents(flask).unwrap().charges, 2);
    assert!(w.implant_heat() > 0);
    let mut copy = resume(make(), &w);
    copy.advance_time(13000).unwrap();
    assert_eq!(copy.implant_heat(), 0);
}

/// Only walking generates ratchet power. Metabolic generation consumes
/// exactly one real calorie for 1046 J before the next needs tick.
#[test]
fn walking_and_metabolic_sources() {
    let make = || {
        start(
            &["bio_power_storage", "bio_metabolics", "bio_torsionratchet"],
            0,
        )
    };
    let mut w = make();
    w.advance_time(200).unwrap();
    assert_eq!(w.bionic_power_j(), 0);
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    assert_eq!(w.bionic_power_j(), 6);
    w.set_bionic("bio_torsionratchet", true).unwrap();
    w.apply(Action::Step(Direction::East));
    assert_eq!(w.bionic_power_j(), 131);
    w.set_bionic("bio_metabolics", true).unwrap();
    let calories = w.needs().unwrap().stored_kcal;
    w.advance_time(200).unwrap();
    assert_eq!(calories - w.needs().unwrap().stored_kcal, 1);
    assert_eq!(w.bionic_power_j(), 1177);
    resume(make(), &w);
}

/// Verify ongoing power draw, protection and gas removal through actual
/// environmental ticks instead of directly changing exposure counters.
#[test]
fn gas_and_heat_protection_use_power() {
    let mut w = start(
        &["bio_power_storage", "bio_heatsink", "bio_gas_remover"],
        80000,
    );
    w.add_field(p(0), FieldKind::Fire, 2).unwrap();
    w.add_field(p(2), FieldKind::ToxicGas, 3).unwrap();
    w.set_bionic("bio_heatsink", true).unwrap();
    w.set_bionic("bio_gas_remover", true).unwrap();
    let torso = w.injuries().unwrap().part(BodyPart::Torso).hp;
    w.advance_time(300).unwrap();
    assert_eq!(w.field_at(p(2), FieldKind::ToxicGas), 0);
    assert_eq!(w.injuries().unwrap().part(BodyPart::Torso).hp, torso);
    assert_eq!(w.bionic_power_j(), 56000);
    w.set_bionic("bio_heatsink", false).unwrap();
    w.advance_time(100).unwrap();
    assert!(w.injuries().unwrap().part(BodyPart::Torso).hp < torso);
}

/// Repair nanobots pay energy and calories for each genuinely damaged
/// part. The clock continues from the second before a repair after reload.
#[test]
fn nanobots_use_the_repair_clock() {
    let make = || start(&["bio_power_storage", "bio_nanobots"], 30000);
    let mut w = make();
    w.injure(BodyPart::ArmL, 14).unwrap();
    w.set_bionic("bio_nanobots", true).unwrap();
    w.advance_time(11900).unwrap();
    let mut copy = resume(make(), &w);
    let hp = copy.injuries().unwrap().part(BodyPart::ArmL).hp;
    let calories = copy.needs().unwrap().stored_kcal;
    copy.advance_time(100).unwrap();
    assert_eq!(copy.injuries().unwrap().part(BodyPart::ArmL).hp, hp + 1);
    assert_eq!(copy.bionic_power_j(), 26700);
    assert_eq!(copy.needs().unwrap().stored_kcal, calories - 5);
}

/// Import BN's string-valued fuel stock, ignore unrelated character values,
/// and reject multiple fuels whose combined amount overfills one tank.
#[test]
fn native_internal_fuel_and_running_generator() {
    let mut native = json!({"turn":90062,"player":{"name":"Bionic traveller","abs_pos":[0,0,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":7654,"stored_calories":17500,"values":{"chem_ethanol":"3","other":"none"},"my_bionics":[{"id":"bio_power_storage"},{"id":"bio_ethanol","powered":true}],"power_level":"1 kJ","max_power_level":"100 kJ"}});
    for part in BodyPart::MAIN {
        native["player"]["body"][part.id()] = json!({"hp_cur":84,"hp_max":84});
    }
    let save = BnSave::parse(&format!("# version 30\n{native}"), data()).unwrap();
    let make = || {
        let mut w = blank();
        w.import_bn_save(&save).unwrap();
        w
    };
    let mut w = make();
    assert!(w.bionic_active("bio_ethanol"));
    assert_eq!(w.bionic_power_j(), 1000);
    w.advance_time(100).unwrap();
    assert_eq!(w.bionic_power_j(), 13000);
    assert_eq!(w.implant_fuel().unwrap()["chem_ethanol"], 2);
    resume(make(), &w);
    native["player"]["values"]["chem_methanol"] = json!("498");
    assert!(BnSave::parse(&format!("# version 30\n{native}"), data()).is_err());
}

fn trained_clinic() -> World<'static> {
    clinic_in(None)
}
fn clinic_in(wave: Option<Wave>) -> World<'static> {
    let mut w = start_in(wave, &["bio_power_storage", "bio_power_storage"], 0);
    let mut profile = crt_core::character::CharacterProfile::valley(w.survivor().unwrap(), 0);
    profile
        .skills
        .extend([("firstaid".to_owned(), 6), ("electronics".to_owned(), 3)]);
    w.enable_training(&profile).unwrap();
    w
}

/// Away from the station an experienced operator can remove one storage
/// CBM, sterilize it with real chemicals and reinstall the same object.
#[test]
fn reuse_one_recovered_cbm() {
    let mut w = trained_clinic();
    let preview = w.surgery_preview("bio_power_storage", true).unwrap();
    assert!(preview.manual && !preview.station);
    assert_eq!(preview.anesthesia, 0);
    let report = w.uninstall_bionic("bio_power_storage").unwrap().unwrap();
    assert!(report.success && report.manual);
    let id = report.recovered.unwrap();
    w.apply(Action::Pickup(id));
    assert!(w.nonsterile_cbm(id));
    let before = save(&w);
    assert!(w.sterilize_cbm(id).is_err());
    assert_eq!(save(&w), before);
    let pouch = w.place_single_by_id(p(1), "bag_plastic").unwrap();
    w.apply(Action::Pickup(pouch));
    let flask = w.place_single_by_id(p(1), "jug_plastic").unwrap();
    w.place_liquid(flask, data().item_kind("chem_formaldehyde").unwrap(), 2)
        .unwrap();
    assert_eq!(w.sterilization_preview(id).unwrap().0, "chemical");
    assert!(w.sterilize_cbm(id).unwrap());
    assert!(w.instance(pouch).is_none());
    assert_eq!(w.contents(flask).unwrap().charges, 1);
    let mut copy = resume(trained_clinic(), &w);
    assert!(!copy.nonsterile_cbm(id));
    assert!(copy.sterilize_cbm(id).is_err());
    assert!(copy.install_bionic(id).unwrap());
    assert_eq!(copy.bionic_capacity_j(), 200000);
    assert!(copy.instance(id).is_none());
    resume(trained_clinic(), &copy);
    let mut bad = save(&w);
    bad["bionics"]["surgery"]["sterilized"][id.to_string()]["end"] = json!(0);
    assert!(trained_clinic()
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .is_err());
}

/// Checks that a new game installs a recovered CBM again after sterilizing it.
/// One comes from an operation and one carries the fault of a dissection. A
/// save must keep both ready. In a game of release 0.214.0 the obsolete
/// `fault_bionic_salvaged` keeps the first one out for good.
#[test]
fn a_sterilized_cbm_can_be_installed_again() {
    let recover = |w: &mut World<'static>| {
        for id in ["autodoc", "autodoc_couch", "anesthetic_kit"] {
            w.place_single_by_id(p(1), id).unwrap();
        }
        let report = w.uninstall_bionic("bio_power_storage").unwrap().unwrap();
        let id = report.recovered.unwrap();
        w.apply(Action::Pickup(id));
        for _ in 0..2 {
            let pouch = w.place_single_by_id(p(1), "bag_plastic").unwrap();
            w.apply(Action::Pickup(pouch));
        }
        let flask = w.place_single_by_id(p(1), "jug_plastic").unwrap();
        w.place_liquid(flask, data().item_kind("chem_formaldehyde").unwrap(), 2)
            .unwrap();
        id
    };
    let new = Some(Wave::CURRENT);
    let mut w = clinic_in(new);
    let first = recover(&mut w);
    let second = w.place_single_by_id(p(1), "bio_power_storage").unwrap();
    w.apply(Action::Pickup(second));
    w.update_item_state(second, |s| {
        s.faults.insert("fault_bionic_nonsterile".into());
    })
    .unwrap();
    for id in [first, second] {
        assert!(w.faults_of(id).iter().eq(["fault_bionic_nonsterile"]));
        assert!(w.nonsterile_cbm(id) && w.implant_item(id).is_none());
        assert!(w.sterilize_cbm(id).unwrap());
    }
    let again = resume(clinic_in(new), &w);
    for id in [first, second] {
        assert!(!again.nonsterile_cbm(id) && again.implant_item(id).is_some());
    }

    let mut old = clinic_in(Some(Wave::of_release("0.214.0").unwrap()));
    let id = recover(&mut old);
    assert!(old.sterilize_cbm(id).unwrap());
    assert!(old.faults_of(id).contains("fault_bionic_salvaged"));
    assert!(old.implant_item(id).is_none());
}

/// Checks that a survivor with the trait `INFRESIST` installs a CBM that is
/// not sterile, as its description promises, and that the operation survives
/// a save. Without the trait, or with the rules of 0.218.0, it is refused.
#[test]
fn an_infection_immune_survivor_installs_a_dirty_cbm() {
    let clinic = |wave, traits: &[&str]| {
        let mut w = clinic_in(Some(wave));
        w.enable_mutations(traits).unwrap();
        w
    };
    let dirty = |w: &mut World<'static>| {
        for id in ["autodoc", "autodoc_couch", "anesthetic_kit"] {
            w.place_single_by_id(p(1), id).unwrap();
        }
        let id = w.place_single_by_id(p(1), "bio_power_storage").unwrap();
        w.apply(Action::Pickup(id));
        w.update_item_state(id, |s| {
            s.faults.insert("fault_bionic_nonsterile".into());
        })
        .unwrap();
        id
    };
    let before = Wave::of_release("0.218.0").unwrap();
    for (wave, traits) in [(Wave::CURRENT, &[][..]), (before, &["INFRESIST"])] {
        let mut w = clinic(wave, traits);
        let id = dirty(&mut w);
        assert!(w.implant_item(id).is_none() && w.install_bionic(id).is_err());
    }
    let immune = || clinic(Wave::CURRENT, &["INFRESIST"]);
    let mut w = immune();
    let id = dirty(&mut w);
    assert!(w.nonsterile_cbm(id), "it can still be sterilized");
    assert!(w.install_bionic(id).unwrap());
    let report = w.last_surgery().unwrap();
    assert!(!report.removal);
    if report.success {
        assert!(w.instance(id).is_none());
    }
    resume(immune(), &w);
}

/// A portable autoclave must spend a real 5000-charge battery, exactly
/// eight water portions and one pouch without consuming the water jug.
#[test]
fn portable_autoclave_uses_exact_supplies() {
    let make = || {
        let mut w = trained_clinic();
        let battery = w
            .place_single_by_id(p(1), "medium_storage_battery")
            .unwrap();
        w.set_initial_charge(battery, 5500).unwrap();
        w.place_single_by_id(p(1), "autoclave").unwrap();
        let jug = w.place_single_by_id(p(1), "jug_plastic").unwrap();
        w.place_liquid(jug, data().item_kind("water_clean").unwrap(), 9)
            .unwrap();
        let pouch = w.place_single_by_id(p(1), "pouch_autoclave").unwrap();
        (w, battery, jug, pouch)
    };
    let (mut w, battery, jug, pouch) = make();
    let id = w
        .uninstall_bionic("bio_power_storage")
        .unwrap()
        .unwrap()
        .recovered
        .unwrap();
    w.apply(Action::Pickup(id));
    w.apply(Action::Pickup(pouch));
    assert_eq!(w.sterilization_preview(id).unwrap().0, "autoclave");
    assert!(w.sterilize_cbm(id).unwrap());
    assert_eq!(w.battery(battery).unwrap().charges, 500);
    assert_eq!(w.contents(jug).unwrap().charges, 1);
    assert_eq!(w.pack_charges(pouch), Some(24));
    resume(make().0, &w);
}

/// Only a living, adjacent follower helps with the procedure. The record
/// must still point to the same registered NPC after restoring a checkpoint.
#[test]
fn follower_assists_manual_surgery() {
    use crt_core::community::NpcAction;
    let community = data().community_catalog().unwrap();
    let make = || {
        let mut w = start(&["bio_power_storage"], 0);
        w.enable_community(community).unwrap();
        w.spawn_npc("survivor_camper", p(1)).unwrap();
        w
    };
    let mut w = make();
    let before = w.surgery_preview("bio_power_storage", true).unwrap();
    assert!(before.assistant.is_none());
    w.interact_npc(1, NpcAction::Follow).unwrap();
    let after = w.surgery_preview("bio_power_storage", true).unwrap();
    assert_eq!(after.assistant, Some(1));
    assert!(after.chance > before.chance);
    let event = w.uninstall_bionic("bio_power_storage").unwrap().unwrap();
    assert_eq!(event.assistant, Some(1));
    resume(make(), &w);
}

/// The blade, claws and wire use their BN melee records without creating
/// a droppable copy. Extending another weapon or equipping a bat must fail.
#[test]
fn implant_weapons_are_not_inventory() {
    let make = || start(&["bio_power_storage", "bio_monowire", "bio_blade"], 5000);
    let mut w = make();
    let bat = w
        .give_starting_item(data().item_kind("bat").unwrap())
        .unwrap();
    let damage = w.attack_damage();
    w.set_bionic("bio_monowire", true).unwrap();
    assert_eq!(w.bionic_power_j(), 4950);
    assert_eq!(w.weapon(), data().item_kind("bio_wire_weapon"));
    assert_eq!(w.weapon_instance(), None);
    assert!(w.reach() > 1 && w.attack_damage() > damage);
    assert!(w.set_bionic("bio_blade", true).is_err());
    assert_eq!(w.gear_change(bat), Outcome::HandsBusy);
    let mut copy = resume(make(), &w);
    copy.set_bionic("bio_monowire", false).unwrap();
    assert_eq!(copy.weapon(), None);
    assert_eq!(copy.count(data().item_kind("bio_wire_weapon").unwrap()), 0);
    assert!(matches!(copy.gear_change(bat), Outcome::Wielded(_)));
    copy.apply(Action::ToggleInstance(bat));
    assert!(copy.set_bionic("bio_blade", true).is_err());
    copy.apply(Action::ToggleInstance(bat));
    copy.set_bionic("bio_blade", true).unwrap();
    assert_eq!(copy.weapon(), data().item_kind("bio_blade_weapon"));
    let mut claws = start(&["bio_power_storage", "bio_claws"], 500);
    claws.set_bionic("bio_claws", true).unwrap();
    assert!(claws.attack_damage() > damage);
}

/// Physical tools and CBM tools share the requirement planner. Check two
/// charge groups against one reserve and verify failure leaves it untouched.
#[test]
fn integrated_tools_share_one_reserve() {
    use crt_core::crafting::{Component, Quality, Requirements};
    let recipes = data().recipe_catalog().unwrap();
    let mut w = start(
        &["bio_power_storage", "bio_tools", "bio_surgical_razor"],
        8000,
    );
    let tool = Component {
        id: "toolset".into(),
        count: 4,
        recoverable: false,
    };
    let req = Requirements {
        components: vec![],
        tools: vec![vec![tool.clone()], vec![tool]],
        qualities: vec![
            vec![Quality {
                id: "CUT_FINE".into(),
                level: 5,
                amount: 1,
            }],
            vec![Quality {
                id: "HAMMER".into(),
                level: 3,
                amount: 1,
            }],
        ],
    };
    assert!(w.check_requirements(recipes, &req, 1).is_err());
    w.set_bionic("bio_tools", true).unwrap();
    assert_eq!(
        w.check_requirements(recipes, &req, 1).unwrap().implant_j,
        8000
    );
    let before = save(&w);
    assert!(w.consume_requirements(recipes, &req, 2).is_err());
    assert_eq!(before, save(&w));
    let used = w.consume_requirements(recipes, &req, 1).unwrap();
    assert_eq!(used.implant_j, 8000);
    assert!(used.tools.is_empty() && used.reusable.is_empty());
    assert_eq!(w.bionic_power_j(), 0);
}

/// A charged finger lighter must pay its original activation energy on
/// actual firewood, without consuming a second charge on invalid ignition.
#[test]
fn finger_lighter_uses_existing_firewood_path() {
    let mut w = start(&["bio_power_storage", "bio_lighter"], 2000);
    w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    w.place_single_by_id(p(1), "stick").unwrap();
    w.ignite_at(p(1)).unwrap();
    assert_eq!(w.field_at(p(1), FieldKind::Fire), 1);
    assert_eq!(w.bionic_power_j(), 1000);
    assert!(w.ignite_at(p(1)).is_err());
    assert_eq!(w.bionic_power_j(), 1000);
}

/// Each physical plutonium charge becomes the correct number of internal
/// charges. Passive power, startup and the first active turn stay distinct.
#[test]
fn reactor_multipliers_and_passive_power() {
    for (module, ratio, passive) in [("bio_reactor", 1000, 50), ("bio_advreactor", 1500, 75)] {
        let make = || start(&["bio_power_storage", module], 0);
        let mut w = make();
        let id = w
            .give_starting_item(data().item_kind("plut_cell").unwrap())
            .unwrap();
        assert_eq!(w.reactor_fuel(id), Some((ratio, 10000)));
        assert_eq!(w.fuel_bionics(id, 2).unwrap(), 2);
        assert_eq!(w.pack_charges(id), Some(3));
        assert_eq!(w.implant_fuel().unwrap()["plut_cell"], ratio * 2);
        assert_eq!(w.bionic_power_j(), passive);
        w.set_bionic(module, true).unwrap();
        w.advance_time(100).unwrap();
        assert_eq!(w.bionic_power_j(), passive);
        let mut copy = resume(make(), &w);
        copy.advance_time(100).unwrap();
        assert_eq!(copy.bionic_power_j(), passive + 10000);
        assert_eq!(copy.implant_fuel().unwrap()["plut_cell"], ratio * 2 - 1);
    }
}

/// BN saves record the charge timer and auto-start threshold separately
/// from power. A deployed blade in the weapon slot is only a projection.
#[test]
fn native_timers_and_weapon_survive_transfer() {
    let mut native = json!({"turn":90062,"player":{"name":"Transfer","str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":7654,"stored_calories":17500,"values":{"battery":5,"chem_ethanol":"1"},"weapon":{"typeid":"bio_blade_weapon"},"my_bionics":[{"id":"bio_power_storage"},{"id":"bio_batteries","powered":true,"charge":1},{"id":"bio_ethanol","auto_start_threshold":0.25},{"id":"bio_blade","powered":true}],"power_level":"20 kJ","max_power_level":"100 kJ"}});
    let import = |v: &Value| BnSave::parse(&format!("# version 30\n{v}"), data());
    let original = import(&native).unwrap();
    let make = || {
        let mut w = blank();
        w.import_bn_save(&original).unwrap();
        w
    };
    let mut w = make();
    assert_eq!(w.weapon(), data().item_kind("bio_blade_weapon"));
    assert_eq!(w.weapon_instance(), None);
    assert_eq!(w.count(w.weapon().unwrap()), 0);
    w.advance_time(100).unwrap();
    assert!(w.bionic_active("bio_ethanol"));
    assert_eq!(w.bionic_power_j(), 20000);
    let mut copy = resume(make(), &w);
    copy.advance_time(100).unwrap();
    assert_eq!(copy.bionic_power_j(), 33000);
    assert_eq!(copy.implant_fuel().unwrap()["battery"], 4);
    assert!(!copy.implant_fuel().unwrap().contains_key("chem_ethanol"));
    native["player"]["my_bionics"][2]["auto_start_threshold"] = json!(1.1);
    assert!(import(&native).is_err());
    native["player"]["my_bionics"][2]["auto_start_threshold"] = json!(0.25);
    native["player"]["weapon"]["typeid"] = json!("bat");
    assert!(import(&native).is_err());
}

/// With seed four, the first draw divisible by 360 occurs at second 485.
/// The other three faults first trigger at 1371. Save one second earlier
/// to check the actual event, its timestamp and deterministic replay.
#[test]
fn faulty_implants_use_the_saved_malfunction_stream() {
    for (id, turn) in [
        ("bio_dis_acid", 1371),
        ("bio_noise", 1371),
        ("bio_leaky", 485),
        ("bio_sleepy", 1371),
    ] {
        let make = || {
            let mut w = start(&[id], 0);
            w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
            w
        };
        let mut w = make();
        w.advance_time((turn - 1) * 100).unwrap();
        let mut copy = resume(make(), &w);
        let hp = w.injuries().unwrap().part(BodyPart::Torso).hp;
        let n = w.needs().unwrap().clone();
        w.advance_time(100).unwrap();
        copy.advance_time(100).unwrap();
        assert_eq!(save(&copy), save(&w));
        match id {
            "bio_dis_acid" => assert_eq!(w.injuries().unwrap().part(BodyPart::Torso).hp, hp - 1),
            "bio_noise" => assert!(w.sound_at(p(0)) > 50),
            "bio_leaky" => assert_eq!(w.needs().unwrap().health, n.health - 1),
            _ => assert_eq!(w.needs().unwrap().fatigue, n.fatigue + 1),
        }
        resume(make(), &w);
    }
}

/// With the attack selector enabled, the extended blade uses the same
/// BN profile as its preview and cannot leave a selected attack after
/// retraction. Restore from a fresh world on either side of that change.
#[test]
fn physical_attack_selection_does_not_outlive_an_implant() {
    let make = || {
        let mut w = start(&["bio_power_storage", "bio_blade"], 5000);
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_weapon_attacks().unwrap();
        w
    };
    let mut w = make();
    w.set_bionic("bio_blade", true).unwrap();
    w.set_weapon_attack(Some("STRIKE")).unwrap();
    let cut = w
        .selected_weapon_attack()
        .unwrap()
        .unit(crt_core::DamageType::Cut)
        .unwrap();
    assert_eq!((cut.amount, cut.penetration), (36, 28));
    let mut copy = resume(make(), &w);
    assert!(copy.weapon_instance().is_none());
    copy.set_bionic("bio_blade", false).unwrap();
    assert!(copy.selected_weapon_attack().is_none());
    assert_eq!(resume(make(), &copy).weapon(), None);
}

/// Free controls must reload before the first turn without minting fuel.
/// Compare the old empty record and each allowed threshold on a battery pack.
#[test]
fn implant_settings_reload_at_turn_zero() {
    let make = || start(&["bio_power_storage", "bio_batteries"], 0);
    let mut w = make();
    let old = save(&w);
    assert!(old["bionics"].get("hidden").is_none());
    assert!(old["bionics"]["devices"].get("waste_fuel").is_none());
    assert!(w.toggle_bionic_fuel_saving("bio_power_storage").is_err());
    assert!(w
        .set_bionic_auto_start("bio_power_storage", Some(0))
        .is_err());
    assert!(w.toggle_bionic_sprite("bio_ethanol").is_err());
    assert!(w.set_bionic_auto_start("bio_batteries", Some(100)).is_err());
    assert_eq!(old, save(&w));
    w.toggle_bionic_sprite("bio_power_storage").unwrap();
    w.toggle_bionic_fuel_saving("bio_batteries").unwrap();
    for n in [0, 25, 50, 75, 99] {
        w.set_bionic_auto_start("bio_batteries", Some(n)).unwrap();
        w = resume(make(), &w);
        assert_eq!(w.bionic_auto_start("bio_batteries"), Some(n));
        assert_eq!(w.bionic_fuel_saving("bio_batteries"), Some(false));
        assert!(!w.bionic_sprite_visible("bio_power_storage"));
        assert!(w.bionic_sprite_visible("bio_batteries"));
        assert_eq!(w.elapsed_moves(), 0);
    }
    for (path, value) in [
        ("/bionics/hidden", json!(["bio_ethanol"])),
        ("/bionics/devices/waste_fuel", json!(["bio_power_storage"])),
        ("/bionics/devices/auto_start", json!({"bio_batteries": 7})),
        ("/bionics/devices/fuel", json!({"battery": 1})),
    ] {
        let mut bad = save(&w);
        *bad.pointer_mut(path).unwrap() = value;
        assert!(
            make()
                .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
                .is_err(),
            "{path}"
        );
    }
    w.set_bionic_auto_start("bio_batteries", None).unwrap();
    w.toggle_bionic_sprite("bio_power_storage").unwrap();
    w.toggle_bionic_fuel_saving("bio_batteries").unwrap();
    assert_eq!(old, save(&resume(make(), &w)));
}

/// At the threshold a fueled CBM starts, then uses a charge on the next tick.
/// Turning fuel saving off burns even a charge that only partly fits.
#[test]
fn implant_controls_change_generation_and_preserve_native_flags() {
    let native = json!({"turn":90062,"player":{"name":"Jin","str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":7654,"stored_calories":17500,"values":{"battery":"3"},"my_bionics":[{"id":"bio_power_storage"},{"id":"bio_batteries","show_sprite":false,"bionic_tags":["SAFE_FUEL_OFF"]}],"power_level":"99 kJ","max_power_level":"100 kJ"}});
    let source = BnSave::parse(&format!("# version 30\n{native}"), data()).unwrap();
    let make = || {
        let mut w = blank();
        w.import_bn_save(&source).unwrap();
        w
    };
    let mut w = make();
    let id = "bio_batteries";
    assert!(!w.bionic_sprite_visible(id));
    assert_eq!(w.bionic_fuel_saving(id), Some(false));
    w.set_bionic_auto_start(id, Some(75)).unwrap();
    w.advance_time(100).unwrap();
    assert!(!w.bionic_active(id));
    w.set_bionic_auto_start(id, Some(99)).unwrap();
    w.advance_time(100).unwrap();
    assert!(w.bionic_active(id));
    assert_eq!(w.implant_fuel().unwrap()["battery"], 3);
    w.advance_time(100).unwrap();
    assert_eq!(w.bionic_power_j(), 100_000);
    let mut safe = resume(make(), &w);
    safe.toggle_bionic_fuel_saving(id).unwrap();
    w.advance_time(100).unwrap();
    safe.advance_time(100).unwrap();
    assert!(w.bionic_active(id));
    assert!(!safe.bionic_active(id));
    assert_eq!(w.bionic_power_j(), 100_000);
    assert_eq!(w.implant_fuel().unwrap()["battery"], 1);
    assert_eq!(safe.implant_fuel().unwrap()["battery"], 2);
}

/// Starting at zero must work for movement-powered CBMs without generating
/// while stationary. Wait with an empty ratchet, reload it, then take a step.
#[test]
fn a_ratchet_starts_on_a_tick_but_generates_only_on_a_step() {
    let make = || start(&["bio_power_storage", "bio_torsionratchet"], 0);
    let mut w = make();
    w.set_bionic_auto_start("bio_torsionratchet", Some(0))
        .unwrap();
    w.advance_time(200).unwrap();
    assert!(w.bionic_active("bio_torsionratchet"));
    assert_eq!(w.bionic_power_j(), 0);
    let mut w = resume(make(), &w);
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    assert_eq!(w.bionic_power_j(), 125);
}

/// A remote generator starts only with a real source. Compare two copies
/// next to a grid charger after filling the last kilojoule of CBM capacity.
#[test]
fn cable_settings_control_real_grid_draw() {
    let make = || {
        let spec: MapSpec = serde_json::from_value(json!({"rows":[".CBG"],"fill_ter":"t_floor",
            "furniture":{"C":"f_charger","B":"f_battery","G":"f_grid_plut_generator"}}))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), p(0)).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_settlement(Calendar::new(0, 12, 30).unwrap())
            .unwrap();
        w.enable_surgery(&["bio_cable", "bio_power_storage"], 99_000, 8)
            .unwrap();
        w
    };
    let mut w = make();
    let id = "bio_cable";
    assert!(w.set_bionic(id, true).is_err());
    w.advance_time(30_000).unwrap();
    assert_eq!(w.grid().unwrap().stored_kj, 100);
    w.set_bionic_auto_start(id, Some(99)).unwrap();
    w.advance_time(100).unwrap();
    assert!(w.bionic_active(id));
    let mut waste = resume(make(), &w);
    waste.toggle_bionic_fuel_saving(id).unwrap();
    w.advance_time(200).unwrap();
    waste.advance_time(200).unwrap();
    assert_eq!(
        (w.bionic_power_j(), w.grid().unwrap().stored_kj),
        (100_000, 99)
    );
    assert_eq!(
        (waste.bionic_power_j(), waste.grid().unwrap().stored_kj),
        (100_000, 98)
    );
    assert!(!w.bionic_active(id));
    assert!(waste.bionic_active(id));
}
