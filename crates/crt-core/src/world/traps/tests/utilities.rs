use super::*;
use crate::TrapBlock;

fn world(
    d: &'static Catalog,
    ground: &str,
    fixtures: &[(usize, &str)],
    size: u16,
) -> World<'static> {
    let cell = Cell {
        terrain: d.terrain(ground).unwrap(),
        furniture: None,
    };
    let mut cells = vec![cell; usize::from(size) * usize::from(size)];
    for &(key, id) in fixtures {
        if id.starts_with("f_") {
            cells[key].furniture = Some(d.furniture(id).unwrap());
        } else {
            cells[key].terrain = d.terrain(id).unwrap();
        }
    }
    let mut w = World::new(Map::from_cells(d, size, size, cells), START).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_environment(Calendar::default(), 8).unwrap();
    w.enable_traps(8).unwrap();
    w.enable_trap_deployment(d.recipe_catalog().unwrap())
        .unwrap();
    w.enable_trap_effects(8).unwrap();
    w
}
fn give(w: &mut World<'_>, id: &str) -> u64 {
    w.give_starting_item(w.map.catalog().item_kind(id).unwrap())
        .unwrap()
}
fn deploy(w: &mut World<'_>, at: Point, id: &str) {
    let tool = give(w, id);
    assert_eq!(w.deploy_trap(at, tool, false).unwrap(), Some(at));
}
fn reload(w: &World<'_>, mut base: World<'static>) -> World<'static> {
    base.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(w), saved(&base));
    base
}
fn reject(w: &World<'_>, mut base: World<'static>, pointer: &str, value: Value) {
    let mut bad = saved(w);
    *bad.pointer_mut(pointer).unwrap() = value;
    let before = saved(&base);
    let snapshot: WorldSnapshot = serde_json::from_value(bad).unwrap();
    assert!(base
        .restore_snapshot(&snapshot, |_| unreachable!())
        .is_err());
    assert_eq!(saved(&base), before);
}

/// A data-only campaign can use telepads but cannot consume a scripted tool.
/// Reject the save if the isolated effect streams have been deleted.
#[test]
fn utilities_require_explicit_script_approval() {
    let mut w = world(catalog(), "t_floor", &[], 7);
    for id in ["sprinkler_trap", "manhack_hatch", "tesla_wire", "telepad"] {
        give(&mut w, id);
    }
    let before = saved(&w);
    let rows = w.trap_choices(EAST);
    assert_eq!(rows.len(), 4);
    for row in rows {
        if row.item == "telepad" {
            assert_eq!(row.blocked, None);
        } else {
            assert_eq!(row.blocked, Some(TrapBlock::LuaRequired));
            assert!(w.deploy_trap(EAST, row.instance, false).is_err());
        }
    }
    assert_eq!(saved(&w), before);
    reject(&w, w.clone(), "/traps/utilities", Value::Null);
}

/// Step onto an installed pad before and after reload. The same safe tile
/// must be chosen without charging for another move or consuming the pad.
#[test]
fn utilities_telepad_restores_the_next_safe_landing() {
    let mut w = world(catalog(), "t_dirt", &[(4, "t_water_dp"), (5, "t_wall")], 24);
    let base = w.clone();
    deploy(&mut w, EAST, "telepad");
    let mut resumed = reload(&w, base.clone());
    for game in [&mut w, &mut resumed] {
        let before = game.elapsed_moves();
        assert_eq!(game.apply(Action::Step(East)), Outcome::Moved);
        assert_eq!(game.trap_event().unwrap().outcome, TrapOutcome::Triggered);
        assert!((2..=12).contains(&game.distance_to(EAST, game.player)));
        assert!(!game.deep(game.player));
        assert_eq!(game.elapsed_moves() - before, 100);
        assert_eq!(game.known_trap(EAST).unwrap().id, "tr_telepad");
        assert_eq!(game.damage_taken(), 0);
    }
    assert_eq!(saved(&w), saved(&resumed));
    reload(&w, base);
}

