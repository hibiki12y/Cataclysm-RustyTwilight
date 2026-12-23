//! Hits on split armor: these need the private armor stream.

use std::{path::Path, sync::OnceLock};

use crate::{
    random::Random, Action, BodyPart, Catalog, DamageType, DamageUnit, MapSpec, Point, Survivor,
    Wave, World,
};
use serde_json::json;

const SUPPLIES: Point = Point { x: 1, y: 0 };

fn real() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

/// A survivor wearing the items, the first one picked up first.
fn dressed<'a>(data: &'a Catalog, ids: &[&str]) -> World<'a> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_manual_pickup(true);
    for id in ids {
        w.place_single_by_id(SUPPLIES, id).unwrap();
    }
    for id in 1..=ids.len() as u64 {
        w.apply(Action::Pickup(id));
        if !w.instance(id).unwrap().equipped {
            w.apply(Action::ToggleInstance(id));
        }
    }
    assert_eq!(w.worn_armor_ids().count(), ids.len());
    w
}

fn unit(kind: DamageType, amount: u16, penetration: u16) -> DamageUnit {
    DamageUnit {
        kind,
        amount,
        penetration,
    }
}

/// One hit from a given stream state: the damage left and the stream after.
fn hit(w: &mut World, seed: u64, part: BodyPart, mut harm: DamageUnit) -> (u16, Random) {
    w.combat_state().armor = Random(seed);
    w.protect(part, &mut harm, None, 100);
    (harm.amount, w.combat_state().armor)
}

/// What: a hit rolls against the coverage of the hit part. Why: BN
/// armor_absorb asks get_coverage( bp ), and the average of the vest (52) is
/// not its arm (40). How: each seed stops a bullet exactly when the first
/// draw is under the part's value.
#[test]
fn coverage_of_the_hit_part_decides() {
    let mut w = dressed(real(), &["ballistic_vest_heavy"]);
    let mut stopped = 0;
    for seed in 0..2000 {
        let first = Random(seed).below(100);
        let (left, _) = hit(&mut w, seed, BodyPart::ArmL, unit(DamageType::Cut, 28, 0));
        assert_eq!(left == 0, first < 40, "seed {seed}");
        stopped += u32::from(left == 0);
        w.set_armor_damage(1, 0);
        let (torso, _) = hit(
            &mut w,
            seed,
            BodyPart::Torso,
            unit(DamageType::Bullet, 50, 0),
        );
        assert_eq!(torso, 8, "resistance 42");
        w.set_armor_damage(1, 0);
    }
    assert!((720..=880).contains(&stopped), "{stopped}");
}

/// What: SWAT armor absorbs by its thickness, one less after a wear step,
/// and a head hit draws nothing. Why: thickness belongs to the whole item.
/// How: compare the leg's absorption and the armor stream.
#[test]
fn thickness_is_one_value_for_all_parts() {
    let mut w = dressed(real(), &["swat_armor"]);
    let seed = (0..).find(|&s| Random(s).below(100) < 95).unwrap();
    for (wear, expected) in [(0, [17, 28, 22, 39]), (1, [15, 25, 20, 35])] {
        for (kind, absorbed) in [
            DamageType::Bash,
            DamageType::Cut,
            DamageType::Stab,
            DamageType::Bullet,
        ]
        .into_iter()
        .zip(expected)
        {
            w.set_armor_damage(1, wear);
            let (left, _) = hit(&mut w, seed, BodyPart::LegL, unit(kind, 100, 0));
            assert_eq!(100 - left, absorbed, "{kind:?} at wear {wear}");
        }
    }
    let (left, stream) = hit(&mut w, seed, BodyPart::Head, unit(DamageType::Cut, 10, 0));
    assert_eq!((left, stream), (10, Random(seed)));
}

