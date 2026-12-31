use super::*;
use crate::{
    client::{
        tests::{assert_same, shelter, Table},
        Command, Input, Refused,
    },
    controls::{
        panels::tests::{frames, reload},
        Mode,
    },
    mission::{CampaignRules, Start},
    view::Language,
};
use crt_core::Direction;

/// Use an actual trader with two packs of jerky and an item to sell.
/// Add both after the initial state so a checkpoint can rebuild the start.
fn at_trader() -> (Session<'static>, u32, u64) {
    beside("NPC_homeless_survivor")
}

fn beside(template: &str) -> (Session<'static>, u32, u64) {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let here = world.player();
    let trader = Direction::ALL
        .into_iter()
        .filter_map(|d| here.neighbor(d))
        .find_map(|p| world.spawn_npc(template, p).ok())
        .unwrap();
    let kind = world.map().catalog().item_kind("katana").unwrap();
    let sale = world.give_starting_item(kind).unwrap();
    (game, trader, sale)
}

/// What: the list of a bar names the container and the drink in it. Why: a
/// stock counts the containers under the name of the drink alone, but the
/// player pays for both. How: open the goods of the ranch bartender with the
/// cursor on a drink and read all screens, then load the game.
#[test]
fn a_bar_lists_full_containers() {
    let (mut game, barkeep, _) = beside("ranch_bartender");
    let partner = CommunityMenu::neighbors(&game.mission.world)
        .position(|n| n.id == barkeep)
        .unwrap();
    game.replay(&format!("\"{}b", "]".repeat(partner))).unwrap();
    let world = &game.mission.world;
    let goods = game.community.goods(world, world.npc(barkeep).unwrap());
    let drink = goods
        .iter()
        .position(|row| world.bottle(&row.name).is_some())
        .unwrap();
    let bottle = world.bottle(&goods[drink].name).unwrap();
    let names = [Language::Ko, Language::En].map(|lang| {
        let name = |id| lang.item_name_by_id(world.map().catalog(), id);
        let (vessel, liquid) = (name(&bottle.vessel.id), name(&bottle.liquid.id));
        format!("{vessel} [{liquid} ×{}]", bottle.charges)
    });
    game.replay(&"j".repeat(drink)).unwrap();
    for game in [&game, &reload(&game)] {
        for (i, frame) in frames(game).iter().enumerate() {
            assert!(frame.contains(&names[i / 2]), "{frame}");
        }
    }
}

