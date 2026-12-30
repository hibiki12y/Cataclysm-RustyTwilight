//! The carrier rules with numbers of BN, on the data of this checkout.
use std::sync::OnceLock;

use serde_json::{json, Value};

use super::*;
use crate::{
    catalog::checkout::{data, data_root},
    catalog::mods::ModIndex,
    Action, Catalog, MapSpec, MonsterAttitude, UseDenial, Wave, WorldSnapshot,
};

const HOME: Point = Point { x: 4, y: 4 };
const EAST: Point = Point { x: 5, y: 4 };
const WEST: Point = Point { x: 3, y: 4 };

fn floor(data: &'static Catalog) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": vec!["........."; 9], "fill_ter": "t_floor"}))
            .unwrap();
    World::new(spec.build(data).unwrap(), HOME).unwrap()
}

/// A new game of `wave` with the creatures around the survivor and the items
/// in the bag. The same call makes the world that opens its save.
fn yard(
    data: &'static Catalog,
    wave: Wave,
    creatures: &[(&str, Point)],
    items: &[&str],
) -> (World<'static>, Vec<u64>) {
    let mut w = floor(data);
    w.enable_wave(wave).unwrap();
    w.set_survivor(crate::Survivor::new(w.map.catalog()))
        .unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_lifecycle(7).unwrap();
    for &(id, at) in creatures {
        w.spawn_monster(at, id).unwrap();
    }
    let ids = items
        .iter()
        .map(|id| {
            let kind = data.item_kind(id).unwrap();
            w.give_starting_item(kind).unwrap()
        })
        .collect();
    (w, ids)
}

fn new_game(creatures: &[(&str, Point)], items: &[&str]) -> (World<'static>, Vec<u64>) {
    yard(data(), Wave::CURRENT, creatures, items)
}

/// The place of the carrier action among the actions of the item.
fn slot(w: &World<'_>, item: u64) -> usize {
    let found = w.item_uses().into_iter().find(|u| u.item == item);
    found.expect("a carrier row").slot
}

