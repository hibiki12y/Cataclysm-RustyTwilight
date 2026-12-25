use super::{
    entry_row,
    tests::{choose_row, row_named},
};
use crate::{
    client::tests::{assert_same, Table},
    controls::{
        gear_testing::{check_frames, game, reload, send},
        panels::SELECT,
    },
    mission::CampaignRules,
    view::{panels::current, Language},
};
use crt_core::Action;
use serde_json::json;

/// A bandolier takes a chosen number of shells, also from the floor, and the
/// gun then reloads from it at the bandolier's own draw time.
#[test]
fn a_bandolier_fills_from_the_floor_and_feeds_the_reload() {
    let (mut game, ids) = game(
        CampaignRules::default(),
        &["bandolier_shotgun", "mossberg_500", "shot_00"],
    );
    let (belt, gun, shells) = (ids[0], ids[1], ids[2]);
    let world = &mut game.mission.world;
    world.apply(Action::ToggleInstance(belt));
    world.apply(Action::ToggleInstance(gun));
    let at = world.player();
    let count = world.instance(shells).unwrap().count;
    world.apply(Action::Drop {
        id: shells,
        count,
        position: at,
    });
    assert!(world.instance(shells).unwrap().position.is_some());
    let all = world.item_units(shells);

    let mut table = Table::new(&game);
    send(
        &mut table,
        json!({"cmd": "panel", "id": "use-item"}),
        &mut game,
    );
    let row = entry_row(belt).unwrap();
    send(&mut table, choose_row(row, SELECT), &mut game);
    send(&mut table, choose_row(row, '.'), &mut game);
    let name = current(&game, Language::En).unwrap().rows[0].cells[1].clone();
    let load = row_named(&game, "Store", &name);
    check_frames(&game, |language| {
        vec![
            language.text("채우기", "Store").into(),
            language.text("바닥", "floor").into(),
            language.text("수량", "Count").into(),
        ]
    });
    send(&mut table, choose_row(load, 'n'), &mut game);
    send(&mut table, json!({"cmd": "text", "text": "3"}), &mut game);
    send(&mut table, json!({"cmd": "key", "key": "\n"}), &mut game);
    let world = &game.mission.world;
    assert_eq!(world.bandolier_load(belt).map(|l| l.1), Some(3));
    assert_eq!(world.item_units(shells), all - 3);

    send(&mut table, json!({"cmd": "back"}), &mut game);
    send(&mut table, json!({"cmd": "back"}), &mut game);
    let mut game = {
        let copy = reload(&game);
        assert_same(&game, &copy, "saved with a loaded bandolier");
        copy
    };
    game.key(':').unwrap();
    let world = &game.mission.world;
    let rounds = world.wielded_ranged().unwrap().rounds;
    assert!(rounds > 0, "{:?}", world.wielded_ranged());
    assert_eq!(
        world.bandolier_load(belt).map_or(0, |l| l.1),
        3 - u32::from(rounds)
    );
}
