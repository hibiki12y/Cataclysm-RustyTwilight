//! Read real inventory items in an imported world. The book and the
//! instructor must agree about which class rewards have already been paid.
use super::*;

fn overlay() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let mods = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
        let mut data = crt_core::mods::ModIndex::discover(&mods)
            .unwrap()
            .resolve(&["MagicalNights"])
            .unwrap()
            .load_for_mission()
            .unwrap();
        let pack = mods.join("MagicalNights");
        data.enable_spell_effects(&pack).unwrap();
        data.enable_spell_teachers(&pack).unwrap();
        data
    })
}

fn library(titles: &[&str]) -> Files {
    let files = books(json!([{"id":"phase_door","xp":0}]), json!([]));
    edit_native(&files, "test.sav", |s| {
        s["turn"] = json!(28_800);
        let p = &mut s["player"];
        p["worn"] = json!([{"typeid":"backpack"}]);
        p["inv"] = Value::Array(titles.iter().map(|id| json!({"typeid":id})).collect());
    });
    edit_native(&files, "master.gsav", |m| {
        m["active_missions"][0]["deadline"] = json!(129_600);
    });
    files
}

fn student<'a>(files: &Files, data: &'a Catalog) -> World<'a> {
    let save = BnSave::load_world(&files.0.join("test.sav"), data).unwrap();
    let mut w = open_with(&save, data).unwrap();
    w.enable_spellbook_classes().unwrap();
    w.enable_native_training(&save).unwrap();
    w
}

