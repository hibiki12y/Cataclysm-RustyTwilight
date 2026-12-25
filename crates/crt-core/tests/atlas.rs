//! Reading a map (BN `reveal_map_actor`): what the sixteen map items name, what a
//! reading keeps, and that the region shown is the region that the walk finds.

use std::{path::Path, sync::OnceLock};

use crt_core::overmap::{any_target, Frontier, OterMatch, RegionCoord, TerrainTarget};
use crt_core::{
    Calendar, Catalog, Direction, Item, MapLibrary, MapSpec, Point, Survivor, UseDenial, UseRule,
    Wave, World,
};
use serde_json::json;

const HERE: Point = Point { x: 0, y: 0 };

fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_with_start_maps(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap()
    })
}

fn kind(id: &str) -> Item {
    checkout().0.item_kind(id).unwrap_or_else(|| panic!("{id}"))
}

/// The terrain list of one map item of the checkout.
fn targets(id: &str) -> (u32, Vec<TerrainTarget>, String) {
    let definition = checkout().0.item_definition(id).unwrap();
    let UseRule::RevealMap(rule) = &definition.uses["reveal_map"].rule else {
        panic!("{id}");
    };
    (rule.radius, rule.terrain.clone(), rule.message.clone())
}

fn game(wave: Wave) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(&checkout().0).unwrap(), HERE).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(&checkout().0)).unwrap();
    w
}

fn saved(w: &World<'_>) -> String {
    serde_json::to_string(&w.snapshot().unwrap()).unwrap()
}

/// The slot of the reading action, if the menu offers it.
fn offered(w: &World<'_>, id: u64) -> Option<(usize, Option<UseDenial>)> {
    w.item_uses()
        .into_iter()
        .find(|it| it.item == id && it.action.action == "reveal_map")
        .map(|it| (it.slot, it.denial))
}

/// What: radius, terrain and message of every `reveal_map` item. Why: they are
/// data, and BN has sixteen of them. How: read the loaded items.
#[test]
fn the_sixteen_maps_come_from_data() {
    let ids = [
        "cavemap",
        "digital_evacuation_map",
        "labmap",
        "labmap_mission",
        "militarymap",
        "regionaltransportmap",
        "restaurantmap",
        "roadmap",
        "satellitemap",
        "sewermap",
        "subwaymap",
        "survivormap",
        "touristmap",
        "trailmap",
        "urbexmap",
        "waterwaymap",
    ];
    for id in ids {
        let (radius, terrain, message) = targets(id);
        let expected = match id {
            "labmap" => 120,
            "satellitemap" => 90,
            _ => 180,
        };
        assert_eq!(radius, expected, "{id}");
        assert!(!terrain.is_empty() && !message.is_empty(), "{id}");
    }
    let (_, road, message) = targets("roadmap");
    assert_eq!(message, "You add roads and points of interest to your map.");
    let of = |name: &str| road.iter().find(|t| t.name == name).unwrap().matching;
    assert_eq!(of("road"), OterMatch::Contains);
    assert_eq!(of("shelter"), OterMatch::Type);
    let (_, cave, _) = targets("cavemap");
    assert!(cave
        .iter()
        .any(|t| t.name == "mine" && t.matching == OterMatch::Prefix));
}

/// What: one reading keeps one chart, and a second reading has nothing new. Why:
/// BN marks the item as used, and a save must keep the chart and the mark. How:
/// read a road map, compare with a resumed copy and read again.
#[test]
fn reading_keeps_a_chart_across_a_save() {
    let mut w = game(Wave::CURRENT);
    let id = w.give_starting_item(kind("roadmap")).unwrap();
    let start = w.clone();
    let (slot, denial) = offered(&w, id).unwrap();
    assert_eq!(denial, None);
    assert_eq!(w.charts().count(), 0);
    w.use_item(id, slot).unwrap();
    let chart = w.charts().next().unwrap();
    assert_eq!((chart.center, chart.radius), ([0, 0], 180));
    assert_eq!(chart.terrain, targets("roadmap").1);
    assert!(chart.covers([180, -180]) && !chart.covers([181, 0]));
    assert_eq!(offered(&w, id).unwrap().1, Some(UseDenial::NothingNew));

    let save = w.snapshot().unwrap();
    let mut resumed = start;
    resumed
        .restore_snapshot(&save, |_| unreachable!("one zone"))
        .unwrap();
    assert_eq!(saved(&resumed), saved(&w));
    assert_eq!(resumed.charts().count(), 1);
    assert_eq!(
        offered(&resumed, id).unwrap().1,
        Some(UseDenial::NothingNew)
    );
}

/// What: a released campaign has no reading and saves as before. Why: the rule
/// belongs to `W_ATLAS`. How: a 0.209.0 game holds a road map.
#[test]
fn an_older_campaign_does_not_read_maps() {
    let mut w = game(Wave::of_release("0.209.0").unwrap());
    let id = w.give_starting_item(kind("roadmap")).unwrap();
    let before = saved(&w);
    assert_eq!(offered(&w, id), None);
    assert!(w.use_item(id, 0).is_err());
    assert!(!w.reveal_terrain([0, 0], 40, &targets("roadmap").1));
    assert_eq!(saved(&w), before);
}

