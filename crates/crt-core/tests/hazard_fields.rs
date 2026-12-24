//! Field damage must reach real creature HP, worn items and persisted clocks.
use crt_core::{
    Action, BodyPart, Calendar, Catalog, Direction, EnvironmentalHarm,
    FieldKind::{self, *},
    MapSpec, Outcome, Point, Posture, Survivor, ThermalPart, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

const FIELD_TYPES: &str = include_str!("../../../data/json/field_type.json");

fn fixture(material: &str, cold: i16, water: &str) -> Catalog {
    fixture_with(material, cold, water, &[])
}
/// `extra` are more definitions, for example the field types of BN.
fn fixture_with(material: &str, cold: i16, water: &str, extra: &[Value]) -> Catalog {
    let mut rows = json!([
        {"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
        {"type":"terrain","id":"t_floor","copy-from":"t_dirt","roof":"roof"},
        {"type":"terrain","id":"t_water_sh","copy-from":"t_dirt","flags":["TRANSPARENT","SWIMMABLE"]},
        {"type":"MONSTER","abstract":"target","hp":200,"speed":100,"melee_dice":1,"melee_dice_sides":1,"flags":["IMMOBILE"],"material":material},
        {"type":"MONSTER","id":"walking","copy-from":"target"},
        {"type":"MONSTER","id":"spider","copy-from":"target","flags":["IMMOBILE","WEBWALK"]},
        {"type":"MONSTER","id":"brute","copy-from":"hunter","melee_dice":3,"melee_dice_sides":6},
        {"type":"MONSTER","id":"hunter","copy-from":"target","aggression":100,"morale":100,
         "vision_day":10,"vision_night":10,"flags":["SEES"]},
        {"type":"MONSTER","id":"cautious","copy-from":"hunter","flags":["SEES","AVOID_DANGER_2"]},
        {"type":"MONSTER","id":"airborne","copy-from":"hunter","flags":["SEES","AVOID_DANGER_2","FLIES"]},
        {"type":"MONSTER","id":"breathless","copy-from":"hunter","flags":["SEES","AVOID_DANGER_2","NO_BREATHE"]},
        {"type":"MONSTER","id":"fireproof","copy-from":"hunter","flags":["SEES","AVOID_DANGER_2","FIREPROOF"]},
        {"type":"MONSTER","id":"grounded","copy-from":"hunter","flags":["SEES","AVOID_DANGER_2","ELECTRIC"]},
        {"type":"MONSTER","id":"beetle","copy-from":"cautious","species":["INSECT"]},
        {"type":"MONSTER","id":"mon_signal_maw","copy-from":"cautious"},
        {"type":"MONSTER","id":"wary","copy-from":"hunter","flags":["SEES","AVOID_DANGER_1"]},
        {"type":"MONSTER","id":"flier","copy-from":"target","flags":["IMMOBILE","FLIES"]},
        {"type":"MONSTER","id":"digging","copy-from":"target","flags":["IMMOBILE","DIGS"]},
        {"type":"MONSTER","id":"robot","copy-from":"target","material":"steel","flags":["IMMOBILE","NO_BREATHE","ELECTRIC"]},
        {"type":"MONSTER","id":"plant","copy-from":"target","material":"veggy"},
        {"type":"MONSTER","id":"flame","copy-from":"target","flags":["IMMOBILE","FIREY"]},
        {"type":"MONSTER","id":"armored","copy-from":"target","armor_acid":10,"armor_electric":10},
        {"type":"MONSTER","id":"frail","copy-from":"target","hp":1},
        {"type":"field_type","id":"fd_water","half_life":water},
        {"type":"field_type","id":"fd_cold_air2","outdoor_age_speedup":"1 minute","percent_spread":0,
            "intensity_levels":[{"convection_temperature_mod":cold},{},{}]},
        {"type":"ARMOR","id":"boot","name":"boot","weight":"100 g","volume":"100 ml","covers":"foot_r",
         "material_thickness":1,"coverage":100,"environmental_protection":20,"resistance":{"acid":10,"heat":20}},
        {"type":"ARMOR","id":"mitten","name":"mitten","weight":"100 g","volume":"100 ml","covers":"hand_l",
         "material_thickness":1,"coverage":100,"environmental_protection":20,"resistance":{"acid":10,"heat":20}},
        {"type":"ARMOR","id":"proof","name":"protective coat","weight":"1 kg","volume":"1 L","covers":["torso"],
         "material_thickness":1,"coverage":100,"flags":["COLD_IMMUNE","HEAT_IMMUNE","ELECTRIC_IMMUNE","ACID_IMMUNE"]}
    ]);
    rows.as_array_mut().unwrap().extend_from_slice(extra);
    Catalog::from_json(&rows.to_string()).unwrap()
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| fixture("flesh", -6, "30 minutes"))
}
fn bn() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut catalog = Catalog::load_for_mission(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap();
        catalog.enable_implant_rules();
        catalog
    })
}
fn bare<'a>(data: &'a Catalog, row: &str) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({"rows":[row],"fill_ter":"t_dirt",
        "terrain":{"i":"t_floor","s":"t_water_sh"}}))
    .unwrap();
    World::new(spec.build(data).unwrap(), p(0)).unwrap()
}
fn game<'a>(data: &'a Catalog, row: &str, seed: u64, modern: bool) -> World<'a> {
    let mut w = bare(data, row);
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_mobility(2).unwrap();
    w.enable_environment(Calendar::default(), seed).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_radiation(0).unwrap();
    if modern {
        w.enable_hazard_fields().unwrap();
    }
    w
}
fn damage(w: &World<'_>, part: BodyPart) -> u16 {
    let h = w.injuries().unwrap().part(part);
    h.max_hp - h.hp
}
fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn restore(w: &mut World<'_>, saved: &Value) -> anyhow::Result<()> {
    w.restore_snapshot(&serde_json::from_value(saved.clone())?, |_| unreachable!())
}
fn wear(w: &mut World<'_>, name: &str) -> u64 {
    let item = w.map().catalog().item_kind(name).unwrap();
    let id = w.give_starting_item(item).unwrap();
    assert_eq!(w.apply(Action::ToggleInstance(id)), Outcome::Worn(item));
    id
}
fn apply(w: &mut World<'_>, kind: FieldKind, level: u8) {
    w.add_field(w.player(), kind, level).unwrap();
    w.advance_time(100).unwrap();
}

