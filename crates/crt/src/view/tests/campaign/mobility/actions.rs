//! The list of animals and robots: one row for each thing that the survivor
//! can do with a creature beside them. The older keys must do the same.
use super::leash::{pen_with, reload};
use super::*;
use crate::{
    checkpoint,
    client::{tests::Table, Command, Input, Refused},
    controls::panels::{Deed, PanelMenu, SELECT},
    mission::CampaignRules,
    view::panels::{current, PanelRow},
};
use serde_json::{json, Value};

const LIST: &str = "animals";
type Pen = fn(&str, Start<'_>) -> Session<'static>;
/// The same thing by the older keys and by rows: a creature and an action.
type Case = (Pen, &'static str, &'static [(&'static str, &'static str)]);

fn effect(id: &str) -> Value {
    json!({"12":{"bp":"num_bp","eff_type":id,"duration":1,"intensity":1,"permanent":true}})
}

/// One creature in the east and only these things in the bag.
fn lone(name: &str, start: Start<'_>, creature: Value, items: Value) -> Session<'static> {
    pen_with(name, start, |raw| {
        raw["active_monsters"] = json!([creature]);
        raw["active_monsters"][0]["pos_abs"] = json!([3, 2, 0]);
        raw["player"]["inv"] = items;
        raw["player"]["skills"] = json!({"survival":{"level":10}});
    })
}

fn dogs(name: &str, start: Start<'_>) -> Session<'static> {
    pen_with(name, start, |_| {})
}

fn dog(name: &str, start: Start<'_>) -> Session<'static> {
    let dog = json!({"typeid":"mon_dog","hp":20,"friendly":-1,"unique_name":"Juniper",
        "effects":{"pet":effect("pet"),"well_fed":{"12":{"bp":"num_bp","eff_type":"well_fed",
            "duration":86400,"intensity":1}}}});
    let gear = json!([{"typeid":"fanny"},{"typeid":"leather_armor_small_quadruped"},
        {"typeid":"rope_6"}]);
    lone(name, start, dog, gear)
}

fn drone(name: &str, start: Start<'_>) -> Session<'static> {
    let drone = json!({"typeid":"mon_manhack","hp":8,"friendly":-1,"unique_name":"Scout"});
    lone(name, start, drone, json!([]))
}

fn sheep(name: &str, start: Start<'_>) -> Session<'static> {
    let sheep = json!({"typeid":"mon_sheep","hp":40,"friendly":-1,"ammo":{"milk_raw":5},
        "effects":{"pet":effect("pet")}});
    let tools = json!([{"typeid":"bottle_plastic"},{"typeid":"bottle_plastic"},
        {"typeid":"elec_shears","charges":75}]);
    lone(name, start, sheep, tools)
}

fn horse(name: &str, start: Start<'_>) -> Session<'static> {
    let horse = json!({"typeid":"mon_horse","hp":90,"friendly":-1,"effects":{"pet":effect("pet")}});
    lone(name, start, horse, json!([{"typeid":"horse_tack"}]))
}

fn lifter(name: &str, start: Start<'_>) -> Session<'static> {
    let mech = json!({"typeid":"mon_mech_lifter","hp":120});
    let items = json!([{"typeid":"id_industrial"},
        {"typeid":"huge_atomic_battery_cell","charges":149}]);
    lone(name, start, mech, items)
}

fn bot(name: &str, start: Start<'_>) -> Session<'static> {
    let cash = json!([{"typeid":"cash_card","charges":1234}]);
    lone(
        name,
        start,
        json!({"typeid":"mon_grocerybot","hp":80}),
        cash,
    )
}

fn turret(name: &str, start: Start<'_>) -> Session<'static> {
    let gun = json!({"typeid":"mon_turret_light","hp":5,"friendly":-1,"ammo":{"9mmfmj":40}});
    lone(name, start, gun, json!([{"typeid":"9mmfmj","charges":80}]))
}

/// Use the scenario's examine controls on the same native pen as the animal
/// action tests. The imported campaign itself has no scenario direction prompt.
fn examine_pen(pen: &Session<'static>) -> Session<'static> {
    let mut mission = crate::client::tests::shelter().mission;
    mission.world = pen.mission.world.clone();
    Session::new(mission)
}

/// Examine the eastern dog while another is in reach. Neither a stale click
/// nor a restored selection may act on the other animal. F1 still lists both.
#[test]
fn examine_monster_keeps_one_pet_across_selection_and_restore() {
    let mut pen = dogs("examine-pets", Start::default());
    let mut game = examine_pen(&pen);
    open(&mut pen);
    let rye = row(&pen, "Rye", "Push away").id;
    let juniper = row(&pen, "Juniper", "Push away").id;
    assert!(serde_json::to_value(pen.panel().unwrap())
        .unwrap()
        .get("animal_slot")
        .is_none());
    game.scenario_action("examine_manual").unwrap();
    game.key('6').unwrap();
    let saved = game.panel().unwrap().clone();
    assert_eq!(
        saved.animal_slot,
        Some(game.mission.world.monsters()[0].slot())
    );
    assert_eq!(saved.row, Some(juniper));
    for language in [Language::Ko, Language::En] {
        let list = current(&game, language).unwrap();
        assert!(list.rows.iter().all(|r| r.cells[0].contains("Juniper")));
        let (_, announcement) = game.visible_messages().next().unwrap();
        assert!(announcement.message.text(language).contains("Juniper"));
    }
    assert!(game.pick(LIST, rye, '.').is_err());
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    let mut invalid = saved.clone();
    invalid.animal_slot = Some(usize::MAX);
    assert!(game.restore_panel(invalid).is_err());
    let mut invalid = saved.clone();
    invalid.row = Some(rye);
    assert!(game.restore_panel(invalid).is_err());
    let mut invalid = saved.clone();
    invalid.id = "look".into();
    assert!(!invalid.valid());
    assert!(game.restore_panel(invalid).is_err());
    // Save against the original native campaign so its map can be regenerated.
    pen.restore_panel(saved.clone()).unwrap();
    let mut copy = reload(&pen);
    assert_eq!(copy.panel(), Some(&saved));
    assert!(copy.pick(LIST, rye, '.').is_err());
    copy.pick(LIST, juniper, '.').unwrap();
    assert!(copy.panel().is_none(), "the examined dog left reach");
    game.key('\u{1b}').unwrap();
    assert!(game.panel().is_none());
    open(&mut game);
    assert_eq!(game.panel().unwrap().animal_slot, None);
    assert_eq!(row(&game, "Rye", "Push away").id, rye);
    assert_eq!(row(&game, "Juniper", "Push away").id, juniper);
}

/// A battery in the examined pet mech reports its truncated percentage, even
/// when empty. Removing the cell must remove that part of the announcement.
#[test]
fn examine_monster_reports_only_an_installed_mech_battery() {
    for charge in [Some(42_999), Some(0), None] {
        let mut mech = json!({"typeid":"mon_mech_lifter","hp":120,"friendly":-1,
            "unique_name":"Loader","effects":{"pet":effect("pet")}});
        if let Some(charges) = charge {
            mech["battery_item"] = json!({"typeid":"huge_atomic_battery_cell","charges":charges});
        }
        let pen = lone("examine-battery", Start::default(), mech, json!([]));
        let mut game = examine_pen(&pen);
        game.scenario_action("examine").unwrap();
        assert_eq!(game.panel().unwrap().id, LIST);
        let (_, announcement) = game.visible_messages().next().unwrap();
        let en = announcement.message.text(Language::En);
        let ko = announcement.message.text(Language::Ko);
        assert!(en.contains("Loader") && ko.contains("Loader"));
        if let Some(charges) = charge {
            let percent = charges / 1000;
            assert!(en.ends_with(&format!("Battery level: {percent}%")), "{en}");
            assert!(ko.contains(&format!("{percent}%")), "{ko}");
        } else {
            assert!(!en.contains("Battery level") && !ko.contains("배터리 잔량"));
        }
        assert!(game.commands().is_empty());
        assert_eq!(game.mission.world.elapsed_moves(), 0);
    }
}

/// A list has its own keys in the last rows, not those of the map.
fn screens(s: &Session, check: impl Fn(Language, &str)) {
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            check(language, &sized_frame(s, language, cols, rows));
        }
    }
}

fn shows(s: &Session, labels: &[(&str, &str)]) {
    screens(s, |lang, screen| {
        for (ko, en) in labels {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
    });
}

fn list(s: &Session) -> Vec<PanelRow> {
    current(s, Language::En).expect("an open list").rows
}

fn open(s: &mut Session) {
    s.open_panel(LIST).unwrap();
}

/// The only row whose creature and action contain these English words, or the
/// one with exactly this action.
fn row(s: &Session, creature: &str, action: &str) -> PanelRow {
    let mut rows = list(s);
    rows.retain(|r| r.cells[0].contains(creature) && r.cells[1].contains(action));
    if rows.iter().any(|r| r.cells[1] == action) {
        rows.retain(|r| r.cells[1] == action);
    }
    assert_eq!(rows.len(), 1, "{creature:?} {action:?} {:?}", list(s));
    rows.remove(0)
}

fn act(s: &mut Session, creature: &str, action: &str) {
    if s.panel().is_none() {
        open(s);
    }
    let row = row(s, creature, action);
    assert!(row.enabled, "{row:?}");
    s.pick(LIST, row.id, '.').unwrap();
}

fn bytes(s: &Session) -> Vec<u8> {
    let (data, _) = populated_catalog();
    checkpoint::encode(data, s).unwrap()
}

fn world(s: &Session) -> Value {
    serde_json::to_value(s.mission.world.snapshot().unwrap()).unwrap()
}

/// Play the history from the start. The list is closed then, as after a load.
fn replays(initial: &Mission, s: &mut Session) {
    s.cancel();
    let mut copy = Session::new(initial.clone());
    copy.replay(s.commands()).unwrap();
    assert!(bytes(&copy) == bytes(s), "{}", s.commands());
}

/// `companions/sample.rs` holds a test action: one definition, and one entry
/// in the table. That alone must give it a row, texts in both languages, a
/// place in the history and a save. A dog without its condition has no row.
#[test]
fn one_definition_and_one_entry_add_an_action() {
    let mut s = pen_with("greet", Start::default(), |raw| {
        raw["active_monsters"][0]["unique_name"] = json!("Greeter");
    });
    let initial = s.mission.clone();
    open(&mut s);
    let greet = row(&s, "→ Greeter", "Greet");
    s.pick(LIST, greet.id, SELECT).unwrap();
    shows(&s, &[("인사하기", "Greet"), ("100 행동력", "100 moves")]);
    let mut s = reload(&s);
    let before = s.mission.world.elapsed_moves();
    s.pick(LIST, greet.id, '.').unwrap();
    shows(&s, &[("인사 7", "Hello 7")]);
    assert_eq!(s.commands(), format!("{{{LIST}:{}:.}}", greet.id));
    assert_eq!(s.mission.world.elapsed_moves() - before, 100);
    replays(&initial, &mut reload(&s));
}

/// Do each action once with the older keys and once in the list. The worlds
/// must be equal, so both ways have the same rules, costs and dice. Save and
/// load before and after the choice, then replay it from the start.
#[test]
fn the_list_and_the_older_keys_do_the_same() {
    let cases: &[Case] = &[
        (dogs, "_6>", &[("Juniper", "Push away")]),
        (dogs, "_6]j", &[("Juniper", "Attach leash: #3")]),
        (dogs, "_7e", &[("Rye", "Lead")]),
        (dogs, "_7e_7e", &[("Rye", "Lead"), ("Rye", "Stop")]),
        (dogs, "_7k", &[("Rye", "Untie")]),
        (dogs, "_7k_7j", &[("Rye", "Untie"), ("Rye", "Remove leash")]),
        (dog, "_6a].", &[("Juniper", "Attach bag: #2")]),
        (
            dog,
            "_6a]._6a.",
            &[("Juniper", "Attach bag: #2"), ("Juniper", "Remove bag")],
        ),
        (
            dog,
            "_6i._6i.",
            &[("Juniper", "Equip armor"), ("Juniper", "Remove armor")],
        ),
        (
            dog,
            "_6j_6k",
            &[("Juniper", "Attach leash"), ("Juniper", "Tie")],
        ),
        (dog, "_6y.", &[("Juniper", "Play")]),
        (dog, "_6+.", &[("Juniper", "Train")]),
        (drone, "_6o", &[("Scout", "Ignore enemies")]),
        (
            drone,
            "_6o_6o",
            &[("Scout", "Ignore enemies"), ("Scout", "Engage")],
        ),
        (sheep, "_6,].", &[("sheep", "Milk → #3")]),
        (sheep, "_6,e", &[("sheep", "Milk and drink")]),
        (sheep, "_6x.", &[("sheep", "Shear")]),
        (horse, "_6h", &[("horse", "Put on tack")]),
        (
            horse,
            "_6h_6h",
            &[("horse", "Put on tack"), ("horse", "Remove tack")],
        ),
        (horse, "_6m", &[("horse", "Mount")]),
        (
            lifter,
            "_6-._6-._6m",
            &[("", "Swipe card"), ("", "Insert battery"), ("", "Climb in")],
        ),
        (
            lifter,
            "_6-._6-._6-.",
            &[
                ("", "Swipe card"),
                ("", "Insert battery"),
                ("", "Remove battery"),
            ],
        ),
        (turret, "_6-].", &[("", "Reload")]),
        (turret, "_6-]].", &[("", "Unload")]),
        (turret, "_6-.", &[("", "Deactivate")]),
    ];
    for (n, &(pen, keys, choices)) in cases.iter().enumerate() {
        let mut typed = pen(&format!("same-{n}"), Start::default());
        let initial = typed.mission.clone();
        let mut chosen = Session::new(initial.clone());
        typed.replay(keys).unwrap();
        for &(creature, action) in choices {
            chosen = reload(&chosen);
            act(&mut chosen, creature, action);
            assert!(chosen.report.is_some(), "{keys} says nothing");
            screens(&chosen, |_, _| {});
        }
        assert_eq!(world(&typed), world(&chosen), "{keys}");
        assert_eq!(chosen.commands().matches('{').count(), choices.len());
        replays(&initial, &mut reload(&chosen));
    }
}

/// Type a new name with command letters and Hangul, save in the middle, and
/// confirm. The older key gives the same world. An empty name keeps the old
/// one, and a name of more than 20 columns is refused while the text stays.
#[test]
fn a_name_is_typed_in_the_list() {
    let mut s = dog("list-name", Start::default());
    let initial = s.mission.clone();
    let mut table = Table::new(&s);
    act(&mut s, "Juniper", "Rename");
    shows(&s, &[("새 이름", "New name"), ("Juniper", "Juniper")]);
    for _ in 0.."Juniper".len() {
        table.press(Input::Backspace, &mut s);
    }
    let mut empty = reload(&s);
    table.press(Input::Enter, &mut empty);
    assert!(empty.text_field().is_none());
    assert_eq!(empty.commands(), "");

    table.type_keys("QRP 온", &mut s);
    assert!(s.commands().is_empty());
    let mut s = reload(&s);
    shows(&s, &[("QRP 온", "QRP 온")]);
    let mut long = reload(&s);
    let text = "abcdefghijklmnopqrstu".into();
    table.done(Command::Text { text }, &mut long);
    let before = bytes(&long);
    let enter = Command::Press { key: Input::Enter };
    table.refused(enter, &mut long, Refused::NotNow);
    assert!(bytes(&long) == before);

    table.press(Input::Char('빛'), &mut s);
    table.press(Input::Enter, &mut s);
    shows(&s, &[("새 이름: QRP 온빛", "New name: QRP 온빛")]);
    row(&s, "QRP 온빛", "Rename");
    let mut keys = Session::new(initial.clone());
    keys.replay("_6nQRP 온빛.").unwrap();
    assert_eq!(world(&keys), world(&s));
    replays(&initial, &mut reload(&s));
}

/// A grocery bot sells minutes. Save after half of the number, then pay. The
/// history holds what was typed. Zero minutes buy and record nothing, letters
/// are refused, and a number of 20 digits means all the money.
#[test]
fn minutes_of_friendship_are_typed_in_the_list() {
    let mut s = bot("list-pay", Start::default());
    let initial = s.mission.clone();
    let mut table = Table::new(&s);
    let text = |text: &str| Command::Text { text: text.into() };
    open(&mut s);
    let detail = row(&s, "", "Extend friendship").detail;
    assert!(detail.starts_with("No friendship now. "), "{detail}");
    let enter = || Command::Press { key: Input::Enter };
    act(&mut s, "", "Extend friendship");
    shows(&s, &[("친선 시간(분)", "Minutes"), ("123", "123")]);
    for bad in ["7x", "-1"] {
        let mut copy = reload(&s);
        table.press(Input::Backspace, &mut copy);
        table.done(text(bad), &mut copy);
        table.refused(enter(), &mut copy, Refused::NotNow);
        shows(&copy, &[("이 값은 받을 수 없습니다", "not accepted")]);
    }
    let pay = |minutes: &str, table: &mut Table| {
        let mut s = reload(&s);
        for _ in 0..3 {
            table.press(Input::Backspace, &mut s);
        }
        let (first, rest) = minutes.split_at(1);
        table.type_keys(first, &mut s);
        let mut s = reload(&s);
        table.type_keys(rest, &mut s);
        table.done(enter(), &mut s);
        s
    };
    assert_eq!(pay("0", &mut table).commands(), "");
    for (typed, keys) in [("75", "_6-75."), ("99999999999999999999", "_6-.")] {
        let paid = pay(typed, &mut table);
        let mut old = Session::new(initial.clone());
        old.replay(keys).unwrap();
        assert_eq!(world(&old), world(&paid), "{typed}");
        replays(&initial, &mut reload(&paid));
    }
    shows(
        &pay("75", &mut table),
        &[("1시간 15분 동안 따라옵니다.", "follows you for 1 h 15 min")],
    );
}

/// Thirty bottles make more rows than a terminal of 56×21 has. Walk through
/// all of them with the arrow. In both languages and at both sizes the
/// chosen row must be on the screen. Save in the middle and fill the last.
#[test]
fn a_long_list_scrolls_on_the_smallest_terminal() {
    let mut s = pen_with("long", Start::default(), |raw| {
        let sheep = json!({"typeid":"mon_sheep","pos_abs":[3,2,0],"hp":40,"friendly":-1,
            "ammo":{"milk_raw":5},"effects":{"pet":effect("pet")}});
        raw["active_monsters"] = json!([sheep]);
        raw["player"]["inv"] = json!(vec![json!({"typeid":"bottle_plastic"}); 30]);
    });
    let initial = s.mission.clone();
    let mut table = Table::new(&s);
    table.done(Command::Panel { id: LIST.into() }, &mut s);
    let rows = list(&s);
    assert!(rows.len() > 30);
    for (n, wanted) in rows.iter().enumerate() {
        if n > 0 {
            table.press(Input::Down, &mut s);
        }
        if n == 15 {
            s = reload(&s);
        }
        let shown = list(&s);
        let chosen = shown.iter().find(|row| row.selected).unwrap();
        assert_eq!(chosen.id, wanted.id);
        screens(&s, |lang, screen| {
            let rows = current(&s, lang).unwrap().rows;
            // A narrow terminal cuts the end of a long name.
            let label: String = rows[n].cells[1].chars().take(12).collect();
            assert!(screen.contains(&label), "{n} {label}\n{screen}");
        });
    }
    let last = rows.iter().rev().find(|row| row.cells[1].contains("→ #"));
    let last = last.unwrap();
    s.pick(LIST, last.id, '.').unwrap();
    let id = last.cells[1].split('#').nth(1).unwrap();
    let id = id.split(' ').next().unwrap().parse().unwrap();
    assert!(s.mission.world.contents(id).is_some());
    replays(&initial, &mut reload(&s));
}

/// Rules of a campaign stay as they were at its start. In one from before
/// milking and robots, the list has only what its keys can do, and a choice
/// that needs a later rule is refused. Its old history still ends the same.
#[test]
fn an_earlier_campaign_gets_no_new_rules() {
    let old = || Start {
        campaign_rules: CampaignRules::NativePetPush,
        ..Start::default()
    };
    let mut new = sheep("rules-new", Start::default());
    open(&mut new);
    let milk = row(&new, "sheep", "Milk → #2").id;
    let mut s = sheep("rules-old", old());
    let initial = s.mission.clone();
    open(&mut s);
    let labels: Vec<_> = list(&s).iter().map(|row| row.cells[1].clone()).collect();
    assert!(labels.contains(&"Push away".to_owned()), "{labels:?}");
    for late in ["Milk", "Shear", "battery", "Reload", "Deactivate"] {
        assert!(!labels.iter().any(|l| l.contains(late)), "{labels:?}");
    }
    let before = bytes(&s);
    assert!(s.pick(LIST, milk, '.').is_err());
    let record = format!("{{{LIST}:{milk}:.}}");
    assert!(Session::new(initial.clone()).replay(&record).is_err());
    assert!(bytes(&s) == before);
    s.cancel();

    let mut keys = Session::new(initial.clone());
    keys.replay("_6>").unwrap();
    act(&mut s, "sheep", "Push away");
    assert_eq!(world(&keys), world(&s));
    assert_eq!(keys.commands(), "_6>");
    replays(&initial, &mut reload(&s));
    replays(&initial, &mut reload(&keys));

    let mut gun = turret("rules-gun", old());
    let id = |s: &mut Session, action| {
        open(s);
        let rows = list(s);
        let row = rows.iter().find(|row| row.cells[1].contains(action));
        s.cancel();
        row.map(|row| row.id)
    };
    for action in ["Reload", "Unload", "Deactivate"] {
        assert_eq!(id(&mut gun, action), None);
        assert!(id(&mut turret("rules-gun", Start::default()), action).is_some());
    }
}

/// A client may send a row late. When the dog has been pushed away, its row
/// is gone, also for another dog on the same square, and nothing changes.
#[test]
fn a_late_choice_never_reaches_another_animal() {
    let mut s = dogs("late", Start::default());
    let mut table = Table::new(&s);
    open(&mut s);
    let push = row(&s, "Juniper", "Push away").id;
    let choose = || Command::Choose {
        panel: LIST.into(),
        row: push,
        action: '.',
    };
    table.done(choose(), &mut s);
    assert!(s.panel().is_some(), "the other animals keep it open");
    let before = bytes(&s);
    table.refused(choose(), &mut s, Refused::Gone);
    assert!(bytes(&s) == before);

    // The horse now stands where the dog was, as in a changed save.
    let mut swapped = pen_with("late-swap", Start::default(), |raw| {
        raw["active_monsters"][0]["pos_abs"] = json!([1, 2, 0]);
        raw["active_monsters"][3]["pos_abs"] = json!([3, 2, 0]);
    });
    open(&mut swapped);
    assert_eq!(row(&swapped, "Juniper", "Push away").id, push);
    assert_ne!(row(&swapped, "→", "Push away").id, push);
}

/// A survivor behind a working blindfold implant sees no neighbour. There is
/// no list then, and a choice for a dog that is known from before is refused
/// like one for a dog that has left. The implant needs the rules for implants,
/// which the shared test data does not have, so this test loads its own.
#[test]
fn unseen_creatures_are_not_listed() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (mut data, maps) = Catalog::load_with_maps(&folder).unwrap();
    data.enable_implant_rules();
    let temp = std::env::temp_dir().join(format!("crt-blindfold-{}", std::process::id()));
    std::fs::create_dir_all(temp.join("maps/0.0.0")).unwrap();
    let ids = ["bio_power_storage", "bio_blindfold"];
    let raw = json!({"turn":43200,"player":{"name":"Explorer","abs_pos":[2,2,0],"str_max":8,
        "dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
        "my_bionics":ids.map(|id| json!({"id":id,"powered":false})),
        "power_level":"90 kJ","max_power_level":"100 kJ"},
        "active_monsters":[{"typeid":"mon_dog","pos_abs":[3,2,0],"hp":20,"friendly":-1,
            "effects":{"pet":effect("pet")}}]});
    std::fs::write(temp.join("test.sav"), format!("# version 30\n{raw}")).unwrap();
    let map = json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_floor",144]]}]);
    std::fs::write(temp.join("maps/0.0.0/0.0.0.map"), map.to_string()).unwrap();
    let save = crt_core::BnSave::load_world(&temp.join("test.sav"), &data);
    std::fs::remove_dir_all(temp).unwrap();
    let save = save.unwrap();
    let start = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Start::default()
    };
    let mut s = Session::new(start.build(&data, Some(&maps)).unwrap());
    open(&mut s);
    let push = row(&s, "", "Push away").id;
    let world = &mut s.mission.world;
    world.set_bionic("bio_blindfold", true).unwrap();
    s.cancel();
    assert!(s.lists().all(|def| def.id != LIST));
    let before = checkpoint::encode(&data, &s).unwrap();
    assert!(s.open_panel(LIST).is_err());
    assert!(s.choose(LIST, push, Deed::Act('.')).is_err());
    assert!(checkpoint::encode(&data, &s).unwrap() == before);
    let world = &mut s.mission.world;
    world.set_bionic("bio_blindfold", false).unwrap();
    open(&mut s);
    assert_eq!(row(&s, "", "Push away").id, push);
}

/// Rows that cannot be chosen now say why, as in BN's menu. They cannot be
/// confirmed, and the detail is on the screen in both languages.
#[test]
fn blocked_rows_name_the_reason() {
    let bare = |name: &str, kind: &str, hp: u8, ammo: Value| {
        let creature = json!({"typeid":kind,"hp":hp,"friendly":-1,"ammo":ammo,
            "effects":{"pet":effect("pet")}});
        lone(name, Start::default(), creature, json!([]))
    };
    let cases = [
        (
            bare("bare-dog", "mon_dog", 20, json!({})),
            [
                (
                    "Attach leash",
                    "목줄로 쓸 줄이 없습니다.",
                    "No suitable rope.",
                ),
                ("Train", "먼저 먹이를 주세요.", "Feed your pet first."),
            ],
        ),
        (
            bare("bare-sheep", "mon_sheep", 40, json!({"milk_raw":0})),
            [
                ("Milk", "젖이 없습니다.", "The udder is empty."),
                (
                    "Shear",
                    "사용 가능한 가위를 휴대하세요.",
                    "Carry a working pair",
                ),
            ],
        ),
        (
            bare("bare-turret", "mon_turret_light", 5, json!({})),
            [
                (
                    "Reload",
                    "호환 탄약이 없습니다.",
                    "You need compatible ammo.",
                ),
                ("Deactivate", "행동력", "moves"),
            ],
        ),
    ];
    for (mut s, reasons) in cases {
        open(&mut s);
        for (action, ko, en) in reasons {
            let row = row(&s, "", action);
            s.pick(LIST, row.id, SELECT).unwrap();
            shows(&s, &[(ko, en)]);
            assert_eq!(row.enabled, action == "Deactivate");
            if !row.enabled {
                let before = bytes(&s);
                assert!(s.pick(LIST, row.id, '.').is_err());
                assert!(bytes(&s) == before);
            }
        }
    }
}

/// The open list and its chosen row are in the save. A changed save that
/// names the list without an animal beside the survivor must not load.
#[test]
fn a_saved_list_needs_its_animal() {
    let mut s = dog("saved", Start::default());
    open(&mut s);
    let play = row(&s, "Juniper", "Play").id;
    s.pick(LIST, play, SELECT).unwrap();
    let mut s = reload(&s);
    assert_eq!(s.panel().unwrap().row, Some(play));
    assert!(row(&s, "Juniper", "Play").selected);
    let menu: PanelMenu = s.panel().unwrap().clone();
    s.cancel();
    let mut alone = pen_with("alone", Start::default(), |raw| {
        raw["active_monsters"] = json!([]);
    });
    assert!(alone.restore_panel(menu.clone()).is_err());
    s.restore_panel(menu).unwrap();
}

/// An action can take its own row away, here the bag that is now on the dog.
/// The cursor must then rest on no row: a second or held Enter would else do
/// the first action, which pushes the animal. The test chooses the row, sends
/// Enter again and then moves down to see that the first row is chosen.
#[test]
fn enter_does_nothing_after_an_action_removed_its_row() {
    let mut s = dog("gone-row", Start::default());
    act(&mut s, "Juniper", "Attach bag: #2");
    assert!(list(&s).iter().all(|row| !row.selected), "{:?}", list(&s));
    // No key is offered for a row that is not chosen.
    let actions = current(&s, Language::En).expect("an open list").actions;
    assert!(actions.is_empty(), "{actions:?}");
    let before = bytes(&s);
    let mut s = reload(&s);
    assert!(s.key('.').is_err());
    assert!(bytes(&s) == before);
    s.key('j').unwrap();
    assert!(list(&s)[0].selected, "{:?}", list(&s));
}

/// The detail of 'Deactivate' joins its parts with a dot in the middle. The
/// time must then not end in a full stop before the first separator.
#[test]
fn the_detail_of_deactivate_has_no_stop_before_a_separator() {
    let mut s = turret("separator", Start::default());
    open(&mut s);
    for language in [Language::Ko, Language::En] {
        let rows = current(&s, language).expect("an open list").rows;
        let label = language.text("로봇 끄기", "Deactivate");
        let row = rows.iter().find(|row| row.cells[1] == label).unwrap();
        assert!(row.detail.contains(" · "), "{}", row.detail);
        assert!(!row.detail.contains(". ·"), "{}", row.detail);
    }
}
