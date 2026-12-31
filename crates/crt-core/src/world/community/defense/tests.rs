//! Residents who dodge, wear armor and bleed, on the real data.
use super::*;
use crate::world::combat::Impact;
use crate::{
    community::{CommunityCatalog, NpcGear},
    vehicles::VehicleCatalog,
    Action, Calendar, Catalog, MapLibrary, MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn data() -> &'static (Catalog, CommunityCatalog, VehicleCatalog) {
    static DATA: OnceLock<(Catalog, CommunityCatalog, VehicleCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (items, _): (Catalog, MapLibrary) = Catalog::load_with_maps(&root).unwrap();
        let people = CommunityCatalog::load(&root).unwrap();
        let cars = items.vehicle_catalog().unwrap().clone();
        (items, people, cars)
    })
}

/// The survivor east of a camper on open pavement, both at noon.
fn yard(wave: Option<Wave>, garments: &[&str]) -> World<'static> {
    let (items, people, cars) = data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":vec![".".repeat(24); 24],"fill_ter":"t_pavement"
    }))
    .unwrap();
    let mut w = World::new(spec.build(items).unwrap(), at(11, 10)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(items)).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_lifecycle(42).unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.enable_monster_guns().unwrap();
    let day = Calendar::new(15, 12, 30).unwrap();
    w.enable_senses(day).unwrap();
    w.enable_mobility(0).unwrap();
    w.enable_environment(day, 9).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    w.enable_animal_mounts(175).unwrap();
    w.enable_vehicles(cars, day).unwrap();
    w.enable_community(people).unwrap();
    let id = w.spawn_npc("survivor_camper", at(10, 10)).unwrap();
    w.clear_npc_gear(id);
    for garment in garments {
        dress(&mut w, garment);
    }
    w
}

fn open() -> World<'static> {
    yard(Some(Wave::CURRENT), &[])
}

