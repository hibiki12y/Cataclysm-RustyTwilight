//! Compare assembled BN layouts with the actual generated sections, then traverse them.
use crt_core::{
    character::CharacterCatalog,
    overmap::{Overmap, Site, SiteCatalog, SiteStairs, SiteStart, Vertical},
    Action, Calendar, Catalog, Direction, Distance, MapLibrary, Outcome, Point, World,
};
use std::{path::Path, sync::OnceLock};

fn checkout() -> &'static (Catalog, MapLibrary, SiteCatalog, CharacterCatalog) {
    static DATA: OnceLock<(Catalog, MapLibrary, SiteCatalog, CharacterCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
        let sites = data.site_catalog().unwrap();
        let characters = data.character_catalog().unwrap();
        (data, maps, sites, characters)
    })
}

fn point(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn fresh(seed: u64, loc: &str) -> (World<'static>, SiteStart<'static>, Point) {
    let (data, maps, sites, chars) = checkout();
    let region = Overmap::new(seed);
    let home = region.landmark(Site::Shelter).unwrap();
    let mut w = World::new(region.generate_layered(data).unwrap(), home).unwrap();
    let ids = chars.projected_start_maps(loc, data, maps);
    let start = sites
        .prepare_expedition(&mut w, &region, maps, loc, &ids)
        .unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.set_manual_pickup(true);
    (w, start, home)
}

fn resume(w: &World<'_>, mut base: World<'_>, start: &SiteStart) {
    let snap = w.snapshot().unwrap();
    let (data, maps, _, _) = checkout();
    base.restore_snapshot(&snap, |id| {
        assert_eq!(id, SiteStairs::ZONE);
        start.stairs.as_ref().unwrap().generate(data, maps)
    })
    .unwrap();
    base.validate_site_zones(start.stairs.as_ref()).unwrap();
    assert_eq!(
        serde_json::to_vec(&snap).unwrap(),
        serde_json::to_vec(&base.snapshot().unwrap()).unwrap()
    );
}

/// Exercise the constrained scenarios, including a restore on each side of
/// the one-way basement ascent and a check that the unlocked walk is absent.
#[test]
fn constraints() {
    let (_, maps, _, _) = checkout();
    let cases = [
        ("sloc_basement_game", "basement"),
        ("sloc_basement_hidden_lab", "basement_hidden_lab_stairs"),
        ("sloc_deserted_island", "island_sand"),
        ("sloc_mi-go_camp", "mi-go_camp1"),
        ("sloc_ice_lab_finale", "ice_lab_finale"),
        ("sloc_lab_finale", "lab_finale"),
        ("sloc_lab_random", "lab_stairs"),
        ("sloc_ice_lab_stairs", "ice_lab_stairs"),
    ];
    for seed in [0, 42, 12345, u64::MAX] {
        for (loc, name) in cases {
            let (mut w, start, home) = fresh(seed, loc);
            assert_eq!(start.site.map, name, "{loc} {seed}");
            let base = w.clone();
            assert!(!start.site.fallback);
            start.activate(&mut w, maps).unwrap();
            assert_eq!(w.player(), start.site.position);
            resume(&w, base.clone(), &start);
            if let Some(s) = &start.stairs {
                assert!(s.matches_vertical(&w, Vertical::Up));
                s.travel(&mut w).unwrap();
                assert_eq!(w.player(), s.down);
                let path = w.map().route(w.player(), home, Distance::Circular);
                assert_eq!(path.is_some(), s.ascent_only);
                resume(&w, base, &start);
                assert_eq!(s.matches_vertical(&w, Vertical::Down), !s.ascent_only);
                let at = w.elapsed_moves();
                assert_eq!(s.travel(&mut w).is_err(), s.ascent_only);
                assert_eq!(w.elapsed_moves() == at, s.ascent_only);
            }
        }
    }
}

fn walk(w: &mut World<'_>, to: Point) {
    for d in w.walking_route(to).unwrap().steps {
        w.apply(Action::Step(d));
    }
    assert_eq!(w.player(), to);
    assert!(w.hp() > 0);
}

fn fetch(w: &mut World<'_>, name: &str) -> u64 {
    let item = w.instances().find(|i| w.item_id(i.kind) == name).unwrap();
    let p = item.position.unwrap();
    let to = std::iter::once(p)
        .chain(Direction::ALL.into_iter().filter_map(|d| p.neighbor(d)))
        .filter_map(|q| Some((w.walking_route(q)?.moves, q)))
        .min_by_key(|(n, _)| *n)
        .unwrap()
        .1;
    walk(w, to);
    assert_eq!(
        w.apply(Action::Pickup(item.id)),
        Outcome::PickedUp(item.kind)
    );
    assert_eq!(w.instance(item.id).unwrap().position, None);
    item.id
}

/// Walk to the real dock and pick up one of its ropes. Replaying the map
/// must leave just the other rope on the floor and preserve the carried ID.
#[test]
fn collect_a_dock_rope() {
    let (mut w, start, _) = fresh(0, "sloc_deserted_island");
    let rope = checkout().0.item_kind("rope_30").unwrap();
    let base = w.clone();
    let remaining = |w: &World<'_>| {
        w.instances()
            .filter(|i| i.kind == rope && i.position.is_some())
            .count()
    };
    assert_eq!(remaining(&w), 2);
    fetch(&mut w, "rope_30");
    assert_eq!(remaining(&w), 1);
    assert_eq!(w.count(rope), 1);
    resume(&w, base, &start);
}