/// Each field that hurts on contact must be known as the cause. Acid also
/// sticks to the skin, so it is still the cause on the clean square beside it.
#[test]
fn contact_damage_names_its_field() {
    for (kind, harm) in [
        (Acid, EnvironmentalHarm::Acid),
        (Electricity, EnvironmentalHarm::Electricity),
        (Fire, EnvironmentalHarm::Heat),
    ] {
        let mut w = game(data(), "...", 25, true);
        apply(&mut w, kind, 3);
        assert!(w.damage_taken() > 0, "{kind:?}");
        assert_eq!(w.environmental_harm(), Some(harm));
        if kind == Acid {
            w.apply(Action::Step(Direction::East));
            assert_eq!(w.field_at(w.player(), Acid), 0);
            let burnt = (0..30).any(|_| {
                w.advance_time(100).unwrap();
                w.damage_taken() > 0
            });
            assert!(burnt && w.environmental_harm() == Some(harm));
        }
    }
}

/// A standing survivor only contacts acid through the feet. Wear one
/// real boot slot and verify it protects the right leg's shared HP pool.
#[test]
fn acid_uses_foot_coverage_and_keeps_corrosion_after_leaving() {
    let mut w = game(data(), "...", 25, true);
    wear(&mut w, "boot");
    apply(&mut w, Acid, 1);
    assert_eq!(damage(&w, BodyPart::LegL), 1);
    assert_eq!(damage(&w, BodyPart::LegR), 0);
    assert_eq!(damage(&w, BodyPart::Torso), 0);
    assert_eq!(w.corrosion_seconds(ThermalPart::FootL), 2);
    assert_eq!(w.corrosion_seconds(ThermalPart::FootR), 0);
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    w.advance_time(200).unwrap();
    assert_eq!(w.corrosion_seconds(ThermalPart::FootL), 0);
}

/// Prone acid touches hands, legs and torso even on its weakest level.
/// A left glove shields the hand but cannot protect the arm itself.
#[test]
fn prone_acid_distinguishes_gloves_from_sleeves() {
    let mut w = game(data(), "...", 27, true);
    wear(&mut w, "mitten");
    w.set_posture(Posture::Prone).unwrap();
    apply(&mut w, Acid, 1);
    assert_eq!(damage(&w, BodyPart::LegL), 2);
    assert_eq!(damage(&w, BodyPart::LegR), 2);
    assert_eq!(damage(&w, BodyPart::Torso), 1);
    assert_eq!(damage(&w, BodyPart::ArmR), damage(&w, BodyPart::ArmL) + 1);
    assert_eq!(w.corrosion_seconds(ThermalPart::HandL), 0);
    assert_eq!(w.corrosion_seconds(ThermalPart::HandR), 2);
}

/// A weak spark hits each main body part once, then disappears on its
/// second turn. Check save/load in the middle of a partial second.
#[test]
fn electricity_has_six_targets_and_no_extra_torso_hit() {
    let fresh = || game(data(), "...", 42, true);
    let mut w = fresh();
    apply(&mut w, Electricity, 1);
    for part in BodyPart::MAIN {
        assert_eq!(damage(&w, part), 1);
    }
    w.advance_time(53).unwrap();
    let mut resumed = fresh();
    restore(&mut resumed, &save(&w)).unwrap();
    w.advance_time(247).unwrap();
    for moves in [20, 27, 200] {
        resumed.advance_time(moves).unwrap();
    }
    // Damage feedback describes the last command. Compare after equal commands.
    for g in [&mut w, &mut resumed] {
        g.advance_time(1).unwrap();
    }
    assert_eq!(save(&w), save(&resumed));
    assert_eq!(w.field_at(p(0), Electricity), 0);
    for part in BodyPart::MAIN {
        assert_eq!(damage(&w, part), 2);
    }
}

