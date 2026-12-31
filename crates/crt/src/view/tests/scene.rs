//! The map data must hold what the survivor sees or remembers and nothing
//! else. Smoke hides squares without a turn, so one test can compare the
//! same object in sight and out of sight.
use super::{
    screen::{campaign, sessions},
    *,
};
use crate::{
    checkpoint,
    client::{status::Status, Command},
    mission::{CampaignRules, Start},
    view::{
        marks::{Mark, Shape, Tone},
        scene::{Cell, Scene, Sprite, TextKind},
        snapshot::{Pace, Snapshot},
        weather::field_look,
    },
};
use crt_core::{BnSave, FieldKind, Visibility};
use serde_json::{json, Value};

/// The order of the bits in `Sprite::links`.
const SIDES: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

fn scene(game: &Session) -> Scene {
    Snapshot::new(game, Status::default(), Language::En).scene
}

/// Fill the squares around the survivor with thick smoke.
fn smoke(game: &mut Session) {
    let world = &mut game.mission.world;
    let Point { x, y } = world.player();
    for (x, y) in (y.saturating_sub(1)..=y + 1)
        .flat_map(|y| (x.saturating_sub(1)..=x + 1).map(move |x| (x, y)))
    {
        let at = Point { x, y };
        if at != world.player() && world.map().at(at).is_some() {
            world.add_field(at, FieldKind::Smoke, 3).unwrap();
        }
    }
}

/// Collect every square that the data names, except remembered squares.
fn squares(value: &Value, found: &mut Vec<Point>) {
    match value {
        Value::Array(list) => list.iter().for_each(|v| squares(v, found)),
        Value::Object(map) if map.get("seen") == Some(&json!("memory")) => {
            let keys: Vec<_> = map.keys().map(String::as_str).collect();
            let known = ["at", "furniture", "glyph", "seen", "terrain"];
            assert!(keys.iter().all(|key| known.contains(key)), "{keys:?}");
        }
        Value::Object(map) => {
            if let Some(at) = map.get("at") {
                found.push(serde_json::from_value(at.clone()).unwrap());
            }
            map.values().for_each(|v| squares(v, found));
        }
        _ => {}
    }
}

/// Check all data of a scene against the answers of the world. The aiming
/// cursor is the player's own choice and may lie on a hidden square.
fn honest(game: &Session) -> Scene {
    let scene = scene(game);
    let world = &game.mission.world;
    let known = |at| !world.senses_enabled() || world.can_see(at);
    let json = serde_json::to_value(&scene).unwrap();
    for part in ["bodies", "npcs", "monsters"] {
        let mut found = Vec::new();
        squares(&json[part], &mut found);
        assert_eq!(found.len(), json[part].as_array().unwrap().len());
        assert!(found.iter().all(|&at| world.can_see(at)), "{part}");
    }
    let mut found = Vec::new();
    squares(&json["marks"], &mut found);
    let cursor = usize::from(scene.focus.is_some());
    for &at in &found[..found.len() - cursor] {
        assert!(known(at), "{at:?}");
    }
    let mut count = 0;
    for y in 0..scene.height {
        for x in 0..scene.width {
            let at = Point { x, y };
            let cell = scene.cell(at);
            count += usize::from(cell.is_some());
            match cell {
                None => assert!(!known(at) && world.remembered(at).is_none()),
                Some(&Cell::Memory { glyph, terrain, .. }) => {
                    assert_eq!(world.visibility(at), Visibility::Remembered);
                    assert_eq!(world.remembered(at), Some(glyph));
                    let kind = usize::from(world.remembered_kind(at)).checked_sub(1);
                    let kind = kind.map(|kind| world.remembered_kinds()[kind].0.id.as_str());
                    assert_eq!(terrain.map(|t| scene.id(t.id)), kind);
                }
                Some(Cell::Shown {
                    terrain,
                    furniture,
                    contents,
                    ..
                }) => {
                    assert!(known(at));
                    assert_eq!(contents.is_some(), world.can_see(at));
                    let field = contents.as_ref().and_then(|c| c.field.as_ref());
                    let links = |sprite: &Sprite| sprite.links;
                    for (links, seen) in [
                        (links(terrain), &known as &dyn Fn(Point) -> bool),
                        (furniture.as_ref().map_or(0, links), &known),
                        (field.map_or(0, |f| f.links), &|p| world.can_see(p)),
                    ] {
                        for (bit, dir) in SIDES.into_iter().enumerate() {
                            assert!(links & 1 << bit == 0 || at.neighbor(dir).is_some_and(seen));
                        }
                    }
                }
            }
        }
    }
    assert_eq!(count, scene.cells.len(), "a square is listed twice");
    scene
}

/// Walk through every mode, a lit and a dark map and thick smoke. Nothing
/// in the scene may name a square that the survivor does not see.
#[test]
fn a_scene_names_only_squares_in_sight() {
    let mut hidden = 0;
    for (_, mut game) in sessions() {
        honest(&game);
        smoke(&mut game);
        let scene = honest(&game);
        let world = &game.mission.world;
        // Terrain joins its hidden neighbour too, but must not say so.
        for cell in &scene.cells {
            let Cell::Shown { at, terrain, .. } = cell else {
                continue;
            };
            for (bit, dir) in SIDES.into_iter().enumerate() {
                let next = at.neighbor(dir).filter(|&p| world.map().at(p).is_some());
                if next.is_some_and(|p| {
                    !world.can_see(p)
                        && world.map().at(p).unwrap().terrain.id
                            == world.map().at(*at).unwrap().terrain.id
                }) {
                    hidden += 1;
                    assert_eq!(
                        terrain.links & 1 << bit,
                        u8::from(!world.senses_enabled()) << bit
                    );
                }
            }
        }
    }
    assert!(hidden > 0);
}

/// A saved BN world on an open road. It has the survivor's trap, a
/// vehicle, residents and all other current rules of a campaign.
fn floor() -> Session<'static> {
    floor_beside(None)
}

