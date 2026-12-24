//! EMP blasts against consoles and card readers (`src/explosion.cpp: emp_blast`).
//! Consoles break unconditionally to `t_console_broken` (blocking any annotated
//! terminal at that tile), while card readers roll 1..=100 to break, stay
//! intact, open nearby locked metal doors, or both.
use crt_core::{
    overmap::SiteCatalog, Action, Calendar, Catalog, MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn terrain(id: &str, cost: u16, flags: &[&str]) -> Value {
    json!({
        "type": "terrain",
        "id": id,
        "name": id,
        "symbol": ".",
        "move_cost": cost,
        "flags": flags
    })
}

fn catalog() -> &'static Catalog {
    static DATA: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("crt-emp-machines-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let rows = json!([
            terrain("t_floor", 2, &["TRANSPARENT"]),
            terrain("t_wall", 0, &[]),
            terrain("t_console", 0, &["TRANSPARENT", "CONSOLE"]),
            terrain("t_console_broken", 0, &["TRANSPARENT"]),
            terrain("t_card_science", 0, &["TRANSPARENT"]),
            terrain("t_card_military", 0, &["TRANSPARENT"]),
            terrain("t_card_industrial", 0, &["TRANSPARENT"]),
            terrain("t_card_reader_broken", 0, &["TRANSPARENT"]),
            terrain("t_door_metal_locked", 0, &[]),
            {"type":"furniture","id":"f_console","name":"f_console","symbol":"6","move_cost_mod":-1,"flags":["TRANSPARENT","CONSOLE"]},
            {"type":"TOOL","id":"emp_bomb","weight":"50 g","volume":"50 ml",
                "use_action":{"type":"explosion","emp_blast_radius":3}}
        ]);
        std::fs::write(dir.join("data.json"), rows.to_string()).unwrap();
        let data = Catalog::load(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        data
    })
}

fn detonate(w: &mut World<'_>, target: Point) {
    let drop_at = Point {
        x: w.player().x - 1,
        y: w.player().y,
    };
    let bomb = w.place_single_by_id(drop_at, "emp_bomb").unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(bomb)),
        Outcome::PickedUp(_)
    ));
    assert_eq!(w.apply(Action::Throw { id: bomb, target }), Outcome::Thrown);
    w.advance_time(100).unwrap();
}

