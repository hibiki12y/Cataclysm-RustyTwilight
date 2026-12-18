#![cfg(feature = "lua")]
//! The bundled scripts must affect an actual player, including after reload.
use crt_core::{mods::ModIndex, Calendar, Catalog, MapSpec, Point, Survivor, World};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"))
            .unwrap()
            .resolve_existing(&[
                "weather_variants",
                "skills_through_kills",
                "npc_lua_hook_test",
            ])
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0
    })
}
fn world() -> World<'static> {
    let d = data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["........"],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w
}

/// A real regional overlay produces a storm at this seed. Check silent
/// forecasts, a reload just before a five-minute boundary and saturation.
#[test]
fn only_an_authorized_storm_charges_installed_storage() {
    let rt = data().start_lua(&["weather_variants"]).unwrap();
    let calendar = Calendar::new(105, 0, 30).unwrap();
    let fresh = |execute: bool| {
        let mut w = world();
        w.enable_environment(calendar, 155).unwrap();
        assert_eq!(w.weather().unwrap().id, "geomagnetic_storm");
        w.enable_bionics(&["bio_power_storage"], 93_000).unwrap();
        if execute {
            w.enable_lua(&rt).unwrap();
        }
        w
    };
    let mut inert = fresh(false);
    inert.advance_time(60_000).unwrap();
    assert_eq!(inert.bionic_power_j(), 93_000);
    let mut w = fresh(true);
    w.advance_time(29_999).unwrap();
    for _ in 0..2 {
        assert_eq!(
            data().weather_at(calendar, 155, 30_000).id,
            "geomagnetic_storm"
        );
    }
    assert_eq!(w.bionic_power_j(), 93_000);
    let mut copy = fresh(true);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    for (moves, power) in [(1, 98_000), (30_000, 100_000), (30_000, 100_000)] {
        for game in [&mut w, &mut copy] {
            game.advance_time(moves).unwrap();
            assert_eq!(game.bionic_power_j(), power);
            assert_eq!(game.lua_messages().count(), 0);
        }
        assert_eq!(
            serde_json::to_vec(&w.snapshot().unwrap()).unwrap(),
            serde_json::to_vec(&copy.snapshot().unwrap()).unwrap()
        );
    }
}