/// Standing flames rise from feet to torso to arms. Lying down enables
/// all six targets. The old campaign still uses its fixed torso strike.
#[test]
fn fire_uses_posture_and_preserves_the_old_rule() {
    for level in 1..=3 {
        let mut w = game(data(), "...", 9, true);
        apply(&mut w, Fire, level);
        assert!(damage(&w, BodyPart::LegR) >= u16::from(level) * 2);
        assert_eq!(damage(&w, BodyPart::Torso) > 0, level >= 2);
        assert_eq!(damage(&w, BodyPart::ArmR) > 0, level == 3);
        assert_eq!(damage(&w, BodyPart::Head), 0);
    }
    let mut prone = game(data(), "...", 9, true);
    prone.set_posture(Posture::Prone).unwrap();
    apply(&mut prone, Fire, 1);
    for part in BodyPart::MAIN {
        assert!((1..=6).contains(&damage(&prone, part)));
    }
    let mut legacy = game(data(), "...", 9, false);
    apply(&mut legacy, Fire, 3);
    assert_eq!(damage(&legacy, BodyPart::Torso), 12);
    assert_eq!(damage(&legacy, BodyPart::LegR), 0);
    assert!(legacy.add_field(p(0), Acid, 2).is_err());
    assert!(save(&legacy)["environment"].get("hazards").is_none());
}

/// Worn immunity flags suppress all matching contacts together. Removing
/// the jacket restores vulnerability without changing the actual field.
#[test]
fn worn_flags_apply_only_while_equipped() {
    let mut w = game(data(), "...", 96, true);
    let id = wear(&mut w, "proof");
    for kind in [Acid, Electricity, Fire, ColdAir] {
        w.add_field(p(0), kind, 3).unwrap();
        assert_eq!(w.field_exposure(kind), 0);
    }
    w.advance_time(100).unwrap();
    assert_eq!(w.damage_taken(), 0);
    w.apply(Action::ToggleInstance(id));
    assert!(w.damage_taken() > 0);
    assert_eq!(w.field_exposure(Fire), 3);
}

/// Raw convection data controls minute-scale cooling, without direct
/// HP hits. Ignore a cold field one tile away and compare the body parts.
#[test]
fn cold_air_is_local_and_uses_the_temperature_clock_once() {
    let mut w = game(data(), "iii", 31, true);
    let mut neighbor = w.clone();
    let mut none = w.clone();
    w.add_field(p(0), ColdAir, 2).unwrap();
    neighbor.add_field(p(1), ColdAir, 2).unwrap();
    for g in [&mut w, &mut neighbor, &mut none] {
        g.advance_time(6000).unwrap();
    }
    assert_eq!(neighbor.exposure(), none.exposure());
    let torso = |g: &World<'_>| g.exposure().unwrap().parts.unwrap()[0].centi_c;
    assert!((7..=8).contains(&(torso(&none) - torso(&w))));
    assert_eq!(w.damage_taken(), 0);
}

/// A water tile accelerates acid, fire and nuclear gas every second,
/// including while parked. The normal minute pass cannot age it twice.
#[test]
fn water_ages_fields_on_active_and_parked_maps() {
    let mut w = game(data(), ".s.", 19, true);
    for kind in [Fire, Acid, NuclearGas, ColdAir] {
        w.add_field(p(1), kind, 3).unwrap();
    }
    w.add_field(p(2), Acid, 3).unwrap();
    w.advance_time(100).unwrap();
    assert_eq!(w.field_at(p(1), Acid), 2);
    assert_eq!(w.field_age_at(p(1), Acid), Some(1));
    assert_eq!(w.field_age_at(p(1), Fire), Some(241));
    assert_eq!(w.field_age_at(p(1), NuclearGas), Some(1801));
    assert_eq!(w.field_age_at(p(1), ColdAir), Some(61));
    assert_eq!(w.field_at(p(2), Acid), 3);
    w.enter_zone("shed", Some(bare(data(), "..."))).unwrap();
    w.advance_time(200).unwrap();
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.field_at(p(1), Acid), 0);
    assert_eq!(w.field_age_at(p(1), Fire), Some(723));
    assert_eq!(w.field_at(p(2), Acid), 3);
}

/// Multiple mixed fields must not grant blanket immunity. Check moving
/// above acid, digging, electrical defenses, gas and per-type fire armor.
#[test]
fn mixed_fields_respect_flight_digging_materials_and_breathing() {
    let mut w = game(data(), ".........", 71, true);
    for (x, id) in [
        (1, "walking"),
        (2, "flier"),
        (3, "digging"),
        (4, "robot"),
        (5, "plant"),
        (6, "flame"),
        (7, "armored"),
        (8, "frail"),
    ] {
        w.spawn_monster(p(x), id).unwrap();
        for kind in [Fire, Acid, Electricity, ToxicGas] {
            w.add_field(p(x), kind, 1).unwrap();
        }
    }
    w.advance_time(100).unwrap();
    assert_eq!(w.monsters().len(), 7);
    let lost = |x: usize| 200 - w.monsters()[x - 1].hp;
    assert!((8..=16).contains(&lost(1)));
    assert!((2..=4).contains(&lost(2)));
    assert_eq!(lost(3), 0);
    assert!((1..=3).contains(&lost(4)));
    assert!((17..=25).contains(&lost(5)));
    assert!((3..=7).contains(&lost(6)));
    assert!((6..=10).contains(&lost(7)));
}

