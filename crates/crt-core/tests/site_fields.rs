//! Mapgen plumes are sparse initial conditions, distinct from the saved live atmosphere.
use crt_core::{
    character::CharacterCatalog,
    overmap::{Overmap, Site, SiteCatalog, SiteStairs},
    Calendar, Catalog,
    FieldKind::{Fire, NuclearGas, Smoke, ToxicGas},
    FieldPlacement, MapLibrary, Point, World,
};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn fixture(name: &str, age: u32) -> (Catalog, MapLibrary, SiteCatalog) {
    let mut rows = vec![".".repeat(48); 24];
    rows[3].replace_range(2..3, "f");
    rows[6].replace_range(27..28, "N");
    let content = json!([
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"roof":"roof"},
        {"type":"GENERIC","id":"nail"},
        {"type":"palette","id":"clouds","fields":{"f":{"field":"fd_fire","age":10},"N":[{"field":"fd_nuke_gas","intensity":3,"age":990},{"field":"fd_web"}]}},
        {"type":"mapgen","method":"json","nested_mapgen_id":"hazard","object":{"mapgensize":[2,1],
            "place_fields":[{"field":"fd_toxic_gas","intensity":2,"x":1,"y":0,"repeat":2}]}},
        {"type":"mapgen","method":"json","om_terrain":[["a","b"]],"object":{
            "fill_ter":"floor","rows":rows,"rotation":1,"palettes":["clouds"],
            "place_nested":[{"chunks":["hazard"],"x":29,"y":4,"rotation":1}],
            "place_fields":[{"field":"fd_smoke","age":age,"x":30,"y":7},{"field":"fd_blood","x":25,"y":8}],
            "place_item":[{"item":"nail","x":[25,36],"y":[10,19],"amount":[1,5]}]}},
        {"type":"mapgen","method":"json","om_terrain":"plain","object":{"fill_ter":"floor"}},
        {"type":"mapgen","method":"json","om_terrain":"bad_x","object":{"fill_ter":"floor","place_fields":[{"field":"fd_smoke","x":24,"y":2}]}},
        {"type":"mapgen","method":"json","om_terrain":"bad_n","object":{"fill_ter":"floor","place_fields":[{"field":"fd_smoke","intensity":4,"x":1,"y":2}]}},
        {"type":"city_building","id":"both","overmaps":[{"point":[-1,0,0],"overmap":"a_north"},{"point":[0,0,0],"overmap":"b_west"}]}
    ]);
    let root = std::env::temp_dir().join(format!("crt-fields-{}-{name}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("source.json"), content.to_string()).unwrap();
    let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
    let sites = SiteCatalog::load(&root).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    (data, maps, sites)
}

/// Rotate a rectangular nested hazard, crop a sibling, then apply the OMT facing.
/// A supported field must keep its age and intensity, even when a symbol also places a web.
#[test]
fn coordinates_follow_all_three_transforms() {
    let (data, maps, sites) = fixture("transform", 80);
    for id in ["bad_x", "bad_n"] {
        assert!(maps.build_start(&data, id, 42).is_err());
    }
    let a = maps.build_start(&data, "a", 42).unwrap();
    assert_eq!(
        a.map.initial_fields(),
        [FieldPlacement {
            position: p(20, 2),
            kind: Fire,
            intensity: 1,
            age: 10
        }]
    );
    let b = maps.build_start(&data, "b", 42).unwrap();
    assert_eq!(b.map.initial_fields().len(), 4);
    assert_eq!(
        b.map.initial_fields()[0],
        FieldPlacement {
            position: p(17, 3),
            kind: NuclearGas,
            intensity: 3,
            age: 990
        }
    );
    assert_eq!(
        b.map.initial_fields()[1],
        FieldPlacement {
            position: p(16, 6),
            kind: Smoke,
            intensity: 1,
            age: 80
        }
    );
    for field in &b.map.initial_fields()[2..] {
        assert_eq!(
            *field,
            FieldPlacement {
                position: p(18, 5),
                kind: ToxicGas,
                intensity: 2,
                age: 0
            }
        );
    }
    let floor = sites.build_floor(&data, &maps, "both", 0, 42).unwrap();
    assert_eq!(floor.offset, [-1, 0]);
    assert_eq!(floor.sections[1].turns, 0);
    let g = floor.generated;
    assert_eq!(g.map.initial_fields().len(), 5);
    assert_eq!(
        g.map
            .initial_fields()
            .iter()
            .map(|f| f.position)
            .collect::<Vec<_>>(),
        [p(20, 2), p(27, 6), p(30, 7), p(29, 5), p(29, 5)]
    );
    let mut w = World::from_sector(g, 42).unwrap();
    assert_eq!(w.field_at(p(29, 5), ToxicGas), 0);
    w.enable_environment(Calendar::default(), 42).unwrap();
    assert_eq!(w.field_at(p(29, 5), ToxicGas), 3);
    assert_eq!(w.field_at(p(20, 2), Fire), 1);
    assert_eq!(w.field_age_at(p(20, 2), Fire), Some(10));
    assert_eq!(w.field_age_at(p(27, 6), NuclearGas), Some(990));
    assert_eq!(w.field_age_at(p(30, 7), Smoke), Some(80));
    let (other, other_maps, other_sites) = fixture("changed", 81);
    let changed = other_sites
        .build_floor(&other, &other_maps, "both", 0, 42)
        .unwrap();
    let mut changed = World::from_sector(changed.generated, 42).unwrap();
    changed.enable_environment(Calendar::default(), 42).unwrap();
    assert!(changed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
}

/// Move away long enough for the smoke to expire. Re-entering or reloading a
/// visited zone must keep its changed atmosphere instead of replaying mapgen.
#[test]
fn parked_fields_age_once_and_do_not_respawn() {
    let (data, maps, _) = fixture("parked", 80);
    let fresh = || {
        let mut w = World::from_sector(maps.build_start(&data, "plain", 1).unwrap(), 1).unwrap();
        w.enable_environment(Calendar::default(), 42).unwrap();
        w
    };
    let zone = || World::from_sector(maps.build_start(&data, "b", 42).unwrap(), 42);
    let mut w = fresh();
    w.enter_zone("storage", Some(zone().unwrap())).unwrap();
    assert_eq!(w.field_at(p(16, 6), Smoke), 1);
    w.enter_zone("valley", None).unwrap();
    w.advance_time(6000).unwrap();
    w.enter_zone("storage", None).unwrap();
    assert_eq!(w.field_at(p(16, 6), Smoke), 0);
    assert_eq!(w.field_age_at(p(16, 6), Smoke), None);
    assert_eq!(w.field_age_at(p(17, 3), NuclearGas), Some(1050));
    let mut restored = fresh();
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |id| {
            assert_eq!(id, "storage");
            zone()
        })
        .unwrap();
    assert_eq!(
        serde_json::to_vec(&restored.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
    );
    restored.enter_zone("valley", None).unwrap();
    restored.enter_zone("storage", None).unwrap();
    assert_eq!(restored.field_at(p(16, 6), Smoke), 0);
    assert_eq!(restored.field_age_at(p(17, 3), NuclearGas), Some(1050));
    let (data, maps, _) = fixture("expired", 120);
    let mut old = World::from_sector(maps.build_start(&data, "b", 42).unwrap(), 42).unwrap();
    old.enable_environment(Calendar::default(), 42).unwrap();
    assert_eq!(old.field_at(p(16, 6), Smoke), 0);
}

fn checkout() -> &'static (Catalog, MapLibrary, SiteCatalog, CharacterCatalog) {
    static DATA: OnceLock<(Catalog, MapLibrary, SiteCatalog, CharacterCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
        (
            data,
            maps,
            SiteCatalog::load(&root).unwrap(),
            CharacterCatalog::load(&root).unwrap(),
        )
    })
}

