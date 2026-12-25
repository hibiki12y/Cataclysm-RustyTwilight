//! Active legacy artifacts, relic recharge schemes, and the artifact analyzer.

use std::path::Path;

use crt_core::{
    work::{Answer, Order, Target, WorkEnd, Worker},
    Calendar, Catalog, FieldKind, MapSpec, Point, Survivor, UseDenial, Wave, World, MOVES_PER_TURN,
};
use serde_json::{json, Value};

const SECOND: u32 = MOVES_PER_TURN;

fn checkout_with(records: &[Value]) -> Catalog {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let mut data = Catalog::load_for_mission(&root).unwrap();
    if !records.is_empty() {
        data.add_artifacts(records).unwrap();
    }
    data
}

fn full_checkout_with(records: &[Value]) -> Catalog {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let mut data = Catalog::load(&root).unwrap();
    if !records.is_empty() {
        data.add_artifacts(records).unwrap();
    }
    data
}

fn minimal_catalog(extra: Value, artifacts: &[Value]) -> Catalog {
    let mut all = vec![
        json!({"type":"terrain","id":"t_flat_roof","name":"roof","symbol":".","move_cost":2}),
        json!({"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"],"roof":"t_flat_roof"}),
        json!({"type":"terrain","id":"t_open_air","name":"open air","symbol":".","move_cost":2,"flags":["TRANSPARENT"]}),
        json!({"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","move_cost":2,"flags":["TRANSPARENT"]}),
        json!({"type":"material","id":"stone","name":"stone","density":2,"bash_resist":1,"cut_resist":1,"chip_resist":1}),
    ];
    all.extend(extra.as_array().unwrap().iter().cloned());
    let mut data = Catalog::from_json(&serde_json::to_string(&all).unwrap()).unwrap();
    if !artifacts.is_empty() {
        data.add_artifacts(artifacts).unwrap();
    }
    data
}

fn floor_world<'a>(data: &'a Catalog, wave: Option<Wave>, rows: &[&str]) -> World<'a> {
    let map: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "terrain": {".": "t_floor"}
    }))
    .unwrap();
    let map = map.build(data).unwrap();
    let mut w = World::new(map, Point { x: 0, y: 0 }).unwrap();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w
}

fn id_of(w: &World<'_>, kind: &str) -> u64 {
    w.instances()
        .find(|it| w.item_id(it.kind) == kind)
        .unwrap()
        .id
}

fn pickup_here(w: &mut World<'_>, kind: &str) -> u64 {
    let item = w.map().catalog().item_kind(kind).unwrap();
    w.give_starting_item(item).unwrap()
}

fn tool_artifact(
    id: &str,
    name: &str,
    activated: &[u64],
    charge_type: u64,
    charge_req: u64,
) -> Value {
    json!({
        "type": "artifact_tool",
        "id": id,
        "name": name,
        "description": "A strange stone.",
        "volume": "250 ml",
        "weight": "500 g",
        "materials": ["stone"],
        "sym": "*",
        "max_charges": 3,
        "def_charges": 2,
        "charges_per_use": 1,
        "charge_type": charge_type,
        "charge_req": charge_req,
        "effects_activated": activated,
        "effects_carried": [6, 18] // SpeedUp, CarryMore
    })
}

fn armor_artifact(id: &str, name: &str) -> Value {
    json!({
        "type": "artifact_armor",
        "id": id,
        "name": name,
        "description": "A strange cloak.",
        "volume": "500 ml",
        "weight": "500 g",
        "materials": ["stone"],
        "sym": "[",
        "covers": ["TORSO"],
        "encumber": 0,
        "coverage": 50,
        "material_thickness": 1,
        "effects_worn": [15, 17] // Glow, ResistElectricity
    })
}