/// The same world. With `edge`, the road goes on to the west beyond the loaded
/// map, 50 squares from the survivor, and the last 12 columns before the way
/// out hold these traps.
fn floor_beside(edge: Option<Value>) -> Session<'static> {
    floor_of(json!([["t_pavement", 144]]), edge)
}

/// The same world with this ground in the submap of the survivor.
fn floor_of(terrain: Value, edge: Option<Value>) -> Session<'static> {
    let tables = json!([[5, 8, "f_table"], [6, 8, "f_table"]]);
    furnished(terrain, tables, edge)
}

/// The same world with this ground and furniture around the survivor.
fn furnished(terrain: Value, furniture: Value, edge: Option<Value>) -> Session<'static> {
    let (data, maps) = populated_catalog();
    let dir = std::env::temp_dir().join(format!(
        "crt-scene-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let map = dir.join("maps/0.0.0");
    std::fs::create_dir_all(&map).unwrap();
    let path = dir.join("test.sav");
    let save = json!({"turn":43200,"player":{
        "name":"Kai","abs_pos":[2,5,0],"str_max":20,"dex_max":20,"int_max":8,"per_max":14,
        "stamina":8000,"skills":{"melee":{"level":10}},
        "worn":[{"typeid":"backpack"}],"inv":[{"typeid":"grenade"}]}});
    std::fs::write(&path, format!("# version 30\n{save}")).unwrap();
    let cells = json!([{"version":30,"coordinates":[0,0,0],"terrain":terrain,
        "furniture":furniture,
        "traps":[[3,5,"tr_nailboard"]]}]);
    std::fs::write(map.join("0.0.0.map"), cells.to_string()).unwrap();
    if let Some(traps) = edge {
        let map = dir.join("maps/-1.0.0");
        std::fs::create_dir(&map).unwrap();
        for x in -3..0 {
            let mut cells = [2 * x, 2 * x + 1].map(
                |x| json!({"version":30,"coordinates":[x,0,0],"terrain":[["t_pavement",144]]}),
            );
            if x == -2 {
                cells[0]["traps"] = traps.clone();
            }
            std::fs::write(map.join(format!("{x}.0.0.map")), json!(cells).to_string()).unwrap();
        }
    }
    let save = BnSave::load_world(&path, data).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    let mut mission = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    }
    .prepare(data, Some(maps))
    .unwrap();
    let setup = crate::compat::Options::default()
        .setup(data, None, Some(save))
        .unwrap();
    crate::compat::activate(&mut mission, data, setup, &[]).unwrap();
    Session::new(mission)
}

/// Put `id` on `at` with `place`. The scene must name both in clear air and
/// neither of them after smoke hides the square.
fn vanishes(
    id: &str,
    steps: u16,
    pick: impl Fn(&Scene, Point) -> bool,
    place: impl FnOnce(&mut Session, Point),
) {
    let mut game = floor();
    let Point { x, y } = game.mission.world.player();
    let at = Point { x: x + steps, y };
    let named = |scene: &Scene| scene.ids.iter().any(|name| name == id);
    assert!(!named(&scene(&game)) && !pick(&scene(&game), at), "{id}");
    place(&mut game, at);
    let clear = honest(&game);
    assert!(pick(&clear, at), "{id} is missing: {:?}", clear.ids);
    assert!(id.is_empty() || named(&clear));
    smoke(&mut game);
    assert!(!game.mission.world.can_see(at));
    let foggy = honest(&game);
    assert!(!pick(&foggy, at), "{id} is not hidden");
    assert!(!named(&foggy), "{id} leaks its name");
}

fn contents<T>(
    scene: &Scene,
    at: Point,
    get: impl Fn(&crate::view::scene::Contents) -> Option<T>,
) -> Option<T> {
    match scene.cell(at)? {
        Cell::Shown { contents, .. } => get(contents.as_ref()?),
        Cell::Memory { .. } => None,
    }
}

/// A road or a wall goes on where the view ends, if the survivor remembers the
/// next square. In the browser its picture ended there, and the square came
/// again with each step. Let smoke hide all but the nearest squares of a road,
/// and expect the last one in view to join the remembered one.
#[test]
fn the_edge_of_the_view_joins_the_remembered_squares() {
    let mut game = floor();
    smoke(&mut game);
    let scene = Snapshot::for_web(&game, Status::default(), Language::En).scene;
    let Point { x, y } = scene.player.at;
    let [edge, past] = [1, 2].map(|dx| scene.cell(Point { x: x + dx, y }));
    let Some(Cell::Memory { terrain, .. }) = past else {
        panic!("{past:?}");
    };
    assert!(terrain.is_some());
    let Some(Cell::Shown { terrain, .. }) = edge else {
        panic!("{edge:?}");
    };
    assert_eq!(terrain.links & 0b10, 0b10);
}