/// Activate the live BN basement on a new campaign and restore it independently.
/// The five ranged placements can share a tile but cannot leak into the valley.
#[test]
fn actual_lower_zone_receives_mapgen_gas() {
    let (data, maps, sites, chars) = checkout();
    let region = Overmap::new(43);
    let home = region.landmark(Site::Shelter).unwrap();
    let loc = "sloc_basement_meth";
    let ids = chars.projected_start_maps(loc, data, maps);
    let fresh = || {
        let mut w = World::new(region.generate(data).unwrap(), home).unwrap();
        let start = sites
            .prepare_start(&mut w, &region, maps, loc, &ids)
            .unwrap();
        w.enable_environment(Calendar::default(), 43).unwrap();
        (w, start)
    };
    let (mut w, start) = fresh();
    start.activate(&mut w, maps).unwrap();
    let stairs = start.stairs.as_ref().unwrap();
    assert_eq!(w.active_zone(), SiteStairs::ZONE);
    let fields = w.map().initial_fields().to_vec();
    assert_eq!(fields.len(), 5);
    for f in &fields {
        assert_eq!((f.kind, f.intensity, f.age), (ToxicGas, 3, 0));
        assert!((14..=19).contains(&f.position.x) && (12..=13).contains(&f.position.y));
        assert_eq!(w.field_at(f.position, ToxicGas), 3);
    }
    let (mut restored, _) = fresh();
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |id| {
            assert_eq!(id, SiteStairs::ZONE);
            stairs.generate(data, maps)
        })
        .unwrap();
    assert_eq!(
        serde_json::to_vec(&restored.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
    );
    stairs.travel(&mut restored).unwrap();
    assert_eq!(restored.active_zone(), "valley");
    assert!(restored.map().initial_fields().is_empty());
    stairs.travel(&mut restored).unwrap();
    assert_eq!(restored.map().initial_fields(), fields);
}

