//! Use the same session commands and ordered BN data as the browser.
use super::*;
use crate::{
    client::{
        tests::{assert_same, shelter, Table},
        Command, Input,
    },
    controls::gear_testing::{check_frames, give, reload},
};

fn open(table: &mut Table, game: &mut Session<'static>) {
    table.done(Command::Action { id: "craft".into() }, game);
    assert!(game.crafting.browsing());
}

fn search(table: &mut Table, game: &mut Session<'static>, text: &str) {
    table.press(Input::Char('/'), game);
    table.done(Command::Text { text: text.into() }, game);
    table.press(Input::Enter, game);
}

/// Browse real ordered tabs and the piercing subcategory. The browser
/// must keep its filter, result page and 1..50 quantity list across a save
/// without starting work or recording the keys used to get there.
#[test]
fn scenario_crafting_tabs_search_and_quantity_survive_reload() {
    let mut game = shelter();
    let mut desk = Table::new(&game);
    open(&mut desk, &mut game);
    assert_eq!(
        game.crafting.selected_tab(),
        Some(("CC_*", "CSC_*_FAVORITE"))
    );
    check_frames(&game, |lang| vec![lang.text("즐겨찾기", "FAVORITE").into()]);
    desk.type_keys("]", &mut game);
    assert_eq!(game.crafting.selected_tab(), Some(("CC_WEAPON", "CSC_ALL")));
    for _ in 0..12 {
        desk.type_keys("l", &mut game);
        if game.crafting.selected_tab() == Some(("CC_WEAPON", "CSC_WEAPON_PIERCING")) {
            break;
        }
    }
    let rows = game.crafting.display_rows(&game);
    assert!(rows.iter().any(|r| r.id == "pointy_stick"));
    assert!(rows.iter().all(|r| r.subcategory == "CSC_WEAPON_PIERCING"));
    search(&mut desk, &mut game, "c:stick,s:fabrication,-long");
    let rows = game.crafting.display_rows(&game);
    assert!(rows.iter().any(|r| r.id == "pointy_stick"));
    assert!(rows.iter().all(|r| !r.id.contains("long")));
    search(&mut desk, &mut game, "pointy_stick");
    desk.type_keys("/water", &mut game);
    assert_same(&game, &reload(&game), "editing a new recipe search");
    desk.press(Input::Esc, &mut game);
    assert_eq!(game.crafting.filter, "pointy_stick");
    desk.type_keys("e", &mut game);
    check_frames(&game, |lang| {
        vec![lang.text("제작 결과", "Recipe result").into()]
    });
    let mut game = reload(&game);
    assert!(game.crafting.inspecting_result());
    desk.press(Input::Esc, &mut game);
    assert!(!game.crafting.inspecting_result());
    desk.type_keys("e", &mut game);
    desk.press(Input::Enter, &mut game);
    desk.type_keys("bk", &mut game);
    assert_eq!(game.crafting.batch, 50);
    desk.type_keys("jjd", &mut game);
    assert_eq!(game.crafting.batch, 2);
    assert_eq!(game.crafting.detail, 2);
    check_frames(&game, |lang| {
        vec![lang.text("수량 선택", "Select quantity").into()]
    });
    assert_same(&game, &reload(&game), "selected quantity and requirements");
    desk.type_keys("b=", &mut game);
    assert_eq!(game.crafting.batch, 1);
    assert!(game.crafting.filter.is_empty());
    assert_eq!(
        game.crafting.selected_tab(),
        Some(("CC_WEAPON", "CSC_WEAPON_PIERCING"))
    );
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// Search the names shown on the Korean recipe sheet, including result
/// overrides and components. Reopen a filtered list and keep English queries.
#[test]
fn scenario_crafting_searches_bundled_korean_results_and_components() {
    let mut game = shelter();
    let mut desk = Table::new(&game);
    open(&mut desk, &mut game);
    for (query, id) in [
        ("간이 칼", "makeshift_knife"),
        ("뾰족한 막대기", "pointy_stick"),
        ("makeshift knife", "makeshift_knife"),
        ("c:못", "nailboard"),
    ] {
        search(&mut desk, &mut game, query);
        let rows = game.crafting.display_rows(&game);
        assert!(rows.iter().any(|r| r.id == id), "{query}: {id}");
    }
    let mut restored = reload(&game);
    assert_same(&game, &restored, "Korean recipe component search");
    assert!(restored
        .crafting
        .display_rows(&restored)
        .iter()
        .any(|r| r.id == "nailboard"));
    search(&mut desk, &mut restored, "nailboard,-c:못");
    assert!(!restored
        .crafting
        .display_rows(&restored)
        .iter()
        .any(|r| r.id == "nailboard"));
    assert!(restored.commands().is_empty());
    assert_eq!(restored.mission.world.elapsed_moves(), 0);
}

/// Hiding a favorite removes it from normal searches until the player
/// reveals it through the hidden subtab. Reload both views and reject
/// invalid recipe ids and out-of-range quantities.
#[test]
fn scenario_crafting_favorites_hidden_and_invalid_states() {
    let mut game = shelter();
    let mut desk = Table::new(&game);
    open(&mut desk, &mut game);
    search(&mut desk, &mut game, "pointy_stick");
    desk.type_keys("*=", &mut game);
    assert_eq!(game.crafting.display_rows(&game)[0].id, "pointy_stick");
    desk.type_keys("!", &mut game);
    assert!(game.crafting.display_rows(&game).is_empty());
    desk.type_keys("l", &mut game);
    assert_eq!(game.crafting.selected_tab(), Some(("CC_*", "CSC_*_HIDDEN")));
    assert_same(&game, &reload(&game), "hidden recipes");
    desk.type_keys("!h", &mut game);
    assert_eq!(game.crafting.display_rows(&game)[0].id, "pointy_stick");
    desk.press(Input::Esc, &mut game);
    let mut game = reload(&game);
    open(&mut desk, &mut game);
    assert_eq!(game.crafting.display_rows(&game)[0].id, "pointy_stick");
    desk.type_keys("b", &mut game);
    let mut invalid = game.crafting.clone();
    invalid.batch = 51;
    assert!(!invalid.valid_for(&game, game.mode));
    game.scenario_controls
        .favorite_recipes
        .insert("not_a_real_recipe".into());
    assert!(game.scenario_controls.validate(&game.mission).is_err());
}

/// A successful two-item craft uses the old replay ordinal even when
/// the selected recipe was found through a filter and the batch screen.
#[test]
fn scenario_crafting_records_the_original_ordinal_and_batch() {
    let start = || {
        let mut game = shelter();
        for id in ["stick", "stick", "knife_folding"] {
            give(&mut game, id);
        }
        game
    };
    let mut game = start();
    let mut desk = Table::new(&game);
    // The interior of a shelter can be too dark to carve. Use an ordinary
    // recorded light toggle so the replay works at the same light level.
    if !game.mission.world.light_on() {
        desk.press(Input::Char('^'), &mut game);
    }
    open(&mut desk, &mut game);
    search(&mut desk, &mut game, "pointy_stick");
    desk.type_keys("bj", &mut game);
    desk.press(Input::Enter, &mut game);
    assert!(game.commands().ends_with("*2."));
    assert_eq!(game.scenario_controls.recent_recipes, ["pointy_stick"]);
    let mut copy = start();
    copy.replay(game.commands()).unwrap();
    assert_same(&game, &copy, "filtered craft replay");
}

/// Select the actual web commands. A click must be free and local to its
/// open list, including after changing tabs, editing punctuation or cancelling
/// the quantity prompt. The preview uses real materials and tool qualities.
#[test]
fn scenario_crafting_web_picks_select_but_never_start_work() {
    use crate::{
        client::Refused,
        view::{Language, View},
    };
    let mut game = shelter();
    let mut desk = Table::new(&game);
    let view = View {
        language: Language::En,
        color: false,
    };
    let snapshot = |game: &Session| serde_json::to_value(view.recipe_sheet(game)).unwrap();
    let pick =
        |row: &serde_json::Value| serde_json::from_value::<Command>(row["pick"].clone()).unwrap();
    assert!(snapshot(&game).is_null());
    open(&mut desk, &mut game);
    let initial = snapshot(&game);
    assert_eq!(initial["personal"], true);
    assert_eq!(initial["tabs"][1]["label"], "WEAPON");
    assert!(initial["tabs"][1]["count"].as_u64().unwrap() > 0);
    let weapons = pick(&initial["tabs"][1]);
    desk.done(weapons.clone(), &mut game);
    let overview = snapshot(&game);
    let piercing = overview["subcategories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["label"] == "PIERCING")
        .unwrap();
    desk.done(pick(piercing), &mut game);
    let sheet = snapshot(&game);
    let rows = sheet["rows"].as_array().unwrap();
    assert!(rows.len() <= 51);
    let recipe = pick(
        rows.iter()
            .find(|r| r["pick"]["id"] == "recipe/row/pointy_stick")
            .unwrap(),
    );
    desk.done(recipe.clone(), &mut game);
    let sheet = snapshot(&game);
    assert_eq!(sheet["details"]["name"], "pointy stick");
    // The corner tells the speed that the light and the place allow.
    let pace = &sheet["details"]["pace"];
    assert!(pace[1] == 11 || pace[1] == 2, "{pace}");
    // BN's colours: the skill is high enough, and no knife is at hand.
    let lines = sheet["details"]["requirements"].as_array().unwrap();
    let line = |start: &str| {
        let found = lines.iter().find(|line| line[0][0] == start);
        found.unwrap_or_else(|| panic!("no {start} in {lines:?}"))
    };
    assert_eq!(
        line("Primary skill: ")[1],
        serde_json::json!(["Fabrication ", 6])
    );
    assert_eq!(line("Time to complete: ")[1][1], 6);
    assert_eq!(
        line("Tools required:"),
        &serde_json::json!([["Tools required:", 7]])
    );
    let tool = lines
        .iter()
        .find(|line| line[1][0] == "1 tool with cutting of 1 or more.")
        .unwrap();
    assert!(tool[1][1] == 1 || tool[1][1] == 2);
    desk.type_keys("b", &mut game);
    let sheet = snapshot(&game);
    assert_eq!(sheet["total"], 50);
    let quantity = pick(&sheet["rows"][2]);
    desk.done(quantity.clone(), &mut game);
    assert_eq!(game.crafting.batch, 3);
    assert_eq!(snapshot(&game)["selected"], 2);
    desk.refused(recipe.clone(), &mut game, Refused::NotNow);
    desk.type_keys("e", &mut game);
    desk.refused(quantity.clone(), &mut game, Refused::NotNow);
    desk.press(Input::Esc, &mut game);
    desk.type_keys("b", &mut game);
    desk.refused(quantity, &mut game, Refused::NotNow);
    desk.done(pick(&initial["tabs"][0]), &mut game);
    desk.refused(recipe, &mut game, Refused::NotNow);
    desk.press(Input::Char('/'), &mut game);
    desk.done(
        Command::Text {
            text: "막대./2".into(),
        },
        &mut game,
    );
    assert!(game.editing());
    assert_eq!(game.crafting.filter, "막대./2");
    desk.refused(weapons.clone(), &mut game, Refused::NotNow);
    desk.press(Input::Enter, &mut game);
    assert!(!game.editing());
    desk.press(Input::Esc, &mut game);
    desk.refused(weapons, &mut game, Refused::NotNow);
    assert!(snapshot(&game).is_null());
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// What: the marks and counts that BN adds to the recipe list. Why: new
/// recipes, hidden ones and things already made are otherwise not told apart.
/// How: pass over a recipe, hide one, hold two of the product and reload.
#[test]
fn scenario_crafting_marks_new_recipes_and_counts_hidden_and_nearby_ones() {
    let mut game = shelter();
    let mut desk = Table::new(&game);
    open(&mut desk, &mut game);
    desk.type_keys("]", &mut game);
    let view = crate::view::View {
        language: crate::view::Language::En,
        color: false,
    };
    let sheet = |game: &Session| serde_json::to_value(view.recipe_sheet(game)).unwrap();
    let before = sheet(&game);
    assert_eq!(before["hidden"], 0);
    assert_eq!(before["tabs"][1]["unread"], true);
    // The first entry of a tab was not chosen, so it stays new.
    assert_eq!(before["rows"][0]["unread"], true);
    desk.type_keys("j", &mut game);
    assert_eq!(sheet(&game)["rows"][0]["unread"], true);
    assert_eq!(sheet(&game)["rows"][1]["unread"], false);
    desk.type_keys("v", &mut game);
    assert_eq!(sheet(&game)["rows"][1]["unread"], true);
    desk.type_keys("v!", &mut game);
    let after = sheet(&game);
    assert_eq!(after["hidden"], 1);
    let total = before["total"].as_u64().unwrap();
    assert_eq!(after["total"], total - 1);
    assert_same(&game, &reload(&game), "new and hidden recipes");

    search(&mut desk, &mut game, "pointy_stick");
    let nearby = |game: &Session| {
        let sheet = sheet(game);
        let lines = sheet["details"]["requirements"].as_array().unwrap().clone();
        let line = lines.into_iter().find(|line| line[0][0] == "Nearby: ");
        line.unwrap()[1].clone()
    };
    assert_eq!(nearby(&game), serde_json::json!(["0", 7]));
    give(&mut game, "pointy_stick");
    give(&mut game, "pointy_stick");
    assert_eq!(nearby(&game), serde_json::json!(["2", 11]));
}

/// What: `U` puts new recipes above the others and `V` marks them as read.
/// Why: a survivor who learns many recipes cannot find the new ones in a long
/// list. How: read a recipe, sort, move the cursor, answer the question of `V`
/// with no and with yes, and reload.
#[test]
fn new_recipes_come_first_and_are_marked_at_once() {
    let mut game = shelter();
    let mut desk = Table::new(&game);
    open(&mut desk, &mut game);
    desk.type_keys("]", &mut game);
    let list = |game: &Session| -> Vec<(String, bool)> {
        let read = &game.scenario_controls.read_recipes;
        let rows = game.crafting.display_rows(game);
        rows.iter()
            .map(|r| {
                let new = game.mission.can_follow(&r.id) && !read.contains(&r.id);
                (r.id.clone(), new)
            })
            .collect()
    };
    let usual = list(&game);
    desk.type_keys("j", &mut game);
    let read = usual[1].0.clone();
    assert!(usual[1].1);
    desk.type_keys("U", &mut game);
    // The recipe that was just read stays among the new ones, under the
    // cursor, until the list opens anew.
    let first = list(&game);
    assert_eq!(first[game.crafting.index], (read.clone(), false));
    let news = first.iter().filter(|(_, new)| *new).count();
    assert!(news > 1 && game.crafting.index <= news);
    desk.type_keys("lh", &mut game);
    let sorted = list(&game);
    assert!(sorted[..news].iter().all(|(_, new)| *new));
    assert!(sorted[news..].contains(&(read, false)));
    let second = sorted[1].0.clone();
    desk.type_keys("j", &mut game);
    assert_eq!(list(&game)[1], (second, false));
    assert_same(&game, &reload(&game), "a sorted recipe list");

    desk.type_keys("V", &mut game);
    assert_eq!(game.question, Some(crate::client::Question::ReadRecipes));
    assert!(!game.marks_all_recipes());
    desk.type_keys("n", &mut game);
    assert!(list(&game).iter().any(|(_, new)| *new));
    desk.type_keys("Vy", &mut game);
    assert!(list(&game).iter().all(|(_, new)| !new));
    // Nothing is new here any more, so the same key takes all the other tabs.
    assert!(game.marks_all_recipes());
    desk.type_keys("Vy]", &mut game);
    assert!(list(&game).iter().all(|(_, new)| !new));
    assert!(game.commands().is_empty());
    assert_same(&game, &reload(&game), "recipes marked as read");
}

/// BN writes what is at hand beside each material, so that a player sees how
/// much is missing. The recipe told only the needed amount. Read the nailboard
/// with a stick, then with too few nails for the batch.
#[test]
fn a_recipe_shows_how_much_of_each_material_is_at_hand() {
    let mut game = shelter();
    let mut desk = Table::new(&game);
    open(&mut desk, &mut game);
    desk.type_keys("]", &mut game);
    search(&mut desk, &mut game, "nailboard");
    game.crafting.batch = 20;
    let part = |game: &Session, language, name: &str| {
        let view = crate::view::View {
            language,
            color: false,
        };
        let sheet = serde_json::to_value(view.recipe_sheet(game)).unwrap();
        let lines = sheet["details"]["requirements"].as_array().unwrap().clone();
        let parts = lines.iter().flat_map(|line| line.as_array().unwrap());
        let mut found = parts.filter(|part| part[0].as_str().unwrap().contains(name));
        let found = found.next().cloned();
        found.unwrap_or_else(|| panic!("no {name} in {lines:?}"))
    };
    use crate::view::Language::{En, Ko};
    let red = |text: &str| serde_json::json!([text, 1]);
    assert_eq!(part(&game, En, "nail ("), red("nail (120)"));
    assert_eq!(part(&game, En, "heavy stick"), red("heavy stick (20)"));
    give(&mut game, "nail");
    give(&mut game, "stick");
    assert_eq!(part(&game, En, "nail ("), red("nail (120 of 100)"));
    assert_eq!(part(&game, Ko, "nail ("), red("nail (120/보유 100)"));
    assert_eq!(part(&game, En, "heavy stick"), red("heavy stick (20 of 1)"));
    game.crafting.batch = 1;
    let green = |text: &str| serde_json::json!([text, 2]);
    assert_eq!(part(&game, En, "nail ("), green("nail (6 of 100)"));
    assert_eq!(
        part(&game, En, "heavy stick"),
        green("heavy stick (1 of 1)")
    );
    // The test catalog has no Korean item names. Things without charges have the number in front.
    // The socks on the feet count as well.
    search(&mut desk, &mut game, "rock_sock");
    assert_eq!(part(&game, En, "of socks"), green("1 pair of socks of 1"));
    give(&mut game, "socks");
    assert_eq!(part(&game, En, "of socks"), green("1 pair of socks of 2"));
    assert_eq!(
        part(&game, Ko, "pair of socks"),
        green("pair of socks 1/보유 2")
    );
}

/// What: legacy `CraftMenu` search accepts printable UTF-8 Korean text
/// (matching `browser.rs`), rejects unprintable control characters, and
/// matches localized Korean result names like `깨끗한 물` (#546).
/// Why: `controls/crafting.rs:64,218` previously restricted input to ASCII
/// graphic characters and matched only English/id text.
/// How: build a `CraftMenu`, type Korean query `깨끗한 물`, assert `valid`
/// and `rows()` include `water_clean`, and assert `\u{202e}` is refused.
#[test]
fn legacy_craft_filter_accepts_korean_and_matches_localized_name() {
    let mut game = crate::client::tests::campaign(
        crate::mission::CampaignRules::Wave(crt_core::Wave::of_release("0.230.0").unwrap()),
        None,
    );
    game.mode = Mode::Crafting;
    game.crafting = CraftMenu {
        editing: true,
        ..Default::default()
    };
    for ch in "깨끗한 물".chars() {
        game.craft_key(ch).unwrap();
    }
    assert_eq!(game.crafting.filter, "깨끗한 물");
    assert!(game.crafting.valid(&game.mission, Mode::Crafting));
    assert!(game.craft_key('\u{202e}').is_err());

    let rows = game.crafting.rows(&game.mission);
    assert!(
        rows.iter().any(|r| r.id == "water_clean"),
        "expected water_clean for 깨끗한 물, got {:?}",
        rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>()
    );
}
