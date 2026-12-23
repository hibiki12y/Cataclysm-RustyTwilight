//! Drive the original mending methods on real physical BN inventory.
use super::*;
use crate::split_armor::older;
use crt_core::crafting::{
    GunMaintenance, GunMaintenance::*, GunRepairDenial, ItemWork, ItemWork::Maintain, RecipeCatalog,
};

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
            let preview = w.gun_maintenance_preview(id, method.clone()).unwrap();
            assert_eq!(w.elapsed_moves(), 0);
            let report = w
                .item_work(recipes(), id, Maintain(method.clone()))
                .unwrap();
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
        .item_work_for(recipes(), id, action.clone(), 329999, &Default::default())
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
        let report = world.item_work(recipes(), id, action.clone()).unwrap();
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
        assert!(world.item_work(recipes(), id, action.clone()).is_err());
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
        assert!(w.item_work(recipes(), id, action.clone()).is_err());
        w.prepare_gun_maintenance().unwrap();
        w.give_starting_item(kind("rag")).unwrap();
        w.give_starting_item(kind("pipe_cleaner")).unwrap();
        let vinegar = bottle(&mut w, "vinegar", 3);
        assert!(w.item_work(recipes(), id, action.clone()).is_err());
        w.give_starting_item(kind("screwdriver")).unwrap();
        assert!(w.item_work(recipes(), id, action.clone()).is_err());
        bottle(&mut w, "vinegar", 1);
        assert!(w.item_work(recipes(), id, Maintain(CleanAndLube)).is_err());
        assert_eq!(w.elapsed_moves(), 0);
        assert_eq!(w.contents(vinegar).unwrap().charges, 3);
        if skill == 0 {
            assert!(w.item_work(recipes(), id, action.clone()).is_err());
            assert_eq!(w.elapsed_moves(), 0);
        } else {
            w.seed_combat(1);
            w.item_work_for(recipes(), id, action.clone(), 25, &Default::default())
                .unwrap();
            assert_eq!(w.work_remaining(id, action.clone()), Some(299975));
            assert_eq!(w.apply(Shoot(Point { x: 4, y: 0 })), Outcome::Fired);
            assert_eq!(w.work_remaining(id, action.clone()), None);
            assert!(w.gun_condition(id).unwrap().blackpowder);
            assert_eq!(w.contents(vinegar).unwrap().charges, 3);
        }
    }
}

// The kit repair of `iuse::gun_repair` and the faults from data.

/// A survivor with `gun` in the hands and `inv` in the pack, from a BN save.
fn shop_on(data: &'static Catalog, gun: Value, mechanics: u8, inv: Value) -> World<'static> {
    let raw = native(gun["typeid"].as_str().unwrap(), json!([]));
    let mut row: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
    row["player"]["skills"] = json!({"mechanics": mechanics});
    row["player"]["weapon"] = gun;
    row["player"]["inv"] = inv;
    // Without room the carried items would lie on the floor.
    row["player"]["worn"] = json!([{"typeid":"duffelbag"}]);
    let save = BnSave::parse(&format!("# version 30\n{row}"), data).unwrap();
    shop_from(data, &save)
}

fn shop_from(data: &'static Catalog, save: &BnSave) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...................."],"fill_ter":"t_floor"}))
            .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w.prepare_gun_reliability().unwrap();
    // The workshop takes the rules of its wave, so the wave comes first.
    w.enable_wave(save.wave().unwrap()).unwrap();
    w.enable_repair_outcomes(7).unwrap();
    w.enable_tailoring_adjustments().unwrap();
    w.prepare_gun_maintenance().unwrap();
    w.import_bn_save(save).unwrap();
    w
}

fn shop(gun: Value, mechanics: u8, inv: Value) -> World<'static> {
    shop_on(data(), gun, mechanics, inv)
}

fn cell(kind: &str, charges: u32) -> Value {
    json!({"typeid":kind,"contents":{"items":[{"typeid":"battery","charges":charges}]}})
}

fn kit(name: &str, charges: u32) -> Value {
    json!([{"typeid":name}, cell("medium_battery_cell", charges)])
}

fn m4(damage: i32) -> Value {
    json!({"typeid":"m4a1","damaged":damage,"contents":{"items":[
        {"typeid":"stanag30","contents":[{"typeid":"223","charges":12}]}]}})
}

fn carried(w: &World<'_>, name: &str) -> u64 {
    let wanted = w.map().catalog().item_kind(name).unwrap();
    w.instances().find(|it| it.kind == wanted).unwrap().id
}

fn dispersion(w: &World<'_>, id: u64, loaded: bool) -> u16 {
    let ammo = data().ammo_stats(kind("223")).filter(|_| loaded);
    w.fitted_gun_stats(id).unwrap().gun_dispersion(ammo)
}

