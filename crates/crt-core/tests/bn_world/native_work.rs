//! Importing paused BN work activities (`ACT_READ`, `ACT_REPAIR_ITEM`,
//! `ACT_MEND_ITEM`, `ACT_DISASSEMBLE`, butchery and `ACT_BUILD`).
use super::*;
use crt_core::crafting::ItemWork;

const ID: u64 = 7_721_179_260_546_711_553;
const ID2: u64 = 7_721_179_260_546_711_554;

fn notices(save: &BnSave) -> Vec<&str> {
    save.warnings()
        .iter()
        .map(String::as_str)
        .filter(|w| w.contains("BN activity ") || w.contains("BN activities "))
        .collect()
}

fn idle() -> Value {
    json!({"type": "ACT_NULL"})
}

fn fresh_files(edit: impl FnOnce(&mut Value)) -> Files {
    let files = Files::new();
    edit_native(&files, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["inv"] = json!([]);
        s["player"]["worn"] = json!([]);
        s["player"]["weapon"] = Value::Null;
        s["player"]["activity"] = idle();
        s["player"]["destination_activity"] = idle();
        s["player"]["backlog"] = json!([]);
        s["player"]["int_max"] = json!(8);
        s["player"]["id"] = json!(1);
        edit(s);
    });
    edit_native(&files, "o.-1.-1", |o| {
        o["npcs"] = json!([]);
    });
    files
}

fn start_with_work(save: &BnSave) -> World<'static> {
    let mut w = save.build_nearby(data()).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    w.enable_lifecycle(42).unwrap();
    save.populate_nearby(&mut w).unwrap();
    w
}

