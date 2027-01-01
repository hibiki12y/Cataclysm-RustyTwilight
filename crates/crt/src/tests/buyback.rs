//! A filled container that was sold comes back from the list of the resident,
//! as a player presses the keys.
use crt_core::{Direction, Survivor};

use crate::{
    client::tests::{assert_same, checkout},
    controls::{
        panels::tests::{frames, reload},
        CommunityInput, CommunityMenu, Mode, Session,
    },
    mission::{CampaignRules, Start},
};

/// A broker beside a player who carries a bag with a hammer in it, and a
/// sword to pay with. Returns the bag, the hammer and the sword.
fn at_the_broker() -> (Session<'static>, u32, [u64; 3]) {
    let (mut game, npc, items) =
        broker_with(CampaignRules::default(), ["bag_canvas", "hammer", "katana"]);
    game.mission.world.put_in(items[1], items[0]).unwrap();
    (game, npc, items)
}

fn broker_with<const N: usize>(
    rules: CampaignRules,
    gear: [&str; N],
) -> (Session<'static>, u32, [u64; N]) {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: rules,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    // A save starts from the new campaign, so the setup follows it.
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let mission = &mut game.mission;
    let at = mission.world.player();
    let mut free = Direction::ALL.into_iter().filter_map(|d| at.neighbor(d));
    let npc = free
        .find_map(|p| mission.world.spawn_npc("NPC_homeless_broker", p).ok())
        .unwrap();
    let items = gear.map(|id| {
        let kind = data.item_kind(id).unwrap();
        mission.world.give_starting_item(kind).unwrap()
    });
    (game, npc, items)
}

/// Open the page of the broker.
fn visit(game: &mut Session<'static>, npc: u32) {
    game.key('"').unwrap();
    assert_eq!(game.mode, Mode::Community);
    let index = CommunityMenu::neighbors(&game.mission.world)
        .position(|n| n.id == npc)
        .unwrap();
    for _ in 0..index {
        game.key(']').unwrap();
    }
}

/// Choose one carried or held thing in the list that is open.
fn choose(game: &mut Session<'static>, id: u64) {
    let menu = &game.community;
    let npc = menu.selected(&game.mission.world).unwrap();
    let rows = menu.goods(&game.mission.world, npc);
    let row = rows
        .iter()
        .position(|r| r.physical == Some(id))
        .unwrap_or_else(|| {
            let summary: Vec<_> = rows
                .iter()
                .map(|r| (&r.name, r.physical, r.price))
                .collect();
            panic!("item {id} missing from {:?} rows: {summary:?}", menu.input)
        });
    for _ in 0..menu.index {
        game.key('k').unwrap();
    }
    for _ in 0..row {
        game.key('j').unwrap();
    }
    game.key('1').unwrap();
}

/// Choose, then confirm. A second key accepts a lost surplus.
fn confirm(game: &mut Session<'static>) {
    game.key('.').unwrap();
    if game.community.deal.is_some() {
        game.key('.').unwrap();
    }
}

/// The bag is sold with the hammer in it. It stands in the buy list of the
/// broker, and after a save and a load it is bought back whole. Why: BN keeps
/// a traded item in the inventory of the trader, so it can be traded again.
#[test]
fn a_sold_bag_is_bought_back_with_its_contents() {
    let (mut game, npc, [bag, hammer, sword]) = at_the_broker();
    visit(&mut game, npc);
    game.key(CommunityInput::Sell.key()).unwrap();
    choose(&mut game, bag);
    confirm(&mut game);
    assert_eq!(game.mission.world.npc_stocked_items(npc), &[bag]);
    assert!(game.mission.world.instance(bag).is_none());

    if game.mode != Mode::Community {
        visit(&mut game, npc);
    }
    game.key(CommunityInput::Buy.key()).unwrap();
    choose(&mut game, bag);
    for frame in frames(&game) {
        assert!(frame.contains("[1]"), "{frame}");
        assert!(frame.contains(&format!("#{bag} ")), "{frame}");
    }
    let mut game = reload(&game);
    game.key(CommunityInput::Sell.key()).unwrap();
    choose(&mut game, sword);
    confirm(&mut game);

    let world = &game.mission.world;
    assert!(world.npc_stocked_items(npc).is_empty());
    assert!(world.instance(bag).is_some());
    assert_eq!(
        world.nested(bag).map(|i| i.id).collect::<Vec<_>>(),
        [hammer]
    );
    let (mut again, _, _) = at_the_broker();
    again.replay(game.commands()).unwrap();
    assert_same(&again, &game, "replay");
}

