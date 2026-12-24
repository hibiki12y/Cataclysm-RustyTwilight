//! Exercise equipment (`train_skill` items and `use_furn_fake_item` furniture)
//! and optional skill rust (`SKILL_RUST`, default off).

use crt_core::{
    character::{rust_rate, CharacterProfile, SkillRust},
    work::{Answer, Order, Target, WorkEnd, Worker},
    Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const HERE: Point = Point { x: 2, y: 2 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

fn bare() -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec!["......"; 6],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.set_manual_pickup(true);
    w
}

fn start(wave: Wave, melee: u8) -> World<'static> {
    let mut w = bare();
    w.enable_wave(wave).unwrap();
    let mut survivor = Survivor::new(data());
    survivor.melee = melee;
    w.set_survivor(survivor).unwrap();
    w.enable_needs().unwrap();
    let profile = CharacterProfile::valley(survivor, 0);
    w.enable_training(&profile).unwrap();
    w
}

fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn reload(w: &World, mut into: World<'static>) -> World<'static> {
    let saved = serde_json::from_value(save(w)).unwrap();
    into.restore_snapshot(&saved, |_| Ok(bare())).unwrap();
    assert_eq!(save(&into), save(w));
    into
}

/// The room with a bench of furniture that trains melee in half-hour steps.
fn bench() -> World<'static> {
    static CUSTOM: OnceLock<Catalog> = OnceLock::new();
    let custom = CUSTOM.get_or_init(|| {
        Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["FLAT","TRANSPARENT"]},
                {"type":"furniture","id":"f_bench","name":"bench","symbol":"h","move_cost_mod":0,
                 "required_str":5,"examine_action":"use_furn_fake_item","crafting_pseudo_item":"fake_bench"},
                {"type":"TOOL","id":"fake_bench","name":"fake bench","weight":"1 kg","volume":"1 L",
                 "use_action":{"type":"train_skill","training_skill":"melee","training_skill_min_level":0,
                               "training_skill_max_level":3,"training_skill_xp":50,"training_skill_xp_chance":101,
                               "training_skill_fatigue":5,"training_skill_interval":30,"training_msg":"You practise."}}
            ])
            .to_string(),
        )
        .unwrap()
    });
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", ".h...", "....."],
        "fill_ter": "t_floor",
        "furniture": {"h": "f_bench"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(custom).unwrap(), Point { x: 0, y: 1 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    let mut s = Survivor::new(custom);
    s.melee = 0;
    w.set_survivor(s).unwrap();
    w.enable_needs().unwrap();
    w.enable_training(&CharacterProfile::valley(s, 0)).unwrap();
    w
}

fn practise(at: Point, hours: &str) -> Order {
    Order {
        worker: Worker::Survivor,
        target: Target::Square(at),
        pick: String::new(),
        tool: None,
        answer: Answer::Text(hours.into()),
    }
}

/// A practice of two hours teaches and tires each half hour, takes exactly two
/// hours and goes on after a save in the middle.
#[test]
fn practice_at_furniture_takes_its_hours_and_resumes() {
    let at = Point { x: 1, y: 1 };
    let mut w = bench();
    let report = w
        .start_work("furniture_train", practise(at, "2"), 360_000)
        .unwrap();
    assert_eq!(report.end, WorkEnd::Spent);
    let fatigue = w.needs().unwrap().fatigue;
    assert!(fatigue >= 10, "{fatigue}");
    assert!(w.training().unwrap().experience > 0);

    let saved = serde_json::from_value(save(&w)).unwrap();
    let mut restored = bench();
    restored
        .restore_snapshot(&saved, |_| unreachable!())
        .unwrap();
    let report = restored.continue_work(u32::MAX).unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    assert_eq!(report.moves, 360_000);
    assert!(restored.needs().unwrap().fatigue >= fatigue + 10);
}

/// The hours must be a number, the tool must be in reach and nothing more is
/// taught above the level of the tool.
#[test]
fn practice_refuses_before_it_changes_anything() {
    let at = Point { x: 1, y: 1 };
    let mut w = bench();
    for hours in ["", "0", "x"] {
        assert!(w
            .start_work("furniture_train", practise(at, hours), u32::MAX)
            .is_err());
    }
    let far = Point { x: 3, y: 1 };
    assert!(w
        .start_work("furniture_train", practise(far, "1"), u32::MAX)
        .is_err());
    assert_eq!(w.elapsed_moves(), 0);
    let report = w
        .start_work("furniture_train", practise(at, "999"), u32::MAX)
        .unwrap();
    assert!(
        matches!(report.end, WorkEnd::Stopped(_)),
        "{:?}",
        report.end
    );
    assert!(w.current_work().is_none(), "{:?}", report.said);
    assert!(w.skill("melee") == 3 || w.needs().unwrap().fatigue >= 383);
}

/// Acceptance 2 & 3: `SKILL_RUST` defaults to `Off` (omitted from snapshots,
/// rejected on 0.209.0). When enabled (`Vanilla`), skills drop levels and
/// record their peak in `recovery`; recovery earns 2x XP and passes save
/// validation. `Capped` stops at 0 XP without dropping levels.
#[test]
fn skill_rust_defaults_off_and_recovers_with_peak_bonus() {
    // BN rust_rate scaling.
    assert_eq!(rust_rate(SkillRust::Off, 8), 0);
    assert_eq!(rust_rate(SkillRust::Vanilla, 12), 100);
    assert_eq!(rust_rate(SkillRust::Capped, 4), 100);
    assert_eq!(rust_rate(SkillRust::Int, 10), 120);
    assert_eq!(rust_rate(SkillRust::IntCap, 6), 80);

    // Earlier campaign omits `rust_mode` and rejects it.
    let old = Wave::of_release("0.209.0").unwrap();
    let mut ow = start(old, 2);
    assert_eq!(ow.skill_rust_mode(), SkillRust::Off);
    assert!(ow.set_skill_rust(SkillRust::Vanilla).is_err());
    let saved = save(&ow);
    assert!(!saved.to_string().contains("rust_mode"));

    // Current wave defaults off and omits `rust_mode`.
    let mut w = start(Wave::CURRENT, 2);
    assert_eq!(w.skill_rust_mode(), SkillRust::Off);
    assert!(!save(&w).to_string().contains("rust_mode"));
    w.apply_skill_rust_hours(5).unwrap();
    assert_eq!(w.skill("melee"), 2);

    // Vanilla rust drops level 2 -> 1 and records peak 2 for 2x recovery.
    w.set_skill_rust(SkillRust::Vanilla).unwrap();
    w.apply_skill_rust_hours(1).unwrap();
    assert_eq!(w.skill("melee"), 1);
    assert_eq!(w.training().unwrap().recovery.get("melee"), Some(&2));
    reload(&w, start(Wave::CURRENT, 2));

    // Capped rust never drops below its integer level.
    let mut cw = start(Wave::CURRENT, 2);
    cw.set_skill_rust(SkillRust::Capped).unwrap();
    cw.apply_skill_rust_hours(5).unwrap();
    assert_eq!(cw.skill("melee"), 2);
    assert!(cw.training().unwrap().recovery.is_empty());
    reload(&cw, start(Wave::CURRENT, 2));
}

/// Regression (#349): tampered snapshots carrying `"rust_mode": "off"` or
/// dropping a level / forging `recovery` under `"rust_mode": "capped"` are
/// rejected by `restore_snapshot`.
#[test]
fn tampered_rust_mode_snapshots_are_rejected() {
    let w = start(Wave::CURRENT, 2);
    let mut off_tampered = save(&w);
    off_tampered["training"]["rust_mode"] = json!("off");
    assert!(start(Wave::CURRENT, 2)
        .restore_snapshot(&serde_json::from_value(off_tampered).unwrap(), |_| Ok(
            bare()
        ))
        .is_err());

    let mut cw = start(Wave::CURRENT, 2);
    cw.set_skill_rust(SkillRust::Capped).unwrap();
    let mut capped_drop = save(&cw);
    capped_drop["training"]["skills"]["melee"] = json!(1);
    assert!(start(Wave::CURRENT, 2)
        .restore_snapshot(
            &serde_json::from_value(capped_drop).unwrap(),
            |_| Ok(bare())
        )
        .is_err());

    let mut capped_recovery = save(&cw);
    capped_recovery["training"]["recovery"] = json!({"melee": 5});
    assert!(start(Wave::CURRENT, 2)
        .restore_snapshot(&serde_json::from_value(capped_recovery).unwrap(), |_| Ok(
            bare()
        ))
        .is_err());
}
