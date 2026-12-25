//! The planned floors below the frontier through the keys of the client:
//! sewers (`z = -1`), subway (`z = -2`), and multi-floor caverns (`z = -1..-3`).
use crt_core::{
    overmap::{Frontier, LevelCoord, RegionCoord, Tunnel, Vertical},
    Catalog, Direction, MapLibrary, Point, Survivor, Wave,
};

use crate::{
    checkpoint,
    client::{tests::Table, Command, Input},
    controls::{step_key, Session},
    mission::Start,
};

const SIDES: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

fn data() -> &'static (Catalog, MapLibrary) {
    static DATA: std::sync::OnceLock<(Catalog, MapLibrary)> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        crate::compat::start_maps(&root, None).unwrap()
    })
}

fn campaign(seed: u64) -> Session<'static> {
    let (catalog, maps) = data();
    let mission = Start {
        campaign: true,
        seed: Some(seed),
        survivor: Some(Survivor {
            strength: 20,
            dexterity: 20,
            melee: 10,
            ..Survivor::new(catalog)
        }),
        ..Default::default()
    }
    .build(catalog, Some(maps))
    .unwrap();
    let mut session = Session::new(mission);
    session.safe_mode.enabled = false;
    session
}

/// Walk to a place. Strike whatever stands next to the survivor first.
fn walk_to(s: &mut Session<'_>, goal: Point) {
    for _ in 0..600 {
        let world = &s.mission.world;
        let at = world.player();
        assert!(world.hp() > 0, "died on the way to {goal:?}");
        if at == goal {
            return;
        }
        let enemy = Direction::ALL.into_iter().find(|&dir| {
            let next = at.neighbor(dir);
            world.monsters().iter().any(|m| Some(m.position) == next)
        });
        let dir = enemy.unwrap_or_else(|| world.walking_route(goal).expect("a way").steps[0]);
        s.key(step_key(dir)).unwrap();
    }
    panic!("{goal:?} is out of reach");
}

fn squares(s: &Session<'_>, wanted: impl Fn(crt_core::Cell<'_>) -> bool) -> Vec<Point> {
    let map = s.mission.world.map();
    (0..map.height())
        .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
        .filter(|&p| map.at(p).is_some_and(&wanted))
        .collect()
}

