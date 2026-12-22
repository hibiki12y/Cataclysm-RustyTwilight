//! The same deliveries on the whole overmap special, which campaigns of
//! wave 1 visit. The cropped ranch of older campaigns is the reference.
use super::*;

const PASTURE: &str = "ranch_camp_16";
const WELL: Point = Point { x: 5, y: 6 };

fn whole(id: &str) -> (World<'static>, Building<'static>) {
    let d = data();
    let jobs = d.data.community_catalog().unwrap().clone();
    let jobs = jobs
        .with_whole_ranch(Some(id), &d.data, &d.maps, 42)
        .unwrap();
    start_with(id, chain(id, jobs))
}

fn tile(map: &crate::Map<'_>, at: Point) -> (String, Option<String>) {
    let cell = map.at(at).unwrap();
    (
        cell.terrain.id.clone(),
        cell.furniture.map(|f| f.id.clone()),
    )
}

/// Every section must sit where BN's special puts it, and the pond must be
/// painted from the source rows. The southern part has to equal the cropped
/// ranch square by square, so the jobs find the same buildings as before.
#[test]
fn the_whole_ranch_keeps_the_southern_sections_and_adds_the_pasture() {
    let (_, area) = whole(FIRST);
    let (_, old) = start(FIRST);
    let new = area.fresh(0).unwrap();
    let cropped = old.fresh(0).unwrap();
    assert_eq!((new.map().width(), new.map().height()), (216, 216));
    assert_eq!((cropped.map().width(), cropped.map().height()), (168, 96));
    let sections = area.sections(0).unwrap();
    assert_eq!(sections.len(), 81);
    for part in sections {
        let n: u16 = part.map["ranch_camp_".len()..].parse().unwrap();
        let origin = Point {
            x: (n - 1) % 9 * 24,
            y: (n - 1) / 9 * 24,
        };
        assert_eq!((part.origin, part.turns), (origin, 0), "{}", part.map);
    }
    for y in 0..96 {
        for x in 0..168 {
            assert_eq!(
                tile(new.map(), Point { x, y: y + 120 }),
                tile(cropped.map(), Point { x, y }),
                "{x} {y}"
            );
        }
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json/mapgen/ranch_camp.json");
    let source: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let rows = source
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["om_terrain"][0][0] == "ranch_camp_7")
        .unwrap()["object"]["rows"]
        .as_array()
        .unwrap();
    let mut deep = 0;
    for (y, row) in rows.iter().enumerate() {
        for (x, glyph) in row.as_str().unwrap().chars().enumerate() {
            let at = Point {
                x: 144 + x as u16,
                y: y as u16,
            };
            if matches!(glyph, '~' | '`') {
                deep += 1;
                assert!(new
                    .map()
                    .at(at)
                    .unwrap()
                    .terrain
                    .flags
                    .contains("SWIMMABLE"));
            }
        }
    }
    assert!(deep > 100);
}

/// A visitor follows BN's road. Both sides must open on the verge south of
/// the fence, and the foreman's square must not need a tour of the pasture.
#[test]
fn the_whole_ranch_is_entered_along_its_southern_verge() {
    let (initial, area) = whole(FIRST);
    assert_eq!(area.gate(Direction::West), Some(Point { x: 0, y: 214 }));
    assert_eq!(area.gate(Direction::East), Some(Point { x: 215, y: 214 }));
    let mut w = initial.clone();
    visit(&mut w, &area);
    let office = local(&area, 0, "ranch_camp_67", 17, 14);
    let steps = w.walking_route(office).unwrap().steps.len();
    assert!(steps < 140, "{steps}");
    assert!(w.walking_route(Point { x: 215, y: 214 }).is_some());
}

/// A shrub may grow on any square of the verge. The route must then open on
/// the next free one. Its fingerprint is the reason why the job of an older
/// campaign must not even mention the new fields.
#[test]
fn every_seed_opens_the_whole_ranch_beside_the_road() {
    let d = data();
    let jobs = d.data.community_catalog().unwrap().clone();
    let jobs = jobs
        .with_whole_ranch(Some(FIRST), &d.data, &d.maps, 42)
        .unwrap();
    let (jobs, _) = chain(FIRST, jobs);
    for seed in 0..12 {
        let route = Building::mission_route(&d.data, &d.maps, &jobs, FIRST, seed).unwrap();
        for (side, x) in [(Direction::West, 0), (Direction::East, 215)] {
            let gate = route[0].gate(side).unwrap();
            assert!(gate.x == x && gate.y > 200, "seed {seed}: {gate:?}");
        }
    }
    let (old, _) = rules(FIRST);
    let old = serde_json::to_value(&old.missions()[FIRST].site).unwrap();
    assert_eq!(old["ranch_works"], true);
    assert!(old.get("whole_ranch").is_none() && old.get("land").is_none());
}

