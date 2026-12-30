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

/// What: a reload offers a bottle, and no bucket or glass.
/// Why: BN `item::is_reloadable_helper` takes only watertight vessels that
/// close. Water goes into a bucket by pouring.
/// How: carry a bottle, hold a glass, put a bucket on the ground, and read
/// the list.
#[test]
fn a_reload_names_no_open_vessel() {
    let (mut game, ids) = equipped(&["glass", "bottle_plastic"]);
    let w = &mut game.mission.world;
    let at = crt_core::Direction::ALL
        .into_iter()
        .filter_map(|d| w.player().neighbor(d))
        .find(|&at| w.can_pick_up_at(at) && w.can_drop_at(at))
        .unwrap();
    let bucket = w.place_single_by_id(at, "bucket").unwrap();
    let hosts = hosts(&game.mission.world, true);
    assert!(hosts.contains(&ids[1]));
    assert!(!hosts.contains(&ids[0]) && !hosts.contains(&bucket));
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

fn two_loaded_magazines() -> (Session<'static>, u64, u64, u64) {
    let (mut game, ids) = equipped(&["glock_19", "glockmag", "glockmag", "9mm"]);
    let (gun, old, new, pack) = (ids[0], ids[1], ids[2], ids[3]);
    let w = &mut game.mission.world;
    w.reload_selected(old, pack, Some(2)).unwrap();
    w.reload_selected(new, pack, Some(3)).unwrap();
    w.reload_selected(gun, old, None).unwrap();
    (game, gun, old, new)
}

/// A second magazine used to replace the first silently. Choose a physical
/// spare and check for the decision before either magazine moves.
#[test]
fn a_magazine_swap_asks_where_to_put_the_old_one() {
    let (mut game, gun, old, new) = two_loaded_magazines();
    let before = game.mission.world.elapsed_moves();
    let commands = game.commands().to_owned();
    choose_pair(&mut game, RELOAD.id, gun, new);
    let page = current(&game, Language::En).expect("the ejection decision");
    assert!(page.title.contains("Eject"), "{page:?}");
    assert_eq!(game.commands(), commands);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(
        game.mission.world.wielded_ranged().unwrap().magazine_id,
        Some(old)
    );
    assert_eq!(game.mission.world.magazine_load(new).unwrap().1, 3);
}

/// Both exits from the picker matter: declining an unstarted reload is
/// free, but declining ejection spends its time. Reopen each saved prompt
/// and replay the final physical choice without any intervening menus.
#[test]
fn magazine_ejection_resumes_and_replays_all_three_answers() {
    use crate::client::{tests::Table, Input};
    let (mut game, gun, old, new) = two_loaded_magazines();
    let mut desk = Table::new(&game);
    let before = game.mission.world.elapsed_moves();
    let record = game.commands().to_owned();
    let offer = game.mission.world.magazine_ejection(gun, new).unwrap();
    let source = pair(gun, new).unwrap();
    game.open_panel(RELOAD.id).unwrap();
    game.pick(RELOAD.id, gun, '.').unwrap();
    desk.press(Input::Esc, &mut game);
    assert_eq!(game.commands(), record);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    choose_pair(&mut game, RELOAD.id, gun, new);
    assert!(game.pick(RELOAD.id, source, '.').is_err());
    let mut wrong = game.panel().unwrap().clone();
    wrong.pages[0].row = new;
    assert!(game.restore_panel(wrong).is_err());
    let page = current(&game, Language::En).unwrap();
    assert_eq!(page.rows.len(), 3);
    assert!(!page.rows[2].enabled);
    assert_eq!(page.rows[0].enabled, offer.store_moves.is_some());
    for frame in frames(&game) {
        assert!(frame.contains("2/15") && frame.contains("Esc"), "{frame}");
    }
    for key in [Input::Char('1'), Input::Char('2'), Input::Esc] {
        let mut run = reload(&game);
        assert_same(&game, &run, "before ejection");
        desk.press(key, &mut run);
        assert!(run.panel().is_none());
        let w = &run.mission.world;
        let held = w.wielded_ranged().unwrap();
        let extra = if key == Input::Char('1') {
            offer.store_moves.unwrap()
        } else {
            0
        };
        assert_eq!(
            w.elapsed_moves() - before,
            u64::from(game.mission.world.elapsed_cost(offer.reload_moves + extra))
        );
        if key == Input::Esc {
            assert_eq!((held.magazine_id, held.rounds), (Some(old), 2));
            assert_eq!(w.magazine_load(new).unwrap().1, 3);
            assert!(told(&run).starts_with("Can't reload"));
        } else {
            assert_eq!((held.magazine_id, held.rounds), (Some(new), 3));
            assert_eq!(w.magazine_load(old).unwrap().1, 2);
            assert_eq!(
                w.instance(old).unwrap().position,
                (key == Input::Char('2')).then_some(w.player())
            );
        }
        if key == Input::Char('2') {
            let text = told(&run);
            assert!(
                text.starts_with("You drop your ") && text.contains("You reload the "),
                "{text}"
            );
        }
        assert_same(&run, &reload(&run), "after ejection");
        let mut replay = two_loaded_magazines().0;
        replay.replay(run.commands()).unwrap();
        assert_same(&run, &replay, "recorded ejection");
    }
    // A recording made before the prompt still performs the old action.
    let mut replay = two_loaded_magazines().0;
    replay
        .replay(&format!("{{reload-item:{source}:.}}"))
        .unwrap();
    let w = &replay.mission.world;
    assert_eq!(w.wielded_ranged().unwrap().magazine_id, Some(new));
    assert_eq!(
        w.elapsed_moves() - before,
        u64::from(w.elapsed_cost(offer.reload_moves))
    );
}

/// With only one spare, the ammo picker is skipped. The empty magazine
/// still needs a destination and Enter must agree with the selected row.
#[test]
fn an_installed_empty_magazine_also_needs_a_destination() {
    use crate::client::{tests::Table, Input};
    let (mut game, ids) = equipped(&["usp_45", "usp45mag", "usp45mag"]);
    let (gun, old, spare) = (ids[0], ids[1], ids[2]);
    game.reload_target(gun, true).unwrap();
    game.pick(RELOAD.id, pair(gun, old).unwrap(), '.').unwrap();
    assert!(game.panel().is_none());
    game.reload_target(gun, true).unwrap();
    let list = current(&game, Language::En).unwrap();
    assert!(list.rows[0].detail.contains("0/12"));
    let mut clicked = reload(&game);
    let mut desk = Table::new(&game);
    let row = serde_json::to_value(&list.rows[1].command).unwrap();
    assert!(row["row"].is_string());
    desk.done(serde_json::from_value(row).unwrap(), &mut clicked);
    desk.press(Input::Down, &mut game);
    let mut game = reload(&game);
    desk.press(Input::Enter, &mut game);
    assert_same(&clicked, &game, "clicked and selected ejection");
    let w = &game.mission.world;
    assert_eq!(w.wielded_ranged().unwrap().magazine_id, Some(spare));
    assert_eq!(w.instance(old).unwrap().position, Some(w.player()));
}

/// What: the lines about putting a battery into a flashlight and taking it out
/// name it in Korean. Why: the log keeps its Korean text, and these lines had
/// kept the English name for a player without language files. How: load and
/// unload the cell in the two menus and read the Korean of each last line.
#[test]
fn battery_messages_use_the_korean_name_of_the_device() {
    let mut game = shelter();
    let tool = give(&mut game, "flashlight");
    let cell = give(&mut game, "light_battery_cell");
    let korean = |game: &Session| {
        let (_, entry) = game.visible_messages().next().expect("a message");
        entry.message.text(Language::Ko).to_owned()
    };
    choose_pair(&mut game, RELOAD.id, tool, cell);
    assert_eq!(korean(&game), "손전등 (꺼짐)(을)를 재장전합니다.");
    game.open_panel(UNLOAD.id).unwrap();
    game.pick(UNLOAD.id, tool, '.').unwrap();
    let line = korean(&game);
    assert!(line.starts_with("손전등 (꺼짐)에서 꺼냈습니다"), "{line}");
}

/// What: the terminal says that there is nothing to reload only above an empty
/// list. Why: it had said so above guns and magazines that could be chosen.
/// How: draw the list with a pistol and its magazines at both sizes in both
/// languages, then take all rows away and see that a line takes their place.
#[test]
fn the_terminal_keeps_the_empty_line_for_an_empty_list() {
    let (mut game, ids) = equipped(&["glock_19", "glockmag", "glockmag", "9mm"]);
    let missing = |frame: &String| {
        [
            "nothing to reload",
            "장전할 것이 없습니다",
            "No compatible",
            "맞는 탄약이나 탄창이 없습니다",
        ]
        .iter()
        .any(|text| frame.contains(text))
    };
    game.open_panel(RELOAD.id).unwrap();
    for frame in frames(&game) {
        assert!(frame.contains(&format!("#{}", ids[0])), "{frame}");
        assert!(!missing(&frame), "{frame}");
    }
    game.pick(RELOAD.id, ids[1], '.').unwrap();
    for frame in frames(&game) {
        assert!(frame.contains(&format!("#{}", ids[3])), "{frame}");
        assert!(!missing(&frame), "{frame}");
    }
    let mut empty = current(&game, Language::En).unwrap();
    empty.rows.clear();
    let shown = crate::view::panels::rows(&empty, 80, 24);
    let shown = format!("{shown:?}");
    assert!(shown.contains("No compatible"), "{shown}");
}

/// What: the line about a magazine dropped for a full one names the magazine
/// and the gun in Korean. Why: its first half came from the drop message, which
/// had the English name for a player without language files. How: change the
/// magazine of an MP5, answer 2 to drop the old one and read both languages.
#[test]
fn a_dropped_magazine_has_its_korean_name() {
    let (mut game, ids) = equipped(&["hk_mp5", "mp5mag", "mp5mag", "9mm"]);
    let (gun, old, new, pack) = (ids[0], ids[1], ids[2], ids[3]);
    let w = &mut game.mission.world;
    w.reload_selected(old, pack, Some(2)).unwrap();
    w.reload_selected(new, pack, Some(3)).unwrap();
    w.reload_selected(gun, old, None).unwrap();
    assert!(game.ask_to_eject(pair(gun, new).unwrap()).unwrap());
    game.key('2').unwrap();
    assert!(game.mission.world.instance(old).unwrap().position.is_some());
    let (_, entry) = game.visible_messages().next().expect("a message");
    let en = entry.message.text(Language::En);
    assert!(en.starts_with("You drop your MP5"), "{en}");
    let ko = entry.message.text(Language::Ko);
    assert!(ko.starts_with("MP5 탄창(을)를 "), "{ko}");
}
