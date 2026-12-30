//! The survival implants and the faulty implants of wave 3, with BN's numbers.
use super::{carry, p, saved};
use crt_core::{
    character::{CharacterProfile, MoraleSubject},
    Action, BnSave, BodyPart, Calendar, Catalog, CombatCondition, Direction, Dose, MapSpec, Point,
    SignKind, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path, sync::OnceLock};

const SECOND: u32 = 100;
const DEVICES: [&str; 9] = [
    "bio_blood_filter",
    "bio_water_extractor",
    "bio_recycler",
    "bio_purifier",
    "bio_purifier_active",
    "bio_radscrubber",
    "bio_leukocyte",
    "bio_itchy",
    "bio_stiff",
];
const DATA_FAULTS: [&str; 8] = [
    "bio_nostril",
    "bio_pokedeye",
    "bio_stiff",
    "bio_thumbs",
    "bio_deformity",
    "bio_voice",
    "bio_grossfood",
    "bio_sleep_shutdown",
];

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let mut d = Catalog::load_for_mission(&root).unwrap();
        d.enable_implant_rules();
        d
    })
}
fn older() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

/// A campaign up to the point where implants are chosen.
#[derive(Clone, Copy)]
struct Setup {
    wave: Wave,
    hour: u8,
    traits: &'static [&'static str],
}
impl Default for Setup {
    fn default() -> Self {
        Self {
            wave: Wave::CURRENT,
            hour: 12,
            traits: &[],
        }
    }
}

