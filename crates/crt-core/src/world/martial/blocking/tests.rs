use super::*;
use crate::catalog::checkout::data;
use crate::{
    Action, BodyPart::*, Catalog, DamageType::*, MapSpec, Outcome, Point, Survivor, WeaponWear,
};
use serde_json::{json, Value};
use std::path::Path;

fn new_game(data: &Catalog, blocks: bool) -> World<'_> {
    trained_game(data, blocks, 0, &[])
}

fn trained_game<'a>(data: &'a Catalog, blocks: bool, unarmed: u8, styles: &[&str]) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["..."],"fill_ter":"t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.set_survivor(Survivor {
        melee: 10,
        ..Survivor::new(data)
    })
    .unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.enable_martial_arts(unarmed, styles).unwrap();
    w.enable_martial_techniques().unwrap();
    w.enable_martial_selection().unwrap();
    if blocks {
        w.enable_equipment_blocks().unwrap();
    }
    w.set_weapon_wear(WeaponWear::Off);
    w
}

fn equip(w: &mut World<'_>, name: &str) -> u64 {
    let item = w.map().catalog().item_kind(name).unwrap();
    let id = w.give_starting_item(item).unwrap();
    assert!(
        matches!(
            w.toggle_instance(id),
            Outcome::Worn(_) | Outcome::Wielded(_)
        ),
        "{name}"
    );
    id
}

fn hit(kind: DamageType, amount: u16, penetration: u16) -> DamageUnit {
    DamageUnit {
        kind,
        amount,
        penetration,
    }
}

