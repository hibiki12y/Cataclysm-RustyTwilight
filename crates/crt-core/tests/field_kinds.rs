//! Every field kind of BN: its rules, one turn of its behavior, its import
//! and its save. The numbers of `CELLS`, `PLUMES` and the vents were measured
//! with tests/rusty_twilight/sm_field_kinds_test.cpp in BN.
use crt_core::{
    BnSave, Calendar, Catalog,
    FieldKind::{self, *},
    MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{fs, path::Path, path::PathBuf, sync::OnceLock};

const MINUTE: u32 = 6000;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| Catalog::load(&json_dir()).unwrap())
}
fn json_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")
}
/// The field types of BN in the order of its file.
fn types() -> &'static [Value] {
    static TYPES: OnceLock<Vec<Value>> = OnceLock::new();
    TYPES.get_or_init(|| {
        let text = fs::read_to_string(json_dir().join("field_type.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    })
}
fn levels(kind: FieldKind) -> u8 {
    let row = types().iter().find(|t| t["id"] == kind.id()).unwrap();
    row["intensity_levels"].as_array().unwrap().len() as u8
}

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}
/// `#` is rock, `.` soil in the open, `_` rock floor under a roof, `w` deep
/// water and `T` a wall that burns. The survivor starts in the first corner.
fn bare(rows: &[String]) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({"rows":rows,"fill_ter":"t_dirt","terrain":{
        "#":"t_rock",".":"t_dirt","_":"t_rock_floor","w":"t_water_dp","T":"t_wall_wood"}}))
    .unwrap();
    World::new(spec.build(data()).unwrap(), at(0, 0)).unwrap()
}
fn older(rows: &[String], seed: u64) -> World<'static> {
    let mut world = bare(rows);
    world.enable_environment(Calendar::default(), seed).unwrap();
    world
}
fn world(rows: &[String], seed: u64) -> World<'static> {
    let mut world = bare(rows);
    world.enable_wave(Wave::CURRENT).unwrap();
    world.enable_environment(Calendar::default(), seed).unwrap();
    world
}
/// One closed cell for each kind, with rock around every one of them.
fn cells(count: usize) -> (Vec<String>, Vec<Point>) {
    let places: Vec<_> = (0..count as u16)
        .map(|i| at(2 + 2 * (i % 10), 2 + 2 * (i / 10)))
        .collect();
    let height = places.last().unwrap().y + 2;
    let mut rows = vec![vec!['#'; 23]; usize::from(height)];
    rows[0][0] = '_';
    for p in &places {
        rows[usize::from(p.y)][usize::from(p.x)] = '_';
    }
    (rows.into_iter().map(String::from_iter).collect(), places)
}
fn open(size: usize) -> Vec<String> {
    vec![".".repeat(size); size]
}
fn everywhere(world: &World<'_>) -> Vec<(Point, FieldKind, u8)> {
    let map = world.map();
    (0..map.height())
        .flat_map(|y| (0..map.width()).map(move |x| at(x, y)))
        .flat_map(|p| world.fields_at(p).map(move |(kind, n)| (p, kind, n)))
        .collect()
}
fn total(world: &World<'_>, kind: FieldKind) -> (usize, u32) {
    let held: Vec<_> = everywhere(world)
        .into_iter()
        .filter(|row| row.1 == kind)
        .collect();
    (held.len(), held.iter().map(|row| u32::from(row.2)).sum())
}
fn saved(world: &World<'_>) -> Value {
    serde_json::to_value(world.snapshot().unwrap()).unwrap()
}
fn seeds() -> std::ops::Range<u64> {
    1..17
}

/// Read BN's own file beside the catalog. A new type there, a lost level or a
/// kind without an id must fail here instead of vanishing from an import.
#[test]
fn every_native_type_has_a_kind_with_its_levels() {
    assert_eq!(types().len(), 86);
    let (rows, places) = cells(1);
    let mut world = world(&rows, 42);
    for row in types() {
        let id = row["id"].as_str().unwrap();
        let Some(kind) = FieldKind::from_id(id) else {
            assert_eq!(id, "fd_null");
            continue;
        };
        assert_eq!(kind.id(), id);
        assert_eq!(serde_json::to_value(kind).unwrap(), json!(id));
        let most = levels(kind);
        assert!(world.place_field(places[0], id, most + 1).is_err(), "{id}");
        assert!(world.place_field(places[0], id, 0).is_err(), "{id}");
        world.place_field(places[0], id, most).unwrap();
        assert_eq!(world.field_at(places[0], kind), most, "{id}");
        // A second field stacks, but never above the last level.
        world.place_field(places[0], id, 1).unwrap();
        assert_eq!(world.field_at(places[0], kind), most, "{id}");
    }
    assert_eq!(world.fields_at(places[0]).count(), 85);
    assert_eq!(FieldKind::ALL.len(), 85);
    assert!(world.place_field(places[0], "fd_null", 1).is_err());
    assert!(world.place_field(places[0], "fd_nowhere", 1).is_err());
}

