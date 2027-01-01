use super::*;
use crate::{
    client::{
        tests::{assert_same, checkout, shelter, Table},
        Input,
    },
    controls::{
        gear_testing::{check_frames, game, give, reload, send},
        panels::SELECT,
    },
    mission::{CampaignRules, PickupMode, Start},
    view::panels::{current, selected},
};
use crt_core::{character::CharacterOptions, Item, Point, Survivor, Wave};
use serde_json::{json, Value};

fn choose(row: u64, action: char) -> Value {
    json!({"cmd": "choose", "panel": "pickup-rules", "row": row, "action": action.to_string()})
}

fn write(text: &str) -> [Value; 2] {
    [
        json!({"cmd": "text", "text": text}),
        json!({"cmd": "key", "key": "\n"}),
    ]
}

/// A step east or, if a wall stands there, another one, with the square that
/// it reaches.
fn open_step(game: &Session) -> (char, Point) {
    let here = game.mission.world.player();
    [('d', 1, 0), ('a', -1, 0), ('s', 0, 1), ('w', 0, -1)]
        .into_iter()
        .find_map(|(key, dx, dy)| {
            let at = Point {
                x: here.x.checked_add_signed(dx)?,
                y: here.y.checked_add_signed(dy)?,
            };
            let mut probe = Session::new(game.mission.clone());
            let _ = probe.key(key);
            (probe.mission.world.player() == at).then_some((key, at))
        })
        .expect("an open square beside the start")
}

/// The player adds two rules in the list, changes one, removes one and walks
/// over two items: only the one that the rules name comes along. The rules
/// stay after a save and the recorded choices give the same game again.
#[test]
fn rules_from_the_list_decide_what_a_step_picks_up() {
    let start = || {
        let (mut game, _) = game(CampaignRules::default(), &[]);
        let (key, at) = open_step(&game);
        for id in ["rag", "rock"] {
            game.mission.world.place_item_by_id(at, id, 1).unwrap();
        }
        (game, key)
    };
    let (mut game, key) = start();
    let mut table = Table::new(&game);
    send(
        &mut table,
        json!({"cmd": "panel", "id": "pickup-rules"}),
        &mut game,
    );
    let list = current(&game, Language::En).unwrap();
    assert!(list.switched.is_none());
    assert!(!list.actions.iter().any(|a| a.key == Some(OPTION)));
    check_frames(&game, |language| {
        vec![
            language
                .text("규칙 없음, 모두 줍습니다", "no rule, takes all")
                .into(),
            language.text("추가 (*, ?)", "Add (*, ?)").into(),
        ]
    });
    for pattern in ["rock", "rag"] {
        send(&mut table, choose(0, ADD), &mut game);
        for command in write(pattern) {
            send(&mut table, command, &mut game);
        }
    }
    // The first rule now leaves the rock, and a third is added and deleted.
    send(&mut table, choose(1, SELECT), &mut game);
    send(&mut table, choose(1, MODE), &mut game);
    send(&mut table, choose(0, ADD), &mut game);
    for command in write("*") {
        send(&mut table, command, &mut game);
    }
    send(&mut table, choose(3, DELETE), &mut game);
    send(&mut table, choose(2, TOGGLE), &mut game);
    send(&mut table, choose(2, TOGGLE), &mut game);
    check_frames(&game, |language| {
        vec![
            language
                .text("포함 규칙만 줍습니다", "only included items")
                .into(),
            "[-]".into(),
            "[+]".into(),
        ]
    });
    assert_eq!(game.mission.world.pickup_rules().len(), 2);

    let mut game = {
        let copy = reload(&game);
        assert_same(&game, &copy, "saved with rules");
        copy
    };
    send(&mut table, json!({"cmd": "back"}), &mut game);
    let count = |game: &Session, id: &str| {
        let world = &game.mission.world;
        let kind: Item = world.map().catalog().item_kind(id).unwrap();
        world.count(kind)
    };
    send(
        &mut table,
        json!({"cmd": "key", "key": key.to_string()}),
        &mut game,
    );
    assert_eq!(count(&game, "rag"), 1);
    assert_eq!(count(&game, "rock"), 0);

    let (mut copy, _) = start();
    copy.replay(game.commands()).unwrap();
    assert_same(&game, &copy, "replayed");
}

/// A campaign of a released version has no such list, as before.
#[test]
fn an_old_campaign_has_no_rule_list() {
    let old = CampaignRules::Wave(Wave::of_release("0.209.0").unwrap());
    let (mut game, _) = game(old, &[]);
    assert!(game.open_panel(PANEL.id).is_err());
    assert!(game.lists().all(|def| def.id != PANEL.id));
}

