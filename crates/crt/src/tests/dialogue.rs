//! The list of a whole conversation, played as a client plays it, with the
//! residents of the data.
use crt_core::{
    community::{NpcAction, QuestStatus, Speech, TalkReply, TalkTrial},
    Action, Direction, Survivor, Wave,
};
use serde_json::{json, Value};
use unicode_width::UnicodeWidthStr;

use crate::{
    checkpoint,
    client::{
        tests::{assert_same, checkout, encode, Table},
        Command, Input, Refused,
    },
    controls::{
        panels::{
            tests::{frames, reload},
            After,
        },
        CommunityInput, Mode, Session,
    },
    messages::Message,
    mission::{CampaignRules, Start},
    translate::Tongue,
    view::{
        community::topics,
        marks::Tone,
        panels::{current, rows, ListPanel},
        screen::plain,
        Language, View,
    },
};

/// A campaign with these residents beside the player, after the shelter's own.
/// A replay needs the same call, because the history does not hold them.
fn talkers(rules: CampaignRules, templates: &[&str]) -> (Session<'static>, Vec<u32>) {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: rules,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut mission = start.build(data, Some(maps)).unwrap();
    let at = mission.world.player();
    let mut free = Direction::ALL.into_iter().filter_map(|d| at.neighbor(d));
    let ids = templates
        .iter()
        .map(|template| {
            free.find_map(|at| mission.world.spawn_npc(template, at).ok())
                .expect("a free square beside the player")
        })
        .collect();
    (Session::new(mission), ids)
}

fn talk_with(template: &str) -> (Session<'static>, u32) {
    let (mut game, ids) = talkers(CampaignRules::default(), &[template]);
    open(&mut game, ids[0]);
    (game, ids[0])
}

fn open(game: &mut Session<'static>, id: u32) {
    game.open_panel("talk").unwrap();
    game.pick("talk", id.into(), '.').unwrap();
}

fn list(game: &Session, language: Language) -> ListPanel {
    current(game, language).unwrap()
}

fn texts(game: &Session) -> Vec<String> {
    let list = list(game, Language::En);
    list.rows.iter().map(|row| row.cells[0].clone()).collect()
}

/// The row of the reply whose text ends like this.
fn row(game: &Session, text: &str) -> u64 {
    let list = list(game, Language::En);
    let found = list.rows.iter().find(|row| row.cells[0].ends_with(text));
    found
        .unwrap_or_else(|| panic!("no {text:?} in {:#?}", list.rows))
        .id
}

fn say(game: &mut Session<'static>, text: &str) {
    let row = row(game, text);
    let danger = list(game, Language::En)
        .rows
        .iter()
        .any(|r| r.id == row && r.danger);
    game.pick("talk", row, if danger { 'y' } else { '.' })
        .unwrap();
}

fn news(game: &Session, language: Language) -> String {
    let report = game.report.as_ref();
    report.map_or(String::new(), |m| m.text(language).to_owned())
}

/// The replies stand in the order of the data, and each row is one reply of
/// the engine. The residents to talk with come first.
#[test]
fn replies_come_in_the_order_of_the_data() {
    let (mut game, ids) = talkers(CampaignRules::default(), &["refugee_beggar1"]);
    game.open_panel("talk").unwrap();
    assert_eq!(list(&game, Language::En).title, "Talk to whom?");
    assert_eq!(texts(&game).len(), 2);
    game.pick("talk", ids[0].into(), '.').unwrap();
    assert_eq!(
        texts(&game),
        [
            "What are you doing here?",
            "Hey, here, I might have some food for you.  Let me check.",
            "Get away from me.",
            "…",
        ]
    );
    let (game, id) = talk_with("evac_merchant");
    let view = game.mission.world.conversation(id).unwrap();
    let expected: Vec<_> = view.replies.iter().map(|r| r.text.clone()).collect();
    let shown = texts(&game);
    assert_eq!(shown.len(), expected.len());
    for (shown, expected) in shown.iter().zip(&expected) {
        assert!(shown.ends_with(expected.as_str()), "{shown} {expected}");
    }
    frames(&game);
}