/// The random stream and the checksums of older games depend on the order of
/// the first 14 kinds. New kinds may only follow them.
#[test]
fn the_classic_kinds_keep_their_places() {
    let classic = [
        Fire,
        Smoke,
        ToxicGas,
        NuclearGas,
        Web,
        FungalHaze,
        Acid,
        Electricity,
        Fog,
        ColdAir,
        Water,
        FungicidalGas,
        Bile,
        Milk,
    ];
    assert_eq!(FieldKind::ALL[..14], classic);
    for (i, kind) in FieldKind::ALL.iter().enumerate() {
        assert_eq!(*kind as usize, i, "{}", kind.id());
        assert_eq!(kind.classic(), i < 14, "{}", kind.id());
    }
}

/// Kinds that keep every level for ten minutes in BN, in a closed cell.
const LASTING: &[FieldKind] = &[
    AcidWater,
    Alcohol,
    AlcoholStrong,
    Blood,
    BloodInsect,
    BloodInvertebrate,
    BloodVeggy,
    Chemical,
    Condiment,
    CookingOil,
    Fatigue,
    Fuel,
    GibsFlesh,
    GibsInsect,
    GibsInvertebrate,
    GibsVeggy,
    Glue,
    IndustrialLubricant,
    Juice,
    Mutagen,
    Oil,
    PlutoniumSlurry,
    SaltWater,
    Sewage,
    Slime,
    SoapyWater,
    Soda,
    StickyFuel,
    Syrup,
    Tea,
];
/// These fill other tiles, so BN measured them outside of the cells. See
/// `vents_burst_like_their_native_models` and the tests of the bees.
const SOURCES: &[FieldKind] = &[GasVent, SmokeVent, TindalosRift, ShockVent, Bees];

/// What BN measured for the others after one and after ten minutes, for a
/// field that starts at the given intensity.
const CELLS: &[(u8, (u8, u8), &[FieldKind])] = &[
    (
        1,
        (0, 0),
        &[
            Dazzling,
            FireVent,
            FlameBurst,
            GasRemover,
            Laser,
            PhysicalStatic,
            Plasma,
            Shadow,
            Spotlight,
        ],
    ),
    (
        1,
        (1, 0),
        &[
            ColdAir1,
            ColdAir3,
            ColdAir4,
            Cracksmoke,
            HotAir1,
            HotAir2,
            HotAir3,
            HotAir4,
            HotAirSauna,
            Methsmoke,
            MigoAtmosphere,
            PollenTriffid,
            Sap,
            Sludge,
            SwampGas,
            TearGas,
            Weedsmoke,
        ],
    ),
    (1, (3, 2), &[AcidVent]),
    (
        1,
        (1, 1),
        &[
            Bluntsmoke,
            Cigsmoke,
            Foamcrete,
            FogKraken,
            Incendiary,
            InsecticidalGas,
            PushItems,
            RelaxGas,
            TindalosGas,
        ],
    ),
    (2, (0, 0), &[FireVent, Laser, Plasma]),
    (
        2,
        (1, 0),
        &[
            ColdAir1,
            ColdAir3,
            ColdAir4,
            Cracksmoke,
            HotAir1,
            HotAir2,
            HotAir3,
            HotAir4,
            HotAirSauna,
            Methsmoke,
            MigoAtmosphere,
            PollenTriffid,
            SwampGas,
            Weedsmoke,
        ],
    ),
    (
        2,
        (1, 1),
        &[
            Bluntsmoke,
            Cigsmoke,
            FogKraken,
            Incendiary,
            InsecticidalGas,
            RelaxGas,
            TindalosGas,
        ],
    ),
    (2, (2, 0), &[Sap, TearGas]),
    (2, (2, 1), &[Sludge]),
    (2, (2, 2), &[Foamcrete]),
    (2, (2, 3), &[AcidVent]),
    (3, (0, 0), &[FireVent, Laser, Plasma]),
    (
        3,
        (1, 0),
        &[
            ColdAir1,
            ColdAir3,
            ColdAir4,
            Cracksmoke,
            HotAir1,
            HotAir2,
            HotAir3,
            HotAir4,
            HotAirSauna,
            Methsmoke,
            MigoAtmosphere,
            Weedsmoke,
        ],
    ),
    (
        3,
        (1, 1),
        &[
            Bluntsmoke,
            Cigsmoke,
            FogKraken,
            Incendiary,
            InsecticidalGas,
            TindalosGas,
        ],
    ),
    (3, (2, 1), &[RelaxGas, SwampGas]),
    (3, (3, 0), &[Sap, TearGas]),
    (3, (3, 2), &[AcidVent, Sludge]),
];

