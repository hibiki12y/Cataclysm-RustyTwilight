//! The contents of a BN save stay inside their holders. Numbers are those of
//! the BN files, and the capture `nested_contents` measured them in BN.
use super::*;
use crt_core::crafting::{Component, Requirements};

fn holding(kind: &str, items: Value) -> Value {
    json!({"typeid":kind,"contents":{"items":items}})
}

fn counted(kind: &str, charges: u32) -> Value {
    json!({"typeid":kind,"charges":charges})
}

/// bag_canvas[hammer, box_small[bottle_plastic[water_clean x2], bag_plastic[rock]]]
fn tree() -> Value {
    holding(
        "bag_canvas",
        json!([{"typeid":"hammer"}, holding("box_small", json!([
            holding("bottle_plastic", json!([counted("water_clean", 2)])),
            holding("bag_plastic", json!([json!({"typeid":"rock"})]))
        ]))]),
    )
}

fn cell(kind: &str, charges: u32) -> Value {
    holding(kind, json!([counted("battery", charges)]))
}

/// The ground of `source` must hold something.
fn filler() -> Value {
    json!([{"typeid":"ax"}])
}

/// The rules that water purification needs.
fn thirst(w: &mut World<'static>) {
    w.enable_food_temperature().unwrap();
    w.enable_water_sources(7).unwrap();
}

fn separated(save: &BnSave) -> bool {
    save.warnings().iter().any(|s| s.contains("separated"))
}

/// The kind of an item anywhere: on its own or inside another one.
fn kind<'a>(w: &'a World, id: u64) -> &'a str {
    let found = w
        .instance(id)
        .or_else(|| w.cargo_item(id))
        .map(|it| it.kind);
    let found = found.or_else(|| {
        let mut inside = (1..1000).flat_map(|root| w.nested(root));
        inside.find(|n| n.id == id).map(|n| n.kind)
    });
    w.item_id(found.unwrap_or_else(|| panic!("no item {id}")))
}

/// The direct contents of `id` in their order.
fn children(w: &World, id: u64) -> Vec<u64> {
    w.nested(id)
        .filter(|n| n.depth == 1)
        .map(|n| n.id)
        .collect()
}

fn names(w: &World, ids: &[u64]) -> Vec<String> {
    ids.iter().map(|&id| kind(w, id).to_owned()).collect()
}

fn size(w: &World, id: u64) -> (u64, u64) {
    let found = w.instance(id).or_else(|| w.cargo_item(id));
    let size = found.map(|it| w.dimensions(it));
    let (weight, volume) = size.or_else(|| w.nested_dimensions(id)).expect("item");
    (weight / 1000, volume)
}

/// Every level of the capture's tree, with BN's weight and volume.
fn check_tree(w: &World, bag: u64) {
    assert_eq!(kind(w, bag), "bag_canvas");
    let top = children(w, bag);
    assert_eq!(names(w, &top), ["hammer", "box_small"]);
    let inner = children(w, top[1]);
    assert_eq!(names(w, &inner), ["bottle_plastic", "bag_plastic"]);
    assert_eq!(names(w, &children(w, inner[1])), ["rock"]);
    assert!(children(w, inner[0]).is_empty());
    assert_eq!(size(w, bag), (2135, 2350));
    assert_eq!(size(w, top[1]), (1169, 1000));
    assert_eq!(size(w, inner[0]), (513, 500));
    assert_eq!(size(w, inner[1]), (505, 260));
}

/// A 500 ml glass holds two water charges or ten wine charges in a BN store.
/// Reload the ground stack, try to pocket it and compare the actual liquid ids.
#[test]
fn open_glasses_keep_their_drinks_on_the_ground() {
    for (name, charges) in [("water", 2), ("wine_noir", 10)] {
        let glass = holding("glass", json!([counted(name, charges)]));
        let save = source(json!([{"typeid":"bottle_plastic"}]), json!([glass]));
        let w = layered(&save);
        let id = one(&w, "glass");
        let liquid = w.contents(id).unwrap();
        assert_eq!(
            (w.item_id(liquid.kind), u32::from(liquid.charges)),
            (name, charges)
        );
        assert!(all(&w, name).is_empty());
        assert_eq!(w.container_liquid_ml(id), 500);
        let mut loaded = resume(&save, &w);
        assert_eq!(loaded.pickup_preview(id), Outcome::NeedsContainer);
        assert_eq!(loaded.apply(Action::Pickup(id)), Outcome::NeedsContainer);
        let bag = one(&loaded, "backpack");
        assert_eq!(
            loaded.put_in_obstacle(id, bag),
            Some(crt_core::NestDenial::Bucket)
        );
        assert!(loaded.put_in(id, bag).is_err());
        assert_eq!(loaded.instance(id).unwrap().position, Some(EAST));
        assert_eq!(resume(&save, &loaded).contents(id), Some(liquid));
        let bottle = one(&loaded, "bottle_plastic");
        for _ in 0..charges {
            assert_eq!(
                loaded.apply(Action::Pour {
                    from: id,
                    to: bottle
                }),
                Outcome::Poured(liquid.kind)
            );
        }
        assert!(loaded.contents(id).is_none());
        assert!(matches!(
            loaded.apply(Action::Pickup(id)),
            Outcome::PickedUp(_)
        ));
        assert_eq!(resume(&save, &loaded).container_liquid_ml(bottle), 500);
    }
}

