//! Deterministic changes to live monster slots, dead bodies and their loot.
use crt_core::{
    community::CommunityCatalog,
    crafting::RecipeCatalog,
    Action, Catalog,
    Direction::{East, West},
    MapSpec, Outcome, Point, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};
const HOUR: u32 = 360000;
fn p(x: u16) -> Point {
    Point { x, y: 0 }
}
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(||Catalog::from_json(&json!([
        {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
        {"type":"material","abstract":"organic","rotting":true,"chip_resist":1},
        {"type":"material","id":"flesh","copy-from":"organic"},
        {"type":"material","id":"steel","copy-from":"organic","rotting":false},
        {"type":"GENERIC","id":"bone","weight":"100 g","volume":"20 ml"},
        {"type":"harvest","id":"skeleton","entries":[{"type":"bone","drop":"bone","mass_ratio":0.25},{"type":"flesh","drop":"meat","mass_ratio":0.5}]},
        {"type":"MONSTER","id":"deer","copy-from":"adult","harvest":"skeleton","hp":8},
        {"type":"GENERIC","id":"coin","weight":"1 g","volume":"1 ml"},
        {"type":"GENERIC","id":"knife","weight":"100 g","volume":"30 ml","qualities":[["BUTCHER",25]]},
        {"type":"COMESTIBLE","id":"meat","weight":"100 g","volume":"100 ml","calories":100,"spoils_in":"2 days","comestible_type":"FOOD"},
        {"type":"harvest","id":"animal","entries":[{"type":"flesh","drop":"meat","mass_ratio":0.25}]},
        {"type":"item_group","id":"stash","subtype":"collection","entries":[{"item":"coin","count":2}]},
        {"type":"MONSTER","id":"dead","material":"flesh","hp":8,"speed":0,"weight":"2 kg","harvest":"animal","death_drops":"stash","flags":["REVIVES","IMMOBILE"]},
        {"type":"MONSTER","id":"adult","copy-from":"dead","hp":20,"flags":["IMMOBILE"]},
        {"type":"MONSTER","id":"kit","copy-from":"adult","hp":10,"upgrades":{"age_grow":1,"into":"adult"}},
        {"type":"monstergroup","name":"adults","default":"adult"},
        {"type":"MONSTER","id":"kit_group","copy-from":"kit","upgrades":{"age_grow":1,"into_group":"adults"}},
        {"type":"MONSTER","id":"hostile","copy-from":"dead","aggression":100,"morale":100},
        {"type":"MONSTER","id":"robot","copy-from":"adult","material":"steel","hp":8},
        {"type":"MONSTER","id":"mixed","copy-from":"robot","extend":{"material":["flesh"]}},
        {"type":"MONSTER","id":"coated","copy-from":"mixed","delete":{"material":["flesh"]}},
        {"type":"MONSTER","id":"bare","flags":["IMMOBILE"],"hp":8,"speed":0},
        {"type":"MONSTER","id":"shade","copy-from":"dead","flags":["NO_CORPSE"]}
    ]).to_string()).unwrap())
}
fn empty(d: &Catalog) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_dirt"})).unwrap();
    World::new(spec.build(d).unwrap(), p(0)).unwrap()
}
fn setup(id: &str) -> World<'static> {
    let mut w = empty(data());
    w.enable_lifecycle(51).unwrap();
    w.spawn_monster(p(1), id).unwrap();
    w
}
fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn reload(w: &World<'_>, id: &str) -> World<'static> {
    let mut next = setup(id);
    next.restore_snapshot(&serde_json::from_value(save(w)).unwrap(), |_| {
        Ok(empty(data()))
    })
    .unwrap();
    assert_eq!(save(&next), save(w));
    next
}

/// One body per spawn slot. Crossing its precise six-hour deadline must
/// restore an actor without generating a second set of pre-rolled equipment.
#[test]
fn repeated_deaths_never_clone_loot() {
    let mut w = setup("dead");
    assert_eq!(w.apply(Action::Step(East)), Outcome::Killed);
    assert_eq!(w.corpses().next().unwrap().monster, "dead");
    let first = w.items_at(p(1)).to_vec();
    assert_eq!(first, vec![(data().item_kind("coin").unwrap(), 2)]);
    let mut w = reload(&w, "dead");
    w.advance_time(6 * HOUR - w.elapsed_moves() as u32 - 1)
        .unwrap();
    assert_eq!(w.corpses().count(), 1);
    w.advance_time(1).unwrap();
    assert_eq!(w.monsters()[0].hp, 4);
    assert!(w.monsters()[0].death_loot().is_empty());
    let mut w = reload(&w, "dead");
    assert_eq!(w.apply(Action::Step(East)), Outcome::Killed);
    assert_eq!(w.kills(), 2);
    assert_eq!(w.items_at(p(1)), first);
    assert_eq!(reload(&w, "dead").corpses().count(), 1);
}

/// Pulping disables revival. Monsters with NO_CORPSE may drop items but
/// never create a body that can be harvested later.
#[test]
fn pulping_and_no_corpse_are_persistent() {
    let mut w = setup("dead");
    w.apply(Action::Step(East));
    w.pulp_corpse(0).unwrap();
    let mut w = reload(&w, "dead");
    w.advance_time(7 * HOUR).unwrap();
    assert!(w.monsters().is_empty());
    assert!(w.corpses().next().unwrap().pulped);
    assert!(w.pulp_corpse(0).is_err());
    let mut shade = setup("shade");
    shade.apply(Action::Step(East));
    assert_eq!(reload(&shade, "shade").corpses().count(), 0);
}

/// A survivor can stand on a corpse to block its return. It may revive
/// only after the survivor leaves the square, even after the deadline.
#[test]
fn occupied_bodies_wait_for_a_free_tile() {
    let mut w = setup("dead");
    w.apply(Action::Step(East));
    w.apply(Action::Step(East));
    w.advance_time(7 * HOUR).unwrap();
    assert!(w.monsters().is_empty());
    w.apply(Action::Step(West));
    assert_eq!(w.monsters()[0].position, p(1));
}

/// A parked juvenile and a parked body use elapsed world time, not the
/// time spent looking at their map. Both must match a clean regeneration.
#[test]
fn dormant_zones_age_and_restore_changed_slots() {
    for (id, expected) in [("kit", "adult"), ("kit_group", "adult"), ("dead", "dead")] {
        let mut w = setup(id);
        if id == "dead" {
            w.apply(Action::Step(East));
        }
        w.enter_zone("far", Some(empty(data()))).unwrap();
        w.advance_time(25 * HOUR).unwrap();
        let mut loaded = reload(&w, id);
        loaded.enter_zone("valley", None).unwrap();
        assert_eq!(loaded.monsters()[0].kind.id(), expected);
        let copy = reload(&loaded, id);
        assert_eq!(
            copy.monsters()[0].hp,
            if id.starts_with("kit") { 20 } else { 4 }
        );
    }
}

/// Harvesting requires a physical tool. At full yield a 2 kg body with a
/// 25% flesh entry gives exactly five 100 g cuts and can be processed once.
#[test]
fn butchery_uses_real_mass_and_removes_the_body() {
    let recipes =
        RecipeCatalog::from_json(r#"{"type":"GENERIC","id":"knife","qualities":[["BUTCHER",25]]}"#)
            .unwrap();
    let mut w = setup("dead");
    w.apply(Action::Step(East));
    let prior = save(&w);
    assert!(w.butcher(0, 5, &recipes).is_err());
    assert_eq!(save(&w), prior);
    let mut w = setup("dead");
    w.give_starting_item(data().item_kind("knife").unwrap())
        .unwrap();
    w.apply(Action::Step(East));
    let report = w.butcher(0, 5, &recipes).unwrap();
    assert!(report.completed);
    assert_eq!(report.produced.len(), 5);
    assert!(report
        .produced
        .iter()
        .all(|&id| w.instance(id).unwrap().position == Some(p(1))));
    assert!(w.butcher(0, 5, &recipes).is_err());
    assert_eq!(reload(&w, "dead").corpses().count(), 0);
}

/// No save may supply a new monster or a fabricated revival deadline.
#[test]
fn invalid_body_and_evolution_records_are_atomic() {
    let mut w = setup("dead");
    w.apply(Action::Step(East));
    for (key, value) in [
        ("monster", json!("adult")),
        ("revive_at", json!(999)),
        ("slot", json!(3)),
    ] {
        let mut state = save(&w);
        state["lifecycle"]["zones"]["valley"]["changed"]["0"]["remains"][key] = value;
        let mut fresh = setup("dead");
        let before = save(&fresh);
        assert!(fresh
            .restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(save(&fresh), before);
    }
}

/// Load the full BN tables, kill an ordinary classic zombie, then use a
/// butcher knife from the actual recipe-quality catalog to recover flesh.
#[test]
fn a_real_classic_zombie_yields_tainted_meat() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let d = Catalog::load(&root).unwrap();
    let recipes = d.recipe_catalog().unwrap();
    let def = d.monster_definition("mon_zombie").unwrap();
    assert_eq!(def.life.weight_mg, 81_500_000);
    assert_eq!(def.life.upgrade.as_ref().unwrap().days, 14);
    let mut w = empty(&d);
    w.enable_lifecycle(5).unwrap();
    w.give_starting_item(d.item_kind("knife_butcher").unwrap())
        .unwrap();
    w.spawn_monster(p(1), "mon_zombie").unwrap();
    for _ in 0..10 {
        if w.apply(Action::Step(East)) == Outcome::Killed {
            break;
        }
    }
    let report = w.butcher(0, 5, recipes).unwrap();
    assert!(report.completed);
    assert!(report
        .produced
        .iter()
        .any(|&id| w.instance(id).unwrap().kind == d.item_kind("meat_tainted").unwrap()));
}

/// A prototype robot omits its mass. Check the native constructor default
/// without granting an organic harvest table to a mechanical death.
#[test]
fn missing_mass_uses_the_native_monster_default() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let bn = Catalog::load_for_mission(&root).unwrap();
    let prototype = &bn.monster_definition("mon_robofac_prototype").unwrap().life;
    assert_eq!(prototype.weight_mg, 81_499_000);
    assert_eq!(prototype.harvest, None);
}

fn guards() -> CommunityCatalog {
    CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap()
}

/// A resident guarding a dead monster or a wheel parked over it keeps
/// the body down. Both placements must also survive a real restore.
#[test]
fn revival_waits_for_residents_and_vehicle_parts() {
    use crt_core::{vehicles::VehicleCatalog, Calendar};
    let npcs = guards();
    let cars = VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"wheel","item":"wheel","durability":40},
            {"type":"vehicle","id":"cart","parts":[{"x":1,"y":0,"part":"wheel"}]}
        ])
        .to_string(),
    )
    .unwrap();
    let fresh = || {
        let mut w = setup("dead");
        w.enable_community(&npcs).unwrap();
        w.enable_vehicles(&cars, Calendar::default()).unwrap();
        w
    };
    for vehicle in [false, true] {
        let mut w = fresh();
        assert_eq!(w.apply(Action::Step(East)), Outcome::Killed);
        if vehicle {
            w.spawn_vehicle("cart", p(2), West, 0).unwrap();
            assert!(w.vehicle_at(p(1)).is_some());
        } else {
            w.spawn_npc("guard", p(1)).unwrap();
        }
        w.advance_time(7 * HOUR).unwrap();
        assert!(w.monsters().is_empty());
        assert_eq!(w.corpses().next().unwrap().position, p(1));
        let mut next = fresh();
        next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(save(&next), save(&w));
    }
}

