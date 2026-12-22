//! Real consumable parts, the native inventory format and swimming.
use super::*;
use crt_core::Direction::East;

fn rules(w: &mut World<'_>) {
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w.prepare_gun_reliability().unwrap();
    w.enable_repair_outcomes(7).unwrap();
    w.prepare_gun_maintenance().unwrap();
}

fn fitted(part: &str, damage: u32) -> World<'static> {
    fitted_with(json!([
        {"typeid":"stanag30","contents":[{"typeid":"223","charges":12}]},
        {"typeid":part,"damaged":damage}
    ]))
}

fn fitted_with(contents: Value) -> World<'static> {
    let save = BnSave::parse(&native("m4a1", contents), data()).unwrap();
    let mut w = fresh();
    rules(&mut w);
    w.prepare_gun_wear().unwrap();
    w.import_bn_save(&save).unwrap();
    w.seed_combat(42);
    w
}

/// A consumable uses its own damage limit and BN chance. Older campaigns
/// reject the part, and an incomplete setup cannot enable newer rules.
#[test]
fn gun_wear_matches_native_parts_and_requires_maintenance() {
    let mut w = equipped("m4a1", &["bottle_suppressor"]);
    assert!(w.prepare_gun_wear().is_err());
    rules(&mut w);
    assert_eq!(
        w.gun_mod_cost(2, false),
        Err(Outcome::GunModBlocked(GunModError::Unsupported))
    );
    w.prepare_gun_wear().unwrap();
    assert!(w.prepare_gun_wear().is_err());
    assert!(w.gun_mod_cost(2, false).is_ok());
    let d = data();
    for (name, loudness) in [
        ("223", 158),
        ("bp_223", 158),
        ("9mm", 159),
        ("shot_00", 160),
    ] {
        assert_eq!(
            d.ammo_stats(kind(name)).unwrap().loudness,
            loudness,
            "{name}"
        );
    }
    let all = d
        .item_ids()
        .filter_map(|name| {
            d.gun_mod_stats(kind(name))?
                .wear
                .map(|wear| (name, wear.chance, wear.divisor, wear.max_damage))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        all,
        [
            ("bottle_suppressor", 1, 1, 4000),
            ("crafted_suppressor", 20, 110, 4000),
            ("filter_suppressor", 100, 40, 4000),
            ("shot_crafted_suppressor", 20, 110, 4000)
        ]
    );
}

/// Import a partially worn part, remove and reinstall it, then compare
/// checkpoints and reject values above the native limit without mutation.
#[test]
fn gun_wear_keeps_partial_damage_on_the_same_physical_part() {
    let mut w = fitted("filter_suppressor", 3188);
    let gun = w.weapon_instance().unwrap();
    let id = w.gun_mods(gun).next().unwrap().0;
    let mut copy = w.clone();
    assert_eq!(w.gun_mod_damage(id), Some((3188, 4000)));
    assert_eq!(
        w.apply(RemoveGunMod(id)),
        Outcome::GunModRemoved(kind("filter_suppressor"))
    );
    assert_eq!(w.gun_mod_damage(id), Some((3188, 4000)));
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    for game in [&mut w, &mut copy] {
        assert_eq!(
            game.apply(InstallGunMod(id)),
            Outcome::GunModInstalled(kind("filter_suppressor"))
        );
        assert_eq!(game.gun_mod_damage(id), Some((3188, 4000)));
    }
    let snap = w.snapshot().unwrap();
    let mut restored = fitted("filter_suppressor", 3188);
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.gun_mod_damage(id), Some((3188, 4000)));
    let mut bad = serde_json::to_value(&snap).unwrap();
    let obj = bad["inventory"]["carried"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|o| o["object"]["id"] == gun)
        .unwrap();
    obj["gun_mods"][0]["damage"] = json!(4001);
    assert!(restored
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(restored.gun_mod_damage(id), Some((3188, 4000)));
}

/// Trigger the native destruction case and restore immediately. The magazine,
/// weapon and post-shot dirt survive while the destroyed id remains absent.
#[test]
fn gun_wear_breaks_the_bottle_only_on_a_fired_round() {
    let mut w = fitted("bottle_suppressor", 0);
    let mut copy = w.clone();
    let gun = w.weapon_instance().unwrap();
    let id = w.gun_mods(gun).next().unwrap().0;
    let before = w.wielded_ranged().unwrap();
    let target = Point { x: 4, y: 0 };
    assert!(w.shot_preview(target).is_ok());
    assert_eq!(w.gun_mod_damage(id), Some((0, 4000)));
    assert_eq!(w.apply(Shoot(target)), Outcome::Fired);
    let event = w.gun_event().unwrap().attachment.unwrap();
    assert_eq!(event.id, id);
    assert!(event.destroyed && event.damage > 4000);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    for game in [&w, &copy] {
        assert!(game.gun_mods(gun).next().is_none());
        assert!(game.instance(id).is_none());
        assert_eq!(game.weapon_condition(gun).unwrap().damage, 0);
        assert_eq!(game.gun_condition(gun).unwrap().dirt, 1);
        let state = game.wielded_ranged().unwrap();
        assert_eq!(state.rounds, 11);
        assert_eq!(state.magazine_id, before.magazine_id);
    }
}

/// The record of a part belongs to its id and must not outlive the part.
/// Fire once through a labeled bottle, which always breaks. Its record
/// disappears, and the label of the magazine in the same gun stays.
#[test]
fn gun_wear_forgets_the_label_of_a_broken_part() {
    let mut w = fitted_with(json!([
        {"typeid":"stanag30","contents":[{"typeid":"223","charges":12}],
            "item_vars":{"item_label":"Tape"}},
        {"typeid":"bottle_suppressor","item_vars":{"item_label":"Quiet"}}
    ]));
    let gun = w.weapon_instance().unwrap();
    let id = w.gun_mods(gun).next().unwrap().0;
    let magazine = w.ranged_weapon(gun).unwrap().magazine_id.unwrap();
    assert_eq!(w.item_state(id).unwrap().vars["item_label"], "Quiet");
    assert_eq!(w.apply(Shoot(Point { x: 4, y: 0 })), Outcome::Fired);
    assert!(w.gun_event().unwrap().attachment.unwrap().destroyed);
    assert!(w.item_state(id).is_none());
    assert_eq!(w.item_state(magazine).unwrap().vars["item_label"], "Tape");
}

/// A fixed first salt-water roll targets only a loose iron pistol. Repeat
/// the same move in fresh water and with the gun wielded to check exclusions.
#[test]
fn gun_wear_rust_requires_salt_and_stops_at_half_damage() {
    for (tile, held, name, limit) in [
        ("t_swater_dp", false, "pistol_flintlock", 2),
        ("t_water_dp", false, "pistol_flintlock", 0),
        ("t_swater_dp", true, "pistol_flintlock", 0),
        ("t_swater_dp", false, "m4a1", 0),
    ] {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":[".........."],"fill_ter":tile})).unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
        w.prepare_gun_mods().unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        rules(&mut w);
        w.prepare_gun_wear().unwrap();
        let id = w.give_starting_item(kind(name)).unwrap();
        if held {
            w.wield_starting_item(id).unwrap();
        }
        w.enable_mobility(5).unwrap();
        assert_eq!(w.weapon_condition(id).unwrap().damage, 0);
        for n in 1..=3 {
            w.seed_combat(1229);
            assert_eq!(w.apply(Step(East)), Outcome::Moved);
            assert_eq!(
                w.last_rust(),
                if n <= limit {
                    std::slice::from_ref(&id)
                } else {
                    &[]
                }
            );
            assert_eq!(
                w.weapon_condition(id).unwrap().damage,
                n.min(limit),
                "{tile} {held} {name}"
            );
        }
    }
}

fn sector(entries: Value) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["...................."],"fill_ter":"t_floor",
        "place_items":[{"item":{"subtype":"collection","ammo":100,"magazine":100,"entries":entries},
                        "x":1,"y":0,"chance":100}],
        "place_loot":[{"item":"m4a1","x":2,"y":0,"ammo":100},
                      {"item":"m4a1","x":3,"y":0,"magazine":100},
                      {"item":"m4a1","x":4,"y":0}]
    }))
    .unwrap();
    World::from_sector(spec.build_populated(data(), 42).unwrap(), 42).unwrap()
}

