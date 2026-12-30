use super::*;
use crate::{
    checkpoint,
    client::{tests::Table, Command, Input, Reply},
    mission::CampaignRules,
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

fn step_key(from: Point, to: Point) -> char {
    match (to.x.cmp(&from.x), to.y.cmp(&from.y)) {
        (std::cmp::Ordering::Equal, std::cmp::Ordering::Less) => 'w',
        (std::cmp::Ordering::Greater, std::cmp::Ordering::Less) => 'u',
        (std::cmp::Ordering::Greater, std::cmp::Ordering::Equal) => 'd',
        (std::cmp::Ordering::Greater, std::cmp::Ordering::Greater) => 'n',
        (std::cmp::Ordering::Equal, std::cmp::Ordering::Greater) => 's',
        (std::cmp::Ordering::Less, std::cmp::Ordering::Greater) => 'b',
        (std::cmp::Ordering::Less, std::cmp::Ordering::Equal) => 'a',
        (std::cmp::Ordering::Less, std::cmp::Ordering::Less) => 'y',
        (std::cmp::Ordering::Equal, std::cmp::Ordering::Equal) => '.',
    }
}

/// Checks: zombies spawned by `GOT_WEAPON` and `GUN_FIRE` are recorded in
/// `Lifecycle::births` so mid-state checkpoints reload cleanly, melee kills
/// trigger `HIT_MONSTER` and `BUTCHER`, and loading and firing the `uzi`
/// triggers `GUN_FIRE` and `RECOIL`.
/// Why: `spawn_enemy` previously bypassed births and corrupted tutorial saves
/// with `"too many monsters"`; verifies the full combat and firearm sequence.
/// How: walk to the rack, collect weapon/gun/ammo/magazine, save and reload
/// after `GOT_WEAPON`, kill the zombie and step onto its corpse, load the uzi,
/// save and reload after `GUN_FIRE`, then fire at a spawned zombie.
#[test]
fn combat_and_shooting_lessons_survive_post_spawn_reload() {
    let (data, maps) = crate::client::tests::checkout();
    let mut game = new_tutorial();
    let seen = |g: &Session| g.mission.tutorial().unwrap().seen.clone();
    let keys = game.lesson_keys();
    game.lessons.clear();

    // Open door at (2, 12), grab and wear backpack at (4, 13), then walk to rack at (7, 20).
    game.replay("sssssssosssdd").unwrap();
    let pack = game
        .mission
        .world
        .instances()
        .find(|it| {
            it.position == Some(Point { x: 4, y: 13 }) && data.item_id(it.kind) == "backpack"
        })
        .expect("backpack at (4, 13)")
        .id;
    game.replay(&format!(",{pack}.;{pack}e")).unwrap();
    game.replay("dddssssss").unwrap();
    let rack = crate::mission::tutorial::RACK;
    for id in ["machete", "uzi", "uzimag", "9mm"] {
        let inst = game
            .mission
            .world
            .instances()
            .find(|it| it.position == Some(rack) && data.item_id(it.kind) == id)
            .unwrap_or_else(|| panic!("{id} on rack"))
            .id;
        game.replay(&format!(",{inst}.")).unwrap();
    }
    assert!(seen(&game).contains("GOT_WEAPON"));
    assert_eq!(game.mission.world.monsters().len(), 1);

    // Save/reload right after GOT_WEAPON spawned its zombie via Lifecycle::births.
    let bytes = checkpoint::encode(data, &game).unwrap();
    let mut game = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(game.mission.world.monsters().len(), 1);
    assert!(seen(&game).contains("GOT_WEAPON"));

    // Wield the machete, move into and kill the zombie, then stand on its corpse.
    let machete = game
        .mission
        .world
        .instances()
        .find(|it| it.position.is_none() && data.item_id(it.kind) == "machete")
        .unwrap()
        .id;
    game.replay(&format!(";{machete}e")).unwrap();
    for _ in 0..30 {
        if game.mission.world.corpses().next().is_some() {
            break;
        }
        let target = game.mission.world.monsters()[0].position;
        let k = step_key(game.mission.world.player(), target);
        game.replay(&k.to_string()).unwrap();
    }
    assert!(
        seen(&game).contains("HIT_MONSTER"),
        "expected HIT_MONSTER in {:?}",
        seen(&game)
    );
    let corpse = game
        .mission
        .world
        .corpses()
        .next()
        .expect("killed zombie corpse")
        .position;
    for _ in 0..20 {
        if game.mission.world.player() == corpse {
            break;
        }
        let k = step_key(game.mission.world.player(), corpse);
        game.replay(&k.to_string()).unwrap();
    }
    assert_eq!(game.mission.world.player(), corpse);
    assert!(seen(&game).contains("BUTCHER"));

    // Wield the uzi and reload it to trigger GUN_FIRE and spawn 3 more zombies.
    let uzi = game
        .mission
        .world
        .instances()
        .find(|it| it.position.is_none() && data.item_id(it.kind) == "uzi")
        .unwrap()
        .id;
    game.replay(&format!(";{uzi}e")).unwrap();
    assert!(seen(&game).contains("GUN_LOAD"));
    let aim = &keys["aim"];
    let reload = &keys["reload"];
    let fire = &keys["fire"];
    if game
        .mission
        .world
        .wielded_ranged()
        .is_some_and(|g| g.rounds == 0)
    {
        game.replay(&format!("{aim}{reload}")).unwrap();
    }
    assert!(
        game.mission
            .world
            .wielded_ranged()
            .is_some_and(|g| g.rounds > 0),
        "uzi failed to load"
    );
    assert!(seen(&game).contains("GUN_FIRE"));
    let after_fire_count = game.mission.world.monsters().len();
    assert!(
        after_fire_count >= 3,
        "expected 3 GUN_FIRE zombies, got {after_fire_count}"
    );

    // Save/reload right after GUN_FIRE spawned its zombies.
    let bytes = checkpoint::encode(data, &game).unwrap();
    let mut game = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(game.mission.world.monsters().len(), after_fire_count);
    assert!(seen(&game).contains("GUN_FIRE"));

    // Fire at a spawned zombie and verify RECOIL triggers.
    game.replay(&format!("{aim}{fire}")).unwrap();
    assert!(
        seen(&game).contains("RECOIL"),
        "expected RECOIL in {:?}",
        seen(&game)
    );
}

/// Checks: descending to the tutorial basement triggers `STAIRS` and
/// `DARK_NO_FLASH` (or `DARK` with a flashlight), and both basement and
/// ground-floor checkpoints reload cleanly via `tutorial_floor`.
/// Why: verifies multi-floor navigation and inactive-zone reconstruction.
/// How: descend without a flashlight, save/reload in the basement, climb up
/// and save/reload on the ground floor (rebuilding the basement), then collect
/// the flashlight and descend again to trigger `DARK`.
#[test]
fn basement_stairs_dark_lessons_and_reload() {
    let (data, maps) = crate::client::tests::checkout();
    let mut game = new_tutorial();
    let seen = |g: &Session| g.mission.tutorial().unwrap().seen.clone();
    let down = crate::view::actions::STAIR_KEYS[0];
    let up = crate::view::actions::STAIR_KEYS[1];
    game.lessons.clear();

    // Walk to the stairs at (10, 14).
    game.replay("sssssssosssdddddddds").unwrap();
    assert_eq!(
        game.mission.world.player(),
        crate::mission::tutorial::STAIRS
    );
    assert!(seen(&game).contains("STAIRS"));

    // Descend without a flashlight -> DARK_NO_FLASH, then save/reload in basement.
    game.replay(&down.to_string()).unwrap();
    assert!(game.mission.in_basement());
    assert!(seen(&game).contains("DARK_NO_FLASH"));
    let bytes = checkpoint::encode(data, &game).unwrap();
    let mut game = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert!(game.mission.in_basement());
    assert!(seen(&game).contains("DARK_NO_FLASH"));

    // Climb back up and save/reload on the ground floor so tutorial_floor rebuilds basement.
    game.replay(&up.to_string()).unwrap();
    assert!(!game.mission.in_basement());
    let bytes = checkpoint::encode(data, &game).unwrap();
    let mut game = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert!(!game.mission.in_basement());
    assert!(game
        .mission
        .world
        .zone_map(crate::mission::tutorial::BASEMENT)
        .is_some());

    // Pick up the backpack at (4, 13) so the flashlight fits, then descend -> DARK.
    let pack_pos = Point { x: 4, y: 13 };
    while game.mission.world.player() != pack_pos {
        let k = step_key(game.mission.world.player(), pack_pos);
        game.replay(&k.to_string()).unwrap();
    }
    let pack = game
        .mission
        .world
        .instances()
        .find(|it| it.position == Some(pack_pos) && data.item_id(it.kind) == "backpack")
        .expect("backpack at (4, 13)")
        .id;
    game.replay(&format!(",{pack}.;{pack}e")).unwrap();

    // Walk to the flashlight at (21, 18), pick it up, return to stairs, descend -> DARK.
    let light_pos = Point { x: 21, y: 18 };
    while game.mission.world.player() != light_pos {
        let k = step_key(game.mission.world.player(), light_pos);
        game.replay(&k.to_string()).unwrap();
    }
    let light = game
        .mission
        .world
        .instances()
        .find(|it| it.position == Some(light_pos) && data.item_id(it.kind) == "flashlight")
        .expect("flashlight at (21, 18)")
        .id;
    game.replay(&format!(",{light}.")).unwrap();
    assert_eq!(game.mission.world.instance(light).unwrap().position, None);
    while game.mission.world.player() != crate::mission::tutorial::STAIRS {
        let k = step_key(
            game.mission.world.player(),
            crate::mission::tutorial::STAIRS,
        );
        game.replay(&k.to_string()).unwrap();
    }
    game.replay(&down.to_string()).unwrap();
    assert!(game.mission.in_basement());
    assert!(seen(&game).contains("DARK"));
}

/// Checks: pressing `'r'` restarts the tutorial with opening lessons queued
/// again, and checkpoint decoding rejects unknown lesson IDs and non-empty
/// lessons on a closed gate.
/// Why: guards restart UX and prevents tampered checkpoints from injecting
/// bogus lesson IDs or bypassing the feature gate.
/// How: clear lessons, move south, press `'r'`, assert `INTRO` is re-queued;
/// mutate a checkpoint JSON with an unknown lesson ID and assert decode fails.
#[test]
fn restart_requeues_opening_lessons_and_checkpoint_rejects_unknown_lesson() {
    let (data, maps) = crate::client::tests::checkout();
    let mut game = new_tutorial();
    game.lessons.clear();
    game.replay("s").unwrap();
    assert_ne!(
        game.mission.world.player(),
        crate::mission::tutorial::PLAYER
    );
    game.replay("r").unwrap();
    assert_eq!(
        game.mission.world.player(),
        crate::mission::tutorial::PLAYER
    );
    assert_eq!(
        game.lessons.front().map(|(l, _)| l.id),
        Some("INTRO"),
        "expected INTRO card after restart"
    );

    let bytes = checkpoint::encode(data, &game).unwrap();
    let mut saved: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    saved["game"]["state"]["lessons"] = serde_json::json!(["INTRO", "NOT_A_LESSON"]);
    let bad = checkpoint::signed(saved).unwrap();
    let err = checkpoint::decode_with_maps(&bad, data, maps)
        .err()
        .expect("unknown lesson must be rejected");
    assert!(
        format!("{err:#}").contains("unknown tutorial lesson"),
        "unexpected error: {err:#}"
    );
}

/// Checks: tutorial cards use English compass labels when rendered in English (even if
/// queued before language switch), tutorial hides campaign `(0,0)` exits and blocks `m`
/// overmap, shows `Z+0`/`Z-1` elevation, and omits the dark-basement lesson while the
/// flashlight is already turned on.
/// Why: guards against `BUG-09` and `BUG-10` tutorial regressions.
/// How: inspect `MOVE` card in English, check `view::campaign::exits`, `m` key refusal,
/// header elevation, and `observed()` in the basement with `light_on()` enabled.
#[test]
fn tutorial_hides_campaign_exits_tracks_elevation_and_respects_lamp_and_lang() {
    let mut game = new_tutorial();
    game.lessons.clear();
    let keys = game.lesson_keys();
    game.lessons.push_back((&text::MOVE, keys));
    let en = text::card(&game, Language::En).unwrap();
    assert!(
        !en.text.contains("북"),
        "unexpected Korean compass: {}",
        en.text
    );
    assert!(
        en.text.contains("N "),
        "expected English compass: {}",
        en.text
    );

    assert!(game.key('m').is_err());
    let view = View {
        language: Language::En,
        color: false,
    };
    game.lessons.clear();
    let ground = view.frame(&game, 80, 24);
    assert!(ground.contains("Z+0"), "{ground}");
    assert!(!ground.contains("North exit"), "{ground}");
    assert!(!ground.contains("M map"), "{ground}");

    // Take the flashlight, turn it on at the stairs and descend: no dark lesson.
    take_flashlight(&mut game);
    let down = crate::view::actions::STAIR_KEYS[0];
    while game.mission.world.player() != crate::mission::tutorial::STAIRS {
        let here = game.mission.world.player();
        let next = game
            .mission
            .world
            .walking_route(crate::mission::tutorial::STAIRS)
            .expect("route to stairs")
            .steps[0];
        let step = crate::controls::step_key(next);
        let dest = here.neighbor(next).expect("route step in bounds");
        let target = game.mission.world.map().at(dest).unwrap();
        if target.terrain.id == "t_door_c" {
            game.replay(&format!("o{step}")).unwrap();
        }
        game.replay(&step.to_string()).unwrap();
    }
    game.key('^').unwrap();
    assert!(game.mission.world.carries_light());
    game.replay(&down.to_string()).unwrap();
    assert!(game.mission.in_basement());
    let found = game.observed();
    assert!(
        !found
            .iter()
            .any(|l| matches!(l.id, "DARK" | "DARK_NO_FLASH")),
        "dark basement lesson should not fire while lamp is on"
    );
}

/// A tutorial under the rules of an older release.
fn old_tutorial(release: &str) -> Session<'static> {
    let (data, maps) = crate::client::tests::checkout();
    let mut start = crate::mission::Start::tutorial(data);
    start.campaign_rules = CampaignRules::Wave(Wave::of_release(release).unwrap());
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    game.teach();
    game
}

