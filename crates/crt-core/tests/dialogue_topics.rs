//! The talk topics of BN: which records are read, which replies are on offer,
//! what they do and what a save in the middle of a conversation keeps.
use crt_core::{
    character::CharacterProfile,
    community::{
        CommunityCatalog, Duty, NpcAction, NpcReport, QuestStatus, TalkLock, TalkMenu, TalkTrial,
        TalkView,
    },
    vehicles::VehicleAction,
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
    /// A parked car beside both people.
    car: bool,
    /// The survivor can feel drugs and illnesses.
    body: bool,
    /// A paper floor at [`SUPPORT`] that brings the floors around it down.
    support: bool,
}

impl Setup<'_> {
    fn new<'a>(rules: &'a CommunityCatalog, npc: &'a str) -> Setup<'a> {
        Setup {
            rules,
            npc,
            wave: Some(Wave::CURRENT),
            speech: 0,
            car: false,
            body: false,
            support: false,
        }
    }

    fn yard(&self) -> World<'static> {
        let (rows, ground) = if self.car {
            (8, "t_pavement")
        } else {
            (2, "t_floor")
        };
        let mut rows = vec![".........."; rows];
        if self.support {
            rows[1] = ".P........";
        }
        let terrain = json!({"P":"t_floor_paper"});
        let spec = json!({"rows":rows,"fill_ter":ground,"terrain":terrain});
        let spec: MapSpec = serde_json::from_value(spec).unwrap();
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
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_martial_arts(0, &[]).unwrap();
        let noon = Calendar::new(0, 12, 30).unwrap();
        w.enable_senses(noon).unwrap();
        if self.support {
            w.enable_settlement(noon).unwrap();
        }
        if self.body {
            w.enable_needs().unwrap();
            w.enable_disease_progression().unwrap();
            w.enable_parasites().unwrap();
            w.enable_environment(noon, 42).unwrap();
        }
        if self.car {
            w.enable_vehicles(data().vehicle_catalog().unwrap(), noon)
                .unwrap();
        }
        w.enable_community(self.rules).unwrap();
        assert_eq!(w.spawn_npc(self.npc, p(1)).unwrap(), ID);
        w.enable_mission_events(None).unwrap();
        w.enable_mission_rewards().unwrap();
        w.enable_mission_payments(5).unwrap();
        w.enable_mission_standing(5).unwrap();
        w.enable_teacher_skills(5).unwrap();
        w.enable_mission_training().unwrap();
        w.enable_style_training().unwrap();
        w.enable_private_training().unwrap();
        if self.car {
            w.spawn_vehicle("car", Point { x: 3, y: 2 }, Direction::East, 50)
                .unwrap();
        }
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

/// Without this reply of BN a campaign has no paid lessons, and then its
/// history does not check trades either.
fn lesson() -> Value {
    json!({"text":"Teach me?","topic":"TALK_TRAIN","condition":{"and":["mission_has_generic_rewards",
        {"or":["npc_train_skills","npc_train_styles"]}]}})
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
        json!({"type":"talk_topic","id":"TALK_MISSION_SUCCESS","responses":[lesson()]}),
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
];

