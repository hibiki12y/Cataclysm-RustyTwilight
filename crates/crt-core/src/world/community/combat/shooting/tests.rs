//! Acceptance tests for resident shooting, reloading, friendly-fire cones,
//! bursts, gear deltas, save validation, and recoil jolt.

use super::{endangers, Gunner};
use crate::{
    community::{
        AllyRule, CommunityCatalog, Duty, Engagement, NpcGear, Order, Profile, RuleEdit, Rules, Who,
    },
    Action, AttackSource, BodyPart, Catalog, Combatant, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;
use std::sync::OnceLock;

fn catalogs() -> &'static (Catalog, CommunityCatalog) {
    static DATA: OnceLock<(Catalog, CommunityCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let people = json!([
            {"type":"skill","id":"pistol","name":"handguns","description":"pistol"},
            {"type":"skill","id":"rifle","name":"rifles","description":"rifle"},
            {"type":"skill","id":"shotgun","name":"shotguns","description":"shotgun"},
            {"type":"skill","id":"gun","name":"marksmanship","description":"gun"},
            {"type":"faction","id":"camp","name":"camp","likes_u":9,"respects_u":5},
            {"type":"faction","id":"neutral","name":"neutral","likes_u":0,"respects_u":0},
            {"type":"faction","id":"gang","name":"gang","likes_u":0,"respects_u":0,
                "relations":{"your_followers":{"kill on sight":true}}},
            {"type":"npc_class","id":"shooter4","name":"shooter4","job_description":"guard",
                "skills":[
                    {"skill":"pistol","level":{"constant":4}},
                    {"skill":"rifle","level":{"constant":4}},
                    {"skill":"shotgun","level":{"constant":4}},
                    {"skill":"gun","level":{"constant":4}}
                ]},
            {"type":"npc","id":"ally","name_suffix":"ally","class":"shooter4","faction":"camp"},
            {"type":"npc","id":"bystander","name_suffix":"bystander","class":"shooter4","faction":"neutral"},
            {"type":"npc","id":"thug","name_suffix":"thug","class":"shooter4","faction":"gang"}
        ]);
        (
            super::tests::gun_catalog(),
            CommunityCatalog::from_json(&people.to_string()).unwrap(),
        )
    })
}

fn world(width: usize, height: usize, player: Point, wave: Option<Wave>) -> World<'static> {
    let (cat, people) = catalogs();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".".repeat(width); height],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(cat).unwrap(), player).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(cat)).unwrap();
    w.seed_combat(7);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    let cars = crate::vehicles::VehicleCatalog::from_json("[]").unwrap();
    w.enable_vehicles(&cars, crate::Calendar::default())
        .unwrap();
    w.enable_community(people).unwrap();
    let rules = std::sync::Arc::make_mut(&mut w.community.as_mut().unwrap().data.0);
    let skills = std::collections::BTreeMap::from([
        ("pistol".to_owned(), 4),
        ("rifle".to_owned(), 4),
        ("shotgun".to_owned(), 4),
        ("gun".to_owned(), 4),
    ]);
    for class in rules.classes.values_mut() {
        class.dexterity = super::super::super::defense::Dexterity::Saved(8);
        class.bravery = Some(0);
        class.teacher = super::super::super::teachers::Teacher::saved(skills.clone(), Vec::new());
    }
    w
}

/// Place a cargo firearm with an installed magazine loaded with `rounds`.
fn give_cargo_gun(
    w: &mut World<'_>,
    npc_id: u32,
    gun_id: &str,
    mag_id: Option<&str>,
    ammo_id: &str,
    rounds: u16,
) -> (u64, Option<u64>) {
    let cat = w.map.catalog();
    let g_kind = cat.item_kind(gun_id).unwrap();
    let a_kind = cat.item_kind(ammo_id).unwrap();
    let wid = w.give_starting_item(g_kind).unwrap();
    w.store_cargo(wid).unwrap();
    let mag = mag_id.map(|mid| {
        let m_kind = cat.item_kind(mid).unwrap();
        let id = w.give_starting_item(m_kind).unwrap();
        w.store_cargo(id).unwrap();
        w.test_install_cargo_mag(wid, id);
        if rounds > 0 {
            w.test_load_cargo_holder(id, a_kind, rounds);
        }
        id
    });
    if mag.is_none() && rounds > 0 {
        w.test_load_cargo_holder(wid, a_kind, rounds);
    }
    let npc = w.npc_mut(npc_id);
    npc.strength = 8;
    npc.hp = npc.max_hp();
    let gear = npc.gear.get_or_insert_with(NpcGear::default);
    gear.weapon = Some(wid);
    (wid, mag)
}