/// Mixed radiation and sparks share the clock but not random streams.
/// Compare a split action and an uninterrupted action with a radiation-only world.
#[test]
fn nuclear_dose_and_monster_hits_are_independent_of_action_slicing() {
    let mut w = game(data(), "....", 18, true);
    w.spawn_monster(p(1), "walking").unwrap();
    w.add_field(p(0), NuclearGas, 2).unwrap();
    let mut control = w.clone();
    w.add_field(p(0), Electricity, 3).unwrap();
    w.add_field(p(1), Electricity, 2).unwrap();
    let mut split = w.clone();
    for moves in [64, 117, 300, 171] {
        split.advance_time(moves).unwrap();
    }
    w.advance_time(652).unwrap();
    control.advance_time(652).unwrap();
    assert_eq!(
        w.exposure().unwrap().radiation,
        control.exposure().unwrap().radiation
    );
    assert_eq!(w.monsters()[0].hp, split.monsters()[0].hp);
    for g in [&mut w, &mut split] {
        g.advance_time(1).unwrap();
    }
    assert_eq!(save(&w), save(&split));
}

/// Bind hazard-only metadata and validate timers. An earlier checkpoint
/// must still restore after a change to materials or field convection.
#[test]
fn hazard_hash_and_exposure_timers_are_checked_on_restore() {
    let changed = fixture("stone", -9, "30 minutes");
    let fresh = || game(data(), "...", 57, true);
    let mut w = fresh();
    apply(&mut w, Acid, 2);
    let saved = save(&w);
    restore(&mut fresh(), &saved).unwrap();
    assert!(restore(&mut game(&changed, "...", 57, true), &saved).is_err());
    let old = save(&game(data(), "...", 57, false));
    restore(&mut game(&changed, "...", 57, false), &old).unwrap();
    assert!(restore(&mut fresh(), &old).is_err());
    for (part, bad) in [(6, 1), (9, 31)] {
        let mut altered = saved.clone();
        altered["environment"]["hazards"]["corrosion"][part] = json!(bad);
        assert!(restore(&mut fresh(), &altered).is_err());
    }
    let mut altered = saved.clone();
    altered["environment"]["exposure"]["fungal_penalty"] = json!(7);
    assert!(restore(&mut fresh(), &altered).is_err());
}

/// The actual BN gas mask protects both mouth and eyes. A simultaneous
/// plume of three gases consumes one physical filter charge per ten seconds.
#[test]
fn bn_filter_and_antifungal_tablets_persist_as_physical_items() {
    let fresh = || game(bn(), "...", 7, true);
    let mut w = fresh();
    let mask = wear(&mut w, "mask_gas");
    let initial = w.tool_charges(mask).unwrap();
    for kind in [Smoke, ToxicGas, FungalHaze] {
        w.add_field(p(0), kind, 3).unwrap();
        assert_eq!(w.field_exposure(kind), 0);
    }
    w.advance_time(1000).unwrap();
    assert_eq!(w.tool_charges(mask), Some(initial - 1));
    assert_eq!(w.exposure().unwrap().fungal_penalty, 0);
    assert_eq!(w.exposure().unwrap().poison, 0);
    assert_eq!(w.exposure().unwrap().smoke, 0);
    let mut infected = fresh();
    let medicine = bn().item_kind("antifungal").unwrap();
    let id = infected.give_starting_item(medicine).unwrap();
    apply(&mut infected, FungalHaze, 1);
    assert_eq!(infected.exposure().unwrap().fungal_penalty, 10);
    assert_eq!(
        infected.apply(Action::Step(Direction::East)),
        Outcome::Moved
    );
    assert_eq!(
        infected.apply(Action::Consume(id)),
        Outcome::Consumed(medicine)
    );
    assert_eq!(infected.exposure().unwrap().fungal_penalty, 0);
    assert_eq!(infected.food(id).unwrap().portions, 4);
    let mut loaded = fresh();
    restore(&mut loaded, &save(&infected)).unwrap();
    assert_eq!(loaded.food(id).unwrap().portions, 4);
}

/// Use a BN hazmat suit without a respirator. Its feet resist acid and
/// its insulation stops sparks, but the exposed mouth still admits smoke.
#[test]
fn bn_sealed_suit_does_not_invent_a_face_mask() {
    let mut w = game(bn(), "...", 9, true);
    wear(&mut w, "hazmat_suit");
    for kind in [Acid, Electricity, Smoke] {
        w.add_field(p(0), kind, 3).unwrap();
    }
    assert_eq!(w.field_exposure(Electricity), 0);
    assert_eq!(w.field_exposure(Smoke), 3);
    w.advance_time(100).unwrap();
    assert_eq!(w.damage_taken(), 0);
    assert_eq!(w.corrosion_seconds(ThermalPart::FootL), 0);
    assert_eq!(w.exposure().unwrap().smoke, 3);
    let mut fresh = game(bn(), "...", 9, true);
    restore(&mut fresh, &save(&w)).unwrap();
    assert_eq!(save(&fresh), save(&w));
}