fn use_at(w: &mut World<'_>, item: u64, at: Point) -> CarrierReport {
    w.use_item_at(item, slot(w, item), at).unwrap()
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(mut fresh: World<'static>, saved: &Value) -> Result<World<'static>> {
    let saved: WorldSnapshot = serde_json::from_value(saved.clone())?;
    let data = fresh.map.catalog();
    fresh.restore_snapshot(&saved, |_| Ok(floor(data)))?;
    Ok(fresh)
}

fn denial(w: &World<'_>, item: u64) -> Option<CarrierDenial> {
    w.carrier_targets(item).err()
}

/// BN's sizes come from the volume of a species. Each carrier of the data
/// takes what its capacity allows, and a refusal changes nothing.
#[test]
fn each_carrier_takes_the_sizes_of_its_capacity() {
    for (id, size) in [
        ("mon_cat", CreatureSize::Tiny),
        ("mon_dog", CreatureSize::Small),
        ("mon_zombie", CreatureSize::Medium),
        ("mon_sheep", CreatureSize::Large),
    ] {
        let fits = |carrier: &str| {
            let (mut w, ids) = new_game(&[(id, EAST)], &[carrier]);
            assert_eq!(w.creature_size_of(&w.zombies[0]), size, "{id}");
            let before = save(&w);
            let fits = w.carrier_targets(ids[0]).is_ok();
            if !fits {
                assert_eq!(denial(&w, ids[0]), Some(CarrierDenial::TooBig));
                assert!(w.use_item_at(ids[0], 0, EAST).is_err());
                assert_eq!(save(&w), before);
            }
            fits
        };
        assert_eq!(fits("chicken_cage"), size <= CreatureSize::Tiny, "{id}");
        for carrier in ["pet_carrier", "pet_carrier_wooden", "petpack"] {
            assert_eq!(fits(carrier), size <= CreatureSize::Small, "{id} {carrier}");
        }
    }
    // The vehicle carriers only act as installed parts.
    let (w, ids) = new_game(&[("mon_cat", EAST)], &["livestock_carrier"]);
    assert!(w.item_uses().iter().all(|u| u.item != ids[0]));
}

fn mods(ids: &[&str]) -> Catalog {
    let root = data_root().join("mods");
    let index = ModIndex::discover(&root).unwrap();
    index.resolve(ids).unwrap().load_with_maps().unwrap().0
}

/// The dinosaur carriers name their action in a list and hold the largest
/// size. The backpack mod replaces the petpack and keeps action and size.
#[test]
fn mod_carriers_keep_action_and_capacity() {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let data = DATA.get_or_init(|| mods(&["DinoMod", "i_noencum_backpacks"]));
    for id in ["dino_carrier", "dino_carrier_wooden"] {
        let def = data
            .definition_for_item(data.item_kind(id).unwrap())
            .unwrap();
        assert_eq!(def.creature_capacity, Some(CreatureSize::Huge));
        assert!(def.uses.contains_key(CAPTURE));
    }
    let (mut w, ids) = yard(
        data,
        Wave::CURRENT,
        &[("mon_tyrannosaurus", EAST)],
        &["dino_carrier"],
    );
    w.zombies[0].hp = 1;
    assert_eq!(use_at(&mut w, ids[0], EAST).outcome, CarrierOutcome::Caught);
    let def = data
        .definition_for_item(data.item_kind("petpack").unwrap())
        .unwrap();
    assert_eq!(def.creature_capacity, Some(CreatureSize::Small));
}

/// `one_in( 10 * hp / hp_max )`, so below a fifth of its health a creature
/// cannot avoid the carrier.
#[test]
fn the_chance_to_avoid_follows_the_health() {
    let (mut w, ids) = new_game(&[("mon_dog", EAST)], &["pet_carrier"]);
    assert_eq!(w.zombies[0].max_hp(), 30);
    for (hp, one_in) in [
        (30, Some(10)),
        (29, Some(9)),
        (15, Some(5)),
        (6, Some(2)),
        (5, None),
        (1, None),
    ] {
        w.zombies[0].hp = hp;
        assert_eq!(w.carrier_targets(ids[0]).unwrap()[0].one_in, one_in, "{hp}");
    }
    let (mut w, ids) = new_game(&[("mon_dog_beagle", EAST)], &["pet_carrier"]);
    w.zombies[0].hp = 1;
    assert_eq!(w.carrier_targets(ids[0]).unwrap()[0].one_in, None);
}

/// A friend for now is always caught, at no cost and without a draw, as with
/// BN's `friendly != 0`.
#[test]
fn a_friend_is_caught_without_time_or_a_draw() {
    let (mut w, ids) = new_game(&[("mon_dog", EAST)], &["pet_carrier"]);
    w.zombies[0].timers.friendly_until = Some(6000);
    assert_eq!(w.carrier_targets(ids[0]).unwrap()[0].one_in, None);
    let report = use_at(&mut w, ids[0], EAST);
    assert_eq!((report.outcome, report.moves), (CarrierOutcome::Caught, 0));
    assert_eq!(w.elapsed_moves, 0);
    assert!(w.monsters().is_empty() && w.holds_animal(ids[0]));
    let report = use_at(&mut w, ids[0], WEST);
    assert_eq!(
        (report.outcome, report.moves),
        (CarrierOutcome::Released, 0)
    );
    assert_eq!(w.elapsed_moves, 0);
    assert_eq!(w.monsters()[0].position, WEST);
}

/// A wild dog at full health is caught once in ten tries. Only an escape
/// takes time, 100 moves.
#[test]
fn a_wild_creature_avoids_and_costs_one_turn() {
    let (w, ids) = new_game(&[("mon_dog", EAST)], &["pet_carrier"]);
    let mut caught = 0;
    for seed in 0..400 {
        let mut next = w.clone();
        // The draw is keyed by the clock.
        next.elapsed_moves = seed * 100;
        let report = use_at(&mut next, ids[0], EAST);
        if report.outcome == CarrierOutcome::Caught {
            caught += 1;
            assert_eq!((report.moves, next.elapsed_moves), (0, seed * 100));
        } else {
            assert_eq!(report.outcome, CarrierOutcome::Escaped);
            assert_eq!(report.moves, 100);
            assert_eq!(
                next.elapsed_moves,
                seed * 100 + u64::from(w.elapsed_cost(100))
            );
            assert!(!next.holds_animal(ids[0]));
        }
    }
    assert!((20..=60).contains(&caught), "{caught} of 400");
}

/// A creature that belongs to a job or a device stays outside, also a friend,
/// and the use list says why. BN would take it.
#[test]
fn a_bound_creature_is_refused_with_its_reason() {
    for bind in [(|m| m.hub_turret = true) as fn(&mut Monster<'_>), |m| {
        m.spawn_index = SlotRange::Packs.start()
    }] {
        let (mut w, ids) = new_game(&[("mon_dog", EAST)], &["pet_carrier"]);
        w.zombies[0].hp = 1;
        bind(&mut w.zombies[0]);
        assert_eq!(denial(&w, ids[0]), Some(CarrierDenial::Bound));
        let row = w.item_uses().into_iter().find(|u| u.item == ids[0]);
        assert_eq!(
            row.unwrap().denial,
            Some(UseDenial::Carrier(CarrierDenial::Bound))
        );
        assert!(w.use_item_at(ids[0], 0, EAST).is_err());
        assert!(!w.holds_animal(ids[0]));
    }
}

/// BN's countdowns stand still inside a carrier, and every end that had not
/// passed at the catch moves by the time inside.
#[test]
fn time_inside_does_not_run_down_the_clocks() {
    let (mut w, ids) = new_game(&[("mon_dog", EAST)], &["pet_carrier"]);
    w.advance_time(500).unwrap();
    let now = w.elapsed_moves;
    let dog = &mut w.zombies[0];
    dog.timers.down_until = now - 100;
    dog.timers.stunned_until = now + 200;
    dog.hp = 17;
    dog.bleeding = 1;
    dog.bleed_seconds = 100;
    let id = dog.spawn_index;
    w.contain(0, ids[0]).unwrap();
    let held = 360_000;
    w.advance_time(held).unwrap();
    let saved = save(&w);
    let mut back = load(new_game(&[("mon_dog", EAST)], &["pet_carrier"]).0, &saved).unwrap();
    assert_eq!(save(&back), saved);
    for w in [&mut w, &mut back] {
        use_at(w, ids[0], WEST);
        let dog = &w.zombies[0];
        assert_eq!(dog.spawn_index, id);
        assert_eq!((dog.hp, dog.bleeding, dog.bleed_seconds), (17, 1, 100));
        assert_eq!(dog.timers.stunned_until, now + 200 + u64::from(held));
        assert_eq!(dog.timers.down_until, now - 100);
        assert_eq!(dog.timers.held, u64::from(held));
    }
    assert_eq!(save(&back), save(&w));
}

/// The item weighs as much as it and the body of the creature. The volume
/// stays, and an empty twin of a stack stays light.
#[test]
fn an_occupied_carrier_weighs_as_both() {
    for (carrier, creature, mg) in [
        ("pet_carrier", "mon_dog_beagle", 11_000_000),
        ("petpack", "mon_cat", 5_316_000),
        ("pet_carrier", "mon_dog", 31_000_000),
    ] {
        let (mut w, ids) = new_game(&[(creature, EAST)], &[carrier]);
        let before = w.dimensions(w.instance(ids[0]).unwrap());
        w.zombies[0].hp = 1;
        use_at(&mut w, ids[0], EAST);
        let after = w.dimensions(w.instance(ids[0]).unwrap());
        assert_eq!(after, (mg, before.1), "{carrier} {creature}");
    }
    let (mut w, ids) = new_game(&[("mon_cat", EAST)], &["pet_carrier", "pet_carrier"]);
    w.zombies[0].hp = 1;
    use_at(&mut w, ids[0], EAST);
    assert_eq!(w.instance(ids[0]).unwrap().count, 1);
    assert_eq!(w.dimensions(w.instance(ids[0]).unwrap()).0, 5_000_000);
    assert!(!w.holds_animal(ids[1]));
    assert_eq!(w.dimensions(w.instance(ids[1]).unwrap()).0, 1_000_000);
    assert_eq!(w.item_uses().len(), 2);
}

/// The creature stays one member of the zone where it was caught. A release
/// in another zone moves it there, and a save keeps one copy at each step.
#[test]
fn a_creature_travels_to_another_zone_once() {
    let fresh = || new_game(&[("mon_dog", EAST)], &["pet_carrier"]);
    let count = |w: &World<'_>| w.every_creature_count();
    let (mut w, ids) = fresh();
    w.zombies[0].hp = 1;
    use_at(&mut w, ids[0], EAST);
    w.enter_zone("far", Some(floor(data()))).unwrap();
    w = load(fresh().0, &save(&w)).unwrap();
    assert_eq!((count(&w), w.monsters().len()), (1, 0));
    use_at(&mut w, ids[0], WEST);
    w = load(fresh().0, &save(&w)).unwrap();
    assert_eq!((count(&w), w.monsters().len()), (1, 1));
    w.enter_zone("valley", None).unwrap();
    assert_eq!((count(&w), w.monsters().len()), (1, 0));
    w.enter_zone("far", None).unwrap();
    use_at(&mut w, ids[0], WEST);
    w.enter_zone("valley", None).unwrap();
    w = load(fresh().0, &save(&w)).unwrap();
    use_at(&mut w, ids[0], EAST);
    w = load(fresh().0, &save(&w)).unwrap();
    assert_eq!((count(&w), w.monsters().len(), w.kills), (1, 1, 0));
}

impl World<'_> {
    fn every_creature_count(&self) -> usize {
        let parked = self.zones.parked.values().map(|z| z.monsters.len());
        self.zombies.len() + parked.sum::<usize>() + self.carriers.len()
    }
}

/// A creature spawned while another is inside takes a new number.
#[test]
fn a_new_creature_does_not_take_the_number_of_a_contained_one() {
    let (mut w, ids) = new_game(&[("mon_cat", WEST), ("mon_dog", EAST)], &["pet_carrier"]);
    w.zombies[1].hp = 1;
    let caught = w.zombies[1].spawn_index;
    use_at(&mut w, ids[0], EAST);
    w.spawn_monster(EAST, "mon_cat").unwrap();
    assert!(w.zombies[1].spawn_index > caught);
}

/// A release needs a square that the creature could stand on. An open pit
/// refuses a dog and not a cat, which is tiny.
#[test]
fn a_release_needs_a_square_to_stand_on() {
    let open = |creature: &str| {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".....", ".###.", ".#.P.", ".###.", "....."],
            "fill_ter": "t_floor",
            "terrain": {"#": "t_wall", "P": "t_pit"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 2, y: 2 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(w.map.catalog()))
            .unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_lifecycle(7).unwrap();
        w.spawn_monster(Point { x: 0, y: 0 }, creature).unwrap();
        let kind = data().item_kind("pet_carrier").unwrap();
        let item = w.give_starting_item(kind).unwrap();
        w.contain(0, item).unwrap();
        w.carrier_targets(item)
            .map(|t| t.into_iter().map(|t| t.at).collect::<Vec<_>>())
    };
    assert_eq!(open("mon_dog"), Err(CarrierDenial::NoRoom));
    assert_eq!(open("mon_cat"), Ok(vec![Point { x: 3, y: 2 }]));
}

