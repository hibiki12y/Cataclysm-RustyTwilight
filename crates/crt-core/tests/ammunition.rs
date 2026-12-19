//! Physical ammunition, mass and raw action costs in a real BN inventory.

use crt_core::{
    Action::{self, Drop, Pickup, Reload, Shoot, Throw, ToggleInstance, Unload},
    Catalog, Item, MapSpec, Outcome, Point, Survivor, World,
};
use serde_json::json;
use std::sync::OnceLock;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_for_mission(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap()
    })
}

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}
fn kind(id: &str) -> Item {
    data().item_kind(id).unwrap()
}
fn world(strength: u8) -> World<'static> {
    let map: MapSpec =
        serde_json::from_value(json!({"fill_ter":"t_floor","rows":[".........","........."]}))
            .unwrap();
    let mut w = World::new(map.build(data()).unwrap(), p(0)).unwrap();
    w.set_survivor(Survivor {
        strength,
        ..Survivor::new(data())
    })
    .unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.seed_combat(42);
    w
}
fn equip(ids: &[&str]) -> World<'static> {
    let mut w = world(8);
    for id in ids {
        w.give_starting_item(kind(id)).unwrap();
    }
    w.wield_starting_item(1).unwrap();
    w
}

fn cost(w: &mut World, action: Action, expected: Outcome) -> u64 {
    let start = w.elapsed_moves();
    assert_eq!(w.apply(action), expected);
    w.elapsed_moves() - start
}

/// Check BN's 15-round Glock and 30-round AR magazines before and after
/// insertion. Ammunition moves into the weapon without adding a second mass.
#[test]
fn magazine_mass_well_and_time_follow_the_actual_load() {
    for (ids, full, insert, remove, rounds, mass, volume) in [
        (
            ["glock_19", "glockmag", "9mm"],
            1830,
            224,
            56,
            15,
            810_000,
            500,
        ),
        (
            ["ar15", "stanag30", "223"],
            3366,
            250,
            62,
            30,
            4_105_000,
            2350,
        ),
    ] {
        let mut w = equip(&ids);
        let initial = w.load();
        assert_eq!(w.reload_cost(), Some(full));
        assert_eq!(cost(&mut w, Reload, Outcome::Reloaded), u64::from(full));
        let loaded = w.wielded_ranged().unwrap();
        assert_eq!(
            (loaded.magazine_id, loaded.rounds, loaded.capacity),
            (Some(2), rounds, rounds)
        );
        assert!(w.instance(2).is_none());
        assert_eq!(w.count(kind(ids[1])), 0);
        assert_eq!(w.dimensions(w.instance(1).unwrap()), (mass, volume));
        assert_eq!(w.load().weight_mg, initial.weight_mg);
        assert_eq!(cost(&mut w, Reload, Outcome::MagazineFull), 0);
        assert_eq!(cost(&mut w, Unload, Outcome::Unloaded), remove);
        assert_eq!(w.magazine_load(2), Some((kind(ids[2]), rounds)));
        assert_eq!(w.load().weight_mg, initial.weight_mg);
        assert_eq!(cost(&mut w, Reload, Outcome::Reloaded), insert);
        assert_eq!(w.wielded_ranged(), Some(loaded));
        assert_eq!(cost(&mut w, Unload, Outcome::Unloaded), remove);
        assert_eq!(cost(&mut w, Unload, Outcome::Unloaded), 200);
        assert_eq!(w.load(), initial);
        assert_eq!(cost(&mut w, Unload, Outcome::NoAmmo), 0);
    }
}

/// Pause a real disassembly, install the magazine, save in that state and
/// only resume after unloading both the pistol and the magazine.
#[test]
fn partial_disassembly_survives_installing_and_unloading_the_same_magazine() {
    use crt_core::crafting::ItemWork;
    let recipes = data().recipe_catalog().unwrap();
    let mut start = equip(&["m9", "m9mag", "9mm"]);
    start.enable_repair_outcomes(42).unwrap();
    let cell = start
        .place_single_by_id(p(1), "medium_battery_cell")
        .unwrap();
    start.set_initial_charge(cell, 250).unwrap();
    start.place_single_by_id(p(1), "small_repairkit").unwrap();
    let mut w = start.clone();
    let partial = w
        .item_work_for(recipes, 2, ItemWork::Dismantle, 100, &Default::default())
        .unwrap();
    assert_eq!(partial.remaining, Some(359_900));
    assert_eq!(w.apply(Reload), Outcome::Reloaded);
    let installed = w.snapshot().unwrap();
    let mut restored = start;
    restored
        .restore_snapshot(&installed, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.wielded_ranged().unwrap().magazine_id, Some(2));
    assert_eq!(restored.apply(Unload), Outcome::Unloaded);
    let before = restored.elapsed_moves();
    assert!(restored.item_work(recipes, 2, ItemWork::Dismantle).is_err());
    assert_eq!(restored.elapsed_moves(), before);
    assert_eq!(restored.battery(cell).unwrap().charges, 250);
    assert_eq!(restored.magazine_load(2), Some((kind("9mm"), 15)));
    assert_eq!(restored.apply(Unload), Outcome::Unloaded);
    let end = restored.item_work(recipes, 2, ItemWork::Dismantle).unwrap();
    assert_eq!(end.moves, 359_900);
    assert_eq!(restored.battery(cell).unwrap().charges, 200);
    assert_eq!(restored.loose_rounds(3), Some(50));
    assert!(restored.instance(2).is_none());
}

