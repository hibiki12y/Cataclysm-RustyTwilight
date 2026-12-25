//! A class that locks out other traits needs the player's consent. CRT
//! offers such a lesson to a survivor without a class and names what goes.
use super::*;
use crt_core::Wave;

/// The classes of the pack, with lockouts that the shipped data does not have.
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let mods = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
        let mut data = crt_core::mods::ModIndex::discover(&mods)
            .unwrap()
            .resolve(&["MagicalNights"])
            .unwrap()
            .load_for_mission()
            .unwrap();
        data.enable_spell_effects(&mods.join("MagicalNights"))
            .unwrap();
        let files = Files::new();
        let traits = files.0.join("traits");
        fs::create_dir(&traits).unwrap();
        fs::write(
            traits.join("classes.json"),
            json!([
                {"type":"mutation","id":"MAGUS","name":"Magus","cancels":["ANIMIST","DEFT"],
                 "spells_learned":[["magic_missile",1]]},
                {"type":"mutation","id":"ANIMIST","name":{"str":"Animist"}},
                {"type":"mutation","id":"KELVINIST","cancels":["MAGUS"]}
            ])
            .to_string(),
        )
        .unwrap();
        data.enable_spell_teachers(&files.0).unwrap();
        data
    })
}

/// A teacher of phase_door and a student with 5000 cents of credit.
fn school(traits: Value, books: &[&str]) -> Files {
    let files = super::books(json!([{"id":"phase_door","xp":4881}]), json!([]));
    edit_native(&files, "test.sav", |s| {
        s["turn"] = json!(28_800);
        s["player"]["traits"] = traits;
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = Value::Array(books.iter().map(|id| json!({"typeid":id})).collect());
    });
    edit_native(&files, "master.gsav", |m| {
        m["active_missions"][0]["deadline"] = json!(129_600);
    });
    edit_native(&files, "o.-1.-1", |o| {
        let npc = &mut o["npcs"][0];
        npc["chatbin"] = json!({"first_topic":"TALK_REFUGEE_Uyen_1","missions_assigned":[7]});
        npc["op_of_u"] = json!({"owed":5000});
    });
    files
}

fn load(files: &Files) -> BnSave {
    BnSave::load_world(&files.0.join("test.sav"), data()).unwrap()
}

fn student(save: &BnSave) -> World<'static> {
    let mut w = open_with(save, data()).unwrap();
    w.enable_scripted_rewards().unwrap();
    w.enable_companion_rewards(Some(save)).unwrap();
    w.enable_private_training().unwrap();
    w.enable_spellbook_classes().unwrap();
    w.enable_native_training(save).unwrap();
    w
}

fn reload(initial: &World<'static>, w: &World<'static>) -> World<'static> {
    let stored = bytes(w);
    let mut resumed = initial.clone();
    resumed
        .restore_snapshot(
            &serde_json::from_slice(&stored).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(bytes(&resumed), stored);
    resumed
}

fn finish(w: &mut World<'static>) {
    for _ in 0..100 {
        if w.pending_lesson(1).is_none() {
            return;
        }
        w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
    }
    panic!("unfinished lesson");
}

fn enroll(w: &mut World<'static>) {
    let spell = "phase_door".into();
    w.interact_npc(1, NpcAction::PrivateSpell { spell })
        .unwrap();
}

/// The lesson names what the class locks out. Pay, save in the middle of the
/// lesson, finish both copies and compare the class and its bonus spell.
#[test]
fn unclassed_survivor_takes_a_locking_class_lesson() {
    let files = school(json!([]), &[]);
    let initial = student(&load(&files));
    let mut w = initial.clone();
    let offer = w.teachable_spells(1).unwrap().remove(0);
    assert_eq!(offer.class, Some("MAGUS"));
    assert_eq!(offer.locks_out, ["Animist", "DEFT"]);
    let (class, locked) = w.spell_class_lockout("phase_door").unwrap();
    assert_eq!((class, locked), ("Magus", vec!["Animist", "DEFT"]));
    enroll(&mut w);
    assert!(w.pending_lesson(1).is_some());
    // The enrollment was the consent.
    assert!(w.lesson_lockout(1).is_none());
    assert!(!w.has_mutation("MAGUS"));
    let mut copy = reload(&initial, &w);
    finish(&mut w);
    finish(&mut copy);
    assert_eq!(bytes(&w), bytes(&copy));
    assert!(w.has_mutation("MAGUS"));
    assert!(w.spell_progress("phase_door").is_some());
    assert!(w.spell_progress("magic_missile").is_some());
    assert!(w.mission_lessons().unwrap()[&1].learned_new_spell());
    reload(&initial, &w);
}

/// Opposing classes stay unlisted, and a game of an older wave keeps the
/// old list. The older import is the same save with the number of 0.209.0.
#[test]
fn class_lessons_need_a_free_survivor_and_the_new_wave() {
    for conflict in ["KELVINIST", "ANIMIST", "DEFT"] {
        let files = school(json!([conflict]), &[]);
        let w = student(&load(&files));
        assert!(w.teachable_spells(1).unwrap().is_empty(), "{conflict}");
    }
    let files = school(json!([]), &[]);
    let mut old = serde_json::to_value(load(&files)).unwrap();
    old["wave"] = json!(Wave::of_release("0.209.0").unwrap());
    old.as_object_mut().unwrap().remove("atlas");
    let initial = student(&serde_json::from_value(old).unwrap());
    let mut w = initial.clone();
    assert!(w.teachable_spells(1).unwrap().is_empty());
    assert!(w.spell_class_lockout("phase_door").is_none());
    let before = bytes(&w);
    let spell = "phase_door".into();
    assert!(w
        .interact_npc(1, NpcAction::PrivateSpell { spell })
        .is_err());
    assert_eq!(bytes(&w), before);
}

/// BN asked nothing yet for a lesson that it saved half done. CRT keeps it,
/// asks once before the first session and teaches the class at the end.
#[test]
fn imported_unclassed_lesson_arrives_and_finishes() {
    let files = school(json!([]), &[]);
    edit_native(&files, "test.sav", |s| {
        s["player"]["activity"] = json!({
            "type":"ACT_TRAIN", "index":2, "name":"phase_door", "actor":null,
            "moves_total":1_080_000, "moves_left":21, "values":[1]
        });
    });
    let save = load(&files);
    assert!(save.native_lesson().is_some());
    let initial = student(&save);
    let mut w = initial.clone();
    assert_eq!(w.lesson_lockout(1).unwrap().1, ["Animist", "DEFT"]);
    finish(&mut w);
    assert!(w.has_mutation("MAGUS"));
    assert!(w.spell_progress("phase_door").is_some());
    reload(&initial, &w);
}

/// A book gives an opposing class while the lesson waits. As in BN the
/// lesson then teaches nothing, and the result survives a reload.
#[test]
fn an_opposing_class_from_a_book_voids_the_waiting_lesson() {
    let files = school(json!([]), &["spell_scroll_necrotic_gaze"]);
    let initial = student(&load(&files));
    let mut w = initial.clone();
    enroll(&mut w);
    let book = w
        .instances()
        .find(|i| w.item_id(i.kind) == "spell_scroll_necrotic_gaze")
        .unwrap()
        .id;
    assert!(w.study_spell(book, "necrotic_gaze").unwrap());
    assert!(w.has_mutation("ANIMIST"));
    finish(&mut w);
    assert!(!w.has_mutation("MAGUS"));
    assert!(w.spell_progress("phase_door").is_none());
    assert!(!w.mission_lessons().unwrap()[&1].learned_new_spell());
    reload(&initial, &w);
}