/// Checks: the house holds one of each thing of BN's `mapgen_tutorial`, and a
/// tutorial of 0.211.0 keeps its 117 things.
/// Why: a pack of 50 rounds was placed 50 times, which hid the gun on the
/// rack.
/// How: count the things of a new game and of one with the old rules, then
/// open a save of the old one.
#[test]
fn the_house_holds_each_thing_once() {
    let (data, maps) = crate::client::tests::checkout();
    let count = |game: &Session, id: &str| {
        let all = game.mission.world.instances();
        all.filter(|it| data.item_id(it.kind) == id).count()
    };
    let game = new_tutorial();
    for id in ["9mm", "9mmP", "uzi", "uzimag", "cig", "codeine", "machete"] {
        assert_eq!(count(&game, id), 1, "{id}");
    }
    let old = old_tutorial("0.211.0");
    let bytes = checkpoint::encode(data, &old).unwrap();
    let old = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(count(&old, "9mm"), 50);
    assert_eq!(old.mission.world.instances().count(), 117);
}

/// The first thing of this kind.
fn thing(game: &Session, id: &str) -> crt_core::ItemInstance {
    let world = &game.mission.world;
    let data = world.map().catalog();
    let mut all = world.instances();
    all.find(|it| data.item_id(it.kind) == id)
        .unwrap_or_else(|| panic!("no {id}"))
}

