//! Tests for sense and movement implants (`gates::SM_BIONIC_SENSES`):
//! `bio_ground_sonar`, `bio_scent_mask`, `bio_earplugs`/`bio_ears`,
//! `bio_teleport`, `bio_probability_travel`, and `bio_magnet`.

use crt_core::{
    Action, Calendar, Catalog, Direction, MapSpec, MonsterAttitude, Point, Survivor, Wave, World,
};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let mut d = Catalog::load_for_mission(&root).unwrap();
        d.enable_implant_rules();
        d
    })
}

fn older() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

fn full_catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let mut d = Catalog::load_with_maps(&root).unwrap().0;
        d.enable_implant_rules();
        d
    })
}

fn yard_with(
    data: &'static Catalog,
    rows: &[&str],
    player: Point,
    monsters: &[(Point, &str)],
) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "terrain": {
            "#": "t_wall",
            ".": "t_dirt",
        }
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), player).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.seed_combat(42);
    for &(at, id) in monsters {
        w.spawn_monster(at, id).unwrap();
    }
    w
}

fn yard(rows: &[&str], player: Point, monsters: &[(Point, &str)]) -> World<'static> {
    yard_with(catalog(), rows, player, monsters)
}

/// `bio_ground_sonar` detects burrowed monsters only while powered on.
/// Uses a real `mon_worm` (`DIGS` flag) placed behind a stone wall.
#[test]
fn ground_sonar_reveals_burrowed_monsters_only_when_active() {
    let mut rows = vec!["........................."; 15];
    rows[7] = "............#............";
    let mut w = yard(
        &rows,
        Point { x: 10, y: 7 },
        &[(Point { x: 14, y: 7 }, "mon_worm")],
    );
    w.enable_bionics(&["bio_power_storage", "bio_ground_sonar"], 50_000)
        .unwrap();

    assert!(w.burrowed(&w.monsters()[0]));
    assert!(!w.ground_sonar());
    assert!(w.sensed_underground().is_empty());

    w.set_bionic("bio_ground_sonar", true).unwrap();
    assert!(w.ground_sonar());
    assert_eq!(w.sensed_underground(), vec![Point { x: 14, y: 7 }]);

    // Toggling off hides them again.
    w.set_bionic("bio_ground_sonar", false).unwrap();
    assert!(w.sensed_underground().is_empty());
}

/// `bio_scent_mask` drops the survivor's scent strength to zero and clears
/// the active scent trail immediately when turned on.
#[test]
fn scent_mask_removes_scent_and_clears_trail() {
    let rows = vec!["................."; 15];
    let mut w = yard(&rows, Point { x: 8, y: 7 }, &[]);
    w.enable_bionics(&["bio_power_storage", "bio_scent_mask"], 50_000)
        .unwrap();

    assert!(w.scent_at(w.player()) > 0);
    w.set_bionic("bio_scent_mask", true).unwrap();
    assert!(w.scent_masked());
    assert_eq!(w.scent_at(w.player()), 0);
    assert_eq!(w.scent_at(Point { x: 7, y: 7 }), 0);

    // Stepping while masked leaves no trail.
    w.apply(Action::Step(Direction::East));
    assert_eq!(w.scent_at(w.player()), 0);
    assert_eq!(w.scent_at(Point { x: 8, y: 7 }), 0);

    // Turning off restores scent.
    w.set_bionic("bio_scent_mask", false).unwrap();
    assert!(!w.scent_masked());
    assert!(w.scent_at(w.player()) > 0);
}

/// `bio_earplugs` counts as maximum active hearing protection so loud sounds
/// cannot deafen the survivor, and mutually toggles with `bio_ears`.
#[test]
fn earplugs_protect_ears_and_toggle_against_bio_ears() {
    let rows = vec!["................."; 15];
    let mut w = yard(&rows, Point { x: 8, y: 7 }, &[]);
    w.enable_bionics(&["bio_power_storage", "bio_earplugs", "bio_ears"], 50_000)
        .unwrap();

    assert_eq!(w.hearing_protection().active, 0);
    w.set_bionic("bio_earplugs", true).unwrap();
    assert!(w.earplugs_active());
    assert_eq!(w.hearing_protection().active, u8::MAX);
    assert!(w.is_deaf());

    // A deafening noise at the player's square causes no lasting deafness.
    w.emit_sound(w.player(), 191).unwrap();
    w.advance_time(100).unwrap();
    assert_eq!(w.deafness(), None);

    // Turning on `bio_ears` automatically turns off `bio_earplugs`.
    w.set_bionic("bio_ears", true).unwrap();
    assert!(w.bionic_active("bio_ears"));
    assert!(!w.bionic_active("bio_earplugs"));
    assert_eq!(w.hearing_protection().active, 0);
    assert!(!w.is_deaf());

    // Turning `bio_earplugs` back on turns off `bio_ears`.
    w.set_bionic("bio_earplugs", true).unwrap();
    assert!(w.bionic_active("bio_earplugs"));
    assert!(!w.bionic_active("bio_ears"));
}

