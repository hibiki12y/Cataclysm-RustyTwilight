//! The profile of a resident on the small made-up camp of the feature tests,
//! the list of effects on the real data and the two spells that reach health.
use super::super::features::tests::{bytes, empty_camp, load, new_game, refusal};
use super::*;
use crate::{
    catalog::checkout, world::combat::Impact, AttackReport, Combatant, DamageType, DamageUnit,
    MapSpec, Point, Survivor, Wave,
};
use serde_json::{json, Value};

fn part(hp: u16, max: u16, broken: bool) -> ResidentPart {
    ResidentPart { hp, max, broken }
}

/// Torso, head, arms and legs.
fn parts(hp: [u16; 6], max: u16) -> Parts {
    let mut parts = hp.map(|hp| part(hp, max, false));
    for p in parts.iter_mut().skip(2) {
        p.broken = p.hp == 0;
    }
    Parts::new(parts)
}

fn effect(id: &str, on: &str, seconds: u32, intensity: u16, permanent: bool) -> Affliction {
    Affliction {
        id: id.into(),
        part: on.into(),
        start: 0,
        seconds,
        intensity,
        permanent,
    }
}

/// A resident of strength 8, so 84 health, with 84 on every part.
fn profile() -> Profile {
    let implant = |powered| ResidentImplant {
        id: "cell".into(),
        powered,
        charge: 3,
        ammo: Some(Ammo {
            id: "battery".into(),
            count: 4,
        }),
        disabled_until: 500,
        auto_start: Some(30),
        energy: 9,
    };
    let mut rules = Rules {
        engagement: Engagement::All,
        aim: Aim::Precise,
        reserve: 25,
        recharge: 90,
        forced: BTreeMap::from([(AllyRule::AllowSleep, false)]),
        pickup: vec![PickupRule {
            rule: "*ammo*".into(),
            active: true,
            exclude: false,
        }],
        ..Rules::default()
    };
    rules.on.extend([AllyRule::UseSilent, AllyRule::AllowSleep]);
    Profile {
        parts: Some(parts([43, 84, 0, 84, 12, 84], 84)),
        afflictions: vec![
            effect("wrapped", "leg_l", 86_400, 9, false),
            effect("marked", "num_bp", 60, 1, false),
            effect("rotting", "arm_l", 30_000, 2, true),
        ],
        implants: vec![implant(true), implant(false)],
        power: Some(Power {
            joules: 500,
            limit: 100_000,
        }),
        mutations: BTreeMap::from([(
            "HORNED".into(),
            ResidentTrait {
                current: true,
                active: true,
                charge: 7,
                ..ResidentTrait::default()
            },
        )]),
        rules: Some(rules),
        post: Some([-31, 40, 0]),
        restock: Some(25_920_000),
        errand: Some(Errand {
            mission: "_old_job".into(),
            role: "scout".into(),
            place: [-2, 1, 0],
        }),
    }
}

fn game(profile: Profile) -> World<'static> {
    let mut w = new_game();
    w.install_profile(1, profile).unwrap();
    w
}

fn health(w: &World<'_>) -> (u16, Vec<u16>) {
    let n = w.npc(1).unwrap();
    let parts = n.profile().and_then(|p| p.parts.as_ref());
    let pools = parts.into_iter().flat_map(|p| p.iter());
    (n.hp, pools.map(|(_, p)| p.hp).collect())
}

/// Every stored value must survive a save. Save, load into the same start and
/// save again: the bytes, the profile and the derived health must agree.
#[test]
fn every_value_of_a_profile_survives_a_save() {
    let w = game(profile());
    assert_eq!(w.npc(1).unwrap().hp, 43);
    let loaded = load(game(profile()), &bytes(&w)).unwrap();
    assert_eq!(bytes(&loaded), bytes(&w));
    let kept = loaded.npc(1).unwrap().profile().unwrap();
    assert_eq!(kept, w.npc(1).unwrap().profile().unwrap());
    assert_eq!((kept.implants.len(), kept.restock), (2, Some(25_920_000)));
    assert!(!loaded.npc(1).unwrap().rules().allows(AllyRule::AllowSleep));
}

