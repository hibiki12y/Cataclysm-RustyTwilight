//! Integration tests for `sm-bionic-combat` (`M05:combat`).

use crt_core::{Action, BodyPart, Calendar, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

fn full_data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_with_maps(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
            .0
    })
}

fn arena(wave: Wave, rows: &[&str], installed: &[&str], power: u64) -> World<'static> {
    let d = full_data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_floor",
    }))
    .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 2, y: 2 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_senses(Calendar::new(0, 0, 30).unwrap()).unwrap();
    w.enable_bionics(installed, power).unwrap();
    w
}

/// What: the built-in guns pay power per shot, and chain lightning jumps to
/// nearby monsters. Why: the laser and the lightning are BN guns fed by
/// bionic power. How: fire both, then refuse a shot that cannot be paid.
#[test]
fn bionic_weapons_spend_power_and_chain_lightning() {
    let rows = [".........."; 5];
    let mut w = arena(
        Wave::CURRENT,
        &rows,
        &["bio_power_storage_mkII", "bio_laser", "bio_chain_lightning"],
        60_000,
    );
    w.spawn_monster(Point { x: 4, y: 2 }, "mon_zombie").unwrap();
    w.spawn_monster(Point { x: 6, y: 2 }, "mon_zombie").unwrap();

    let hp: Vec<_> = w.monsters().iter().map(|m| m.hp).collect();
    w.use_bionic("bio_chain_lightning", Some(Point { x: 4, y: 2 }))
        .unwrap();
    assert!(w.monsters().iter().zip(&hp).all(|(m, &was)| m.hp < was));
    assert_eq!(w.bionic_power_j(), 10_000);

    let target = w.monsters()[0].position;
    w.use_bionic("bio_laser", Some(target)).unwrap();
    assert_eq!(w.bionic_power_j(), 0);
    assert!(w.use_bionic("bio_laser", Some(target)).is_err());
}

/// Why: `bio_shockwave` knocks back and stuns nearby monsters, and
/// `bio_flashbang` spends 10 kJ + 100 moves and invokes C02 flashbang sparing
/// the survivor.
#[test]
fn shockwave_pushes_stuns_and_flashbang_spends_100_moves() {
    let mut w = arena(
        Wave::CURRENT,
        &[
            "..........",
            "..........",
            "..........",
            "..........",
            "..........",
        ],
        &[
            "bio_power_storage_mkII",
            "bio_power_storage_mkII",
            "bio_shockwave",
            "bio_flashbang",
        ],
        300_000,
    );
    w.spawn_monster(Point { x: 3, y: 2 }, "mon_zombie").unwrap();

    w.use_bionic("bio_shockwave", None).unwrap();
    assert_eq!(w.bionic_power_j(), 50_000);
    assert_eq!(w.elapsed_moves(), 100);
    let m = w.monsters().first().unwrap();
    assert!(
        m.position.x > 3,
        "expected knockback east, got {:?}",
        m.position
    );
    assert!(m.stunned_until() >= 300);

    w.use_bionic("bio_flashbang", None).unwrap();
    assert_eq!(w.bionic_power_j(), 40_000);
    assert_eq!(w.elapsed_moves(), 200);
}

