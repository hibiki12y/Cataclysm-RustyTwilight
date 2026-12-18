//! Save and load through JSON before continuing the simulation. The second
//! world starts from the same scenario, without replaying a command history.

use std::path::Path;

use crt_core::{
    overmap::{Overmap, Site},
    Action::{
        Aim, Charge, Drop, Open, Pickup, Reload, SetShieldSide, Shoot, Step, Throw, ToggleInstance,
        Treat, Unload, Wait,
    },
    BodyPart, Catalog,
    Direction::East,
    InjuryKind, Item, MapSpec, Outcome, Point, Side, Survivor, World, WorldSnapshot,
};
use serde_json::{json, Value};

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn rows() -> Value {
    json!([
        {"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
        {"type":"terrain","id":"open","copy-from":"floor","close":"shut"},
        {"type":"terrain","id":"shut","copy-from":"floor","open":"open","move_cost":0},
        {"type":"GENERIC","id":"stone","weight":"300 g","volume":"250 ml","bashing":8},
        {"type":"GENERIC","id":"jar","weight":"200 g","volume":"500 ml","container_data":{
            "contains":"500 ml","seals":true,"watertight":true}},
        {"type":"COMESTIBLE","id":"water","phase":"liquid","weight":"250 g","volume":"250 ml"},
        {"type":"MONSTER","id":"dummy","hp":15,"speed":50,"melee_dice":1,"melee_dice_sides":3,
            "aggression":100,"vision_night":6,"flags":["IMMOBILE"],"death_drops":[{"item":"stone"}]},
        {"type":"MONSTER","id":"foe","copy-from":"dummy","flags":["SEES"],"hp":125},
        {"type":"TOOL","id":"bomb","weight":"100 g","volume":"50 ml",
            "use_action":{"type":"transform","active":true,"target":"active","target_charges":3}},
        {"type":"TOOL","id":"active","weight":"100 g","volume":"50 ml",
            "use_action":{"type":"explosion","explosion":{"damage":10,"radius":1}}},
        {"type":"GUN","id":"pistol","weight":"1 kg","volume":"1 L","ammo":"test","clip_size":4,
            "skill":"pistol","bashing":2,"dispersion":18,"recoil":30,"range":14,"reload":80},
        {"type":"AMMO","id":"round","ammo_type":"test","weight":"10 g","volume":"1 ml","count":6,
            "damage":{"damage_type":"bullet","amount":25,"armor_penetration":2},"recoil":120},
        {"type":"COMESTIBLE","id":"bandages","charges":3,"stack_size":9,
            "use_action":{"type":"heal","bandages_power":4,"bleed":1.0,"move_cost":300}},
        {"type":"MAGAZINE","id":"cell","ammo_type":"battery","capacity":100,
            "weight":"150 g","volume":"100 ml","flags":"RECHARGE"},
        {"type":"ARMOR","id":"shield_wooden","material_thickness":2,"covers":["arm_either"],"coverage":100},
    ])
}

fn catalog(extra: bool) -> Catalog {
    let mut rows = rows();
    if extra {
        rows.as_array_mut().unwrap().insert(
            0,
            json!({"type":"GENERIC","id":"a_added","weight":"1 g","volume":"1 ml"}),
        );
    }
    Catalog::from_json(&rows.to_string()).unwrap()
}

fn world<'a>(data: &'a Catalog, row: &str) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[row],"fill_ter":"floor","terrain":{"+":"shut"}
    }))
    .unwrap();
    World::new(spec.build(data).unwrap(), p(0)).unwrap()
}

fn arm(w: &mut World<'_>, data: &Catalog) {
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.seed_combat(42);
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn read(w: &World<'_>) -> WorldSnapshot {
    serde_json::from_slice(&bytes(w)).unwrap()
}

fn resume(w: &World<'_>, fresh: &mut World<'_>) {
    fresh
        .restore_snapshot(&read(w), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(w), bytes(fresh));
}

fn drill(data: &Catalog) -> World<'_> {
    let mut w = world(data, ".+......");
    arm(&mut w, data);
    w.set_charger(p(0)).unwrap();
    w.spawn_monster(p(3), "dummy").unwrap();
    w.spawn_monster(p(6), "dummy").unwrap();
    for id in ["pistol", "round", "bomb"] {
        w.give_starting_item(data.item_kind(id).unwrap()).unwrap();
    }
    w.wield_starting_item(1).unwrap();
    w.place_item_by_id(p(2), "stone", 3).unwrap();
    w
}

