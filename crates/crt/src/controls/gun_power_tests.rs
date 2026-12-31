//! Underbarrel guns and UPS charging through the keys a player presses.
use super::{panels::SELECT, uses, Session};
use crate::{
    checkpoint,
    client::{
        tests::{assert_same, checkout, encode, Table},
        Command,
    },
    mission::{CampaignRules, Start},
    view::{Language, View},
};
use crt_core::{Action, Survivor};
use serde_json::json;
use unicode_width::UnicodeWidthStr;

fn game(items: &[&str]) -> (Session<'static>, Vec<u64>) {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::default(),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let world = &mut game.mission.world;
    let ids = items
        .iter()
        .map(|id| {
            let kind = world.map().catalog().item_kind(id).unwrap();
            world.give_starting_item(kind).unwrap()
        })
        .collect();
    (game, ids)
}

fn reload(game: &Session) -> Session<'static> {
    let (data, maps) = checkout();
    checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
}

/// Both languages at both sizes, with nothing past the edge.
fn frames(game: &Session, shown: impl Fn(Language) -> String) {
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(56, 21), (80, 24)] {
            let view = View {
                language,
                color: false,
            };
            let frame = view.frame(game, cols, rows);
            for line in frame.lines() {
                assert!(line.width() <= usize::from(cols), "{line:?}\n{frame}");
            }
            let text = shown(language);
            assert!(frame.contains(&text), "{text}\n{frame}");
        }
    }
}

fn keys(game: &mut Session, keys: &str) {
    for key in keys.chars() {
        game.key(key).unwrap();
    }
}

/// What: `m` on the aim screen switches a rifle to its masterkey,
/// which `:` loads, `.` fires and `-` unloads, also after a save. Why: BN
/// `gunmode` cycle and reload of an underbarrel gun. How: keys only.
#[test]
fn an_underbarrel_gun_is_selected_loaded_fired_and_unloaded() {
    let (mut game, ids) = game(&["m4a1", "masterkey", "shot_00"]);
    let gun = ids[0];
    game.mission.world.replace_starting_weapon(gun).unwrap();
    game.mission.apply(Action::InstallGunMod(ids[1]));
    assert!(game.mission.world.gun_mods(gun).any(|m| m.0 == ids[1]));
    let barrel = |game: &Session| game.mission.world.auxiliary_guns(gun)[0].clone();
    assert_eq!(barrel(&game).rounds, 0);

    // Semi, then automatic, then the shotgun.
    keys(&mut game, "*mm");
    assert!(game.mission.world.selected_auxiliary(gun).is_some());
    // Selected auxiliary barrel never leaks `AUX:<id>` in notice, HUD, or aim (#293).
    let notice = format!("{:?}", game.notice);
    assert!(!notice.contains("AUX:"), "{notice}");
    let snap_empty = crate::view::snapshot::Snapshot::for_web(
        &game,
        crate::client::status::Status::default(),
        crate::view::Language::Ko,
    );
    let wielded = snap_empty.hud.wielded.expect("wielded");
    assert_eq!(wielded.fire_mode, None);
    assert_eq!(wielded.ammo.as_deref(), Some("0/4"));
    let aim = snap_empty.aim.expect("aim");
    assert_eq!(aim.fire_mode, None);
    assert_eq!(aim.ammo.as_deref(), Some("0/4"));
    frames(&game, |_| "0/4".into());
    let time = game.mission.world.elapsed_moves();
    keys(&mut game, ":");
    assert_eq!(barrel(&game).rounds, 4);
    assert!(game.mission.world.elapsed_moves() > time);
    frames(&game, |_| "4/4".into());

    let mut game = reload(&game);
    assert_eq!(barrel(&game).rounds, 4);
    keys(&mut game, "*ddd.");
    assert_eq!(barrel(&game).rounds, 3);
    assert!(game.mission.world.wielded_ranged().unwrap().ammo.is_none());
    keys(&mut game, "*-");
    assert_eq!(barrel(&game).rounds, 0);
    frames(&game, |_| "0/4".into());
}

/// What: the use menu turns UPS charging of a phone on, and waiting then
/// charges it. Why: BN `TOGGLE_UPS_CHARGING`. How: JSON commands, a save in
/// the middle and a replay of the history.
#[test]
fn a_phone_is_told_to_charge_from_the_ups() {
    let start = || game(&["adv_UPS_off", "smart_phone"]);
    let (mut game, ids) = start();
    assert!(game.mission.world.available_ups_charges() > 0, "UPS power");
    let phone = ids[1];
    let mut table = Table::new(&game);
    let mut send = |command: serde_json::Value, game: &mut Session<'static>| {
        let command: Command = serde_json::from_value(command).unwrap();
        table.done(command, game);
    };
    send(json!({"cmd": "panel", "id": "use-item"}), &mut game);
    let row = game
        .mission
        .world
        .item_uses()
        .iter()
        .find(|it| it.item == phone && it.action.action == "TOGGLE_UPS_CHARGING")
        .and_then(uses::row)
        .expect("toggle row");
    let choose = |action: char| {
        json!({"cmd": "choose", "panel": "use-item", "row": row,
            "action": action.to_string()})
    };
    send(choose(SELECT), &mut game);
    frames(&game, |language| {
        language.text("UPS 충전 전환", "Toggle UPS").into()
    });
    send(choose('.'), &mut game);
    assert!(game.mission.world.ups_charging_enabled(phone));
    frames(&game, |language| {
        language.text("가진 UPS로 충전", "You will recharge").into()
    });
    send(json!({"cmd": "back"}), &mut game);

    let power = game.mission.world.available_ups_charges();
    keys(&mut game, ".");
    assert!(game.mission.world.available_ups_charges() < power);
    let mut copy = reload(&game);
    assert_same(&game, &copy, "saved in the middle");
    keys(&mut copy, ".");
    keys(&mut game, ".");
    assert_same(&game, &copy, "goes on the same");
    let (mut replayed, _) = start();
    replayed.replay(game.commands()).unwrap();
    assert_same(&game, &replayed, "replayed");
}
