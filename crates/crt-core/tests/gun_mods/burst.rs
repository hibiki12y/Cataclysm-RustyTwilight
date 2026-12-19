//! Native mode keys and reference shots use the checked-out BN definitions.
use super::*;

fn selectable(rounds: u16, level: u8) -> World<'static> {
    let raw = native(
        "ar15",
        json!([{"typeid":"dias"},
        {"typeid":"stanag30","contents":{"items":[{"typeid":"223","charges":rounds}]}}]),
    );
    let mut record: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
    record["player"]["weapon"]["item_vars"] = json!({"item::mode":"AUTO"});
    record["player"]["skills"] = json!({"rifle":level});
    let save = BnSave::parse(&format!("# version 30\n{record}"), data()).unwrap();
    let mut w = fresh();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w.import_bn_save(&save).unwrap();
    if w.training().is_none() {
        w.enable_training(save.profile()).unwrap();
    }
    w
}

/// Count the same 1,986 pairs as the native compatibility probe, including
/// parts that change DEFAULT and guns which never fire just one round.
#[test]
fn burst_fire_catalog_matches_native_modes_and_attachments() {
    let d = data();
    let guns: Vec<_> = d
        .item_ids()
        .map(kind)
        .filter(|&g| d.gun_stats(g).is_some())
        .collect();
    let multi: Vec<_> = guns
        .iter()
        .map(|&g| &d.gun_stats(g).unwrap().modes)
        .filter(|m| m.values().any(|&n| n > 1))
        .collect();
    assert_eq!(multi.len(), 94);
    assert_eq!(multi.iter().filter(|m| m["DEFAULT"] > 1).count(), 13);
    assert_eq!(d.gun_stats(kind("m249")).unwrap().modes["DEFAULT"], 4);
    for (part, count) in [
        ("dias", 1),
        ("llink", 1),
        ("glockswitch", 6),
        ("autofire", 51),
        ("universal_autolink", 51),
        ("universal_auto_conversion_kit", 51),
    ] {
        let part_kind = kind(part);
        assert!(d.gun_mod_stats(part_kind).unwrap().adds_firing_modes());
        assert_eq!(
            guns.iter()
                .filter(|&&gun| d.burst_configured_gun(gun, &[part_kind]).is_ok())
                .count(),
            count,
            "{part}"
        );
    }
    let full = d
        .burst_configured_gun(kind("ar15"), &[kind("llink")])
        .unwrap();
    assert_eq!(
        serde_json::to_value(&full.modes).unwrap(),
        json!({"DEFAULT":6})
    );
    let mut w = equipped("ar15", &["llink"]);
    w.prepare_advanced_gun_mods().unwrap();
    assert_eq!(
        w.gun_mod_cost(2, false),
        Err(Outcome::GunModBlocked(GunModError::Unsupported))
    );
    w.prepare_burst_fire().unwrap();
    assert_eq!(
        w.gun_mod_cost(2, false),
        Err(Outcome::GunModBlocked(GunModError::SkillRequired))
    );
}

/// Compare native four-shot triggers at three skill levels. A short magazine
/// keeps the burst penalty and pays once, with zero added recoil if emptied.
#[test]
fn burst_fire_clamps_ammo_but_keeps_the_selected_penalty() {
    let target = Point { x: 12, y: 0 };
    for (skill, penalty, time) in [(0, 502, 75), (4, 251, 51), (10, 143, 15)] {
        for (rounds, fired, remaining) in [(1, 1, 0), (3, 3, 0), (7, 4, 3)] {
            let mut w = selectable(rounds, skill);
            let id = w.weapon_instance().unwrap();
            assert_eq!(w.fire_mode(id), Some("AUTO"));
            for _ in 0..50 {
                if w.shot_preview(target).unwrap().aim_cost == 0 {
                    break;
                }
                assert_eq!(w.apply(Aim(target)), Outcome::Aimed);
            }
            let before = w.recoil();
            let preview = w.shot_preview(target).unwrap();
            assert_eq!(
                (preview.shots, preview.burst_penalty, preview.move_cost),
                (fired, penalty, time)
            );
            let elapsed = w.elapsed_moves() + u64::from(w.elapsed_cost(time));
            assert_eq!(w.apply(Shoot(target)), Outcome::Fired);
            assert_eq!(w.elapsed_moves(), elapsed);
            assert_eq!(w.wielded_ranged().unwrap().rounds, remaining);
            assert_eq!(w.recoil(), before + if remaining == 0 { 0 } else { 750 });
            let report = w.ranged_report().unwrap().burst.as_ref().unwrap();
            assert_eq!(
                (
                    report.weapon,
                    report.mode.as_str(),
                    report.requested,
                    report.fired,
                    report.hits,
                    report.penalty
                ),
                (id, "AUTO", 4, fired, 0, penalty)
            );
            if remaining == 0 {
                assert_eq!(w.apply(Shoot(target)), Outcome::NoAmmo);
                assert_eq!(w.elapsed_moves(), elapsed);
                assert_eq!(w.recoil(), before);
            }
        }
    }
}