/// With a boxed-in pad, out-of-bounds offsets and occupied squares cannot
/// turn a failed landing into a death, a second trap or an invalid save.
#[test]
fn utilities_telepad_fails_safely_in_a_box() {
    let mut w = world(
        catalog(),
        "t_floor",
        &[(0, "t_wall"), (3, "t_wall"), (6, "t_wall")],
        3,
    );
    let base = w.clone();
    deploy(&mut w, EAST, "telepad");
    w.apply(Action::Step(East));
    assert_eq!(w.player, EAST);
    assert_eq!(w.damage_taken(), 0);
    reload(&w, base);
}

/// Compare equal sleep intervals on dirt and a real deployed mat. Only debt
/// relief changes. Hard floors take precedence over bedrolls in BN.
#[test]
fn utilities_bedding_relieves_debt_and_respects_the_floor() {
    for (terrain, bonus) in [("t_dirt", 10), ("t_floor", 0)] {
        let mut w = world(catalog(), terrain, &[], 7);
        w.enable_needs().unwrap();
        let base = w.clone();
        deploy(&mut w, START, "rollmat");
        assert_eq!(w.bedding_bonus(), bonus);
        w.advance_time(3600 * 100).unwrap();
        let mut bare = w.clone();
        bare.disarm_trap(START).unwrap();
        assert_eq!(bare.bedding_bonus(), 0);
        let mut bed = reload(&w, base);
        bed.sleep(300 * 100).unwrap();
        bare.sleep(300 * 100).unwrap();
        let (bed, bare) = (bed.needs().unwrap(), bare.needs().unwrap());
        assert_eq!(bed.fatigue, bare.fatigue);
        assert_eq!(bare.sleep_deprivation - bed.sleep_deprivation, bonus / 10);
    }
}

/// Run heavy rain through a physical funnel over two vessels. The larger
/// one fills first, retains its id and cannot mix clean and acidic water.
#[test]
fn utilities_rain_is_finite_and_reproducible() {
    let mut w = world(catalog(), "t_dirt", &[], 7);
    let small = w.place_single_by_id(EAST, "bottle_plastic").unwrap();
    let large = w.place_single_by_id(EAST, "jerrycan").unwrap();
    let water = catalog().item_kind("water").unwrap();
    let base = w.clone();
    deploy(&mut w, EAST, "metal_funnel");
    let storm = |game: &mut World<'_>, acidic: bool| {
        let weather = game.environment.as_mut().unwrap().current.as_mut().unwrap();
        weather.rain = true;
        weather.acidic = acidic;
        weather.precipitation = 4;
        for _ in 0..250 {
            game.collect_rain();
        }
    };
    storm(&mut w, false);
    assert!(w.contents(small).is_none());
    assert!(w.contents(large).unwrap().charges > 0);
    let id = w.contents(large).unwrap().id;
    let mut resumed = reload(&w, base.clone());
    for game in [&mut w, &mut resumed] {
        storm(game, true);
        assert_eq!(
            game.contents(small).unwrap().kind,
            catalog().item_kind("water_acid").unwrap()
        );
        assert_eq!(game.contents(large).unwrap().kind, water);
        for _ in 0..4 {
            storm(game, false);
        }
        assert_eq!(game.contents(large).unwrap().id, id);
        assert_eq!(game.remaining_charges(large, water), 0);
    }
    assert_eq!(saved(&w), saved(&resumed));
    reload(&resumed, base);
}

/// What: rain through a funnel fills a bucket on its square.
/// Why: BN `item::add_rain_to_container` asks for no lid, and the bucket
/// stands on the ground. A game of 0.210.0 leaves it dry.
/// How: put a bucket under a funnel and let it rain hard.
#[test]
fn utilities_rain_fills_a_bucket() {
    for (release, wet) in [(None, true), (Some("0.210.0"), false)] {
        let wave = release.map_or(crate::Wave::CURRENT, |r| {
            crate::Wave::of_release(r).unwrap()
        });
        let mut w = world(catalog(), "t_dirt", &[], 7);
        w.enable_wave(wave).unwrap();
        let bucket = w.place_single_by_id(EAST, "bucket").unwrap();
        deploy(&mut w, EAST, "metal_funnel");
        let weather = w.environment.as_mut().unwrap().current.as_mut().unwrap();
        weather.rain = true;
        weather.acidic = false;
        weather.precipitation = 4;
        for _ in 0..250 {
            w.collect_rain();
        }
        assert_eq!(w.contents(bucket).is_some(), wet);
    }
}

