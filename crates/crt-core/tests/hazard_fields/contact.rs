//! What the newer fields do to the survivor and to monsters, on BN's data.
use super::*;

/// All of BN's data, so that its monsters can spawn.
fn full() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

/// A survivor at the west end of a lane, with the rules of `wave`.
fn lane<'a>(seed: u64, wave: Wave) -> World<'a> {
    let mut w = bare(full(), "........................");
    w.enable_wave(wave).unwrap();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(full())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_mobility(2).unwrap();
    w.enable_environment(Calendar::default(), seed).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_radiation(0).unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w
}
fn now<'a>() -> World<'a> {
    lane(7, Wave::CURRENT)
}
fn older<'a>() -> World<'a> {
    lane(7, Wave::of_release("0.209.0").unwrap())
}

/// Seconds in the field until the survivor has the effect.
fn until_dosed(w: &mut World<'_>, kind: FieldKind, level: u8, effect: &str) -> bool {
    (0..30).any(|_| {
        apply(w, kind, level);
        w.native_modifiers().any(|m| m.id == effect)
    })
}

/// Tear gas, relaxing gas, pollen, the migo air and insecticide each leave
/// their BN effect on a bare face. A game from before the rule takes none.
#[test]
fn gases_dose_a_bare_face_only_in_new_games() {
    for (kind, level, effect) in [
        (TearGas, 3, "teargas"),
        (TearGas, 3, "blind"),
        (RelaxGas, 3, "relax_gas"),
        (PollenTriffid, 2, "tpollen"),
        (MigoAtmosphere, 3, "migo_atmosphere"),
        (InsecticidalGas, 3, "poison"),
        (PhysicalStatic, 1, "hallu"),
        (Dazzling, 1, "blind"),
    ] {
        assert!(until_dosed(&mut now(), kind, level, effect), "{effect}");
        assert!(!until_dosed(&mut older(), kind, level, effect), "{effect}");
    }
}

/// A gas mask reaches the environmental protection that the data asks of the
/// mouth, so no breath of these gases lands.
#[test]
fn a_gas_mask_keeps_the_breathed_gases_out() {
    for (kind, effect) in [
        (RelaxGas, "relax_gas"),
        (PollenTriffid, "tpollen"),
        (MigoAtmosphere, "migo_atmosphere"),
    ] {
        let mut w = now();
        wear(&mut w, "mask_gas");
        assert!(!until_dosed(&mut w, kind, 2, effect), "{effect}");
    }
}

/// Sap sticks and is used up, soap trips a walker, and sludge takes time.
#[test]
fn spills_slow_and_trip_the_survivor() {
    let mut w = now();
    w.add_field(w.player(), Sap, 3).unwrap();
    w.advance_time(100).unwrap();
    assert!(w.field_at(w.player(), Sap) < 3);
    assert!(w.native_modifiers().any(|m| m.id == "sap"));

    let fall = |mut w: World<'_>| {
        for x in 1..24 {
            w.add_field(p(x), IndustrialLubricant, 1).unwrap();
        }
        (1..24).any(|_| {
            w.apply(Action::Step(Direction::East));
            w.native_modifiers().any(|m| m.id == "downed")
                || w.combat_conditions()
                    .contains_key(&crt_core::CombatCondition::Downed)
        })
    };
    assert!(fall(now()));
    assert!(!fall(older()));

    let spent = |mut w: World<'_>| {
        w.add_field(p(1), Sludge, 3).unwrap();
        w.apply(Action::Step(Direction::East));
        w.apply(Action::Wait);
        (w.elapsed_moves(), w.field_at(p(1), Sludge))
    };
    let (slow, left) = spent(now());
    let (usual, kept) = spent(older());
    assert_eq!((left, kept), (0, 3));
    assert!(slow >= usual + 800, "{slow} {usual}");
}

/// Plasma sets the torso alight, incendiary cloud hurts every part and flame
/// burst only the legs and the torso. Older games keep their body whole.
#[test]
fn hot_fields_burn_the_survivor() {
    let mut w = now();
    apply(&mut w, Plasma, 2);
    assert!(w.native_modifiers().any(|m| m.id == "onfire"));

    let mut w = now();
    apply(&mut w, Incendiary, 3);
    assert!(BodyPart::MAIN.into_iter().all(|part| damage(&w, part) > 0));
    assert!(w.native_modifiers().any(|m| m.id == "onfire"));
    assert_eq!(w.environmental_harm(), Some(EnvironmentalHarm::Heat));

    let mut w = now();
    apply(&mut w, FlameBurst, 1);
    assert_eq!(damage(&w, BodyPart::Head), 0);
    assert!(damage(&w, BodyPart::Torso) > 0 && damage(&w, BodyPart::LegL) > 0);

    let mut old = older();
    apply(&mut old, Incendiary, 3);
    assert!(BodyPart::MAIN
        .into_iter()
        .all(|part| damage(&old, part) == 0));
}

