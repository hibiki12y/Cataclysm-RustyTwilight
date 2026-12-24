//! Exercise the public import, time advancement and snapshot APIs. These
//! fixtures use the same turret, cartridge and target as the native captures.
use super::*;

const LIGHT: &str = "mon_turret_light";
const HULK: &str = "mon_zombie_hulk";

pub(super) fn start(s: &BnSave) -> World<'static> {
    let mut w = reloading(s);
    w.enable_senses(s.calendar()).unwrap();
    if !w.weapon_attacks_enabled() {
        w.enable_weapon_attacks().unwrap();
    }
    w.enable_monster_guns().unwrap();
    w.seed_combat(317);
    w
}

fn turret(friendly: bool, rounds: u32) -> Value {
    let mut raw = idle(LIGHT, json!([]));
    raw["player"]["worn"] = json!([]);
    raw["active_monsters"][0] = json!({"typeid":LIGHT,"pos_abs":[-5,-7,0],"hp":30,
        "friendly":if friendly {-1} else {0},"ammo":{"9mmfmj":rounds},
        "special_attacks":{"gun":{"enabled":true,"cooldown":0}}});
    raw
}

fn hulk(x: i32, hp: u16) -> Value {
    json!({"typeid":HULK,"pos_abs":[x,-7,0],"hp":hp,"effects":{"stunned":{
        "12":{"eff_type":"stunned","bp":"num_bp","intensity":1,"duration":60}}}})
}

fn actor<'a>(w: &'a World<'static>, kind: &str) -> &'a crt_core::Monster<'static> {
    w.monsters().iter().find(|m| m.kind.id() == kind).unwrap()
}

fn check_gun(w: &World<'static>, shots: u32, delay: u64, lock: u64, debt: u64) {
    let m = actor(w, LIGHT);
    let status = w.monster_gun_status(m);
    assert_eq!(status.len(), 1);
    let g = &status[0];
    assert_eq!(
        (g.shots, g.cooldown, g.aimed, m.move_debt_hundredths()),
        (shots, delay, lock, debt)
    );
    assert_eq!(g.ammo, (shots > 0).then_some("9mmfmj"));
}

/// Reopen at both pauses in a friendly burst and verify the actual damage,
/// bleeding, projectile paths and physical rounds left for shutdown.
#[test]
fn friendly_turret_resumes_aim_and_fires_four_separate_rounds() {
    let mut raw = turret(true, 90);
    raw["active_monsters"]
        .as_array_mut()
        .unwrap()
        .push(hulk(-3, 480));
    let s = outdoors(raw);
    let mut w = start(&s);
    check_gun(&w, 90, 0, 0, 0);
    w.advance_time(100).unwrap();
    check_gun(&w, 90, 100, 800, 10000);
    let mut resumed = resume_from(start(&s), &w);
    resumed.advance_time(100).unwrap();
    check_gun(&resumed, 90, 0, 700, 0);
    assert_eq!(actor(&resumed, HULK).hp, 480);
    let mut last = resume_from(start(&s), &resumed);
    last.advance_time(100).unwrap();
    check_gun(&last, 86, 100, 0, 5000);
    let victim = actor(&last, HULK);
    assert_eq!(victim.hp, 356);
    assert!(victim.bleeding > 0);
    assert_eq!(last.damage_taken(), 0);
    let log = &last.combat_report().unwrap().attacks;
    assert_eq!(log.len(), 4);
    for hit in log {
        assert_eq!(hit.source, AttackSource::Projectile);
        assert_eq!(hit.defender, Combatant::Monster(HULK.into()));
        assert_eq!(hit.damage[0].dealt, 31);
        let path = hit.trajectory.as_ref().unwrap();
        assert_eq!(path.aim, Some(victim.position));
        assert_eq!(path.landing, victim.position);
        assert_eq!(path.gun.as_ref().unwrap().ammo, "9mmfmj");
    }
    w.advance_time(200).unwrap();
    assert_eq!(state(&last), state(&w));
    resume_from(start(&s), &last);
}