/// Each kind of object once: visible with its id, then absent with its id
/// and its square after smoke rises between it and the survivor.
#[test]
fn hidden_things_are_absent_from_the_scene() {
    vanishes(
        "mon_zombie_tough",
        4,
        |scene, at| scene.monsters.iter().any(|m| m.at == at),
        |game, at| {
            game.mission
                .world
                .spawn_monster(at, "mon_zombie_tough")
                .unwrap()
        },
    );
    vanishes(
        "",
        4,
        |scene, at| scene.npcs.iter().any(|npc| npc.at == at),
        |game, at| {
            let world = &mut game.mission.world;
            world.spawn_npc("survivor_camper", at).unwrap();
        },
    );
    vanishes(
        "cattail_stalk",
        4,
        |scene, at| contents(scene, at, |c| c.item).is_some(),
        |game, at| {
            let world = &mut game.mission.world;
            world.place_item_by_id(at, "cattail_stalk", 3).unwrap();
        },
    );
    // A parked bicycle seen before smoke stays in map memory (BN `draw_vpart`),
    // without live `Cell::Shown` contents; an unseen or moving bicycle vanishes.
    {
        let mut game = floor();
        let Point { x, y } = game.mission.world.player();
        let at = Point { x: x + 5, y };
        let named = |s: &Scene| s.ids.iter().any(|name| name == "saddle_pedal");
        let shown = |s: &Scene| contents(s, at, |c| c.vehicle.clone()).is_some();
        assert!(!named(&scene(&game)) && !shown(&scene(&game)));
        game.mission
            .world
            .spawn_vehicle("bicycle", at, Direction::East, 0)
            .unwrap();
        let clear = honest(&game);
        assert!(shown(&clear) && named(&clear));
        smoke(&mut game);
        assert!(!game.mission.world.can_see(at));
        let foggy = honest(&game);
        assert!(!shown(&foggy), "live bicycle contents leaked");
        assert!(
            matches!(
                foggy.cell(at),
                Some(Cell::Memory {
                    vehicle: Some(_),
                    ..
                })
            ),
            "seen parked bicycle missing from map memory"
        );
        assert!(game.mission.world.remembered_vehicle(at).is_some());

        // Spawned only behind smoke: never seen, must not appear or leak its name.
        let mut unseen = floor();
        let Point { x, y } = unseen.mission.world.player();
        let hidden_at = Point { x: x + 5, y };
        smoke(&mut unseen);
        assert!(!unseen.mission.world.can_see(hidden_at));
        unseen
            .mission
            .world
            .spawn_vehicle("bicycle", hidden_at, Direction::East, 0)
            .unwrap();
        let unseen_scene = honest(&unseen);
        assert!(contents(&unseen_scene, hidden_at, |c| c.vehicle.clone()).is_none());
        assert!(!named(&unseen_scene), "unseen saddle_pedal leaks its name");
        assert!(unseen.mission.world.remembered_vehicle(hidden_at).is_none());
    }
    vanishes(
        "fd_fire",
        4,
        |scene, at| contents(scene, at, |c| c.field).is_some(),
        |game, at| {
            game.mission
                .world
                .add_field(at, FieldKind::Fire, 2)
                .unwrap()
        },
    );
    // A live grenade is a mark on its item.
    vanishes(
        "",
        3,
        |scene, at| {
            scene.marks.contains(&Mark {
                at,
                shape: Shape::Frame,
                tone: Tone::Danger,
                glyph: Some('!'),
            })
        },
        |game, _| {
            arm(game, "grenade");
            game.replay(";/grenade.@ddd.").unwrap();
            assert!(!game.mission.world.active_explosives().is_empty());
        },
    );
}

/// A trap that was found stays known, but its square has to be in sight.
/// Step back from it so that smoke can hide it.
#[test]
fn a_known_trap_disappears_out_of_sight() {
    let mut game = floor();
    let Point { x, y } = game.mission.world.player();
    let at = Point { x: x + 1, y };
    game.replay("aa").unwrap();
    assert!(game.mission.world.known_trap(at).is_some());
    let clear = honest(&game);
    let trap = contents(&clear, at, |c| c.trap).unwrap();
    assert_eq!(clear.id(trap.id), "tr_nailboard");
    assert!(trap.dangerous);
    smoke(&mut game);
    assert!(game.mission.world.known_trap(at).is_some());
    let foggy = honest(&game);
    assert!(contents(&foggy, at, |c| c.trap).is_none());
    assert!(!foggy.ids.iter().any(|id| id == "tr_nailboard"));
}

/// BN turns a chair to a workbench or puts its back to a wall, and joins the
/// counters and the sink of a kitchen. Put each beside the survivor and read
/// the bits. The rule for the edge of the map must give the same bits.
#[test]
fn furniture_turns_and_joins_as_in_bright_nights() {
    // A piece of wall on column 9 of row 4, south of the second chair.
    let terrain = json!([["t_pavement", 57], "t_wall", ["t_pavement", 86]]);
    let furniture = json!([
        [5, 8, "f_table"],
        [5, 9, "f_chair"],
        [9, 3, "f_chair"],
        [5, 2, "f_chair"],
        [8, 8, "f_counter"],
        [9, 8, "f_sink"]
    ]);
    let game = furnished(terrain, furniture, None);
    let here = game.mission.world.player();
    let mut scene = scene(&game);
    let links = |scene: &Scene, x: u16, y: u16| {
        let at = Point {
            x: here.x + x - 2,
            y: here.y + y - 5,
        };
        match scene.cell(at) {
            Some(Cell::Shown { furniture, .. }) => furniture.unwrap().links,
            other => panic!("{at:?}: {other:?}"),
        }
    };
    let expected = [
        (5, 9, 2 << 4),
        (9, 3, 2 << 4),
        (5, 2, 0),
        (8, 8, 2),
        (9, 8, 8),
    ];
    for (x, y, bits) in expected {
        assert_eq!(links(&scene, x, y), bits, "{x},{y}");
    }
    let before = scene.clone();
    scene.connect_edges(scene.width / 2, game.mission.world.map().catalog());
    assert_eq!(scene, before);
}

/// The zone cursor and the window name a square. Stairs and ladders, which
/// lead to other floors, have Korean names like the floor. Put each kind next
/// to the survivor and read both languages.
#[test]
fn stairs_and_ladders_are_named_in_korean() {
    for (id, names) in [
        ("t_stairs_up", ["계단", "Stairs"]),
        ("t_stairs_down", ["계단", "Stairs"]),
        ("t_wood_stairs_up", ["나무 계단", "Wooden stairs"]),
        ("t_ladder_up", ["사다리", "Ladder"]),
    ] {
        // The survivor stands on column 2 of row 5. A trap lies to the east.
        let terrain = json!([["t_pavement", 61], id, ["t_pavement", 82]]);
        let game = floor_of(terrain, None);
        let here = game.mission.world.player();
        let at = Point {
            x: here.x - 1,
            y: here.y,
        };
        let lines = [Language::Ko, Language::En].map(|language| {
            let view = View {
                language,
                color: false,
            };
            view.inspect(&game.mission, at)
        });
        assert_eq!(lines, names, "{id}");
    }
}