fn blank(setup: Setup) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..............."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), p(0)).unwrap();
    w.enable_wave(setup.wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    let calendar = Calendar::new(0, setup.hour, 14).unwrap();
    w.enable_environment(calendar, 42).unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    if !setup.traits.is_empty() {
        w.enable_mutations(setup.traits).unwrap();
    }
    w
}
fn start(setup: Setup, ids: &[&str], power: u64) -> World<'static> {
    let mut w = blank(setup);
    w.enable_surgery(ids, power, 8).unwrap();
    w
}
fn game(ids: &[&str], power: u64) -> World<'static> {
    let mut ids = ids.to_vec();
    ids.insert(0, "bio_power_storage");
    start(Setup::default(), &ids, power)
}
/// Load the saved text, so that nothing that is not saved comes along.
fn resume(mut fresh: World<'static>, source: &World) -> World<'static> {
    fresh
        .restore_snapshot(
            &serde_json::from_value(saved(source)).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(saved(&fresh), saved(source));
    fresh
}
fn refused(mut fresh: World<'static>, value: Value) -> bool {
    let snapshot = serde_json::from_value(value).unwrap();
    fresh
        .restore_snapshot(&snapshot, |_| unreachable!())
        .is_err()
}
fn wait(w: &mut World, seconds: u32) {
    w.advance_time(seconds * SECOND).unwrap();
}
fn dose(w: &mut World, id: &str, seconds: u32, part: Option<&str>) {
    let dose = Dose {
        id,
        seconds,
        part,
        intensity: 0,
    };
    w.take_dose(dose).unwrap();
}
fn has_effect(w: &World, id: &str) -> bool {
    w.native_modifiers().any(|e| e.id == id)
}

/// Each new device is an implant of a surgical game of the new rules and of
/// no older one, while an old device stays supported in both. The included
/// module of the purifier comes with it.
#[test]
fn support_by_table_and_wave() {
    for wave in [older(), Wave::CURRENT] {
        let new = wave == Wave::CURRENT;
        let setup = Setup {
            wave,
            ..Default::default()
        };
        for id in DEVICES {
            let mut w = blank(setup);
            assert_eq!(w.enable_surgery(&[id], 0, 8).is_ok(), new, "{id}");
            let b = data().bionic(id).unwrap();
            assert_eq!(data().bionic_support(b, Some(wave)), new, "{id}");
        }
        let old = data().bionic("bio_batteries").unwrap();
        assert!(data().bionic_support(old, Some(wave)));
    }
    assert_eq!(
        data().with_included(&["bio_purifier"], Some(Wave::CURRENT)),
        ["bio_purifier", "bio_purifier_active"]
    );
    assert_eq!(
        data().with_included(&["bio_purifier"], Some(older())),
        ["bio_purifier"]
    );
}

/// The recycler needs no power and halves the rates of hunger and thirst,
/// which BN's formula gives for a rate of one.
#[test]
fn recycler_halves_hunger_and_thirst() {
    let spent = |ids: &[&str]| {
        let mut w = game(ids, 0);
        let before = w.needs().unwrap().clone();
        wait(&mut w, 24 * 3600);
        let after = w.needs().unwrap();
        (
            before.stored_kcal + before.stomach_kcal - after.stored_kcal - after.stomach_kcal,
            after.thirst - before.thirst,
        )
    };
    let plain = spent(&[]);
    let recycled = spent(&["bio_recycler"]);
    assert!(
        (plain.0 / 2 - recycled.0).abs() <= plain.0 / 20,
        "{plain:?} {recycled:?}"
    );
    assert!(
        (plain.1 / 2 - recycled.1).abs() <= plain.1 / 10,
        "{plain:?} {recycled:?}"
    );
}

/// BN takes 100 J when the active purifier is switched on, nothing in the
/// first second and 10 J in each later one. Without power it goes out and
/// says so.
#[test]
fn switch_power_of_the_purifier() {
    let make = || game(&["bio_purifier", "bio_purifier_active"], 1_000);
    let mut w = make();
    w.set_bionic("bio_purifier_active", true).unwrap();
    assert_eq!((w.bionic_power_j(), w.elapsed_moves()), (900, 0));
    let mut w = resume(make(), &w);
    wait(&mut w, 1);
    assert_eq!(w.bionic_power_j(), 900);
    wait(&mut w, 10);
    assert_eq!(w.bionic_power_j(), 800);
    wait(&mut w, 81);
    assert!(!w.bionic_active("bio_purifier_active"));
    assert_eq!(w.implant_sign().unwrap().kind, SignKind::PoweredDown);
    resume(make(), &w);
}

/// The scrubber takes 10 kJ to start and 10 J per second, and on each full
/// ten minutes of the calendar removes 10 radiation, as BN measured.
#[test]
fn radiation_scrubbing_cycle() {
    let make = || {
        let mut w = blank(Setup::default());
        w.enable_radiation(25).unwrap();
        w.enable_surgery(&["bio_power_storage", "bio_radscrubber"], 100_000, 8)
            .unwrap();
        w
    };
    let mut w = make();
    w.set_bionic("bio_radscrubber", true).unwrap();
    assert_eq!(w.bionic_power_j(), 90_000);
    wait(&mut w, 599);
    assert_eq!(w.exposure().unwrap().radiation, 25);
    let mut split = resume(make(), &w);
    wait(&mut split, 1);
    wait(&mut w, 1);
    assert_eq!(saved(&w), saved(&split));
    assert_eq!(w.exposure().unwrap().radiation, 15);
    assert_eq!(w.bionic_power_j(), 84_010);
    assert_eq!(w.implant_sign().unwrap().second, 600);
    wait(&mut w, 1200);
    assert_eq!(w.exposure().unwrap().radiation, 0);
    assert_eq!(w.bionic_power_j(), 72_010);
}

/// BN's leukocyte breeder: after four half hours a healthy survivor has 1
/// health and a mod near -198, for 35995 J. Without it both stay 0.
#[test]
fn leukocyte_breeder_raises_health() {
    let run = |on: bool| {
        let mut w = game(&["bio_leukocyte"], 100_000);
        if on {
            w.set_bionic("bio_leukocyte", true).unwrap();
        }
        wait(&mut w, 4 * 1800);
        let state = saved(&w)["needs"]["effect_symptoms"].clone();
        (w.needs().unwrap().health, w.bionic_power_j(), state)
    };
    let (health, power, state) = run(true);
    // The first second after the switch is free.
    assert_eq!((health, power), (1, 100_000 - 5 - 7_199 * 5));
    assert_eq!(state["health_target"], -197, "{state}");
    let (health, power, state) = run(false);
    assert_eq!((health, power), (0, 100_000));
    assert_eq!(state["health_target"], 0, "{state}");
}

/// The blood filter costs 600 J and 100 moves, ends BN's list of effects and
/// keeps the others. An older game has no such device.
#[test]
fn blood_filter_cleans_the_blood() {
    let make = || game(&["bio_blood_filter"], 1_000);
    let mut w = make();
    let gone = [
        "drunk",
        "cig",
        "weed_high",
        "datura",
        "visuals",
        "cocaine_high",
        "meth",
    ];
    for id in gone {
        dose(&mut w, id, 1800, None);
    }
    dose(&mut w, "shakes", 1800, None);
    dose(&mut w, "formication", 1800, Some("torso"));
    assert!(gone.iter().all(|&id| has_effect(&w, id)));
    w.filter_blood().unwrap();
    assert_eq!((w.bionic_power_j(), w.elapsed_moves()), (400, 100));
    for id in gone {
        assert!(!has_effect(&w, id), "{id}");
    }
    assert!(has_effect(&w, "shakes") && has_effect(&w, "formication"));
    assert_eq!(w.needs().unwrap().stimulant, 0);
    let mut w = resume(make(), &w);
    assert!(w.filter_blood().is_err(), "400 J are not enough");
}

/// A faulty device acts by chance. Find its first second on a copy, then run
/// a second copy exactly to it, with a save just before.
fn first_event(make: impl Fn() -> World<'static>) -> (World<'static>, u64) {
    let mut probe = make();
    let second = loop {
        wait(&mut probe, 100);
        if let Some(sign) = probe.implant_sign() {
            break sign.second;
        }
        assert!(probe.elapsed_moves() < 500_000 * u64::from(SECOND));
    };
    let mut w = make();
    wait(&mut w, second as u32 - 1);
    assert_eq!(w.implant_sign(), None);
    let mut w = resume(make(), &w);
    wait(&mut w, 1);
    assert_eq!(w.implant_sign().unwrap().second, second);
    resume(make(), &w);
    (w, second)
}

/// BN's spasm: a knockdown of 10 turns, one second of being stunned and one
/// point of pain.
#[test]
fn spasm_knocks_down() {
    let (w, _) = first_event(|| game(&["bio_spasm"], 0));
    assert_eq!(w.implant_sign().unwrap().kind, SignKind::Spasm);
    let conditions = w.combat_conditions();
    assert_eq!(conditions[&CombatCondition::Downed], 1_000);
    assert_eq!(conditions[&CombatCondition::Dazed], 100);
    assert_eq!(w.injuries().unwrap().pain(), 1);
}

/// BN's short circuit: 25 kJ and 300 seconds of shakes. With no more than
/// 25 kJ nothing happens.
#[test]
fn shakes_drain_power() {
    let (w, _) = first_event(|| game(&["bio_shakes"], 100_000));
    assert_eq!(w.bionic_power_j(), 75_000);
    let shakes = w.native_modifiers().find(|e| e.id == "shakes").unwrap();
    assert_eq!((shakes.strength, shakes.dexterity), (-1, -4));
    let mut low = game(&["bio_shakes"], 25_000);
    wait(&mut low, 100_000);
    assert_eq!(low.implant_sign(), None);
    assert_eq!(low.bionic_power_j(), 25_000);
}

/// An itching implant gives 600 seconds of formication on one main part.
#[test]
fn itching() {
    let (w, _) = first_event(|| game(&["bio_itchy"], 0));
    assert_eq!(w.implant_sign().unwrap().kind, SignKind::Itching);
    let itch = w
        .native_modifiers()
        .find(|e| e.id == "formication")
        .unwrap();
    assert_eq!(itch.intelligence, -1);
}

/// Any formication makes the survivor scratch at times, which costs one hit
/// point of the part and BN's pain of the blow.
#[test]
fn scratching() {
    let make = || {
        let mut w = game(&[], 0);
        dose(&mut w, "formication", 30_000, Some("torso"));
        w
    };
    let (mut w, _) = first_event(make);
    assert_eq!(w.implant_sign().unwrap().kind, SignKind::Scratching);
    assert!(w.hp() < make().hp());
    // BN's pain of one point of damage is half of it, so none. Look at the
    // second of each scratch, before pain can wear off.
    let torso = |w: &World| w.injuries().unwrap().part(BodyPart::Torso).hp;
    let mut scratches = 1;
    for _ in 0..25_000 {
        let before = torso(&w);
        wait(&mut w, 1);
        if torso(&w) < before {
            scratches += 1;
            assert_eq!(w.injuries().unwrap().pain(), 0, "scratch {scratches}");
        }
    }
    assert!(scratches >= 6, "{scratches}");
}

/// A tripping implant distorts the sight for 600 seconds.
#[test]
fn trip_gives_visuals() {
    let (w, _) = first_event(|| game(&["bio_trip"], 0));
    assert_eq!(w.implant_sign().unwrap().kind, SignKind::Pixelated);
    assert!(has_effect(&w, "visuals"));
}

/// A discharge needs more than 10 kJ, costs 10 kJ and one point of pain.
#[test]
fn discharge_takes_power() {
    let (w, _) = first_event(|| game(&["bio_dis_shock"], 100_000));
    assert_eq!(w.implant_sign().unwrap().kind, SignKind::Discharged);
    assert_eq!(
        (w.bionic_power_j(), w.injuries().unwrap().pain()),
        (90_000, 1)
    );
}

/// The glowing light costs 1 kJ and lights the square for 300 seconds.
#[test]
fn glow_lights_the_night() {
    let night = Setup {
        hour: 0,
        ..Default::default()
    };
    let make = || {
        let mut w = blank(night);
        w.enable_mobility(0).unwrap();
        w.enable_senses(Calendar::new(0, 0, 14).unwrap()).unwrap();
        w.enable_surgery(&["bio_power_storage", "bio_glowy"], 100_000, 8)
            .unwrap();
        w
    };
    let dark = make().light_at(p(0));
    let (mut w, _) = first_event(make);
    assert_eq!(w.implant_sign().unwrap().kind, SignKind::Glowing);
    assert_eq!(w.bionic_power_j(), 99_000);
    assert!(w.light_at(p(0)) > dark);
    wait(&mut w, 301);
    if !has_effect(&w, "glowy_led") {
        assert_eq!(w.light_at(p(0)), dark);
    }
}

/// The eight faults that are only data burden the body parts by 10, as BN
/// measured, and only under the new rules.
#[test]
fn data_faults_encumber() {
    let w = game(&DATA_FAULTS, 0);
    for part in [
        "eyes", "mouth", "torso", "arm_l", "arm_r", "hand_l", "hand_r", "leg_l", "leg_r", "foot_l",
        "foot_r",
    ] {
        assert_eq!(w.implant_encumbrance(part), 10, "{part}");
    }
    assert_eq!(w.clothing_encumbrance(BodyPart::Torso), 10);
    assert_eq!(game(&[], 0).clothing_encumbrance(BodyPart::Torso), 0);
}

/// Installing the purifier removes asthma for good and brings the active
/// module; the preview tells it. Removing the implant takes the module away
/// and does not give the trait back.
#[test]
fn surgery_of_the_purifier() {
    let setup = Setup {
        traits: &["ASTHMA"],
        ..Default::default()
    };
    let make = || {
        let mut w = start(setup, &["bio_power_storage"], 0);
        for id in ["autodoc", "autodoc_couch", "anesthetic_kit"] {
            w.place_single_by_id(p(1), id).unwrap();
        }
        w
    };
    let mut w = make();
    let cbm = carry(&mut w, "bio_purifier");
    assert!(w.has_mutation("ASTHMA"));
    let preview = w.surgery_preview("bio_purifier", false).unwrap();
    assert_eq!(preview.cancels, ["ASTHMA"]);
    assert!(w.install_bionic(cbm).unwrap());
    assert!(w.has_bionic("bio_purifier") && w.has_bionic("bio_purifier_active"));
    assert!(!w.has_mutation("ASTHMA"));
    let mut w = resume(make(), &w);
    assert!(w.uninstall_bionic("bio_purifier_active").is_err());
}

/// A failed operation can leave one of the new faults under the new rules,
/// and never in an older game, so old records replay unchanged.
#[test]
fn surgery_faults_by_wave() {
    let added: BTreeSet<&str> = DATA_FAULTS
        .into_iter()
        .chain([
            "bio_itchy",
            "bio_shakes",
            "bio_spasm",
            "bio_trip",
            "bio_dis_shock",
            "bio_glowy",
        ])
        .collect();
    let faults = |wave: Wave| {
        let setup = Setup {
            wave,
            ..Default::default()
        };
        let make = move |seed: u64| {
            let mut w = start(setup, &["bio_power_storage"], 0);
            w.seed_combat(seed);
            for id in ["autodoc", "autodoc_couch", "anesthetic_kit"] {
                w.place_single_by_id(p(1), id).unwrap();
            }
            w
        };
        let mut found = BTreeSet::new();
        let mut replayed = false;
        for seed in 0..80 {
            let mut w = make(seed);
            let cbm = carry(&mut w, "bio_flashlight");
            assert!(w.install_bionic(cbm).unwrap());
            if let Some(fault) = w.last_surgery().unwrap().fault.clone() {
                if !replayed {
                    resume(make(seed), &w);
                    replayed = true;
                }
                found.insert(fault);
            }
        }
        found
    };
    let new = faults(Wave::CURRENT);
    assert!(new.iter().any(|f| added.contains(f.as_str())), "{new:?}");
    let old = faults(older());
    assert!(!old.is_empty() && old.iter().all(|f| !added.contains(f.as_str())));
}

/// The sign of a device is checked: it cannot lie in the future, and a game
/// without the rules refuses it.
#[test]
fn altered_saves_are_refused() {
    let make = || game(&["bio_radscrubber"], 100_000);
    let mut w = make();
    w.set_bionic("bio_radscrubber", true).unwrap();
    wait(&mut w, 5);
    let good = saved(&w);
    let mut bad = good.clone();
    bad["bionics"]["sign"] = json!({"kind":"Spasm","second":6});
    assert!(refused(make(), bad));
    let mut bad = good.clone();
    bad["bionics"].as_object_mut().unwrap().remove("support");
    assert!(refused(make(), bad));
    assert!(!refused(make(), good));
}

/// Change the water record of the only body in a save.
fn set_water(value: &mut Value, left: u16) -> bool {
    match value {
        Value::Object(map) => match map.get_mut("water_left") {
            Some(old) => {
                *old = json!(left);
                true
            }
            None => map.values_mut().any(|v| set_water(v, left)),
        },
        Value::Array(list) => list.iter_mut().any(|v| set_water(v, left)),
        _ => false,
    }
}

/// The extractor draws one charge per 500 ml of a body. A partial draw costs
/// 20 kJ and records the rest, and a draw that takes everything is free and
/// leaves no record, as in BN.
#[test]
fn water_from_a_body() {
    let make = || {
        let mut w = game(&["bio_water_extractor"], 100_000);
        w.enable_lifecycle(81).unwrap();
        w.spawn_monster(Point { x: 1, y: 0 }, "mon_pig").unwrap();
        w
    };
    let mut w = make();
    let blade = w
        .give_starting_item(data().item_kind("katana").unwrap())
        .unwrap();
    w.wield_starting_item(blade).unwrap();
    let bottle = carry(&mut w, "bottle_plastic");
    let bucket = carry(&mut w, "bucket");
    for _ in 0..200 {
        if w.monsters().is_empty() {
            break;
        }
        w.apply(Action::Step(Direction::East));
    }
    assert!(w.monsters().is_empty() && w.hp() > 0);
    assert!(w.extract_water(0).is_err(), "the body is one square away");
    w.apply(Action::Step(Direction::East));
    let slot = w.corpses().next().unwrap().slot;
    let power = w.bionic_power_j();
    let drawn = w.extract_water(slot).unwrap();
    assert_eq!(w.contents(bottle).unwrap().charges, drawn);
    assert_eq!(w.bionic_power_j(), power - 20_000);
    let body = w.corpses().next().unwrap();
    assert_eq!(body.water_left, Some(400 - drawn));
    assert!(w.extract_water(slot).is_err(), "the bottle is full");
    let resumed = resume(make(), &w);
    assert_eq!(
        resumed.water_in(resumed.corpses().next().unwrap()),
        400 - drawn
    );
    // BN `consume_liquid` also offers a vessel at the feet, an open one too.
    let position = w.player();
    let said = w.apply(Action::Drop {
        id: bucket,
        count: 1,
        position,
    });
    assert!(matches!(said, crt_core::Outcome::Dropped(_)), "{said:?}");
    let more = w.extract_water(slot).unwrap();
    assert_eq!(w.contents(bucket).unwrap().charges, more);
    let w = resumed;
    for left in [0, 400] {
        let mut bad = saved(&w);
        assert!(set_water(&mut bad, left), "no record to alter");
        assert!(refused(make(), bad), "{left}");
    }
}

/// The purifier seals the mouth by 7 without power and its active module by 8
/// more while it runs, the numbers that BN measured. The eyes get nothing.
#[test]
fn purifier_protects_the_mouth() {
    let make = |ids: &[&str]| {
        let mut w = blank(Setup::default());
        w.enable_thermoregulation().unwrap();
        w.enable_lifecycle(81).unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_fungal_monsters().unwrap();
        w.enable_fungal_infections().unwrap();
        w.enable_surgery(ids, 1_000, 8).unwrap();
        w
    };
    let seal = |w: &World| {
        let p = w.environmental_protection().unwrap();
        (p.mouth, p.eyes)
    };
    assert_eq!(seal(&make(&["bio_power_storage"])), (0, 0));
    let mut w = make(&["bio_power_storage", "bio_purifier", "bio_purifier_active"]);
    assert_eq!(seal(&w), (7, 0));
    w.set_bionic("bio_purifier_active", true).unwrap();
    assert_eq!(seal(&w), (15, 0));
}

/// BN's `mod_pain` does nothing for a survivor with NOPAIN, also for the pain
/// of a faulty implant.
#[test]
fn no_pain_from_a_faulty_implant() {
    let setup = Setup {
        traits: &["NOPAIN"],
        ..Default::default()
    };
    for id in ["bio_spasm", "bio_dis_shock"] {
        let (w, _) = first_event(|| start(setup, &["bio_power_storage", id], 100_000));
        assert_eq!(w.injuries().unwrap().pain(), 0, "{id}");
    }
}

/// BN deletes the trait that a purifier cancels. It stays gone when a
/// purifier that the survivor had from the start is removed.
#[test]
fn a_removed_starting_purifier_keeps_the_trait_gone() {
    let setup = Setup {
        traits: &["ASTHMA"],
        ..Default::default()
    };
    let make = |seed: u64| {
        let ids = ["bio_power_storage", "bio_purifier", "bio_purifier_active"];
        let mut w = start(setup, &ids, 0);
        w.seed_combat(seed);
        let mut profile = CharacterProfile::valley(w.survivor().unwrap(), 0);
        let skills = ["firstaid", "electronics", "computer"];
        profile
            .skills
            .extend(skills.map(|skill| (skill.to_owned(), 8)));
        w.enable_training(&profile).unwrap();
        for id in ["autodoc", "autodoc_couch", "anesthetic_kit"] {
            w.place_single_by_id(p(1), id).unwrap();
        }
        w
    };
    let removed = (0..40).find_map(|seed| {
        let mut w = make(seed);
        assert!(!w.has_mutation("ASTHMA"));
        let done = w.uninstall_bionic("bio_purifier").unwrap()?;
        done.success.then_some((seed, w))
    });
    let (seed, w) = removed.expect("a removal that succeeds");
    assert!(!w.has_bionic("bio_purifier") && !w.has_mutation("ASTHMA"));
    assert!(!resume(make(seed), &w).has_mutation("ASTHMA"));
}

/// A BN survivor with these implants, effects and things.
fn imported(implants: &[&str], effects: &[(&str, u32)], inventory: Value) -> BnSave {
    let modules: Vec<_> = implants.iter().map(|id| json!({ "id": id })).collect();
    let mut rows = serde_json::Map::new();
    for &(id, duration) in effects {
        rows.insert(
            id.into(),
            json!({"12":{"eff_type":id,"bp":"num_bp","duration":duration,"intensity":1,
                "start_turn":0}}),
        );
    }
    let mut raw = json!({"turn":43200,"player":{"name":"Implants","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":8000,"power_level":"1 kJ","max_power_level":"100 kJ",
        "my_bionics":modules,"effects":rows,"inv":inventory}});
    for part in BodyPart::MAIN {
        raw["player"]["body"][part.id()] = json!({"hp_cur":84,"hp_max":84});
    }
    BnSave::parse(&format!("# version 30\n{raw}"), data()).unwrap()
}
fn import(save: &BnSave) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), p(1)).unwrap();
    w.import_bn_save(save).unwrap();
    w
}

