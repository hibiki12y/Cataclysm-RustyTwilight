use super::*;

/// The probe of BN stood on a floor of 132 squares and measured 60 around it.
/// That bubble is smaller than the usual one, so `visibility_scale_factor` was 1.
const HALF: i32 = 65;
const SIZE: i32 = 132;
/// `LIGHT_AMBIENT_MINIMAL` and a sunny noon.
const NIGHT: f32 = 3.7;
const NOON: f32 = 100.;
/// `visibility_threshold` of a new character at rest.
const THRESHOLD: f32 = 3.310_716;
/// `flashlight_on`.
const FLASHLIGHT: f32 = 300.;

const FIELD: Tile = Tile {
    clear: true,
    open: true,
    outside: true,
    airy: false,
    canopy: false,
};
const FLOOR: Tile = Tile {
    open: false,
    outside: false,
    ..FIELD
};
const WALL: Tile = Tile {
    clear: false,
    ..FLOOR
};

/// A floor without neighbours, with the survivor at `[0, 0]`.
fn plan(id: u64, tile: impl Fn(i32, i32) -> Tile) -> Arc<Plan> {
    let tiles = (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (x - HALF, y - HALF)));
    Arc::new(Plan {
        id,
        width: SIZE,
        tiles: tiles.map(|(x, y)| tile(x, y)).collect(),
        lamps: Vec::new(),
    })
}

fn scene(sky: f32, tile: impl Fn(i32, i32) -> Tile) -> Scene {
    Scene {
        corner: [-HALF; 2],
        size: [SIZE; 2],
        shape: Distance::Circular,
        areas: vec![([-HALF; 2], plan(1, tile))],
        weather: 1.,
        veils: Vec::new(),
        sky,
        sun_up: sky > NIGHT,
        shafts: Vec::new(),
        lamps: BTreeMap::new(),
        beacons: Vec::new(),
        shades: Vec::new(),
    }
}

/// A brick house of the probe, with a row of window frames in its north wall.
fn house(x0: i32, y0: i32, [w, h]: [i32; 2], frames: i32) -> impl Fn(i32, i32) -> Tile {
    move |x, y| {
        let (i, j) = (x - x0, y - y0);
        if !(0..w).contains(&i) || !(0..h).contains(&j) {
            FIELD
        } else if j == 0 && (0..frames).contains(&(x + frames / 2)) {
            FLOOR
        } else if i == 0 || j == 0 || i == w - 1 || j == h - 1 {
            WALL
        } else {
            FLOOR
        }
    }
}

/// The squares within 60 that a new character makes out, as the probe counted
/// them.
fn shown(scene: Scene) -> Vec<[i32; 2]> {
    let map = Entry::new(scene, None).map;
    let seen = map.seen_from([0, 0]);
    let around = (-60..=60_i32).flat_map(|y| (-60..=60_i32).map(move |x| [x, y]));
    around
        .filter(|&[x, y]| {
            Distance::Circular.length(x.unsigned_abs() as u16, y.unsigned_abs() as u16) <= 60
        })
        .filter(|&p| {
            let light = map.apparent(&seen, [0, 0], p, 1.);
            light.is_some_and(|l| l >= THRESHOLD)
        })
        .collect()
}

fn count(scene: Scene) -> usize {
    shown(scene).len()
}

fn lit(mut scene: Scene, at: [i32; 2]) -> Scene {
    scene.add_lamp(at, FLASHLIGHT);
    scene
}

/// All numbers here come from a probe that ran in BN itself: it built the same
/// place with `map::ter_set` and counted the squares that `pl_sees`. A lamp on
/// open ground at midnight reaches less far in rain and snow.
#[test]
fn a_lamp_reaches_as_far_as_in_bn_in_every_weather() {
    for (weather, penalty, night, noon) in [
        ("clear", 1., 1245, 11513),
        ("drizzle", 1.03, 1245, 11513),
        ("rain", 1.1, 1125, 11513),
        ("thunder", 1.2, 1005, 11513),
        ("lightning", 1.25, 973, 10741),
        ("snowing", 1.3, 889, 11513),
    ] {
        let sky = match weather {
            "rain" => 70.,
            "thunder" => 60.,
            "lightning" => 55.,
            "snowing" => 80.,
            _ => NOON,
        };
        let mut dark = lit(scene(NIGHT, |_, _| FIELD), [0, 0]);
        dark.weather = penalty;
        assert_eq!(count(dark), night, "midnight, {weather}");
        let mut day = scene(sky, |_, _| FIELD);
        day.weather = penalty;
        assert_eq!(count(day), noon, "noon, {weather}");
    }
}