/// The half-life rolls differ between the games. The level that BN measured
/// must therefore lie between the least and the most of several seeds. The
/// table has to name every new kind at every level it can start with.
#[test]
fn closed_cells_decay_within_the_native_limits() {
    let table: Vec<_> = CELLS
        .iter()
        .copied()
        .chain((1..=3).map(|n| (n, (n, n), LASTING)))
        .collect();
    for level in 1..=3 {
        let mut named: Vec<_> = table
            .iter()
            .filter(|row| row.0 == level)
            .flat_map(|row| row.2.iter().copied())
            .collect();
        named.sort_unstable();
        let mut expected = FieldKind::ALL[14..].to_vec();
        expected.retain(|kind| !SOURCES.contains(kind) && levels(*kind) >= level);
        assert_eq!(named, expected, "level {level}");
    }
    for (start, native, kinds) in table {
        let (rows, places) = cells(kinds.len());
        let mut spread = vec![[(u8::MAX, 0); 2]; kinds.len()];
        for seed in seeds() {
            let mut world = world(&rows, seed);
            for (&kind, &p) in kinds.iter().zip(&places) {
                world.place_field(p, kind.id(), start).unwrap();
            }
            for (step, minutes) in [1, 9].into_iter().enumerate() {
                world.advance_time(minutes * MINUTE).unwrap();
                for ((&kind, &p), limits) in kinds.iter().zip(&places).zip(&mut spread) {
                    let n = world.field_at(p, kind);
                    let (least, most) = &mut limits[step];
                    (*least, *most) = ((*least).min(n), (*most).max(n));
                }
            }
        }
        for (kind, limits) in kinds.iter().zip(spread) {
            for ((least, most), n) in limits.into_iter().zip([native.0, native.1]) {
                assert!(
                    (least..=most).contains(&n),
                    "{} from {start}: BN {n}, here {least}..={most}",
                    kind.id()
                );
            }
        }
    }
}

/// An odd ripple has no half-life. Every six hours it grows one level with a
/// chance of one in ten, up to the third. Watch forty of them for five days,
/// hour by hour. They may grow only at one hour of the six and never by two
/// levels, and the share that grows must be near a tenth.
#[test]
fn a_ripple_in_reality_grows_every_six_hours_by_chance() {
    let (rows, places) = cells(40);
    let mut world = world(&rows, 3);
    for &p in &places {
        world.place_field(p, "fd_fatigue", 1).unwrap();
    }
    let level = |world: &World<'_>| -> Vec<u8> {
        places.iter().map(|&p| world.field_at(p, Fatigue)).collect()
    };
    let mut before = level(&world);
    let mut chances = [0; 6];
    let mut grown = [0; 6];
    for hour in 0..120 {
        world.advance_time(60 * MINUTE).unwrap();
        let now = level(&world);
        for (old, new) in before.iter().zip(&now) {
            assert!((*old..=3.min(old + 1)).contains(new), "{old} to {new}");
            chances[hour % 6] += u32::from(*old < 3);
            grown[hour % 6] += u32::from(new > old);
        }
        before = now;
    }
    let busy: Vec<_> = (0..6).filter(|&h| grown[h] > 0).collect();
    assert_eq!(busy.len(), 1, "{grown:?}");
    let share = f64::from(grown[busy[0]]) / f64::from(chances[busy[0]]);
    assert!((0.05..0.16).contains(&share), "{grown:?} of {chances:?}");
    assert!(before.contains(&3), "{before:?}");
}

/// Gas at its highest level in an open pen of nine tiles, with the total that
/// BN measured after one and after ten minutes.
const PLUMES: &[(FieldKind, u32, u32)] = &[
    (RelaxGas, 3, 3),
    (Cigsmoke, 3, 3),
    (Incendiary, 3, 3),
    (InsecticidalGas, 3, 3),
    (FogKraken, 3, 3),
    (Bluntsmoke, 3, 2),
    (TindalosGas, 3, 2),
    (TearGas, 3, 0),
    (SwampGas, 3, 0),
    (Weedsmoke, 2, 0),
    (ColdAir1, 2, 0),
    (HotAir4, 2, 0),
    (HotAirSauna, 2, 0),
    (MigoAtmosphere, 2, 0),
    (PollenTriffid, 2, 0),
    (Cracksmoke, 1, 0),
    (Methsmoke, 1, 0),
];

/// Diffusion moves intensity and never creates it. The gas stays between the
/// rocks, spreads out within a minute and fades as fast as in BN.
#[test]
fn open_gas_spreads_thin_and_never_grows() {
    let rows: Vec<_> = ["_######", "###...#", "###...#", "###...#", "#######"]
        .map(String::from)
        .to_vec();
    for &(kind, minute, ten) in PLUMES {
        let mut spread = [(u32::MAX, 0); 2];
        for seed in seeds() {
            let mut world = world(&rows, seed);
            // The native run had a clear sky.
            if world.weather().unwrap().rain {
                continue;
            }
            world
                .place_field(at(4, 2), kind.id(), levels(kind))
                .unwrap();
            let mut before = u32::from(levels(kind));
            for second in 1..=600 {
                world.advance_time(100).unwrap();
                let (tiles, now) = total(&world, kind);
                assert!(now <= before, "{} grew", kind.id());
                before = now;
                if let Some(step) = [60, 600].iter().position(|&s| s == second) {
                    let (least, most) = &mut spread[step];
                    (*least, *most) = ((*least).min(now), (*most).max(now));
                    assert_eq!(tiles as u32, now, "{} is in a heap", kind.id());
                }
            }
            for (p, _, _) in everywhere(&world) {
                assert!((3..=5).contains(&p.x) && (1..=3).contains(&p.y));
            }
        }
        for ((least, most), n) in spread.into_iter().zip([minute, ten]) {
            assert!(
                (least..=most).contains(&n),
                "{}: BN {n}, here {least}..={most}",
                kind.id()
            );
        }
    }
}

