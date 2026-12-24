//! A sack keeps everything in it while it is dropped, loaded, carried to
//! another region or offered to a trader, and records still find items in it.

use crt_core::{
    community::{Deal, NpcAction},
    crafting::ItemWork,
    vehicles::VehicleAction::{Retrieve, Store},
    Action, Calendar, Catalog,
    Direction::East,
    MapLibrary, MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const HERE: Point = Point { x: 9, y: 9 };
const BESIDE: Point = Point { x: 8, y: 9 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    let (data, _) = DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_maps(&root).unwrap()
    });
    data
}

fn bare() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(24); 24],"fill_ter":"t_pavement"}))
            .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.set_manual_pickup(true);
    w
}

/// A game before its first move, with every system that the tests use.
fn fresh(wave: Wave) -> World<'static> {
    let mut w = bare();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_wave(wave).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_community(data().community_catalog().unwrap())
        .unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    w.enable_repair_outcomes(42).unwrap();
    w
}

/// The same game with a worn backpack of 15 L.
fn start(wave: Wave) -> World<'static> {
    let mut w = fresh(wave);
    let kind = data().item_kind("backpack").unwrap();
    let pack = w.give_starting_item(kind).unwrap();
    let outcome = w.apply(Action::ToggleInstance(pack));
    assert!(w.instance(pack).unwrap().equipped, "{outcome:?}");
    w
}

fn game() -> World<'static> {
    start(Wave::CURRENT)
}

fn put(w: &mut World, id: &str) -> u64 {
    w.place_single_by_id(BESIDE, id).unwrap()
}

fn carry(w: &mut World, id: &str) -> u64 {
    let item = put(w, id);
    let outcome = w.apply(Action::Pickup(item));
    assert!(matches!(outcome, Outcome::PickedUp(_)), "{id} {outcome:?}");
    item
}

fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Load the save into a new game and check that it writes the same.
fn reload(w: &World, mut fresh: World<'static>) -> World<'static> {
    let saved = serde_json::from_value(save(w)).unwrap();
    fresh.restore_snapshot(&saved, |_| Ok(bare())).unwrap();
    assert_eq!(save(&fresh), save(w));
    fresh
}

struct Tree {
    sack: u64,
    inside: [u64; 4],
}

/// A canvas sack with a hammer, a zipper bag around a screwdriver and a
/// bottle of two charges of water, on the floor beside the survivor. BN:
/// 400 + 566 + 5 + 170 + 13 + 500 = 1654 g and 1000 + 350 + 10 + 40 + 500 =
/// 1900 ml.
fn tree(w: &mut World) -> Tree {
    let [sack, hammer, zipper, driver, bottle] = [
        "bag_canvas",
        "hammer",
        "bag_zipper",
        "screwdriver",
        "bottle_plastic",
    ]
    .map(|id| {
        let item = put(w, id);
        if id == "bottle_plastic" {
            let water = data().item_kind("water_clean").unwrap();
            w.place_liquid(item, water, 2).unwrap();
        }
        w.apply(Action::Pickup(item));
        item
    });
    w.put_in(driver, zipper).unwrap();
    for child in [hammer, zipper, bottle] {
        w.put_in(child, sack).unwrap();
    }
    Tree {
        sack,
        inside: [hammer, zipper, driver, bottle],
    }
}

/// Id, parent, depth, count and dimensions of one nested item.
type Row = (u64, u64, u8, u16, (u64, u64));

/// Every child of the sack.
fn contents(w: &World, sack: u64) -> Vec<Row> {
    w.nested(sack)
        .map(|n| {
            let size = w.nested_dimensions(n.id).unwrap();
            (n.id, n.parent, n.depth, n.count, size)
        })
        .collect()
}

fn whole(w: &World, tree: &Tree) -> Vec<Row> {
    let found = contents(w, tree.sack);
    let [hammer, zipper, driver, bottle] = tree.inside;
    let ids: Vec<_> = found.iter().map(|row| row.0).collect();
    assert_eq!(ids, [hammer, zipper, driver, bottle]);
    // The bottle with its two charges of water.
    assert_eq!(found[3].4, (513_000, 500));
    found
}

fn size(w: &World, id: u64) -> (u64, u64) {
    w.dimensions(w.instance(id).unwrap())
}

/// Dropping a sack costs 100 moves and 1 per 20 ml of the whole sack, so 195.
/// All levels stay in it over the drop, a reload and the pickup.
#[test]
fn a_dropped_sack_keeps_every_level() {
    let mut w = game();
    let tree = tree(&mut w);
    let before = whole(&w, &tree);
    assert_eq!(size(&w, tree.sack), (1_654_000, 1900));
    assert_eq!(w.drop_cost(tree.sack, 1).unwrap(), 195);
    let drop = Action::Drop {
        id: tree.sack,
        count: 1,
        position: BESIDE,
    };
    assert!(matches!(w.apply(drop), Outcome::Dropped(_)));
    let mut w = reload(&w, fresh(Wave::CURRENT));
    assert_eq!(w.instance(tree.sack).unwrap().position, Some(BESIDE));
    assert_eq!(whole(&w, &tree), before);
    w.apply(Action::Pickup(tree.sack));
    assert_eq!(w.instance(tree.sack).unwrap().position, None);
    assert_eq!(whole(&w, &tree), before);
}

/// One sack stays on a floor and one is carried into another region. After a
/// save there and the way back both hold what they held.
#[test]
fn sacks_keep_their_contents_between_regions() {
    let mut w = game();
    let left = tree(&mut w);
    let taken = tree(&mut w);
    let [a, b] = [&left, &taken].map(|t| whole(&w, t));
    w.apply(Action::Drop {
        id: left.sack,
        count: 1,
        position: BESIDE,
    });
    w.enter_zone("lab", Some(bare())).unwrap();
    assert_eq!(whole(&w, &taken), b);
    let mut w = reload(&w, fresh(Wave::CURRENT));
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.instance(left.sack).unwrap().position, Some(BESIDE));
    assert_eq!(w.instance(taken.sack).unwrap().position, None);
    assert_eq!([whole(&w, &left), whole(&w, &taken)], [a, b]);
}