/// Native mutations can block an entire field. Compare the extra pain of
/// electroreceptors against an otherwise identical unmodified survivor.
#[test]
fn bn_mutation_immunities_and_shock_pain_use_active_traits() {
    let mut w = game(bn(), "...", 12, true);
    w.enable_mutations(&["M_SKIN2", "M_IMMUNE", "ACIDPROOF", "ELECTRORECEPTORS"])
        .unwrap();
    let mut baseline = game(bn(), "...", 12, true);
    for kind in [Fire, Acid, FungalHaze] {
        w.add_field(p(0), kind, 3).unwrap();
        assert_eq!(w.field_exposure(kind), 0);
    }
    for g in [&mut w, &mut baseline] {
        apply(g, Electricity, 1);
    }
    assert_eq!(w.damage_taken(), 6);
    assert_eq!(w.exposure().unwrap().fungal_penalty, 0);
    assert_eq!(
        w.injuries().unwrap().pain(),
        baseline.injuries().unwrap().pain() + 3
    );
}

/// Installed CBMs are protective only while powered. Let the real world
/// spend their energy, turn each off, and expose the same survivor again.
#[test]
fn bn_active_faraday_and_heatsink_protect_only_while_switched_on() {
    for (implant, field) in [("bio_faraday", Electricity), ("bio_heatsink", Fire)] {
        let mut w = game(bn(), "...", 4, true);
        w.enable_surgery(&["bio_power_storage", implant], 80000, 20)
            .unwrap();
        w.add_field(p(0), field, 3).unwrap();
        assert_eq!(w.field_exposure(field), 3);
        w.set_bionic(implant, true).unwrap();
        assert_eq!(w.field_exposure(field), 0);
        w.advance_time(100).unwrap();
        assert_eq!(w.damage_taken(), 0);
        assert!(w.bionic_power_j() < 80000);
        w.set_bionic(implant, false).unwrap();
        w.advance_time(100).unwrap();
        assert!(w.damage_taken() > 0);
    }
}

/// A visible fire radiates six times squared intensity over square distance.
/// Dense smoke must block the heat just as it blocks the fire's light.
#[test]
fn radiant_heat_stops_at_opaque_clouds_and_six_tiles() {
    let mut w = game(data(), ".........", 77, true);
    let base = w.local_temperature_c().unwrap();
    w.add_field(p(7), Fire, 3).unwrap();
    assert_eq!(w.local_temperature_c(), Some(base));
    w.add_field(p(2), Fire, 3).unwrap();
    assert!((w.local_temperature_c().unwrap() - base - 15.).abs() < 0.001);
    w.add_field(p(1), Smoke, 3).unwrap();
    assert_eq!(w.local_temperature_c(), Some(base));
    assert_eq!(w.damage_taken(), 0);
}

/// Chase through a one-tile corridor. Only complex danger awareness avoids
/// acid and gas, while flight lets a cautious monster cross the acid.
#[test]
fn pursuit_uses_danger_awareness_instead_of_global_avoidance() {
    let chase = |id, field| {
        let mut w = game(data(), ".....", 23, true);
        w.spawn_monster(p(4), id).unwrap();
        w.add_field(p(3), field, 1).unwrap();
        w.advance_time(100).unwrap();
        w.monsters()[0].position
    };
    assert_eq!(chase("hunter", Fire), p(3));
    assert_eq!(chase("wary", Electricity), p(4));
    assert_eq!(chase("wary", Acid), p(3));
    assert_eq!(chase("cautious", Acid), p(4));
    assert_eq!(chase("airborne", Acid), p(3));
    assert_eq!(chase("cautious", ToxicGas), p(4));
}

/// The kinds of rule wave 1 name their threat in the data. A cautious monster
/// walks through the ones that BN calls harmless to it and stops at the rest.
/// Every row lists the monsters that enter the field in the corridor.
#[test]
fn cautious_monsters_enter_new_fields_that_cannot_hurt_them() {
    let hunters = [
        "cautious",
        "airborne",
        "breathless",
        "fireproof",
        "grounded",
        "beetle",
        "mon_signal_maw",
    ];
    let ids = [
        "fd_tear_gas",
        "fd_smoke_vent",
        "fd_incendiary",
        "fd_insecticidal_gas",
        "fd_physical_static",
        "fd_plasma",
        "fd_shock_vent",
        "fd_acid_vent",
        "fd_blood",
    ];
    let mut rows: Value = serde_json::from_str(FIELD_TYPES).unwrap();
    let rows = rows.as_array_mut().unwrap();
    // BN warns of no acid or electric vent, but a mod may.
    for row in rows.iter_mut() {
        if row["id"] == "fd_shock_vent" || row["id"] == "fd_acid_vent" {
            row["intensity_levels"][0]["dangerous"] = json!(true);
        }
    }
    let data = fixture_with("flesh", -6, "30 minutes", rows);
    let enter = |id: &str, field: &str| {
        let mut w = bare(&data, ".....");
        w.enable_wave(Wave::CURRENT).unwrap();
        w.seed_combat(42);
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_mobility(2).unwrap();
        w.enable_environment(Calendar::default(), 23).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_radiation(0).unwrap();
        w.enable_hazard_fields().unwrap();
        w.spawn_monster(p(4), id).unwrap();
        w.place_field(p(3), field, 1).unwrap();
        w.advance_time(100).unwrap();
        w.monsters()[0].position == p(3)
    };
    let all_but_beetle = [0, 1, 2, 3, 4, 6].map(|i| hunters[i]);
    for (field, expected) in ids.into_iter().zip([
        &["breathless"][..],
        &["breathless"],
        &["fireproof"],
        &all_but_beetle,
        &["mon_signal_maw"],
        &[],
        &["grounded"],
        &["airborne"],
        &hunters,
    ]) {
        let entered: Vec<_> = hunters.into_iter().filter(|&id| enter(id, field)).collect();
        assert_eq!(entered, expected, "{field}");
    }
}

