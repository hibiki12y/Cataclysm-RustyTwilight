//! The notes that BN writes by itself (`map_notes::auto`).
use super::*;
use crate::{
    client::{status::Status, tests::Table, Command, Input},
    controls::Mode,
    map_notes::auto::AutoNotes,
    view::{names::said_languages, snapshot::Snapshot, Language},
};
use crt_core::{
    overmap::{OterMatch, TerrainTarget},
    Action, Outcome,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;

fn reload(game: &Session) -> Session<'static> {
    let (data, maps) = checkout();
    let bytes = checkpoint::encode(data, game).unwrap();
    checkpoint::decode_with_maps(&bytes, data, maps).unwrap()
}

/// The place and the words of every note on the floor `z`.
fn notes(game: &Session, z: i32, language: Language) -> Vec<([i32; 3], String)> {
    let [x, y, _] = game.overmap_player();
    let sheet = game
        .map_notes
        .sheet([x, y, z], [x, y, z], [63, 29], None, language);
    let sheet = serde_json::to_value(sheet).unwrap();
    let notes = sheet["entries"].as_array().cloned().unwrap_or_default();
    let entry = |note: &Value| {
        let at = |value: &Value| value.as_i64().unwrap_or_default() as i32;
        let text = note["display"].as_str().unwrap().to_owned();
        let coord = &note["coord"];
        ([at(&coord["x"]), at(&coord["y"]), at(&note["z"])], text)
    };
    notes
        .iter()
        .map(entry)
        .filter(|(at, _)| at[2] == z)
        .collect()
}

fn shown(game: &Session, language: Language) -> Vec<String> {
    let notes = notes(game, game.overmap_player()[2], language);
    notes.into_iter().map(|(_, text)| text).collect()
}

/// What: a game that starts at a crash has BN's note there, in the
/// language of the screen. Why: a player finds the wreck again by it. How:
/// start at the helicopter, read the note in both languages, write a text
/// over it, which nothing translates, and load the game.
#[test]
fn the_crash_of_a_new_game_has_a_note() {
    let mut game = play("heli_crash", "assassin");
    let at = game.overmap_player();
    let note = game.map_notes.at(at).unwrap();
    assert!(note.auto);
    let en = "Helicopter Crash: A helicopter crashed here.";
    assert_eq!(shown(&game, Language::En), [en]);
    assert_eq!(shown(&reload(&game), Language::En), [en]);
    let [korean, _] = said_languages();
    let ko = "헬리콥터 추락사고: 헬리콥터가 여기에 추락했습니다.";
    assert_eq!(shown(&game, korean), [ko]);
    game.map_notes.write(at, "AUTO: goes up".into()).unwrap();
    assert!(!game.map_notes.at(at).unwrap().auto);
    assert_eq!(shown(&reload(&game), Language::Ko), ["AUTO: goes up"]);
    assert!(play("evacuee", "unemployed").map_notes.is_empty());
}

/// What: a favourite that is put down leaves its name on the map until it
/// is picked up. Why: BN players look for what they left behind in this
/// way. How: drop two marked rocks beside a note of the player, pick one
/// up after a reload, then turn the option off and drop it again.
#[test]
fn a_dropped_favourite_is_noted_until_it_is_picked_up() {
    let mut game = play("evacuee", "unemployed");
    let at = game.overmap_player();
    let rock = game
        .mission
        .world
        .map()
        .catalog()
        .item_kind("rock")
        .unwrap();
    let ids = [(); 2].map(|()| {
        let world = &mut game.mission.world;
        let id = world.give_starting_item(rock).unwrap();
        world.set_item_favorite(id, true).unwrap();
        id
    });
    // The player wrote this one, so its text stays when the names go.
    game.map_notes.write(at, "my camp".into()).unwrap();
    game.key('.').unwrap();
    let put = |game: &mut Session, id| {
        let position = game.mission.world.player();
        let drop = Action::Drop {
            id,
            count: 1,
            position,
        };
        game.mission.world.apply(drop);
        let it = game.mission.world.instance(id).unwrap();
        assert_eq!(it.position, Some(position));
        game.key('.').unwrap();
    };
    for id in ids {
        put(&mut game, id);
    }
    assert_eq!(shown(&game, Language::En), ["my camp; rock; rock"]);
    let mut game = reload(&game);
    let take = Action::Pickup(ids[0]);
    let done = game.mission.world.apply(take);
    assert!(matches!(done, Outcome::PickedUp(_)), "{done:?}");
    game.key('.').unwrap();
    assert_eq!(shown(&game, Language::En), ["my camp; rock"]);
    let done = game.mission.world.apply(Action::Pickup(ids[1]));
    assert!(matches!(done, Outcome::PickedUp(_)), "{done:?}");
    game.key('.').unwrap();
    assert_eq!(shown(&game, Language::En), ["my camp"]);
    game.scenario_controls.auto_notes = AutoNotes {
        no_favorites: true,
        ..Default::default()
    };
    put(&mut game, ids[0]);
    assert_eq!(shown(&game, Language::En), ["my camp"]);
    reload(&game);
}

