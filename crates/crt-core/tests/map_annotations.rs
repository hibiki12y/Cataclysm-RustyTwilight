//! Text, terminals, fuel and vehicle requests that mapgen leaves on the squares of a map.
use crt_core::{
    annotations::{Annotation, Console, ConsoleOption, Note, Pump, VehicleNote, VehicleSource},
    overmap::SiteCatalog,
    Catalog, GeneratedMap, Map, MapLibrary, Point, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// A pair of sections, drawn a quarter turn from its record. The right one has a sign, graffiti
/// and a vehicle in a nested room, which is turned once more.
fn pair() -> Value {
    let mut rows = vec![".".repeat(48); 24];
    rows[3].replace_range(2..3, "S");
    rows[6].replace_range(27..28, "C");
    rows[8].replace_range(28..29, "G");
    rows[10].replace_range(30..31, "V");
    json!({
        "fill_ter":"floor","rows":rows,"rotation":1,"palettes":["marks"],
        "computers":{"C":{"name":"Vault","access_denied":"No.","security":3,"target":true,
            "options":[{"name":"Open","action":"unlock"},{"name":"Read","action":"maps","security":2}],
            "failures":[{"action":"shutdown"},{"action":"alarm"}]}},
        "gaspumps":{"G":{"fuel":"diesel","amount":[700,900]}},
        "place_graffiti":[{"text":"up <color_red>here</color>","x":1,"y":1}],
        "place_nested":[{"chunks":["room"],"x":29,"y":4,"rotation":1}],
        "place_vehicles":[{"vehicle":"parked","x":26,"y":12,"chance":40,"fuel":30,"status":1}],
        "place_item":[{"item":"nail","x":[25,36],"y":[10,19],"amount":[1,5]}]
    })
}

fn fixture(name: &str, main: &Value, extra: &Value) -> (Catalog, MapLibrary, SiteCatalog) {
    let mut content = json!([
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
        {"type":"terrain","id":"t_console","name":"console","symbol":"6","move_cost":0},
        {"type":"terrain","id":"t_gas_pump","name":"pump","symbol":"&","move_cost":0},
        {"type":"terrain","id":"t_diesel_pump","name":"pump","symbol":"&","move_cost":0},
        {"type":"furniture","id":"f_sign","name":"sign","symbol":"P","move_cost_mod":1,"required_str":-1,"flags":["SIGN"]},
        {"type":"GENERIC","id":"nail"},
        {"type":"snippet","category":"hints","text":["dig <given_name>",{"id":"x","text":"dig <given_name>"}]},
        {"type":"palette","id":"marks","signs":{"S":{"signage":"<city>: <given_name> and <given_name>"}},
            "vehicles":{"V":[{"vehicle":"cart","rotation":[90],"locked":true},{"vehicle":"bike","chance":[20,30],"repeat":2}]}},
        {"type":"mapgen","method":"json","nested_mapgen_id":"room","object":{"mapgensize":[2,1],
            "place_signs":[{"snippet":"hints","x":1,"y":0}],
            "place_graffiti":[{"snippet":"hints","x":1,"y":0},{"snippet":"nowhere","x":0,"y":0}],
            "place_vehicles":[{"vehicle":"swivel","x":0,"y":0,"rotation":270}]}},
        {"type":"mapgen","method":"json","om_terrain":[["a","b"]],"object":main},
        {"type":"mapgen","method":"json","om_terrain":"plain","object":{"fill_ter":"floor"}},
        {"type":"city_building","id":"both","overmaps":[{"point":[-1,0,0],"overmap":"a_north"},{"point":[0,0,0],"overmap":"b_west"}]}
    ]);
    content
        .as_array_mut()
        .unwrap()
        .extend(extra.as_array().unwrap().clone());
    let root =
        std::env::temp_dir().join(format!("crt-map-annotations-{}-{name}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("source.json"), content.to_string()).unwrap();
    let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
    let sites = SiteCatalog::load(&root).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    (data, maps, sites)
}

fn vehicles<'a>(map: &'a Map<'_>) -> Vec<(Point, &'a VehicleNote)> {
    map.annotations()
        .filter_map(|entry| match &entry.note {
            Note::Vehicle(vehicle) => Some((entry.position, vehicle)),
            _ => None,
        })
        .collect()
}

/// Every record of the pair must be readable on the square where its tile ends up after the cut
/// into sections and the turn of the section and of the nested room.
#[test]
fn notes_follow_the_cut_the_turn_and_the_nested_room() {
    let (data, maps, _) = fixture("turn", &pair(), &json!([]));
    let a = maps.build_start(&data, "a", 42).unwrap().map;
    let b = maps.build_start(&data, "b", 42).unwrap().map;
    assert_eq!(a.at(p(20, 2)).unwrap().furniture.unwrap().id, "f_sign");
    let sign = a.sign_at(p(20, 2)).unwrap();
    assert_eq!(sign.source, "<city>: <given_name> and <given_name>");
    assert_eq!(a.graffiti_at(p(22, 1)).unwrap().read(None), "up here");
    assert_eq!(a.annotations().count(), 2);

    assert_eq!(
        b.console_at(p(17, 3)),
        Some(&Console {
            name: "Vault".into(),
            access_denied: Some("No.".into()),
            security: 3,
            target: true,
            options: vec![
                ConsoleOption {
                    name: "Open".into(),
                    action: "unlock".into(),
                    security: 0,
                },
                ConsoleOption {
                    name: "Read".into(),
                    action: "maps".into(),
                    security: 2,
                },
            ],
            failures: vec!["shutdown".into(), "alarm".into()],
        })
    );
    let Pump { fuel, amount } = b.pump_at(p(15, 4)).unwrap();
    assert_eq!(fuel, "diesel");
    assert!((700..=900).contains(amount));
    assert_eq!(b.at(p(18, 5)).unwrap().furniture.unwrap().id, "f_sign");
    assert!(b.sign_at(p(18, 5)).unwrap().read(None).starts_with("dig "));
    // A category without texts leaves no graffiti.
    assert!(b.graffiti_at(p(18, 5)).is_some());
    assert!(b.graffiti_at(p(19, 5)).is_none());
}

/// `place_vehicles` of the map, of a nested room and a palette symbol must all stay in the list,
/// with what a later placement needs. Only the turn of the whole section turns a vehicle.
#[test]
fn every_vehicle_request_keeps_its_source_and_heading() {
    let (data, maps, _) = fixture("vehicles", &pair(), &json!([]));
    let b = maps.build_start(&data, "b", 42).unwrap().map;
    let list = vehicles(&b);
    let named = |name: &str| {
        list.iter()
            .filter(|(_, v)| v.vehicle == name)
            .copied()
            .collect::<Vec<_>>()
    };
    let [(at, parked)] = named("parked")[..] else {
        panic!("{list:?}")
    };
    assert_eq!((at, parked.source), (p(11, 2), VehicleSource::Section));
    assert_eq!((parked.chance, parked.rotation), (40, 90));
    assert_eq!((parked.fuel, parked.status), (30, 1));
    let [(at, swivel)] = named("swivel")[..] else {
        panic!("{list:?}")
    };
    assert_eq!((at, swivel.source), (p(19, 5), VehicleSource::Nested));
    assert_eq!((swivel.chance, swivel.rotation), (1, 0));
    let [(at, cart)] = named("cart")[..] else {
        panic!("{list:?}")
    };
    assert_eq!((at, cart.source), (p(13, 6), VehicleSource::Symbol));
    assert_eq!((cart.rotation, cart.locked), (180, Some(true)));
    assert_eq!((cart.fuel, cart.status), (-1, -1));
    let [(first, bike), (second, other)] = named("bike")[..] else {
        panic!("{list:?}")
    };
    assert_eq!((first, second), (at, at));
    assert!((20..=30).contains(&bike.chance));
    assert_ne!(bike.seed, other.seed);
}

/// A building of two sections turns each back and joins them. The notes must arrive on the
/// joined floor, and a world on that floor must read them.
#[test]
fn a_joined_building_keeps_the_notes_of_each_section() {
    let (data, maps, sites) = fixture("joined", &pair(), &json!([]));
    let floor = sites.build_floor(&data, &maps, "both", 0, 42).unwrap();
    let map = &floor.generated.map;
    assert!(map.sign_at(p(20, 2)).is_some());
    assert!(map.console_at(p(27, 6)).is_some());
    assert!(map.pump_at(p(28, 8)).is_some());
    assert!(map.sign_at(p(29, 5)).is_some());
    assert_eq!(map.at(p(27, 6)).unwrap().terrain.id, "t_console");
    let facing = |name: &str| {
        vehicles(map)
            .into_iter()
            .find(|(_, v)| v.vehicle == name)
            .map(|(at, v)| (at, v.rotation))
    };
    assert_eq!(facing("parked"), Some((p(26, 12), 0)));
    assert_eq!(facing("swivel"), Some((p(29, 4), 270)));
}

/// Names come from the seed of the text: the same on every reading and in a translation, two
/// tags give two names, and the city is the caller's.
#[test]
fn tags_of_a_text_get_stable_names() {
    let (data, maps, _) = fixture("tags", &pair(), &json!([]));
    let build = |seed| maps.build_start(&data, "a", seed).unwrap().map;
    let sign = build(42).sign_at(p(20, 2)).unwrap().clone();
    let text = sign.read(Some("Boston"));
    let (city, names) = text.split_once(": ").unwrap();
    let (first, second) = names.split_once(" and ").unwrap();
    assert_eq!(city, "Boston");
    assert_ne!(first, second);
    assert!(!text.contains('<'));
    assert_eq!(sign.read(Some("Boston")), text);
    assert_eq!(build(42).sign_at(p(20, 2)), Some(&sign));
    assert_eq!(
        sign.read(None),
        format!("illegible city name: {first} and {second}")
    );
    assert_eq!(
        sign.fill("<city>의 <given_name>, <given_name>", Some("보스턴")),
        format!("보스턴의 {first}, {second}")
    );
    let other = build(43).sign_at(p(20, 2)).unwrap().read(Some("Boston"));
    assert_ne!(other, text);
}

fn world(generated: GeneratedMap<'_>, wave: Option<u16>) -> World<'_> {
    let mut w = World::from_sector(generated, 42).unwrap();
    if let Some(number) = wave {
        w.enable_wave(Wave::try_from(number).unwrap()).unwrap();
    }
    w
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

/// Save in the middle of a visit to the noted zone and resume. The notes come back from the
/// seed, on the current map and on the parked one, and the save holds nothing of them.
#[test]
fn a_resumed_game_reads_the_same_notes() {
    let (data, maps, _) = fixture("resume", &pair(), &json!([]));
    let fresh = || world(maps.build_start(&data, "plain", 1).unwrap(), Some(2));
    let zone = || World::from_sector(maps.build_start(&data, "b", 42).unwrap(), 42);
    let read = |w: &World<'_>| {
        w.annotated_map()
            .unwrap()
            .annotations()
            .cloned()
            .collect::<Vec<Annotation>>()
    };
    let mut w = fresh();
    assert_eq!(read(&w), []);
    w.enter_zone("storage", Some(zone().unwrap())).unwrap();
    let notes = read(&w);
    assert_eq!(notes.len(), 9);
    w.advance_time(300).unwrap();
    let saved = bytes(&w);
    for hidden in ["Vault", "swivel", "given_name", "annotations"] {
        assert!(!String::from_utf8_lossy(&saved).contains(hidden));
    }
    let mut restored = fresh();
    restored
        .restore_snapshot(&serde_json::from_slice(&saved).unwrap(), |_| zone())
        .unwrap();
    assert_eq!(read(&restored), notes);
    assert_eq!(bytes(&restored), saved);
    for w in [&mut w, &mut restored] {
        w.enter_zone("valley", None).unwrap();
        assert_eq!(read(w), []);
        w.enter_zone("storage", None).unwrap();
        assert_eq!(read(w), notes);
    }
    assert_eq!(bytes(&restored), bytes(&w));
}

/// Games from before this wave must not see a note. Their maps and saves are those of a record
/// without any text, so an old save also opens on the new map.
#[test]
fn earlier_games_have_the_same_map_and_no_notes() {
    let mut silent = pair();
    let object = silent.as_object_mut().unwrap();
    for key in ["place_graffiti", "place_vehicles"] {
        object.remove(key);
    }
    object.insert("computers".into(), json!({"C":{}}));
    object.insert("gaspumps".into(), json!({"G":{"fuel":"diesel"}}));
    let (data, maps, _) = fixture("noted", &pair(), &json!([]));
    let (old, old_maps, _) = fixture("silent", &silent, &json!([]));
    for seed in 0..8 {
        let noted = || maps.build_start(&data, "b", seed).unwrap();
        let plain = || old_maps.build_start(&old, "b", seed).unwrap();
        assert_eq!(noted().spawns, plain().spawns);
        for wave in [None, Some(1)] {
            let w = world(noted(), wave);
            assert!(w.annotated_map().is_none());
            let mut before = world(plain(), wave);
            assert_eq!(bytes(&w), bytes(&before));
            before
                .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
                .unwrap();
        }
    }
    assert!(world(maps.build_start(&data, "b", 1).unwrap(), Some(2))
        .annotated_map()
        .is_some());
}

/// A record that BN would refuse loses its note and nothing else. The map stays available as it
/// was before, or an old game would choose other maps.
#[test]
fn unreadable_notes_leave_the_map_in_place() {
    let bare = json!([{"type":"mapgen","method":"json","om_terrain":"odd","object":{
        "fill_ter":"floor","rows":vec!["V".repeat(24); 24],
        "vehicles":{"V":[{"chance":5},{"vehicle":"cart","rotation":"north"},7]},
        "place_vehicles":[{"vehicle":"cart","x":-1,"y":2},{"vehicle":"cart","x":30,"y":2}],
        "place_graffiti":[{"x":1,"y":2},{"text":"","x":1,"y":2},{"text":"last","x":[3,3],"y":[4]}],
        "place_signs":[{"signage":{"str":"no"},"x":5,"y":5}]
    }}]);
    let (data, maps, _) = fixture("odd", &pair(), &bare);
    let map = maps.build_start(&data, "odd", 42).unwrap().map;
    let notes = map.annotations().collect::<Vec<_>>();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(map.graffiti_at(p(3, 4)).unwrap().source, "last");
    assert_eq!(map.at(p(5, 5)).unwrap().furniture.unwrap().id, "f_sign");
}

fn checkout() -> &'static (Catalog, MapLibrary, SiteCatalog) {
    static DATA: OnceLock<(Catalog, MapLibrary, SiteCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
        (data, maps, SiteCatalog::load(&root).unwrap())
    })
}

/// Real BN records of each kind: a bank terminal, the pumps of a garage, the sign at an open
/// sewer and the vehicle symbols of an animal pound. No seed may lose one of them.
#[test]
fn bundled_maps_carry_their_text_terminals_fuel_and_vehicles() {
    let (data, maps, _) = checkout();
    let notes = |id: &str, seed| {
        let map = maps.build_start(data, id, seed).unwrap().map;
        map.annotations().cloned().collect::<Vec<_>>()
    };
    for seed in 0..4 {
        let consoles = notes("bank_1", seed)
            .into_iter()
            .filter_map(|entry| match entry.note {
                Note::Console(console) => Some(console),
                _ => None,
            })
            .collect::<Vec<_>>();
        let [console] = &consoles[..] else {
            panic!("{consoles:?}")
        };
        assert_eq!(console.security, 4);
        assert_eq!(console.options[0].action, "unlock");
        assert_eq!(console.failures, ["alarm", "damage", "secubots"]);
        assert!(console.access_denied.as_ref().unwrap().contains("lethal"));

        let pumps = ["garage_gas_1", "garage_gas_2", "garage_gas_3"]
            .into_iter()
            .flat_map(|id| notes(id, seed))
            .filter_map(|entry| match entry.note {
                Note::Pump(pump) => Some(pump),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(!pumps.is_empty());
        for Pump { fuel, amount } in pumps {
            assert!(matches!(fuel.as_str(), "gasoline" | "diesel"));
            assert!((10_000..=50_000).contains(&amount));
        }

        let sewer = notes("cs_open_sewer", seed);
        assert!(sewer.iter().any(|entry| match &entry.note {
            Note::Sign(text) => !text.read(None).is_empty(),
            _ => false,
        }));
        let pound = notes("animalpound", seed);
        assert!(pound.iter().any(|entry| match &entry.note {
            Note::Vehicle(vehicle) => vehicle.source == VehicleSource::Symbol,
            _ => false,
        }));
    }
}

/// Tiles, traps and monster squares of real maps must stay as they were before this wave, or an
/// older save would not open. The numbers come from the commit before the notes.
#[test]
fn bundled_maps_keep_the_checksums_of_earlier_games() {
    let (data, maps, _) = checkout();
    let sum = |id: &str| {
        let g = maps.build_start(data, id, 42).unwrap();
        let cells = (0..g.map.height())
            .flat_map(|y| (0..g.map.width()).map(move |x| p(x, y)))
            .map(|at| {
                let cell = g.map.at(at).unwrap();
                let furniture = cell.furniture.map_or("", |f| &f.id);
                format!("{} {furniture}\n", cell.terrain.id)
            });
        let traps = g.map.initial_traps().iter();
        let traps = traps.map(|t| format!("{} {} {}\n", t.id, t.position.x, t.position.y));
        let spawns = g.spawns.iter();
        let spawns = spawns.map(|s| format!("{} {}\n", s.position.x, s.position.y));
        cells
            .chain(traps)
            .chain(spawns)
            .flat_map(String::into_bytes)
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            })
    };
    let ids = [
        "bank_1",
        "garage_gas_1",
        "church",
        "animalpound",
        "cs_open_sewer",
        "dollarstore",
    ];
    assert_eq!(
        ids.map(sum),
        [
            0xba95_c240_7fcb_0fe3,
            0x7147_4422_89e8_350e,
            0xe6e7_aeae_f8d1_956e,
            0x1597_8367_df02_4905,
            0x3160_980d_9dd4_99de,
            0xf7e8_ecbc_5ccb_8194
        ]
    );
}

/// A laboratory level is four rooms side by side, each made of nested ones. Every terminal on the
/// joined level must still have its commands.
#[test]
fn laboratory_levels_keep_the_terminals_of_their_rooms() {
    let (data, maps, _) = checkout();
    let mut found = 0;
    for seed in 0..8 {
        let map = maps.build_expedition(data, "lab_stairs", seed).unwrap().map;
        for y in 0..map.height() {
            for at in (0..map.width()).map(|x| p(x, y)) {
                if map.at(at).unwrap().terrain.id == "t_console" {
                    let console = map.console_at(at);
                    assert!(
                        console.is_some_and(|c| !c.options.is_empty()),
                        "{seed} {at:?}"
                    );
                    found += 1;
                }
            }
        }
    }
    assert!(found > 0);
}