/// Preserve fractional recoil, time, wounds, a dead monster's loot and
/// a live grenade. Continue both copies through impact and the fuse deadline.
#[test]
fn aiming_and_delayed_explosions_continue_without_more_random_draws() {
    let data = catalog(false);
    let mut w = drill(&data);
    w.injure(BodyPart::LegL, 20).unwrap();
    assert_eq!(w.apply(Open(East)), Outcome::Opened);
    assert_eq!(w.apply(Reload), Outcome::Reloaded);
    for _ in 0..3 {
        assert_eq!(w.apply(Aim(p(3))), Outcome::Aimed);
    }
    let mut loaded = drill(&data);
    resume(&w, &mut loaded);
    for _ in 0..70 {
        if w.shot_preview(p(3)).unwrap().aim_cost == 0 {
            break;
        }
        assert_eq!(w.apply(Aim(p(3))), loaded.apply(Aim(p(3))));
    }
    for game in [&mut w, &mut loaded] {
        assert_eq!(game.apply(Shoot(p(3))), Outcome::Fired);
        assert_eq!(game.kills(), 1);
        assert_eq!(game.monsters()[0].position, p(6));
        assert_eq!(game.items_at(p(3)), [(data.item_kind("stone").unwrap(), 1)]);
    }
    assert_eq!(bytes(&w), bytes(&loaded));
    loaded = drill(&data);
    resume(&w, &mut loaded);
    assert_eq!(loaded.combat_report(), w.combat_report());
    assert_eq!(loaded.ranged_report(), w.ranged_report());
    assert_eq!(
        w.apply(Throw {
            id: 3,
            target: p(6)
        }),
        Outcome::Thrown
    );
    assert_eq!(w.active_explosives().len(), 1);
    loaded = drill(&data);
    resume(&w, &mut loaded);
    for step in [1, 99, 100, 100, 101] {
        w.advance_time(step).unwrap();
        loaded.advance_time(step).unwrap();
        assert_eq!(bytes(&w), bytes(&loaded));
    }
    assert!(loaded.active_explosives().is_empty());
}

/// Catalog indexes shift after an unrelated item is added. Stable BN ids
/// must still recover split batches, liquid children and a damaged weapon.
#[test]
fn reordered_catalog_and_parked_zones_restore_physical_items() {
    let a = catalog(false);
    let b = catalog(true);
    assert_ne!(a.item_kind("stone"), b.item_kind("stone"));
    fn valley(data: &Catalog) -> World<'_> {
        let mut w = world(data, ".+.....");
        w.set_charger(p(0)).unwrap();
        w.place_item_by_id(p(2), "stone", 3).unwrap();
        w.spawn_monster(p(6), "foe").unwrap();
        w
    }
    fn branch(data: &Catalog) -> World<'_> {
        let mut w = world(data, "....");
        let jar = w.place_single_by_id(p(1), "jar").unwrap();
        w.place_liquid(jar, data.item_kind("water").unwrap(), 2)
            .unwrap();
        w
    }
    let mut w = valley(&a);
    w.apply(Open(East));
    w.apply(Step(East));
    assert!(matches!(w.apply(Pickup(2)), Outcome::PickedUp(_)));
    assert!(matches!(w.apply(ToggleInstance(2)), Outcome::Wielded(_)));
    assert_eq!(w.damage_weapon(2), Some(false));
    w.enter_zone("lab", Some(branch(&a))).unwrap();
    w.advance_time(234).unwrap();
    let save = read(&w);
    assert_eq!(save.active_zone(), "lab");
    assert_eq!(save.visited_zones().collect::<Vec<_>>(), ["lab", "valley"]);
    assert_eq!(save.elapsed_moves(), w.elapsed_moves());
    let mut loaded = valley(&b);
    loaded
        .restore_snapshot(&save, |id| {
            assert_eq!(id, "lab");
            Ok(branch(&b))
        })
        .unwrap();
    assert_eq!(bytes(&w), bytes(&loaded));
    assert_eq!(loaded.contents(4).unwrap().id, 5);
    assert_eq!(
        loaded.contents(4).unwrap().kind,
        b.item_kind("water").unwrap()
    );
    for game in [&mut w, &mut loaded] {
        assert!(matches!(game.apply(Pickup(4)), Outcome::PickedUp(_)));
        game.enter_zone("valley", None).unwrap();
        assert_eq!(game.player(), p(1));
        assert!(game.near_charger());
        assert_eq!(game.map().at(p(1)).unwrap().terrain.id, "open");
        assert_eq!(game.weapon_condition(2).unwrap().damage, 1);
        assert_eq!(game.items_at(p(2))[0].1, 2);
        assert_eq!(game.contents(4).unwrap().charges, 2);
        assert_eq!(game.place_single_by_id(p(3), "stone").unwrap(), 6);
        game.advance_time(150).unwrap();
    }
    assert_eq!(bytes(&w), bytes(&loaded));
}