fn saved(w: &mut World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// A carried kit takes a damaged M4A1 one BN step at a time (10 s, 10 s,
/// 5 s), spends its charges from the cell and never uses the dice of the
/// workshop. Checked by damage, time, charges and the dispersion with .223.
#[test]
fn gun_kit_repairs_damage_step_by_step() {
    let mut w = shop(m4(3000), 2, kit("large_repairkit", 500));
    let id = w.weapon_instance().unwrap();
    let power = carried(&w, "medium_battery_cell");
    let before = w.wielded_ranged();
    assert_eq!(dispersion(&w, id, true), 17);
    for (moves, damage, charge, spread) in
        [(1000, 2, 475, 15), (1000, 1, 450, 13), (500, 0, 425, 12)]
    {
        let report = w.item_work(recipes(), id, ItemWork::Repair).unwrap();
        assert_eq!(report.moves, moves);
        assert_eq!(report.skill.as_deref(), Some("mechanics"));
        assert!(report.completed && report.repair.is_none() && report.gun_repair.is_some());
        assert_eq!(w.gun_damage(id), Some(damage));
        assert_eq!(w.battery(power).unwrap().charges, charge);
        assert_eq!(dispersion(&w, id, true), spread);
    }
    assert_eq!(w.wielded_ranged(), before);
    // A pristine gun needs mechanics 8, and the refusal is free.
    let state = saved(&mut w);
    assert_eq!(w.gun_repair_preview(id), Err(GunRepairDenial::Skill(8)));
    assert!(w.item_work(recipes(), id, ItemWork::Repair).is_err());
    assert_eq!(saved(&mut w), state);
    let novice = shop(m4(3000), 1, kit("large_repairkit", 500));
    let id = novice.weapon_instance().unwrap();
    assert_eq!(
        novice.gun_repair_preview(id),
        Err(GunRepairDenial::Skill(2))
    );
}

/// Mechanics 8 accurizes a pristine gun once: 20 s, 30 raw dispersion less.
/// The next damage takes only that level, and the game saves in between.
#[test]
fn gun_kit_accurizes_once_and_the_next_wear_takes_it_back() {
    let setup = || shop(m4(0), 8, kit("large_repairkit", 500));
    let mut w = setup();
    let id = w.weapon_instance().unwrap();
    assert_eq!(
        (dispersion(&w, id, false), dispersion(&w, id, true)),
        (10, 12)
    );
    assert_eq!(w.accurize_dispersion(id), Some([10, 8]));
    let report = w.item_work(recipes(), id, ItemWork::Repair).unwrap();
    assert_eq!(report.moves, 2000);
    assert_eq!(report.consumption.tools[0].count, 25);
    assert!(w.gun_accurized(id));
    assert_eq!(
        (dispersion(&w, id, false), dispersion(&w, id, true)),
        (8, 10)
    );
    assert_eq!(w.gun_repair_preview(id), Err(GunRepairDenial::Best));
    let snapshot = w.snapshot().unwrap();
    let mut resumed = setup();
    resumed
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&mut resumed), saved(&mut w));
    for (damage, spread) in [(0, 10), (1, 12)] {
        assert_eq!(w.damage_weapon(id), Some(false));
        assert_eq!(w.gun_damage(id), Some(damage));
        assert_eq!(dispersion(&w, id, false), spread);
    }
    // A save cannot claim both damage and the fine adjustment.
    let mut forged = serde_json::to_value(&snapshot).unwrap();
    let rows = forged["inventory"]["carried"].as_array_mut().unwrap();
    let row = rows.iter_mut().find(|r| r["object"]["id"] == id).unwrap();
    row["object"]["damage"] = json!(1);
    let forged = serde_json::from_value(forged).unwrap();
    assert!(setup()
        .restore_snapshot(&forged, |_| unreachable!())
        .is_err());
}

/// A shot of a fouled, dry rifle takes the accurized level. The event says so
/// and leaves no damage, and the game saves and reopens right after it. The
/// same event without the flag is refused.
#[test]
fn gun_shot_takes_the_accuracy_and_still_saves() {
    let setup = || {
        let mut gun = m4(-1000);
        gun["item_vars"] = json!({"dirt":"5000"});
        gun["faults"] = json!(["fault_gun_unlubricated"]);
        shop(gun, 8, json!([]))
    };
    let start = setup();
    let id = start.weapon_instance().unwrap();
    assert!(start.gun_accurized(id));
    let mut w = (0..200)
        .find_map(|seed| {
            let mut w = start.clone();
            w.seed_combat(seed);
            let fired = w.apply(Shoot(Point { x: 4, y: 0 })) == Outcome::Fired;
            let lost = w.gun_event().is_some_and(|e| e.accuracy_lost);
            (fired && lost).then_some(w)
        })
        .expect("a shot that wears the gun");
    assert_eq!(w.gun_event().unwrap().damage, 1);
    assert_eq!(w.gun_damage(id), Some(0));
    assert!(!w.gun_accurized(id));
    let snapshot = w.snapshot().unwrap();
    let mut resumed = setup();
    resumed
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&mut resumed), saved(&mut w));
    let mut forged = serde_json::to_value(&snapshot).unwrap();
    let event = forged.pointer_mut("/ranged/gun_event").expect("event");
    event
        .as_object_mut()
        .unwrap()
        .remove("accuracy_lost")
        .unwrap();
    let forged = serde_json::from_value(forged).unwrap();
    assert!(setup()
        .restore_snapshot(&forged, |_| unreachable!())
        .is_err());
}