/// Finish the foreman's line. Save before the visit, on arrival and upstairs.
/// The new residents stand on their BN squares, the northern row of building
/// sections is rebuilt, and the pasture beyond it stays as generated.
#[test]
fn every_foreman_job_changes_its_own_section_of_the_whole_ranch() {
    let (initial, area) = whole(FIRST);
    let mut w = initial.clone();
    for (item, count) in [
        ("2x4", 200),
        ("blanket", 25),
        ("nail", 2500),
        ("salt", 300),
        ("fertilizer_liquid", 30),
        ("rock", 75),
        ("pipe", 50),
        ("motor", 2),
        ("bleach", 150),
        ("1st_aid", 6),
        ("welder", 2),
        ("battery_car", 12),
        ("two_way_radio", 2),
        ("backpack", 5),
        ("brewing_cookbook", 1),
        ("sugar", 80),
        ("glass_sheet", 30),
    ] {
        hand_in(&mut w, item, count);
    }
    let mut w = resume(&w, &area, &initial);
    visit(&mut w, &area);
    let mut w = resume(&w, &area, &initial);
    for (template, section, x, y) in [
        ("ranch_nurse_1", "ranch_camp_50", 5, 16),
        ("ranch_bartender", "ranch_camp_51", 13, 13),
        ("ranch_scavenger_1", "ranch_camp_49", 10, 20),
        ("ranch_crop_overseer", "ranch_camp_57", 12, 7),
    ] {
        let at = local(&area, 0, section, x, y);
        let npc = w.npcs().find(|n| n.template == template).unwrap();
        assert!(
            npc.position
                .x
                .abs_diff(at.x)
                .max(npc.position.y.abs_diff(at.y))
                <= 2,
            "{template} at {:?}",
            npc.position
        );
    }
    for (section, x, y, terrain) in [
        ("ranch_camp_46", 8, 5, "t_dirtmound"),
        ("ranch_camp_65", 23, 0, "t_door_c"),
        ("ranch_camp_52", 1, 10, "t_window"),
    ] {
        let at = local(&area, 0, section, x, y);
        assert_eq!(w.map().at(at).unwrap().terrain.id, terrain, "{section}");
    }
    let fresh = area.fresh(0).unwrap();
    for y in 0..120 {
        for x in 0..216 {
            let at = Point { x, y };
            assert_eq!(tile(w.map(), at), tile(fresh.map(), at), "{at:?}");
        }
    }
    let ladder = local(&area, 0, "ranch_camp_57", 4, 12);
    w.player = ladder;
    area.travel(&mut w, Vertical::Up).unwrap();
    w.populate_residents(area.sections(1), 42).unwrap();
    let mut w = resume(&w, &area, &initial);
    let roof = local(&area, 1, "ranch_camp_52_z1", 1, 10);
    assert_eq!(w.map().at(roof).unwrap().terrain.id, "t_glass_roof");
    area.travel(&mut w, Vertical::Down).unwrap();
    assert_eq!(w.player(), ladder);
}

/// BN has no job for the pasture yet, but data may add one. Give the first
/// job a well and a farmer up there. The cropped ranch has to refuse it. The
/// whole one builds both once, also when the floor was already parked.
#[test]
fn a_job_may_repair_the_northern_pasture() {
    let d = data();
    let mut jobs = d.data.community_catalog().unwrap().clone();
    std::sync::Arc::make_mut(&mut jobs.0)
        .missions
        .get_mut(FIRST)
        .unwrap()
        .site
        .ranch_update
        .as_mut()
        .unwrap()
        .as_array_mut()
        .unwrap()
        .push(json!({
            "om_terrain": PASTURE,
            "set": [{"point":"terrain","id":"t_covered_well","x":WELL.x,"y":WELL.y}],
            "place_npcs": [{"class":"ranch_farmer_1","x":3,"y":4}],
        }));
    let refused = jobs
        .clone()
        .with_ranch_works(Some(FIRST), &d.data, &d.maps, 42)
        .err()
        .unwrap();
    assert!(refused.to_string().contains("unknown Tacoma section"));
    let jobs = jobs
        .with_whole_ranch(Some(FIRST), &d.data, &d.maps, 42)
        .unwrap();
    let (initial, area) = start_with(FIRST, chain(FIRST, jobs));
    let well = local(&area, 0, PASTURE, WELL.x, WELL.y);
    let farmers = |w: &World<'_>| {
        w.npcs()
            .filter(|n| n.template == "ranch_farmer_1" && n.position.y < 120)
            .map(|n| (n.id, n.position))
            .collect::<Vec<_>>()
    };
    for visited in [true, false] {
        let mut w = initial.clone();
        if visited {
            visit(&mut w, &area);
            assert_ne!(w.map().at(well).unwrap().terrain.id, "t_covered_well");
            assert!(farmers(&w).is_empty());
            w.enter_zone("valley", None).unwrap();
        }
        hand_in(&mut w, "2x4", 200);
        let mut w = resume(&w, &area, &initial);
        visit(&mut w, &area);
        assert_eq!(w.map().at(well).unwrap().terrain.id, "t_covered_well");
        let arrived = farmers(&w);
        assert_eq!(arrived.len(), 1);
        assert_eq!(arrived[0].1, local(&area, 0, PASTURE, 3, 4));
        w.enter_zone("valley", None).unwrap();
        let mut w = resume(&w, &area, &initial);
        visit(&mut w, &area);
        assert_eq!(farmers(&w), arrived);
    }
}
