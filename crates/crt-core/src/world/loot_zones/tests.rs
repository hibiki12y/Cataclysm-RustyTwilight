use super::*;
use crate::{Catalog, Cell, Map, Wave};
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

/// A yard of 30×30 squares that CRT made, with the newest rules.
fn yard() -> World<'static> {
    let cell = Cell {
        terrain: data().terrain("t_dirt").unwrap(),
        furniture: None,
    };
    let map = Map::from_cells(data(), 30, 30, vec![cell; 900]);
    let mut world = World::new(map, at(5, 5)).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world
}

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn add(world: &mut World, kind: &str, from: (u16, u16), to: (u16, u16)) -> u64 {
    world
        .add_loot_zone(kind, at(from.0, from.1), at(to.0, to.1))
        .unwrap()
}

fn kinds(world: &World) -> Vec<String> {
    world.loot_zones().map(|zone| zone.kind.clone()).collect()
}

/// The shipped data must have every kind of zone under its own number, and
/// its groups, blueprints and categories must be complete. The chair and the
/// apple are the values that BN itself gave.
#[test]
fn the_shipped_data_is_complete() {
    let zones = data().loot_catalog().unwrap();
    assert_eq!(zones.types().count(), 69);
    let groups: Vec<_> = zones.groups().iter().map(|group| &*group.id).collect();
    assert_eq!(groups.len(), 10, "{groups:?}");
    let chair = zones.blueprint("build_chair").unwrap();
    assert_eq!((&*chair.index, &*chair.mark), ("constr_chair", "f_chair"));
    assert!(zones.blueprints().all(|plan| !plan.name.is_empty()));
    for (item, category) in [
        ("apple", "food"),
        ("hammer", "tools_workshop"),
        ("rock", "rocks"),
        ("glock_19", "guns"),
    ] {
        assert_eq!(zones.category(item, false).0, category, "{item}");
    }
}

/// Make a zone and change each of its parts. Another kind starts with its
/// own empty options, and options of a different kind are refused.
#[test]
fn a_zone_can_be_made_changed_and_removed() {
    let mut world = yard();
    let expected = world.next_loot_zone("LOOT_CUSTOM");
    let id = add(&mut world, "LOOT_CUSTOM", (4, 9), (2, 3));
    assert_eq!(id, expected);
    let zone = world.loot_zone(id).unwrap();
    assert!(zone.enabled() && zone.yours() && zone.name().is_empty());
    assert_eq!(zone.corners(), [[2, 3, 0], [4, 9, 0]]);
    assert_eq!(zone.options(), &ZoneOptions::Filter(String::new()));

    world.rename_loot_zone(id, "사과 상자").unwrap();
    let filter = ZoneOptions::Filter("apple".into());
    world.set_loot_zone_options(id, filter.clone()).unwrap();
    world.enable_loot_zone(id, false).unwrap();
    world.place_loot_zone(id, at(1, 1), at(1, 2)).unwrap();
    let zone = world.loot_zone(id).unwrap();
    assert_eq!((zone.name(), zone.enabled()), ("사과 상자", false));
    assert_eq!(world.loot_zone_squares(zone), [at(1, 1), at(1, 2)]);

    world.retype_loot_zone(id, "LOOT_CUSTOM").unwrap();
    assert_eq!(world.loot_zone(id).unwrap().options(), &filter);
    world.retype_loot_zone(id, "LOOT_CATEGORIES").unwrap();
    let zone = world.loot_zone(id).unwrap();
    assert_eq!(zone.options(), &ZoneOptions::Categories(Vec::new()));
    assert_eq!((zone.id(), zone.name()), (id, "사과 상자"));

    let before = world.loot_zones.clone();
    let categories =
        |ids: &[&str]| ZoneOptions::Categories(ids.iter().map(|id| id.to_string()).collect());
    assert!(world.set_loot_zone_options(id, filter).is_err());
    for bad in [&["LOOT_CUSTOM"][..], &["NONE"], &["LOOT_FOOD", "LOOT_FOOD"]] {
        assert!(world.set_loot_zone_options(id, categories(bad)).is_err());
    }
    assert!(world.rename_loot_zone(id, "two\nlines").is_err());
    assert!(world.rename_loot_zone(id, &"x".repeat(257)).is_err());
    assert!(world.retype_loot_zone(id, "NONE").is_err());
    assert!(world.place_loot_zone(id, at(1, 1), at(30, 1)).is_err());
    assert!(world.add_loot_zone("NONE", at(1, 1), at(1, 1)).is_err());
    assert_eq!(world.loot_zones, before);

    world.remove_loot_zone(id).unwrap();
    assert!(world.loot_zone(id).is_none() && world.remove_loot_zone(id).is_err());
    // A late command for the removed zone must not reach the next one.
    assert_ne!(add(&mut world, "LOOT_CATEGORIES", (1, 1), (1, 1)), id);
}

/// The order decides which of two zones counts. Moving swaps two zones of
/// the player and skips one that belongs to someone else.
#[test]
fn moving_a_zone_passes_those_of_other_groups() {
    let mut world = yard();
    let first = add(&mut world, "LOOT_FOOD", (1, 1), (1, 1));
    let hidden = add(&mut world, "LOOT_GUNS", (1, 1), (1, 1));
    let last = add(&mut world, "LOOT_AMMO", (1, 1), (1, 1));
    world.loot_zones.zones[1].faction = "free_merchants".into();
    assert!(world.move_loot_zone(last, true).unwrap());
    assert_eq!(kinds(&world), ["LOOT_AMMO", "LOOT_GUNS", "LOOT_FOOD"]);
    assert!(!world.move_loot_zone(last, true).unwrap());
    assert!(!world.move_loot_zone(first, false).unwrap());
    assert!(world.move_loot_zone(hidden, true).is_err());
    assert!(world.remove_loot_zone(hidden).is_err());
    assert_eq!(kinds(&world), ["LOOT_AMMO", "LOOT_GUNS", "LOOT_FOOD"]);
}