/// The four BN kits and their costs come from data, a cell that reloads like
/// the medium cell fits, and one cell must hold the whole cost.
#[test]
fn gun_kits_and_cells_come_from_data() {
    let kits: Vec<_> = recipes().gun_kits().collect();
    assert_eq!(
        kits,
        [
            ("fake_gridgunkit", 25),
            ("fake_gridsmallgunkit", 25),
            ("large_repairkit", 25),
            ("small_repairkit", 100)
        ]
    );
    for tool in [
        "fake_gridgunkit",
        "large_repairkit",
        "pipe_cleaner",
        "small_repairkit",
    ] {
        assert!(recipes().gun_cleaner(tool), "{tool}");
    }
    for (charges, ready) in [(100, true), (99, false)] {
        let mut w = shop(m4(1000), 2, kit("small_repairkit", charges));
        let id = w.weapon_instance().unwrap();
        assert_eq!(w.item_work(recipes(), id, ItemWork::Repair).is_ok(), ready);
        let power = carried(&w, "medium_battery_cell");
        assert_eq!(
            w.battery(power).unwrap().charges,
            if ready { 0 } else { 99 }
        );
    }
    let split = json!([{"typeid":"small_repairkit"}, cell("medium_battery_cell", 60),
        cell("medium_battery_cell", 60)]);
    let w = shop(m4(1000), 2, split);
    let denial = w.gun_repair_preview(w.weapon_instance().unwrap());
    assert!(matches!(
        denial,
        Err(GunRepairDenial::NoPower { charges: 100, .. })
    ));
    for other in [
        "medium_plus_battery_cell",
        "medium_disposable_cell",
        "medium_atomic_battery_cell",
    ] {
        let both = json!([{"typeid":"small_repairkit"}, {"typeid":"large_repairkit"},
            cell(other, 100)]);
        let w = shop(m4(1000), 2, both);
        let plan = w.gun_repair_preview(w.weapon_instance().unwrap()).unwrap();
        assert_eq!(
            (plan.kit.as_str(), plan.charges),
            ("large_repairkit", 25),
            "{other}"
        );
    }
}

/// A launcher with `NO_REPAIR` and a bow are refused, and a gun on UPS power
/// that CRT cannot fire is still repaired and saved.
#[test]
fn gun_kit_takes_every_firearm_and_no_other() {
    for (name, denial) in [
        ("AT4", GunRepairDenial::NoRepair),
        ("compbow", GunRepairDenial::NotFirearm),
    ] {
        let w = shop(
            json!({"typeid":name,"damaged":2000}),
            8,
            kit("large_repairkit", 500),
        );
        let id = w.weapon_instance().unwrap();
        assert_eq!(w.gun_repair_preview(id), Err(denial), "{name}");
    }
    let setup = || {
        let gun = json!({"typeid":"emp_gun","damaged":2000});
        shop(gun, 2, kit("large_repairkit", 500))
    };
    let mut w = setup();
    // CRT cannot fire this gun, so the import leaves it in the pack.
    let id = carried(&w, "emp_gun");
    w.item_work(recipes(), id, ItemWork::Repair).unwrap();
    assert_eq!(w.gun_damage(id), Some(1));
    let snapshot = w.snapshot().unwrap();
    let mut resumed = setup();
    resumed
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&mut resumed), saved(&mut w));
}

/// BN keeps accurized guns as negative damage and, in older saves, `damage`
/// in whole steps, which wins. Unknown fault ids are dropped with a warning.
#[test]
fn gun_import_reads_negative_and_old_damage_and_faults() {
    for (fields, accurized, damage) in [
        (json!({"damaged":-1000}), true, 0),
        (json!({"damaged":-1}), true, 0),
        (json!({"damaged":4000}), false, 4),
        (json!({"damaged":1000,"damage":2.0}), false, 2),
        (json!({"damage":9.0}), false, 4),
        (json!({"damage":-1.0}), true, 0),
    ] {
        let mut gun = fields.clone();
        gun["typeid"] = json!("m4a1");
        let w = shop(gun, 0, json!([]));
        let id = w.weapon_instance().unwrap();
        assert_eq!(w.gun_accurized(id), accurized, "{fields}");
        assert_eq!(w.gun_damage(id), Some(damage), "{fields}");
    }
    let raw = native("m4a1", json!([]));
    let mut row: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
    row["player"]["weapon"]["faults"] = json!(["fault_of_a_lost_mod", "fault_gun_dirt"]);
    let save = BnSave::parse(&format!("# version 30\n{row}"), data()).unwrap();
    assert!(save.warnings().contains("Unknown gun faults were omitted."));
    let w = shop_from(data(), &save);
    let id = w.weapon_instance().unwrap();
    assert_eq!(
        w.faults_of(id).into_iter().collect::<Vec<_>>(),
        ["fault_gun_dirt"]
    );
}