/// BN offers to spill a drink that stands open before it takes the glass. The
/// water must lie at the survivor's feet with its charges, and the glass must
/// be empty in the bag after a reload.
#[test]
fn an_open_glass_is_spilled_and_picked_up() {
    use crt_core::{PickupGear, PickupProblem};
    let glass = holding("glass", json!([counted("water", 2)]));
    let save = source(json!([]), json!([glass]));
    let mut w = layered(&save);
    let id = one(&w, "glass");
    assert_eq!(w.pickup_problem(id), Some(PickupProblem::Filled));
    assert!(w
        .first_content(id)
        .is_some_and(|kind| w.item_id(kind) == "water"));
    // The hands keep the drink, and it spills when the glass is put away.
    let mut held = w.clone();
    let wield = held.apply(Action::EquipPickup(id, PickupGear::DropAndWield));
    let wield = match wield {
        Outcome::Wielded(_) => wield,
        _ => held.apply(Action::EquipPickup(id, PickupGear::Wield)),
    };
    assert!(matches!(wield, Outcome::Wielded(_)), "{wield:?}");
    let mut held = resume(&save, &held);
    assert!(held.stow_spills(id));
    assert_eq!(held.contents(id), w.contents(id));
    held.apply(Action::ToggleInstance(id));
    let held = resume(&save, &held);
    assert_eq!((held.weapon_instance(), held.contents(id)), (None, None));
    assert_eq!(held.instance(id).unwrap().position, None);
    assert!(all(&held, "water")
        .iter()
        .all(|&it| held.instance(it).unwrap().position == Some(held.player())));
    assert!(!all(&held, "water").is_empty());
    let spill = w.apply(Action::EquipPickup(id, PickupGear::Spill));
    assert!(matches!(spill, Outcome::PickedUp(_)), "{spill:?}");
    let w = resume(&save, &w);
    assert_eq!(w.contents(id), None);
    assert_eq!(w.instance(id).unwrap().position, None);
    let packs = all(&w, "water");
    assert_eq!(packs.iter().map(|&it| w.item_units(it)).sum::<u32>(), 2);
    for pack in packs {
        assert_eq!(w.instance(pack).unwrap().position, Some(w.player()));
    }
}

