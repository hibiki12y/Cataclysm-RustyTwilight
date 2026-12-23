//! Furniture that puffs fields (BN emit.json and the `EMITTER` flag). The
//! numbers are those of BN's `map::emit_field` and `propagate_field`.

use crt_core::{
    Calendar, Catalog,
    FieldKind::{self, *},
    MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::Path, sync::OnceLock};

const SECOND: u32 = 100;
const MINUTE: u32 = 60 * SECOND;
/// The furniture of the data files that declares `emissions`, with what BN
/// resolves for it and whether it has the `EMITTER` flag.
const DECLARED: [(&str, &[&str], bool); 17] = [
    ("f_swamp_gas", &["emit_swamp_gas_leak"], true),
    ("f_fog", &["emit_fog_plume"], true),
    ("f_hot_spring", &["emit_smoke_plume"], true),
    ("f_metal_cold_vent", &["emit_cold_air4_blast"], true),
    ("f_alien_anemone", &["emit_hot_air_migo_seep"], true),
    ("f_alien_anemone_clogged", &[], false),
    (
        "f_alien_gasper",
        &["emit_hot_air_migo_blast", "emit_migo_atmosphere"],
        true,
    ),
    (
        "f_alien_gasper_clogged",
        &["emit_hot_air_migo_clogged", "emit_migo_atmosphere_clogged"],
        true,
    ),
    (
        "f_alien_zapper",
        &["emit_glimmer", "emit_shock_burst"],
        true,
    ),
    (
        "f_alien_scar",
        &[
            "emit_hot_air_migo_seep",
            "emit_migo_atmosphere_seep",
            "emit_shock_burst",
        ],
        true,
    ),
    ("f_alien_scar_clogged", &["emit_shock_burst"], true),
    (
        "f_alien_scar_small",
        &["emit_migo_atmosphere_seep", "emit_shock_burst"],
        true,
    ),
    ("f_alien_scar_small_clogged", &["emit_shock_burst"], true),
    ("f_alien_nerve", &["emit_shock_burst"], false),
    ("f_grid_air_conditioner_on", &["emit_cold_air2_ac"], true),
    ("f_space_heater_on", &["emit_hot_air2_stream"], true),
    ("f_space_heater_large_on", &["emit_hot_air2_blast"], true),
];

fn json_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")
}
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| Catalog::load(&json_dir()).unwrap())
}
fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}
fn noon() -> Calendar {
    Calendar::new(0, 12, 14).unwrap()
}
/// A field of soil with the furniture of `places` on it. The survivor stands
/// in the first corner.
fn bare(size: u16, places: &[(Point, &str)]) -> World<'static> {
    let mut rows = vec![vec!['.'; usize::from(size)]; usize::from(size)];
    let names: Vec<_> = places.iter().map(|&(_, id)| id).collect();
    let mut furniture = BTreeMap::new();
    for &(p, id) in places {
        let n = names.iter().position(|&name| name == id).unwrap();
        let glyph = char::from(b'A' + n as u8);
        rows[usize::from(p.y)][usize::from(p.x)] = glyph;
        furniture.insert(glyph.to_string(), id);
    }
    let rows: Vec<String> = rows.into_iter().map(String::from_iter).collect();
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":rows,"fill_ter":"t_dirt","terrain":{".":"t_dirt"},"furniture":furniture}),
    )
    .unwrap();
    World::new(spec.build(data()).unwrap(), at(0, 0)).unwrap()
}
/// `wave` is the rules of the game. `None` is a game from before the waves.
fn game(wave: Option<Wave>, size: u16, places: &[(Point, &str)]) -> World<'static> {
    let mut w = bare(size, places);
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.enable_environment(noon(), 42).unwrap();
    w
}
fn now(size: u16, places: &[(Point, &str)]) -> World<'static> {
    game(Some(Wave::CURRENT), size, places)
}
/// The sum of the intensities of a kind on the map.
fn total(w: &World<'_>, kind: FieldKind) -> u32 {
    let map = w.map();
    (0..map.height())
        .flat_map(|y| (0..map.width()).map(move |x| at(x, y)))
        .map(|p| u32::from(w.field_at(p, kind)))
        .sum()
}
fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Read every furniture row of BN that declares `emissions`, check what the
/// catalog resolved for it, and that each emission names a known field type.
#[test]
fn all_seventeen_declarations_load_with_known_fields() {
    let dir = json_dir().join("furniture_and_terrain");
    let mut declared = 0;
    for entry in fs::read_dir(dir).unwrap() {
        let text = fs::read_to_string(entry.unwrap().path()).unwrap();
        let rows: Vec<Value> = serde_json::from_str(&text).unwrap();
        declared += rows
            .iter()
            .filter(|r| r["type"] == "furniture" && r.get("emissions").is_some())
            .count();
    }
    assert_eq!(declared, DECLARED.len());
    for (id, emissions, flagged) in DECLARED {
        let furniture = data().furniture(id).unwrap();
        assert!(furniture.emissions.iter().eq(emissions), "{id}");
        assert_eq!(furniture.flags.contains("EMITTER"), flagged, "{id}");
    }
    let text = fs::read_to_string(json_dir().join("emit.json")).unwrap();
    let rows: Vec<Value> = serde_json::from_str(&text).unwrap();
    for row in rows {
        let id = row["id"].as_str().unwrap();
        let emission = data().emission(id).expect(id);
        assert_eq!(emission.field.id(), row["field"].as_str().unwrap(), "{id}");
    }
}