/// Faults are apart from the amount of dirt. Each of BN's odd combinations
/// loads and saves, and mending the blackpowder keeps the dirt fault.
#[test]
fn gun_faults_are_kept_apart_from_dirt() {
    let setup = || {
        let gun = json!({"typeid":"pneumatic_shotgun","item_vars":{"dirt":"185"},
            "faults":["fault_gun_blackpowder","fault_gun_dirt","fault_gun_chamber_spent"]});
        let inv = json!([{"typeid":"pipe_cleaner"},{"typeid":"screwdriver"},{"typeid":"rag"}]);
        shop(gun, 1, inv)
    };
    let mut w = setup();
    let id = w.weapon_instance().unwrap();
    let all = [
        "fault_gun_blackpowder",
        "fault_gun_chamber_spent",
        "fault_gun_dirt",
    ];
    assert_eq!(w.faults_of(id).into_iter().collect::<Vec<_>>(), all);
    let snapshot = w.snapshot().unwrap();
    let mut resumed = setup();
    resumed
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&mut resumed), saved(&mut w));
    bottle(&mut w, "vinegar", 4);
    w.item_work(recipes(), id, Maintain(CleanBlackpowder))
        .unwrap();
    assert_eq!(
        w.faults_of(id).into_iter().collect::<Vec<_>>(),
        ["fault_gun_chamber_spent", "fault_gun_dirt"]
    );
    assert_eq!(w.gun_condition(id).unwrap().dirt, 0);
}

/// The game data with one more file, which adds a fault with two methods.
/// The copy is removed after the recipes have been read from it.
fn modded() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("crt-gun-faults-{}", std::process::id()));
        let json = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        copy_tree(&json, &dir);
        let fault = json!([{"type":"fault","id":"test_loose_sight",
        "name":{"str":"Loose sight"},"description":"The sight wobbles.",
        "mending_methods":[
            {"id":"tighten","name":"Tighten the sight","success_msg":"You tighten the %s.",
                "time":"10 s"},
            {"id":"reseat","success_msg":"You reseat the %s.","time":"1 m",
                "skills":[{"id":"mechanics","level":3}],
                "requirements":{"components":[[["rag",1]]]},
                "turns_into":"fault_gun_unlubricated"}
        ]}]);
        std::fs::write(dir.join("zz_test_faults.json"), fault.to_string()).unwrap();
        // A gun whose damage starts at 0, so nothing can accurize it.
        let gun = json!([{"type":"GUN","id":"test_plain_rifle","copy-from":"m4a1",
            "name":{"str":"plain rifle"},"damage_states":[0,6]}]);
        std::fs::write(dir.join("zz_test_gun.json"), gun.to_string()).unwrap();
        let data = Catalog::load(&dir).unwrap();
        data.recipe_catalog().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        data
    })
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn loose() -> GunMaintenance {
    GunMaintenance::of("test_loose_sight", "tighten")
}

/// A mod's fault and methods are listed without code, their fault survives
/// the import and the save, and a job on one can be paused and finished.
#[test]
fn gun_faults_of_a_mod_are_listed_saved_and_mended() {
    let setup = || {
        let gun = json!({"typeid":"m4a1","item_vars":{"dirt":"185"},
            "faults":["test_loose_sight"]});
        shop_on(modded(), gun, 3, json!([{"typeid":"rag"}]))
    };
    let mut w = setup();
    let id = w.weapon_instance().unwrap();
    let listed: Vec<_> = w
        .gun_maintenance_options(id)
        .into_iter()
        .map(|(m, s)| (m.fault().to_owned(), m.method_id().to_owned(), s.moves))
        .collect();
    let loose_rows: Vec<_> = listed
        .iter()
        .filter(|r| r.0 == "test_loose_sight")
        .map(|r| (r.1.as_str(), r.2))
        .collect();
    assert_eq!(loose_rows, [("reseat", 6000), ("tighten", 1000)]);
    let recipes = modded().recipe_catalog().unwrap();
    let data = recipes.fault_method(&loose()).unwrap();
    assert_eq!(
        (
            data.name.as_str(),
            data.description.as_str(),
            data.success.as_str()
        ),
        (
            "Tighten the sight",
            "The sight wobbles.",
            "You tighten the %s."
        )
    );
    w.item_work_for(recipes, id, Maintain(loose()), 400, &Default::default())
        .unwrap();
    assert_eq!(w.work_remaining(id, Maintain(loose())), Some(600));
    let snapshot = w.snapshot().unwrap();
    let mut resumed = setup();
    resumed
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    for world in [&mut w, &mut resumed] {
        let report = world.item_work(recipes, id, Maintain(loose())).unwrap();
        assert!(report.completed);
        assert!(!world.faults_of(id).contains("test_loose_sight"));
        assert_eq!(world.gun_condition(id).unwrap().dirt, 185);
    }
    assert_eq!(saved(&mut w), saved(&mut resumed));
    // The other method leaves the gun dry and uses the rag.
    let mut w = setup();
    let other = GunMaintenance::of("test_loose_sight", "reseat");
    w.item_work(recipes, id, Maintain(other)).unwrap();
    assert!(w.gun_condition(id).unwrap().unlubricated);
    // Without the mod the save names a fault that nothing defines.
    let gun = json!({"typeid":"m4a1"});
    let mut plain = shop(gun, 3, json!([{"typeid":"rag"}]));
    assert!(plain
        .restore_snapshot(&snapshot, |_| unreachable!())
        .is_err());
}