/// Place a loaded spare cargo magazine in a resident's carried list.
fn give_cargo_mag(w: &mut World<'_>, npc_id: u32, mag_id: &str, ammo_id: &str, rounds: u16) -> u64 {
    let cat = w.map.catalog();
    let m_kind = cat.item_kind(mag_id).unwrap();
    let a_kind = cat.item_kind(ammo_id).unwrap();
    let id = w.give_starting_item(m_kind).unwrap();
    w.store_cargo(id).unwrap();
    if rounds > 0 {
        w.test_load_cargo_holder(id, a_kind, rounds);
    }
    let gear = w.npc_mut(npc_id).gear.get_or_insert_with(NpcGear::default);
    gear.carried.push(id);
    gear.carried.sort_unstable();
    id
}

fn give_cargo_ammo(w: &mut World<'_>, npc_id: u32, ammo_id: &str, count: u16) -> u64 {
    let kind = w.map.catalog().item_kind(ammo_id).unwrap();
    let id = w.give_starting_item(kind).unwrap();
    w.store_cargo(id).unwrap();
    let default = w.item_definition(kind).unwrap().default_charges.max(1);
    if count != default {
        w.test_set_cargo_portion(id, count);
    }
    let gear = w.npc_mut(npc_id).gear.get_or_insert_with(NpcGear::default);
    gear.carried.push(id);
    gear.carried.sort_unstable();
    id
}

fn shot_reports(w: &World<'_>) -> usize {
    w.combat_report()
        .iter()
        .flat_map(|r| &r.attacks)
        .filter(|a| {
            matches!(a.attacker, Combatant::Resident(_)) && a.source == AttackSource::Projectile
        })
        .count()
}

fn debt(w: &World<'_>, id: u32) -> u32 {
    w.npc(id)
        .and_then(|n| n.features.combat.as_ref())
        .map_or(0, |c| c.debt)
}

fn bytes(w: &World<'_>) -> String {
    serde_json::to_string(&w.snapshot().unwrap()).unwrap()
}

fn shooting_scene() -> (World<'static>, u32, u64, u64, u64) {
    let mut w = world(20, 5, Point { x: 0, y: 0 }, Some(Wave::CURRENT));
    let id = w.spawn_npc("ally", Point { x: 4, y: 2 }).unwrap();
    let (wid, first_mag) = give_cargo_gun(&mut w, id, "glock_19", Some("glockmag"), "9mm", 2);
    let spare = give_cargo_mag(&mut w, id, "glockmag", "9mm", 15);
    w.spawn_monster(Point { x: 9, y: 2 }, "log").unwrap();
    (w, id, wid, first_mag.unwrap(), spare)
}

/// Checks the full 7-second timeline of a skill-4 glock shooter at distance 5
/// (aim, fire, empty recoil, reload debt, pay debt, re-aim, fire), plus
/// exact save/resume byte equality across every cut point `1..12`.
#[test]
fn shoots_within_range_reloads_and_saves_cleanly() {
    let (mut w, id, wid, first_mag, spare) = shooting_scene();
    let mut shot_seconds = Vec::new();
    let expected = [
        (1, 0, 269.089, 2),
        (2, 0, 367.0, 1),
        (3, 17, 44.0, 0),
        (4, 112, 3000.0, 15),
        (5, 12, 3000.0, 15),
        (6, 0, 329.089, 15),
        (7, 10, 377.0, 14),
    ];
    for (sec, want_debt, want_recoil, want_rounds) in expected {
        w.apply(Action::Wait);
        if shot_reports(&w) > 0 {
            shot_seconds.push(sec);
        }
        let recoil = w.resident_recoil(id);
        let rounds = w.cargo_gun(wid).unwrap().0.rounds;
        assert_eq!(debt(&w, id), want_debt, "sec {sec} debt");
        assert!(
            (recoil - want_recoil).abs() < 0.01,
            "sec {sec} recoil: got {recoil}, want {want_recoil}"
        );
        assert_eq!(rounds, want_rounds, "sec {sec} rounds");
    }
    assert_eq!(shot_seconds, vec![2, 3, 7]);
    let carried = &w.npc(id).unwrap().gear.as_ref().unwrap().carried;
    assert!(carried.contains(&first_mag));
    assert!(!carried.contains(&spare));

    // Check gear delta after #11 (#17): spent == {spare}, freed == {first_mag}.
    let gunner = w
        .npc(id)
        .unwrap()
        .features
        .combat
        .as_ref()
        .unwrap()
        .gunner
        .as_ref()
        .unwrap();
    assert_eq!(
        gunner.spent.iter().copied().collect::<Vec<_>>(),
        vec![spare]
    );
    assert_eq!(
        gunner.freed.iter().copied().collect::<Vec<_>>(),
        vec![first_mag]
    );
    let snap = bytes(&w);
    let mut restored = shooting_scene().0;
    restored
        .restore_snapshot(&serde_json::from_str(&snap).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&restored), snap);

    // Save/resume byte equality across every cut in 1..12 (#14).
    let (mut baseline, ..) = shooting_scene();
    for _ in 0..12 {
        baseline.apply(Action::Wait);
    }
    let want = bytes(&baseline);
    for cut in 1..12 {
        let (mut run, ..) = shooting_scene();
        for _ in 0..cut {
            run.apply(Action::Wait);
        }
        let mid = bytes(&run);
        let mut resumed = shooting_scene().0;
        resumed
            .restore_snapshot(&serde_json::from_str(&mid).unwrap(), |_| unreachable!())
            .unwrap();
        for _ in cut..12 {
            resumed.apply(Action::Wait);
        }
        assert_eq!(bytes(&resumed), want, "cut at second {cut}");
    }
}