fn dress(w: &mut World<'_>, garment: &str) {
    let id = w.place_single_by_id(at(11, 11), garment).unwrap();
    w.store_cargo(id).unwrap();
    w.npc_mut(1)
        .gear
        .get_or_insert_with(NpcGear::default)
        .worn
        .push(id);
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(mut start: World<'static>, save: Value) -> anyhow::Result<World<'static>> {
    start.restore_snapshot(&serde_json::from_value(save)?, |_| unreachable!())?;
    Ok(start)
}

fn swing(kind: DamageType, amount: f32) -> Swing {
    Swing {
        kind,
        amount,
        multiplier: 1.0,
        armor: 1.0,
        penetration: 0,
    }
}

/// A monster hit on a part, without the hit roll.
fn blow(w: &mut World<'_>, part: BodyPart, swings: &[Swing], savage: bool) -> u16 {
    let mut report = AttackReport::new(
        Combatant::Monster("mon_wolf".into()),
        Combatant::Resident(1),
        10,
        0,
    );
    report.part = Some(part);
    let now = w.elapsed_moves;
    w.hit_resident_swings(1, report, swings.to_vec(), savage, true, now)
}

fn bleeding<'a>(w: &'a World<'_>) -> Vec<&'a Affliction> {
    let profile = w.npc(1).unwrap().profile();
    let all = profile.into_iter().flat_map(|p| &p.afflictions);
    all.filter(|a| a.id == BLEED).collect()
}

fn health(w: &World<'_>, part: BodyPart) -> u16 {
    w.npc(1).unwrap().part_hp(part)
}

/// Melee of a monster and of the survivor can miss a resident, and a second
/// attack of the same turn meets a lower dodge. The share of blows that do not
/// hit follows the normal roll of 25 around five times the melee skill 4 of a
/// zombie against five times the dodge.
#[test]
fn a_resident_dodges_both_attackers() {
    let mut w = open();
    let dodge = w.resident_dodge(1);
    assert!(dodge >= 1.0, "{dodge}");
    w.spawn_monster(at(9, 10), "mon_zombie").unwrap();
    let full = w.npc(1).unwrap().hp;
    let mut results = [0_u32; 2];
    let mut dodged_twice = 0;
    for _ in 0..1000 {
        for (second, result) in results.iter_mut().enumerate() {
            let roll = crate::world::combat::hit_roll(&mut w.combat_state().rolls, 4.0) as i32;
            let report = w.face(1, Combatant::Player, roll, 0, 0);
            if report.result != HitResult::Hit {
                *result += 1;
                assert!(report.part.is_none());
                dodged_twice += u32::from(second == 1 && report.result == HitResult::Dodge);
            } else {
                assert!(report.part.is_some());
            }
        }
        w.npc_mut(1).features.defense = None;
    }
    // BN's dodge_roll is the dodge times five; the roll averages 20.
    let below = |bound: f32| {
        let z = (bound - 20.0) / 25.0;
        0.5 * (1.0 + (0.798 * (z + 0.0447 * z * z * z)).tanh())
    };
    let share = |dodge: f32| below((dodge.max(0.0) * 5.0).floor());
    // Only an attack up to the dodge roll spends the dodge of the first one.
    let spent = below((dodge * 5.0).ceil() + 1.0);
    let second = spent * share(dodge - 2.0) + (1.0 - spent) * share(dodge);
    for (count, expected) in results.iter().zip([share(dodge), second]) {
        let measured = *count as f32 / 1000.0;
        assert!((measured - expected).abs() < 0.06, "{measured} {expected}");
    }
    assert!(dodged_twice > 0);
    assert_eq!(w.npc(1).unwrap().hp, full);

    let mut missed = 0;
    let mut cost = 0;
    for _ in 0..200 {
        w.npc_mut(1).features.defense = None;
        let before = w.npc(1).unwrap().hp;
        if w.strike_npc(at(10, 10), &mut cost) == Outcome::Missed {
            missed += 1;
            assert_eq!((w.npc(1).unwrap().hp, w.damage_dealt), (before, 0));
            let report = w.combat_report().unwrap().attacks.last().unwrap();
            assert!(report.damage.is_empty() && report.part.is_none());
            assert_eq!(report.dodge_roll, (dodge * 5.0).floor() as i32);
        }
        w.npc_mut(1).hp = full;
        w.npc_mut(1).features.profile = None;
    }
    assert!(missed > 0 && missed < 200, "{missed}");
}

/// A garment taken into the hands from the pickup question is no weapon of
/// the catalog, but BN `Character::melee_attack` swings whatever is held. Why:
/// each blow at a person missed. How: hold a sheet and count the hits.
#[test]
fn a_held_garment_can_hit_a_resident() {
    let mut w = open();
    w.set_manual_pickup(true);
    let sheet = w.place_single_by_id(at(11, 11), "sheet").unwrap();
    let kind = w.instance(sheet).unwrap().kind;
    assert!(w.weapon_stats(kind).is_none());
    w.apply(Action::EquipPickup(sheet, crate::PickupGear::Wield));
    assert_eq!(w.weapon_instance(), Some(sheet));
    let full = w.npc(1).unwrap().hp;
    let (mut hits, mut cost) = (0, 0);
    for _ in 0..200 {
        w.npc_mut(1).features.defense = None;
        hits += u32::from(w.strike_npc(at(10, 10), &mut cost) != Outcome::Missed);
        w.npc_mut(1).hp = full;
        w.npc_mut(1).features.profile = None;
    }
    assert!(hits > 0 && hits < 200, "{hits}");
}

/// A sleeper and a resident under narcosis cannot dodge, a snare halves the
/// dodge (`Character::get_dodge`).
#[test]
fn sleep_and_snares_take_the_dodge() {
    let mut w = open();
    let dodge = w.resident_dodge(1);
    w.npc_mut(1).needs.sleeping = true;
    assert_eq!(w.resident_dodge(1), 0.0);
    w.npc_mut(1).needs.sleeping = false;
    let held = |id: &str| Affliction {
        id: id.into(),
        part: "num_bp".into(),
        start: 0,
        seconds: 100,
        intensity: 1,
        permanent: false,
    };
    for (effect, left) in [("beartrap", dodge / 2.0), ("narcosis", 0.0)] {
        w.npc_mut(1).features.profile = Some(Box::new(Profile {
            afflictions: vec![held(effect)],
            ..Profile::default()
        }));
        assert_eq!(w.resident_dodge(1), left, "{effect}");
    }
}

/// Only clothes over the struck part count, each in turn from the outside. A
/// chainmail vest stops 18 of a cut on the torso and nothing on a leg. A leg
/// wound leaves the one health number alone.
#[test]
fn only_the_garment_over_the_wound_helps() {
    let mut w = yard(Some(Wave::CURRENT), &["chainmail_vest"]);
    let full = w.npc(1).unwrap().hp;
    assert_eq!(
        blow(
            &mut w,
            BodyPart::Torso,
            &[swing(DamageType::Cut, 40.0)],
            false
        ),
        22
    );
    let row = w.combat_report().unwrap().attacks.last().unwrap().damage[0];
    assert_eq!((row.raw, row.blocked, row.dealt), (40, 18, 22));
    assert_eq!(health(&w, BodyPart::Torso), full - 22);
    let torso = w.npc(1).unwrap().hp;
    let armor = w.combat_state().armor.0;
    assert_eq!(
        blow(
            &mut w,
            BodyPart::LegL,
            &[swing(DamageType::Cut, 40.0)],
            false
        ),
        40
    );
    assert_eq!(w.combat_state().armor.0, armor, "no garment, no draw");
    assert_eq!(health(&w, BodyPart::LegL), full - 40);
    assert_eq!(w.npc(1).unwrap().hp, torso);

    let mut w = yard(Some(Wave::CURRENT), &["fencing_jacket", "chainmail_vest"]);
    assert_eq!(
        blow(
            &mut w,
            BodyPart::Torso,
            &[swing(DamageType::Bash, 30.0)],
            false
        ),
        6
    );
}

/// A deep cut starts one bleed of 1 to `dealt` minutes on the main part, a
/// second wound raises its level, and a savage bite above 6 bleeds 6 minutes.
#[test]
fn wounds_start_bleeding() {
    let mut w = open();
    blow(
        &mut w,
        BodyPart::LegL,
        &[swing(DamageType::Cut, 40.0)],
        false,
    );
    let [first] = bleeding(&w)[..] else {
        panic!("{:?}", bleeding(&w))
    };
    assert_eq!((first.part.as_str(), first.intensity), ("leg_l", 1));
    assert!((60..=2400).contains(&first.seconds) && first.seconds % 60 == 0);
    let seconds = first.seconds;
    blow(
        &mut w,
        BodyPart::LegL,
        &[swing(DamageType::Cut, 20.0)],
        false,
    );
    let [second] = bleeding(&w)[..] else {
        panic!("{:?}", bleeding(&w))
    };
    assert_eq!(second.intensity, 2);
    assert!(second.seconds > seconds);

    for (kind, amount, savage, seconds) in [
        (DamageType::Cut, 7.0, true, Some(360)),
        (DamageType::Cut, 6.0, true, None),
        (DamageType::Bash, 40.0, true, None),
        (DamageType::Cut, 7.0, false, None),
    ] {
        let mut w = open();
        blow(&mut w, BodyPart::ArmR, &[swing(kind, amount)], savage);
        assert_eq!(bleeding(&w).first().map(|a| a.seconds), seconds, "{amount}");
    }
    // The head bleeds for a blow at the eyes.
    let mut w = open();
    blow(
        &mut w,
        BodyPart::Eyes,
        &[swing(DamageType::Stab, 20.0)],
        false,
    );
    assert_eq!(bleeding(&w)[0].part, "head");
}

/// A bleed at level 3 costs a point in one turn of 12, so 360 turns cost 30.
/// Waiting in one piece or turn by turn gives the same, and the bleed is gone
/// after its end.
#[test]
fn a_long_wait_bleeds_like_many_short_ones() {
    let start = || {
        let mut w = open();
        w.npc_mut(1).stock.remove("bandages");
        blow(
            &mut w,
            BodyPart::LegR,
            &[swing(DamageType::Bash, 1.0)],
            false,
        );
        for _ in 0..3 {
            w.start_bleeding(1, BodyPart::LegR, 120, 0);
        }
        w
    };
    let mut long = start();
    assert_eq!(bleeding(&long)[0].intensity, 3);
    let full = health(&long, BodyPart::LegR);
    let mut short = start();
    long.advance_time(36_000).unwrap();
    for _ in 0..360 {
        short.advance_time(100).unwrap();
    }
    assert_eq!(save(&short), save(&long));
    let lost = full - health(&long, BodyPart::LegR);
    assert!((15..=45).contains(&lost), "{lost}");
    long.advance_time(200).unwrap();
    assert!(bleeding(&long).is_empty());
}

/// A dodge, a wound, a bleed and a worn coat survive a save, and both games
/// go on alike.
#[test]
fn a_fight_survives_a_reload() {
    let start = || yard(Some(Wave::CURRENT), &["fencing_jacket"]);
    let mut w = start();
    w.spawn_monster(at(9, 10), "mon_wolf").unwrap();
    for _ in 0..3 {
        w.strike_resident(0, 1, w.elapsed_moves);
    }
    blow(
        &mut w,
        BodyPart::Torso,
        &[swing(DamageType::Cut, 30.0)],
        true,
    );
    w.npc_mut(1).features.defense = None;
    w.face(1, Combatant::Player, 0, 0, w.elapsed_moves);
    let saved = save(&w);
    let begin = || {
        let mut w = start();
        w.spawn_monster(at(9, 10), "mon_wolf").unwrap();
        w
    };
    let mut again = load(begin(), saved.clone()).unwrap();
    assert_eq!(save(&again), saved);
    for w in [&mut w, &mut again] {
        for _ in 0..10 {
            w.apply(Action::Wait);
        }
    }
    assert_eq!(save(&again), save(&w));
}

/// A garment beyond its last step leaves the body for good: it is neither worn
/// nor stored, its id is remembered and the game loads.
#[test]
fn a_ruined_garment_stays_gone() {
    let start = || yard(Some(Wave::CURRENT), &["tshirt"]);
    let mut w = start();
    let id = w.npc(1).unwrap().gear.as_ref().unwrap().worn[0];
    let item = w.cargo_item(id).unwrap().kind;
    let worst = w.armor_profile(item).unwrap().max_damage;
    w.set_cargo_damage(id, worst);
    for _ in 0..200 {
        if w.cargo_item(id).is_none() {
            break;
        }
        blow(
            &mut w,
            BodyPart::Torso,
            &[swing(DamageType::Bash, 3.0)],
            false,
        );
        w.npc_mut(1).hp = w.npc(1).unwrap().max_hp();
        w.npc_mut(1).features.profile = None;
    }
    assert!(w.cargo_item(id).is_none(), "still worn");
    assert!(w.npc(1).unwrap().gear.is_none());
    let saved = save(&w);
    assert_eq!(saved.to_string().matches("\"ruined\"").count(), 1);
    assert_eq!(save(&load(start(), saved.clone()).unwrap()), saved);
}

/// Who bleeds to death loses the profile, and the dead keep no defense state.
#[test]
fn bleeding_can_kill() {
    let mut w = open();
    w.npc_mut(1).stock.remove("bandages");
    w.npc_mut(1).hp = 1;
    w.start_bleeding(1, BodyPart::Torso, 3_000, 0);
    w.advance_time(300_000).unwrap();
    let npc = w.npc(1).unwrap();
    assert!(!npc.alive() && npc.profile().is_none() && npc.features.defense.is_none());
    let saved = save(&w);
    assert_eq!(save(&load(open(), saved.clone()).unwrap()), saved);
}

/// An imported bleed may lie on the whole body and have a level above 3. It
/// costs torso health, and the game loads.
#[test]
fn an_imported_bleeder_bleeds() {
    let start = || {
        let mut w = open();
        let profile = Profile {
            afflictions: vec![Affliction {
                id: BLEED.into(),
                part: "num_bp".into(),
                start: 0,
                seconds: 600,
                intensity: 7,
                permanent: false,
            }],
            ..Profile::default()
        };
        w.install_profile(1, profile).unwrap();
        w
    };
    let mut w = start();
    let full = w.npc(1).unwrap().hp;
    w.advance_time(30_000).unwrap();
    assert!(w.npc(1).unwrap().hp < full);
    let saved = save(&w);
    assert_eq!(save(&load(start(), saved.clone()).unwrap()), saved);
}

/// Every stored value is checked: forged counts, turns, ids, levels, parts and
/// times are refused.
#[test]
fn a_forged_defense_is_refused() {
    let mut w = open();
    blow(
        &mut w,
        BodyPart::Torso,
        &[swing(DamageType::Cut, 20.0)],
        false,
    );
    w.face(1, Combatant::Player, 0, 0, 0);
    let saved = save(&w);
    load(open(), saved.clone()).unwrap();
    let npc = "/community/npcs/0/features";
    let forge = |path: &str, value: Value| {
        let mut forged = saved.clone();
        let slot = forged.pointer_mut(&format!("{npc}{path}")).expect(path);
        *slot = value;
        load(open(), forged).is_err()
    };
    let bleed = "/profile/afflictions/0";
    for (path, value) in [
        ("/defense/dodges", json!([0, 0])),
        ("/defense/dodges", json!([9, 1])),
        ("/defense", json!({})),
        ("/defense", json!({"ruined":[1]})),
        ("/profile/parts/0/max", json!(5000)),
        (&format!("{bleed}/intensity"), json!(0)),
        (&format!("{bleed}/intensity"), json!(4)),
        (&format!("{bleed}/part"), json!("mouth")),
        (&format!("{bleed}/start"), json!(50)),
    ] {
        assert!(forge(path, value.clone()), "{path} {value}");
    }
}

/// A report of a melee attack on a resident must agree with its rolls.
#[test]
fn a_blow_report_must_agree_with_its_rolls() {
    let mut w = open();
    blow(
        &mut w,
        BodyPart::Torso,
        &[swing(DamageType::Bash, 5.0)],
        false,
    );
    let saved = save(&w);
    load(open(), saved.clone()).unwrap();
    for (field, value) in [
        ("attack_roll", json!(-1)),
        ("result", json!("dodge")),
        ("result", json!("critical")),
        ("part", Value::Null),
    ] {
        let mut forged = saved.clone();
        forged["combat"]["report"]["attacks"][0][field] = value;
        assert!(load(open(), forged).is_err(), "{field}");
    }
}

/// The survivor sleeps and a wolf bites a resident far away: the wound counts,
/// but nothing is told and nothing wakes the sleeper.
#[test]
fn an_unseen_fight_is_not_told() {
    let mut w = open();
    w.enable_needs().unwrap();
    w.needs.as_mut().unwrap().sleeping = true;
    w.player = at(20, 20);
    w.spawn_monster(at(9, 10), "mon_wolf").unwrap();
    for _ in 0..20 {
        w.strike_resident(0, 1, 0);
    }
    assert!(w.combat_report().is_none());
    assert!(
        w.npc(1).unwrap().hp < w.npc(1).unwrap().max_hp() || w.npc(1).unwrap().profile().is_some()
    );
}

/// A campaign of an earlier release keeps the old rules: the survivor and a
/// wolf never miss, armor protects nobody and nothing new is stored.
#[test]
fn an_earlier_campaign_strikes_as_before() {
    let earlier = Some(Wave::of_release("0.209.0").unwrap());
    let mut w = yard(earlier, &["chainmail_vest"]);
    let expected: u16 = w.average_swing(None).iter().map(|row| row.raw).sum();
    let full = w.npc(1).unwrap().hp;
    let mut cost = 0;
    assert_eq!(w.strike_npc(at(10, 10), &mut cost), Outcome::Hit);
    let report = w.combat_report().unwrap().attacks.last().unwrap().clone();
    assert_eq!(
        (report.part, report.attack_roll, report.dodge_roll),
        (None, 0, 0)
    );
    assert_eq!((full - w.npc(1).unwrap().hp, cost), (expected, 0));
    let text = save(&w).to_string();
    assert!(!text.contains("features"), "{text}");
}

/// A shot goes through the same wound: a deep bullet bleeds, and the garment
/// over the struck part can wear until it falls apart.
#[test]
fn a_shot_wounds_and_wears() {
    let mut w = yard(Some(Wave::CURRENT), &["tshirt"]);
    let id = w.npc(1).unwrap().gear.as_ref().unwrap().worn[0];
    let item = w.cargo_item(id).unwrap().kind;
    let worst = w.armor_profile(item).unwrap().max_damage;
    w.set_cargo_damage(id, worst);
    let units = [DamageUnit {
        kind: DamageType::Bullet,
        amount: 30,
        penetration: 0,
    }];
    for _ in 0..200 {
        let mut report = AttackReport::new(
            Combatant::Monster("mon_turret_light".into()),
            Combatant::Resident(1),
            500,
            0,
        );
        report.part = Some(BodyPart::Torso);
        report.source = crate::AttackSource::Projectile;
        w.hit_resident(1, report, Impact::ordinary(&units));
        assert!(!bleeding(&w).is_empty());
        if w.cargo_item(id).is_none() {
            return;
        }
        w.npc_mut(1).hp = w.npc(1).unwrap().max_hp();
        w.npc_mut(1).features.profile = None;
    }
    panic!("still worn");
}

/// A monster with `melee_dice == 0` pays its `attack_cost` without rolling a
/// hit, spending the resident's dodge or emitting a report (`monster.cpp`).
#[test]
fn a_monster_without_melee_dice_spends_no_dodge() {
    let mut w = open();
    w.spawn_monster(at(9, 10), "mon_suspended_shade").unwrap();
    let stats = w.zombies[0].melee_stats();
    assert_eq!(stats.melee_dice, 0);
    let full = w.npc(1).unwrap().hp;
    let rolls = w.combat_state().rolls.0;
    w.zombies[0].credit = u64::from(stats.attack_cost) * u64::from(MOVES_PER_TURN);
    assert!(w.npc_melee_target(0).is_none());
    assert!(w.zombies[0].spend(u32::from(stats.attack_cost)));
    assert_eq!(w.zombies[0].credit, 0);
    w.strike_resident(0, 1, 0);
    assert_eq!(w.combat_state().rolls.0, rolls);
    assert!(w.combat_report().is_none());
    let npc = w.npc(1).unwrap();
    assert_eq!(npc.hp, full);
    assert!(npc.features.defense.is_none());
}

/// What: padding sewn into a resident's jacket stops more of a blow, and only
/// where the rules of sewing hold. Why: the clothes of a resident kept their
/// mods but fought without them. How: the same blow with and without padding.
#[test]
fn sewn_padding_protects_a_resident_too() {
    let blocked = |wave, padded: bool| {
        let mut w = yard(Some(wave), &["fencing_jacket"]);
        if padded {
            let worn = w.npc(1).unwrap().gear.as_ref().unwrap().worn[0];
            w.update_item_state(worn, |s| {
                s.clothing_mods.insert("leather_padded".into());
            })
            .unwrap();
        }
        blow(
            &mut w,
            BodyPart::Torso,
            &[swing(DamageType::Bash, 30.0)],
            false,
        );
        w.combat_report().unwrap().attacks.last().unwrap().damage[0].blocked
    };
    assert!(blocked(Wave::CURRENT, true) > blocked(Wave::CURRENT, false));

    let mut old = yard(Wave::of_release("0.209.0"), &["fencing_jacket"]);
    let worn = old.npc(1).unwrap().gear.as_ref().unwrap().worn[0];
    assert!(old
        .update_item_state(worn, |s| {
            s.clothing_mods.insert("leather_padded".into());
        })
        .is_err());
}

/// Two unseen NPCs arrive on consecutive hours. Their three real garments
/// come from the normal class slot rolls, after the initial snapshot.
fn arrivals() -> (World<'static>, World<'static>, u64, [u64; 3]) {
    use crate::community::NpcAction;

    static DATA: OnceLock<Catalog> = OnceLock::new();
    let catalog = DATA.get_or_init(|| {
        let coat = |id: &str, flags: &[&str]| json!({
            "type":"ARMOR","id":id,"name":id,"symbol":"[","weight":"100 g","volume":"100 ml",
            "storage":"1 L","material":["cotton"],"material_thickness":1,"coverage":100,
            "encumbrance":4,"covers":["torso"],"flags":flags
        });
        let group = |id: &str, item: &str| json!({
            "type":"item_group","id":id,"subtype":"collection","entries":[{"item":item,"prob":100}]
        });
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
            {"type":"terrain","id":"t_wall","name":"wall","symbol":"#","move_cost":0},
            {"type":"EXTERNAL_OPTION","name":"NPC_DENSITY","stype":"float","value":24.0},
            {"type":"material","id":"cotton","name":"cotton","bash_resist":1,"cut_resist":1,
                "stab_resist":1,"bullet_resist":1,"acid_resist":0,"fire_resist":0,"chip_resist":1,"density":1},
            coat("inner", &["SKINTIGHT"]), coat("shirt", &[]), coat("coat", &["OUTER"]), coat("gift", &[]),
            group("npc_pants","inner"), group("npc_shirt","shirt"), group("npc_coat","coat"),
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    });
    let people = CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"no_faction","name":"none","likes_u":0,"respects_u":0},
            {"type":"npc_class","id":"NC_NONE","name":"nobody","job_description":"nobody"}
        ])
        .to_string(),
    )
    .unwrap();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["......#......","......#......","............."],"fill_ter":"t_floor",
        "terrain":{"#":"t_wall"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(catalog).unwrap(), at(0, 0)).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(catalog)).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    let cars = VehicleCatalog::from_json("[]").unwrap();
    w.enable_vehicles(&cars, Calendar::default()).unwrap();
    w.enable_community(&people).unwrap();
    w.enable_mission_events(None).unwrap();
    w.enable_mission_standing(7).unwrap();
    w.start_random_npcs(true, 7).unwrap();
    let gift = w.place_single_by_id(at(0, 1), "gift").unwrap();
    let start = w.clone();
    assert_eq!(start.npcs().count(), 0);
    w.advance_time(7200 * MOVES_PER_TURN).unwrap();
    assert_eq!(w.npcs().count(), 2);
    w.npc_mut(1).position = at(1, 0);
    w.interact_npc(1, NpcAction::Follow).unwrap();
    let worn = w.companion_armor_order(1).try_into().unwrap();
    (start, w, gift, worn)
}

