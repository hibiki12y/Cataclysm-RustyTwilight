//! Thrown electronic tools and positive BN friendliness share one world
//! clock. Exercise the public throw, import, targeting and resume paths.
use super::*;

#[path = "bursts.rs"]
mod bursts;
#[path = "pulse_tools.rs"]
mod pulse_tools;
#[path = "salvage.rs"]
mod salvage;

const LIGHT: &str = "mon_turret_light";
const EMP: &str = "grenade_emp";
const SCRAMBLER: &str = "scrambler";

fn start(s: &BnSave) -> World<'static> {
    let mut w = gunfire::start(s);
    w.enable_robot_pulses(317).unwrap();
    w
}

fn scene(friendly: i32, items: &[&str]) -> Value {
    let mut raw = idle(LIGHT, carried(items));
    raw["active_monsters"][0] = json!({"typeid":LIGHT,"hp":15, "friendly":friendly,
        "pos_abs":[-6,-7,0],"ammo":{"9mmfmj":17}, "special_attacks":{"gun":{"enabled":false,"cooldown":0}}});
    raw
}

/// Pull the pin in the use menu, as BN needs before a throw.
fn pull_pin(w: &mut World<'static>, kind: &str) -> u64 {
    let id = ids(w, kind)[0];
    let slot = w.item_uses().iter().find(|it| it.item == id).unwrap().slot;
    w.use_item(id, slot).unwrap();
    id
}

/// A game of 0.209.0 has no pin to pull, and its throw starts the fuse.
fn throw_north(w: &mut World<'static>, kind: &str) -> u32 {
    let pins = w.in_wave(crt_core::gates::COMBAT_ARMED_BOMBS);
    let id = if pins {
        pull_pin(w, kind)
    } else {
        ids(w, kind)[0]
    };
    let target = w.player().neighbor(North).unwrap();
    let before = w.elapsed_moves();
    assert_eq!(w.apply(Action::Throw { id, target }), Outcome::Thrown);
    let lies = w.instance(id).map(|it| it.position);
    assert_eq!(lies, pins.then_some(Some(target)));
    let pending = &w.active_explosives()[0];
    assert_eq!(pending.position, target);
    assert_eq!(pending.detonate_at, before + if pins { 400 } else { 300 });
    assert_eq!(pending.stats.radius, 4);
    (pending.detonate_at - w.elapsed_moves()) as u32
}

/// The real tool link supplies the fuse. The EMP bomb has a shorter
/// pressure radius than its pulse and only the active form is instant.
#[test]
fn resolve_electronic_tool_transforms_without_changing_old_campaigns() {
    let s = outdoors(scene(0, &[]));
    let old = gunfire::start(&s);
    let w = start(&s);
    for (name, emp, scrambler, fuse, damage) in [
        (EMP, Some(4), None, 3, 0),
        (SCRAMBLER, None, Some(4), 3, 0),
        ("EMPbomb", Some(10), None, 10, 50),
        ("grenade_emp_act", Some(4), None, 0, 0),
    ] {
        let kind = data().item_kind(name).unwrap();
        let radii = w.pulse_radii(kind).unwrap();
        assert_eq!((radii.emp, radii.scrambler), (emp, scrambler));
        let stats = w.explosion_stats(kind).unwrap();
        assert_eq!((stats.fuse, stats.damage), (fuse, damage), "{name}");
        assert_eq!(old.explosion_stats(kind), None);
        assert_eq!(old.pulse_radii(kind), None);
    }
    let frag = data().item_kind("grenade").unwrap();
    assert_eq!(w.explosion_stats(frag), old.explosion_stats(frag));
    assert!(w.explosion_stats(frag).unwrap().fragment_damage > 0);
    assert!(w.pulse_radii(frag).is_none());
}