/// PERSUADE and INTIMIDATE replies show the chance that the engine rolls with,
/// in both languages. A plain reply has no bracket.
#[test]
fn a_trial_shows_its_chance() {
    let (game, id) = talk_with("cyborg_rescued");
    let view = game.mission.world.conversation(id).unwrap();
    let chance = |i: usize| view.replies[i].trial.unwrap().1;
    let (ko, en) = (list(&game, Language::Ko), list(&game, Language::En));
    assert!(en.rows[0].cells[0].starts_with(&format!("[PERSUADE {}%] ", chance(0))));
    assert!(ko.rows[0].cells[0].starts_with(&format!("[설득 {}%] ", chance(0))));
    assert!(en.rows[1].cells[0].starts_with(&format!("[INTIMIDATE {}%] ", chance(1))));
    assert!(ko.rows[1].cells[0].starts_with(&format!("[위협 {}%] ", chance(1))));
    assert!(en.rows[2].cells[0].starts_with("Sorry"), "{:?}", en.rows[2]);
    let ids = |list: &ListPanel| list.rows.iter().map(|r| r.id).collect::<Vec<_>>();
    assert_eq!(ids(&ko), ids(&en));
}

/// The result of a trial is told with the chance from before the reply. A
/// failed trial is an action: it is recorded and replays to the same state.
#[test]
fn a_result_is_told_with_its_chance() {
    let (mut game, id) = talk_with("cyborg_rescued");
    let view = game.mission.world.conversation(id).unwrap();
    let (trial, chance) = view.replies[0].trial.unwrap();
    assert_eq!(trial, TalkTrial::Persuade);
    let before = game.mission.world.elapsed_moves();
    let first = list(&game, Language::En).rows[0].id;
    game.pick("talk", first, '.').unwrap();
    assert!(game.mission.world.elapsed_moves() > before);
    let said = news(&game, Language::En);
    let worked = format!("Persuasion worked ({chance}%)");
    let failed = format!("Persuasion failed ({chance}%)");
    assert!(said.contains(&worked) || said.contains(&failed), "{said}");
    assert!(game.commands().ends_with(":.}"), "{}", game.commands());
    let loaded = reload(&game);
    assert_same(&game, &loaded, "reload");
    let (mut copy, _) = talkers(CampaignRules::default(), &["cyborg_rescued"]);
    copy.replay(game.commands()).unwrap();
    assert!(copy.mission.world.conversation(id) == game.mission.world.conversation(id));
}

/// Enter does not say a reply that starts a fight: it needs Y. Esc and Enter
/// change nothing. After Y the resident is hostile and the map is back.
#[test]
fn a_dangerous_reply_needs_y() {
    let (mut game, id) = talk_with("cyborg_rescued");
    say(&mut game, "where it belongs.");
    let view = game.mission.world.conversation(id).unwrap();
    assert_eq!(
        view.topic, "TALK_CYBORG_BREAKDOWN",
        "seed 42 fails the threat"
    );
    let deadly = row(&game, "Not if I kill you first!");
    game.pick("talk", deadly, ' ').unwrap();
    let en = list(&game, Language::En);
    let shown = en.rows.iter().find(|r| r.id == deadly).unwrap();
    assert!(shown.danger && shown.selected);
    assert!(shown.detail.contains("may be attacked"));
    assert!(en.actions.iter().any(|a| a.key == Some('y')));
    assert!(en.actions.iter().all(|a| a.key != Some('.')));
    for frame in frames(&game) {
        assert!(frame.contains("! > Not if I kill you first!"), "{frame}");
    }
    let before = encode(&game);
    let mut table = Table::new(&game);
    let command = |action| Command::Choose {
        panel: "talk".into(),
        row: deadly,
        action,
    };
    table.refused(command('.'), &mut game, Refused::NotNow);
    assert!(encode(&game) == before);
    let locked = list(&game, Language::En).rows[0].clone();
    assert!(!locked.enabled);
    assert!(locked.detail.contains("Not in CRT yet."), "{locked:?}");
    table.done(command('y'), &mut game);
    assert!(game.mission.world.npc(id).unwrap().hostile);
    assert_eq!(game.mode, Mode::Move);
    assert!(news(&game, Language::En).contains("turns hostile"));
    assert!(news(&game, Language::Ko).contains("적대: "));
    assert!(game.commands().ends_with(":y}"), "{}", game.commands());
    assert_same(&game, &reload(&game), "after the fight starts");
}