/// What: `bio_ads` charges from bionic power and softens a blow by damage
/// type, `bio_uncanny_dodge` does not move the survivor, `bio_cqb` floors
/// the combat skills and `bio_time_freeze` turns power into free moves that
/// survive a save. How: a blow through the public injury path, then a load.
#[test]
fn ads_time_freeze_and_cqb() {
    let rows = ["#####", "#...#", "#...#", "#...#", "#####"];
    let kit = [
        "bio_power_storage_mkII",
        "bio_ads",
        "bio_time_freeze",
        "bio_cqb",
    ];
    let mut w = arena(Wave::CURRENT, &rows, &kit, 200_000);
    // Empty defense state is omitted from snapshot JSON.
    let s0 = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(s0["bionics"].get("defense").is_none());

    assert_eq!(w.bio_cqb_skill("melee", 1), 1);
    w.set_bionic("bio_cqb", true).unwrap();
    assert_eq!(w.bio_cqb_skill("melee", 1), 5);
    assert_eq!(w.bio_cqb_skill("dodge", 2), 5);
    assert_eq!(w.bio_cqb_skill("cooking", 1), 1);
    w.set_bionic("bio_cqb", false).unwrap();

    w.set_bionic("bio_ads", true).unwrap();
    let power = w.bionic_power_j();
    w.advance_time(200).unwrap();
    assert_eq!(w.ads_stored_j(), 20_000);
    assert_eq!(w.bionic_power_j(), power - 20_000);
    // 20 bash costs 500 J a point, and 80 percent of it goes through.
    assert_eq!(w.injure(BodyPart::Torso, 20).unwrap(), 16);
    assert_eq!(w.ads_stored_j(), 10_000);

    // A blow that it cannot pay for empties and shorts out the shield.
    w.injure(BodyPart::Torso, 40).unwrap();
    assert_eq!(w.ads_stored_j(), 0);
    assert_eq!(w.shield_note(), Some(crt_core::ShieldNote::Shorted));
    assert!(!w.bionic_active("bio_ads"));
    assert!(w.set_bionic("bio_ads", true).is_err());

    let power = w.bionic_power_j();
    w.use_bionic("bio_time_freeze", None).unwrap();
    let granted = w.time_freeze_moves();
    assert_eq!(u64::from(granted), (power - 50_000) / 1000);
    assert_eq!(w.bionic_power_j(), 0);
    let clock = w.elapsed_moves();
    w.advance_time(50).unwrap();
    assert_eq!(w.elapsed_moves(), clock);

    let snap = w.snapshot().unwrap();
    let mut restored = arena(Wave::CURRENT, &rows, &kit, 0);
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.time_freeze_moves(), granted - 50);
}

/// What: monsters that wait next to the survivor do less harm while the
/// shield holds, and their grip on the blow comes after the armor. Why: the
/// shield had no caller in combat. How: the same seeded fight with and
/// without it, then the report rows of the shielded fight.
#[test]
fn a_waited_fight_hurts_less_behind_the_shield() {
    let fight = |on: bool| {
        let mut w = arena(
            Wave::CURRENT,
            &["....."; 5],
            &["bio_power_storage_mkII", "bio_ads"],
            200_000,
        );
        if on {
            w.set_bionic("bio_ads", true).unwrap();
        }
        w.advance_time(1500).unwrap();
        let health = |w: &World<'_>| -> u32 {
            let parts = w.injuries().unwrap();
            BodyPart::MAIN
                .iter()
                .map(|&p| u32::from(parts.part(p).hp))
                .sum()
        };
        let full = health(&w);
        w.spawn_monster(Point { x: 3, y: 2 }, "mon_zombie").unwrap();
        for _ in 0..20 {
            w.advance_time(100).unwrap();
        }
        (full - health(&w), w.ads_stored_j())
    };
    let (bare, _) = fight(false);
    let (shielded, left) = fight(true);
    assert!(bare > 0);
    assert!(shielded < bare, "{shielded} vs {bare}");
    assert!(left < 150_000);
}