/// An effect of 60 turns is still there 60 turns later and gone after one
/// more. A game saved between the two goes on exactly as the one that did not.
#[test]
fn an_effect_ends_in_the_turn_after_its_count_also_after_a_load() {
    let mut w = game(profile());
    w.advance_time(6_000).unwrap();
    assert_eq!(w.resident_effects(1).len(), 3);
    let mut loaded = load(game(profile()), &bytes(&w)).unwrap();
    for w in [&mut w, &mut loaded] {
        w.advance_time(100).unwrap();
        let ids: Vec<_> = w
            .resident_effects(1)
            .iter()
            .map(|e| e.id.to_owned())
            .collect();
        assert_eq!(ids, ["rotting", "wrapped"]);
    }
    assert_eq!(bytes(&loaded), bytes(&w));
    load(game(profile()), &bytes(&w)).unwrap();
}

/// A profile with nothing but a short effect disappears with it, and the
/// later save of a start that had one still loads.
#[test]
fn an_empty_profile_is_not_stored() {
    let only = || Profile {
        afflictions: vec![effect("marked", "num_bp", 2, 1, false)],
        ..Profile::default()
    };
    let mut w = game(only());
    w.advance_time(400).unwrap();
    assert!(w.npc(1).unwrap().profile().is_none());
    assert!(!bytes(&w).contains("features"));
    load(game(only()), &bytes(&w)).unwrap();
    assert!(game(Profile::default()).npc(1).unwrap().profile().is_none());
}

/// `int_dur_factor` sets the level to left / factor + 1 after the first turn,
/// as `effect::set_duration` of BN does, and a permanent effect keeps its
/// level. A maximum duration limits what an import brings.
#[test]
fn the_level_follows_the_time_left() {
    let mut extra = profile();
    extra
        .afflictions
        .push(effect("brief", "num_bp", 1_000, 1, false));
    let mut w = game(extra);
    let level = |w: &World<'_>, id: &str| {
        let effects = w.resident_effects(1);
        let effect = effects.iter().find(|e| e.id == id).unwrap();
        (effect.level, effect.seconds)
    };
    assert_eq!(level(&w, "brief").1, Some(30));
    for (moves, expected) in [(0, 9), (100, 4), (2_159_900, 4), (100, 3)] {
        w.advance_time(moves).unwrap();
        assert_eq!(level(&w, "wrapped").0, expected, "{}", w.elapsed_moves);
    }
    assert_eq!(level(&w, "rotting"), (2, None));
}

/// A buff of a martial art loses one level in each turn that begins with less
/// than its longest time left, as `effect::decay` of BN does. The buff here
/// lasts 3 turns, so a fresh one keeps its level for the first turn. The level
/// follows from the saved start alone, so a load cannot change it.
#[test]
fn a_martial_art_buff_loses_levels() {
    let data = checkout::data();
    let kind = data.effect_kind("mabuff:buff_barbaran_onblock").unwrap();
    for (seconds, expected) in [(2, [2, 1, 1]), (3, [2, 2, 1])] {
        let buff = effect("mabuff:buff_barbaran_onblock", "num_bp", seconds, 2, false);
        let levels = [0, 100, 200].map(|now| buff.level(kind, now));
        assert_eq!(levels, expected, "{seconds}");
    }
}

/// Damage without a known part takes the torso, and `hp` follows the worse of
/// torso and head, scaled to the resident and rounded up.
#[test]
fn health_is_the_worse_of_torso_and_head() {
    let mut w = game(profile());
    w.hurt_npc(1, 10);
    assert_eq!(health(&w), (33, vec![33, 84, 0, 84, 12, 84]));

    let mut tough = parts([50, 100, 100, 100, 100, 100], 100);
    assert_eq!(tough.vital(84), 42);
    let mut w = game(Profile {
        parts: Some(tough.clone()),
        ..Profile::default()
    });
    w.hurt_part(1, BodyPart::Torso, 10);
    assert_eq!(health(&w).0, 34);
    w.hurt_part(1, BodyPart::Head, 7);
    assert_eq!(health(&w), (34, vec![40, 93, 100, 100, 100, 100]));
    tough.hurt(BodyPart::Torso, 49);
    assert_eq!(tough.vital(84), 1, "a living resident never has zero");
    let mut loaded = load(
        game(Profile {
            parts: Some(parts([50, 100, 100, 100, 100, 100], 100)),
            ..Profile::default()
        }),
        &bytes(&w),
    )
    .unwrap();
    assert_eq!(health(&loaded), health(&w));
    loaded.hurt_part(1, BodyPart::LegL, 1);
    assert_eq!(health(&loaded).0, 34);
}

