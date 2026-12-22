//! Exercise real public entrances with the original actors and closed doors.
use crt_core::{
    character::CharacterCatalog,
    overmap::{
        Building, LevelCoord, Overmap, Site, SiteCatalog,
        Vertical::{Down, Up},
    },
    Action, Calendar, Catalog, Direction, Item, MapLibrary, Point, Survivor, World,
};
use std::{path::Path, sync::OnceLock};

fn checkout() -> &'static (Catalog, MapLibrary, SiteCatalog, CharacterCatalog) {
    static DATA: OnceLock<(Catalog, MapLibrary, SiteCatalog, CharacterCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (data, maps) = Catalog::load_with_start_maps(&path).unwrap();
        (
            data,
            maps,
            SiteCatalog::load(&path).unwrap(),
            CharacterCatalog::load(&path).unwrap(),
        )
    })
}
fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}
fn fresh(seed: u64) -> World<'static> {
    let (data, _, _, _) = checkout();
    let region = Overmap::new(seed);
    let home = region.landmark(Site::Shelter).unwrap();
    let mut w = World::new(region.generate_layered(data).unwrap(), home).unwrap();
    w.set_survivor(Survivor {
        strength: 20,
        dexterity: 16,
        melee: 10,
        ..Survivor::new(data)
    })
    .unwrap();
    w.set_manual_pickup(true);
    w.enable_settlement(Calendar::default()).unwrap();
    w.place_item(home.neighbor(Direction::East).unwrap(), Item::Bat, 1)
        .unwrap();
    w
}

fn walk(w: &mut World<'_>, target: Point) {
    // A hostile actor can occupy the next square between two movement actions.
    // Replan after attacks instead of deleting monsters from a simulation copy.
    for _ in 0..240 {
        if w.player() == target {
            return;
        }
        assert!(w.hp() > 0);
        let route = w.walking_route(target).unwrap();
        w.apply(Action::Step(route.steps[0]));
    }
    panic!("did not reach {target:?} from {:?}", w.player());
}

fn resume(w: &World<'static>, b: &Building<'static>) {
    let snap = w.snapshot().unwrap();
    let mut restored = fresh(b.seed);
    restored
        .restore_snapshot(&snap, |id| {
            let coord = LevelCoord::from_zone_id(id).unwrap();
            assert_eq!(coord.region, Building::REGION);
            b.fresh(coord.z)
        })
        .unwrap();
    restored.validate_layered_zones().unwrap();
    assert_eq!(
        serde_json::to_vec(&snap).unwrap(),
        serde_json::to_vec(&restored.snapshot().unwrap()).unwrap()
    );
}

/// Enter from the west and walk through live encounters. The hospital stairwell
/// is behind a locked wooden door that must stay impassable until actually bashed.
#[test]
fn public_entrance_to_upper_floor() {
    let (data, maps, sites, _) = checkout();
    for (id, seed, stairs, landing) in [
        ("hospital", 42, p(7, 45), p(7, 45)),
        ("school", 42, p(13, 35), p(13, 35)),
        ("town_hall", 42, p(4, 20), p(4, 20)),
        ("Mi-Go Encampment", 0, p(29, 8), p(5, 8)),
    ] {
        let b = Building::new(sites, data, maps, id, seed).unwrap();
        let west = b.gate(Direction::West).unwrap();
        let mut w = fresh(seed);
        w.apply(Action::Pickup(1));
        if !w.bat_equipped() {
            w.apply(Action::ToggleGear(Item::Bat));
        }
        assert!(w.bat_equipped());
        w.enter_zone_at(&Building::REGION.zone_id(), Some(b.fresh(0).unwrap()), west)
            .unwrap();
        if id == "hospital" {
            assert!(b.gate(Direction::East).is_none() && b.gate(Direction::South).is_none());
            let door = p(8, 48);
            assert_eq!(
                w.map().at(door).unwrap().terrain.id,
                "t_door_locked_interior"
            );
            assert!(w.walking_route(stairs).is_none());
            walk(&mut w, p(8, 49));
            for _ in 0..100 {
                if w.map().standing_cost(door).is_some() {
                    break;
                }
                w.bash_at(door).unwrap();
            }
            assert_eq!(w.map().at(door).unwrap().terrain.id, "t_door_frame");
        }
        walk(&mut w, stairs);
        assert!(b.can_travel(&w, Up));
        b.travel(&mut w, Up).unwrap();
        assert_eq!((w.elevation(), w.player()), (1, landing));
        resume(&w, &b);
        b.travel(&mut w, Down).unwrap();
        assert_eq!((w.elevation(), w.player()), (0, stairs));
        resume(&w, &b);
        if id != "Mi-Go Encampment" {
            walk(&mut w, west);
            resume(&w, &b);
        }
    }
}

/// Sweep all 92 BN choices with the same split as the campaign. The water
/// tower needs a complete eight-floor building, all other sites use the valley.
#[test]
#[ignore = "full four-seed campaign location sweep"]
fn all_expedition_locations() {
    let (data, maps, sites, chars) = checkout();
    for seed in [0, 42, 12345, u64::MAX] {
        let region = Overmap::new(seed);
        let home = region.landmark(Site::Shelter).unwrap();
        let base = World::new(region.generate_layered(data).unwrap(), home).unwrap();
        let mut starts = 0;
        for loc in chars.start_locations() {
            let mut w = base.clone();
            if loc == "water_tower" {
                let b = Building::new(sites, data, maps, loc, seed).unwrap();
                b.activate_shaft(&mut w).unwrap();
                assert_eq!(w.elevation(), -1);
                assert_eq!(b.sections(-1).unwrap()[0].map, "water_tower_-1zl");
                w.validate_layered_zones().unwrap();
            } else {
                let ids = chars.projected_start_maps(loc, data, maps);
                let start = sites
                    .prepare_expedition(&mut w, &region, maps, loc, &ids)
                    .unwrap();
                assert!(!start.site.fallback, "{seed} {loc}");
                start.activate(&mut w, maps).unwrap();
                assert_eq!(start.site.position, w.player());
                w.validate_site_zones(start.stairs.as_ref()).unwrap();
            }
            assert!(w.items_at(w.player()).is_empty());
            assert!(!w.monsters().iter().any(|m| m.position == w.player()));
            assert_eq!(w.elapsed_moves(), 0);
            starts += 1;
        }
        assert_eq!(starts, 92);
    }
}