/// What: the railgun doubles the reach of a thrown iron item. Why: BN makes
/// it a throwing aid and not a gun. How: ask for the throw range with it off
/// and on, for a metal and a cloth item.
#[test]
fn the_railgun_throws_iron_farther() {
    let mut w = arena(
        Wave::CURRENT,
        &["....."; 5],
        &["bio_power_storage_mkII", "bio_railgun"],
        100_000,
    );
    w.enable_ranged().unwrap();
    let d = full_data();
    let ids: Vec<_> = ["crowbar", "rock"]
        .iter()
        .map(|id| {
            w.give_starting_item(d.item_kind(id).unwrap()).unwrap();
            w.instances()
                .find(|i| i.kind == d.item_kind(id).unwrap())
                .unwrap()
                .id
        })
        .collect();
    let before: Vec<_> = ids.iter().map(|&id| w.throw_range(id).unwrap()).collect();
    // A 1.2 kg steel crowbar gets 5 bash at speed 3, then 9 at speed 4.
    let bash = |w: &World<'_>, id| w.throw_estimate(id).unwrap().damage[0].amount;
    assert_eq!((bash(&w, ids[0]), bash(&w, ids[1])), (26, 9));
    w.set_bionic("bio_railgun", true).unwrap();
    assert_eq!((bash(&w, ids[0]), bash(&w, ids[1])), (30, 9));
    assert!(w.throw_range(ids[0]).unwrap() > before[0]);
    assert_eq!(w.throw_range(ids[1]).unwrap(), before[1]);
}

/// Why: Earlier waves (`0.209.0`) must refuse installing combat bionics of
/// `sm-bionic-combat`, and tampered defense state snapshots must be rejected.
#[test]
fn combat_bionics_wait_for_their_wave() {
    let d = full_data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": ["...", "...", "..."], "fill_ter": "t_floor"}))
            .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 1, y: 1 }).unwrap();
    w.enable_wave(Wave::of_release("0.209.0").unwrap()).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    assert!(w.enable_bionics(&["bio_laser"], 0).is_err());
    assert!(w.enable_bionics(&["bio_ads"], 0).is_err());
    assert!(w.enable_bionics(&["bio_time_freeze"], 0).is_err());

    // Tampered pre-wave defense state is rejected.
    w.enable_bionics(&["bio_power_storage"], 0).unwrap();
    let mut pre = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    pre["bionics"]["defense"] = json!({"ads_stored_j": 10000});
    assert!(w
        .restore_snapshot(&serde_json::from_value(pre).unwrap(), |_| unreachable!())
        .is_err());

    // Tampered current-wave empty / over-capacity defense state is rejected.
    let mut cur = arena(
        Wave::CURRENT,
        &["...", "...", "..."],
        &["bio_power_storage_mkII", "bio_ads"],
        0,
    );
    let mut empty = serde_json::to_value(cur.snapshot().unwrap()).unwrap();
    empty["bionics"]["defense"] = json!({});
    assert!(cur
        .restore_snapshot(&serde_json::from_value(empty).unwrap(), |_| unreachable!())
        .is_err());
    let mut over = serde_json::to_value(cur.snapshot().unwrap()).unwrap();
    over["bionics"]["defense"] = json!({"ads_stored_j": 200000});
    assert!(cur
        .restore_snapshot(&serde_json::from_value(over).unwrap(), |_| unreachable!())
        .is_err());
}

/// Why: Lethal bionic weapon hits and shockwave wall slams must route through
/// the death pipeline so no 0-HP monster remains to break snapshot restore.
#[test]
fn lethal_bionic_hits_remove_monsters_and_roundtrip_snapshot() {
    let mut w = arena(
        Wave::CURRENT,
        &["#####", "#...#", "#...#", "#...#", "#####"],
        &[
            "bio_power_storage_mkII",
            "bio_power_storage_mkII",
            "bio_chain_lightning",
            "bio_shockwave",
        ],
        400_000,
    );
    w.spawn_monster(Point { x: 3, y: 2 }, "mon_squirrel")
        .unwrap();
    w.use_bionic("bio_chain_lightning", Some(Point { x: 3, y: 2 }))
        .unwrap();
    assert!(w.monsters().iter().all(|m| m.hp > 0));

    w.spawn_monster(Point { x: 3, y: 2 }, "mon_squirrel")
        .unwrap();
    w.use_bionic("bio_shockwave", None).unwrap();
    assert!(w.monsters().iter().all(|m| m.hp > 0));

    let snap = w.snapshot().unwrap();
    let mut restored = arena(
        Wave::CURRENT,
        &["#####", "#...#", "#...#", "#...#", "#####"],
        &[
            "bio_power_storage_mkII",
            "bio_power_storage_mkII",
            "bio_chain_lightning",
            "bio_shockwave",
        ],
        0,
    );
    restored
        .spawn_monster(Point { x: 3, y: 2 }, "mon_squirrel")
        .unwrap();
    restored
        .spawn_monster(Point { x: 2, y: 1 }, "mon_squirrel")
        .unwrap();
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
}

