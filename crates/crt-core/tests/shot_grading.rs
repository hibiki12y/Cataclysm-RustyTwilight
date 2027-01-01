//! The accuracy grades of the player's shots and throws, under the rules of
//! BN's Creature::deal_projectile_attack. Numbers: a 25 point bullet with
//! penetration 2 against 9 armor deals 18 at factor 1.

use crt_core::{
    character::CharacterProfile,
    Action::{Aim, Pickup, Reload, Shoot, Throw, ToggleInstance},
    AttackReport, AttackSource, Catalog, Combatant, HitResult, MapSpec, Outcome, Point, Survivor,
    Wave, World, WorldSnapshot,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| catalog(&["NOGIB"]))
}

/// The fixture, with the effects of the `nogib` round given.
fn catalog(effects: &[&str]) -> Catalog {
    let mut rows = vec![
        json!({"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"}),
        json!({"type":"GUN","id":"pistol","weight":"1 kg","volume":"1 L","ammo":"test","clip_size":4,
                "skill":"pistol","bashing":2,"dispersion":18,"recoil":30,"range":14,"reload":80}),
        json!({"type":"AMMO","id":"round","ammo_type":"test","weight":"10 g","volume":"1 ml","count":4,
                "damage":{"damage_type":"bullet","amount":25,"armor_penetration":2},"recoil":120}),
        json!({"type":"AMMO","id":"buck","copy-from":"round","shot":{"count":5,"half_angle":0}}),
        json!({"type":"AMMO","id":"spread","copy-from":"round","shot":{"count":5,"half_angle":30}}),
        json!({"type":"AMMO","id":"nogib","copy-from":"round","effects":effects,
                "damage":{"damage_type":"bullet","amount":40,"armor_penetration":2}}),
        json!({"type":"AMMO","id":"shot","copy-from":"round","effects":["SHOT"]}),
        json!({"type":"GENERIC","id":"big","copy-from":"stone","volume":"750 ml"}),
        json!({"type":"AMMO","id":"recover","copy-from":"round","dont_recover_one_in":2}),
        json!({"type":"GENERIC","id":"stone","weight":"500 g","volume":"250 ml","bashing":7}),
        json!({"type":"GENERIC","id":"snare","copy-from":"stone","flags":["NO_DAMAGE"]}),
        json!({"type":"mutation","id":"NO_RANGED_CRIT","name":"x","points":0,
                "description":"x","valid":false}),
    ];
    let monster = |id: &str, volume: &str, hp: u16, armor: u16, flags: &[&str]| {
        json!({"type":"MONSTER","id":id,"volume":volume,"hp":hp,"armor_bullet":armor,
                "speed":100,"flags":flags,"aggression":0,"melee_dice":1,"melee_dice_sides":1})
    };
    rows.push(monster("dummy", "62499 ml", 500, 9, &["IMMOBILE"]));
    rows.push(monster("plain", "62499 ml", 500, 0, &["IMMOBILE"]));
    rows.push(monster(
        "small_prey",
        "62499 ml",
        10,
        0,
        &["IMMOBILE", "ANIMAL"],
    ));
    rows.push(monster("small_dummy", "62499 ml", 10, 0, &["IMMOBILE"]));
    rows.push(monster("frail", "62499 ml", 120, 9, &["IMMOBILE"]));
    rows.push(monster("huge", "1000 L", 500, 9, &["IMMOBILE"]));
    rows.push(monster(
        "headless",
        "1000 L",
        500,
        9,
        &["IMMOBILE", "NOHEAD"],
    ));
    rows.push(monster(
        "small_head",
        "1000 L",
        500,
        9,
        &["IMMOBILE", "SMALL_HEAD"],
    ));
    rows.push(monster("digger", "62499 ml", 500, 9, &["IMMOBILE", "DIGS"]));
    rows.push(monster(
        "hard",
        "62499 ml",
        500,
        9,
        &["IMMOBILE", "HARDTOSHOOT"],
    ));
    for n in 1..=4 {
        rows.push(monster(
            &format!("resist{n}"),
            "1000 L",
            500,
            9,
            &["IMMOBILE", "NOHEAD", &format!("PROJECTILE_RESISTANT_{n}")],
        ));
    }
    rows.push(monster(
        "resist_head",
        "1000 L",
        500,
        9,
        &["IMMOBILE", "PROJECTILE_RESISTANT_4"],
    ));
    Catalog::from_json(&serde_json::to_string(&rows).unwrap()).unwrap()
}