/// `bio_teleport` and `bio_probability_travel` never land on blocked tiles
/// and refuse without spending power when energy is insufficient.
#[test]
fn teleport_and_probability_travel_respect_obstacles_and_power() {
    let mut rows = vec!["........................."; 15];
    rows[7] = "..........###............";
    let mut w = yard(&rows, Point { x: 9, y: 7 }, &[]);
    w.enable_bionics(
        &[
            "bio_power_storage",
            "bio_teleport",
            "bio_probability_travel",
        ],
        100_000,
    )
    .unwrap();

    // Insufficient power refuses probability travel across a 3-tile wall (300 kJ).
    let before = (w.player(), w.bionic_power_j());
    assert!(w
        .use_bionic(
            "bio_probability_travel",
            w.player().neighbor(Direction::East)
        )
        .is_err());
    assert_eq!((w.player(), w.bionic_power_j()), before);

    // Insufficient power refuses teleport (250 kJ).
    assert!(w.use_bionic("bio_teleport", None).is_err());
    assert_eq!((w.player(), w.bionic_power_j()), before);

    // With enough power, probability travel crosses all 3 wall tiles to (13, 7).
    let mut w = yard(&rows, Point { x: 9, y: 7 }, &[]);
    w.enable_bionics(
        &[
            "bio_power_storage_mkII",
            "bio_power_storage_mkII",
            "bio_power_storage_mkII",
            "bio_teleport",
            "bio_probability_travel",
        ],
        600_000,
    )
    .unwrap();
    // Open adjacent tile is refused without spending power.
    let power_before = w.bionic_power_j();
    assert!(w
        .use_bionic(
            "bio_probability_travel",
            w.player().neighbor(Direction::West)
        )
        .is_err());
    assert_eq!(w.bionic_power_j(), power_before);

    w.use_bionic(
        "bio_probability_travel",
        w.player().neighbor(Direction::East),
    )
    .unwrap();
    let landed = w.player();
    assert_eq!(landed, Point { x: 13, y: 7 });
    assert_eq!(w.bionic_power_j(), power_before - 300_000);
    assert!(w.map().standing_cost(landed).is_some());

    // Teleport lands on an open, unoccupied tile and spends 250 kJ.
    let power_before_tp = w.bionic_power_j();
    let origin = w.player();
    w.use_bionic("bio_teleport", None).unwrap();
    let tp = w.player();
    assert_ne!(tp, origin);
    assert!(w.map().standing_cost(tp).is_some());
    assert_eq!(w.bionic_power_j(), power_before_tp - 250_000);
    assert!(w
        .monsters()
        .iter()
        .all(|m| m.position != tp || m.attitude(tp) == MonsterAttitude::Friend));
}