/// BN puffs on each ten second mark. Wait nine seconds, then one more, next to
/// furniture whose chance is 100. A spring puts its 6 smoke in the air: 3 on
/// its square and 1 on three neighbors. A large puff loses a level for each
/// second visit of a full square, so the vent's 300 cold air, the 200 fog and
/// the tube's 300 alien air with 150 sauna heat land only in large part.
#[test]
fn certain_emitters_put_their_bn_quantity_every_ten_seconds() {
    type Puffs = &'static [(FieldKind, u32, u8)];
    let cases: [(&str, Puffs); 4] = [
        ("f_hot_spring", &[(Smoke, 6, 3)]),
        ("f_metal_cold_vent", &[(ColdAir4, 300, 3)]),
        ("f_fog", &[(Fog, 200, 2)]),
        (
            "f_alien_gasper",
            &[(MigoAtmosphere, 300, 3), (HotAirSauna, 150, 3)],
        ),
    ];
    for (id, puffs) in cases {
        let mut w = now(31, &[(at(15, 15), id)]);
        w.advance_time(9 * SECOND).unwrap();
        for &(kind, ..) in puffs {
            assert_eq!(total(&w, kind), 0, "{id}");
        }
        w.advance_time(SECOND).unwrap();
        for &(kind, qty, most) in puffs {
            let sum = total(&w, kind);
            assert!((qty * 2 / 3..=qty).contains(&sum), "{id} {sum}");
            assert_eq!(w.field_at(at(15, 15), kind), most, "{id}");
        }
        if id == "f_hot_spring" {
            assert_eq!(total(&w, Smoke), 6);
        }
    }
}

/// BN's swamp leaks with a chance of 15 percent and holds one level on its own
/// square. Put 225 of them apart and count the squares after one period.
#[test]
fn swamp_gas_leaks_with_the_bn_chance() {
    let places: Vec<_> = (0..225)
        .map(|i| (at(1 + 2 * (i % 15), 1 + 2 * (i / 15)), "f_swamp_gas"))
        .collect();
    let mut w = now(31, &places);
    w.advance_time(10 * SECOND).unwrap();
    let first = total(&w, SwampGas);
    // 33.75 expected, with a standard deviation of 5.4.
    assert!((18..=50).contains(&first), "{first}");
    for &(p, _) in &places {
        assert!(w.field_at(p, SwampGas) <= 1);
    }
    assert_eq!(total(&w, SwampGas), first);
}

/// The clogged anemone lists nothing and the nerve cluster lacks the flag, so
/// BN's emitter cache passes over both. Wait a minute beside them.
#[test]
fn unflagged_and_empty_furniture_stays_quiet() {
    let mut w = now(
        9,
        &[
            (at(2, 2), "f_alien_anemone_clogged"),
            (at(6, 6), "f_alien_nerve"),
        ],
    );
    w.advance_time(MINUTE).unwrap();
    assert_eq!((total(&w, HotAirSauna), total(&w, Electricity)), (0, 0));
}

