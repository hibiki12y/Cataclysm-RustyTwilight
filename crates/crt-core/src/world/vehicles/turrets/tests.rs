//! The parts of the turret rules that only the crate can reach, with the BN
//! data itself.
use super::{TurretFault, TurretPost, TurretRef};
use crate::{vehicles::VehicleCatalog, Catalog, MapSpec, Point, Survivor, Wave, World};
use crate::{Calendar, Direction::East};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

const AT: TurretRef = TurretRef {
    vehicle: 1,
    part: 3,
};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_for_mission(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}

fn yard() -> World<'static> {
    park("TURRET_MOUNT")
}

/// The m249 on a mount with these flags, three squares from the survivor.
fn park(flag: &str) -> World<'static> {
    let flags: Vec<_> = flag.split(' ').collect();
    let cars = json!([
        {"type":"vehicle_part","id":"frame","item":"frame","location":"structure","symbol":"+",
            "durability":100,"flags":["MOUNTABLE","INITIAL_PART"]},
        {"type":"vehicle_part","id":"mount","item":"turret_mount","location":"center","symbol":"+",
            "durability":100,"flags":flags},
        {"type":"vehicle_part","id":"m249","item":"m249","location":"on_turret","symbol":"+",
            "durability":100,"flags":["TURRET"]},
        {"type":"vehicle","id":"rig","name":"rig","parts":[
            {"x":0,"y":0,"parts":["frame"]},
            {"x":1,"y":0,"parts":["frame","mount","m249"]}]}
    ]);
    let cars = VehicleCatalog::from_json(&cars.to_string()).unwrap();
    let map: MapSpec =
        serde_json::from_value(json!({"fill_ter":"t_floor","rows":vec![".".repeat(20); 9]}))
            .unwrap();
    let at = Point { x: 2, y: 4 };
    let mut w = World::new(map.build(data()).unwrap(), at).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w.enable_vehicles(&cars, Calendar::default()).unwrap();
    w.spawn_vehicle("rig", Point { x: 3, y: 4 }, East, 0)
        .unwrap();
    w
}

/// The vehicle import fills a turret by BN `ammo_set`: the default magazine
/// of the gun, and no more rounds than it holds (belt223: 200).
#[test]
fn an_imported_load_is_cut_to_the_magazine() {
    let round = data().item_kind("223").unwrap();
    for (wanted, held) in [(150, 150), (1000, 200)] {
        let mut w = yard();
        assert_eq!(w.load_turret(AT, round, wanted).unwrap(), held);
        let view = w.turret(AT).unwrap();
        assert_eq!((view.rounds, view.capacity), (u64::from(held), 200));
        assert_eq!(view.ready, None);
    }
}

/// A carried gun moves into the mount and keeps its identity.
#[test]
fn a_carried_gun_can_be_mounted() {
    let mut w = yard();
    assert_eq!(w.turret(AT).unwrap().ready, Some(TurretFault::NoAmmo));
    w.give_starting_item(data().item_kind("m249").unwrap())
        .unwrap();
    let gun = w.instances().next().unwrap().id;
    w.mount_gun(AT, gun).unwrap();
    assert!(w.instance(gun).is_none());
    assert_eq!(w.cargo_item(gun).map(|i| i.kind), data().item_kind("m249"));
    assert!(w.mount_gun(AT, gun).is_err());
}

/// Every turret part of BN names a gun that a turret can fire.
#[test]
fn every_turret_part_of_bn_has_gun_rules() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let cars = VehicleCatalog::load(&root).unwrap();
    let mut seen = 0;
    for (id, part) in cars.parts() {
        if !part.flags.contains("TURRET") {
            continue;
        }
        seen += 1;
        let kind = data().item_kind(&part.item);
        let gun = kind.and_then(|k| data().mounted_gun(k));
        assert!(gun.is_some(), "{id}: {}", part.item);
    }
    assert_eq!(seen, 62);
}