fn reload_world(save: &BnSave, w: &World<'static>) -> World<'static> {
    let snap = w.snapshot().unwrap();
    let mut copy = start_with_work(save);
    copy.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    copy
}

fn snap_bytes(w: &World<'static>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn read_act(book_id: u64, total: u32, left: u32) -> Value {
    json!({
        "type": "ACT_READ",
        "actor": null,
        "index": 0,
        "position": 1,
        "coords": [],
        "name": "",
        "targets": [book_id],
        "values": [],
        "str_values": [],
        "auto_resume": false,
        "moves_total": total,
        "moves_left": left,
    })
}

fn repair_act(tool_id: u64, item_id: u64, left: u32) -> Value {
    json!({
        "type": "ACT_REPAIR_ITEM",
        "actor": null,
        "index": 0,
        "position": 0,
        "coords": [],
        "name": "",
        "targets": [tool_id, item_id],
        "values": [2],
        "str_values": ["repair_fabric"],
        "auto_resume": false,
        "moves_total": 0,
        "moves_left": left,
    })
}

fn disassemble_act(item_id: u64, count: u32, total: u32, left: u32, auto_resume: bool) -> Value {
    json!({
        "type": "ACT_DISASSEMBLE",
        "actor": {
            "actor_type": "ACT_DISASSEMBLE",
            "actor_data": {
                "progress": {
                    "moves_total": total,
                    "moves_left": left,
                    "idx": 1,
                    "total_tasks": 1,
                    "targets": [{"target_name": "item", "moves_total": total, "moves_left": left}]
                },
                "targets": [[item_id, count]],
                "pos": [0, 0, 0],
                "recursive": false
            }
        },
        "index": 0,
        "position": 0,
        "coords": [],
        "name": "",
        "targets": [],
        "values": [],
        "str_values": [],
        "auto_resume": auto_resume,
        "moves_total": 0,
        "moves_left": 0,
    })
}

fn item_id_of(w: &World<'static>, kind: &str) -> u64 {
    w.instances()
        .find(|it| w.item_id(it.kind) == kind)
        .unwrap_or_else(|| panic!("missing item {kind}"))
        .id
}

/// Reading resumes from the saved remaining moves, grants the same practice
/// as a fresh chapter, and never runs twice across save/reload.
#[test]
fn a_book_keeps_its_page_and_ratio() {
    let files = fresh_files(|s| {
        s["player"]["inv"] = json!([{"id": ID, "typeid": "manual_pistol"}]);
        s["player"]["activity"] = read_act(ID, 90_000, 30_000);
    });
    let save = files.load().unwrap();
    assert!(notices(&save).is_empty(), "{:?}", save.warnings());
    let mut w = start_with_work(&save);
    let book = item_id_of(&w, "manual_pistol");
    assert_eq!(w.pending_item_work(), Some((book, ItemWork::Study, 30_000)));
    assert_eq!(snap_bytes(&reload_world(&save, &w)), snap_bytes(&w));

    let recipes = data().recipe_catalog().unwrap();
    let report = w.item_work(recipes, book, ItemWork::Study).unwrap();
    assert!(report.completed);
    assert_eq!(report.moves, 30_000);
    assert_eq!(report.practice, 60);
    assert_eq!(w.pending_item_work(), None);
    let after = reload_world(&save, &w);
    assert_eq!(after.pending_item_work(), None);
    assert_eq!(snap_bytes(&after), snap_bytes(&w));

    // With INT 2, CRT scales the remaining ratio (1/3 of 99,000 = 33,000).
    let slow = fresh_files(|s| {
        s["player"]["int_max"] = json!(2);
        s["player"]["inv"] = json!([{"id": ID, "typeid": "manual_pistol"}]);
        s["player"]["activity"] = read_act(ID, 118_500, 39_500);
    });
    let save = slow.load().unwrap();
    let w = start_with_work(&save);
    let book = item_id_of(&w, "manual_pistol");
    assert_eq!(w.pending_item_work(), Some((book, ItemWork::Study, 33_000)));
}

/// Repairing resumes with the BN tool's remaining time, pays materials once,
/// and scales the ratio when CRT chooses a faster sewing kit over a bone needle.
#[test]
fn a_repair_goes_on_with_its_tool_and_ratio() {
    let files = fresh_files(|s| {
        s["player"]["inv"] = json!([
            {"id": ID, "typeid": "sewing_kit", "charges": 20},
            {"id": ID2, "typeid": "tshirt", "damage": 1000},
            {"typeid": "rag"}
        ]);
        s["player"]["activity"] = repair_act(ID, ID2, 400);
    });
    let save = files.load().unwrap();
    assert!(notices(&save).is_empty(), "{:?}", save.warnings());
    let mut w = start_with_work(&save);
    let shirt = item_id_of(&w, "tshirt");
    assert_eq!(w.pending_item_work(), Some((shirt, ItemWork::Repair, 400)));
    let recipes = data().recipe_catalog().unwrap();
    let report = w.item_work(recipes, shirt, ItemWork::Repair).unwrap();
    assert!(report.completed);
    assert_eq!(report.moves, 400);
    assert_eq!(w.pending_item_work(), None);
    let reloaded = reload_world(&save, &w);
    assert_eq!(snap_bytes(&reloaded), snap_bytes(&w));

    // needle_bone (1300 moves) with 650 left -> ratio 1/2 -> sewing_kit (1000) -> 500 left.
    let other_tool = fresh_files(|s| {
        s["player"]["inv"] = json!([
            {"typeid": "sewing_kit", "charges": 20},
            {"id": ID, "typeid": "needle_bone", "charges": 20},
            {"id": ID2, "typeid": "tshirt", "damage": 1000},
            {"typeid": "rag"}
        ]);
        s["player"]["activity"] = repair_act(ID, ID2, 650);
    });
    let save = other_tool.load().unwrap();
    assert!(notices(&save).is_empty(), "{:?}", save.warnings());
    let w = start_with_work(&save);
    let shirt = item_id_of(&w, "tshirt");
    assert_eq!(w.pending_item_work(), Some((shirt, ItemWork::Repair, 500)));
}

/// Disassembly resumes from the remaining time of the first batch and clamps
/// multi-batch progress to at most one batch minus one move.
#[test]
fn disassembly_and_batches_resume_without_duplication() {
    let files = fresh_files(|s| {
        s["player"]["inv"] = json!([{"id": ID, "typeid": "flashlight"}]);
        s["player"]["activity"] = disassemble_act(ID, 1, 60_000, 45_000, false);
    });
    let save = files.load().unwrap();
    assert!(notices(&save).is_empty(), "{:?}", save.warnings());
    let mut w = start_with_work(&save);
    let lamp = item_id_of(&w, "flashlight");
    assert_eq!(
        w.pending_item_work(),
        Some((lamp, ItemWork::Dismantle, 45_000))
    );
    let recipes = data().recipe_catalog().unwrap();
    let report = w.item_work(recipes, lamp, ItemWork::Dismantle).unwrap();
    assert!(report.completed);
    assert_eq!(report.moves, 45_000);
    assert!(w.instance(lamp).is_none());
    assert!(w.item_work(recipes, lamp, ItemWork::Dismantle).is_err());
    assert_eq!(reload_world(&save, &w).pending_item_work(), None);

    // Queued disassembly requires auto_resume: true.
    let no_auto = fresh_files(|s| {
        s["player"]["inv"] = json!([{"id": ID, "typeid": "flashlight"}]);
        s["player"]["backlog"] = json!([disassemble_act(ID, 1, 60_000, 45_000, false)]);
    });
    let save = no_auto.load().unwrap();
    assert_eq!(
        notices(&save),
        ["A suspended BN activity was omitted: disassembly."]
    );
    let auto = fresh_files(|s| {
        s["player"]["inv"] = json!([{"id": ID, "typeid": "flashlight"}]);
        s["player"]["backlog"] = json!([disassemble_act(ID, 1, 60_000, 45_000, true)]);
    });
    let save = auto.load().unwrap();
    assert!(notices(&save).is_empty());
    let w = start_with_work(&save);
    let lamp = item_id_of(&w, "flashlight");
    assert_eq!(
        w.pending_item_work(),
        Some((lamp, ItemWork::Dismantle, 45_000))
    );
}

/// Reading and butchery can coexist, while two item activities keep the
/// running one and omit the queued one with its verb.
#[test]
fn reading_and_butchery_coexist_and_lying_targets_skip_nested_items() {
    let files = fresh_files(|s| {
        s["player"]["inv"] = json!([
            {"id": ID, "typeid": "manual_pistol"},
            {"typeid": "knife_butcher"}
        ]);
        s["player"]["activity"] = read_act(ID, 90_000, 30_000);
        s["player"]["backlog"] = json!([{
            "type": "ACT_BUTCHER",
            "actor": null,
            "index": 0,
            "position": 0,
            "coords": [],
            "name": "",
            "targets": [ID2],
            "values": [],
            "str_values": [],
            "auto_resume": false,
            "moves_total": 45_000,
            "moves_left": 15_000,
        }]);
    });
    // Put a filled backpack before the corpse on the survivor's square.
    let submap = MAP;
    let raw = std::fs::read_to_string(files.0.join(submap)).unwrap();
    let mut maps: Value = serde_json::from_str(&raw).unwrap();
    let items = maps[0]["items"].as_array_mut().unwrap();
    items.push(json!(5));
    items.push(json!(5));
    items.push(json!([
        {"typeid": "backpack", "contents": {"items": [{"typeid": "rag"}]}},
        {"id": ID2, "typeid": "corpse", "corpse": "mon_zombie"}
    ]));
    std::fs::write(files.0.join(submap), serde_json::to_string(&maps).unwrap()).unwrap();

    let save = files.load().unwrap();
    assert!(notices(&save).is_empty(), "{:?}", save.warnings());
    let w = start_with_work(&save);
    let book = item_id_of(&w, "manual_pistol");
    assert_eq!(w.pending_item_work(), Some((book, ItemWork::Study, 30_000)));
    let work = w.current_work().expect("imported butchery work");
    assert_eq!(work.job, "butcher_quick");
    assert!(work.remaining() > 0 && work.remaining() <= 15_000);
    assert_eq!(snap_bytes(&reload_world(&save, &w)), snap_bytes(&w));
}

/// Invalid targets, bad move counts, Lua callbacks and missing sites omit
/// only the activity with a single notice matching the BN verb.
#[test]
fn invalid_work_activities_are_omitted_without_failing_import() {
    let cases = [
        read_act(0, 90_000, 30_000),
        read_act(ID, 90_000, 0),
        read_act(ID, 90_000, 90_001),
        read_act(ID | 0x8000_0000, 90_000, 30_000),
        read_act(ID | 0x4000_0000, 90_000, 30_000),
        json!({
            "type": "ACT_READ",
            "actor": null,
            "index": 0,
            "position": 2,
            "targets": [ID],
            "str_values": [],
            "moves_total": 90_000,
            "moves_left": 30_000,
        }),
        json!({
            "type": "ACT_READ",
            "actor": null,
            "index": 0,
            "position": 1,
            "targets": [ID],
            "str_values": ["lua_activity_on_finish:x"],
            "moves_total": 90_000,
            "moves_left": 30_000,
        }),
    ];
    for act in cases {
        let files = fresh_files(|s| {
            s["player"]["inv"] = json!([{"id": ID, "typeid": "manual_pistol"}]);
            s["player"]["activity"] = act;
        });
        let save = files.load().unwrap();
        assert_eq!(
            notices(&save),
            ["The BN activity in progress was omitted: reading."],
            "{:?}",
            save.warnings()
        );
        let w = start_with_work(&save);
        assert_eq!(w.pending_item_work(), None);
    }

    // ACT_BUILD without a site is omitted.
    let build = fresh_files(|s| {
        s["player"]["activity"] = json!({
            "type": "ACT_BUILD",
            "actor": {
                "actor_type": "ACT_BUILD",
                "actor_data": {"target": [0, 0, 0], "progress": {"moves_total": 100, "moves_left": 50}}
            },
            "str_values": [],
        });
    });
    let save = build.load().unwrap();
    assert_eq!(
        notices(&save),
        ["The BN activity in progress was omitted: constructing."]
    );
}

/// Tampered checkpoints and earlier-release imports refuse `brought` and
/// `Study` jobs, keeping released saves unchanged.
#[test]
fn tampered_work_and_older_waves_are_rejected() {
    let files = fresh_files(|s| {
        s["player"]["inv"] = json!([{"id": ID, "typeid": "manual_pistol"}]);
        s["player"]["activity"] = read_act(ID, 90_000, 30_000);
    });
    let save = files.load().unwrap();
    let w = start_with_work(&save);
    let good = w.snapshot().unwrap();
    let raw = serde_json::to_value(&good).unwrap();

    // brought > worked is refused.
    let mut bad = raw.clone();
    let job = &mut bad["inventory"]["workshop"]["job"];
    job["brought"] = json!(job["worked"].as_u64().unwrap() + 1);
    let bad_snap = serde_json::from_value(bad).unwrap();
    assert!(start_with_work(&save)
        .restore_snapshot(&bad_snap, |_| unreachable!())
        .is_err());

    // worked == total is refused.
    let mut bad = raw.clone();
    let job = &mut bad["inventory"]["workshop"]["job"];
    job["worked"] = job["total"].clone();
    let bad_snap = serde_json::from_value(bad).unwrap();
    assert!(start_with_work(&save)
        .restore_snapshot(&bad_snap, |_| unreachable!())
        .is_err());

    // An earlier wave omits task fields on BnSave and ignores ACT_READ.
    let mut old_raw = serde_json::to_value(&save).unwrap();
    old_raw.as_object_mut().unwrap().remove("item_task");
    rewind(&mut old_raw, "0.209.0");
    let old_save: BnSave = serde_json::from_value(old_raw).unwrap();
    let mut old_world = old_save.build_nearby(data()).unwrap();
    old_world.import_bn_save(&old_save).unwrap();
    assert_eq!(old_world.pending_item_work(), None);
}