/// Tab and Shift+Tab arrive as ] and [. Move and save on both sides
/// of a trade. Keep the partner, selected items, count and each cursor,
/// then check that replay carries the purchase without a pickup command.
#[test]
fn scenario_trade_tabs_keep_both_sides_and_typed_count() {
    let (mut game, trader, sale) = at_trader();
    let mut table = Table::new(&game);
    let world = &game.mission.world;
    let partner = CommunityMenu::neighbors(world)
        .position(|n| n.id == trader)
        .unwrap();
    let before = world.elapsed_moves();
    table.type_keys(&format!("\"{}b", "]".repeat(partner)), &mut game);
    assert_eq!(game.community.input, CommunityInput::Buy);
    let world = &game.mission.world;
    let goods = game.community.goods(world, world.npc(trader).unwrap());
    let food = goods.iter().position(|row| row.name == "jerky").unwrap();
    assert_eq!(goods[food].quantity, 2);
    for _ in 0..food {
        table.press(Input::Down, &mut game);
    }
    table.press(Input::Right, &mut game);
    assert_eq!(game.community.draft().take["jerky"], 2);
    table.press(Input::Left, &mut game);
    assert!(game.community.draft().take.is_empty());
    table.press(Input::Char('1'), &mut game);
    let mut game = reload(&game);
    table.press(Input::Right, &mut game);
    assert_eq!(game.community.draft().take["jerky"], 1);
    table.press(Input::Char(']'), &mut game);
    assert_eq!(game.community.input, CommunityInput::Sell);
    assert_eq!(game.community.npc, partner);
    let world = &game.mission.world;
    let goods = game.community.goods(world, world.npc(trader).unwrap());
    let sword = goods
        .iter()
        .position(|row| row.physical == Some(sale))
        .unwrap();
    for _ in 0..sword {
        table.press(Input::Down, &mut game);
    }
    table.press(Input::Right, &mut game);
    let draft = game.community.draft();
    assert!(draft.give.contains(&sale));
    assert_eq!(draft.take["jerky"], 1);
    let mut invalid = game.community.clone();
    invalid.other_trade_index = usize::MAX;
    assert!(!invalid.valid(&game.mission, game.mode));
    let mut restored = reload(&game);
    assert_same(&game, &restored, "pending two-sided trade");
    for frame in frames(&restored) {
        assert!(frame.contains("Tab") && frame.contains("Enter"), "{frame}");
        assert!(!frame.contains("P save") && !frame.contains("P 저장"));
    }
    let snap = crate::view::snapshot::Snapshot::new(
        &restored,
        crate::client::status::Status::default(),
        Language::Ko,
    );
    let goods_nav: Vec<_> = snap
        .navigation
        .iter()
        .filter(|item| item.label == "구매 목록" || item.label == "판매 목록")
        .map(|item| (item.key, item.label.as_str()))
        .collect();
    assert_eq!(goods_nav, vec![(Some(']'), "구매 목록")]);
    // Neither a Talk shortcut nor an unknown key can interrupt a draft.
    for key in ['*', '-', '?'] {
        assert!(restored.key(key).is_err(), "{key}");
        assert!(restored.community.accost.is_none());
        assert_eq!(restored.community.draft(), draft);
    }
    // In a trade, slash edits the filter instead of disarming the trader.
    table.press(Input::Char('/'), &mut restored);
    assert_eq!(restored.community.trade_query(), Some(""));
    assert!(restored.community.accost.is_none());
    table.press(Input::Esc, &mut restored);
    assert_eq!(restored.community.index, sword);
    table.press(Input::Char('['), &mut restored);
    assert_eq!(restored.community.input, CommunityInput::Buy);
    assert_eq!(restored.community.index, food);
    assert_eq!(restored.community.draft(), draft);
    table.done(Command::Key { key: ']' }, &mut restored);
    assert_eq!(restored.community.index, sword);
    assert_eq!(restored.community.npc, partner);
    assert_eq!(restored.community.draft(), draft);
    // Hide the selected sword. The filter must affect neither payment
    // nor replay, even if the other side still has a nonzero cursor.
    table.press(Input::Char('/'), &mut restored);
    table.done(
        Command::Text {
            text: "no such item".into(),
        },
        &mut restored,
    );
    table.press(Input::Enter, &mut restored);
    let mut restored = reload(&restored);
    let world = &restored.mission.world;
    assert!(restored
        .community
        .goods(world, world.npc(trader).unwrap())
        .is_empty());
    assert_eq!(restored.community.draft(), draft);
    assert_eq!(restored.mission.world.elapsed_moves(), before);
    assert!(restored.commands().is_empty());
    table.press(Input::Enter, &mut restored);
    if restored.community.draft().warned {
        table.press(Input::Enter, &mut restored);
    }
    assert_eq!(restored.mode, Mode::Move);
    let world = &restored.mission.world;
    assert_eq!(world.npc(trader).unwrap().stock["jerky"], 1);
    assert!(world.instance(sale).is_none());
    assert!(world.instances().any(|item| item.id > sale
        && world.item_id(item.kind) == "jerky"
        && item.position.is_none()));
    let (mut replay, _, _) = at_trader();
    replay.replay(restored.commands()).unwrap();
    assert_same(&restored, &replay, "confirmed trade");
}

/// Keep three empty drafts with different owners. A search from the
/// first buyer must not apply to the selling pane or another partner.
#[test]
fn a_trade_filter_stays_with_its_partner_and_side() {
    use crate::{
        client::status::status,
        view::{snapshot::Snapshot, Language},
    };
    let (mut game, trader, _) = at_trader();
    let world = &mut game.mission.world;
    let here = world.player();
    let other = Direction::ALL
        .into_iter()
        .filter_map(|d| here.neighbor(d))
        .find_map(|p| world.spawn_npc("NPC_homeless_survivor", p).ok())
        .unwrap();
    let open = |id| {
        let index = CommunityMenu::neighbors(world)
            .position(|n| n.id == id)
            .unwrap();
        format!("\"{}b/", "]".repeat(index))
    };
    let (first, second) = (open(trader), open(other));
    let before = world.elapsed_moves();
    let mut table = Table::new(&game);
    let submit = |game: &Session, table: &Table| {
        let view = Snapshot::for_web(game, status(&table.slots, None, None), Language::Ko);
        let field = view.trade_edit.unwrap();
        Command::SubmitEdit {
            editor: field.editor,
            previous: field.text,
            text: "jerky".into(),
        }
    };
    table.type_keys(&first, &mut game);
    let stale = submit(&game, &table);
    table.press(Input::Esc, &mut game);
    table.type_keys("]/", &mut game);
    assert_eq!(game.community.input, CommunityInput::Sell);
    table.refused(stale.clone(), &mut game, Refused::Text);
    assert_eq!(game.community.trade_query(), Some(""));
    table.press(Input::Esc, &mut game);
    table.press(Input::Esc, &mut game);
    table.type_keys(&second, &mut game);
    assert_eq!(game.community.input, CommunityInput::Buy);
    assert_eq!(
        game.community.selected(&game.mission.world).unwrap().id,
        other
    );
    table.refused(stale, &mut game, Refused::Text);
    assert_eq!(game.community.trade_query(), Some(""));
    table.done(submit(&game, &table), &mut game);
    assert_eq!(game.community.trade_filter(), "jerky");
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), before);
}