#[cfg(feature = "lua")]
mod callbacks {
    use super::*;
    use crate::{mods::ModIndex, FieldKind, MonsterAttitude};
    use std::{path::Path, sync::OnceLock};
    const TANK: Point = Point { x: 1, y: 2 };

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"))
                .unwrap()
                .resolve(&["bn"])
                .unwrap()
                .load_with_maps()
                .unwrap()
                .0
        })
    }
    fn scripted(fixtures: &[(usize, &str)]) -> World<'static> {
        let d = data();
        let mut w = world(d, "t_dirt", fixtures, 7);
        let lua = d.start_lua_checked_for_traps(&["bn"], None).unwrap();
        w.enable_lua(&lua).unwrap();
        w
    }
    fn trigger(w: &mut World<'_>) {
        let trap = w.known_trap(EAST).unwrap();
        w.clear_action_feedback();
        w.trigger_trap(EAST, trap, None, false, w.elapsed_moves);
    }

    /// Only explicit approval authorizes the real standalone module. A
    /// changed script fingerprint or an unapproved restore must fail closed.
    #[test]
    fn utilities_core_lua_is_opt_in_and_bound_to_the_save() {
        let d = data();
        assert!(d.start_lua(&["bn"]).is_err());
        let hash = d.start_lua_checked_for_traps(&["bn"], None).unwrap().hash();
        assert!(d
            .start_lua_checked_for_traps(&["bn"], Some(hash ^ 1))
            .is_err());
        let mut off = world(d, "t_dirt", &[], 7);
        let mut w = scripted(&[]);
        deploy(&mut w, EAST, "manhack_hatch");
        assert!(off
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .is_err());
        assert!(!off.trap_scripts_enabled());
    }

    /// A one-shot hatch releases one permanent defender at the closest free
    /// cell. Its origin and disposition must survive a real actor restore.
    #[test]
    fn utilities_hatch_creates_one_persistent_friendly_manhack() {
        let mut w = scripted(&[]);
        let base = w.clone();
        deploy(&mut w, EAST, "manhack_hatch");
        trigger(&mut w);
        assert!(w.known_trap(EAST).is_none());
        assert_eq!(w.monsters().len(), 1);
        let m = &w.monsters()[0];
        assert_eq!(m.kind.id(), "mon_manhack");
        assert_eq!(m.attitude(w.player), MonsterAttitude::Friend);
        assert_eq!(m.summon_until(), None);
        assert_eq!(w.distance_to(EAST, m.position), 1);
        reject(&w, base.clone(), "/traps/areas/valley/defenders", json!([]));
        let mut w = reload(&w, base.clone());
        w.advance_time(600 * 100).unwrap();
        assert_eq!(w.monsters().len(), 1);
        assert_eq!(w.kills(), 0);
        reload(&w, base);
    }

    /// Run the actual callbacks before and after powering a BN battery.
    /// The successful shock spends exactly 100 kJ and leaves the wire armed.
    #[test]
    fn utilities_tesla_drains_real_grid_only_when_powered() {
        let mut w = scripted(&[
            (2, "t_wall"),
            (16, "t_wall"),
            (5, "f_battery"),
            (6, "f_water_wheel_turbine"),
        ]);
        let base = w.clone();
        deploy(&mut w, EAST, "tesla_wire");
        trigger(&mut w);
        assert_eq!(w.damage_taken(), 0);
        assert_eq!(w.trap_event().unwrap().effect, Some(TrapEffect::NoPower));
        w.advance_time(600 * 100).unwrap();
        let mut w = reload(&w, base.clone());
        let before = w.grid().unwrap().stored_kj;
        assert!(before >= 100);
        trigger(&mut w);
        assert_eq!(w.grid().unwrap().stored_kj, before - 100);
        assert_eq!(w.damage_taken(), 30);
        assert!(w.known_trap(EAST).is_some());
        reload(&w, base);
    }

    /// Each real BN liquid field must come from one compatible tank. Test
    /// the dry gate, finite debits, radius, inactive OMT and forged capacity
    /// under the rules before the fluid network, which keep their own store.
    #[test]
    fn utilities_sprinkler_requires_and_consumes_real_liquid() {
        for (liquid, field) in [
            ("water", FieldKind::Water),
            ("water_clean", FieldKind::Water),
            ("acid", FieldKind::Acid),
        ] {
            let mut w = scripted(&[(15, "f_standing_tank_plumbed")]);
            w.enable_wave(crate::Wave::of_release("0.209.0").unwrap())
                .unwrap();
            let jug = give(&mut w, "jerrycan_big");
            let kind = data().item_kind(liquid).unwrap();
            let n = w.remaining_charges(jug, kind).min(60);
            assert!(n > 0);
            w.fill_empty_vessel(jug, kind, n).unwrap();
            let base = w.clone();
            deploy(&mut w, EAST, "sprinkler_trap");
            trigger(&mut w);
            assert!(w.trap_event().is_none());
            assert_eq!(w.supply_sprinkler(TANK, jug).unwrap(), n);
            assert!(w.contents(jug).is_none());
            assert!(w.fluid_at(Point { x: 24, y: 1 }).is_none());
            reject(
                &w,
                base.clone(),
                "/settlement/zones/valley/tanks/15/amount",
                json!(65535),
            );
            let mut w = reload(&w, base.clone());
            trigger(&mut w);
            assert_eq!(w.sprinkler_tank(TANK).unwrap().1, n.saturating_sub(50));
            assert!(w.fluid_assigned_tank_liquid(TANK).is_none());
            for p in crate::world::senses::square(&w.map, EAST, 1) {
                assert_eq!(w.field_at(p, field), 2);
            }
            assert_eq!(w.field_at(Point { x: 4, y: 1 }, field), 0);
            reload(&w, base);
        }
    }

    /// What: a sprinkler sprays what was poured into the tank, out of the
    /// fluid network, and a save that holds liquid in the earlier store of
    /// the tanks loads it into the network. Why: pouring, sprinklers and
    /// fixtures share one store, and no save may lose its liquid. How: pour
    /// and trigger, then put the earlier record into a save and load it.
    #[test]
    fn utilities_sprinkler_shares_the_network_store_and_takes_over_old_tanks() {
        let mut w = scripted(&[(15, "f_standing_tank_plumbed")]);
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        let jug = give(&mut w, "jerrycan_big");
        let water = data().item_kind("water").unwrap();
        w.fill_empty_vessel(jug, water, 60).unwrap();
        let base = w.clone();
        deploy(&mut w, EAST, "sprinkler_trap");
        assert_eq!(w.supply_sprinkler(TANK, jug).unwrap(), 60);
        let omt = w.fluid_omt_of(TANK);
        assert_eq!(w.fluid_storage_stats_at(omt).stored_ml, 15_000);
        trigger(&mut w);
        assert_eq!(w.sprinkler_tank(TANK), Some(("water", 10)));
        let mut old = saved(&reload(&w, base.clone()));
        old["settlement"]["zones"]["valley"]["tanks"] =
            json!({"15": {"id": "water", "amount": 40}});
        let mut loaded = base.clone();
        loaded
            .restore_snapshot(&serde_json::from_value(old).unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(loaded.sprinkler_tank(TANK), Some(("water", 50)));
        assert!(saved(&loaded)["settlement"]["zones"]["valley"]["tanks"].is_null());
        reload(&loaded, base);
    }
}