/// A rule made from a carried item shows its name in the player's language
/// and takes only that type. The inventory marks a favourite with a star. Both
/// stay over a save and replay.
#[test]
fn a_rule_from_an_item_and_a_favorite_from_the_inventory() {
    let start = || game(CampaignRules::default(), &["rock"]);
    let (mut game, ids) = start();
    let rock = ids[0];
    let mut table = Table::new(&game);
    send(
        &mut table,
        json!({"cmd": "panel", "id": "pickup-rules"}),
        &mut game,
    );
    send(&mut table, choose(0, FROM_ITEM), &mut game);
    check_frames(&game, |language| {
        vec![language.text("규칙에 넣을 물품", "Item for a rule").into()]
    });
    send(&mut table, choose(ITEM_ROWS + rock, '.'), &mut game);
    let rules = game.mission.world.pickup_rules();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].pattern, "rock");

    send(&mut table, json!({"cmd": "back"}), &mut game);
    send(&mut table, json!({"cmd": "back"}), &mut game);
    game.key(';').unwrap();
    for ch in rock.to_string().chars() {
        game.key(ch).unwrap();
    }
    check_frames(&game, |language| {
        vec![language.text("즐겨찾기", "Favorite").into()]
    });
    game.key('o').unwrap();
    assert!(game.mission.world.item_favorite(rock));

    let copy = reload(&game);
    assert_same(&game, &copy, "saved with a favourite");
    assert!(copy.mission.world.item_favorite(rock));
    let (mut again, _) = start();
    again.replay(game.commands()).unwrap();
    assert!(again.mission.world.item_favorite(rock));
}

fn manual_shelter() -> Session<'static> {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Kim".into()),
        scenario: "evacuee".into(),
        profession: "unemployed".into(),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let start = Start {
        campaign: true,
        scenario_world: true,
        frontier_spawns: Some(false),
        seed: Some(42),
        character: Some(&options),
        survivor: Some(Survivor::new(data)),
        combat: true,
        ranged: true,
        pickup: PickupMode::Manual,
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    game.mission.world.set_pickup_limit_capacity(true).unwrap();
    game
}

fn open_manager(table: &mut Table, game: &mut Session<'static>) {
    send(table, json!({"cmd": "panel", "id": PANEL.id}), game);
}

/// Use the actual command sent to the browser, including the selected row.
fn click(table: &mut Table, game: &mut Session<'static>, key: char) {
    let list = current(game, Language::Ko).unwrap();
    let action = list
        .actions
        .into_iter()
        .find(|a| a.key == Some(key))
        .unwrap();
    table.done(action.pick, game);
}

fn add(table: &mut Table, game: &mut Session<'static>, pattern: &str) {
    click(table, game, ADD);
    for command in write(pattern) {
        send(table, command, game);
    }
}

/// The option can turn on without picking everything up. Walk over a rag
/// with and without a matching rule, then compare whole saves and replays.
#[test]
fn scenario_option_needs_an_include_and_preserves_the_carry_policy() {
    let start = || {
        let mut game = manual_shelter();
        let (key, at) = open_step(&game);
        let rag = game.mission.world.place_single_by_id(at, "rag").unwrap();
        (game, key, at, rag)
    };
    for include in [false, true] {
        let (mut game, key, at, rag) = start();
        let mut table = Table::new(&game);
        let before = game.mission.world.elapsed_moves();
        open_manager(&mut table, &mut game);
        assert!(!game.mission.world.auto_pickup_enabled());
        check_frames(&game, |lang| {
            vec![lang.text("자동 줍기 꺼짐", "Auto pickup OFF").into()]
        });
        click(&mut table, &mut game, OPTION);
        assert!(game.mission.world.auto_pickup_enabled());
        check_frames(&game, |lang| {
            vec![lang.text("포함 규칙 없음", "no include rules").into()]
        });
        if include {
            add(&mut table, &mut game, "rag");
        }
        let mut copy = reload(&game);
        assert_same(&game, &copy, "manager open");
        assert!(copy.mission.world.manual_pickup());
        assert!(copy.mission.world.auto_pickup_enabled());
        assert!(copy.mission.world.pickup_limit_capacity());
        assert_eq!(copy.mission.world.elapsed_moves(), before);
        table.press(Input::Esc, &mut copy);
        table.press(Input::Char(key), &mut copy);
        assert_eq!(copy.mission.world.player(), at);
        assert_eq!(
            copy.mission.world.instance(rag).unwrap().position,
            (!include).then_some(at)
        );
        let (mut replay, ..) = start();
        replay.replay(copy.commands()).unwrap();
        assert_same(&copy, &replay, "option, rule and walking");
    }
}