/// Bees sting, a vent closes under the foot and a rift throws the survivor
/// to another square.
#[test]
fn bees_vents_and_rifts_act_on_the_survivor() {
    assert!(until_dosed(&mut now(), Bees, 3, "stung"));

    let mut w = now();
    apply(&mut w, ShockVent, 1);
    assert_eq!(w.field_at(p(0), ShockVent), 0);

    let jumped = |mut w: World<'_>| {
        (0..10).any(|_| {
            apply(&mut w, Fatigue, 2);
            w.player() != p(0)
        })
    };
    assert!(jumped(now()));
    assert!(!jumped(older()));
}

/// A field with spawn data in the JSON calls no monster: BN never reads it.
#[test]
fn a_rift_calls_no_monsters() {
    let mut w = now();
    for (kind, level) in [(TindalosRift, 3), (Fatigue, 3), (Shadow, 1), (Bees, 3)] {
        w.add_field(p(12), kind, level).unwrap();
    }
    w.advance_time(2000).unwrap();
    assert!(w.monsters().is_empty());
}

fn exposed<'a>(mut w: World<'a>, id: &str, kind: FieldKind, level: u8) -> World<'a> {
    w.spawn_monster(p(12), id).unwrap();
    w.add_field(p(12), kind, level).unwrap();
    w.advance_time(100).unwrap();
    w
}

/// Each monster takes what BN's `monster_in_field` and the data rows give its
/// body. A robot does not breathe and only an insect minds insecticide.
#[test]
fn monsters_take_the_newer_fields() {
    let one = |id: &str, kind, level| {
        let w = exposed(now(), id, kind, level);
        let m = &w.monsters()[0];
        (m.hp, m.stunned_until(), m.sap_until(), m.position)
    };
    let dog = exposed(now(), "mon_dog", Fog, 1).monsters()[0].hp;
    let (hp, stun, _, _) = one("mon_dog", TearGas, 3);
    assert!(hp < dog && stun >= 6000, "{hp} {dog} {stun}");
    assert!(one("mon_dog", RelaxGas, 2).1 > 0);
    assert!(one("mon_dog", Dazzling, 1).1 > 0);
    assert!(one("mon_dog", Sap, 3).2 > 0);
    assert!(one("mon_dog", Glue, 2).2 > 0);
    assert!(one("mon_dog", Incendiary, 3).0 < dog);
    assert!(one("mon_dog", FlameBurst, 1).0 < dog);
    let robot = exposed(now(), "mon_secubot", Fog, 1).monsters()[0].hp;
    let (hp, stun, _, _) = one("mon_secubot", TearGas, 3);
    assert_eq!((hp, stun), (robot, 0));
    let ant = exposed(now(), "mon_ant", Fog, 1).monsters()[0].hp;
    assert!(one("mon_ant", InsecticidalGas, 3).0 < ant);
    assert_eq!(one("mon_dog", InsecticidalGas, 3).0, dog);

    let w = exposed(older(), "mon_dog", TearGas, 3);
    assert_eq!(w.monsters()[0].stunned_until(), 0);
    assert_eq!(w.monsters()[0].hp, dog);
}

/// Oil trips a walking monster but not a flying one.
#[test]
fn oil_trips_monsters_on_the_ground() {
    let tripped = |id: &str| {
        let mut w = now();
        w.spawn_monster(p(12), id).unwrap();
        (0..20).any(|_| {
            let at = w.monsters()[0].position;
            w.add_field(at, IndustrialLubricant, 1).unwrap();
            w.advance_time(100).unwrap();
            w.monsters()[0].down_until() > 0
        })
    };
    assert!(tripped("mon_dog"));
    assert!(!tripped("mon_bee"));
}

/// Save in the middle of the doses and the stun, restore into a fresh game and
/// play both on: the two must stay equal.
#[test]
fn new_contacts_resume_in_the_middle() {
    let mut w = now();
    w.spawn_monster(p(12), "mon_dog").unwrap();
    w.add_field(p(12), TearGas, 3).unwrap();
    w.add_field(p(0), Sap, 3).unwrap();
    w.add_field(p(0), RelaxGas, 3).unwrap();
    w.advance_time(100).unwrap();
    let saved = save(&w);
    let mut copy = now();
    copy.spawn_monster(p(12), "mon_dog").unwrap();
    restore(&mut copy, &saved).unwrap();
    assert_eq!(save(&copy), saved);
    w.advance_time(500).unwrap();
    copy.advance_time(500).unwrap();
    assert_eq!(save(&w), save(&copy));
}