/// What: picking up a favorite removes only one matching segment and keeps a
/// handwritten note and its danger radius intact, while a purely automatic note
/// with no danger radius is still removed when empty. Why: a player who writes
/// the item's own name with a danger zone must not lose either on pickup. How:
/// test both the manual danger note case (`pocket knife`) and auto-only notes
/// with and without a danger radius.
#[test]
fn picking_up_a_favorite_preserves_matching_manual_note_and_danger_radius() {
    let mut game = play("evacuee", "unemployed");
    let at = game.overmap_player();
    let east_tile = [at[0] + 1, at[1], at[2]];
    let knife_kind = game
        .mission
        .world
        .map()
        .catalog()
        .item_kind("pockknife")
        .unwrap();
    let knife = {
        let world = &mut game.mission.world;
        let id = world.give_starting_item(knife_kind).unwrap();
        world.set_item_favorite(id, true).unwrap();
        id
    };
    game.map_notes.write(at, "pocket knife".into()).unwrap();
    game.map_notes.mark_danger(at, Some(2)).unwrap();
    game.key('.').unwrap();

    let here = game.mission.world.player();
    game.mission.world.apply(Action::Drop {
        id: knife,
        count: 1,
        position: here,
    });
    game.key('.').unwrap();
    assert_eq!(shown(&game, Language::En), ["pocket knife; pocket knife"]);
    assert_eq!(game.map_notes.at(at).unwrap().danger_radius, Some(2));
    assert!(!game.map_notes.at(at).unwrap().auto);
    assert!(game.map_notes.is_dangerous(east_tile));

    let done = game.mission.world.apply(Action::Pickup(knife));
    assert!(matches!(done, Outcome::PickedUp(_)), "{done:?}");
    game.key('.').unwrap();
    let surviving = game.map_notes.at(at).unwrap();
    assert_eq!(surviving.text, "pocket knife");
    assert_eq!(surviving.danger_radius, Some(2));
    assert!(!surviving.auto);
    assert!(game.map_notes.is_dangerous(east_tile));

    // A purely auto-created note with no danger radius still disappears.
    game.map_notes.remove_at(at);
    game.mission.world.apply(Action::Drop {
        id: knife,
        count: 1,
        position: here,
    });
    game.key('.').unwrap();
    assert!(game.map_notes.at(at).unwrap().auto);
    game.mission.world.apply(Action::Pickup(knife));
    game.key('.').unwrap();
    assert!(game.map_notes.at(at).is_none());

    // An auto-created note that later receives a danger radius is preserved.
    game.mission.world.apply(Action::Drop {
        id: knife,
        count: 1,
        position: here,
    });
    game.key('.').unwrap();
    game.map_notes.mark_danger(at, Some(2)).unwrap();
    game.mission.world.apply(Action::Pickup(knife));
    game.key('.').unwrap();
    assert_eq!(game.map_notes.at(at).unwrap().danger_radius, Some(2));
    assert!(game.map_notes.is_dangerous(east_tile));
}

