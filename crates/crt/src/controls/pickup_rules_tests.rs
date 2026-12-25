use super::*;
use crate::{
    client::tests::{assert_same, Table},
    controls::{
        gear_testing::{check_frames, game, reload, send},
        panels::SELECT,
    },
    mission::CampaignRules,
};
use crt_core::{Item, Point, Wave};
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
