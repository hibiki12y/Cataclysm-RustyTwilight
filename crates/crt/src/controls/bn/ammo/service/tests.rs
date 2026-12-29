use super::*;
use crate::{
    client::tests::{assert_same, shelter},
    controls::{
        gear_testing::give,
        panels::{
            tests::{frames, reload},
            SELECT,
        },
    },
    view::panels::current,
};

fn equipped(items: &[&str]) -> (Session<'static>, Vec<u64>) {
    let mut game = shelter();
    let ids: Vec<_> = items.iter().map(|name| give(&mut game, name)).collect();
    game.mission.world.replace_starting_weapon(ids[0]).unwrap();
    (game, ids)
}

fn rows(game: &Session) -> Vec<u64> {
    current(game, Language::En)
        .unwrap()
        .rows
        .iter()
        .map(|row| row.id)
        .collect()
}

fn choose_pair(game: &mut Session, panel: &str, id: u64, other: u64) {
    game.open_panel(panel).unwrap();
    game.pick(panel, id, '.').unwrap();
    game.pick(panel, pair(id, other).unwrap(), '.').unwrap();
}

/// The English of the last message.
fn told(game: &Session) -> String {
    let (_, entry) = game.visible_messages().next().expect("a message");
    entry.message.text(Language::En).to_owned()
}

/// BN has one sentence for a gun that takes loose rounds one by one and one
/// for every other reload. Load a lever gun and a magazine through the menu and
/// read the last message; the Korean one must fill in both names as well.
#[test]
fn a_reload_names_the_gun_as_bn_does() {
    let kit = ["marlin_1894c", "38_special", "glockmag", "9mm"];
    let (mut game, ids) = equipped(&kit);
    choose_pair(&mut game, RELOAD.id, ids[2], ids[3]);
    assert!(
        told(&game).starts_with("You reload the "),
        "{}",
        told(&game)
    );
    choose_pair(&mut game, RELOAD.id, ids[0], ids[1]);
    let en = told(&game);
    assert!(
        en.starts_with("You insert one ") && en.contains(" into the "),
        "{en}"
    );
    let (_, entry) = game.visible_messages().next().unwrap();
    let ko = entry.message.text(Language::Ko);
    assert!(ko.ends_with("(을)를 한 발 장전했습니다."), "{ko}");
}

/// Select a particular magazine and pack. Saving halfway through typing the
/// amount must preserve both ids, and replay must perform only the final load.
#[test]
fn partial_magazine_reload_resumes_and_replays_the_selected_pair() {
    let kit = ["glock_19", "glockmag", "glockmag", "9mm", "9mm"];
    let (mut game, ids) = equipped(&kit);
    let (gun, first, second, a, b) = (ids[0], ids[1], ids[2], ids[3], ids[4]);
    let stock = game.mission.world.loose_rounds(b).unwrap();
    let commands = game.commands().to_owned();
    game.open_panel(RELOAD.id).unwrap();
    assert!(rows(&game).starts_with(&[gun, first, second]));
    game.pick(RELOAD.id, second, '.').unwrap();
    let chosen = pair(second, b).unwrap();
    assert!(rows(&game).contains(&pair(second, a).unwrap()));
    assert!(game.pick(RELOAD.id, pair(first, b).unwrap(), '.').is_err());
    game.pick(RELOAD.id, chosen, SELECT).unwrap();
    for language in [Language::Ko, Language::En] {
        let page = current(&game, language).unwrap();
        assert!(page
            .rows
            .iter()
            .any(|r| r.id == chosen && r.selected && !r.detail.is_empty()));
        assert!(page.actions.iter().any(|r| r.key == Some(COUNT)));
    }
    frames(&game);
    game.pick(RELOAD.id, chosen, COUNT).unwrap();
    game.type_text("0").unwrap();
    assert!(game.key('\n').is_err());
    assert_eq!(game.commands(), commands);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    game.key('\u{8}').unwrap();
    game.type_text("4").unwrap();
    let mut resumed = reload(&game);
    assert_same(&game, &resumed, "reload amount prompt");
    assert_eq!(resumed.panel().unwrap().row, Some(chosen));
    assert_eq!(resumed.text_field().unwrap().text, "4");
    resumed.key('\n').unwrap();
    assert!(resumed.panel().is_none());
    assert_eq!(resumed.mission.world.magazine_load(second).unwrap().1, 4);
    assert_eq!(resumed.mission.world.magazine_load(first), None);
    assert_eq!(resumed.mission.world.loose_rounds(a), Some(stock));
    assert_eq!(resumed.mission.world.loose_rounds(b), Some(stock - 4));
    assert_eq!(
        resumed.mission.world.wielded_ranged().unwrap().magazine_id,
        None
    );
    choose_pair(&mut resumed, RELOAD.id, gun, second);
    assert_eq!(
        resumed.mission.world.wielded_ranged().unwrap().magazine_id,
        Some(second)
    );
    let mut replay = equipped(&kit).0;
    replay.replay(resumed.commands()).unwrap();
    assert_same(&resumed, &replay, "reload and insert history");
    assert_same(&resumed, &reload(&resumed), "loaded gun");
}