/// What: the special attacks of monsters make `bio_uncanny_dodge` try and pay
/// its trigger power. Why: BN dodges shots and special attacks with it, and
/// the old rule had no caller. How: biting zombies around the survivor, with
/// the implant on, over some waited turns.
#[test]
fn a_special_attack_triggers_the_uncanny_dodge() {
    let mut w = arena(
        Wave::CURRENT,
        &["....."; 5],
        &[
            "bio_power_storage_mkII",
            "bio_power_storage_mkII",
            "bio_uncanny_dodge",
        ],
        500_000,
    );
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.set_bionic("bio_uncanny_dodge", true).unwrap();
    for at in [(1, 2), (3, 2), (2, 1), (2, 3)] {
        let at = Point { x: at.0, y: at.1 };
        w.spawn_monster(at, "mon_zombie_dog").unwrap();
    }
    let before = w.bionic_power_j();
    for _ in 0..60 {
        if w.hp() == 0 || w.bionic_power_j() + 75_000 <= before {
            break;
        }
        w.advance_time(100).unwrap();
    }
    assert!(w.bionic_power_j() + 75_000 <= before);
}

/// What: a robot shoots at the survivor. The uncanny dodge pays for the shots
/// and lets fewer of them hit, and the shield weakens those that hit without
/// making a row of the report stronger than its raw damage. Why: shots take
/// another path than blows. How: the same seeded robots with no implant on,
/// with the dodge and with the shield.
#[test]
fn shots_meet_the_uncanny_dodge_and_the_shield() {
    let robot_fire = |on: Option<&str>| {
        let (mut shots, mut hits, mut raw, mut dealt, mut paid) = (0, 0, 0_u32, 0_u32, 0);
        for seed in 0..6 {
            let mut w = gunfight(seed);
            if let Some(id) = on {
                w.set_bionic(id, true).unwrap();
            }
            w.advance_time(1500).unwrap();
            let power = w.bionic_power_j();
            w.spawn_monster(Point { x: 8, y: 2 }, "mon_secubot")
                .unwrap();
            for _ in 0..8 {
                if w.hp() == 0 {
                    break;
                }
                w.apply(Action::Wait);
                for a in w.combat_report().into_iter().flat_map(|r| &r.attacks) {
                    if a.source != crt_core::AttackSource::Projectile {
                        continue;
                    }
                    shots += 1;
                    hits += usize::from(!a.damage.is_empty());
                    for row in &a.damage {
                        assert!(row.blocked + row.dealt <= row.raw);
                        raw += u32::from(row.raw);
                        dealt += u32::from(row.raw - row.blocked);
                    }
                }
            }
            paid += power - w.bionic_power_j();
        }
        (shots, hits, raw, dealt, paid)
    };
    let bare = robot_fire(None);
    assert!(bare.1 > 0, "{bare:?}");
    let dodge = robot_fire(Some("bio_uncanny_dodge"));
    assert!(dodge.4 >= 75_000, "{dodge:?}");
    assert!(dodge.1 * bare.0 < bare.1 * dodge.0, "{dodge:?} {bare:?}");
    let shield = robot_fire(Some("bio_ads"));
    assert!(shield.1 > 0, "{shield:?}");
    // The shield lets a quarter of a bullet through while it has charge.
    assert!(shield.3 * bare.2 < bare.3 * shield.2, "{shield:?} {bare:?}");
}

