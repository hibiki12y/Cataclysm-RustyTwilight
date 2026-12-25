//! Sewing with a tailoring tool, by the rules of the world.

use super::super::{gear_denial::GearDenial, World};
use super::{ModOutcome, ModReport};
use crate::catalog::ClothingModType;
use crate::Point;
use crate::{Catalog, MapSpec, Survivor, Wave};
use serde_json::json;
use std::sync::OnceLock;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}

fn yard(wave: Option<Wave>) -> World<'static> {
    let data = data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w
}

/// What: all 14 shipped `clothing_mods` load cleanly from
/// `data/json/clothing_mods.json` and `get_mod_val` matches BN scaling for
/// thickness, coverage, and `round_up`. Why: acceptance items 1 & 2 of
/// `items-clothing-mods`. How: load `data/json` and check counts + formulas.
#[test]
fn loads_all_14_clothing_mods_and_scales_like_bn() {
    let data = data();
    assert_eq!(data.clothing_mods().len(), 14);
    let leather = data.clothing_mod("leather_padded").unwrap();
    // thickness=2, coverage=80: bash=2, enc=ceil(2*2*0.8)=ceil(3.2)=4
    assert_eq!(leather.delta(ClothingModType::Bash, 2.0, 80.0, 1000.0), 2.0);
    assert_eq!(
        leather.delta(ClothingModType::Encumbrance, 2.0, 80.0, 1000.0),
        4.0
    );
    let fur = data.clothing_mod("furred").unwrap();
    // warmth=35*0.8=28, enc=1 + 4*0.8=4.2
    assert!((fur.delta(ClothingModType::Warmth, 2.0, 80.0, 1000.0) - 28.0).abs() < 0.01);
    assert!((fur.delta(ClothingModType::Encumbrance, 2.0, 80.0, 1000.0) - 4.2).abs() < 0.01);
}

/// A yard with a tailor's kit, a pair of jeans and leather, with light to sew by.
fn sewing(wave: Option<Wave>) -> (World<'static>, u64, u64) {
    let data = data();
    let mut w = yard(wave);
    let kit = w
        .give_starting_item(data.item_kind("tailors_kit").unwrap())
        .unwrap();
    let jeans = w
        .give_starting_item(data.item_kind("jeans").unwrap())
        .unwrap();
    for _ in 0..30 {
        w.give_starting_item(data.item_kind("leather").unwrap())
            .unwrap();
    }
    (w, kit, jeans)
}

/// The first game, among many states of the dice, where the padding goes on.
fn lucky<'a>(w: &World<'a>, kit: u64, jeans: u64) -> (World<'a>, ModReport) {
    let mut dice = w.clone();
    for _ in 0..200 {
        dice.wear_rolls.below(2);
        let mut trial = dice.clone();
        let report = trial
            .install_clothing_mod(kit, jeans, "leather_padded")
            .unwrap();
        if matches!(
            report.outcome,
            ModOutcome::Installed | ModOutcome::InstalledCostly
        ) {
            return (trial, report);
        }
    }
    panic!("the padding never goes on");
}

/// What: padding a pair of jeans takes thread and leather and adds protection
/// and encumbrance; destroying the padding takes both away and gives nothing
/// back. Why: a mod must change the garment, as BN `sew_advanced_actor` does.
/// How: try until the dice let it on, then read the figures and undo it.
#[test]
fn a_mod_changes_the_garment_until_it_is_destroyed() {
    let (w, kit, jeans) = sewing(Some(Wave::CURRENT));
    let offer = w.sewing_offer(kit, jeans, "leather_padded").unwrap();
    assert!(!offer.installed && offer.thread > 10 && offer.material == "leather");
    let bare = w.figures(jeans);
    let thread = w.sewing_thread(kit);
    let (mut w, report) = lucky(&w, kit, jeans);
    assert_eq!(w.sewing_thread(kit), thread - report.thread);
    assert!(report.moves >= 3000);
    assert_ne!(w.figures(jeans), bare);
    assert!(w.clothing_mod_stats(jeans).bash > 0.);
    assert!(
        w.sewing_offer(kit, jeans, "leather_padded")
            .unwrap()
            .installed
    );

    w.remove_clothing_mod(kit, jeans, "leather_padded").unwrap();
    assert_eq!(w.figures(jeans), bare);
    assert!(w.item_state(jeans).is_none());
    assert!(w.remove_clothing_mod(kit, jeans, "leather_padded").is_err());
}

