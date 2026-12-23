//! BN stores no book on ACT_STUDY_SPELL. A live first reading and a
//! suspended teacher lesson belong to separate activity slots.
use super::*;
use crt_core::NativeSpellStudy;

fn reading(remaining: u32, turns: u32) -> Value {
    let mut values = vec![0, 0, 0];
    if turns > 0 {
        values.push(turns);
    }
    json!({
        "type":"ACT_STUDY_SPELL","actor":null,"index":-1,"position":i32::MIN,
        "targets":[],"coords":[],"coord_set":[],"monsters":[],"tools":[],"assistants_ids":[],
        "placement":[i32::MIN,i32::MIN,i32::MIN],"name":"magic_missile",
        "str_values":["","learn"],"values":values,"auto_resume":false,
        "moves_total":360_000,"moves_left":remaining
    })
}

fn both() -> Files {
    let files = books(json!([{"id":"phase_door","xp":0}]), json!([]));
    edit_native(&files, "test.sav", |s| {
        let p = &mut s["player"];
        p["activity"] = reading(358_300, 17);
        p["backlog"] = json!([activity(1_080_000, 2)]);
    });
    files
}

fn omitted(save: &BnSave) -> bool {
    save.warnings()
        .iter()
        .any(|w| w.contains("unsupported BN spell study"))
}

/// Read BN's initial, partially spent and final partial turns without a
/// book. Changing stats mid-read must leave the original move budget intact.
#[test]
fn reading_preserves_native_counters_and_original_cost() {
    let files = books(json!([]), json!([]));
    edit_native(&files, "master.gsav", |m| {
        m["active_missions"][0]["deadline"] = json!(129_600)
    });
    for (remaining, turns, int, skill, speed) in [
        (360_000, 0, 8, 0, 100),
        (358_300, 17, 8, 0, 100),
        (358_300, 17, 12, 2, 100),
        (29, 4337, 8, 0, 83),
    ] {
        edit_native(&files, "test.sav", |s| {
            s["turn"] = json!(43_200 + turns);
            let p = &mut s["player"];
            p["activity"] = reading(remaining, turns);
            p["int_max"] = json!(int);
            p["skills"] = json!({"spellcraft":{"level":skill}});
            p["speed"] = json!(speed);
        });
        let save = read(&files).unwrap();
        assert!(!omitted(&save), "{remaining} / {int}");
        assert_eq!(save.base_speed().unwrap_or(100), speed);
        let expected = NativeSpellStudy {
            spell: "magic_missile".into(),
            required: 360_000,
            practice: None,
            remaining,
            turns,
        };
        assert_eq!(save.spell_study(), Some(&expected));
        let saved = serde_json::to_vec(&save).unwrap();
        let restored: BnSave = serde_json::from_slice(&saved).unwrap();
        restored.validate().unwrap();
        assert_eq!(restored.spell_study(), Some(&expected));
        assert_eq!(serde_json::to_vec(&restored).unwrap(), saved);
        assert!(opening(&restored)
            .unwrap()
            .spell_progress("magic_missile")
            .is_none());
    }
}

/// Preserve a paused instructor next to a live reading. A cancelled read
/// in the backlog or a survivor-only import must never restart the book.
#[test]
fn reading_only_uses_the_current_world_activity() {
    let files = both();
    let save = read(&files).unwrap();
    assert!(save.spell_study().is_some());
    let lesson = save.native_lesson().unwrap();
    assert!(lesson.paused);
    assert_eq!(lesson.subject, "phase_door");
    assert_eq!(lesson.remaining, 21);
    let survivor = BnSave::load(&files.0.join("test.sav"), catalog()).unwrap();
    assert!(survivor.spell_study().is_none());
    assert!(!omitted(&survivor));

    edit_native(&files, "test.sav", |s| {
        let p = &mut s["player"];
        p["activity"] = json!({"type":"ACT_NULL"});
        p["backlog"] = json!([reading(358_300, 17)]);
    });
    let old = read(&files).unwrap();
    assert!(old.spell_study().is_none());
    assert!(!omitted(&old));
    let bytes = serde_json::to_vec(&old).unwrap();
    assert!(serde_json::to_value(&old)
        .unwrap()
        .get("spell_study")
        .is_none());
    let restored: BnSave = serde_json::from_slice(&bytes).unwrap();
    restored.validate().unwrap();
    assert_eq!(serde_json::to_vec(&restored).unwrap(), bytes);
}

/// Corrupt a single field at a time, including the practice mode and
/// darkness flag. Losing a read must not lose the teacher, magic or quest.
#[test]
fn reading_omits_only_the_invalid_activity() {
    let files = both();
    for (field, value) in [
        ("str_values", json!(["", "study"])),
        ("values", json!([0, 0, 1, 17])),
        ("values", json!([0, 0, 0])),
        ("values", json!([0, 0, 0, 0])),
        ("values", json!([0, 0, 0, 1701])),
        ("moves_total", json!(360_001)),
        ("moves_left", json!(0)),
        ("name", json!("missing_spell")),
        ("targets", json!([1])),
    ] {
        let mut row = reading(358_300, 17);
        row[field] = value;
        edit_native(&files, "test.sav", |s| s["player"]["activity"] = row);
        let save = read(&files).unwrap();
        assert!(save.spell_study().is_none() && omitted(&save), "{field}");
        assert!(save.native_lesson().unwrap().paused);
        let w = opening(&save).unwrap();
        assert_eq!(w.mana(), 613);
        assert_eq!(
            w.npc(1).unwrap().quests().next().unwrap().status,
            QuestStatus::Active
        );
    }
}