/// Checks that out-of-range foes (distance 40, 30, and distance 9, beyond the
/// glock's confident range of 7 at skill 4) do not trigger shots, and foes
/// with positive threat priority (distance 30 and 9) cause walking.
#[test]
fn walks_instead_of_firing_beyond_confident_range() {
    for (foe_x, must_walk) in [(44_u16, false), (34, true), (13, true)] {
        let mut w = world(50, 5, Point { x: 0, y: 0 }, Some(Wave::CURRENT));
        let id = w.spawn_npc("ally", Point { x: 4, y: 2 }).unwrap();
        give_cargo_gun(&mut w, id, "glock_19", Some("glockmag"), "9mm", 15);
        w.spawn_monster(Point { x: foe_x, y: 2 }, "ogre").unwrap();
        w.apply(Action::Wait);
        assert_eq!(shot_reports(&w), 0, "foe_x={foe_x} fired");
        let pos = w.npc(id).unwrap().position;
        if must_walk && pos.x <= 4 {
            let assess = w.assess_resident(id);
            let combat = w.npc(id).unwrap().features.combat.clone();
            panic!("foe_x={foe_x} did not walk: pos={pos:?} assess={assess:?} combat={combat:?}");
        }
    }
}

/// Checks friendly-fire cone avoidance: an ally steps aside instead of firing
/// through another ally or the player, a neutral resident fires through the
/// player, and `Engagement::NoMove` neither fires nor steps.
#[test]
fn friendly_fire_cone_stops_allies_not_neutrals() {
    // Ally blocking at (7, 10).
    let mut w = world(16, 16, Point { x: 0, y: 0 }, Some(Wave::CURRENT));
    let shooter = w.spawn_npc("ally", Point { x: 4, y: 10 }).unwrap();
    w.npc_mut(shooter).duty = crate::community::Duty::Follow;
    give_cargo_gun(&mut w, shooter, "glock_19", Some("glockmag"), "9mm", 15);
    w.set_resident_recoil(shooter, 44.0);
    let friend = w.spawn_npc("ally", Point { x: 7, y: 10 }).unwrap();
    w.npc_mut(friend).duty = crate::community::Duty::Follow;
    let foe = Point { x: 10, y: 10 };
    w.spawn_monster(foe, "log").unwrap();
    let first_pos = w.npc(shooter).unwrap().position;
    let mut stepped = false;
    for sec in 0..10 {
        let from = w.npc(shooter).unwrap().position;
        let friend_pos = w.npc(friend).unwrap().position;
        let blocked = endangers(from, foe, &[friend_pos], |a, b| w.distance_to(a, b));
        w.apply(Action::Wait);
        if sec == 0 {
            stepped = w.npc(shooter).unwrap().position != first_pos;
        } else {
            stepped |= w.npc(shooter).unwrap().position != first_pos;
        }
        if blocked {
            let shooter_shots = w
                .combat_report()
                .iter()
                .flat_map(|r| &r.attacks)
                .filter(|a| {
                    a.attacker == Combatant::Resident(shooter)
                        && a.source == AttackSource::Projectile
                })
                .count();
            assert_eq!(shooter_shots, 0, "sec {sec}: fired while blocked");
        }
    }
    assert!(stepped, "ally did not sidestep");

    // Player on (7, 10): ally refuses, neutral resident fires.
    let mut ally_w = world(16, 16, Point { x: 7, y: 10 }, Some(Wave::CURRENT));
    let ally = ally_w.spawn_npc("ally", Point { x: 4, y: 10 }).unwrap();
    ally_w.npc_mut(ally).duty = crate::community::Duty::Follow;
    give_cargo_gun(&mut ally_w, ally, "glock_19", Some("glockmag"), "9mm", 15);
    ally_w.set_resident_recoil(ally, 44.0);
    ally_w.spawn_monster(foe, "log").unwrap();
    ally_w.apply(Action::Wait);
    assert_eq!(shot_reports(&ally_w), 0);

    let mut neut_w = world(16, 16, Point { x: 7, y: 10 }, Some(Wave::CURRENT));
    let neut = neut_w
        .spawn_npc("bystander", Point { x: 4, y: 10 })
        .unwrap();
    give_cargo_gun(&mut neut_w, neut, "glock_19", Some("glockmag"), "9mm", 15);
    neut_w.set_resident_recoil(neut, 44.0);
    neut_w.spawn_monster(foe, "log").unwrap();
    neut_w.apply(Action::Wait);
    assert!(shot_reports(&neut_w) > 0, "neutral resident spared player");

    // NoMove: no shot and no step (player stands adjacent so WALK does not pull nm).
    let mut nm_w = world(16, 16, Point { x: 3, y: 10 }, Some(Wave::CURRENT));
    let nm = nm_w.spawn_npc("ally", Point { x: 4, y: 10 }).unwrap();
    nm_w.npc_mut(nm).duty = crate::community::Duty::Follow;
    give_cargo_gun(&mut nm_w, nm, "glock_19", Some("glockmag"), "9mm", 15);
    nm_w.set_resident_recoil(nm, 44.0);
    let nm_friend = nm_w.spawn_npc("ally", Point { x: 7, y: 10 }).unwrap();
    nm_w.npc_mut(nm_friend).duty = crate::community::Duty::Follow;
    nm_w.spawn_monster(foe, "log").unwrap();
    let mut profile = nm_w.npc(nm).unwrap().profile().cloned().unwrap_or_default();
    let rules = profile.rules.get_or_insert_with(Default::default);
    rules.engagement = Engagement::NoMove;
    nm_w.install_profile(nm, profile).unwrap();
    nm_w.apply(Action::Wait);
    assert_eq!(shot_reports(&nm_w), 0);
    assert_eq!(nm_w.npc(nm).unwrap().position, Point { x: 4, y: 10 });
}