/// A step with automatic pickup used to bypass the manual pickup check.
/// Walk over two glasses of the same kind and take only the empty one.
#[test]
fn open_glasses_stay_on_the_ground_during_automatic_pickup() {
    let full = holding("glass", json!([counted("water", 2)]));
    let save = source(json!([]), json!([full, {"typeid":"glass"}]));
    let mut w = layered(&save);
    let glasses = all(&w, "glass");
    assert_eq!(glasses.len(), 2);
    let full = glasses
        .iter()
        .copied()
        .find(|&id| w.contents(id).is_some())
        .unwrap();
    let empty = glasses.into_iter().find(|&id| id != full).unwrap();
    w.set_auto_pickup_enabled(true).unwrap();
    w.add_pickup_rule(crt_core::PickupRule {
        pattern: "glass".into(),
        enabled: true,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(
        w.apply(Action::Step(crt_core::Direction::East)),
        Outcome::Moved
    );
    assert_eq!(w.instance(empty).unwrap().position, None);
    assert_eq!(w.instance(full).unwrap().position, Some(EAST));
    assert_eq!(resume(&save, &w).container_liquid_ml(full), 500);
}

/// Residents move finds directly into their packs. Give the neighbor a rule
/// for glasses, wait for pickup, then reload with only the full one on the floor.
#[test]
fn open_glasses_stay_upright_when_a_resident_collects_glasses() {
    let files = Files::new();
    edit_native(&files, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["active_missions"] = json!([]);
    });
    files.write("master.gsav", json!({"active_missions":[]}));
    outfit(&files, |n| {
        n["abs_pos"] = json!([-6, -6, 0]);
        n["worn"] = json!([{"typeid":"backpack"}]);
        n["inv"] = json!([]);
        n["rules"] = json!({"rule_allow_pick_up":true,"pickup_whitelist":[
            {"rule":"glass","active":true,"exclude":false}
        ]});
    });
    let mut row = map();
    let full = holding("glass", json!([counted("water", 2)]));
    row[0]["items"] = json!([6, 5, [full, {"typeid":"glass"}]]);
    files.map(&row);
    let save = files.load().unwrap();
    let mut w = start(&save);
    for _ in 0..20 {
        w.apply(Action::Wait);
    }
    let carried = &w.npc(1).unwrap().gear.as_ref().unwrap().carried;
    assert_eq!(names(&w, carried), ["glass"]);
    assert!(w.cargo_contents(carried[0]).is_none());
    let mut copy = start(&save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(copy.container_liquid_ml(one(&copy, "glass")), 500);
}

/// A forged checkpoint must obey the same ground and volume limits as an import.
/// Move a full glass to inventory or add a charge to the saved ground stack.
#[test]
fn open_glasses_cannot_move_or_overfill_during_restore() {
    let full = holding("glass", json!([counted("water", 2)]));
    let save = source(json!([]), json!([full]));
    let mut w = layered(&save);
    let original = state(&w);
    for moved in [false, true] {
        let mut raw = original.clone();
        let (ground, index) = raw["zones"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find_map(|zone| {
                let ground = zone["ground"].as_array_mut()?;
                let index = ground
                    .iter()
                    .position(|row| row["object"]["kind"] == "glass")?;
                Some((ground, index))
            })
            .unwrap();
        if moved {
            let mut glass = ground.remove(index);
            glass["object"]["position"] = Value::Null;
            raw["inventory"]["carried"]
                .as_array_mut()
                .unwrap()
                .push(glass);
        } else {
            ground[index]["object"]["liquid"][2] = json!(3);
        }
        let bad = serde_json::from_value(raw).unwrap();
        assert!(w.restore_snapshot(&bad, |_| unreachable!()).is_err());
        assert_eq!(state(&w), original);
    }
}

/// A lidless vessel cannot hold more than its capacity or travel full in a bag.
/// Check malformed charges, loose inventory and a glass nested in a ground bag.
#[test]
fn open_glasses_reject_bad_charges_and_storage() {
    let glass = |n| holding("glass", json!([{"typeid":"water","charges":n}]));
    for item in [
        glass(json!(0)),
        glass(json!(-1)),
        glass(json!(3)),
        glass(json!("two")),
        holding(
            "glass",
            json!([holding("water", json!([{"typeid":"rock"}]))]),
        ),
        holding("backpack", json!([glass(json!(2))])),
    ] {
        let files = Files::new();
        let mut row = map();
        row[0]["items"] = json!([6, 5, [item]]);
        files.map(&row);
        assert!(files.load().is_err(), "{item}");
    }
    let files = Files::new();
    let mut row = map();
    row[0]["vehicles"][0]["parts"][1]["items"] = json!([glass(json!(2))]);
    files.map(&row);
    assert!(files.load().is_err());
    let files = Files::new();
    edit_native(&files, "test.sav", |s| {
        s["player"]["inv"] = json!([glass(json!(2))])
    });
    assert!(files.load().is_err());
}

/// Import a survivor who holds `vessel` in the hands.
fn in_hand(vessel: &Value) -> BnSave {
    let files = native_column();
    edit_native(&files, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = json!([{"typeid":"bat"},{"typeid":"bottle_plastic"}]);
        s["player"]["weapon"] = vessel.clone();
    });
    files.load().unwrap()
}

/// The units of this kind that lie loose on the square of the survivor.
fn at_feet(w: &World, name: &str) -> u32 {
    let kind = data().item_kind(name).unwrap();
    let here = w.items_at(w.player());
    here.iter().filter(|r| r.0 == kind).map(|r| r.1).sum()
}

/// BN keeps the drink in a glass that somebody holds, so such a world must
/// open. Check the liquid after the import and after a load, pour one charge
/// into a bottle, and set the glass down: dropping it spills nothing.
#[test]
fn a_full_glass_stays_full_in_the_hand_and_when_it_is_dropped() {
    let save = in_hand(&holding("glass", json!([counted("water", 2)])));
    let w = layered(&save);
    let glass = one(&w, "glass");
    assert_eq!(w.weapon_instance(), Some(glass));
    assert_eq!(w.container_liquid_ml(glass), 500);
    let mut w = resume(&save, &w);
    let water = w.contents(glass).unwrap().kind;
    let bottle = one(&w, "bottle_plastic");
    assert_eq!(
        w.apply(Action::Pour {
            from: glass,
            to: bottle
        }),
        Outcome::Poured(water)
    );
    let position = w.player();
    assert!(matches!(
        w.apply(Action::Drop {
            id: glass,
            count: 1,
            position
        }),
        Outcome::Dropped(_)
    ));
    assert_eq!(w.weapon_instance(), None);
    assert_eq!(
        (w.container_liquid_ml(glass), at_feet(&w, "water")),
        (250, 0)
    );
    assert_eq!(resume(&save, &w).container_liquid_ml(glass), 250);
}

/// BN `Character::dispose_item` spills an open vessel that goes from the hand
/// into the bag. Put one away, or take the bat in its place, and look for the
/// liquid on the floor. The game must load after each.
#[test]
fn a_full_glass_spills_when_the_hand_puts_it_away() {
    for other in [false, true] {
        let save = in_hand(&holding("glass", json!([counted("wine_noir", 10)])));
        let mut w = layered(&save);
        let glass = one(&w, "glass");
        let id = if other { one(&w, "bat") } else { glass };
        w.apply(Action::ToggleInstance(id));
        assert_eq!(w.weapon_instance(), other.then_some(id));
        assert!(w.instance(glass).unwrap().position.is_none());
        assert_eq!(w.contents(glass), None);
        assert_eq!(
            all(&w, "wine_noir").len(),
            at_feet(&w, "wine_noir") as usize
        );
        assert!(at_feet(&w, "wine_noir") > 0);
        resume(&save, &w);
    }
}

/// BN asks where the drink of an open vessel goes. Pour a part of the wine on
/// the floor, then as much as a bottle takes, and compare the charges, the
/// time and the age. A far square and an empty glass must be refused.
#[test]
fn the_drink_in_the_hand_goes_where_the_survivor_pours_it() {
    let save = in_hand(&holding("glass", json!([counted("wine_noir", 10)])));
    let mut w = layered(&save);
    let (glass, bottle) = (one(&w, "glass"), one(&w, "bottle_plastic"));
    let (id, wine) = w.held_open_drink().unwrap();
    assert_eq!((id, wine.charges), (glass, 10));
    let fresh = w.food(glass).unwrap().freshness;
    let (here, start) = (w.player(), w.elapsed_moves());
    assert!(w
        .pour_out_on(
            Point {
                x: here.x + 2,
                ..here
            },
            1
        )
        .is_err());
    let out = w.pour_out_on(here, 3).unwrap();
    assert_eq!((out.poured, out.left), (3, 7));
    let on_floor = |w: &World| -> u32 {
        let ids = all(w, "wine_noir").into_iter();
        ids.map(|id| u32::from(w.pack_charges(id).unwrap())).sum()
    };
    assert_eq!(on_floor(&w), 3);
    assert_eq!(w.food(glass).unwrap().freshness, fresh);
    let mut w = resume(&save, &w);
    assert_eq!(w.pour_out_vessels(), [bottle]);
    let out = w.pour_out_into(bottle).unwrap();
    assert_eq!((out.poured, out.left), (7, 0));
    assert_eq!(w.contents(bottle).unwrap().charges, 7);
    assert_eq!(w.elapsed_moves() - start, 200);
    assert_eq!(
        (w.held_open_drink(), w.weapon_instance()),
        (None, Some(glass))
    );
    assert!(w.pour_out_on(here, 1).is_err());
    resume(&save, &w);
}

/// CRT has no way to hold a bucket, because BN gives it no damage. It must
/// stand on the floor with its water and not travel in the bag.
#[test]
fn a_full_bucket_from_the_hands_stands_on_the_floor() {
    let save = in_hand(&holding("bucket", json!([counted("water", 16)])));
    let w = resume(&save, &layered(&save));
    let bucket = one(&w, "bucket");
    let held = w.weapon_instance() == Some(bucket);
    assert!(held || w.instance(bucket).unwrap().position.is_some());
    assert_eq!(w.contents(bucket).unwrap().charges, 16);
}

/// A resident holds a full mug as well as the survivor does. A save that
/// moves the mug from the hand to the bag of the resident, or full into the
/// bag of the survivor, must not open.
#[test]
fn a_full_mug_stays_full_in_the_hand_of_a_resident() {
    let files = Files::new();
    outfit(&files, |n| {
        n["weapon"] = holding("ceramic_mug", json!([counted("water", 1)]));
        n["inv"] = json!([]);
    });
    let save = files.load().unwrap();
    let w = start(&save);
    let gear = w.npc(1).unwrap().gear.clone().unwrap();
    let mug = gear.weapon.unwrap();
    assert_eq!(names(&w, &[mug]), ["ceramic_mug"]);
    assert_eq!(w.cargo_contents(mug).unwrap().charges, 1);
    let photo = state(&w);
    let load = |raw: Value| {
        let mut copy = start(&save);
        copy.restore_snapshot(&serde_json::from_value(raw).unwrap(), |_| unreachable!())
            .map(|()| state(&copy))
    };
    assert_eq!(load(photo.clone()).unwrap(), photo);
    let mut forged = photo.clone();
    let cargo = forged["inventory"]["cargo"].as_array_mut().unwrap();
    let index = cargo
        .iter()
        .position(|row| row["object"]["kind"] == "ceramic_mug")
        .unwrap();
    let row = cargo.remove(index);
    forged["inventory"]["carried"]
        .as_array_mut()
        .unwrap()
        .push(row);
    assert!(load(forged).is_err());

    // The bag of a resident is no hand.
    let files = Files::new();
    outfit(&files, |n| {
        n["inv"] = json!([holding("ceramic_mug", json!([counted("water", 1)]))]);
    });
    assert!(files.load().is_err());
}

/// Only a factory package can claim an intact seal or a broken one.
/// Try both flags on the normalized liquid row of an ordinary glass.
#[test]
fn open_glasses_reject_forged_factory_seals() {
    let glass = holding("glass", json!([counted("water", 2)]));
    let save = source(json!([]), json!([glass]));
    for flag in ["bn_sealed", "bn_opened"] {
        let mut raw = serde_json::to_value(&save).unwrap();
        raw["nearby"]["ground"][0][1][0]["flags"] = json!([flag]);
        let changed: BnSave = serde_json::from_value(raw).unwrap();
        assert!(changed.build_nearby(data()).is_err(), "{flag}");
    }
}

/// A BN bag keeps its whole tree in the pack, on the ground, in the cargo of a
/// vehicle and with a resident. Import each, compare every level, weight and
/// volume with BN, and save and load.
#[test]
fn nested_contents_stay_inside_everywhere() {
    let save = source(json!([tree()]), json!([tree()]));
    assert!(!separated(&save));
    let w = resume(&save, &layered(&save));
    let bags = all(&w, "bag_canvas");
    assert_eq!(bags.len(), 2);
    bags.iter().for_each(|&bag| check_tree(&w, bag));
    assert!(all(&w, "hammer").is_empty() && all(&w, "box_small").is_empty());
    for &bag in &bags {
        let mut w = resume(&save, &w);
        let bottle = children(&w, children(&w, bag)[1])[0];
        w.take_out(bottle).unwrap();
        let water = w.contents(bottle).expect("the water stays in its bottle");
        assert_eq!((w.item_id(water.kind), water.charges), ("water_clean", 2));
    }

    let files = Files::new();
    outfit(&files, |n| n["inv"] = json!([tree()]));
    let mut row = map();
    row[0]["vehicles"][0]["parts"][1]["items"] = json!([tree()]);
    files.map(&row);
    let save = files.load().unwrap();
    drop(files);
    assert!(!separated(&save));
    let w = start(&save);
    let mut copy = start(&save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&copy), state(&w));
    for w in [&w, &copy] {
        let cargo = w.vehicle(1).unwrap().cargo.clone();
        assert_eq!(cargo.len(), 1, "one row, one object");
        check_tree(w, cargo[0]);
        let lent = w.npc(1).unwrap().gear.as_ref().unwrap().carried.clone();
        assert_eq!(lent.len(), 1);
        check_tree(w, lent[0]);
    }
}

/// BN keeps the order of its list and reads the old array form as well. Equal
/// items that alternate must keep their places, and both forms give one world.
#[test]
fn nested_contents_keep_their_order_in_both_forms() {
    let list = json!([{"typeid":"hammer"},json!({"typeid":"rock"}),{"typeid":"hammer"},json!({"typeid":"rock"})]);
    let world = |contents: Value| {
        let save = source(
            json!([{"typeid":"box_small","contents":contents}]),
            filler(),
        );
        layered(&save)
    };
    let w = world(json!({ "items": list }));
    let inside = children(&w, one(&w, "box_small"));
    assert_eq!(names(&w, &inside), ["hammer", "rock", "hammer", "rock"]);
    assert_eq!(state(&world(list)), state(&w));
}

/// BN checks no limit when it loads. A bottle with three hammers holds 1050 ml
/// in 500 ml, loads again, gives a hammer back and takes no new one.
#[test]
fn nested_contents_keep_an_overfull_bottle() {
    let hammers = json!([{"typeid":"hammer"},{"typeid":"hammer"},{"typeid":"hammer"}]);
    let save = source(
        json!([holding("bottle_plastic", hammers), {"typeid":"rock"}]),
        filler(),
    );
    assert!(!separated(&save));
    let mut w = resume(&save, &layered(&save));
    let bottle = one(&w, "bottle_plastic");
    assert_eq!(size(&w, bottle), (1711, 500));
    let hammer = children(&w, bottle)[0];
    assert!(w.put_in(one(&w, "rock"), bottle).is_err());
    w.take_out(hammer).unwrap();
    assert_eq!(children(&w, bottle).len(), 2);
    assert!(w.instance(hammer).is_some());
    resume(&save, &w);
}

/// A sheath, a quiver and a backpack have no container slot in CRT, but BN
/// stores items in them. Only the backpack is flexible and grows.
#[test]
fn nested_contents_stay_in_items_without_a_slot() {
    for (holder, child, expected) in [
        ("sheath", json!({"typeid":"knife_combat"}), (758, 500)),
        ("quiver", counted("arrow_wood", 10), (560, 500)),
        ("backpack", json!({"typeid":"rock"}), (1133, 2250)),
    ] {
        let name = child["typeid"].as_str().unwrap().to_owned();
        let save = source(json!([]), json!([holding(holder, json!([child]))]));
        assert!(!separated(&save), "{holder}");
        let mut w = resume(&save, &layered(&save));
        let mut found = all(&w, holder);
        found.retain(|&id| !children(&w, id).is_empty());
        let id = found[0];
        let inside = children(&w, id);
        assert_eq!(names(&w, &inside), [name]);
        assert_eq!(size(&w, id), expected, "{holder}");
        w.take_out(inside[0]).unwrap();
        assert!(children(&w, id).is_empty());
        resume(&save, &w);
    }
}

/// BN weighs a gun by its parts and magazine only, so the casings that a
/// revolver holds add nothing. BN saves two equal casings as one stack of 2,
/// which CRT keeps as two objects because casings do not stack there.
#[test]
fn nested_contents_of_a_gun_weigh_nothing() {
    let casings = json!([{"typeid":"40_casing","charges":2,"item_tags":["CASING"]}]);
    let save = source(json!([holding("sw_610", casings)]), filler());
    assert!(!separated(&save));
    let w = resume(&save, &layered(&save));
    let gun = one(&w, "sw_610");
    assert_eq!(names(&w, &children(&w, gun)), ["40_casing", "40_casing"]);
    assert_eq!(size(&w, gun), (1420, 754));
    assert!(all(&w, "40_casing").is_empty());
}

/// A magazine adds only what sticks out of its well: nothing for a flashlight
/// with a 100 ml well, all 100 ml for a GPS without one. BN's item::volume.
#[test]
fn nested_contents_count_the_magazine_well() {
    for (tool, expected) in [("flashlight", (350, 100)), ("gps_device", (380, 450))] {
        let save = source(
            json!([holding(tool, json!([cell("light_battery_cell", 40)]))]),
            filler(),
        );
        let w = resume(&save, &layered(&save));
        let id = one(&w, tool);
        assert_eq!(size(&w, id), expected, "{tool}");
        let inside = children(&w, id);
        assert_eq!(w.battery(inside[0]).unwrap().charges, 40);
    }
}

/// The cell inside a tool powers it. The purifier and the lamp spend from
/// their own cell and leave a fuller loose one alone, across a save. An empty
/// own cell lets the loose one pay. A cell in a box powers nothing.
#[test]
fn nested_contents_cells_power_their_tool() {
    let water = holding("bottle_plastic", json!([counted("water", 1)]));
    for (own, expected) in [(40, (39, 100)), (0, (0, 99))] {
        let save = source(
            json!([
                holding(
                    "water_purifier",
                    json!([if own > 0 {
                        cell("light_battery_cell", own)
                    } else {
                        json!({"typeid":"light_battery_cell"})
                    }])
                ),
                cell("light_battery_cell", 100),
                water
            ]),
            filler(),
        );
        let start = || {
            let mut w = layered(&save);
            thirst(&mut w);
            w
        };
        let resume = |w: &World| {
            let mut next = start();
            next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
                .unwrap();
            next
        };
        let mut w = resume(&start());
        let inner = children(&w, one(&w, "water_purifier"))[0];
        let loose = one(&w, "light_battery_cell");
        w.purify_water(one(&w, "bottle_plastic")).unwrap();
        let w = resume(&w);
        let charges = |id| w.battery(id).unwrap().charges;
        assert_eq!((charges(inner), charges(loose)), expected);
    }

    let save = source(
        json!([
            holding("flashlight", json!([cell("light_battery_cell", 40)])),
            cell("light_battery_cell", 100)
        ]),
        filler(),
    );
    let mut w = layered(&save);
    let lamp = one(&w, "flashlight");
    let inner = children(&w, lamp)[0];
    let slot = w
        .item_uses()
        .into_iter()
        .find(|it| it.item == lamp && it.denial.is_none())
        .expect("the lamp has power")
        .slot;
    w.use_item(lamp, slot).unwrap();
    assert!(w.tool_running(lamp));
    let mut w = resume(&save, &w);
    assert!(
        children(&w, lamp).is_empty(),
        "the cell moved into the lamp"
    );
    assert!(w.instance(inner).is_none());
    assert_eq!(
        w.battery(one(&w, "light_battery_cell")).unwrap().charges,
        100
    );

    // Switching the imported lamp off puts the original cell back inside.
    w.use_item(lamp, slot).unwrap();
    let w = resume(&save, &w);
    assert_eq!(children(&w, lamp), [inner]);
    assert_eq!(w.battery(inner).unwrap().charges, 39);
    assert_eq!(
        w.battery(one(&w, "light_battery_cell")).unwrap().charges,
        100
    );

    let boxed = holding("box_small", json!([cell("light_battery_cell", 40)]));
    let save = source(json!([{"typeid":"water_purifier"}, boxed, water]), filler());
    let mut w = layered(&save);
    thirst(&mut w);
    assert!(w.water_purification(one(&w, "bottle_plastic")).is_none());
}

/// The same for the Geiger counter and for a recipe that drains a powered
/// tool. Each finds the cell inside its tool and no loose one.
#[test]
fn nested_contents_cells_serve_every_powered_rule() {
    let save = source(
        json!([
            holding("geiger_off", json!([cell("light_battery_cell", 40)])),
            holding("soldering_iron", json!([cell("light_battery_cell", 7)]))
        ]),
        filler(),
    );
    let start = || {
        let mut w = layered(&save);
        w.enable_radiation(7).unwrap();
        w
    };
    let mut w = start();
    let inner = |w: &World, tool: &str| children(w, one(w, tool))[0];
    let geiger = inner(&w, "geiger_off");
    w.scan_radiation(crt_core::Scan::Ground).unwrap();
    assert_eq!(w.battery(geiger).unwrap().charges, 39);
    let iron = inner(&w, "soldering_iron");
    let needs = Requirements {
        components: vec![],
        tools: vec![vec![Component {
            id: "soldering_iron".into(),
            count: 5,
            recoverable: true,
        }]],
        qualities: vec![],
    };
    let recipes = data().recipe_catalog().unwrap();
    let used = w.consume_requirements(recipes, &needs, 1).unwrap();
    assert_eq!(
        used.tools
            .iter()
            .map(|t| (t.id, t.count))
            .collect::<Vec<_>>(),
        [(iron, 5)]
    );
    assert_eq!(w.battery(iron).unwrap().charges, 2);
    assert!(w.consume_requirements(recipes, &needs, 1).is_err());
    let mut next = start();
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&next), state(&w));
}

