//! Every variable of a dialogue has one value. A save of BN brings some, and
//! later the missions and the conversations write them.
use super::*;
use crate::Wave;
use serde_json::Value;

const RANCH: &str = "npctalk_var_recruit_general_Nunez_Tacoma";
const HAPPY: &str = "npctalk_var_counter_refugee_center_refugee_happiness";
const LOGGER: &str = "npctalk_var_dialogue_first_meeting_talked_to_logger";
/// The first topic of the neighbour with a job.
const GUEST: &str = "TALK_NPC_EVAC_SURVIVOR";
const OLD: &str = "npctalk_var_a_b_untouched";

/// A save of BN with these variables of the player. A topic and the variables
/// of the resident stand for each neighbour beside them. The guest of the
/// refugee center waits for supplies that the player carries.
fn street(values: Value, neighbours: &[(&str, Value)]) -> World<'static> {
    imported(&save(values, neighbours), 1)
}

fn save(values: Value, neighbours: &[(&str, Value)]) -> BnSave {
    let waiting = |topic: &str| topic == GUEST;
    let giver = neighbours.iter().position(|(topic, _)| waiting(topic));
    let job = giver.map(|i| {
        json!({"uid":7,"type_id":"MISSION_REFUGEE_Uyen_2","npc_id":2 + i,"player_id":1,
            "status":"in_progress","deadline":0,"follow_up":"MISSION_NULL"})
    });
    let player = json!({"turn":43200,"player":{"id":1,"name":"Explorer","abs_pos":[2404,2400,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,"values":values,
        "active_missions":job.iter().map(|job| &job["uid"]).collect::<Vec<_>>(),
        "inv":[{"typeid":"bandages","charges":30}]},"active_monsters":[]});
    let master = json!({"next_mission_id":8,"active_missions":Vec::from_iter(job)});
    let places = [[2403, 2400, 0], [2403, 2401, 0], [2404, 2401, 0]];
    let npcs: Vec<_> = (2..)
        .zip(neighbours)
        .zip(places)
        .map(|((id, (topic, values)), place)| {
            let jobs = if waiting(topic) {
                json!([7])
            } else {
                json!([])
            };
            json!({"id":id,"name":format!("Neighbor {id}"),"abs_pos":place,"my_fac":"no_faction",
                "myclass":"NC_SCAVENGER","attitude":1,"str_max":9,"int_max":8,"per_max":8,
                "op_of_u":{"trust":0,"value":0,"fear":0,"anger":0},"inv":[],"values":values,
                "personality":{"aggression":0},
                "chatbin":{"first_topic":topic,"missions_assigned":jobs},
                "body":{"torso":{"hp_cur":83,"hp_max":87}}})
        })
        .collect();
    let region = json!({"layers":vec![json!([["field",32400]]);21],"npcs":npcs});
    fixture(player, master, region)
}

fn state(w: &World<'_>) -> Value {
    serde_json::from_slice(&bytes(w)).unwrap()
}

/// The value of a variable of the player. A save must hold it only once.
fn value(w: &World<'_>, key: &str) -> Option<String> {
    let saved = state(w);
    let places = ["/community/events/variables/player", "/community/talk/vars"];
    let found = places.iter().filter_map(|at| saved.pointer(at)?.get(key));
    let found: Vec<_> = found.collect();
    assert!(found.len() < 2, "{key} is kept twice: {found:?}");
    let value = found.first().map(|v| v.as_str().unwrap().to_owned());
    let all = w.dialogue_variables().unwrap();
    assert_eq!(all.player.get(key), value.as_ref());
    value
}

/// Open the talk with a neighbour from their first topic.
fn visit(w: &mut World<'_>, id: u32) -> String {
    let id = id - 1;
    if w.conversation(id).is_some() {
        w.interact_npc(id, NpcAction::Leave).unwrap();
    }
    w.interact_npc(id, NpcAction::Open).unwrap();
    w.conversation(id).unwrap().line
}

/// Find work for two refugees on the ranch. The steps are values of a single
/// variable, and the save of BN stops at one of them. The same words must
/// follow as in a game that had all steps, with a reload after each of them.
#[test]
fn a_talk_changes_an_imported_variable() {
    const HIRE: &str = "Hey, are you looking for workers here?  I know a couple people back at the refugee center that might be willing to come.";
    const NEWS: &str = "I spoke to the foreman over at Tacoma Ranch.  If you're willing to put in the work, they'll find some work for you over there.";
    const LAST: &str = "Dana wanted me to be the one to let you know: they've got work for you over at the ranch.  You could get out of here if you want.";
    let people = [
        ("TALK_RANCH_FOREMAN", json!({})),
        ("TALK_REFUGEE_Dana_Tacoma", json!({})),
        ("TALK_REFUGEE_Pablo_2", json!({})),
    ];
    let (foreman, dana, pablo) = (2, 3, 4);
    for (values, words) in [
        (json!({}), "Huh.  I've made"),
        (json!({RANCH:"phase_1"}), "Have you heard anything back"),
    ] {
        let start = street(values, &people);
        let mut w = start.clone();
        let check = |w: &mut World<'static>, phase: &str| {
            assert_eq!(value(w, RANCH).as_deref(), Some(phase));
            *w = resume(&start, w);
            assert_eq!(value(w, RANCH).as_deref(), Some(phase));
        };
        assert!(visit(&mut w, dana).starts_with(words));
        check(&mut w, "phase_1");
        // The line on screen is still the one from before the visit.
        assert!(w.conversation(dana - 1).unwrap().line.starts_with(words));
        assert!(!offers(&w, dana - 1, NEWS));
        visit(&mut w, foreman);
        answer(&mut w, foreman - 1, HIRE);
        check(&mut w, "phase_2");
        visit(&mut w, foreman);
        assert!(!offers(&w, foreman - 1, HIRE));
        visit(&mut w, dana);
        check(&mut w, "phase_1");
        answer(&mut w, dana - 1, NEWS);
        check(&mut w, "phase_3");
        visit(&mut w, pablo);
        assert!(offers(&w, pablo - 1, LAST));
    }
    // The news is good for one visit, because Dana then asks again.
    let start = street(json!({RANCH:"phase_2"}), &people);
    let mut w = start.clone();
    visit(&mut w, dana);
    let mut w = resume(&start, &w);
    assert!(offers(&w, dana - 1, NEWS));
    assert!(visit(&mut w, dana).starts_with("Have you heard anything back"));
    assert!(!offers(&w, dana - 1, NEWS));
}