/// Daylight falls through window frames into a house and the survivor looks out
/// from one, two or four squares behind them. Every count is the one of BN.
#[test]
fn windows_show_what_they_show_in_bn() {
    for (frames, depth, noon) in [
        (1, 1, 1307),
        (1, 2, 852),
        (1, 4, 534),
        (2, 1, 2189),
        (2, 2, 1488),
        (2, 4, 916),
        (3, 1, 3071),
        (3, 2, 2124),
        (3, 4, 1298),
        (5, 1, 3923),
        (5, 2, 3064),
        (5, 4, 1996),
    ] {
        let house = house(-4, -depth, [9, 8], frames);
        assert_eq!(
            count(scene(NOON, house)),
            noon,
            "{frames} frames, {depth} away"
        );
    }
    for (frames, night) in [(1, 165), (2, 234), (3, 303)] {
        let house = house(-4, -2, [9, 8], frames);
        assert_eq!(
            count(lit(scene(NIGHT, house), [0, 0])),
            night,
            "{frames} frames at night"
        );
    }
}

/// A closed house stays dark at noon, so only the next squares show. A lamp
/// shows the whole room, also where a magic shadow sets a low light.
#[test]
fn a_closed_house_is_dark_and_a_shadow_dims_its_square() {
    let closed = || scene(NOON, house(-4, -3, [9, 7], 0));
    assert_eq!(count(closed()), 9);
    let mut shadow = lit(closed(), [0, 0]);
    shadow.shades.push(([2, 0], 3.7));
    assert_eq!(count(shadow.clone()), 63);
    let map = Entry::new(shadow, None).map;
    assert_eq!(map.at([2, 0]), 3.7);
    assert!(map.at([-2, 0]) > 100.);
}

/// Pillars all over the ground cast wedges of shadow. The lamp stands beside
/// the survivor, so the lit squares are not simply the seen ones.
#[test]
fn walls_cast_shadows_away_from_the_lamp() {
    let scatter = |seed: u32| {
        let mut walls = BTreeSet::new();
        let mut s = seed;
        for y in -60..=60_i32 {
            for x in -60..=60_i32 {
                s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
                if (s >> 16) % 100 < 12 && x.abs().max(y.abs()) > 1 {
                    walls.insert((x, y));
                }
            }
        }
        move |x, y| if walls.contains(&(x, y)) { WALL } else { FIELD }
    };
    for (seed, lamp, night) in [(7, [0, 0], 217), (17, [10, 3], 53), (0, [-7, 12], 334)] {
        let scene = lit(scene(NIGHT, scatter(seed)), lamp);
        assert_eq!(count(scene), night, "lamp at {lamp:?}");
    }
}

/// Thin smoke lets everything through, and thick smoke hides what is behind it
/// from the eyes and from the lamp.
#[test]
fn smoke_dims_the_lamp_and_the_view() {
    let smoke = |sky, thick: f32| {
        let mut scene = lit(scene(sky, |_, _| FIELD), [0, 0]);
        scene.veils = (3..12).map(|x| ([x, 3], thick)).collect();
        count(scene)
    };
    assert_eq!((smoke(NIGHT, 0.), smoke(NOON, 0.)), (1134, 10250));
    assert_eq!(smoke(NIGHT, 1.), 1245);
    assert!((1135..1245).contains(&smoke(NIGHT, 10.)));
}