/// A talk and its list survive a save: topic, rows, chosen row, filter and
/// how far the line was read. Time does not pass when the list is opened
/// again. The history replays to the same state.
#[test]
fn a_saved_talk_goes_on() {
    let (mut game, id) = talk_with("refugee_FatimaalJadir");
    say(&mut game, "I'm just passing through.");
    say(&mut game, "What's your story?");
    say(&mut game, "is there a story there?");
    assert_eq!(
        game.mission.world.conversation(id).unwrap().topic,
        "TALK_REFUGEE_Fatima_Welding"
    );
    game.key('/').unwrap();
    game.key('e').unwrap();
    game.key('\n').unwrap();
    game.key('>').unwrap();
    game.key('>').unwrap();
    game.key('j').unwrap();
    assert!(game.panel().unwrap().read > 0);
    assert_eq!(game.panel().unwrap().filter, "e");
    assert!(list(&game, Language::En).rows[1].selected);
    let loaded = reload(&game);
    assert_same(&game, &loaded, "open list");
    assert_eq!(game.panel(), loaded.panel());
    assert_eq!(list(&game, Language::Ko), list(&loaded, Language::Ko));

    let mut loaded = loaded;
    let time = game.mission.world.elapsed_moves();
    for game in [&mut game, &mut loaded] {
        game.key('\u{1b}').unwrap();
        game.open_panel("talk").unwrap();
    }
    assert_eq!(game.mission.world.elapsed_moves(), time);
    assert_eq!(texts(&game), texts(&loaded));
    let (mut a, mut b) = (reload(&game), reload(&game));
    let first = row(&a, &texts(&a)[0]);
    a.pick("talk", first, '.').unwrap();
    b.pick("talk", first, '.').unwrap();
    assert_same(&a, &b, "the next reply");

    a.open_panel("talk").ok();
    let (mut copy, _) = talkers(CampaignRules::default(), &["refugee_FatimaalJadir"]);
    copy.replay(a.commands()).unwrap();
    assert_eq!(
        copy.mission.world.conversation(id),
        a.mission.world.conversation(id)
    );
    assert_eq!(copy.commands(), a.commands());
}

/// X ends the talk from any row, also a locked one, and records row 0.
#[test]
fn x_ends_the_talk_from_any_row() {
    let (mut game, id) = talk_with("cyborg_rescued");
    say(&mut game, "where it belongs.");
    let locked = row(&game, "Run while you still can!");
    game.pick("talk", locked, ' ').unwrap();
    let before = encode(&game);
    assert!(game.pick("talk", locked, '.').is_err());
    assert!(encode(&game) == before);
    game.key('x').unwrap();
    assert!(game.mission.world.conversation(id).is_none());
    assert_eq!(game.mode, Mode::Move);
    assert!(
        game.commands().ends_with("{talk:0:x}"),
        "{}",
        game.commands()
    );
    assert_same(&game, &replayed_with(&game, "cyborg_rescued"), "replay");
}

fn replayed_with(game: &Session, template: &str) -> Session<'static> {
    let (mut copy, _) = talkers(CampaignRules::default(), &[template]);
    copy.replay(game.commands()).unwrap();
    copy
}

/// Everything that the list shows of the line and of the replies, read on to
/// the end on every page.
fn everything(game: &Session, language: Language, cols: u16, height: u16) -> String {
    let mut list = list(game, language);
    let mut seen = String::new();
    let pages = list.passage.as_ref().unwrap().pages.clone();
    for page in &pages {
        for (i, row) in list.rows.iter_mut().enumerate() {
            row.selected = i == page.start;
        }
        for read in 0..=list.passage.as_ref().unwrap().last {
            list.passage.as_mut().unwrap().read = read;
            let shown = rows(&list, cols, height);
            assert!(shown.len() <= usize::from(height), "{} lines", shown.len());
            for row in shown {
                let text = plain(&row.line);
                assert!(text.width() <= usize::from(cols), "{text:?}");
                seen.push_str(&text);
                seen.push('\n');
            }
        }
    }
    seen
}