/// A lit field where monsters with guns can shoot at the survivor.
fn gunfight(seed: u64) -> World<'static> {
    let d = full_data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".".repeat(24); 5],
        "fill_ter": "t_pavement",
    }))
    .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 2, y: 2 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.seed_combat(seed);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.enable_monster_guns().unwrap();
    let noon = Calendar::new(0, 12, 30).unwrap();
    w.enable_senses(noon).unwrap();
    w.enable_environment(noon, 1).unwrap();
    let storage = "bio_power_storage_mkII";
    w.enable_bionics(&[storage, storage, "bio_uncanny_dodge", "bio_ads"], 500_000)
        .unwrap();
    w
}

/// What: an unskilled survivor hits more often and harder with `bio_cqb` on.
/// Why: the skill floor must reach the blows and not only its getter. How:
/// the same swings at tough monsters over several seeds.
#[test]
fn cqb_makes_real_blows_better() {
    let brawl = |on: bool| {
        let (mut hits, mut raw) = (0, 0_u32);
        for seed in 0..12 {
            let mut w = arena(
                Wave::CURRENT,
                &["....."; 5],
                &["bio_power_storage_mkII", "bio_cqb"],
                200_000,
            );
            w.seed_combat(seed);
            if on {
                w.set_bionic("bio_cqb", true).unwrap();
            }
            w.spawn_monster(Point { x: 3, y: 2 }, "mon_zombie_hulk")
                .unwrap();
            w.apply(Action::Step(crt_core::Direction::East));
            for a in w.combat_report().into_iter().flat_map(|r| &r.attacks) {
                if a.attacker == crt_core::Combatant::Player && !a.damage.is_empty() {
                    hits += 1;
                    raw += a.damage.iter().map(|d| u32::from(d.raw)).sum::<u32>();
                }
            }
        }
        (hits, raw)
    };
    let (plain, trained) = (brawl(false), brawl(true));
    assert!(trained.0 >= plain.0, "{trained:?} {plain:?}");
    assert!(trained.1 > plain.1, "{trained:?} {plain:?}");
}

/// What: iron thrown with the railgun hits harder. Why: BN doubles the
/// strength of the throw, not only its reach. How: throw a crowbar at the
/// same monster with the implant off and on, over several seeds.
#[test]
fn the_railgun_throws_iron_harder() {
    let throws = |on: bool| {
        let mut raw = 0_u32;
        for seed in 0..12 {
            let mut w = arena(
                Wave::CURRENT,
                &["....."; 5],
                &["bio_power_storage_mkII", "bio_railgun"],
                200_000,
            );
            w.enable_ranged().unwrap();
            w.seed_combat(seed);
            let kind = full_data().item_kind("crowbar").unwrap();
            w.give_starting_item(kind).unwrap();
            let id = w.instances().find(|i| i.kind == kind).unwrap().id;
            if on {
                w.set_bionic("bio_railgun", true).unwrap();
            }
            let target = Point { x: 4, y: 2 };
            w.spawn_monster(target, "mon_zombie_hulk").unwrap();
            w.apply(Action::Throw { id, target });
            for a in w.combat_report().into_iter().flat_map(|r| &r.attacks) {
                if a.source == crt_core::AttackSource::Projectile {
                    raw += a.damage.iter().map(|d| u32::from(d.raw)).sum::<u32>();
                }
            }
        }
        raw
    };
    let (plain, railgun) = (throws(false), throws(true));
    assert!(plain > 0);
    assert!(railgun > plain, "{railgun} vs {plain}");
}