/// Two loggers from a save of BN, one of whom has not talked to the player. A
/// variable of a resident changes for them alone and stays changed.
#[test]
fn a_talk_changes_an_imported_variable_of_one_resident() {
    let logger = |value: &str| ("TALK_NPC_LUMBERMILL_LOGGER", json!({LOGGER:value}));
    let people = [
        ("TALK_RANCH_FOREMAN", json!({})),
        logger("no"),
        logger("no"),
    ];
    let start = street(json!({}), &people);
    let values = |w: &World<'_>| {
        assert!(w.mission_variables().unwrap().residents.is_empty());
        let all = w.dialogue_variables().unwrap().residents;
        [2, 3].map(|id| all[&id][LOGGER].clone())
    };
    assert_eq!(values(&start), ["no", "no"]);
    let mut w = resume(&start, &start);
    assert_eq!(visit(&mut w, 3), "A stranger out here?  Who are you?");
    assert!(offers(&w, 2, "Nice to meet you."));
    let mut w = resume(&start, &w);
    assert!(offers(&w, 2, "Nice to meet you."));
    assert_eq!(values(&w), ["yes", "no"]);
    assert!(visit(&mut w, 3).starts_with("Hello there."));
    assert_eq!(visit(&mut w, 4), "A stranger out here?  Who are you?");
}

/// A mission still owns the variable that it writes: the talk reads the
/// imported number, then the one after the report, and cannot keep its own.
#[test]
fn a_mission_keeps_its_imported_variable() {
    let people = [
        (GUEST, json!({})),
        ("TALK_REFUGEE_Rhyzaea_Situation", json!({})),
    ];
    let start = street(json!({HAPPY:"4",RANCH:"phase_1"}), &people);
    let mut w = start.clone();
    assert!(visit(&mut w, 3).starts_with("There have been a lot of improvements"));
    w.interact_npc(1, report()).unwrap();
    assert_eq!(value(&w, HAPPY).as_deref(), Some("5"));
    let mut w = resume(&start, &w);
    assert!(visit(&mut w, 3).starts_with("It's tense here."));
    let missions = &w.mission_variables().unwrap().player;
    assert_eq!(missions[HAPPY], "5");
    assert!(!missions.contains_key(RANCH));
}

/// A changed save cannot give a variable two owners, and it cannot change or
/// drop an imported one that no topic writes.
#[test]
fn a_save_cannot_move_or_lose_an_imported_variable() {
    let people = [("TALK_RANCH_FOREMAN", json!({OLD:"a"}))];
    let start = street(json!({HAPPY:"4",RANCH:"phase_1",OLD:"b"}), &people);
    let good = state(&start);
    let load = |saved: &Value| {
        let saved = serde_json::from_value(saved.clone()).unwrap();
        start.clone().restore_snapshot(&saved, |_| unreachable!())
    };
    load(&good).unwrap();
    let missions = "/community/events/variables/player";
    let player = "/community/talk/vars";
    let resident = "/community/npcs/0/features/talk/vars";
    for (at, key, value) in [
        (missions, RANCH, Some("phase_1")),
        (missions, HAPPY, None),
        (player, HAPPY, Some("4")),
        (player, OLD, Some("a")),
        (player, OLD, None),
        (resident, OLD, Some("b")),
        (resident, OLD, None),
        (resident, RANCH, Some("phase_1")),
    ] {
        let mut bad = good.clone();
        let vars = bad.pointer_mut(at).unwrap().as_object_mut().unwrap();
        match value {
            Some(value) => vars.insert(key.into(), json!(value)),
            None => vars.remove(key),
        };
        assert!(load(&bad).is_err(), "{at} {key} {value:?}");
    }
    for (at, key) in [("/community", "talk"), ("/community/npcs/0", "features")] {
        let mut bad = good.clone();
        let row = bad.pointer_mut(at).unwrap().as_object_mut().unwrap();
        assert!(row.remove(key).is_some());
        assert!(load(&bad).is_err(), "{key}");
    }
}

