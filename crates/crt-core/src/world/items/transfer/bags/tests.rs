use super::*;
use crate::{Catalog, MapSpec, Survivor, Wave};
use serde_json::json;

const HERE: Point = Point { x: 0, y: 0 };
const BESIDE: Point = Point { x: 1, y: 0 };

fn data() -> &'static Catalog {
    crate::catalog::checkout::data()
}

fn bare() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": ["....."], "fill_ter": "t_floor"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.set_manual_pickup(true);
    w.enable_injuries().unwrap();
    w.enable_senses(crate::Calendar::default()).unwrap();
    w.enable_combat().unwrap();
    w
}

/// A survivor with a backpack on and these things in the pack.
fn packed(items: &[&str]) -> (World<'static>, u64, Vec<u64>) {
    let mut w = bare();
    let mut give = |id: &str| w.give_starting_item(data().item_kind(id).unwrap()).unwrap();
    let bag = give("backpack");
    let ids = items.iter().map(|id| give(id)).collect();
    let worn = w.apply(Action::ToggleInstance(bag));
    assert!(matches!(worn, Outcome::Worn(_)), "{worn:?}");
    (w, bag, ids)
}

fn whole(ids: &[u64]) -> Vec<(u64, u16)> {
    ids.iter().map(|&id| (id, 1)).collect()
}

fn units(ids: &[u64]) -> Vec<(u64, u32)> {
    ids.iter().map(|&id| (id, 1)).collect()
}

/// What: a worn backpack goes down with two things in 250 moves, stays one
/// group through a save, and comes back with one pickup of 100 moves.
/// Why: BN asks 250 moves for the bag alone and lifts the group at once.
/// How: drop, look at the clock and the groups, restore, take all.
#[test]
fn a_bag_goes_down_and_comes_back_with_its_things() {
    let (mut w, bag, ids) = packed(&["rock", "rag", "duffelbag"]);
    let [ids @ .., second] = &ids[..] else {
        unreachable!()
    };
    assert!(matches!(
        w.apply(Action::ToggleInstance(*second)),
        Outcome::Worn(_)
    ));
    // Another rock lies there already and does not belong to the bag.
    w.place_item(BESIDE, data().item_kind("rock").unwrap(), 1)
        .unwrap();
    let start = w.elapsed_moves();
    let outcome = w.drop_bag(bag, &whole(ids), &[], BESIDE).unwrap();
    assert!(matches!(outcome, Outcome::Dropped(_)));
    assert_eq!(w.elapsed_moves() - start, 250);

    let mut back = bare();
    back.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    let place = TransferPlace::Ground(BESIDE);
    let expected = BTreeMap::from([(bag, bag), (ids[0], bag), (ids[1], bag)]);
    assert_eq!(back.bag_groups(place), expected);
    let rocks = |groups: Vec<Vec<u64>>| groups.iter().filter(|g| g.contains(&ids[0])).count();
    assert_eq!(back.pickup_groups(place).len(), 4, "two rocks, two lines");
    assert_eq!(
        back.place_groups(place).len(),
        3,
        "the advanced list has one"
    );
    assert_eq!(rocks(back.pickup_groups(place)), 1);

    let start = back.elapsed_moves();
    let taken = back.pickup_bag(bag, &units(ids), None).unwrap();
    assert!(matches!(taken, Outcome::PickedUp(_)), "{taken:?}");
    assert_eq!(back.elapsed_moves() - start, 100);
    assert_eq!(back.last_pickups().len(), 3);
    for id in ids.iter().chain([&bag]) {
        assert_eq!(back.instance(*id).unwrap().position, None);
        assert_eq!(back.items.native.dropped(*id), None, "no mark in the pack");
    }
    assert!(back.bag_groups(place).is_empty());
}

/// What: the things of a bag that is gone are ordinary things again.
/// Why: BN groups them only while both the bag and a thing lie there.
/// How: take the bag alone, then drop it again without them.
#[test]
fn a_group_ends_with_its_bag() {
    let (mut w, bag, ids) = packed(&["rock", "rag"]);
    w.drop_bag(bag, &whole(&ids), &[], HERE).unwrap();
    assert!(matches!(w.apply(Action::Pickup(bag)), Outcome::PickedUp(_)));
    let place = TransferPlace::Ground(HERE);
    assert!(w.bag_groups(place).is_empty());
    assert!(w.pickup_bag(bag, &units(&ids), None).is_err());
    w.apply(Action::Drop {
        id: bag,
        count: 1,
        position: HERE,
    });
    assert!(w.bag_groups(place).is_empty(), "a new drop is a new group");
}

/// What: things that do not fit into the bag, or that the pockets still hold,
/// are refused, and nothing has changed after it.
/// Why: a record of someone else must not put down the whole pack for free.
/// How: name a thing twice, one that is not carried, and one as spilled while
/// there is room for it.
#[test]
fn a_false_bag_drop_changes_nothing() {
    let (mut w, bag, ids) = packed(&["rock"]);
    let before = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let rock = (ids[0], 1);
    for (contents, spilled) in [
        (vec![], vec![]),
        (vec![rock, rock], vec![]),
        (vec![rock], vec![rock]),
        (vec![(999, 1)], vec![]),
        (vec![(ids[0], 2)], vec![]),
        (vec![(bag, 1)], vec![]),
    ] {
        assert!(w.drop_bag(bag, &contents, &spilled, HERE).is_err());
        let now = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert_eq!(now, before);
    }
}