/// What: dropping a favorite across an overmap boundary marks the item's
/// landing tile and picking it up clears that tile rather than the player's
/// tile. Why: using `overmap_player()` leaves a stale note on the wrong tile.
/// How: walk to the eastern edge of the shelter tile on seed 42, drop a
/// favorite rock one square east into the adjacent overmap tile, verify the
/// note location, then walk east, pick it up, and verify the note is gone.
#[test]
fn dropping_and_picking_up_a_favorite_across_overmap_boundary_uses_item_tile() {
    let mut game = play("evacuee", "unemployed");
    let rock_kind = game
        .mission
        .world
        .map()
        .catalog()
        .item_kind("rock")
        .unwrap();
    let rock = {
        let world = &mut game.mission.world;
        let id = world.give_starting_item(rock_kind).unwrap();
        world.set_item_favorite(id, true).unwrap();
        id
    };
    // Take the generated route to the road, including any shelter doors.
    travel::walk_to(&mut game, Point { x: 71, y: 63 });
    let here = game.mission.world.player();
    let east = here.neighbor(crt_core::Direction::East).unwrap();
    let [px, py] = game.mission.world.atlas_tile(here);
    let [ex, ey] = game.mission.world.atlas_tile(east);
    assert_ne!([px, py], [ex, ey], "must straddle an overmap boundary");
    let z = game.overmap_player()[2];
    let player_tile = [px, py, z];
    let landing_tile = [ex, ey, z];

    let dropped = game.mission.world.apply(Action::Drop {
        id: rock,
        count: 1,
        position: east,
    });
    assert!(matches!(dropped, Outcome::Dropped(_)), "{dropped:?}");
    game.key('.').unwrap();
    assert!(game.map_notes.at(player_tile).is_none());
    assert_eq!(
        game.map_notes
            .at(landing_tile)
            .map(|n| n.shown(Language::En).text),
        Some("rock".into())
    );

    game.key('6').unwrap();
    assert_eq!(game.overmap_player(), landing_tile);
    let picked = game.mission.world.apply(Action::Pickup(rock));
    assert!(matches!(picked, Outcome::PickedUp(_)), "{picked:?}");
    game.key('.').unwrap();
    assert!(game.map_notes.at(landing_tile).is_none());
    assert!(game.map_notes.at(player_tile).is_none());
}

/// What: overmap search matches both the localized display text and the stored
/// English source text of automatic notes without altering the saved note. Why:
/// Korean players must find the helicopter crash note with `/` just as in the
/// notes list. How: start `heli_crash` in Korean, pan east, search Korean and
/// English phrases plus an exclusion veto, and confirm saved `note.text`.
#[test]
fn overmap_search_matches_localized_automatic_crash_note() {
    let mut game = play("heli_crash", "assassin");
    let [korean, _] = said_languages();
    game.set_export_language(korean);
    let crash = game.overmap_player();
    let raw_before = game.map_notes.at(crash).unwrap().text.clone();
    game.key('m').unwrap();
    game.key('6').unwrap();
    assert_ne!(game.overmap_center(), crash);

    for term in [
        "추락사고",
        "여기에 추락했습니다",
        "Helicopter Crash",
        "crashed here",
    ] {
        let search = crate::map_notes::MapSearch::new(&game, term).unwrap();
        assert_eq!(search.current(), Some(crash), "{term}");
    }
    let vetoed = crate::map_notes::MapSearch::new(&game, "추락사고,-여기에").unwrap();
    assert_eq!(vetoed.current(), None);
    assert_eq!(game.map_notes.at(crash).unwrap().text, raw_before);
}