/// A gasbag grants enough XP for one new skill. Use the real sidebar,
/// preview and action script, then reconstruct the survivor twice.
#[test]
fn a_player_kill_funds_a_confirmed_skill_purchase() {
    use crt_core::{character::CharacterProfile, Action, Direction, Outcome};
    let rt = data().start_lua(&["skills_through_kills"]).unwrap();
    let fresh = || {
        let mut w = world();
        w.enable_training(&CharacterProfile::valley(w.survivor().unwrap(), 15))
            .unwrap();
        w.spawn_monster(Point { x: 2, y: 0 }, "mon_zombie_gasbag")
            .unwrap();
        w.enable_lua(&rt).unwrap();
        w
    };
    let mut w = fresh();
    let before = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    let denied = w.lua_skill_info("melee").unwrap();
    assert_eq!(denied.widget, ["XP: 0", "Total: 0"]);
    assert!(denied.popup.unwrap().contains("Not enough XP"));
    assert!(w.lua_raise_skill("melee").is_err());
    assert!(w.lua_raise_skill("unknown").is_err());
    assert_eq!(w.practice("melee", 100, 10), 0);
    assert_eq!(before, serde_json::to_vec(&w.snapshot().unwrap()).unwrap());
    let mut outcome = Outcome::Hit;
    for _ in 0..8 {
        outcome = w.apply(Action::Step(Direction::East));
        if outcome == Outcome::Killed {
            break;
        }
    }
    assert_eq!(outcome, Outcome::Killed);
    let mut resumed = fresh();
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    for game in [&mut w, &mut resumed] {
        let offer = game.lua_skill_info("melee").unwrap();
        assert_eq!(offer.widget, ["XP: 14", "Total: 14"]);
        assert!(offer.question.unwrap().contains("12 XP out of 14"));
        assert_eq!(game.skill("melee"), 0);
        let at = game.elapsed_moves();
        game.lua_raise_skill("melee").unwrap();
        assert_eq!(game.elapsed_moves(), at);
        assert_eq!(game.survivor().unwrap().melee, 1);
        assert_eq!(game.skill("melee"), 1);
        assert!(game
            .lua_messages()
            .any(|s| s.contains("You raise Melee to level 1")));
        assert!(game.lua_raise_skill("melee").is_err());
    }
    let mut restored = fresh();
    restored
        .restore_snapshot(&resumed.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(
        restored.lua_skill_info("melee").unwrap().widget,
        ["XP: 2", "Total: 14"]
    );
    assert_eq!(restored.skill("melee"), 1);
    assert_eq!(
        serde_json::to_vec(&restored.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
    );
}

/// These values were observed in BN after loading all monster definitions.
/// Include inherited armor, omitted armor, a special attack and nonzero diff.
#[test]
fn lua_difficulty_uses_the_two_integer_bn_fields() {
    for (id, difficulty, base) in [
        ("mon_chicken", 0, 0),
        ("mon_zombie", 4, 0),
        ("mon_zombie_rot", 2, 0),
        ("mon_zombie_tough", 8, 0),
        ("mon_zombie_hulk", 117, 5),
        ("mon_jabberwock", 129, 0),
    ] {
        let m = data().monster_definition(id).unwrap();
        assert_eq!(
            (m.difficulty, m.difficulty_base),
            (difficulty, base),
            "{id}"
        );
    }
}

/// Let the real test mod register a different callback for each startup
/// selection, then rebuild the VM from a save and exercise every branch.
#[test]
fn npc_startup_choices_restore_live_dialogue_hooks() {
    let rt = data().start_lua(&["npc_lua_hook_test"]).unwrap();
    let fresh = || {
        let mut w = world();
        w.enable_community(data().community_catalog().unwrap())
            .unwrap();
        w.spawn_npc("NPC_evac_shelter_survivor", Point { x: 2, y: 0 })
            .unwrap();
        w.enable_lua(&rt).unwrap();
        w
    };
    for choice in [1, 2, 3, 4, -1] {
        let mut w = fresh();
        let menu = w.lua_start_menu().unwrap();
        assert_eq!(menu.title, "Choose Current Test");
        assert_eq!(menu.options.len(), 4);
        assert!(w.lua_choose_start(5).is_err());
        w.lua_choose_start(choice).unwrap();
        assert!(w.lua_start_menu().is_none());
        let mut other = fresh();
        other
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        for game in [&mut w, &mut other] {
            assert!(game.lua_start_menu().is_none());
            let out = game.lua_open_dialogue(1, None).unwrap();
            if choice == -1 {
                assert!(out.is_none());
                continue;
            }
            let out = out.unwrap();
            match choice {
                1 => {
                    assert_eq!(out.topic.as_deref(), Some("TALK_FRIEND"));
                    assert_eq!(
                        game.dialogue_line("TALK_FRIEND"),
                        Some("What is it, friend?")
                    );
                    let topic = game
                        .lua_dialogue_option(1, "TALK_MISSION_LIST")
                        .unwrap()
                        .unwrap();
                    assert_eq!(game.dialogue_line(&topic), Some("I'm on watch."));
                    game.lua_close_dialogue(1).unwrap();
                    assert!(game
                        .lua_messages()
                        .any(|s| s.contains("Dialogue ended with")));
                }
                2 => {
                    assert_eq!(out.question.as_deref(), Some("Allow Interaction?"));
                    assert!(
                        !game
                            .lua_open_dialogue(1, Some(false))
                            .unwrap()
                            .unwrap()
                            .allowed
                    );
                    assert!(
                        game.lua_open_dialogue(1, Some(true))
                            .unwrap()
                            .unwrap()
                            .allowed
                    );
                }
                3 => assert!(out.forced && !out.allowed),
                4 => {
                    let name = &game.npc(1).unwrap().name;
                    assert!(game
                        .lua_messages()
                        .any(|s| s.ends_with(&format!("Interacted with {name}"))));
                }
                _ => unreachable!(),
            }
            assert_eq!(game.elapsed_moves(), 0);
        }
    }
}

/// Neither an unapproved data pack nor an invalid menu choice in a saved
/// world can grant callbacks. Invalid saved state leaves the receiver intact.
#[test]
fn saved_ui_choices_and_character_values_are_typed_and_bounded() {
    use crt_core::character::CharacterProfile;
    let d = data();
    let mut w = world();
    w.enable_community(d.community_catalog().unwrap()).unwrap();
    w.enable_training(&CharacterProfile::valley(w.survivor().unwrap(), 15))
        .unwrap();
    assert!(w.lua_start_menu().is_none());
    assert!(w.lua_skills().is_empty());
    let mut inert = w.clone();
    assert!(inert.practice("melee", 20, 10) > 0);
    let rt = d
        .start_lua(&["npc_lua_hook_test", "skills_through_kills"])
        .unwrap();
    w.enable_lua(&rt).unwrap();
    let original = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for (key, malformed) in [
        ("@menu", json!({"choice":{"integer":9}})),
        ("@menu", json!({"choice":{"text":"1"}})),
        ("@avatar", json!({"x":{"integer":99}})),
        ("@avatar", json!({"x":{"text":"a".repeat(2049)}})),
    ] {
        let mut bad = original.clone();
        bad["lua_storage"][key] = malformed;
        assert!(w
            .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(
            original,
            serde_json::to_value(w.snapshot().unwrap()).unwrap()
        );
    }
}