/// Vents do nothing in the second that placed them. Then each one fills the
/// same 25 tiles as in BN, and a shock vent throws its bolts.
#[test]
fn vents_burst_like_their_native_models() {
    for (vent, gas) in [
        (GasVent, ToxicGas),
        (SmokeVent, Smoke),
        (TindalosRift, TindalosGas),
    ] {
        let mut world = world(&open(25), 7);
        let p = at(12, 12);
        world.place_field(p, vent.id(), 3).unwrap();
        world.advance_time(100).unwrap();
        assert_eq!(total(&world, gas), (0, 0));
        world.advance_time(100).unwrap();
        assert_eq!(total(&world, gas), (25, 75), "{}", vent.id());
        for (q, _, _) in everywhere(&world) {
            assert!(q.x.abs_diff(12) <= 2 && q.y.abs_diff(12) <= 2);
        }
        assert_eq!(world.field_at(p, vent), 3);
        assert_eq!(world.signed_field_age_at(p, vent), Some(2));
    }
    for seed in seeds() {
        let mut world = world(&open(41), seed);
        let p = at(20, 20);
        world.place_field(p, "fd_shock_vent", 1).unwrap();
        world.advance_time(100).unwrap();
        assert_eq!(total(&world, Electricity), (0, 0));
        world.advance_time(100).unwrap();
        assert_eq!(world.field_at(p, ShockVent), 3);
        let (tiles, sum) = total(&world, Electricity);
        assert!((1..=72).contains(&tiles) && sum <= 216, "{tiles} {sum}");
        for (q, _, _) in everywhere(&world) {
            assert!(q.x.abs_diff(20) <= 12 && q.y.abs_diff(20) <= 12);
        }
    }
}

/// A swarm moves as a whole. It dies in smoke and cannot leave a closed cell.
#[test]
fn bees_keep_their_number_until_something_kills_them() {
    let mut world = world(&open(21), 7);
    world.place_field(at(10, 10), "fd_bees", 3).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..60 {
        world.advance_time(100).unwrap();
        assert_eq!(total(&world, Bees), (1, 3));
        let here = everywhere(&world).into_iter().find(|row| row.1 == Bees);
        seen.insert((here.unwrap().0.x, here.unwrap().0.y));
    }
    assert!(seen.len() > 5, "{seen:?}");
    let (rows, places) = cells(2);
    let mut world = self::world(&rows, 7);
    for p in &places {
        world.place_field(*p, "fd_bees", 2).unwrap();
    }
    world.place_field(places[1], "fd_smoke", 1).unwrap();
    world.advance_time(200).unwrap();
    assert_eq!(world.field_at(places[0], Bees), 2);
    assert_eq!(world.field_at(places[1], Bees), 0);
}

/// A swarm loses a level when two dice with as many sides as its age in
/// seconds exceed its half-life of 100 minutes. That cannot happen in the
/// first 50 minutes and is almost certain within an hour. A swarm that flies
/// about must fade on the same schedule as one in a closed cell.
#[test]
fn a_flying_swarm_fades_like_a_caged_one() {
    for seed in 1..5 {
        let (cage, places) = cells(1);
        for (rows, p) in [(open(21), at(10, 10)), (cage, places[0])] {
            let mut world = world(&rows, seed);
            world.place_field(p, "fd_bees", 3).unwrap();
            let mut minutes = 0;
            for (now, level) in [(50, 3), (100, 2), (150, 1), (180, 0)] {
                world.advance_time((now - minutes) * MINUTE).unwrap();
                minutes = now;
                let swarms = usize::from(level > 0);
                assert_eq!(
                    total(&world, Bees),
                    (swarms, level),
                    "{seed}: {now} minutes"
                );
            }
            assert!(!world.restless_fields(), "nothing is left to simulate");
        }
    }
}

/// A vent two tiles away fills the survivor's tile with toxic gas in its
/// second turn, and the gas first hurts in the fifth second. That must wake a
/// sleeper at once, and not at the end of the minute.
#[test]
fn a_vent_wakes_a_sleeper_in_the_second_it_hurts() {
    let mut world = bare(&open(9));
    world.seed_combat(7);
    world.set_survivor(Survivor::new(data())).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.enable_injuries().unwrap();
    world.enable_needs().unwrap();
    world.enable_environment(Calendar::default(), 7).unwrap();
    world.place_field(at(2, 2), "fd_gas_vent", 3).unwrap();
    world.sleep(10 * MINUTE).unwrap();
    assert!(world.damage_taken() > 0);
    assert_eq!(world.elapsed_moves(), 500);
}

/// Incendiary smoke lights fuel and burning walls beside it. Bare rock stays
/// cold, and the puddle of fuel is gone afterward.
#[test]
fn incendiary_smoke_lights_fuel_and_wood_only() {
    let rows: Vec<_> = ["_#####", "#___##", "#_T_##", "######"]
        .map(String::from)
        .to_vec();
    let mut world = world(&rows, 7);
    world.place_field(at(2, 1), "fd_incendiary", 1).unwrap();
    world.place_field(at(1, 1), "fd_fuel", 3).unwrap();
    let mut fuelled = 0;
    for _ in 0..59 {
        world.advance_time(100).unwrap();
        fuelled = fuelled.max(world.field_at(at(1, 1), Fire));
        assert_eq!(world.field_at(at(3, 1), Fire), 0);
        assert_eq!(world.field_at(at(2, 1), Fire), 0);
    }
    assert_eq!(world.field_at(at(1, 1), Fuel), 0);
    assert_eq!(fuelled, 3);
    assert!(world.field_at(at(2, 2), Fire) > 0);
}