/// A fault of a fitted part stays on that part, and mending clears the gun
/// and each part that still has it, never a part that was taken off.
#[test]
fn gun_part_faults_stay_on_the_part() {
    let setup = || {
        let part = |name| json!({"typeid":name,"faults":["test_loose_sight"]});
        let gun = json!({"typeid":"m4a1","contents":{"items":[
            part("red_dot_sight"), part("grip")]}});
        shop_on(
            modded(),
            gun,
            3,
            json!([{"typeid":"rag"}, {"typeid":"rag"}]),
        )
    };
    let recipes = modded().recipe_catalog().unwrap();
    let mut w = setup();
    let id = w.weapon_instance().unwrap();
    let parts: Vec<u64> = w.gun_mods(id).map(|p| p.0).collect();
    assert_eq!(parts.len(), 2);
    assert!(w.faults_of(id).is_empty());
    assert!(w.gun_maintenance_options(id).iter().any(|o| o.0 == loose()));
    let snapshot = w.snapshot().unwrap();
    let mut resumed = setup();
    resumed
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&mut resumed), saved(&mut w));
    // Interrupted: the gun has a copy, the parts keep theirs.
    w.item_work_for(recipes, id, Maintain(loose()), 100, &Default::default())
        .unwrap();
    for item in [id, parts[0], parts[1]] {
        assert!(w.faults_of(item).contains("test_loose_sight"));
    }
    let removed = w.apply(RemoveGunMod(parts[0]));
    assert!(matches!(removed, Outcome::GunModRemoved(_)));
    w.item_work(recipes, id, Maintain(loose())).unwrap();
    assert!(w.faults_of(id).is_empty() && w.faults_of(parts[1]).is_empty());
    assert!(w.faults_of(parts[0]).contains("test_loose_sight"));
    // A paid method on the gun and both parts takes its material once.
    let mut w = setup();
    let rags = |w: &World<'_>| w.instances().filter(|it| it.kind == kind("rag")).count();
    assert_eq!(rags(&w), 2);
    let reseat = GunMaintenance::of("test_loose_sight", "reseat");
    w.item_work(recipes, id, Maintain(reseat)).unwrap();
    assert_eq!(rags(&w), 1);
    assert!(parts
        .iter()
        .all(|&part| !w.faults_of(part).contains("test_loose_sight")));
}

/// A cleaning tool opens the list of the wielded gun with a fault, else of the
/// first carried one, and nothing without such a gun.
#[test]
fn gun_cleaning_tools_find_a_gun() {
    let dirty = json!({"typeid":"m4a1","item_vars":{"dirt":"185"}});
    let inv = json!([{"typeid":"pipe_cleaner"}, {"typeid":"screwdriver"}, dirty.clone()]);
    let w = shop(dirty.clone(), 0, inv.clone());
    let tool = carried(&w, "pipe_cleaner");
    assert_eq!(w.gun_to_clean(tool), w.weapon_instance());
    assert_eq!(w.gun_to_clean(carried(&w, "screwdriver")), None);
    let w = shop(json!({"typeid":"m4a1"}), 0, inv);
    let other = w.gun_to_clean(carried(&w, "pipe_cleaner")).unwrap();
    assert_ne!(Some(other), w.weapon_instance());
    let w = shop(
        json!({"typeid":"m4a1"}),
        0,
        json!([{"typeid":"pipe_cleaner"}]),
    );
    let tool = carried(&w, "pipe_cleaner");
    assert!(w.gun_cleaner(tool) && w.gun_to_clean(tool).is_none());
}

/// An import of an earlier release keeps its rules: no kit repair, only the
/// six methods, and the new state of a current import is refused.
#[test]
fn gun_upkeep_stays_out_of_an_earlier_release() {
    let raw = native("m4a1", json!([]));
    let mut row: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
    row["player"]["skills"] = json!({"mechanics": 8});
    row["player"]["worn"] = json!([{"typeid":"duffelbag"}]);
    row["player"]["weapon"]["damaged"] = json!(2000);
    row["player"]["weapon"]["item_vars"] = json!({"dirt":"185"});
    row["player"]["inv"] = kit("large_repairkit", 500);
    let old = |row: &Value| {
        let save = BnSave::parse(&format!("# version 30\n{row}"), data()).unwrap();
        let mut import = serde_json::to_value(&save).unwrap();
        older::rewind(&mut import, "0.209.0");
        serde_json::from_value::<BnSave>(import).unwrap()
    };
    let mut w = shop_from(data(), &old(&row));
    let id = w.weapon_instance().unwrap();
    assert!(w.gun_repair_preview(id).is_err() && !w.gun_upkeep());
    assert!(w.item_work(recipes(), id, ItemWork::Repair).is_err());
    let methods: Vec<_> = w
        .gun_maintenance_options(id)
        .into_iter()
        .map(|o| o.0)
        .collect();
    assert_eq!(methods, [Clean, CleanAndLube]);
    assert_eq!(w.elapsed_moves(), 0);
    for (field, value) in [
        ("damaged", json!(-1000)),
        ("faults", json!(["fault_gun_clogged"])),
    ] {
        let mut row = row.clone();
        row["player"]["weapon"][field] = value;
        assert!(old(&row).validate().is_err(), "{field}");
    }
}