fn park(w: &mut World) -> u32 {
    w.spawn_vehicle("bicycle", Point { x: 10, y: 10 }, East, 0)
        .unwrap()
}

/// A floor sack with `planks` pieces of 4400 ml lumber in it.
fn lumber(w: &mut World, planks: usize) -> u64 {
    let sack = put(w, "bag_canvas");
    for _ in 0..planks {
        let plank = put(w, "2x4");
        w.put_in(plank, sack).unwrap();
    }
    assert_eq!(size(w, sack).1, 1000 + 4400 * planks as u64);
    sack
}

/// Cargo room counts a sack with its contents. A bicycle basket of 20000 ml
/// takes sacks of 14200 and 5400 ml but not 14200 and 9800, which empty would
/// be 2000 ml. The contents ride to another region, survive a reload and come
/// out again, and a refused load or unload changes nothing.
#[test]
fn a_loaded_sack_takes_the_room_of_its_contents() {
    let mut w = game();
    let cart = park(&mut w);
    let [a, b, c] = [3, 1, 2].map(|planks| lumber(&mut w, planks));
    let inside = [a, b].map(|sack| contents(&w, sack));
    w.vehicle_action(cart, Store(a)).unwrap();
    assert_eq!(w.vehicle_storage(cart), Some((14_200, 20_000)));
    assert!(w.instance(a).is_none());
    let before = save(&w);
    assert!(w.vehicle_action(cart, Store(c)).is_err());
    assert_eq!(save(&w), before);
    w.vehicle_action(cart, Store(b)).unwrap();
    assert_eq!(w.vehicle_storage(cart), Some((19_600, 20_000)));
    w.enter_zone("town", Some(bare())).unwrap();
    let mut w = reload(&w, fresh(Wave::CURRENT));
    w.enter_zone("valley", None).unwrap();
    assert_eq!([a, b].map(|sack| contents(&w, sack)), inside);
    // No pocket has room for 14200 ml once a filled one of 1900 ml is in.
    let filler: Vec<_> = std::iter::from_fn(|| {
        let item = put(&mut w, "2x4");
        matches!(w.apply(Action::Pickup(item)), Outcome::PickedUp(_)).then_some(item)
    })
    .collect();
    let before = save(&w);
    assert!(w.vehicle_action(cart, Retrieve(a)).is_err());
    assert_eq!(save(&w), before);
    for id in filler {
        w.apply(Action::Drop {
            id,
            count: 1,
            position: BESIDE,
        });
    }
    w.vehicle_action(cart, Retrieve(a)).unwrap();
    assert_eq!(w.instance(a).unwrap().position, None);
    assert_eq!(size(&w, a).1, 14_200);
    assert_eq!(contents(&w, a), inside[0]);
    assert_eq!(w.vehicle_storage(cart), Some((5400, 20_000)));
}