/// What: trade lists show the localized liquid name and remaining servings on
/// physical bottles when selling and when buying back (#324). Why:
/// `ware_name` skips `world.bottle` for physical ids and `nested_mark` counts
/// only solids. How: place a full plastic bottle (2/2) and a partially filled
/// plastic jug (3/15) of clean water in player inventory (both >= 80c for
/// `NPC_homeless_broker`), inspect the sell rows in EN and KO, sell the
/// partially filled jug, and inspect the buy-back row on the trader's side.
#[test]
fn physical_bottles_show_liquid_and_servings_on_both_trade_sides() {
    use crate::view::{Language, View};

    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::default(),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let at = game.mission.world.player();
    let npc = Direction::ALL
        .into_iter()
        .filter_map(|d| at.neighbor(d))
        .find_map(|p| game.mission.world.spawn_npc("NPC_homeless_broker", p).ok())
        .unwrap();
    let bottle_kind = data.item_kind("bottle_plastic").unwrap();
    let jug_kind = data.item_kind("jug_plastic").unwrap();
    let water = data.item_kind("water_clean").unwrap();
    let _pack = game
        .mission
        .world
        .give_starting_item(data.item_kind("backpack").unwrap())
        .unwrap();
    let full = game.mission.world.give_starting_item(bottle_kind).unwrap();
    let part = game.mission.world.give_starting_item(jug_kind).unwrap();
    for (id, charges) in [(full, 2), (part, 3)] {
        let dropped = game.mission.world.apply(crt_core::Action::Drop {
            id,
            count: 1,
            position: at,
        });
        assert_eq!(
            game.mission.world.instance(id).unwrap().position,
            Some(at),
            "drop {id}: {dropped:?}"
        );
        game.mission.world.place_liquid(id, water, charges).unwrap();
        let picked = game.mission.world.apply(crt_core::Action::Pickup(id));
        assert!(
            game.mission.world.instance(id).unwrap().position.is_none(),
            "pickup {id}: {picked:?}"
        );
    }

    visit(&mut game, npc);
    game.key(CommunityInput::Sell.key()).unwrap();
    choose(&mut game, part);
    for (language, expect_full, expect_part) in [
        (Language::En, "[clean water ×2]", "[clean water ×3]"),
        (Language::Ko, "[깨끗한 물 ×2]", "[깨끗한 물 ×3]"),
    ] {
        let view = View {
            language,
            color: false,
        };
        let screen = view.frame(&game, 100, 40);
        assert!(
            screen.contains(&format!("#{full} ")) && screen.contains(expect_full),
            "{screen}"
        );
        assert!(
            screen.contains(&format!("#{part} ")) && screen.contains(expect_part),
            "{screen}"
        );
    }

    confirm(&mut game);
    assert_eq!(game.mission.world.npc_stocked_items(npc), &[part]);
    if game.mode != Mode::Community {
        visit(&mut game, npc);
    }
    game.key(CommunityInput::Buy.key()).unwrap();
    choose(&mut game, part);
    for (language, expect_part) in [
        (Language::En, "[clean water ×3]"),
        (Language::Ko, "[깨끗한 물 ×3]"),
    ] {
        let view = View {
            language,
            color: false,
        };
        let screen = view.frame(&game, 100, 40);
        assert!(
            screen.contains(&format!("#{part} ")) && screen.contains(expect_part),
            "{screen}"
        );
    }
}

/// A merchant must keep the writing of the exact garment sold. Sell one
/// of two printed hoodies, reload the offer, buy it back and replay the deal.
#[test]
fn a_printed_item_keeps_its_text_through_a_sale_and_buyback() {
    let setup = || {
        broker_with(
            CampaignRules::default(),
            ["hoodie_drugrug", "hoodie_drugrug", "katana"],
        )
    };
    let (mut game, npc, [first, other, sword]) = setup();
    let writing = |game: &Session, id| {
        game.mission
            .world
            .item_writing(id, game.mission.seed().unwrap())
            .unwrap()
            .to_owned()
    };
    let printed = writing(&game, first);
    let invalid = crt_core::community::Deal {
        give: [first].into(),
        packs: [(first, 2)].into(),
        ..Default::default()
    };
    assert_eq!(
        game.mission
            .world
            .trade_quote(npc, &invalid, 0)
            .unwrap_err()
            .to_string(),
        "not so many packs"
    );
    let kept = writing(&game, other);
    assert_ne!(printed, kept);
    visit(&mut game, npc);
    game.key(CommunityInput::Sell.key()).unwrap();
    choose(&mut game, first);
    confirm(&mut game);
    assert_eq!(game.mission.world.npc_stocked_items(npc), &[first]);
    assert!(game.mission.world.instance(first).is_none());
    assert_eq!(writing(&game, first), printed);
    assert_eq!(writing(&game, other), kept);
    if game.mode != Mode::Community {
        visit(&mut game, npc);
    }
    game.key(CommunityInput::Buy.key()).unwrap();
    choose(&mut game, first);
    let mut game = reload(&game);
    game.key(CommunityInput::Sell.key()).unwrap();
    choose(&mut game, sword);
    confirm(&mut game);
    assert!(game.mission.world.npc_stocked_items(npc).is_empty());
    assert_eq!(writing(&game, first), printed);
    assert_eq!(writing(&game, other), kept);
    let (mut copy, ..) = setup();
    copy.replay(game.commands()).unwrap();
    assert_same(&copy, &game, "printed item");
}

/// Older deals refer to the merchant's count by item type. Selling the
/// same printed garment must still produce that stock on a 0.284 replay.
#[test]
fn a_printed_item_still_joins_the_count_in_an_older_game() {
    let (mut game, npc, [item]) = broker_with(
        CampaignRules::of_release("0.284.0").unwrap(),
        ["hoodie_drugrug"],
    );
    visit(&mut game, npc);
    game.key(CommunityInput::Sell.key()).unwrap();
    choose(&mut game, item);
    confirm(&mut game);
    let game = reload(&game);
    let world = &game.mission.world;
    assert!(world.npc_stocked_items(npc).is_empty());
    assert!(world.npc_buy_price(npc, "hoodie_drugrug").is_some());
}