/// Checks: reading `artifacts.gsav` strips the `#` header line, registers both
/// tool and armor legacy artifacts, preserves name, passive effects, and
/// charges across snapshot/restore, and keeps them inert with the gate closed.
/// Why: CRT never generates random artifacts and only uses imported ones.
/// How: write a temp `artifacts.gsav`, load via `Catalog::read_artifact_file`,
/// import into worlds with the gate open and closed, and round-trip a snapshot.
#[test]
fn legacy_artifact_keeps_name_effects_and_charges_across_snapshot() {
    let dir = std::env::temp_dir().join("crt-relic-active-gsav");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let save_path = dir.join("test.sav");
    let records = vec![
        tool_artifact("art_stone", "Singing Stone", &[9], 1, 0),
        armor_artifact("art_cloak", "Glowing Cloak"),
    ];
    let gsav = format!("# version 33\n{}", serde_json::to_string(&records).unwrap());
    std::fs::write(dir.join("artifacts.gsav"), gsav).unwrap();

    let loaded = Catalog::read_artifact_file(&save_path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(loaded, records);

    let data = minimal_catalog(json!([]), &loaded);
    let kind = data.item_kind("art_stone").unwrap();
    assert_eq!(
        data.definition_for_item(kind).unwrap().name,
        "Singing Stone"
    );

    let mut open = floor_world(&data, Some(Wave::CURRENT), &["....."]);
    let base_cap = open.load().capacity_mg;
    let base_speed = open.speed();
    let id = pickup_here(&mut open, "art_stone");
    assert_eq!(open.tool_charges(id), Some(2));
    assert_eq!(open.speed(), base_speed + 20);
    assert_eq!(open.load().capacity_mg, base_cap + 22_500_000);

    let snap = open.snapshot().unwrap();
    let mut resumed = floor_world(&data, Some(Wave::CURRENT), &["....."]);
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    let resumed_id = id_of(&resumed, "art_stone");
    assert_eq!(resumed.tool_charges(resumed_id), Some(2));
    assert_eq!(resumed.speed(), base_speed + 20);
    assert_eq!(resumed.load().capacity_mg, base_cap + 22_500_000);

    let mut closed = floor_world(&data, None, &["....."]);
    let closed_cap = closed.load().capacity_mg;
    let closed_speed = closed.speed();
    let closed_id = pickup_here(&mut closed, "art_stone");
    assert_eq!(closed.speed(), closed_speed);
    assert_eq!(closed.load().capacity_mg, closed_cap);
    assert!(closed.use_item(closed_id, 0).is_err());
}

/// Checks: activating an artifact tool spends charges, triggers Heal and Pain
/// effects, prompts for a target square on Acidball and lays acid there, and
/// refuses activation when out of charges.
/// Why: verifies `iuse::artifact` activation paths and charge gating.
/// How: import stone (Heal) and vial (Acidball), use both, spend all charges,
/// and check the denial.
#[test]
fn active_artifact_spends_charges_and_triggers_effects() {
    let records = vec![
        tool_artifact("art_heal", "Healing Stone", &[9], 0, 0),
        tool_artifact("art_acid", "Acid Orb", &[7], 0, 0),
    ];
    let data = minimal_catalog(json!([]), &records);
    let mut w = floor_world(&data, Some(Wave::CURRENT), &[".....", ".....", "....."]);
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_environment(Calendar::default(), 42).unwrap();
    w.enable_injuries().unwrap();

    let heal = pickup_here(&mut w, "art_heal");
    let acid = pickup_here(&mut w, "art_acid");
    assert!(!w.artifact_needs_square(heal));
    w.use_item(heal, 0).unwrap();
    assert_eq!(w.tool_charges(heal), Some(1));
    assert!(!w.dose_notes().is_empty());
    w.use_item(heal, 0).unwrap();
    assert_eq!(w.tool_charges(heal), Some(0));
    let listed = w
        .item_uses()
        .into_iter()
        .find(|u| u.item == heal)
        .expect("artifact still listed");
    assert_eq!(listed.denial, Some(UseDenial::NeedsCharges(1)));
    assert!(w.use_item(heal, 0).is_err());

    assert!(w.artifact_needs_square(acid));
    let target = Point { x: 3, y: 1 };
    w.use_artifact_at(acid, target).unwrap();
    assert_eq!(w.tool_charges(acid), Some(1));
    assert!(w.field_at(target, FieldKind::Acid) > 0);

    // Closed gate must refuse `use_artifact_at` as well as `use_item`.
    let mut closed = floor_world(&data, None, &[".....", ".....", "....."]);
    closed.enable_senses(Calendar::default()).unwrap();
    closed.enable_environment(Calendar::default(), 42).unwrap();
    let closed_acid = pickup_here(&mut closed, "art_acid");
    assert!(closed.use_artifact_at(closed_acid, target).is_err());
    assert_eq!(closed.tool_charges(closed_acid), Some(2));
}

/// Checks: BN `recharge_scheme` uses `int_min`/`int_max` and recharges `time`,
/// `pain`, `hp`, `fatigue`, `field`, and `req: "equipped"` relics only when
/// their conditions are met, preserving `relic_turn` across snapshot/restore
/// while staying inert with the gate closed.
/// Why: verifies `relic_funcs::process_recharge_entry` parity with `src/relic.cpp`.
/// How: define custom tools with each recharge scheme, advance time past their
/// interval, assert pain/hp/fatigue/charge changes only when conditions hold,
/// and reload mid-state.
#[test]
fn recharge_schemes_only_recharge_when_conditions_match() {
    let data = minimal_catalog(
        json!([
            {"type":"TOOL","id":"t_time","name":"time charm","symbol":"*","max_charges":10,"initial_charges":0,
                "relic_data":{"recharge_scheme":[{"type":"time","req":"none","interval":"60 s","rate":2,"message":"recharged"}]}},
            {"type":"TOOL_ARMOR","id":"t_equip","name":"held charm","symbol":"*","weight":"100 g","volume":"100 ml","covers":["torso"],"coverage":50,"material":["stone"],"material_thickness":1,"flags":["RAD_PROOF"],"max_charges":10,"initial_charges":0,
                "relic_data":{"recharge_scheme":[{"type":"time","req":"equipped","interval":"60 s","rate":1}]}},
            {"type":"TOOL","id":"t_pain","name":"pain charm","symbol":"*","max_charges":10,"initial_charges":0,
                "relic_data":{"recharge_scheme":[{"type":"pain","req":"none","interval":"60 s","rate":1,"int_min":2,"int_max":2}]}},
            {"type":"TOOL","id":"t_hp","name":"blood charm","symbol":"*","max_charges":10,"initial_charges":0,
                "relic_data":{"recharge_scheme":[{"type":"hp","req":"none","interval":"60 s","rate":1,"int_min":1,"int_max":1}]}},
            {"type":"TOOL","id":"t_fatigue","name":"sleep charm","symbol":"*","max_charges":10,"initial_charges":0,
                "relic_data":{"recharge_scheme":[{"type":"fatigue","req":"none","interval":"60 s","rate":1,"int_min":5,"int_max":5}]}},
            {"type":"TOOL","id":"t_field","name":"smoke eater","symbol":"*","max_charges":10,"initial_charges":0,
                "relic_data":{"recharge_scheme":[{"type":"field","req":"none","interval":"60 s","rate":3,"field":"fd_smoke","int_min":1,"int_max":3}]}}
        ]),
        &[],
    );
    fn enable_tick(w: &mut World<'_>) {
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_environment(Calendar::default(), 42).unwrap();
        w.enable_radiation(0).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
    }

    let mut w = floor_world(&data, Some(Wave::CURRENT), &[".....", "....."]);
    enable_tick(&mut w);

    let time_id = pickup_here(&mut w, "t_time");
    let equip_id = pickup_here(&mut w, "t_equip");
    let pain_id = pickup_here(&mut w, "t_pain");
    let hp_id = pickup_here(&mut w, "t_hp");
    let fatigue_id = pickup_here(&mut w, "t_fatigue");
    let field_id = pickup_here(&mut w, "t_field");
    let start_hp = w.hp();
    let start_fatigue = w.needs().unwrap().fatigue;

    // Before the interval elapses, nothing recharges.
    w.advance_time(59 * SECOND).unwrap();
    assert_eq!(w.tool_charges(time_id), Some(0));
    assert_eq!(w.tool_charges(equip_id), Some(0));
    assert_eq!(w.tool_charges(pain_id), Some(0));
    assert_eq!(w.tool_charges(hp_id), Some(0));
    assert_eq!(w.tool_charges(fatigue_id), Some(0));
    assert_eq!(w.tool_charges(field_id), Some(0));

    // At 60s without smoke or equipping t_equip, only unconditioned ones charge.
    w.advance_time(SECOND).unwrap();
    assert_eq!(w.tool_charges(time_id), Some(2));
    assert_eq!(w.tool_charges(equip_id), Some(0));
    assert_eq!(w.tool_charges(pain_id), Some(1));
    // +2 from t_pain and +1 from t_hp dealing 1 HP damage.
    assert_eq!(w.injuries().unwrap().pain(), 3);
    assert_eq!(w.tool_charges(hp_id), Some(1));
    assert!(w.hp() < start_hp, "hp recharge must deal damage");
    assert_eq!(w.tool_charges(fatigue_id), Some(1));
    assert!(
        w.needs().unwrap().fatigue >= start_fatigue + 5,
        "fatigue recharge must add fatigue"
    );
    assert_eq!(w.tool_charges(field_id), Some(0));

    // Round-trip mid-state: relic_turn survives snapshot/restore.
    let snap = w.snapshot().unwrap();
    let mut resumed = floor_world(&data, Some(Wave::CURRENT), &[".....", "....."]);
    enable_tick(&mut resumed);
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    let pain_after_restore = resumed.injuries().unwrap().pain();
    let eq_item = resumed.instance(equip_id).unwrap();
    let outcome = resumed.apply(crt_core::Action::ToggleInstance(equip_id));
    assert!(
        matches!(outcome, crt_core::Outcome::Worn(_)),
        "outcome={outcome:?} equipped={} armor={:?}",
        eq_item.equipped,
        resumed.armor_stats(eq_item.kind)
    );
    let rem = (120 * SECOND).saturating_sub(resumed.elapsed_moves() as u32);
    assert!(rem >= SECOND, "wearing t_equip passed the 120s mark");
    if rem > SECOND {
        resumed.advance_time(rem - SECOND).unwrap();
    }
    let pain_before_smoke = resumed.injuries().unwrap().pain();
    let adjacent = Point { x: 1, y: 0 };
    resumed.add_field(adjacent, FieldKind::Smoke, 2).unwrap();
    resumed.advance_time(SECOND).unwrap();
    assert_eq!(resumed.tool_charges(time_id), Some(4));
    assert_eq!(resumed.tool_charges(equip_id), Some(1));
    assert_eq!(resumed.tool_charges(pain_id), Some(2));
    assert_eq!(resumed.tool_charges(hp_id), Some(2));
    assert_eq!(resumed.tool_charges(fatigue_id), Some(2));
    assert_eq!(resumed.tool_charges(field_id), Some(3));
    assert_eq!(resumed.field_at(adjacent, FieldKind::Smoke), 0);
    assert_eq!(
        resumed.injuries().unwrap().pain(),
        6,
        "after_restore={pain_after_restore} before_smoke={pain_before_smoke}"
    );

    // Closed gate: no recharge occurs even when suffering runs.
    let mut closed = floor_world(&data, None, &[".....", "....."]);
    enable_tick(&mut closed);
    let cid = pickup_here(&mut closed, "t_time");
    closed.advance_time(120 * SECOND).unwrap();
    assert_eq!(closed.tool_charges(cid), Some(0));
}

/// Checks: legacy artifact `ChargeType::Time` and `ChargeType::Solar` only
/// recharge under their respective clock and sunlight rules.
/// Why: verifies `game::process_artifact` recharging for imported artifacts.
/// How: advance one hour indoors (time gains 1, solar gains 0), then outdoors
/// in daylight (solar gains 1 at each 10-minute mark).
#[test]
fn legacy_artifact_solar_and_time_recharge() {
    let records = vec![
        tool_artifact("art_time", "Clock Stone", &[9], 1, 0),
        tool_artifact("art_solar", "Sun Stone", &[9], 2, 0),
    ];
    let data = minimal_catalog(json!([]), &records);
    let mut w = floor_world(&data, Some(Wave::CURRENT), &["....."]);
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_environment(Calendar::default(), 42).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    let time_id = pickup_here(&mut w, "art_time");
    let solar_id = pickup_here(&mut w, "art_solar");

    // Advance one hour indoors: time gains 1; indoors solar gains nothing.
    w.advance_time(3600 * SECOND).unwrap();
    assert_eq!(w.tool_charges(time_id), Some(3));
    assert_eq!(w.tool_charges(solar_id), Some(2));

    let map: MapSpec = serde_json::from_value(json!({
        "rows": ["....."],
        "fill_ter": "t_dirt",
        "terrain": {".": "t_dirt"}
    }))
    .unwrap();
    let mut outdoor = World::new(map.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    outdoor.seed_combat(42);
    outdoor.set_survivor(Survivor::new(&data)).unwrap();
    outdoor.enable_wave(Wave::CURRENT).unwrap();
    outdoor.enable_senses(Calendar::default()).unwrap();
    outdoor.enable_environment(Calendar::default(), 42).unwrap();
    outdoor.enable_injuries().unwrap();
    outdoor.enable_combat().unwrap();
    outdoor.enable_needs().unwrap();
    outdoor.enable_disease_progression().unwrap();
    outdoor.enable_parasites().unwrap();
    let out_solar = pickup_here(&mut outdoor, "art_solar");
    // Calendar default starts at 08:00 (daytime outdoors).
    outdoor.advance_time(600 * SECOND).unwrap();
    assert_eq!(outdoor.tool_charges(out_solar), Some(3));
}

/// Checks: examining `f_artifact_analyzer_console` analyzes a carried legacy
/// artifact, refuses when carrying none, and stays closed with the gate off.
/// Why: matches `data/json/lua/iuse/artifact_analyzer.lua` via `use_furn_fake_item`.
/// How: load checkout data with an imported artifact, build a map containing
/// `f_artifact_analyzer_console`, and run `start_work("artifact_analyzer", ...)`.
#[test]
fn artifact_analyzer_reports_carried_artifact_and_refuses_empty() {
    let records = vec![tool_artifact("art_scan", "Whispering Lens", &[9, 20], 1, 1)];
    let data = checkout_with(&records);
    let map: MapSpec = serde_json::from_value(json!({
        "rows": [".A.", "...", "..."],
        "fill_ter": "t_floor",
        "terrain": {".": "t_floor", "A": "t_floor"},
        "furniture": {"A": "f_artifact_analyzer_console"}
    }))
    .unwrap();
    let console = Point { x: 1, y: 0 };

    let mut empty = World::new(map.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    empty.set_survivor(Survivor::new(&data)).unwrap();
    empty.enable_wave(Wave::CURRENT).unwrap();
    let empty_order = Order {
        worker: Worker::Survivor,
        target: Target::Square(console),
        pick: String::new(),
        tool: None,
        answer: Answer::None,
    };
    assert!(empty
        .start_work("artifact_analyzer", empty_order, 0)
        .is_err());

    let mut w = World::new(map.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.set_survivor(Survivor::new(&data)).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    let kind = data.item_kind("art_scan").unwrap();
    let id = w.give_starting_item(kind).unwrap();

    let report = w.artifact_report(id).expect("report");
    let en: Vec<&str> = report.iter().map(|line| line.en.as_str()).collect();
    assert!(en.iter().any(|l| l.contains("Whispering Lens")));
    assert!(en.iter().any(|l| l.contains("Heals minor damage")));
    assert!(en.iter().any(|l| l.contains("Increases pain")));
    assert!(en.iter().any(|l| l.contains("Recharges over time")));
    assert!(en.iter().any(|l| l.contains("Must be equipped")));

    let order = Order {
        worker: Worker::Survivor,
        target: Target::Square(console),
        pick: id.to_string(),
        tool: None,
        answer: Answer::None,
    };
    let done = w.start_work("artifact_analyzer", order, 1).unwrap();
    assert_eq!(done.end, WorkEnd::Finished);
    assert_eq!(done.said.len(), report.len());

    let mut closed = World::new(map.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    closed.set_survivor(Survivor::new(&data)).unwrap();
    let cid = closed.give_starting_item(kind).unwrap();
    assert!(closed.artifact_report(cid).is_none());
}

/// Checks: activating an artifact with `Active::Growth` succeeds without
/// combat enabled and does not panic on missing combat RNG.
/// Why: `grow_plants` must use the activation RNG stream rather than
/// `combat_state().rolls`.
/// How: import a `Growth` artifact into a `t_dirt` world without calling
/// `enable_combat()` and activate it.
#[test]
fn active_growth_works_without_combat_enabled() {
    let records = vec![tool_artifact("art_grow", "Seed Stone", &[15], 0, 0)];
    let data = minimal_catalog(json!([]), &records);
    let map: MapSpec = serde_json::from_value(json!({
        "rows": [".....", ".....", "....."],
        "fill_ter": "t_dirt",
        "terrain": {".": "t_dirt"}
    }))
    .unwrap();
    let mut w = World::new(map.build(&data).unwrap(), Point { x: 2, y: 1 }).unwrap();
    w.set_survivor(Survivor::new(&data)).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    let id = pickup_here(&mut w, "art_grow");
    w.use_item(id, 0).unwrap();
    assert_eq!(w.tool_charges(id), Some(1));
}

/// Checks: `BnSave::validate` accepts imported `artifacts` on current wave and
/// rejects non-empty `artifacts` when `ITEMS_RELIC_ACTIVE` is closed.
/// Why: ensures tampered pre-wave checkpoints cannot carry artifact records.
/// How: parse a minimal v30 BN save with an artifact loaded in the catalog,
/// confirm `validate()` passes, then rewrite `wave` to `0.209.0` and assert
/// `validate()` fails.
#[test]
fn bn_save_rejects_artifacts_when_gate_closed() {
    let records = vec![tool_artifact("art_val", "Valve Stone", &[9], 1, 0)];
    let data = checkout_with(&records);
    let raw = json!({
        "turn": 43_200,
        "player": {
            "name": "Tester", "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
            "stamina": 8000, "body": {}
        }
    });
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), &data).unwrap();
    assert_eq!(save.artifacts().len(), 1);
    save.validate().unwrap();

    let mut value = serde_json::to_value(&save).unwrap();
    value["wave"] = serde_json::to_value(Wave::of_release("0.209.0").unwrap()).unwrap();
    let closed: crt_core::BnSave = serde_json::from_value(value).unwrap();
    assert!(closed.validate().is_err());
}

/// Checks: `Active::Bugs` and `Active::Shadows` record their spawned creatures
/// in `Lifecycle::births` so snapshot/restore succeeds cleanly.
/// Why: `spawn_native_monster` previously bypassed birth records and caused
/// `"unknown monster slot"` errors on reload.
/// How: activate `Shadows` (31) and `Bugs` (12) artifacts in a lifecycle-enabled
/// open-floor world, verify creatures spawned, and round-trip through snapshot.
#[test]
fn artifact_summons_and_shadows_record_births_and_round_trip() {
    let records = vec![
        tool_artifact("art_shadows", "Shadow Stone", &[31], 0, 0),
        tool_artifact("art_bugs", "Swarm Stone", &[12], 0, 0),
    ];
    let data = checkout_with(&records);
    let rows = vec!["............."; 13];
    let map_spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "terrain": {".": "t_floor"}
    }))
    .unwrap();
    let make = || {
        let mut w = World::new(map_spec.build(&data).unwrap(), Point { x: 6, y: 6 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.seed_combat(42);
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_lifecycle(42).unwrap();
        w
    };
    let mut w = make();
    let shadows = pickup_here(&mut w, "art_shadows");
    w.use_item(shadows, 0).unwrap();
    assert!(
        w.monsters().iter().any(|m| m.kind.id() == "mon_shadow"),
        "expected spawned shadow"
    );
    for _ in 0..8 {
        if w.monsters()
            .iter()
            .any(|m| matches!(m.kind.id(), "mon_fly" | "mon_bee" | "mon_wasp") && m.bn_friendly())
        {
            break;
        }
        let bugs = pickup_here(&mut w, "art_bugs");
        w.use_item(bugs, 0).unwrap();
    }
    assert!(
        w.monsters().iter().any(|m| {
            matches!(m.kind.id(), "mon_fly" | "mon_bee" | "mon_wasp") && m.bn_friendly()
        }),
        "expected at least one friendly artifact bug"
    );
    let snap = w.snapshot().unwrap();
    let mut resumed = make();
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(resumed.monsters().len(), w.monsters().len());
}

/// Checks: `Active::Confused` respects `advanced_tactics_enabled()`, and
/// `Active::Entrance` skips electronic monsters while charming a wild zombie
/// with a bounded deadline that survives snapshot/restore.
/// Why: `Confused` previously failed restore when advanced tactics were off,
/// and `befriend()` wrote `u64::MAX`, which `validate_friendship` rejected.
/// How: place a wild zombie and an eyebot, activate `Confused` (10) without
/// advanced tactics and reload, then activate `Entrance` (11) and reload.
#[test]
fn artifact_confused_and_entrance_respect_gates_and_round_trip() {
    let records = vec![
        tool_artifact("art_confused", "Daze Stone", &[10], 0, 0),
        tool_artifact("art_entrance", "Charm Stone", &[11], 0, 0),
    ];
    let data = full_checkout_with(&records);
    let rows = vec!["........."; 9];
    let map_spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "terrain": {".": "t_floor"}
    }))
    .unwrap();
    let make = || {
        let mut w = World::new(map_spec.build(&data).unwrap(), Point { x: 4, y: 4 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.seed_combat(42);
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_lifecycle(42).unwrap();
        w.spawn_enemy(Point { x: 5, y: 4 }, crt_core::ZombieKind::Basic)
            .unwrap();
        w.spawn_monster(Point { x: 3, y: 4 }, "mon_eyebot").unwrap();
        w
    };
    let mut w = make();

    let confused = pickup_here(&mut w, "art_confused");
    w.use_item(confused, 0).unwrap();
    let snap = w.snapshot().unwrap();
    let mut resumed = make();
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();

    // Try up to 4 Entrance stones so the HP roll deterministically charms the zombie.
    let mut charmed = false;
    for _ in 0..4 {
        let entrance = pickup_here(&mut w, "art_entrance");
        w.use_item(entrance, 0).unwrap();
        if w.monsters()
            .iter()
            .find(|m| m.kind.id() == "mon_zombie")
            .is_some_and(|m| {
                w.temporary_friendship_moves(m)
                    .is_some_and(|t| t <= 24 * 3600 * u64::from(MOVES_PER_TURN))
            })
        {
            charmed = true;
            break;
        }
    }
    assert!(charmed, "expected wild zombie to be entranced");
    assert!(
        w.monsters()
            .iter()
            .find(|m| m.kind.id() == "mon_eyebot")
            .is_some_and(|m| w.temporary_friendship_moves(m).is_none()),
        "electronic robot must not be entranced"
    );
    let snap = w.snapshot().unwrap();
    let mut resumed = make();
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert!(resumed
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_zombie")
        .is_some_and(|m| {
            resumed
                .temporary_friendship_moves(m)
                .is_some_and(|t| t <= 24 * 3600 * u64::from(MOVES_PER_TURN))
        }));
}

/// Checks: `field_teleport` (`Active::Teleport`) unboards a boarded vehicle and
/// releases an active vehicle grab before relocating the survivor, so saving
/// and restoring succeeds cleanly.
/// Why: leaving `boarded` or `vehicle_grab` set across a teleport previously
/// broke `vehicles/save.rs` validation with `"invalid vehicle driver"`.
/// How: test both a boarded `car` and a grabbed `shopping_cart`, activate
/// `Teleport` (13), confirm the survivor moved and vehicle links cleared, and
/// round-trip through snapshot/restore.
#[test]
fn artifact_teleport_unboards_vehicle_and_releases_grab_before_save() {
    let records = vec![tool_artifact("art_tp", "Blink Stone", &[13], 0, 0)];
    let data = checkout_with(&records);
    let rows = vec!["........................."; 25];
    let map_spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "terrain": {".": "t_floor"}
    }))
    .unwrap();
    let start = Point { x: 12, y: 12 };
    let make = || {
        let mut w = World::new(map_spec.build(&data).unwrap(), start).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.seed_combat(42);
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
            .unwrap();
        w.enable_lifecycle(42).unwrap();
        w
    };

    // Case 1: boarded vehicle.
    let mut w = make();
    let tp = pickup_here(&mut w, "art_tp");
    let car = w
        .spawn_vehicle(
            "bicycle",
            Point { x: 13, y: 13 },
            crt_core::Direction::East,
            0,
        )
        .unwrap();
    w.vehicle_action(car, crt_core::vehicles::VehicleAction::Board)
        .unwrap();
    assert!(w.boarded_vehicle().is_some());
    let before = w.player();
    w.use_item(tp, 0).unwrap();
    assert_ne!(w.player(), before, "teleport should move survivor");
    assert!(w.boarded_vehicle().is_none());
    let snap = w.snapshot().unwrap();
    let mut resumed = make();
    resumed
        .spawn_vehicle(
            "bicycle",
            Point { x: 13, y: 13 },
            crt_core::Direction::East,
            0,
        )
        .unwrap();
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(resumed.player(), w.player());
    assert!(resumed.boarded_vehicle().is_none());

    // Case 2: grabbed shopping cart.
    let mut w = make();
    let tp = pickup_here(&mut w, "art_tp");
    let cart = w
        .spawn_vehicle(
            "shopping_cart",
            Point { x: 13, y: 12 },
            crt_core::Direction::East,
            0,
        )
        .unwrap();
    w.grab_vehicle(cart, 0).unwrap();
    assert!(w.vehicle_grab().is_some());
    let before = w.player();
    w.use_item(tp, 0).unwrap();
    assert_ne!(w.player(), before, "teleport should move survivor");
    assert!(w.vehicle_grab().is_none());
    let snap = w.snapshot().unwrap();
    let mut resumed = make();
    resumed
        .spawn_vehicle(
            "shopping_cart",
            Point { x: 13, y: 12 },
            crt_core::Direction::East,
            0,
        )
        .unwrap();
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(resumed.player(), w.player());
    assert!(resumed.vehicle_grab().is_none());
}