/// A wielded carrier that the creature makes too heavy would need the hand of
/// the shield, so only a carrier in the pack takes it.
#[test]
fn a_shield_keeps_a_heavy_creature_out_of_a_wielded_carrier() {
    let (mut w, ids) = new_game(
        &[("mon_dog", EAST)],
        &["pet_carrier", "shield_wooden_large"],
    );
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.enable_martial_arts(0, &[]).unwrap();
    w.enable_martial_techniques().unwrap();
    w.enable_martial_selection().unwrap();
    w.enable_equipment_blocks().unwrap();
    w.apply(Action::ToggleInstance(ids[1]));
    w.apply(Action::ToggleInstance(ids[0]));
    assert_eq!(w.weapon_instance(), Some(ids[0]));
    assert!(w.hands_restricted());
    // The dog has walked while the hands were busy.
    w.zombies[0].position = EAST;
    assert_eq!(denial(&w, ids[0]), Some(CarrierDenial::TwoHanded));
    w.apply(Action::ToggleInstance(ids[0]));
    w.zombies[0].position = EAST;
    assert!(w.carrier_targets(ids[0]).is_ok());
}

/// A carrier that breaks lets its creature out next to the survivor. With no
/// free square the item stays.
#[test]
fn a_breaking_carrier_lets_the_creature_out() {
    let (mut w, ids) = new_game(&[("mon_cat", EAST)], &["pet_carrier"]);
    w.zombies[0].hp = 1;
    use_at(&mut w, ids[0], EAST);
    let mut free = w.clone();
    assert!(free.release_before_breaking(ids[0]));
    assert_eq!(free.monsters().len(), 1);
    assert!(!free.holds_animal(ids[0]));
    for d in Direction::ALL {
        let at = HOME.neighbor(d).unwrap();
        w.spawn_monster(at, "mon_zombie").unwrap();
    }
    assert_eq!(denial(&w, ids[0]), Some(CarrierDenial::NoRoom));
    assert!(!w.release_before_breaking(ids[0]));
    assert!(w.holds_animal(ids[0]));
}