/// The last bullet ends the burst. Empty guns no longer waste time and
/// make targeting sounds. Reloading a checkpoint must not refill the gun.
#[test]
fn hostile_last_round_is_spent_once_even_across_restore() {
    let s = outdoors(turret(false, 1));
    let mut w = start(&s);
    w.advance_time(200).unwrap();
    check_gun(&w, 1, 0, 700, 0);
    assert_eq!(w.damage_taken(), 0);
    w.advance_time(100).unwrap();
    check_gun(&w, 0, 100, 0, 5000);
    assert_eq!(w.damage_taken(), 31);
    assert_eq!(w.combat_report().unwrap().attacks.len(), 1);
    let mut restored = resume_from(start(&s), &w);
    restored.advance_time(100).unwrap();
    check_gun(&restored, 0, 0, 0, 0);
    restored.advance_time(1000).unwrap();
    check_gun(&restored, 0, 0, 0, 0);
    // The wound can still bleed. No new projectile reached the survivor.
    assert!(restored.combat_report().is_none());
    resume_from(start(&s), &restored);
}

/// During import preserve a hostile gunner's fractional unpaid moves and
/// live targeting effect. An expired negative row confers no head start.
#[test]
fn native_gun_balances_and_aim_expiry_survive_import() {
    for (duration, remaining) in [(8, 800), (-4, 0)] {
        let mut raw = turret(false, 1);
        let m = &mut raw["active_monsters"][0];
        m["moves"] = json!(-101);
        m["move_credit_remainder"] = json!(2500);
        m["effects"]["targeted"] = effect("targeted", 1);
        m["effects"]["targeted"]["12"]["duration"] = json!(duration);
        m["special_attacks"]["gun"]["cooldown"] = json!(1);
        let s = outdoors(raw);
        let w = start(&s);
        check_gun(&w, 1, 100, remaining, 10075);
        let mut w = resume_from(start(&s), &w);
        w.advance_time(100).unwrap();
        check_gun(&w, 1, 0, remaining.saturating_sub(100), 75);
        w.advance_time(100).unwrap();
        if duration > 0 {
            check_gun(&w, 0, 100, 0, 5075);
            assert_eq!(w.damage_taken(), 31);
        } else {
            check_gun(&w, 1, 100, 800, 10075);
            assert_eq!(w.damage_taken(), 0);
        }
        resume_from(start(&s), &w);
    }
}

/// The survivor must block friendly fire at any distance. A different
/// visible hostile on a clear line remains a valid target.
#[test]
fn protected_line_checks_the_adjacent_survivor_and_alternate_targets() {
    for x in [-6, -5] {
        let mut raw = turret(true, 90);
        raw["active_monsters"][0]["pos_abs"] = json!([x, -7, 0]);
        raw["active_monsters"]
            .as_array_mut()
            .unwrap()
            .push(hulk(-9, 480));
        let s = outdoors(raw.clone());
        let mut w = start(&s);
        w.advance_time(300).unwrap();
        check_gun(&w, 90, 0, 0, 0);
        assert_eq!(actor(&w, HULK).hp, 480);
        raw["active_monsters"]
            .as_array_mut()
            .unwrap()
            .push(hulk(-2, 480));
        let mut w = start(&outdoors(raw));
        w.advance_time(300).unwrap();
        check_gun(&w, 86, 100, 0, 5000);
        assert_eq!(w.damage_taken(), 0);
        assert_eq!(w.monsters().iter().filter(|m| m.hp == 480).count(), 1);
    }
}

/// Killing an earlier slot moves the turret's vector index. Stop firing
/// after that kill, leaving the other hostile and three rounds intact.
#[test]
fn removing_a_lower_slot_never_redirects_the_rest_of_a_burst() {
    let mut raw = turret(true, 4);
    let gun = raw["active_monsters"][0].clone();
    raw["active_monsters"] = json!([hulk(-4, 1), gun, hulk(-2, 480)]);
    let s = outdoors(raw);
    let mut w = start(&s);
    w.advance_time(300).unwrap();
    assert_eq!(w.monsters().len(), 2);
    check_gun(&w, 3, 100, 0, 5000);
    assert_eq!(actor(&w, HULK).hp, 480);
    assert_eq!(w.combat_report().unwrap().attacks.len(), 1);
    resume_from(start(&s), &w);
}

/// An imported disabled attack stays disabled. An old campaign with a
/// loaded, enabled gun must also stay quiet when the new opt-in is absent.
#[test]
fn disabled_guns_and_legacy_campaigns_hold_their_fire() {
    let mut raw = turret(false, 90);
    let s = outdoors(raw.clone());
    let mut legacy = reloading(&s);
    legacy.advance_time(500).unwrap();
    assert_eq!(legacy.damage_taken(), 0);
    assert!(legacy.monster_gun_status(&legacy.monsters()[0]).is_empty());
    raw["active_monsters"][0]["special_attacks"]["gun"]["enabled"] = json!(false);
    let s = outdoors(raw);
    let mut w = resume_from(start(&s), &start(&s));
    w.advance_time(500).unwrap();
    assert!(!w.monster_gun_status(&w.monsters()[0])[0].enabled);
    check_gun(&w, 90, 0, 0, 0);
    assert_eq!(w.damage_taken(), 0);
}