/// A save needs no work proportional to elapsed time. Advance beyond a
/// 32-bit clock with a terrain-only mission battery and continue immediately.
#[test]
fn long_games_have_constant_size_and_keep_a_64_bit_clock() {
    let data = catalog(false);
    let mut w = world(&data, "...");
    w.place_item(p(1), Item::Battery, 1).unwrap();
    let start = bytes(&w).len();
    w.advance_time(u32::MAX).unwrap();
    w.apply(Wait);
    assert!(w.elapsed_moves() > u64::from(u32::MAX));
    assert!(bytes(&w).len() < start + 32);
    let mut loaded = world(&data, "...");
    resume(&w, &mut loaded);
    assert_eq!(loaded.apply(Pickup(1)), Outcome::PickedUp(Item::Battery));
}

/// Mutate a valid JSON record one field at a time. Even a late failure in
/// equipment, world geometry, actor or report validation must roll back.
#[test]
fn invalid_state_is_rejected_before_replacing_the_recipient() {
    let data = catalog(false);
    let mut w = drill(&data);
    assert_eq!(w.apply(Open(East)), Outcome::Opened);
    assert_eq!(w.apply(Reload), Outcome::Reloaded);
    assert_eq!(w.apply(Aim(p(3))), Outcome::Aimed);
    let good = serde_json::to_value(read(&w)).unwrap();
    let mut recipient = drill(&data);
    let before = bytes(&recipient);
    for (path, replacement) in [
        ("/active", json!("missing")),
        ("/manual_pickup", json!(true)),
        ("/dangerous_pickups", json!(true)),
        ("/square_distance", json!(true)),
        ("/weapon_wear", json!("always")),
        ("/item_rules", json!(0)),
        ("/zones/0/player/x", json!(999)),
        ("/zones/0/paused_at", json!(0)),
        ("/zones/0/map/initial", json!(0)),
        ("/zones/0/map/changes/0/terrain", json!("floor")),
        ("/zones/0/map/changes/0/position/x", json!(8)),
        ("/zones/0/monsters/0/slot", json!(1)),
        ("/zones/0/monsters/0/hp", json!(16)),
        ("/zones/0/monsters/0/position/x", json!(0)),
        ("/zones/0/monsters/0/credit", json!(u64::MAX)),
        ("/zones/0/monsters/0/rules", json!(0)),
        ("/zones/0/ground/0/object/id", json!(3)),
        ("/zones/0/ground/0/object/count", json!(0)),
        ("/zones/0/ground/0/object/position/x", json!(999)),
        ("/inventory/last_id", json!(2)),
        ("/inventory/carried/0/object/kind", json!("missing")),
        ("/inventory/carried/0/load/1", json!(5)),
        ("/inventory/carried/1/loose", json!(0)),
        ("/inventory/weapon", json!(6)),
        ("/inventory/worn", json!([1])),
        ("/ranged/aim/x", json!(0)),
        ("/ranged/recoil", json!(f64::NAN.to_bits())),
        ("/survivor/stamina", json!(u32::MAX)),
        ("/injuries/parts/0/max_hp", json!(0)),
        ("/injuries/parts/0/bandaged", json!(true)),
        ("/hp", json!(0)),
        ("/kills", json!(1)),
    ] {
        let mut invalid = good.clone();
        *invalid
            .pointer_mut(path)
            .unwrap_or_else(|| panic!("missing {path}")) = replacement;
        let save: WorldSnapshot = serde_json::from_value(invalid).unwrap();
        assert!(
            recipient
                .restore_snapshot(&save, |_| unreachable!())
                .is_err(),
            "{path}"
        );
        assert_eq!(bytes(&recipient), before, "{path}");
    }
}

