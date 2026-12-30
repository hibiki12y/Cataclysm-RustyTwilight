//! Every physical item keeps the BN state that no other rule reads. The
//! tests go from the BN files to a restored checkpoint.
use super::*;
use crt_core::{overmap::Vertical, Action, Outcome};

#[path = "native_items/nested.rs"]
mod nested;

/// The square east of the survivor, where `map()` keeps its item stack.
const EAST: Point = Point { x: 66, y: 65 };

fn state(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// A save of two floors with these items in the pack and on the ground.
fn source(pack: Value, ground: Value) -> BnSave {
    let files = native_column();
    edit_native(&files, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = pack;
    });
    let path = files.0.join(MAP);
    let mut row: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    row[0]["items"] = json!([6, 5, ground]);
    fs::write(path, row.to_string()).unwrap();
    files.load().unwrap()
}

fn resume(save: &BnSave, w: &World) -> World<'static> {
    let mut next = layered(save);
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&next), state(w));
    next
}

fn all(w: &World, kind: &str) -> Vec<u64> {
    w.instances()
        .filter(|it| w.item_id(it.kind) == kind)
        .map(|it| it.id)
        .collect()
}

fn one(w: &World, kind: &str) -> u64 {
    let found = all(w, kind);
    assert_eq!(found.len(), 1, "{kind}");
    found[0]
}

fn vars(w: &World, id: u64) -> Value {
    w.item_state(id).map_or(json!({}), |s| json!(s.vars))
}

/// A grocery store can have negative rot before the first turn. Import
/// that banana from a map and check its remaining time after pickup.
#[test]
fn negative_rot_on_the_ground_survives_pickup_and_reload() {
    let save = source(
        json!([]),
        json!([{"typeid":"banana","charges":1,"active":true,"rot":-12596}]),
    );
    let w = layered(&save);
    let id = one(&w, "banana");
    assert_eq!(w.instance(id).unwrap().position, Some(EAST));
    let fruit = w.food(id).unwrap();
    assert_eq!(fruit.freshness, crt_core::Freshness::Fresh);
    assert_eq!(
        fruit.remaining_seconds(),
        Some(fruit.stats.spoils_seconds + 12_596)
    );
    let mut w = resume(&save, &w);
    assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    let w = resume(&save, &w);
    assert!(w.elapsed_moves() > 0);
    assert_eq!(
        w.food(id).unwrap().remaining_seconds(),
        Some(fruit.stats.spoils_seconds + 12_596 - w.elapsed_moves() / 100)
    );
}

/// BN writes one record per object, also for the magazine and the scope in a
/// gun. Import such a set, look up each physical id and compare its
/// variables. Rounds, water and dirt have CRT state and no second copy.
#[test]
fn native_items_import_gives_each_object_its_own_state() {
    let save = source(
        json!([
            {"typeid":"glock_19","item_vars":{"item_label":"Ruth","dirt":"40"},"contents":{"items":[
                {"typeid":"glockmag","item_vars":{"item_label":"Spare"},"contents":{"items":[
                    {"typeid":"9mm","charges":7}]}},
                {"typeid":"red_dot_sight","item_vars":{"item_note":"Zeroed"}}]}},
            {"typeid":"canteen","item_vars":{"item_label":"Well"},"contents":{"items":[
                {"typeid":"water_clean","charges":2,"item_vars":{"kcal_mult":"1.5"}}]}},
            {"typeid":"camera_pro","item_vars":{"CAMERA_MONSTER_PHOTOS":"mon_zombie|3","shots":4,
                "item_label_type":"carved","broken":["list"]}}
        ]),
        json!([{"typeid":"antibiotics","charges":1}]),
    );
    let mut w = layered(&save);
    let gun = one(&w, "glock_19");
    assert_eq!(vars(&w, gun), json!({"item_label":"Ruth"}));
    assert_eq!(w.gun_condition(gun).unwrap().dirt, 40);
    let magazine = w.ranged_weapon(gun).unwrap().magazine_id.unwrap();
    assert_eq!(vars(&w, magazine), json!({"item_label":"Spare"}));
    let sight = w.gun_mods(gun).next().unwrap().0;
    assert_eq!(vars(&w, sight), json!({"item_note":"Zeroed"}));
    assert_eq!(
        vars(&w, one(&w, "canteen")),
        json!({"item_label":"Well"}),
        "the vessel owns the label, not the water"
    );
    assert_eq!(
        vars(&w, one(&w, "camera_pro")),
        json!({"CAMERA_MONSTER_PHOTOS":"mon_zombie|3","shots":"4"})
    );
    assert!(w.item_state(one(&w, "backpack")).is_none());
    for text in ["on a liquid were omitted", "that BN cannot read"] {
        assert!(save.warnings().iter().any(|s| s.contains(text)), "{text}");
    }
    let mut copy = resume(&save, &w);
    for w in [&mut w, &mut copy] {
        assert_eq!(vars(w, magazine), json!({"item_label":"Spare"}));
        assert_eq!(vars(w, sight), json!({"item_note":"Zeroed"}));
    }
}