/// The same elapsed time can be earned from many short actions. Saving
/// between them must not bring the first shot forward by nearly a turn.
#[test]
fn splitting_time_cannot_buy_an_earlier_shot() {
    let s = outdoors(turret(false, 1));
    let mut small = start(&s);
    small.advance_time(1).unwrap();
    check_gun(&small, 1, 0, 0, 0);
    assert!(small.gun_aiming_at_survivor().is_none());
    let mut small = resume_from(start(&s), &small);
    small.advance_time(99).unwrap();
    check_gun(&small, 1, 100, 800, 10000);
    assert!(small.gun_aiming_at_survivor().is_some());
    for moves in [37, 91, 71] {
        small.advance_time(moves).unwrap();
    }
    check_gun(&small, 1, 0, 601, 0);
    let mut small = resume_from(start(&s), &small);
    small.advance_time(1).unwrap();
    check_gun(&small, 0, 100, 0, 5000);
    assert!(small.gun_aiming_at_survivor().is_none());
    let mut whole = start(&s);
    whole.advance_time(300).unwrap();
    assert_eq!(small.combat_report(), whole.combat_report());
    assert_eq!(small.damage_taken(), whole.damage_taken());
    resume_from(start(&s), &small);
}

/// Restore validation must reject the edited record itself and must not
/// partially replace actors, the combat log or any other state on failure.
fn refuse(s: &BnSave, edited: Value, reason: &str) {
    let mut w = start(s);
    let before = state(&w);
    let snap = serde_json::from_value(edited).unwrap();
    let error = w.restore_snapshot(&snap, |_| unreachable!()).unwrap_err();
    assert!(
        format!("{error:#}").contains(reason),
        "expected {reason}, got {error:#}"
    );
    assert_eq!(state(&w), before);
}

fn gun_timers(saved: &mut Value) -> &mut Value {
    let zones = saved["zones"].as_array_mut().unwrap();
    let zone = zones
        .iter_mut()
        .find(|z| !z["monsters"].as_array().unwrap().is_empty())
        .unwrap();
    &mut zone["monsters"][0]["timers"]
}

/// Check both sides of the timeout and debt limits at the end of the
/// first second. A fabricated clock cannot activate an unlisted weapon.
#[test]
fn restore_rejects_forged_gun_clocks_and_move_balances_atomically() {
    let s = outdoors(turret(false, 1));
    let mut w = start(&s);
    w.advance_time(100).unwrap();
    let original = state(&w);
    resume_from(start(&s), &w);
    for (field, value) in [
        ("ready_at", json!(201)),
        ("aimed_until", json!(901)),
        ("disabled", json!(true)),
    ] {
        let mut changed = original.clone();
        gun_timers(&mut changed)["guns"]["gun"][field] = value;
        refuse(&s, changed, "invalid saved monster gun clock");
    }
    let mut changed = original.clone();
    let guns = &mut gun_timers(&mut changed)["guns"];
    guns["other"] = guns["gun"].clone();
    refuse(&s, changed, "unknown saved monster gun");
    let mut changed = original.clone();
    gun_timers(&mut changed)["pet_push_debt"] = json!(20_001);
    refuse(&s, changed, "invalid saved monster move balance");
    let mut changed = original;
    changed["tactics"]["gun_rules"] = json!(0);
    refuse(&s, changed, "monster gun rules changed");
}

/// An imported cooldown and disabled state are part of the immutable
/// source. Removing the corresponding live entries must not enable fire.
#[test]
fn saved_gun_clocks_cannot_skip_a_native_delay_or_disabled_state() {
    for (enabled, cooldown) in [(false, 0), (true, 1)] {
        let mut raw = turret(false, 1);
        raw["active_monsters"][0]["special_attacks"]["gun"] = json!({
            "enabled":enabled, "cooldown":cooldown
        });
        let s = outdoors(raw);
        let w = start(&s);
        resume_from(start(&s), &w);
        let mut changed = state(&w);
        gun_timers(&mut changed)["guns"] = json!({});
        refuse(&s, changed, "missing saved monster gun clock");
    }
}