/// Load a parked BN prison after firing one round and dropping a loaded gun.
/// Return to the prison, recover the same magazine and check its remaining load.
#[test]
fn a_real_encounter_keeps_installed_magazines_and_worn_gear() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (data, maps) = Catalog::load_with_maps(&path).unwrap();
    let region = Overmap::new(42);
    let start = region.landmark(Site::Shelter).unwrap();
    let valley = || {
        let mut w = World::new(region.generate(&data).unwrap(), start).unwrap();
        arm(&mut w, &data);
        w
    };
    let encounter = |id: &str| World::from_encounter(maps.build_populated(&data, id, 42)?, 42);
    let mut w = valley();
    let id = "prison_1_b_9_hidden";
    for kind in ["glock_19", "glockmag", "9mm", "jacket_leather"] {
        w.give_starting_item(data.item_kind(kind).unwrap()).unwrap();
    }
    w.wield_starting_item(1).unwrap();
    assert_eq!(w.apply(ToggleInstance(4)), Outcome::Worn(Item::Jacket));
    assert_eq!(w.apply(Reload), Outcome::Reloaded);
    assert_eq!(
        w.apply(Shoot(start.neighbor(East).unwrap())),
        Outcome::Fired
    );
    let mut loaded = valley();
    resume(&w, &mut loaded);
    w.enter_zone(id, Some(encounter(id).unwrap())).unwrap();
    let at = w.player();
    assert!(matches!(
        w.apply(Drop {
            id: 1,
            count: 1,
            position: at
        }),
        Outcome::Dropped(_)
    ));
    w.enter_zone("valley", None).unwrap();
    loaded = valley();
    loaded.restore_snapshot(&read(&w), encounter).unwrap();
    assert_eq!(bytes(&w), bytes(&loaded));
    assert!(loaded.instance(1).is_none());
    assert_eq!(loaded.armor_instance(), Some(4));
    assert_eq!(loaded.loose_rounds(3), Some(35));
    for game in [&mut w, &mut loaded] {
        game.enter_zone(id, None).unwrap();
        assert_eq!(game.ranged_weapon(1).unwrap().magazine_id, Some(2));
        assert!(matches!(game.apply(Pickup(1)), Outcome::PickedUp(_)));
        assert!(matches!(game.apply(ToggleInstance(1)), Outcome::Wielded(_)));
        assert_eq!(game.apply(Unload), Outcome::Unloaded);
        assert_eq!(
            game.magazine_load(2),
            Some((data.item_kind("9mm").unwrap(), 14))
        );
    }
    assert_eq!(bytes(&w), bytes(&loaded));
}