/// Reject mismatched parts without spending time. A legal shot spends one
/// round and topping off the installed magazine only replaces that round.
#[test]
fn wrong_parts_and_partial_reloads_leave_coherent_packs() {
    for (ids, failure) in [
        (["glock_19", "m9mag", "9mm"], Outcome::NoMagazine),
        (["glock_19", "glockmag", "223"], Outcome::NoAmmo),
    ] {
        let mut w = equip(&ids);
        let start = w.load();
        assert_eq!(w.reload_cost(), None);
        assert_eq!(cost(&mut w, Reload, failure), 0);
        assert_eq!(w.load(), start);
        assert_eq!(w.instances().count(), 3);
        assert_eq!(w.wielded_ranged().unwrap().magazine_id, None);
    }
    let mut w = equip(&["glock_19", "glockmag", "9mm"]);
    let initial = w.load();
    w.apply(Reload);
    assert_eq!(w.loose_rounds(3), Some(35));
    assert_eq!(cost(&mut w, Shoot(p(1)), Outcome::Fired), 80);
    assert_eq!(w.reload_cost(), Some(300));
    assert_eq!(cost(&mut w, Reload, Outcome::Reloaded), 300);
    assert_eq!(w.loose_rounds(3), Some(34));
    assert_eq!(w.wielded_ranged().unwrap().rounds, 15);
    w.apply(Unload);
    w.apply(Unload);
    assert_eq!(w.loose_rounds(3), Some(49));
    assert_eq!(w.load().weight_mg, initial.weight_mg - 7000);
    assert_eq!(w.load().volume_ml, initial.volume_ml - 5);
}

/// A gun can be set down at no cost or thrown several tiles. After both,
/// pick up the same gun and verify its load and the hidden magazine id.
#[test]
fn loaded_weapon_has_one_identity_on_the_ground_and_in_flight() {
    let mut w = equip(&["glock_19", "glockmag", "9mm"]);
    w.apply(Reload);
    w.apply(Shoot(p(1)));
    let loaded = w.wielded_ranged().unwrap();
    assert_eq!(loaded.rounds, 14);
    let before = w.load();
    let drop = |position| Drop {
        id: 1,
        count: 1,
        position,
    };
    assert_eq!(cost(&mut w, drop(p(3)), Outcome::Blocked), 0);
    assert_eq!(
        cost(&mut w, drop(p(1)), Outcome::Dropped(kind("glock_19"))),
        0
    );
    assert_eq!(w.ranged_weapon(1), Some(loaded));
    assert_eq!(w.load().weight_mg, before.weight_mg - 803_000);
    w.apply(Pickup(1));
    assert_eq!(
        w.apply(ToggleInstance(1)),
        Outcome::Wielded(kind("glock_19"))
    );
    assert_eq!(w.wielded_ranged(), Some(loaded));
    assert_eq!(w.load(), before);
    assert_eq!(
        w.apply(Throw {
            id: 1,
            target: p(3)
        }),
        Outcome::Thrown
    );
    assert_eq!(w.weapon_instance(), None);
    assert_eq!(w.instance(1).unwrap().position, Some(p(3)));
    assert_eq!(w.ranged_weapon(1), Some(loaded));
    assert!(w.instance(2).is_none());
}