/// Dense smoke costs movement even when the actor starts with zero credit.
/// Verify the first delayed square and the retained balance on the next turn.
#[test]
fn smoke_penalty_is_charged_after_speed_credit() {
    let mut w = game(data(), ".....", 17, true);
    w.spawn_monster(p(4), "hunter").unwrap();
    w.add_field(p(4), Smoke, 3).unwrap();
    w.advance_time(100).unwrap();
    assert_eq!(w.monsters()[0].position, p(4));
    w.advance_time(100).unwrap();
    assert_eq!(w.monsters()[0].position, p(3));
    assert_eq!(w.monsters()[0].hp, 200);
}

/// A v75 save predates water. Change just water or cold air and restore
/// under each rule set to check that only the later campaign binds water.
#[test]
fn hazard_fingerprint_keeps_pre_trap_campaigns_compatible() {
    fn start(data: &Catalog, water: bool) -> World<'_> {
        let mut w = game(data, "...", 25, false);
        w.enable_hazard_fields_with_water(water).unwrap();
        w
    }
    let other_water = fixture("flesh", -6, "2 minutes");
    let other_cold = fixture("flesh", -9, "30 minutes");
    let mut original = start(data(), false);
    apply(&mut original, Acid, 1);
    let saved = save(&original);
    let mut resumed = start(&other_water, false);
    restore(&mut resumed, &saved).unwrap();
    assert_eq!(save(&resumed), saved);
    assert!(restore(&mut start(&other_cold, false), &saved).is_err());
    assert!(restore(&mut start(data(), true), &saved).is_err());
    let modern = save(&game(data(), "...", 25, true));
    assert!(restore(&mut start(&other_water, true), &modern).is_err());
    assert!(restore(&mut start(data(), false), &modern).is_err());
}

/// Tear only the web on entry. A paid escape cannot also walk, and the
/// original speed returns once the survivor has freed their feet.
#[test]
fn web_entry_and_escape_use_the_speed_before_each_action() {
    for (level, penalty) in [(1, 20), (2, 25), (3, 30)] {
        let mut w = game(data(), "....", 1, true);
        w.enable_web_fields().unwrap();
        w.add_field(p(1), Web, level).unwrap();
        assert_eq!(w.can_see(p(2)), level < 3);
        w.add_field(p(1), ColdAir, 1).unwrap();
        let relaxed = w.speed();
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
        assert_eq!(w.webbed(), level);
        assert_eq!(w.field_at(p(1), Web), 0);
        assert_eq!(w.field_at(p(1), ColdAir), 1);
        assert_eq!(w.speed(), relaxed - penalty);
        assert!(w.walking_route(p(2)).is_none());
        assert_eq!(w.apply(Action::ToggleRun), Outcome::Blocked);
        let before = w.elapsed_moves();
        let escape = w.elapsed_cost(100);
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Waited);
        assert_eq!(w.elapsed_moves() - before, u64::from(escape));
        assert_eq!(w.player(), p(1));
        assert_eq!(w.webbed(), 0);
        assert_eq!(w.speed(), relaxed);
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
        assert_eq!(w.player(), p(2));
        assert!(w.can_see(p(0)));
    }
}

/// Start already stuck, then save after a failed wait. A resumed attempt
/// must use the next roll even if the same button is pressed differently.
#[test]
fn web_escape_rolls_resume_after_failure_and_reject_invalid_state() {
    let fresh = || {
        let mut w = game(data(), "...", 9, true);
        w.add_field(p(0), Web, 3).unwrap();
        w.enable_web_fields().unwrap();
        w
    };
    let mut w = fresh();
    assert_eq!(w.field_at(p(0), Web), 0);
    assert_eq!(w.apply(Action::Wait), Outcome::Waited);
    assert_eq!(w.webbed(), 3);
    assert!(w.enter_zone("road", Some(bare(data(), "..."))).is_err());
    let saved = save(&w);
    let mut resumed = fresh();
    restore(&mut resumed, &saved).unwrap();
    assert!(resumed.break_grab().unwrap());
    assert_eq!(w.apply(Action::Wait), Outcome::Waited);
    assert_eq!(w.webbed(), 0);
    assert_eq!(save(&w), save(&resumed));
    let old = game(data(), "...", 9, true);
    assert!(save(&old)["environment"].get("webs").is_none());
    assert!(restore(&mut fresh(), &save(&old)).is_err());
    assert!(restore(&mut old.clone(), &saved).is_err());
    let mut bad = saved;
    bad["environment"]["webs"]["intensity"] = json!(4);
    let mut target = fresh();
    let before = save(&target);
    assert!(restore(&mut target, &bad).is_err());
    assert_eq!(save(&target), before);
}

