//! Tests for BN's map extras of pits, burned and dead ground, ponds, woods, nests, portals
//! and graves (W11:nature).
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

use crt_core::{
    annotations::Note,
    overmap::{Frontier, RegionCoord},
    Catalog, FieldKind, GeneratedMap, MapExtra, MapLibrary, MapSpec, Point, Surroundings, Wave,
    World,
};
use serde_json::json;

const NAMES: [&str; 18] = [
    "mx_crater",
    "mx_portal",
    "mx_portal_in",
    "mx_house_spider",
    "mx_house_wasp",
    "mx_spider",
    "mx_shia",
    "mx_jabberwock",
    "mx_grove",
    "mx_shrubbery",
    "mx_clearcut",
    "mx_pond",
    "mx_clay_deposit",
    "mx_dead_vegetation",
    "mx_point_dead_vegetation",
    "mx_burned_ground",
    "mx_point_burned_ground",
    "mx_grave",
];

fn resources() -> &'static (Catalog, MapLibrary) {
    static RES: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    RES.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_start_maps(&root).unwrap()
    })
}

/// A whole tile of one terrain, with a column of another from `x = 16` on.
fn plot(west: &str, east: &str) -> GeneratedMap<'static> {
    let row = format!("{}{}", "w".repeat(16), "e".repeat(8));
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![row; 24],
        "terrain": { "w": west, "e": east },
    }))
    .unwrap();
    spec.build_populated(&resources().0, 1).unwrap()
}

fn house() -> GeneratedMap<'static> {
    let (data, maps) = resources();
    maps.build_populated(data, "house_01", 3).unwrap()
}

fn apply(
    base: &GeneratedMap<'static>,
    name: &str,
    seed: u64,
    wave: Wave,
) -> Option<GeneratedMap<'static>> {
    let (data, maps) = resources();
    let extra = MapExtra {
        id: name.to_owned(),
        seed,
    };
    maps.apply_extra(data, base, &extra, Surroundings::default(), wave)
        .unwrap()
}

fn run(base: &GeneratedMap<'static>, name: &str, seed: u64) -> GeneratedMap<'static> {
    apply(base, name, seed, Wave::CURRENT).unwrap_or_else(|| panic!("{name} did nothing"))
}

fn points() -> impl Iterator<Item = Point> {
    (0..24).flat_map(|y| (0..24).map(move |x| Point { x, y }))
}

fn terrain_counts(made: &GeneratedMap<'_>) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for at in points() {
        let id = made.map.at(at).unwrap().terrain.id.clone();
        *counts.entry(id).or_default() += 1;
    }
    counts
}

fn count(made: &GeneratedMap<'_>, id: &str) -> usize {
    terrain_counts(made).get(id).copied().unwrap_or(0)
}

fn furniture_at(made: &GeneratedMap<'_>, at: Point) -> Option<String> {
    made.map.at(at)?.furniture.map(|f| f.id.clone())
}

fn furniture_count(made: &GeneratedMap<'_>, id: &str) -> usize {
    points()
        .filter(|&p| furniture_at(made, p).as_deref() == Some(id))
        .count()
}

fn fields(made: &GeneratedMap<'_>, kind: FieldKind) -> usize {
    made.map
        .initial_fields()
        .iter()
        .filter(|f| f.kind == kind)
        .count()
}

fn spawned(made: &GeneratedMap<'_>, part: &str) -> usize {
    made.spawns
        .iter()
        .filter(|s| s.id.contains(part))
        .map(|s| s.count as usize)
        .sum()
}

fn picture(made: &GeneratedMap<'_>) -> String {
    let squares: Vec<_> = points()
        .map(|p| {
            let cell = made.map.at(p).unwrap();
            (
                cell.terrain.id.clone(),
                furniture_at(made, p),
                made.map.initial_radiation(p),
            )
        })
        .collect();
    let notes: Vec<_> = made.map.annotations().collect();
    format!(
        "{squares:?}{:?}{:?}{:?}{notes:?}",
        made.spawns,
        made.map.initial_fields(),
        made.map.initial_traps()
    )
}

