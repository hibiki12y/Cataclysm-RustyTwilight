//! Compare campaign actions with BN's installation odds and shooting output.
use super::*;
use crt_core::{character::CharacterProfile, GunModFailure::*, GunModKit::*, Posture};

fn trained(skill: u8) -> World<'static> {
    let mut w = equipped("handmade_carbine", &["retool_hc_223", "stanag30", "556"]);
    w.prepare_advanced_gun_mods().unwrap();
    let mut profile = CharacterProfile::valley(w.survivor().unwrap(), 15);
    profile.skills.insert("rifle".into(), skill);
    profile.skills.insert("mechanics".into(), 2);
    w.enable_training(&profile).unwrap();
    w
}

fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Compare the native pair counts for all 331 modeled firearms. Preserve
/// the original compatibility API for the 80 earlier passive attachments.
#[test]
fn difficult_parts_have_their_own_native_compatibility_matrix() {
    let d = data();
    let items: Vec<_> = d.item_ids().map(kind).collect();
    let mut pairs = Vec::new();
    for &m in &items {
        if !d.gun_mod_stats(m).is_some_and(|p| p.difficult) {
            continue;
        }
        let mut count = 0;
        for &gun in items.iter().filter(|&&g| d.gun_stats(g).is_some()) {
            assert!(d.configured_gun(gun, &[m]).is_err());
            count += usize::from(d.advanced_configured_gun(gun, &[m]).is_ok());
        }
        pairs.push((d.item_id(m), count));
    }
    assert_eq!(pairs.len(), 24);
    assert_eq!(pairs.iter().map(|p| p.1).sum::<usize>(), 913);
    for (part, count) in pairs {
        assert_eq!(
            count,
            match part {
                id if id.contains("_mount") => 0,
                "blowback" => 118,
                "retool_22" | "retool_45" => 166,
                "retool_308" => 109,
                "retool_9mm" => 79,
                "beltfeed" => 59,
                "tuned_mechanism" => 206,
                _ => 1,
            },
            "{part}"
        );
    }
    let old = equipped("handmade_carbine", &["retool_hc_223"]);
    assert_eq!(
        old.gun_mod_cost(2, false),
        Err(Outcome::GunModBlocked(GunModError::Unsupported))
    );
    assert_eq!(old.weapon_condition(1), None);
    let mut current = old.clone();
    current.prepare_advanced_gun_mods().unwrap();
    assert!(current
        .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .is_err());
}

/// A worn carbine loses ten points per tier. Repeated previews, a missing
/// repair kit or insufficient training must not advance time or the RNG.
#[test]
fn installation_checks_skill_and_damage_before_drawing() {
    let mut w = trained(1);
    let initial = state(&w);
    assert_eq!(
        w.apply(InstallGunMod(2)),
        Outcome::GunModBlocked(GunModError::SkillRequired)
    );
    assert_eq!(initial, state(&w));
    for (level, success, damage) in [(2, 0, 40), (3, 17, 33), (4, 34, 26), (6, 67, 13)] {
        let mut w = trained(level);
        let initial = state(&w);
        let odds = w.gun_mod_odds(2, None).unwrap();
        assert_eq!((odds.success, odds.damage), (success, damage));
        assert_eq!(w.gun_mod_cost(2, false), Ok(60000));
        assert_eq!(
            w.apply(InstallWithKit(2, Firearm)),
            Outcome::GunModBlocked(GunModError::ToolRequired)
        );
        assert_eq!(initial, state(&w));
        for wear in 1..=4 {
            assert_eq!(w.damage_weapon(1), Some(false));
            let odds = w.gun_mod_odds(2, None).unwrap();
            assert_eq!(odds.success, success.saturating_sub(10 * wear));
        }
    }
}

/// BN uses inclusive 0..=100. Force one clean failure, one point of wear,
/// a final break and a successful zero-threshold roll with known seeds.
#[test]
fn failures_preserve_the_part_and_destroy_only_the_damaged_gun() {
    for (seed, wear, expected) in [(42, 0, Unchanged), (1, 0, Damaged), (1, 4, Destroyed)] {
        let mut w = trained(2);
        w.seed_combat(seed);
        for _ in 0..wear {
            assert_eq!(w.damage_weapon(1), Some(false));
        }
        let elapsed = w.elapsed_cost(60000);
        let mut resumed = trained(2);
        resumed
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        for game in [&mut w, &mut resumed] {
            assert_eq!(
                game.apply(InstallGunMod(2)),
                Outcome::GunModFailed(expected)
            );
            assert_eq!(game.elapsed_moves(), u64::from(elapsed));
            assert_eq!(game.instance(2).unwrap().kind, kind("retool_hc_223"));
            assert_eq!(game.gun_mods(1).count(), 0);
            assert_eq!(
                game.weapon_condition(1).map(|x| x.level),
                match expected {
                    Unchanged => Some(0),
                    Damaged => Some(1),
                    Destroyed => None,
                }
            );
        }
        assert_eq!(state(&w), state(&resumed));
        let mut next = trained(2);
        next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(state(&w), state(&next));
    }
    let mut w = trained(2);
    w.seed_combat(60);
    assert_eq!(
        w.apply(InstallGunMod(2)),
        Outcome::GunModInstalled(kind("retool_hc_223"))
    );
    assert!(!w.fitted_gun_stats(1).unwrap().integral());
    assert_eq!(w.apply(Reload), Outcome::Reloaded);
    let weapon = w.wielded_ranged().unwrap();
    assert_eq!(
        (weapon.magazine_id, weapon.ammo),
        (Some(3), Some(kind("556")))
    );
    assert_eq!(
        w.apply(RemoveGunMod(2)),
        Outcome::GunModBlocked(GunModError::UnloadFirst)
    );
    assert_eq!(w.apply(Unload), Outcome::Unloaded);
    assert_eq!(
        w.apply(RemoveGunMod(2)),
        Outcome::GunModRemoved(kind("retool_hc_223"))
    );
    assert!(w.fitted_gun_stats(1).unwrap().integral());
}