/// BN adds the charges of all tools of one type. Two soldering irons serve one
/// recipe: the charged cell may be in either of them, or both hold a part.
#[test]
fn nested_contents_cells_of_two_tools_add_up() {
    let needs = Requirements {
        components: vec![],
        tools: vec![vec![Component {
            id: "soldering_iron".into(),
            count: 5,
            recoverable: true,
        }]],
        qualities: vec![],
    };
    let recipes = data().recipe_catalog().unwrap();
    for [first, second] in [[7, 0], [0, 7], [3, 3]] {
        let iron = |charges: u32| {
            if charges == 0 {
                json!({"typeid":"soldering_iron"})
            } else {
                holding(
                    "soldering_iron",
                    json!([cell("light_battery_cell", charges)]),
                )
            }
        };
        let save = source(json!([iron(first), iron(second)]), filler());
        let mut w = layered(&save);
        let left = |w: &World| {
            let cells = all(w, "soldering_iron")
                .into_iter()
                .flat_map(|id| children(w, id));
            cells.map(|id| w.battery(id).unwrap().charges).sum::<u32>()
        };
        w.consume_requirements(recipes, &needs, 1).unwrap();
        assert_eq!(left(&w), first + second - 5, "{first} {second}");
        resume(&save, &w);
    }
}