/// What: a crater smashes a disc of radius 5 to 8 and nothing outside it. Why: BN bashes a
/// circle and its middle. How: a tile of walls, over several seeds.
#[test]
fn a_crater_smashes_a_disc() {
    let base = plot("t_wall", "t_wall");
    for seed in 0..20 {
        let made = run(&base, "mx_crater", seed);
        let broken: Vec<_> = points()
            .filter(|&p| made.map.at(p).unwrap().terrain.id != "t_wall")
            .collect();
        // A disc of radius 5 has 81 squares, one of radius 8 has 197.
        assert!((81..=197).contains(&broken.len()), "{}", broken.len());
        let width = |of: fn(&Point) -> u16| {
            broken.iter().map(of).max().unwrap() - broken.iter().map(of).min().unwrap()
        };
        assert!(width(|p| p.x) <= 16 && width(|p| p.y) <= 16);
    }
}

/// What: burned ground turns grass to dead grass, ash or leaves it, and trees to stumps,
/// trunks, dead trees or ash. The point variant burns only patches. Why: BN's
/// `burned_ground_parser` and its odds (1/6 ash, then 1/10 spared; 1/4 each for trees). How:
/// a tile of grass and young pines.
#[test]
fn burned_ground_follows_bn_odds() {
    let base = plot("t_grass", "t_tree_pine");
    let made = run(&base, "mx_burned_ground", 5);
    let dirt = count(&made, "t_dirt");
    // 384 grass squares: about 64 ash, 32 spared, 288 dead.
    assert!((230..=300).contains(&count(&made, "t_grass_dead")));
    assert!((15..=55).contains(&count(&made, "t_grass")));
    assert_eq!(count(&made, "t_tree_pine"), 0);
    for id in ["t_trunk", "t_stump", "t_tree_dead"] {
        assert!(count(&made, id) > 10, "{id}");
    }
    let ash = furniture_count(&made, "f_ash");
    assert!(ash > 30 && dirt > ash, "{dirt} {ash}");
    assert!(spawned(&made, "ash") > 0);
    let patch = run(&base, "mx_point_burned_ground", 5);
    let left = count(&patch, "t_grass");
    assert!(left > count(&made, "t_grass") && left < 384, "{left}");
}

/// What: dead vegetation kills grass, trees, shrubs and flowers; the point variant only
/// patches. Why: BN's `dead_vegetation_parser`. How: grass and pines, then a flower bed.
#[test]
fn dead_vegetation_withers_the_plants() {
    let base = plot("t_grass", "t_tree_pine");
    let made = run(&base, "mx_dead_vegetation", 5);
    assert_eq!(count(&made, "t_grass_dead"), 384);
    assert_eq!(count(&made, "t_tree_pine"), 0);
    // The pine is replaced before its flags are read, and the flags are still a tree's.
    assert_eq!(
        count(&made, "t_trunk") + count(&made, "t_stump") + count(&made, "t_tree_dead"),
        192
    );
    let shrubs = run(&plot("t_shrub", "t_shrub"), "mx_dead_vegetation", 5);
    assert_eq!(count(&shrubs, "t_dirt"), 576);
    assert!(spawned(&shrubs, "stick") > 200);
    let patch = run(&base, "mx_point_dead_vegetation", 5);
    let dead = count(&patch, "t_grass_dead");
    assert!(dead > 0 && dead < 384, "{dead}");
}

/// What: a pond is shallow, deep or deep in the middle, with fish; clay makes a small
/// deposit. Why: BN's cellular automata and `rng(1, 3)` for the lake. How: many seeds on
/// grass, until all three kinds of pond have shown.
#[test]
fn ponds_and_clay_are_patches() {
    let base = plot("t_grass", "t_grass");
    let (mut shallow, mut deep, mut mixed, mut fish) = (0, 0, 0, 0);
    for seed in 0..60 {
        let made = run(&base, "mx_pond", seed);
        match (count(&made, "t_water_sh"), count(&made, "t_water_dp")) {
            (0, 0) => {}
            (_, 0) => shallow += 1,
            (0, _) => deep += 1,
            _ => mixed += 1,
        }
        fish += made.spawns.len();
    }
    assert!(
        shallow > 5 && deep > 5 && mixed > 5,
        "{shallow} {deep} {mixed}"
    );
    assert!(fish > 60, "{fish}");
    let made = (0..20)
        .find_map(|seed| apply(&base, "mx_clay_deposit", seed, Wave::CURRENT))
        .unwrap();
    assert!((4..300).contains(&count(&made, "t_clay")));
}