/// Rust takes the accurized level before it damages a gun, and the game saves
/// and reopens right after it. An accurized flintlock lies in the pack of a
/// survivor who wades in salt water.
#[test]
fn gun_rust_takes_the_accuracy_and_still_saves() {
    let setup = || {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":[".........."],"fill_ter":"t_swater_dp"}))
                .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
        w.prepare_gun_mods().unwrap();
        w.prepare_advanced_gun_mods().unwrap();
        w.prepare_burst_fire().unwrap();
        w.prepare_gun_reliability().unwrap();
        w.enable_repair_outcomes(7).unwrap();
        w.enable_tailoring_adjustments().unwrap();
        w.prepare_gun_maintenance().unwrap();
        w.prepare_gun_wear().unwrap();
        let raw = native("m4a1", json!([]));
        let mut row: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
        row["player"]["worn"] = json!([{"typeid":"duffelbag"}]);
        row["player"]["inv"] = json!([{"typeid":"pistol_flintlock","damaged":-1000}]);
        let save = BnSave::parse(&format!("# version 30\n{row}"), data()).unwrap();
        w.import_bn_save(&save).unwrap();
        w.enable_mobility(5).unwrap();
        w
    };
    let mut w = setup();
    let id = carried(&w, "pistol_flintlock");
    assert!(w.gun_accurized(id));
    w.seed_combat(1229);
    assert_eq!(w.apply(Step(crt_core::Direction::East)), Outcome::Moved);
    assert_eq!(w.last_rust(), [id]);
    assert!(!w.gun_accurized(id));
    assert_eq!(w.gun_damage(id), Some(0));
    let snapshot = w.snapshot().unwrap();
    let mut resumed = setup();
    resumed
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&mut resumed), saved(&mut w));
}

/// A part that BN builds into a gun has no identity in CRT, so its fault is
/// imported onto the gun, where mending finds it.
#[test]
fn gun_built_in_part_faults_reach_the_gun() {
    let gun = json!({"typeid":"famas","contents":{"items":[
        {"typeid":"bipod","faults":["fault_gun_clogged"]}]}});
    let w = shop(gun, 3, json!([]));
    let id = w.weapon_instance().unwrap();
    assert!(w.faults_of(id).contains("fault_gun_clogged"));
}

/// BN writes "faulty" for a fault that is not SILENT, and not when any of
/// the faults is silent.
#[test]
fn gun_faulty_follows_the_silent_flag() {
    for (faults, faulty) in [
        (json!(["fault_gun_unlubricated"]), true),
        (json!(["fault_gun_dirt"]), false),
        (
            json!(["fault_gun_unlubricated", "fault_gun_blackpowder"]),
            false,
        ),
        (json!([]), false),
    ] {
        let w = shop(json!({"typeid":"m4a1","faults":faults}), 0, json!([]));
        assert_eq!(
            w.gun_faulty(w.weapon_instance().unwrap()),
            faulty,
            "{faults}"
        );
    }
}

/// A save cannot give a fitted part the fine adjustment of a gun.
#[test]
fn gun_fitted_part_cannot_be_accurized() {
    let gun = json!({"typeid":"m4a1","contents":{"items":[{"typeid":"red_dot_sight"}]}});
    let raw = native("m4a1", json!([]));
    let mut row: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
    row["player"]["weapon"] = gun;
    let save = BnSave::parse(&format!("# version 30\n{row}"), data()).unwrap();
    save.validate().unwrap();
    let mut forged = serde_json::to_value(&save).unwrap();
    assert!(forge_part(&mut forged), "no fitted part in the import");
    let forged: BnSave = serde_json::from_value(forged).unwrap();
    assert!(forged.validate().is_err());
}

fn forge_part(value: &mut Value) -> bool {
    match value {
        Value::Object(map) => {
            if let Some(part) = map.get_mut("gun_mods").and_then(|m| m.get_mut(0)) {
                part["alterations"] = json!({"fitted":false,"reinforced":true});
                return true;
            }
            map.values_mut().any(forge_part)
        }
        Value::Array(list) => list.iter_mut().any(forge_part),
        _ => false,
    }
}