/// A locked exit must still be usable. Descend empty-handed, then
/// fetch the mask placed in the break room and use the installed reader.
#[test]
fn the_break_room_has_its_own_way_out() {
    use crt_core::{
        work::{Target, WorkEnd, Worker},
        Survivor, Wave,
    };

    let (data, maps, _, _) = checkout();
    let (mut w, start, _) = fresh(42, "sloc_restaraunt_foodplace_break_room");
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    let column = start.building.as_ref().unwrap();
    let b = &column.building;
    start.activate(&mut w, maps).unwrap();
    walk(&mut w, column.stairs()[0].0);
    b.travel(&mut w, Vertical::Down).unwrap();
    assert_eq!(w.elevation(), 0);
    let gate = b.gate(Direction::West).unwrap();
    assert!(w.walking_route(gate).is_none());
    let reader = point(21, 21);
    let door = point(22, 21);
    assert_eq!(w.map().at(reader).unwrap().terrain.id, "t_card_fp");
    assert_eq!(w.map().at(door).unwrap().terrain.id, "t_door_metal_locked");
    let swipe = |w: &World<'_>| {
        w.work_offers(Worker::Survivor, &Target::Square(reader))
            .into_iter()
            .find(|o| o.job.id == "press_mask")
    };
    assert!(swipe(&w).is_none());
    b.travel(&mut w, Vertical::Up).unwrap();
    let mask = fetch(&mut w, "foodperson_mask");
    assert!(w.worn_armor_ids().any(|id| id == mask));
    walk(&mut w, column.stairs()[0].0);
    b.travel(&mut w, Vertical::Down).unwrap();
    let report = w
        .start_work("press_mask", swipe(&w).unwrap().order, 100)
        .unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    assert_eq!(w.map().at(door).unwrap().terrain.id, "t_door_metal_c");
    walk(&mut w, gate);
}

/// Fetch the actual science card from the concourse. After three
/// ascents only a swipe at the ground-floor reader opens the locked exit.
#[test]
fn concourse_requires_its_card_and_three_ascents() {
    let (_, maps, _, _) = checkout();
    let (mut w, start, _) = fresh(42, "sloc_lab_concourse_area");
    let column = start.building.as_ref().unwrap();
    let b = &column.building;
    start.activate(&mut w, maps).unwrap();
    assert_eq!(w.elevation(), -3);
    let key = fetch(&mut w, "id_science");
    for &(from, to) in column.stairs() {
        walk(&mut w, from);
        b.travel(&mut w, Vertical::Up).unwrap();
        assert_eq!(w.player(), to);
    }
    assert_eq!(w.elevation(), 0);
    let outside = b.gate(Direction::West).unwrap();
    assert!(w.walking_route(outside).is_none());
    walk(&mut w, point(53, 9));
    assert_eq!(
        w.map().at(point(52, 8)).unwrap().terrain.id,
        "t_door_metal_locked"
    );
    assert!(w.use_science_id(point(52, 9)).unwrap() > 0);
    assert!(w.instance(key).is_none());
    assert!(w.walking_route(outside).is_some());
    for &(from, to) in column.stairs().iter().rev() {
        walk(&mut w, to);
        b.travel(&mut w, Vertical::Down).unwrap();
        assert_eq!(w.player(), from);
    }
    assert_eq!(w.elevation(), -3);
}