/// A new campaign. `wave` None is a campaign from before any wave.
#[derive(Clone)]
struct Start {
    data: &'static Catalog,
    wave: Option<Wave>,
    row: &'static str,
    skill: u8,
    traits: &'static [&'static str],
    /// Spawned before play, as a restore needs them in the first world.
    monsters: &'static [(u16, u16, &'static str)],
}

fn start() -> Start {
    Start {
        data: data(),
        wave: Some(Wave::CURRENT),
        row: "..........",
        skill: 0,
        traits: &[],
        monsters: &[],
    }
}

fn skilled() -> Start {
    Start {
        skill: 4,
        ..start()
    }
}

fn old() -> Start {
    Start {
        wave: Some(Wave::of_release("0.209.0").unwrap()),
        ..start()
    }
}

impl Start {
    fn fresh(&self) -> World<'static> {
        let data = self.data;
        let spec: MapSpec = serde_json::from_value(json!({
            "fill_ter":"floor","rows":[self.row, ".".repeat(self.row.len())],
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), p(0)).unwrap();
        if let Some(wave) = self.wave {
            w.enable_wave(wave).unwrap();
        }
        let mut survivor = Survivor::new(data);
        if self.skill > 0 {
            survivor.dexterity = 12;
        }
        w.set_survivor(survivor).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.seed_combat(42);
        if self.skill > 0 {
            let mut profile = CharacterProfile::valley(survivor, 0);
            profile.stats.perception = 12;
            profile.skills.insert("pistol".into(), self.skill);
            profile.skills.insert("throw".into(), self.skill);
            w.enable_training(&profile).unwrap();
        }
        if !self.traits.is_empty() {
            w.enable_mutations(self.traits).unwrap();
        }
        for &(x, y, id) in self.monsters {
            w.spawn_monster(Point { x, y }, id).unwrap();
        }
        w
    }
}

fn take(w: &mut World<'_>, name: &str) -> u64 {
    let id = w.place_single_by_id(Point { x: 0, y: 1 }, name).unwrap();
    assert!(matches!(w.apply(Pickup(id)), Outcome::PickedUp(_)));
    id
}

fn load(w: &mut World<'_>, ammo: &str) {
    let gun = take(w, "pistol");
    assert!(matches!(w.apply(ToggleInstance(gun)), Outcome::Wielded(_)));
    take(w, ammo);
    assert_eq!(w.apply(Reload), Outcome::Reloaded);
}

fn steady(w: &mut World<'_>, target: Point) {
    for _ in 0..70 {
        if w.shot_preview(target).unwrap().aim_cost == 0 {
            return;
        }
        assert_eq!(w.apply(Aim(target)), Outcome::Aimed);
    }
    panic!("sights did not converge");
}

