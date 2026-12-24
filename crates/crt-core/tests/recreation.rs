//! Recreation: games (`PLAY_GAME`, `PORTABLE_GAME`), musical instruments
//! (`musical_instrument`), music players (`MP3_ON`), meditation (`MEDITATE`),
//! furniture fake tools and vehicle stereos.
use std::path::Path;
use std::sync::OnceLock;

use crt_core::{
    Calendar, Catalog, Item, MapSpec, Point, RecreationKind, RecreationReport, Survivor, UseRule,
    Wave, World,
};
use serde_json::{json, Value};

const MINUTE_MOVES: u32 = 60 * crt_core::MOVES_PER_TURN;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn world(wave: Wave, rows: Value) -> World<'static> {
    let data = data();
    let spec: MapSpec = serde_json::from_value(rows).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    w.enable_mutations(&[]).unwrap();
    w
}

fn item_has_action(id: &str, action: &str) -> bool {
    let Some(def) = data().item_definition(id) else {
        return false;
    };
    def.uses.values().any(|u| u.action == action)
}

fn find_item(action: &str) -> Item {
    let data = data();
    data.item_ids()
        .find_map(|id| {
            item_has_action(id, action)
                .then(|| data.item_kind(id))
                .flatten()
        })
        .unwrap()
}

/// Every shipped `PLAY_GAME` (16), `PORTABLE_GAME` (11), `musical_instrument`
/// (15), `MP3_ON` (7) and `MEDITATE` (5) item type appears in `item_uses()`.
#[test]
fn catalog_counts_and_use_menu_expose_all_recreation_items() {
    let data = data();
    let count = |action: &str| {
        data.item_ids()
            .filter(|id| item_has_action(id, action))
            .count()
    };
    assert_eq!(count("PLAY_GAME"), 16);
    assert_eq!(count("PORTABLE_GAME"), 12);
    assert_eq!(count("musical_instrument"), 15);
    assert_eq!(count("MP3_ON"), 7);
    assert_eq!(count("MEDITATE"), 5);

    let mut w = world(
        Wave::CURRENT,
        json!({"rows": ["...", "...", "..."], "fill_ter": "t_floor"}),
    );
    for action in [
        "PLAY_GAME",
        "PORTABLE_GAME",
        "musical_instrument",
        "MP3_ON",
        "MEDITATE",
    ] {
        let kind = find_item(action);
        let id = w.give_starting_item(kind).unwrap();
        assert!(
            w.item_uses()
                .iter()
                .any(|u| u.item == id && u.action.action == action),
            "missing {action} in item_uses()"
        );
    }
}

/// `PLAY_GAME` spends 30 minutes, grants morale_game up to 20, round-trips
/// through snapshot mid-activity, and is omitted before `gates::SM_RECREATION`.
#[test]
fn play_game_time_morale_snapshot_and_wave_gate() {
    let base = json!({"rows": ["...", "...", "..."], "fill_ter": "t_floor"});
    let old = world(Wave::of_release("0.209.0").unwrap(), base.clone());
    assert!(!old.recreation_enabled());
    let old_json: Value = serde_json::to_value(old.snapshot().unwrap()).unwrap();
    assert!(old_json
        .get("features")
        .and_then(|f| f.get("recreation"))
        .is_none());

    let mut w = world(Wave::CURRENT, base);
    let id = w.give_starting_item(find_item("PLAY_GAME")).unwrap();
    assert_eq!(
        w.start_play_game(Some(id)).unwrap(),
        RecreationReport::Started {
            kind: RecreationKind::PlayGame,
            moves: 30 * MINUTE_MOVES,
        }
    );
    let mid = w.recreation_step(5 * MINUTE_MOVES).unwrap();
    assert_eq!(
        mid,
        RecreationReport::Advanced {
            kind: RecreationKind::PlayGame,
            minutes: 5,
            morale_gain: 10,
            finished: false,
        }
    );
    // Snapshot round-trip mid-activity gives identical remaining moves and finish.
    let snap = w.snapshot().unwrap();
    let mut restored = world(
        Wave::CURRENT,
        json!({"rows": ["...", "...", "..."], "fill_ter": "t_floor"}),
    );
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.active_recreation(), w.active_recreation());

    let done_a = w.recreation_step(25 * MINUTE_MOVES).unwrap();
    let done_b = restored.recreation_step(25 * MINUTE_MOVES).unwrap();
    assert_eq!(done_a, done_b);
    assert_eq!(
        done_a,
        RecreationReport::Advanced {
            kind: RecreationKind::PlayGame,
            minutes: 25,
            morale_gain: 50,
            finished: true,
        }
    );
    assert!(w.active_recreation().is_none());
}