/// The rules of the wave decide who keeps an imported variable. Earlier games
/// leave all of them with the missions, so their saves stay the same.
#[test]
fn only_the_new_rules_hand_over_imported_variables() {
    let people = [("TALK_RANCH_FOREMAN", json!({LOGGER:"no"}))];
    let save = save(json!({HAPPY:"4",RANCH:"phase_1"}), &people);
    let new = imported(&save, 1);
    let vars = new.mission_variables().unwrap();
    assert_eq!((vars.player.len(), vars.residents.len()), (1, 0));
    let all = new.dialogue_variables().unwrap();
    assert_eq!((all.player.len(), all.residents.len()), (2, 1));
    let mut raw = serde_json::to_value(&save).unwrap();
    raw.as_object_mut().unwrap().remove("atlas");
    let mut save: BnSave = serde_json::from_value(raw).unwrap();
    for release in ["0.206.0", "0.207.0", "0.208.0"] {
        save.wave = Wave::of_release(release);
        let old = imported(&save, 1);
        assert_eq!(old.mission_variables(), Some(&all), "{release}");
        assert_eq!(old.dialogue_variables().as_ref(), Some(&all));
        let saved = state(&old);
        assert!(saved["community"].get("talk").is_none());
        assert!(saved["community"]["npcs"][0].get("features").is_none());
        resume(&old, &old);
    }
}

/// Effects that add to a variable or remove it start from the value that came
/// with the save, on both sides, and a removed one stays away after a reload.
/// No topic of BN removes one, so this is a small copy of a camp.
#[test]
fn a_talk_counts_on_and_forgets_imported_variables() {
    const COUNT: &str = "npctalk_var_a_b_n";
    let key = json!({"type":"a","context":"b"});
    let with = |more: Value| {
        let mut row = key.clone();
        let more = more.as_object().unwrap().clone();
        row.as_object_mut().unwrap().extend(more);
        row
    };
    let is = |side: &str, n: u8| with(json!({side:"n","op":"==","value":n}));
    let both = |n: u8| json!({"and":[is("u_compare_var", n), is("npc_compare_var", n)]});
    let mut replies = vec![
        json!({"text":"more","topic":"TALK_GUIDE","effect":[
            with(json!({"u_adjust_var":"n","adjustment":1})),
            with(json!({"npc_adjust_var":"n","adjustment":1}))]}),
        json!({"text":"forget","topic":"TALK_GUIDE","effect":[
            with(json!({"u_lose_var":"n"})), with(json!({"npc_lose_var":"n"}))]}),
    ];
    replies.extend(
        [0, 1, 41, 42]
            .map(|n: u8| json!({"text":n.to_string(),"topic":"TALK_GUIDE","condition":both(n)})),
    );
    let catalog = CommunityCatalog::from_json(
        &json!([
            {"type":"skill","id":"speech","name":"Speech"},
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1,"power":5},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"I help."},
            {"type":"npc","id":"guide","name_suffix":"Guide","class":"helper","faction":"camp",
             "gender":"female","chat":"TALK_GUIDE"},
            {"type":"talk_topic","id":"TALK_GUIDE","dynamic_line":"<utalk_var_a_b_n>",
             "responses":replies}
        ])
        .to_string(),
    )
    .unwrap();
    let mut start = speaker(&catalog, "guide", 1, false);
    let events = start.community.as_mut().unwrap().state.events.as_mut();
    let vars = &mut events.unwrap().variables;
    let old = std::collections::BTreeMap::from([(COUNT.to_owned(), "41".to_owned())]);
    vars.residents.insert(1, old.clone());
    vars.player = old;
    start.enable_wave(Wave::CURRENT).unwrap();
    let mut w = start.clone();
    w.interact_npc(1, NpcAction::Open).unwrap();
    for (reply, count, kept) in [
        ("41", 41, Some("41")),
        ("more", 42, Some("42")),
        ("forget", 0, None),
        ("more", 1, Some("1")),
        ("forget", 0, None),
    ] {
        answer(&mut w, 1, reply);
        w = resume(&start, &w);
        assert!(offers(&w, 1, &count.to_string()), "{reply}");
        assert_eq!(value(&w, COUNT).as_deref(), kept);
        assert_eq!(w.conversation(1).unwrap().line, kept.unwrap_or("????"));
        let all = w.dialogue_variables().unwrap().residents;
        let own = all.get(&1).and_then(|vars| vars.get(COUNT));
        assert_eq!(own.map(String::as_str), kept);
    }
}