/// Import both a robot and a non-electronic temporary ally. Ownership
/// remains locked, and both timers expire even while a creature is stunned.
#[test]
fn positive_bn_friendliness_counts_world_time_and_never_grants_control() {
    let mut raw = scene(3, &[]);
    raw["active_monsters"][0]["moves"] = json!(-50);
    raw["active_monsters"].as_array_mut().unwrap().push(json!({
        "typeid":"mon_zombie","hp":40,"friendly":2,"pos_abs":[-9,-7,0],
        "effects":{"stunned":{"12":{"eff_type":"stunned","bp":"num_bp","intensity":1,"duration":60}}}
    }));
    let s = outdoors(raw);
    let mut w = start(&s);
    assert_eq!(w.monsters().len(), 2);
    assert_eq!(w.monsters()[0].move_debt_hundredths(), 5000);
    for m in w.monsters() {
        assert_eq!(m.attitude(w.player()), MonsterAttitude::Friend);
        assert!(!m.bn_friendly() && !m.bn_pet_effect());
    }
    assert!(w.robot_shutdown(East).is_none() && w.robot_reload(East).is_none());
    w.advance_time(199).unwrap();
    let mut copy = resume_from(start(&s), &w);
    assert_eq!(
        copy.temporary_friendship_moves(&copy.monsters()[1]),
        Some(1)
    );
    copy.advance_time(1).unwrap();
    assert_eq!(
        copy.monsters()[1].attitude(copy.player()),
        MonsterAttitude::Attack
    );
    assert_eq!(
        copy.temporary_friendship_moves(&copy.monsters()[0]),
        Some(100)
    );
    copy.advance_time(100).unwrap();
    w.advance_time(101).unwrap();
    assert_eq!(state(&copy), state(&w));
    assert_eq!(
        w.monsters()[0].attitude(w.player()),
        MonsterAttitude::Attack
    );
    assert_eq!(w.temporary_friendship_moves(&w.monsters()[0]), None);
    resume_from(start(&s), &w);
}

/// Split exactly at detonation and at expiry. A second grenade cannot
/// revoke a longer imported truce or rewrite the permanent owner's flag.
#[test]
fn scrambler_preserves_permanent_and_longer_alliances_across_a_save() {
    for friendly in [0, -1, 300] {
        let s = outdoors(scene(friendly, &[SCRAMBLER]));
        let mut w = start(&s);
        let left = throw_north(&mut w, SCRAMBLER);
        w.advance_time(left - 1).unwrap();
        let mut resumed = resume_from(start(&s), &w);
        let m = &resumed.monsters()[0];
        assert_eq!(
            m.attitude(resumed.player()) == MonsterAttitude::Friend,
            friendly != 0
        );
        resumed.advance_time(1).unwrap();
        assert!(resumed.active_explosives().is_empty());
        let m = &resumed.monsters()[0];
        assert_eq!(m.hp, 15);
        assert_eq!(m.bn_friendly(), friendly < 0);
        assert_eq!(m.attitude(resumed.player()), MonsterAttitude::Friend);
        assert_eq!(resumed.robot_shutdown(East).is_some(), friendly < 0);
        assert_eq!(resumed.robot_reload(East).is_some(), friendly < 0);
        let duration = resumed.temporary_friendship_moves(m);
        match friendly {
            -1 => assert!(duration.is_none()),
            300 => assert_eq!(duration, Some(29600)),
            _ => {
                let n = duration.unwrap();
                assert!((500..=5000).contains(&n) && n % 100 == 0);
                let mut end = resume_from(start(&s), &resumed);
                end.advance_time(n as u32 - 1).unwrap();
                assert_eq!(end.temporary_friendship_moves(&end.monsters()[0]), Some(1));
                end.advance_time(1).unwrap();
                assert_eq!(
                    end.monsters()[0].attitude(end.player()),
                    MonsterAttitude::Attack
                );
                resume_from(start(&s), &end);
            }
        }
        w.advance_time(1).unwrap();
        assert_eq!(state(&w), state(&resumed));
        resume_from(start(&s), &w);
    }
}

