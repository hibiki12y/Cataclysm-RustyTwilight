use super::*;
use crate::{
    checkpoint,
    client::{tests::Table, Command, Input, Reply},
    view::View,
};
use crt_core::Wave;
use std::path::Path;
use unicode_width::UnicodeWidthStr;

fn new_tutorial() -> Session<'static> {
    let (data, maps) = crate::client::tests::checkout();
    crate::mission::tutorial::session(data, maps).unwrap()
}

fn check_card_frames(game: &Session, expected_id: &str) {
    assert_eq!(game.lessons.front().unwrap().0.id, expected_id);
    for language in [Language::Ko, Language::En] {
        let card = text::card(game, language).expect("card");
        assert!(
            !card.text.contains('{') && !card.text.contains('}'),
            "{expected_id}: {}",
            card.text
        );
        for (cols, rows) in [(56u16, 21u16), (80, 24)] {
            let view = View {
                language,
                color: false,
            };
            let frame = view.frame(game, cols, rows);
            assert!(
                frame.lines().count() <= usize::from(rows),
                "{expected_id} {language:?} {cols}x{rows}:\n{frame}"
            );
            for line in frame.lines() {
                assert!(
                    line.width() <= usize::from(cols),
                    "{expected_id} {language:?} {cols}x{rows} width {}:\n{line}",
                    line.width()
                );
            }
            assert!(
                frame.contains(language.text("튜토리얼", "Tutorial")),
                "{expected_id}: {frame}"
            );
        }
    }
}

/// Checks: every lesson snippet in `LESSONS` resolves all `{key}` placeholders
/// against `lesson_keys()` without falling back to `F1` (except `{menu}`), and
/// renders cleanly at 56x21 and 80x24 in both Korean and English.
/// Why: tutorial hints must name CRT's actual keys and fit both terminal sizes.
/// How: iterate over `text::LESSONS`, substitute `game.lesson_keys()`, assert
/// no braces remain and non-menu keys are not `F1`, and check rendered frames.
#[test]
fn all_lessons_resolve_keys_and_fit_both_sizes_and_languages() {
    let mut game = new_tutorial();
    let keys = game.lesson_keys();
    for (&name, value) in &keys {
        if name != "menu" {
            assert_ne!(value, "F1", "placeholder {name} fell back to F1");
        }
    }
    assert_eq!(keys["wait"], ".");
    assert_eq!(keys["open"], "o");
    assert_eq!(keys["shut"], "c");
    assert_eq!(keys["nearby"], ",");
    assert_eq!(keys["gear"], ";");
    assert_eq!(keys["aim"], "*");
    assert_eq!(
        keys["look"],
        crate::controls::look::PANEL.key.unwrap().to_string()
    );
    assert_eq!(
        keys["down"],
        crate::view::actions::STAIR_KEYS[0].to_string()
    );
    assert_eq!(keys["up"], crate::view::actions::STAIR_KEYS[1].to_string());

    for &lesson in text::LESSONS {
        game.lessons.clear();
        game.lessons.push_back((lesson, keys.clone()));
        check_card_frames(&game, lesson.id);
    }
}