const UNKNOWN_EFFECTS: &[&str] = &[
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
    "do_craft",
    "do_read",
    "do_vehicle_deconstruct",
    "do_vehicle_repair",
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
    "npc_change_faction",
    "npc_gets_item",
    "npc_gets_item_to_use",
    "player_leaving",
    "player_weapon_away",
    "player_weapon_drop",
    "reveal_stats",
    "set_npc_aim_rule",
    "set_npc_cbm_recharge_rule",
    "set_npc_cbm_reserve_rule",
    "set_npc_engagement_rule",
    "set_npc_pickup",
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
        {"text":"helmet","topic":"TALK_NONE","condition":{"u_is_wearing":"helmet_army"}},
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
    // A helmet in the bag does not count, only one on the head.
    let helmet = give(&mut w, "helmet_army");
    let shown = |w: &World<'_>| texts(w).contains(&"helmet".to_owned());
    say(&mut w, "stay");
    assert!(!shown(&w));
    for worn in [true, false] {
        w.apply(Action::ToggleInstance(helmet));
        assert_eq!(w.worn_armor_ids().any(|id| id == helmet), worn);
        assert_eq!((shown(&w), shown(&setup.resume(&w))), (worn, worn));
    }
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

/// What: the condition days_since_cataclysm asks for the time since the start
/// of the cataclysm, not since the first spring. Why: a scenario can start the
/// two apart. How: the same talk on the same day, once with a cataclysm that
/// began at midnight and once with one that began a day earlier.
#[test]
fn a_reply_waits_for_days_since_the_cataclysm() {
    let rules = camp(json!([topic(json!([
        {"text":"now","topic":"TALK_NONE","condition":{"days_since_cataclysm":0}},
        {"text":"day","topic":"TALK_NONE","condition":{"days_since_cataclysm":1}},
        {"text":"stay","topic":"TALK_GUIDE"}
    ]))]));
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    open(&mut w);
    assert_eq!(texts(&w), ["now", "stay"]);
    let mut w = setup.start();
    w.set_cataclysm_start(-24 * 60 * 60).unwrap();
    open(&mut w);
    assert_eq!(texts(&w), ["now", "day", "stay"]);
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
    // The prices of the release before trading several goods at once.
    let setup = Setup {
        wave: Wave::of_release("0.209.0"),
        ..Setup::new(&rules, "guide")
    };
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
    let owed = w.npc(ID).unwrap().debt;
    assert!(owed > 0);
    let mut w = setup.resume(&w);
    let report = say(&mut w, "trade");
    assert_eq!(report.talk.unwrap().menu, Some(TalkMenu::Trade));
    let rock = give(&mut w, "light_disposable_cell");
    let price = w.npc_sell_price(ID, rock).unwrap();
    let report = w.interact_npc(ID, NpcAction::Sell(rock)).unwrap();
    assert_eq!(
        (report.credit, w.npc(ID).unwrap().debt),
        (price.saturating_sub(owed), owed.saturating_sub(price))
    );
    setup.resume(&w);
}

/// A debt has to come from borrowed equipment in the history of the save. The
/// test changes the debt or the loan and expects a refusal. A mission that is
/// paid with credit pays the debt back.
#[test]
fn a_debt_is_explained_by_a_loan() {
    let rules = camp(json!([
        topic(json!([{"text":"gift","topic":"TALK_GUIDE","effect":"give_equipment"}])),
        {"type":"talk_topic","id":"TALK_MISSION_INQUIRE",
         "responses":[{"text":"back","topic":"TALK_NONE"}]}
    ]));
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    open(&mut w);
    let honest = state(&w);
    say(&mut w, "gift");
    let debt = w.npc(ID).unwrap().debt;
    assert!(debt > 0);
    let good = state(&w);
    setup.load(&good).unwrap();

    let mut bad = honest;
    bad["community"]["npcs"][0]["debt"] = json!(debt);
    assert!(setup.load(&bad).is_err(), "never lent anything");
    for wrong in [0, debt - 1, debt + 1, 4_000_000_000] {
        let mut bad = good.clone();
        bad["community"]["npcs"][0]["debt"] = json!(wrong);
        assert!(setup.load(&bad).is_err(), "{wrong} instead of {debt}");
    }
    let mut bad = good.clone();
    let history = &mut bad["community"]["events"]["history"];
    assert_eq!(history[0]["phase"], json!({"loan": debt}));
    history.as_array_mut().unwrap().clear();
    assert!(setup.load(&bad).is_err(), "a debt without its loan");

    give(&mut w, "rock");
    w.interact_npc(ID, NpcAction::Accept).unwrap();
    let skills = Default::default();
    w.interact_npc(ID, NpcAction::Complete { skills }).unwrap();
    let guide = w.npc(ID).unwrap();
    assert_eq!(guide.balance(), 14400 - i64::from(debt));
    setup.resume(&w);
}

/// Delivering everything of one kind: one reply for each carried item of the
/// list, its name in the text, and the price of all of them. The mill pays in
/// its own money together with the open credit, and the rest stays credit.
#[test]
fn repeated_replies_deliver_all_of_one_item() {
    let rules = camp(json!([
        {"type":"faction","id":"mill","name":"mill","likes_u":0,"respects_u":0,"power":5,
         "currency":"FMCNote"},
        {"type":"npc","id":"miller","name_suffix":"Miller","class":"helper","faction":"mill",
         "chat":"TALK_GUIDE"},
        {"type":"talk_topic","id":"TALK_GUIDE","dynamic_line":"What is it?",
         "repeat_responses":{"for_item":["rock","jerky","stick"],
            "response":{"text":"Take <topic_item>.","topic":"TALK_PRICE"}},
         "responses":[{"text":"Bye.","topic":"TALK_DONE"},
            {"text":"Four dollars.","topic":"TALK_GUIDE","opinion":{"owed":400}}]},
        {"type":"talk_topic","id":"TALK_PRICE","dynamic_line":"<topic_item_your_total_price> for it.",
         "responses":[{"text":"Deal.","topic":"TALK_DONE","effect":"u_bulk_trade_accept"}]}
    ]));
    let setup = Setup::new(&rules, "miller");
    let mut w = setup.start();
    give(&mut w, "jerky");
    give(&mut w, "jerky");
    open(&mut w);
    let name = &data().item_definition("jerky").unwrap().name;
    let take = format!("Take {name}.");
    assert_eq!(texts(&w), [&take, "Bye.", "Four dollars."]);
    assert_eq!(say(&mut w, "Four dollars.").credit, 400);
    say(&mut w, &take);
    let mut w = setup.resume(&w);
    assert_eq!(talk(&w).line, "$5.00 for it.");
    let report = say(&mut w, "Deal.");
    // A note is worth 2.50 dollars.
    assert_eq!(report.credit, 150);
    let left: Vec<_> = w.instances().map(|it| w.item_id(it.kind)).collect();
    assert_eq!((left, report.received.len()), (vec!["FMCNote"; 3], 3));
    setup.resume(&w);

    // The camp has no money of its own and takes it as a present.
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    give(&mut w, "jerky");
    open(&mut w);
    say(&mut w, &take);
    assert_eq!(say(&mut w, "Deal.").credit, 0);
    assert!(w.instances().next().is_none());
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
            json!({"type":"talk_topic","id":"TALK_MISSION_SUCCESS","responses":[lesson(),
                {"text":"No payment.","topic":"TALK_NONE","condition":"mission_has_generic_rewards",
                 "effect":"clear_mission","mission_opinion":{"trust":4,"value":3},
                 "opinion":{"fear":-1,"anger":-1}},
                {"text":"Payment?","topic":"TALK_MISSION_REWARD","effect":"mission_reward",
                 "condition":"mission_has_generic_rewards"},
                {"text":"Sell it first.","topic":"TALK_MISSION_SUCCESS",
                 "effect":{"u_sell_item":"rock","cost":0}}]}),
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

    // The goods are taken when the job closes. Without them both closing
    // replies name what is missing instead of failing.
    let mut empty = setup.resume(&reported);
    say(&mut empty, "Sell it first.");
    let missing = Some(TalkLock::Items {
        item: "rock".into(),
        count: 1,
    });
    for text in ["Payment?", "No payment."] {
        assert_eq!(lock(&empty, text), missing, "{text}");
        assert_eq!(lock(&reported, text), None, "{text}");
    }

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
/// A variable that a mission counts with cannot be set from a conversation.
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
        "end":{"effect":{"u_adjust_var":"done","type":"mission","context":"flag","adjustment":1}}}),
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
        ("vars", json!({"npctalk_var_a_b_c":"yes"})),
        ("effects", json!({"NOT_AN_EFFECT":null})),
        ("traits", json!(["NOT_A_TRAIT"])),
        (
            "before",
            json!({"player":{"vars":{"npctalk_var_a_b_c":null}}}),
        ),
        ("before", json!({"resident":{"effects":{"told":true}}})),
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

/// What a resident does along with a line shows only in the next line, as in
/// BN. The guide notes the first meeting, counts it once and is glad for a
/// while. The test reads the first visit, saves in the middle of it, comes
/// back to the topic and then starts a second conversation.
#[test]
fn a_first_meeting_is_noted_after_its_line() {
    let met = json!({"u_has_var":"met","type":"a","context":"b","value":"yes"});
    let visits =
        |n: u8| json!({"npc_compare_var":"n","type":"a","context":"b","op":"==","value":n});
    let rules = camp(json!([
        {"type":"talk_topic","id":"TALK_GUIDE",
         "dynamic_line":{"u_has_var":"met","type":"a","context":"b","value":"yes",
                         "yes":"You again.","no":"Who are you?"},
         "speaker_effect":[
            {"effect":{"u_add_var":"met","type":"a","context":"b","value":"yes"}},
            {"effect":{"npc_adjust_var":"n","type":"a","context":"b","adjustment":1},
             "sentinel":"counted","condition":met},
            {"effect":{"npc_add_effect":"glad","duration":300}},
            {"effect":{"npc_add_effect":"never"},"condition":{"not":met}}],
         "responses":[
            {"text":"I'm new.","topic":"TALK_NEW","condition":{"not":met}},
            {"text":"It's me.","topic":"TALK_NEW","condition":met},
            {"text":"Glad?","topic":"TALK_NEW","condition":{"npc_has_effect":"glad"}},
            {"text":"Zero.","topic":"TALK_NEW","condition":visits(0)},
            {"text":"One.","topic":"TALK_NEW","condition":visits(1)},
            {"text":"A rock!","topic":"TALK_NEW","condition":{"u_has_item":"rock"}},
            {"truefalsetext":{"condition":met,"true":"Bye, friend.","false":"Bye, stranger."},
             "topic":"TALK_DONE"}]},
        {"type":"talk_topic","id":"TALK_NEW","dynamic_line":"Welcome.",
         "responses":[{"text":"back","topic":"TALK_NONE"}]}
    ]));
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    assert_eq!(w.talk_npc(ID).unwrap().greeting, "Who are you?");
    assert_eq!(open(&mut w).line, "Who are you?");
    // BN words a reply after the effects, so only this text knows them.
    assert_eq!(texts(&w), ["I'm new.", "Zero.", "Bye, friend."]);
    let mut w = setup.resume(&w);
    assert_eq!(talk(&w).line, "Who are you?");
    assert_eq!(w.talk_npc(ID).unwrap().greeting, "Who are you?");
    // Everything else on screen still follows the game.
    give(&mut w, "rock");
    assert_eq!(texts(&w), ["I'm new.", "Zero.", "A rock!", "Bye, friend."]);
    say(&mut w, "I'm new.");
    assert_eq!(talk(&w).line, "Welcome.");
    say(&mut w, "back");
    let again = ["It's me.", "Glad?", "One.", "A rock!", "Bye, friend."];
    for _ in 0..2 {
        assert_eq!(talk(&w).line, "You again.");
        assert_eq!(texts(&w), again);
        w.interact_npc(ID, NpcAction::Leave).unwrap();
        w = setup.resume(&w);
        open(&mut w);
    }
    let kept = &state(&w)["community"]["npcs"][0]["features"]["talk"];
    assert_eq!(kept["vars"], json!({"npctalk_var_a_b_n":"1"}));
    assert!(kept["effects"].get("never").is_none());
    let memory = &state(&w)["community"]["talk"]["vars"];
    assert_eq!(memory["npctalk_var_sentinel_TALK_GUIDE_counted"], "yes");
}