/// What a deeper level had to separate leaves every holder that cannot keep
/// it. A lit grenade and a liquid without a vessel, two or three levels down,
/// stay outside all of them. The world loads again and the fuse burns.
#[test]
fn nested_contents_separate_from_every_outer_holder() {
    let grenade = json!({"typeid":"grenade_act","active":true,"charges":3});
    let tea = counted("dandelion_tea", 1);
    for (tree, loose) in [
        (
            holding(
                "bag_canvas",
                json!([holding("box_small", json!([grenade]))]),
            ),
            "grenade_act",
        ),
        (
            holding(
                "bag_canvas",
                json!([holding(
                    "box_small",
                    json!([holding("bag_plastic", json!([grenade]))])
                )]),
            ),
            "grenade_act",
        ),
        (
            holding("bag_canvas", json!([holding("sheath", json!([tea]))])),
            "dandelion_tea",
        ),
    ] {
        for (pack, ground) in [(json!([tree]), filler()), (json!([]), json!([tree]))] {
            let save = source(pack, ground);
            assert!(separated(&save), "{loose}");
            let mut w = resume(&save, &layered(&save));
            let bag = one(&w, "bag_canvas");
            let found = one(&w, loose);
            assert!(w.nested(bag).all(|n| n.id != found), "{loose}");
            assert!(w.nested(bag).next().is_some(), "{loose}");
            w.advance_time(100).unwrap();
            resume(&save, &w);
        }
    }
}