/// The filter also ends the effects of a BN save that are only a mood or only
/// a line of the status screen. Both stay gone after a load.
#[test]
fn blood_filter_ends_the_imported_drugs() {
    let drugs = [
        "took_xanax",
        "took_prozac",
        "dermatik",
        "stung",
        "iodine",
        "hallu",
    ];
    let effects: Vec<_> = drugs.iter().map(|&id| (id, 1800)).collect();
    let save = imported(
        &["bio_power_storage", "bio_blood_filter"],
        &effects,
        json!([]),
    );
    let listed = |w: &World| -> BTreeSet<String> {
        let dormant = w.dormant_effects().map(|e| e.id.to_owned());
        let moods = w.training().unwrap().morale_sources().into_iter();
        let timed = w.native_modifiers().map(|m| m.id.to_owned());
        dormant
            .chain(timed)
            .chain(moods.filter_map(|m| match m.subject {
                MoraleSubject::Effect(id) => Some(id),
                _ => None,
            }))
            .collect()
    };
    let mut w = import(&save);
    let before = listed(&w);
    for id in ["took_xanax", "dermatik", "stung", "iodine", "hallu"] {
        assert!(before.contains(id), "{id} {before:?}");
    }
    w.filter_blood().unwrap();
    assert_eq!(listed(&w), BTreeSet::new());
    let mut w = resume(import(&save), &w);
    wait(&mut w, 60);
    assert_eq!(listed(&resume(import(&save), &w)), BTreeSet::new());
    let mut bad = saved(&import(&save));
    bad["bionics"]["filtered"] = json!(true);
    assert!(refused(import(&save), bad), "no time has passed");
}

