//! BN's obsolete fault "Dusty": only a save holds it, and only wiping ends it.
use super::*;
use crt_core::crafting::{GunMaintenance, ItemWork::Maintain, RecipeCatalog};

const DUSTY: &str = "fault_gun_clogged";

fn recipes() -> &'static RecipeCatalog {
    data().recipe_catalog().unwrap()
}

fn wipe() -> GunMaintenance {
    GunMaintenance::of(DUSTY, "mend_fault_gun_clogged")
}

/// A new world with gun maintenance, holding this weapon and these things.
fn bench(weapon: Value, inv: Value) -> World<'static> {
    let raw = native("m4a1", json!([]));
    let mut row: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
    row["player"]["weapon"] = weapon;
    row["player"]["worn"] = json!([{"typeid":"duffelbag"}]);
    row["player"]["inv"] = inv;
    let save = BnSave::parse(&format!("# version 30\n{row}"), data()).unwrap();
    let mut w = fresh();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w.prepare_gun_reliability().unwrap();
    w.enable_wave(save.wave().unwrap()).unwrap();
    w.enable_repair_outcomes(7).unwrap();
    w.import_bn_save(&save).unwrap();
    w.prepare_gun_maintenance().unwrap();
    w
}

fn dusty_item(id: &str) -> Value {
    json!({"typeid":id,"faults":[DUSTY]})
}

fn carried(w: &World<'_>, name: &str) -> u64 {
    w.instances().find(|it| it.kind == kind(name)).unwrap().id
}

fn options(w: &World<'_>, id: u64) -> Vec<GunMaintenance> {
    let options = w.gun_maintenance_options(id);
    options.into_iter().map(|o| o.0).collect()
}

/// Write the game, read it into a new one with the same import and compare.
fn reload(w: &World<'_>, setup: impl Fn() -> World<'static>) -> World<'static> {
    let snapshot = w.snapshot().unwrap();
    let mut copy = setup();
    copy.restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_value(copy.snapshot().unwrap()).unwrap(),
        serde_json::to_value(snapshot).unwrap()
    );
    copy
}

/// The word "Dusty" follows the gun and its fitted sight, and BN's SILENT flag
/// keeps "faulty" away. Wiping costs one second and takes both.
#[test]
fn dust_of_a_gun_and_its_sight_is_said_and_wiped() {
    let sight = dusty_item("red_dot_sight");
    let weapon = json!({"typeid":"glock_19","contents":{"items":[sight]}});
    let mut w = bench(weapon, json!([]));
    let id = w.weapon_instance().unwrap();
    assert!(w.dusty(id) && !w.gun_faulty(id));
    assert_eq!(options(&w, id), [wipe()]);
    let report = w.item_work(recipes(), id, Maintain(wipe())).unwrap();
    assert!(report.completed && !w.dusty(id));
    assert_eq!(report.moves, 100);
}

/// BN mends any carried item with a fault, so a dusty mod on no gun is wiped
/// by itself, also a bayonet, whose type is not GUNMOD. A cleaning tool takes
/// only a gun, so it must not open the list of a loose mod.
#[test]
fn a_loose_mod_is_wiped_but_not_by_a_cleaning_tool() {
    for part in ["red_dot_sight", "makeshift_bayonet"] {
        let setup = || {
            let inv = json!([dusty_item(part), {"typeid":"pipe_cleaner"}]);
            bench(json!({"typeid":"glock_19"}), inv)
        };
        let mut w = setup();
        let id = carried(&w, part);
        assert!(w.dusty(id), "{part}");
        assert_eq!(options(&w, id), [wipe()], "{part}");
        assert_eq!(w.gun_to_clean(carried(&w, "pipe_cleaner")), None);
        let mut copy = reload(&w, setup);
        for world in [&mut w, &mut copy] {
            let report = world.item_work(recipes(), id, Maintain(wipe())).unwrap();
            assert!(report.completed && !world.dusty(id), "{part}");
            assert_eq!(report.moves, 100);
        }
        reload(&w, setup);
    }
}

/// A wipe of a loose sight stops one move early, then the sight goes onto the
/// gun. The job has lost its target and must go, or the save does not load.
#[test]
fn fitting_a_mod_drops_its_paused_wipe() {
    let setup = || {
        let inv = json!([dusty_item("red_dot_sight")]);
        bench(json!({"typeid":"glock_19"}), inv)
    };
    let mut w = setup();
    let (gun, sight) = (w.weapon_instance().unwrap(), carried(&w, "red_dot_sight"));
    let report = w
        .item_work_for(recipes(), sight, Maintain(wipe()), 99, &Default::default())
        .unwrap();
    assert_eq!(report.remaining, Some(1));
    reload(&w, setup);
    let fitted = w.apply(InstallGunMod(sight));
    assert!(matches!(fitted, Outcome::GunModInstalled(_)), "{fitted:?}");
    let copy = reload(&w, setup);
    assert!(copy.dusty(gun));
}