/// Copy an inactive exclusion, edit its pattern after a reload and reorder
/// it twice. BN's + moves toward the end of the last-match-wins list.
#[test]
fn scenario_edits_follow_the_rule_and_replay_the_original_rows() {
    let mut game = manual_shelter();
    let mut table = Table::new(&game);
    open_manager(&mut table, &mut game);
    add(&mut table, &mut game, "rock");
    add(&mut table, &mut game, "rag");
    assert_eq!(selected(&game), Some(2));
    click(&mut table, &mut game, MODE);
    click(&mut table, &mut game, DISABLE);
    let disabled = game.commands().to_owned();
    click(&mut table, &mut game, DISABLE);
    assert_eq!(game.commands(), disabled);
    click(&mut table, &mut game, COPY);
    assert_eq!(selected(&game), Some(3));
    let rules = game.mission.world.pickup_rules();
    assert_eq!(rules[1], rules[2]);
    assert!(rules[2].exclude && !rules[2].enabled);
    for lang in [Language::En, Language::Ko] {
        let list = current(&game, lang).unwrap();
        let cells = &list.rows[2].cells;
        assert_eq!(cells[2], lang.text("제외", "Exclude"));
        assert_eq!(cells[3], lang.text("비활성", "Disabled"));
    }
    table.press(Input::Enter, &mut game);
    assert_eq!(game.text_field().unwrap().text, "rag");
    let mut copy = reload(&game);
    for command in write("*") {
        send(&mut table, command, &mut copy);
    }
    click(&mut table, &mut copy, ENABLE);
    let enabled = copy.commands().to_owned();
    click(&mut table, &mut copy, ENABLE);
    click(&mut table, &mut copy, HIGHER);
    assert_eq!(copy.commands(), enabled);
    click(&mut table, &mut copy, LOWER);
    assert_eq!(selected(&copy), Some(2));
    let moved = &copy.mission.world.pickup_rules()[1];
    assert_eq!(moved.pattern, "rag*");
    assert!(moved.enabled && moved.exclude);
    click(&mut table, &mut copy, HIGHER);
    assert_eq!(selected(&copy), Some(3));
    assert_eq!(copy.mission.world.pickup_rules()[2].pattern, "rag*");
    click(&mut table, &mut copy, DELETE);
    assert_eq!(selected(&copy), Some(2));
    assert_eq!(copy.mission.world.pickup_rules().len(), 2);
    assert!(!copy.mission.world.auto_pickup_enabled());
    table.press(Input::Esc, &mut copy);
    let mut replay = manual_shelter();
    replay.replay(copy.commands()).unwrap();
    assert_same(&copy, &replay, "copy, edit, move and remove");
}

/// The test page previews the selected pattern against every catalog type,
/// even while disabled, and cannot execute actions belonging to the manager.
#[test]
fn scenario_rule_test_is_read_only_localized_and_restorable() {
    let mut game = manual_shelter();
    let mut table = Table::new(&game);
    open_manager(&mut table, &mut game);
    add(&mut table, &mut game, "no_such_pickup_item");
    click(&mut table, &mut game, TEST);
    assert!(current(&game, Language::En).unwrap().rows.is_empty());
    assert!(current(&game, Language::Ko).unwrap().empty.is_some());
    table.press(Input::Esc, &mut game);
    add(&mut table, &mut game, "AP?LE");
    click(&mut table, &mut game, DISABLE);
    let before = game.commands().to_owned();
    click(&mut table, &mut game, TEST);
    let world = &game.mission.world;
    for lang in [Language::Ko, Language::En] {
        let list = current(&game, lang).unwrap();
        assert!(list.actions.is_empty());
        assert_eq!(list.rows.len(), 1);
        assert_eq!(list.rows[0].cells[1], lang.text("사과", "apple"));
        assert!(list
            .title
            .contains(lang.text("일치하는 물품", "Matching items")));
    }
    let mut invalid = game.panel().unwrap().clone();
    invalid.pages[0].row = 3;
    assert!(!invalid.valid_pickup_rules(&game));
    let mut restored = reload(&game);
    assert_same(&game, &restored, "test matches");
    table.press(Input::Esc, &mut restored);
    assert_eq!(selected(&restored), Some(2));
    assert_eq!(restored.commands(), before);
    assert!(!restored.mission.world.pickup_rules()[1].enabled);

    // A broad test must keep the complete catalog navigable in the browser.
    add(&mut table, &mut restored, "*");
    click(&mut table, &mut restored, TEST);
    let matches = current(&restored, Language::En).unwrap();
    assert_eq!(matches.rows.len(), world.map().catalog().item_count());
    assert!(serde_json::to_vec(&matches).unwrap().len() < 4 * 1024 * 1024);
    table.press(Input::End, &mut restored);
    assert_eq!(selected(&restored), matches.rows.last().map(|row| row.id));
}