/// A new zone introduces both a liquid and pending death loot. Changing
/// either item's mass must reject the load, even after leaving that zone.
#[test]
fn local_items_and_unclaimed_loot_bind_their_resolved_rules() {
    fn branch(data: &Catalog) -> World<'_> {
        let mut w = world(data, "....");
        w.spawn_monster(p(3), "dummy").unwrap();
        let jar = w.place_single_by_id(p(1), "jar").unwrap();
        w.place_liquid(jar, data.item_kind("water").unwrap(), 2)
            .unwrap();
        w
    }
    let data = catalog(false);
    let mut w = world(&data, "...");
    w.enter_zone("store", Some(branch(&data))).unwrap();
    w.enter_zone("valley", None).unwrap();
    let save = read(&w);
    for kind in ["water", "stone"] {
        let mut records = rows();
        let entry = records
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|v| v["id"] == kind)
            .unwrap();
        entry["weight"] = json!("777 g");
        let changed = Catalog::from_json(&records.to_string()).unwrap();
        let mut fresh = world(&changed, "...");
        let error = fresh
            .restore_snapshot(&save, |_| Ok(branch(&changed)))
            .unwrap_err();
        assert!(error.to_string().contains("item rules"), "{error:#}");
        assert_eq!(fresh.visited_zones().count(), 1);
    }
}

/// A bandage's treatment priority is derived from its remaining lifetime.
/// Verify the restored dressing and the actual occupied shield side, then
/// let fractional time cross the five-minute recovery boundary.
#[test]
fn dressings_shields_and_charged_cells_keep_their_individual_state() {
    let data = catalog(false);
    let fresh = || {
        let mut game = world(&data, "....");
        arm(&mut game, &data);
        game.set_charger(p(0)).unwrap();
        game.place_item(p(1), Item::Bandage, 3).unwrap();
        game.place_item_by_id(p(1), "cell", 3).unwrap();
        game.place_single_by_id(p(1), "shield_wooden").unwrap();
        game
    };
    let mut w = fresh();
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    assert!(matches!(w.apply(ToggleInstance(5)), Outcome::Worn(_)));
    assert_eq!(
        w.apply(SetShieldSide(5, Side::Right)),
        Outcome::ShieldSide(Side::Right)
    );
    assert_eq!(w.apply(Charge { id: 3, amount: 42 }), Outcome::Charged(42));
    w.injure_with(BodyPart::ArmL, 18, InjuryKind::Cut).unwrap();
    assert_eq!(w.apply(Treat(BodyPart::ArmL)), Outcome::Bandaged);
    w.injure(BodyPart::ArmL, 10).unwrap();
    assert!(w.injuries().unwrap().part(BodyPart::ArmL).needs_treatment());
    let mut loaded = fresh();
    resume(&w, &mut loaded);
    assert_eq!(loaded.injuries(), w.injuries());
    assert_eq!(loaded.instance(1).unwrap().count, 2);
    assert_eq!(
        [2, 3, 4].map(|id| loaded.battery(id).unwrap().charges),
        [0, 42, 0]
    );
    assert_eq!(loaded.shield_side(), Some(Side::Right));
    for game in [&mut w, &mut loaded] {
        game.advance_time(29_999 - game.elapsed_moves() as u32)
            .unwrap();
        game.advance_time(1).unwrap();
        assert_eq!(game.apply(Treat(BodyPart::ArmL)), Outcome::Bandaged);
    }
    assert_eq!(bytes(&w), bytes(&loaded));
}

/// Repeated bites in a limb can kill the survivor through infection. A
/// snapshot at either side of the fatal second must preserve the outcome.
#[test]
fn an_infection_keeps_its_rng_and_a_fatal_screen_stays_fatal() {
    let data = catalog(false);
    let fresh = || {
        let mut game = world(&data, "....");
        arm(&mut game, &data);
        game
    };
    let mut w = fresh();
    for _ in 0..10 {
        w.injure_with(BodyPart::ArmR, 1, InjuryKind::Bite).unwrap();
    }
    w.advance_time(100).unwrap();
    for _ in 0..58 {
        w.injure_with(BodyPart::ArmR, 1, InjuryKind::Bite).unwrap();
    }
    assert!(w.injuries().unwrap().part(BodyPart::ArmR).infected);
    let mut loaded = fresh();
    resume(&w, &mut loaded);
    for game in [&mut w, &mut loaded] {
        game.advance_time(1_000_000).unwrap();
        assert_eq!((game.hp(), game.elapsed_moves()), (0, 200));
    }
    assert_eq!(bytes(&w), bytes(&loaded));
    loaded = fresh();
    resume(&w, &mut loaded);
    assert_eq!(loaded.apply(Wait), Outcome::Blocked);
}