/// Damaged saves are refused.
#[test]
fn a_damaged_carrier_save_is_refused() {
    let fresh = || new_game(&[("mon_dog", EAST)], &["pet_carrier", "chicken_cage"]);
    let (mut w, ids) = fresh();
    w.zombies[0].hp = 1;
    use_at(&mut w, ids[0], EAST);
    let saved = save(&w);
    assert!(load(fresh().0, &saved).is_ok());
    let refused = |edit: &dyn Fn(&mut Value)| {
        let mut bad = saved.clone();
        edit(&mut bad["zones"][0]["contained"]);
        assert!(
            load(fresh().0, &bad).is_err(),
            "{}",
            bad["zones"][0]["contained"]
        );
    };
    refused(&|c| c[0]["carrier"] = json!(99));
    refused(&|c| c[0]["carrier"] = json!(ids[1]));
    refused(&|c| c[0]["caught_at"] = json!(1));
    refused(&|c| {
        let twin = c[0].clone();
        c.as_array_mut().unwrap().push(twin);
    });
    let mut bad = saved.clone();
    let actor = bad["zones"][0]["contained"][0]["actor"].clone();
    bad["zones"][0]["monsters"] = json!([actor]);
    assert!(load(fresh().0, &bad).is_err());
}

/// A campaign of an earlier release has no carrier row, and saves what it saved
/// before.
#[test]
fn an_earlier_campaign_has_no_carrier() {
    let wave = Wave::of_release("0.209.0").unwrap();
    let (w, ids) = yard(data(), wave, &[("mon_dog", EAST)], &["pet_carrier"]);
    assert!(w.item_uses().iter().all(|u| u.item != ids[0]));
    let saved = save(&w);
    assert!(saved["zones"][0].get("contained").is_none());
    let (current, ids) = new_game(&[("mon_dog", EAST)], &["pet_carrier"]);
    let row = current.item_uses().into_iter().find(|u| u.item == ids[0]);
    assert_eq!(row.unwrap().denial, None);
    let (alone, ids) = new_game(&[], &["pet_carrier"]);
    let row = alone.item_uses().into_iter().find(|u| u.item == ids[0]);
    assert_eq!(
        row.unwrap().denial,
        Some(UseDenial::Carrier(CarrierDenial::NoCreature))
    );
}