/// What: `bio_ads` distinguishes interrupted (zero charge), depleted (below
/// shatter threshold), and shorted (at or above shatter threshold) hits. Why:
/// BN emits three separate warnings when `bio_ads` powers down on a hit. How:
/// take one hit under each charge state and inspect `shield_note` and damage.
#[test]
fn ads_reports_interrupted_depleted_and_shorted() {
    let rows = ["#####", "#...#", "#...#", "#...#", "#####"];
    let kit = ["bio_power_storage_mkII", "bio_ads"];
    let mut w = arena(Wave::CURRENT, &rows, &kit, 200_000);

    // Zero stored energy: hit is unmitigated and interrupts the shield.
    w.set_bionic("bio_ads", true).unwrap();
    assert_eq!(w.ads_stored_j(), 0);
    assert_eq!(w.injure(BodyPart::Torso, 10).unwrap(), 10);
    assert_eq!(w.shield_note(), Some(crt_core::ShieldNote::Interrupted));
    assert!(!w.bionic_active("bio_ads"));

    // Positive energy below shatter threshold (15 kJ for bash): hit timer
    // halved the recharge rate to 5 kJ/s, and the hit softens and depletes it.
    w.set_bionic("bio_ads", true).unwrap();
    w.advance_time(100).unwrap();
    assert_eq!(w.ads_stored_j(), 5_000);
    assert_eq!(w.injure(BodyPart::Torso, 14).unwrap(), 11);
    assert_eq!(w.shield_note(), Some(crt_core::ShieldNote::Depleted));
    assert!(!w.bionic_active("bio_ads"));
    // Not shorted out, so it can switch right back on.
    w.set_bionic("bio_ads", true).unwrap();
    assert!(w.bionic_active("bio_ads"));
}

/// What: throwing an iron item with `bio_railgun` active leaves electricity
/// fields along the path, while throwing with it off does not. Why: BN adds
/// `LIGHTNING` to railgun throws. How: enable environment and ranged rules,
/// throw a crowbar off then on, and check for `FieldKind::Electricity`.
#[test]
fn railgun_throw_lays_lightning_fields() {
    let mut w = arena(
        Wave::CURRENT,
        &["......."; 5],
        &["bio_power_storage_mkII", "bio_railgun"],
        200_000,
    );
    w.enable_environment(Calendar::new(0, 0, 30).unwrap(), 7)
        .unwrap();
    w.enable_ranged().unwrap();
    let kind = full_data().item_kind("crowbar").unwrap();
    w.give_starting_item(kind).unwrap();
    let id = w.instances().find(|i| i.kind == kind).unwrap().id;
    let target = Point { x: 6, y: 2 };
    w.spawn_monster(target, "mon_zombie_hulk").unwrap();
    let mut railgun = w.clone();
    w.apply(Action::Throw { id, target });
    assert!(
        (3..=6).all(|x| w.field_at(Point { x, y: 2 }, crt_core::FieldKind::Electricity) == 0),
        "plain throw should not lay fd_electricity"
    );
    railgun.set_bionic("bio_railgun", true).unwrap();
    railgun.apply(Action::Throw { id, target });
    let lit =
        (3..=6).any(|x| railgun.field_at(Point { x, y: 2 }, crt_core::FieldKind::Electricity) > 0);
    assert!(lit, "railgun throw should lay fd_electricity");
}

