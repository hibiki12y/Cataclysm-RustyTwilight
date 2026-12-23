//! BN's obsolete fault "Dusty": only a save holds it, and only wiping ends it.
use super::*;
use crt_core::crafting::{GunMaintenance, GunMaintenance::*, ItemWork::Maintain, RecipeCatalog};

const DUSTY: &str = "fault_gun_clogged";

fn recipes() -> &'static RecipeCatalog {
    data().recipe_catalog().unwrap()
}

/// An import with this object in the hands of a survivor with no skill.
fn held(weapon: Value) -> String {
    let raw = native("m4a1", json!([]));
    let mut row: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
    row["player"]["weapon"] = weapon;
    format!("# version 30\n{row}")
}

fn gun(id: &str, faults: &[&str], contents: Value) -> Value {
    json!({"typeid":id,"faults":faults,"contents":{"items":contents}})
}

/// A new world with gun maintenance that has imported the save.
fn bench(raw: &str) -> World<'static> {
    let save = BnSave::parse(raw, data()).unwrap();
    let mut w = fresh();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w.prepare_gun_reliability().unwrap();
    w.enable_repair_outcomes(7).unwrap();
    w.import_bn_save(&save).unwrap();
    w.prepare_gun_maintenance().unwrap();
    w
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn restore(raw: &str, snapshot: &Value) -> anyhow::Result<World<'static>> {
    let mut w = bench(raw);
    w.restore_snapshot(
        &serde_json::from_value(snapshot.clone())?,
        |_| unreachable!(),
    )?;
    Ok(w)
}

fn has(w: &World<'_>, id: u64) -> bool {
    w.item_state(id).is_some_and(|s| s.faults.contains(DUSTY))
}

fn options(w: &World<'_>, id: u64) -> Vec<GunMaintenance> {
    w.gun_maintenance_options(id).iter().map(|o| o.0).collect()
}

/// The id of the imported item. BN lets no one wield a gun that CRT cannot
/// fire, so it need not be in the hands.
fn physical(w: &World<'_>, name: &str) -> u64 {
    w.instances().find(|it| it.kind == kind(name)).unwrap().id
}

fn only_wiped(w: &mut World<'_>, id: u64) {
    let report = w.item_work(recipes(), id, Maintain(Wipe)).unwrap();
    assert!(report.completed && !w.dusty(id));
    assert_eq!(report.moves, 100);
}

/// Import the fault on a pistol, on its sight and on both. Each physical item
/// keeps exactly its own fault, opening the menu changes nothing, a sight that
/// is taken off stays dusty, and one wipe ends both faults.
#[test]
fn dust_stays_on_the_item_that_bn_saved_it_on() {
    for (on_gun, on_sight) in [(true, false), (false, true), (true, true)] {
        let faults = |on| if on { vec![DUSTY] } else { Vec::new() };
        let sight = json!({"typeid":"red_dot_sight","faults":faults(on_sight)});
        let raw = held(gun("glock_19", &faults(on_gun), json!([sight])));
        let mut w = bench(&raw);
        let id = w.weapon_instance().unwrap();
        let part = w.gun_mods(id).next().unwrap().0;
        assert_eq!((has(&w, id), has(&w, part)), (on_gun, on_sight));
        assert!(w.dusty(id));
        let before = saved(&w);
        assert_eq!(options(&w, id), [Wipe]);
        w.gun_maintenance_preview(id, Wipe).unwrap();
        assert_eq!(saved(&w), before);

        let mut off = w.clone();
        assert!(matches!(
            off.apply(RemoveGunMod(part)),
            Outcome::GunModRemoved(_)
        ));
        assert_eq!((has(&off, part), off.dusty(id)), (on_sight, on_gun));
        if on_sight {
            assert_eq!(options(&off, part), [Wipe]);
            only_wiped(&mut off, part);
        }

        only_wiped(&mut w, id);
        assert!(!has(&w, id) && !has(&w, part));
        assert_eq!(w.elapsed_moves(), 100);
        assert!(!saved(&w).to_string().contains("\"faults\""));
    }
}