/// Recover the seeded ID, climb back out, use it at the installed reader
/// and cross the actual doors. A dismissed turret must never become a kill.
#[test]
fn escape_through_the_card_reader() {
    let (data, maps, _, _) = checkout();
    let card = data.item_kind("id_science").unwrap();
    for loc in [
        "sloc_lab_finale",
        "sloc_ice_lab_finale",
        "sloc_lab_random",
        "sloc_ice_lab_stairs",
    ] {
        let (mut w, start, home) = fresh(1, loc);
        w.enable_lifecycle(1).unwrap();
        let base = w.clone();
        let s = start.stairs.as_ref().unwrap();
        start.activate(&mut w, maps).unwrap();
        assert_eq!(
            w.map().width(),
            if loc.ends_with("finale") { 24 } else { 48 }
        );
        let key = fetch(&mut w, "id_science");
        walk(&mut w, s.up);
        s.travel(&mut w).unwrap();
        assert_eq!(w.instance(key).unwrap().kind, card);
        let reader = point(s.down.x - 1, s.down.y - 21);
        let door = point(reader.x + 1, reader.y);
        let t = w.elapsed_moves();
        assert!(w.use_science_id(reader).is_err());
        assert_eq!(w.elapsed_moves(), t);
        assert_eq!(w.count(card), 1);
        assert!(w.walking_route(home).is_none());
        walk(&mut w, point(reader.x + 1, reader.y + 1));
        let mut no_card = w.clone();
        assert!(no_card.consume(card));
        let before = serde_json::to_vec(&no_card.snapshot().unwrap()).unwrap();
        assert!(no_card.use_science_id(reader).is_err());
        assert_eq!(
            before,
            serde_json::to_vec(&no_card.snapshot().unwrap()).unwrap()
        );
        assert_eq!(w.monsters().len(), 1);
        let kills = w.kills();
        let t = w.elapsed_moves();
        assert_eq!(w.use_science_id(reader).unwrap(), 2);
        assert_eq!(w.elapsed_moves() - t, u64::from(crt_core::MOVES_PER_TURN));
        assert!(w.monsters().is_empty());
        assert_eq!(w.corpses().count(), 0);
        assert_eq!(w.kills(), kills);
        assert_eq!(w.count(card), 0);
        assert!(w.instance(key).is_none());
        assert_eq!(w.map().at(door).unwrap().terrain.id, "t_door_metal_c");
        resume(&w, base.clone(), &start);
        walk(&mut w, door);
        walk(&mut w, home);
        assert_eq!(w.map().at(door).unwrap().terrain.id, "t_door_metal_o");
        resume(&w, base, &start);
    }
}

/// Start a real Basement Dweller with only the profession's carrying capacity.
/// Recover a generated jar upstairs, eat one portion and resume with the same ID.
#[test]
fn forage_after_leaving_the_basement() {
    let (data, maps, sites, chars) = checkout();
    let seed = 0;
    let location = "sloc_basement_game";
    let profile = chars
        .create(
            data,
            &crt_core::character::CharacterOptions {
                scenario: "basement_dweller".into(),
                location: Some(location.into()),
                ..Default::default()
            },
            seed,
        )
        .unwrap();
    let region = Overmap::new(seed);
    let ids = chars.projected_start_maps(&profile.location, data, maps);
    let mut w = World::new(
        region.generate_layered(data).unwrap(),
        region.landmark(Site::Shelter).unwrap(),
    )
    .unwrap();
    let start = sites
        .prepare_expedition(&mut w, &region, maps, &profile.location, &ids)
        .unwrap();
    w.set_manual_pickup(true);
    w.equip_profile(&profile).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_needs().unwrap();
    let mut restored = w.clone();
    start.activate(&mut w, maps).unwrap();
    let stairs = start.stairs.as_ref().unwrap();
    assert!(stairs.ascent_only);
    stairs.travel(&mut w).unwrap();
    let honey = data.item_kind("honey_glassed").unwrap();
    assert_eq!(w.count(honey), 0);
    let key = fetch(&mut w, "honey_glassed");
    let pack = w.food(key).unwrap();
    assert_eq!(pack.portions, 10);
    assert_eq!(w.needs().unwrap().hunger, 100);
    let expected = w.after_consuming(key).unwrap();
    assert_eq!(w.apply(Action::Consume(key)), Outcome::Consumed(honey));
    assert_eq!(w.needs().unwrap().hunger, 53);
    assert_eq!(w.needs().unwrap().stomach_kcal, expected.stomach_kcal);
    let snap = w.snapshot().unwrap();
    restored
        .restore_snapshot(&snap, |id| {
            assert_eq!(id, SiteStairs::ZONE);
            stairs.generate(data, maps)
        })
        .unwrap();
    restored.validate_site_zones(Some(stairs)).unwrap();
    assert_eq!(restored.food(key).unwrap().portions, 9);
    assert_eq!(restored.instance(key).unwrap().position, None);
    assert_eq!(restored.needs(), w.needs());
    assert_eq!(restored.load(), w.load());
    assert_eq!(
        serde_json::to_vec(&snap).unwrap(),
        serde_json::to_vec(&restored.snapshot().unwrap()).unwrap()
    );
}