/// What: the plan fills the bag from the smallest thing up, and what neither
/// the bag nor the pockets hold falls out, all for the moves of the bag.
/// Why: BN `reorder_for_dropping` and the overflow after it.
/// How: carry more than a backpack holds, plan its drop alone, follow the plan
/// and compare the load with the preview.
#[test]
fn a_plan_with_a_bag_is_what_happens() {
    let mut things = vec!["rock"; 6];
    things.extend(["rag", "2x4"]);
    let (mut w, bag, ids) = packed(&things);
    let chosen: BTreeMap<_, _> = [(bag, 1), (ids[0], 1), (ids[6], 1)].into();
    let plan = w.plan_drops(&chosen);
    let load = plan.bags.get(&bag).expect("a bag with things").clone();
    assert!(
        load.contents.iter().any(|&(id, _)| id == ids[0]),
        "{load:?}"
    );
    let start = w.elapsed_moves();
    let within = |id| {
        let mut parts = load.contents.iter().chain(&load.spilled);
        parts.any(|&(part, _)| part == id)
    };
    for drop in &plan.drops {
        if drop.id == bag {
            w.drop_bag(bag, &load.contents, &load.spilled, HERE)
                .unwrap();
            assert_eq!(w.elapsed_moves() - start, 250);
        } else {
            assert!(within(drop.id), "{plan:?}");
        }
    }
    assert_eq!(w.load(), plan.load);
    let groups = w.bag_groups(TransferPlace::Ground(HERE));
    assert_eq!(groups.len(), load.contents.len() + 1);
}

/// What: too much for the pack is a question about the bag and its things
/// together, and with the bag on the back the things have room again.
/// Why: BN adds the weight and the volume of the things to those of the bag.
/// How: put down a full backpack, ask, then wear it with everything.
#[test]
fn a_full_bag_asks_and_can_be_worn_with_its_things() {
    let (mut w, bag, ids) = packed(&["rock"; 6]);
    w.drop_bag(bag, &whole(&ids), &[], HERE).unwrap();
    let problem = w.bag_problem(bag, &units(&ids));
    assert_eq!(problem, Some(PickupProblem::NoRoom));
    assert!(w.pickup_bag(bag, &units(&ids), None).is_err());
    let worn = w
        .pickup_bag(bag, &units(&ids), Some(PickupGear::Wear))
        .unwrap();
    assert!(matches!(worn, Outcome::Worn(_)), "{worn:?}");
    let carried = |&&id: &&u64| w.instance(id).unwrap().position.is_none();
    assert_eq!(ids.iter().filter(carried).count(), ids.len());
}

/// What: a game of the release before keeps single drops, and its save cannot
/// hold a group. Why: closed releases do not change. How: lower the wave of a
/// save with a group, and ask a world of that wave for a plan.
#[test]
fn an_older_release_knows_no_groups() {
    let old = Wave::of_release("0.217.0").unwrap();
    let (mut w, bag, ids) = packed(&["rock"]);
    w.drop_bag(bag, &whole(&ids), &[], HERE).unwrap();
    let mut save = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    save["wave"] = json!(old);
    let save = serde_json::from_value(save).unwrap();
    assert!(bare().restore_snapshot(&save, |_| unreachable!()).is_err());
}

/// What: a backpack and the things around it are a group after an import, and
/// other marks are left out.
/// Why: BN marks everything that was ever put down, also what lies alone.
/// How: a floor with a bag, two of its things, one whose bag is gone and one
/// without a mark, reduced to the records that the import needs.
#[test]
fn an_import_keeps_the_bag_and_its_things_together() {
    let root = std::env::temp_dir().join(format!("crt-bn-bags-{}", std::process::id()));
    std::fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
    let sav = root.join("packer.sav");
    let player = json!({"turn":20000,"player":{
        "id":1,"name":"Packer","abs_pos":[-7,-7,0],"stamina":8000,"focus_pool":100,
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"skills":{},"backlog":[]}});
    std::fs::write(&sav, format!("# version 30\n{player}")).unwrap();
    let region = json!({"layers":vec![json!([["field",32400]]);21],"npcs":[]});
    std::fs::write(root.join("o.-1.-1"), format!("# version 30\n{region}")).unwrap();
    let item = |id: &str, number: u64, bag: u64| {
        json!({"typeid":id,"drop_token":
            {"turn":19990,"drop_number":number,"parent_number":bag}})
    };
    let map = json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",144]],
        "items":[5,5,[item("rock", 2, 4), item("rag", 3, 4), item("backpack", 4, 4),
            item("2x4", 5, 9), {"typeid":"hammer"}]]}]);
    std::fs::write(root.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
    let save = crate::BnSave::load_world(&sav, data());
    std::fs::remove_dir_all(root).unwrap();
    let save = serde_json::to_string(&save.unwrap()).unwrap();
    assert_eq!(save.matches("\"dropped\"").count(), 3, "{save}");
    let save: crate::BnSave = serde_json::from_str(&save).unwrap();

    let mut w = save.build_nearby(data()).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.set_manual_pickup(true);
    w.import_bn_save(&save).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    let named = |id: u64| w.item_id(w.instance(id).unwrap().kind).to_owned();
    let place = TransferPlace::Ground(w.player());
    let groups: BTreeSet<_> = w
        .bag_groups(place)
        .into_iter()
        .map(|(id, bag)| (named(id), named(bag)))
        .collect();
    let pair = |id: &str| (id.to_owned(), "backpack".to_owned());
    assert_eq!(groups, ["backpack", "rag", "rock"].map(pair).into());
}