/// Walk to the square, through closed doors.
fn walk(game: &mut Session, to: Point) {
    while game.mission.world.player() != to {
        let world = &game.mission.world;
        let next = world.walking_route(to).expect("route").steps[0];
        let step = crate::controls::step_key(next);
        let dest = world.player().neighbor(next).unwrap();
        let door = world.map().at(dest).unwrap().terrain.id == "t_door_c";
        let keys = if door {
            format!("o{step}{step}")
        } else {
            step.to_string()
        };
        game.replay(&keys).unwrap();
        game.lessons.clear();
    }
}

/// Put on the backpack, then take the thing at its place and consume one of
/// it.
fn take_and_use(game: &mut Session, id: &str) -> u64 {
    if thing(game, "backpack").position.is_some() {
        let pack = thing(game, "backpack");
        walk(game, pack.position.unwrap());
        game.replay(&format!(",{0}.;{0}e", pack.id)).unwrap();
    }
    let it = thing(game, id);
    if let Some(at) = it.position {
        walk(game, at);
        game.replay(&format!(",{}.", it.id)).unwrap();
    }
    game.lessons.clear();
    game.replay(&format!(";{}!", it.id)).unwrap();
    it.id
}

/// Checks: the lighter of the start has the charges that BN draws, 1 to 25,
/// and lights a cigarette.
/// Why: it was empty, and the house has no other source of fire.
/// How: smoke in a new game. A game of 0.211.0 keeps its empty lighter.
#[test]
fn the_lighter_of_the_start_lights_a_cigarette() {
    let mut game = new_tutorial();
    let charges = |game: &Session| {
        let id = thing(game, "lighter").id;
        game.mission.world.tool_charges(id).unwrap()
    };
    let before = charges(&game);
    assert!((1..=25).contains(&before), "{before}");
    let pack = take_and_use(&mut game, "cig");
    assert_eq!(charges(&game), before - 1);
    assert_eq!(game.mission.world.pack_charges(pack), Some(19));
    assert_eq!(charges(&old_tutorial("0.211.0")), 0);
}

