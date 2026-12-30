//! Dissecting corpses for bionics (`ACT_DISSECT`) and bleeding corpses
//! (`ACT_BLEED`, `BLED`).

use std::{path::Path, sync::OnceLock};

use crt_core::{
    character::CharacterProfile,
    work::{Order, Target, WorkEnd, Worker},
    Action, Calendar, Catalog, Direction, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;

const HERE: Point = Point { x: 1, y: 1 };
const BESIDE: Point = Point { x: 2, y: 1 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn world(wave: Wave, tools: &[&str], skills: &[(&str, u8)]) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["rt...", ".....", "....."],
        "fill_ter": "t_dirt",
        "furniture": {"r": "f_butcher_rack", "t": "f_table"},
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.enable_wave(wave).unwrap();
    let mut survivor = Survivor::new(data());
    survivor.strength = 20;
    survivor.dexterity = 12;
    w.set_survivor(survivor).unwrap();
    let mut profile = CharacterProfile::valley(survivor, 15);
    for &(skill, level) in skills {
        profile.skills.insert(skill.into(), level);
    }
    w.enable_training(&profile).unwrap();
    w.enable_needs().unwrap();
    w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    w.enable_lifecycle(42).unwrap();
    for &tool in tools {
        w.give_starting_item(data().item_kind(tool).unwrap())
            .unwrap();
    }
    w
}

fn kill(w: &mut World<'_>, species: &str) -> (usize, u64) {
    w.spawn_monster(BESIDE, species).unwrap();
    for _ in 0..200 {
        if w.monsters().is_empty() {
            let c = w.corpses().max_by_key(|c| c.slot).unwrap();
            return (c.slot, c.died_at);
        }
        let _ = w.apply(Action::Step(Direction::East));
    }
    panic!("could not kill {species}");
}

fn order_for(slot: usize, died_at: u64) -> Order {
    Order {
        worker: Worker::Survivor,
        target: Target::Corpse(slot),
        pick: died_at.to_string(),
        tool: None,
        answer: Default::default(),
    }
}

/// Bleeding a real `mon_deer` drops `blood`, marks `bled` so it cannot be
/// bled twice, keeps the corpse intact, and persists `bled` across save/reload.
#[test]
fn bleed_marks_bled_drops_blood_and_refuses_second_bleed() {
    let mut w = world(Wave::CURRENT, &["knife_butcher"], &[("survival", 2)]);
    let (slot, died_at) = kill(&mut w, "mon_deer");
    let offers = w.work_offers(Worker::Survivor, &Target::Corpse(slot));
    assert!(offers.iter().any(|o| o.job.id == "bleed"));

    let report = w
        .start_work("bleed", order_for(slot, died_at), u32::MAX)
        .unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    assert!(w.corpses().any(|c| c.slot == slot), "corpse stays intact");
    assert!(
        w.instances().any(|it| {
            w.item_id(it.kind) == "animal_blood"
                || w.contents(it.id)
                    .is_some_and(|c| w.item_id(c.kind) == "animal_blood")
        }),
        "expected dropped animal_blood"
    );
    assert!(
        !w.work_offers(Worker::Survivor, &Target::Corpse(slot))
            .iter()
            .any(|o| o.job.id == "bleed"),
        "bled corpse must not offer bleed again"
    );
    assert!(w
        .start_work("bleed", order_for(slot, died_at), u32::MAX)
        .is_err());

    // `bled` persists across snapshot save/reload.
    let snap = w.snapshot().unwrap();
    let mut restored = world(Wave::CURRENT, &["knife_butcher"], &[("survival", 2)]);
    restored.spawn_monster(BESIDE, "mon_deer").unwrap();
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert!(!restored
        .work_offers(Worker::Survivor, &Target::Corpse(slot))
        .iter()
        .any(|o| o.job.id == "bleed"));
}

/// Dissecting a `bionic_group` corpse (`mon_broken_cyborg`) removes the whole
/// corpse, recovers at least one intact `BIONIC_ITEM` that carries only
/// `fault_bionic_nonsterile` (refused for install) at high skill, and produces `burnt_out_bionic` (no faults) on low-skill failure.
#[test]
fn dissect_removes_corpse_and_marks_recovered_bionics() {
    let mut w = world(
        Wave::CURRENT,
        &["scalpel"],
        &[("firstaid", 10), ("electronics", 10), ("survival", 2)],
    );
    let (slot, died_at) = kill(&mut w, "mon_broken_cyborg");
    let offers = w.work_offers(Worker::Survivor, &Target::Corpse(slot));
    assert!(offers.iter().any(|o| o.job.id == "dissect"));

    let report = w
        .start_work("dissect", order_for(slot, died_at), u32::MAX)
        .unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    assert!(
        w.corpses().all(|c| c.slot != slot),
        "dissected corpse is removed"
    );
    let mut intact = 0usize;
    for it in w.instances() {
        let id = w.item_id(it.kind);
        if id == "burnt_out_bionic" {
            assert!(w.faults_of(it.id).is_empty());
        } else if w
            .item_definition(it.kind)
            .is_some_and(|d| d.kind == "BIONIC_ITEM")
        {
            intact += 1;
            let faults = w.faults_of(it.id);
            assert!(faults.iter().eq(["fault_bionic_nonsterile"]));
            assert!(w.implant_item(it.id).is_none());
        }
    }
    assert!(
        intact > 0,
        "expected at least one intact CBM from mon_broken_cyborg at high skill"
    );

    // Low-skill dissection produces `burnt_out_bionic` with no faults.
    let mut low = world(Wave::CURRENT, &["knife_butcher"], &[]);
    let (low_slot, low_died_at) = kill(&mut low, "mon_broken_cyborg");
    let low_report = low
        .start_work("dissect", order_for(low_slot, low_died_at), u32::MAX)
        .unwrap();
    assert_eq!(low_report.end, WorkEnd::Finished);
    assert!(
        low.corpses().all(|c| c.slot != low_slot),
        "low-skill dissected corpse is removed"
    );
    let mut burnt = 0usize;
    for it in low.instances() {
        if low.item_id(it.kind) == "burnt_out_bionic" {
            burnt += 1;
            assert!(low.faults_of(it.id).is_empty());
        }
    }
    assert!(
        burnt > 0,
        "expected at least one burnt_out_bionic from mon_broken_cyborg at low skill"
    );
}

/// Earlier waves do not expose `dissect` or `bleed` jobs.
#[test]
fn earlier_wave_gates_dissection() {
    let w = world(Wave::of_release("0.209.0").unwrap(), &["scalpel"], &[]);
    assert!(!w
        .work_offers(Worker::Survivor, &Target::Corpse(0))
        .iter()
        .any(|o| matches!(o.job.id, "dissect" | "bleed")));
}