/// A line of more than a thousand characters and all replies can be read on a
/// narrow screen: every word shows up somewhere, and nothing is cut.
#[test]
fn no_line_is_cut() {
    let (mut game, id) = talk_with("refugee_FatimaalJadir");
    say(&mut game, "I'm just passing through.");
    say(&mut game, "What's your story?");
    say(&mut game, "is there a story there?");
    let view = game.mission.world.conversation(id).unwrap();
    assert!(view.line.len() > 1000);
    for (cols, height) in [(56, 17), (80, 20)] {
        for language in [Language::Ko, Language::En] {
            let seen = everything(&game, language, cols, height);
            let words: std::collections::BTreeSet<_> = seen.split_whitespace().collect();
            let wanted = std::iter::once(&view.line).chain(view.replies.iter().map(|r| &r.text));
            for word in wanted.flat_map(|text| text.split_whitespace()) {
                assert!(words.contains(word), "{word:?} at {cols}x{height}");
            }
        }
    }
    frames(&game);
}

/// `]` and `[` go to the first reply of the next and the previous page, as
/// PageDown and PageUp do in BN. Left and Right do the same. This takes no
/// time and is not recorded.
#[test]
fn pages_reach_every_reply() {
    let (mut game, _) = talk_with("refugee_beggar4");
    say(&mut game, "Why do you ask?");
    say(&mut game, "What's wrong with you?");
    let life = texts(&game).remove(0);
    say(&mut game, &life);
    let before = game.commands().to_owned();
    let pages = list(&game, Language::En).passage.unwrap().pages;
    assert!(pages.len() > 1, "{pages:?}");
    let ids: Vec<_> = list(&game, Language::En)
        .rows
        .iter()
        .map(|r| r.id)
        .collect();
    let mut table = Table::new(&game);
    let chosen = |game: &Session| {
        list(game, Language::En)
            .rows
            .iter()
            .position(|r| r.selected)
    };
    for page in pages.iter().skip(1) {
        table.press(Input::Right, &mut game);
        assert_eq!(chosen(&game), Some(page.start));
    }
    table.press(Input::Right, &mut game);
    assert_eq!(chosen(&game), Some(pages.last().unwrap().start));
    for page in pages.iter().rev().skip(1) {
        table.press(Input::Left, &mut game);
        assert_eq!(chosen(&game), Some(page.start));
    }
    for page in pages.iter().skip(1) {
        table.press(Input::PageDown, &mut game);
        assert_eq!(chosen(&game), Some(page.start));
    }
    table.press(Input::PageDown, &mut game);
    assert_eq!(chosen(&game), Some(pages.last().unwrap().start));
    for page in pages.iter().rev().skip(1) {
        table.press(Input::PageUp, &mut game);
        assert_eq!(chosen(&game), Some(page.start));
    }
    assert_eq!(pages.iter().map(|p| p.len()).sum::<usize>(), ids.len());
    assert_eq!(game.commands(), before);
    for frame in frames(&game) {
        assert!(frame.contains("1/"), "{frame}");
    }
}

/// A late second command for a reply that leads back to its own topic is
/// refused: each visit of a topic has its own row ids.
#[test]
fn a_late_second_reply_is_gone() {
    let (mut game, _) = talk_with("refugee_beggar4");
    say(&mut game, "Why do you ask?");
    say(&mut game, "What's wrong with you?");
    let again = "You seem awfully happy considering the situation.";
    say(&mut game, again);
    let old = row(&game, again);
    let topic = list(&game, Language::En).passage.unwrap().paragraphs;
    game.pick("talk", old, '.').unwrap();
    assert_eq!(
        list(&game, Language::En).passage.unwrap().paragraphs.len(),
        topic.len()
    );
    assert_ne!(row(&game, again), old);
    let before = encode(&game);
    let mut table = Table::new(&game);
    let command = Command::Choose {
        panel: "talk".into(),
        row: old,
        action: '.',
    };
    table.refused(command, &mut game, Refused::Gone);
    assert!(encode(&game) == before);
    assert_eq!(row(&game, again), row(&reload(&game), again));
}