/// Checks: moving, opening a door, picking up items, equipping armor, picking up
/// a weapon, and wielding/loading a gun trigger their lessons once each, persist
/// across save/reload, and close cleanly through `client::apply`.
/// Why: verifies the core tutorial progression, one-shot persistence, and
/// client input gating while a lesson card is open.
/// How: drive a fresh tutorial session through each milestone, dismiss cards
/// via `client::apply`, save and restore via `checkpoint`, and verify no lesson
/// fires a second time.
#[test]
fn core_actions_trigger_lessons_once_and_persist_across_reload() {
    let mut game = new_tutorial();
    let seen = |g: &Session| g.mission.tutorial().unwrap().seen.clone();
    assert!(seen(&game).contains("INTRO"));
    assert!(seen(&game).contains("MOVE"));
    assert!(seen(&game).contains("LOOK"));
    assert!(!seen(&game).contains("RECOIL"));
    check_card_frames(&game, "INTRO");

    // While a card is shown, movement is ignored; Back/Enter/Space dismisses it.
    let mut table = Table::new(&game);
    let before = game.mission.world.player();
    assert!(matches!(
        table.send(Command::Press { key: Input::Right }, &mut game),
        Reply::Ignored
    ));
    assert_eq!(game.mission.world.player(), before);
    table.done(Command::Back {}, &mut game);
    game.lessons.clear();

    // Walk to the closed door at (2, 12), open it, close it (triggers SMASH), reopen.
    game.replay("sssssss").unwrap();
    assert!(seen(&game).contains("OPEN"));
    game.replay("os").unwrap();
    assert!(seen(&game).contains("CLOSE"));
    game.replay("cs").unwrap();
    assert!(seen(&game).contains("SMASH"));
    game.lessons.clear();

    // Save/reload mid-tutorial preserves seen lessons and does not re-queue them.
    let (data, maps) = crate::client::tests::checkout();
    let bytes = checkpoint::encode(data, &game).unwrap();
    let mut restored = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(seen(&restored), seen(&game));
    assert!(restored.lessons.is_empty());
    restored.teach();
    assert!(restored.lessons.is_empty());

    // Open the door, step onto cargo pants at (3, 13), pick up and wear them.
    restored.replay("osssd").unwrap();
    assert_eq!(restored.mission.world.player(), Point { x: 3, y: 13 });
    assert!(seen(&restored).contains("PICKUP"));
    let pants = restored
        .mission
        .world
        .instances()
        .find(|it| {
            it.position == Some(Point { x: 3, y: 13 }) && data.item_id(it.kind) == "pants_cargo"
        })
        .expect("pants_cargo at (3, 13)")
        .id;
    restored.replay(&format!(",{pants}.")).unwrap();
    assert!(seen(&restored).contains("GOT_ARMOR"));
    if !restored.mission.world.worn_armor_ids().any(|w| w == pants) {
        restored.replay(&format!(";{pants}e")).unwrap();
    }
    assert!(seen(&restored).contains("WORE_ARMOR"));

    // Walk east to the backpack at (4, 13), wear it for storage, then walk to
    // the rack at (7, 20) to trigger EXAMINE/INTERACT and collect weapons.
    restored.replay("d").unwrap();
    let pack = restored
        .mission
        .world
        .instances()
        .find(|it| {
            it.position == Some(Point { x: 4, y: 13 }) && data.item_id(it.kind) == "backpack"
        })
        .expect("backpack at (4, 13)")
        .id;
    restored.replay(&format!(",{pack}.;{pack}e")).unwrap();
    assert!(seen(&restored).contains("WORE_STORAGE"));

    restored.replay("dddssssss").unwrap();
    assert!(seen(&restored).contains("EXAMINE"));
    assert!(seen(&restored).contains("INTERACT"));
    let rack = crate::mission::tutorial::RACK;
    for id in ["machete", "uzi", "9mm"] {
        let inst = restored
            .mission
            .world
            .instances()
            .find(|it| it.position == Some(rack) && data.item_id(it.kind) == id)
            .unwrap_or_else(|| panic!("{id} on rack"))
            .id;
        restored.replay(&format!(",{inst}.")).unwrap();
    }
    assert!(seen(&restored).contains("GOT_WEAPON"));
    assert!(seen(&restored).contains("GOT_GUN"));
    assert!(seen(&restored).contains("GOT_AMMO"));
    assert!(!restored.mission.world.monsters().is_empty());

    let uzi = restored
        .mission
        .world
        .instances()
        .find(|it| data.item_id(it.kind) == "uzi")
        .unwrap()
        .id;
    restored.replay(&format!(";{uzi}e")).unwrap();
    assert!(seen(&restored).contains("GUN_LOAD"));

    // Verify no already-seen lesson queues again on another teach().
    restored.lessons.clear();
    restored.teach();
    assert!(restored.lessons.is_empty());

    // Closed gate disables tutorial lessons.
    let (data, maps) = crate::client::tests::checkout();
    let mut old_game = crate::mission::Start::tutorial(data)
        .build(data, Some(maps))
        .unwrap();
    old_game.world = {
        let mut w = crate::mission::tutorial::ground(data).unwrap();
        w.enable_wave(Wave::of_release("0.209.0").unwrap()).unwrap();
        w
    };
    assert!(!old_game.lessons_on());
}

/// Checks: the tutorial save file is distinct from campaign saves and neither
/// kind overwrites the other.
/// Why: tutorial saves must never mix with regular campaign saves.
/// How: verify `save_path` produces `crt-tutorial.json` and that `check_kind`
/// rejects saving a campaign over a tutorial checkpoint and vice versa.
#[test]
fn tutorial_saves_stay_separate_from_campaign_saves() {
    let (data, _) = crate::client::tests::checkout();
    let camp_path = Path::new("/tmp/some/dir/crt-save.json");
    assert_eq!(
        crate::mission::tutorial::save_path(Some(camp_path)),
        Path::new("/tmp/some/dir/crt-tutorial.json")
    );
    assert_eq!(
        crate::mission::tutorial::save_path(None),
        Path::new("crt-tutorial.json")
    );

    let tutorial = new_tutorial();
    let campaign = crate::client::tests::campaign(crate::mission::CampaignRules::default(), None);
    let tut_bytes = checkpoint::encode(data, &tutorial).unwrap();
    let camp_bytes = checkpoint::encode(data, &campaign).unwrap();

    let dir = std::env::temp_dir().join("crt-tutorial-slot-sep");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("slot.json");
    std::fs::write(&path, &tut_bytes).unwrap();
    let slot = checkpoint::Slot {
        path: &path,
        data_dir: &dir,
        data,
    };
    assert!(slot.save(&campaign).is_err());
    std::fs::write(&path, &camp_bytes).unwrap();
    assert!(slot.save(&tutorial).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
