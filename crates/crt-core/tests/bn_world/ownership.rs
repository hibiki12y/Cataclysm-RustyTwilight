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
