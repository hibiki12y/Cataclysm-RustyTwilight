//! The nerve cluster of a Mi-Go building and the fungal flower, from
//! BN `iexamine.cpp`.
use std::{path::Path, sync::OnceLock};

use crt_core::{
    character::CharacterProfile,
    work::{Target, Worker},
    Action, Calendar, Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;

const HERE: Point = Point { x: 14, y: 2 };
const THING: Point = Point { x: 15, y: 2 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

/// The thing `F` with `cage` on the squares `C`, 12 and 13 squares away.
fn world(furniture: &str, cage: &str) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [
            "..............................",
            "..............................",
            "..CC...........F..............",
            "..............................",
            "..............................",
        ],
        "fill_ter": "t_floor",
        "terrain": {"C": cage},
        "furniture": {"F": furniture},
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.seed_combat(42);
    let survivor = Survivor::new(data());
    w.set_survivor(survivor).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_training(&CharacterProfile::valley(survivor, 0))
        .unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    w.enable_senses(noon).unwrap();
    w.enable_environment(noon, 42).unwrap();
    w.enable_settlement(noon).unwrap();
    w.enable_combat().unwrap();
    w.enable_lifecycle(42).unwrap();
    w
}

fn work(w: &mut World<'_>, id: &str) -> Vec<String> {
    let offer = w
        .work_offers(Worker::Survivor, &Target::Square(THING))
        .into_iter()
        .find(|o| o.job.id == id)
        .expect("an offer");
    let report = w.start_work(id, offer.order, 1_000).unwrap();
    report.said.into_iter().map(|s| s.en).collect()
}

/// What: a torn nerve cluster opens the cages within 12 squares, becomes a
/// scar and releases a guard that owes three turns. Why: BN
/// `migo_nerve_cage_removal`; the captives cannot be freed in another way
/// without breaking the walls. How: tear it with one cage in reach and one
/// just outside, save the guard before and after its delay, then without any
/// cage.
#[test]
fn a_torn_nerve_cluster_opens_the_cages_and_wakes_a_guard() {
    let mut w = world("f_alien_nerve", "t_wall_resin_cage");
    let start = w.elapsed_moves();
    let said = work(&mut w, "nerve_cluster");
    assert!(said.contains(
        &"The nerve cluster collapses in on itself, and the nearby cages open!".to_owned()
    ));
    assert_eq!(w.elapsed_moves() - start, 200);
    let terrain = |w: &World<'_>, x| w.map().at(Point { x, y: 2 }).unwrap().terrain.id.clone();
    assert_eq!(terrain(&w, 3), "t_floor_resin");
    assert_eq!(terrain(&w, 2), "t_wall_resin_cage", "13 squares away");
    assert_eq!(
        w.map().at(THING).unwrap().furniture.unwrap().id,
        "f_alien_scar"
    );
    let [guard] = w.monsters() else {
        panic!("one guard");
    };
    assert_eq!(guard.definition.unwrap().id, "mon_mi_go_myrmidon");
    assert!(guard.move_debt_hundredths() > 0);
    // The guard owes in the save and after it has paid.
    for moves in [0, 1_000] {
        for _ in 0..moves / 100 {
            w.apply(Action::Wait);
        }
        let saved = w.snapshot().unwrap();
        let mut fresh = world("f_alien_nerve", "t_wall_resin_cage");
        fresh
            .restore_snapshot(&saved, |_| unreachable!("one zone"))
            .unwrap();
        assert_eq!(fresh.monsters().len(), 1);
    }
    assert_eq!(w.monsters()[0].move_debt_hundredths(), 0);

    let mut w = world("f_alien_nerve", "t_floor");
    let said = work(&mut w, "nerve_cluster");
    assert!(said.contains(
        &"The nerve cluster collapses in on itself, to no discernible effect.".to_owned()
    ));
}

/// What: a fungal flower falls apart into spores and is gone. Why: BN
/// `iexamine::fungus` asks nothing and takes 50 moves. How: touch it and look
/// at the square and at the time.
#[test]
fn a_fungal_flower_crumbles_into_spores() {
    let mut w = world("f_flower_fungal", "t_floor");
    let start = w.elapsed_moves();
    let said = work(&mut w, "fungal_flower");
    assert_eq!(said, ["The fungal flower crumbles into spores!"]);
    assert_eq!(w.elapsed_moves() - start, 50);
    assert!(w.map().at(THING).unwrap().furniture.is_none());
}

/// What: a nerve cluster that is smashed opens the cages too, and the guard
/// comes out with half of its health. Why: BN `map::bash_furn_success` calls
/// the same function as the examine action. How: hit it until it breaks, read
/// what the blow set off, and restore the save.
#[test]
fn a_smashed_nerve_cluster_wakes_a_hurt_guard() {
    let mut w = world("f_alien_nerve", "t_wall_resin_cage");
    let broken = (0..200).any(|_| w.bash_at(THING).unwrap());
    assert!(broken);
    assert_eq!(
        w.map().at(THING).unwrap().furniture.unwrap().id,
        "f_alien_scar"
    );
    let cage = w.map().at(Point { x: 3, y: 2 }).unwrap().terrain;
    assert_eq!(cage.id, "t_floor_resin");
    let nerves = w.struck().unwrap().nerves.expect("a report");
    assert!(nerves.cages_open && nerves.guard);
    let [guard] = w.monsters() else {
        panic!("one guard");
    };
    assert_eq!(guard.hp, guard.max_hp() / 2);
    let saved = w.snapshot().unwrap();
    let mut fresh = world("f_alien_nerve", "t_wall_resin_cage");
    fresh
        .restore_snapshot(&saved, |_| unreachable!("one zone"))
        .unwrap();
    assert_eq!(fresh.struck(), w.struck());
}