fn blow(w: &mut World<'_>, at: BodyPart, amount: u16) -> u16 {
    let mut report =
        AttackReport::landed(Combatant::Monster("raider".into()), Combatant::Resident(1));
    report.part = Some(at);
    let units = [DamageUnit {
        kind: DamageType::Bash,
        amount,
        penetration: 0,
    }];
    w.hit_resident(1, report, Impact::ordinary(&units))
}

/// A blow on a limb takes at most what the limb has, breaks it at zero and
/// spares the rest of the body. The broken limb survives a save.
#[test]
fn a_limb_takes_its_own_damage_and_breaks() {
    let mut w = game(profile());
    assert_eq!(blow(&mut w, BodyPart::ArmR, 100), 84);
    assert_eq!(health(&w), (43, vec![43, 84, 0, 0, 12, 84]));
    assert_eq!(blow(&mut w, BodyPart::ArmR, 100), 0);
    let parts = w.npc(1).unwrap().profile().unwrap().parts.clone().unwrap();
    assert!(parts
        .iter()
        .all(|(at, p)| p.broken == (p.hp == 0) || at.is_vital()));
    let loaded = load(game(profile()), &bytes(&w)).unwrap();
    assert_eq!(bytes(&loaded), bytes(&w));
}

/// The eyes belong to the head, and a resident without a head is dead. The
/// dead keep no profile and drop what they carried. So does a death without a
/// blow, such as thirst.
#[test]
fn death_takes_the_profile_and_drops_the_gear() {
    let mut weak = profile();
    weak.parts = Some(parts([84, 5, 84, 84, 84, 84], 84));
    let mut w = game(weak);
    assert_eq!(blow(&mut w, BodyPart::Eyes, 30), 5);
    for mut w in [w, {
        let mut w = game(profile());
        w.hurt_npc(1, u16::MAX);
        w
    }] {
        let n = w.npc(1).unwrap();
        assert_eq!(
            (n.hp, n.profile().is_none(), n.gear.is_none()),
            (0, true, true)
        );
        assert!(!bytes(&w).contains("features"));
        w.advance_time(100).unwrap();
    }
}

/// BN `healall` gives every part the same amount. The broken arm stays broken
/// until it is whole. Without parts a heal fills the single number as before.
#[test]
fn healing_reaches_every_part() {
    let mut w = game(profile());
    assert_eq!(w.heal_resident(1, 30), 30);
    assert_eq!(health(&w), (73, vec![73, 84, 30, 84, 42, 84]));
    let broken = |w: &World<'_>| {
        let parts = w.npc(1).unwrap().profile().unwrap().parts.clone().unwrap();
        let any = parts.iter().any(|(_, p)| p.broken);
        any
    };
    assert!(broken(&w));
    load(game(profile()), &bytes(&w)).unwrap();
    assert_eq!(w.heal_resident(1, 54), 54);
    assert_eq!(health(&w), (84, vec![84; 6]));
    assert!(!broken(&w));
    load(game(profile()), &bytes(&w)).unwrap();

    let mut plain = new_game();
    plain.hurt_npc(1, 34);
    assert_eq!(plain.heal_resident(1, 100), 34);
    assert_eq!(plain.npc(1).unwrap().hp, 84);
}