/// A BN save made during a spasm keeps all ten turns of the knockdown.
#[test]
fn an_imported_knockdown_keeps_ten_turns() {
    let save = imported(
        &["bio_power_storage", "bio_spasm"],
        &[("downed", 10)],
        json!([]),
    );
    let make = || {
        let mut w = import(&save);
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        save.apply_combat_conditions(&mut w).unwrap();
        w
    };
    let w = make();
    assert_eq!(w.combat_conditions()[&CombatCondition::Downed], 1_000);
    resume(make(), &w);
}

/// A draw that takes all water of a small body is free and keeps its old
/// record, so BN lets the body be drained again.
#[test]
fn a_full_draw_is_free() {
    let make = || {
        let mut w = game(&["bio_water_extractor"], 100_000);
        w.enable_lifecycle(81).unwrap();
        w.spawn_monster(Point { x: 1, y: 0 }, "mon_squirrel")
            .unwrap();
        w
    };
    let mut w = make();
    let blade = w
        .give_starting_item(data().item_kind("katana").unwrap())
        .unwrap();
    w.wield_starting_item(blade).unwrap();
    let bottle = carry(&mut w, "bottle_plastic");
    for _ in 0..200 {
        if w.monsters().is_empty() {
            break;
        }
        let at = w.monsters()[0].position;
        let step = if at.x > w.player().x {
            Direction::East
        } else {
            Direction::West
        };
        w.apply(Action::Step(step));
    }
    let body = w.corpses().next().expect("a dead squirrel").clone();
    while w.player().x < body.position.x {
        w.apply(Action::Step(Direction::East));
    }
    let power = w.bionic_power_j();
    assert_eq!(w.extract_water(body.slot).unwrap(), 1);
    assert_eq!(w.bionic_power_j(), power);
    assert_eq!(w.corpses().next().unwrap().water_left, None);
    assert_eq!(w.extract_water(body.slot).unwrap(), 1);
    assert_eq!(w.contents(bottle).unwrap().charges, 2);
    resume(make(), &w);
}

