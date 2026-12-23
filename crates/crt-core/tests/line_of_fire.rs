//! A resident's dodge comes from the class. A save keeps the class rules it
//! was made with, so that a changed one cannot alter later fights unseen.
use crt_core::{
    community::CommunityCatalog, Action, Catalog, MapLibrary, MapSpec, Outcome, Point, Survivor, Wave,
    World,
};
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

/// Every random stream that the snapshot keeps, by its place in the save.
fn streams(value: &serde_json::Value, at: &str, out: &mut Vec<(String, u64)>) {
    if let Some(fields) = value.as_object() {
        for (name, field) in fields {
            let at = format!("{at}/{name}");
            match field.as_u64() {
                Some(state) if name == "rolls" || name == "rng" => out.push((at, state)),
                _ => streams(field, &at, out),
            }
        }
    }
}

/// An earlier release draws as it always did: a turret and the survivor shoot
/// around a resident, and every random stream ends on the number that the
/// code before the shared line of fire left there.
#[test]
fn an_earlier_release_draws_the_same_numbers_around_a_resident() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (items, _): (Catalog, MapLibrary) = Catalog::load_with_maps(&root).unwrap();
    let people = CommunityCatalog::load(&root).unwrap();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":vec![".".repeat(24); 24],"fill_ter":"t_pavement"
    }))
    .unwrap();
    let at = |x| Point { x, y: 10 };
    let mut w = World::new(spec.build(&items).unwrap(), at(13)).unwrap();
    w.enable_wave(Wave::of_release("0.209.0").unwrap()).unwrap();
    w.set_survivor(Survivor::new(&items)).unwrap();
    w.seed_combat(5);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_lifecycle(42).unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.enable_monster_guns().unwrap();
    w.enable_community(&people).unwrap();
    w.spawn_npc("NPC_homeless_broker", at(10)).unwrap();
    let ids = ["glock_19", "glockmag", "9mm"].map(|id| w.place_single_by_id(at(14), id).unwrap());
    for id in ids {
        w.apply(Action::Pickup(id));
    }
    w.apply(Action::ToggleInstance(ids[0]));
    assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
    w.spawn_monster(at(4), "mon_turret_light").unwrap();
    for target in [10, 8, 8] {
        assert_eq!(w.apply(Action::Shoot(at(target))), Outcome::Fired);
    }
    let mut drawn = Vec::new();
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    streams(&saved, "", &mut drawn);
    let recorded = [
        ("/combat/rolls", 7_882_825_905_530_172_011),
        ("/ranged/rolls", 10_540_672_120_438_991_845),
        ("/tactics/rolls", 7_165_917_910_206_144_871),
    ];
    assert_eq!(drawn, recorded.map(|(at, n)| (at.to_owned(), n)));
}