/// Keep a shot tied to its data, even when there is no ammunition left.
/// A valid item from a different weapon cannot stand in for the cartridge.
#[test]
fn restored_projectiles_require_the_original_weapon_ammunition_and_damage() {
    let s = outdoors(turret(false, 1));
    let mut w = start(&s);
    w.advance_time(300).unwrap();
    let original = state(&w);
    resume_from(start(&s), &w);
    for (pointer, value, reason) in [
        (
            "/trajectory/gun/ammo",
            json!("556"),
            "unknown projectile ammunition",
        ),
        (
            "/trajectory/gun/weapon",
            json!("m9"),
            "unknown projectile weapon",
        ),
        (
            "/trajectory/gun/attack",
            json!("other"),
            "unknown projectile weapon",
        ),
        (
            "/damage/0/kind",
            json!("acid"),
            "invalid firearm projectile",
        ),
        ("/result", json!("critical"), "invalid firearm projectile"),
    ] {
        let mut changed = original.clone();
        let attack = &mut changed["combat"]["report"]["attacks"][0];
        *attack.pointer_mut(pointer).unwrap() = value;
        refuse(&s, changed, reason);
    }
}

/// A feral guard uses a pistol immediately, without consuming unrelated
/// cargo. It has no reload menu through which to add ammunition.
#[test]
fn a_feral_guard_spends_only_its_actual_rounds_and_cannot_invent_more() {
    let mut raw = turret(false, 1);
    const GUARD: &str = "mon_feral_labsecurity_9mm";
    raw["active_monsters"][0] = json!({
        "typeid": GUARD, "pos_abs":[-5,-7,0], "hp":30, "ammo":{"9mm":2,"rock":3}
    });
    let s = outdoors(raw);
    let mut w = start(&s);
    let guard = actor(&w, GUARD);
    assert_eq!(w.monster_gun_status(guard)[0].shots, 2);
    w.advance_time(100).unwrap();
    let guard = actor(&w, GUARD);
    let guns = w.monster_gun_status(guard);
    assert_eq!(
        (guns[0].shots, guns[0].cooldown, guns[0].aimed),
        (1, 1000, 0)
    );
    assert_eq!(guard.move_debt_hundredths(), 5000);
    assert_eq!(w.combat_report().unwrap().attacks.len(), 1);
    assert!(w.robot_reload(East).is_none());
    let original = state(&w);
    resume_from(start(&s), &w);
    for forged in [
        json!({"9mm":3,"rock":3}),
        json!({"9mm":1}),
        json!({"9mmfmj":1,"rock":3}),
    ] {
        let mut changed = original.clone();
        gun_timers(&mut changed)["robot_ammo"] = forged;
        refuse(&s, changed, "invalid monster ammunition");
    }
}

/// The reload menu, next burst and shutdown all draw from the very same
/// rounds. No time spent on an empty gun is carried into the next load.
#[test]
fn reload_an_empty_gun_then_recover_only_the_unspent_cartridges() {
    let mut raw = turret(true, 0);
    raw["active_monsters"][0]["pos_abs"] = json!([-6, -7, 0]);
    raw["active_monsters"]
        .as_array_mut()
        .unwrap()
        .push(hulk(-4, 480));
    raw["player"]["worn"] = json!([{"typeid":"backpack"}]);
    raw["player"]["inv"] = json!([{"typeid":"9mmfmj","charges":10}]);
    let s = outdoors(raw);
    let mut w = start(&s);
    w.advance_time(500).unwrap();
    check_gun(&w, 0, 0, 0, 0);
    assert_eq!(w.reload_robot(East, "9mmfmj", "9mmfmj").unwrap().count, 10);
    assert_eq!(carried_rounds(&w, "9mmfmj"), 0);
    check_gun(&w, 10, 100, 800, 10000);
    let mut w = resume_from(start(&s), &w);
    w.advance_time(200).unwrap();
    check_gun(&w, 6, 100, 0, 5000);
    assert_eq!(w.robot_reload(East).unwrap().slots[0].loaded, 6);
    let at = actor(&w, LIGHT).position;
    let mut w = resume_from(start(&s), &w);
    assert_eq!(w.deactivate_robot(East).unwrap().ammo["9mmfmj"], 6);
    assert_eq!(units(&w, at, "9mmfmj"), 6);
    assert_eq!(on(&w, at, "bot_turret_light").len(), 1);
    assert_eq!(w.monsters().len(), 1);
    resume_from(start(&s), &w);
}