/// Both `bio_teleport` and `bio_probability_travel` refuse while the
/// survivor is riding a mount or boarded in a vehicle without spending power.
#[test]
fn teleport_and_probability_travel_refuse_while_boarded() {
    let mut rows = vec!["........................."; 15];
    rows[7] = "..........###............";
    let mut w = yard(&rows, Point { x: 9, y: 7 }, &[]);
    w.enable_vehicles(catalog().vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    w.enable_bionics(
        &[
            "bio_power_storage_mkII",
            "bio_power_storage_mkII",
            "bio_power_storage_mkII",
            "bio_teleport",
            "bio_probability_travel",
        ],
        600_000,
    )
    .unwrap();
    w.spawn_vehicle("bicycle", Point { x: 9, y: 8 }, Direction::East, 100)
        .unwrap();
    w.apply(Action::Step(Direction::South));
    w.vehicle_action(1, crt_core::vehicles::VehicleAction::Board)
        .unwrap();

    let before = (w.player(), w.bionic_power_j());
    assert!(w.use_bionic("bio_teleport", None).is_err());
    assert!(w
        .use_bionic(
            "bio_probability_travel",
            w.player().neighbor(Direction::East)
        )
        .is_err());
    assert_eq!((w.player(), w.bionic_power_j()), before);
    assert!(w.boarded_vehicle().is_some());
}

/// `bio_magnet` pulls iron/steel items within range 10, leaves non-metallic
/// and out-of-range items alone, and preserves exact item IDs and counts.
#[test]
fn magnet_pulls_ferrous_items_preserving_ids_and_counts() {
    let rows = vec!["........................."; 15];
    let mut w = yard(&rows, Point { x: 12, y: 7 }, &[]);
    w.enable_bionics(&["bio_power_storage", "bio_magnet"], 5_000)
        .unwrap();

    // Insufficient power (needs 10 kJ).
    assert!(w.use_bionic("bio_magnet", None).is_err());

    let mut w = yard(&rows, Point { x: 12, y: 7 }, &[]);
    w.enable_bionics(&["bio_power_storage", "bio_magnet"], 50_000)
        .unwrap();

    let steel_pos = Point { x: 17, y: 7 };
    let cloth_pos = Point { x: 15, y: 7 };
    let far_pos = Point { x: 24, y: 7 };
    let steel = catalog().item_kind("crowbar").unwrap();
    let cloth = catalog().item_kind("rag").unwrap();
    w.place_item(steel_pos, steel, 1).unwrap();
    w.place_item(cloth_pos, cloth, 1).unwrap();
    w.place_item(far_pos, steel, 1).unwrap();

    let id_at = |world: &World<'_>, pos: Point| {
        world
            .instances()
            .find(|i| i.position == Some(pos))
            .unwrap()
            .id
    };
    let steel_id = id_at(&w, steel_pos);
    let cloth_id = id_at(&w, cloth_pos);
    let far_id = id_at(&w, far_pos);

    let total_before = w.instances().count();
    w.use_bionic("bio_magnet", None).unwrap();
    assert_eq!(w.bionic_power_j(), 40_000);
    assert_eq!(w.instances().count(), total_before);

    // Exact item id moved right next to the player.
    let moved = w.instance(steel_id).unwrap();
    assert_eq!(moved.position, Some(Point { x: 13, y: 7 }));
    // Non-ferrous item and out-of-range item did not move.
    assert_eq!(w.instance(cloth_id).unwrap().position, Some(cloth_pos));
    assert_eq!(w.instance(far_id).unwrap().position, Some(far_pos));
}

/// Pre-wave (`0.209.0`) worlds cannot install or activate `sm-bionic-senses`
/// implants, keeping older saves unchanged.
#[test]
fn older_wave_rejects_sense_bionics() {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["................."],"fill_ter":"t_dirt"})).unwrap();
    let mut w = World::new(spec.build(catalog()).unwrap(), Point { x: 8, y: 0 }).unwrap();
    w.enable_wave(older()).unwrap();
    w.set_survivor(Survivor::new(catalog())).unwrap();
    assert!(w
        .enable_bionics(&["bio_power_storage", "bio_ground_sonar"], 50_000)
        .is_err());
    assert!(!w.ground_sonar());
    assert!(!w.scent_masked());
    assert!(!w.earplugs_active());
}

/// What: wearing a `DIMENSIONAL_ANCHOR` item stops `bio_teleport` from moving
/// the survivor while still charging power and adding `teleglow`. Why: BN
/// `teleport::teleport` pays the try before checking the anchor. How: equip
/// `dimensional_anchor_on`, activate `bio_teleport`, and confirm position,
/// power, and save round-trip.
#[test]
fn dimensional_anchor_stops_teleport_and_still_pays_power() {
    let rows = vec!["........................."; 15];
    let mut w = yard(&rows, Point { x: 12, y: 7 }, &[]);
    w.enable_combat().unwrap();
    w.enable_environment(Calendar::default(), 7).unwrap();
    w.enable_bionics(
        &[
            "bio_power_storage_mkII",
            "bio_power_storage_mkII",
            "bio_teleport",
        ],
        400_000,
    )
    .unwrap();
    let kind = catalog().item_kind("dimensional_anchor_on").unwrap();
    w.give_starting_item(kind).unwrap();
    let id = w.instances().find(|i| i.kind == kind).unwrap().id;
    assert!(matches!(
        w.apply(Action::ToggleInstance(id)),
        crt_core::Outcome::Worn(_)
    ));
    let before = (w.player(), w.bionic_power_j());
    w.use_bionic("bio_teleport", None).unwrap();
    assert_eq!(w.player(), before.0);
    assert_eq!(w.bionic_power_j(), before.1 - 250_000);
    let snap = w.snapshot().unwrap();
    let mut restored = yard(&rows, Point { x: 12, y: 7 }, &[]);
    restored.enable_combat().unwrap();
    restored.enable_environment(Calendar::default(), 7).unwrap();
    restored
        .enable_bionics(
            &[
                "bio_power_storage_mkII",
                "bio_power_storage_mkII",
                "bio_teleport",
            ],
            400_000,
        )
        .unwrap();
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.player(), before.0);
    assert_eq!(restored.bionic_power_j(), before.1 - 250_000);
}