/// Earlier scenario saves defaulted to taking everything. Their recorded
/// t command must still toggle a rule, and the player can now switch off
/// auto pickup altogether without changing the original starting mode.
#[test]
fn earlier_scenario_can_disable_pickup_and_replay_its_old_toggle() {
    let mut game = shelter();
    game.replay("{pickup-rules:0:pattern=726167}{pickup-rules:1:t}")
        .unwrap();
    assert!(!game.mission.world.pickup_rules()[0].enabled);
    let mut table = Table::new(&game);
    open_manager(&mut table, &mut game);
    assert!(game.mission.world.auto_pickup_enabled());
    assert!(current(&game, Language::En)
        .unwrap()
        .title
        .contains("all items"));
    click(&mut table, &mut game, OPTION);
    assert!(!game.mission.world.auto_pickup_enabled());
    assert!(!game.mission.world.manual_pickup());
    table.press(Input::Esc, &mut game);
    let mut replay = shelter();
    replay.replay(game.commands()).unwrap();
    assert_same(&game, &replay, "legacy toggle preserved");
    assert_same(&game, &reload(&game), "legacy option preserved");
}

/// Add a default and an exception to a seed 42 shelter. Character rules
/// override global rules even when the global rule was added last. Move
/// between the tabs, resume a preview and compare the walk with its replay.
#[test]
fn scenario_rule_scopes_move_and_replay_in_match_order() {
    let start = || {
        let mut game = manual_shelter();
        let (key, at) = open_step(&game);
        let rag = game.mission.world.place_single_by_id(at, "rag").unwrap();
        let rock = game.mission.world.place_single_by_id(at, "rock").unwrap();
        (game, key, at, rag, rock)
    };
    let (mut game, key, at, rag, rock) = start();
    let mut table = Table::new(&game);
    open_manager(&mut table, &mut game);
    let tabs = |game: &Session| current(game, Language::En).unwrap().tabs.unwrap();
    assert_eq!(tabs(&game).labels, ["Global", "Character"]);
    assert_eq!(tabs(&game).active, 0);
    check_frames(&game, |language| {
        vec![language
            .text("[전역]  캐릭터", "[Global]  Character")
            .into()]
    });
    let before = game.commands().to_owned();
    click(&mut table, &mut game, 't');
    assert_eq!(tabs(&game).active, 1);
    assert!(current(&game, Language::Ko).unwrap().rows.is_empty());
    assert_eq!(game.commands(), before);
    add(&mut table, &mut game, "rag");
    click(&mut table, &mut game, MODE);
    table.press(Input::Char('['), &mut game);
    assert_eq!(tabs(&game).active, 0);
    assert!(current(&game, Language::En).unwrap().rows.is_empty());
    add(&mut table, &mut game, "*");
    click(&mut table, &mut game, COPY);
    click(&mut table, &mut game, DISABLE);
    click(&mut table, &mut game, 'g');
    assert_eq!(tabs(&game).active, 1);
    check_frames(&game, |language| {
        vec![language
            .text("전역  [캐릭터]", "Global  [Character]")
            .into()]
    });
    let rules = current(&game, Language::En).unwrap();
    assert_eq!(rules.rows.len(), 2);
    assert_eq!(rules.rows[0].cells, ["1", "rag", "Exclude", "Enabled"]);
    assert_eq!(rules.rows[1].cells, ["2", "*", "Include", "Disabled"]);
    assert!(rules.rows[1].selected);
    let before = game.commands().to_owned();
    click(&mut table, &mut game, HIGHER);
    click(&mut table, &mut game, TEST);
    assert!(current(&game, Language::En).unwrap().tabs.is_none());
    let mut copy = reload(&game);
    assert_same(&game, &copy, "character test page");
    table.press(Input::Esc, &mut copy);
    assert_eq!(tabs(&copy).active, 1);
    assert_eq!(copy.commands(), before);
    click(&mut table, &mut copy, 'g');
    assert_eq!(tabs(&copy).active, 0);
    let rules = current(&copy, Language::En).unwrap();
    assert_eq!(rules.rows.len(), 2);
    assert!(rules.rows[1].selected);
    click(&mut table, &mut copy, DELETE);
    click(&mut table, &mut copy, HIGHER);
    assert_eq!(copy.mission.world.pickup_rules()[0].pattern, "*");
    click(&mut table, &mut copy, OPTION);
    table.press(Input::Esc, &mut copy);
    table.press(Input::Char(key), &mut copy);
    assert_eq!(copy.mission.world.instance(rag).unwrap().position, Some(at));
    assert_eq!(copy.mission.world.instance(rock).unwrap().position, None);
    let (mut replay, ..) = start();
    replay.replay(copy.commands()).unwrap();
    assert_same(&copy, &replay, "scoped pickup and walking");
}