/// A fire burns on whole seconds, and BN's durations stand still inside. A
/// stay of 104 moves keeps the fire on its seconds, with as many ticks to come.
#[test]
fn a_fire_keeps_its_phase_and_its_ticks() {
    let mut timers: crate::world::tactics::Timers =
        serde_json::from_value(json!({"ready": {}, "holding_until": 0, "burning_until": 3000}))
            .unwrap();
    timers.postpone(2450, 104);
    assert_eq!(timers.burning_until, 3100);
    timers.postpone(2600, 99);
    assert_eq!(timers.burning_until, 3100);
}

/// Every end of BN's countdowns that had not passed at the catch moves by the
/// time inside: attack cooldowns, friendship, orders, care, gun and state
/// clocks. The date of the last milking goes on.
#[test]
fn every_countdown_stands_still_and_dates_go_on() {
    let clocks = |a: u64, b: u64| {
        json!({
            "ready": {"bite": a, "grab": b}, "holding_until": 0,
            "sap_until": a, "stunned_until": a, "down_until": b,
            "friendly_until": a, "mount_wait": a, "stash_wait": a, "sheared_until": a,
            "pet_play": {"total": 0, "remaining": 0, "paused": false, "waiting_until": a},
            "pet_bond": {"level": 1, "until": a},
            "allegiance": {"friendly": true, "pet": 60, "paid_until": a},
            "care": {"fed_until": a, "tack": null, "tack_removed": false},
            "guns": {"gun": {"ready_at": a, "aimed_until": b, "disabled": false}},
            "udder": {"charges": 1, "last": 7},
            "state": {"attacks": {"SCRATCH": {"ready_at": a}}},
        })
    };
    let read = |v: Value| serde_json::from_value::<crate::world::tactics::Timers>(v).unwrap();
    let mut timers = read(clocks(2000, 900));
    timers.postpone(1000, 500);
    let mut expected = read(clocks(2500, 900));
    expected.held = 500;
    assert_eq!(timers, expected);
}