/// Give a follower a loaded gun and a clear shot. Posting them as a guard
/// must keep the temporary restriction until the player clears it.
#[test]
fn posted_companion_keeps_the_no_guns_order_until_cleared() {
    let mut w = world(16, 5, Point { x: 3, y: 2 }, Some(Wave::CURRENT));
    let id = w.spawn_npc("ally", Point { x: 4, y: 2 }).unwrap();
    w.npc_mut(id).duty = Duty::Follow;
    let (wid, _) = give_cargo_gun(&mut w, id, "glock_19", Some("glockmag"), "9mm", 15);
    w.set_resident_recoil(id, 44.0);
    w.spawn_monster(Point { x: 9, y: 2 }, "log").unwrap();
    w.edit_companion_rules(Who::One(id), RuleEdit::Engagement(Engagement::NoMove))
        .unwrap();
    w.edit_companion_rules(Who::Followers, RuleEdit::Force(AllyRule::UseGuns, false))
        .unwrap();
    w.apply(Action::Wait);
    assert_eq!(shot_reports(&w), 0);
    w.command(Who::One(id), Order::Guard).unwrap();
    assert_eq!(w.npc(id).unwrap().duty, Duty::Guard);
    assert!(w.obeys_player(id));
    assert!(w.followers_in_earshot().is_empty());
    w.apply(Action::Wait);
    assert_eq!(shot_reports(&w), 0);
    assert_eq!(w.cargo_gun(wid).unwrap().0.rounds, 15);
    w.edit_companion_rules(Who::One(id), RuleEdit::ClearOverrides)
        .unwrap();
    w.apply(Action::Wait);
    assert!(shot_reports(&w) > 0);
    assert!(w.cargo_gun(wid).unwrap().0.rounds < 15);
    assert!(!Rules::idle(AllyRule::UseGuns));
    assert!(!Rules::idle(AllyRule::UseSilent));
}