/// A save is trusted only as far as the start explains it. Each edit of the
/// health, an effect, a rule or a missing field is refused, and so is an
/// effect that the data does not know.
#[test]
fn an_edited_profile_is_refused() {
    let w = game(profile());
    let save: Value = serde_json::from_str(&bytes(&w)).unwrap();
    let mut rows = save["community"]["npcs"][0]["features"]["profile"]["afflictions"].clone();
    rows.as_array_mut().unwrap().remove(0);
    let mut later = rows.clone();
    later[0]["seconds"] = json!(61);
    let mut unknown = rows.clone();
    unknown[0]["id"] = json!("nosuch");
    for (path, value, reason) in [
        ("/hp", json!(44), "invalid resident profile"),
        (
            "/features/profile/parts/0/max",
            json!(85),
            "invalid resident profile",
        ),
        (
            "/features/profile/parts/0/hp",
            json!(85),
            "invalid resident profile",
        ),
        (
            "/features/profile/parts/0/broken",
            json!(true),
            "invalid resident profile",
        ),
        (
            "/features/profile/parts/2/broken",
            json!(false),
            "invalid resident profile",
        ),
        (
            "/features/profile/afflictions",
            rows,
            "invalid resident profile",
        ),
        (
            "/features/profile/afflictions",
            later,
            "invalid resident profile",
        ),
        (
            "/features/profile/afflictions",
            unknown,
            "unknown resident effect nosuch",
        ),
        (
            "/features/profile/rules/engagement",
            json!("hit"),
            "invalid resident profile",
        ),
        (
            "/features/profile/restock",
            Value::Null,
            "invalid resident profile",
        ),
        (
            "/features/profile/power/joules",
            json!(501),
            "invalid resident profile",
        ),
        ("/features/profile", Value::Null, "invalid resident profile"),
        ("/features/profile/mood", json!(1), "unknown field `mood`"),
    ] {
        let error = refusal(game(profile()), &w, path, value);
        assert!(error.contains(reason), "{path}: {error}");
    }
}

/// An import may only bring what CRT knows and can hold, and only into a game
/// that has not begun. A refusal changes nothing.
#[test]
fn a_new_profile_is_checked() {
    let edits: [fn(&mut Profile); 12] = [
        |p| p.afflictions[0].id = "nosuch".into(),
        |p| p.afflictions[0].id = "webbed".into(),
        |p| p.afflictions[0].part = "tail".into(),
        |p| p.afflictions[2].permanent = false,
        |p| p.afflictions.push(p.afflictions[0].clone()),
        |p| {
            p.power = Some(Power {
                joules: 2,
                limit: 1,
            })
        },
        |p| p.post = Some([0, 0, 11]),
        |p| p.restock = Some(259_200_001),
        |p| p.parts = Some(parts([0, 84, 84, 84, 84, 84], 84)),
        |p| p.implants = vec![p.implants[0].clone(); 4097],
        |p| p.implants[0].id = "nosuch".into(),
        |p| {
            let trait_ = p.mutations["HORNED"];
            p.mutations.insert("WEB_WALKER".into(), trait_);
        },
    ];
    for (i, edit) in edits.into_iter().enumerate() {
        let mut w = new_game();
        let before = bytes(&w);
        let mut bad = profile();
        edit(&mut bad);
        assert!(w.install_profile(1, bad).is_err(), "edit {i}");
        assert_eq!(bytes(&w), before, "edit {i}");
    }
    let mut late = new_game();
    late.advance_time(100).unwrap();
    assert!(late.install_profile(1, profile()).is_err());
}

/// A campaign from before this wave takes no profile: not from an import and
/// not from an edited save. Its blows and saves stay as they were.
#[test]
fn an_earlier_campaign_has_no_profile() {
    let kept = serde_json::to_value(game(profile()).snapshot().unwrap()).unwrap();
    let kept = kept["community"]["npcs"][0]["features"].clone();
    for wave in [None, Wave::of_release("0.209.0")] {
        let start = || {
            let mut w = empty_camp();
            if let Some(wave) = wave {
                w.enable_wave(wave).unwrap();
            }
            w.spawn_npc("cook", Point { x: 1, y: 1 }).unwrap();
            w
        };
        let mut w = start();
        assert!(w.install_profile(1, profile()).is_err());
        assert_eq!(blow(&mut w, BodyPart::ArmR, 10), 10);
        assert_eq!(w.npc(1).unwrap().hp, 74);
        assert!(!bytes(&w).contains("features"));
        let mut save: Value = serde_json::from_str(&bytes(&w)).unwrap();
        save["community"]["npcs"][0]["features"] = kept.clone();
        let error = load(start(), &save.to_string()).unwrap_err().to_string();
        assert_eq!(error, "resident state profile needs the rules of wave 3");
    }
}