/// The window describes one square in a single line. A stain must not replace
/// the thing that lies in it, but gas that hurts must come first. Compare the
/// line for an item, a trap, a vehicle and a corpse without a field, with
/// blood and with tear gas.
#[cfg(feature = "graphics")]
#[test]
fn a_stain_hides_nothing_from_the_inspection_line() {
    let mut game = floor();
    let Point { x, y } = game.mission.world.player();
    let north = Point { x, y: y - 1 };
    game.mission
        .world
        .spawn_monster(north, "mon_zombie")
        .unwrap();
    for _ in 0..60 {
        if game.mission.world.corpses().count() == 0 {
            game.key('w').unwrap();
        }
    }
    let world = &mut game.mission.world;
    let body = world.corpses().next().unwrap().position;
    let here = world.player();
    let trap = Point { x: x + 1, y };
    assert!(world.can_disarm_trap(trap));
    let item = Point { x, y: y + 1 };
    world.place_item_by_id(item, "rock", 1).unwrap();
    let car = Point { x: x + 4, y };
    world
        .spawn_vehicle("bicycle", car, Direction::East, 0)
        .unwrap();
    let empty = Point { x: x + 1, y: y + 1 };
    for (at, words) in [
        (body, ["시체", "Corpse"]),
        (car, ["차량", "Vehicle"]),
        (trap, ["우클릭 해체 준비", "Right-click to inspect"]),
        (item, ["×1", "×1"]),
        (empty, ["", ""]),
    ] {
        assert_ne!(at, here);
        let lines = |game: &Session| {
            [Language::Ko, Language::En].map(|language| {
                let view = View {
                    language,
                    color: false,
                };
                view.inspect(&game.mission, at)
            })
        };
        let clear = lines(&game);
        for (line, word) in clear.iter().zip(words) {
            assert!(line.contains(word), "{line}");
        }
        game.mission.world.place_field(at, "fd_blood", 1).unwrap();
        let [ko, en] = lines(&game);
        if at == empty {
            assert_eq!(ko, format!("핏자국 1 / {}", clear[0]));
            assert_eq!(en, format!("Blood 1 / {}", clear[1]));
        } else if at == body {
            // The zombie bled when it died, as in BN mdeath::normal.
            let named = |line: &str, stain: &str| {
                let name = line.strip_suffix(&format!(" / {stain} 1")).unwrap();
                format!("{name} / {stain} 2")
            };
            assert_eq!(ko, named(&clear[0], "핏자국"));
            assert_eq!(en, named(&clear[1], "Blood"));
        } else {
            assert_eq!(ko, format!("{} / 핏자국 1", clear[0]));
            assert_eq!(en, format!("{} / Blood 1", clear[1]));
        }
        game.mission
            .world
            .place_field(at, "fd_tear_gas", 1)
            .unwrap();
        let [ko, en] = lines(&game);
        assert!(ko.starts_with("최루 가스 1 / "), "{ko}");
        assert!(en.starts_with("Tear gas 1 / "), "{en}");
    }
}

/// The planner may lead across squares that nobody has seen. Compare its
/// whole path with the marks before and after smoke hides the rest of it.
#[test]
fn the_suggested_route_stops_at_the_limit_of_sight() {
    let mut game = campaign();
    game.key('g').unwrap();
    let path = |game: &Session| {
        let exits = crate::view::campaign::exits(&game.mission);
        View::guide(game, &exits).unwrap().path
    };
    let route = |scene: &Scene| scene.marks[..scene.guided].to_vec();
    let world = &game.mission.world;
    let mut expected: Vec<_> = path(&game)
        .into_iter()
        .filter(|&at| world.can_see(at))
        .collect();
    expected.sort_unstable_by_key(|at| (at.y, at.x));
    let shown = route(&honest(&game));
    assert!(!expected.is_empty());
    assert_eq!(shown.iter().map(|m| m.at).collect::<Vec<_>>(), expected);
    assert!(shown.iter().all(|mark| mark.tone == Tone::Warn));
    smoke(&mut game);
    let near = route(&honest(&game));
    assert!(near.len() < path(&game).len());
    assert!(near.iter().all(|m| game.mission.world.can_see(m.at)));
}

/// Fight a zombie on the open road. Its corpse says that it can rise, but
/// neither the time nor a countdown. A pulped corpse stays down.
#[test]
fn a_corpse_only_says_that_it_can_rise() {
    let mut game = floor();
    let Point { x, y } = game.mission.world.player();
    let north = Point { x, y: y - 1 };
    let world = &mut game.mission.world;
    world.spawn_monster(north, "mon_zombie").unwrap();
    for _ in 0..60 {
        if game.mission.world.corpses().count() == 0 {
            game.key('w').unwrap();
        }
    }
    let corpse = game.mission.world.corpses().next().unwrap().clone();
    assert!(corpse.revive_at.is_some());
    let shown = honest(&game);
    let body = shown.bodies[0];
    assert_eq!(shown.id(body.id), "mon_zombie");
    assert_eq!(
        serde_json::to_value(body).unwrap(),
        json!({"at": corpse.position, "id": body.id, "rises": true})
    );
    // Waiting brings the zombie closer to its return. The data stays equal.
    game.key('.').unwrap();
    assert_eq!(scene(&game).bodies, shown.bodies);
    // From two squares away, smoke hides the corpse as well.
    let mut far = Session::new(game.mission.clone());
    far.replay("ss").unwrap();
    assert_eq!(honest(&far).bodies.len(), 1);
    smoke(&mut far);
    let foggy = honest(&far);
    assert!(foggy.bodies.is_empty());
    assert!(!foggy.ids.iter().any(|id| id == "mon_zombie"));
    game.replay("@cx").unwrap();
    assert!(game.mission.world.corpses().next().unwrap().pulped);
    assert!(!scene(&game).bodies[0].rises);
}