/// The built-in bipod of an M60 has no record of its own in CRT, so its fault
/// goes to the gun, as BN's mend menu does.
#[test]
fn dust_of_a_built_in_part_is_on_the_gun() {
    let bipod = json!({"typeid":"bipod","faults":[DUSTY]});
    let w = bench(&held(gun("m60", &[], json!([bipod]))));
    let id = w.weapon_instance().unwrap();
    assert!(has(&w, id));
}

/// CRT cannot fire an M134 (it needs a power source), so it has no gun
/// condition. Its fault must survive import and reload and be wiped.
#[test]
fn a_gun_that_cannot_fire_keeps_and_loses_its_dust() {
    assert!(data().gun_stats(kind("m134")).is_none());
    let raw = held(gun("m134", &[DUSTY], json!([])));
    let w = bench(&raw);
    let id = physical(&w, "m134");
    assert!(w.gun_condition(id).is_none());
    let mut copy = restore(&raw, &saved(&w)).unwrap();
    assert!(copy.dusty(id));
    assert_eq!(options(&copy, id), [Wipe]);
    only_wiped(&mut copy, id);
}

/// Variables that are too long drop their record. The fault is read apart
/// from them and survives.
#[test]
fn oversized_variables_do_not_take_the_dust_along() {
    let mut weapon = gun("glock_19", &[DUSTY], json!([]));
    weapon["item_vars"] = json!({"item_note": "x".repeat((1 << 20) + 1)});
    let w = bench(&held(weapon));
    let state = w.item_state(w.weapon_instance().unwrap()).unwrap();
    assert!(state.vars.is_empty() && state.faults.contains(DUSTY));
}

/// A rifle with 185 dirt, its fouling fault and Dusty. BN's wipe takes one
/// second without tools, materials or skill and keeps the fouling.
#[test]
fn wiping_costs_one_second_and_changes_nothing_else() {
    let rounds = json!([{"typeid":"stanag30","contents":[{"typeid":"bp_223","charges":12}]}]);
    let mut weapon = gun("m4a1", &["fault_gun_dirt", DUSTY], rounds);
    weapon["item_vars"] = json!({"dirt":"185"});
    let mut w = bench(&held(weapon));
    let id = w.weapon_instance().unwrap();
    assert_eq!(options(&w, id), [Clean, CleanAndLube, Wipe]);
    let condition = w.gun_condition(id).unwrap();
    let loaded = w.wielded_ranged();
    let report = w.item_work(recipes(), id, Maintain(Wipe)).unwrap();
    assert!(report.completed && report.consumption.components.is_empty());
    assert_eq!((report.moves, w.elapsed_moves()), (100, 100));
    assert_eq!(w.gun_condition(id), Some(condition));
    assert_eq!(w.wielded_ranged(), loaded);
    assert!(!w.dusty(id));
    assert_eq!(options(&w, id), [Clean, CleanAndLube]);
    assert!(w.item_work(recipes(), id, Maintain(Wipe)).is_err());
    assert_eq!(w.elapsed_moves(), 100);
}

/// Wiping a gun with all other faults removes Dusty alone.
#[test]
fn wiping_keeps_every_other_fault() {
    let mut weapon = gun(
        "m4a1",
        &[
            "fault_gun_blackpowder",
            "fault_gun_chamber_spent",
            "fault_gun_unlubricated",
            DUSTY,
        ],
        json!([]),
    );
    weapon["item_vars"] = json!({"dirt":"185"});
    let mut w = bench(&held(weapon));
    let id = w.weapon_instance().unwrap();
    assert_eq!(
        options(&w, id),
        [
            Eject,
            CleanBlackpowder,
            CleanBlackpowderAndLube,
            Lubricate,
            Wipe
        ]
    );
    let condition = w.gun_condition(id).unwrap();
    only_wiped(&mut w, id);
    assert_eq!(w.gun_condition(id), Some(condition));
}