/// Check actual BN floor variants across seeds. Descents have to be reachable
/// through the generated layout and the bottom must supply a real science card.
#[test]
fn layered_laboratory_layouts() {
    let (data, maps, _, _) = checkout();
    let mut lamps = 0;
    for loc in ["sloc_lab_random", "sloc_ice_lab_stairs"] {
        // Seed 104 scatters a pack onto a free-looking spawn anchor.
        for seed in [42, 0, 10, 104, 12345, u64::MAX] {
            let (mut w, start, _) = fresh(seed, loc);
            let stairs = start.stairs.as_ref().unwrap();
            w.enable_senses(Calendar::default()).unwrap();
            w.enable_layered_floors(Some(stairs)).unwrap();
            start.activate(&mut w, maps).unwrap();
            for (i, id) in ["scenario/lower", "scenario/lab/2", "scenario/lab/3"]
                .into_iter()
                .enumerate()
            {
                let floor = stairs.generate_lab_floor(data, maps, id).unwrap();
                let map = floor.map();
                assert_eq!(map.elevation(), -1 - i as i8);
                assert_eq!(map.width(), 24);
                lamps += (0..map.width())
                    .map(|x| {
                        (0..map.height())
                            .filter(|&y| {
                                map.at(point(x, y)).unwrap().terrain.id.ends_with("_olight")
                            })
                            .count()
                    })
                    .sum::<usize>();
                let (up, down) = map.lab_landings().unwrap();
                let up = up.unwrap();
                let route = down.and_then(|d| map.route(up, d, Distance::Circular));
                if i < 2 {
                    assert!(route.is_some());
                    let landing = down.unwrap();
                    assert!(floor.items_at(landing).is_empty());
                    assert!(floor.monsters().iter().all(|m| m.position != landing));
                } else {
                    assert!(down.is_none());
                    assert!(floor
                        .instances()
                        .any(|it| floor.item_id(it.kind) == "id_science"));
                }
            }
        }
    }
    assert!(lamps > 0);
}

/// Walk the ice lab's registered stairs, wait through a cold tick and regenerate
/// every visited floor on load. Returning must use the original down landing.
#[test]
fn layered_laboratory_cold_and_return_landings() {
    let (data, maps, _, _) = checkout();
    let (mut w, start, _) = fresh(0, "sloc_ice_lab_stairs");
    let stairs = start.stairs.as_ref().unwrap();
    w.enable_environment(Calendar::default(), 0).unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_layered_floors(Some(stairs)).unwrap();
    let mut base = w.clone();
    start.activate(&mut w, maps).unwrap();
    assert_eq!(w.local_temperature_c(), Some(-19.));
    assert!(stairs
        .generate_lab_floor(data, maps, "scenario/lab/02")
        .is_err());
    assert!(!stairs.matches_lab(&w, Vertical::Down));
    w.advance_time(6000).unwrap();
    assert!(w.exposure().unwrap().body_temp_centi_c < 3700);
    let mut landings = Vec::new();
    for (depth, cold) in [(-2, -27.), (-3, -32.)] {
        let landing = w.map().lab_landings().unwrap().1.unwrap();
        landings.push(landing);
        walk(&mut w, landing);
        stairs.travel_lab(&mut w, maps, Vertical::Down).unwrap();
        assert_eq!(w.elevation(), depth);
        assert_eq!(w.local_temperature_c(), Some(cold));
        assert_eq!(w.map().lab_landings().unwrap().0, Some(w.player()));
    }
    let snap = w.snapshot().unwrap();
    base.restore_snapshot(&snap, |id| stairs.generate_lab_floor(data, maps, id))
        .unwrap();
    base.validate_site_zones(Some(stairs)).unwrap();
    assert_eq!(
        serde_json::to_vec(&snap).unwrap(),
        serde_json::to_vec(&base.snapshot().unwrap()).unwrap()
    );
    assert!(!stairs.matches_lab(&base, Vertical::Down));
    for landing in landings.into_iter().rev() {
        let up = base.map().lab_landings().unwrap().0.unwrap();
        walk(&mut base, up);
        stairs.travel_lab(&mut base, maps, Vertical::Up).unwrap();
        assert_eq!(base.player(), landing);
    }
    walk(&mut base, stairs.up);
    stairs.travel(&mut base).unwrap();
    assert_eq!(base.player(), stairs.down);
    assert!(base.local_temperature_c().unwrap() < base.weather().unwrap().temperature_c - 9.);
}