/// Both kits debit a specific medium battery on completion. A failed
/// installation still spends energy and leaves the replacement part loose.
#[test]
fn kits_use_a_real_cell_and_charge_even_on_failure() {
    let mut w = trained(4);
    w.seed_combat(0);
    w.give_starting_item(kind("small_repairkit")).unwrap();
    w.give_starting_item(kind("large_repairkit")).unwrap();
    let cell = w.give_starting_item(kind("medium_battery_cell")).unwrap();
    w.set_initial_charge(cell, 99).unwrap();
    assert_eq!(
        w.gun_mod_odds(2, Some(Firearm)),
        Err(Outcome::GunModBlocked(GunModError::ToolRequired))
    );
    w.set_initial_charge(cell, 125).unwrap();
    let fire = w.gun_mod_odds(2, Some(Firearm)).unwrap();
    let smith = w.gun_mod_odds(2, Some(Gunsmith)).unwrap();
    assert_eq!(
        (fire.success, fire.damage, fire.charges, fire.source),
        (68, 13, 100, Some(cell))
    );
    assert_eq!(
        (smith.success, smith.damage, smith.charges, smith.source),
        (100, 0, 25, Some(cell))
    );
    assert_eq!(
        w.apply(InstallWithKit(2, Firearm)),
        Outcome::GunModFailed(Unchanged)
    );
    assert_eq!(w.battery(cell).unwrap().charges, 25);
    assert!(w.instance(2).is_some());
    assert_eq!(
        w.apply(InstallWithKit(2, Gunsmith)),
        Outcome::GunModInstalled(kind("retool_hc_223"))
    );
    assert_eq!(w.battery(cell).unwrap().charges, 0);
    assert_eq!(w.gun_mods(1).next().unwrap().0, 2);
}

/// A diagonal table and prone posture enable the same bipod handling.
/// The actual next shot must gain 275 recoil instead of the free 825.
#[test]
fn mounted_bipod_and_wear_change_live_shots() {
    let source = BnSave::parse(&native("ar15",json!([{"typeid":"stanag30","contents":[{"typeid":"556","charges":7}]},{"typeid":"bipod"}])),data()).unwrap();
    for table in [false, true] {
        let spec: MapSpec=serde_json::from_value(json!({"rows":["........",if table {"..t....."}else{"........"}],"fill_ter":"t_floor","furniture":{"t":"f_table"}})).unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
        w.prepare_gun_mods().unwrap();
        w.prepare_advanced_gun_mods().unwrap();
        w.import_bn_save(&source).unwrap();
        w.enable_mobility(0).unwrap();
        let gun = w.weapon_instance().unwrap();
        assert!(w.bipod_fitted(gun));
        assert_eq!(w.gun_support_available(), table);
        let mut worn = w.clone();
        for (level, damage, dispersion) in [
            (0, 37, 7),
            (1, 35, 8),
            (2, 33, 10),
            (3, 31, 12),
            (4, 29, 13),
        ] {
            if level > 0 {
                assert_eq!(worn.damage_weapon(gun), Some(false));
            }
            let stats = worn.loaded_shot(gun).unwrap();
            assert_eq!(
                (stats.damage[0].amount, stats.dispersion),
                (damage, dispersion)
            );
            assert_eq!(stats.recoil, if table { 275 } else { 825 });
        }
        let mut resumed = w.clone();
        resumed
            .restore_snapshot(&worn.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(resumed.loaded_shot(gun), worn.loaded_shot(gun));
        for posture in [Posture::Standing, Posture::Prone] {
            let mut game = w.clone();
            game.set_posture(posture).unwrap();
            let target = Point { x: 5, y: 0 };
            assert_eq!(game.apply(Aim(target)), Outcome::Aimed);
            assert_eq!(game.apply(Aim(target)), Outcome::Aimed);
            let before = game.recoil();
            assert_eq!(game.apply(Shoot(target)), Outcome::Fired);
            assert_eq!(
                game.recoil() - before,
                if table || posture == Posture::Prone {
                    275
                } else {
                    825
                }
            );
            assert_eq!(game.wielded_ranged().unwrap().rounds, 6);
        }
    }
}