/// What: `bio_cqb` offers its martial styles while powered on, keeps the
/// chosen style across save/resume, and drops it when switched off. Why: BN
/// `bio_cqb_styles` and `selected_style_check`. How: activate `bio_cqb`,
/// choose `style_karate`, round-trip through a snapshot, then turn it off.
#[test]
fn bio_cqb_offers_styles_and_drops_them_on_power_off() {
    let rows = ["....."; 5];
    let kit = ["bio_power_storage_mkII", "bio_cqb"];
    let mut w = arena(Wave::CURRENT, &rows, &kit, 200_000);
    w.enable_martial_arts(0, &[]).unwrap();
    assert!(w.set_martial_style(Some("style_karate")).is_err());
    w.set_bionic("bio_cqb", true).unwrap();
    assert!(w.known_styles().any(|s| s.id == "style_karate"));
    w.set_martial_style(Some("style_karate")).unwrap();
    assert_eq!(
        w.martial_style().map(|s| s.id.as_str()),
        Some("style_karate")
    );

    let snap = w.snapshot().unwrap();
    let mut restored = arena(Wave::CURRENT, &rows, &kit, 200_000);
    restored.enable_martial_arts(0, &[]).unwrap();
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(
        restored.martial_style().map(|s| s.id.as_str()),
        Some("style_karate")
    );

    // Tampered snapshot with `bio_cqb` inactive must reject unlearned CQB style.
    let mut tampered = serde_json::to_value(&snap).unwrap();
    tampered["bionics"]["active"] = json!([]);
    let tampered: crt_core::WorldSnapshot = serde_json::from_value(tampered).unwrap();
    let mut check = arena(Wave::CURRENT, &rows, &kit, 200_000);
    check.enable_martial_arts(0, &[]).unwrap();
    assert!(check
        .restore_snapshot(&tampered, |_| unreachable!())
        .is_err());

    restored.set_bionic("bio_cqb", false).unwrap();
    assert!(restored.martial_style().is_none());

    // Running out of power during upkeep also drops the borrowed style so it
    // does not come back when reactivated.
    let mut dry = arena(Wave::CURRENT, &rows, &kit, 20);
    dry.enable_martial_arts(0, &[]).unwrap();
    dry.set_bionic("bio_cqb", true).unwrap();
    dry.set_martial_style(Some("style_karate")).unwrap();
    dry.advance_time(200).unwrap();
    assert!(!dry.bionic_active("bio_cqb"));
    assert!(dry.martial_style().is_none());
    let dry_snap = serde_json::to_value(dry.snapshot().unwrap()).unwrap();
    assert!(
        dry_snap["martial_arts"].get("style").is_none()
            || dry_snap["martial_arts"]["style"].is_null(),
        "{dry_snap}"
    );
}

/// What: `bio_shockwave` pushes nearby residents and slams them into walls.
/// Why: BN `explosion_funcs::shockwave` acts on NPCs as well as monsters. How:
/// place a resident next to a wall within radius 3, fire `bio_shockwave`, and
/// confirm the resident was hurt or pushed. Then open a save of that turn.
#[test]
fn shockwave_pushes_and_hurts_residents_against_a_wall() {
    static PEOPLE: OnceLock<crt_core::community::CommunityCatalog> = OnceLock::new();
    let people = PEOPLE.get_or_init(|| {
        let rows = json!([
            {"type":"faction","id":"town","name":"town","likes_u":50,"respects_u":0},
            {"type":"npc_class","id":"NC_TOWNER","name":"towner","job_description":"A towner."},
            {"type":"npc","id":"towner","name_suffix":"towner","class":"NC_TOWNER","faction":"town"}
        ]);
        crt_core::community::CommunityCatalog::from_json(&rows.to_string()).unwrap()
    });
    let d = full_data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["#######", "#.....#", "#.....#", "#.....#", "#######"],
        "fill_ter": "t_floor",
        "terrain": {"#": "t_wall", ".": "t_floor"},
    }))
    .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 2, y: 2 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
    w.enable_environment(Calendar::new(0, 12, 30).unwrap(), 7)
        .unwrap();
    w.enable_bionics(
        &[
            "bio_power_storage_mkII",
            "bio_power_storage_mkII",
            "bio_shockwave",
        ],
        400_000,
    )
    .unwrap();
    w.enable_community(people).unwrap();
    let id = w.spawn_npc("towner", Point { x: 4, y: 2 }).unwrap();
    let mut copy = w.clone();
    let before = w.npc(id).unwrap().hp;
    w.use_bionic("bio_shockwave", None).unwrap();
    assert!(w.npc(id).map_or(true, |n| n.hp < before
        || n.position != Point { x: 4, y: 2 }));
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    let state = |w: &World<'_>| w.npc(id).map(|n| (n.position, n.hp));
    assert_eq!(state(&copy), state(&w));
}