fn reload<'a>(initial: &World<'a>, w: &World<'a>) -> World<'a> {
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

fn carried(w: &World<'_>, book: &str) -> u64 {
    w.instances()
        .find(|i| i.position.is_none() && w.item_id(i.kind) == book)
        .unwrap_or_else(|| panic!("missing manual {book}"))
        .id
}

fn learn(w: &mut World<'_>, book: &str, spell: &str) {
    assert!(w.can_study_spell(spell), "{spell}");
    assert!(w.spell_progress(spell).is_none(), "{spell}");
    assert!(
        w.study_spell(carried(w, book), spell).unwrap(),
        "{book} / {spell}"
    );
    assert_eq!(w.spell_progress(spell).unwrap().xp, 0, "{spell}");
    assert!(!w.is_class_bonus_spell(spell), "{spell}");
}

/// Learn the ten book-accessible schools in both pack layouts. Check the
/// empty martial grants, eight distinct runes and one shared mana spell.
#[test]
fn spell_books_grant_all_ten_schools_and_one_shared_spell() {
    let schools = [
        ("martial_note_pocket_sand", "pocket_sand", "ADVENTURER"),
        (
            "martial_note_hornets_stinger",
            "hornets_stinger",
            "BLADEMASTER",
        ),
        ("wizard_beginner", "magic_missile", "MAGUS"),
        ("recovery_spellbook", "recover_pain", "ANIMIST"),
        ("biomancer_spellbook", "bio_acidicspray", "BIOMANCER"),
        ("druid_spellbook", "druid_woodshaft", "DRUID"),
        ("novice_earth_spellbook", "eshaper_rockbolt", "EARTHSHAPER"),
        ("novice_kelvin_spellbook", "create_lighter", "KELVINIST"),
        ("novice_storm_spellbook", "jolt", "STORMSHAPER"),
        ("novice_techno_spellbook", "taze", "TECHNOMANCER"),
    ];
    let files = library(&schools.map(|(book, _, _)| book));
    edit_native(&files, "test.sav", |s| s["player"]["int_max"] = json!(20));
    for data in [catalog(), overlay()] {
        let initial = student(&files, data);
        let mut w = initial.clone();
        for (book, spell, class) in schools {
            assert!(!w.has_mutation(class), "{class}");
            learn(&mut w, book, spell);
            assert!(w.has_mutation(class), "{class}");
            if matches!(class, "ADVENTURER" | "BLADEMASTER") {
                assert!(w.spell_progress("crystallize_mana").is_none());
            } else {
                let rune = format!("create_rune_{}", class.to_ascii_lowercase());
                for id in [rune.as_str(), "crystallize_mana"] {
                    assert!(w.is_class_bonus_spell(id), "{class} / {id}");
                    assert_eq!(w.spell_progress(id).unwrap().xp, 0);
                    assert!(!w.can_study_spell(id));
                }
            }
        }
        let restored = reload(&initial, &w);
        assert_eq!(restored.spell_classes().unwrap().len(), 10);
        assert_eq!(restored.known_spells().count(), 19);
        assert!(restored.inactive_class_spells().is_none());
    }
}

/// A scroll can teach the shared spell before a Magus lesson. Swap the
/// order of book and teacher and check the origin of every learned spell.
#[test]
fn spell_books_share_first_class_acquisition_with_the_instructor() {
    let files = library(&["wizard_beginner", "spell_scroll_crystallize_mana"]);
    edit_native(&files, "test.sav", |s| {
        s["player"]["activity"] = activity(1_080_000, 2);
    });
    for data in [catalog(), overlay()] {
        let initial = student(&files, data);
        for book_first in [true, false] {
            let mut w = initial.clone();
            if book_first {
                learn(&mut w, "spell_scroll_crystallize_mana", "crystallize_mana");
                assert!(w.spell_classes().is_none());
                learn(&mut w, "wizard_beginner", "magic_missile");
            } else {
                w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
            }
            let mut w = reload(&initial, &w);
            assert!(w.has_mutation("MAGUS"));
            assert_eq!(w.known_spells().count(), 3);
            if book_first {
                w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
            } else {
                learn(&mut w, "wizard_beginner", "magic_missile");
            }
            let w = reload(&initial, &w);
            assert_eq!(w.known_spells().count(), 4);
            assert!(w.mission_lessons().unwrap()[&1].learned_new_spell());
            assert!(w.is_class_bonus_spell("create_rune_magus"));
            assert_eq!(w.is_class_bonus_spell("crystallize_mana"), !book_first);
            assert!(!w.is_class_bonus_spell("phase_door"));
            assert!(!w.is_class_bonus_spell("magic_missile"));
            assert!(w
                .known_spells()
                .all(|(s, _)| w.spell_progress(&s.id).unwrap().xp == 0));
        }
    }
}

/// A survivor who forgot every bonus spell still has both native classes.
/// A new book for either class must not run the acquisition hooks again.
#[test]
fn spell_books_respect_both_inborn_and_acquired_classes() {
    let files = library(&["wizard_beginner", "novice_kelvin_spellbook"]);
    edit_native(&files, "test.sav", |s| {
        s["player"]["traits"] = json!(["MAGUS"]);
        s["player"]["mutations"] = json!({"KELVINIST":{}});
    });
    for data in [catalog(), overlay()] {
        let initial = student(&files, data);
        assert!(initial.has_mutation("MAGUS") && initial.has_mutation("KELVINIST"));
        let mut w = initial.clone();
        learn(&mut w, "wizard_beginner", "magic_missile");
        learn(&mut w, "novice_kelvin_spellbook", "create_lighter");
        let w = reload(&initial, &w);
        assert_eq!(w.spell_classes(), initial.spell_classes());
        assert_eq!(w.known_spells().count(), 2);
        assert!(w.inactive_class_spells().is_none());
    }
}

/// Reject unconfirmed and opposing classes before spending time. BN still
/// permits practice of a known spell, even with an opposing trait.
#[test]
fn spell_books_check_class_conflicts_only_when_learning() {
    let files = library(&["spell_scroll_phase_door"]);
    let data = custom_classes();
    for traits in [
        json!([]),
        json!(["MAGUS", "ANIMIST"]),
        json!(["MAGUS", "KELVINIST"]),
        json!(["MAGUS", "DEFT"]),
    ] {
        edit_native(&files, "test.sav", |s| s["player"]["traits"] = traits);
        let mut w = student(&files, data);
        let book = carried(&w, "spell_scroll_phase_door");
        let before = bytes(&w);
        assert!(!w.can_study_spell("phase_door"));
        // A teacher can ask the question that a book cannot.
        let unclassed = !w.has_mutation("MAGUS");
        assert_eq!(w.teachable_spells(1).unwrap().len(), usize::from(unclassed));
        assert!(w.study_spell(book, "phase_door").is_err());
        assert_eq!(bytes(&w), before);
    }
    edit_native(&files, "test.sav", |s| {
        s["player"]["traits"] = json!(["ANIMIST"]);
        s["player"]["magic"]["spellbook"] = json!([{"id":"phase_door","xp":0}]);
    });
    let initial = student(&files, data);
    let mut w = initial.clone();
    assert!(w.can_study_spell("phase_door"));
    assert!(w
        .study_spell(carried(&w, "spell_scroll_phase_door"), "phase_door")
        .unwrap());
    let w = reload(&initial, &w);
    assert!(w.spell_progress("phase_door").unwrap().xp > 0);
    assert!(!w.has_mutation("MAGUS"));
}