/// What: `bio_teleport` can land on a monster and kill it in place. Why: BN
/// telefrags any creature occupying the arrival square. How: wall off every
/// tile in teleport range except one floor holding a zombie, then teleport.
#[test]
fn teleport_telefrags_monster_on_arrival() {
    let mut rows = vec!["#########################"; 15];
    rows[7] = "############.###.########";
    let target = Point { x: 16, y: 7 };
    let mut w = yard_with(
        full_catalog(),
        &rows,
        Point { x: 12, y: 7 },
        &[(target, "mon_zombie")],
    );
    w.enable_combat().unwrap();
    w.enable_bionics(
        &[
            "bio_power_storage_mkII",
            "bio_power_storage_mkII",
            "bio_teleport",
        ],
        400_000,
    )
    .unwrap();
    w.use_bionic("bio_teleport", None).unwrap();
    assert_eq!(w.player(), target);
    assert!(w.monsters().is_empty(), "monster should be telefragged");
}

/// What: a ferrous item pulled by `bio_magnet` stops at and damages a monster
/// in its path. Why: BN applies bash damage per 250 g on collision. How: pull
/// a crowbar through a tough zombie and verify landing square and HP drop.
#[test]
fn magnet_pull_damages_monster_in_the_way() {
    let rows = vec!["........................."; 15];
    let blocker = Point { x: 14, y: 7 };
    let mut w = yard_with(
        full_catalog(),
        &rows,
        Point { x: 12, y: 7 },
        &[(blocker, "mon_zombie_tough")],
    );
    w.enable_combat().unwrap();
    w.enable_bionics(&["bio_power_storage", "bio_magnet"], 50_000)
        .unwrap();
    let steel = full_catalog().item_kind("crowbar").unwrap();
    let steel_pos = Point { x: 17, y: 7 };
    w.place_item(steel_pos, steel, 1).unwrap();
    let steel_id = w
        .instances()
        .find(|i| i.position == Some(steel_pos))
        .unwrap()
        .id;
    let hp_before = w.monsters()[0].hp;
    w.use_bionic("bio_magnet", None).unwrap();
    assert_eq!(w.instance(steel_id).unwrap().position, Some(blocker));
    assert!(
        w.monsters().is_empty() || w.monsters()[0].hp < hp_before,
        "pulled crowbar should hurt the monster in its way"
    );
}

/// What: a switched-on scent mask runs its sixty seconds before it takes
/// power again, also after a save and load. Why: BN pays per charge time, and
/// CRT took the cost every second. How: switch it on in a surgery world, wait
/// a minute, then one second more.
#[test]
fn a_slow_device_pays_once_per_charge_time() {
    let rows = vec!["................."; 15];
    let build = || {
        let mut w = yard(&rows, Point { x: 8, y: 7 }, &[]);
        w.enable_surgery(&["bio_power_storage", "bio_scent_mask"], 50_000, 8)
            .unwrap();
        w
    };
    let mut w = build();
    w.set_bionic("bio_scent_mask", true).unwrap();
    let power = w.bionic_power_j();
    w.advance_time(3_000).unwrap();
    let saved = w.snapshot().unwrap();
    let mut w = build();
    w.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    w.advance_time(3_000).unwrap();
    assert_eq!(w.bionic_power_j(), power);
    w.advance_time(100).unwrap();
    assert_eq!(w.bionic_power_j(), power - 1_000);
    w.advance_time(5_900).unwrap();
    assert_eq!(w.bionic_power_j(), power - 1_000);
}