/// The first and the second visit to people of the checkout who note the
/// first one. The words come from the data of BN.
#[test]
fn people_of_the_checkout_greet_a_stranger_first() {
    let setup = Setup::new(residents(), "refugee_VanessaToby");
    let mut w = setup.start();
    let hello = "Oh, great.  Another new mouth to feed?  Just what we need.  Well, I'm Vanessa.";
    assert_eq!(open(&mut w).line, hello);
    let nice = "I'm not a new mouth to feed, but nice to meet you too.";
    assert_eq!(texts(&w), [nice, "Yeah, no.  I'm going."]);
    say(&mut w, nice);
    assert_eq!(talk(&w).topic, "TALK_REFUGEE_Vanessa_1_firstmeet");
    w.interact_npc(ID, NpcAction::Leave).unwrap();
    assert_eq!(open(&mut w).line, "Oh, you're back.");
    assert_eq!(
        texts(&w),
        ["Hi, Vanessa.  What's up?", "Yeah, no.  I'm going."]
    );

    for npc in [
        "cyborg_rescued",
        "SEER_Brigitte_LaCroix",
        "NPC_lumbermill_merchant",
        "NPC_scrap_trader",
    ] {
        let setup = Setup::new(residents(), npc);
        let mut w = setup.start();
        let stranger = w.talk_npc(ID).unwrap().greeting;
        assert_eq!(open(&mut w).line, stranger, "{npc}");
        w.interact_npc(ID, NpcAction::Leave).unwrap();
        assert_ne!(open(&mut w).line, stranger, "{npc}");
    }
}

/// An imported save of BN can hold any opinion. The largest and the smallest
/// numbers must load, show a chance between 0 and 100 and allow a reply.
#[test]
fn extreme_opinions_still_give_a_chance() {
    let mods = json!([
        ["TRUST", i32::MAX],
        ["FEAR", i32::MAX],
        ["VALUE", i32::MIN],
        ["ANGER", i32::MIN]
    ]);
    let end = json!({"topic":"TALK_GUIDE","opinion":{"trust":1,"fear":1,"value":-1,"anger":-1}});
    let reply = |kind: &str, mods: &Value| {
        json!({"text":format!("{kind} {}", mods.is_null()),"success":end,"failure":end,
               "trial":{"type":kind,"difficulty":i32::MAX,"mod":mods}})
    };
    let kinds = ["LIE", "PERSUADE", "INTIMIDATE"];
    let mut replies: Vec<_> = kinds.iter().map(|kind| reply(kind, &Value::Null)).collect();
    replies.extend(kinds.iter().map(|kind| reply(kind, &mods)));
    replies.push(json!({"text":"debt","topic":"TALK_GUIDE",
        "effect":{"u_add_debt":[["TRUST",i32::MAX],["FEAR",i32::MAX],["TOTAL",i32::MAX]]}}));
    let rules = camp(json!([topic(Value::Array(replies))]));
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    open(&mut w);
    let good = state(&w);
    for n in [i32::MIN, i32::MAX] {
        let mut saved = good.clone();
        saved["community"]["npcs"][0]["features"]["talk"]["opinion"] =
            json!({"trust":n,"fear":n,"value":n,"anger":n.saturating_neg()});
        let mut w = setup.load(&saved).unwrap();
        let view = talk(&w);
        let chances: Vec<_> = view.replies.iter().filter_map(|r| r.trial).collect();
        assert_eq!(chances.len(), 6);
        let sure = if n > 0 { 100 } else { 0 };
        assert!(chances[..3].iter().all(|c| c.1 == sure), "{chances:?}");
        assert!(try_say(&mut w, "debt").is_err());
        w.interact_npc(ID, NpcAction::Reply(0)).unwrap();
        setup.resume(&w);
    }
}

/// The history of a save has one entry at a time. A reply that would need two
/// is locked. When the next topic brings the second one, the resident keeps it
/// for later, and the save still loads.
#[test]
fn one_moment_books_one_step() {
    for act in ["follow", "assign_mission"] {
        let rules = camp(json!([
            topic(json!([
                {"text":"both","topic":"TALK_DONE","effect":act,"opinion":{"owed":5}},
                {"text":"first","topic":"TALK_PAY","effect":act}])),
            {"type":"talk_topic","id":"TALK_PAY","dynamic_line":"Here.",
             "speaker_effect":{"effect":{"u_sell_item":"rock","count":1,"cost":100}},
             "responses":[{"text":"again","topic":"TALK_PAY"}]}
        ]));
        let setup = Setup::new(&rules, "guide");
        let mut w = setup.start();
        give(&mut w, "rock");
        open(&mut w);
        let combined = TalkLock::Unsupported("combined effects".into());
        assert_eq!(lock(&w, "both"), Some(combined), "{act}");
        assert_eq!(say(&mut w, "first").credit, 0, "{act}");
        let mut w = setup.resume(&w);
        assert_eq!(say(&mut w, "again").credit, 100, "{act}");
        setup.resume(&w);
    }
}