/// A reply that agrees to trade closes the list and opens the trade screen of
/// the same resident.
#[test]
fn trade_opens_after_the_reply() {
    let (mut game, id) = talk_with("evac_merchant");
    say(&mut game, "Let's trade then.");
    assert_eq!(game.mode, Mode::Community);
    assert_eq!(game.community.input, crate::controls::CommunityInput::Buy);
    let selected = game.community.selected(&game.mission.world).unwrap();
    assert_eq!(selected.id, id);
    let loaded = reload(&game);
    assert_same(&game, &loaded, "trade screen");
    assert_eq!(loaded.community, game.community);
}

/// A talk with another resident ends the first one. The dot on the page of a
/// resident starts the talk and records only the choice in the list.
#[test]
fn the_dot_on_the_talk_page_starts_a_talk() {
    let (mut game, ids) = talkers(CampaignRules::default(), &["evac_merchant"]);
    let at = crate::controls::CommunityMenu::neighbors(&game.mission.world)
        .position(|n| n.id == ids[0])
        .unwrap();
    game.key('"').unwrap();
    for _ in 0..at {
        game.key(']').unwrap();
    }
    for frame in frames(&game) {
        assert!(
            frame.contains(". Talk") || frame.contains(". 대화하기"),
            "{frame}"
        );
    }
    game.key('.').unwrap();
    assert_eq!(game.panel().unwrap().id, "talk");
    assert_eq!(game.commands(), format!("{{talk:{}:.}}", ids[0]));
    assert!(game.mission.world.conversation(ids[0]).is_some());
}

/// A campaign of an earlier release has no list, no prompt and no talk key,
/// and refuses the record of one.
#[test]
fn an_earlier_campaign_has_no_talk_list() {
    for release in ["0.208.0", "0.209.0"] {
        let wave = Wave::of_release(release).unwrap();
        let (mut game, ids) = talkers(CampaignRules::Wave(wave), &["evac_merchant"]);
        assert!(game.lists().all(|def| def.id != "talk"), "{release}");
        assert!(game.open_panel("talk").is_err());
        let record = format!("{{talk:{}:.}}", ids[0]);
        assert!(game.replay(&record).is_err(), "{release}");
        game.key('"').unwrap();
        for frame in frames(&game) {
            assert!(
                !frame.contains(". 대화하기") && !frame.contains(". Talk"),
                "{frame}"
            );
        }
        assert!(game.key('.').is_err(), "{release}");
        assert!(game.commands().is_empty());
        assert_same(&game, &reload(&game), release);
    }
}

/// An ally with a lesson that one session did not finish, such as after a
/// reply that pays a finished second mission with a lesson. CRT resumes a
/// lesson from the first mission only, so the screen after the talk has to
/// choose that one, or its save could not be loaded.
#[test]
fn a_lesson_after_a_talk_resumes_the_unfinished_one() {
    let (mut game, ids) = talkers(CampaignRules::default(), &["refugee_UyenTran"]);
    let id = ids[0];
    let world = &mut game.mission.world;
    world.interact_npc(id, NpcAction::Follow).unwrap();
    world.interact_npc(id, NpcAction::Guard).unwrap();
    let skill = world.teachable_skills(id).unwrap()[0].id.to_string();
    world
        .interact_npc(id, NpcAction::PrivateLesson { skill })
        .unwrap();
    assert!(world.pending_lesson(id).is_some());

    game.show_after(After::Lessons { id, quest: Some(1) });
    assert_eq!(game.community.input, CommunityInput::Train);
    assert_eq!(game.community.quest_index, 0);
    let loaded = reload(&game);
    assert_same(&game, &loaded, "lesson screen");
}