/// What: a grove and a shrubbery spread one plant, a clearcut leaves stumps, and each does
/// nothing without such a plant. Why: BN returns false then. How: plots with and without.
#[test]
fn woods_are_overgrown_or_cut() {
    let base = plot("t_shrub", "t_tree_pine");
    assert_eq!(count(&run(&base, "mx_grove", 1), "t_tree_pine"), 576);
    assert_eq!(count(&run(&base, "mx_shrubbery", 1), "t_shrub"), 576);
    let cut = run(&base, "mx_clearcut", 1);
    assert_eq!((count(&cut, "t_stump"), count(&cut, "t_shrub")), (192, 384));
    let grass = plot("t_grass", "t_grass");
    for name in ["mx_grove", "mx_shrubbery", "mx_clearcut"] {
        assert!(apply(&grass, name, 1, Wave::CURRENT).is_none(), "{name}");
    }
}

/// What: wasps turn a house into paper nests with guards, spiders web it and lay egg sacks,
/// and a spider's nest in the open has its sack in the middle. Why: the acceptance of the
/// nests. How: `house_01` over several seeds, and a tile of grass.
#[test]
fn nests_take_houses_and_ground() {
    let base = house();
    let windows = count(&base, "t_window_domestic");
    let (mut sacks, mut spiders, mut webs) = (0, 0, 0);
    for seed in 0..10 {
        let wasps = run(&base, "mx_house_wasp", seed);
        assert!(count(&wasps, "t_paper") >= 20);
        assert_eq!(
            count(&wasps, "t_door_c") + count(&wasps, "t_door_locked"),
            0
        );
        assert!(count(&wasps, "t_window_domestic") <= windows);
        assert!(spawned(&wasps, "wasp") > 0, "no wasps");

        let made = run(&base, "mx_house_spider", seed);
        sacks += furniture_count(&made, "f_egg_sackbw") + furniture_count(&made, "f_egg_sackcs");
        spiders += spawned(&made, "mon_spider_");
        webs += fields(&made, FieldKind::Web);
    }
    assert!(
        sacks > 0 && spiders > 0 && webs > 100,
        "{sacks} {spiders} {webs}"
    );

    let open = run(&plot("t_grass", "t_grass"), "mx_spider", 2);
    let middle = Point { x: 12, y: 12 };
    assert_eq!(furniture_at(&open, middle).as_deref(), Some("f_egg_sackws"));
    assert!(fields(&open, FieldKind::Web) > 200);
    assert!((1..=2).contains(&spawned(&open, "mon_spider_web")));
}

/// What: a portal is one `tr_portal` in rubble, with up to four nether monsters. Why: the
/// acceptance; what stepping on it does belongs to the trap rules (M04). How: seeds on grass.
#[test]
fn a_portal_brings_its_monsters() {
    let base = plot("t_grass", "t_grass");
    let mut monsters = 0;
    for seed in 0..20 {
        let made = run(&base, "mx_portal", seed);
        let traps = made.map.initial_traps();
        assert_eq!(traps.len(), 1);
        assert_eq!(traps[0].id, "tr_portal");
        let gate = traps[0].position;
        assert!((1..=22).contains(&gate.x) && (1..=22).contains(&gate.y));
        assert!(furniture_count(&made, "f_rubble_rock") >= 9);
        monsters += made.spawns.len();
    }
    assert!(monsters > 10, "{monsters}");
}

/// What: each of the things that come through a tear shows: fungus, monsters, cracks, dead
/// and irradiated ground, lava with fire, and a mi-go camp. Why: BN's `rng(1, 7)`; only the
/// artifact is left out. How: walk seeds until each has been seen.
#[test]
fn a_tear_brings_its_seven_things() {
    let base = plot("t_grass", "t_grass");
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..120 {
        let made = run(&base, "mx_portal_in", seed);
        // The tear beside a lava seam can fall off the tile, as in BN.
        let tears = fields(&made, FieldKind::Fatigue);
        assert!(
            tears == 1 || tears == 0 && count(&made, "t_lava") > 0,
            "seed {seed}"
        );
        if count(&made, "t_fungus") > 0 {
            seen.insert("fungus");
        }
        if count(&made, "t_pit") > 0 {
            seen.insert("cracks");
        }
        if points().any(|p| made.map.initial_radiation(p).unwrap() >= 20) {
            assert!(count(&made, "t_grass_dead") > 100);
            seen.insert("radiation");
        }
        if count(&made, "t_lava") > 0 {
            assert!(fields(&made, FieldKind::Fire) > 0);
            seen.insert("lava");
        }
        if count(&made, "t_floor_resin") > 0 {
            seen.insert("camp");
        }
        if !made.spawns.is_empty() && count(&made, "t_grass") == 576 {
            seen.insert("monsters");
        }
    }
    assert_eq!(seen.len(), 6, "{seen:?}");
}