/// The value of the mission a reply is about buys favor, also for a reply
/// that does not end the mission. Without a mission it buys nothing.
#[test]
fn a_mission_opinion_counts_for_any_reply() {
    let rules = camp(json!([
        topic(json!([{"text":"brag","topic":"TALK_GUIDE",
            "mission_opinion":{"trust":4,"value":3,"anger":-6},"opinion":{"fear":-1}}])),
        {"type":"talk_topic","id":"TALK_MISSION_INQUIRE",
         "responses":[{"text":"back","topic":"TALK_NONE"}]}
    ]));
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    open(&mut w);
    say(&mut w, "brag");
    // The root of 144 dollars is 12.
    let opinion =
        |w: &World<'_>| state(w)["community"]["npcs"][0]["features"]["talk"]["opinion"].clone();
    let once = json!({"trust":3,"fear":-1,"value":4,"anger":-2});
    assert_eq!(opinion(&w), once);
    let mut w = setup.resume(&w);
    give(&mut w, "rock");
    w.interact_npc(ID, NpcAction::Accept).unwrap();
    let skills = Default::default();
    w.interact_npc(ID, NpcAction::Complete { skills }).unwrap();
    open(&mut w);
    say(&mut w, "brag");
    assert_eq!(
        opinion(&w),
        json!({"trust":3,"fear":-2,"value":4,"anger":-2})
    );
    setup.resume(&w);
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

/// An effect that is still there gets longer, as in BN, and never shorter. How
/// much counts and how long it can last come from its definition. The test
/// waits a minute between two replies and reads the end from the save.
#[test]
fn a_repeated_effect_lasts_longer() {
    let add = |text: &str, id: &str, seconds: u32| json!({"text":text,"topic":"TALK_GUIDE","effect":{"npc_add_effect":id,"duration":seconds}});
    let rules = camp(json!([
        {"type":"effect_type","id":"half","dur_add_perc":50},
        {"type":"effect_type","id":"short","max_duration":"3 m"},
        {"type":"effect_type","id":"forever","permanent":true},
        topic(json!([
            add("plain", "plain", 600), add("brief", "plain", 60), add("half", "half", 600),
            add("short", "short", 100), add("forever", "forever", 5)]))
    ]));
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    open(&mut w);
    let end = |w: &World<'_>, id: &str| {
        state(w)["community"]["npcs"][0]["features"]["talk"]["effects"][id].clone()
    };
    // Tell how long an effect lasts from the moment of the reply, in seconds.
    let lasts = |w: &mut World<'_>, text: &str, id: &str| {
        let now = w.elapsed_moves();
        say(w, text);
        (end(w, id).as_u64().unwrap() - now) / 100
    };
    assert_eq!(lasts(&mut w, "plain", "plain"), 600);
    // The reply itself took a second.
    assert_eq!(lasts(&mut w, "brief", "plain"), 599 + 60);
    assert_eq!(lasts(&mut w, "half", "half"), 600);
    w.advance_time(5900).unwrap();
    assert_eq!(lasts(&mut w, "half", "half"), 540 + 300);
    assert_eq!(lasts(&mut w, "short", "short"), 100);
    assert_eq!(lasts(&mut w, "short", "short"), 180);
    for _ in 0..2 {
        say(&mut w, "forever");
        assert_eq!(end(&w, "forever"), Value::Null);
    }
    setup.resume(&w);
}

/// The effect of a drug has one home, the timed effects of the survivor. A
/// reply that gives one starts it there and one that takes it away ends it, so
/// the attributes and later conditions follow. Without those rules both stay
/// locked. The conversation keeps only effects that nothing else knows.
#[test]
fn a_drug_of_a_conversation_is_a_timed_effect() {
    let rules = camp(json!([topic(json!([
        {"text":"drink","topic":"TALK_GUIDE","effect":{"u_add_effect":"drunk","duration":"2 h"}},
        {"text":"forever","topic":"TALK_GUIDE","effect":{"u_add_effect":"drunk","duration":"PERMANENT"}},
        {"text":"sober","topic":"TALK_GUIDE","effect":{"u_lose_effect":"drunk"}},
        {"text":"promise","topic":"TALK_GUIDE","effect":{"u_add_effect":"promised","duration":"2 h"}},
        {"text":"reeling","topic":"TALK_GUIDE","condition":{"u_has_effect":"drunk"}},
        {"text":"nimble","topic":"TALK_GUIDE","condition":{"u_has_dexterity":8}}
    ]))]));
    let mut setup = Setup::new(&rules, "guide");
    let unsupported = || Some(TalkLock::Unsupported("drunk".into()));
    let mut w = setup.start();
    open(&mut w);
    assert_eq!(lock(&w, "drink"), unsupported());
    setup.body = true;
    let mut w = setup.start();
    open(&mut w);
    assert_eq!(lock(&w, "forever"), unsupported());
    let shown = |w: &World<'_>, text: &str| texts(w).contains(&text.to_owned());
    for (reply, drunk) in [("promise", false), ("drink", true), ("sober", false)] {
        say(&mut w, reply);
        for w in [&setup.resume(&w), &w] {
            assert_eq!(w.native_modifier_active("drunk"), drunk, "{reply}");
            assert_eq!(shown(w, "reeling"), drunk, "{reply}");
            assert_eq!(shown(w, "nimble"), !drunk, "{reply}");
            let kept = &state(w)["community"]["talk"]["effects"];
            assert!(kept["promised"].is_u64() && kept["drunk"].is_null());
        }
    }
    // A save cannot keep the same effect in the conversation as well.
    let mut twice = state(&w);
    let kept = &mut twice["community"]["talk"]["effects"];
    kept["drunk"] = kept["promised"].clone();
    assert!(setup.load(&twice).is_err());
}

/// Going back skips the other mission topics of the game, but the Bone Seer's
/// own ones are not in the list of BN: she goes back to her offer.
#[test]
fn only_the_topics_listed_by_bn_go_back_together() {
    let setup = Setup::new(residents(), "SEER_Brigitte_LaCroix");
    let mut w = setup.start();
    open(&mut w);
    say(&mut w, "What?  What do you mean?  What song?");
    say(&mut w, "What?  Singing bones?  What are you talking about?");
    say(
        &mut w,
        "I'm still not quite sure what you mean about songs or strength.",
    );
    w.interact_npc(ID, NpcAction::Leave).unwrap();
    open(&mut w);
    say(&mut w, "Is there a way I can help you with your song?");
    say(&mut w, "I'm listening.");
    say(&mut w, "Not interested.");
    say(&mut w, "Maybe some other time.  Changing the topic…");
    assert_eq!(talk(&w).topic, "TALK_MISSION_OFFER_SEER");

    let back = |id: &str, next: &str| {
        json!({"type":"talk_topic","id":id,
        "responses":[{"text":"on","topic":next},{"text":"back","topic":"TALK_NONE"}]})
    };
    let rules = camp(json!([
        topic(json!([{"text":"on","topic":"TALK_MISSION_OFFER"}])),
        back("TALK_MISSION_OFFER", "TALK_MISSION_REJECTED"),
        back("TALK_MISSION_REJECTED", "TALK_TRAIN_START"),
        back("TALK_TRAIN_START", "TALK_TRAIN_FORCE"),
        back("TALK_TRAIN_FORCE", "TALK_DONE")
    ]));
    let mut w = Setup::new(&rules, "guide").start();
    open(&mut w);
    for _ in 0..4 {
        say(&mut w, "on");
    }
    say(&mut w, "back");
    assert_eq!(talk(&w).topic, "TALK_MISSION_REJECTED");
    say(&mut w, "back");
    assert_eq!(talk(&w).topic, "TALK_GUIDE");
}

/// An accepted mission without a difficulty does not interrupt the greeting
/// unless it is urgent. Every other one is the first thing to talk about.
#[test]
fn an_easy_mission_waits_until_the_player_asks() {
    for (difficulty, urgent, first) in [
        (0, false, "TALK_GUIDE"),
        (0, true, "TALK_MISSION_INQUIRE"),
        (1, false, "TALK_MISSION_INQUIRE"),
    ] {
        let rules = camp(json!([
            topic(json!([{"text":"Bye.","topic":"TALK_DONE"}])),
            {"type":"talk_topic","id":"TALK_MISSION_INQUIRE",
             "responses":[{"text":"back","topic":"TALK_NONE"}]},
            {"type":"mission_definition","id":"visit","name":"Visit","value":0,
             "difficulty":difficulty,"urgent":urgent,"goal":"MGOAL_FIND_ITEM","item":"rock",
             "dialogue":{"describe":"-","offer":"-","accepted":"-","rejected":"-","advice":"-",
                         "inquire":"-","success":"-","success_lie":"-","failure":"-"}},
            {"type":"npc","id":"host","name_suffix":"Host","class":"helper","faction":"camp",
             "mission_offered":"visit","chat":"TALK_GUIDE"}
        ]));
        let mut w = Setup::new(&rules, "host").start();
        w.interact_npc(ID, NpcAction::Accept).unwrap();
        assert_eq!(open(&mut w).topic, first, "{difficulty} {urgent}");
    }
}