/// A two-round stack ends the first burst even with compatible ammunition
/// beside it. Reopen and check that the second burst uses the other stack.
#[test]
fn a_burst_never_switches_rounds_midway() {
    let mut raw = turret(true, 5);
    raw["active_monsters"][0]["ammo"]["9mm"] = json!(2);
    raw["active_monsters"]
        .as_array_mut()
        .unwrap()
        .push(hulk(-3, 480));
    let s = outdoors(raw);
    let mut w = start(&s);
    w.advance_time(300).unwrap();
    let first = &w.combat_report().unwrap().attacks;
    assert_eq!(first.len(), 2);
    for shot in first {
        assert_eq!(
            shot.trajectory.as_ref().unwrap().gun.as_ref().unwrap().ammo,
            "9mm"
        );
    }
    check_gun(&w, 5, 100, 0, 5000);
    let mut w = resume_from(start(&s), &w);
    w.advance_time(300).unwrap();
    check_gun(&w, 1, 100, 0, 10000);
    let second = &w.combat_report().unwrap().attacks;
    assert_eq!(second.len(), 4);
    for shot in second {
        assert_eq!(
            shot.trajectory.as_ref().unwrap().gun.as_ref().unwrap().ammo,
            "9mmfmj"
        );
    }
    resume_from(start(&s), &w);
}

/// Sight and a clear projectile path are separate conditions. The glass
/// wall transmits light. The open cardboard door admits the survivor.
/// With the cover rules a gunner asks for sight only, so it shoots through
/// the glass. A game of 0.209.0 does not.
#[test]
fn a_gunner_needs_both_sight_and_clearance() {
    let cases = [
        ("t_wall_glass", json!([]), true, false),
        (
            "t_grass",
            json!([[6, 5, "f_cardboard_door_o"]]),
            false,
            true,
        ),
        ("t_wall", json!([]), false, false),
        ("t_grass", json!([]), true, true),
    ];
    for ((tile, furniture, can_see, can_pass), older) in cases
        .iter()
        .flat_map(|row| [(row.clone(), false), (row.clone(), true)])
    {
        let s = robot_drops::crowd_save(
            turret(false, 1),
            json!([["t_grass", 66], tile, ["t_grass", 77]]),
            furniture,
            json!([]),
        );
        let s = if older { crate::before_cover(&s) } else { s };
        let mut w = start(&s);
        // Glass without cover values is nothing to a shot of the new rules.
        let fires = can_see && (can_pass || !older);
        let target = actor(&w, LIGHT).position;
        let between = w.player().neighbor(East).unwrap();
        assert_eq!(w.map().sees(w.player(), target), can_see);
        assert_eq!(w.map().standing_cost(between).is_some(), can_pass);
        w.advance_time(100).unwrap();
        assert_eq!(w.gun_aiming_at_survivor().is_some(), fires);
        let mut w = resume_from(start(&s), &w);
        w.advance_time(200).unwrap();
        if fires {
            check_gun(&w, 0, 100, 0, 5000);
            assert_eq!(w.damage_taken(), 31);
        } else {
            check_gun(&w, 1, 0, 0, 0);
            assert!(w.combat_report().is_none());
        }
    }
}

/// This turret keeps its targeting effect after firing. The next shot
/// still waits for the remaining 150 moves and never exceeds the timeout.
#[test]
fn an_extended_lock_still_waits_for_the_previous_shot_to_be_paid() {
    const MINI: &str = "mon_turret_mini";
    let mut raw = turret(false, 0);
    raw["active_monsters"][0] = json!({
        "typeid":MINI, "hp":20, "pos_abs":[-5,-7,0], "ammo":{"22_lr":3}
    });
    let s = outdoors(raw);
    let mut w = start(&s);
    let check = |w: &World<'static>, expected| {
        let m = actor(w, MINI);
        let guns = w.monster_gun_status(m);
        let g = &guns[0];
        assert_eq!(
            (g.shots, g.cooldown, g.aimed, m.move_debt_hundredths()),
            expected
        );
    };
    w.advance_time(100).unwrap();
    check(&w, (3, 100, 800, 0));
    w.advance_time(100).unwrap();
    check(&w, (2, 100, 800, 15000));
    let mut w = resume_from(start(&s), &w);
    w.advance_time(100).unwrap();
    check(&w, (2, 0, 700, 5000));
    w.advance_time(100).unwrap();
    check(&w, (1, 100, 800, 20000));
    resume_from(start(&s), &w);
}