/// What: a survivor who used stairs gets a note where the known stairs of
/// the floor before arrive, but only if the terrain there does not tell it
/// anyway. Why: the map shows no other sign of a way back. How: compare
/// every note of a change of floor with the flags of both floors.
#[test]
fn used_stairs_are_noted_where_the_map_does_not_show_them() {
    let mut game = play("evacuee", "unemployed");
    game.note_stairs(0, -1);
    let world = &game.mission.world;
    let data = world.map().catalog();
    let stairs = |at: [i32; 3]| data.overmap_stairs(world.scenario_terrain(at).unwrap());
    let [x, y, _] = game.overmap_player();
    // The shelter and its cellar show their stairs.
    assert_eq!(stairs([x, y, 0]), [false, true]);
    assert_eq!(stairs([x, y, -1]), [true, false]);
    assert!(game.map_notes.at([x, y, -1]).is_none());
    for ([x, y, z], text) in notes(&game, -1, Language::Ko) {
        assert_eq!((z, text.as_str()), (-1, "자동: 올라가기"));
        assert!(stairs([x, y, 0])[1] && !stairs([x, y, -1])[0]);
    }
}

/// What: a note that was looked at once stays in the lore tab. Why: BN
/// collects the texts of the world there, and never one that the survivor
/// did not see. How: carry two notes, look at one in the inventory, lose
/// both, load the game and open the tab.
#[test]
fn a_text_that_was_read_stays_in_the_lore_tab() {
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    let note = game.mission.world.map().catalog().item_kind("survnote");
    let [read, other] = [(); 2].map(|()| {
        let world = &mut game.mission.world;
        world.give_starting_item(note.unwrap()).unwrap()
    });
    let text = |game: &Session, id| {
        let world = &game.mission.world;
        let raw = world.item_writing(id, game.mission.seed().unwrap_or(0));
        Language::Ko.written(raw.unwrap())
    };
    let [read_text, other_text] = [read, other].map(|id| text(&game, id));
    assert_ne!(read_text, other_text);
    assert!(game.scenario_controls.lore.is_empty());
    let action = |id: String| Command::Action { id };
    table.done(action("inventory".into()), &mut game);
    game.scenario_controls.lore.clear();
    table.done(action(format!("inventory/inventory/{read}")), &mut game);
    assert_eq!(game.scenario_controls.lore.len(), 1);
    while game.mode != Mode::Move {
        table.press(Input::Esc, &mut game);
    }

    let mut game = reload(&game);
    let mut table = Table::new(&game);
    table.done(
        Command::Panel {
            id: "factions".into(),
        },
        &mut game,
    );
    table.press(Input::Char('t'), &mut game);
    table.press(Input::Char('t'), &mut game);
    let rows = crate::view::panels::current(&game, Language::Ko)
        .unwrap()
        .rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].detail, read_text);
}