/// Ramps, stairs and pits below the open sky, seen from the floor below: they
/// are as bright as the day and shine a little into the dark around them.
#[test]
fn daylight_falls_down_a_ramp_as_in_bn() {
    let ramp = |x, y| (5..=6).contains(&x) && (0..=1).contains(&y);
    let hole = move |x, y| {
        let pit = (-2..=0).contains(&x) && (10..=12).contains(&y);
        ramp(x, y) || pit || (x, y) == (12, 12)
    };
    for (sky, squares) in [(NOON, 45), (NIGHT, 9)] {
        let mut above = scene(sky, |x, y| Tile {
            airy: hole(x, y),
            ..FIELD
        });
        // The squares of a map count from its corner.
        above.corner = [0, 0];
        above.areas[0].0 = [0, 0];
        let upper = above.areas[0].1.clone();
        let above = Entry::new(above, None).map;
        let mut below = scene(
            NIGHT,
            |x, y| if ramp(x, y) && x == 6 { WALL } else { FLOOR },
        );
        below.sun_up = false;
        below.shafts = above.shafts(&upper, &below.areas[0].1, 1., &BTreeSet::new());
        for shaft in &mut below.shafts {
            shaft.at = shaft.at.map(|v| v - HALF);
        }
        let map = Entry::new(below.clone(), None).map;
        assert_eq!([[5, 0], [4, 0], [12, 12]].map(|p| map.at(p)), [sky; 3]);
        // A single hole shines on its four neighbours only.
        assert!(map.at([3, 0]) > LOW && map.at([3, 3]) == LOW && map.at([14, 12]) == LOW);
        assert_eq!(count(below), squares);
    }
}

/// The cache casts only the rays of new lamps. Whatever changed, the result is
/// the same as without it, and an old scene gives its old map again.
#[test]
fn the_cache_changes_nothing() {
    let cache = LightCache::default();
    let start = lit(scene(NIGHT, house(-4, -2, [9, 8], 2)), [0, 0]);
    let mut scenes = vec![start.clone()];
    let mut change = |f: &dyn Fn(&mut Scene)| {
        let mut next = scenes.last().unwrap().clone();
        f(&mut next);
        scenes.push(next);
    };
    change(&|s| s.add_lamp([10, 10], 20.));
    change(&|s| s.add_lamp([11, 10], 20.));
    change(&|s| s.lamps.clear());
    change(&|s| s.sky = 50.);
    change(&|s| s.veils.push(([0, -1], 10.)));
    change(&|s| {
        s.beacons.push(Beacon {
            at: [0, 20],
            power: 200.,
            arc: Some([270, 45]),
            carrier: Arc::new(vec![[0, 20], [0, 21]]),
        });
    });
    change(&|s| s.beacons[0].at = [1, 20]);
    let first = cache.light(start.clone());
    for scene in scenes {
        let fresh = Entry::new(scene.clone(), None).map;
        let kept = cache.light(scene);
        assert_eq!(kept.light, fresh.light);
        for eyes in [[0, 0], [3, 9], [0, 0], [1, 0], [2, 0]] {
            assert_eq!(kept.seen_from(eyes), fresh.seen_from(eyes));
        }
    }
    assert_eq!(cache.light(start).light, first.light);
}

/// A five-floor column (e.g. ground through Z+4) must not evict the ground
/// light map during recursive upper-floor sunlight queries (#445).
#[test]
fn light_cache_retains_five_floor_column_without_evicting_ground() {
    let cache = LightCache::default();
    let scenes: Vec<_> = (1..=5)
        .map(|id| {
            let mut s = scene(NOON, |x, y| if x == 0 && y == 0 { FLOOR } else { FIELD });
            s.areas = vec![(
                [-HALF; 2],
                plan(id, |x, y| if x == 0 && y == 0 { FLOOR } else { FIELD }),
            )];
            s
        })
        .collect();
    let maps: Vec<_> = scenes.iter().cloned().map(|s| cache.light(s)).collect();
    for (s, expected) in scenes.into_iter().zip(maps) {
        let again = cache.light(s);
        assert!(
            Arc::ptr_eq(&again, &expected),
            "five-floor column evicted cached light map"
        );
    }
}