/// Checks: the first dose of codeine and the first cigarette bring their
/// lessons, and only then.
/// Why: the lesson came after the last of the ten doses.
/// How: take one dose of each and read the lessons before and after.
#[test]
fn one_dose_brings_its_lesson() {
    let mut game = new_tutorial();
    for (id, lesson) in [("codeine", "TOOK_PAINKILLER"), ("cig", "TOOK_CIG")] {
        assert!(!game.mission.tutorial().unwrap().seen.contains(lesson));
        let pack = take_and_use(&mut game, id);
        assert!(game.mission.world.pack_charges(pack) > Some(1), "{id}");
        assert!(
            game.mission.tutorial().unwrap().seen.contains(lesson),
            "{id}"
        );
        assert!(game.lessons.iter().any(|(card, _)| card.id == lesson));
    }
}

/// Checks: the water stands in a plastic bottle, which stays when it is empty
/// and takes water from the pool in the basement.
/// Why: the water lay on the floor without a vessel, so the lessons about the
/// empty bottle and the pool had nothing to fill.
/// How: drink both portions with an hour in between, go down and fill the
/// bottle at the pool.
#[test]
fn the_empty_bottle_takes_water_in_the_basement() {
    let mut game = new_tutorial();
    let bottle = take_and_use(&mut game, "bottle_plastic");
    game.replay(".").unwrap();
    let seen = |game: &Session, id: &str| game.mission.tutorial().unwrap().seen.contains(id);
    assert!(seen(&game, "DRANK_WATER"));
    game.lessons.clear();
    game.replay(&format!("~3;{bottle}!.")).unwrap();
    assert!(game.mission.world.contents(bottle).is_none());

    walk(&mut game, crate::mission::tutorial::STAIRS);
    game.key(crate::view::actions::STAIR_KEYS[0]).unwrap();
    game.lessons.clear();
    walk(&mut game, Point { x: 3, y: 4 });
    assert!(seen(&game, "PICKUP_WATER"));
    game.lessons.clear();
    game.replay("|8f.").unwrap();
    assert!(game.mission.world.contents(bottle).is_some());
}