/// Exchange one garment on a later arrival. Reload the retained layers and
/// reject a forged trade or a worn list pointing into somebody else's gear.
#[test]
fn companion_armor_arrival_trades_preserve_the_remaining_outfit() {
    let (start, mut w, gift, [inner, shirt, coat]) = arrivals();
    w.set_companion_armor_order(1, &[coat, inner, shirt])
        .unwrap();
    w.collect(w.instance(gift).unwrap());
    w.give_companion(1, gift, crate::community::Handover::Wear)
        .unwrap();
    assert_eq!(w.companion_armor_order(1), [gift, coat, inner]);
    let saved = save(&w);
    let mut w = load(start.clone(), saved.clone()).unwrap();
    assert_eq!(save(&w), saved);
    let foreign = w.companion_armor_order(2)[0];
    for (key, value) in [
        ("worn", json!([inner, coat, foreign])),
        ("worn", json!([inner, inner, gift])),
        ("worn", json!([gift])),
        ("got", json!([foreign])),
        ("gone", json!([coat])),
        ("gone", json!([u64::MAX])),
    ] {
        let mut bad = saved.clone();
        bad["community"]["npcs"][0]["features"]["kit"][key] = value;
        assert!(load(start.clone(), bad).is_err(), "{key}");
    }
    w.take_from_companion(1, coat).unwrap();
    let saved = save(&w);
    assert_eq!(save(&load(start, saved.clone()).unwrap()), saved);
}