/// None of BN's six other methods removes Dusty.
#[test]
fn other_maintenance_leaves_the_gun_dusty() {
    for (method, fault) in [
        (Eject, "fault_gun_chamber_spent"),
        (Clean, "fault_gun_dirt"),
        (CleanAndLube, "fault_gun_dirt"),
        (CleanBlackpowder, "fault_gun_blackpowder"),
        (CleanBlackpowderAndLube, "fault_gun_blackpowder"),
        (Lubricate, "fault_gun_unlubricated"),
    ] {
        let mut weapon = gun("m4a1", &[fault, DUSTY], json!([]));
        weapon["item_vars"] = json!({"dirt":"185"});
        let raw = held(weapon);
        let mut row: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
        row["player"]["skills"] = json!({"mechanics":1});
        let mut w = bench(&format!("# version 30\n{row}"));
        let id = w.weapon_instance().unwrap();
        for tool in ["screwdriver", "pipe_cleaner", "rag"] {
            w.give_starting_item(kind(tool)).unwrap();
        }
        for (liquid, charges) in [("vinegar", 5), ("cooking_oil", 2)] {
            let bottle = w
                .place_single_by_id(Point { x: 2, y: 0 }, "bottle_plastic")
                .unwrap();
            w.place_liquid(bottle, kind(liquid), charges).unwrap();
        }
        let report = w.item_work(recipes(), id, Maintain(method)).unwrap();
        assert!(report.completed, "{method:?}");
        assert!(w.dusty(id), "{method:?}");
    }
}