fn resume(s: &Session<'_>) -> Session<'static> {
    let (catalog, maps) = data();
    let bytes = checkpoint::encode(catalog, s).unwrap();
    let mut back = checkpoint::decode_with_maps(&bytes, catalog, maps).unwrap();
    assert_eq!(crate::report(&back.mission), crate::report(&s.mission));
    assert_eq!(checkpoint::encode(catalog, &back).unwrap(), bytes);
    back.safe_mode.enabled = false;
    back
}

fn pry_manhole(s: &mut Session<'static>, cover: Point) {
    let beside = Direction::ALL
        .into_iter()
        .filter_map(|d| cover.neighbor(d))
        .filter(|&p| s.mission.world.walking_route(p).is_some())
        .min_by_key(|&p| s.mission.world.walking_route(p).unwrap().steps.len())
        .unwrap();
    s.mission
        .world
        .place_single_by_id(beside, "crowbar")
        .unwrap();
    walk_to(s, beside);
    let mut table = Table::new(s);
    for _ in 0..200 {
        if s.mission.world.map().at(cover).unwrap().terrain.id == "t_manhole" {
            return;
        }
        let offer = s
            .mission
            .world
            .nearby_offers()
            .into_iter()
            .find(|o| o.job.id == "pry")
            .expect("prying is offered");
        table.done(Command::Panel { id: "work".into() }, s);
        table.done(
            Command::Choose {
                panel: "work".into(),
                row: offer.row(),
                action: '.',
            },
            s,
        );
        if s.panel().is_some() {
            table.press(Input::Esc, s);
        }
    }
    panic!("manhole did not open");
}

/// A seed whose city south of the shelter has a manhole, and a sewer that goes on to a
/// second manhole next door.
fn sewer_seeds() -> impl Iterator<Item = (u64, Direction)> {
    let home = LevelCoord {
        region: RegionCoord::new(0, 1),
        z: -1,
    };
    (1..2000).filter_map(move |seed| {
        let plan = Frontier::new(seed).with_wave(Some(Wave::CURRENT));
        let Some(Tunnel::Sewer {
            sides,
            manhole: true,
            ..
        }) = plan.tunnel(home)
        else {
            return None;
        };
        SIDES.into_iter().zip(sides).find_map(|(dir, open)| {
            let next = LevelCoord {
                region: home.region.neighbor(dir)?,
                ..home
            };
            let manhole = matches!(plan.tunnel(next), Some(Tunnel::Sewer { manhole: true, .. }));
            (open && manhole).then_some((seed, dir))
        })
    })
}

/// A seed whose city south of the shelter has a sewer station above a subway
/// that leads into a neighboring subway section.
fn subway_seeds() -> impl Iterator<Item = (u64, Direction)> {
    let home = LevelCoord {
        region: RegionCoord::new(0, 1),
        z: -1,
    };
    (1..2000).filter_map(move |seed| {
        let plan = Frontier::new(seed).with_wave(Some(Wave::CURRENT));
        if !matches!(
            plan.tunnel(home),
            Some(Tunnel::Sewer {
                manhole: true,
                station: true,
                ..
            })
        ) {
            return None;
        }
        let sub = LevelCoord { z: -2, ..home };
        let Some(Tunnel::Subway {
            sides,
            stairs: true,
        }) = plan.tunnel(sub)
        else {
            return None;
        };
        SIDES
            .into_iter()
            .zip(sides)
            .find_map(|(dir, open)| open.then_some((seed, dir)))
    })
}

/// A seed with a multi-floor cavern directly at `(2, 1)` (three crossings from valley).
fn cavern_seed() -> u64 {
    let at = RegionCoord::new(2, 1);
    (1..2000)
        .find(|&seed| {
            let plan = Frontier::new(seed).with_wave(Some(Wave::CURRENT));
            matches!(
                plan.tunnel(LevelCoord { region: at, z: -1 }),
                Some(Tunnel::Cavern {
                    up: true,
                    down: true,
                    ..
                })
            )
        })
        .expect("a seed with a cavern at (2, 1)")
}

/// What: pry a manhole open, climb down, walk the sewer to the next region and climb out
/// through a closed cover. Why: this is the whole path of a player; a region that was only
/// reached below ground must be drawn, named and restored. How: walking, crossing and stair
/// keys and the work list, with a save and load in the sewer and on the far side.
#[test]
fn a_sewer_leads_from_one_manhole_to_the_next() {
    let (seed, dir) = sewer_seeds().next().expect("a seed with two manholes");
    let mut s = campaign(seed);
    let exit = s.mission.region_exit(Direction::South).expect("south exit");
    walk_to(&mut s, exit);
    s.cross_boundary(Direction::South).unwrap();

    let cover = squares(&s, |c| c.terrain.id == "t_manhole_cover");
    assert_eq!(cover.len(), 1);
    let cover = cover[0];
    pry_manhole(&mut s, cover);
    walk_to(&mut s, cover);
    s.key('[').unwrap();
    assert_eq!(s.mission.world.elevation(), -1);
    assert_eq!(s.mission.region_name(), "sewer");
    assert!(!squares(&s, |c| c.terrain.id == "t_sewage").is_empty());

    let mut s = resume(&s);
    let exit = s.mission.region_exit(dir).expect("the sewer goes on");
    walk_to(&mut s, exit);
    s.cross_boundary(dir).unwrap();
    assert_eq!(s.mission.world.elevation(), -1);
    let next = RegionCoord::new(0, 1).neighbor(dir).unwrap();
    assert_eq!(s.mission.region_coord(), next);
    assert!(s.mission.visited_regions().all(|r| r != next));

    let ladder = squares(&s, |c| Vertical::Up.available(c));
    walk_to(&mut s, ladder[0]);
    let mut s = resume(&s);
    s.key(']').unwrap();
    assert_eq!(s.mission.world.elevation(), 0);
    assert!(s.mission.visited_regions().any(|r| r == next));
    assert_eq!(
        s.mission
            .world
            .map()
            .at(s.mission.world.player())
            .unwrap()
            .terrain
            .id,
        "t_manhole"
    );
    let s = resume(&s);
    assert_eq!(s.mission.region_coord(), next);
}

/// What: descend from surface (`z = 0`) through a sewer station (`z = -1`) to the subway
/// (`z = -2`), walk into a neighboring subway section, save/resume, and climb back up to
/// the street. Why: multi-floor subway stations must connect seamlessly and restore cleanly.
/// How: drive the full trip through client keys and checkpoints at each underground level.
#[test]
fn a_subway_connects_below_a_sewer_station() {
    let (seed, dir) = subway_seeds().next().expect("a seed with a subway station");
    let mut s = campaign(seed);
    let exit = s.mission.region_exit(Direction::South).expect("south exit");
    walk_to(&mut s, exit);
    s.cross_boundary(Direction::South).unwrap();

    let cover = squares(&s, |c| c.terrain.id == "t_manhole_cover")[0];
    pry_manhole(&mut s, cover);
    walk_to(&mut s, cover);
    s.key('[').unwrap();
    assert_eq!(s.mission.world.elevation(), -1);
    assert_eq!(s.mission.region_name(), "sewer");

    let stairs_down = squares(&s, |c| Vertical::Down.available(c));
    assert_eq!(stairs_down.len(), 1);
    walk_to(&mut s, stairs_down[0]);
    s.key('[').unwrap();
    assert_eq!(s.mission.world.elevation(), -2);
    assert_eq!(s.mission.region_name(), "subway");
    assert!(!squares(&s, |c| c.terrain.id.starts_with("t_railroad_")).is_empty());

    let mut s = resume(&s);
    let exit = s.mission.region_exit(dir).expect("the subway goes on");
    walk_to(&mut s, exit);
    s.cross_boundary(dir).unwrap();
    let next = RegionCoord::new(0, 1).neighbor(dir).unwrap();
    assert_eq!(s.mission.world.elevation(), -2);
    assert_eq!(s.mission.region_coord(), next);
    let mut s = resume(&s);

    let back = SIDES[(SIDES.iter().position(|&d| d == dir).unwrap() + 2) % 4];
    let back_exit = s.mission.region_exit(back).expect("return subway passage");
    walk_to(&mut s, back_exit);
    s.cross_boundary(back).unwrap();
    assert_eq!(s.mission.region_coord(), RegionCoord::new(0, 1));
    let up = squares(&s, |c| Vertical::Up.available(c))[0];
    walk_to(&mut s, up);
    s.key(']').unwrap();
    assert_eq!(s.mission.world.elevation(), -1);
    let ladder = squares(&s, |c| Vertical::Up.available(c))[0];
    walk_to(&mut s, ladder);
    s.key(']').unwrap();
    assert_eq!(s.mission.world.elevation(), 0);
    assert_eq!(s.mission.region_coord(), RegionCoord::new(0, 1));
    let _ = resume(&s);
}

/// What: descend from wilderness surface (`z = 0`) into a cavern (`z = -1`) and down to its
/// second floor (`z = -2`), save/resume at each level, and climb back out. Why: multi-floor
/// caverns must link surface and underground slopes deterministically across saves. How: walk
/// from valley to `(2, 1)`, descend both rock slopes, reload mid-trip, and return to surface.
#[test]
fn a_cavern_descends_two_floors_and_resumes() {
    let seed = cavern_seed();
    let mut s = campaign(seed);
    for dir in [Direction::East, Direction::East, Direction::South] {
        let exit = s.mission.region_exit(dir).expect("path to cavern");
        walk_to(&mut s, exit);
        s.cross_boundary(dir).unwrap();
    }
    assert_eq!(s.mission.region_coord(), RegionCoord::new(2, 1));
    let slope = squares(&s, |c| c.terrain.id == "t_slope_down");
    assert_eq!(slope.len(), 1);
    walk_to(&mut s, slope[0]);
    s.key('[').unwrap();
    assert_eq!(s.mission.world.elevation(), -1);
    assert_eq!(s.mission.region_name(), "cavern");
    let mut s = resume(&s);

    let lower = squares(&s, |c| Vertical::Down.available(c));
    assert_eq!(lower.len(), 1);
    walk_to(&mut s, lower[0]);
    s.key('[').unwrap();
    assert_eq!(s.mission.world.elevation(), -2);
    assert_eq!(s.mission.region_name(), "cavern");
    let mut s = resume(&s);

    let up = squares(&s, |c| Vertical::Up.available(c))[0];
    walk_to(&mut s, up);
    s.key(']').unwrap();
    assert_eq!(s.mission.world.elevation(), -1);
    let up = squares(&s, |c| Vertical::Up.available(c))[0];
    walk_to(&mut s, up);
    s.key(']').unwrap();
    assert_eq!(s.mission.world.elevation(), 0);
    assert_eq!(s.mission.region_coord(), RegionCoord::new(2, 1));
    let _ = resume(&s);
}

/// What: tampered checkpoints and tunnel sets with a skipped `z = -1` floor, a distant
/// disconnected planned tunnel, or an isolated `manhole: false` sewer section. Why: a
/// restored campaign must reject any tunnel floor not reachable from the valley through real
/// horizontal edges and vertical portals. How: delete `region/0/1/-1` from a real subway
/// checkpoint before `decode_with_maps`, and pass disconnected/isolated `LevelCoord`s to
/// `Campaign::validate`.
#[test]
fn disconnected_and_skipped_tunnel_zones_are_rejected() {
    let (catalog, maps) = data();
    let (seed, _) = subway_seeds().next().expect("a seed with a subway station");
    let mut s = campaign(seed);
    let exit = s.mission.region_exit(Direction::South).expect("south exit");
    walk_to(&mut s, exit);
    s.cross_boundary(Direction::South).unwrap();
    let cover = squares(&s, |c| c.terrain.id == "t_manhole_cover")[0];
    pry_manhole(&mut s, cover);
    walk_to(&mut s, cover);
    s.key('[').unwrap();
    let stairs_down = squares(&s, |c| Vertical::Down.available(c))[0];
    walk_to(&mut s, stairs_down);
    s.key('[').unwrap();
    assert_eq!(s.mission.world.elevation(), -2);

    // Full checkpoint decode rejects skipping the intermediate z = -1 floor.
    let bytes = checkpoint::encode(catalog, &s).unwrap();
    let mut file: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let skipped = LevelCoord {
        region: RegionCoord::new(0, 1),
        z: -1,
    }
    .zone_id();
    let zones = file["game"]["state"]["world"]["zones"]
        .as_array_mut()
        .unwrap();
    let before = zones.len();
    zones.retain(|z| z["id"] != skipped.as_str());
    assert_eq!(zones.len() + 1, before);
    for (section, field) in [
        ("lifecycle", "zones"),
        ("settlement", "zones"),
        ("environment", "parked"),
        ("environment", "parked_at"),
        ("traps", "areas"),
        ("senses", "zones"),
    ] {
        if let Some(map) = file["game"]["state"]["world"][section][field].as_object_mut() {
            map.remove(&skipped);
        }
    }
    for (section, field) in [("community", "populated"), ("vehicles", "populated")] {
        if let Some(list) = file["game"]["state"]["world"][section][field].as_array_mut() {
            list.retain(|id| id != skipped.as_str());
        }
    }
    if let Some(passages) = file["game"]["state"]["world"]["senses"]["passages"].as_array_mut() {
        passages.retain(|p| p["upper"] != skipped.as_str() && p["lower"] != skipped.as_str());
    }
    let tampered = checkpoint::signed(file).unwrap();
    let err = match checkpoint::decode_with_maps(&tampered, catalog, maps) {
        Ok(_) => panic!("expected skipped z=-1 checkpoint to fail"),
        Err(err) => err,
    };
    assert!(
        format!("{err:#}").contains("disconnected tunnel floor")
            || format!("{err:#}").contains("saved perception rules changed"),
        "unexpected error: {err:#}"
    );

    // Campaign::validate directly rejects skipping z = -1 even when (0, 1) surface is visited.
    let campaign = s.mission.campaign.as_ref().unwrap();
    let skipped_only = std::collections::BTreeSet::from([LevelCoord {
        region: RegionCoord::new(0, 1),
        z: -2,
    }]);
    let err = campaign.validate(&skipped_only).unwrap_err();
    assert!(err.to_string().contains("disconnected tunnel floor"));

    // Campaign::validate rejects a distant planned tunnel with no connecting path.
    let plan = Frontier::new(seed).with_wave(Some(Wave::CURRENT));
    let distant = (6..=12)
        .flat_map(|y| (6..=12).map(move |x| RegionCoord::new(x, y)))
        .map(|region| LevelCoord { region, z: -2 })
        .find(|&coord| matches!(plan.tunnel(coord), Some(Tunnel::Subway { .. })))
        .expect("a distant subway section");
    let mut with_distant = campaign.tunneled(&s.mission.world);
    with_distant.insert(distant);
    let err = campaign.validate(&with_distant).unwrap_err();
    assert!(err.to_string().contains("disconnected tunnel floor"));

    // Campaign::validate rejects a manhole: false sewer even when its surface is visited.
    let no_manhole_seed = (1..2000)
        .find(|&s| {
            matches!(
                Frontier::new(s)
                    .with_wave(Some(Wave::CURRENT))
                    .tunnel(LevelCoord {
                        region: RegionCoord::new(0, 1),
                        z: -1,
                    }),
                Some(Tunnel::Sewer { manhole: false, .. })
            )
        })
        .expect("a seed whose (0, 1) sewer has no manhole");
    let mut surface_only = self::campaign(no_manhole_seed);
    let exit = surface_only
        .mission
        .region_exit(Direction::South)
        .expect("south exit");
    walk_to(&mut surface_only, exit);
    surface_only.cross_boundary(Direction::South).unwrap();
    let only_isolated = std::collections::BTreeSet::from([LevelCoord {
        region: RegionCoord::new(0, 1),
        z: -1,
    }]);
    let err = surface_only
        .mission
        .campaign
        .as_ref()
        .unwrap()
        .validate(&only_isolated)
        .unwrap_err();
    assert!(err.to_string().contains("disconnected tunnel floor"));
}
