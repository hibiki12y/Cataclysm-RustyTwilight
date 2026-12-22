//! The talk topics of BN: which records are read, which replies are on offer,
//! what they do and what a save in the middle of a conversation keeps.
use crt_core::{
    character::CharacterProfile,
    community::{
        CommunityCatalog, Duty, NpcAction, NpcReport, QuestStatus, TalkLock, TalkMenu, TalkTrial,
        TalkView,
    },
    Action, Calendar, Catalog, Direction, MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const ID: u32 = 1;

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| Catalog::load(&root()).unwrap())
}

fn residents() -> &'static CommunityCatalog {
    static DATA: OnceLock<CommunityCatalog> = OnceLock::new();
    DATA.get_or_init(|| CommunityCatalog::load(&root()).unwrap())
}

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

/// How a game is set up. Two worlds of the same setup can exchange a save.
#[derive(Clone, Copy)]
struct Setup<'a> {
    rules: &'a CommunityCatalog,
    npc: &'a str,
    wave: Option<Wave>,
    speech: u8,
}

impl Setup<'_> {
    fn new<'a>(rules: &'a CommunityCatalog, npc: &'a str) -> Setup<'a> {
        Setup {
            rules,
            npc,
            wave: Some(Wave::CURRENT),
            speech: 0,
        }
    }

    fn yard(&self) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(
            json!({"rows":["..........",".........."],"fill_ter":"t_floor"}),
        )
        .unwrap();
        World::new(spec.build(data()).unwrap(), p(0)).unwrap()
    }

    /// A campaign's rules for missions, with the resident beside the player.
    fn start(&self) -> World<'static> {
        let mut w = self.yard();
        if let Some(wave) = self.wave {
            w.enable_wave(wave).unwrap();
        }
        let mut profile = CharacterProfile::valley(Survivor::new(data()), 0);
        profile.skills.insert("speech".into(), self.speech);
        w.set_survivor(profile.survivor(data())).unwrap();
        w.enable_training(&profile).unwrap();
        w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
        w.enable_community(self.rules).unwrap();
        assert_eq!(w.spawn_npc(self.npc, p(1)).unwrap(), ID);
        w.enable_mission_events(None).unwrap();
        w.enable_mission_rewards().unwrap();
        w.enable_mission_payments(5).unwrap();
        w.enable_mission_standing(5).unwrap();
        w.enable_teacher_skills(5).unwrap();
        w.enable_mission_training().unwrap();
        w.enable_private_training().unwrap();
        w
    }

    fn load(&self, state: &Value) -> anyhow::Result<World<'static>> {
        let mut w = self.start();
        w.restore_snapshot(&serde_json::from_value(state.clone())?, |_| Ok(self.yard()))?;
        Ok(w)
    }

    /// Save, load and check that nothing was lost.
    fn resume(&self, w: &World<'_>) -> World<'static> {
        let state = state(w);
        let loaded = self.load(&state).unwrap();
        assert_eq!(state, self::state(&loaded));
        loaded
    }
}

fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// One resident with the given talk topics, beside a follower's faction.
fn camp(topics: Value) -> CommunityCatalog {
    let mut rows = vec![
        json!({"type":"skill","id":"speech","name":"Speech"}),
        json!({"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1,"power":5}),
        json!({"type":"npc_class","id":"helper","name":"helper","job_description":"I help."}),
        json!({"type":"npc","id":"guide","name_suffix":"Guide","class":"helper","faction":"camp",
               "gender":"female","mission_offered":"job","chat":"TALK_GUIDE"}),
        json!({"type":"mission_definition","id":"job","name":"Rocks","value":14400,
               "difficulty":2,"goal":"MGOAL_FIND_ITEM","item":"rock","dialogue":{
                   "describe":"I need help.","offer":"Bring me a rock.","accepted":"Thanks.",
                   "rejected":"Pity.","advice":"Look around.","inquire":"Any luck?",
                   "success":"A fine rock.","success_lie":"No rock.","failure":"Oh."}}),
    ];
    rows.extend(topics.as_array().unwrap().iter().cloned());
    CommunityCatalog::from_json(&Value::Array(rows).to_string()).unwrap()
}

fn topic(responses: Value) -> Value {
    json!({"type":"talk_topic","id":"TALK_GUIDE","dynamic_line":"Hello.","responses":responses})
}

fn talk(w: &World<'_>) -> TalkView {
    w.conversation(ID).expect("an open conversation")
}

fn open(w: &mut World<'_>) -> TalkView {
    w.interact_npc(ID, NpcAction::Open).unwrap();
    talk(w)
}

fn find(w: &World<'_>, text: &str) -> usize {
    let view = talk(w);
    let place = view.replies.iter().position(|r| r.text == text);
    place.unwrap_or_else(|| panic!("no {text:?} in {view:#?}"))
}

fn try_say(w: &mut World<'_>, text: &str) -> anyhow::Result<NpcReport> {
    let index = find(w, text);
    w.interact_npc(ID, NpcAction::Reply(index))
}

fn say(w: &mut World<'_>, text: &str) -> NpcReport {
    try_say(w, text).unwrap()
}

fn lock(w: &World<'_>, text: &str) -> Option<TalkLock> {
    talk(w).replies[find(w, text)].locked.clone()
}

fn texts(w: &World<'_>) -> Vec<String> {
    talk(w).replies.into_iter().map(|r| r.text).collect()
}

/// An item appears while the player steps aside, still within earshot.
fn give(w: &mut World<'_>, item: &str) -> u64 {
    assert_eq!(w.apply(Action::Step(Direction::South)), Outcome::Moved);
    let id = w.place_single_by_id(p(0), item).unwrap();
    w.apply(Action::Step(Direction::North));
    // Without a limit of the inventory, stepping on it picks it up.
    assert_eq!(w.instance(id).unwrap().position, None, "{item}");
    id
}

/// Every talk topic record of the checkout is read. The conditions and
/// effects that CRT cannot carry out are listed here by their BN names, so a
/// new one in the data or a finished one in the code has to change the list.
#[test]
fn reads_every_topic_and_pins_what_is_missing() {
    fn count(dir: &Path) -> usize {
        let entries = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path());
        entries
            .map(|path| {
                if path.is_dir() {
                    return count(&path);
                }
                if !path.extension().is_some_and(|e| e == "json") {
                    return 0;
                }
                let rows: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
                let rows = rows.as_array().cloned().unwrap_or_else(|| vec![rows]);
                rows.iter().filter(|r| r["type"] == "talk_topic").count()
            })
            .sum()
    }
    assert_eq!(count(&root()), 1065);
    let catalog = residents();
    assert_eq!(catalog.topic_count(), 1035);
    let (conditions, effects) = catalog.unsupported_talk();
    let conditions: Vec<_> = conditions.into_iter().collect();
    let effects: Vec<_> = effects.into_iter().collect();
    assert_eq!(conditions, UNKNOWN_CONDITIONS);
    assert_eq!(effects, UNKNOWN_EFFECTS);
}

const UNKNOWN_CONDITIONS: &[&str] = &[
    "at_safe_space",
    "npc_aim_rule",
    "npc_cbm_recharge_rule",
    "npc_cbm_reserve_rule",
    "npc_engagement_rule",
    "npc_override",
    "npc_rule",
    "u_has_stolen_item",
    "u_male",
];

const UNKNOWN_EFFECTS: &[&str] = &[
    "add_mission",
    "assign_mission",
    "barber_beard",
    "barber_hair",
    "bionic_install",
    "bionic_remove",
    "buy_100_logs",
    "buy_10_logs",
    "buy_haircut",
    "buy_shave",
    "copy_npc_rules",
    "dismount",
    "do_butcher",
    "do_chop_plank",
    "do_chop_trees",
    "do_construction",
    "do_craft",
    "do_dissect",
    "do_farming",
    "do_fishing",
    "do_mining",
    "do_read",
    "do_vehicle_deconstruct",
    "do_vehicle_repair",
    "drop_stolen_item",
    "drop_weapon",
    "find_mount",
    "finish_mission",
    "flee",
    "give_aid",
    "give_all_aid",
    "go_to_sleep",
    "goto_location",
    "lead_to_safety",
    "leave",
    "mapgen_update",
    "morale_chat_activity",
    "npc_change_faction",
    "npc_gets_item",
    "npc_gets_item_to_use",
    "player_leaving",
    "player_weapon_away",
    "player_weapon_drop",
    "remove_stolen_status",
    "reveal_stats",
    "set_npc_aim_rule",
    "set_npc_cbm_recharge_rule",
    "set_npc_cbm_reserve_rule",
    "set_npc_engagement_rule",
    "set_npc_pickup",
    "sort_loot",
    "start_mugging",
    "start_training",
    "toggle_npc_rule",
];

/// A reply that needs something unknown to CRT stays on the list with the
/// name of the missing part. Choosing it changes nothing, also when only the
/// failed trial or the first deed of the next topic is unknown.
#[test]
fn unknown_parts_lock_a_reply_and_say_why() {
    let rules = camp(json!([
        topic(json!([
            {"text":"Condition","topic":"TALK_DONE","condition":"u_dreams"},
            {"text":"Hidden","topic":"TALK_DONE","condition":{"and":["u_dreams","is_by_radio"]}},
            {"text":"Known","topic":"TALK_DONE","condition":{"or":["u_dreams",{"not":"is_by_radio"}]}},
            {"text":"Effect","topic":"TALK_DONE","effect":["hostile","start_dance"]},
            {"text":"Keyed","topic":"TALK_DONE","effect":{"u_paint":"red"}},
            {"text":"Trial","trial":{"type":"PERSUADE","difficulty":50},
             "success":{"topic":"TALK_NONE"},"failure":{"topic":"TALK_DONE","effect":"flee"}},
            {"text":"Next","topic":"TALK_STAGE"},
            {"text":"Nowhere","topic":"TALK_LOST"},
            {"text":"Bye.","topic":"TALK_DONE"}
        ])),
        {"type":"talk_topic","id":"TALK_STAGE","dynamic_line":"La.",
         "speaker_effect":{"effect":"sing_song"},"responses":[{"text":"Oh.","topic":"TALK_NONE"}]}
    ]));
    let mut w = Setup::new(&rules, "guide").start();
    let view = open(&mut w);
    assert_eq!(view.line, "Hello.");
    let before = state(&w);
    for (text, name) in [
        ("Condition", "u_dreams"),
        ("Effect", "start_dance"),
        ("Keyed", "u_paint"),
        ("Trial", "flee"),
        ("Next", "sing_song"),
        ("Nowhere", "TALK_LOST"),
    ] {
        assert_eq!(
            lock(&w, text),
            Some(TalkLock::Unsupported(name.into())),
            "{text}"
        );
        let error = try_say(&mut w, text).unwrap_err().to_string();
        assert!(error.contains(name), "{error}");
        assert_eq!(state(&w), before, "{text}");
    }
    assert!(!texts(&w).contains(&"Hidden".to_owned()));
    assert_eq!(lock(&w, "Known"), None);
    assert!(w.interact_npc(ID, NpcAction::Reply(99)).is_err());
    let report = say(&mut w, "Bye.");
    assert_eq!((report.elapsed, report.talk.unwrap().ended), (0, true));
    assert_eq!(w.conversation(ID), None);
}

/// Each condition is asked with the wrong state, then the state changes and
/// the same topic offers the reply: skill, item, clothing, variable, day,
/// mission and the resident themselves.
#[test]
fn conditions_follow_the_state_of_the_game() {
    let rules = camp(json!([topic(json!([
        {"text":"skill","topic":"TALK_NONE","condition":{"u_has_skill":{"skill":"speech","level":2}}},
        {"text":"item","topic":"TALK_NONE","condition":{"u_has_item":"rock"}},
        {"text":"three","topic":"TALK_NONE","condition":{"u_has_items":{"item":"rock","count":3}}},
        {"text":"set","topic":"TALK_GUIDE","effect":{"u_add_var":"seen","type":"a","context":"b","value":"yes"},
         "condition":{"not":{"u_has_var":"seen","type":"a","context":"b","value":"yes"}}},
        {"text":"count","topic":"TALK_GUIDE","effect":{"npc_adjust_var":"n","type":"a","context":"b","adjustment":2}},
        {"text":"twice","topic":"TALK_NONE",
         "condition":{"npc_compare_var":"n","type":"a","context":"b","op":">=","value":4}},
        {"text":"free","topic":"TALK_NONE","condition":"has_no_assigned_mission"},
        {"text":"hired","topic":"TALK_NONE","condition":{"u_has_mission":"job"}},
        {"text":"woman","topic":"TALK_NONE","condition":"npc_female"},
        {"text":"clever","topic":"TALK_NONE","condition":{"u_has_intelligence":9}},
        {"text":"noon","topic":"TALK_NONE","condition":{"and":["is_day",{"is_season":"spring"}]}},
        {"text":"late","topic":"TALK_NONE","condition":{"days_since_cataclysm":90}},
        {"text":"stay","topic":"TALK_GUIDE"}
    ])), {"type":"talk_topic","id":"TALK_MISSION_INQUIRE",
          "responses":[{"text":"back","topic":"TALK_NONE"}]}]));
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    open(&mut w);
    assert_eq!(texts(&w), ["set", "count", "free", "woman", "noon", "stay"]);
    give(&mut w, "rock");
    say(&mut w, "set");
    say(&mut w, "count");
    say(&mut w, "count");
    let list = ["item", "count", "twice", "free", "woman", "noon", "stay"];
    assert_eq!(texts(&w), list);
    assert_eq!(texts(&setup.resume(&w)), list);
    give(&mut w, "rock");
    give(&mut w, "rock");
    say(&mut w, "stay");
    assert!(texts(&w).contains(&"three".to_owned()));
    w.interact_npc(ID, NpcAction::Accept).unwrap();
    // The mission asks first now, and going back leads to the old topic.
    assert_eq!(open(&mut w).topic, "TALK_MISSION_INQUIRE");
    say(&mut w, "back");
    let list = texts(&w);
    assert!(list.contains(&"hired".to_owned()) && !list.contains(&"free".to_owned()));
    let hired = Setup { speech: 2, ..setup };
    let mut w = hired.start();
    open(&mut w);
    assert!(texts(&w).contains(&"skill".to_owned()));
}

/// Records with one id share a topic. A matched switch hides the later ones,
/// a default does not count as a match, and identical locked replies merge.
#[test]
fn records_merge_and_a_switch_offers_one_reply() {
    let rules = camp(json!([
        topic(json!([
            {"text":"default","topic":"TALK_NONE","switch":true,"default":true},
            {"text":"first","topic":"TALK_NONE","switch":true},
            {"text":"second","topic":"TALK_NONE","switch":true}
        ])),
        {"type":"talk_topic","id":["TALK_OTHER","TALK_GUIDE"],"dynamic_line":{"npc_male":"He.","no":"She."},
         "responses":[
            {"text":"Paint","topic":"TALK_NONE","effect":"paint"},
            {"text":"Paint","topic":"TALK_DONE","effect":"paint"},
            {"truefalsetext":{"condition":"npc_female","true":"madam","false":"sir"},"topic":"TALK_NONE"}
         ]}
    ]));
    let mut w = Setup::new(&rules, "guide").start();
    assert_eq!(open(&mut w).line, "She.");
    assert_eq!(texts(&w), ["default", "first", "Paint", "madam"]);
}

/// A trial shows its chance, takes a turn, teaches speech and follows its own
/// branch. The same save always gives the same result.
#[test]
fn trials_show_a_chance_and_replay_the_same_result() {
    let rules = camp(json!([topic(json!([
        {"text":"sure","trial":{"type":"PERSUADE","difficulty":200},
         "success":{"topic":"TALK_GUIDE","opinion":{"trust":5}},"failure":{"topic":"TALK_DONE"}},
        {"text":"hopeless","trial":{"type":"LIE","difficulty":-300},
         "success":{"topic":"TALK_DONE"},"failure":{"topic":"TALK_GUIDE","opinion":{"trust":-9}}},
        {"text":"maybe","trial":{"type":"PERSUADE","difficulty":30,"mod":[["TRUST",3]]},
         "success":{"topic":"TALK_GUIDE"},"failure":{"topic":"TALK_GUIDE","opinion":{"anger":1}}}
    ]))]));
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    open(&mut w);
    let trial = |w: &World<'_>, text: &str| talk(w).replies[find(w, text)].trial.unwrap();
    assert_eq!(trial(&w, "sure"), (TalkTrial::Persuade, 100));
    assert_eq!(trial(&w, "hopeless"), (TalkTrial::Lie, 0));
    let before = trial(&w, "maybe").1;
    let report = say(&mut w, "sure");
    assert_eq!(report.elapsed, 100);
    assert_eq!(report.talk.unwrap().success, Some(true));
    // Two for each point in persuasion, and three from the topic itself.
    assert_eq!(trial(&w, "maybe").1, before + 25);
    let report = say(&mut w, "hopeless");
    assert_eq!(report.talk.unwrap().success, Some(false));
    assert_eq!(trial(&w, "maybe").1, before - 20);
    let mut other = setup.resume(&w);
    for _ in 0..12 {
        let results = [&mut w, &mut other].map(|w| say(w, "maybe").talk.unwrap().success);
        assert_eq!(results[0], results[1]);
    }
    assert_eq!(state(&w), state(&other));
}

/// Buying uses the credit from an earlier sale. Missing money or goods lock
/// the reply with the amount, and the paid price survives the strict replay
/// of the trade history.
#[test]
fn trade_effects_need_credit_and_goods() {
    let rules = camp(json!([topic(json!([
        {"text":"buy","topic":"TALK_GUIDE","effect":{"u_buy_item":"jerky","count":2,"cost":300}},
        {"text":"sell","topic":"TALK_GUIDE","effect":{"u_sell_item":"rock","count":2,"cost":500}},
        {"text":"burn","topic":"TALK_GUIDE","effect":{"u_consume_item":"rock","count":1}},
        {"text":"gift","topic":"TALK_GUIDE","effect":"give_equipment"},
        {"text":"trade","topic":"TALK_DONE","effect":"start_trade"}
    ]))]));
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    open(&mut w);
    assert_eq!(lock(&w, "buy"), Some(TalkLock::Credit(300)));
    let rocks = |count| TalkLock::Items {
        item: "rock".into(),
        count,
    };
    assert_eq!(lock(&w, "sell"), Some(rocks(2)));
    assert_eq!(rocks(2).to_string(), "needs 2 rock");
    for _ in 0..3 {
        give(&mut w, "rock");
    }
    assert_eq!(say(&mut w, "sell").credit, 500);
    say(&mut w, "burn");
    assert_eq!(lock(&w, "burn"), Some(rocks(1)));
    let report = say(&mut w, "buy");
    assert_eq!((report.credit, report.received.len()), (200, 2));
    assert_eq!(lock(&w, "buy"), Some(TalkLock::Credit(100)));
    let mut w = setup.resume(&w);
    // A present is paid with the credit first. The rest is a debt that the
    // next sale settles.
    let report = say(&mut w, "gift");
    assert_eq!((report.credit, report.received.len()), (0, 1));
    let owed = state(&w)["community"]["npcs"][0]["features"]["talk"]["owed"].clone();
    assert!(owed.as_u64().unwrap() > 0, "{owed}");
    let mut w = setup.resume(&w);
    let report = say(&mut w, "trade");
    assert_eq!(report.talk.unwrap().menu, Some(TalkMenu::Trade));
    let rock = give(&mut w, "light_disposable_cell");
    let price = w.npc_sell_price(ID, rock).unwrap();
    let report = w.interact_npc(ID, NpcAction::Sell(rock)).unwrap();
    assert_eq!(
        u64::from(report.credit),
        u64::from(price).saturating_sub(owed.as_u64().unwrap())
    );
    setup.resume(&w);
}

/// Delivering everything of one kind: one reply for each carried item of the
/// list, its name in the text, and the price of all of them.
#[test]
fn repeated_replies_deliver_all_of_one_item() {
    let rules = camp(json!([
        {"type":"talk_topic","id":"TALK_GUIDE","dynamic_line":"What is it?",
         "repeat_responses":{"for_item":["rock","jerky","stick"],
            "response":{"text":"Take <topic_item>.","topic":"TALK_PRICE"}},
         "responses":[{"text":"Bye.","topic":"TALK_DONE"}]},
        {"type":"talk_topic","id":"TALK_PRICE","dynamic_line":"<topic_item_your_total_price> for it.",
         "responses":[{"text":"Deal.","topic":"TALK_DONE","effect":"u_bulk_trade_accept"}]}
    ]));
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    give(&mut w, "jerky");
    give(&mut w, "jerky");
    open(&mut w);
    let name = &data().item_definition("jerky").unwrap().name;
    assert_eq!(texts(&w), [format!("Take {name}."), "Bye.".to_owned()]);
    say(&mut w, &format!("Take {name}."));
    let mut w = setup.resume(&w);
    let line = talk(&w).line;
    let credit = say(&mut w, "Deal.").credit;
    assert_eq!(
        line,
        format!("${}.{:02} for it.", credit / 100, credit % 100)
    );
    assert!(credit > 0 && w.instances().next().is_none());
    setup.resume(&w);
}

/// A whole mission in conversation: the list of jobs, the offer, the report
/// that is only possible with the item, and the reward or the refusal of it.
/// Each step is saved and loaded on the way.
#[test]
fn a_mission_runs_through_its_topics() {
    let rules = {
        let rows = [
            json!({"type":"talk_topic","id":"TALK_MISSION_LIST","dynamic_line":{
                "has_no_available_mission":"No work.","no":"I have a job."},
                "responses":[{"text":"Never mind.","topic":"TALK_NONE"}]}),
            json!({"type":"talk_topic","id":"TALK_MISSION_OFFER","responses":[
                {"text":"I'll do it!","topic":"TALK_MISSION_ACCEPTED","effect":"assign_mission"}]}),
            json!({"type":"talk_topic","id":"TALK_MISSION_ACCEPTED","responses":[
                {"text":"Not a problem.","topic":"TALK_NONE"}]}),
            json!({"type":"talk_topic","id":"TALK_MISSION_INQUIRE","responses":[
                {"text":"Not yet.","topic":"TALK_NONE","condition":"mission_incomplete"},
                {"text":"Here it is!","topic":"TALK_MISSION_SUCCESS","effect":"mission_success",
                 "condition":{"and":["mission_complete",{"mission_goal":"MGOAL_FIND_ITEM"}]}}]}),
            json!({"type":"talk_topic","id":"TALK_MISSION_SUCCESS","responses":[
                {"text":"No payment.","topic":"TALK_NONE","condition":"mission_has_generic_rewards",
                 "effect":"clear_mission","mission_opinion":{"trust":4,"value":3},
                 "opinion":{"fear":-1,"anger":-1}},
                {"text":"Payment?","topic":"TALK_MISSION_REWARD","effect":"mission_reward",
                 "condition":"mission_has_generic_rewards"}]}),
            json!({"type":"talk_topic","id":"TALK_MISSION_REWARD","dynamic_line":"Here you go!",
                "responses":[{"text":"Thank you.","topic":"TALK_NONE","effect":"clear_mission"}]}),
            topic(
                json!([{"text":"Work?","topic":"TALK_MISSION_LIST"},{"text":"Bye.","topic":"TALK_DONE"}]),
            ),
        ];
        camp(Value::Array(rows.to_vec()))
    };
    let setup = Setup::new(&rules, "guide");
    let status = |w: &World<'_>| w.npc(ID).unwrap().quest.as_ref().unwrap().status;
    let mut w = setup.start();
    open(&mut w);
    say(&mut w, "Work?");
    assert_eq!(talk(&w).line, "I have a job.");
    say(&mut w, "Tell me about it.");
    let mut w = setup.resume(&w);
    assert_eq!(talk(&w).line, "Bring me a rock.");
    say(&mut w, "I'll do it!");
    assert_eq!(status(&w), QuestStatus::Active);
    assert_eq!(talk(&w).line, "Thanks.");
    say(&mut w, "Not a problem.");
    assert_eq!(talk(&w).line, "No work.");
    w.interact_npc(ID, NpcAction::Leave).unwrap();
    let view = open(&mut w);
    assert_eq!(
        (view.topic.as_str(), view.line.as_str()),
        ("TALK_MISSION_INQUIRE", "Any luck?")
    );
    assert_eq!(texts(&w), ["Not yet."]);
    give(&mut w, "rock");
    assert_eq!(texts(&w), ["Here it is!"]);
    say(&mut w, "Here it is!");
    let reported = setup.resume(&w);
    assert_eq!(talk(&reported).line, "A fine rock.");
    assert_eq!(status(&reported), QuestStatus::Active);

    let mut paid = setup.resume(&reported);
    let report = say(&mut paid, "Payment?");
    assert_eq!(report.completed.as_deref(), Some("job"));
    assert!(report.credit > 0);
    assert_eq!(report.talk.unwrap().menu, Some(TalkMenu::Trade));
    let mut paid = setup.resume(&paid);
    assert_eq!(say(&mut paid, "Thank you.").credit, report.credit);
    assert_eq!(talk(&paid).topic, "TALK_GUIDE");
    assert_eq!(status(&paid), QuestStatus::Completed);

    let mut free = reported;
    assert_eq!(say(&mut free, "No payment.").credit, 0);
    assert_eq!(status(&free), QuestStatus::Completed);
    let opinion = free.volunteer_opinions().unwrap()[&ID];
    assert_eq!((opinion.trust, opinion.anger), (3, -1));
    assert!(setup.resume(&free).instances().next().is_none());
}

/// A resident who is done with the player no longer talks. An open mission
/// is still discussed, and leaving that topic ends the conversation.
#[test]
fn after_the_last_word_only_a_mission_is_discussed() {
    let rules = camp(json!([
        topic(json!([{"text":"Shut up.","topic":"TALK_DONE","effect":"end_conversation"}])),
        {"type":"talk_topic","id":"TALK_MISSION_INQUIRE",
         "responses":[{"text":"Not yet.","topic":"TALK_NONE"}]}
    ]));
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    open(&mut w);
    say(&mut w, "Shut up.");
    assert!(w.interact_npc(ID, NpcAction::Open).is_err());
    let mut w = setup.resume(&w);
    w.interact_npc(ID, NpcAction::Accept).unwrap();
    assert_eq!(open(&mut w).topic, "TALK_MISSION_INQUIRE");
    say(&mut w, "Not yet.");
    assert_eq!(w.conversation(ID), None);
}

/// The faction's reputation decides who joins, and a reply can change it.
/// A variable that a mission keeps cannot be set from a conversation.
#[test]
fn reputation_and_missions_limit_what_a_reply_can_do() {
    let mut rows = vec![topic(json!([
        {"text":"insult","topic":"TALK_GUIDE","effect":{"u_faction_rep":-3}},
        {"text":"praise","topic":"TALK_GUIDE","effect":{"u_faction_rep":5}},
        {"text":"join","topic":"TALK_DONE","effect":"follow"},
        {"text":"cheat","topic":"TALK_GUIDE",
         "effect":{"u_add_var":"done","type":"mission","context":"flag","value":"yes"}}
    ]))];
    rows.push(
        json!({"type":"mission_definition","id":"other","value":100,"goal":"MGOAL_FIND_ITEM","item":"rock",
        "end":{"effect":{"u_add_var":"done","type":"mission","context":"flag","value":"yes"}}}),
    );
    let rules = camp(Value::Array(rows));
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    open(&mut w);
    let kept = "npctalk_var_mission_flag_done".to_owned();
    assert_eq!(lock(&w, "cheat"), Some(TalkLock::Mission(kept)));
    say(&mut w, "insult");
    let r = w.reputation("camp").unwrap();
    assert_eq!((r.likes, r.respect), (-1, -2));
    assert_eq!(lock(&w, "join"), Some(TalkLock::Distrust));
    say(&mut w, "praise");
    let mut w = setup.resume(&w);
    say(&mut w, "join");
    assert_eq!(w.npc(ID).unwrap().duty, Duty::Follow);
    setup.resume(&w);
}

/// Save between two topics: the open topic with its chosen variant, the first
/// meeting, variables, effects and opinions all come back. An effect ends on
/// time and walking away ends the conversation.
#[test]
fn a_save_in_the_middle_of_a_conversation_goes_on() {
    let rules = camp(json!([
        topic(json!([
            {"text":"news","topic":"TALK_NEWS","effect":[
                {"npc_add_effect":"told","duration":3},
                {"npc_add_var":"news","type":"a","context":"b","value":"yes"},
                {"npc_first_topic":"TALK_AGAIN"}],"opinion":{"trust":2}},
            {"text":"wait","topic":"TALK_GUIDE","effect":{"u_add_effect":"dizzy","duration":"2"},
             "condition":{"npc_has_effect":"told"}}
        ])),
        {"type":"talk_topic","id":"TALK_NEWS","dynamic_line":["one <punc>","two","three","four","five","six"],
         "responses":[{"text":"back","topic":"TALK_NONE"}]},
        {"type":"talk_topic","id":"TALK_AGAIN","dynamic_line":"You again.",
         "responses":[{"text":"bye","topic":"TALK_DONE"}]}
    ]));
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    assert!(!w.has_met(ID));
    assert_eq!(w.talk_npc(ID).unwrap().greeting, "Hello.");
    open(&mut w);
    assert!(w.has_met(ID));
    say(&mut w, "news");
    let saved = state(&w);
    let kept = &saved["community"]["npcs"][0]["features"]["talk"];
    assert_eq!(kept["open"].as_array().unwrap().len(), 2);
    assert_eq!(kept["vars"], json!({"npctalk_var_a_b_news":"yes"}));
    let mut loaded = setup.resume(&w);
    assert_eq!(talk(&loaded), talk(&w));
    assert_eq!(loaded.talk_npc(ID).unwrap().greeting, talk(&w).line);
    for w in [&mut w, &mut loaded] {
        say(w, "back");
        assert_eq!(texts(w), ["news", "wait"]);
        say(w, "wait");
        w.advance_time(100).unwrap();
        assert_eq!(texts(w), ["news"]);
    }
    assert_eq!(state(&w), state(&loaded));
    // Two steps away nobody hears the player.
    let mut spec = state(&w);
    spec["community"]["npcs"][0]["position"] = json!({"x":5,"y":0});
    let mut far = setup.load(&spec).unwrap();
    far.advance_time(100).unwrap();
    assert_eq!(far.conversation(ID), None);
    w.interact_npc(ID, NpcAction::Leave).unwrap();
    assert_eq!(w.talk_npc(ID).unwrap().greeting, "You again.");
    assert_eq!(open(&mut setup.resume(&w)).line, "You again.");
}

/// A save that claims an impossible conversation is refused, and so is any
/// conversation in a game without the rules of this wave.
#[test]
fn changed_conversations_do_not_load() {
    let rules = camp(json!([topic(json!([
        {"text":"mark","topic":"TALK_GUIDE","effect":{"npc_add_effect":"told","duration":300}}
    ]))]));
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    open(&mut w);
    say(&mut w, "mark");
    let good = state(&w);
    setup.load(&good).unwrap();
    for (key, value) in [
        ("open", json!([{"topic":"TALK_LOST","roll":1}])),
        (
            "open",
            json!([{"topic":"TALK_GUIDE","roll":1,"item":"no such thing"}]),
        ),
        ("met", json!(false)),
        ("first", json!("TALK_LOST")),
        ("quest", json!(7)),
        ("vars", json!({"other":"yes"})),
        ("vars", json!({"npctalk_var_mission_Dave_Permission":"yes"})),
        ("effects", json!({"told":1})),
        ("hostile", json!(true)),
        ("mood", json!(1)),
    ] {
        let mut bad = good.clone();
        bad["community"]["npcs"][0]["features"]["talk"][key] = value.clone();
        assert!(setup.load(&bad).is_err(), "{key}: {value}");
    }
    let old = Setup {
        wave: Wave::of_release("0.208.0"),
        ..setup
    };
    assert!(old.load(&good).is_err());
}

/// A game of the wave before has no conversations. Its greeting stays the one
/// it had, and talking leaves nothing new in the save.
#[test]
fn earlier_games_keep_their_greetings_and_saves() {
    let rules = camp(json!([topic(json!([{"text":"Bye.","topic":"TALK_DONE"}])),
        {"type":"talk_topic","id":"TALK_FRIEND","dynamic_line":"Friend!",
         "responses":[{"text":"Bye.","topic":"TALK_DONE"}]}]));
    for wave in [
        None,
        Wave::of_release("0.207.0"),
        Wave::of_release("0.208.0"),
    ] {
        let old = Setup {
            wave,
            ..Setup::new(&rules, "guide")
        };
        let mut w = old.start();
        let before = state(&w);
        for action in [NpcAction::Open, NpcAction::Reply(0), NpcAction::Leave] {
            assert!(w.interact_npc(ID, action).is_err());
        }
        assert_eq!(state(&w), before);
        w.interact_npc(ID, NpcAction::Follow).unwrap();
        assert_eq!(w.talk_npc(ID).unwrap().greeting, "Hello.");
        let saved = state(&w).to_string();
        assert!(!saved.contains("\"talk\"") && !saved.contains("\"features\""));
        old.resume(&w);
    }
    let mut new = Setup::new(&rules, "guide").start();
    new.interact_npc(ID, NpcAction::Follow).unwrap();
    assert_eq!(new.talk_npc(ID).unwrap().greeting, "Friend!");
}

/// Speak with every peaceful resident of the checkout. Each must have a line
/// without open tags and a way out, and the conversation must survive a save
/// after a few free replies.
#[test]
fn everyone_in_the_checkout_can_be_talked_to() {
    let rules = residents();
    let mut spoken = 0;
    for npc in rules.templates().keys() {
        let setup = Setup::new(rules, npc);
        let mut w = setup.start();
        if w.npc(ID).unwrap().hostile || w.interact_npc(ID, NpcAction::Open).is_err() {
            continue;
        }
        spoken += 1;
        for step in 0..6 {
            let Some(view) = w.conversation(ID) else {
                break;
            };
            let tagged = |text: &str| text.contains('<') || text.contains("????");
            assert!(
                !view.line.is_empty() && !tagged(&view.line),
                "{npc}: {view:#?}"
            );
            assert!(
                !view.replies.iter().any(|r| tagged(&r.text)),
                "{npc}: {view:#?}"
            );
            let free = view
                .replies
                .iter()
                .enumerate()
                .filter(|(_, r)| r.locked.is_none());
            let free: Vec<_> = free.map(|(i, _)| i).collect();
            assert!(!free.is_empty(), "{npc}: {view:#?}");
            w.interact_npc(ID, NpcAction::Reply(free[step % free.len()]))
                .unwrap_or_else(|e| panic!("{npc}, {step}: {e:#} in {view:#?}"));
        }
        setup.resume(&w);
    }
    assert_eq!(spoken, 104);
}
