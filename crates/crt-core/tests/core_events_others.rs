//! BN `data/json/lua/marloss_evangelists.lua`: the two replies of Tarius Indigo
//! that force a Marloss berry into the survivor's mouth.
use crt_core::{
    character::CharacterProfile,
    community::{CommunityCatalog, NpcAction},
    Calendar, Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const ID: u32 = 1;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

/// One evangelist whose two replies lead to BN's topics.
fn camp() -> &'static CommunityCatalog {
    static DATA: OnceLock<CommunityCatalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut rows = vec![
            json!({"type":"skill","id":"speech","name":"Speech"}),
            json!({"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1,"power":5}),
            json!({"type":"npc_class","id":"helper","name":"helper","job_description":"I help."}),
            json!({"type":"npc","id":"guide","name_suffix":"Guide","class":"helper",
                   "faction":"camp","gender":"male","chat":"TALK_GUIDE"}),
            json!({"type":"talk_topic","id":"TALK_GUIDE","dynamic_line":"Try one!","responses":[
                {"text":"Uh, sure?","topic":"TALK_MARLOSS_EVAN_TARIUS_MARLOSS_1b"},
                {"text":"Black out.","topic":"TALK_MARLOSS_EVAN_TARIUS_MARLOSS_1c"}]}),
        ];
        for id in ["1b", "1c"] {
            rows.push(json!({"type":"talk_topic","dynamic_line":"...",
                "id":format!("TALK_MARLOSS_EVAN_TARIUS_MARLOSS_{id}"),
                "responses":[{"text":"...","topic":"TALK_DONE"}]}));
        }
        CommunityCatalog::from_json(&Value::Array(rows).to_string()).unwrap()
    })
}

fn yard() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..........",".........."],"fill_ter":"t_floor"}))
            .unwrap();
    World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap()
}

fn start(wave: Wave, traits: &[&str]) -> World<'static> {
    let mut w = yard();
    w.enable_wave(wave).unwrap();
    let profile = CharacterProfile::valley(Survivor::new(data()), 0);
    w.set_survivor(profile.survivor(data())).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_martial_arts(0, &[]).unwrap();
    w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
    w.enable_needs().unwrap();
    w.enable_mutations(traits).unwrap();
    w.enable_community(camp()).unwrap();
    assert_eq!(w.spawn_npc("guide", Point { x: 1, y: 0 }).unwrap(), ID);
    w
}

fn say(w: &mut World<'_>, text: &str) {
    let view = w.conversation(ID).expect("an open conversation");
    let index = view.replies.iter().position(|r| r.text == text).unwrap();
    w.interact_npc(ID, NpcAction::Reply(index)).unwrap();
}

fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// The forced berry runs the eating rules: a survivor of its color has the
/// communion and craves the other colors. A save in mid-talk resumes first.
#[test]
fn the_forced_berry_acts_like_an_eaten_one() {
    let mut w = start(Wave::CURRENT, &["MARLOSS"]);
    w.interact_npc(ID, NpcAction::Open).unwrap();
    let saved = w.snapshot().unwrap();
    let mut w = start(Wave::CURRENT, &["MARLOSS"]);
    w.restore_snapshot(&saved, |_| Ok(yard())).unwrap();
    assert!(!w.has_addiction("marloss_b"));
    say(&mut w, "Uh, sure?");
    let cravings = w.addictions().expect("cravings");
    assert!(cravings.contains_key("marloss_b") && cravings.contains_key("marloss_y"));
}

/// The rejection: pain, damage to the whole body, the colors lost and the
/// aversion gained. Checked before and after the reply.
#[test]
fn the_rejection_hurts_and_ends_the_colors() {
    let mut w = start(Wave::CURRENT, &["MARLOSS_BLUE"]);
    w.interact_npc(ID, NpcAction::Open).unwrap();
    let hp = w.hp();
    say(&mut w, "Black out.");
    assert!(w.has_mutation("MARLOSS_AVOID"));
    assert!(!w.has_mutation("MARLOSS_BLUE"));
    assert!(
        w.injuries().expect("injuries").pain() >= 130,
        "{}",
        w.injuries().expect("injuries").pain()
    );
    assert!(w.hp() < hp);
}

/// A campaign of an older release reads the same replies and nothing happens.
#[test]
fn an_older_campaign_is_not_force_fed() {
    let old = Wave::of_release("0.209.0").unwrap();
    for reply in ["Uh, sure?", "Black out."] {
        let mut w = start(old, &["MARLOSS"]);
        w.interact_npc(ID, NpcAction::Open).unwrap();
        let (hp, pain) = (w.hp(), w.injuries().expect("injuries").pain());
        say(&mut w, reply);
        assert_eq!((w.hp(), w.injuries().expect("injuries").pain()), (hp, pain));
        assert!(w.has_mutation("MARLOSS") && !w.has_mutation("MARLOSS_AVOID"));
        assert!(w.addictions().map_or(true, |a| a.is_empty()));
        state(&w);
    }
}
