//! Start at a native teacher's side and use only normal community inputs.
use super::*;
use crate::{compat, controls::CommunityInput};
use crt_core::BnSave;
use serde_json::json;
use std::fs;

fn imported() -> Session<'static> {
    imported_with(None)
}

fn imported_with(activity: Option<serde_json::Value>) -> Session<'static> {
    imported_teacher(activity, Default::default(), |_| {})
}

pub(super) fn imported_teacher(
    activity: Option<serde_json::Value>,
    campaign_rules: crate::mission::CampaignRules,
    edit: impl FnOnce(&mut serde_json::Value),
) -> Session<'static> {
    imported_student(campaign_rules, |player, npc| {
        if let Some(activity) = activity {
            player["activity"] = activity;
        }
        edit(npc);
    })
}

pub(super) fn imported_student(
    campaign_rules: crate::mission::CampaignRules,
    edit: impl FnOnce(&mut serde_json::Value, &mut serde_json::Value),
) -> Session<'static> {
    imported_with_catalog(campaign_rules, checkout(), Default::default(), edit)
}

pub(super) fn imported_with_catalog(
    campaign_rules: crate::mission::CampaignRules,
    catalog: &'static (Catalog, MapLibrary),
    powers: crate::mission::PowerOptions,
    edit: impl FnOnce(&mut serde_json::Value, &mut serde_json::Value),
) -> Session<'static> {
    imported_at(campaign_rules, catalog, powers, (43_200, "t_floor"), edit)
}

pub(super) fn imported_at(
    campaign_rules: crate::mission::CampaignRules,
    (data, maps): &'static (Catalog, MapLibrary),
    powers: crate::mission::PowerOptions,
    (turn, terrain): (u32, &str),
    edit: impl FnOnce(&mut serde_json::Value, &mut serde_json::Value),
) -> Session<'static> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let folder = std::env::temp_dir().join(format!(
        "crt-style-teacher-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&folder).unwrap();
    fs::create_dir_all(folder.join("maps/-1.-1.0")).unwrap();
    let mut player = json!({"turn":turn,"player":{
        "id":1,"name":"Kai","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"active_missions":[7],
        "martial_arts_data":{"ma_styles":["style_judo"],"style_selected":"style_judo"}
    }});
    let master = json!({"active_missions":[{
        "uid":7,"type_id":"MISSION_GET_ANTIBIOTICS","npc_id":2,"player_id":1,
        "status":"in_progress","deadline":44000
    }]});
    let mut region = json!({"layers":vec![json!([["field",32400]]);21],
        "npcs":[{"id":2,"name":"Tutor","abs_pos":[-8,-7,0],"my_fac":"no_faction",
          "myclass":"NC_DOCTOR","attitude":1,"str_max":9,"inv":[],
          "martial_arts_data":{"ma_styles":["style_none","style_kicks","style_wingchun",
            "style_judo","style_karate","style_aikido"]},
          "skills":{"speech":{"level":5}},
          "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions_assigned":[7]},
          "body":{"torso":{"hp_cur":83,"hp_max":87}}}]});
    edit(&mut player["player"], &mut region["npcs"][0]);
    let map = json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[[terrain,144]],"items":[6,5,[{"typeid":"antibiotics","charges":1}]]}]);
    for (name, value) in [
        ("source.sav", player),
        ("master.gsav", master),
        ("o.-1.-1", region),
    ] {
        fs::write(folder.join(name), format!("# version 30\n{value}")).unwrap();
    }
    fs::write(folder.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
    let save = BnSave::load_world(&folder.join("source.sav"), data).unwrap();
    fs::remove_dir_all(folder).unwrap();
    let save = imported_for_rules(save, campaign_rules);
    let mut game = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        powers,
        campaign_rules,
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    let setup = compat::Options::default()
        .setup(data, None, Some(save))
        .unwrap();
    compat::activate(&mut game, data, setup, &[]).unwrap();
    Session::new(game)
}

pub(super) fn panel(run: &Session, labels: &[(&str, &str)]) {
    for (cols, rows) in [(56, 21), (80, 24)] {
        for language in [Language::Ko, Language::En] {
            let frame = View {
                language,
                color: false,
            }
            .frame(run, cols, rows);
            assert!(frame.lines().count() <= usize::from(rows), "{frame}");
            assert!(
                frame.lines().all(|s| s.width() <= usize::from(cols)),
                "{frame}"
            );
            for (ko, en) in labels {
                assert!(frame.contains(language.text(ko, en)), "{frame}");
            }
        }
    }
}