/// What: no reading in the dark. Why: BN needs fine details. How: an open floor
/// at midnight.
#[test]
fn a_map_needs_light() {
    let mut w = game(Wave::CURRENT);
    w.enable_senses(Calendar::new(0, 0, 14).unwrap()).unwrap();
    let id = w.give_starting_item(kind("roadmap")).unwrap();
    assert_eq!(offered(&w, id).unwrap().1, Some(UseDenial::TooDark));
}

/// What: a region that a map shows has the kind and the road or site that the map
/// names. Why: the chart is made from seed and coordinate, before the region
/// exists. How: build every region of a block and compare.
#[test]
fn a_shown_region_is_what_the_walk_finds() {
    let (data, maps) = checkout();
    let plan = Frontier::new(42).with_wave(Some(Wave::CURRENT));
    let sides = [
        Direction::North,
        Direction::East,
        Direction::South,
        Direction::West,
    ];
    let lists = ["roadmap", "cavemap", "satellitemap"].map(|id| targets(id).1);
    let mut shown = [0; 3];
    for x in -6..=6 {
        for y in -6..=6 {
            let coord = RegionCoord::new(x, y);
            let answers = [0, 1, 2].map(|i| plan.shows(data, maps, coord, &lists[i]));
            if coord == RegionCoord::VALLEY {
                assert_eq!(answers, [false; 3]);
                continue;
            }
            let region = plan.generate(data, maps, coord).unwrap();
            assert_eq!(region.kind, plan.kind(coord));
            let road = sides.iter().any(|&side| region.road(side));
            for (n, (list, answer)) in lists.iter().zip(answers).enumerate() {
                if !answer {
                    // A named site is never left out.
                    assert!(!any_target(list, &region.map_id), "{coord:?} {n}");
                    continue;
                }
                shown[n] += 1;
                let terrain = match region.kind {
                    crt_core::overmap::RegionKind::Wilderness => "forest",
                    _ => "field",
                };
                assert!(
                    any_target(list, &region.map_id)
                        || road && any_target(list, "road")
                        || any_target(list, terrain),
                    "{coord:?} {n} {}",
                    region.map_id
                );
            }
        }
    }
    assert!(shown[0] > 0 && shown[2] > shown[0], "{shown:?}");
}

/// What: roads are shown without building any region. Why: a map covers more than
/// 100,000 regions. How: give the plan no map records.
#[test]
fn roads_need_no_region() {
    let (data, _) = checkout();
    let empty = MapLibrary::default();
    let plan = Frontier::new(42);
    let road = targets("subwaymap").1;
    assert!(plan.shows(data, &empty, RegionCoord::new(0, 2), &targets("roadmap").1));
    assert!(!plan.shows(data, &empty, RegionCoord::new(0, 2), &road));
}

/// What: reading a map with `reveal_map_center_omt` centers the chart on that
/// overmap tile instead of the survivor's position, and malformed values fall
/// back to the survivor's position. Why: BN sets `reveal_map_center_omt` when
/// a map spawns so reading it later reveals the region where it was found.
/// How: attach the variable to a roadmap, read it, save/resume, and test a bad
/// value on a second map.
#[test]
fn reading_a_map_uses_reveal_map_center_omt_when_present() {
    let mut w = game(Wave::CURRENT);
    let id = w.give_starting_item(kind("roadmap")).unwrap();
    w.update_item_state(id, |state| {
        state
            .vars
            .insert("reveal_map_center_omt".into(), "(12,-7,0)".into());
    })
    .unwrap();
    let (slot, denial) = offered(&w, id).unwrap();
    assert_eq!(denial, None);
    w.use_item(id, slot).unwrap();
    let chart = w.charts().next().unwrap();
    assert_eq!(chart.center, [12, -7]);

    let mut resumed = game(Wave::CURRENT);
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!("one zone"))
        .unwrap();
    assert_eq!(resumed.charts().next().unwrap().center, [12, -7]);

    let bad = resumed.give_starting_item(kind("sewermap")).unwrap();
    resumed
        .update_item_state(bad, |state| {
            state
                .vars
                .insert("reveal_map_center_omt".into(), "invalid".into());
        })
        .unwrap();
    let (slot2, _) = offered(&resumed, bad).unwrap();
    resumed.use_item(bad, slot2).unwrap();
    assert!(resumed.charts().any(|c| c.center == [0, 0]));

    let bad_z = resumed.give_starting_item(kind("subwaymap")).unwrap();
    resumed
        .update_item_state(bad_z, |state| {
            state
                .vars
                .insert("reveal_map_center_omt".into(), "(12,-7,bad)".into());
        })
        .unwrap();
    let (slot3, _) = offered(&resumed, bad_z).unwrap();
    resumed.use_item(bad_z, slot3).unwrap();
    assert!(resumed
        .charts()
        .any(|c| c.center == [0, 0] && c.terrain == targets("subwaymap").1));

    let extra = resumed.give_starting_item(kind("cavemap")).unwrap();
    resumed
        .update_item_state(extra, |state| {
            state
                .vars
                .insert("reveal_map_center_omt".into(), "(12,-7,0,1)".into());
        })
        .unwrap();
    let (slot4, _) = offered(&resumed, extra).unwrap();
    resumed.use_item(extra, slot4).unwrap();
    assert!(resumed
        .charts()
        .any(|c| c.center == [0, 0] && c.terrain == targets("cavemap").1));
}