/// What: `bio_shockwave` and `bio_chain_lightning` ignore residents on other
/// zones even at matching `(x, y)`. Why: `World::npcs` iterates all zones.
/// How: spawn a resident at `(4, 2)` in the initial zone, travel to `"other"`,
/// place a monster at `(4, 2)`, fire both implants, and verify the off-zone
/// resident is untouched.
#[test]
fn shockwave_and_bounce_ignore_off_zone_residents() {
    static PEOPLE: OnceLock<crt_core::community::CommunityCatalog> = OnceLock::new();
    let people = PEOPLE.get_or_init(|| {
        let rows = json!([
            {"type":"faction","id":"town","name":"town","likes_u":50,"respects_u":0},
            {"type":"npc_class","id":"NC_TOWNER","name":"towner","job_description":"A towner."},
            {"type":"npc","id":"towner","name_suffix":"towner","class":"NC_TOWNER","faction":"town"}
        ]);
        crt_core::community::CommunityCatalog::from_json(&rows.to_string()).unwrap()
    });
    let d = full_data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["#######", "#.....#", "#.....#", "#.....#", "#######"],
        "fill_ter": "t_floor",
        "terrain": {"#": "t_wall", ".": "t_floor"},
    }))
    .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 2, y: 2 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
    w.enable_environment(Calendar::new(0, 12, 30).unwrap(), 7)
        .unwrap();
    w.enable_bionics(
        &[
            "bio_power_storage_mkII",
            "bio_power_storage_mkII",
            "bio_shockwave",
            "bio_chain_lightning",
        ],
        400_000,
    )
    .unwrap();
    w.enable_community(people).unwrap();
    let id = w.spawn_npc("towner", Point { x: 4, y: 2 }).unwrap();
    let before_hp = w.npc(id).unwrap().hp;
    let before_pos = w.npc(id).unwrap().position;

    let mut other = World::new(spec.build(d).unwrap(), Point { x: 2, y: 2 }).unwrap();
    other
        .spawn_monster(Point { x: 4, y: 2 }, "mon_zombie_tough")
        .unwrap();
    w.enter_zone_at("other", Some(other), Point { x: 2, y: 2 })
        .unwrap();
    assert_ne!(w.npc(id).unwrap().zone, w.active_zone());

    w.use_bionic("bio_shockwave", None).unwrap();
    w.use_bionic("bio_chain_lightning", Some(Point { x: 4, y: 2 }))
        .unwrap();
    let after = w.npc(id).unwrap();
    assert_eq!(after.hp, before_hp);
    assert_eq!(after.position, before_pos);
}

/// What: `bio_shockwave` stops a breathing land monster (`mon_wolf`) before
/// `DEEP_WATER` so the resulting snapshot restores cleanly. Why: audit P0-13 —
/// `pushed_to` only checked `move_cost().is_some()`, pushing land monsters into
/// `t_water_dp` where `restore_snapshot` rejects them. How: place a wolf east
/// of the survivor beside `t_water_dp`, fire `bio_shockwave`, and restore.
#[test]
fn shockwave_does_not_push_land_monster_into_deep_water() {
    let d = full_data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["...wwww", "...wwww", "...wwww"],
        "fill_ter": "t_floor",
        "terrain": {".": "t_floor", "w": "t_water_dp"},
    }))
    .unwrap();
    let make = || {
        let mut w = World::new(spec.build(d).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(d)).unwrap();
        w.seed_combat(42);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
        w.enable_bionics(
            &[
                "bio_power_storage_mkII",
                "bio_power_storage_mkII",
                "bio_shockwave",
            ],
            400_000,
        )
        .unwrap();
        w.spawn_monster(Point { x: 2, y: 1 }, "mon_wolf").unwrap();
        w
    };
    let mut w = make();
    w.use_bionic("bio_shockwave", None).unwrap();
    assert_eq!(w.monsters()[0].position, Point { x: 2, y: 1 });
    let snap = w.snapshot().unwrap();
    make().restore_snapshot(&snap, |_| unreachable!()).unwrap();
}