/// What: a grave has a marker with a text of BN's `grave_label` list, and one in twenty is a
/// famous grave. Why: BN's `mx_grave`. How: seeds on grass, reading the signs.
#[test]
fn a_grave_has_its_marker() {
    let base = plot("t_grass", "t_grass");
    let (mut common, mut famous) = (0, 0);
    for seed in 0..300 {
        let made = run(&base, "mx_grave", seed);
        assert!(count(&made, "t_grave_new") >= 1);
        let texts: Vec<_> = made
            .map
            .annotations()
            .filter_map(|n| match &n.note {
                Note::Sign(text) => Some(text.source.clone()),
                _ => None,
            })
            .collect();
        assert!(!texts.is_empty() && texts.iter().all(|t| !t.is_empty()));
        if texts
            .iter()
            .any(|t| t == "Wilson" || t == "R." || t == "Wiggle your big toe.")
        {
            famous += 1;
        } else {
            assert!(texts.iter().all(|t| t != "<grave_label>"), "{texts:?}");
            common += 1;
        }
    }
    assert!(famous > 0 && common > 250, "{famous} {common}");
}

/// What: Shia is there once in 5000 rolls and a fleshy shambler always stands in the middle.
/// Why: BN's odds. How: 20,000 seeds for Shia.
#[test]
fn the_rare_guest_is_rare() {
    let base = plot("t_grass", "t_grass");
    let found = (0..20_000)
        .filter(|&seed| apply(&base, "mx_shia", seed, Wave::CURRENT).is_some())
        .count();
    assert!((1..=15).contains(&found), "{found}");
    let made = run(&base, "mx_jabberwock", 1);
    assert_eq!(spawned(&made, "mon_fleshy_shambler"), 1);
}

/// What: the same seed makes the same map, and a campaign before the gate gets none of these.
/// Why: replays and released saves. How: every extra twice, and once at 0.209.0.
#[test]
fn nature_extras_are_fixed_by_the_seed_and_gated() {
    let old = Wave::of_release("0.209.0").unwrap();
    for name in NAMES {
        let base = if name.starts_with("mx_house") {
            house()
        } else {
            plot("t_grass", "t_tree_pine")
        };
        assert!(apply(&base, name, 9, old).is_none(), "{name}");
        let (a, b) = (
            apply(&base, name, 9, Wave::CURRENT),
            apply(&base, name, 9, Wave::CURRENT),
        );
        assert_eq!(a.as_ref().map(picture), b.as_ref().map(picture), "{name}");
    }
}

/// What: a saved game in a region with one of these extras opens again with the same ground.
/// Why: the extra is drawn anew on restore from the region's seed. How: search frontier
/// regions for one, save, and restore onto a freshly generated map.
#[test]
fn a_region_with_a_nature_extra_survives_a_reload() {
    let (data, maps) = resources();
    let frontier = Frontier::new(42).with_wave(Some(Wave::CURRENT));
    let coords = (-12..=12).flat_map(|x| (-12..=12).map(move |y| RegionCoord::new(x, y)));
    for coord in coords.filter(|&c| c != RegionCoord::VALLEY) {
        let region = frontier.generate(data, maps, coord).unwrap();
        if !region.extra.as_deref().is_some_and(|e| NAMES.contains(&e)) {
            continue;
        }
        let seed = frontier.region_seed(coord);
        let entry = points()
            .find(|&p| region.generated.map.standing_cost(p).is_some())
            .unwrap();
        let mut w = World::from_frontier(region.generated, seed, entry).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        let snap = w.snapshot().unwrap();
        let fresh = frontier.generate(data, maps, coord).unwrap();
        let mut again = World::from_frontier(fresh.generated, seed, entry).unwrap();
        again.enable_wave(Wave::CURRENT).unwrap();
        again.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        let bytes = |s| serde_json::to_vec(s).unwrap();
        assert_eq!(bytes(&again.snapshot().unwrap()), bytes(&snap));
        return;
    }
    panic!("no region with a nature extra");
}
