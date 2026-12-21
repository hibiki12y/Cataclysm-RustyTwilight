//! Robot item rules for data that BN does not ship. Each test robot is a
//! light turret with one change, loaded beside the shipped data only for
//! the thread of the test that uses it.
use super::*;
use std::time::{Duration, SystemTime};

/// Light turrets with two slots that share every round, without
/// DROPS_AMMO, with INTERIOR_AMMO as well, and one that grows into a
/// medium turret.
fn test_robots() -> Value {
    let turret = |id: &str, change: Value| {
        let mut row = json!({"id":id,"type":"MONSTER","copy-from":"mon_turret_light",
            "name":{"str":id}});
        row.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        row
    };
    json!([
        turret(
            "mon_test_turret_pair",
            json!({"starting_ammo":{"9mm":100,"9mmfmj":50}})
        ),
        turret(
            "mon_test_turret_dry",
            json!({"delete":{"flags":["DROPS_AMMO"]}})
        ),
        turret(
            "mon_test_turret_sealed",
            json!({"extend":{"flags":["INTERIOR_AMMO"]}})
        ),
        turret(
            "mon_test_turret_young",
            json!({"upgrades":{"age_grow":1,"into":"mon_turret_medium"}})
        ),
    ])
}

/// Hard-link every shipped data file into Cargo's test directory.
pub(super) fn link_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            link_tree(&entry.path(), &target);
        } else if kind.is_file() && fs::hard_link(entry.path(), &target).is_err() {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// The shipped data with `test_robots`. The catalog reads some files
/// lazily, so the copy stays until a later run removes it.
fn test_data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
        let stale = SystemTime::now() - Duration::from_secs(3600);
        for entry in fs::read_dir(tmp).into_iter().flatten().flatten() {
            let old = entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t < stale);
            if old
                && entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("bn-robots-")
            {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
        let root = tmp.join(format!("bn-robots-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        link_tree(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
            &root,
        );
        fs::write(root.join("test_robots.json"), test_robots().to_string()).unwrap();
        Catalog::load(&root).unwrap()
    })
}

/// Run `f` with `test_data` as the catalog of this thread.
fn with_test_robots<T>(f: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            CATALOG.with(|c| c.set(None));
        }
    }
    CATALOG.with(|c| c.set(Some(test_data())));
    let _reset = Reset;
    f()
}

/// Set the ammo timer of the snapshot's only monster and restore it in a
/// world with the robot item rules. Return the error, if any.
fn restore_with_ammo(s: &BnSave, w: &World, ammo: Value) -> Option<String> {
    let mut edited = state(w);
    let monsters = edited.pointer_mut("/zones/0/monsters").unwrap();
    assert_eq!(monsters.as_array().unwrap().len(), 1);
    monsters[0]
        .as_object_mut()
        .unwrap()
        .entry("timers")
        .or_insert_with(|| json!({"ready":{},"holding_until":0}))["robot_ammo"] = ammo;
    let mut copy = reloading(s);
    let before = state(&copy);
    let result =
        copy.restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!());
    match result {
        Ok(()) => None,
        Err(error) => {
            assert_eq!(state(&copy), before);
            Some(format!("{error:#}"))
        }
    }
}

/// BN monster::ammo_slot_items gives both slots of the paired turret the
/// gun's whole 9 mm list, so they share every round. BN fills the `9mm`
/// slot to its own 100 rounds, which leaves the `9mmfmj` slot at 100 of
/// 50. The restore accepts that state, but not a 101st round.
#[test]
fn paired_slots_fill_to_the_larger_slot_and_restore() {
    with_test_robots(|| {
        let mut raw = deployed("mon_test_turret_pair", json!({"9mm":10}));
        raw["player"]["inv"] = json!([{"typeid":"9mm","charges":120}]);
        let s = native(raw).unwrap();
        let mut w = reloading(&s);
        let preview = w.robot_reload(East).unwrap();
        let loaded: Vec<_> = preview
            .slots
            .iter()
            .map(|s| (s.slot.as_str(), s.capacity, s.loaded))
            .collect();
        assert_eq!(loaded, [("9mm", 100, 10), ("9mmfmj", 50, 10)]);
        let change = w.reload_robot(East, "9mm", "9mm").unwrap();
        assert_eq!(change.count, 90);
        assert_eq!(turret_ammo(&w), [("9mm".to_owned(), 100)]);
        let w = reloaded(&s, &w);
        let full = w.robot_reload(East).unwrap();
        assert!(full.full() && full.slots.iter().all(|s| s.loaded == 100));
        assert_eq!(restore_with_ammo(&s, &w, json!({"9mm":100})), None);
        let error = restore_with_ammo(&s, &w, json!({"9mm":101})).unwrap();
        assert!(error.contains("invalid robot ammo"), "{error}");
    });
}