/// U must not silently empty a compatible magazine when the gun has none.
/// Select one spare, then eject the other intact from the selected pistol.
#[test]
fn unload_picker_does_not_guess_a_spare_magazine() {
    let (mut game, ids) = equipped(&["glock_19", "glockmag", "glockmag", "9mm"]);
    let (gun, a, b, pack) = (ids[0], ids[1], ids[2], ids[3]);
    let w = &mut game.mission.world;
    w.reload_selected(a, pack, Some(2)).unwrap();
    w.reload_selected(b, pack, Some(3)).unwrap();
    let before = w.elapsed_moves();
    game.open_panel(UNLOAD.id).unwrap();
    let ids = rows(&game);
    assert!(ids.contains(&a) && ids.contains(&b) && !ids.contains(&gun));
    assert!(game.pick(UNLOAD.id, gun, '.').is_err());
    game.pick(UNLOAD.id, b, SELECT).unwrap();
    let mut game = reload(&game);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    game.pick(UNLOAD.id, b, '.').unwrap();
    assert_eq!(game.mission.world.magazine_load(b), None);
    assert_eq!(game.mission.world.magazine_load(a).unwrap().1, 2);
    choose_pair(&mut game, RELOAD.id, gun, a);
    game.open_panel(UNLOAD.id).unwrap();
    assert!(rows(&game).contains(&gun));
    assert!(!rows(&game).contains(&a));
    game.pick(UNLOAD.id, gun, '.').unwrap();
    assert_eq!(game.mission.world.magazine_load(a).unwrap().1, 2);
    assert_eq!(
        game.mission.world.wielded_ranged().unwrap().magazine_id,
        None
    );
    assert_same(&game, &reload(&game), "eject chosen magazine");
}