/// A guard who makes the kill must leave one body with the same loot
/// and revival deadline as a player kill, even after saving and loading.
#[test]
fn guard_kills_enter_the_same_lifecycle() {
    let npcs = guards();
    let fresh = || {
        let mut w = setup("hostile");
        w.enable_community(&npcs).unwrap();
        w.spawn_npc("guard", p(2)).unwrap();
        w
    };
    let mut w = fresh();
    w.advance_time(200).unwrap();
    let body = w.corpses().next().unwrap();
    assert_eq!(body.revive_at, Some(body.died_at + u64::from(6 * HOUR)));
    assert_eq!(w.npc(1).unwrap().kills, 1);
    assert_eq!(w.kills(), 1);
    assert_eq!(w.items_at(p(1)), &[(data().item_kind("coin").unwrap(), 2)]);
    let mut next = fresh();
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&next), save(&w));
}

fn decay_game(id: &str) -> World<'static> {
    let mut w = setup(id);
    w.enable_corpse_decay().unwrap();
    w
}

fn resume_decay(w: &World<'_>, id: &str) -> World<'static> {
    let mut next = decay_game(id);
    next.restore_snapshot(&w.snapshot().unwrap(), |_| Ok(empty(data())))
        .unwrap();
    assert_eq!(save(&next), save(w));
    next
}

/// Copy, extend and delete both material sets and their rotting flag.
/// Omitting the material on a base record clears the constructor default.
#[test]
fn organic_tissue_decays_but_metal_and_unspecified_bodies_do_not() {
    for (id, expected) in [
        ("dead", 86_400),
        ("adult", 86_400),
        ("robot", 0),
        ("mixed", 86_400),
        ("coated", 0),
        ("bare", 0),
    ] {
        let def = data().monster_definition(id).unwrap();
        assert_eq!(data().corpse_shelf_seconds(def), expected, "{id}");
        if expected == 0 {
            let mut w = decay_game(id);
            assert_eq!(w.apply(Action::Step(East)), Outcome::Killed);
            w.advance_time(11 * 24 * HOUR).unwrap();
            let copy = resume_decay(&w, id);
            let body = copy.corpses().next().unwrap();
            assert_eq!(body.age_seconds, None);
            assert!(!body.rotten());
        }
    }
}

/// At exactly a day the corpse is still fresh. After ten full days the
/// next complete second removes it, retaining both the kill and the loot.
#[test]
fn decay_obeys_both_strict_native_boundaries_on_an_away_map() {
    let mut w = decay_game("dead");
    assert_eq!(w.apply(Action::Step(East)), Outcome::Killed);
    w.pulp_corpse(0).unwrap();
    let day = 24 * HOUR;
    w.advance_time(day - w.elapsed_moves() as u32).unwrap();
    assert_eq!(w.corpses().next().unwrap().age_seconds, Some(86_400));
    assert!(!w.corpses().next().unwrap().rotten());
    w.advance_time(100).unwrap();
    assert!(w.corpses().next().unwrap().rotten());
    w.enter_zone("far", Some(empty(data()))).unwrap();
    w.advance_time(9 * day - 1).unwrap();
    let mut just_before = resume_decay(&w, "dead");
    just_before.enter_zone("valley", None).unwrap();
    assert_eq!(
        just_before.corpses().next().unwrap().age_seconds,
        Some(864_000)
    );
    w.advance_time(1).unwrap();
    let mut after = resume_decay(&w, "dead");
    after.enter_zone("valley", None).unwrap();
    assert_eq!(after.corpses().count(), 0);
    assert_eq!(after.monsters().len(), 0);
    assert_eq!(after.kills(), 1);
    assert_eq!(
        after.items_at(p(1)),
        &[(data().item_kind("coin").unwrap(), 2)]
    );
    assert!(after.pulp_corpse(0).is_err());
    resume_decay(&after, "dead");
}

/// A body blocked by the survivor may still revive after the usual
/// removal time. Killing it again creates a new clock with no new loot.
#[test]
fn a_late_revival_starts_the_next_body_at_its_own_death() {
    let mut w = decay_game("dead");
    assert_eq!(w.apply(Action::Step(East)), Outcome::Killed);
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    w.advance_time(11 * 24 * HOUR).unwrap();
    assert!(w.corpses().next().unwrap().rotten());
    let mut pulped = resume_decay(&w, "dead");
    pulped.pulp_corpse(0).unwrap();
    assert_eq!(pulped.corpses().count(), 0);
    assert!(pulped.monsters().is_empty());
    resume_decay(&pulped, "dead");
    w.apply(Action::Step(West));
    assert_eq!(w.monsters().len(), 1);
    let death = w.elapsed_moves();
    assert_eq!(w.apply(Action::Step(East)), Outcome::Killed);
    let fresh = w.corpses().next().unwrap();
    assert_eq!(fresh.died_at, death);
    assert_eq!(fresh.age_seconds, Some((w.elapsed_moves() - death) / 100));
    assert!(!fresh.rotten());
    resume_decay(&w, "dead");
}

/// The meat lasts twice as long as the body. Butchering must preserve
/// the elapsed rot in seconds, including the time spent cutting it up.
#[test]
fn harvest_copies_absolute_rot_and_a_revival_cancels_the_cut() {
    let recipes =
        RecipeCatalog::from_json(r#"{"type":"GENERIC","id":"knife","qualities":[["BUTCHER",25]]}"#)
            .unwrap();
    let fresh = || {
        let mut w = decay_game("dead");
        w.set_survivor(crt_core::Survivor::new(data())).unwrap();
        w.enable_needs().unwrap();
        w.give_starting_item(data().item_kind("knife").unwrap())
            .unwrap();
        w
    };
    for revived in [false, true] {
        let mut w = fresh();
        assert_eq!(w.apply(Action::Step(East)), Outcome::Killed);
        let until = if revived { 6 * HOUR - 2000 } else { HOUR };
        w.advance_time(until - w.elapsed_moves() as u32).unwrap();
        let report = w.butcher(0, 5, &recipes).unwrap();
        assert_eq!(report.completed, !revived);
        assert_eq!(w.corpses().count(), 0);
        let mut copy = fresh();
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(save(&copy), save(&w));
        if revived {
            assert!(report.produced.is_empty());
            assert_eq!(copy.monsters().len(), 1);
        } else {
            assert_eq!(report.produced.len(), 5);
            assert_eq!(report.moves, 6800);
            for id in report.produced {
                assert_eq!(copy.food(id).unwrap().age_seconds, 3668);
            }
        }
    }
}

/// A forged timestamp, fractional clock or missing age must not change
/// the running game. Saves made before decay keep their original fields.
#[test]
fn impossible_corpse_ages_are_rejected_without_mutating_the_world() {
    let mut w = decay_game("dead");
    assert!(w.enable_corpse_decay().is_err());
    assert_eq!(w.apply(Action::Step(East)), Outcome::Killed);
    let mut fresh = decay_game("dead");
    let before = save(&fresh);
    for (key, value) in [
        ("died_at", json!(u64::MAX)),
        ("age_seconds", json!(null)),
        ("age_seconds", json!(u64::MAX)),
        ("rot_remainder", json!(360_000)),
    ] {
        let mut state = save(&w);
        state["lifecycle"]["zones"]["valley"]["changed"]["0"]["remains"][key] = value;
        assert!(fresh
            .restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(save(&fresh), before);
    }
    let mut old = setup("dead");
    assert_eq!(old.apply(Action::Step(East)), Outcome::Killed);
    old.pulp_corpse(0).unwrap();
    old.advance_time(11 * 24 * HOUR).unwrap();
    assert!(old.enable_corpse_decay().is_err());
    assert!(!save(&old)["lifecycle"].to_string().contains("age_seconds"));
    assert!(!save(&old)["lifecycle"].to_string().contains("decay_rules"));
    assert_eq!(reload(&old, "dead").corpses().count(), 1);
    assert!(fresh
        .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(save(&fresh), before);
}

/// One 2 kg body leaves 3–5 bones on its actual floor and no rotten
/// meat. Changing the number of visits must not change the physical ids.
#[test]
fn a_parked_skeleton_leaves_the_same_bones_as_an_active_one() {
    let mut w = decay_game("deer");
    assert_eq!(w.apply(Action::Step(East)), Outcome::Killed);
    let mut here = w.clone();
    here.advance_time(11 * 24 * HOUR).unwrap();
    let piles = here.items_at(p(1));
    let bone = data().item_kind("bone").unwrap();
    assert!(piles
        .iter()
        .any(|&(k, n)| k == bone && (3..=5).contains(&n)));
    assert_eq!(piles.len(), 2);
    assert!(piles
        .iter()
        .all(|&(k, _)| k != data().item_kind("meat").unwrap()));
    w.enter_zone("away", Some(empty(data()))).unwrap();
    w.advance_time(3 * 24 * HOUR).unwrap();
    let mut copy = resume_decay(&w, "deer");
    copy.advance_time(8 * 24 * HOUR).unwrap();
    assert!(copy.items_at(p(1)).is_empty());
    let mut next = resume_decay(&copy, "deer");
    next.enter_zone("valley", None).unwrap();
    assert_eq!(next.items_at(p(1)), piles);
    assert_eq!(
        next.instances().collect::<Vec<_>>(),
        here.instances().collect::<Vec<_>>()
    );
    next.advance_time(24 * HOUR).unwrap();
    assert_eq!(next.items_at(p(1)), piles);
    assert_eq!(next.corpses().count(), 0);
    resume_decay(&next, "deer");
}

/// What: new worlds (0.221.0 / `Wave::CURRENT`) evolve half-life monsters at BN's
/// default pace (`2.0x` half-life, 5 max iterations), whereas 0.220.0 worlds keep
/// the legacy CRT pace so existing saves replay identically.
/// Why: `gates::UI_WORLD_SETUP` (= OPEN, wave 14) switches default monster
/// evolution to BN without breaking 0.220.0 and earlier checkpoints.
/// How: advance 40 half-life monsters across 15 days on `Wave::CURRENT` vs
/// `Wave::of_release("0.220.0")`, verify more evolve on 0.220.0 (1.0x) than on
/// 0.221.0 (2.0x), and confirm snapshot save/restore round-trips on both waves.
#[test]
fn default_monster_evolution_follows_bn_only_from_wave_14() {
    let catalog = Catalog::from_json(
        &json!([
            {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
            {"type":"MONSTER","id":"evolved","hp":20,"speed":0,"flags":["IMMOBILE"]},
            {"type":"MONSTER","id":"base","hp":10,"speed":0,"flags":["IMMOBILE"],
             "upgrades":{"half_life":10,"into":"evolved"}}
        ])
        .to_string(),
    )
    .unwrap();
    let run = |wave: crt_core::Wave| {
        let spec: MapSpec = serde_json::from_value(
            json!({"rows":["............................................"],"fill_ter":"t_dirt"}),
        )
        .unwrap();
        let make = || {
            let mut w = World::new(spec.build(&catalog).unwrap(), p(0)).unwrap();
            w.enable_wave(wave).unwrap();
            w.enable_lifecycle(77).unwrap();
            for x in 1..=40_u16 {
                w.spawn_monster(p(x), "base").unwrap();
            }
            w
        };
        let mut w = make();
        w.enter_zone("far", Some(empty(&catalog))).unwrap();
        // 15 days: under legacy 1.0x half_life=10 most evolve; under BN 2.0x (20d) fewer do.
        for _ in 0..15 {
            w.advance_time(24 * HOUR).unwrap();
        }
        w.enter_zone("valley", None).unwrap();
        let evolved = w
            .monsters()
            .iter()
            .filter(|m| m.kind.id() == "evolved")
            .count();
        let snap = w.snapshot().unwrap();
        let bytes = serde_json::to_vec(&snap).unwrap();
        let mut restored = make();
        restored
            .restore_snapshot(&snap, |_| Ok(empty(&catalog)))
            .unwrap();
        assert_eq!(
            serde_json::to_vec(&restored.snapshot().unwrap()).unwrap(),
            bytes
        );
        evolved
    };
    let legacy = run(crt_core::Wave::of_release("0.220.0").unwrap());
    let bn = run(crt_core::Wave::CURRENT);
    assert!(
        legacy > bn && bn > 0,
        "expected legacy 1.0x ({legacy}) > BN 2.0x ({bn}) > 0"
    );
}