/// Who makes a resident hostile gets no further line, so the deed of the next
/// topic does not happen, and no trade opens either. A little less anger lets
/// both happen. The save of that moment loads.
#[test]
fn an_insult_ends_the_talk_before_the_next_deed() {
    for (anger, hostile) in [(19, false), (20, true)] {
        let rules = camp(json!([
            topic(json!([{"text":"insult","topic":"TALK_NEXT","effect":"start_trade",
                "opinion":{"anger":anger}}])),
            {"type":"talk_topic","id":"TALK_NEXT","dynamic_line":"Well.",
             "speaker_effect":{"effect":{"npc_add_effect":"told","duration":300}},
             "responses":[{"text":"bye","topic":"TALK_DONE"}]}
        ]));
        let setup = Setup::new(&rules, "guide");
        let mut w = setup.start();
        open(&mut w);
        let step = say(&mut w, "insult").talk.unwrap();
        assert_eq!((step.ended, step.parting), (hostile, None));
        assert_eq!(step.menu, (!hostile).then_some(TalkMenu::Trade));
        assert_eq!(w.npc(ID).unwrap().hostile, hostile);
        assert_eq!(w.conversation(ID).is_none(), hostile);
        let told = &state(&w)["community"]["npcs"][0]["features"]["talk"]["effects"]["told"];
        assert_eq!(told.is_null(), hostile);
        setup.resume(&w);
    }
}

/// A mission and a conversation can set the same variable, and the last one
/// decides, as in BN. The speaker of the intercom trades after a mission or
/// after some persuasion. How: a topic says "no", the mission says "yes", then
/// the topic says "no" again, with a save after each. A variable that a
/// mission counts stays locked.
#[test]
fn a_topic_can_set_what_a_mission_sets_too() {
    let set =
        |value: &str| json!({"npc_add_var":"deal","type":"dialogue","context":"t","value":value});
    let has =
        |value: &str| json!({"npc_has_var":"deal","type":"dialogue","context":"t","value":value});
    let count = json!({"u_adjust_var":"seen","type":"dialogue","context":"t","adjustment":1});
    let rules = camp(json!([
        topic(json!([
            {"text":"refuse","topic":"TALK_GUIDE","effect":set("no")},
            {"text":"count","topic":"TALK_GUIDE",
             "effect":{"u_add_var":"seen","type":"dialogue","context":"t","value":"5"}},
            {"text":"denied","topic":"TALK_GUIDE","condition":has("no")},
            {"text":"agreed","topic":"TALK_GUIDE","condition":has("yes")}
        ])),
        {"type":"npc","id":"trader","name_suffix":"Trader","class":"helper","faction":"camp",
         "gender":"female","mission_offered":"deal","chat":"TALK_GUIDE"},
        {"type":"mission_definition","id":"deal","name":"Deal","value":100,
         "goal":"MGOAL_FIND_ITEM","item":"rock","start":{"effect":[set("yes"), count]}}
    ]));
    let setup = Setup::new(&rules, "trader");
    let check = |w: &World<'_>, now: &str| {
        for w in [w, &setup.resume(w)] {
            assert_eq!(texts(w), ["refuse", "count", now]);
        }
    };
    let mut w = setup.start();
    open(&mut w);
    assert!(matches!(lock(&w, "count"), Some(TalkLock::Mission(_))));
    assert_eq!(lock(&w, "refuse"), None);
    say(&mut w, "refuse");
    check(&w, "denied");
    w.interact_npc(ID, NpcAction::Leave).unwrap();
    w.interact_npc(ID, NpcAction::Accept).unwrap();
    open(&mut w);
    check(&w, "agreed");
    say(&mut w, "refuse");
    check(&w, "denied");
}

/// A recruit on guard duty is still a friend and an ally. Someone who only
/// walks along for a mission is a friend without being an ally, and only as
/// long as they walk. The replies on offer show what the conditions say, also
/// after a reload.
#[test]
fn a_guarding_companion_stays_a_friend() {
    let rules = camp(json!([
        topic(json!([
            {"text":"friend","topic":"TALK_GUIDE","condition":"npc_friend"},
            {"text":"ally","topic":"TALK_GUIDE","condition":{"npc_allies":1}},
            {"text":"join","topic":"TALK_GUIDE","effect":"follow"},
            {"text":"guard","topic":"TALK_GUIDE","effect":"assign_guard"}
        ])),
        {"type":"npc","id":"escort","name_suffix":"Escort","class":"helper","faction":"camp",
         "gender":"female","mission_offered":"walk","chat":"TALK_GUIDE"},
        {"type":"mission_definition","id":"walk","name":"Walk","value":100,
         "goal":"MGOAL_FIND_ITEM","item":"rock","start":{"effect":"follow_only"}}
    ]));
    let setup = Setup::new(&rules, "escort");
    let check = |w: &World<'_>, duty: Duty, extra: &[&str]| {
        for w in [w, &setup.resume(w)] {
            assert_eq!(w.npc(ID).unwrap().duty, duty);
            assert_eq!(texts(w), [extra, &["join", "guard"]].concat());
        }
    };
    let mut w = setup.start();
    open(&mut w);
    check(&w, Duty::Guard, &[]);
    let mut walk = w.clone();
    walk.interact_npc(ID, NpcAction::Accept).unwrap();
    open(&mut walk);
    check(&walk, Duty::Follow, &["friend"]);
    say(&mut walk, "guard");
    check(&walk, Duty::Guard, &[]);
    say(&mut w, "join");
    check(&w, Duty::Follow, &["friend", "ally"]);
    say(&mut w, "guard");
    check(&w, Duty::Guard, &["friend", "ally"]);
}

/// A companion in the car who turns on the player gets out, because a save
/// with an enemy in a passenger seat does not load. It does not matter whether
/// the effect of the reply or its anger makes the enemy. Anybody else stays.
#[test]
fn an_enemy_does_not_keep_the_passenger_seat() {
    let rules = camp(json!([topic(json!([
        {"text":"calm","topic":"TALK_GUIDE"},
        {"text":"annoy","topic":"TALK_GUIDE","opinion":{"anger":19}},
        {"text":"attack","topic":"TALK_DONE","effect":"hostile"},
        {"text":"insult","topic":"TALK_GUIDE","opinion":{"anger":20}},
        {"text":"die","topic":"TALK_DONE","effect":"npc_die"}
    ]))]));
    let setup = Setup {
        car: true,
        ..Setup::new(&rules, "guide")
    };
    let mut start = setup.start();
    start.interact_npc(ID, NpcAction::Follow).unwrap();
    start.vehicle_action(1, VehicleAction::Board).unwrap();
    assert!(start.is_vehicle_passenger(ID));
    open(&mut start);
    let seat = start.npc(ID).unwrap().position;
    for (text, hostile) in [
        ("calm", false),
        ("annoy", false),
        ("attack", true),
        ("insult", true),
    ] {
        let mut w = start.clone();
        say(&mut w, text);
        for w in [&setup.resume(&w), &w] {
            let n = w.npc(ID).unwrap();
            assert_eq!(n.hostile, hostile, "{text}");
            assert_eq!(w.is_vehicle_passenger(ID), !hostile, "{text}");
            assert_eq!(w.vehicle_at(n.position).is_some(), !hostile, "{text}");
            assert_eq!(n.position == seat, !hostile, "{text}");
            assert!(w.boarded_vehicle().is_some());
        }
    }
    // A dead passenger leaves the seat free as well.
    say(&mut start, "die");
    for w in [&setup.resume(&start), &start] {
        assert!(!w.npc(ID).unwrap().alive() && !w.is_vehicle_passenger(ID));
    }
}

