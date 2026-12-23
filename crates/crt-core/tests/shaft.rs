//! Traverse the BN water shaft, reservoir, gangway and exterior in one world.
use crt_core::{
    overmap::{
        Building, LevelCoord, Overmap, Site, SiteCatalog,
        Vertical::{Down, Up},
    },
    Action, Calendar, Catalog, Direction, MapLibrary, Point, Survivor, World,
};
use std::{path::Path, sync::OnceLock};

fn checkout() -> &'static (Catalog, MapLibrary, SiteCatalog) {
    static DATA: OnceLock<(Catalog, MapLibrary, SiteCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (data, maps) = Catalog::load_with_start_maps(&path).unwrap();
        let sites = data.site_catalog().unwrap();
        (data, maps, sites)
    })
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}
fn walk(w: &mut World<'_>, at: Point) {
    let route = w.walking_route(at).unwrap_or_else(|| {
        panic!(
            "no walk from {:?} to {at:?} at z={}",
            w.player(),
            w.elevation()
        )
    });
    for d in route.steps {
        w.apply(Action::Step(d));
    }
    assert_eq!(w.player(), at);
    assert!(w.hp() > 0);
}
fn fresh(seed: u64) -> World<'static> {
    let (data, _, _) = checkout();
    let area = Overmap::new(seed);
    let mut w = World::new(
        area.generate_layered(data).unwrap(),
        area.landmark(Site::Shelter).unwrap(),
    )
    .unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w
}
fn resume(w: &World<'static>, building: &Building<'static>) {
    let snap = w.snapshot().unwrap();
    let mut retry = fresh(building.seed);
    retry
        .restore_snapshot(&snap, |id| {
            let coord = LevelCoord::from_zone_id(id).unwrap();
            assert_eq!(coord.region, Building::REGION);
            building.fresh(coord.z)
        })
        .unwrap();
    retry.validate_layered_zones().unwrap();
    assert_eq!(
        serde_json::to_vec(&snap).unwrap(),
        serde_json::to_vec(&retry.snapshot().unwrap()).unwrap()
    );
}

/// Match stairs after shifting into the reservoir's 3x3 footprint. Climb
/// the original eight floors and return to the shaft without spending a turn on entry.
#[test]
fn tank_to_roof() {
    let (data, maps, sites) = checkout();
    for seed in [0, 42, 12345, u64::MAX] {
        let b = Building::new(sites, data, maps, "water_tower", seed).unwrap();
        let mut w = fresh(seed);
        assert_eq!(
            b.elevations().collect::<Vec<_>>(),
            (-2..=5).collect::<Vec<_>>()
        );
        b.activate_shaft(&mut w).unwrap();
        assert_eq!(
            (w.player(), w.elevation(), w.elapsed_moves()),
            (p(11, 12), -1, 0)
        );
        assert!(b.activate_shaft(&mut w).is_err());
        assert_eq!(w.visited_zones().count(), 3);
        resume(&w, &b);
        walk(&mut w, p(11, 11));
        b.travel(&mut w, Down).unwrap();
        assert_eq!(w.elevation(), -2);
        assert_eq!(w.player(), p(35, 35));
        assert_eq!(w.map().width(), 72);
        assert!(b.travel(&mut w, Down).is_err());
        b.travel(&mut w, Up).unwrap();
        for z in 0..=5 {
            walk(&mut w, p(11, if z % 2 == 0 { 12 } else { 11 }));
            b.travel(&mut w, Up).unwrap();
            assert_eq!(w.elevation(), z);
            if z == 0 {
                assert!(w.walking_route(b.gate(Direction::West).unwrap()).is_none());
                assert!(w.toggle_gate(p(13, 16)).is_err());
            }
        }
        assert!(b.travel(&mut w, Up).is_err());
        resume(&w, &b);
        for z in (0..=5).rev() {
            walk(&mut w, p(11, if z % 2 == 0 { 12 } else { 11 }));
            b.travel(&mut w, Down).unwrap();
            assert_eq!(w.elevation(), z - 1);
        }
        resume(&w, &b);
    }
}