/// Open the real search with slash. Try a paste containing shortcut
/// letters and trade punctuation, then browse and reset each list alone.
#[test]
fn scenario_trade_search_is_text_and_pages_keep_each_side() {
    use crate::{
        client::{keys::PAGE, status::status},
        view::{snapshot::Snapshot, Language},
    };
    let (mut game, trader, _) = at_trader();
    let world = &mut game.mission.world;
    let kind = world.map().catalog().item_kind("katana").unwrap();
    for _ in 0..PAGE {
        world.give_starting_item(kind).unwrap();
    }
    let partner = CommunityMenu::neighbors(world)
        .position(|n| n.id == trader)
        .unwrap();
    let mut table = Table::new(&game);
    table.type_keys(&format!("\"{}s/", "]".repeat(partner)), &mut game);
    let before = game.mission.world.elapsed_moves();
    let text = |s: &str| Command::Text { text: s.into() };
    let query = "한글/.\"[qPr]*-";
    table.done(text(query), &mut game);
    table.refused(text("\n"), &mut game, Refused::Text);
    table.refused(
        text(&"x".repeat(CommunityMenu::TRADE_FILTER_LIMIT)),
        &mut game,
        Refused::Text,
    );
    assert_eq!(game.community.trade_query(), Some(query));
    let snapshot = Snapshot::for_web(&game, status(&table.slots, None, None), Language::Ko);
    assert!(snapshot.editing && !snapshot.scrollable && snapshot.navigation.is_empty());
    let field = snapshot.trade_edit.unwrap();
    assert_eq!(field.text, query);
    let mut replaced = reload(&game);
    let submit = |previous: &str| Command::SubmitEdit {
        editor: field.editor.clone(),
        previous: previous.into(),
        text: "katana".into(),
    };
    table.refused(submit("old"), &mut replaced, Refused::Text);
    assert_eq!(replaced.community.trade_query(), Some(query));
    table.done(submit(query), &mut replaced);
    assert_eq!(replaced.community.trade_filter(), "katana");
    assert_eq!(replaced.mission.world.elapsed_moves(), before);
    let mut game = reload(&game);
    table.press(Input::Backspace, &mut game);
    assert_eq!(game.community.trade_query(), query.strip_suffix('-'));
    table.press(Input::Esc, &mut game);
    assert!(!game.editing());
    assert!(game.community.trade_filter().is_empty());
    table.refused(text("qpr"), &mut game, Refused::NotNow);
    table.press(Input::Char('/'), &mut game);
    let sword_filter = "b:m:steel;KaTaNa,-n:keep";
    table.done(text(sword_filter), &mut game);
    table.press(Input::Enter, &mut game);
    table.press(Input::PageDown, &mut game);
    assert_eq!(game.community.index, PAGE);
    table.press(Input::Right, &mut game);
    let draft = game.community.draft();
    assert_eq!(draft.give.len(), 1);
    table.type_keys("]/", &mut game);
    let food_filter = "b:c:food;jerky,-m:steel";
    table.done(text(food_filter), &mut game);
    table.press(Input::Enter, &mut game);
    let mut game = reload(&game);
    assert_eq!(game.community.trade_filter(), food_filter);
    let world = &game.mission.world;
    let goods = game.community.goods(world, world.npc(trader).unwrap());
    assert_eq!(goods.len(), 1);
    assert_eq!(goods[0].name, "jerky");
    table.type_keys("[", &mut game);
    assert_eq!(game.community.index, PAGE);
    assert_eq!(game.community.trade_filter(), sword_filter);
    table.press(Input::PageUp, &mut game);
    assert_eq!(game.community.index, 0);
    table.type_keys("r]", &mut game);
    assert_eq!(game.community.trade_filter(), food_filter);
    table.type_keys("[", &mut game);
    assert!(game.community.trade_filter().is_empty());
    assert_eq!(game.community.draft(), draft);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(game.commands().is_empty());
}