/// BN does not write `permanent` for an effect whose type has it, so the list
/// must hold every effect type of the data with that flag. It also holds the
/// effects that BN makes from martial art buffs.
#[test]
fn every_effect_of_the_data_is_known() {
    fn scan(dir: &std::path::Path, rows: &mut BTreeMap<String, bool>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                scan(&path, rows);
            } else if path.extension().is_some_and(|e| e == "json") {
                let text = std::fs::read_to_string(&path).unwrap();
                let value: Value = serde_json::from_str(&text).unwrap();
                for row in value.as_array().into_iter().flatten() {
                    if row["type"] == "effect_type" {
                        let id = row["id"].as_str().unwrap().to_owned();
                        rows.insert(id, row["permanent"] == true);
                    }
                }
            }
        }
    }
    let data = checkout::data();
    let mut rows = BTreeMap::new();
    scan(&checkout::data_root().join("json"), &mut rows);
    assert!(rows.len() > 250, "{}", rows.len());
    for (id, permanent) in &rows {
        let kind = data.effect_kind(id).unwrap_or_else(|| panic!("{id}"));
        assert_eq!(kind.permanent, *permanent, "{id}");
    }
    let of = |id: &str| data.effect_kind(id).unwrap();
    for (id, period, max) in [("bite", 1_800, 2), ("infected", 28_800, 3)] {
        assert_eq!(
            (of(id).permanent, of(id).period, of(id).max_intensity),
            (true, period, max)
        );
    }
    let bandaged = of("bandaged");
    assert_eq!(
        (bandaged.permanent, bandaged.period, bandaged.max_intensity),
        (false, 21_600, 16)
    );
    assert_eq!(of("disabled").name(1), Some("Disabled"));
    assert_eq!(of("sleep_deprived").period, 480);
    let buff = of("mabuff:buff_barbaran_onblock");
    assert_eq!((buff.max_intensity, buff.max_duration), (2, 3));
}

/// A healing spell and a damaging spell on a companion change the parts and
/// the one health value together.
#[test]
fn spells_change_parts_and_health() {
    // Only the extended rules let an attack spell reach a resident.
    static DATA: std::sync::OnceLock<crate::Catalog> = std::sync::OnceLock::new();
    let data = DATA.get_or_init(|| {
        let pack = checkout::data_root().join("mods/MagicalNights");
        let mut data = crate::Catalog::load(&checkout::data_root().join("json")).unwrap();
        data.enable_implant_rules();
        data.load_spells(&pack.join("Spells")).unwrap();
        data.enable_spell_effects(&pack).unwrap();
        data
    });
    let at = |x| Point { x, y: 1 };
    let start = || {
        let spec: MapSpec = serde_json::from_value(
            json!({"rows":[".........",".........","........."],"fill_ter":"t_floor"}),
        )
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), at(1)).unwrap();
        w.seed_combat(42);
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_magic(20, &[("druidic_healing", 15), ("jolt", 15)])
            .unwrap();
        w.enable_community(data.community_catalog().unwrap())
            .unwrap();
        w.spawn_npc("survivor_camper", at(3)).unwrap();
        // Pools far above the 84 of `Npc::max_hp`, so the two values differ.
        let hurt = parts([970, 1000, 1, 1000, 1000, 1000], 1000);
        w.install_profile(
            1,
            Profile {
                parts: Some(hurt),
                ..Profile::default()
            },
        )
        .unwrap();
        w
    };
    let scaled = |torso: u16| (u32::from(torso) * 84).div_ceil(1000) as u16;
    let mut w = start();
    assert_eq!(w.npc(1).unwrap().max_hp(), 84);
    let healed = w.cast_spell("druidic_healing", at(3)).unwrap().healed;
    assert!(healed > 0);
    let (hp, pools) = health(&w);
    let torso = (970 + healed).min(1000);
    assert_eq!((hp, pools[0], pools[2]), (scaled(torso), torso, 1 + healed));
    let mut w = start();
    let report = w.cast_spell("jolt", at(3)).unwrap();
    let dealt = report.hits[0].damage.dealt;
    assert!(dealt > 0);
    let (hp, after) = health(&w);
    assert_eq!(
        (hp, after[0], after[2]),
        (scaled(970 - dealt), 970 - dealt, 1)
    );
}