/// A rule added from an item belongs to the tab where the picker opened.
/// Restore it over an older unscoped list, then verify the inventory's
/// character-only shortcut cannot remove the global rule.
#[test]
fn scenario_pickup_item_picker_retains_scope_and_legacy_rules() {
    let start = || {
        let mut game = manual_shelter();
        let rock = give(&mut game, "rock");
        (game, rock)
    };
    let (mut game, rock) = start();
    game.replay("{pickup-rules:0:pattern=726167}").unwrap();
    let mut table = Table::new(&game);
    open_manager(&mut table, &mut game);
    assert!(current(&game, Language::En).unwrap().rows.is_empty());
    let mut old = game.panel().unwrap().clone();
    old.tab = None;
    old.row = Some(1);
    game.restore_panel(old).unwrap();
    let list = current(&game, Language::En).unwrap();
    assert_eq!(list.tabs.unwrap().active, 1);
    assert_eq!(list.rows[0].cells[1], "rag");
    let mut wrong = game.panel().unwrap().clone();
    wrong.tab = Some(1);
    assert!(game.restore_panel(wrong.clone()).is_err());
    wrong.tab = Some(2);
    assert!(game.restore_panel(wrong).is_err());
    click(&mut table, &mut game, 'b');
    click(&mut table, &mut game, FROM_ITEM);
    let mut restored = reload(&game);
    assert_same(&game, &restored, "global item picker");
    send(&mut table, choose(ITEM_ROWS + rock, EDIT), &mut restored);
    table.press(Input::Esc, &mut restored);
    let list = current(&restored, Language::En).unwrap();
    assert_eq!(list.tabs.unwrap().active, 0);
    assert_eq!(list.rows[0].cells[1], "rock");
    let world = &restored.mission.world;
    assert_eq!(world.global_pickup_rule_count(), 1);
    assert_eq!(rule_of(world, world.instance(rock).unwrap().kind), None);
    table.press(Input::Esc, &mut restored);
    let (mut replay, _) = start();
    replay.replay(restored.commands()).unwrap();
    assert_same(&restored, &replay, "scoped item choice");
}

/// A delayed Copy cannot target a rule hidden by a search or left on
/// the other tab. Only tab navigation and whole-list actions remain.
#[test]
fn scenario_pickup_manager_refuses_hidden_rule_commands() {
    let mut game = manual_shelter();
    let mut table = Table::new(&game);
    open_manager(&mut table, &mut game);
    add(&mut table, &mut game, "rag");
    let list = current(&game, Language::En).unwrap();
    let copy = list
        .actions
        .iter()
        .find(|item| item.key == Some(COPY))
        .unwrap()
        .pick
        .clone();
    let before = game.commands().to_owned();
    table.press(Input::Char('/'), &mut game);
    for command in write("no_match") {
        send(&mut table, command, &mut game);
    }
    let filtered = current(&game, Language::En).unwrap();
    assert!(filtered.rows.is_empty());
    assert!(filtered
        .actions
        .iter()
        .all(|a| filtered.whole.contains(&a.key.unwrap())));
    table.refused(copy.clone(), &mut game, crate::client::Refused::Gone);
    click(&mut table, &mut game, ADD);
    let global = current(&game, Language::En).unwrap().edit.unwrap();
    table.press(Input::Esc, &mut game);
    click(&mut table, &mut game, 't');
    let other = current(&game, Language::En).unwrap();
    assert!(other.filter.is_empty());
    table.refused(copy, &mut game, crate::client::Refused::Gone);
    click(&mut table, &mut game, ADD);
    table.refused(
        crate::client::Command::SubmitEdit {
            editor: global.editor,
            previous: global.text,
            text: "*".into(),
        },
        &mut game,
        crate::client::Refused::Text,
    );
    assert_eq!(game.commands(), before);
}