fn prepare_sector(w: &mut World<'_>) {
    w.prepare_gun_mods().unwrap();
    rules(w);
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
}

/// Reproduce the 16 native Item_modifier probes. Explicit zero suppresses
/// ammunition, oversized counts select a larger magazine or clamp to capacity.
#[test]
fn gun_wear_found_equipment_matches_native_item_modifiers() {
    let mut entries = Vec::new();
    for name in ["m4a1", "glock_19", "sw_619", "stanag30"] {
        for n in [-1, 0, 5, 38] {
            entries.push(json!({"item":name,"dirt":427,"damage":2,"charges":n}));
        }
    }
    let mut w = sector(json!(entries));
    prepare_sector(&mut w);
    let mut old = w.clone();
    w.prepare_gun_wear().unwrap();
    for (first, ammo, mag, large, capacity) in [
        (1, "556", Some("stanag30"), Some("stanag40"), 30),
        (5, "9mm", Some("glockmag"), Some("kriss_vector_9mm_mag"), 15),
        (9, "357mag_jhp", None, None, 7),
    ] {
        for (n, rounds) in [capacity, 0, 5, if first == 9 { 7 } else { 38 }]
            .into_iter()
            .enumerate()
        {
            let id = first + n as u64;
            assert_eq!(old.ranged_weapon(id).unwrap().rounds, 0);
            assert_eq!(old.gun_condition(id).unwrap().dirt, 0);
            assert_eq!(w.gun_condition(id).unwrap().dirt, 427);
            assert_eq!(w.weapon_condition(id).unwrap().damage, 2);
            let g = w.ranged_weapon(id).unwrap();
            assert_eq!(g.rounds, rounds, "{id}");
            assert_eq!(g.ammo, (rounds > 0).then(|| kind(ammo)));
            assert_eq!(g.magazine, if n == 3 { large } else { mag }.map(kind));
        }
    }
    for (id, rounds) in [(13, 30), (14, 0), (15, 5), (16, 30)] {
        assert_eq!(
            w.magazine_load(id),
            (rounds > 0).then(|| (kind("556"), rounds))
        );
    }
    for (id, rounds, magazine) in [(17, 30, true), (18, 0, true), (19, 0, false)] {
        let gun = w.ranged_weapon(id).unwrap();
        assert_eq!(gun.rounds, rounds);
        assert_eq!(gun.magazine.is_some(), magazine);
        let dirt = w.gun_condition(id).unwrap().dirt;
        assert!(dirt <= 500);
        assert_eq!(dirt == 0, id == 19);
    }
    let snapshot = w.snapshot().unwrap();
    assert!(old.restore_snapshot(&snapshot, |_| unreachable!()).is_err());
    old.prepare_gun_wear().unwrap();
    old.restore_snapshot(&snapshot, |_| unreachable!()).unwrap();
    assert_eq!(
        serde_json::to_value(old.snapshot().unwrap()).unwrap(),
        serde_json::to_value(snapshot).unwrap()
    );
}