/// Some variables describe state that CRT holds elsewhere or computes. A
/// second copy would go stale, so check that the import drops these and
/// still keeps a label beside them.
#[test]
fn native_items_leave_out_variables_that_other_rules_own() {
    let save = source(
        json!([
            {"typeid":"mask_gas","charges":3,"active":true,"item_vars":{
                "gas_absorbed":"12","overwrite_env_resist":"16","item_label":"Mask"}},
            {"typeid":"jumper_cable","charges":3,"item_vars":{
                "p1":"1","p2":"5","source_p2":"[-3,-7,0]","item_label":"Cable"}},
            {"typeid":"huge_atomic_battery_cell","charges":10,"item_vars":{
                "last_relic_process":"5","relic_was_in_inventory":"1","item_label":"Cell"}},
            {"typeid":"chicken_cage","item_vars":{"name":"cage","weight":"9","item_label":"Cage"}}
        ]),
        json!([{"typeid":"generic_folded_vehicle","item_vars":{"name":"folded bike","weight":"900"}}]),
    );
    let w = start(&save);
    for (kind, label) in [
        ("mask_gas", "Mask"),
        ("jumper_cable", "Cable"),
        ("huge_atomic_battery_cell", "Cell"),
        ("chicken_cage", "Cage"),
    ] {
        assert_eq!(vars(&w, one(&w, kind)), json!({ "item_label": label }));
    }
    assert_eq!(
        vars(&w, one(&w, "generic_folded_vehicle")),
        json!({"name":"folded bike","weight":"900"}),
        "nothing else in CRT describes a folded vehicle"
    );
}

/// What: a canteen and a bow that BN wears arrive worn, and a rope of the bag
/// stays there. Why: they are no clothes by their type, and CRT put them in the
/// bag. How: import a survivor with them, look at the body and resume.
#[test]
fn native_items_keep_worn_supplies_on_the_body() {
    let files = native_column();
    edit_native(&files, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["worn"] = json!([{"typeid":"backpack"},
            {"typeid":"canteen","contents":{"items":[{"typeid":"water_clean","charges":2}]}},
            {"typeid":"longbow"}]);
        s["player"]["inv"] = json!([{"typeid":"rope_6"}]);
    });
    let save = files.load().unwrap();
    let w = layered(&save);
    for (id, worn) in [("canteen", true), ("longbow", true), ("rope_6", false)] {
        let item = w.instance(one(&w, id)).unwrap();
        assert_eq!((item.position, item.equipped), (None, worn), "{id}");
    }
    assert_eq!(w.contents(one(&w, "canteen")).unwrap().charges, 2);
    assert_ne!(w.weapon_instance(), Some(one(&w, "longbow")));
    resume(&save, &w);
}

/// The arm of a worn shield has its own field. The label next to it stays.
#[test]
fn native_items_move_only_the_worn_shields_arm() {
    let files = Files::new();
    edit_native(&files, "test.sav", |s| {
        let shield =
            json!({"typeid":"shield_riot","item_vars":{"lateral":"1","item_label":"Wall"}});
        s["player"]["worn"] = json!([shield]);
        s["player"]["inv"] = json!([shield]);
    });
    let save = serde_json::to_value(files.load().unwrap()).unwrap();
    let items = &save["profile"]["items"];
    assert_eq!(items[0]["shield_side"], "left");
    assert_eq!(items[0]["native"], json!({"vars":{"item_label":"Wall"}}));
    assert_eq!(
        items[1]["native"],
        json!({"vars":{"item_label":"Wall","lateral":"1"}})
    );
}

