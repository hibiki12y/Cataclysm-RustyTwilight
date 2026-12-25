//! The planned floors below the frontier through the keys of the client.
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
        survivor: Some(Survivor::new(catalog)),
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

/// A seed whose city south of the shelter has a manhole, and a sewer that goes on to a
/// second manhole next door.
fn seeds() -> impl Iterator<Item = (u64, Direction)> {
    let home = LevelCoord {
        region: RegionCoord::new(0, 1),
        z: -1,
    };
    (1..2000).filter_map(move |seed| {
        let plan = Frontier::new(seed).with_wave(Some(Wave::CURRENT));
        let Some(Tunnel::Sewer {
            sides,
            manhole: true,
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

/// What: pry a manhole open, climb down, walk the sewer to the next region and climb out
/// through a closed cover. Why: this is the whole path of a player; a region that was only
/// reached below ground must be drawn, named and restored. How: walking, crossing and stair
/// keys and the work list, with a save and load in the sewer and on the far side.
#[test]
fn a_sewer_leads_from_one_manhole_to_the_next() {
    let (seed, dir) = seeds().next().expect("a seed with two manholes");
    let mut s = campaign(seed);
    let exit = s.mission.region_exit(Direction::South).expect("south exit");
    walk_to(&mut s, exit);
    s.cross_boundary(Direction::South).unwrap();

    let cover = squares(&s, |c| c.terrain.id == "t_manhole_cover");
    assert_eq!(cover.len(), 1);
    let cover = cover[0];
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
    walk_to(&mut s, beside);
    let mut table = Table::new(&s);
    for _ in 0..200 {
        if s.mission.world.map().at(cover).unwrap().terrain.id == "t_manhole" {
            break;
        }
        let offer = s
            .mission
            .world
            .nearby_offers()
            .into_iter()
            .find(|o| o.job.id == "pry")
            .expect("prying is offered");
        table.done(Command::Panel { id: "work".into() }, &mut s);
        table.done(
            Command::Choose {
                panel: "work".into(),
                row: offer.row(),
                action: '.',
            },
            &mut s,
        );
        if s.panel().is_some() {
            table.press(Input::Esc, &mut s);
        }
    }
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