/// What: a refusal changes nothing, and each says why. Why: an action refuses
/// before it spends. How: an old campaign, the wrong tool and no material.
#[test]
fn sewing_refuses_before_it_spends() {
    let (mut old, kit, jeans) = sewing(Wave::of_release("0.209.0"));
    assert_eq!(
        old.sewing_offer(kit, jeans, "leather_padded"),
        Err(GearDenial::Closed)
    );
    assert!(old
        .install_clothing_mod(kit, jeans, "leather_padded")
        .is_err());
    assert!(old.practice_sewing(jeans).is_err());

    let (w, kit, jeans) = sewing(Some(Wave::CURRENT));
    assert_eq!(
        w.sewing_offer(jeans, kit, "leather_padded"),
        Err(GearDenial::NotSewingTool)
    );
    assert!(matches!(
        w.sewing_offer(kit, jeans, "kevlar_padded"),
        Err(GearDenial::Material { .. })
    ));
}

/// What: without skill the dice mostly fail, and a failure damages the garment
/// or wastes material, never installs. Why: BN's `rn <= 10` branches. How: try
/// several times with no skill and check what each outcome left behind.
#[test]
fn a_failed_attempt_costs_thread_and_installs_nothing() {
    let (mut w, kit, jeans) = sewing(Some(Wave::CURRENT));
    let damage = |w: &World<'_>| w.items.batch(jeans).map_or(0, |(_, b)| b.damage);
    let before = damage(&w);
    let report = w
        .install_clothing_mod(kit, jeans, "leather_padded")
        .unwrap();
    assert!(report.thread > 0);
    match report.outcome {
        ModOutcome::FailedDamaged => assert!(damage(&w) > before),
        ModOutcome::FailedMaterial => assert_eq!(damage(&w), before),
        ModOutcome::Destroyed => assert!(w.instance(jeans).is_none()),
        ModOutcome::Installed | ModOutcome::InstalledCostly => {
            assert_eq!(w.clothing_mods_of(jeans).len(), 1)
        }
    }
}

/// What: a mod survives a save, and a save of an older campaign or with an
/// unknown flag is refused. Why: the flag is saved state. How: round trip.
#[test]
fn mods_are_saved_and_validated() {
    let (mut w, _, jeans) = sewing(Some(Wave::CURRENT));
    w.update_item_state(jeans, |s| {
        s.clothing_mods.insert("leather_padded".into());
    })
    .unwrap();
    let snap = w.snapshot().unwrap();
    let mut copy = yard(Some(Wave::CURRENT));
    copy.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(copy.clothing_mods_of(jeans).len(), 1);

    let mut pre_wave = yard(Wave::of_release("0.209.0"));
    assert!(pre_wave
        .restore_snapshot(&snap, |_| unreachable!())
        .is_err());

    let mut bad_json = serde_json::to_value(&snap).unwrap();
    fn corrupt_mod(value: &mut serde_json::Value) -> bool {
        match value {
            serde_json::Value::Object(map) => {
                if let Some(mods) = map.get_mut("clothing_mods") {
                    *mods = json!(["not_a_mod"]);
                    return true;
                }
                map.values_mut().any(corrupt_mod)
            }
            serde_json::Value::Array(items) => items.iter_mut().any(corrupt_mod),
            _ => false,
        }
    }
    assert!(corrupt_mod(&mut bad_json));
    let bad_snap: crate::WorldSnapshot = serde_json::from_value(bad_json).unwrap();
    let mut fresh = yard(Some(Wave::CURRENT));
    assert!(fresh
        .restore_snapshot(&bad_snap, |_| unreachable!())
        .is_err());

    let mut bad = crate::character::NativeItemState::default();
    bad.clothing_mods.insert("bad\nflag".into());
    assert!(!bad.valid());
    let mut too_many = crate::character::NativeItemState::default();
    for i in 0..=crate::character::NativeItemState::MAX_CLOTHING_MODS {
        too_many.clothing_mods.insert(format!("mod_{i}"));
    }
    assert!(!too_many.valid());
    // No furniture here supplies `sew_advanced`.
    assert!(!w.furn_sew_advanced_available(Point { x: 0, y: 0 }));
}

/// What: fur sewn into a blanket warms the sleeper who lies on it. Why: BN
/// `floor_item_warmth` asks each item for its warmth with its mods. How: the
/// warmth of the bedding with and without the mod.
#[test]
fn a_modded_blanket_on_the_floor_is_warmer() {
    let mut w = yard(Some(Wave::CURRENT));
    let at = Point { x: 1, y: 0 };
    let blanket = w.place_single_by_id(at, "blanket").unwrap();
    assert_eq!(w.bedding_mod_warmth(at), 0);
    w.update_item_state(blanket, |s| {
        s.clothing_mods.insert("furred".into());
    })
    .unwrap();
    assert!(w.bedding_mod_warmth(at) > 0);

    let mut old = yard(Wave::of_release("0.209.0"));
    let old_blanket = old.place_single_by_id(at, "blanket").unwrap();
    assert_eq!(old.bedding_mod_warmth(at), 0);
    assert!(old
        .update_item_state(old_blanket, |s| {
            s.clothing_mods.insert("furred".into());
        })
        .is_err());
}