/// Without senses the survivor knows the whole ground, but still sees no
/// creature, item or field through smoke. Older missions work this way.
#[test]
fn a_mission_without_senses_shows_only_the_ground_behind_smoke() {
    let mut game = prison();
    assert!(!game.mission.world.senses_enabled());
    let all = usize::from(game.mission.world.map().width())
        * usize::from(game.mission.world.map().height());
    let scene = honest(&game);
    assert_eq!(scene.cells.len(), all);
    let world = &mut game.mission.world;
    let shown = world
        .monsters()
        .iter()
        .filter(|m| world.can_see(m.position))
        .count();
    assert_eq!(scene.monsters.len(), shown);
    let hidden = Point { x: 13, y: 12 };
    assert!(!world.can_see(hidden));
    world.spawn_monster(hidden, "mon_zombie_tough").unwrap();
    let blank = |scene: &Scene| {
        let hidden = |cell: &&Cell| matches!(cell, Cell::Shown { contents: None, .. });
        scene.cells.iter().filter(hidden).count()
    };
    assert!(blank(&scene) > 0);
    let scene = honest(&game);
    assert_eq!(scene.monsters.len(), shown);
    assert!(!scene.ids.iter().any(|id| id == "mon_zombie_tough"));
    let calendar = crt_core::Calendar::new(0, 0, 30).unwrap();
    game.mission.world.enable_environment(calendar, 1).unwrap();
    smoke(&mut game);
    // More smoke behind the first must not show in the links of the first.
    let Point { x, y } = game.mission.world.player();
    for at in [(x - 2, y), (x + 2, y), (x, y - 2), (x, y + 2)].map(|(x, y)| Point { x, y }) {
        let world = &mut game.mission.world;
        world.add_field(at, FieldKind::Smoke, 3).unwrap();
        assert!(!world.can_see(at));
    }
    let foggy = honest(&game);
    assert_eq!(foggy.cells.len(), all);
    assert!(blank(&foggy) > blank(&scene));
}

/// Building the data twice gives equal data and leaves the save alone. No
/// file path and no control character may reach a client.
#[test]
fn a_snapshot_is_a_pure_function_of_the_session() {
    let (data, _) = populated_catalog();
    let source = data.source().unwrap().to_str().unwrap();
    for (name, game) in sessions() {
        for language in [Language::Ko, Language::En] {
            let start_menu = game.start_menu_visible();
            let save = || (!start_menu).then(|| checkpoint::encode(data, &game).unwrap());
            let before = save();
            let first = Snapshot::new(&game, Status::default(), language);
            assert_eq!(
                first,
                Snapshot::new(&game, Status::default(), language),
                "{name}"
            );
            assert_eq!(before, save(), "{name}");
            let text = serde_json::to_string(&first).unwrap();
            for part in ["\\u00", source, "data/json", env!("CARGO_MANIFEST_DIR")] {
                assert!(!text.contains(part), "{part:?} in {name}");
            }
        }
    }
}

/// Every button says what to send. Shortcuts of the open screen are keys,
/// and shortcuts that open another screen are marked as such.
#[test]
fn every_button_carries_its_command() {
    let mut paging = 0;
    for (name, game) in sessions() {
        for language in [Language::Ko, Language::En] {
            let snapshot = Snapshot::new(&game, Status::default(), language);
            let (current, actions) = language.actions(&game);
            // An open list brings its own actions, which its own tests check.
            if game.mode == Mode::Panel {
                continue;
            }
            // Every list that this game has follows the older actions. The
            // main list ends with the restart, which only asks.
            let (older, lists) = snapshot.actions.split_at(actions.len());
            let lists = if current {
                lists
            } else {
                let (restart, lists) = lists.split_last().unwrap();
                assert_eq!(
                    (restart.key, &restart.pick),
                    (Some('r'), &Command::Restart {})
                );
                lists
            };
            let wanted: Vec<_> = game.lists().filter(|_| !current).collect();
            assert_eq!(lists.len(), wanted.len(), "{name}");
            for (item, def) in lists.iter().zip(wanted) {
                let id = def.id.into();
                assert_eq!((item.key, &item.pick), (def.key, &Command::Panel { id }));
            }
            for (item, (key, label)) in older.iter().zip(actions) {
                let pick = match current {
                    true => Command::Key { key },
                    false => Command::Open { key },
                };
                assert_eq!((item.key, &item.pick), (Some(key), &pick), "{name}");
                assert_eq!(item.label, label);
            }
            assert!(!snapshot.map || snapshot.navigation.is_empty());
            for item in &snapshot.navigation {
                let key = item.key.unwrap();
                assert_eq!(item.pick, Command::Key { key }, "{name}");
                paging += usize::from("[]kj".contains(key));
            }
            let json = serde_json::to_value(&snapshot).unwrap();
            for list in ["actions", "navigation"] {
                for item in json[list].as_array().unwrap() {
                    if item["pick"]["cmd"] == "panel" || item["pick"]["cmd"] == "restart" {
                        continue;
                    }
                    assert!(["key", "open"]
                        .map(Value::from)
                        .contains(&item["pick"]["cmd"]));
                    assert_eq!(item["pick"]["key"], item["key"]);
                }
            }
        }
    }
    assert!(paging > 0);
}

/// Save with a live grenade in the air and the cursor on a target.
/// The restored game must give the same data, then and after the blast.
#[test]
fn a_restored_game_gives_the_same_snapshot() {
    let (data, maps) = populated_catalog();
    let mut game = campaign();
    arm(&mut game, "grenade");
    game.replay(";/grenade.@ddddd.*").unwrap();
    let bytes = checkpoint::encode(data, &game).unwrap();
    let mut copy = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    // A client carries the number of actions over when it loads a game.
    copy.continue_from(game.action_number());
    for key in [None, Some('*'), Some('.'), Some('d'), Some('~'), Some('1')] {
        if let Some(key) = key {
            assert_eq!(game.key(key).is_ok(), copy.key(key).is_ok());
        }
        for language in [Language::Ko, Language::En] {
            let shown = Snapshot::new(&game, Status::default(), language);
            assert_eq!(
                shown,
                Snapshot::new(&copy, Status::default(), language),
                "{key:?}"
            );
            for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                assert_eq!(
                    sized_frame(&game, language, cols, rows),
                    sized_frame(&copy, language, cols, rows)
                );
            }
        }
    }
    assert_eq!(
        checkpoint::encode(data, &game).unwrap(),
        checkpoint::encode(data, &copy).unwrap()
    );
}