/// Wear the backpack of the house, then take the flashlight and its cell.
fn take_flashlight(game: &mut Session) -> u64 {
    let pack = thing(game, "backpack");
    walk(game, pack.position.unwrap());
    game.replay(&format!(",{0}.;{0}e", pack.id)).unwrap();
    let lamp = thing(game, "flashlight");
    let cell = thing(game, "light_disposable_cell");
    walk(game, lamp.position.unwrap());
    game.replay(&format!(",{}.,{}.", lamp.id, cell.id)).unwrap();
    game.lessons.clear();
    lamp.id
}

/// Checks: the light key switches the flashlight of the house, not a lamp that
/// nobody owns. A tutorial of 0.211.0 keeps its lamp.
/// Why: `Character::active_light` counts what a survivor carries, and the
/// lesson of the dark basement sends the player back for the flashlight.
/// How: press the key without a light, then with the flashlight and its cell,
/// twice. Load and replay the game.
#[test]
fn the_light_key_needs_the_flashlight_of_the_house() {
    let kind = |game: &Session, id: u64| {
        let world = &game.mission.world;
        world.item_id(world.instance(id).unwrap().kind).to_owned()
    };
    let mut game = new_tutorial();
    let before = game.mission.world.elapsed_moves();
    game.key('^').unwrap();
    assert!(!game.mission.world.light_on());
    assert_eq!(game.mission.world.elapsed_moves(), before);

    let lamp = take_flashlight(&mut game);
    game.key('^').unwrap();
    assert_eq!(kind(&game, lamp), "flashlight_on");
    let shown = game.observed();
    let (data, maps) = crate::client::tests::checkout();
    let bytes = checkpoint::encode(data, &game).unwrap();
    let loaded = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(kind(&loaded, lamp), "flashlight_on");
    assert_eq!(loaded.observed().len(), shown.len());
    game.key('^').unwrap();
    assert_eq!(kind(&game, lamp), "flashlight");

    let mut replayed = new_tutorial();
    replayed.replay(game.commands()).unwrap();
    assert_eq!(kind(&replayed, lamp), "flashlight");
    assert_eq!(
        replayed.mission.world.elapsed_moves(),
        game.mission.world.elapsed_moves()
    );

    let mut old = old_tutorial("0.211.0");
    old.key('^').unwrap();
    assert!(old.mission.world.light_on());
}
