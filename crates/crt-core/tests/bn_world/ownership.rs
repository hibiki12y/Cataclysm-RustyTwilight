use super::*;

/// The owners that BN saved for floor items and vehicles come along: the
/// survivor's own stay free, another faction's stay theirs through a save.
/// Why: taking an imported thing must ask as in the source game.
#[test]
fn saved_owners_of_items_and_vehicles_come_along() {
    let files = Files::new();
    let mut raw = map();
    raw[0]["items"] = json!([6, 5, [
        {"typeid":"rag","owner":"free_merchants"},
        {"typeid":"rock","owner":"your_followers"},
        {"typeid":"2x4","old_owner":"free_merchants"}
    ]]);
    raw[0]["vehicles"][0]["owner"] = json!("free_merchants");
    files.map(&raw);
    let save = files.load().unwrap();
    assert!(!save
        .warnings()
        .iter()
        .any(|warning| warning.contains("vehicle ownership")));
    let w = start(&save);
    let id = |name: &str| {
        w.instances()
            .find(|it| it.position.is_some() && w.item_id(it.kind) == name)
            .unwrap()
            .id
    };
    let (rag, rock) = (id("rag"), id("rock"));
    assert_eq!(w.item_owner(rag), Some("free_merchants"));
    assert_eq!(w.item_owner(rock), None);
    assert_eq!(w.vehicle_claimant(1), Some("free_merchants"));

    let snapshot = w.snapshot().unwrap();
    let mut loaded = start(&save);
    loaded
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(loaded.item_owner(rag), Some("free_merchants"));
}

/// Checks: a pre-ownership (`0.209.0`) `BnSave` carrying item owners fails
/// `BnSave::validate()`, while once item owners are absent under `0.209.0`
/// `start()` yields unowned items and a closed-gate snapshot rejects owners.
/// Why: guards save compatibility and prevents bypassing `ITEMS_OWNERSHIP`.
/// How: load a map with owned items and a claimed vehicle, rewind a JSON copy
/// to `0.209.0` and assert `validate()` errors; then strip native item owners
/// and verify `start()` leaves `rag` unowned.
#[test]
fn closed_gate_drops_owners_and_rejects_tampered_save() {
    let files = Files::new();
    let mut raw = map();
    raw[0]["items"] = json!([6, 5, [
        {"typeid":"rag","owner":"free_merchants"},
        {"typeid":"2x4","old_owner":"free_merchants"}
    ]]);
    raw[0]["vehicles"][0]["owner"] = json!("free_merchants");
    raw[0]["vehicles"][0]["parts"][0]["base"] = json!({"typeid":"xlframe"});
    files.map(&raw);

    let cur = files.load().unwrap();
    let mut tampered = serde_json::to_value(&cur).unwrap();
    older::rewind(&mut tampered, "0.209.0");
    // Removing every native item owner (while leaving vehicle owners intact)
    // lets the rewound 0.209.0 save validate and load with ownership disabled.
    fn strip_owners(val: &mut Value) -> bool {
        let mut stripped = false;
        match val {
            Value::Object(map) => {
                if let Some(native) = map.get_mut("native").and_then(Value::as_object_mut) {
                    stripped |= native.remove("owner").is_some();
                    stripped |= native.remove("old_owner").is_some();
                    if native.is_empty() {
                        map.remove("native");
                    }
                }
                for v in map.values_mut() {
                    stripped |= strip_owners(v);
                }
            }
            Value::Array(arr) => {
                for v in arr {
                    stripped |= strip_owners(v);
                }
            }
            _ => {}
        }
        stripped
    }
    let mut clean = tampered.clone();
    assert!(strip_owners(&mut clean), "expected native item owners");
    let old: BnSave = serde_json::from_value(clean).unwrap();
    old.validate().unwrap();
    let bad: BnSave = serde_json::from_value(tampered).unwrap();
    assert!(bad.validate().is_err());
    let w = start(&old);
    assert!(!w.ownership_enabled());
    let rag = w
        .instances()
        .find(|it| it.position.is_some() && w.item_id(it.kind) == "rag")
        .unwrap()
        .id;
    assert_eq!(w.item_owner(rag), None);
    assert_eq!(w.vehicle_claimant(1), None);
}