/// Back out of the arrow prompt and reopen it. A bow's r action must only
/// toggle the selected default pack, just like the separate { command.
#[test]
fn cancelling_or_choosing_a_bow_source_does_not_draw_an_arrow() {
    let (mut game, ids) = equipped(&["shortbow", "arrow_wood", "arrow_wood"]);
    let (bow, arrows) = (ids[0], ids[2]);
    let before = game.mission.world.loose_rounds(arrows);
    let commands = game.commands().to_owned();
    game.open_panel(RELOAD.id).unwrap();
    game.pick(RELOAD.id, bow, '.').unwrap();
    game.pick(RELOAD.id, pair(bow, arrows).unwrap(), SELECT)
        .unwrap();
    let mut game = reload(&game);
    // As in BN, one Esc leaves the choice of the ammunition.
    game.key('\u{1b}').unwrap();
    assert!(game.panel().is_none());
    assert_eq!(game.commands(), commands);
    choose_pair(&mut game, RELOAD.id, bow, arrows);
    assert_eq!(game.mission.world.preferred_ammo(bow), Some(arrows));
    assert_eq!(game.mission.world.wielded_ranged().unwrap().rounds, 0);
    assert_eq!(game.mission.world.loose_rounds(arrows), before);
    choose_pair(&mut game, RELOAD.id, bow, arrows);
    assert_eq!(game.mission.world.preferred_ammo(bow), None);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// Stowing a pistol and storing a few shells use the existing physical
/// containers. U empties the chosen one without drawing a holstered gun.
#[test]
fn holsters_and_bandoliers_share_the_target_picker() {
    let (mut game, ids) = equipped(&["glock_19", "holster", "bandolier_shotgun", "shot_00"]);
    let (gun, holster, belt, pack) = (ids[0], ids[1], ids[2], ids[3]);
    game.open_panel(RELOAD.id).unwrap();
    game.pick(RELOAD.id, belt, '.').unwrap();
    game.pick(RELOAD.id, pair(belt, pack).unwrap(), COUNT)
        .unwrap();
    game.type_text("3").unwrap();
    game.key('\n').unwrap();
    assert_eq!(game.mission.world.bandolier_load(belt).unwrap().1, 3);
    choose_pair(&mut game, RELOAD.id, holster, gun);
    assert_eq!(game.mission.world.weapon_instance(), None);
    assert_eq!(game.mission.world.nested(holster).next().unwrap().id, gun);
    let mut game = reload(&game);
    game.open_panel(UNLOAD.id).unwrap();
    game.pick(UNLOAD.id, holster, '.').unwrap();
    assert!(game.mission.world.instance(gun).is_some());
    assert_eq!(game.mission.world.weapon_instance(), None);
    assert_eq!(game.mission.world.bandolier_load(belt).unwrap().1, 3);
    let before = game.mission.world.elapsed_moves();
    let moves = game.mission.world.empty_preview(belt).unwrap().moves;
    let cost = game.mission.world.elapsed_cost(moves);
    assert!(cost > 0);
    game.open_panel(UNLOAD.id).unwrap();
    game.pick(UNLOAD.id, belt, '.').unwrap();
    assert_eq!(game.mission.world.bandolier_load(belt), None);
    assert_eq!(game.mission.world.elapsed_moves() - before, u64::from(cost));
}

/// Transfer a single portion in each direction using the normal liquid
/// action. Both vessel ids and all remaining portions survive a checkpoint.
#[test]
fn refilling_and_unloading_vessels_use_the_normal_pour_rules() {
    let mut game = shelter();
    let w = &mut game.mission.world;
    let at = crt_core::Direction::ALL
        .into_iter()
        .filter_map(|d| w.player().neighbor(d))
        .find(|&at| {
            w.can_pick_up_at(at) && w.can_drop_at(at) && w.map().standing_cost(at).is_some()
        })
        .unwrap();
    let a = w.place_single_by_id(at, "bottle_plastic").unwrap();
    let b = w.place_single_by_id(at, "bottle_plastic").unwrap();
    let water = w.map().catalog().item_kind("water").unwrap();
    w.place_liquid(a, water, 2).unwrap();
    choose_pair(&mut game, RELOAD.id, b, a);
    assert_eq!(told(&game), "You refill the plastic bottle.");
    assert_eq!(game.mission.world.contents(a).unwrap().charges, 1);
    assert_eq!(game.mission.world.contents(b).unwrap().charges, 1);
    let mut game = reload(&game);
    choose_pair(&mut game, UNLOAD.id, b, a);
    assert_eq!(game.mission.world.contents(a).unwrap().charges, 2);
    assert_eq!(game.mission.world.contents(b), None);
}

/// The battery picker identifies a physical cell, so inserting a less charged
/// copy and ejecting it later must not use the fuller spare.
#[test]
fn the_device_picker_preserves_the_selected_battery() {
    let mut game = shelter();
    let tool = give(&mut game, "flashlight");
    let spare = give(&mut game, "light_battery_cell");
    let chosen = give(&mut game, "light_battery_cell");
    game.mission.world.set_initial_charge(spare, 60).unwrap();
    game.mission.world.set_initial_charge(chosen, 20).unwrap();
    choose_pair(&mut game, RELOAD.id, tool, chosen);
    assert_eq!(game.mission.world.nested(tool).next().unwrap().id, chosen);
    let mut game = reload(&game);
    game.open_panel(UNLOAD.id).unwrap();
    game.pick(UNLOAD.id, tool, '.').unwrap();
    assert!(game.mission.world.instance(chosen).is_some());
    assert_eq!(game.mission.world.battery(chosen).unwrap().charges, 20);
    assert_eq!(game.mission.world.battery(spare).unwrap().charges, 60);
}