/// A long line and a filter that finds no reply still fit the smallest
/// screen, while the filter is typed and after Enter.
#[test]
fn a_filter_without_a_find_fits() {
    let (mut game, _) = story();
    game.key('/').unwrap();
    for c in "zzzz".chars() {
        game.key(c).unwrap();
    }
    for frame in frames(&game) {
        assert!(frame.contains("Nothing found.") || frame.contains("아무것도 찾지 못했습니다."));
    }
    game.key('\n').unwrap();
    frames(&game);
}

/// A report that is wider than its line stands above the list and takes
/// lines from it. Reading on and turning pages must still reach every word of
/// the line and of the replies on a 56x21 screen.
#[test]
fn a_long_report_hides_no_text() {
    let (mut game, id) = story();
    let report = "A very long piece of news about what happened. ".repeat(3);
    game.tell(Message::new(Tone::Plain, &report, &report));
    let view = game.mission.world.conversation(id).unwrap();
    let screen = View {
        language: Language::En,
        color: false,
    };
    let mut seen = std::collections::BTreeSet::new();
    let pages = list(&game, Language::En).passage.unwrap().pages;
    for _ in &pages {
        while game.panel().unwrap().read > 0 {
            game.key('<').unwrap();
        }
        for _ in 0..=list(&game, Language::En).passage.unwrap().last {
            let frame = screen.frame(&game, 56, 21);
            assert!(frame.lines().count() <= 21, "{frame}");
            seen.extend(frame.split_whitespace().map(str::to_owned));
            game.key('>').unwrap();
        }
        game.key(']').unwrap();
    }
    let wanted = std::iter::once(&view.line).chain(view.replies.iter().map(|r| &r.text));
    for word in wanted.flat_map(|text| text.split_whitespace()) {
        assert!(seen.contains(word), "{word:?}");
    }
}

/// A LIE reply shows its chance, and a reply that only leaves the player
/// helpless asks for Y too. The engine offers no such replies to choose yet,
/// so the rows are made from replies written by hand.
#[test]
fn a_lie_and_a_helpless_reply_have_their_rows() {
    let (game, _) = talk_with("cyborg_rescued");
    let world = &game.mission.world;
    let reply = TalkReply {
        text: "Trust me.".into(),
        speech: "Trust me.".into(),
        trial: Some((TalkTrial::Lie, 10)),
        locked: None,
        hostile: false,
        helpless: true,
    };
    for (language, text, detail) in [
        (Language::En, "[LIE 10%] Trust me.", "You will be helpless."),
        (Language::Ko, "[거짓말 10%] Trust me.", "무방비가 됩니다."),
    ] {
        let row = topics::reply_row(world, language, &reply, 1);
        assert_eq!(row.cells, [text]);
        assert!(row.danger && row.enabled);
        assert!(row.detail.starts_with(detail), "{}", row.detail);
    }
}

/// BN chooses the first reply of every new topic, so Enter says it.
#[test]
fn a_new_topic_has_its_first_reply_chosen() {
    let (mut game, _) = talk_with("refugee_FatimaalJadir");
    for _ in 0..2 {
        let first = list(&game, Language::En).rows[0].clone();
        assert!(first.selected);
        let before = game.commands().len();
        game.key('.').unwrap();
        assert!(game.commands().len() > before);
    }
}

/// A save cannot say that the player read on in a list without a text.
#[test]
fn an_edited_read_position_is_refused() {
    let (mut game, _) = talkers(CampaignRules::default(), &["evac_merchant"]);
    game.open_panel("talk").unwrap();
    let (data, maps) = checkout();
    let load = |read: u64| {
        let mut file: Value = serde_json::from_slice(&encode(&game)).unwrap();
        file["game"]["panel"]["read"] = json!(read);
        let bytes = checkpoint::signed(file).unwrap();
        checkpoint::decode_with_maps(&bytes, data, maps)
    };
    assert!(load(0).is_ok());
    assert!(load(5).is_err());
}