/// The ionizing field removes dangerous gas around it and nothing else.
#[test]
fn a_gas_remover_takes_only_dangerous_gas() {
    let mut removed = 0;
    for seed in seeds() {
        let mut world = world(&open(9), seed);
        for (x, y) in (3..=5).flat_map(|x| (3..=5).map(move |y| (x, y))) {
            for id in ["fd_tear_gas", "fd_cold_air1", "fd_blood"] {
                world.place_field(at(x, y), id, 1).unwrap();
            }
        }
        world.place_field(at(4, 4), "fd_gas_remover", 1).unwrap();
        world.advance_time(200).unwrap();
        let (left, _) = total(&world, TearGas);
        assert!((8..=9).contains(&left));
        removed += 9 - left;
        assert_eq!(total(&world, ColdAir1).0, 9);
        assert_eq!(total(&world, Blood).0, 9);
    }
    assert!(removed > 0);
}

/// Water and rain both shorten the life of a stain. BN adds the seconds of
/// each to its age, so the same stain under a roof is still there.
#[test]
fn stains_wash_away_in_water_and_rain() {
    let rows: Vec<_> = ["_####", "#w#_#", "#####"].map(String::from).to_vec();
    let mut game = world(&rows, 7);
    for p in [at(1, 1), at(3, 1)] {
        game.place_field(p, "fd_fuel", 1).unwrap();
    }
    game.advance_time(20 * 100).unwrap();
    assert_eq!(game.field_at(at(1, 1), Fuel), 0);
    assert_eq!(game.signed_field_age_at(at(3, 1), Fuel), Some(20));

    let rows: Vec<_> = ["_####", "#.#_#", "#####"].map(String::from).to_vec();
    let (mut game, factor) = (1..500)
        .find_map(|seed| {
            let game = world(&rows, seed);
            let weather = game.weather().unwrap();
            let factor = [0, 5, 15, 30, 45][usize::from(weather.precipitation)];
            (weather.rain && factor > 0).then_some((game, factor))
        })
        .expect("a rainy start");
    for p in [at(1, 1), at(3, 1)] {
        game.place_field(p, "fd_blood", 3).unwrap();
    }
    game.advance_time(10 * 100).unwrap();
    assert_eq!(
        game.signed_field_age_at(at(1, 1), Blood),
        Some(10 * (1 + factor / 2)),
        "blood takes half of the rain, in whole seconds"
    );
    assert_eq!(game.signed_field_age_at(at(3, 1), Blood), Some(10));
}

/// A pool of nuclear waste raises the radiation of its own tile. A splash of
/// it does not.
#[test]
fn deep_nuclear_waste_contaminates_the_ground() {
    let (rows, places) = cells(2);
    let mut world = bare(&rows);
    world.enable_wave(Wave::CURRENT).unwrap();
    world.enable_environment(Calendar::default(), 7).unwrap();
    world.enable_radiation(0).unwrap();
    world
        .place_field(places[0], "fd_plutonium_slurry", 3)
        .unwrap();
    world
        .place_field(places[1], "fd_plutonium_slurry", 2)
        .unwrap();
    world.advance_time(MINUTE).unwrap();
    assert!(world.radiation_at(places[0]).unwrap() > 0);
    assert_eq!(world.radiation_at(places[1]), Some(0));
}

/// A small catalog with the field types of BN after `edit` changed one.
fn altered(name: &str, id: &str, edit: impl Fn(&mut Value)) -> Catalog {
    let mut rows = types().to_vec();
    edit(rows.iter_mut().find(|row| row["id"] == id).unwrap());
    rows.push(json!({"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","move_cost":2}));
    let dir = std::env::temp_dir().join(format!("crt-{name}-{id}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let files = Files(dir);
    fs::create_dir(&files.0).unwrap();
    fs::write(files.0.join("data.json"), Value::Array(rows).to_string()).unwrap();
    Catalog::load(&files.0).unwrap()
}
/// A new game on open soil that uses the rules of `data`.
fn soil(data: &Catalog) -> World<'_> {
    soil_in(data, Wave::CURRENT, Calendar::default())
}
/// The same at midnight with the rules of a release, for one that can see.
fn soil_of<'a>(data: &'a Catalog, release: &str) -> World<'a> {
    let midnight = Calendar::new(0, 0, 14).unwrap();
    let mut world = soil_in(data, Wave::of_release(release).unwrap(), midnight);
    world.enable_senses(midnight).unwrap();
    world
}
fn soil_in(data: &Catalog, wave: Wave, clock: Calendar) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":open(5),"fill_ter":"t_dirt"})).unwrap();
    let mut world = World::new(spec.build(data).unwrap(), at(0, 0)).unwrap();
    world.enable_wave(wave).unwrap();
    world.enable_environment(clock, 5).unwrap();
    world
}