/// A campaign from before the senses keeps its rules. Its map has no
/// memory, and drawing it does not write anything new into the save.
#[test]
fn an_earlier_campaign_is_not_changed_by_its_data() {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::Provisions,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let mut plain = Session::new(game.mission.clone());
    for key in "dd~1s".chars() {
        game.key(key).unwrap();
        plain.key(key).unwrap();
        for language in [Language::Ko, Language::En] {
            let shown = Snapshot::new(&game, Status::default(), language);
            assert!(shown.hud.needs.is_some());
            let known = |cell: &Cell| matches!(cell, Cell::Shown { .. });
            assert!(shown.scene.cells.iter().all(known));
            sized_frame(&game, language, MIN_COLS, MIN_ROWS);
            sized_frame(&game, language, 80, 24);
        }
        honest(&game);
        assert_eq!(
            checkpoint::encode(data, &game).unwrap(),
            checkpoint::encode(data, &plain).unwrap()
        );
    }
}

/// The numbers for a client agree with the world, on foot and running. An
/// aiming player also gets the point for the camera.
#[test]
fn the_panel_numbers_follow_the_survivor() {
    let mut game = campaign();
    let hud = Snapshot::new(&game, Status::default(), Language::En).hud;
    let world = &game.mission.world;
    assert_eq!(hud.health.value, u32::from(world.hp()));
    assert_eq!(hud.stamina.unwrap().max, world.stamina_max());
    assert_eq!(hud.needs.unwrap().hunger, world.needs().unwrap().hunger);
    let speed = world.speed();
    assert_eq!(hud.pace, Pace::Walking { speed });
    assert_eq!(hud.seed, Some(42));
    game.key('*').unwrap();
    let aimed = Snapshot::new(&game, Status::default(), Language::En).scene;
    assert_eq!(aimed.focus, game.aim.map(|aim| aim.target));
    assert!(aimed.focus.is_some());
    let cursor = aimed.marks.last().unwrap();
    assert_eq!((Some(cursor.at), cursor.shape), (aimed.focus, Shape::Frame));
}

/// The kinds of rule wave 1 take the same way to the screen as the older
/// ones: a stain, a gas and a vent are in the data only while in sight.
#[test]
fn new_field_kinds_are_absent_while_out_of_sight() {
    for id in ["fd_blood", "fd_tear_gas", "fd_fire_vent", "fd_foamcrete"] {
        vanishes(
            id,
            3,
            |scene, at| contents(scene, at, |c| c.field.as_ref().map(|_| ())).is_some(),
            |game, at| game.mission.world.place_field(at, id, 1).unwrap(),
        );
    }
    // BN does not draw a shock vent, so the data must not betray one either.
    let mut game = floor();
    let Point { x, y } = game.mission.world.player();
    let at = Point { x: x + 3, y };
    let world = &mut game.mission.world;
    world.place_field(at, "fd_shock_vent", 1).unwrap();
    assert!(honest(&game).ids.iter().all(|id| id != "fd_shock_vent"));
}

/// Pictures of fields are data now. Each kind needs an id of its own that
/// BN defines, and a letter for a tileset without the picture.
#[test]
fn every_field_has_its_own_look() {
    use FieldKind::*;
    let kinds = [
        Fire,
        Smoke,
        ToxicGas,
        NuclearGas,
        Web,
        FungalHaze,
        FungicidalGas,
        Acid,
        Electricity,
        Water,
        Bile,
        Milk,
        ColdAir,
        Fog,
    ];
    assert_eq!(
        kinds.len(),
        FieldKind::ALL.iter().filter(|k| k.classic()).count()
    );
    let kinds = FieldKind::ALL;
    let mut ids: Vec<_> = kinds.iter().map(|&kind| field_look(kind).id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), kinds.len());
    assert!(ids.iter().all(|id| id.starts_with("fd_")));
    // Names are unique in each language, and a letter fills one column.
    for lang in [Language::Ko, Language::En] {
        let mut names: Vec<_> = kinds.iter().map(|&k| lang.field_name(k)).collect();
        assert!(names.iter().all(|name| name.width() <= 18), "{names:?}");
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), kinds.len());
    }
    for &kind in kinds {
        assert_eq!(field_look(kind).glyph.width(), Some(1), "{}", kind.id());
        let korean = Language::Ko.field_name(kind);
        assert!(!korean.is_ascii(), "{korean}");
    }
    // Every kind without a picture in the default tileset names another one.
    assert_eq!(field_look(StickyFuel).fallback, Some("fd_blood"));
    assert_eq!(field_look(Fire).tone, Tone::Danger);
    assert_eq!(field_look(FungicidalGas).fallback, Some("fd_tear_gas"));
}

/// Guard the boundary in the source. The map data asks only `Seen`. The
/// painter of the window has only the snapshot, also for the route and the
/// slots, and its event loop asks the game for the text about one square.
#[test]
fn drawing_code_does_not_read_the_world() {
    let scene = include_str!("../scene.rs");
    let draw = include_str!("../../graphics/draw.rs");
    let terrain = include_str!("../../graphics/terrain.rs");
    let window = include_str!("../../graphics/mod.rs");
    let words = |text: &str, word: &str| {
        text.split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|w| w.eq_ignore_ascii_case(word))
            .count()
    };
    for (file, text) in [("scene", scene), ("draw", draw), ("terrain", terrain)] {
        assert_eq!(words(text, "world"), 0, "{file}.rs reads the world");
    }
    for (file, text) in [("scene", scene), ("draw", draw), ("terrain", terrain)] {
        assert_eq!(words(text, "mission") + words(text, "session"), 0, "{file}");
        // Of the desk only the names of the files are left, which no snapshot has.
        let slots = text.matches("client.slots").count();
        assert_eq!(slots, text.matches("client.slots.paths").count(), "{file}");
        assert_eq!(
            text.matches("client.walk").count() + words(text, "exists"),
            0
        );
    }
    assert_eq!(window.matches(".inspect(&session.mission,").count(), 1);
    // Rows are chosen by their data, not by their number or their shape.
    for old in ["row_delta", "row_key", ".text.lines()"] {
        assert!(!draw.contains(old), "{old}");
    }
}