/// `bio_grossfood` makes the taste of food worse, here that of fungicide.
#[test]
fn a_gross_taste_lowers_the_mood_more() {
    let morale = |ids: &[&str]| {
        let mut w = blank(Setup::default());
        w.enable_thermoregulation().unwrap();
        w.enable_lifecycle(81).unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_fungal_monsters().unwrap();
        w.enable_fungal_infections().unwrap();
        let profile = CharacterProfile::valley(w.survivor().unwrap(), 0);
        w.enable_training(&profile).unwrap();
        w.enable_surgery(ids, 0, 8).unwrap();
        let powder = carry(&mut w, "fungicide");
        w.fungicide_taste_preview(powder).unwrap().morale
    };
    assert!(morale(&["bio_grossfood"]) < morale(&[]));
}

/// With `bio_sleep_shutdown` the damage of scratching does not wake the
/// sleeper, who otherwise wakes at the first scratch.
#[test]
fn a_shut_down_sleeper_sleeps_through_blows() {
    let slept = |ids: &[&str]| {
        let mut w = game(ids, 0);
        // Stay up, so that sleep comes at once and rest does not end it.
        wait(&mut w, 34 * 3600);
        dose(&mut w, "formication", 20_000, Some("torso"));
        let (start, hp) = (w.elapsed_moves(), w.hp());
        w.sleep(15_000 * SECOND).unwrap();
        (w.elapsed_moves() - start, w.hp() < hp)
    };
    let (plain, _) = slept(&[]);
    let (deaf, hurt) = slept(&["bio_sleep_shutdown"]);
    assert!(hurt && plain < deaf, "{plain} {deaf}");
    assert_eq!(deaf, 15_000 * u64::from(SECOND));
}