/// Verify that the external ground lever cannot be used through the locked
/// door. Open the inside gangway, descend onto grass and climb the real fence.
#[test]
fn leave_the_locked_tower() {
    let (data, maps, sites) = checkout();
    let b = Building::new(sites, data, maps, "water_tower", 42).unwrap();
    let mut w = fresh(42);
    b.activate_shaft(&mut w).unwrap();
    for z in 0..=3 {
        walk(&mut w, p(11, if z % 2 == 0 { 12 } else { 11 }));
        b.travel(&mut w, Up).unwrap();
    }
    walk(&mut w, p(8, 4));
    let lever = p(7, 4);
    assert!(w.walking_route(p(4, 2)).is_none());
    let before = w.elapsed_moves();
    assert!(w.toggle_gate(lever).unwrap());
    assert_eq!(w.elapsed_moves() - before, 1200);
    walk(&mut w, p(8, 3));
    let t = w.elapsed_moves();
    assert!(w.toggle_gate(lever).is_err());
    assert_eq!(w.elapsed_moves(), t);
    walk(&mut w, p(8, 4));
    assert!(!w.toggle_gate(lever).unwrap());
    assert!(w.toggle_gate(lever).unwrap());
    walk(&mut w, p(4, 2));
    let t = w.elapsed_moves();
    assert!(b.descend_ledge(&mut w, p(4, 1)).is_err());
    assert_eq!(w.elapsed_moves(), t);
    assert_eq!(b.ledge_height(&w, p(3, 2)), Some(3));
    resume(&w, &b);
    let hp = w.hp();
    assert_eq!(b.descend_ledge(&mut w, p(3, 2)).unwrap(), 3);
    assert_eq!((w.player(), w.elevation()), (p(3, 2), 0));
    assert!(w.hp() > 0 && w.hp() < hp, "hp {}", w.hp());
    assert!(w.walking_route(b.gate(Direction::West).unwrap()).is_none());
    resume(&w, &b);
    walk(&mut w, p(12, 16));
    assert!(w.toggle_gate(p(13, 16)).unwrap());
    assert!(w.walking_route(p(11, 11)).is_some());
    walk(&mut w, p(2, 12));
    for _ in 0..16 {
        if w.climb_fence(p(1, 12)).unwrap() {
            break;
        }
    }
    assert_eq!(w.player(), p(0, 12));
    walk(&mut w, b.gate(Direction::West).unwrap());
    resume(&w, &b);
}

/// BN stops a haul on the open ledge: the pile stays above and the player is
/// told. Walk up the tower to the ledge with a rock in tow.
#[test]
fn a_ledge_descent_ends_a_haul() {
    let (data, maps, sites) = checkout();
    let b = Building::new(sites, data, maps, "water_tower", 42).unwrap();
    let mut w = fresh(42);
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    // Only a new survivor takes a starting item, so carry it up the tower.
    let kind = data.item_kind("rock").unwrap();
    let rock = w.give_starting_item(kind).unwrap();
    b.activate_shaft(&mut w).unwrap();
    for z in 0..=3 {
        walk(&mut w, p(11, if z % 2 == 0 { 12 } else { 11 }));
        b.travel(&mut w, Up).unwrap();
    }
    walk(&mut w, p(8, 4));
    assert!(w.toggle_gate(p(7, 4)).unwrap());
    walk(&mut w, p(4, 2));
    w.apply(Action::Drop {
        id: rock,
        count: 1,
        position: p(4, 2),
    });
    assert!(w.toggle_haul().unwrap(), "{:?}", w.haul_check());
    b.descend_ledge(&mut w, p(3, 2)).unwrap();
    assert!(!w.hauling());
    assert!(w.haul_report().unwrap().stopped, "the player is told");
    assert!(w.instance(rock).is_none(), "the rock stays above");
}