/// A pursuing actor has its own position. A pad must move that actor while
/// leaving the survivor and the next landing roll intact across reloads.
#[test]
fn utilities_telepad_moves_the_actual_monster() {
    let mut w = world(catalog(), "t_dirt", &[], 24);
    w.spawn_monster(BEYOND, "mon_zombie").unwrap();
    let base = w.clone();
    let trap = catalog().trap("tr_telepad").unwrap();
    let origin = w.zombies[0].position;
    assert_eq!(w.telepad(Some(0)), TrapEffect::Teleported);
    assert_ne!(w.zombies[0].position, origin);
    assert_eq!(w.player, START);
    assert!(w.trap_active(trap));
    let mut loaded = reload(&w, base);
    assert_eq!(loaded.telepad(Some(0)), w.telepad(Some(0)));
    assert_eq!(saved(&w), saved(&loaded));
}

/// Run the normal minute clock through a rainy spell, including a save on
/// the way. A second funnel under a roof must never fill its vessel.
#[test]
fn utilities_real_weather_reaches_only_unsheltered_funnels() {
    let d = catalog();
    let minute = 60 * MOVES_PER_TURN;
    let calendar = Calendar::default();
    let seed = (0..32768)
        .find(|&seed| {
            (0..=12).all(|i| {
                let weather = d.weather_at(calendar, seed, u64::from(minute) * i * 5);
                weather.rain && weather.precipitation >= 2 && !weather.acidic
            })
        })
        .unwrap();
    let mut w = world(d, "t_floor", &[(9, "t_dirt")], 7);
    w.environment = None;
    w.enable_environment(calendar, seed).unwrap();
    w.set_manual_pickup(true);
    let outside = w.place_single_by_id(EAST, "jerrycan").unwrap();
    let inside = w.place_single_by_id(BEYOND, "jerrycan").unwrap();
    let first = give(&mut w, "metal_funnel");
    let second = give(&mut w, "metal_funnel");
    let base = w.clone();
    w.deploy_trap(EAST, first, false).unwrap();
    w.apply(Action::Step(East));
    w.deploy_trap(BEYOND, second, false).unwrap();
    w.apply(Action::Step(crate::Direction::West));
    w.advance_time(minute * 30).unwrap();
    let mut resumed = reload(&w, base.clone());
    for game in [&mut w, &mut resumed] {
        game.advance_time(minute * 30).unwrap();
        assert!(game.contents(outside).is_some());
        assert!(game.contents(inside).is_none());
    }
    assert_eq!(saved(&w), saved(&resumed));
    reload(&w, base);
}