/// BN lists reload only for DROPS_AMMO, and CRT leaves out INTERIOR_AMMO
/// payloads. A turret without the first flag, or with both, has no reload
/// entry and refuses a saved ammo timer. The light turret is the accepted
/// control for both.
#[test]
fn reload_needs_drops_ammo_without_interior_ammo() {
    with_test_robots(|| {
        let armed = |kind: &str| {
            let mut raw = deployed(kind, json!({"9mmfmj":40}));
            raw["player"]["inv"] = json!([{"typeid":"9mmfmj","charges":80}]);
            native(raw).unwrap()
        };
        let control = armed("mon_turret_light");
        let w = reloading(&control);
        assert!(w.robot_reload(East).is_some());
        assert_eq!(restore_with_ammo(&control, &w, json!({"9mmfmj":90})), None);
        for kind in ["mon_test_turret_dry", "mon_test_turret_sealed"] {
            let s = armed(kind);
            let mut w = reloading(&s);
            let original = state(&w);
            assert_eq!(w.robot_reload(East), None, "{kind}");
            assert!(w.reload_robot(East, "9mmfmj", "9mmfmj").is_err(), "{kind}");
            assert_eq!(state(&w), original, "{kind}");
            let error = restore_with_ammo(&s, &w, json!({"9mmfmj":90})).unwrap();
            assert!(error.contains("invalid robot ammo"), "{kind}: {error}");
        }
    });
}

/// BN monster::poly sets `ammo = type->starting_ammo`. A pet light turret
/// saved with 40 rounds that grows into a medium turret on its first turn
/// holds the medium turret's 60 rounds of 5.56, not the old 9 mm rounds,
/// and keeps them after a restore. A v0.200.0 campaign still drops the
/// saved rounds on deactivation, as that release did.
#[test]
fn a_grown_turret_holds_the_new_starting_ammo() {
    with_test_robots(|| {
        let mut raw = deployed("mon_test_turret_young", json!({"9mmfmj":40}));
        let m = &mut raw["active_monsters"][0];
        m["effects"] = json!({"pet":effect("pet",1)});
        m["upgrades"] = json!(true);
        m["upgrade_time"] = json!(0);
        let s = native(raw).unwrap();
        let mut w = reloading(&s);
        assert_eq!(turret_ammo(&w), [("9mmfmj".to_owned(), 40)]);
        w.advance_time(100).unwrap();
        assert_eq!(w.monsters()[0].kind.id(), "mon_turret_medium");
        assert_eq!(turret_ammo(&w), [("556".to_owned(), 60)]);
        let slot = &w.robot_reload(East).unwrap().slots[0];
        assert_eq!((slot.slot.as_str(), slot.loaded), ("556", 60));
        let w = reloaded(&s, &w);
        assert_eq!(turret_ammo(&w), [("556".to_owned(), 60)]);
        // The v0.200.0 rules keep dropping the saved rounds.
        let mut old = current(&s);
        old.advance_time(100).unwrap();
        assert_eq!(old.monsters()[0].kind.id(), "mon_turret_medium");
        let drop: Vec<_> = old.robot_shutdown(East).unwrap().ammo.into_iter().collect();
        assert_eq!(drop, [("9mmfmj".to_owned(), 40)]);
    });
}