/// Distinguish direct fire, radiation symbols in a grid and radiation from
/// a named palette. The world must use the initial age in each BN record.
#[test]
fn real_grid_and_palette_fields() {
    let (data, maps, _, _) = checkout();
    for (id, seed, kind, n, age, count) in [
        ("cave_underground", 12345, Fire, 1, 10, 1),
        ("irradiator_1_1", 42, NuclearGas, 3, 990, 12),
        ("irradiator_1_2", 42, NuclearGas, 3, 990, 20),
        ("nuclear_plant_10_3_1", 42, NuclearGas, 3, 990, 9),
    ] {
        let mut world =
            World::from_sector(maps.build_start(data, id, seed).unwrap(), seed).unwrap();
        assert_eq!(world.map().initial_fields().len(), count);
        world.enable_environment(Calendar::default(), seed).unwrap();
        for f in world.map().initial_fields() {
            assert_eq!((f.kind, f.intensity, f.age), (kind, n, age));
            assert_eq!(world.field_at(f.position, kind), n);
            assert_eq!(world.field_age_at(f.position, kind), Some(age));
        }
    }
}

/// Installing a site translates its sparse data by the same origin as the terrain.
/// Enable the weather only after composing the whole valley.
#[test]
fn installed_fields_are_in_valley_coordinates() {
    let (data, maps, _, _) = checkout();
    let region = Overmap::new(42);
    let home = region.landmark(Site::Shelter).unwrap();
    let mut w = World::new(region.generate(data).unwrap(), home).unwrap();
    let id = "irradiator_1_1";
    let local = maps.build_start(data, id, 42).unwrap();
    let start = w
        .start_at_location(&region, maps, "", &[id.to_owned()])
        .unwrap();
    assert!(!start.fallback);
    let sector = Overmap::sector_of(start.position);
    w.enable_environment(Calendar::default(), 42).unwrap();
    assert_eq!(w.map().initial_fields().len(), 12);
    for f in local.map.initial_fields() {
        let point = p(sector.x * 24 + f.position.x, sector.y * 24 + f.position.y);
        assert_eq!(w.field_at(point, f.kind), f.intensity);
        assert_eq!(w.field_age_at(point, f.kind), Some(f.age));
    }
}