/// A weaver can stand on its own freshly deposited silk. Walk out and
/// re-enter with and without BN's WEB_WALKER to distinguish the immunity.
#[test]
fn web_walker_leaves_the_field_for_other_actors() {
    for walker in [true, false] {
        let mut w = game(bn(), "...", 42, true);
        if walker {
            w.enable_mutations(&["WEB_WALKER"]).unwrap();
        }
        w.enable_web_fields().unwrap();
        w.add_field(p(0), Web, 3).unwrap();
        w.apply(Action::Wait);
        assert_eq!(w.field_at(p(0), Web), 3);
        assert_eq!(w.webbed(), 0);
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
        assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
        assert_eq!(w.webbed(), if walker { 0 } else { 3 });
        assert_eq!(w.field_at(p(0), Web), if walker { 3 } else { 0 });
    }
}

/// Flying does not protect against webs. Compare it to two true monster
/// immunities, then check saved actor state and the old rule boundary.
#[test]
fn web_contact_distinguishes_flight_from_webwalk_and_digging() {
    let fresh = |enabled| {
        let mut w = game(data(), ".....", 42, true);
        for (x, id) in [(1, "spider"), (2, "digging"), (3, "flier"), (4, "walking")] {
            w.spawn_monster(p(x), id).unwrap();
            w.add_field(p(x), Web, 2).unwrap();
        }
        if enabled {
            w.enable_web_fields().unwrap();
        }
        w
    };
    let w = fresh(true);
    for (i, actor) in w.monsters().iter().enumerate() {
        let immune = i < 2;
        assert_eq!(actor.webbed(), if immune { 0 } else { 2 });
        assert_eq!(w.field_at(actor.position, Web), if immune { 2 } else { 0 });
    }
    let mut saved = save(&w);
    let mut resumed = fresh(true);
    restore(&mut resumed, &saved).unwrap();
    assert_eq!(save(&resumed), saved);
    saved["zones"][0]["monsters"][2]["timers"]["webbed"] = json!(4);
    assert!(restore(&mut resumed, &saved).is_err());
    let mut old = fresh(false);
    let mut forged = save(&old);
    forged["zones"][0]["monsters"][2]["timers"]["webbed"] = json!(1);
    assert!(restore(&mut old, &forged).is_err());
}

/// A 3d6 pursuer always frees itself at strength three. Advance to the
/// exact moment it can pay 100 moves at speed 70, then allow the next step.
#[test]
fn webbed_monster_spends_a_full_action_to_escape_before_pursuing() {
    let mut w = game(data(), ".....", 42, true);
    w.spawn_monster(p(4), "brute").unwrap();
    w.enable_web_fields().unwrap();
    w.add_field(p(3), Web, 1).unwrap();
    w.advance_time(100).unwrap();
    assert_eq!(w.monsters()[0].position, p(3));
    assert_eq!(w.monsters()[0].webbed(), 1);
    w.add_field(p(3), Web, 2).unwrap();
    w.advance_time(142).unwrap();
    assert_eq!(w.monsters()[0].webbed(), 3);
    w.advance_time(1).unwrap();
    assert_eq!(w.monsters()[0].webbed(), 0);
    assert_eq!(w.monsters()[0].position, p(3));
    w.advance_time(100).unwrap();
    assert_eq!(w.monsters()[0].position, p(2));
}

fn resident_world(seed: u64, modern: bool) -> World<'static> {
    use crt_core::community::CommunityCatalog;
    let catalog = CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"friend","name_suffix":"friend","class":"helper","faction":"camp"},
            {"type":"npc","id":"raider","name_suffix":"raider","class":"helper","faction":"camp","attitude":10}
        ]).to_string()
    ).unwrap();
    let mut w = game(data(), "......", seed, true);
    w.enable_community(&catalog).unwrap();
    w.enable_web_fields().unwrap();
    if modern {
        w.enable_resident_webs().unwrap();
    }
    w
}