/// The same stored rules on an independent guard do not come from the
/// player. Only a posted companion must keep a forbidden pistol holstered.
#[test]
fn posted_companion_checks_gun_rules_before_drawing_a_weapon() {
    for (name, posted, forbid, draw) in [
        ("ally", true, true, false),
        ("ally", true, false, true),
        ("bystander", false, true, true),
    ] {
        let mut w = world(16, 5, Point { x: 3, y: 2 }, Some(Wave::CURRENT));
        let id = w.spawn_npc(name, Point { x: 4, y: 2 }).unwrap();
        let (wid, _) = give_cargo_gun(&mut w, id, "glock_19", Some("glockmag"), "9mm", 15);
        let gear = w.npc_mut(id).gear.as_mut().unwrap();
        gear.weapon = None;
        gear.carried.push(wid);
        if forbid {
            let mut rules = Rules::default();
            rules.force_toggle(AllyRule::UseGuns, false);
            w.install_profile(
                id,
                Profile {
                    rules: Some(rules),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        if posted {
            w.npc_mut(id).duty = Duty::Follow;
            w.command(Who::One(id), Order::Guard).unwrap();
        }
        assert_eq!(w.npc(id).unwrap().duty, Duty::Guard);
        assert_eq!(w.obeys_player(id), posted);
        w.spawn_monster(Point { x: 9, y: 2 }, "log").unwrap();
        w.apply(Action::Wait);
        let weapon = w.npc(id).unwrap().gear.as_ref().unwrap().weapon;
        assert_eq!(weapon, draw.then_some(wid), "{name}, forbid={forbid}");
    }
}

/// A gun ban does not prevent reloading. Once the ban is lifted, a posted
/// ally still holds fire when the player stands between them and a target.
#[test]
fn posted_companion_can_reload_and_still_protects_the_player() {
    let mut w = world(16, 5, Point { x: 7, y: 2 }, Some(Wave::CURRENT));
    let at = Point { x: 4, y: 2 };
    let id = w.spawn_npc("ally", at).unwrap();
    w.npc_mut(id).duty = Duty::Follow;
    let (wid, _) = give_cargo_gun(&mut w, id, "glock_19", Some("glockmag"), "9mm", 0);
    give_cargo_mag(&mut w, id, "glockmag", "9mm", 15);
    w.spawn_monster(Point { x: 10, y: 2 }, "log").unwrap();
    w.edit_companion_rules(Who::One(id), RuleEdit::Engagement(Engagement::NoMove))
        .unwrap();
    w.edit_companion_rules(Who::Followers, RuleEdit::Force(AllyRule::UseGuns, false))
        .unwrap();
    w.command(Who::One(id), Order::Guard).unwrap();
    assert_eq!(w.cargo_gun(wid).unwrap().0.rounds, 15);
    w.edit_companion_rules(Who::One(id), RuleEdit::ClearOverrides)
        .unwrap();
    w.set_resident_recoil(id, 44.0);
    for _ in 0..5 {
        w.apply(Action::Wait);
        assert_eq!(shot_reports(&w), 0);
        assert_eq!(w.npc(id).unwrap().position, at);
    }
    assert_eq!(w.cargo_gun(wid).unwrap().0.rounds, 15);
}

/// Checks m16a4 burst fire at distance 3 (first burst in second 2, consumes
/// 3 rounds, pays 51 once, adds 750 recoil once from 44 -> 794).
#[test]
fn m16a4_burst_fires_three_rounds_and_adds_recoil_once() {
    let mut w = world(12, 5, Point { x: 0, y: 0 }, Some(Wave::CURRENT));
    let id = w.spawn_npc("ally", Point { x: 2, y: 2 }).unwrap();
    let (wid, _) = give_cargo_gun(&mut w, id, "m16a4", Some("stanag30"), "223", 30);
    w.spawn_monster(Point { x: 5, y: 2 }, "log").unwrap();
    w.apply(Action::Wait);
    assert_eq!(w.cargo_gun(wid).unwrap().0.rounds, 30);
    w.apply(Action::Wait);
    assert_eq!(w.cargo_gun(wid).unwrap().0.rounds, 27);
    assert!(
        (w.resident_recoil(id) - 794.0).abs() < 0.01,
        "recoil={}",
        w.resident_recoil(id)
    );
}

/// Checks ten armed residents shooting one monster: no panic when the target
/// dies mid-burst.
#[test]
fn ten_gunners_on_one_monster_do_not_panic() {
    let mut w = world(16, 16, Point { x: 0, y: 0 }, Some(Wave::CURRENT));
    for i in 0..10 {
        let id = w.spawn_npc("ally", Point { x: 2, y: 2 + i }).unwrap();
        give_cargo_gun(&mut w, id, "m16a4", Some("stanag30"), "223", 30);
        w.set_resident_recoil(id, 44.0);
    }
    w.spawn_monster(Point { x: 5, y: 6 }, "log").unwrap();
    for _ in 0..5 {
        w.apply(Action::Wait);
    }
}

/// What: a beanbag that a resident fires stuns a monster. Why: BN gives a
/// round its effects whoever fires it, and CRT gave them to the rounds of the
/// survivor and of monsters alone. How: a follower shoots a target until a
/// round lands, in a new game and in one of an older release.
#[test]
fn a_beanbag_of_a_resident_stuns_a_monster() {
    let stuns = |wave| {
        let mut w = world(16, 5, Point { x: 0, y: 0 }, Some(wave));
        let id = w.spawn_npc("ally", Point { x: 4, y: 2 }).unwrap();
        give_cargo_gun(&mut w, id, "remington_870", None, "shot_bean", 5);
        w.spawn_monster(Point { x: 7, y: 2 }, "log").unwrap();
        let hp = w.monsters()[0].hp;
        for _ in 0..12 {
            w.apply(Action::Wait);
            if w.monsters()[0].hp < hp {
                bytes(&w);
                return w.monsters()[0].stunned_until() > w.elapsed_moves();
            }
        }
        panic!("no round landed");
    };
    assert!(stuns(Wave::CURRENT));
    assert!(!stuns(Wave::of_release("0.211.0").unwrap()));
}

/// Checks that consuming the last round of a loose shell pack removes it from
/// `cargo`, lowers `quantities.total` by 1, and leaves a valid save (#18).
#[test]
fn spent_loose_pack_leaves_cargo_and_saves() {
    let make = || {
        let mut w = world(12, 5, Point { x: 0, y: 0 }, Some(Wave::CURRENT));
        let id = w.spawn_npc("ally", Point { x: 2, y: 2 }).unwrap();
        let (wid, _) = give_cargo_gun(&mut w, id, "remington_870", None, "shot_00", 0);
        let pack = give_cargo_ammo(&mut w, id, "shot_00", 1);
        (w, id, wid, pack)
    };
    let (mut w, id, wid, pack) = make();
    let kind = w.map.catalog().item_kind("shot_00").unwrap();
    let before = w.test_item_total(kind);
    assert!(w.try_reload_resident_gun(id, wid, false));
    assert!(w.cargo_item(pack).is_none());
    assert_eq!(w.test_item_total(kind), before - 1);
    let snap = bytes(&w);
    let (mut fresh, ..) = make();
    fresh
        .restore_snapshot(&serde_json::from_str(&snap).unwrap(), |_| unreachable!())
        .unwrap();
}

/// Checks that broken `Gunner` states are rejected on restore (#19).
#[test]
fn broken_gunner_saves_are_refused() {
    let make_base = || {
        let mut w = world(12, 5, Point { x: 0, y: 0 }, Some(Wave::CURRENT));
        let id = w.spawn_npc("ally", Point { x: 2, y: 2 }).unwrap();
        let (wid, mag) = give_cargo_gun(&mut w, id, "glock_19", Some("glockmag"), "9mm", 2);
        let spare = give_cargo_mag(&mut w, id, "glockmag", "9mm", 15);
        w.set_resident_recoil(id, 200.0);
        (w, id, wid, mag.unwrap(), spare)
    };
    let check_refused = |label: &str, snap_str: &str, wave: Option<Wave>| {
        let mut fresh = world(12, 5, Point { x: 0, y: 0 }, wave);
        let res =
            fresh.restore_snapshot(&serde_json::from_str(snap_str).unwrap(), |_| unreachable!());
        assert!(res.is_err(), "{label} should be refused");
    };
    let mutate = |w: &World<'_>, f: fn(&mut serde_json::Value)| {
        let mut v: serde_json::Value = serde_json::from_str(&bytes(w)).unwrap();
        f(&mut v);
        serde_json::to_string(&v).unwrap()
    };

    let (w, _, _, _, _) = make_base();
    check_refused(
        "aimed > 3_000_000",
        &mutate(&w, |v| {
            v["community"]["npcs"][0]["features"]["combat"]["gunner"]["aimed"] = json!(3_000_001);
        }),
        Some(Wave::CURRENT),
    );
    check_refused(
        "Some(Gunner::default())",
        &mutate(&w, |v| {
            v["community"]["npcs"][0]["features"]["combat"]["gunner"] = json!({});
        }),
        Some(Wave::CURRENT),
    );
    check_refused(
        "spent > last_id",
        &mutate(&w, |v| {
            v["community"]["npcs"][0]["features"]["combat"]["gunner"]["spent"] = json!([999_999]);
        }),
        Some(Wave::CURRENT),
    );
    check_refused(
        "freed not a magazine",
        &mutate(&w, |v| {
            v["community"]["npcs"][0]["features"]["combat"]["gunner"]["freed"] = json!([1]);
        }),
        Some(Wave::CURRENT),
    );
    check_refused(
        "id in both spent and freed",
        &mutate(&w, |v| {
            let g = &mut v["community"]["npcs"][0]["features"]["combat"]["gunner"];
            g["spent"] = json!([3]);
            g["freed"] = json!([3]);
        }),
        Some(Wave::CURRENT),
    );
    check_refused(
        "gunner in earlier wave",
        &bytes(&w),
        Wave::of_release("0.209.0"),
    );

    // aimed > 0 without a gun.
    let mut no_gun = world(12, 5, Point { x: 0, y: 0 }, Some(Wave::CURRENT));
    let id = no_gun.spawn_npc("ally", Point { x: 2, y: 2 }).unwrap();
    no_gun.set_resident_recoil(id, 200.0);
    let _ = Gunner::default();
    check_refused("aimed without gun", &bytes(&no_gun), Some(Wave::CURRENT));
}

/// Checks recoil jolt when an aimed resident holding a 500 ml glock is hit:
/// torso adds +200, arm adds +400, capped at 3000 (#26).
#[test]
fn jolt_raises_recoil_by_part_and_volume() {
    let mut w = world(12, 5, Point { x: 0, y: 0 }, Some(Wave::CURRENT));
    let id = w.spawn_npc("ally", Point { x: 2, y: 2 }).unwrap();
    give_cargo_gun(&mut w, id, "glock_19", Some("glockmag"), "9mm", 15);
    w.set_resident_recoil(id, 100.0);
    w.jolt(id, BodyPart::Torso);
    assert!((w.resident_recoil(id) - 300.0).abs() < 0.01);
    w.jolt(id, BodyPart::ArmL);
    assert!((w.resident_recoil(id) - 700.0).abs() < 0.01);
    w.set_resident_recoil(id, 2900.0);
    w.jolt(id, BodyPart::ArmR);
    assert!((w.resident_recoil(id) - 3000.0).abs() < 0.01);
}

/// Checks that reloading an integral gun or topping up a detached spare
/// magazine from a partial loose pack without debt never leaves an empty
/// `Some(Combat::default())` behind, so the saved game restores cleanly.
#[test]
fn partial_loose_pack_reload_and_spare_mag_topup_save_cleanly() {
    // 1. Integral gun reloaded from a partial loose pack with plenty of moves.
    let make_gun = || {
        let mut w = world(12, 5, Point { x: 0, y: 0 }, Some(Wave::CURRENT));
        let id = w.spawn_npc("ally", Point { x: 2, y: 2 }).unwrap();
        let (wid, _) = give_cargo_gun(&mut w, id, "remington_870", None, "shot_00", 0);
        give_cargo_ammo(&mut w, id, "shot_00", 10);
        (w, id, wid)
    };
    let (mut w, id, wid) = make_gun();
    w.npc_mut(id).moves = 1000;
    assert!(w.try_reload_resident_gun(id, wid, false));
    assert_eq!(w.cargo_gun(wid).unwrap().0.rounds, 5);
    assert!(w.npc(id).unwrap().features.combat.is_none());
    let snap = bytes(&w);
    let (mut fresh, ..) = make_gun();
    fresh
        .restore_snapshot(&serde_json::from_str(&snap).unwrap(), |_| unreachable!())
        .unwrap();

    // 2. Idle top-up of a detached spare magazine from a partial loose pack.
    let make_mag = || {
        let mut w = world(12, 5, Point { x: 0, y: 0 }, Some(Wave::CURRENT));
        let id = w.spawn_npc("ally", Point { x: 2, y: 2 }).unwrap();
        give_cargo_gun(&mut w, id, "glock_19", Some("glockmag"), "9mm", 15);
        let spare = give_cargo_mag(&mut w, id, "glockmag", "9mm", 10);
        give_cargo_ammo(&mut w, id, "9mm", 20);
        (w, id, spare)
    };
    let (mut w, id, spare) = make_mag();
    w.npc_mut(id).moves = 2000;
    w.idle_gun_work(id);
    assert_eq!(w.cargo_magazine_load(spare).unwrap().1, 15);
    assert!(w.npc(id).unwrap().features.combat.is_none());
    let snap = bytes(&w);
    let (mut fresh, ..) = make_mag();
    fresh
        .restore_snapshot(&serde_json::from_str(&snap).unwrap(), |_| unreachable!())
        .unwrap();
}

/// Checks that a hostile resident killing the player with a shot — including
/// when starting with `< 100` moves — returns `Turn::Murder` immediately so
/// later residents do not act, and the dead save loads (#24).
#[test]
fn hostile_shot_kills_player_and_stops_turn() {
    let make = || {
        let mut w = world(16, 5, Point { x: 2, y: 2 }, Some(Wave::CURRENT));
        let first = w.spawn_npc("thug", Point { x: 6, y: 2 }).unwrap();
        give_cargo_gun(&mut w, first, "glock_19", Some("glockmag"), "9mm", 15);
        w.set_resident_recoil(first, 44.0);
        let second = w.spawn_npc("thug", Point { x: 10, y: 2 }).unwrap();
        give_cargo_gun(&mut w, second, "glock_19", Some("glockmag"), "9mm", 15);
        (w, first, second)
    };
    let (mut w, first, second) = make();
    for part in [BodyPart::Torso, BodyPart::Head] {
        w.receive_damage(part, 70, crate::InjuryKind::Bash);
    }
    assert!(w.hp > 0, "player must start alive");
    // Pay 40 debt so `first` starts `advance_npc_turn` with 60 moves (< 100),
    // exercising the `low` branch and verifying `Turn::Murder` stops `second`.
    w.assess_resident(first);
    w.npc_mut(first).moves = 0;
    w.npc_mut(first)
        .features
        .combat
        .get_or_insert_with(Default::default)
        .debt = 40;
    w.npc_mut(second).moves = 0;
    w.advance_npc_turn();
    assert_eq!(w.hp, 0, "first hostile resident should kill the player");
    assert_eq!(
        w.resident_recoil(second),
        3000.0,
        "later resident must not act after Turn::Murder"
    );
    let snap = bytes(&w);
    let (mut fresh, ..) = make();
    fresh
        .restore_snapshot(&serde_json::from_str(&snap).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(fresh.hp, 0);
}

/// Checks that a monster killed by a resident's shot increments both
/// `world.kills` and `npc.kills`, keeping the sum `<= world.kills` (#25).
#[test]
fn shot_kill_increments_world_and_resident_kills() {
    let mut w = world(16, 5, Point { x: 0, y: 0 }, Some(Wave::CURRENT));
    let id = w.spawn_npc("ally", Point { x: 4, y: 2 }).unwrap();
    give_cargo_gun(&mut w, id, "glock_19", Some("glockmag"), "9mm", 15);
    w.set_resident_recoil(id, 44.0);
    w.spawn_monster(Point { x: 8, y: 2 }, "log").unwrap();
    w.zombies[0].hp = 1;
    w.apply(Action::Wait);
    assert!(w.zombies.is_empty(), "log should be dead");
    assert_eq!(w.kills(), 1);
    assert_eq!(w.npc(id).unwrap().kills, 1);
}

/// Checks the client query predicates used by talk-screen notes and the map
/// gun warning: loaded rounds, out-of-ammo, aiming at player, and the map
/// warning naming a hostile resident aiming within confident range (#27).
#[test]
fn resident_ui_queries_reflect_ammo_and_aim() {
    let mut w = world(16, 5, Point { x: 2, y: 2 }, Some(Wave::CURRENT));
    let id = w.spawn_npc("thug", Point { x: 6, y: 2 }).unwrap();
    let (wid, _) = give_cargo_gun(&mut w, id, "glock_19", Some("glockmag"), "9mm", 2);
    assert_eq!(w.resident_loaded_rounds(id), Some((2, 15)));
    assert!(!w.resident_out_of_ammo(id));
    assert!(!w.resident_aiming_at_player(id));
    assert!(w.resident_aiming_at_survivor().is_none());

    w.set_resident_recoil(id, 44.0);
    assert!(w.resident_aiming_at_player(id));
    assert_eq!(w.resident_aiming_at_survivor().map(|n| n.id), Some(id));

    // Empty the loaded magazine with no spares.
    w.spend_cargo_round(wid);
    w.spend_cargo_round(wid);
    assert_eq!(w.resident_loaded_rounds(id), Some((0, 15)));
    assert!(w.resident_out_of_ammo(id));
    assert!(w.resident_aiming_at_survivor().is_none());
}