/// Keep mode on the gun through a drop and a restart. Removing the exact
/// attachment which supplied AUTO must leave a usable single shot.
#[test]
fn burst_fire_follows_the_instance_and_resets_on_removal() {
    let mut w = equipped("ar15", &["stanag30", "223", "dias"]);
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    let mut resumed = w.clone();
    assert!(w.cycle_fire_mode().is_err());
    assert_eq!(w.apply(Reload), Outcome::Reloaded);
    assert_eq!(
        w.apply(InstallGunMod(4)),
        Outcome::GunModInstalled(kind("dias"))
    );
    let target = Point { x: 7, y: 0 };
    assert_eq!(w.apply(Aim(target)), Outcome::Aimed);
    let before = (
        w.elapsed_moves(),
        w.recoil(),
        w.aim_target(),
        w.wielded_ranged(),
    );
    w.cycle_fire_mode().unwrap();
    assert_eq!(
        (
            w.elapsed_moves(),
            w.recoil(),
            w.aim_target(),
            w.wielded_ranged()
        ),
        before
    );
    assert_eq!(w.fire_mode(1), Some("AUTO"));
    assert_eq!(
        w.apply(Drop {
            id: 1,
            count: 1,
            position: w.player()
        }),
        Outcome::Dropped(kind("ar15"))
    );
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(resumed.fire_mode(1), Some("AUTO"));
    assert_eq!(resumed.apply(Pickup(1)), Outcome::PickedUp(kind("ar15")));
    assert_eq!(
        resumed.apply(ToggleInstance(1)),
        Outcome::Wielded(kind("ar15"))
    );
    assert_eq!(resumed.shot_preview(target).unwrap().shots, 4);
    assert_eq!(
        resumed.apply(RemoveGunMod(4)),
        Outcome::GunModRemoved(kind("dias"))
    );
    assert_eq!(resumed.fire_mode(1), Some("DEFAULT"));
    assert_eq!(resumed.shot_preview(target).unwrap().shots, 1);
    assert_eq!(resumed.wielded_ranged(), before.3);
}

/// Restore the last trigger after switching back to single-shot, then
/// reject forged live modes and impossible reports without changing the world.
#[test]
fn burst_fire_validates_loaded_modes_and_last_trigger_independently() {
    let mut w = selectable(7, 4);
    let mut resumed = w.clone();
    assert_eq!(w.apply(Shoot(Point { x: 4, y: 0 })), Outcome::Fired);
    w.cycle_fire_mode().unwrap();
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(resumed.ranged_report(), w.ranged_report());
    for (field, bad) in [
        ("mode", json!("BURST")),
        ("requested", json!(5)),
        ("hits", json!(5)),
        ("fired", json!(0)),
        ("fired", json!(3)),
        ("penalty", json!(u32::MAX)),
        ("weapon", json!(0)),
        ("fire_mode", json!("BAD")),
    ] {
        let mut altered = saved.clone();
        if field == "fire_mode" {
            let gun = w.weapon_instance().unwrap();
            let row = altered["inventory"]["carried"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|it| it["object"]["id"] == gun)
                .unwrap();
            row[field] = bad;
        } else {
            altered["ranged"]["report"]["burst"][field] = bad;
        }
        assert!(
            resumed
                .restore_snapshot(
                    &serde_json::from_value(altered).unwrap(),
                    |_| unreachable!()
                )
                .is_err(),
            "{field}"
        );
        assert_eq!(
            serde_json::to_value(resumed.snapshot().unwrap()).unwrap(),
            saved
        );
    }
}

/// Compare the C++ cycle through three ballistic modes. Preserve a saved
/// legacy id, and fall back to DEFAULT when a missing part owns the mode.
#[test]
fn burst_fire_cycles_case_sensitive_keys_and_imports_legacy_modes() {
    let mut w = equipped("TDI", &[]);
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    for mode in ["AUTO", "BURST", "DEFAULT"] {
        w.cycle_fire_mode().unwrap();
        assert_eq!(w.fire_mode(1), Some(mode));
    }
    for (mode, expected) in [
        ("AUTO", "AUTO"),
        ("auto", "DEFAULT"),
        ("M203_DEFAULT", "DEFAULT"),
    ] {
        let raw = native("m4a1", json!([]));
        let mut record: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
        record["player"]["weapon"]["mode"] = json!(mode);
        let save = BnSave::parse(&format!("# version 30\n{record}"), data()).unwrap();
        let mut w = fresh();
        w.prepare_advanced_gun_mods().unwrap();
        w.prepare_burst_fire().unwrap();
        w.import_bn_save(&save).unwrap();
        assert_eq!(w.fire_mode(w.weapon_instance().unwrap()), Some(expected));
    }
}