/// Check an actual EMP conversion. A damaged robot returns with the
/// remaining rounds and no kill, corpse, time charge or extra copy.
#[test]
fn emp_recovers_the_damaged_chassis_and_current_ammo() {
    let s = outdoors(scene(0, &[EMP]));
    let mut w = start(&s);
    let at = w.monsters()[0].position;
    w.seed_combat(2);
    let left = throw_north(&mut w, EMP);
    let mut resumed = resume_from(start(&s), &w);
    resumed.advance_time(left).unwrap();
    let bots = on(&resumed, at, "bot_turret_light");
    assert_eq!(bots.len(), 1);
    assert_eq!(resumed.robot_item(bots[0]).unwrap().damage, 2001);
    assert_eq!(units(&resumed, at, "9mmfmj"), 17);
    assert_eq!(resumed.kills(), 0);
    assert_eq!(resumed.corpses().count(), 0);
    assert!(resumed.monsters().is_empty());
    assert_eq!(resumed.elapsed_moves(), 400);
    w.advance_time(left).unwrap();
    assert_eq!(state(&w), state(&resumed));
    let mut after = resume_from(start(&s), &resumed);
    after.advance_time(100).unwrap();
    assert_eq!(units(&after, at, "9mmfmj"), 17);
}

/// When the EMP destroys the turret, it uses combat and death handling
/// once. A second electronic target must not be skipped after removal.
#[test]
fn destroyed_turret_does_not_protect_a_larger_robot_or_harm_a_zombie() {
    let mut raw = scene(0, &[EMP]);
    for (kind, hp, x) in [("mon_haulerbot", 120, -8), ("mon_zombie_hulk", 480, -9)] {
        raw["active_monsters"].as_array_mut().unwrap().push(json!({
            "typeid":kind,"hp":hp,"pos_abs":[x,-7,0],
            "effects":{"stunned":{"12":{"eff_type":"stunned","bp":"num_bp","intensity":1,"duration":60}}}
        }));
    }
    let s = outdoors(raw);
    let mut w = start(&s);
    w.seed_combat(1);
    let left = throw_north(&mut w, EMP);
    w.advance_time(left).unwrap();
    assert_eq!(w.kills(), 1);
    assert!(ids(&w, "bot_turret_light").is_empty());
    assert_eq!(w.monsters().len(), 2);
    let log = &w.combat_report().unwrap().attacks;
    assert_eq!(log.len(), 2);
    let hp = w.monsters()[0].hp;
    assert!((20..=110).contains(&hp));
    assert_eq!(log[1].damage[0].dealt, 120 - hp);
    assert_eq!(log[1].damage[0].kind, crt_core::DamageType::Electric);
    assert_eq!(w.monsters()[1].hp, 480);
    resume_from(start(&s), &w);
}

