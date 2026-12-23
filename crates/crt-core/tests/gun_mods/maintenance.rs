//! Drive the original mending methods on real physical BN inventory.
use super::*;
use crt_core::crafting::{GunMaintenance::*, ItemWork::Maintain, RecipeCatalog};

fn recipes() -> &'static RecipeCatalog {
    data().recipe_catalog().unwrap()
}

fn bench(gun: &str, faults: &[&str], skill: u8) -> World<'static> {
    let raw = native(gun, json!([]));
    let mut row: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
    let player = &mut row["player"];
    player["skills"] = json!({"mechanics": skill});
    player["weapon"]["item_vars"] = json!({"dirt":"185"});
    player["weapon"]["faults"] = json!(faults);
    if gun == "m4a1" {
        player["weapon"]["contents"] =
            json!({"items":[{"typeid":"stanag30","contents":[{"typeid":"bp_223","charges":12}]}]});
    }
    let save = BnSave::parse(&format!("# version 30\n{row}"), data()).unwrap();
    let mut w = fresh();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w.prepare_gun_reliability().unwrap();
    // The workshop takes the rules of its wave, so the wave comes first.
    w.enable_wave(save.wave().unwrap()).unwrap();
    w.enable_repair_outcomes(7).unwrap();
    w.import_bn_save(&save).unwrap();
    w
}

fn bottle(w: &mut World<'_>, liquid: &str, charges: u16) -> u64 {
    let id = w
        .place_single_by_id(Point { x: 2, y: 0 }, "bottle_plastic")
        .unwrap();
    w.place_liquid(id, kind(liquid), charges).unwrap();
    id
}

/// Compare the six native methods with a real rifle and a pneumatic gun.
/// The two bottles and reusable tools must survive with their original ids.
#[test]
fn gun_maintenance_matches_native_costs_materials_and_lubrication() {
    for gun in ["m4a1", "pneumatic_shotgun"] {
        for (method, fault, clean, lube) in [
            (Clean, "fault_gun_dirt", true, false),
            (CleanAndLube, "fault_gun_dirt", true, true),
            (CleanBlackpowder, "fault_gun_blackpowder", true, false),
            (CleanBlackpowderAndLube, "fault_gun_blackpowder", true, true),
            (Lubricate, "fault_gun_unlubricated", false, true),
            (Eject, "fault_gun_chamber_spent", false, false),
        ] {
            if gun == "pneumatic_shotgun" && method == Eject {
                continue;
            }
            let mut faults = vec![fault];
            if clean && lube {
                faults.push("fault_gun_unlubricated");
            }
            let mut w = bench(gun, &faults, u8::from(method != Eject));
            w.prepare_gun_maintenance().unwrap();
            let id = w.weapon_instance().unwrap();
            let before = w.wielded_ranged();
            let tool = w.give_starting_item(kind("screwdriver")).unwrap();
            let brush = w.give_starting_item(kind("pipe_cleaner")).unwrap();
            let rag = w.give_starting_item(kind("rag")).unwrap();
            let vinegar = bottle(&mut w, "vinegar", 5);
            let oil = bottle(&mut w, "cooking_oil", 2);
            let preview = w.gun_maintenance_preview(id, method).unwrap();
            assert_eq!(w.elapsed_moves(), 0);
            let report = w.item_work(recipes(), id, Maintain(method)).unwrap();
            assert!(report.completed);
            assert_eq!(
                report.moves,
                if method == Eject {
                    100
                } else if clean && lube {
                    330000
                } else {
                    300000
                }
            );
            assert_eq!(report.consumption, preview);
            assert!(w.instance(tool).is_some() && w.instance(brush).is_some());
            assert_eq!(w.instance(rag).is_some(), method == Eject);
            assert_eq!(
                w.contents(vinegar).unwrap().charges,
                if clean { 1 } else { 5 }
            );
            assert_eq!(w.contents(oil).unwrap().charges, if lube { 1 } else { 2 });
            assert_eq!(w.wielded_ranged(), before);
            let state = w.gun_condition(id).unwrap();
            assert_eq!(state.unlubricated, clean && !lube && gun == "m4a1");
            assert_eq!(state.dirt, if clean { 0 } else { 185 });
            assert!(!state.blackpowder && !state.spent);
            assert!(!method.applies(state));
        }
    }
}

