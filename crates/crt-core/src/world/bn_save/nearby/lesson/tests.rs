use super::*;
use crate::Catalog;
use serde_json::json;
use std::{fs, path::Path, sync::OnceLock};

fn speech() -> Value {
    json!({"type":"ACT_TRAIN","actor":null,"index":6,"position":0,"name":"speech",
        "targets":[],"values":[1],"auto_resume":false,"moves_total":8500,"moves_left":6681})
}

// Reduced native records. Both NPCs have the same name and the first one
// is closer. The distant second resident is the only teacher with id 6.
fn imported() -> &'static (Catalog, BnSave) {
    static SOURCE: OnceLock<(Catalog, BnSave)> = OnceLock::new();
    SOURCE.get_or_init(|| {
        let data = Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap();
        let root = std::env::temp_dir().join(format!("crt-bn-lesson-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
        let sav = root.join("student.sav");
        let player = json!({"turn":17,"player":{
            "id":1,"name":"Student","abs_pos":[-7,-7,0],"stamina":8000,"focus_pool":31,
            "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"skills":{"speech":{"level":1,"exercise":73}},
            "activity":speech(),"backlog":[]}});
        let source = format!("# version 30\n{player}");
        fs::write(&sav, &source).unwrap();
        let mut tutor = json!({"id":6,"name":"Guide","abs_pos":[-11,-11,0],
            "my_fac":"no_faction","myclass":"NC_DOCTOR","attitude":1,"str_max":8,"inv":[],
            "skills":{"speech":{"level":5}},"ma_styles":["style_none","style_wingchun"],
            "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","skill":"none"},
            "body":{"torso":{"hp_cur":80,"hp_max":80}}});
        let mut neighbor = tutor.clone();
        neighbor["id"] = json!(9);
        neighbor["abs_pos"] = json!([-8,-7,0]);
        neighbor["skills"] = json!({"speech":2});
        tutor["op_of_u"] = json!({"owed":5000});
        let region = json!({"layers":vec![json!([["field",32400]]);21],"npcs":[neighbor,tutor]});
        fs::write(root.join("o.-1.-1"), format!("# version 30\n{region}")).unwrap();
        let map = json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",144]]}]);
        fs::write(root.join("maps/-1.-1.0/-1.-1.0.map"),map.to_string()).unwrap();
        let save = BnSave::load_world(&sav, &data);
        assert_eq!(fs::read_to_string(&sav).unwrap(), source);
        fs::remove_dir_all(root).unwrap();
        (data, save.unwrap())
    })
}

/// Round-trip a partially worked skill without the source files. A teacher
/// can be out of talking range and have a different CRT resident number.
#[test]
fn native_lesson_joins_by_original_id_after_import() {
    let (data, original) = imported();
    let bytes = serde_json::to_vec(original).unwrap();
    let save: BnSave = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        save.native_lesson(),
        Some(&NativeLesson {
            teacher: 6,
            subject: "speech".into(),
            total: 8500,
            remaining: 6681,
            paused: false,
            expert: None,
        })
    );
    let mut world = save.build_nearby(data).unwrap();
    assert_eq!(save.native_lesson_teacher(&world), None);
    world.import_bn_save(&save).unwrap();
    world
        .enable_vehicles(data.vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut world).unwrap();
    assert_eq!(save.native_lesson_teacher(&world), Some(2));
    let student = world.training().unwrap();
    assert_eq!(student.focus, 31);
    assert_eq!(student.practice.get("speech"), Some(&73));
    assert_eq!(serde_json::to_vec(&save).unwrap(), bytes);
}

/// Preserve the first suspended lesson, respect an active one, and do not
/// promote an arbitrary backlog entry or a different training activity.
#[test]
fn native_lesson_prefers_current_and_only_resumes_the_front() {
    let mut style = speech();
    style["name"] = json!("style_wingchun");
    style["moves_total"] = json!(180000);
    style["moves_left"] = json!(90000);
    let mut save = imported().1.clone();
    save.native_lesson = None;
    save.read_lesson(&json!({"activity":{"type":"ACT_NULL"},"backlog":[speech()]}));
    let paused = save.native_lesson().unwrap();
    assert!(paused.paused);
    assert_eq!(paused.remaining, 6681);
    save.read_lesson(&json!({"activity":style,"backlog":[speech()]}));
    let active = save.native_lesson().unwrap();
    assert!(!active.paused);
    assert_eq!(
        (active.subject.as_str(), active.remaining),
        ("style_wingchun", 90000)
    );
    save.native_lesson = None;
    save.read_lesson(
        &json!({"activity":{"type":"ACT_TRAIN_SKILL"},"backlog":[{"type":"ACT_READ"},speech()]}),
    );
    assert!(save.native_lesson().is_none());
}

/// Bad optional BN records must leave the survivor usable without inventing
/// a teacher, a completed reward or an unsupported spell.
#[test]
fn native_lesson_omits_unusable_bn_activities_with_a_warning() {
    for (field, value) in [
        ("actor", json!({})),
        ("auto_resume", json!(true)),
        ("targets", json!([1])),
        ("values", json!([2])),
        ("index", json!(0)),
        ("index", json!(9)),
        ("index", json!(99)),
        ("name", json!("spell_unknown")),
        ("name", json!("")),
        ("position", json!(-1)),
        ("moves_total", json!(9000)),
        ("moves_total", json!(4294967296_u64)),
        ("moves_left", json!(0)),
        ("moves_left", json!(-1)),
        ("moves_left", json!(8501)),
    ] {
        let mut save = imported().1.clone();
        save.native_lesson = None;
        let mut row = speech();
        row[field] = value;
        save.read_lesson(&json!({"activity":row}));
        assert!(save.native_lesson().is_none(), "{row}");
        assert!(save.warnings().iter().any(|s| s.contains("BN lesson")));
        save.validate().unwrap();
    }
}

/// Old CRT imports must retain their exact omitted-field encoding. A claimed
/// lesson in a checkpoint must still match the resident and work bounds.
#[test]
fn native_lesson_validates_checkpoint_and_legacy_absence() {
    let mut old = serde_json::to_value(&imported().1).unwrap();
    let original = old
        .as_object_mut()
        .unwrap()
        .remove("native_lesson")
        .unwrap();
    let legacy: BnSave = serde_json::from_value(old.clone()).unwrap();
    legacy.validate().unwrap();
    assert!(legacy.native_lesson().is_none());
    assert_eq!(serde_json::to_value(legacy).unwrap(), old);
    for (key, bad) in [
        ("teacher", json!(9)),
        ("subject", json!("unknown")),
        ("remaining", json!(0)),
        ("remaining", json!(9000)),
        ("total", json!(8800)),
    ] {
        let mut altered = old.clone();
        altered["native_lesson"] = original.clone();
        altered["native_lesson"][key] = bad;
        assert!(serde_json::from_value::<BnSave>(altered)
            .unwrap()
            .validate()
            .is_err());
    }
    old["native_lesson"] = Value::Null;
    assert!(serde_json::from_value::<BnSave>(old).is_err());
}
mod recovery;
mod speed;

/// Inverting BN's XP curve must agree on both sides of every attainable
/// level boundary, including the largest XP value a native book can hold.
#[test]
fn native_spell_lesson_levels_match_the_forward_curve() {
    assert_eq!(level_for_experience(0), 0);
    assert_eq!(level_for_experience(i32::MAX as u32), 84);
    for level in 1..=84 {
        let xp = crate::world::magic::experience_for_level(level);
        assert_eq!(level_for_experience(xp - 1), level - 1);
        assert_eq!(level_for_experience(xp), level);
    }
}