/// A caller may load a fresh BN world for inspection without enabling
/// firing. Keep its original cooldown, lock and move debt through a save.
#[test]
fn inactive_rules_preserve_but_never_use_an_imported_clock() {
    let mut raw = turret(false, 1);
    let m = &mut raw["active_monsters"][0];
    m["moves"] = json!(-50);
    m["special_attacks"]["gun"]["cooldown"] = json!(1);
    m["effects"]["targeted"] = effect("targeted", 1);
    let s = outdoors(raw);
    let mut w = reloaded(&s, &reloading(&s));
    w.advance_time(300).unwrap();
    assert_eq!(w.damage_taken(), 0);
    assert!(w.combat_report().is_none());
    assert_eq!(w.robot_ammo(&w.monsters()[0])["9mmfmj"], 1);
    reloaded(&s, &w);
}

/// A changed firing cost in a mod alters no slot keys, item data or map.
/// Only a campaign using the firearm rules should bind this difference.
#[test]
fn changing_just_the_action_cost_invalidates_the_gun_rules_only() {
    let build = |name: &str, cost: u16| {
        let extra = json!([{"type":"MONSTER","id":"mon_test_guard","copy-from":LIGHT,
            "special_attacks":[{"type":"gun","cooldown":1,"gun_type":"ksub2000_turret_fake",
            "move_cost":cost, "ranges":[[0,16,"AUTO"]]}]}]);
        robot_drops::extended_catalog(name, extra)
    };
    let run = |data, enabled: bool, previous: Option<Value>| {
        robot_drops::with_catalog(data, || -> anyhow::Result<Value> {
            let mut raw = turret(false, 1);
            raw["active_monsters"][0]["typeid"] = json!("mon_test_guard");
            let s = outdoors(raw);
            let mut w = if enabled { start(&s) } else { reloading(&s) };
            if let Some(saved) = previous {
                w.restore_snapshot(&serde_json::from_value(saved)?, |_| unreachable!())?;
            }
            Ok(state(&w))
        })
    };
    let first = build("gun-first", 150);
    let second = build("gun-second", 175);
    let old = run(first, false, None).unwrap();
    assert_eq!(run(second, false, Some(old.clone())).unwrap(), old);
    let saved = run(first, true, None).unwrap();
    assert_eq!(run(first, true, Some(saved.clone())).unwrap(), saved);
    let error = run(second, true, Some(saved)).unwrap_err();
    assert!(
        format!("{error:#}").contains("monster gun rules changed"),
        "{error:#}"
    );
}

/// A gun robot that BN saved during its cooldown goes into a carrier at once.
/// The cooldown stands still inside, and the save after the release opens,
/// both with gun tactics and without them.
#[test]
fn an_imported_gun_cooldown_stands_still_in_a_carrier() {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
        let mods = crt_core::mods::ModIndex::discover(&root).unwrap();
        mods.resolve(&["DinoMod"])
            .unwrap()
            .load_for_mission()
            .unwrap()
    });
    CATALOG.with(|c| c.set(Some(data)));
    let mut raw = turret(true, 90);
    raw["active_monsters"][0]["special_attacks"]["gun"]["cooldown"] = json!(1);
    raw["active_monsters"][0]["pos_abs"] = json!([-6, -7, 0]);
    let s = outdoors(raw);
    for guns in [true, false] {
        let fresh = || {
            let mut w = if guns { start(&s) } else { reloading(&s) };
            w.enable_wave(crt_core::Wave::CURRENT).unwrap();
            let kind = data.item_kind("dino_carrier").unwrap();
            let carrier = w.give_starting_item(kind).unwrap();
            (w, carrier)
        };
        let (mut w, carrier) = fresh();
        let at = w.monsters()[0].position;
        let slot = w
            .item_uses()
            .into_iter()
            .find(|u| u.item == carrier)
            .unwrap()
            .slot;
        let report = w.use_item_at(carrier, slot, at).unwrap();
        assert_eq!(report.outcome, crt_core::CarrierOutcome::Caught);
        w.advance_time(50).unwrap();
        w.use_item_at(carrier, slot, at).unwrap();
        let saved = w.snapshot().unwrap();
        let mut back = fresh().0;
        back.restore_snapshot(&saved, |_| unreachable!()).unwrap();
        assert_eq!(back.monsters(), w.monsters());
        if guns {
            assert_eq!(
                back.monster_gun_status(&back.monsters()[0])[0].cooldown,
                100
            );
        }
    }
}