/// A heater without power turns on when a solar unit fills the battery at the
/// tenth minute (48 kJ) and off two minutes later (30 kJ a minute). Watch the
/// hot air and the temperature beside it in each state.
#[test]
fn a_heater_blows_only_while_the_grid_powers_it() {
    heat_from("f_space_heater", "f_space_heater_on", HotAir2, 1.);
}

/// The same grid with an air conditioner makes the air colder.
#[test]
fn an_air_conditioner_cools_only_while_the_grid_powers_it() {
    heat_from(
        "f_grid_air_conditioner",
        "f_grid_air_conditioner_on",
        ColdAir,
        -1.,
    );
}

fn powered(appliance: &str) -> World<'static> {
    let mut w = bare(
        15,
        &[
            (at(7, 7), appliance),
            (at(14, 0), "f_solar_unit"),
            (at(14, 14), "f_battery"),
        ],
    );
    w.enable_wave(Wave::CURRENT).unwrap();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_mobility(2).unwrap();
    w.enable_senses(noon()).unwrap();
    w.enable_settlement(noon()).unwrap();
    w.enable_environment(noon(), 42).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w
}

fn heat_from(appliance: &str, on: &str, kind: FieldKind, sign: f32) {
    let mut w = powered(appliance);
    let name = |w: &World<'_>| w.map().at(at(7, 7)).unwrap().furniture.unwrap().id.clone();
    for _ in 0..9 {
        w.advance_time(MINUTE).unwrap();
    }
    assert_eq!(name(&w), appliance);
    assert_eq!(total(&w, kind), 0);
    w.advance_time(MINUTE).unwrap();
    assert_eq!(name(&w), on);
    w.advance_time(30 * SECOND).unwrap();
    assert!(total(&w, kind) > 0);
    // Stand on the warmed or cooled square and compare with the weather.
    let mut copy = powered(appliance);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&copy), saved(&w));
    let level = w.field_at(at(7, 7), kind);
    assert!(level > 0);
    w.add_field(at(0, 0), kind, level).unwrap();
    let outside = w.weather().unwrap().temperature_c;
    assert!((w.local_temperature_c().unwrap() - outside) * sign > 0.);
    for _ in 0..3 {
        copy.advance_time(MINUTE).unwrap();
    }
    assert_eq!(name(&copy), appliance);
    let left = total(&copy, kind);
    copy.advance_time(MINUTE).unwrap();
    assert!(total(&copy, kind) <= left);
}

/// Save between two puffs and go on in a new game. It must end with the same
/// state as the uninterrupted one, and short waits the same as one long one.
#[test]
fn a_save_between_two_puffs_resumes_the_same() {
    let places = [(at(4, 4), "f_hot_spring"), (at(10, 10), "f_alien_zapper")];
    let mut whole = now(15, &places);
    let mut split = now(15, &places);
    whole.advance_time(95 * SECOND).unwrap();
    for _ in 0..7 {
        split.advance_time(5 * SECOND).unwrap();
    }
    let mut copy = now(15, &places);
    copy.restore_snapshot(&split.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&copy), saved(&split));
    for _ in 0..60 {
        copy.advance_time(SECOND).unwrap();
    }
    assert_eq!(saved(&copy), saved(&whole));
    assert!(total(&whole, Smoke) > 0);
}

/// Games from before the rule keep their air clean and save the same bytes as
/// a map whose furniture is not there to puff.
#[test]
fn an_earlier_game_gets_no_emissions() {
    for wave in [None, Wave::of_release("0.209.0")] {
        assert!(wave.is_none() || wave != Some(Wave::CURRENT));
        let mut w = game(wave, 9, &[(at(4, 4), "f_metal_cold_vent")]);
        w.advance_time(2 * MINUTE).unwrap();
        w.emit_field(at(1, 1), "emit_cold_air4_blast", 1.);
        assert_eq!(total(&w, ColdAir4), 0);
    }
}

/// Monsters and vehicle parts call the same function: a vehicle heater puffs 3
/// levels of hot air, a chance of 200 percent doubles them and none emits
/// nothing. An unknown id does nothing.
#[test]
fn one_function_serves_every_emitter() {
    for (mul, levels) in [(1., 3), (2., 6), (0., 0)] {
        let mut w = now(9, &[]);
        w.emit_field(at(4, 4), "emit_heater_vehicle", mul);
        w.emit_field(at(4, 4), "emit_no_such", mul);
        assert_eq!(total(&w, HotAir2), levels);
    }
}