fn attacks(w: &World<'_>) -> Vec<AttackReport> {
    w.combat_report()
        .map(|log| {
            log.attacks
                .iter()
                .filter(|a| a.attacker == Combatant::Player && a.source == AttackSource::Projectile)
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

fn dealt(a: &AttackReport) -> u16 {
    a.damage.iter().map(|d| d.dealt).sum()
}

fn raw(a: &AttackReport) -> u16 {
    a.damage.iter().map(|d| d.raw).sum()
}

/// One world, loaded and aimed, whose stream is then set by the seed.
fn ready(at: &Start, monsters: &[(u16, &str)], ammo: &str, aim: u16) -> World<'static> {
    let mut w = at.fresh();
    load(&mut w, ammo);
    for &(x, id) in monsters {
        w.spawn_monster(p(x), id).unwrap();
    }
    steady(&mut w, p(aim));
    w
}

/// The attacks of one shot at `aim` for each seed.
fn volley(
    world: &World<'static>,
    seeds: u64,
    aim: u16,
) -> Vec<(World<'static>, Vec<AttackReport>)> {
    (0..seeds)
        .map(|seed| {
            let mut w = world.clone();
            w.seed_combat(seed);
            assert_eq!(w.apply(Shoot(p(aim))), Outcome::Fired);
            let log = attacks(&w);
            (w, log)
        })
        .collect()
}

fn amounts(world: &World<'static>, seeds: u64) -> std::collections::BTreeSet<u16> {
    volley(world, seeds, 1)
        .into_iter()
        .flat_map(|(_, log)| log.into_iter().map(|a| dealt(&a)))
        .collect()
}

/// Acceptance 1: a perfectly aimed shot at distance 1 is always critical and
/// accuracy alone deals 1.5 (torso, head) or 1.25 (limb) of 18: 27 or 23.
/// Skill and stats make a head hit deal 2.0 (36). Each seed is a fresh shot.
#[test]
fn caps_and_critical_hits_follow_the_grade() {
    let world = ready(&start(), &[(1, "dummy")], "round", 1);
    assert_eq!(world.shot_preview(p(1)).unwrap().dispersion, 172);
    let mut seen = std::collections::BTreeSet::new();
    for (_, log) in volley(&world, 200, 1) {
        assert_eq!(log[0].result, HitResult::Critical);
        seen.insert(dealt(&log[0]));
    }
    assert_eq!(seen, [23, 27].into());

    let world = ready(&skilled(), &[(1, "huge")], "round", 1);
    assert!(world.shot_preview(p(1)).unwrap().dispersion <= 171);
    assert_eq!(amounts(&world, 100), [36].into());
}

/// Acceptance 2: a NOHEAD monster never takes a head hit (27 from the torso
/// cap), and a small head is hit less often but keeps the factor 2.
#[test]
fn a_missing_or_small_head_changes_where_a_shot_lands() {
    let world = ready(&skilled(), &[(1, "headless")], "round", 1);
    assert_eq!(amounts(&world, 100), [27].into());
    let world = ready(&skilled(), &[(1, "small_head")], "round", 1);
    assert_eq!(amounts(&world, 200), [27, 36].into());
}

/// Acceptance 3: PROJECTILE_RESISTANT caps the torso of a headless monster at
/// 1.1, 0.8, 0.5 and 0.2 of 18 (20, 14, 9, 4) but leaves the head at 2.0.
#[test]
fn projectile_resistance_lowers_only_torso_and_limbs() {
    for (id, amount) in [
        ("resist1", 20),
        ("resist2", 14),
        ("resist3", 9),
        ("resist4", 4),
    ] {
        let world = ready(&skilled(), &[(1, id)], "round", 1);
        assert_eq!(amounts(&world, 60), [amount].into(), "{id}");
    }
    let world = ready(&skilled(), &[(1, "resist_head")], "round", 1);
    assert_eq!(amounts(&world, 100), [36].into());
}

/// Acceptance 1: an unaimed shot at distance 6 produces grazes, normal and
/// good hits whose factor fits the grade, and `grazed` marks a shot whose
/// every hit was a graze (goodhit above 0.8).
#[test]
fn grazes_and_weaker_hits_scale_the_damage() {
    let mut w = start().fresh();
    load(&mut w, "round");
    w.spawn_monster(p(6), "dummy").unwrap();
    w.apply(Aim(p(6)));
    let (mut grazes, mut others) = (0, 0);
    for seed in 0..3000 {
        let mut copy = w.clone();
        copy.seed_combat(seed);
        assert_eq!(copy.apply(Shoot(p(6))), Outcome::Fired);
        for a in attacks(&copy) {
            if !matches!(a.result, HitResult::Hit | HitResult::Critical) {
                continue;
            }
            let ratio = f64::from(a.dodge_roll) / f64::from(a.attack_roll);
            if copy.ranged_report().unwrap().grazed {
                grazes += 1;
                assert!(raw(&a) <= 20 && ratio >= 0.8, "{a:?}");
            } else {
                others += 1;
                assert!(raw(&a) >= 20 && ratio <= 0.8, "{a:?}");
            }
        }
    }
    assert!(grazes > 20 && others > 20, "{grazes} {others}");
}

/// At 500 g and speed 3 the stone adds 2 bash to its 7 once. A critical
/// hit is 1.25× or 1.5× that damage. Replay the same shots with the extra
/// 2 bash that campaigns through 0.284.0 used to add.
#[test]
fn thrown_items_are_graded_too() {
    for (wave, expected) in [
        (Wave::of_release("0.284.0").unwrap(), [14, 17]),
        (Wave::CURRENT, [11, 14]),
    ] {
        let mut w = Start {
            wave: Some(wave),
            ..start()
        }
        .fresh();
        let stone = take(&mut w, "stone");
        w.spawn_monster(p(1), "plain").unwrap();
        let mut seen = std::collections::BTreeSet::new();
        for seed in 0..100 {
            let mut copy = w.clone();
            copy.seed_combat(seed);
            assert_eq!(
                copy.apply(Throw {
                    id: stone,
                    target: p(1)
                }),
                Outcome::Thrown
            );
            for a in attacks(&copy) {
                if a.result == HitResult::Critical {
                    seen.insert(dealt(&a));
                }
            }
        }
        assert_eq!(seen, expected.into(), "{wave:?}");
    }
}

/// BN divides stamina as integers: one point below the maximum gives the wide
/// spread (all of 36, 27 and 23 appear), and a throw pays its stamina before
/// it flies, so skill never narrows its spread.
#[test]
fn a_tired_shooter_loses_the_narrow_spread() {
    let at = Start {
        monsters: &[(1, 0, "huge")],
        ..skilled()
    };
    let rested = ready(&at, &[], "round", 1);
    // One point short, written into the save after aiming.
    let mut saved = save(&rested);
    fn tire(v: &mut Value) {
        match v {
            Value::Object(map) => {
                if map.contains_key("strength") {
                    if let Some(n) = map.get_mut("stamina") {
                        *n = json!(n.as_u64().unwrap() - 1);
                    }
                }
                map.values_mut().for_each(tire);
            }
            Value::Array(list) => list.iter_mut().for_each(tire),
            _ => {}
        }
    }
    tire(&mut saved);
    let w = resume(&at, &saved).unwrap();
    assert!(w.survivor().unwrap().stamina < w.stamina_max());
    assert_eq!(amounts(&w, 300), [23, 27, 36].into());

    let mut w = skilled().fresh();
    let stone = take(&mut w, "stone");
    w.spawn_monster(p(1), "huge").unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..300 {
        let mut copy = w.clone();
        copy.seed_combat(seed);
        assert_eq!(
            copy.apply(Throw {
                id: stone,
                target: p(1)
            }),
            Outcome::Thrown
        );
        seen.extend(attacks(&copy).iter().map(dealt));
    }
    assert!(seen.len() >= 3, "{seen:?}");
}

/// Acceptance 4: a monster in the way of the aimed one is struck in about 29%
/// of the shots, never critically, and with `goodhit` of at least 0.4.
#[test]
fn a_bystander_is_never_hit_critically() {
    let world = ready(&start(), &[(1, "dummy"), (3, "huge")], "round", 3);
    let mut struck = 0;
    for (_, log) in volley(&world, 1000, 3) {
        let first = &log[0];
        if first.result == HitResult::Hit && first.attack_roll == 500 {
            struck += 1;
            assert!(5 * first.dodge_roll >= 2 * first.attack_roll, "{first:?}");
        } else {
            assert!(first.attack_roll != 500, "{first:?}");
        }
    }
    assert!((240..360).contains(&struck), "{struck}");
}

/// A digging monster further than one square is passed over without a draw,
/// so the stream ends where it would without it. Next to the shooter it can
/// be struck.
#[test]
fn a_distant_digger_is_not_in_the_way() {
    let world = ready(&start(), &[(2, "digger"), (3, "huge")], "round", 3);
    let bare = ready(&start(), &[(3, "huge")], "round", 3);
    for seed in 0..100 {
        let (mut a, mut b) = (world.clone(), bare.clone());
        a.seed_combat(seed);
        b.seed_combat(seed);
        a.apply(Shoot(p(3)));
        b.apply(Shoot(p(3)));
        assert_eq!(attacks(&a), attacks(&b));
        assert_eq!(a.ranged_report(), b.ranged_report());
    }
    let near = ready(&start(), &[(1, "digger"), (3, "huge")], "round", 3);
    assert!(volley(&near, 200, 3)
        .iter()
        .any(|(_, log)| log[0].attack_roll == 500));
}

/// Acceptance 5: every pellet of a shell goes to a square of its own and is
/// graded against whoever stands there. With no spread all five are critical;
/// with 30 degrees a pellet can find the neighbour, which no interceptor can
/// hit critically.
#[test]
fn each_pellet_is_graded_on_its_own_square() {
    let world = ready(&start(), &[(1, "dummy")], "buck", 1);
    let (w, log) = &volley(&world, 1, 1)[0];
    assert_eq!(log.len(), 5);
    assert!(log
        .iter()
        .all(|a| a.result == HitResult::Critical && matches!(dealt(a), 23 | 27)));
    assert_eq!(w.ranged_report().unwrap().pellets, 5);

    let mut w = start().fresh();
    load(&mut w, "spread");
    w.spawn_monster(p(3), "huge").unwrap();
    w.spawn_monster(Point { x: 3, y: 1 }, "dummy").unwrap();
    steady(&mut w, p(3));
    assert!((0..300).any(|seed| {
        let mut copy = w.clone();
        copy.seed_combat(seed);
        copy.apply(Shoot(p(3)));
        attacks(&copy)
            .iter()
            .any(|a| a.attack_roll == 500 && a.result == HitResult::Critical)
    }));
}

/// The last pellet of a volley only deals the health that is left, but its
/// raw damage is not cut.
#[test]
fn the_last_pellet_keeps_its_raw_damage() {
    let mut w = ready(&start(), &[(1, "frail")], "buck", 1);
    w.apply(Shoot(p(1)));
    let log = attacks(&w);
    assert_eq!(log.iter().map(dealt).sum::<u16>(), 120);
    assert!(log.iter().any(|a| dealt(a) < raw(a) - 9), "{log:?}");
}

/// Acceptance 6: NO_RANGED_CRIT caps gun damage at 1.1 (20 dealt, 28 raw)
/// and a throw keeps 1.5.
#[test]
fn no_ranged_crit_limits_guns_only() {
    let at = Start {
        traits: &["NO_RANGED_CRIT"],
        ..start()
    };
    let world = ready(&at, &[(1, "dummy")], "round", 1);
    for (_, log) in volley(&world, 100, 1) {
        assert_eq!(
            (log[0].result, raw(&log[0]), dealt(&log[0])),
            (HitResult::Critical, 28, 20)
        );
    }
    let mut w = at.fresh();
    let stone = take(&mut w, "stone");
    w.spawn_monster(p(1), "plain").unwrap();
    assert!((0..100).any(|seed| {
        let mut copy = w.clone();
        copy.seed_combat(seed);
        copy.apply(Throw {
            id: stone,
            target: p(1),
        });
        attacks(&copy).iter().any(|a| dealt(a) == 14)
    }));
}

/// Acceptance 6: a thrown item with the flag NO_DAMAGE records the hit and
/// deals nothing. In an earlier campaign it still does its bash damage.
#[test]
fn a_no_damage_throw_deals_nothing() {
    for (at, harmless) in [(start(), true), (old(), false)] {
        let mut w = at.fresh();
        let net = take(&mut w, "snare");
        w.spawn_monster(p(1), "plain").unwrap();
        assert_eq!(
            w.apply(Throw {
                id: net,
                target: p(1)
            }),
            Outcome::Thrown
        );
        let log = attacks(&w);
        assert!(matches!(
            log[0].result,
            HitResult::Hit | HitResult::Critical
        ));
        assert_eq!(log[0].damage.is_empty(), harmless);
        assert_eq!(w.monsters()[0].hp == 500, harmless);
    }
}

/// A hit that would destroy an animal or comes from a NOGIB round is limited
/// to the whole health (10); a plain monster takes the full amount.
#[test]
fn carcasses_stay_whole() {
    let raws = |monster: &str, ammo: &str| {
        let world = ready(&start(), &[(1, monster)], ammo, 1);
        volley(&world, 40, 1)
            .into_iter()
            .map(|(_, log)| raw(&log[0]))
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(raws("small_prey", "round"), [10].into());
    assert_eq!(raws("small_dummy", "round"), [31, 38].into());
    assert_eq!(raws("small_dummy", "nogib"), [10].into());
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn resume(at: &Start, saved: &Value) -> anyhow::Result<World<'static>> {
    let snapshot: WorldSnapshot = serde_json::from_value(saved.clone())?;
    let mut w = at.fresh();
    w.restore_snapshot(&snapshot, |_| unreachable!())?;
    Ok(w)
}

/// Save in the middle of graded shooting, also while the last report is
/// critical or grazed: the loaded game plays exactly as the unbroken one.
#[test]
fn a_graded_campaign_resumes_exactly() {
    let at = Start {
        monsters: &[(1, 0, "dummy"), (6, 0, "huge")],
        ..start()
    };
    let mut w = at.fresh();
    load(&mut w, "recover");
    let (mut critical, mut grazed) = (false, false);
    for seed in 0..200 {
        let mut copy = w.clone();
        copy.seed_combat(seed);
        copy.apply(Shoot(p(6)));
        let is_critical = attacks(&copy)
            .iter()
            .any(|a| a.result == HitResult::Critical);
        let is_grazed = copy.ranged_report().unwrap().grazed;
        if (is_critical && !critical) || (is_grazed && !grazed) {
            critical |= is_critical;
            grazed |= is_grazed;
            let mut other = resume(&at, &save(&copy)).unwrap();
            assert_eq!(save(&other), save(&copy));
            for _ in 0..3 {
                assert_eq!(copy.apply(Shoot(p(6))), other.apply(Shoot(p(6))));
                assert_eq!(save(&copy), save(&other));
            }
        }
    }
    assert!(critical && grazed);
}

/// The attack of the player in a saved game, to forge it.
fn forge(saved: &Value, edit: impl Fn(&mut Value)) -> Value {
    fn walk(v: &mut Value, edit: &dyn Fn(&mut Value)) {
        match v {
            Value::Object(map) => {
                if map.get("attacker") == Some(&json!("player")) && map.contains_key("attack_roll")
                {
                    edit(v);
                    return;
                }
                map.values_mut().for_each(|x| walk(x, edit));
            }
            Value::Array(list) => list.iter_mut().for_each(|x| walk(x, edit)),
            _ => {}
        }
    }
    let mut copy = saved.clone();
    walk(&mut copy, &edit);
    copy
}

fn set_grazed(saved: &Value) -> Value {
    fn walk(v: &mut Value) {
        match v {
            Value::Object(map) => {
                if map.contains_key("explosion_radius") && map.contains_key("path") {
                    map.insert("grazed".into(), json!(true));
                }
                map.values_mut().for_each(walk);
            }
            Value::Array(list) => list.iter_mut().for_each(walk),
            _ => {}
        }
    }
    let mut copy = saved.clone();
    walk(&mut copy);
    copy
}

/// A forged critical or grazing shot is refused unless it can be true: the
/// numbers must be those of a graded hit, and an earlier campaign has none.
#[test]
fn restore_refuses_impossible_grades() {
    let at = Start {
        monsters: &[(1, 0, "dummy")],
        ..start()
    };
    let world = ready(&at, &[], "round", 1);
    let shot = volley(&world, 1, 1).remove(0).0;
    let saved = save(&shot);
    let with = |attack: i64, dodge: i64| {
        forge(&saved, |a| {
            a["attack_roll"] = json!(attack);
            a["dodge_roll"] = json!(dodge);
        })
    };
    assert!(resume(&at, &with(500, 99)).is_ok());
    for (attack, dodge) in [
        (500, 100),
        (500, 400),
        (500, -1),
        (0, 0),
        (1001, 0),
        (i64::from(i32::MAX), 0),
        (500, i64::from(i32::MAX)),
    ] {
        assert!(
            resume(&at, &with(attack, dodge)).is_err(),
            "{attack} {dodge}"
        );
    }
    assert!(resume(&at, &forge(&saved, |a| a["part"] = json!("torso"))).is_err());
    assert!(resume(&at, &set_grazed(&saved)).is_err());

    // A graze: exactly 0.8 is not one; the next larger thousandth is.
    let graze = |dodge: i64| {
        set_grazed(&forge(&saved, |a| {
            a["result"] = json!("hit");
            a["attack_roll"] = json!(500);
            a["dodge_roll"] = json!(dodge);
        }))
    };
    assert!(resume(&at, &graze(400)).is_ok());
    assert!(resume(&at, &graze(399)).is_err());

    let earlier = Start {
        monsters: &[(1, 0, "dummy")],
        ..old()
    };
    let world = ready(&earlier, &[], "round", 1);
    let shot = volley(&world, 1, 1).remove(0).0;
    let saved = save(&shot);
    assert!(resume(&earlier, &saved).is_ok());
    let critical = forge(&saved, |a| {
        a["result"] = json!("critical");
        a["attack_roll"] = json!(500);
        a["dodge_roll"] = json!(99);
    });
    assert!(resume(&earlier, &critical).is_err());
    assert!(resume(&earlier, &set_grazed(&saved)).is_err());
}

/// An earlier campaign keeps every hit a plain hit for 18, never critical,
/// and no report of it carries the grazing mark.
#[test]
fn an_earlier_campaign_is_not_graded() {
    let world = ready(&old(), &[(1, "dummy")], "round", 1);
    for (w, log) in volley(&world, 100, 1) {
        assert_eq!((log[0].result, dealt(&log[0])), (HitResult::Hit, 18));
        assert!(!w.grades_shots() && !w.ranged_report().unwrap().grazed);
        assert!(!save(&w).to_string().contains("grazed"));
    }
}

/// A save of a graded campaign records what grades a round: with NOGIB gone
/// from the data it is refused. An earlier campaign never read it and opens.
#[test]
fn changed_grading_data_is_refused_only_under_the_new_rules() {
    let changed: &'static Catalog = Box::leak(Box::new(catalog(&[])));
    for (at, refused) in [(start(), true), (old(), false)] {
        let at = Start {
            monsters: &[(1, 0, "small_dummy")],
            ..at
        };
        let mut w = at.fresh();
        load(&mut w, "nogib");
        let saved = save(&w);
        assert!(resume(&at, &saved).is_ok());
        let other = Start {
            data: changed,
            ..at
        };
        assert_eq!(resume(&other, &saved).is_err(), refused);
    }
}

/// HARDTOSHOOT makes a medium target small (250), but not for a wide
/// projectile: a SHOT round or a throw of more than 500 ml.
#[test]
fn a_wide_projectile_ignores_hard_to_shoot() {
    let size = |ammo: &str| {
        let world = ready(&start(), &[(1, "hard")], ammo, 1);
        volley(&world, 1, 1)[0].1[0].attack_roll
    };
    assert_eq!((size("round"), size("shot")), (250, 500));
    for (item, expected) in [("stone", 250), ("big", 500)] {
        let mut w = start().fresh();
        let id = take(&mut w, item);
        w.spawn_monster(p(1), "hard").unwrap();
        w.apply(Throw { id, target: p(1) });
        assert_eq!(attacks(&w)[0].attack_roll, expected, "{item}");
    }
}

/// A recoverable round is found again in about half of the shots that hit.
#[test]
fn a_recoverable_round_is_found_again_about_half_the_time() {
    let world = ready(&start(), &[(1, "dummy")], "recover", 1);
    let found = volley(&world, 400, 1)
        .into_iter()
        .filter(|(w, _)| !w.items_at(p(1)).is_empty())
        .count();
    assert!((150..250).contains(&found), "{found}");
}

fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// A campaign from before the gate shoots, fires shells and throws into the
/// same bytes as the code before this package did: the hash was recorded on
/// the base commit.
#[test]
fn an_earlier_campaign_plays_and_saves_as_before() {
    let at = Start {
        monsters: &[(3, 0, "dummy"), (6, 0, "huge")],
        ..old()
    };
    let mut log = String::new();
    for ammo in ["round", "buck", "spread", "recover"] {
        let mut w = at.fresh();
        load(&mut w, ammo);
        let stone = take(&mut w, "stone");
        for target in [6, 3, 6, 6] {
            w.apply(Shoot(p(target)));
            log += &save(&w).to_string();
        }
        w.apply(Throw {
            id: stone,
            target: p(3),
        });
        log += &save(&w).to_string();
    }
    assert_eq!(fnv(&log), 4_302_202_350_059_763_471);
}