fn guard(w: &mut World<'_>, part: BodyPart, projectile: bool) -> Guard {
    w.incoming_guard(
        w.elapsed_moves(),
        part,
        &[hit(Bash, 40, 0)],
        &Bonuses::default(),
        projectile,
    )
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn restore(w: &mut World<'_>, v: Value) -> Result<()> {
    w.restore_snapshot(&serde_json::from_value(v)?, |_| unreachable!())
}

/// Read every real shield through inheritance. None may silently turn into
/// loose loot or occupy both arms. Legacy gear remains opt-in.
#[test]
fn all_bn_shields_use_the_sided_slot() {
    let source: Vec<Value> = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json/items/armor/shields.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let mut current = new_game(data(), true);
    let old = new_game(data(), false);
    assert_eq!(source.len(), 24);
    for row in source {
        let name = row["id"].as_str().unwrap();
        let item = data().item_kind(name).unwrap();
        let id = equip(&mut current, name);
        assert_eq!(current.shield_instance(), Some(id), "{name}");
        assert_eq!(current.blocking_instance(), Some(id), "{name}");
        assert_eq!(current.shield_side(), Some(Side::Left), "{name}");
        assert_eq!(current.projectile_block_chance(ArmL), 0);
        assert!(current.projectile_block_chance(ArmR) > 0, "{name}");
        assert_eq!(
            old.armor_stats(item).is_some(),
            matches!(name, "shield_wooden" | "shield_targe_wooden")
        );
        assert_eq!(current.toggle_instance(id), Outcome::Removed(item));
    }
}

/// Match the trained BN avatar. Only an uncovered torso receives the extra
/// resistance before the score of 26 scales the remaining physical damage.
#[test]
fn shield_intercepts_only_beyond_its_own_coverage() {
    let mut w = new_game(data(), true);
    let id = equip(&mut w, "shield_riot");
    let profile = w.armor_profile(w.instance(id).unwrap().kind).unwrap();
    assert_eq!(w.projectile_block_chance(Torso), 90);
    assert_eq!(w.projectile_block_chance(LegR), 75);
    assert_eq!(w.projectile_block_chance(ArmL), 0);
    let initial = save(&w);
    let mut torso = hit(Bash, 40, 1);
    let mut g = guard(&mut w, Torso, false);
    g.apply(&mut torso, 100);
    assert_eq!(
        torso.amount,
        (f32::from(41 - profile.resistance(Bash, 0)) * 0.22145529) as u16
    );
    assert_eq!(torso.penetration, 1);
    assert!(g.report().unwrap().intercepted);
    assert!(!guard(&mut w, Torso, false).melee());
    let mut other = new_game(data(), true);
    restore(&mut other, initial).unwrap();
    let mut arm = hit(Bash, 40, 0);
    let mut g = guard(&mut other, ArmL, false);
    g.apply(&mut arm, 100);
    assert_eq!(arm.amount, 8);
    assert!(!g.report().unwrap().intercepted);
    other.protect(ArmL, &mut arm, None, 100);
    assert_eq!(
        arm.amount,
        8_u16.saturating_sub(profile.resistance(Bash, 0))
    );
}

/// Test the real disabled-arm boundary and swap sides. A bat is usable for
/// melee when the shield arm fails, but it cannot intercept projectile hits.
#[test]
fn arm_at_one_eighth_hp_falls_back_to_the_weapon() {
    let mut w = new_game(data(), true);
    let shield = equip(&mut w, "shield_riot");
    let bat = equip(&mut w, "bat");
    let max = w.injuries().unwrap().part(ArmL).max_hp;
    w.injure(ArmL, max - max / 8 - 1).unwrap();
    assert_eq!(w.blocking_instance(), Some(shield));
    w.injure(ArmL, 1).unwrap();
    assert_eq!(w.blocking_instance(), Some(bat));
    assert_eq!(w.projectile_block_chance(Torso), 0);
    assert_eq!(guard(&mut w, Torso, false).report().unwrap().id, bat);
    w.set_shield_side(shield, Side::Right);
    assert_eq!(w.blocking_instance(), Some(shield));
    assert_eq!(w.projectile_block_chance(ArmL), 90);
    assert_eq!(w.projectile_block_chance(ArmR), 0);
}

/// Shield interception uses its own rolls and leaves the melee budget intact.
/// Check penetration on both sides of the ballistic shield's resistance.
#[test]
fn projectiles_spend_penetration_on_an_interception() {
    let mut w = new_game(data(), true);
    let id = equip(&mut w, "shield_ballistic");
    let profile = w.armor_profile(w.instance(id).unwrap().kind).unwrap();
    let resist = profile.resistance(Bullet, 0);
    assert_eq!(resist, 40);
    assert_eq!(profile.chip_resistance, 10);
    assert_eq!(profile.guard_chip_resistance, 15);
    assert_eq!(profile.resistance(Bullet, 1), 32);
    assert_eq!(w.projectile_block_chance(Torso), 80);
    assert_eq!(w.projectile_block_chance(LegL), 50);
    let before = save(&w);
    assert!(guard(&mut w, ArmL, true).report().is_none());
    assert_eq!(before, save(&w));
    let mut missed = false;
    let mut caught = false;
    for _ in 0..64 {
        let mut g = guard(&mut w, Torso, true);
        let mut shot = hit(Bullet, 100, 4);
        g.apply(&mut shot, 100);
        let mut piercing = hit(Bullet, 100, resist + 4);
        g.apply(&mut piercing, 100);
        if let Some(b) = g.report() {
            caught = true;
            assert!(b.intercepted);
            assert_eq!(b.prevented, resist - 4);
            assert_eq!(shot, hit(Bullet, 104 - resist, 0));
            assert_eq!(piercing, hit(Bullet, 100, 4));
        } else {
            missed = true;
            assert_eq!(shot, hit(Bullet, 100, 4));
        }
    }
    assert!(missed && caught);
    assert!(guard(&mut w, Torso, false).melee());
}

/// Flat martial reduction is a budget shared across physical components.
/// An unarmed survivor cannot divert acid or electricity through a worn shield.
#[test]
fn flat_bonus_and_elemental_defense_follow_what_is_in_hand() {
    for (shield, bat, acid, electric) in [
        ("shield_riot", false, 20, 20),
        ("shield_riot", true, 4, 4),
        ("shield_welded", true, 4, 20),
    ] {
        let mut w = new_game(data(), true);
        equip(&mut w, shield);
        if bat {
            equip(&mut w, "bat");
        }
        let mut b = Bonuses::default();
        b.block = 5;
        let mut units = [
            hit(Bash, 4, 0),
            hit(Cut, 21, 0),
            hit(Acid, 20, 0),
            hit(Electric, 20, 0),
        ];
        let mut g = w.incoming_guard(0, ArmL, &units, &b, false);
        for unit in &mut units {
            g.apply(unit, 100);
        }
        assert_eq!(units[0].amount, 0);
        assert_eq!(units[1].amount, if shield == "shield_riot" { 4 } else { 6 });
        assert_eq!(units[2].amount, acid);
        assert_eq!(units[3].amount, electric);
    }
}

/// A sleeping survivor cannot parry. The first attack after waking can be
/// blocked, and a martial extra block allows just one more in this turn.
#[test]
fn sleeping_and_shared_attempts_survive_turn_boundaries() {
    let mut w = new_game(data(), true);
    w.enable_needs().unwrap();
    equip(&mut w, "shield_wooden");
    w.needs.as_mut().unwrap().sleeping = true;
    assert!(!guard(&mut w, Torso, false).melee());
    w.needs.as_mut().unwrap().sleeping = false;
    assert!(guard(&mut w, Torso, false).melee());
    let mut bonuses = Bonuses::default();
    bonuses.blocks = 1;
    let units = [hit(Bash, 1, 0)];
    assert!(w.incoming_guard(99, Torso, &units, &bonuses, false).melee());
    assert!(!w.incoming_guard(99, Torso, &units, &bonuses, false).melee());
    assert!(w
        .incoming_guard(100, Torso, &units, &bonuses, false)
        .melee());
}

/// Forced wear changes this hit's resistance and never crosses to a spare.
/// Reload the last parry after the original physical copy has been destroyed.
#[test]
fn a_final_block_retains_identity_and_uses_fresh_damage() {
    let mut w = new_game(data(), true);
    w.set_weapon_wear(WeaponWear::Always);
    let id = equip(&mut w, "shield_riot");
    let item = w.instance(id).unwrap().kind;
    let spare = w.give_starting_item(item).unwrap();
    let profile = w.armor_profile(item).unwrap();
    assert_eq!(profile.guard_chip_resistance, 6);
    assert_eq!(profile.resistance(Bash, 0), 8);
    assert_eq!(profile.resistance(Bash, 1), 6);
    let mut first = guard(&mut w, Torso, false);
    let mut blow = hit(Bash, 200, 0);
    first.apply(&mut blow, 100);
    assert_eq!(w.armor_damage(id), Some(1));
    assert_eq!(
        blow.amount,
        (f32::from(200 - profile.resistance(Bash, 1)) * 0.22145529) as u16
    );
    w.set_armor_damage(id, profile.max_damage);
    w.advance_time(100).unwrap();
    let mut last = guard(&mut w, Torso, false);
    let mut final_blow = hit(Bash, 40, 1);
    last.apply(&mut final_blow, 100);
    assert_eq!(final_blow.amount, 8);
    assert_eq!(last.report().unwrap().id, id);
    assert!(w.instance(id).is_none());
    assert!(w.shield_instance().is_none());
    assert_eq!(w.armor_damage(spare), Some(0));
    let wear = w.combat_report().unwrap().armor_damage.last().unwrap();
    assert_eq!(wear.id, id);
    assert!(wear.destroyed);
    let saved = save(&w);
    let mut other = new_game(data(), true);
    other.set_weapon_wear(WeaponWear::Always);
    restore(&mut other, saved.clone()).unwrap();
    assert_eq!(saved, save(&other));
}

/// Resolve a real attack against a programmed monster. Reopening on a
/// blocked hit must preserve both the last report and the next damage roll.
#[test]
fn hostile_turns_restore_the_report_and_respect_the_block_budget() {
    let fresh = |enabled| {
        let mut w = new_game(data(), enabled);
        w.spawn_monster(Point { x: 0, y: 0 }, "mon_zombie").unwrap();
        w.spawn_monster(Point { x: 2, y: 0 }, "mon_zombie").unwrap();
        w
    };
    let mut w = fresh(true);
    let id = equip(&mut w, "shield_riot");
    let blocked = (0..40)
        .find_map(|_| {
            w.apply(Action::Wait);
            let log = w.combat_report()?;
            let i = log.attacks.iter().position(|a| a.block.is_some())?;
            let b = log.attacks[i].block.as_ref().unwrap();
            assert_eq!(b.id, id);
            assert_eq!(b.item, "shield_riot");
            assert!(log.attacks[i].damage.iter().any(|u| u.raw > 0));
            assert!(b.prevented > 0);
            Some(i)
        })
        .expect("zombie landed a blow");
    let saved = save(&w);
    let mut other = fresh(true);
    restore(&mut other, saved.clone()).unwrap();
    assert_eq!(save(&other), saved);
    for _ in 0..4 {
        w.apply(Action::Wait);
        other.apply(Action::Wait);
        assert_eq!(save(&w), save(&other));
    }
    for (field, value) in [
        ("id", json!(0)),
        ("item", json!("bat")),
        ("prevented", json!(65535)),
    ] {
        let mut forged = saved.clone();
        forged["combat"]["report"]["attacks"][blocked]["block"][field] = value;
        let mut recipient = fresh(true);
        let before = save(&recipient);
        assert!(restore(&mut recipient, forged).is_err(), "{field}");
        assert_eq!(save(&recipient), before);
    }
    let mut legacy = fresh(false);
    assert!(restore(&mut legacy, saved).is_err());
}

/// A manually changed defense fingerprint must fail even without a single
/// shield in the inventory. Older campaigns still read their own snapshot.
#[test]
fn inactive_campaigns_keep_their_original_equipment_rules() {
    let mut legacy = new_game(data(), false);
    equip(&mut legacy, "shield_wooden");
    let snapshot = save(&legacy);
    assert!(snapshot["arts"].get("blocking").is_none());
    assert!(!guard(&mut legacy, Torso, false).melee());
    restore(&mut new_game(data(), false), snapshot.clone()).unwrap();
    let mut current = new_game(data(), true);
    assert!(restore(&mut current, snapshot).is_err());
    let mut forged = save(&current);
    forged["arts"]["blocking"] = json!(forged["arts"]["blocking"].as_u64().unwrap() ^ 1);
    assert!(restore(&mut current, forged).is_err());
    assert!(current.enable_equipment_blocks().is_err());
}

/// A captured bullet spends penetration on the already chipped shield.
/// A bat can parry even the blow that breaks it, with no stale weapon left.
#[test]
fn block_damage_matches_the_loaded_bn_items() {
    let mut w = new_game(data(), true);
    let shield = equip(&mut w, "shield_riot");
    w.set_weapon_wear(WeaponWear::Always);
    let mut shot = hit(Bullet, 40, 2);
    let mut caught = (0..32)
        .find_map(|_| {
            let g = guard(&mut w, Torso, true);
            g.equipment.is_some().then_some(g)
        })
        .unwrap();
    caught.apply(&mut shot, 100);
    assert_eq!(shot, hit(Bullet, 36, 0));
    assert_eq!(w.armor_damage(shield), Some(1));

    let mut w = new_game(data(), true);
    w.survivor.as_mut().unwrap().melee = 0;
    let bat = equip(&mut w, "bat");
    w.set_weapon_wear(WeaponWear::Always);
    let max = w.weapon_condition(bat).unwrap().max_damage;
    for n in 0..=max {
        let mut parry = guard(&mut w, Torso, false);
        let mut strike = hit(Bash, 40, 0);
        parry.apply(&mut strike, 100);
        assert_eq!(strike.amount, 33);
        assert_eq!(parry.report().unwrap().id, bat);
        if n < max {
            assert_eq!(w.weapon_condition(bat).unwrap().damage, n + 1);
            w.advance_time(100).unwrap();
        }
    }
    assert_eq!(w.weapon_instance(), None);
    assert_eq!(w.blocking_instance(), None);
    assert!(w.last_weapon_wear().unwrap().destroyed);
}

/// A shield that breaks during a parry has no passive arm layer left.
/// Its final direct catch uses the last intact tier even on that arm.
#[test]
fn broken_shield_intercepts_its_own_arm_exactly_once() {
    let mut w = new_game(data(), true);
    let id = equip(&mut w, "shield_riot");
    let item = w.instance(id).unwrap().kind;
    let profile = w.armor_profile(item).unwrap();
    w.set_armor_damage(id, profile.max_damage);
    w.set_weapon_wear(WeaponWear::Always);
    let mut g = guard(&mut w, ArmL, false);
    let mut blow = hit(Bash, 42, 0);
    g.apply(&mut blow, 100);
    assert_eq!(blow.amount, 8);
    assert!(g.report().unwrap().intercepted);
    w.protect(ArmL, &mut blow, None, 100);
    assert_eq!(blow.amount, 8);
    assert!(w.shield_instance().is_none());
}

/// With a trained stance BN tries both legs before either arm. Lose one
/// HP per limb to check every tie, then break all four and try again.
#[test]
fn limb_blocks_favor_the_healthiest_eligible_part() {
    let mut w = trained_game(data(), true, 3, &["style_taekwondo"]);
    w.set_martial_style(Some("style_taekwondo")).unwrap();
    let buffs = w.current_bonuses();
    assert_eq!(buffs.block, 4);
    let mut units = [hit(Bash, 3, 0), hit(Stab, 51, 0)];
    let mut g = w.incoming_guard(0, Head, &units, &buffs, false);
    assert!(g.melee());
    assert_eq!(g.target(Head), LegL);
    for unit in &mut units {
        g.apply(unit, 100);
    }
    assert_eq!(units[0].amount, 0);
    // BN leaves 22.4153 stab damage before integer HP loss.
    assert_eq!(units[1].amount, 22);
    assert!(g.report().is_none());
    assert!(!guard(&mut w, Head, false).melee());
    for (injured, expected) in [(LegL, LegR), (LegR, ArmL), (ArmL, ArmR), (ArmR, LegL)] {
        w.injure(injured, 1).unwrap();
        w.advance_time(100).unwrap();
        assert_eq!(guard(&mut w, Head, false).target(Head), expected);
    }
    for part in [ArmL, ArmR, LegL, LegR] {
        w.injure(part, 200).unwrap();
    }
    w.advance_time(100).unwrap();
    let g = guard(&mut w, Torso, false);
    assert!(!g.melee());
    assert_eq!(g.target(Torso), Torso);
}

/// A forced unarmed fighter uses the limb score despite the held bat.
/// A strapped shield can catch the redirected blow without a parry wear roll.
#[test]
fn forced_unarmed_blocks_keep_the_weapon_and_shield_intact() {
    let mut w = trained_game(data(), true, 2, &["style_kicks"]);
    w.set_martial_style(Some("style_kicks")).unwrap();
    let bat = equip(&mut w, "bat");
    w.set_weapon_wear(WeaponWear::Always);
    let mut g = guard(&mut w, Head, false);
    assert_eq!(g.target(Head), ArmL);
    let mut bash = hit(Bash, 40, 0);
    g.apply(&mut bash, 100);
    assert_eq!(bash.amount, 20);
    assert!(g.report().is_none());
    assert_eq!(w.weapon_condition(bat).unwrap().damage, 0);
    let shield = equip(&mut w, "shield_riot");
    w.advance_time(100).unwrap();
    // The redirected left arm already lies under the shield.
    let g = guard(&mut w, Head, false);
    assert_eq!(g.target(Head), ArmL);
    assert!(g.report().is_none());
    w.injure(ArmL, 1).unwrap();
    w.advance_time(100).unwrap();
    let mut g = guard(&mut w, ArmL, false);
    assert_eq!(g.target(ArmL), ArmR);
    let mut acid = hit(Acid, 20, 0);
    let mut blow = hit(Cut, 40, 0);
    g.apply(&mut acid, 100);
    g.apply(&mut blow, 100);
    assert_eq!(acid.amount, 20);
    let resistance = w
        .armor_profile(w.instance(shield).unwrap().kind)
        .unwrap()
        .resistance(Cut, 0);
    assert_eq!(blow.amount, (40 - resistance) / 2);
    assert_eq!(g.report().unwrap().id, shield);
    assert_eq!(w.armor_damage(shield), Some(0));
    assert_eq!(w.weapon_condition(bat).unwrap().damage, 0);
}

/// Compare the default arm attempt with an upgraded save. A missing style
/// must never grant the trained score to an inexperienced survivor.
#[test]
fn untrained_arms_use_the_minimum_score_only_in_new_campaigns() {
    for enabled in [false, true] {
        let mut w = new_game(data(), enabled);
        let mut g = guard(&mut w, Torso, false);
        let mut blow = hit(Bash, 40, 0);
        g.apply(&mut blow, 100);
        assert_eq!(g.melee(), enabled);
        assert_eq!(g.target(Torso), if enabled { ArmL } else { Torso });
        assert_eq!(blow.amount, if enabled { 39 } else { 40 });
        let mut reopened = new_game(data(), enabled);
        restore(&mut reopened, save(&w)).unwrap();
        assert!(!guard(&mut reopened, Torso, false).melee());
    }
}

/// Break the best blocker, then make another attempt on the next turn.
/// The surviving weapon must take over without inheriting any shield wear.
#[test]
fn after_losing_a_shield_the_next_guard_uses_the_bat() {
    let mut w = new_game(data(), true);
    let shield = equip(&mut w, "shield_riot");
    let bat = equip(&mut w, "bat");
    w.set_weapon_wear(WeaponWear::Always);
    w.set_armor_damage(shield, 4);
    assert_eq!(guard(&mut w, Torso, false).report().unwrap().id, shield);
    assert!(w.shield_instance().is_none());
    assert_eq!(w.weapon_condition(bat).unwrap().damage, 0);
    assert!(!guard(&mut w, Torso, false).melee());
    w.advance_time(100).unwrap();
    assert_eq!(guard(&mut w, Torso, false).report().unwrap().id, bat);
    assert_eq!(w.weapon_condition(bat).unwrap().damage, 1);
}

/// Paired arm guards use a clothing layer. Every worn blocker outside
/// shields.json must protect both arms and leave both hands available.
#[test]
fn paired_arm_guards_keep_their_own_slot_and_coverage() {
    let guards: Vec<_> = data()
        .item_ids()
        .filter(|id| {
            let Some(item) = data().item_kind(id) else {
                return false;
            };
            data()
                .blocking_armor(item)
                .is_some_and(|(a, _)| !a.is_shield())
        })
        .collect();
    assert_eq!(guards.len(), 13);
    for name in guards {
        let mut w = new_game(data(), true);
        let id = equip(&mut w, name);
        let kind = w.instance(id).unwrap().kind;
        assert!(w.worn_armor_ids().any(|other| other == id), "{name}");
        assert_eq!(w.shield_instance(), None);
        assert_eq!(w.shield_side(), None);
        assert_eq!(w.blocking_instance(), Some(id), "{name}");
        let stats = w.armor_instance_stats(id).unwrap();
        for arm in [ArmL, ArmR] {
            assert!(stats.covers(arm), "{name}");
            assert_eq!(w.projectile_block_chance(arm), 0);
        }
        for side in [Side::Left, Side::Right] {
            assert_eq!(w.arm_encumbrance(side), u32::from(stats.encumbrance));
            assert_eq!(w.hand_encumbrance(side), 0);
        }
        let chances = (
            w.projectile_block_chance(Torso),
            w.projectile_block_chance(LegR),
        );
        assert_eq!(
            chances,
            if name == "2byarm_guard" {
                (52, 18)
            } else {
                (0, 0)
            }
        );
        let next = guard(&mut w, ArmL, false);
        let event = next.report().unwrap();
        assert_eq!(event.id, id);
        assert!(!event.intercepted, "{name}");
        assert_eq!(w.toggle_instance(id), Outcome::Removed(kind));
        assert_eq!(w.blocking_instance(), None);
    }
}

/// The last qualifying blocker beats a tie with the bat. An arm guard
/// needs just one usable arm, while a shield must stay on its working side.
#[test]
fn arm_guards_can_take_over_for_a_disabled_shield_arm() {
    let mut w = new_game(data(), true);
    let bat = equip(&mut w, "bat");
    equip(&mut w, "armguard_chitin");
    assert_eq!(w.blocking_instance(), Some(bat));
    let pair = equip(&mut w, "2byarm_guard");
    assert_eq!(w.blocking_instance(), Some(pair));
    let strapped = equip(&mut w, "shield_riot");
    assert_eq!(w.blocking_instance(), Some(strapped));
    let arm = w.injuries().unwrap().part(ArmL);
    w.injure(ArmL, arm.max_hp - arm.max_hp / 8).unwrap();
    assert_eq!(w.blocking_instance(), Some(pair));
    assert_eq!(w.projectile_block_chance(Torso), 52);
    assert_eq!(w.projectile_block_chance(ArmR), 0);
    w.set_weapon_wear(WeaponWear::Always);
    assert_eq!(guard(&mut w, Torso, false).report().unwrap().id, pair);
    assert_eq!(w.armor_damage(pair), Some(1));
    assert_eq!(w.armor_damage(strapped), Some(0));
    assert_eq!(w.weapon_condition(bat).unwrap().damage, 0);
    let arm = w.injuries().unwrap().part(ArmR);
    w.injure(ArmR, arm.max_hp - arm.max_hp / 8).unwrap();
    assert_eq!(w.blocking_instance(), Some(bat));
}

/// A hit on the last intact arm guard can still be reopened after that
/// physical item broke. The spare cannot be substituted in the report.
#[test]
fn the_last_arm_guard_block_and_spare_survive_a_checkpoint() {
    let fresh = || {
        let mut w = new_game(data(), true);
        w.set_weapon_wear(WeaponWear::Always);
        w.spawn_monster(Point { x: 0, y: 0 }, "mon_zombie").unwrap();
        w
    };
    let mut w = fresh();
    let id = equip(&mut w, "armguard_chitin");
    let kind = w.instance(id).unwrap().kind;
    let spare = w.give_starting_item(kind).unwrap();
    w.set_armor_damage(id, w.armor_profile(kind).unwrap().max_damage);
    let i = (0..40)
        .find_map(|_| {
            w.apply(Action::Wait);
            w.combat_report()?
                .attacks
                .iter()
                .position(|a| a.block.is_some())
        })
        .expect("zombie landed a blow");
    assert!(w.instance(id).is_none());
    assert_eq!(w.armor_damage(spare), Some(0));
    let mut snapshot = save(&w);
    let mut other = fresh();
    restore(&mut other, snapshot.clone()).unwrap();
    assert_eq!(save(&other), snapshot);
    snapshot["combat"]["report"]["attacks"][i]["block"]["id"] = json!(spare);
    assert!(restore(&mut fresh(), snapshot).is_err());
    w.apply(Action::Wait);
    other.apply(Action::Wait);
    assert_eq!(save(&w), save(&other));
}

/// What: a game opens again after the survivor parried the blow of a hostile
/// resident, also a critical one.
/// Why: the check of the save knew the blows of monsters alone, so such a game
/// could not be opened.
/// How: let an angry broker with a pipe strike at a survivor with a bat, and
/// open the save after every parry. Seed 2 shows both kinds in five turns. The
/// other seeds follow only if a new rule changes its rolls.
#[test]
fn a_parried_blow_of_a_resident_can_be_saved() {
    use crate::world::combat::line_of_fire::tests as street;
    let here = street::at(13, 10);
    let start = |seed| {
        let mut w = street::field(Some(crate::Wave::CURRENT), here, seed);
        w.enable_martial_arts(0, &[]).unwrap();
        w.enable_martial_techniques().unwrap();
        w.enable_martial_selection().unwrap();
        w.enable_equipment_blocks().unwrap();
        let broker = w
            .spawn_npc("NPC_homeless_broker", street::at(14, 10))
            .unwrap();
        w.anger(broker);
        equip(&mut w, "bat");
        w
    };
    let mut parried = std::collections::BTreeSet::new();
    'seeds: for seed in 2..30 {
        let mut w = start(seed);
        for _ in 0..20 {
            w.apply(Action::Wait);
            let blows = w.combat_report().map_or(&[][..], |log| &log.attacks);
            let blocks: Vec<_> = blows.iter().filter(|a| a.block.is_some()).collect();
            if blocks.is_empty() {
                continue;
            }
            parried.extend(blocks.iter().map(|a| format!("{:?}", a.result)));
            let saved = save(&w);
            let mut again = start(seed);
            restore(&mut again, saved.clone()).unwrap();
            assert_eq!(save(&again), saved);
            if parried.len() == 2 {
                break 'seeds;
            }
        }
    }
    assert_eq!(Vec::from_iter(parried), ["Critical", "Hit"]);
}