/// An idle guard never attempts to walk. Each fresh contact replaces the
/// previous intensity, while a separate cold field remains on the same tile.
#[test]
fn resident_webs_keep_guards_in_place_and_consume_only_live_webs() {
    let mut w = resident_world(2, true);
    w.add_field(p(1), Web, 2).unwrap();
    let id = w.spawn_npc("friend", p(1)).unwrap();
    assert_eq!(w.npc(id).unwrap().webbed, 2);
    let before = save(&w);
    w.add_field(p(1), ColdAir, 1).unwrap();
    for (level, penalty) in [(2, 25), (1, 20), (3, 30)] {
        w.add_field(p(1), Web, level).unwrap();
        assert_eq!(w.field_at(p(1), Web), 0);
        assert_eq!(w.field_at(p(1), ColdAir), 1);
        let guard = w.npc(id).unwrap();
        assert_eq!(guard.webbed, level);
        assert_eq!(guard.web_speed_penalty(), penalty);
    }
    w.advance_time(1_000).unwrap();
    let guard = w.npc(id).unwrap();
    assert_eq!((guard.position, guard.webbed), (p(1), 3));
    assert_eq!(
        save(&w)["community"]["web_rolls"],
        before["community"]["web_rolls"]
    );
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    let displaced = w.npc(id).unwrap();
    assert_eq!((displaced.position, displaced.webbed), (p(0), 3));
    let mut old = resident_world(2, false);
    let id = old.spawn_npc("friend", p(1)).unwrap();
    old.add_field(p(1), Web, 3).unwrap();
    assert_eq!(old.field_at(p(1), Web), 3);
    assert_eq!(old.npc(id).unwrap().webbed, 0);
    assert!(restore(&mut old, &before).is_err());
}

/// The first roll fails at strength eight, the next succeeds. Both cost
/// 100 moves, so saving halfway must preserve the remaining credit and RNG.
#[test]
fn resident_webs_resume_a_failed_escape_before_the_next_step() {
    let mut w = resident_world(2, true);
    let id = w.spawn_npc("raider", p(5)).unwrap();
    w.add_field(p(4), Web, 3).unwrap();
    w.advance_time(100).unwrap();
    let raider = w.npc(id).unwrap();
    assert_eq!(
        (raider.position, raider.webbed, raider.strength),
        (p(4), 3, 8)
    );
    let start = save(&w);
    w.advance_time(199).unwrap();
    assert_eq!(
        save(&w)["community"]["web_rolls"],
        start["community"]["web_rolls"]
    );
    w.advance_time(1).unwrap();
    assert_eq!(w.npc(id).unwrap().webbed, 3);
    let saved = save(&w);
    assert_ne!(
        saved["community"]["web_rolls"],
        start["community"]["web_rolls"]
    );
    assert_eq!(
        saved["environment"]["webs"]["rolls"],
        start["environment"]["webs"]["rolls"]
    );
    let mut resumed = resident_world(2, true);
    restore(&mut resumed, &saved).unwrap();
    for world in [&mut w, &mut resumed] {
        world.advance_time(100).unwrap();
        let raider = world.npc(id).unwrap();
        assert_eq!((raider.position, raider.webbed), (p(4), 0));
        world.advance_time(100).unwrap();
        assert_eq!(world.npc(id).unwrap().position, p(3));
    }
    assert_eq!(save(&resumed), save(&w));
    for (path, value) in [
        ("/community/npcs/0/webbed", json!(4)),
        ("/community/web_rolls", Value::Null),
    ] {
        let mut invalid = saved.clone();
        *invalid.pointer_mut(path).unwrap() = value;
        let before = save(&resumed);
        assert!(restore(&mut resumed, &invalid).is_err());
        assert_eq!(save(&resumed), before);
    }
    let mut forged = saved;
    forged["community"]["npcs"][0]["web_walker"] = json!(true);
    assert!(restore(&mut resumed, &forged).is_err());
}

/// A raider already beside the survivor can attack without walking. Its
/// first attack is delayed by the web, but does not consume an escape roll.
#[test]
fn resident_webs_slow_direct_melee_without_triggering_escape() {
    let mut w = resident_world(2, true);
    let id = w.spawn_npc("raider", p(1)).unwrap();
    w.add_field(p(1), Web, 1).unwrap();
    w.advance_time(100).unwrap();
    assert_eq!(damage(&w, BodyPart::Torso), 0);
    w.advance_time(100).unwrap();
    assert_eq!(damage(&w, BodyPart::Torso), 8);
    assert_eq!(w.npc(id).unwrap().webbed, 1);
}

/// A companion still caught on departure stays on their own floor. Returning
/// to that floor must find the same trapped guard instead of a duplicate.
#[test]
fn resident_webs_prevent_a_follower_from_crossing() {
    use crt_core::community::{Duty, NpcAction};
    let mut w = resident_world(2, true);
    let id = w.spawn_npc("friend", p(1)).unwrap();
    w.interact_npc(id, NpcAction::Follow).unwrap();
    w.add_field(p(1), Web, 3).unwrap();
    w.enter_zone("road", Some(bare(data(), "......"))).unwrap();
    let friend = w.npc(id).unwrap();
    assert_eq!(
        (friend.zone.as_str(), friend.duty, friend.webbed),
        ("valley", Duty::Guard, 3)
    );
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.npcs().count(), 1);
    assert_eq!(w.npc_at(p(1)).unwrap().webbed, 3);
}

#[path = "hazard_fields/contact.rs"]
mod contact;
#[path = "hazard_fields/fungus.rs"]
mod fungus;
