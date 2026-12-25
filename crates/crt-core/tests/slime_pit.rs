//! BN's slime pit special in the frontier, with the floor under it.

use std::path::Path;
use std::sync::OnceLock;

use crt_core::overmap::{
    Frontier, LevelCoord, Overmap, RegionCoord, RegionKind, Vertical, SECTOR_SIZE,
};
use crt_core::{Catalog, GeneratedMap, MapLibrary, Point, Wave, World};

fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_with_start_maps(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap()
    })
}

fn specials(plan: Frontier) -> impl Iterator<Item = RegionCoord> {
    (-30..=30)
        .flat_map(|x| (-30..=30).map(move |y| RegionCoord::new(x, y)))
        .filter(move |&c| plan.kind(c) == RegionKind::Special)
}

/// Some out-of-town special regions are a slime pit with a way down. The test
/// finds one, walks down the slope with a save in between, and climbs back.
#[test]
fn a_slime_pit_region_leads_down_and_up() {
    let (data, maps) = checkout();
    let plan = Frontier::new(42).with_wave(Some(Wave::CURRENT));
    let region = specials(plan)
        .take(60)
        .map(|c| plan.generate(data, maps, c).unwrap())
        .find(|r| r.map_id == "slimepit_down")
        .expect("no slime pit in sixty special regions");
    let coord = region.coord;
    let slope = (0..SECTOR_SIZE)
        .flat_map(|y| (0..SECTOR_SIZE).map(move |x| Point { x, y }))
        .find(|&p| {
            let cell = region.generated.map.at(p).unwrap();
            cell.terrain.id == "t_slope_down"
        })
        .expect("no way down");
    let home = || {
        let valley = Overmap::new(42);
        let map = valley.generate_layered(data).unwrap();
        let at = valley.vertical_access(Vertical::Down).unwrap();
        let mut w = World::new(map, at).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w
    };
    let surface = || {
        World::from_sector(
            GeneratedMap {
                map: region.generated.map.clone(),
                spawns: region.generated.spawns.clone(),
            },
            region.seed,
        )
    };
    let mut world = home();
    let dest = surface().unwrap();
    world
        .enter_zone_at(&coord.zone_id(), Some(dest), slope)
        .unwrap();
    plan.travel_vertical(&mut world, maps, Vertical::Down)
        .unwrap();
    let below = LevelCoord {
        region: coord,
        z: -1,
    };
    assert_eq!(world.level_coord(), Some(below));
    let state = world.snapshot().unwrap();
    let mut loaded = home();
    loaded
        .restore_snapshot(&state, |zone| {
            let at = LevelCoord::from_zone_id(zone).unwrap();
            if at.z == 0 {
                let surface = plan.generate(data, maps, at.region)?;
                World::from_sector(surface.generated, surface.seed)
            } else {
                Ok(plan.generate_level(data, maps, at)?.world)
            }
        })
        .unwrap();
    assert_eq!(
        serde_json::to_value(loaded.snapshot().unwrap()).unwrap(),
        serde_json::to_value(state).unwrap()
    );
    plan.travel_vertical(&mut loaded, maps, Vertical::Up)
        .unwrap();
    assert_eq!(loaded.active_zone(), coord.zone_id());
}

/// Campaigns without these rules keep the sites they had.
#[test]
fn older_campaigns_have_no_slime_pit() {
    let (data, maps) = checkout();
    let older = Frontier::new(42).with_wave(Some(Wave::of_release("0.209.0").unwrap()));
    for coord in specials(older).take(60) {
        let region = older.generate(data, maps, coord).unwrap();
        assert_ne!(region.map_id, "slimepit_down");
    }
}