/// What: only people whose dialogue offers a trade trade, and an ally.
/// Why: BN opens the trade with `talk_function::start_trade` alone. The
/// survivor menu sold bandages on credit for every refugee.
/// How: stand beside Boris, who offers none, and ask in the menu and in the
/// core. Then ask a camper, whose dialogue offers one. A game of 0.213.0 still
/// buys from Boris.
#[test]
fn only_a_trader_opens_the_trade() {
    let beside = |mut game: Session<'static>, template: &str| {
        let world = &mut game.mission.world;
        let here = world.player();
        let id = Direction::ALL
            .into_iter()
            .filter_map(|d| here.neighbor(d))
            .find_map(|p| world.spawn_npc(template, p).ok())
            .unwrap();
        let index = CommunityMenu::neighbors(world).position(|n| n.id == id);
        let index = index.unwrap();
        (game, id, format!("\"{}", "]".repeat(index)))
    };
    const BORIS: &str = "refugee_BorisBorichenko";
    let bandage = || crt_core::community::NpcAction::Buy("bandages".into());
    let (mut game, boris, open) = beside(shelter(), BORIS);
    let world = &game.mission.world;
    assert!(world.npc(boris).unwrap().stock.is_empty());
    assert!(world.clone().interact_npc(boris, bandage()).is_err());
    game.replay(&open).unwrap();
    for key in ['b', 's'] {
        assert!(game.key(key).is_err());
        assert_eq!(game.community.input, CommunityInput::Talk);
    }
    let offers = |game: &Session| {
        let (_, actions) = Language::En.actions(game);
        actions.iter().any(|(key, _)| *key == 'b')
    };
    assert!(!offers(&game));

    let (mut game, _, open) = beside(shelter(), "survivor_camper");
    game.replay(&open).unwrap();
    assert!(offers(&game));
    game.key('b').unwrap();
    assert_eq!(game.community.input, CommunityInput::Buy);

    let (data, maps) = crate::client::tests::checkout();
    let options = crt_core::character::CharacterOptions {
        scenario: "evacuee".into(),
        profession: "unemployed".into(),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let old = Start {
        campaign: true,
        scenario_world: true,
        seed: Some(42),
        character: Some(&options),
        survivor: Some(crt_core::Survivor::new(data)),
        campaign_rules: CampaignRules::Wave(crt_core::Wave::of_release("0.213.0").unwrap()),
        ..Default::default()
    };
    let old = Session::new(old.build(data, Some(maps)).unwrap());
    let (mut old, id, open) = beside(old, BORIS);
    old.replay(&format!("{open}b")).unwrap();
    old.mission.world.interact_npc(id, bandage()).unwrap();
}

/// What: a number typed at the row of a held pile sells that many of its
/// packs. Why: BN asks how many charges of the stack go, and a pile in the
/// hands was no ware at all. How: hold three packs of cigarettes as one pile,
/// type 2, look at both screens, reload, confirm and replay the history.
#[test]
fn a_typed_number_sells_a_part_of_the_held_pile() {
    let start = || {
        let (mut game, trader, _) = at_trader();
        let packs = [0; 3].map(|_| crate::controls::gear_testing::give(&mut game, "cig"));
        let world = &mut game.mission.world;
        world.apply(crt_core::Action::Wield(packs[0]));
        assert_eq!(world.weapon_instance(), Some(packs[0]));
        assert_eq!(world.item_units(packs[0]), 60);
        (game, trader, packs[0])
    };
    let (mut game, trader, pile) = start();
    let mut table = Table::new(&game);
    let partner = CommunityMenu::neighbors(&game.mission.world)
        .position(|n| n.id == trader)
        .unwrap();
    table.type_keys(&format!("\"{}s", "]".repeat(partner)), &mut game);
    let world = &game.mission.world;
    let goods = game.community.goods(world, world.npc(trader).unwrap());
    let row = goods.iter().position(|r| r.physical == Some(pile)).unwrap();
    assert_eq!(goods[row].quantity, 3);
    for _ in 0..row {
        table.press(Input::Down, &mut game);
    }
    table.press(Input::Char('2'), &mut game);
    let mut game = {
        let copy = reload(&game);
        assert_same(&game, &copy, "two packs of three");
        copy
    };
    assert_eq!(game.community.draft().packs[&pile], 2);
    for frame in frames(&game) {
        assert!(frame.contains("[2]") && frame.contains("×3"), "{frame}");
    }
    let mut table = Table::new(&game);
    while game.mode == Mode::Community {
        table.press(Input::Enter, &mut game);
    }
    let world = &game.mission.world;
    assert_eq!(world.item_units(pile), 20);
    assert_eq!(world.weapon_instance(), Some(pile));
    assert_eq!(world.npc(trader).unwrap().stock["cig"], 2);
    let (mut again, ..) = start();
    again.replay(game.commands()).unwrap();
    assert_same(&game, &again, "the recorded sale");
}