/// A compact interval reserves every id in a stack. Check interior collisions
/// in a parked zone, aggregate u16 overflow and a range past the end of u64
/// without allocating one entry per physical id.
#[test]
fn stack_ids_are_disjoint_across_all_zones() {
    let data = catalog(false);
    let fresh = || world(&data, "...");
    let mut w = fresh();
    w.place_item_by_id(p(1), "stone", 65_534).unwrap();
    let mut lab = fresh();
    lab.place_single_by_id(p(1), "stone").unwrap();
    w.enter_zone("lab", Some(lab)).unwrap();
    let good = serde_json::to_value(read(&w)).unwrap();
    let mut loaded = fresh();
    loaded.restore_snapshot(&read(&w), |_| Ok(fresh())).unwrap();
    assert_eq!(loaded.items_at(p(1))[0].1, 1);
    loaded.enter_zone("valley", None).unwrap();
    assert_eq!(loaded.items_at(p(1))[0].1, 65_534);
    for (first, count) in [(200, 1), (65_535, 2), (u64::MAX, 2)] {
        let mut bad = good.clone();
        bad["inventory"]["last_id"] = json!(u64::MAX);
        let record = &mut bad["zones"][0]["ground"][0]["object"];
        record["id"] = json!(first);
        record["count"] = json!(count);
        let bad = serde_json::from_value(bad).unwrap();
        let mut recipient = fresh();
        assert!(recipient.restore_snapshot(&bad, |_| Ok(fresh())).is_err());
        assert_eq!(bytes(&recipient), bytes(&fresh()));
    }
}

/// Round-trip each playable BN map after its monsters have moved. Advance
/// another turn to compare the next pursuit, attacks and random draws, too.
#[test]
#[ignore = "extended release check for live snapshots on every BN encounter"]
fn snapshot_encounter_sweep() {
    sweep(false);
}

/// Exercise perception and metabolism against every playable encounter.
/// A second turn checks that restored scent and noise do not change pursuit.
#[test]
#[ignore = "extended release check for survival and perception in every BN encounter"]
fn snapshot_perception_sweep() {
    sweep(true);
}

fn sweep(perception: bool) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (data, maps) = Catalog::load_with_maps(&path).unwrap();
    let mut playable = 0;
    let mut largest = 0;
    for id in maps.ids() {
        let generated = maps.build_populated(&data, id, 42).unwrap();
        if !generated
            .spawns
            .iter()
            .any(|s| s.kind == crt_core::SpawnKind::Monster)
        {
            continue;
        }
        // The regular encounter sweep checks all three solid rock maps.
        if ["necropolis_b_67", "necropolis_b_7", "necropolis_b_77"].contains(&id) {
            continue;
        }
        let mut original =
            World::from_encounter(generated, 42).unwrap_or_else(|e| panic!("{id}: {e:#}"));
        arm(&mut original, &data);
        if perception {
            original.enable_needs().unwrap();
            original
                .enable_senses(crt_core::Calendar::new(0, 0, 30).unwrap())
                .unwrap();
        }
        let mut restored = original.clone();
        if perception {
            original.apply(crt_core::Action::Shout);
        }
        for _ in 0..if perception { 1 } else { 3 } {
            original.apply(Wait);
        }
        let saved = bytes(&original);
        largest = largest.max(saved.len());
        let state = serde_json::from_slice(&saved).unwrap();
        restored
            .restore_snapshot(&state, |_| unreachable!())
            .unwrap_or_else(|e| panic!("{id}: {e:#}"));
        assert!(saved == bytes(&restored), "{id}: load changed the world");
        assert_eq!(original.apply(Wait), restored.apply(Wait), "{id}");
        assert!(
            bytes(&original) == bytes(&restored),
            "{id}: next turn diverged"
        );
        playable += 1;
    }
    assert!(playable > 0);
    eprintln!("round-tripped {playable} encounters, largest world {largest} bytes");
}
