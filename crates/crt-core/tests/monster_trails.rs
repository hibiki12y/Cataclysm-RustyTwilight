//! Monster movement trails (`ACIDTRAIL`, `SHORTACIDTRAIL`, `SLUDGETRAIL`,
//! `DRIPS_NAPALM`, `DRIPS_GASOLINE`) and periodic `emit_fields` behind
//! `gates::COMBAT_MONSTER_TRAILS`.
use crt_core::{Calendar, Catalog, FieldKind, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

const HOME: Point = Point { x: 10, y: 10 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn world(wave: Wave, seed: u64) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".".repeat(21); 21],
        "fill_ter": "t_pavement",
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HOME).unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    w.seed_combat(seed);
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(noon, seed).unwrap();
    w.enable_senses(noon).unwrap();
    w
}

/// What: a monster with `ACIDTRAIL` or `SLUDGETRAIL` leaves matching fields on
/// its path when stepping, and leaves none before `COMBAT_MONSTER_TRAILS`.
/// Why: verifies trail hooks in `on_monster_trap` and wave gating.
/// How: spawn `mon_slug_giant` (`ACIDTRAIL`) and `mon_sludge_crawler`
/// (`SLUDGETRAIL`) east of the survivor and advance time until they move.
#[test]
fn moving_monsters_leave_acid_and_sludge_trails_only_when_enabled() {
    let start = Point { x: 15, y: 10 };

    // ACIDTRAIL: mon_slug_giant drops Acid intensity 3 on every step.
    let mut acid = world(Wave::CURRENT, 1);
    acid.spawn_monster(start, "mon_slug_giant").unwrap();
    acid.advance_time(500).unwrap();
    let pos = acid.monsters()[0].position;
    assert_ne!(pos, start, "slug should have moved toward survivor");
    assert_eq!(acid.field_at(pos, FieldKind::Acid), 3);

    // SLUDGETRAIL: mon_sludge_crawler drops Sludge 3 at center and 2 cardinally.
    let mut sludge = world(Wave::CURRENT, 2);
    sludge.spawn_monster(start, "mon_sludge_crawler").unwrap();
    sludge.advance_time(500).unwrap();
    let pos = sludge.monsters()[0].position;
    assert_ne!(pos, start, "crawler should have moved toward survivor");
    assert_eq!(sludge.field_at(pos, FieldKind::Sludge), 3);
    assert!(
        sludge.field_at(
            Point {
                x: pos.x + 1,
                y: pos.y
            },
            FieldKind::Sludge
        ) >= 2
    );

    // Older wave (0.209.0): no trails left on movement.
    let mut old = world(Wave::of_release("0.209.0").unwrap(), 1);
    old.spawn_monster(start, "mon_slug_giant").unwrap();
    old.advance_time(500).unwrap();
    let pos = old.monsters()[0].position;
    assert_eq!(old.field_at(pos, FieldKind::Acid), 0);
}

/// What: a monster with `emit_fields` emits fields on its declared period,
/// waiting in one interval equals waiting in split intervals, and the emission
/// clock survives snapshot save/reload.
/// Why: verifies `advance_emissions`, determinism, and `validate_emits`.
/// How: spawn `mon_signal_maw` (`emit_physical_static`, delay 4 s) and compare
/// a single 10-second wait against ten 1-second waits and a mid-wait reload.
#[test]
fn emit_fields_matches_single_vs_split_waits_and_reloads() {
    let mut base = world(Wave::CURRENT, 7);
    let at = Point { x: 16, y: 10 };
    base.spawn_monster(at, "mon_signal_maw").unwrap();
    let mut one = base.clone();
    let mut split = base.clone();

    one.advance_time(1_000).unwrap();
    for step in 0..10 {
        split.advance_time(100).unwrap();
        if step == 4 {
            let snap = split.snapshot().unwrap();
            let mut reloaded = base.clone();
            reloaded
                .restore_snapshot(&snap, |_| unreachable!())
                .unwrap();
            split = reloaded;
        }
    }
    let a = serde_json::to_value(one.snapshot().unwrap()).unwrap();
    let b = serde_json::to_value(split.snapshot().unwrap()).unwrap();
    assert_eq!(a["zones"], b["zones"], "zones differ");
    assert_eq!(
        a["environment"]["fields"], b["environment"]["fields"],
        "fields differ"
    );

    // Older wave (0.209.0) emits nothing and saves no emission clock.
    let mut old = world(Wave::of_release("0.209.0").unwrap(), 7);
    old.spawn_monster(at, "mon_signal_maw").unwrap();
    old.advance_time(500).unwrap();
    let snap = serde_json::to_value(old.snapshot().unwrap()).unwrap();
    assert!(!snap.to_string().contains("\"emits\""));
}