/// By hand the survivor stands on the turret and shoots it like a rifle held
/// in the hands: BN's 75 moves without rifle skill, and no weapon of his own.
/// Walking onto a vehicle is not possible yet, so the test places him there.
#[test]
fn a_manual_turret_is_fired_by_hand_from_its_square() {
    let stand = |items: &[&str]| {
        let mut w = park("TURRET_MOUNT MANUAL");
        for id in items {
            w.give_starting_item(data().item_kind(id).unwrap()).unwrap();
        }
        w.player = Point { x: 4, y: 4 };
        w
    };
    let mut w = stand(&["belt223", "223"]);
    w.reload_turret(AT).unwrap();
    assert_eq!(w.turret(AT).unwrap().post, Ok(TurretPost::Hand));
    let target = Point { x: 12, y: 4 };
    assert_eq!(w.turret_preview(AT, target).unwrap().move_cost, 75);
    let start = w.elapsed_moves();
    assert_eq!(w.fire_turret(AT, target).unwrap().shots[0].fired, 4);
    assert_eq!(w.elapsed_moves() - start, 75);

    let mut armed = stand(&["knife_combat", "belt223", "223"]);
    let bat = armed.instances().next().unwrap().id;
    armed.wield_starting_item(bat).unwrap();
    armed.reload_turret(AT).unwrap();
    assert_eq!(armed.fire_turret(AT, target), Err(TurretFault::ArmedHands));
    w.player = Point { x: 2, y: 4 };
    assert_eq!(w.fire_turret(AT, target), Err(TurretFault::HandOnly));
}

/// What: an imported BN ballistic turret whose ammunition sits in
/// `part.contents` reports its loaded count, ammo kind, range, and ready state
/// before issuing a physical gun, clamps to magazine capacity, and migrates
/// the consumed rounds out of `part.contents` on first mutation (fire / mode
/// switch / unload) with zero duplication.
/// Why: `play-crt-2` `BUG-04` (`m249`/`m240`/`m2browning`/`mark19` showed `0/200`).
/// How: populate `part.contents` on an unissued `m249` with 500 `556` rounds,
/// inspect `turret(AT)`, fire once, check remaining rounds and `contents`, and
/// round-trip `snapshot`/`restore_snapshot`.
#[test]
fn imported_part_contents_ammo_is_visible_and_migrates_once() {
    let mut w = yard();
    w.vehicle_mut(AT.vehicle).parts[AT.part]
        .contents
        .push(crate::vehicles::PartContent {
            id: "556".into(),
            charges: 500,
        });
    let view = w.turret(AT).unwrap();
    assert_eq!((view.rounds, view.capacity), (200, 200));
    assert_eq!(view.ammo, data().item_kind("556"));
    assert!(view.range > 0);
    assert_eq!(view.ready, None);

    // Firing from the turret square issues the gun, migrates 200 rounds into
    // `belt223`, leaves 300 excess in `part.contents`, and consumes 4 fired.
    w.player = Point { x: 4, y: 4 };
    let shot = w.fire_turret(AT, Point { x: 12, y: 4 }).unwrap();
    assert_eq!(shot.shots[0].fired, 4);
    let after = w.turret(AT).unwrap();
    assert_eq!((after.rounds, after.capacity), (196, 200));
    let part = &w.vehicle(AT.vehicle).unwrap().parts[AT.part];
    assert!(part.systems.turret.is_some());
    assert_eq!(
        part.contents,
        [crate::vehicles::PartContent {
            id: "556".into(),
            charges: 300
        }]
    );

    let snap = w.snapshot().unwrap();
    let mut reloaded = yard();
    reloaded
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(reloaded.turret(AT).unwrap().rounds, 196);
    assert_eq!(
        reloaded.vehicle(AT.vehicle).unwrap().parts[AT.part].contents,
        [crate::vehicles::PartContent {
            id: "556".into(),
            charges: 300
        }]
    );

    // Switching mode/unloading an unissued turret with <= capacity drains
    // `part.contents` completely so removing the part never duplicates ammo.
    let mut exact = yard();
    exact.vehicle_mut(AT.vehicle).parts[AT.part]
        .contents
        .push(crate::vehicles::PartContent {
            id: "556".into(),
            charges: 137,
        });
    exact.player = Point { x: 4, y: 4 };
    exact.unload_turret(AT).unwrap();
    assert_eq!(exact.turret(AT).unwrap().rounds, 0);
    assert!(exact.vehicle(AT.vehicle).unwrap().parts[AT.part]
        .contents
        .is_empty());
    let snap2 = exact.snapshot().unwrap();
    let mut reloaded2 = yard();
    reloaded2
        .restore_snapshot(&snap2, |_| unreachable!())
        .unwrap();
    assert_eq!(reloaded2.turret(AT).unwrap().rounds, 0);
    assert!(reloaded2.vehicle(AT.vehicle).unwrap().parts[AT.part]
        .contents
        .is_empty());

    // A smaller compatible magazine in `part.contents` clamps capacity to that
    // magazine (no overfill), consumes the magazine entry on migration, and
    // round-trips cleanly through `snapshot`/`restore_snapshot`.
    let mut small = yard();
    small.vehicle_mut(AT.vehicle).parts[AT.part]
        .contents
        .extend([
            crate::vehicles::PartContent {
                id: "stanag30".into(),
                charges: 1,
            },
            crate::vehicles::PartContent {
                id: "556".into(),
                charges: 137,
            },
        ]);
    let small_view = small.turret(AT).unwrap();
    assert_eq!((small_view.rounds, small_view.capacity), (30, 30));
    assert_eq!(small_view.ammo, data().item_kind("556"));
    small.player = Point { x: 4, y: 4 };
    small.unload_turret(AT).unwrap();
    assert_eq!(small.turret(AT).unwrap().rounds, 0);
    assert_eq!(
        small.vehicle(AT.vehicle).unwrap().parts[AT.part].contents,
        [crate::vehicles::PartContent {
            id: "556".into(),
            charges: 107
        }]
    );
    let snap3 = small.snapshot().unwrap();
    let mut reloaded3 = yard();
    reloaded3
        .restore_snapshot(&snap3, |_| unreachable!())
        .unwrap();
    assert_eq!(
        reloaded3.vehicle(AT.vehicle).unwrap().parts[AT.part].contents,
        [crate::vehicles::PartContent {
            id: "556".into(),
            charges: 107
        }]
    );
}