/// Every layout of a blueprint picks its own squares. In a square of 9×9 BN
/// uses a radius of five, which leaves out only the four corners. Its border
/// is every square of the circle beside one that is not in it.
#[test]
fn blueprint_layouts_cover_their_squares() {
    let mut world = yard();
    let id = add(&mut world, "CONSTRUCTION_BLUEPRINT", (1, 1), (9, 9));
    let mut draw = |layout| {
        let plan = data().loot_catalog().unwrap().blueprint("build_chair");
        let options = plan.unwrap().options(layout);
        world.set_loot_zone_options(id, options).unwrap();
        let squares = world.loot_zone_squares(world.loot_zone(id).unwrap());
        let row = |y| (1..=9).map(move |x| at(x, y));
        let sign = |square| if squares.contains(&square) { '#' } else { '.' };
        (1..=9)
            .map(|y| row(y).map(sign).collect::<String>())
            .collect::<Vec<_>>()
    };
    let shape = |edge: &str, second: &str, middle: &str| {
        let mut rows = vec![middle.to_owned(); 9];
        (rows[0], rows[8]) = (edge.into(), edge.into());
        (rows[1], rows[7]) = (second.into(), second.into());
        rows
    };
    for (layout, edge, second, middle) in [
        (
            BlueprintLayout::RectangleFill,
            "#########",
            "#########",
            "#########",
        ),
        (
            BlueprintLayout::RectangleBorder,
            "#########",
            "#.......#",
            "#.......#",
        ),
        (
            BlueprintLayout::CircleFill,
            ".#######.",
            "#########",
            "#########",
        ),
        (
            BlueprintLayout::CircleBorder,
            ".#######.",
            "##.....##",
            "#.......#",
        ),
    ] {
        assert_eq!(draw(layout), shape(edge, second, middle), "{layout:?}");
    }
}

/// Zones of a generated area count only there. The same numbers in the BN
/// world or in another area are other squares.
#[test]
fn a_generated_area_keeps_its_zones_to_itself() {
    let mut world = yard();
    add(&mut world, "LOOT_FOOD", (1, 1), (2, 2));
    let here = world.zone_square(at(5, 5)).unwrap();
    assert!(here.map.is_some());
    assert!(world.loot_zone_near("LOOT_FOOD", ZoneSearch::new(&here), None));
    for map in [None, Some("elsewhere".into())] {
        let other = ZoneSquare { map, at: here.at };
        assert!(!world.loot_zone_near("LOOT_FOOD", ZoneSearch::new(&other), None));
        assert!(world.nearest_loot_zone("LOOT_FOOD", &other, 60).is_none());
    }
    let nearest = world.nearest_loot_zone("LOOT_FOOD", &here, 60).unwrap();
    assert_eq!(nearest.at, [2, 2, 0]);
    let mut search = ZoneSearch::new(&here);
    search.range = 2;
    assert!(!world.loot_zone_near("LOOT_FOOD", search, None));
}

/// Games of the releases before this wave have no zones. They refuse to
/// make one, and their snapshot has no field for them.
#[test]
fn older_rules_have_no_zones() {
    let mut old = yard();
    old.wave = None;
    let error = old.add_loot_zone("LOOT_FOOD", at(1, 1), at(1, 1));
    assert!(error.unwrap_err().to_string().contains("wave 2"));
    assert!(old.loot_zones.is_empty());

    let mut new = yard();
    let id = add(&mut new, "LOOT_FOOD", (1, 1), (1, 1));
    new.remove_loot_zone(id).unwrap();
    // The counter stays, or a new zone would get the id of a removed one.
    assert!(!new.loot_zones.is_empty());
    assert!(new.loot_zones.validate(true).is_ok());
    assert!(new.loot_zones.validate(false).is_err());
}

/// A changed file must not bring zones that no command could make. Every
/// line breaks one rule of a sound list.
#[test]
fn damaged_zones_are_refused() {
    type Damage = fn(&mut LootZones);
    let mut world = yard();
    add(&mut world, "LOOT_FOOD", (1, 1), (2, 2));
    add(&mut world, "LOOT_CUSTOM", (1, 1), (2, 2));
    let good = world.loot_zones.clone();
    world.restore_loot_zones(Some(&good)).unwrap();
    let damage: [Damage; 10] = [
        |z| z.zones[1].id = z.zones[0].id,
        |z| z.zones[0].id = 0,
        |z| z.made = 1,
        |z| z.zones[1].options = ZoneOptions::None,
        |z| z.zones[0].kind = "NONE".into(),
        |z| z.zones[0].name = "a\tb".into(),
        |z| z.zones[0].faction.clear(),
        |z| z.zones[0].map = Some("elsewhere".into()),
        |z| z.zones[0].map = None,
        |z| z.zones[0].end = [30, 2, 0],
    ];
    for (index, damage) in damage.into_iter().enumerate() {
        let mut bad = good.clone();
        damage(&mut bad);
        assert!(world.restore_loot_zones(Some(&bad)).is_err(), "{index}");
        assert_eq!(world.loot_zones, good);
    }
    assert!(world
        .restore_loot_zones(Some(&LootZones::default()))
        .is_err());
}