/// What: the wear roll counts the parts of all portions, not of the portion
/// that was hit, and breaks the item above its last step. Why: BN
/// armor_absorb uses get_covered_body_parts().count(). How: replay the
/// draws by hand for many seeds on the torso of SWAT armor (5 parts).
#[test]
fn wear_counts_every_covered_part() {
    let mut w = dressed(real(), &["swat_armor"]);
    let mut worn = 0;
    for seed in 0..3000 {
        let mut replay = Random(seed);
        // A missed coverage roll, a failed part roll or a resisted chip
        // ends the draws.
        let breaks = replay.below(100) < 95
            && replay.below(5) == 0
            && replay.below(20) >= 12
            && replay.below(3) == 0;
        let increment = u32::from(breaks);
        w.set_armor_damage(1, 0);
        let (_, stream) = hit(&mut w, seed, BodyPart::Torso, unit(DamageType::Cut, 20, 0));
        assert_eq!(stream, replay, "seed {seed}");
        assert_eq!(w.armor_damage(1), Some(increment), "seed {seed}");
        worn += increment;
    }
    assert!(worn > 0, "some hit must wear the armor");
    let seed = (0..)
        .find(|&s| {
            let mut r = Random(s);
            r.below(100) < 95 && r.below(5) == 0 && r.below(20) >= 12 && r.below(3) == 0
        })
        .unwrap();
    w.set_armor_damage(1, 3);
    hit(&mut w, seed, BodyPart::Torso, unit(DamageType::Cut, 20, 0));
    assert_eq!(w.armor_damage(1), Some(4));
    hit(&mut w, seed, BodyPart::Torso, unit(DamageType::Cut, 20, 0));
    assert_eq!(w.worn_armor_ids().count(), 0);
    w.snapshot().unwrap();
}

/// What: a shirt under the vest stops what goes on, and penetration is spent
/// on the outer layer first. Why: BN mitigate_damage works layer by layer.
/// How: a torso bullet of 50 with penetration 20.
#[test]
fn layers_take_penetration_in_order() {
    let mut w = dressed(real(), &["ballistic_vest_heavy", "tshirt"]);
    let seed = (0..).find(|&s| Random(s).below(100) < 100).unwrap();
    let (left, _) = hit(
        &mut w,
        seed,
        BodyPart::Torso,
        unit(DamageType::Bullet, 50, 45),
    );
    assert_eq!(left, 50);
    let (left, _) = hit(
        &mut w,
        seed,
        BodyPart::Torso,
        unit(DamageType::Bullet, 50, 20),
    );
    assert!(left == 27 || left == 28, "{left}");
}

/// What: only a non-conductive item with 95 % on a hand stops a zapback. Why:
/// BN asks get_coverage of each hand, not the average. How: two test gloves
/// with torso values that would mislead an average.
#[test]
fn insulation_asks_the_hands() {
    for (hands, torso, insulated) in [(95, 50, true), (94, 100, false), (50, 100, false)] {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
                {"type":"ARMOR","id":"suit","material_thickness":1,"weight":"1 g","volume":"1 ml",
                    "armor_portion_data":[{"covers":"hands","coverage":hands},
                        {"covers":"torso","coverage":torso}]}
            ])
            .to_string(),
        )
        .unwrap();
        let w = dressed(&data, &["suit"]);
        assert_eq!(w.insulated(), insulated, "{hands} {torso}");
    }
}

/// What: a mutation that restricts the mouth or a foot keeps off a rigid
/// split garment, a soft one passes where soft gear is allowed. Why: BN
/// conflicts_with_item asks every restricted part and then the material. How:
/// a trait with and without soft gear against cloth and steel.
#[test]
fn restricted_mouth_and_feet() {
    for (part, soft_allowed) in [("mouth", false), ("foot_l", true), ("foot_r", false)] {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
                {"type":"material","id":"cloth","chip_resist":6,"soft":true},
                {"type":"material","id":"steel","chip_resist":10},
                {"type":"mutation","id":"shaped","restricts_gear":[part],
                    "allow_soft_gear":soft_allowed},
                {"type":"ARMOR","id":"cloth_one","material":"cloth","weight":"1 g","volume":"1 ml",
                    "armor_portion_data":[{"covers":["mouth","feet"],"coverage":50}]},
                {"type":"ARMOR","id":"steel_one","copy-from":"cloth_one","material":"steel"}
            ])
            .to_string(),
        )
        .unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_mutations(&["shaped"]).unwrap();
        w.enable_mutation_progression().unwrap();
        w.enable_mutation_powers().unwrap();
        w.enable_smart_purification().unwrap();
        let kind = |id| data.item_kind(id).unwrap();
        assert!(w.mutation_blocks_gear(kind("steel_one")), "{part}");
        assert_eq!(
            w.mutation_blocks_gear(kind("cloth_one")),
            !soft_allowed,
            "{part}"
        );
    }
}