fn broker(w: &mut World) -> u32 {
    w.spawn_npc("NPC_homeless_broker", Point { x: 10, y: 9 })
        .unwrap()
}

/// BN sells a container with everything in it for the sum of their prices
/// (item::price). A sack of 10 cents with a hammer of 100 is worth 110 to a
/// trader of equal skill. Under items-nested-storage-use the shop keeps the
/// physical container in `stocked_items` beside `stock`, after a reload too.
/// A stranger owes nothing, so the player gives the value away.
#[test]
fn a_filled_sack_is_sold_with_its_contents() {
    let mut w = game();
    let npc = broker(&mut w);
    let [sack, hammer] = ["bag_canvas", "hammer"].map(|id| carry(&mut w, id));
    w.put_in(hammer, sack).unwrap();
    assert_eq!(w.npc_sell_price(npc, sack), Some(110));
    assert!(!w.npc_refuses_contents(npc, sack));
    let mut w = reload(&w, fresh(Wave::CURRENT));
    let deal = Deal {
        give: [sack].into(),
        forgive: true,
        ..Deal::default()
    };
    w.interact_npc(npc, NpcAction::Barter { deal, lesson: None })
        .unwrap();
    let stock = &w.npc(npc).unwrap().stock;
    assert!(!stock.contains_key("bag_canvas") && !stock.contains_key("hammer"));
    assert_eq!(w.npc_stocked_items(npc), &[sack]);
    assert!(w.instance(sack).is_none());
    assert_eq!(
        w.nested(sack).map(|item| item.id).collect::<Vec<_>>(),
        vec![hammer]
    );
    reload(&w, fresh(Wave::CURRENT));
}

/// Under items-nested-storage-use a container holding a liquid or a labeled
/// item is stored as a physical record beside `stock` instead of being
/// refused for its contents. A label on the outer sack itself is still
/// refused with `npc_refuses_state`.
#[test]
fn contents_that_a_stock_cannot_count_keep_a_sack_from_a_sale() {
    let mut w = game();
    let npc = broker(&mut w);
    let [sack, hammer, zipper] = ["bag_canvas", "hammer", "bag_zipper"].map(|id| carry(&mut w, id));
    let bottle = put(&mut w, "bottle_plastic");
    let water = data().item_kind("water_clean").unwrap();
    w.place_liquid(bottle, water, 2).unwrap();
    w.apply(Action::Pickup(bottle));
    let mut light = w.clone();
    light.put_in(zipper, sack).unwrap();
    assert_eq!(light.npc_sell_price(npc, sack), None);
    assert!(!light.npc_refuses_contents(npc, sack));
    light.put_in(hammer, sack).unwrap();
    assert!(light.npc_sell_price(npc, sack) >= Some(110));
    for child in [bottle, hammer] {
        let mut w = w.clone();
        w.put_in(child, sack).unwrap();
        if child == hammer {
            w.update_item_state(hammer, |s| {
                s.vars.insert("item_label".into(), "Ada".into());
            })
            .unwrap();
        }
        assert!(w.npc_sell_price(npc, sack).is_some());
        assert!(!w.npc_refuses_contents(npc, sack));
        assert!(!w.npc_refuses_state(npc, sack));
    }
    w.put_in(hammer, sack).unwrap();
    w.update_item_state(sack, |s| {
        s.vars.insert("item_label".into(), "Ada".into());
    })
    .unwrap();
    assert!(w.npc_refuses_state(npc, sack));
    assert!(!w.npc_refuses_contents(npc, sack));
}