/// Isolate the first pack in a placement before spending multiple shells.
/// With no pockets, an unloaded shell must land at the survivor's feet.
#[test]
fn integral_reload_preserves_the_neighboring_pack() {
    let mut w = equip(&["remington_870"]);
    w.place_item(p(1), kind("shot_00"), 2).unwrap();
    w.apply(Action::Step(crt_core::Direction::East));
    let per_pack = w.loose_rounds(3).unwrap();
    assert_eq!(w.loose_rounds(2), Some(per_pack));
    for i in 1..=2 {
        assert_eq!(cost(&mut w, Reload, Outcome::Reloaded), 200);
        assert_eq!(w.loose_rounds(2), Some(per_pack - i));
        assert_eq!(w.loose_rounds(3), Some(per_pack));
        assert_eq!(w.wielded_ranged().unwrap().rounds, i);
    }
    w.set_manual_pickup(true);
    assert_eq!(w.apply(Unload), Outcome::Unloaded);
    assert_eq!(w.instance(4).unwrap().position, Some(p(1)));
    assert_eq!(w.loose_rounds(4), Some(2));
    assert_eq!(w.loose_rounds(3), Some(per_pack));
    assert_eq!(w.wielded_ranged().unwrap().rounds, 0);
}

/// Eject a loaded magazine in a no-storage room. It stays loaded with its
/// original id on the floor instead of disappearing or overfilling pockets.
#[test]
fn a_loaded_magazine_falls_to_the_floor_when_storage_is_full() {
    let mut w = equip(&["glock_19", "glockmag", "9mm"]);
    w.set_manual_pickup(true);
    w.apply(Reload);
    let before = w.load().weight_mg;
    assert_eq!(w.apply(Unload), Outcome::Unloaded);
    assert_eq!(w.instance(2).unwrap().position, Some(p(0)));
    assert_eq!(w.magazine_load(2), Some((kind("9mm"), 15)));
    assert_eq!(w.load().weight_mg, before - 210_000);
    assert_eq!(w.apply(Reload), Outcome::NoMagazine);
    assert_eq!(w.apply(Pickup(2)), Outcome::NoStorage);
    assert_eq!(w.apply(Unload), Outcome::NoAmmo);
}

/// Try all BN caliber matches at maximum strength, using the actual
/// pickup and wield actions. Only nonportable weapons may fail to equip.
#[test]
#[ignore = "extended release check for all 2323 compatible weapon and ammunition pairs"]
fn all_portable_combinations_spend_the_expected_rounds_and_time() {
    let start = world(20);
    let ammo: Vec<_> = data()
        .item_ids()
        .filter_map(|id| Some((id, data().ammo_stats(kind(id))?)))
        .collect();
    let mut counts = [0; 3];
    let mut rejected = std::collections::BTreeSet::new();
    for id in data().item_ids() {
        let Some(gun) = data().gun_stats(kind(id)) else {
            continue;
        };
        counts[0] += 1;
        for &(round, stats) in &ammo {
            if !gun.accepts_ammo(stats) {
                continue;
            }
            counts[1] += 1;
            let mut w = start.clone();
            let mag = if gun.integral() || gun.reload_and_shoot {
                None
            } else {
                Some(
                    gun.magazines[&stats.ammo_type]
                        .iter()
                        .find(|name| {
                            data()
                                .item_kind(name)
                                .and_then(|m| data().magazine_stats(m))
                                .is_some_and(|m| {
                                    m.capacity >= gun.ammo_to_fire && m.accepts_ammo(stats)
                                })
                        })
                        .unwrap()
                        .as_str(),
                )
            };
            for name in std::iter::once(id).chain(mag).chain(std::iter::once(round)) {
                let item = w.place_single_by_id(p(1), name).unwrap();
                assert_eq!(w.apply(Pickup(item)), Outcome::PickedUp(kind(name)));
            }
            if w.apply(ToggleInstance(1)) != Outcome::Wielded(kind(id)) {
                rejected.insert(id);
                assert!(w.weapon_stats(kind(id)).is_none());
                continue;
            }
            let preview = w.elapsed_cost(w.reload_cost().unwrap());
            assert_eq!(
                cost(&mut w, Reload, Outcome::Reloaded),
                u64::from(preview),
                "{id}/{round}"
            );
            let before = w.wielded_ranged().unwrap().rounds;
            let shot = w.elapsed_cost(w.shot_preview(p(1)).unwrap().move_cost);
            assert_eq!(
                cost(&mut w, Shoot(p(1)), Outcome::Fired),
                u64::from(shot),
                "{id}/{round}"
            );
            assert_eq!(
                before - w.wielded_ranged().unwrap().rounds,
                gun.ammo_to_fire,
                "{id}/{round}"
            );
            counts[2] += 1;
        }
    }
    assert_eq!(counts, [331, 2323, 2270]);
    assert_eq!(
        rejected.into_iter().collect::<Vec<_>>(),
        [
            "afs_bionic_rocket",
            "anomaly_thrown_rock",
            "bio_shotgun_gun",
            "feral_pa_boss_grenade",
            "howitzer_gun"
        ]
    );
}