/// Two hammers differ only in their label. Move one through the pack, over
/// the stairs and to the other floor, with a new process after every step.
/// Its state must stay on its own id, and the other hammer keeps its own.
#[test]
fn native_items_state_stays_on_the_id_through_moves_floors_and_saves() {
    let hammer = |label: &str| json!({"typeid":"hammer","item_vars":{"item_label":label}});
    let save = source(
        json!([]),
        json!([hammer("Ada"), hammer("Bea"), {"typeid":"hammer"}]),
    );
    let mut w = resume(&save, &layered(&save));
    let ids = all(&w, "hammer");
    let labels = [
        json!({"item_label":"Ada"}),
        json!({"item_label":"Bea"}),
        json!({}),
    ];
    let check = |w: &World| {
        for (&id, expected) in ids.iter().zip(&labels) {
            assert_eq!(&vars(w, id), expected);
        }
    };
    check(&w);
    assert!(matches!(
        w.apply(Action::Pickup(ids[1])),
        Outcome::PickedUp(_)
    ));
    let mut w = resume(&save, &w);
    check(&w);
    w.travel_native(Vertical::Down).unwrap();
    check(&w);
    let mut w = resume(&save, &w);
    let position = w.player();
    w.apply(Action::Drop {
        id: ids[1],
        count: 1,
        position,
    });
    w.travel_native(Vertical::Up).unwrap();
    assert!(w.instance(ids[1]).is_none(), "left on the lower floor");
    let mut w = resume(&save, &w);
    check(&w);
    w.travel_native(Vertical::Down).unwrap();
    assert!(w.instance(ids[1]).is_some());
    check(&w);
}

/// The items of another floor are built with their own numbers and shifted
/// into the shared ones on arrival. The state must move by the same amount,
/// also for a magazine in a gun.
#[test]
fn native_items_on_a_new_floor_are_renumbered_with_their_state() {
    let files = native_column();
    let path = files.0.join("maps/-1.-1.-1/-1.-1.-1.map");
    let mut row: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    row[0]["items"] = json!([3,5,[{"typeid":"ar15","item_vars":{"item_label":"Rifle"},"contents":{"items":[
        {"typeid":"stanag30","item_vars":{"item_label":"Tape"}}]}}]]);
    fs::write(path, row.to_string()).unwrap();
    let save = files.load().unwrap();
    drop(files);
    let mut w = layered(&save);
    w.travel_native(Vertical::Down).unwrap();
    for w in [&w, &resume(&save, &w)] {
        let gun = one(w, "ar15");
        assert_eq!(vars(w, gun), json!({"item_label":"Rifle"}));
        let magazine = w.ranged_weapon(gun).unwrap().magazine_id.unwrap();
        assert_eq!(vars(w, magazine), json!({"item_label":"Tape"}));
    }
}