/// Every kind that contaminates the ground can lie on one tile, and a mod can
/// make a new kind much stronger than nuclear gas. A save must load with all
/// that they leave there, but not with more than they can leave.
#[test]
fn a_save_keeps_the_fallout_of_every_field_on_a_tile() {
    let data = altered("fallout", "fd_plutonium_slurry", |row| {
        row["intensity_levels"][2]["extra_radiation_max"] = json!(1000);
    });
    let fresh = || {
        let mut world = soil(&data);
        world.enable_radiation(0).unwrap();
        world
    };
    let (mut world, p) = (fresh(), at(2, 2));
    for id in ["fd_plutonium_slurry", "fd_nuke_gas"] {
        world.place_field(p, id, 3).unwrap();
    }
    world.advance_time(10 * 100).unwrap();
    let left = world.radiation_at(p).unwrap();
    assert!(left > 4 * 10, "{left} is more than nuclear gas can leave");
    let state = saved(&world);
    let load = |amount: u32| {
        let mut edited = state.clone();
        let tile = &mut edited["environment"]["radiation"]["deposits"]["valley"]["12"];
        assert_eq!(*tile, json!(left));
        *tile = json!(amount);
        let mut resumed = fresh();
        resumed
            .restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
            .map(|()| resumed.radiation_at(p))
    };
    assert_eq!(load(left).unwrap(), Some(left));
    // In a second the waste leaves 1000, the gas 3 and a radioactive body 1.
    assert!(load(10 * 1004).is_ok());
    let error = load(10 * 1004 + 1).expect_err("too much fallout");
    assert!(format!("{error:#}").contains("invalid fallout square"));
}

/// A stain is no reason to stop a walk or a rest. Gas and a vent are.
#[test]
fn only_harmful_fields_keep_a_survivor_away() {
    let mut world = world(&open(9), 7);
    for (i, id) in ["fd_blood", "fd_gibs_flesh", "fd_water", "fd_tear_gas"]
        .into_iter()
        .enumerate()
    {
        world.place_field(at(2 * i as u16, 4), id, 1).unwrap();
    }
    assert!(!world.harmful_field(at(0, 4)));
    assert!(!world.harmful_field(at(2, 4)));
    assert!(world.harmful_field(at(4, 4)), "classic kinds keep the rule");
    assert!(world.harmful_field(at(6, 4)));
    assert!(!world.harmful_field(at(8, 8)));
}

/// The kind with the higher priority of BN covers the others. Kinds that BN
/// does not draw never do.
#[test]
fn the_shown_field_follows_the_native_priority() {
    let mut world = world(&open(5), 7);
    let p = at(2, 2);
    world.place_field(p, "fd_shadow", 1).unwrap();
    assert_eq!(world.shown_field(p), None);
    world.place_field(p, "fd_blood", 3).unwrap();
    assert_eq!(world.shown_field(p), Some((Blood, 3)));
    world.place_field(p, "fd_spotlight", 1).unwrap();
    assert_eq!(world.shown_field(p), Some((Spotlight, 1)));
    world.place_field(p, "fd_tear_gas", 1).unwrap();
    assert_eq!(world.shown_field(p), Some((TearGas, 1)));
    world.place_field(p, "fd_fire", 1).unwrap();
    assert_eq!(world.shown_field(at(0, 0)), None);
    assert!(world.shown_field(p).is_some());
}

/// Fill a map with every behavior that crosses tiles.
fn busy(seed: u64) -> World<'static> {
    let mut world = world(&open(33), seed);
    for (i, id) in [
        "fd_gas_vent",
        "fd_shock_vent",
        "fd_bees",
        "fd_incendiary",
        "fd_tear_gas",
        "fd_fatigue",
        "fd_acid_vent",
        "fd_fuel",
        "fd_fire_vent",
    ]
    .into_iter()
    .enumerate()
    {
        let i = i as u16;
        world
            .place_field(at(8 + 8 * (i % 3), 8 + 8 * (i / 3)), id, 2)
            .unwrap();
    }
    world
}

/// One long wait must equal many short ones, also when they do not end on a
/// full minute. A player could otherwise choose the outcome.
#[test]
fn a_divided_wait_ends_like_a_single_one() {
    let mut whole = busy(11);
    whole.advance_time(150 * 100).unwrap();
    let mut split = busy(11);
    for seconds in [1, 7, 52, 30, 59, 1] {
        split.advance_time(seconds * 100).unwrap();
    }
    assert_eq!(everywhere(&whole), everywhere(&split));
    assert_eq!(
        saved(&whole)["environment"]["here"],
        saved(&split)["environment"]["here"]
    );
}

/// Save while gas spreads and a vent is between two bolts. The resumed game
/// must continue with the same places, levels and ages.
#[test]
fn a_save_in_the_middle_continues_the_same() {
    let mut world = busy(5);
    world.advance_time(3 * 100).unwrap();
    let state = world.snapshot().unwrap();
    assert!(!saved(&world)["field_kinds"].is_null());
    let mut resumed = self::world(&open(33), 5);
    resumed
        .restore_snapshot(&state, |_| unreachable!())
        .unwrap();
    assert_eq!(everywhere(&resumed), everywhere(&world));
    for game in [&mut world, &mut resumed] {
        game.advance_time(77 * 100).unwrap();
    }
    assert_eq!(saved(&world), saved(&resumed));
    // Other rules for the held kinds and a missing checksum are damage.
    for (path, value) in [
        ("/field_kinds", json!(1)),
        ("/field_kinds", Value::Null),
        ("/wave", Value::Null),
    ] {
        let mut broken = serde_json::to_value(&state).unwrap();
        *broken.pointer_mut(path).expect(path) = value;
        let refused = serde_json::from_value(broken).map_or(true, |state| {
            self::world(&open(33), 5)
                .restore_snapshot(&state, |_| unreachable!())
                .is_err()
        });
        assert!(refused, "{path}");
    }
}