/// The fine adjustment is no tailoring: a workshop without it accurizes a
/// gun and reopens the save.
#[test]
fn gun_accurizes_without_the_tailoring_rules() {
    let setup = || {
        let raw = native("m4a1", json!([]));
        let mut row: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
        row["player"]["skills"] = json!({"mechanics": 8});
        row["player"]["worn"] = json!([{"typeid":"duffelbag"}]);
        row["player"]["inv"] = kit("large_repairkit", 500);
        let save = BnSave::parse(&format!("# version 30\n{row}"), data()).unwrap();
        let mut w = fresh();
        w.prepare_advanced_gun_mods().unwrap();
        w.prepare_burst_fire().unwrap();
        w.prepare_gun_reliability().unwrap();
        w.enable_repair_outcomes(7).unwrap();
        w.prepare_gun_maintenance().unwrap();
        w.import_bn_save(&save).unwrap();
        w
    };
    let mut w = setup();
    let id = w.weapon_instance().unwrap();
    w.item_work(recipes(), id, ItemWork::Repair).unwrap();
    assert!(w.gun_accurized(id));
    let snapshot = w.snapshot().unwrap();
    let mut resumed = setup();
    resumed
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&mut resumed), saved(&mut w));
}

/// `damage_states` from 0 leaves a whole gun at its best, and its own upper
/// limit holds.
#[test]
fn gun_damage_limits_come_from_the_type() {
    let gun = json!({"typeid":"test_plain_rifle"});
    let w = shop_on(modded(), gun, 8, kit("large_repairkit", 500));
    let id = w.weapon_instance().unwrap();
    assert_eq!(w.gun_repair_preview(id), Err(GunRepairDenial::Best));
    let kind = modded().item_kind("test_plain_rifle").unwrap();
    assert_eq!(w.gun_damage_limit(kind), Some(6));
}

/// A survivor in the dark takes BN's longer time, and one who is under water
/// is refused without cost.
#[test]
fn gun_kit_repair_heeds_darkness_and_water() {
    let mut w = shop(m4(3000), 2, kit("large_repairkit", 500));
    w.enable_senses(crt_core::Calendar::new(0, 0, 30).unwrap())
        .unwrap();
    let id = w.weapon_instance().unwrap();
    let report = w.item_work(recipes(), id, ItemWork::Repair).unwrap();
    assert!(report.moves >= 3000, "{}", report.moves);

    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[".........."],"fill_ter":"t_water_cube"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w.prepare_gun_reliability().unwrap();
    // The workshop takes the rules of its wave, so the wave comes first.
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    w.enable_repair_outcomes(7).unwrap();
    w.prepare_gun_maintenance().unwrap();
    let raw = native("m4a1", json!([]));
    let mut row: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
    row["player"]["skills"] = json!({"mechanics": 8});
    let save = BnSave::parse(&format!("# version 30\n{row}"), data()).unwrap();
    w.import_bn_save(&save).unwrap();
    w.enable_mobility(5).unwrap();
    let id = w.weapon_instance().unwrap();
    assert!(w.oxygen().is_some(), "the survivor is not diving");
    assert_eq!(w.gun_repair_preview(id), Err(GunRepairDenial::Underwater));
}

/// Paused mending of a gun that lies on a parked map is saved and reopens.
#[test]
fn gun_maintenance_on_a_parked_map_restores() {
    let elsewhere = || {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
        World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap()
    };
    let setup = || {
        let gun = json!({"typeid":"m4a1","item_vars":{"dirt":"185"}});
        shop(
            gun,
            1,
            json!([{"typeid":"pipe_cleaner"}, {"typeid":"screwdriver"}, {"typeid":"rag"}]),
        )
    };
    let mut w = setup();
    let id = w.weapon_instance().unwrap();
    bottle(&mut w, "vinegar", 4);
    assert!(matches!(
        w.apply(crt_core::Action::Drop {
            id,
            count: 1,
            position: Point { x: 1, y: 0 }
        }),
        Outcome::Dropped(_)
    ));
    w.item_work_for(recipes(), id, Maintain(Clean), 100, &Default::default())
        .unwrap();
    w.enter_zone("arsenal", Some(elsewhere())).unwrap();
    let snapshot = w.snapshot().unwrap();
    let mut resumed = setup();
    resumed
        .restore_snapshot(&snapshot, |_| Ok(elsewhere()))
        .unwrap();
    assert_eq!(saved(&mut resumed), saved(&mut w));
}