/// A new zone with a counted stack gets unique, rebased magazine ids.
/// Changing floors and restoring a checkpoint must never re-roll the stack.
#[test]
fn gun_wear_found_guns_enter_a_zone_once_and_keep_distinct_magazines() {
    let destination = || {
        sector(json!([{"collection":[
            {"item":"m4a1","count":2,"dirt":97,"ammo-item":"bp_223","charges":[6,6]},
            {"item":"shortbow","dirt":500}
        ]}]))
    };
    let mut w = equipped("m4a1", &[]);
    rules(&mut w);
    w.prepare_gun_wear().unwrap();
    let mut copy = w.clone();
    w.enter_zone("arsenal", Some(destination())).unwrap();
    let get = |game: &World<'_>| {
        let states = [2, 3].map(|id| game.ranged_weapon(id).unwrap());
        for (i, g) in states.iter().enumerate() {
            assert_eq!(g.rounds, 6);
            assert_eq!(g.ammo, Some(kind("bp_223")));
            assert_eq!(game.gun_condition(2 + i as u64).unwrap().dirt, 97);
        }
        assert_ne!(states[0].magazine_id, states[1].magazine_id);
        assert_eq!(game.gun_condition(4).unwrap().dirt, 0);
        states
    };
    let expected = get(&w);
    w.enter_zone("valley", None).unwrap();
    assert!(w.ranged_weapon(2).is_none());
    let snap = w.snapshot().unwrap();
    copy.restore_snapshot(&snap, |name| {
        assert_eq!(name, "arsenal");
        Ok(destination())
    })
    .unwrap();
    for game in [&mut w, &mut copy] {
        game.enter_zone("arsenal", None).unwrap();
        assert_eq!(get(game), expected);
    }
}

/// A reproducible small wear roll adds 820 thousandths. Landing exactly on
/// the native limit retains the part. One extra thousandth destroys it.
#[test]
fn gun_wear_fractional_roll_distinguishes_the_exact_breaking_boundary() {
    for (initial, destroyed) in [(3180, false), (3181, true)] {
        let mut w = fitted("crafted_suppressor", initial);
        let gun = w.weapon_instance().unwrap();
        let id = w.gun_mods(gun).next().unwrap().0;
        w.seed_combat(6);
        let mut copy = w.clone();
        assert_eq!(w.apply(Shoot(Point { x: 4, y: 0 })), Outcome::Fired);
        let event = w.gun_event().unwrap().attachment.unwrap();
        assert_eq!((event.damage, event.destroyed), (820, destroyed));
        assert_eq!(w.gun_mod_damage(id), (!destroyed).then_some((4000, 4000)));
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(copy.gun_mod_damage(id), w.gun_mod_damage(id));
    }
}

/// Check the unloaded dispersion exported by BN, then add a round through
/// both the catalog and a loaded weapon. Older campaigns must reject the part.
#[test]
fn gun_wear_compares_the_same_suppressor_with_and_without_ammunition() {
    let data = data();
    let gun = kind("m4a1");
    let parts = [kind("bottle_suppressor")];
    assert_eq!(
        data.reliable_configured_gun(gun, &parts).unwrap_err(),
        GunModError::Unsupported
    );
    let configured = data.wear_configured_gun(gun, &parts).unwrap();
    assert_eq!(configured.gun_dispersion(None), 17);
    let loaded = configured.gun_dispersion(data.ammo_stats(kind("223")));
    assert_eq!(loaded, 19);
    let world = fitted("bottle_suppressor", 0);
    let id = world.weapon_instance().unwrap();
    assert_eq!(world.loaded_shot(id).unwrap().dispersion, loaded);
}