/// The items of a neighbor and of a vehicle never lie on a square. Their
/// state must reach the stowed objects and the checkpoint as well. A plain
/// hammer counts as merchant stock, which has no place for a label.
#[test]
fn native_items_keep_state_in_vehicles_and_on_residents() {
    let files = Files::new();
    outfit(&files, |n| {
        n["inv"] = json!([{"typeid":"hammer","item_vars":{"item_label":"Lent"}}]);
    });
    let mut row = map();
    row[0]["vehicles"][0]["parts"][1]["items"] =
        json!([{"typeid":"rock","item_vars":{"item_note":"Pet"}}]);
    files.map(&row);
    let save = files.load().unwrap();
    drop(files);
    let w = start(&save);
    let mut copy = start(&save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    for w in [&w, &copy] {
        let lent = w.npc(1).unwrap().gear.as_ref().unwrap().carried[0];
        assert_eq!(vars(w, lent), json!({"item_label":"Lent"}));
        let rock = w.vehicle(1).unwrap().cargo[0];
        assert_eq!(vars(w, rock), json!({"item_note":"Pet"}));
    }
}

/// BN writes `magazine_converted` on nearly every gun and tool, dirt on most
/// guns, and the variables of its type on every memory card. A shopkeeper
/// must still sell such goods, and none of them may carry a record. Only the
/// engraved pistol leaves the stock.
#[test]
fn native_items_keep_ordinary_goods_in_a_merchants_stock() {
    let goods = json!([
        {"typeid":"glock_19","item_vars":{"magazine_converted":"1","dirt":"900"}},
        {"typeid":"grenade_emp","item_vars":{"magazine_converted":"1"}},
        {"typeid":"flashlight","item_vars":{"magazine_converted":"1"}},
        {"typeid":"geiger_off","item_vars":{"magazine_converted":"1"}},
        {"typeid":"usb_drive","item_vars":{"digital_storage_ports":"USB"}},
        {"typeid":"glock_19","item_vars":{"magazine_converted":"1","item_label":"Ruth"}}
    ]);
    let files = Files::new();
    outfit(&files, |n| {
        n["mission"] = json!(3);
        n["inv"] = goods.clone();
    });
    edit_native(&files, "test.sav", |s| s["player"]["inv"] = goods);
    let save = files.load().unwrap();
    drop(files);
    let w = start(&save);
    let n = w.npc(1).unwrap();
    assert_eq!(
        json!(n.stock),
        json!({"flashlight":1,"geiger_off":1,"glock_19":1,"grenade_emp":1,"usb_drive":1})
    );
    let carried = &n.gear.as_ref().unwrap().carried;
    assert_eq!(carried.len(), 1);
    assert_eq!(vars(&w, carried[0]), json!({"item_label":"Ruth"}));
    let records = json!(save).to_string().matches("\"native\"").count();
    assert_eq!(records, 2, "one engraved pistol each");
}

/// A stock is a count and cannot keep a label. The neighbor refuses the
/// labeled hammer, and it stays with its owner. The plain one is sold.
#[test]
fn native_items_with_a_label_are_not_sold() {
    use crt_core::community::NpcAction;
    let files = Files::new();
    edit_native(&files, "test.sav", |s| {
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = json!([
            {"typeid":"hammer","item_vars":{"item_label":"Ada"}},
            {"typeid":"hammer"}
        ]);
    });
    // As in BN, a neighbor without clothes has no room to take anything.
    edit_native(&files, "o.-1.-1", |o| {
        o["npcs"][0]["worn"] = json!([{"typeid":"backpack"}]);
    });
    let save = files.load().unwrap();
    drop(files);
    let mut w = start(&save);
    let (labeled, plain): (Vec<_>, Vec<_>) = all(&w, "hammer")
        .into_iter()
        .partition(|&id| w.item_state(id).is_some());
    let before = state(&w);
    assert_eq!(w.npc_sell_price(1, labeled[0]), None);
    assert!(w.npc_refuses_state(1, labeled[0]) && !w.npc_refuses_state(1, plain[0]));
    assert!(w.interact_npc(1, NpcAction::Sell(labeled[0])).is_err());
    assert_eq!(state(&w), before);
    let stock = w.npc(1).unwrap().stock.get("hammer").copied().unwrap_or(0);
    // A stranger owes nothing, so the player gives the value away.
    let deal = crt_core::community::Deal {
        give: [plain[0]].into(),
        forgive: true,
        ..Default::default()
    };
    w.interact_npc(1, NpcAction::Barter { deal, lesson: None })
        .unwrap();
    assert_eq!(w.npc(1).unwrap().stock["hammer"], stock + 1);
    assert_eq!(vars(&w, labeled[0]), json!({"item_label":"Ada"}));
}

/// Cameras can hold much more text than a checkpoint. Import nine with
/// almost 1 MiB each, six in the pack and three on the ground. Every camera
/// must arrive, a part of them without photos, and the import and a snapshot
/// together must leave half of the 32 MiB of a checkpoint to the world.
#[test]
fn native_items_limit_the_text_of_a_whole_save() {
    let photos = "\"".repeat(1_000_000);
    let camera = json!({"typeid":"camera_pro","item_vars":{"CAMERA_MONSTER_PHOTOS":photos}});
    let save = source(json!(vec![&camera; 6]), json!(vec![&camera; 3]));
    assert!(save
        .warnings()
        .iter()
        .any(|s| s.contains("beyond the limit for one save")));
    let w = layered(&save);
    let cameras = all(&w, "camera_pro");
    assert_eq!(cameras.len(), 9);
    let kept = cameras.iter().filter(|&&id| w.item_state(id).is_some());
    assert_eq!(kept.count(), 4, "two of 2 MB from each importer");
    let size = json!(save).to_string().len() + state(&w).to_string().len();
    assert!(size < 16 << 20, "{size}");
}

/// Required state must not turn into a default when its variables are
/// damaged. Refuse a self-charging cell, a gas mask and a worn shield whose
/// `item_vars` is a list.
#[test]
fn native_items_refuse_damaged_variables_of_required_state() {
    for (slot, item, error) in [
        (
            "inv",
            "huge_atomic_battery_cell",
            "invalid BN battery variables",
        ),
        ("inv", "mask_gas", "invalid BN mask variables"),
        ("worn", "shield_riot", "invalid BN shield variables"),
    ] {
        let load = |vars: Value| {
            let files = Files::new();
            edit_native(&files, "test.sav", |s| {
                s["player"][slot] = json!([{"typeid":item,"item_vars":vars}]);
            });
            files.load()
        };
        assert!(load(json!({})).is_ok(), "{item}");
        let refused = format!("{:#}", load(json!([])).unwrap_err());
        assert!(refused.contains(error), "{refused}");
    }
}

/// A new item gets the same kind of record as an imported one. Write to one
/// of two identical items, clear it again, and refuse what a checkpoint
/// could not hold.
#[test]
fn native_items_accept_state_from_rules_on_new_items() {
    let save = source(json!([]), json!([{"typeid":"antibiotics","charges":1}]));
    let mut w = layered(&save);
    w.place_item_by_id(EAST, "rock", 2).unwrap();
    let ids = all(&w, "rock");
    let before = state(&w);
    let label = |w: &mut World, id, text: &str| {
        w.update_item_state(id, |s| {
            s.vars.insert("item_label".into(), text.into());
        })
    };
    label(&mut w, ids[1], "Throw me").unwrap();
    assert!(w.item_state(ids[0]).is_none());
    let mut w = resume(&save, &w);
    assert_eq!(vars(&w, ids[1]), json!({"item_label":"Throw me"}));
    assert!(label(&mut w, 99_999, "Nobody").is_err());
    assert!(w
        .update_item_state(ids[1], |s| {
            s.vars.insert(String::new(), "?".into());
        })
        .is_err());
    assert_eq!(vars(&w, ids[1]), json!({"item_label":"Throw me"}));
    w.update_item_state(ids[1], |s| s.vars.clear()).unwrap();
    assert!(w.item_state(ids[1]).is_none());
    assert!(!state(&w).to_string().contains("\"native\""));
    assert!(!before.to_string().contains("\"native\""));
}

/// BN counts the turns of a conjured item in `ethereal` and removes it at
/// zero. One without a count goes on the first turn. Import three, save and
/// reload between the steps, and leave the last one on another floor. The
/// ordinary hammer with the same variable, but without the tag, must stay.
#[test]
fn native_items_conjured_in_bn_disappear_on_time() {
    let conjured = |kind: &str, vars: Value| json!({"typeid":kind,"item_tags":["ETHEREAL_ITEM"],"item_vars":vars});
    let save = source(
        json!([
            conjured("knife_combat", json!({"ethereal":"3"})),
            {"typeid":"hammer","item_vars":{"ethereal":"1"}}
        ]),
        json!([
            conjured("rock", json!({"ethereal":"60"})),
            conjured("ax", json!({}))
        ]),
    );
    let mut w = layered(&save);
    let (knife, rock) = (one(&w, "knife_combat"), one(&w, "rock"));
    assert_eq!(w.conjured_seconds(knife), Some(3));
    assert_eq!(w.conjured_seconds(one(&w, "hammer")), None);
    w.advance_time(200).unwrap();
    assert!(all(&w, "ax").is_empty());
    let mut w = resume(&save, &w);
    assert_eq!(w.conjured_seconds(knife), Some(1));
    w.advance_time(100).unwrap();
    assert!(all(&w, "knife_combat").is_empty() && w.item_state(knife).is_none());
    w.travel_native(Vertical::Down).unwrap();
    assert!(w.item_state(rock).is_some(), "still on the upper floor");
    let mut w = resume(&save, &w);
    w.advance_time(6_000).unwrap();
    let mut w = resume(&save, &w);
    assert!(w.item_state(rock).is_none());
    w.travel_native(Vertical::Up).unwrap();
    assert!(all(&w, "rock").is_empty());
    one(&w, "hammer");
}

/// CRT keeps its own conjured items out of vehicles and away from residents,
/// so nothing there counts their turns. The import leaves them out as well,
/// says so, and keeps the ordinary rock beside them.
#[test]
fn native_items_conjured_for_others_are_left_out() {
    let files = Files::new();
    let sword = json!({"typeid":"knife_combat","item_tags":["ETHEREAL_ITEM"],"item_vars":{"ethereal":"900"}});
    outfit(&files, |n| {
        n["weapon"] = sword.clone();
        n["inv"] = json!([sword]);
    });
    let mut row = map();
    row[0]["vehicles"][0]["parts"][1]["items"] = json!([sword, {"typeid":"rock"}]);
    files.map(&row);
    let save = files.load().unwrap();
    drop(files);
    let omitted = "Conjured items in vehicles and with residents were omitted.";
    assert!(save.warnings().contains(omitted));
    assert!(!json!(save).to_string().contains("knife_combat"));
    let w = start(&save);
    assert_eq!(w.vehicle(1).unwrap().cargo.len(), 1);
}

/// BN lets one put a conjured blade into an ordinary sheath, and rounds or a
/// magazine into a gun. Such contents stay inside their container in CRT, so
/// only the container may reach a vehicle or a resident. Hide a conjured item
/// at different depths and check that the rest of each stack arrives.
#[test]
fn native_items_conjured_inside_others_are_left_out() {
    let conjured = |kind: &str| json!({"typeid":kind,"item_tags":["ETHEREAL_ITEM"],"item_vars":{"ethereal":"900"}});
    let holding = |kind: &str, items: Value| json!({"typeid":kind,"contents":{"items":items}});
    let sheath = holding("sheath", json!([conjured("knife_combat")]));
    let stack = json!([
        sheath,
        {"typeid":"sheath","contents":[conjured("knife_combat")]},
        holding("backpack", json!([sheath, conjured("ax"), {"typeid":"rock"}])),
        holding("glock_19", json!([conjured("glockmag")]))
    ]);
    let arrived = ["backpack", "glock_19", "sheath", "sheath"];
    let omitted = "Conjured items in vehicles and with residents were omitted.";
    for resident in [false, true] {
        let files = Files::new();
        let mut row = map();
        row[0]["vehicles"][0]["parts"][1]["items"] = json!([{"typeid":"hammer"}]);
        if resident {
            outfit(&files, |n| {
                n["weapon"] = sheath.clone();
                n["worn"] = json!([]);
                n["inv"] = stack.clone();
            });
        } else {
            row[0]["vehicles"][0]["parts"][1]["items"] = stack.clone();
        }
        files.map(&row);
        let save = files.load().unwrap();
        drop(files);
        assert!(save.warnings().contains(omitted));
        let text = json!(save).to_string();
        for gone in ["knife_combat", "glockmag", "\"ax\"", "conjured"] {
            assert!(!text.contains(gone), "{gone}");
        }
        let w = start(&save);
        let names = |ids: Vec<u64>| {
            let inside: Vec<_> = ids
                .iter()
                .flat_map(|&id| w.nested(id))
                .map(|it| w.item_id(it.kind))
                .collect();
            assert!(
                inside.is_empty() || inside == ["sheath", "rock"],
                "{inside:?}"
            );
            let mut names: Vec<_> = ids
                .into_iter()
                .map(|id| w.item_id(w.cargo_item(id).unwrap().kind).to_owned())
                .collect();
            names.sort();
            names
        };
        if resident {
            let gear = w.npcs().find_map(|n| n.gear.as_ref()).unwrap();
            assert_eq!(names(gear.weapon.into_iter().collect()), ["sheath"]);
            assert_eq!(names(gear.carried.clone()), arrived);
        } else {
            assert_eq!(names(w.vehicle(1).unwrap().cargo.clone()), arrived);
        }
    }
}

/// Items without individual state must not add a field, and a campaign of an
/// earlier wave saves the same bytes as before. Such a campaign also refuses
/// a record that only a later release can have written.
#[test]
fn native_items_do_not_change_earlier_campaigns() {
    let plain = source(
        json!([{"typeid":"hammer"}]),
        json!([{"typeid":"glock_19","contents":{"items":[{"typeid":"glockmag"}]}}]),
    );
    assert!(!json!(plain).to_string().contains("\"native\""));
    assert!(!state(&layered(&plain)).to_string().contains("\"native\""));

    let mut raw = json!(plain);
    rewind(&mut raw, "0.207.0");
    let old: BnSave = serde_json::from_value(raw.clone()).unwrap();
    assert_eq!(json!(old), raw);
    let mut w = layered(&old);
    let hammer = one(&w, "hammer");
    w.advance_time(300).unwrap();
    let saved = state(&w);
    assert!(!saved.to_string().contains("\"native\""));
    assert_eq!(state(&resume(&old, &w)), saved);
    assert!(w
        .update_item_state(hammer, |s| {
            s.vars.insert("item_label".into(), "New".into());
        })
        .is_err());
    assert_eq!(state(&w), saved);

    let forged = json!({"vars":{"item_label":"New"}});
    let mut later = saved.clone();
    later["inventory"]["carried"][0]["object"]["native"] = forged.clone();
    assert!(layered(&old)
        .restore_snapshot(&serde_json::from_value(later).unwrap(), |_| unreachable!())
        .is_err());
    raw["profile"]["items"][0]["native"] = forged;
    let bad: BnSave = serde_json::from_value(raw).unwrap();
    assert!(bad.validate().is_err());
}

/// A damaged import or checkpoint can hold a record that no item can have.
/// Each must fail as a whole instead of losing or sharing state.
#[test]
fn native_items_refuse_impossible_records() {
    let save = source(
        json!([{"typeid":"hammer","item_vars":{"item_label":"Ada"}}]),
        json!([{"typeid":"antibiotics","charges":1}]),
    );
    let w = layered(&save);
    let raw = json!(save);
    let saved = state(&w);
    let carried = saved["inventory"]["carried"].as_array().unwrap();
    let slot = carried
        .iter()
        .position(|r| r["object"]["kind"] == "hammer")
        .unwrap();
    let row = raw["profile"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .position(|r| r["id"] == "hammer")
        .unwrap();
    for bad in [
        json!(null),
        json!({}),
        json!({"vars":{"":"x"}}),
        json!({"vars":{"a":"b"},"other":1}),
        json!({"magazine":{"vars":{"a":"b"}}}),
        json!({"vars":{"a":"x".repeat(1 << 20)}}),
    ] {
        let mut import = raw.clone();
        import["profile"]["items"][row]["native"] = bad.clone();
        assert!(
            serde_json::from_value::<BnSave>(import).map_or(true, |s| s.validate().is_err()),
            "import"
        );
        let mut game = saved.clone();
        game["inventory"]["carried"][slot]["object"]["native"] = bad;
        assert!(
            serde_json::from_value(game).map_or(true, |s| layered(&save)
                .restore_snapshot(&s, |_| unreachable!())
                .is_err()),
            "checkpoint"
        );
    }
}

/// item::reset_cable erases the ends of a cable but keeps its label. The two
/// ends of a connected cable have the same label and different targets. Such
/// a pair must still import as one cable with one labeled spool.
#[test]
fn native_items_allow_a_labeled_vehicle_cable() {
    let end = |y: i32| {
        json!({"id":"jumper_cable","mount_dx":0,"mount_dy":0,"flags":0,
            "base":{"typeid":"jumper_cable","charges":3,"active":true,"item_vars":{
                "item_label":"Long one","p1":"5","source_p1":format!("[-6,{y},0]")}},
            "target_first_x":-6,"target_first_y":y,"target_first_z":0,
            "target_second_x":-6,"target_second_y":y,"target_second_z":0})
    };
    let car = |y: i32, target: i32| {
        json!({"type":"none","posx":6,"posy":y,"faceDir":0,
            "parts":[{"id":"frame_vertical","base":{"typeid":"frame"},"mount_dx":0,"mount_dy":0}, end(target)]})
    };
    let files = Files::new();
    let mut row = map();
    row[0]["vehicles"] = json!([car(4, -5), car(7, -8)]);
    files.map(&row);
    let save = files.load().unwrap();
    drop(files);
    assert!(save.has_vehicle_cables(), "{:?}", save.warnings());
    assert!(!json!(save).to_string().contains("source_p1"));
    let mut w = save.build_nearby(data()).unwrap();
    w.import_bn_save(&save).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    w.enable_vehicle_assembly().unwrap();
    w.enable_vehicle_cables().unwrap();
    save.populate_nearby(&mut w).unwrap();
    let spool = w.vehicle_cables()[0].item;
    assert_eq!(vars(&w, spool), json!({"item_label":"Long one"}));
}

/// BN saves the altruism of a person and marks a shopkeeper with the mission
/// 3. Import one of each and find both in the import, since altruism gives
/// the credit of a trade and a shopkeeper has the room of a shop.
#[test]
fn native_items_import_altruism_and_the_shopkeeper() {
    let files = Files::new();
    edit_native(&files, "o.-1.-1", |o| {
        o["npcs"][0]["personality"] =
            json!({"aggression":0,"bravery":0,"collector":0,"altruism":7});
        o["npcs"][0]["mission"] = json!(3);
    });
    let save = files.load().unwrap();
    drop(files);
    let text = json!(save).to_string();
    let w = start(&save);
    assert!(text.contains("\"altruism\":7"), "{text}");
    assert!(text.contains("\"shopkeeper\":true"), "{text}");
    let quote = w
        .trade_quote(1, &crt_core::community::Deal::default(), 0)
        .unwrap();
    assert!(quote.shopkeeper);
    assert_eq!((quote.room_ml, quote.room_mg), (5_000_000, 5_000_000_000));
    let mut loaded = start(&save);
    loaded
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&loaded), state(&w));
}