/// Fatima, at her long story about welding.
fn story() -> (Session<'static>, u32) {
    let (mut game, id) = talk_with("refugee_FatimaalJadir");
    say(&mut game, "I'm just passing through.");
    say(&mut game, "What's your story?");
    say(&mut game, "is there a story there?");
    (game, id)
}

/// The mercenary of the Hub offers the gold job in the middle of the talk (BN
/// `add_mission`), which is no job of its own chain. A save and a load keep
/// it, and it is reported in a later talk for the coins.
#[test]
fn a_reply_that_gives_a_mission_starts_and_ends_it() {
    let (mut game, id) = talk_with("robofac_merc_1");
    for text in [
        "Who are you?",
        "I guess that makes two of us.",
        "Alright.",
        "Anything on your mind?",
        "I guess I could help with that…",
    ] {
        say(&mut game, text);
    }
    let mut game = reload(&game);
    say(&mut game, "We have a deal then.");
    let job = |game: &Session| {
        let npc = game.mission.world.npc(id).unwrap();
        let job = npc.quest.clone().unwrap();
        (job.id, job.status)
    };
    let gold = "MISSION_ROBOFAC_MERC_1_GOLD".to_owned();
    assert_eq!(job(&game), (gold.clone(), QuestStatus::Active));
    let mut game = reload(&game);
    assert_eq!(job(&game), (gold.clone(), QuestStatus::Active));

    let kind = checkout().0.item_kind("gold_small").unwrap();
    let world = &mut game.mission.world;
    let at = world.player();
    let beside = Direction::ALL.into_iter().filter_map(|d| at.neighbor(d));
    let mut beside = beside.filter(|&p| world.npc_at(p).is_none());
    let pos = beside
        .find(|&p| world.clone().place_item(p, kind, 200).is_ok())
        .unwrap();
    world.place_item(pos, kind, 200).unwrap();
    let stack = world.instances().find(|i| i.kind == kind).unwrap().id;
    world.apply(Action::Pickup(stack));
    open(&mut game, id);
    say(&mut game, "Yup!  Here it is!");
    say(&mut game, "Glad to help.");
    assert_eq!(job(&game), (gold.clone(), QuestStatus::Completed));
    let coin = checkout().0.item_kind("RobofacCoin").unwrap();
    let coins = |game: &Session| {
        let held = game.mission.world.instances();
        held.filter(|i| i.kind == coin)
            .map(|i| u32::from(i.count))
            .sum::<u32>()
    };
    assert_eq!(coins(&game), 8, "the reward of the data");
}

fn hangul(text: &str) -> bool {
    text.chars().any(|c| ('가'..='힣').contains(&c))
}

/// Walk through talks with the first reply of each topic. A web game without
/// translation files must show every line and reply in Korean, with the words
/// of all tags in place. The save, the English screen and the ids of the
/// replies must not know about it, and a loaded game must show the same Korean.
#[test]
fn a_whole_talk_is_korean_without_translation_files() {
    let ko = Tongue::bundled_korean();
    for template in [
        "evac_broker",
        "evac_merchant",
        "isherwood_jack",
        "NPC_scrap_trader",
        "ranch_scavenger_1",
        "refugee_FatimaalJadir",
        "robofac_merc_1",
        "survivor_cop",
    ] {
        let (mut game, id) = talk_with(template);
        for _ in 0..8 {
            if game.mission.world.talking_to() != Some(id) {
                break;
            }
            let view = game.mission.world.conversation(id).unwrap();
            assert!(!hangul(&view.line), "{template}: the rules stay English");
            let (korean, english) = (list(&game, ko), list(&game, Language::En));
            let ids = |list: &ListPanel| list.rows.iter().map(|r| r.id).collect::<Vec<_>>();
            assert_eq!(ids(&korean), ids(&english));
            let passage = korean.passage.as_ref().unwrap();
            let rows = korean.rows.iter().map(|row| &row.cells[0]);
            for text in passage.paragraphs.iter().chain(rows) {
                let mute = !text.chars().any(char::is_alphabetic);
                assert!(hangul(text) || mute, "{template}: {text}");
                let open = ["<", "%s", "????"].iter().any(|mark| text.contains(mark));
                assert!(!open, "{template}: {text}");
            }
            let loaded = list(&reload(&game), ko);
            assert_eq!(loaded.passage.unwrap().paragraphs, passage.paragraphs);
            assert_eq!(loaded.rows, korean.rows);
            assert!(!hangul(&String::from_utf8_lossy(&encode(&game))));
            let Some(row) = korean.rows.iter().find(|row| row.enabled && !row.danger) else {
                break;
            };
            game.pick("talk", row.id, '.').unwrap();
        }
    }
}