/// Break an original garment on a later arrival and reload. Refuse live,
/// unissued, repeated and double-counted ids as evidence of the loss.
#[test]
fn companion_armor_arrival_loses_only_one_real_copy() {
    let (start, mut w, gift, [inner, shirt, coat]) = arrivals();
    w.set_companion_armor_order(1, &[coat, inner, shirt])
        .unwrap();
    let profile = w.armor_profile(w.cargo_item(inner).unwrap().kind).unwrap();
    w.set_cargo_damage(inner, profile.max_damage);
    for _ in 0..100 {
        w.wear_resident(
            1,
            inner,
            profile,
            DamageUnit {
                kind: DamageType::Bash,
                amount: 1000,
                penetration: 0,
            },
        );
        if w.cargo_item(inner).is_none() {
            break;
        }
    }
    assert_eq!(w.companion_armor_order(1), [coat, shirt]);
    let saved = save(&w);
    assert_eq!(save(&load(start.clone(), saved.clone()).unwrap()), saved);
    for ids in [
        vec![0],
        vec![gift],
        vec![coat],
        vec![inner, inner],
        vec![u64::MAX],
    ] {
        let mut bad = saved.clone();
        bad["community"]["npcs"][0]["features"]["defense"]["ruined"] = json!(ids);
        assert!(load(start.clone(), bad).is_err(), "{ids:?}");
    }
    let mut twice = saved.clone();
    twice["community"]["npcs"][1]["features"]["defense"] = json!({"ruined":[inner]});
    assert!(load(start.clone(), twice).is_err());
    let mut spent = saved;
    spent["community"]["npcs"][0]["features"]["survival"]["spent"] = json!([inner]);
    assert!(load(start, spent).is_err());
}