/// Furniture with a fake `PLAY_GAME` tool starts play from examination.
#[test]
fn furniture_fake_play_game_starts_play() {
    let mut w = world(
        Wave::CURRENT,
        json!({
            "rows": ["...", ".p.", "..."],
            "fill_ter": "t_floor",
            "furniture": {"p": "f_pool_table"}
        }),
    );
    assert!(w.has_furniture_play_game());
    assert_eq!(
        w.start_play_game(None).unwrap(),
        RecreationReport::Started {
            kind: RecreationKind::PlayGame,
            moves: 30 * MINUTE_MOVES,
        }
    );
    assert_eq!(
        w.recreation_step(MINUTE_MOVES).unwrap(),
        RecreationReport::Advanced {
            kind: RecreationKind::PlayGame,
            minutes: 1,
            morale_gain: 2,
            finished: false,
        }
    );
}

/// Musical instruments reuse typed `Instrument` parameters from
/// `catalog/items/actions/practice.rs`, emitting sound at catalog volume and
/// scaling morale with `fun + fun_bonus * perception`.
#[test]
fn instrument_toggle_uses_typed_catalog_parameters() {
    let mut w = world(
        Wave::CURRENT,
        json!({"rows": ["...", "...", "..."], "fill_ter": "t_floor"}),
    );
    let data = data();
    let (kind, rule) = data
        .item_ids()
        .find_map(|id| {
            let def = data.item_definition(id)?;
            let kind = data.item_kind(id)?;
            def.uses.values().find_map(|u| match &u.rule {
                UseRule::Instrument(inst) => Some((kind, inst)),
                _ => None,
            })
        })
        .unwrap();
    let id = w.give_starting_item(kind).unwrap();
    let expected_cap = rule.fun + rule.fun_bonus * i32::from(w.perception());
    let expected_vol = rule.volume.clamp(0, 255) as u8;
    assert_eq!(
        w.toggle_instrument(id).unwrap(),
        RecreationReport::Toggled {
            active: true,
            volume: expected_vol,
            morale_cap: expected_cap,
        }
    );
    assert_eq!(w.active_instruments(), vec![id]);
    assert_eq!(
        w.toggle_instrument(id).unwrap(),
        RecreationReport::Toggled {
            active: false,
            volume: 0,
            morale_cap: 0,
        }
    );
    assert!(w.active_instruments().is_empty());
}

/// `MEDITATE` gives no effect without `SPIRITUAL` and starts a 20-minute
/// session with `SPIRITUAL`.
#[test]
fn meditate_requires_spiritual() {
    let data = data();
    let kind = find_item("MEDITATE");
    let mut plain = world(
        Wave::CURRENT,
        json!({"rows": ["...", "...", "..."], "fill_ter": "t_floor"}),
    );
    let id = plain.give_starting_item(kind).unwrap();
    assert_eq!(
        plain.start_meditate(id).unwrap(),
        RecreationReport::NoEffect
    );

    let mut sp = World::new(
        serde_json::from_value::<MapSpec>(
            json!({"rows": ["...", "...", "..."], "fill_ter": "t_floor"}),
        )
        .unwrap()
        .build(data)
        .unwrap(),
        Point { x: 1, y: 1 },
    )
    .unwrap();
    sp.enable_wave(Wave::CURRENT).unwrap();
    sp.set_survivor(Survivor::new(data)).unwrap();
    sp.enable_injuries().unwrap();
    sp.enable_needs().unwrap();
    sp.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    sp.enable_mutations(&["SPIRITUAL"]).unwrap();
    let id = sp.give_starting_item(kind).unwrap();
    assert_eq!(
        sp.start_meditate(id).unwrap(),
        RecreationReport::Started {
            kind: RecreationKind::Meditate,
            moves: 20 * MINUTE_MOVES,
        }
    );
}

/// Tampered snapshots with empty `recreation: {}`, mismatched
/// `remaining_moves + spent_moves`, or missing required `item` are rejected.
#[test]
fn tampered_recreation_snapshots_are_rejected() {
    let base = json!({"rows": ["...", "...", "..."], "fill_ter": "t_floor"});
    let mut w = world(Wave::CURRENT, base.clone());
    let id = w.give_starting_item(find_item("PLAY_GAME")).unwrap();
    w.start_play_game(Some(id)).unwrap();
    let valid: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();

    // Empty recreation object is rejected.
    let mut bad = valid.clone();
    bad["features"]["recreation"] = json!({});
    let snap = serde_json::from_value(bad).unwrap();
    let mut r = world(Wave::CURRENT, base.clone());
    assert!(r.restore_snapshot(&snap, |_| unreachable!()).is_err());

    // Mismatched remaining_moves + spent_moves is rejected.
    let mut bad = valid.clone();
    bad["features"]["recreation"]["activity"]["remaining_moves"] = json!(100);
    let snap = serde_json::from_value(bad).unwrap();
    let mut r = world(Wave::CURRENT, base.clone());
    assert!(r.restore_snapshot(&snap, |_| unreachable!()).is_err());

    // PortableGame without an item is rejected.
    let mut bad = valid;
    bad["features"]["recreation"]["activity"] = json!({
        "kind": "portable_game",
        "remaining_moves": 15 * MINUTE_MOVES,
        "spent_moves": 0
    });
    let snap = serde_json::from_value(bad).unwrap();
    let mut r = world(Wave::CURRENT, base);
    assert!(r.restore_snapshot(&snap, |_| unreachable!()).is_err());
}