/// What: `stock_turrets` skips destroyed turret mounts (`hp == 0`) and
/// `load_turret` refuses to load them (`#484`).
/// Why: generated Humvees with a broken `mounted_m240` received a gun item and
/// immediately wrote unloadable turn-zero Overrun saves.
/// How: build a rig with `"ammo": 100`, break the turret mount, run
/// `stock_turrets` and `load_turret`, and assert no gun attaches and reload works.
#[test]
fn stock_turrets_skips_broken_turret_mounts() {
    let cars = json!([
        {"type":"vehicle_part","id":"frame","item":"frame","location":"structure","symbol":"+",
            "durability":100,"flags":["MOUNTABLE","INITIAL_PART"]},
        {"type":"vehicle_part","id":"mount","item":"turret_mount","location":"center","symbol":"+",
            "durability":100,"flags":["TURRET_MOUNT"]},
        {"type":"vehicle_part","id":"m249","item":"m249","location":"on_turret","symbol":"+",
            "durability":100,"flags":["TURRET"]},
        {"type":"vehicle","id":"rig","name":"rig","parts":[
            {"x":0,"y":0,"parts":["frame"]},
            {"x":1,"y":0,"parts":["frame","mount",{"part":"m249","ammo":100,"ammo_types":["556"],"ammo_qty":[10,10]}]}]}
    ]);
    let cars = VehicleCatalog::from_json(&cars.to_string()).unwrap();
    let map: MapSpec =
        serde_json::from_value(json!({"fill_ter":"t_floor","rows":vec![".".repeat(20); 9]}))
            .unwrap();
    let mut w = World::new(map.build(data()).unwrap(), Point { x: 2, y: 4 }).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_vehicles(&cars, Calendar::default()).unwrap();
    let id = w
        .spawn_vehicle("rig", Point { x: 4, y: 4 }, East, 0)
        .unwrap();
    w.vehicle_mut(id).parts[AT.part].hp = 0;

    w.stock_turrets(&[id], 42).unwrap();
    assert!(w.vehicle(id).unwrap().parts[AT.part]
        .systems
        .turret
        .is_none());

    let round = data().item_kind("556").unwrap();
    assert!(w
        .load_turret(AT, round, 10)
        .expect_err("broken turret must refuse loading")
        .to_string()
        .contains("broken turret"));

    let snap = w.snapshot().unwrap();
    let mut reloaded = World::new(map.build(data()).unwrap(), Point { x: 2, y: 4 }).unwrap();
    reloaded.set_survivor(Survivor::new(data())).unwrap();
    reloaded.enable_wave(Wave::CURRENT).unwrap();
    reloaded.enable_injuries().unwrap();
    reloaded.enable_combat().unwrap();
    reloaded.enable_ranged().unwrap();
    reloaded
        .enable_vehicles(&cars, Calendar::default())
        .unwrap();
    reloaded
        .restore_snapshot(&snap, |_| unreachable!())
        .expect("broken empty turret must reload");
}