/// The letter of a square on the text map, counted from the survivor.
fn letter(game: &Session, cols: u16, at: Point) -> char {
    let frame = sized_frame(game, Language::Ko, cols, 24);
    let lines: Vec<Vec<char>> = frame.lines().map(|line| line.chars().collect()).collect();
    let find = |line: &Vec<char>| line.iter().position(|&ch| ch == '@');
    // The sidebar shows the position with an '@' further up.
    let (row, col) = lines
        .iter()
        .enumerate()
        .rev()
        .find_map(|(row, line)| Some((row, find(line)?)))
        .unwrap();
    let player = game.mission.world.player();
    let step = if cols >= 76 { 2 } else { 1 };
    let row = row + usize::from(at.y) - usize::from(player.y);
    let col = col + step * usize::from(at.x) - step * usize::from(player.x);
    lines[row].get(col).copied().unwrap_or(' ')
}

/// A list marks squares with a dot or a tint while the player chooses one. A
/// trap, a fire and a live grenade below such a mark must keep their signs on
/// the text map. Smoke then hides the grenade: its square has to look like
/// any other marked one, or the missing mark would betray it. A blood stain is
/// no danger, so the mark covers it.
#[test]
fn a_danger_stays_visible_under_a_mark() {
    let mut game = floor();
    let Point { x, y } = game.mission.world.player();
    let at = |dx, dy| Point {
        x: x + dx,
        y: y + dy,
    };
    let (trap, fire, grenade, free) = (at(1, 0), at(0, 1), at(3, 0), at(2, 1));
    arm(&mut game, "grenade");
    game.replay(";/grenade.@ddd.").unwrap();
    let live = game.mission.world.active_explosives();
    assert_eq!(live[0].position, grenade);
    let world = &mut game.mission.world;
    world.add_field(fire, FieldKind::Fire, 3).unwrap();
    assert!(world.dangerous_trap(trap));
    let stain = at(1, 1);
    world.add_field(stain, FieldKind::Blood, 1).unwrap();
    assert_eq!(letter(&game, 80, stain), '%');
    let check = |game: &Session, shape: Shape, squares: &[(Point, char)]| {
        let marks = scene(game).marks;
        for &(at, sign) in squares {
            let top = marks
                .iter()
                .rev()
                .find(|mark| mark.at == at && mark.glyph.is_none());
            assert_eq!(top.unwrap().shape, shape);
            for cols in [56, 80] {
                assert_eq!(
                    letter(game, cols, at),
                    sign,
                    "{at:?}\n{}",
                    sized_frame(game, Language::Ko, cols, 24)
                );
            }
        }
    };
    game.open_panel("test-list").unwrap();
    game.pick("test-list", 0, 'm').unwrap();
    game.move_cursor(at(4, 1)).unwrap();
    check(&game, Shape::Dot { size: 6 }, &[(trap, '_'), (fire, '▲')]);
    game.open_panel("test-list").unwrap();
    game.pick("test-list", 0, 'a').unwrap();
    game.key('.').unwrap();
    game.move_cursor(at(4, 1)).unwrap();
    let signs = [
        (trap, '_'),
        (fire, '▲'),
        (grenade, '^'),
        (stain, '▒'),
        (free, '▒'),
    ];
    check(&game, Shape::Fill, &signs);
    smoke(&mut game);
    assert!(!game.mission.world.can_see(grenade));
    check(&game, Shape::Fill, &[(grenade, '▒'), (fire, '▲')]);
}

/// The text map draws a vehicle, a corpse and a way off the map above a trap.
/// The trap has no sign there, so it must not take the mark of a list away:
/// the player would see neither of the two. Put a trap under each of them and
/// one on a free square, and compare the letters with and without the marks.
#[test]
fn a_covered_trap_leaves_the_mark_on_its_square() {
    let row = |x, y| json!([x, y, "tr_nailboard"]);
    let traps = json!([row(3, 5), row(2, 4), row(0, 5), row(6, 5)]);
    let mut game = floor_beside(Some(traps));
    // Go around the traps to the western edge.
    let steps = format!("sss{}www", "a".repeat(48));
    game.replay(&steps).unwrap();
    let Point { x, y } = game.mission.world.player();
    assert_eq!(x, 2);
    let (car, body, exit, free) = (
        Point { x: x + 1, y },
        Point { x, y: y - 1 },
        Point { x: x - 2, y },
        Point { x: x + 4, y },
    );
    let world = &mut game.mission.world;
    world.spawn_monster(body, "mon_zombie").unwrap();
    for _ in 0..60 {
        if game.mission.world.corpses().count() == 0 {
            game.key('w').unwrap();
        }
    }
    let world = &mut game.mission.world;
    assert_eq!(world.corpses().next().unwrap().position, body);
    world
        .spawn_vehicle("bicycle", car, Direction::South, 0)
        .unwrap();
    assert!(world.vehicle_at(car).is_some());
    assert_eq!(game.mission.region_exit(Direction::West), Some(exit));
    let check = |game: &Session, signs: &[(Point, char)]| {
        for &(at, sign) in signs {
            assert!(game.mission.world.dangerous_trap(at), "{at:?}");
            for cols in [56, 80] {
                assert_eq!(
                    letter(game, cols, at),
                    sign,
                    "{at:?}\n{}",
                    sized_frame(game, Language::Ko, cols, 24)
                );
            }
        }
    };
    check(&game, &[(car, 'V'), (body, '%'), (exit, '←'), (free, '_')]);
    // The list puts its dot on the square in the east.
    game.open_panel("test-list").unwrap();
    game.pick("test-list", 0, 'm').unwrap();
    game.move_cursor(Point { x: x + 2, y: y + 2 }).unwrap();
    check(&game, &[(car, '•'), (body, '%'), (exit, '←'), (free, '_')]);
    game.open_panel("test-list").unwrap();
    game.pick("test-list", 0, 'a').unwrap();
    game.move_cursor(Point { x: x - 2, y: y - 1 }).unwrap();
    game.key('.').unwrap();
    game.move_cursor(Point { x: x + 5, y }).unwrap();
    check(&game, &[(car, '▒'), (body, '▒'), (exit, '▒'), (free, '_')]);
}