/// What: `DRIPS_NAPALM` drops `napalm`, decrements `pressurized_tank`, removes
/// the key when drained to 0, and round-trips through snapshot restore both
/// mid-tank and when empty. `DRIPS_GASOLINE` and `SHORTACIDTRAIL` leave their
/// respective drops/fields when rolling 0, and all three stay off in `0.209.0`.
/// Why: verifies `validate_robot_ammo` permits napalm dripping without leaving
/// zero-valued keys in `timers.robot_ammo`.
/// How: step real BN creatures (`mon_zombie_flamer`, `mon_gas_zombie`,
/// `mon_ant_acid_soldier`) across multiple turns.
#[test]
fn dripping_and_short_acid_trails_round_trip_snapshots() {
    let start = Point { x: 18, y: 10 };

    // DRIPS_NAPALM mid-tank: mon_zombie_flamer (1000 pressurized_tank) drips
    // napalm and saves/restores cleanly.
    let mut napalm_base = world(Wave::CURRENT, 1);
    napalm_base
        .spawn_monster(start, "mon_zombie_flamer")
        .unwrap();
    let mut saw_napalm_drip = false;
    for seed in 1..40u64 {
        let mut base = world(Wave::CURRENT, seed);
        base.spawn_monster(start, "mon_zombie_flamer").unwrap();
        let mut w = base.clone();
        w.advance_time(1_200).unwrap();
        let snap = w.snapshot().unwrap();
        let mut reloaded = base.clone();
        reloaded
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        let has_napalm = w
            .instances()
            .any(|it| w.item_id(it.kind) == "napalm" && it.position.is_some());
        if has_napalm {
            saw_napalm_drip = true;
            let text = serde_json::to_string(&snap).unwrap();
            assert!(text.contains("pressurized_tank"), "{text}");
            break;
        }
    }
    assert!(saw_napalm_drip, "mon_zombie_flamer never dripped napalm");

    // DRIPS_NAPALM draining the last 50: key is removed (never 0) and restores.
    let mut drain_base = world(Wave::CURRENT, 3);
    drain_base
        .spawn_monster(start, "mon_zombie_flamer")
        .unwrap();
    let mut found_empty = false;
    for seed in 1..40u64 {
        let mut base = world(Wave::CURRENT, seed);
        base.spawn_monster(start, "mon_zombie_flamer").unwrap();
        // Prime tank to 50 via snapshot edit so the very first drip empties it.
        let mut raw = serde_json::to_value(base.snapshot().unwrap()).unwrap();
        raw["zones"][0]["monsters"][0]["timers"] = json!({
            "ready": {},
            "holding_until": 0,
            "robot_ammo": { "pressurized_tank": 50 },
        });
        let primed = serde_json::from_value(raw).unwrap();
        let mut w = base.clone();
        w.restore_snapshot(&primed, |_| unreachable!()).unwrap();
        w.advance_time(1_200).unwrap();
        let snap = w.snapshot().unwrap();
        let mut reloaded = base.clone();
        reloaded
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        if w.instances()
            .any(|it| w.item_id(it.kind) == "napalm" && it.position.is_some())
        {
            let raw_after = serde_json::to_value(&snap).unwrap();
            let ammo = &raw_after["zones"][0]["monsters"][0]["timers"]["robot_ammo"];
            assert!(
                ammo.get("pressurized_tank").is_none(),
                "zero key leaked into robot_ammo: {ammo}"
            );
            found_empty = true;
            break;
        }
    }
    assert!(
        found_empty,
        "mon_zombie_flamer never drained last 50 napalm"
    );

    // DRIPS_GASOLINE: mon_gas_zombie drops gasoline on some step.
    let mut saw_gas = false;
    for seed in 1..40u64 {
        let mut w = world(Wave::CURRENT, seed);
        w.spawn_monster(Point { x: 14, y: 10 }, "mon_gas_zombie")
            .unwrap();
        w.advance_time(1_600).unwrap();
        if w.instances()
            .any(|it| w.item_id(it.kind) == "gasoline" && it.position.is_some())
        {
            saw_gas = true;
            break;
        }
    }
    assert!(saw_gas, "mon_gas_zombie never dripped gasoline");

    // SHORTACIDTRAIL: mon_ant_acid_soldier drops acid on some step.
    let mut saw_acid = false;
    for seed in 1..40u64 {
        let mut w = world(Wave::CURRENT, seed);
        w.spawn_monster(Point { x: 16, y: 10 }, "mon_ant_acid_soldier")
            .unwrap();
        w.advance_time(800).unwrap();
        let any_acid = (0..21u16)
            .any(|y| (0..21u16).any(|x| w.field_at(Point { x, y }, FieldKind::Acid) == 3));
        if any_acid {
            saw_acid = true;
            break;
        }
    }
    assert!(saw_acid, "mon_ant_acid_soldier never dropped acid");

    // Older wave (0.209.0): no napalm, gasoline, or short acid trails.
    let mut old = world(Wave::of_release("0.209.0").unwrap(), 1);
    old.spawn_monster(start, "mon_zombie_flamer").unwrap();
    old.spawn_monster(Point { x: 14, y: 10 }, "mon_gas_zombie")
        .unwrap();
    old.spawn_monster(Point { x: 16, y: 10 }, "mon_ant_acid_soldier")
        .unwrap();
    old.advance_time(1_000).unwrap();
    assert!(!old
        .instances()
        .any(|it| matches!(old.item_id(it.kind), "napalm" | "gasoline")));
    assert!(!(0..21u16)
        .any(|y| { (0..21u16).any(|x| old.field_at(Point { x, y }, FieldKind::Acid) > 0) }));
}