/// The time of a temporary friend stops inside and still runs out afterwards.
#[test]
fn friendship_stops_inside_and_still_ends() {
    let (mut w, ids) = new_game(&[("mon_dog", EAST)], &["pet_carrier"]);
    w.zombies[0].timers.friendly_until = Some(1000);
    use_at(&mut w, ids[0], EAST);
    w.advance_time(5000).unwrap();
    use_at(&mut w, ids[0], WEST);
    let left = w.temporary_friendship_moves(&w.zombies[0]);
    assert_eq!(left, Some(1000));
    w.advance_time(1100).unwrap();
    assert_eq!(w.temporary_friendship_moves(&w.zombies[0]), None);
}

/// Imported countdowns have no timer. They add the time spent inside, and one
/// that was not set stays unset.
#[test]
fn imported_countdowns_add_the_time_inside() {
    let (mut w, _) = new_game(&[("mon_dog", EAST)], &[]);
    let native = |wait: u32, fed: u32, paid: u32| {
        let mut n = json!({"position": {"x": 5, "y": 4}, "kind": "mon_dog", "speed": null,
            "credit": 0, "bleeding": 0, "bleed_seconds": 0, "stunned": 0, "downed": 0, "cooldowns": {},
            "disabled": [], "no_extra_death_drops": false, "items": [],
            "mood": {"friendly": false, "anger": 0, "morale": 0, "player_anger": 0}});
        if wait > 0 {
            n["ai_waiting"] = json!(wait);
            n["well_fed"] = json!(fed);
            n["paid_duration"] = json!(paid);
        }
        Some(std::sync::Arc::new(serde_json::from_value(n).unwrap()))
    };
    let dog = &mut w.zombies[0];
    dog.native = native(30, 40, 50);
    dog.timers.held = 777;
    assert_eq!(dog.original_wait(), 3777);
    assert_eq!(dog.well_fed_until(), 4777);
    assert_eq!(dog.allegiance().paid_until, Some(5777));
    dog.native = native(0, 0, 0);
    assert_eq!((dog.original_wait(), dog.well_fed_until()), (0, 0));
    assert_eq!(dog.allegiance().paid_until, None);
}