/// What: restoring an older save whose destroyed turret (`hp == 0`) still holds
/// a valid gun discards the gun and clears `systems.turret` cleanly (including
/// in an inactive parked area), while still rejecting tampered gun references
/// (`#484`).
/// Why: affected Overrun and neighboring-road saves failed restore with
/// `gun on a part that is no working turret`.
/// How: load `AT`, set `hp = 0`, verify restore clears the mount and allows a
/// clean re-save (also in a parked zone), then tamper the gun kind and verify
/// restore still rejects it.
#[test]
fn restore_recovers_legacy_broken_stocked_turret_and_rejects_tampered() {
    let mut w = yard();
    let round = data().item_kind("556").unwrap();
    w.load_turret(AT, round, 20).unwrap();
    assert!(w.vehicle(AT.vehicle).unwrap().parts[AT.part]
        .systems
        .turret
        .is_some());
    let gun_id = w.vehicle(AT.vehicle).unwrap().parts[AT.part]
        .systems
        .turret
        .as_ref()
        .unwrap()
        .gun;
    w.vehicle_mut(AT.vehicle).parts[AT.part].hp = 0;

    let snap = w.snapshot().unwrap();
    let mut recovered = yard();
    recovered
        .restore_snapshot(&snap, |_| unreachable!())
        .expect("legacy broken stocked turret must recover");
    assert!(recovered.vehicle(AT.vehicle).unwrap().parts[AT.part]
        .systems
        .turret
        .is_none());
    assert!(recovered.cargo_item(gun_id).is_none());
    let resaved = recovered.snapshot().unwrap();
    yard()
        .restore_snapshot(&resaved, |_| unreachable!())
        .unwrap();

    // Also recover when the broken stocked turret sits in an inactive parked area.
    let map: MapSpec =
        serde_json::from_value(json!({"fill_ter":"t_floor","rows":vec![".".repeat(20); 9]}))
            .unwrap();
    let mut away = w.clone();
    away.enter_zone(
        "other",
        Some(World::new(map.build(data()).unwrap(), Point { x: 2, y: 4 }).unwrap()),
    )
    .unwrap();
    let away_snap = away.snapshot().unwrap();
    let mut recovered_away = yard();
    recovered_away
        .restore_snapshot(&away_snap, |id| {
            assert_eq!(id, "other");
            Ok(World::new(map.build(data()).unwrap(), Point { x: 2, y: 4 }).unwrap())
        })
        .expect("inactive parked broken stocked turret must recover");
    assert!(recovered_away.vehicle(AT.vehicle).unwrap().parts[AT.part]
        .systems
        .turret
        .is_none());

    // A tampered gun reference (missing or wrong item id) must still fail restore.
    let mut tampered = serde_json::to_value(&snap).unwrap();
    let gun_field = tampered
        .pointer_mut("/vehicles/vehicles/0/parts/3/systems/turret/gun")
        .expect("serialized turret gun field");
    *gun_field = json!(999_999);
    let tampered_snap = serde_json::from_value(tampered).unwrap();
    let err = yard()
        .restore_snapshot(&tampered_snap, |_| unreachable!())
        .expect_err("tampered broken turret gun must still fail");
    assert!(
        err.to_string().contains("working turret"),
        "unexpected error: {err:#}"
    );
}