/// The older rules that spill milk or grow webs bind the definitions of their
/// fields. Without those rules a new game can still hold every kind, so its
/// save must bind them itself. Change the half-life of each one: a save that
/// holds the field is refused, and a save without it still loads.
#[test]
fn a_save_binds_the_classic_kinds_that_no_older_rule_covers() {
    let original = altered("original", "fd_milk", |_| ());
    for kind in [
        Web,
        FungalHaze,
        Acid,
        Electricity,
        Fog,
        ColdAir,
        Water,
        FungicidalGas,
        Bile,
        Milk,
    ] {
        let id = kind.id();
        let changed = altered("changed", id, |row| row["half_life"] = json!("7 hours"));
        let mut world = soil(&original);
        let load = |world: &World<'_>, data| {
            soil(data).restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
        };
        assert!(saved(&world).get("field_kinds").is_none());
        load(&world, &changed).unwrap();
        world.place_field(at(2, 2), id, 3).unwrap();
        load(&world, &original).unwrap();
        let error = load(&world, &changed).expect_err(id);
        assert!(
            format!("{error:#}").contains("field kinds changed"),
            "{id}: {error:#}"
        );
    }
}

/// Edit one field of a save. A level that its kind does not have and an age
/// that BN cannot store are damage, and the game must say that it was the
/// field. The same edit with allowed numbers loads, so nothing else is wrong.
#[test]
fn a_save_with_an_impossible_field_is_refused() {
    let mut world = world(&open(5), 5);
    world.place_field(at(2, 2), "fd_fuel", 1).unwrap();
    let state = saved(&world);
    let load = |id: &str, intensity: u32, age: i64| {
        let mut edited = state.clone();
        let cell = &mut edited["environment"]["here"]["12"];
        assert!(cell["fd_fuel"].is_object());
        cell[id] = json!({"intensity": intensity, "age": age});
        let edited = serde_json::from_value(edited).unwrap();
        self::world(&open(5), 5).restore_snapshot(&edited, |_| unreachable!())
    };
    let (first, last) = (i64::from(i32::MIN), i64::from(i32::MAX));
    for (id, most) in [("fd_blood", 3), ("fd_foamcrete", 2), ("fd_shadow", 1)] {
        for (level, age) in [(1, 0), (most, first), (most, last)] {
            load(id, level, age).unwrap();
        }
        for (level, age) in [
            (0, 0),
            (most + 1, 0),
            (255, 0),
            (1, first - 1),
            (1, last + 1),
        ] {
            let error = load(id, level, age).expect_err(id);
            assert!(
                format!("{error:#}").contains("invalid field state"),
                "{id} {level} {age}: {error:#}"
            );
        }
    }
}

/// A game from before this wave has neither the new kinds nor a trace of
/// them in its save, and its classic fields still behave as they did.
#[test]
fn an_older_game_refuses_new_kinds_and_keeps_its_save() {
    let mut old = older(&open(15), 3);
    for kind in &FieldKind::ALL[14..] {
        assert!(old.place_field(at(7, 7), kind.id(), 1).is_err());
    }
    let mut new = world(&open(15), 3);
    for game in [&mut old, &mut new] {
        for (x, id) in [(3, "fd_smoke"), (7, "fd_toxic_gas"), (11, "fd_nuke_gas")] {
            game.place_field(at(x, 7), id, 3).unwrap();
        }
        game.advance_time(5 * MINUTE).unwrap();
    }
    assert!(saved(&old).get("field_kinds").is_none());
    assert!(saved(&new).get("field_kinds").is_none());
    let [mut old, mut new] = [&old, &new].map(|game| saved(game)["environment"].take());
    // Only the fingerprint differs, because new games also bind the storm rules.
    let rules = [&mut old, &mut new].map(|state| state["rules"].take());
    assert_ne!(rules[0], rules[1]);
    assert_eq!(old, new);
}

/// Before wave 1 only fire and electricity gave light. A mod that makes a
/// classic gas or web glow must not brighten a game that began earlier, but
/// a new one follows the mod. Fire lights both alike.
#[test]
fn an_older_game_keeps_the_light_of_its_fields() {
    let seen = |data: &Catalog, id: &str, release: &str| {
        let mut world = soil_of(data, release);
        world.place_field(at(2, 2), id, 3).unwrap();
        world.light_at(at(2, 2))
    };
    for (id, old, new) in [("fd_toxic_gas", 1, 90), ("fd_fire", 90, 90)] {
        let data = altered("glow", id, |row| {
            for level in row["intensity_levels"].as_array_mut().unwrap() {
                level["light_emitted"] = json!(90);
            }
        });
        assert_eq!(seen(&data, id, "0.207.0"), old, "{id}");
        assert_eq!(seen(&data, id, "0.208.0"), new, "{id}");
    }
}