/// The mercenary of the hub walks along for one mission. They keep their own
/// topic with its words for the road, and only somebody who joined the player
/// is greeted as a friend. The words and the replies come from BN.
#[test]
fn an_escort_keeps_their_own_topic() {
    let setup = Setup::new(residents(), "robofac_merc_1");
    let mut w = setup.start();
    let plan = "Lets set a combat strategy".to_owned();
    assert_eq!(open(&mut w).topic, "TALK_ROBOFAC_MERC_1");
    assert!(!texts(&w).contains(&plan));
    w.interact_npc(ID, NpcAction::Accept).unwrap();
    assert_eq!(w.npc(ID).unwrap().duty, Duty::Follow);
    assert_eq!(open(&mut w).topic, "TALK_MISSION_INQUIRE");
    say(&mut w, "Not yet.");
    for w in [&setup.resume(&w), &w] {
        assert_eq!(talk(w).topic, "TALK_ROBOFAC_MERC_1");
        assert!(texts(w).contains(&plan));
    }

    let setup = Setup::new(residents(), "refugee_VanessaToby");
    let mut w = setup.start();
    w.interact_npc(ID, NpcAction::Follow).unwrap();
    assert_eq!(open(&mut w).topic, "TALK_FRIEND");
}

/// The Isherwoods attack a marshal, but they say why. BN shows that line
/// because the effect of the reply makes the enemy and not their anger. With
/// enough anger on top it says nothing more. The talk is over in both cases,
/// and the save loads. CRT cannot wear the badge yet that their own reply asks
/// for, so this is a copy without that condition.
#[test]
fn an_attacker_has_the_last_word() {
    for (anger, words) in [(19, Some("Get off my farm.")), (20, None)] {
        let rules = camp(json!([
            topic(json!([{"text":"marshal","topic":"TALK_LEAVE_NOW","effect":"hostile",
                "opinion":{"trust":-20,"value":-20,"anger":anger}}])),
            {"type":"talk_topic","id":"TALK_LEAVE_NOW","dynamic_line":"Get off my farm.",
             "responses":[{"text":"...","topic":"TALK_DONE"}]}
        ]));
        let setup = Setup::new(&rules, "guide");
        let mut w = setup.start();
        open(&mut w);
        let step = say(&mut w, "marshal").talk.unwrap();
        assert_eq!(step.parting.as_deref(), words);
        assert!(step.ended && w.conversation(ID).is_none());
        assert!(setup.resume(&w).npc(ID).unwrap().hostile);
    }
}