/// Under items-nested-storage-use a vessel with fresh milk, rotten milk or
/// water can be sold with its liquid intact. Per BN `item::price(true)`,
/// rotten liquid adds nothing so the thermos is still worth 100.
#[test]
fn a_bottle_is_refused_for_its_liquid_whatever_the_liquid_is() {
    for (liquid, days) in [("milk", 0), ("milk", 3), ("water_clean", 0)] {
        let mut w = game();
        let npc = broker(&mut w);
        let bottle = put(&mut w, "thermos");
        let kind = data().item_kind(liquid).unwrap();
        w.place_liquid(bottle, kind, 1).unwrap();
        w.apply(Action::Pickup(bottle));
        w.advance_time(days * 8_640_000).unwrap();
        let price = w.npc_sell_price(npc, bottle);
        assert!(price.is_some(), "{liquid} {days}");
        if liquid == "milk" && days == 3 {
            assert_eq!(price, Some(100));
        }
        assert!(!w.npc_refuses_contents(npc, bottle), "{liquid} {days}");
        let empty = carry(&mut w, "thermos");
        assert_eq!(w.npc_sell_price(npc, empty), Some(100));
    }
}

/// Before this rule a campaign gives no new reason: the bottle of water of a
/// 0.209.0 game is refused without a word, its drop, load and sale of an
/// empty sack work, and its save has no contents and loads to the same bytes.
#[test]
fn an_earlier_campaign_trades_and_loads_as_before() {
    let old = Wave::of_release("0.209.0").unwrap();
    let mut w = start(old);
    let npc = broker(&mut w);
    let cart = park(&mut w);
    let bottle = put(&mut w, "bottle_plastic");
    let water = data().item_kind("water_clean").unwrap();
    w.place_liquid(bottle, water, 2).unwrap();
    w.apply(Action::Pickup(bottle));
    let sack = carry(&mut w, "bag_canvas");
    assert!(!w.npc_refuses_contents(npc, bottle));
    assert_eq!(w.npc_sell_price(npc, bottle), None);
    w.vehicle_action(cart, Store(sack)).unwrap();
    w.vehicle_action(cart, Retrieve(sack)).unwrap();
    w.enter_zone("town", Some(bare())).unwrap();
    w.enter_zone("valley", None).unwrap();
    w.interact_npc(npc, NpcAction::Sell(sack)).unwrap();
    assert!(!save(&w).to_string().contains("\"contents\":["));
    reload(&w, fresh(old));
}

/// An interrupted dismantling names its pillow. Put the pillow into a sack
/// and leave that on the floor, in a vehicle or on the floor of another
/// region: the save loads, and after the pillow comes out the work ends with
/// only the moves that were left.
#[test]
fn a_started_job_stays_loadable_with_its_item_in_a_sack() {
    let recipes = data().recipe_catalog().unwrap();
    for place in ["floor", "vehicle", "parked"] {
        let mut w = game();
        let cart = park(&mut w);
        put(&mut w, "knife_butcher");
        let pillow = carry(&mut w, "pillow");
        let sack = carry(&mut w, "bag_canvas");
        let done = w
            .item_work_for(
                recipes,
                pillow,
                ItemWork::Dismantle,
                10,
                &Default::default(),
            )
            .unwrap();
        let left = done.remaining.expect("unfinished");
        w.put_in(pillow, sack).unwrap();
        if place == "vehicle" {
            w.vehicle_action(cart, Store(sack)).unwrap();
        } else {
            w.apply(Action::Drop {
                id: sack,
                count: 1,
                position: BESIDE,
            });
        }
        if place == "parked" {
            w.enter_zone("town", Some(bare())).unwrap();
        }
        let mut w = reload(&w, fresh(Wave::CURRENT));
        if place == "parked" {
            w.enter_zone("valley", None).unwrap();
        }
        if place == "vehicle" {
            w.vehicle_action(cart, Retrieve(sack)).unwrap();
        }
        w.take_out(pillow).unwrap();
        let end = w.item_work(recipes, pillow, ItemWork::Dismantle).unwrap();
        assert_eq!(end.moves, left, "{place}");
        assert!(end.completed, "{place}");
    }
}