/// Of two repair kits of one type the one with a full cell pays, also when the
/// other one comes first.
#[test]
fn nested_contents_second_repair_kit_pays() {
    let kit = |charges| {
        holding(
            "small_repairkit",
            json!([cell("medium_battery_cell", charges)]),
        )
    };
    let (mut w, kits) = gunsmith(json!([kit(1), kit(100)]));
    let part = one(&w, "retool_hc_223");
    let own = children(&w, kits[1])[0];
    let firearm = crt_core::GunModKit::Firearm;
    let odds = w.gun_mod_odds(part, Some(firearm)).unwrap();
    assert_eq!((odds.source, odds.charges), (Some(own), 100));
    w.apply(Action::InstallWithKit(part, firearm));
    assert_eq!(w.battery(own).unwrap().charges, 0);
}

/// A survivor with a carbine, a part for it and these items, and the repair
/// kits among them.
fn gunsmith(extra: Value) -> (World<'static>, Vec<u64>) {
    let mut inv = vec![json!({"typeid":"retool_hc_223"})];
    inv.extend(extra.as_array().unwrap().iter().cloned());
    let player = json!({"turn":90062,"player":{"name":"Range","abs_pos":[-20,60,1],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"base_age":25,"stamina":7654,
        "skills":{"rifle":{"level":4},"mechanics":{"level":2}},
        "worn":[{"typeid":"backpack"}],"weapon":{"typeid":"handmade_carbine"},
        "inv":inv}});
    let save = BnSave::parse(&format!("# version 30\n{player}"), data()).unwrap();
    let spec: crt_core::MapSpec =
        serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.import_bn_save(&save).unwrap();
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    let mut kits = all(&w, "small_repairkit");
    kits.sort_unstable();
    (w, kits)
}