/// A working pad moves the weaver before contact. A blocked pad leaves
/// them on the silk. Reload before entry and check both clocks and deposits.
#[test]
fn telepad_web_contact_uses_the_final_square() {
    use crate::FieldKind::{Acid, Web};
    for open in [true, false] {
        let mut w = if open {
            world(catalog(), "t_floor", &[], 24)
        } else {
            world(
                catalog(),
                "t_floor",
                &[(0, "t_wall"), (3, "t_wall"), (6, "t_wall")],
                3,
            )
        };
        w.enable_needs().unwrap();
        w.enable_mutations(&["WEB_WEAVER"]).unwrap();
        w.enable_mutation_progression().unwrap();
        w.enable_mutation_powers().unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_web_fields().unwrap();
        let base = w.clone();
        deploy(&mut w, EAST, "telepad");
        w.use_mutation("WEB_WEAVER").unwrap();
        w.add_field(EAST, Web, 3).unwrap();
        w.add_field(EAST, Acid, 1).unwrap();
        let mut loaded = reload(&w, base.clone());
        for game in [&mut w, &mut loaded] {
            let before = game.elapsed_moves();
            assert_eq!(game.apply(Action::Step(East)), Outcome::Moved);
            assert_eq!(game.elapsed_moves() - before, 100);
            assert_eq!(game.trap_event().unwrap().outcome, TrapOutcome::Triggered);
            assert_eq!(game.player != EAST, open);
            assert_eq!(game.webbed(), if open { 0 } else { 3 });
            assert_eq!(game.field_at(EAST, Web), if open { 3 } else { 1 });
            assert_eq!(game.field_at(game.player, Web), 1);
            assert_eq!(game.field_at(EAST, Acid), 1);
            assert_eq!(game.damage_taken() == 0, open);
            assert_eq!(game.web_speed_penalty(), if open { 0 } else { 30 });
        }
        assert_eq!(saved(&w), saved(&loaded));
        reload(&w, base);
    }
}