/// What: an EMP blast breaks an annotated quest console to `t_console_broken`
/// and blocks `World::terminal`, including after snapshot restore.
/// Why: BN `emp_blast` always sets `flag_CONSOLE` tiles to `t_console_broken`.
/// How: place an annotated `t_console` on a 24x24 map, verify `terminal(at)`
/// is `Some` before EMP, throw an `emp_bomb`, and verify `None` + restore.
#[test]
fn emp_breaks_console_and_blocks_terminal_progress() {
    let at = p(12, 11);
    let me = p(12, 12);
    let mut rows = vec![vec!['.'; 24]; 24];
    rows[usize::from(at.y)][usize::from(at.x)] = '6';
    let rows: Vec<String> = rows.into_iter().map(String::from_iter).collect();
    let content = json!([
        terrain("t_floor", 2, &["TRANSPARENT"]),
        terrain("t_wall", 0, &[]),
        terrain("t_console", 0, &["TRANSPARENT", "CONSOLE"]),
        terrain("t_console_broken", 0, &["TRANSPARENT"]),
        {"type":"TOOL","id":"emp_bomb","weight":"50 g","volume":"50 ml",
            "use_action":{"type":"explosion","emp_blast_radius":3}},
        {"type":"mapgen","method":"json","om_terrain":"emp_site","object":{
            "fill_ter":"t_floor","rows":rows,
            "terrain":{".":"t_floor","6":"t_console"},
            "computers":{"6":{
                "name":"Quest Terminal","security":1,
                "options":[{"name":"Advance","action":"unlock"}],
                "failures":["shutdown"]
            }}
        }},
        {"type":"city_building","id":"emp_bldg","overmaps":[
            {"point":[0,0,0],"overmap":"emp_site_north"}
        ]}
    ]);
    let root = std::env::temp_dir().join(format!("crt-emp-terminal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("source.json"), content.to_string()).unwrap();
    let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
    let sites = SiteCatalog::load(&root).unwrap();
    let _ = std::fs::remove_dir_all(&root);

    let build_world = || {
        let floor = sites.build_floor(&data, &maps, "emp_bldg", 0, 42).unwrap();
        let mut w = World::from_frontier(floor.generated, 42, me).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_robot_pulses(42).unwrap();
        w
    };
    let mut w = build_world();
    assert!(w.terminal(at).is_some());
    detonate(&mut w, at);
    assert_eq!(w.map().at(at).unwrap().terrain.id, "t_console_broken");
    assert!(w.terminal(at).is_none());

    let snap = w.snapshot().unwrap();
    let mut restored = build_world();
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(
        restored.map().at(at).unwrap().terrain.id,
        "t_console_broken"
    );
    assert!(restored.terminal(at).is_none());
}

/// What: EMP on `t_card_science`, `t_card_military`, and `t_card_industrial`
/// hits all four BN branches (break only, nothing, open doors only, break and
/// open doors) and only opens locked metal doors within distance 3.
/// Why: `emp_blast` rolls 1..=100 with thresholds `< 40`, `> 80`, and `> 92`.
/// How: run deterministic seeds until all four outcome pairs are observed.
#[test]
fn emp_card_reader_covers_all_bn_branches() {
    let data = catalog();
    for reader in ["t_card_science", "t_card_military", "t_card_industrial"] {
        let mut saw_break_only = false;
        let mut saw_nothing = false;
        let mut saw_open_only = false;
        let mut saw_both = false;
        for seed in 0..200u64 {
            let spec: MapSpec = serde_json::from_value(json!({
                "fill_ter": "t_floor",
                "rows": [
                    ".........",
                    ".........",
                    "...R..D.F",
                    ".........",
                ],
                "terrain": {
                    ".": "t_floor",
                    "R": reader,
                    "D": "t_door_metal_locked",
                    "F": "t_door_metal_locked"
                }
            }))
            .unwrap();
            let mut w = World::new(spec.build(data).unwrap(), p(2, 2)).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_settlement(Calendar::default()).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_ranged().unwrap();
            w.enable_robot_pulses(seed).unwrap();
            detonate(&mut w, p(3, 2));
            let broken = w.map().at(p(3, 2)).unwrap().terrain.id == "t_card_reader_broken";
            let near_open = w.map().at(p(6, 2)).unwrap().terrain.id == "t_floor";
            let far_locked = w.map().at(p(8, 2)).unwrap().terrain.id == "t_door_metal_locked";
            assert!(far_locked, "door at distance 5 must stay locked");
            match (broken, near_open) {
                (true, false) => saw_break_only = true,
                (false, false) => saw_nothing = true,
                (false, true) => saw_open_only = true,
                (true, true) => saw_both = true,
            }
            if saw_break_only && saw_nothing && saw_open_only && saw_both {
                break;
            }
        }
        assert!(
            saw_break_only && saw_nothing && saw_open_only && saw_both,
            "{reader}: break_only={saw_break_only} nothing={saw_nothing} open_only={saw_open_only} both={saw_both}"
        );
    }
}

/// What: walls block EMP from breaking machines, and earlier rule waves leave
/// consoles and card readers untouched.
/// Why: `emp_machines` must respect line-of-fire occlusion and `gates::COMBAT_EMP_MACHINES`.
/// How: place a wall between the blast and a console, and test on wave 0.
#[test]
fn emp_respects_wall_occlusion_and_earlier_wave() {
    let data = catalog();
    let spec: MapSpec = serde_json::from_value(json!({
        "fill_ter": "t_floor",
        "rows": ["..#6."],
        "terrain": {".": "t_floor", "#": "t_wall", "6": "t_console"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), p(1, 0)).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_robot_pulses(7).unwrap();
    detonate(&mut w, p(0, 0));
    assert_eq!(w.map().at(p(3, 0)).unwrap().terrain.id, "t_console");

    let open: MapSpec = serde_json::from_value(json!({
        "fill_ter": "t_floor",
        "rows": ["..6."],
        "terrain": {".": "t_floor", "6": "t_console"}
    }))
    .unwrap();
    let mut old = World::new(open.build(data).unwrap(), p(1, 0)).unwrap();
    old.set_survivor(Survivor::new(data)).unwrap();
    old.enable_wave(Wave::of_release("0.209.0").unwrap())
        .unwrap();
    old.enable_injuries().unwrap();
    old.enable_combat().unwrap();
    old.enable_ranged().unwrap();
    old.enable_robot_pulses(7).unwrap();
    detonate(&mut old, p(2, 0));
    assert_eq!(old.map().at(p(2, 0)).unwrap().terrain.id, "t_console");
}