/// A gunsmith's repair kit pays an installation from its own medium cell, and
/// a fuller loose cell stays untouched.
#[test]
fn nested_contents_cell_of_a_repair_kit_pays_an_installation() {
    let (mut w, kits) = gunsmith(json!([
        holding("small_repairkit", json!([cell("medium_battery_cell", 100)])),
        cell("medium_battery_cell", 200)
    ]));
    let kit = kits[0];
    let (own, loose) = (children(&w, kit)[0], one(&w, "medium_battery_cell"));
    let part = one(&w, "retool_hc_223");
    let firearm = crt_core::GunModKit::Firearm;
    let odds = w.gun_mod_odds(part, Some(firearm)).unwrap();
    assert_eq!((odds.source, odds.charges), (Some(own), 100));
    w.apply(Action::InstallWithKit(part, firearm));
    assert_eq!(w.battery(own).unwrap().charges, 0);
    assert_eq!(w.battery(loose).unwrap().charges, 200);
}

/// BN keeps a filled sealed package sealed and opens only an empty one. The
/// first item taken out opens it for good.
#[test]
fn nested_contents_keep_a_package_sealed() {
    let save = source(
        json!([holding("jar_glass_sealed", json!([counted("aspirin", 7)]))]),
        json!([{"typeid":"jar_glass_sealed"}]),
    );
    assert!(!separated(&save));
    let mut w = resume(&save, &layered(&save));
    let jar = one(&w, "jar_glass_sealed");
    assert_eq!(size(&w, jar), (157, 500));
    one(&w, "jar_glass");
    w.take_out(children(&w, jar)[0]).unwrap();
    assert_eq!(kind(&w, jar), "jar_glass");
    resume(&save, &w);
}