/// What: parallel row-strip `Scene::new_with_options` across `T in [1, 2, 7, 32]`
/// produces byte-identical JSON to single-threaded projection on a `120x120` map.
/// Why: `[SAFE-PARALLEL-4]` must preserve exact cell order, links, and `Ids`
/// interning order without putting world references inside `scene.rs`.
/// How: build a `120x120` map with walls, a bicycle, and senses enabled, then
/// compare serialized `Scene` JSON across thread counts.
#[test]
fn parallel_scene_projection_matches_single_thread_byte_for_byte() {
    use crate::view::sight::Seen;
    use crt_core::{
        parallel::{Options, PoolKind},
        Calendar,
    };

    let data = crate::tests::catalog();
    let mut rows = vec![".".repeat(120); 120];
    rows[58] = format!("{}###{}", ".".repeat(58), ".".repeat(59));
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "terrain": {".": "t_dirt", "#": "t_wall"}
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 60, y: 60 }).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_senses(Calendar::default()).unwrap();
    world
        .enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    world
        .spawn_vehicle("bicycle", Point { x: 61, y: 60 }, Direction::South, 0)
        .unwrap();
    let game = Session::new(Mission {
        compatibility: None,
        campaign: None,
        injury_start: None,
        sector: None,
        sector_battery: None,
        world,
        encounter: None,
        valley: Some(Valley {
            region: Overmap::new(u64::MAX),
            solution: vec![],
            avoid_pickup: None,
            cache: None,
            shelter_item: None,
            kit: crate::mission::ShelterKit::Standard,
        }),
        survival: true,
        battery: Point { x: 61, y: 60 },
        relay: Point { x: 62, y: 60 },
        limit: 10_000,
        phase: Phase::FindBattery,
        last: None,
        diary: Default::default(),
    });
    let base = {
        let opts = Options::new(PoolKind::Turn).with_threads(1);
        serde_json::to_vec(&Scene::new_with_options(
            &Seen::new_with_options(&game, opts),
            opts,
        ))
        .unwrap()
    };
    for threads in [2, 7, 32] {
        let opts = Options::new(PoolKind::Turn).with_threads(threads);
        let got = serde_json::to_vec(&Scene::new_with_options(
            &Seen::new_with_options(&game, opts),
            opts,
        ))
        .unwrap();
        assert_eq!(got, base, "threads={threads}");
    }
}

/// BN marks whoever is struck and lets the damage drift away as a short text.
/// Hit a zombie in the north until it falls and compare the texts with the
/// strikes of the world. Then rest: the next action must not repeat them.
#[test]
fn a_strike_flashes_once_beside_the_creature() {
    let mut game = floor();
    let Point { x, y } = game.mission.world.player();
    let north = Point { x, y: y - 1 };
    let world = &mut game.mission.world;
    world.spawn_monster(north, "mon_zombie_tough").unwrap();
    let mut left = false;
    for _ in 0..60 {
        game.key('w').unwrap();
        let flashes = scene(&game).flashes.unwrap_or_default();
        for strike in game.mission.world.strikes() {
            assert_eq!(strike.at, north);
            assert!(flashes.hits.contains(&north));
            let kinds = |kind| flashes.texts.iter().any(|text| text.kind == kind);
            assert_eq!(kinds(TextKind::Left), strike.left > 0);
            left |= strike.left > 0;
        }
        for text in &flashes.texts {
            assert!((1..=10).contains(&text.bar));
            if text.at == north {
                assert_eq!(text.to, [0, -1]);
            }
        }
        if game.mission.world.corpses().count() > 0 {
            break;
        }
    }
    assert!(left && !game.mission.world.strikes().is_empty());
    game.key('.').unwrap();
    assert_eq!(scene(&game).flashes, None);
}

/// BN draws a missile only on the squares that the survivor sees. Throw a
/// grenade to the east and compare the line with its path. Then lay thick
/// smoke on the way: its squares must leave the line, also for a watcher.
#[test]
fn the_line_of_a_throw_skips_hidden_squares() {
    let mut game = floor();
    game.replay(";/grenade.@dddddd.").unwrap();
    let path = game.mission.world.ranged_report().unwrap().path.clone();
    assert!(path.len() > 3);
    let line = |game: &Session, watcher| {
        let snapshot = Snapshot::for_web(game, Status::default(), Language::En);
        let flashes = snapshot.web_scene(watcher).flashes.clone();
        let shots = flashes.unwrap_or_default().shots;
        assert!(shots.iter().all(|it| it.item.as_deref() == Some("grenade")));
        let steps = shots.into_iter().flat_map(|shot| shot.path);
        steps.map(|step| step.at).collect::<Vec<_>>()
    };
    let window = Snapshot::for_web(&game, Status::default(), Language::En);
    let shift = window.scene.window.map_or(0, |window| window.padding);
    let moved = |at: &Point| Point {
        x: at.x + shift,
        y: at.y + shift,
    };
    assert_eq!(
        line(&game, false),
        path.iter().map(moved).collect::<Vec<_>>()
    );
    let world = &mut game.mission.world;
    world.add_field(path[1], FieldKind::Smoke, 3).unwrap();
    let seen: Vec<_> = path.iter().filter(|&&at| world.can_see(at)).collect();
    assert!(seen.len() < path.len());
    let seen: Vec<_> = seen.into_iter().map(moved).collect();
    assert_eq!(line(&game, false), seen);
    assert_eq!(line(&game, true), seen);
}