/// A teleported pursuer leaves the source web for another actor. Let an
/// actual zombie walk onto the pad and compare its position after reload.
#[test]
fn telepad_web_contact_follows_the_surviving_monster() {
    use crate::FieldKind::Web;
    let mut w = trapped("tr_telepad", 8);
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_environment(Calendar::default(), 8).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_trap_deployment(catalog().recipe_catalog().unwrap())
        .unwrap();
    w.enable_trap_effects(0).unwrap();
    w.enable_web_fields().unwrap();
    w.spawn_monster(BEYOND, "mon_zombie").unwrap();
    let base = w.clone();
    w.add_field(EAST, Web, 1).unwrap();
    for _ in 0..5 {
        w.apply(Action::Wait);
        if w.trap_event().is_some() {
            break;
        }
    }
    assert_eq!(w.trap_event().unwrap().effect, Some(TrapEffect::Teleported));
    assert_ne!(w.monsters()[0].position, EAST);
    assert_eq!(w.monsters()[0].webbed(), 0);
    assert_eq!(w.field_at(EAST, Web), 1);
    reload(&w, base);
}

/// A nailboard cuts the survivor once. A web on that same square
/// slows the next action, and escaping must not trigger the board again.
#[test]
fn nailboard_web_contact_charges_separate_actions() {
    use crate::FieldKind::Web;
    let mut w = trapped("tr_nailboard", 8);
    w.enable_environment(Calendar::default(), 42).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    let base = w.clone();
    let mut plain = w.clone();
    w.add_field(EAST, Web, 1).unwrap();
    for game in [&mut plain, &mut w] {
        assert_eq!(game.apply(Action::Step(East)), Outcome::Moved);
        assert_eq!(game.trap_event().unwrap().outcome, TrapOutcome::Triggered);
        assert_eq!(game.elapsed_moves(), 100);
    }
    assert_eq!(w.damage_taken(), plain.damage_taken());
    assert_eq!(w.speed() + 20, plain.speed());
    assert_eq!(w.field_at(EAST, Web), 0);
    let mut resumed = reload(&w, base);
    for game in [&mut w, &mut resumed] {
        let moves = game.elapsed_cost(100);
        assert!(game.break_grab().unwrap());
        assert_eq!(game.elapsed_moves(), 100 + u64::from(moves));
        assert!(game.trap_event().is_none());
        assert_eq!(game.webbed(), 0);
        assert_eq!(game.player(), EAST);
    }
    assert_eq!(saved(&w), saved(&resumed));
}

/// The dissector kills the advancing zombie. The web should still cover
/// the trap because the zombie did not survive to contact the field.
#[test]
fn lethal_trap_does_not_spend_the_web() {
    use crate::FieldKind::Web;
    let mut w = trapped("tr_dissector", 8);
    w.enable_environment(Calendar::default(), 42).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    w.spawn_monster(BEYOND, "mon_zombie").unwrap();
    w.enable_lifecycle(42).unwrap();
    w.add_field(EAST, Web, 1).unwrap();
    for _ in 0..4 {
        w.apply(Action::Wait);
        if w.trap_event().is_some() {
            break;
        }
    }
    assert_eq!(w.kills(), 1);
    assert_eq!(w.corpses().next().unwrap().position, EAST);
    assert_eq!(w.field_at(EAST, Web), 1);
}

/// BN asks only whether a square has a trap: a funnel adds no comfort and
/// takes away the price of the bare ground. The test sleeps a naked survivor
/// on dirt before and after the funnel is there.
#[test]
fn a_trap_without_comfort_still_covers_the_ground() {
    let mut w = world(catalog(), "t_dirt", &[], 7);
    assert_eq!(w.sleep_comfort(), crate::Comfort::Uncomfortable);
    deploy(&mut w, EAST, "funnel");
    assert_eq!(
        w.apply(Action::Step(crate::Direction::East)),
        Outcome::Moved
    );
    assert_eq!(w.sleep_comfort(), crate::Comfort::Neutral);
}