/// Before the first tick there is no past progress to explain a different
/// cost. A known spell and an opposing class must also block acquisition.
#[test]
fn reading_checks_the_initial_student_and_class() {
    let files = books(json!([]), json!([]));
    for (int, known, traits, allowed) in [
        (8, false, json!(["MAGUS"]), true),
        (12, false, json!(["MAGUS"]), false),
        (8, true, json!(["MAGUS"]), false),
        (8, false, json!(["MAGUS", "KELVINIST"]), false),
        (8, false, json!(["MAGUS", "DEFT"]), false),
        (8, false, json!([]), false),
    ] {
        edit_native(&files, "test.sav", |s| {
            let p = &mut s["player"];
            p["activity"] = reading(360_000, 0);
            p["int_max"] = json!(int);
            p["traits"] = traits;
            p["magic"]["spellbook"] = if known {
                json!([{"id":"magic_missile","xp":0}])
            } else {
                json!([])
            };
        });
        let save = BnSave::load_world(&files.0.join("test.sav"), custom_classes()).unwrap();
        assert_eq!(save.spell_study().is_some(), allowed);
        assert_eq!(omitted(&save), !allowed);
    }
}

/// Normalized saves must reject ambiguous or impossible records. Keep the
/// absent field compatible with old saves but reject explicit nulls.
#[test]
fn reading_rejects_forged_checkpoint_fields() {
    let save = read(&both()).unwrap();
    let original = serde_json::to_value(save).unwrap();
    assert!(original["spell_study"].is_object());
    for replacement in [
        Value::Null,
        json!({"spell":"magic_missile","required":360_000,"remaining":358_300}),
        json!({"spell":"magic_missile","required":360_000,"remaining":358_300,"turns":17,"book":1}),
    ] {
        let mut row = original.clone();
        row["spell_study"] = replacement;
        assert!(serde_json::from_value::<BnSave>(row).is_err());
    }
    for (section, field, value) in [
        ("spell_study", "remaining", json!(0)),
        ("spell_study", "remaining", json!(360_001)),
        ("spell_study", "remaining", json!(360_000)),
        ("spell_study", "turns", json!(0)),
        ("spell_study", "turns", json!(1701)),
        ("spell_study", "spell", json!("   ")),
        ("spell_study", "spell", json!("magic\nmissile")),
        ("progress", "spells", json!({"magic_missile":0})),
        ("native_lesson", "paused", json!(false)),
    ] {
        let mut row = original.clone();
        row[section][field] = value;
        let forged: BnSave = serde_json::from_value(row).unwrap();
        assert!(forged.validate().is_err(), "{section} / {field}");
    }
}

/// A missing spell or an impossible initial duration needs catalog data to
/// detect. Reject the activity during setup before installing any progress.
#[test]
fn reading_rechecks_the_catalog_when_reopening_a_checkpoint() {
    let files = both();
    let disabled = files.load().unwrap();
    assert!(disabled.spell_study().is_none() && omitted(&disabled));

    let original = serde_json::to_value(read(&files).unwrap()).unwrap();
    for (field, value) in [
        ("spell", json!("missing_spell")),
        ("required", json!(360_001)),
    ] {
        let mut row = original.clone();
        row["spell_study"][field] = value;
        let forged: BnSave = serde_json::from_value(row).unwrap();
        let mut world = opening(&forged).unwrap();
        world.enable_spellbook_classes().unwrap();
        let initial = bytes(&world);
        assert!(world.enable_native_spell_study(&forged).is_err(), "{field}");
        assert_eq!(bytes(&world), initial);
        assert!(world.pending_spell_study().is_none());
    }
}

#[path = "spell_practice.rs"]
mod spell_practice;

/// BN sets the cost of a spell once, when the survivor starts to read. A cost
/// that only an intelligence of 40 explains resumes in a new campaign, even if
/// the survivor has 8 now. A campaign before that range refuses it, although
/// it takes the same reading at the ordinary cost.
#[test]
fn a_reading_started_with_a_high_intelligence_resumes() {
    let files = books(json!([]), json!([]));
    let mut row = reading(200_000, 17);
    row["moves_total"] = json!(216_000);
    edit_native(&files, "test.sav", |s| s["player"]["activity"] = row);
    let save = read(&files).unwrap();
    assert!(!omitted(&save));
    let mut world = opening(&save).unwrap();
    world.enable_spellbook_classes().unwrap();
    world.enable_native_spell_study(&save).unwrap();
    assert_eq!(world.pending_spell_study().unwrap().required, 216_000);

    let old = |save: &BnSave| {
        let mut raw = serde_json::to_value(save).unwrap();
        rewind(&mut raw, "0.208.0");
        let save: BnSave = serde_json::from_value(raw).unwrap();
        let mut world = opening(&save).unwrap();
        world.enable_spellbook_classes().unwrap();
        world.enable_native_spell_study(&save)
    };
    let error = old(&save).unwrap_err().to_string();
    assert_eq!(error, "unavailable imported spell study");
    edit_native(&files, "test.sav", |s| {
        s["player"]["activity"] = reading(200_000, 17)
    });
    old(&read(&files).unwrap()).unwrap();
}