/// What: the switches of the overmap change what both screens show and are
/// saved. Why: BN keeps them too, and a city that is known has a name there.
/// How: make the middle of a city known and read its name in the tiles of the
/// browser and the text of the terminal, then press each key and reload.
#[test]
fn the_switches_of_the_map_change_both_screens() {
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    table.press(Input::Char('m'), &mut game);
    let tiles = |game: &Session, language| {
        let all = Snapshot::for_web(game, Status::default(), language);
        serde_json::to_value(all.chart_tiles).unwrap()
    };
    let before = tiles(&game, Language::En);
    assert_eq!(before["view"], json!({}));
    assert!(before["looks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|look| look["looks"].as_array().is_some_and(|ids| !ids.is_empty())));
    // A city that no map shows has no name on the chart either.
    let cities = |tiles: &Value| tiles["cities"].as_array().map_or(0, Vec::len);
    let world = &mut game.mission.world;
    let named: Vec<_> = world.scenario_cities().collect();
    assert!(named.len() > cities(&before));
    let (at, [en, ko]) = *named
        .iter()
        .find(|(at, _)| {
            !before["cities"]
                .to_string()
                .contains(&json!(at).to_string())
        })
        .unwrap();
    let terrain = world.scenario_terrain([at[0], at[1], 0]).unwrap();
    let terrain = TerrainTarget {
        name: terrain.to_owned(),
        matching: OterMatch::Exact,
    };
    assert!(world.reveal_terrain(at, 1, &[terrain]));
    game.overmap_cursor = Some([at[0], at[1] + 4, 0]);
    for (language, name) in [(Language::En, en), (Language::Ko, ko)] {
        let tiles = tiles(&game, language);
        assert_eq!(cities(&tiles), cities(&before) + 1);
        assert!(tiles["cities"].to_string().contains(name));
        let view = crate::view::View {
            language,
            color: false,
        };
        assert!(view.frame(&game, 80, 24).contains(name));
    }
    game.overmap_cursor = None;
    for key in ['A', 'O', 'C', 'T', 'H', 'w'] {
        table.press(Input::Char(key), &mut game);
    }
    let after = tiles(&game, Language::En);
    let all = json!({
        "bare": true,
        "land_use": true,
        "no_cities": true,
        "no_trails": true,
        "no_hordes": true,
        "show_weather": true,
    });
    assert_eq!(after["view"], all);
    assert!(after.get("cities").is_none() && after.get("mission").is_none());
    assert!(after.get("weather").is_some());
    let glyphs = |tiles: &Value| {
        let looks = tiles["looks"].as_array().unwrap().iter();
        let glyphs: BTreeSet<_> = looks.map(|look| look["glyph"].to_string()).collect();
        glyphs
    };
    assert_ne!(glyphs(&before), glyphs(&after));
    assert_eq!(tiles(&reload(&game), Language::En), after);
}

/// What: opening `auto_notes` (`Esc -> 4`) and toggling auto notes works in
/// both English and Korean without tripping `action_letter`. Why: #292
/// panicked the server on uppercase `S`/`E`/`D` action keys. How: open the
/// `auto_notes` panel, inspect its action keys, and press `t` twice.
#[test]
fn auto_notes_manager_opens_and_switches_without_panicking() {
    let mut game = play("evacuee", "unemployed");
    let mut table = Table::new(&game);
    table.done(
        Command::Panel {
            id: "auto_notes".into(),
        },
        &mut game,
    );
    for language in [Language::En, Language::Ko] {
        let list = crate::view::panels::current(&game, language).unwrap();
        assert_eq!(list.switched, Some(true));
        assert!(list.rows.is_empty());
        let keys: Vec<_> = list.actions.iter().filter_map(|a| a.key).collect();
        assert_eq!(keys, vec!['e', 'd', 't']);
    }
    assert!(!game.scenario_controls.auto_notes.off);
    table.press(Input::Char('t'), &mut game);
    assert!(game.scenario_controls.auto_notes.off);
    table.press(Input::Char('t'), &mut game);
    assert!(!game.scenario_controls.auto_notes.off);
}

/// Open the manager at the helicopter crash. Only its discovered row should
/// change when disabled, and the global setting must stay separate after load.
#[test]
fn auto_notes_manager_keeps_the_crash_and_global_switch_separate() {
    let mut game = play("heli_crash", "assassin");
    let mut table = Table::new(&game);
    table.done(
        Command::Panel {
            id: "auto_notes".into(),
        },
        &mut game,
    );
    let list = |game: &Session, lang| crate::view::panels::current(game, lang).unwrap();
    let shown = list(&game, Language::En);
    assert_eq!(shown.switched, Some(true));
    assert_eq!(shown.rows.len(), 1);
    assert_eq!(shown.rows[0].cells, ["Helicopter Crash", "X", "yes"]);
    let disable = shown.actions.iter().find(|a| a.key == Some('d')).unwrap();
    table.done(disable.pick.clone(), &mut game);
    let mut game = reload(&game);
    let mut table = Table::new(&game);
    let disabled = list(&game, Language::En);
    assert_eq!(disabled.switched, Some(true));
    assert_eq!(disabled.rows[0].cells[2], "no");
    assert_eq!(disabled.rows[0].tone, Some(crate::view::marks::Tone::Muted));
    assert!(disabled.rows[0].enabled);
    table.press(Input::Char('t'), &mut game);
    let off = list(&game, Language::Ko);
    assert_eq!(off.switched, Some(false));
    assert_eq!(off.rows[0].cells[2], "아니오");
    table.done(off.rows[0].command.clone(), &mut game);
    let on = list(&game, Language::Ko);
    assert_eq!(on.switched, Some(false));
    assert_eq!(on.rows[0].cells[2], "예");
    assert_eq!(on.rows[0].tone, None);
}
