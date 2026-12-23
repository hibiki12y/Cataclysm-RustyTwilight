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
    w.spawn_vehicle("rig", Point { x: 3, y: 4 }, East, 0).unwrap();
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
    assert_eq!(
        armed.fire_turret(AT, target),
        Err(TurretFault::ArmedHands)
    );
    w.player = Point { x: 2, y: 4 };
    assert_eq!(w.fire_turret(AT, target), Err(TurretFault::HandOnly));
}