/// A save with a time inside carriers that no game can reach is refused, for a
/// creature on the map too.
#[test]
fn an_impossible_time_inside_is_refused() {
    let fresh = || new_game(&[("mon_dog", EAST)], &["pet_carrier"]).0;
    let mut w = fresh();
    // A creature without any clock saves no timers at all.
    w.zombies[0].timers.down_until = 1;
    let saved = save(&w);
    assert!(load(fresh(), &saved).is_ok());
    for held in [1, u64::MAX] {
        let mut bad = saved.clone();
        bad["zones"][0]["monsters"][0]["timers"]["held"] = json!(held);
        assert!(load(fresh(), &bad).is_err(), "{held}");
    }
}

/// BN sets a creature on sharp ground only while it attacks the survivor.
#[test]
fn a_creature_that_does_not_attack_avoids_sharp_ground() {
    let open = |creature: &str| {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".....", ".###.", ".#.S.", ".###.", "....."],
            "fill_ter": "t_floor",
            "terrain": {"#": "t_wall", "S": "t_window_frame"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 2, y: 2 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(w.map.catalog()))
            .unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_lifecycle(7).unwrap();
        w.spawn_monster(Point { x: 0, y: 0 }, creature).unwrap();
        let m = &w.zombies[0];
        let attacks = m.attitude(w.player) == MonsterAttitude::Attack;
        let careful = m.has_monster_flag("PATH_AVOID_DANGER_1");
        let kind = data().item_kind("pet_carrier").unwrap();
        let item = w.give_starting_item(kind).unwrap();
        w.contain(0, item).unwrap();
        (attacks, careful, w.carrier_targets(item).is_ok())
    };
    assert_eq!(open("mon_dog"), (false, true, false));
    assert_eq!(open("mon_fungal_wolf"), (true, true, true));
}

/// An adjacent creature hidden from sight must be excluded by both
/// `carrier_targets` and `carrier_refusal`.
#[test]
fn carrier_excludes_unseen_adjacent_creature() {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let cat = DATA.get_or_init(|| {
        let mut c = Catalog::load(&data_root().join("json")).unwrap();
        c.enable_implant_rules();
        c
    });
    let (mut w, ids) = yard(cat, Wave::CURRENT, &[("mon_cat", EAST)], &["pet_carrier"]);
    w.enable_senses(crate::Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    w.enable_surgery(&["bio_power_storage", "bio_blindfold"], 1000, 8)
        .unwrap();
    w.set_bionic("bio_blindfold", true).unwrap();
    assert!(!w.can_see(EAST));
    assert_eq!(w.carrier_targets(ids[0]), Err(CarrierDenial::NoCreature));
    assert_eq!(
        w.carrier_refusal(ids[0], EAST),
        Some(CarrierDenial::NoCreature)
    );
}

/// What: a carrier does not take a hallucination, and a game in which it did
/// opens with an empty carrier. Why: BN `critter_at` finds no hallucination,
/// and the save check refused such a carrier. How: look for a creature beside
/// the survivor, then put one into the save as 0.217.0 wrote it.
#[test]
fn a_hallucination_does_not_go_into_a_carrier() {
    let (mut w, items) = new_game(&[], &["pet_carrier"]);
    let index = w.spawn_hallucination("mon_cat", EAST).unwrap();
    let phantom = w.zombies[index].spawn_index;
    assert_eq!(w.carrier_targets(items[0]), Err(CarrierDenial::NoCreature));
    let open = save(&w);
    let (mut real, bags) = new_game(&[("mon_cat", EAST)], &["pet_carrier"]);
    real.zombies[0].timers.friendly_until = Some(u64::MAX);
    real.contain(0, bags[0]).unwrap();
    let caught = save(&real);

    let mut old = open.clone();
    let actor = old["zones"][0]["monsters"][0].take();
    assert_eq!(actor["slot"], json!(phantom));
    old["zones"][0]["monsters"] = json!([]);
    let mut inside = caught["zones"][0]["contained"][0].clone();
    inside["actor"] = actor;
    old["zones"][0]["contained"] = json!([inside]);
    let opened = load(new_game(&[], &["pet_carrier"]).0, &old).unwrap();
    assert!(opened.carried_creature(items[0]).is_none());
    assert!(opened.monsters().is_empty());
}