/// Bright Nights has two Korean versions of the broker's story, one for each
/// gender. The table must keep both, and the gender of the speaker chooses.
#[test]
fn the_gender_of_the_speaker_chooses_the_korean_line() {
    let data = &checkout().0;
    let catalog = data.community_catalog().unwrap();
    let texts = catalog.speech_texts();
    let story = texts
        .iter()
        .find(|t| t.starts_with("I oversee the food stocks"));
    let mut speech = Speech::from(*story.unwrap());
    let man = Tongue::bundled_korean().speech_with(data, &str::to_owned, &speech);
    speech.woman = true;
    let woman = Tongue::bundled_korean().speech_with(data, &str::to_owned, &speech);
    assert!(hangul(&man) && hangul(&woman));
    assert_ne!(man, woman);
    assert_eq!(
        speech.text(),
        Language::En.speech_with(data, &str::to_owned, &speech)
    );
}

/// Merchant restock dialogue substitutes `<interval>` with the live
/// `restock_in()` duration matching the Buy screen readout, preserves the
/// `<interval>` template key for `dialogue_ko.tsv`, and falls back to
/// `"a long while"` when an NPC has no restock timer.
/// Why: GH-584 reported `talk.rs` hardcoded `"a long while"` even when
/// `restock_in()` was active.
/// How: talk to `evac_merchant`, ask about new stock before and after
/// advancing time by one hour (`2d 23h` -> `2d 22h`) in both EN and
/// `Tongue::bundled_korean()`.
#[test]
fn merchant_restock_dialogue_substitutes_live_interval() {
    let ask_stock = |game: &mut Session<'static>, id: u32| {
        let english = list(game, Language::En);
        let row = english
            .rows
            .iter()
            .find(|r| r.cells[0] == "When will you have new stuff in stock?")
            .expect("restock reply missing")
            .id;
        game.pick("talk", row, '.').unwrap();
        let view = game.mission.world.conversation(id).unwrap();
        let ko = list(game, Tongue::bundled_korean())
            .passage
            .unwrap()
            .paragraphs
            .join("\n");
        let en = list(game, Language::En)
            .passage
            .unwrap()
            .paragraphs
            .join("\n");
        (view.line, en, ko)
    };
    let return_to_greeting = |game: &mut Session<'static>| {
        let english = list(game, Language::En);
        let row = english
            .rows
            .iter()
            .find(|r| r.cells[0] == "Actually, I wanted to ask…")
            .expect("return reply missing")
            .id;
        game.pick("talk", row, '.').unwrap();
    };

    let (mut game, id) = talk_with("evac_merchant");
    assert_eq!(game.mission.world.restock_in(id), Some(25_919_900));
    for (advance, expected) in [(0, "2d 23h"), (360_000, "2d 22h")] {
        if advance > 0 {
            game.mission.world.advance_time(advance).unwrap();
        }
        let (raw_en, en, ko) = ask_stock(&mut game, id);
        assert!(raw_en.contains(expected), "{expected}: {raw_en}");
        assert!(!raw_en.contains("a long while"), "{raw_en}");
        assert!(en.contains(expected), "{expected}: {en}");
        assert!(ko.contains(expected), "{expected}: {ko}");
        assert!(hangul(&ko), "{ko}");
        assert!(!ko.contains("<interval>"), "{ko}");
        assert!(!ko.contains("오랜 시간"), "{ko}");
        return_to_greeting(&mut game);
    }
}
