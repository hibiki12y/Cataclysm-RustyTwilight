//! A resident's dodge comes from the class. A save keeps the class rules it
//! was made with, so that a changed one cannot alter later fights unseen.
use crt_core::{community::CommunityCatalog, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;

fn people(bonus: i32) -> CommunityCatalog {
    let rows = json!([
        {"type":"faction","id":"no_faction","name":"Nobody","likes_u":0,"respects_u":0},
        {"type":"npc_class","id":"NC_TEST","name":{"str":"Test"},"job_description":"A test.",
         "bonus_dex":bonus},
        {"type":"npc","id":"pat","name_unique":"Pat","class":"NC_TEST","faction":"no_faction",
         "chat":"TALK_NONE","attitude":0}
    ]);
    CommunityCatalog::from_json(&rows.to_string()).unwrap()
}

fn start<'a>(data: &'a Catalog, wave: Wave, bonus: i32) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({
        "fill_ter":"floor","rows":["........"],"terrain":{}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_community(&people(bonus)).unwrap();
    w.spawn_npc("pat", Point { x: 3, y: 0 }).unwrap();
    w
}

/// A game of the new rules opens only with the dexterity bonus it began with.
/// A game of an earlier release has no dodge for residents and opens with
/// either, as before.
#[test]
fn a_changed_class_dexterity_refuses_a_newer_save() {
    let data = Catalog::from_json(
        r#"[{"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".",
            "flags":"TRANSPARENT"}]"#,
    )
    .unwrap();
    for (wave, opens) in [
        (Wave::CURRENT, false),
        (Wave::of_release("0.209.0").unwrap(), true),
    ] {
        let saved = start(&data, wave, 2).snapshot().unwrap();
        start(&data, wave, 2)
            .restore_snapshot(&saved, |_| unreachable!())
            .unwrap();
        let changed = start(&data, wave, 3).restore_snapshot(&saved, |_| unreachable!());
        assert_eq!(changed.is_ok(), opens, "{wave:?}");
    }
}