/// BN writes a fitted toolmod into the contents of its tool. It must stay
/// there, with or without the IRREMOVABLE tag, and not become a second item. A
/// charge beside an adaptor is reported, and an earlier rule set refuses it.
#[test]
fn native_items_keep_tool_mods_inside_their_tools() {
    let fitted = |tool: &str, part: &str, tags: Value| json!({"typeid":tool,"contents":{"items":[{"typeid":part,"item_tags":tags}]}});
    let mut shears = fitted(
        "elec_shears",
        "magazine_battery_medium_mod",
        json!(["IRREMOVABLE"]),
    );
    shears["charges"] = json!(5);
    let save = source(
        json!([shears, fitted("two_way_radio", "battery_ups", json!([]))]),
        json!([fitted(
            "flashlight",
            "magazine_battery_heavy_mod",
            json!(["IRREMOVABLE"])
        )]),
    );
    assert_eq!(
        save.warnings()
            .iter()
            .filter(|w| w.contains("built-in charge"))
            .collect::<Vec<_>>(),
        ["The elec_shears takes cells now. Its built-in charge was omitted."]
    );
    let w = layered(&save);
    for (tool, part, fixed) in [
        ("elec_shears", "magazine_battery_medium_mod", true),
        ("two_way_radio", "battery_ups", false),
        ("flashlight", "magazine_battery_heavy_mod", true),
    ] {
        let parts = w.toolmods(one(&w, tool));
        assert_eq!(
            parts
                .iter()
                .map(|p| (p.id.as_str(), p.fixed))
                .collect::<Vec<_>>(),
            [(part, fixed)],
            "{tool}"
        );
        assert!(all(&w, part).is_empty(), "{part} is loose");
    }
    resume(&save, &w);

    let mut raw = json!(save);
    rewind(&mut raw, "0.209.0");
    let old: BnSave = serde_json::from_value(raw).unwrap();
    assert!(old.validate().is_err());
}

/// A loaded super soaker in a remote shop used to block the whole world.
/// Put it on a nearby floor and verify its precise load after a checkpoint.
#[test]
fn ground_water_gun_preserves_its_integral_load() {
    let save = source(
        json!([]),
        json!([{"typeid":"super_soaker","charges":8,"curammo":"water"}]),
    );
    let w = layered(&save);
    let id = one(&w, "super_soaker");
    let w = resume(&save, &w);
    assert_eq!(w.instance(id).unwrap().position, Some(EAST));
    let gun = w.ranged_weapon(id).unwrap();
    assert_eq!(gun.ammo, w.map().catalog().item_kind("water"));
    assert_eq!((gun.rounds, gun.capacity), (8, 8));
    assert!(all(&w, "water").is_empty());
}