/// Save halfway, resume at the original work site and consume a split
/// solvent amount only on the last move. Reject changed rules and faults.
#[test]
fn gun_maintenance_resumes_with_accessible_alternatives_and_no_duplicate_spend() {
    let setup = || {
        let mut w = bench(
            "m4a1",
            &["fault_gun_blackpowder", "fault_gun_chamber_spent"],
            1,
        );
        w.prepare_gun_maintenance().unwrap();
        w
    };
    let mut w = setup();
    let id = w.weapon_instance().unwrap();
    let action = Maintain(CleanBlackpowderAndLube);
    let tool = w.give_starting_item(kind("small_repairkit")).unwrap();
    w.give_starting_item(kind("screwdriver")).unwrap();
    let cloth = w.give_starting_item(kind("felt_patch")).unwrap();
    let a = bottle(&mut w, "vinegar", 1);
    let b = bottle(&mut w, "vinegar", 3);
    let oil = bottle(&mut w, "cooking_oil", 1);
    let report = w
        .item_work_for(recipes(), id, action, 329999, &Default::default())
        .unwrap();
    assert_eq!(report.remaining, Some(1));
    assert!(!report.completed && report.consumption.components.is_empty());
    assert_eq!(w.contents(oil).unwrap().charges, 1);
    let snapshot = w.snapshot().unwrap();
    let mut resumed = setup();
    resumed
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    for world in [&mut w, &mut resumed] {
        let report = world.item_work(recipes(), id, action).unwrap();
        assert!(report.completed && report.moves == 1);
        assert!(world.instance(tool).is_some() && world.instance(cloth).is_none());
        for vessel in [a, b, oil] {
            assert!(world.instance(vessel).is_some() && world.contents(vessel).is_none());
        }
        let state = world.gun_condition(id).unwrap();
        assert_eq!(
            state,
            crt_core::GunCondition {
                spent: true,
                ..Default::default()
            }
        );
        assert!(world.item_work(recipes(), id, action).is_err());
        assert_eq!(world.elapsed_moves(), 330000);
    }
    assert_eq!(
        serde_json::to_value(w.snapshot().unwrap()).unwrap(),
        serde_json::to_value(resumed.snapshot().unwrap()).unwrap()
    );
    for field in ["maintenance", "job"] {
        let mut damaged = serde_json::to_value(&snapshot).unwrap();
        let work = &mut damaged["inventory"]["workshop"];
        assert!(work[field].is_object() || work[field].is_number());
        if field == "job" {
            work[field]["action"] = json!(Maintain(CleanAndLube));
        } else {
            work[field] = json!(0);
        }
        assert!(setup()
            .restore_snapshot(
                &serde_json::from_value(damaged).unwrap(),
                |_| unreachable!()
            )
            .is_err());
    }
}

/// Check the rule gate, skill, tool and solvent separately. Rejected work
/// stays free and a subsequent shot invalidates an unfinished cleaning job.
#[test]
fn gun_maintenance_rejects_missing_requirements_and_interrupts_when_fired() {
    for skill in [0, 1] {
        let mut w = bench("m4a1", &["fault_gun_dirt"], skill);
        let id = w.weapon_instance().unwrap();
        let action = Maintain(Clean);
        assert!(w.gun_maintenance_options(id).is_empty());
        assert!(w.item_work(recipes(), id, action).is_err());
        w.prepare_gun_maintenance().unwrap();
        w.give_starting_item(kind("rag")).unwrap();
        w.give_starting_item(kind("pipe_cleaner")).unwrap();
        let vinegar = bottle(&mut w, "vinegar", 3);
        assert!(w.item_work(recipes(), id, action).is_err());
        w.give_starting_item(kind("screwdriver")).unwrap();
        assert!(w.item_work(recipes(), id, action).is_err());
        bottle(&mut w, "vinegar", 1);
        assert!(w.item_work(recipes(), id, Maintain(CleanAndLube)).is_err());
        assert_eq!(w.elapsed_moves(), 0);
        assert_eq!(w.contents(vinegar).unwrap().charges, 3);
        if skill == 0 {
            assert!(w.item_work(recipes(), id, action).is_err());
            assert_eq!(w.elapsed_moves(), 0);
        } else {
            w.seed_combat(1);
            w.item_work_for(recipes(), id, action, 25, &Default::default())
                .unwrap();
            assert_eq!(w.work_remaining(id, action), Some(299975));
            assert_eq!(w.apply(Shoot(Point { x: 4, y: 0 })), Outcome::Fired);
            assert_eq!(w.work_remaining(id, action), None);
            assert!(w.gun_condition(id).unwrap().blackpowder);
            assert_eq!(w.contents(vinegar).unwrap().charges, 3);
        }
    }
}