/// Drain exposed integral tools in a physical stack and the survivor's
/// reserve. A loose cell, a carried tool and a tool behind a wall survive.
#[test]
fn emp_drains_only_exposed_power_sources_once() {
    let mut raw = scene(0, &[EMP, "smart_phone"]);
    raw["active_monsters"] = json!([]);
    raw["player"]["inv"][1]["charges"] = json!(87);
    raw["player"]["my_bionics"] = json!([{"id":"bio_power_storage"}]);
    raw["player"]["power_level"] = json!("100 kJ");
    raw["player"]["max_power_level"] = json!("100 kJ");
    // Submap (5,4) is the detonation point. The wall is (6,4).
    let s = robot_drops::crowd_save(
        raw,
        json!([["t_dirt", 54], "t_wall", ["t_dirt", 89]]),
        json!([]),
        json!([]),
    );
    let powered = || {
        let mut world = start(&s);
        let target = world.player().neighbor(North).unwrap();
        let hidden = target.neighbor(East).unwrap().neighbor(East).unwrap();
        world.place_item_by_id(target, "smart_phone", 2).unwrap();
        world.place_item_by_id(hidden, "smart_phone", 1).unwrap();
        world
            .place_item_by_id(target, "light_battery_cell", 1)
            .unwrap();
        let cell = on(&world, target, "light_battery_cell")[0];
        world.set_initial_charge(cell, 25).unwrap();
        world
    };
    let mut w = powered();
    let phones = ids(&w, "smart_phone");
    assert_eq!(phones.len(), 4);
    let cell = ids(&w, "light_battery_cell")[0];
    let levels = |w: &World| {
        phones
            .iter()
            .map(|&id| w.tool_charges(id).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(levels(&w), [87, 160, 160, 160]);
    let left = throw_north(&mut w, EMP);
    w.advance_time(left - 1).unwrap();
    assert_eq!(w.bionic_power_j(), 100_000);
    let mut after = resume_from(powered(), &w);
    after.advance_time(1).unwrap();
    assert_eq!(levels(&after), [87, 0, 0, 160]);
    assert_eq!(after.battery(cell).unwrap().charges, 25);
    assert!(after.bionic_power_j() <= 66_000);
    assert!(after.pulse_drained(), "the log tells the loss");
    let power = after.bionic_power_j();
    let mut copy = resume_from(powered(), &after);
    copy.advance_time(200).unwrap();
    assert_eq!(copy.bionic_power_j(), power);
}

fn reject(s: &BnSave, saved: Value, reason: &str) {
    let mut fresh = start(s);
    let before = state(&fresh);
    let snapshot = serde_json::from_value(saved).unwrap();
    let err = fresh
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap_err();
    assert!(format!("{err:#}").contains(reason), "{err:#}");
    assert_eq!(state(&fresh), before);
}

/// A living ally cannot outlive a forged expiry or elevate its
/// control by downgrading the import marker.
#[test]
fn invalid_friendship_and_rule_edits_are_rejected_atomically() {
    let s = outdoors(scene(300, &[]));
    let mut w = start(&s);
    w.advance_time(100).unwrap();
    let original = state(&w);
    resume_from(start(&s), &w);
    for (field, reason) in [
        ("friendly_until", "invalid temporary allegiance"),
        ("pulse_rules", "robot pulse rules changed"),
    ] {
        let mut saved = original.clone();
        let mut edits = 0;
        visit(&mut saved, field, &mut |obj| {
            obj.insert(field.into(), json!(u64::MAX));
            edits += 1;
        });
        assert_eq!(edits, 1);
        reject(&s, saved, reason);
    }
    let mut old = serde_json::to_value(&s).unwrap();
    rewind(&mut old, "0.202.0");
    let old: BnSave = serde_json::from_value(old).unwrap();
    assert!(old.validate().is_err());
}

/// Changing sides removes the old firing solution. The turret must pay
/// the full cost of aiming again before it can fire on the survivor.
#[test]
fn losing_temporary_friendship_clears_the_old_firing_solution() {
    let mut raw = scene(2, &[]);
    raw["active_monsters"][0]["special_attacks"]["gun"]["enabled"] = json!(true);
    raw["active_monsters"].as_array_mut().unwrap().push(json!({
        "typeid":"mon_zombie_hulk","hp":480,"pos_abs":[-4,-7,0],
        "effects":{"stunned":{"12":{"eff_type":"stunned","bp":"num_bp","intensity":1,"duration":60}}}
    }));
    let s = outdoors(raw);
    let mut w = start(&s);
    w.advance_time(100).unwrap();
    let m = &w.monsters()[0];
    assert_eq!(m.move_debt_hundredths(), 10000);
    assert_eq!(w.monster_gun_status(m)[0].aimed, 800);
    let mut w = resume_from(start(&s), &w);
    w.advance_time(100).unwrap();
    let m = &w.monsters()[0];
    assert_eq!(w.monster_gun_status(m)[0].aimed, 0);
    assert_eq!(w.monster_gun_status(m)[0].shots, 17);
    w.advance_time(100).unwrap();
    let m = &w.monsters()[0];
    assert_eq!(w.monster_gun_status(m)[0].aimed, 800);
    assert_eq!(w.monster_gun_status(m)[0].shots, 17);
    assert!(w.gun_aiming_at_survivor().is_some());
    resume_from(start(&s), &w);
}

/// The BN drone takes one step toward the zombie two squares away.
/// Check both the cutting blade and bash damage after a save mid-charge.
#[test]
fn temporary_drone_engages_a_visible_enemy_without_a_survivor_kill() {
    let mut raw = scene(0, &[]);
    raw["active_monsters"] = json!([
        {"typeid":"mon_manhack","hp":10,"friendly":60,"pos_abs":[-6,-7,0]},
        {"typeid":"mon_zombie","hp":80,"pos_abs":[-4,-7,0],
         "effects":{"stunned":{"12":{"eff_type":"stunned","bp":"num_bp","intensity":1,"duration":60}}}}
    ]);
    let s = outdoors(raw);
    let mut w = start(&s);
    let origin = w.monsters()[0].position;
    assert_eq!(w.native_animal_following(&w.monsters()[0]), None);
    w.advance_time(100).unwrap();
    let after = w.monsters()[0].position;
    assert_eq!(after.x, origin.x + 1);
    assert!(after.y.abs_diff(origin.y) <= 1);
    let mut copy = resume_from(start(&s), &w);
    copy.advance_time(100).unwrap();
    let report = &copy.combat_report().unwrap().attacks;
    assert!(!report.is_empty());
    assert!(report
        .iter()
        .all(|a| a.attacker == Combatant::Monster("mon_manhack".into())
            && a.defender == Combatant::Monster("mon_zombie".into())
            && a.source == AttackSource::Melee));
    for kind in [crt_core::DamageType::Cut, crt_core::DamageType::Bash] {
        assert!(report
            .iter()
            .flat_map(|a| &a.damage)
            .any(|d| d.kind == kind && d.dealt > 0));
    }
    assert!(copy.monsters()[1].hp < 80);
    w.advance_time(100).unwrap();
    assert_eq!(state(&w), state(&copy));
    copy.advance_time(1000).unwrap();
    assert_eq!(copy.monsters().len(), 1);
    // With nothing left to fight, the drone stumbles as every idle monster of BN does.
    assert_eq!(
        copy.monsters()[0].position,
        Point {
            x: after.x + 1,
            ..after
        }
    );
    assert_eq!(
        copy.temporary_friendship_moves(&copy.monsters()[0]),
        Some(4800)
    );
    assert_eq!(copy.kills(), 0);
    assert_eq!(copy.damage_taken(), 0);
    resume_from(start(&s), &copy);
}

/// No target means no order to follow the survivor. A blind ally must
/// not chase a zombie two squares away even in full daylight.
#[test]
fn temporary_drone_cannot_see_through_blindness_or_be_ordered_to_follow() {
    for blind in [true, false] {
        let mut raw = scene(20, &[]);
        raw["active_monsters"] = json!([{
            "typeid":"mon_manhack", "hp":10, "friendly":20,"pos_abs":[-6,-7,0]
        }]);
        if blind {
            raw["active_monsters"][0]["effects"] = json!({"blind":{
                "12":{"eff_type":"blind","bp":"num_bp","duration":60,"intensity":1}}});
            raw["active_monsters"].as_array_mut().unwrap().push(json!({
                "typeid":"mon_zombie","hp":80,"pos_abs":[-4,-7,0],
                "effects":{"stunned":{"12":{"eff_type":"stunned","bp":"num_bp","intensity":1,"duration":60}}}
            }));
        }
        let s = outdoors(raw);
        let mut w = start(&s);
        let at = w.monsters()[0].position;
        assert!(w.robot_shutdown(East).is_none());
        for _ in 0..3 {
            assert_eq!(w.apply(Action::Step(West)), Outcome::Moved);
        }
        w.advance_time(100).unwrap();
        assert_eq!(w.monsters()[0].position, at);
        assert!(w.combat_report().is_none());
        resume_from(start(&s), &w);
    }
}

/// Park a turret while its allegiance is still active. An intermediate
/// save on the other floor must neither freeze nor refresh its clock.
#[test]
fn time_on_another_floor_expires_the_imported_alliance() {
    use crt_core::overmap::Vertical::{Down, Up};
    let files = stairs::column(LIGHT, "t_stairs_down", "t_stairs_up");
    files.write("test.sav", scene(8, &[]));
    let s = files.load().unwrap();
    drop(files);
    let prepare = || {
        let mut w = reloading(&s);
        w.enable_robot_pulses(317).unwrap();
        w
    };
    for away in [0, 900] {
        let mut w = prepare();
        w.travel_native(Down).unwrap();
        assert!(w.monsters().is_empty());
        assert!(w.elapsed_moves() < 800);
        if away != 0 {
            w.advance_time(away).unwrap();
        }
        let mut copy = resume_from(prepare(), &w);
        copy.travel_native(Up).unwrap();
        let actor = &copy.monsters()[0];
        assert_eq!(
            copy.temporary_friendship_moves(actor),
            800_u64.checked_sub(copy.elapsed_moves()).filter(|&n| n > 0)
        );
        assert_eq!(
            actor.attitude(copy.player()) == MonsterAttitude::Friend,
            away == 0
        );
        assert!(!actor.bn_friendly());
        resume_from(prepare(), &copy);
    }
}

/// A pulse draws from the campaign seed without advancing the throw
/// stream. Pin two independent durations and resume before detonation.
#[test]
fn pulse_stream_does_not_advance_the_ballistic_stream() {
    let s = outdoors(scene(0, &[SCRAMBLER]));
    for (seed, duration) in [(2, 3300), (317, 1900)] {
        let mut w = gunfire::start(&s);
        w.enable_robot_pulses(seed).unwrap();
        let left = throw_north(&mut w, SCRAMBLER);
        w.advance_time(left - 1).unwrap();
        let before = state(&w);
        let mut resumed = resume_from(start(&s), &w);
        resumed.advance_time(1).unwrap();
        let after = state(&resumed);
        assert!(before["ranged"]["rolls"].is_number());
        assert_eq!(before["ranged"]["rolls"], after["ranged"]["rolls"]);
        assert_ne!(
            before["ranged"]["pulses"]["rolls"],
            after["ranged"]["pulses"]["rolls"]
        );
        assert_eq!(
            resumed.temporary_friendship_moves(&resumed.monsters()[0]),
            Some(duration)
        );
    }
}

/// Even on an electronic ally the imported deadline is a lower bound.
/// Try removing it and shortening it to an otherwise legal pulse length.
#[test]
fn cannot_replace_a_long_truce_with_a_short_one() {
    let s = outdoors(scene(300, &[]));
    let mut w = start(&s);
    w.advance_time(200).unwrap();
    let original = state(&w);
    for until in [None, Some(300), Some(2000)] {
        let mut saved = original.clone();
        let mut edits = 0;
        visit(&mut saved, "friendly_until", &mut |obj| {
            assert_eq!(obj.remove("friendly_until").unwrap(), 30000);
            if let Some(n) = until {
                obj.insert("friendly_until".into(), json!(n));
            }
            edits += 1;
        });
        assert_eq!(edits, 1);
        reject(&s, saved, "temporary allegiance");
    }
    resume_from(start(&s), &w);
}

/// A stale pet marker on a temporary BN ally must not unlock either
/// manipulation menu, even after the original countdown expires.
#[test]
fn stray_pet_effect_never_turns_a_temporary_truce_into_ownership() {
    let mut raw = scene(2, &[]);
    raw["active_monsters"][0]["effects"] = json!({"pet":effect("pet",1)});
    let s = outdoors(raw);
    let mut w = start(&s);
    for _ in 0..2 {
        assert!(!w.monsters()[0].bn_pet_effect());
        assert!(w.robot_shutdown(East).is_none());
        assert!(w.robot_reload(East).is_none());
        let mut copy = resume_from(start(&s), &w);
        copy.advance_time(200).unwrap();
        w = copy;
    }
}