/// Releases before wave 1 did not read the new kinds, nor how a classic one is
/// drawn or grows. A mod with a bad value there must still load for a campaign
/// that began earlier. A new game would use it, so it names the field.
#[test]
fn a_bad_field_type_stops_only_a_new_game() {
    for (id, key, value) in [
        ("fd_blood", "half_life", json!("soon")),
        ("fd_blood", "intensity_levels", json!([])),
        ("fd_smoke", "priority", json!("high")),
        ("fd_smoke", "display_field", json!(1)),
    ] {
        let data = altered("fault", id, |row| row[key] = value.clone());
        soil_of(&data, "0.207.0").advance_time(MINUTE).unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["."],"fill_ter":"t_dirt"})).unwrap();
        let mut world = World::new(spec.build(&data).unwrap(), at(0, 0)).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        let error = world.enable_environment(Calendar::default(), 5);
        assert!(error.unwrap_err().to_string().contains(id), "{id} {key}");
    }
}

/// New kinds have a random stream of their own. Blood beside classic gas may
/// not move the gas to other tiles.
#[test]
fn new_kinds_do_not_disturb_the_classic_stream() {
    let run = |stained: bool| {
        let mut world = world(&open(21), 9);
        for id in ["fd_smoke", "fd_toxic_gas"] {
            world.place_field(at(10, 10), id, 3).unwrap();
        }
        if stained {
            for id in ["fd_blood", "fd_tear_gas", "fd_fatigue"] {
                world.place_field(at(10, 10), id, 1).unwrap();
            }
        }
        world.advance_time(6 * MINUTE).unwrap();
        let mut all = everywhere(&world);
        all.retain(|row| row.1.classic());
        (all, saved(&world)["environment"]["rolls"].clone())
    };
    assert_eq!(run(false), run(true));
}

struct Files(PathBuf);
impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Files {
    /// A reduced BN world with `fields` on the submap of the survivor.
    fn new(name: &str, fields: Value) -> Self {
        let dir = std::env::temp_dir().join(format!("crt fields {name} {}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
        let this = Self(dir);
        let write = |file: &str, row: Value| {
            fs::write(this.0.join(file), format!("# version 30\n{row}")).unwrap();
        };
        write(
            "test.sav",
            json!({"turn":43200,"player":{"id":1,"name":"Explorer","abs_pos":[-1,-1,0],
            "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000}}),
        );
        write("master.gsav", json!({"active_missions":[]}));
        write(
            "o.-1.-1",
            json!({"layers":vec![json!([["field",32400]]);21],"npcs":[]}),
        );
        fs::write(
            this.0.join("maps/-1.-1.0/-1.-1.0.map"),
            json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_rock_floor",144]],
                "fields":fields}])
            .to_string(),
        )
        .unwrap();
        this
    }
    fn load(&self) -> anyhow::Result<BnSave> {
        BnSave::load_world(&self.0.join("test.sav"), data())
    }
}
fn import(save: &BnSave) -> World<'static> {
    let mut world = save.build_nearby(data()).unwrap();
    world.import_bn_save(save).unwrap();
    world.enable_settlement(save.calendar()).unwrap();
    world.enable_environment(save.calendar(), 42).unwrap();
    world
}

/// Put all 85 types into one BN submap. Each must arrive with its level and
/// age. Only the types of a mod are still unknown.
#[test]
fn an_import_keeps_every_native_type() {
    let mut fields = Vec::new();
    for (i, kind) in FieldKind::ALL.iter().enumerate() {
        let spot = [json!(i % 11), json!(i / 11)];
        let row = json!([kind.id(), levels(*kind), i * 3]);
        fields.extend(spot.into_iter().chain([row]));
    }
    let files = Files::new("all", Value::Array(fields));
    let save = files.load().unwrap();
    assert!(save.warnings().iter().all(|w| !w.contains("field")));
    assert_eq!(save.world_info().unwrap()["fields"], 85);
    drop(files);
    let save: BnSave = serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap();
    let mut world = import(&save);
    // The survivor stands on the last square of the submap.
    let corner = at(world.player().x - 11, world.player().y - 11);
    for (i, &kind) in FieldKind::ALL.iter().enumerate() {
        let p = at(corner.x + i as u16 % 11, corner.y + i as u16 / 11);
        assert_eq!(world.field_at(p, kind), levels(kind), "{}", kind.id());
        assert_eq!(world.signed_field_age_at(p, kind), Some(3 * i as i64));
    }
    world.advance_time(500).unwrap();
    let mut resumed = import(&save);
    resumed
        .restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    for game in [&mut world, &mut resumed] {
        game.advance_time(500).unwrap();
    }
    assert_eq!(saved(&world), saved(&resumed));

    // An older import never held them, so one that does was edited.
    let mut raw = serde_json::to_value(&save).unwrap();
    raw.as_object_mut().unwrap().remove("wave");
    let old: BnSave = serde_json::from_value(raw).unwrap();
    assert!(old.validate().is_err());

    let files = Files::new(
        "mod",
        json!([1, 1, ["fd_from_a_mod", 1, 0, "fd_blood", 2, 5]]),
    );
    let save = files.load().unwrap();
    assert!(save
        .warnings()
        .iter()
        .any(|w| w.contains("Unsupported field")));
    assert_eq!(save.world_info().unwrap()["fields"], 1);
    for (id, n) in [("fd_foamcrete", 3), ("fd_shadow", 2), ("fd_blood", 4)] {
        assert!(Files::new("level", json!([1, 1, [id, n, 0]]))
            .load()
            .is_err());
    }
}
