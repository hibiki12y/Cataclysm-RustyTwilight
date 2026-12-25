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
        assert!(!until_dosed(&mut w, kind, 2, effect), "{effect} L2");
        if kind == RelaxGas {
            let mut l3 = now();
            wear(&mut l3, "mask_gas");
            assert!(!until_dosed(&mut l3, kind, 3, effect), "{effect} L3");
        }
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

/// What: residents in the newer fields get BN's timed effects, damage, slip
/// downs and `WorldNews::Field` lines (with their name), the survivor gets
/// `FieldLine::Sludge`, state survives snapshot/restore, and `0.209.0` stays
/// clean. Why: closes the `sm-field-contact` resident and message gaps. How:
/// place residents on each field under current and older waves, restore mid-
/// effect and continue both worlds together.
#[test]
fn resident_fields_contact_messages_and_resume() {
    use crt_core::{community::CommunityCatalog, FieldLine, FieldNews, ResidentAil, WorldNews};

    static PEOPLE: OnceLock<CommunityCatalog> = OnceLock::new();
    let people = PEOPLE.get_or_init(|| {
        CommunityCatalog::from_json(
            &json!([
                {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
                {"type":"npc_class","id":"NC_APIS","name":"helper","job_description":"guard"},
                {"type":"npc","id":"friend","name_suffix":"friend","class":"NC_APIS","faction":"camp"},
                {"type":"npc","id":"raider","name_suffix":"raider","class":"NC_APIS","faction":"camp","attitude":10}
            ])
            .to_string(),
        )
        .unwrap()
    });
    let with_people = |wave: Wave| {
        let mut w = lane(7, wave);
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_community(people).unwrap();
        w
    };
    for (kind, level, ail) in [
        (Sludge, 2, ResidentAil::Stuck),
        (Sap, 3, ResidentAil::Sap),
        (TearGas, 3, ResidentAil::TearGas),
        (InsecticidalGas, 3, ResidentAil::Poison),
        (PollenTriffid, 2, ResidentAil::Pollen),
        (MigoAtmosphere, 3, ResidentAil::Migo),
    ] {
        let (got, news, debug) = {
            let mut w = with_people(Wave::CURRENT);
            let id = w.spawn_npc("friend", p(3)).unwrap();
            let got = (0..30).any(|_| {
                let at = w.npc(id).unwrap().position;
                w.add_field(at, kind, level).unwrap();
                w.advance_time(100).unwrap();
                w.resident_ails(id).contains_key(&ail)
            });
            let at = w.npc(id).unwrap().position;
            let debug = format!(
                "pos={at:?} field={} ails={:?} t={} hazards={}",
                w.field_at(at, kind),
                w.resident_ails(id),
                w.elapsed_moves(),
                w.hazard_fields_enabled()
            );
            (got, w.take_news(), debug)
        };
        assert!(got, "{kind:?} -> {ail:?}: {debug}");
        if kind == Sap {
            assert!(news.contains(&WorldNews::Field(FieldNews {
                line: FieldLine::Sap,
                who: Some("friend".into()),
            })));
        }
    }

    for (kind, level, expected_line) in [
        (FlameBurst, 1, FieldLine::Torched),
        (Incendiary, 3, FieldLine::IncendiaryMelt),
    ] {
        let mut w = with_people(Wave::CURRENT);
        // Place the resident adjacent to the survivor so opaque incendiary smoke cannot hide them.
        let id = w.spawn_npc("friend", p(1)).unwrap();
        let hp_before = w.npc(id).unwrap().hp;
        let mut news = Vec::new();
        let hurt = (0..10).any(|_| {
            // Paint the lane beyond the survivor so a resident fleeing fire still stands in it.
            for x in 1..24 {
                w.add_field(p(x), kind, level).unwrap();
            }
            w.advance_time(100).unwrap();
            news.extend(w.take_news());
            w.npc(id).unwrap().hp < hp_before
        });
        assert!(hurt, "{kind:?}");
        assert!(
            news.contains(&WorldNews::Field(FieldNews {
                line: expected_line,
                who: Some("friend".into()),
            })),
            "{kind:?}: {news:?}"
        );
    }

    // Hostile resident slips on lubricant while advancing.
    let mut slip_w = with_people(Wave::CURRENT);
    let raider = slip_w.spawn_npc("raider", p(8)).unwrap();
    for x in 1..24 {
        slip_w.add_field(p(x), IndustrialLubricant, 1).unwrap();
    }
    let slipped = (0..20).any(|_| {
        slip_w.advance_time(100).unwrap();
        slip_w
            .resident_ails(raider)
            .contains_key(&ResidentAil::Downed)
    });
    assert!(
        slipped,
        "pos={:?} ails={:?}",
        slip_w.npc(raider).map(|n| n.position),
        slip_w.resident_ails(raider)
    );
    let slip_news = slip_w.take_news();
    assert!(
        slip_news.contains(&WorldNews::Field(FieldNews {
            line: FieldLine::Lubricant,
            who: Some("raider".into()),
        })),
        "{slip_news:?}"
    );

    // Survivor stepping onto sludge hears FieldLine::Sludge.
    let mut sw = with_people(Wave::CURRENT);
    sw.add_field(p(1), Sludge, 2).unwrap();
    sw.apply(Action::Step(Direction::East));
    sw.advance_time(100).unwrap();
    assert!(sw.take_news().contains(&WorldNews::Field(FieldNews {
        line: FieldLine::Sludge,
        who: None,
    })));

    // Mid-state save/resume keeps resident ailments deterministic.
    let mut w = with_people(Wave::CURRENT);
    let id = w.spawn_npc("friend", p(3)).unwrap();
    let at = w.npc(id).unwrap().position;
    w.add_field(at, Sap, 3).unwrap();
    w.add_field(at, TearGas, 3).unwrap();
    w.advance_time(100).unwrap();
    let saved = save(&w);
    let mut copy = with_people(Wave::CURRENT);
    restore(&mut copy, &saved).unwrap();
    assert_eq!(copy.resident_ails(id), w.resident_ails(id));
    w.advance_time(500).unwrap();
    copy.advance_time(500).unwrap();
    assert_eq!(save(&w), save(&copy));

    // Pre-wave (0.209.0) leaves residents untouched and emits no field news.
    let mut old = with_people(Wave::of_release("0.209.0").unwrap());
    let old_id = old.spawn_npc("friend", p(3)).unwrap();
    let old_at = old.npc(old_id).unwrap().position;
    old.add_field(old_at, TearGas, 3).unwrap();
    old.add_field(old_at, Sap, 3).unwrap();
    old.add_field(old_at, Incendiary, 3).unwrap();
    old.advance_time(200).unwrap();
    assert!(old.resident_ails(old_id).is_empty());
    assert!(!old
        .take_news()
        .into_iter()
        .any(|n| matches!(n, WorldNews::Field(_))));
}

/// What: a resident wearing a gas mask resists inhaled gas fields, while a
/// bare resident gets poisoned. Why: `resident_mouth_seal` must check
/// respirators and `covers_mouth()` rather than head armor. How: spawn a
/// resident from a custom class wearing `mask_gas` on `PollenTriffid` /
/// `MigoAtmosphere` and compare against a bare resident.
#[test]
fn resident_gas_mask_blocks_breathed_fields() {
    use crt_core::{community::CommunityCatalog, ResidentAil};

    static CAT: OnceLock<Catalog> = OnceLock::new();
    let cat = CAT.get_or_init(|| {
        let mut rows: Vec<Value> = serde_json::from_str(
            &std::fs::read_to_string(
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json/field_type.json"),
            )
            .unwrap(),
        )
        .unwrap();
        rows.extend([
            json!({"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]}),
            json!({"type":"terrain","id":"t_floor","copy-from":"t_dirt"}),
            json!({"type":"terrain","id":"t_water_sh","copy-from":"t_dirt","flags":["TRANSPARENT","SWIMMABLE"]}),
            json!({"type":"TOOL_ARMOR","id":"mask_gas","name":"gas mask","weight":"500 g","volume":"1 L",
                "covers":["eyes","mouth"],"material_thickness":2,"environmental_protection":20,"coverage":100,
                "flags":["GAS_PROOF"],"max_charges":100}),
            json!({"type":"item_group","id":"gas_kit","subtype":"collection","items":[{"item":"mask_gas"}]}),
            json!({"type":"npc_class","id":"bare_cls","name":"bare","job_description":"bare",
                "worn_override":"EMPTY_GROUP"}),
            json!({"type":"npc_class","id":"masked_cls","name":"masked","job_description":"masked",
                "worn_override":"gas_kit"}),
            json!({"type":"base_weather","id":"default","spring_temp":20,"summer_temp":20,
                "autumn_temp":20,"winter_temp":20,"base_wind":"0 km/h",
                "base_wind_season_variation":100,"temperature_noise_amplitude":0,
                "temperature_daily_amplitude":0,"weather_types":["clear"]}),
            json!({"type":"weather_type","id":"clear","precip":"none"}),
        ]);
        Catalog::from_json(&Value::Array(rows).to_string()).unwrap()
    });
    static PEOPLE: OnceLock<CommunityCatalog> = OnceLock::new();
    let people = PEOPLE.get_or_init(|| {
        CommunityCatalog::from_json(
            &json!([
                {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
                {"type":"npc_class","id":"bare_cls","name":"bare","job_description":"bare",
                 "worn_override":"EMPTY_GROUP"},
                {"type":"npc_class","id":"masked_cls","name":"masked","job_description":"masked",
                 "worn_override":"gas_kit"},
                {"type":"npc","id":"bare","name_suffix":"bare","class":"bare_cls","faction":"camp"},
                {"type":"npc","id":"masked","name_suffix":"masked","class":"masked_cls","faction":"camp"}
            ])
            .to_string(),
        )
        .unwrap()
    });
    let spawn = |tpl: &str| {
        let mut w = bare(cat, "......");
        w.enable_wave(Wave::CURRENT).unwrap();
        w.seed_combat(42);
        w.set_survivor(Survivor::new(cat)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_mobility(2).unwrap();
        w.enable_environment(Calendar::default(), 7).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_radiation(0).unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_community(people).unwrap();
        let id = w.spawn_npc(tpl, p(3)).unwrap();
        (w, id)
    };
    let (mut bw, bid) = spawn("bare");
    let bare_hit = (0..30).any(|_| {
        let at = bw.npc(bid).unwrap().position;
        bw.add_field(at, PollenTriffid, 2).unwrap();
        bw.advance_time(100).unwrap();
        bw.resident_ails(bid).contains_key(&ResidentAil::Pollen)
    });
    assert!(bare_hit);

    let (mut mw, mid) = spawn("masked");
    assert!(
        mw.npc(mid)
            .unwrap()
            .gear
            .as_ref()
            .is_some_and(|g| !g.worn.is_empty()),
        "masked resident must wear mask_gas"
    );
    let masked_hit = (0..30).any(|_| {
        let at = mw.npc(mid).unwrap().position;
        mw.add_field(at, PollenTriffid, 2).unwrap();
        mw.advance_time(100).unwrap();
        mw.resident_ails(mid).contains_key(&ResidentAil::Pollen)
    });
    assert!(!masked_hit);
}

/// What: a resident inside a roofed vehicle is protected against
/// `FlameBurst`, `InsecticidalGas`, `PollenTriffid`, and `MigoAtmosphere`, and
/// `Fatigue` never hurts residents. Why: matches BN `map_field.cpp:365-374,405,
/// 446,501`. How: place a resident on a roofed vehicle tile surrounded by
/// walls and step through each field, plus check `Fatigue` on bare floor.
#[test]
fn resident_vehicle_interior_and_fatigue_rules() {
    use crt_core::community::CommunityCatalog;

    static PEOPLE: OnceLock<CommunityCatalog> = OnceLock::new();
    let people = PEOPLE.get_or_init(|| {
        CommunityCatalog::from_json(
            &json!([
                {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
                {"type":"npc_class","id":"NC_APIS","name":"helper","job_description":"guard"},
                {"type":"npc","id":"friend","name_suffix":"friend","class":"NC_APIS","faction":"camp"}
            ])
            .to_string(),
        )
        .unwrap()
    });
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".".repeat(24); 12],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(full()).unwrap(), Point { x: 1, y: 6 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(full())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_mobility(2).unwrap();
    w.enable_environment(Calendar::default(), 7).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_radiation(0).unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_vehicles(full().vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_community(people).unwrap();
    // Place an enclosed vehicle with a roofed interior aisle (`offset [-3, 1]`) and put the resident on it.
    let v_id = w
        .spawn_vehicle("cube_van", Point { x: 12, y: 6 }, Direction::East, 0)
        .unwrap();
    let seat = w
        .vehicle(v_id)
        .unwrap()
        .position([-3, 1])
        .expect("roofed cube_van interior tile");
    let spawn_at = Point { x: 2, y: 6 };
    let id = w.spawn_npc("friend", spawn_at).unwrap();
    let mut raw = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    raw["community"]["npcs"][0]["position"] = json!({"x": seat.x, "y": seat.y});
    let snap = serde_json::from_value(raw).unwrap();
    w.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(w.npc(id).unwrap().position, seat);
    let hp_before = w.npc(id).unwrap().hp;
    for (kind, level) in [
        (FlameBurst, 1),
        (InsecticidalGas, 3),
        (PollenTriffid, 2),
        (MigoAtmosphere, 1),
    ] {
        w.add_field(seat, kind, level).unwrap();
    }
    for _ in 0..10 {
        w.advance_time(100).unwrap();
    }
    assert_eq!(w.npc(id).unwrap().hp, hp_before);
    assert!(w.resident_ails(id).is_empty());

    // Fatigue must never hurt a resident on bare floor.
    let mut fw = lane(7, Wave::CURRENT);
    fw.enable_senses(Calendar::default()).unwrap();
    fw.enable_community(people).unwrap();
    let fid = fw.spawn_npc("friend", p(5)).unwrap();
    let fhp = fw.npc(fid).unwrap().hp;
    for _ in 0..15 {
        let at = fw.npc(fid).unwrap().position;
        fw.add_field(at, Fatigue, 3).unwrap();
        fw.advance_time(100).unwrap();
    }
    assert_eq!(fw.npc(fid).unwrap().hp, fhp);
    assert!(!fw.take_news().into_iter().any(
        |n| matches!(n, crt_core::WorldNews::Field(f) if f.line == crt_core::FieldLine::Teleported)
    ));
}

/// What: a mod JSON overriding `fd_fog`'s `effects` applies generically to
/// survivor, resident, and monster (surviving snapshot/restore, inert on
/// `0.209.0`), and monster `fd_acid` applies `Corroding` under
/// `SM_FIELD_CONTACT`. Why: closes the `sm-field-contact` data-driven effects
/// and monster acid corrosion gaps. How: overlay `fd_fog` in a test catalog
/// and expose survivor, resident, and monster.
#[test]
fn mod_field_effects_override_and_monster_acid_corrodes() {
    use crt_core::{community::CommunityCatalog, MonsterCondition, ResidentAil};

    static MOD_CAT: OnceLock<Catalog> = OnceLock::new();
    let cat = MOD_CAT.get_or_init(|| {
        let mut rows: Vec<Value> = serde_json::from_str(
            &std::fs::read_to_string(
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json/field_type.json"),
            )
            .unwrap(),
        )
        .unwrap();
        for row in &mut rows {
            if row["id"] == "fd_fog" {
                row["intensity_levels"][0]["effects"] = json!([{
                    "effect_id": "poison",
                    "body_part": "num_bp",
                    "intensity": 1,
                    "min_duration": "30 seconds",
                    "max_duration": "30 seconds",
                    "is_environmental": false
                }]);
            }
        }
        rows.extend(
            serde_json::from_str::<Vec<Value>>(
                &std::fs::read_to_string(
                    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json/effects.json"),
                )
                .unwrap(),
            )
            .unwrap(),
        );
        rows.extend([
            json!({"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]}),
            json!({"type":"terrain","id":"t_floor","copy-from":"t_dirt"}),
            json!({"type":"terrain","id":"t_water_sh","copy-from":"t_dirt","flags":["TRANSPARENT","SWIMMABLE"]}),
            json!({"type":"MONSTER","id":"mon_dog","name":"dog","hp":50,"speed":100,
                "aggression":0,"morale":100,"material":["flesh"],"flags":["SEES","WARM","IMMOBILE"]}),
            json!({"type":"base_weather","id":"default","spring_temp":20,"summer_temp":20,
                "autumn_temp":20,"winter_temp":20,"base_wind":"0 km/h",
                "base_wind_season_variation":100,"temperature_noise_amplitude":0,
                "temperature_daily_amplitude":0,"weather_types":["clear"]}),
            json!({"type":"weather_type","id":"clear","precip":"none"}),
        ]);
        Catalog::from_json(&Value::Array(rows).to_string()).unwrap()
    });
    static PEOPLE: OnceLock<CommunityCatalog> = OnceLock::new();
    let people = PEOPLE.get_or_init(|| {
        CommunityCatalog::from_json(
            &json!([
                {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
                {"type":"npc_class","id":"NC_APIS","name":"helper","job_description":"guard"},
                {"type":"npc","id":"friend","name_suffix":"friend","class":"NC_APIS","faction":"camp"}
            ])
            .to_string(),
        )
        .unwrap()
    });
    let build = |wave: Wave| {
        let mut w = bare(cat, "............");
        w.enable_wave(wave).unwrap();
        w.seed_combat(42);
        w.set_survivor(Survivor::new(cat)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_mobility(2).unwrap();
        w.enable_environment(Calendar::default(), 7).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_radiation(0).unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_community(people).unwrap();
        w
    };

    let mut w = build(Wave::CURRENT);
    let npc_id = w.spawn_npc("friend", p(3)).unwrap();
    w.spawn_monster(p(7), "mon_dog").unwrap();
    w.add_field(w.player(), Fog, 1).unwrap();
    w.add_field(p(3), Fog, 1).unwrap();
    w.add_field(p(7), Fog, 1).unwrap();
    w.advance_time(100).unwrap();
    assert!(w.native_modifiers().any(|m| m.id == "poison"));
    assert!(w.resident_ails(npc_id).contains_key(&ResidentAil::Poison));
    assert!(w
        .monster_conditions(&w.monsters()[0])
        .iter()
        .any(|c| c.kind == MonsterCondition::Poisoned));

    let saved = save(&w);
    let mut copy = build(Wave::CURRENT);
    copy.spawn_monster(p(7), "mon_dog").unwrap();
    restore(&mut copy, &saved).unwrap();
    assert!(copy
        .resident_ails(npc_id)
        .contains_key(&ResidentAil::Poison));

    let mut old = build(Wave::of_release("0.209.0").unwrap());
    let old_npc = old.spawn_npc("friend", p(3)).unwrap();
    old.spawn_monster(p(7), "mon_dog").unwrap();
    old.add_field(old.player(), Fog, 1).unwrap();
    old.add_field(p(3), Fog, 1).unwrap();
    old.add_field(p(7), Fog, 1).unwrap();
    old.advance_time(100).unwrap();
    assert!(!old.native_modifiers().any(|m| m.id == "poison"));
    assert!(old.resident_ails(old_npc).is_empty());

    // Monster standing in fd_acid becomes Corroding under SM_FIELD_CONTACT only.
    let mut aw = now();
    aw.spawn_monster(p(12), "mon_dog").unwrap();
    let corroded = (0..10).any(|_| {
        let at = aw.monsters()[0].position;
        aw.add_field(at, Acid, 3).unwrap();
        aw.advance_time(100).unwrap();
        aw.monster_conditions(&aw.monsters()[0])
            .iter()
            .any(|c| c.kind == MonsterCondition::Corroding)
    });
    assert!(corroded, "fd_acid must corrode grounded monsters");

    let mut old_aw = older();
    old_aw.spawn_monster(p(12), "mon_dog").unwrap();
    let old_corroded = (0..10).any(|_| {
        let Some(m) = old_aw.monsters().first() else {
            return false;
        };
        let at = m.position;
        old_aw.add_field(at, Acid, 3).unwrap();
        old_aw.advance_time(100).unwrap();
        old_aw.monsters().first().is_some_and(|m| {
            old_aw
                .monster_conditions(m)
                .iter()
                .any(|c| c.kind == MonsterCondition::Corroding)
        })
    });
    assert!(!old_corroded);
}

/// What: intensity levels that omit `effects` in `field_type.json` inherit the
/// previous level's effects, so L2/L3 `Oil` still slips and L2 `Soda` / L3
/// `Syrup` still sticks to survivors and monsters. Why: matches BN
/// `src/map/field_type.cpp:207`. How: step across L2/L3 `Oil` and stand on L2
/// `Soda` / L3 `Syrup`.
#[test]
fn field_effects_inherit_across_intensity_levels() {
    let slipped = |level: u8| {
        let mut w = now();
        for x in 1..24 {
            w.add_field(p(x), Oil, level).unwrap();
        }
        (1..24).any(|_| {
            w.apply(Action::Step(Direction::East));
            w.native_modifiers().any(|m| m.id == "downed")
                || w.combat_conditions()
                    .contains_key(&crt_core::CombatCondition::Downed)
        })
    };
    assert!(slipped(2), "Oil L2 must inherit L1 slip effect");
    assert!(slipped(3), "Oil L3 must inherit L1 slip effect");

    for (kind, level) in [(Soda, 2), (Syrup, 3)] {
        let mut w = now();
        apply(&mut w, kind, level);
        assert!(
            w.native_modifiers().any(|m| m.id == "sap"),
            "{kind:?} L{level} must inherit sap effect"
        );
    }
}