/// Save after 40 of the 100 moves, reload and finish. Do this for a rifle, a
/// gun that cannot fire and a gun whose sight alone is dusty. A record with
/// any other fault, or null, cannot be loaded.
#[test]
fn a_saved_wipe_resumes_and_forged_faults_are_refused() {
    let sight = json!({"typeid":"red_dot_sight","faults":[DUSTY]});
    for (name, weapon) in [
        ("m4a1", gun("m4a1", &[DUSTY], json!([]))),
        ("m134", gun("m134", &[DUSTY], json!([]))),
        ("glock_19", gun("glock_19", &[], json!([sight]))),
    ] {
        let raw = held(weapon);
        let mut w = bench(&raw);
        let id = physical(&w, name);
        let report = w
            .item_work_for(recipes(), id, Maintain(Wipe), 40, &Default::default())
            .unwrap();
        assert_eq!(report.remaining, Some(60));
        let mut copy = restore(&raw, &saved(&w)).unwrap();
        assert_eq!(saved(&copy), saved(&w));
        for world in [&mut w, &mut copy] {
            let report = world.item_work(recipes(), id, Maintain(Wipe)).unwrap();
            assert!(report.completed && report.moves == 60);
            assert!(!world.dusty(id));
            assert_eq!(world.elapsed_moves(), 100);
        }
        assert_eq!(saved(&copy), saved(&w));
    }

    let raw = held(gun("m134", &[DUSTY], json!([])));
    let w = bench(&raw);
    let good = saved(&w);
    let text = good.to_string();
    let part = r#""faults":["fault_gun_clogged"]"#;
    assert!(text.contains(part) && restore(&raw, &good).is_ok());
    let save = BnSave::parse(&raw, data()).unwrap();
    let import = serde_json::to_string(&save).unwrap();
    assert!(import.contains(part) && save.validate().is_ok());
    for wrong in ["null", r#"["unknown"]"#, r#"["fault_gun_dirt"]"#] {
        let wrong = format!(r#""faults":{wrong}"#);
        let bad: Value = serde_json::from_str(&text.replace(part, &wrong)).unwrap();
        assert!(restore(&raw, &bad).is_err(), "{wrong}");
        let bad = serde_json::from_str::<BnSave>(&import.replace(part, &wrong));
        assert!(bad.map_or(true, |s| s.validate().is_err()), "{wrong}");
    }
}

/// An import with a clean or dusty pistol in the hands and a sight that is
/// loose in the bag.
fn with_loose_sight(on_gun: bool) -> String {
    let faults = if on_gun { vec![DUSTY] } else { Vec::new() };
    let raw = held(gun("glock_19", &faults, json!([])));
    let mut row: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
    row["player"]["inv"] = json!([{"typeid":"red_dot_sight","faults":[DUSTY]}]);
    row["player"]["worn"] = json!([{"typeid":"backpack"}]);
    format!("# version 30\n{row}")
}

fn pause(w: &mut World<'_>, id: u64) {
    let report = w
        .item_work_for(recipes(), id, Maintain(Wipe), 40, &Default::default())
        .unwrap();
    assert_eq!(report.remaining, Some(60));
}

/// Taking off the only dusty part leaves a paused wipe of the gun with no
/// fault, and fitting a sight takes a paused wipe of that sight out of reach.
/// Either job could not be loaded again, so the change drops it. A gun that
/// stays dusty keeps its job. Each game must reload after the change.
#[test]
fn a_change_of_attachments_drops_a_wipe_that_lost_its_target() {
    for on_gun in [false, true] {
        let sight = json!({"typeid":"red_dot_sight","faults":[DUSTY]});
        let faults = if on_gun { vec![DUSTY] } else { Vec::new() };
        let raw = held(gun("glock_19", &faults, json!([sight])));
        let mut w = bench(&raw);
        let id = w.weapon_instance().unwrap();
        let part = w.gun_mods(id).next().unwrap().0;
        pause(&mut w, id);
        let outcome = w.apply(RemoveGunMod(part));
        assert!(matches!(outcome, Outcome::GunModRemoved(_)), "{outcome:?}");
        assert_eq!(w.work_remaining(id, Maintain(Wipe)), on_gun.then_some(60));
        let copy = restore(&raw, &saved(&w)).unwrap();
        assert_eq!(saved(&copy), saved(&w));
    }

    let raw = with_loose_sight(false);
    let mut w = bench(&raw);
    let id = w.weapon_instance().unwrap();
    let part = physical(&w, "red_dot_sight");
    pause(&mut w, part);
    let outcome = w.apply(InstallGunMod(part));
    assert!(
        matches!(outcome, Outcome::GunModInstalled(_)),
        "{outcome:?}"
    );
    assert_eq!(w.work_remaining(part, Maintain(Wipe)), None);
    assert!(w.dusty(id));
    let copy = restore(&raw, &saved(&w)).unwrap();
    assert_eq!(saved(&copy), saved(&w));
}

/// CRT keeps the parts of a gun that it cannot fire as separate items, so the
/// dust of a sight on an M134 stays on the sight and is wiped there.
#[test]
fn the_sight_of_a_gun_that_cannot_fire_keeps_its_own_dust() {
    let sight = json!({"typeid":"red_dot_sight","faults":[DUSTY]});
    let raw = held(gun("m134", &[], json!([sight])));
    let w = bench(&raw);
    let (id, part) = (physical(&w, "m134"), physical(&w, "red_dot_sight"));
    assert_eq!((w.dusty(id), w.dusty(part)), (false, true));
    let mut copy = restore(&raw, &saved(&w)).unwrap();
    assert!(options(&copy, id).is_empty());
    assert_eq!(options(&copy, part), [Wipe]);
    only_wiped(&mut copy, part);
}

/// Only a gun or a gun mod can be dusty. A forged checkpoint that puts the
/// fault on a magazine in a gun or on a hammer does not load, and the game
/// refuses to write it there. The same record with a label is the control.
#[test]
fn magazines_and_other_things_are_never_dusty() {
    let magazine = json!({"typeid":"stanag30"});
    let raw = held(gun("m4a1", &[], json!([magazine])));
    let mut w = bench(&raw);
    let magazine = w.wielded_ranged().unwrap().magazine_id.unwrap();
    let hammer = w
        .place_single_by_id(Point { x: 2, y: 0 }, "hammer")
        .unwrap();
    for id in [magazine, hammer] {
        let before = saved(&w);
        let change = w.update_item_state(id, |s| {
            s.faults.insert(DUSTY.into());
        });
        assert!(change.is_err());
        assert_eq!(saved(&w), before);
        let mut marked = w.clone();
        marked
            .update_item_state(id, |s| {
                s.vars.insert("item_label".into(), "marked".into());
            })
            .unwrap();
        let good = saved(&marked);
        let text = good.to_string();
        let part = r#""vars":{"item_label":"marked"}"#;
        assert!(text.contains(part) && restore(&raw, &good).is_ok());
        let bad = text.replace(part, r#""faults":["fault_gun_clogged"]"#);
        assert!(restore(&raw, &serde_json::from_str(&bad).unwrap()).is_err());
    }
}