/// Scroll across the style/skill boundary, switch menus and reload on a
/// middle row. Only the confirmed style may enter the survivor's list.
#[test]
fn style_training_menu_keeps_the_same_subject_through_replay_and_reload() {
    let mut run = imported();
    run.replay("\"y").unwrap();
    assert_eq!(run.community_info()["selected_style"], "style_wingchun");
    assert_eq!(
        run.community_info()["teachable_styles"][1]["name"],
        "Karate"
    );
    panel(
        &run,
        &[
            ("무술 30분", "Style 30m"),
            ("J/K 1/4", "J/K 1/4"),
            ("Z 보상 교습", "Z reward lesson"),
        ],
    );
    run.key('k').unwrap();
    let mut physical = resume(&run);
    assert_eq!(physical.community_info()["selected_skill"], "speech");
    assert!(physical.community_info().get("selected_style").is_none());
    physical.replay("z.").unwrap();
    let lesson = physical.mission.world.pending_lesson(1).unwrap();
    assert!(!lesson.is_style());
    assert_eq!(lesson.subject_id(), "speech");

    run.replay("jjzyz").unwrap();
    let mut run = resume(&run);
    assert_eq!(run.community.input, CommunityInput::Train);
    assert_eq!(run.community_info()["selected_style"], "style_karate");
    assert!(run.community_info().get("selected_skill").is_none());
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    panel(
        &run,
        &[
            ("J/K 2/4", "J/K 2/4"),
            ("최대 60초", "up to 60s"),
            ("보고하고 배우기", "Report and train"),
        ],
    );
    run.key('.').unwrap();
    let mut run = resume(&run);
    assert_eq!(run.mission.world.pending_lesson(1).unwrap().worked, 6000);
    run.replay("\"z").unwrap();
    let mut run = resume(&run);
    let info = run.community_info();
    assert_eq!(info["selected_style"], "style_karate");
    assert_eq!(info["remaining_moves"], 174000);
    panel(
        &run,
        &[
            ("수업 계속", "Resume lesson"),
            ("style_karate", "style_karate"),
            ("최대 60초", "up to 60s"),
        ],
    );
    run.key('.').unwrap();
    // The original terrain, weather and worn layers affect speed. Stop
    // when the class actually ends, including the last partial minute.
    for _ in 2..60 {
        if run.mission.world.pending_lesson(1).is_none() {
            break;
        }
        run.replay("\"z.").unwrap();
    }
    let mut run = resume(&run);
    let w = &run.mission.world;
    assert!(w.known_styles().any(|s| s.id == "style_karate"));
    assert_eq!(w.martial_style().unwrap().id, "style_judo");
    assert_eq!(w.training().unwrap().experience, 0);
    assert!(w.pending_lesson(1).is_none());
    assert_eq!(w.npc(1).unwrap().credit, 0);
    let mut replay = imported();
    replay.replay(run.commands()).unwrap();
    assert_eq!(crate::report(&replay.mission), crate::report(&run.mission));
    run.replay("\"y").unwrap();
    assert_eq!(
        run.community_info()["teachable_styles"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        run.community_info()["teachable_styles"][1]["id"],
        "style_aikido"
    );
    assert!(run.key('z').is_err());
}

/// Save the untouched last tick, reopen the confirmation in both languages
/// and finish it once. There must be no success dialogue for the active job.
#[test]
fn native_training_resumes_a_bn_activity_before_the_first_crt_turn() {
    let mut session = imported_with(Some(json!({
        "type":"ACT_TRAIN","index":2,"name":"style_karate","actor":null,
        "moves_total":180000,"moves_left":21,"values":[1]
    })));
    let initial = crate::report(&session.mission);
    assert_eq!(initial["bn_import"]["lesson"]["remaining"], 21);
    assert_eq!(initial["mission_lessons"]["1"]["worked"], 179979);
    assert!(initial["mission_lessons"]["1"].get("mission").is_none());
    session.replay("\"z").unwrap();
    let mut run = resume(&session);
    panel(
        &run,
        &[
            ("BN 수업 계속", "Resume BN lesson"),
            ("179979/180000", "179979/180000"),
        ],
    );
    assert_eq!(run.community_info()["remaining_moves"], 100);
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    run.key('.').unwrap();
    let mut run = resume(&run);
    let report = crate::report(&run.mission);
    assert_eq!(report["elapsed_moves"], 100);
    assert_eq!(report["npcs"][0]["quest"], initial["npcs"][0]["quest"]);
    assert_eq!(report["npcs"][0]["credit"], initial["npcs"][0]["credit"]);
    assert_eq!(report["community_report"]["input"], "train");
    assert!(report["community_report"]["completed"].is_null());
    assert_eq!(report["mission_lessons"]["1"]["finished_at"], 100);
    assert!(run
        .mission
        .world
        .known_styles()
        .any(|s| s.id == "style_karate"));
    run.key('"').unwrap();
    let npc = run.mission.world.npc(1).unwrap();
    assert!(!run.community.can_read_reply(&run.mission, npc));
    assert!(run.key('l').is_err());
    assert_eq!(run.mission.world.elapsed_moves(), 100);
    run.key('r').unwrap();
    assert_eq!(crate::report(&run.mission), initial);
}