/// Reinforced armour that rust takes back to plain saves and reopens.
#[test]
fn gun_rust_on_reinforced_armour_still_saves() {
    let setup = || {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":[".........."],"fill_ter":"t_swater_dp"}))
                .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
        w.prepare_gun_mods().unwrap();
        w.prepare_advanced_gun_mods().unwrap();
        w.prepare_burst_fire().unwrap();
        w.prepare_gun_reliability().unwrap();
        w.enable_repair_outcomes(7).unwrap();
        w.enable_tailoring_adjustments().unwrap();
        w.prepare_gun_maintenance().unwrap();
        w.prepare_gun_wear().unwrap();
        let raw = native("m4a1", json!([]));
        let mut row: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
        row["player"]["worn"] = json!([{"typeid":"duffelbag"}]);
        row["player"]["inv"] = json!([{"typeid":"armguard_metal","damaged":-1000}]);
        let save = BnSave::parse(&format!("# version 30\n{row}"), data()).unwrap();
        w.import_bn_save(&save).unwrap();
        w.enable_mobility(5).unwrap();
        w
    };
    let start = setup();
    let id = carried(&start, "armguard_metal");
    let mut w = (0..5000)
        .find_map(|seed| {
            let mut w = start.clone();
            w.seed_combat(seed);
            w.apply(Step(crt_core::Direction::East));
            w.last_rust().contains(&id).then_some(w)
        })
        .expect("a step that rusts the armour");
    let snapshot = w.snapshot().unwrap();
    let mut resumed = setup();
    resumed
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&mut resumed), saved(&mut w));
}

/// A kit repair that BN botches to destruction is not part of this; a bow or
/// crossbow that breaks under the ordinary tools drops its bolt first and
/// takes its removable lever with it, as BN does.
#[test]
fn gun_destroyed_crossbow_spills_its_bolt() {
    let setup = |seed| {
        let raw = native("m4a1", json!([]));
        let mut row: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
        row["player"]["worn"] = json!([{"typeid":"duffelbag"}]);
        row["player"]["weapon"] = json!({"typeid":"crossbow","damaged":4000,
            "contents":{"items":[{"typeid":"bolt_wood","charges":1},{"typeid":"crossbow_lever"}]}});
        row["player"]["inv"] = json!([cell("medium_battery_cell", 0), {"typeid":"misc_repairkit",
            "charges":200}, {"typeid":"splinter","charges":20}]);
        row["player"]["inv"].as_array_mut().unwrap().remove(0);
        let save = BnSave::parse(&format!("# version 30\n{row}"), data()).unwrap();
        let mut w = fresh();
        w.prepare_advanced_gun_mods().unwrap();
        w.prepare_burst_fire().unwrap();
        w.prepare_gun_reliability().unwrap();
        // The workshop takes the rules of its wave, so the wave comes first.
        w.enable_wave(save.wave().unwrap()).unwrap();
        w.enable_repair_outcomes(seed).unwrap();
        w.prepare_gun_maintenance().unwrap();
        w.import_bn_save(&save).unwrap();
        w
    };
    let bolts = |w: &World<'_>| {
        w.instances()
            .filter(|it| it.kind == kind("bolt_wood"))
            .count()
    };
    let (seed, w) = (0..500)
        .find_map(|seed| {
            let mut w = setup(seed);
            let id = w.weapon_instance().unwrap();
            assert_eq!(bolts(&w), 0);
            w.item_work(recipes(), id, ItemWork::Repair).unwrap();
            w.instance(id).is_none().then_some((seed, w))
        })
        .expect("a repair that destroys the crossbow");
    assert_eq!(bolts(&w), 1);
    assert!(w.instances().all(|it| it.kind != kind("crossbow_lever")));
    let mut w = w;
    let snapshot = w.snapshot().unwrap();
    let mut resumed = setup(seed);
    resumed
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&mut resumed), saved(&mut w));
}

/// A campaign of an earlier release with a paused cleaning opens with data
/// that has one more fault and more methods, offers what it offered before
/// and spends the same.
#[test]
fn gun_old_workshop_opens_with_more_methods() {
    let setup = |data: &'static Catalog| {
        let raw = native("m4a1", json!([]));
        let mut row: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
        row["player"]["skills"] = json!({"mechanics": 1});
        row["player"]["worn"] = json!([{"typeid":"duffelbag"}]);
        row["player"]["weapon"]["item_vars"] = json!({"dirt":"185"});
        row["player"]["inv"] =
            json!([{"typeid":"pipe_cleaner"}, {"typeid":"screwdriver"}, {"typeid":"rag"}]);
        let save = BnSave::parse(&format!("# version 30\n{row}"), data).unwrap();
        let mut import = serde_json::to_value(&save).unwrap();
        older::rewind(&mut import, "0.209.0");
        shop_from(data, &serde_json::from_value(import).unwrap())
    };
    let mut w = setup(data());
    let id = w.weapon_instance().unwrap();
    bottle(&mut w, "vinegar", 4);
    w.item_work_for(recipes(), id, Maintain(Clean), 100, &Default::default())
        .unwrap();
    let snapshot = w.snapshot().unwrap();
    let mut grown = setup(modded());
    grown
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    let methods: Vec<_> = grown
        .gun_maintenance_options(id)
        .into_iter()
        .map(|o| o.0)
        .collect();
    assert_eq!(methods, [Clean, CleanAndLube]);
    let recipes = modded().recipe_catalog().unwrap();
    let report = grown.item_work(recipes, id, Maintain(Clean)).unwrap();
    assert!(report.completed);
    assert_eq!(report.consumption.components.len(), 2);
}