/// One CRT vessel holds one liquid and nothing beside it, a stack and a body
/// hold nothing, and a lit fuse burns only outside. Those leave their holder
/// with a warning, and nothing is lost.
#[test]
fn nested_contents_separate_what_cannot_stay() {
    for (holder, items, kept, loose) in [
        (
            "bottle_plastic",
            json!([{"typeid":"hammer"}, counted("water_clean", 1)]),
            vec!["hammer"],
            "bottle_plastic",
        ),
        (
            "bottle_plastic",
            json!([counted("water_clean", 1), counted("milk", 1)]),
            vec![],
            "bottle_plastic",
        ),
        (
            "sheath",
            json!([counted("water_clean", 1)]),
            vec![],
            "bottle_plastic",
        ),
        ("rock", json!([{"typeid":"hammer"}]), vec![], "hammer"),
        (
            "backpack",
            json!([{"typeid":"grenade_act","active":true,"charges":3}]),
            vec![],
            "grenade_act",
        ),
    ] {
        let row = holding(holder, items);
        let save = source(json!([row]), filler());
        assert!(separated(&save), "{holder} {loose}");
        let w = resume(&save, &layered(&save));
        let found = all(&w, holder);
        assert_eq!(names(&w, &children(&w, found[0])), kept, "{holder} {loose}");
        assert!(!all(&w, loose).is_empty(), "{holder} {loose}");
    }
}

/// A conjured blade in a sheath still ends on its turn and takes its own
/// record with it, also after a save in the middle.
#[test]
fn nested_contents_conjured_end_inside() {
    let blade =
        json!({"typeid":"knife_combat","item_tags":["ETHEREAL_ITEM"],"item_vars":{"ethereal":"3"}});
    let save = source(json!([holding("sheath", json!([blade]))]), filler());
    let mut w = layered(&save);
    let sheath = one(&w, "sheath");
    let blade = children(&w, sheath)[0];
    w.advance_time(100).unwrap();
    let mut w = resume(&save, &w);
    w.advance_time(200).unwrap();
    assert!(children(&w, sheath).is_empty() && w.item_state(blade).is_none());
    assert_eq!(w.faded_items().len(), 1);
    resume(&save, &w);
}

/// The items of another floor get new numbers on arrival. Parents, children
/// and the liquid must move together.
#[test]
fn nested_contents_on_another_floor_are_renumbered() {
    let files = native_column();
    let path = files.0.join("maps/-1.-1.-1/-1.-1.-1.map");
    let mut row: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    row[0]["items"] = json!([3, 5, [tree()]]);
    fs::write(path, row.to_string()).unwrap();
    let save = files.load().unwrap();
    drop(files);
    let mut w = layered(&save);
    w.travel_native(Vertical::Down).unwrap();
    let w = resume(&save, &w);
    let bag = one(&w, "bag_canvas");
    check_tree(&w, bag);
    let mut ids: Vec<_> = w.instances().map(|it| it.id).collect();
    ids.extend(w.nested(bag).map(|n| n.id));
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), count, "no id is used twice");
}

/// An import of an earlier release places every item beside its holder, with
/// the numbers it always had, and saves no contents.
#[test]
fn nested_contents_of_an_earlier_campaign_stay_apart() {
    let save = source(json!([]), json!([tree()]));
    let mut raw = json!(save);
    rewind(&mut raw, "0.209.0");
    let old: BnSave = serde_json::from_value(raw).unwrap();
    let w = resume(&old, &layered(&old));
    let bag = one(&w, "bag_canvas");
    assert!(w.nested(bag).next().is_none());
    for (offset, kind) in [
        (1, "hammer"),
        (2, "box_small"),
        (5, "bag_plastic"),
        (6, "rock"),
    ] {
        assert_eq!(one(&w, kind), bag + offset, "{kind}");
    }
    assert!(!state(&w).to_string().contains("\"contents\":[{"));
}

/// BnSave allows 24 levels, the outer item included. One level more is
/// refused at import.
#[test]
fn nested_contents_stop_at_level_24() {
    let chain = |levels: usize| {
        (1..levels).fold(json!({"typeid":"box_small"}), |inner, _| {
            holding("box_small", json!([inner]))
        })
    };
    let save = source(json!([chain(24)]), filler());
    let w = resume(&save, &layered(&save));
    let outer: Vec<_> = all(&w, "box_small");
    assert_eq!(outer.len(), 1);
    assert_eq!(w.nested(outer[0]).count(), 23);
    let files = Files::new();
    edit_native(&files, "test.sav", |s| {
        s["player"]["inv"] = json!([chain(25)])
    });
    assert!(files.load().is_err());
}