/// The same setup for a campaign of the release before the list of talks.
fn earlier(setup: Setup<'_>) -> Setup<'_> {
    Setup {
        wave: Wave::of_release("0.209.0"),
        ..setup
    }
}

/// BN lists the items of `for_item` in the declared order and one reply for
/// each carried item of a category, every one at the front. After offers it
/// adds no "Bye.". A campaign of 0.209.0 keeps its merged, sorted list.
#[test]
fn replies_stand_in_the_order_of_bn() {
    let rules = camp(json!([
        topic(json!([
            {"text":"Never mind.","topic":"TALK_DONE"},
            {"text":"jobs","topic":"TALK_MISSION_LIST"}
        ])),
        {"type":"talk_topic","id":"TALK_MISSION_LIST","dynamic_line":"Work?",
         "responses":[{"text":"Oh, okay.","topic":"TALK_NONE"}]},
        {"type":"npc","id":"jars","name_suffix":"Jars","class":"helper","faction":"camp",
         "chat":"TALK_JARS"},
        {"type":"talk_topic","id":"TALK_JARS","dynamic_line":"Well?",
         "repeat_responses":[
             {"for_item":["jar_glass","jar_3l_glass"],
              "response":{"text":"Jar: <topic_item>","topic":"TALK_DONE"}},
             {"for_category":["food"],
              "response":{"text":"Food: <topic_item>","topic":"TALK_DONE"}}],
         "responses":[{"text":"Bye.","topic":"TALK_DONE"}]}
    ]));
    let name = |id: &str| data().item_definition(id).unwrap().name.clone();
    let jar = |id| format!("Jar: {}", name(id));
    let food = |id| format!("Food: {}", name(id));
    let new = Setup::new(&rules, "jars");
    for (setup, expected) in [
        (
            new,
            vec![
                food("meat_smoked"),
                food("jerky"),
                food("jerky"),
                jar("jar_3l_glass"),
                jar("jar_glass"),
                "Bye.".to_owned(),
            ],
        ),
        (
            earlier(new),
            vec![
                food("meat_smoked"),
                food("jerky"),
                jar("jar_glass"),
                jar("jar_3l_glass"),
                "Bye.".to_owned(),
            ],
        ),
    ] {
        let mut w = setup.start();
        for item in ["jar_glass", "jar_3l_glass", "jerky", "jerky", "meat_smoked"] {
            give(&mut w, item);
        }
        open(&mut w);
        assert_eq!(texts(&w), expected);
        setup.resume(&w);
    }
    let new = Setup::new(&rules, "guide");
    for (setup, bye) in [(new, false), (earlier(new), true)] {
        let mut w = setup.start();
        open(&mut w);
        say(&mut w, "jobs");
        let mut expected = vec!["Tell me about it.", "Oh, okay."];
        expected.extend(bye.then_some("Bye."));
        assert_eq!(texts(&w), expected);
        setup.resume(&w);
    }
}

/// BN finds a listed item as a vessel as well as its contents, and keeps the
/// declared order for the goods of the resident too. The resident gets goods
/// by buying them. A campaign of 0.209.0 does neither.
#[test]
fn filled_vessels_and_goods_of_the_resident_are_listed() {
    let sell = |item: &str| {
        json!({"text":format!("sell {item}"),"topic":"TALK_GUIDE",
               "effect":{"u_sell_item":item,"count":1,"cost":0}})
    };
    let rules = camp(json!([
        topic(json!([sell("knife_combat"), sell("jerky"), {"text":"show","topic":"TALK_SHOW"}])),
        {"type":"talk_topic","id":"TALK_SHOW","dynamic_line":"Well?",
         "repeat_responses":[
             {"is_npc":true,"for_item":["knife_combat","jerky"],
              "response":{"text":"Theirs: <topic_item>","topic":"TALK_DONE"}},
             {"for_item":["jar_glass"],
              "response":{"text":"Jar: <topic_item>","topic":"TALK_DONE"}}],
         "responses":[{"text":"Bye.","topic":"TALK_DONE"}]}
    ]));
    let name = |id: &str| data().item_definition(id).unwrap().name.clone();
    let theirs = |id| format!("Theirs: {}", name(id));
    let new = Setup::new(&rules, "guide");
    for (setup, is_new) in [(new, true), (earlier(new), false)] {
        let mut w = setup.start();
        give(&mut w, "knife_combat");
        give(&mut w, "jerky");
        assert_eq!(w.apply(Action::Step(Direction::South)), Outcome::Moved);
        let jar = w.place_single_by_id(p(0), "jar_glass").unwrap();
        let water = data().item_kind("water_clean").unwrap();
        w.place_liquid(jar, water, 1).unwrap();
        w.apply(Action::Step(Direction::North));
        assert_eq!(w.instance(jar).unwrap().position, None);
        open(&mut w);
        say(&mut w, "sell knife_combat");
        say(&mut w, "sell jerky");
        say(&mut w, "show");
        let mut expected = if is_new {
            vec![format!("Jar: {}", name("jar_glass")), theirs("jerky")]
        } else {
            vec![theirs("knife_combat")]
        };
        expected.push(if is_new {
            theirs("knife_combat")
        } else {
            theirs("jerky")
        });
        expected.push("Bye.".to_owned());
        assert_eq!(texts(&w), expected);
        setup.resume(&w);
    }
}

/// The chance of a trial by the numbers of BN: difficulty 30, plus 16 of the
/// player (intelligence and perception 8, no speech), less half of the 18 or
/// 19 that this resident rolled, is 37. Trust 3 counts twice and value 2 once
/// (45), a `mod` of TRUST times 2 adds 6 (51), and names in the wrong case add
/// nothing.
#[test]
fn chances_follow_the_formula_of_bn() {
    let persuade = |text: &str, mods: Value| {
        json!({"text":text,"trial":{"type":"PERSUADE","difficulty":30,"mod":mods},
               "success":{"topic":"TALK_GUIDE"},"failure":{"topic":"TALK_GUIDE"}})
    };
    let rules = camp(json!([topic(json!([
        persuade("plain", json!([])),
        persuade("trusting", json!([["TRUST", 2]])),
        persuade("wrong names", json!([["trust", 2], ["OWED", 5]])),
        {"text":"nice","topic":"TALK_GUIDE","opinion":{"trust":3,"value":2}}
    ]))]));
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    open(&mut w);
    let chance = |w: &World<'_>, text: &str| talk(w).replies[find(w, text)].trial.unwrap().1;
    assert_eq!(chance(&w, "plain"), 37);
    say(&mut w, "nice");
    assert_eq!(chance(&w, "plain"), 45);
    assert_eq!(chance(&w, "trusting"), 51);
    assert_eq!(chance(&w, "wrong names"), 45);
}

/// BN warns before a reply whose outcomes can turn the resident hostile, by
/// the anger or the effect. The flags are set on the replies that can be
/// chosen, never on a locked one and never in a campaign of 0.209.0.
#[test]
fn replies_that_can_start_a_fight_are_marked() {
    let rules = camp(json!([topic(json!([
        {"text":"calm","topic":"TALK_GUIDE","opinion":{"anger":19}},
        {"text":"insult","topic":"TALK_GUIDE","opinion":{"anger":20}},
        {"text":"attack","topic":"TALK_DONE","effect":"hostile"},
        {"text":"fight","topic":"TALK_DONE","effect":"insult_combat"},
        {"text":"sure","trial":{"type":"PERSUADE","difficulty":200},
         "success":{"topic":"TALK_GUIDE"},"failure":{"topic":"TALK_DONE","effect":"hostile"}},
        {"text":"risky","trial":{"type":"PERSUADE","difficulty":30},
         "success":{"topic":"TALK_GUIDE"},"failure":{"topic":"TALK_DONE","effect":"hostile"}},
        {"text":"mug","topic":"TALK_DONE","effect":["start_mugging","hostile"]}
    ]))]));
    let new = Setup::new(&rules, "guide");
    for (setup, marked) in [(new, true), (earlier(new), false)] {
        let mut w = setup.start();
        open(&mut w);
        let view = talk(&w);
        for reply in &view.replies {
            let dangerous = matches!(reply.text.as_str(), "insult" | "attack" | "risky");
            assert_eq!(reply.hostile, marked && dangerous, "{}", reply.text);
            assert!(!reply.helpless, "{}", reply.text);
        }
        assert!(lock(&w, "mug").is_some());
    }
}

/// An ally who is asked for a lesson in conversation rolls the trial of the
/// lessons: the account keeps the attempt, so the lesson screen does not ask
/// again. A campaign of 0.209.0 leaves the account alone.
#[test]
fn a_talk_about_lessons_uses_the_account_of_the_teacher() {
    let rules = camp(json!([
        topic(json!([{"text":"Bye.","topic":"TALK_DONE"}])),
        {"type":"npc_class","id":"teacher","name":"teacher","job_description":"I teach.",
         "skills":[{"skill":"speech","level":{"constant":5}}]},
        {"type":"npc","id":"tutor","name_suffix":"Tutor","class":"teacher","faction":"camp",
         "gender":"female","chat":"TALK_GUIDE"},
        {"type":"talk_topic","id":"TALK_FRIEND","dynamic_line":"Yes?","responses":[
            {"text":"Teach me.","condition":{"not":"is_by_radio"},
             "trial":{"type":"CONDITION","condition":{"not":{"or":[
                 {"npc_need":"thirst","amount":80},{"npc_need":"hunger","amount":160},
                 {"npc_need":"fatigue","level":"TIRED"},{"npc_has_effect":"asked_to_train"},
                 "u_driving","npc_driving"]}}},
             "success":{"topic":"TALK_TRAIN_PERSUADE"},
             "failure":{"topic":"TALK_DENY_TRAIN"}}]},
        {"type":"talk_topic","id":"TALK_DENY_TRAIN","dynamic_line":"No.",
         "responses":[{"text":"Oh.","topic":"TALK_DONE"}]},
        {"type":"talk_topic","id":"TALK_TRAIN_PERSUADE","dynamic_line":"Why?","responses":[
            {"text":"Come on, we're friends.",
             "trial":{"type":"PERSUADE","difficulty":0,
                      "mod":[["TRUST",6],["VALUE",2],["ANGER",-6]]},
             "success":{"topic":"TALK_TRAIN"},
             "failure":{"topic":"TALK_GUIDE",
                        "effect":{"npc_add_effect":"asked_to_train","duration":3600}}}]}
    ]));
    let new = Setup::new(&rules, "tutor");
    for (setup, account) in [(new, true), (earlier(new), false)] {
        let mut w = setup.start();
        w.interact_npc(ID, NpcAction::Follow).unwrap();
        open(&mut w);
        say(&mut w, "Teach me.");
        let offered = w.private_training(ID).unwrap().chance.unwrap();
        let chance = talk(&w).replies[find(&w, "Come on, we're friends.")]
            .trial
            .unwrap()
            .1;
        if account {
            assert_eq!(chance, offered);
        }
        let mut other = setup.resume(&w);
        let report = say(&mut w, "Come on, we're friends.");
        say(&mut other, "Come on, we're friends.");
        assert_eq!(state(&w), state(&other));
        let success = report.talk.unwrap().success.unwrap();
        let kept = w.training_accounts().and_then(|all| all.get(&ID));
        assert_eq!(kept.map(|a| a.attempts), account.then_some(1));
        if account && success {
            assert_eq!(w.private_training(ID).unwrap().chance, None);
        }
        setup.resume(&w);
    }
}

const SUPPORT: Point = Point { x: 1, y: 1 };

/// One collapse can kill the survivor and the resident at once. The clock does
/// not run then, but the finished game must still hold no open conversation
/// and no running job of a dead resident, or its save is refused. How: a talk
/// with an accepted job, both left at one point of health, and the floor
/// broken with many dice until both die, beside a case where only the
/// resident dies. Each game is saved and loaded.
#[test]
fn a_collapse_that_kills_both_ends_the_talk_and_the_job() {
    let rules = camp(json!([topic(json!([{"text":"Bye.","topic":"TALK_DONE"}]))]));
    let mut setup = Setup::new(&rules, "guide");
    setup.support = true;
    let mut w = setup.start();
    w.interact_npc(ID, NpcAction::Accept).unwrap();
    open(&mut w);
    let mut hurt = state(&w);
    hurt["community"]["npcs"][0]["hp"] = json!(1);
    let mut both = hurt.clone();
    // The one health value is the head or the torso on a scale of 100.
    let max = |part| both["injuries"]["parts"][part]["max_hp"].as_u64().unwrap();
    both["hp"] = json!(100_u64.div_ceil(max(0).max(max(1))));
    // The head and the torso, the two parts that the survivor dies of.
    for part in [0, 1] {
        both["injuries"]["parts"][part]["hp"] = json!(1);
    }
    for (start, dies) in [(both, true), (hurt, false)] {
        let mut seen = false;
        for seed in 1..=400_u64 {
            let mut start = start.clone();
            start["settlement"]["rolls"] = json!(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let mut w = setup.load(&start).unwrap();
            assert!(w.bash_at(SUPPORT).unwrap());
            let npc = w.npc(ID).unwrap();
            if npc.alive() || (w.hp() == 0) != dies {
                continue;
            }
            seen = true;
            assert!(w.conversation(ID).is_none());
            assert_eq!(npc.quest.as_ref().unwrap().status, QuestStatus::Failed);
            setup.resume(&w);
            break;
        }
        assert!(seen, "no dice kill the resident, survivor dies: {dies}");
    }
}

/// A reply can kill the resident or make an enemy of them. Either ends the talk,
/// and death fails the accepted job, or the save is refused. Such a reply is a
/// deed, so it takes a turn and the clock settles it. How: each reply leads
/// back to the same topic, so only the death or the anger can end the
/// conversation. Then the game is saved and loaded.
#[test]
fn a_reply_that_kills_or_angers_ends_the_talk() {
    // With an accepted job the talk opens on the question about it.
    let asked = json!({"type":"talk_topic","id":"TALK_MISSION_INQUIRE","responses":[
        {"text":"die","topic":"TALK_MISSION_INQUIRE","effect":"npc_die"},
        {"text":"attack","topic":"TALK_MISSION_INQUIRE","effect":"hostile"}
    ]});
    let rules = camp(json!([topic(json!([])), asked]));
    let setup = Setup::new(&rules, "guide");
    let mut start = setup.start();
    start.interact_npc(ID, NpcAction::Accept).unwrap();
    open(&mut start);
    for (text, dies) in [("die", true), ("attack", false)] {
        let mut w = start.clone();
        assert_eq!(say(&mut w, text).elapsed, 100, "{text}");
        for w in [&setup.resume(&w), &w] {
            let npc = w.npc(ID).unwrap();
            assert_eq!((!npc.alive(), npc.hostile), (dies, !dies), "{text}");
            assert!(w.conversation(ID).is_none(), "{text}");
            let status = npc.quest.as_ref().unwrap().status;
            assert_eq!(status == QuestStatus::Failed, dies, "{text}");
        }
    }
}

/// What: a friendly chat takes ten minutes and lifts the mood by three to ten
/// points. Why: BN's `morale_chat_activity` ends a talk with a companion. How:
/// give the reply of BN, look at the clock and the mood, and load the save.
#[test]
fn a_chat_takes_ten_minutes_and_lifts_the_mood() {
    let rules = camp(json!([topic(json!([
        {"text":"not bad","topic":"TALK_DONE","effect":["morale_chat_activity",
            {"npc_add_effect":"asked_to_socialize","duration":7000}]}
    ]))]));
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    open(&mut w);
    let report = say(&mut w, "not bad");
    assert_eq!(report.elapsed, 60_000);
    assert!(report.talk.unwrap().chatted);
    let loaded = setup.resume(&w);
    let mood = loaded.training().unwrap().morale_sources();
    let chat = mood.iter().find(|row| row.kind == "morale_chat").unwrap();
    assert!((3..=10).contains(&chat.points), "{}", chat.points);
}

/// What: the class of a hub mercenary has the trait Tough, which gives 20%
/// more health. Why: a resident had the health of somebody without traits.
/// How: compare the limit with BN's formula, load the save, refuse a save with
/// another limit, and start a game of an older release.
#[test]
fn a_tough_resident_has_more_health() {
    let setup = Setup::new(residents(), "robofac_merc_1");
    let w = setup.start();
    let merc = w.npc(ID).unwrap();
    assert!(w.resident_traits(merc).contains("TOUGH"));
    let plain = 60 + 3 * merc.strength;
    let tough = (f32::from(plain) * 1.2) as u16;
    assert_eq!((merc.hp, merc.max_hp()), (tough, tough));
    setup.resume(&w);

    let mut forged = state(&w);
    let row = &mut forged["community"]["npcs"][0]["features"]["build"];
    assert_eq!(*row, tough);
    *row = json!(tough + 1);
    assert!(setup.load(&forged).is_err());

    let old = Setup {
        wave: Wave::of_release("0.211.0"),
        ..setup
    };
    let w = old.start();
    assert_eq!(w.npc(ID).unwrap().max_hp(), plain);
    old.resume(&w);
}

/// A guide's opinion and the precision of the estimate change when they
/// join. Read both before and after that reply without altering either save.
#[test]
fn sizing_up_a_guide_uses_their_current_allegiance() {
    let rules = camp(json!([topic(json!([
        {"text":"join", "topic":"TALK_GUIDE", "effect":"follow",
         "opinion":{"trust":3, "fear":-1, "value":6, "anger":-2}},
        {"text":"bye", "topic":"TALK_DONE"}
    ]))]));
    let setup = Setup::new(&rules, "guide");
    let mut w = setup.start();
    open(&mut w);
    let before = state(&w);
    let estimate = w.size_up_resident(ID).unwrap();
    let strength = i32::from(w.npc(ID).unwrap().strength);
    let range = estimate.stats[0].as_ref().unwrap();
    // Per 8 and Int 8 give ability 32, a three-point interval for Str.
    assert!(range.contains(&strength));
    assert_eq!(range.end - range.start, 3);
    assert!(estimate.stats[1..].iter().all(Option::is_none));
    assert_eq!(estimate.fatigue, None);
    assert_eq!(w.resident_opinion(ID), Some([0; 4]));
    assert_eq!(state(&w), before);
    say(&mut w, "join");
    let w = setup.resume(&w);
    let before = state(&w);
    let estimate = w.size_up_resident(ID).unwrap();
    assert_eq!(estimate.stats[0], Some(strength..strength + 1));
    assert_eq!(estimate.stats.map(|r| r.unwrap().len()), [1, 1, 2, 2]);
    assert_eq!(estimate.fatigue, Some(0));
    assert_eq!(w.resident_opinion(ID), Some([3, -1, 6, -2]));
    assert_eq!(state(&w), before);
}
