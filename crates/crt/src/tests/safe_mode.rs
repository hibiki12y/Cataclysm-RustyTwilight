//! Safe mode rules: blocking newly seen enemies without spending a turn,
//! ignoring once, adding/deleting rules in the shared ListPanel, persistence
//! across checkpoints, wave gating and KO/EN layout checks.

use crt_core::{MonsterAttitude, Point, ZombieStats};
use serde_json::{json, Value};
use unicode_width::UnicodeWidthStr;

use super::*;
use crate::{
    checkpoint,
    client::tests::{checkout, encode},
    controls::panels::tests::game as new_game,
    mission::Mission,
    safe_mode::{
        self, RuleAttitude, RuleState, SafeMode, ADD, CLEAR_IGNORED, DELETE, TOGGLE, WHITELIST,
    },
    view::{Language, View},
};

fn spawn_hostile(session: &mut Session<'_>, at: Point) {
    session
        .mission
        .world
        .spawn_zombie(
            at,
            ZombieStats {
                hp: 20,
                speed: 100,
                vision_night: 10,
                melee_dice: 1,
                melee_dice_sides: 2,
                attack_cost: 100,
            },
        )
        .unwrap();
}

/// Import BN's off, on and stopped states from a submap. BN turns the off
/// state on when it loads, because its option is on. A nearby zombie
/// must still stop a step, and a later CRT toggle must win on resume.
#[test]
fn bn_world_safe_mode_applies_only_at_start() {
    use crate::{compat, mission::Start};
    use std::fs;

    let (data, maps) = checkout();
    let dir = std::env::temp_dir().join(format!("crt-safe-mode-{}", std::process::id()));
    let segment = dir.join("maps/0.0.0");
    fs::create_dir_all(&segment).unwrap();
    let map = json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_floor",144]]}]);
    fs::write(segment.join("0.0.0.map"), map.to_string()).unwrap();
    let path = dir.join("test.sav");
    for (world, mode, enabled) in [
        (true, Some(1), true),
        (true, Some(2), true),
        (true, Some(0), true),
        (true, None, false),
        (false, Some(1), false),
    ] {
        let mut body = json!({"turn":43200,"player":{"id":1,"name":"Kai","abs_pos":[5,5,0],
            "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000}});
        if let Some(mode) = mode {
            body["run_mode"] = json!(mode);
        }
        if mode == Some(2) {
            body["active_monsters"] = json!([{"typeid":"mon_zombie","pos_abs":[7,5,0],"hp":20}]);
        }
        fs::write(&path, format!("# version 30\n{body}")).unwrap();
        let options = compat::Options {
            import: Some(path.clone()),
            world,
            ..Default::default()
        };
        let imported = options.read_import(data).unwrap();
        let mut mission = Start {
            campaign: true,
            seed: Some(42),
            bn_import: imported.as_ref(),
            ..Default::default()
        }
        .prepare(data, Some(maps))
        .unwrap();
        let setup = options.setup(data, None, imported).unwrap();
        compat::activate(&mut mission, data, setup, &[]).unwrap();
        mission.activate_start().unwrap();
        let mut session = Session::new(mission);
        assert_eq!(
            session.safe_mode.enabled, enabled,
            "world={world}, mode={mode:?}"
        );
        if mode == Some(2) {
            session.key('d').unwrap();
            assert_eq!(session.mission.world.elapsed_moves(), 0);
            assert_eq!(session.safe_mode.ignored.len(), 1);
        }
        session.open_panel("safe_mode").unwrap();
        session.pick("safe_mode", 0, TOGGLE).unwrap();
        let bytes = encode(&session);
        let mut resumed = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        assert_eq!(resumed.safe_mode.enabled, !enabled);
        resumed.cancel();
        resumed.key('r').unwrap();
        assert_eq!(resumed.safe_mode.enabled, enabled);

        if world && mode == Some(1) {
            // The starting mode is part of the rules, even after opting out.
            let mut changed: Value = serde_json::from_slice(&bytes).unwrap();
            changed["game"]["compatibility"]["imported"]["safe_mode"] = json!(false);
            let changed = checkpoint::signed(changed).unwrap();
            assert!(matches!(
                checkpoint::decode_with_maps(&changed, data, maps),
                Err(error) if error.to_string().contains("save data mismatch")
            ));
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

/// Checks that an import starts with the choice of techniques in its BN save.
/// With `manual_combat_mode` the player picks each move, so that no move comes
/// by itself. Without it, or when the save does not name it, BN picks them.
/// The choice must survive the style of the save, a checkpoint and a restart.
#[test]
fn an_import_keeps_the_manual_combat_mode_of_its_save() {
    use crate::{compat, mission::Start};

    let (data, maps) = checkout();
    for (mode, automatic) in [(Some(true), false), (Some(false), true), (None, true)] {
        let mut body = json!({"turn":43200,"player":{"id":1,"name":"Kai","abs_pos":[5,5,0],
            "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
            "martial_arts_data":{"ma_styles":["style_boxing"],"style_selected":"style_boxing"}}});
        if let Some(mode) = mode {
            body["manual_combat_mode"] = json!(mode);
        }
        let save = crt_core::BnSave::parse(&format!("# version 30\n{body}"), data);
        let imported = Some(save.unwrap());
        let mut mission = Start {
            campaign: true,
            seed: Some(42),
            bn_import: imported.as_ref(),
            ..Default::default()
        }
        .prepare(data, Some(maps))
        .unwrap();
        let setup = compat::Options::default()
            .setup(data, None, imported)
            .unwrap();
        compat::activate(&mut mission, data, setup, &[]).unwrap();
        mission.activate_start().unwrap();
        let session = Session::new(mission);
        let picks = |s: &Session| {
            assert_eq!(s.mission.world.martial_style().unwrap().id, "style_boxing");
            s.mission.world.automatic_techniques()
        };
        assert_eq!(picks(&session), automatic, "mode={mode:?}");
        let mut resumed = checkpoint::decode_with_maps(&encode(&session), data, maps).unwrap();
        assert_eq!(picks(&resumed), automatic, "mode={mode:?}");
        resumed.key('r').unwrap();
        assert_eq!(picks(&resumed), automatic, "mode={mode:?}");
    }
}

/// Checks iterative wildcard matching, attitude/distance filtering, whitelist
/// override ordering, and BN `is_sound_safe` semantics.
#[test]
fn safe_mode_rules_match_monsters_and_sounds() {
    assert!(safe_mode::wildcard_match("Zombie Brute", "zombie*"));
    assert!(safe_mode::wildcard_match("zombie", "*ZOM*"));
    assert!(!safe_mode::wildcard_match("zombie", ""));
    assert!(!safe_mode::wildcard_match("wolf", "zombie*"));

    let mut mode = SafeMode::default();
    assert_eq!(
        mode.check_monster("zombie", MonsterAttitude::Attack, 10),
        RuleState::Blacklisted
    );
    assert_eq!(
        mode.check_monster("deer", MonsterAttitude::Flee, 3),
        RuleState::None
    );

    mode.add_rule("zombie*", RuleAttitude::Hostile, 5, false)
        .unwrap();
    assert_eq!(
        mode.check_monster("zombie brute", MonsterAttitude::Attack, 5),
        RuleState::Blacklisted
    );
    assert_eq!(
        mode.check_monster("zombie brute", MonsterAttitude::Attack, 6),
        RuleState::None
    );
    assert_eq!(
        mode.check_monster("zombie brute", MonsterAttitude::Friend, 2),
        RuleState::None
    );

    // Whitelist overrides earlier blacklist.
    mode.add_rule("*brute", RuleAttitude::Any, 0, true).unwrap();
    assert_eq!(
        mode.check_monster("zombie brute", MonsterAttitude::Attack, 3),
        RuleState::Whitelisted
    );

    // Sound safety matches BN: whitelist marks safe, blacklist returns false.
    let mut sounds = SafeMode::default();
    assert!(!sounds.is_sound_safe("shriek", 10));
    sounds
        .add_rule("shriek", RuleAttitude::Any, 5, true)
        .unwrap();
    assert!(!sounds.is_sound_safe("shriek", 5));
    sounds.rules[0].sound = true;
    assert!(sounds.is_sound_safe("shriek", 5));
    assert!(!sounds.is_sound_safe("shriek", 4));
    sounds
        .add_rule("shriek", RuleAttitude::Any, 8, false)
        .unwrap();
    sounds.rules[1].sound = true;
    assert!(!sounds.is_sound_safe("shriek", 10));
}

/// Checks that safe mode blocks movement on a newly seen enemy with 0 elapsed
/// moves, reports its name, and allows moving past it once ignored.
#[test]
fn safe_mode_blocks_once_without_spending_time() {
    let mut session = new_game();
    let target = Point {
        x: session.mission.world.player().x + 2,
        y: session.mission.world.player().y,
    };
    spawn_hostile(&mut session, target);
    session.safe_mode.enabled = true;

    let before_moves = session.mission.world.elapsed_moves();
    let before_pos = session.mission.world.player();
    session.key('d').unwrap();

    assert_eq!(session.mission.world.elapsed_moves(), before_moves);
    assert_eq!(session.mission.world.player(), before_pos);
    let report = session.report.as_ref().expect("safe mode warning reported");
    assert!(report.text(Language::En).contains("Safe mode"));
    assert!(report.text(Language::Ko).contains("안전모드"));
    assert_eq!(session.safe_mode.ignored.len(), 1);

    // Moving again proceeds because that enemy is already ignored.
    session.key('d').unwrap();
    assert!(session.mission.world.elapsed_moves() > before_moves);
    assert_ne!(session.mission.world.player(), before_pos);
}

/// Checks adding, toggling, deleting rules through the shared ListPanel,
/// wave gating, checkpoint roundtrip/omission, and KO/EN 56x21 + 80x24 layout.
#[test]
fn safe_mode_panel_wave_gate_persistence_and_layout() {
    // Pre-wave game disables safe mode panel and movement interception.
    let (data, maps) = checkout();
    let mut old = Session::new(Mission::new(data).unwrap());
    assert!(old.open_panel("safe_mode").is_err());

    let mut session = new_game();
    // Empty state is omitted from checkpoint JSON.
    let empty_json: Value = serde_json::from_slice(&encode(&session)).unwrap();
    assert!(empty_json["game"]["state"].get("safe_mode").is_none());

    // Toggle on and add a rule via the shared ListPanel + text editor.
    session.open_panel("safe_mode").unwrap();
    session.pick("safe_mode", 0, TOGGLE).unwrap();
    assert!(session.safe_mode.enabled);
    session.pick("safe_mode", 0, ADD).unwrap();
    for ch in "zombie*|hostile|4".chars() {
        session.key(ch).unwrap();
    }
    session.key('\n').unwrap();
    assert_eq!(session.safe_mode.rules.len(), 1);
    assert_eq!(session.safe_mode.rules[0].name, "zombie*");
    assert_eq!(session.safe_mode.rules[0].attitude, RuleAttitude::Hostile);
    assert_eq!(session.safe_mode.rules[0].distance, 4);
    assert!(!session.safe_mode.rules[0].whitelist);

    // Toggle blacklist -> whitelist on row 1.
    session.pick("safe_mode", 1, WHITELIST).unwrap();
    assert!(session.safe_mode.rules[0].whitelist);

    // Check KO/EN panel rendering fits within 56x21 and 80x24.
    let menu = session.panel().cloned().unwrap_or_default();
    for language in [Language::Ko, Language::En] {
        let panel = safe_mode::list(&session, &menu, language);
        assert!(panel.title.width() <= 56, "title too wide: {}", panel.title);
        for (width, height) in [(56u16, 21u16), (80u16, 24u16)] {
            let rendered = View {
                language,
                color: false,
            }
            .frame(&session, width, height);
            assert!(
                rendered.lines().count() <= usize::from(height),
                "too many rows in {language:?} {width}x{height}:\n{rendered}"
            );
            for line in rendered.lines() {
                assert!(
                    line.width() <= usize::from(width),
                    "line exceeds {width} cols in {language:?}: {line}"
                );
            }
        }
    }

    // Roundtrip through checkpoint and verify persisted state.
    let bytes = encode(&session);
    let saved_json: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(saved_json["game"]["state"].get("safe_mode").is_some());
    let mut restored = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(restored.safe_mode, session.safe_mode);

    // Reject unknown fields in safe_mode checkpoint data.
    let mut tampered = saved_json;
    tampered["game"]["state"]["safe_mode"]["bogus"] = json!(true);
    assert!(checkpoint::signed(tampered)
        .and_then(|bytes| checkpoint::decode_with_maps(&bytes, data, maps))
        .is_err());

    // Reject non-empty safe_mode tampered into an earlier-wave (Mission::new) save.
    let mut old_json: Value = serde_json::from_slice(&encode(&old)).unwrap();
    old_json["game"]["state"]["safe_mode"] = json!({ "enabled": true });
    assert!(checkpoint::signed(old_json)
        .and_then(|bytes| checkpoint::decode_with_maps(&bytes, data, maps))
        .is_err());

    // Delete the rule and clear ignored entries.
    restored
        .safe_mode
        .ignored
        .insert(safe_mode::IgnoredMonster {
            zone: "valley".to_owned(),
            name: "zombie".to_owned(),
            index: 0,
        });
    restored.open_panel("safe_mode").unwrap();
    restored.pick("safe_mode", 0, CLEAR_IGNORED).unwrap();
    assert!(restored.safe_mode.ignored.is_empty());
    restored.pick("safe_mode", 1, DELETE).unwrap();
    assert!(restored.safe_mode.rules.is_empty());
    // Ensure a Mission constructed directly still builds cleanly.
    let _ = Mission::new(data).unwrap();
}

/// Checks that ignored enemies are keyed by stable `spawn_index` rather than
/// their vector offset: killing the first of two same-named zombies must not
/// silence safe mode for the second.
#[test]
fn safe_mode_ignores_by_spawn_index_not_vector_offset() {
    let (data, _) = checkout();
    let spec: crt_core::MapSpec = serde_json::from_value(json!({
        "rows": [".......", ".......", "......."],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut world = crt_core::World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    world
        .spawn_zombie(
            Point { x: 2, y: 1 },
            ZombieStats {
                hp: 1,
                speed: 100,
                vision_night: 10,
                melee_dice: 1,
                melee_dice_sides: 1,
                attack_cost: 100,
            },
        )
        .unwrap();
    world
        .spawn_zombie(
            Point { x: 4, y: 1 },
            ZombieStats {
                hp: 20,
                speed: 100,
                vision_night: 10,
                melee_dice: 1,
                melee_dice_sides: 2,
                attack_cost: 100,
            },
        )
        .unwrap();
    let mut session = new_game();
    session.mission.world = world;
    let first_spawn = session.mission.world.monsters()[0].spawn_index();
    let second_spawn = session.mission.world.monsters()[1].spawn_index();
    assert_ne!(first_spawn, second_spawn);

    session.safe_mode.enabled = true;
    // First move blocks on zombie 0 and records its spawn_index.
    let before = session.mission.world.elapsed_moves();
    session.key('d').unwrap();
    assert_eq!(session.mission.world.elapsed_moves(), before);
    assert_eq!(session.safe_mode.ignored.len(), 1);
    assert_eq!(
        session.safe_mode.ignored.iter().next().unwrap().index,
        first_spawn
    );

    // Kill the first zombie directly so the second shifts into vector index 0
    // before safe mode has seen it.
    for _ in 0..8 {
        if session
            .mission
            .world
            .monsters()
            .iter()
            .all(|m| m.spawn_index() != first_spawn || m.hp == 0)
        {
            break;
        }
        session
            .mission
            .world
            .apply(crt_core::Action::Step(crt_core::Direction::East));
    }
    assert_eq!(session.mission.world.monsters().len(), 1);
    assert_eq!(
        session.mission.world.monsters()[0].spawn_index(),
        second_spawn
    );

    // Even at vector index 0, the second zombie still triggers safe mode.
    let before_second = session.mission.world.elapsed_moves();
    session.key('d').unwrap();
    assert_eq!(session.mission.world.elapsed_moves(), before_second);
    assert!(session
        .safe_mode
        .ignored
        .iter()
        .any(|entry| entry.index == second_spawn));
}

/// A camouflaged monster on a visible tile that `can_see_monster` hides must
/// not trigger safe mode or block movement.
#[test]
fn safe_mode_ignores_hidden_camouflage_monster_on_visible_tile() {
    let mut session = new_game();
    let (data, _) = checkout();
    let base = crt_core::Survivor::new(data);
    let spec: crt_core::MapSpec = serde_json::from_value(json!({
        "rows": vec![".".repeat(15); 15],
        "fill_ter": "t_pavement",
    }))
    .unwrap();
    let mut world = crt_core::World::new(spec.build(data).unwrap(), Point { x: 7, y: 7 }).unwrap();
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    world.set_survivor(base).unwrap();
    let mut profile = crt_core::character::CharacterProfile::valley(base, 15);
    profile.stats.perception = 1;
    world.enable_training(&profile).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_lifecycle(42).unwrap();
    world
        .enable_senses(crt_core::Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    world
        .spawn_monster(
            Point {
                x: world.player().x + 2,
                y: world.player().y,
            },
            "mon_zombie_soldier_camo_2",
        )
        .unwrap();
    let m = &world.monsters()[0];
    assert!(world.can_see(m.position));
    assert!(!world.can_see_monster(m));
    session.mission.world = world;
    session.safe_mode.enabled = true;
    let before = session.mission.world.elapsed_moves();
    session.key('d').unwrap();
    assert!(session.safe_mode.ignored.is_empty());
    assert!(session.mission.world.elapsed_moves() > before);
}

/// What: Safe Mode stops `>` auto-walk before moving into a visible hostile
/// monster, resolves the monster's display name instead of raw `mon_zombie`,
/// and displays `SAFE`/`안전` on the HUD while enabled.
/// Why: `approach_exit` called `self.act` directly, bypassing `check_step`.
/// How: enable Safe Mode on a campaign, spawn a zombie on the East exit route,
/// press `g` then `>`, and assert zero damage plus HUD badge and name.
#[test]
fn safe_mode_stops_auto_walk_to_exit_and_names_valley_monster() {
    let mut session = new_game();
    session.safe_mode.enabled = true;
    for language in [Language::En, Language::Ko] {
        let view = View {
            language,
            color: false,
        };
        for (cols, rows) in [(80, 24), (crate::view::MIN_COLS, crate::view::MIN_ROWS)] {
            let frame = view.frame(&session, cols, rows);
            assert!(frame.contains(language.text("안전", "SAFE")), "{frame}");
            assert!(
                frame.lines().all(|l| l.width() <= usize::from(cols)),
                "{cols}x{rows}: {frame}"
            );
        }
    }
    let exit = session
        .mission
        .region_exit(crt_core::Direction::East)
        .expect("east exit");
    let route = session.mission.world.walking_route(exit).expect("route");
    let target = session.mission.world.player();
    let spot = route
        .squares
        .iter()
        .copied()
        .find(|&p| p != target && session.mission.world.can_see(p))
        .expect("visible step along east exit route");
    session
        .mission
        .world
        .spawn_monster(spot, "mon_zombie")
        .unwrap();
    session.guide_exit = Some(crt_core::Direction::East);
    session.guide = true;
    let before = session.mission.world.player();
    session.key('>').unwrap();
    assert_eq!(session.mission.world.player(), before);
    assert_eq!(session.mission.world.damage_taken(), 0);
    let report = session.report.as_ref().expect("safe mode warning");
    assert!(report.text(Language::En).contains("zombie"));
    assert!(!report.text(Language::En).contains("mon_zombie"));
}

/// What: uppercase `'E'` opens `TacticsPage::Effects` when an effect is
/// active, and `'='` wields/stows a carried melee weapon when no valley
/// `extra_item` exists. Why: `'E'` previously fell through to lowercase `'e'`
/// (`No bat in inventory`) and `'='` was a silent no-op in campaigns.
/// How: apply a `pkill1` effect and press `'E'`, then carry a `bat` and press
/// `'='` twice.
#[test]
fn uppercase_e_opens_effects_and_equals_wields_carried_weapon() {
    let mut session = new_game();
    if !session.mission.world.monster_tactics_enabled() {
        session.mission.world.enable_monster_tactics().unwrap();
    }
    let dose = crt_core::Dose {
        id: "pkill1",
        seconds: 60,
        intensity: 1,
        ..Default::default()
    };
    session.mission.world.take_dose(dose).unwrap();
    session.key('E').unwrap();
    assert_eq!(session.mode, Mode::Tactics);
    assert_eq!(session.tactics.page, crate::controls::TacticsPage::Effects);
    session.cancel();

    let here = session.mission.world.player();
    let bat = crt_core::Direction::ALL
        .into_iter()
        .filter_map(|d| here.neighbor(d))
        .find_map(|p| session.mission.world.place_single_by_id(p, "bat").ok())
        .expect("free square beside player");
    session.mission.world.apply(crt_core::Action::Pickup(bat));
    if let Some(wielded) = session.mission.world.weapon_instance() {
        session
            .mission
            .world
            .apply(crt_core::Action::ToggleInstance(wielded));
    }
    assert!(session.mission.world.weapon_instance().is_none());
    let expected = session
        .mission
        .world
        .instances()
        .find(|it| {
            it.position.is_none()
                && !it.equipped
                && session.mission.world.weapon_stats(it.kind).is_some()
        })
        .map(|it| it.id)
        .expect("carried melee weapon");
    session.key('=').unwrap();
    assert_eq!(
        session.mission.world.weapon_instance(),
        Some(expected),
        "extra={:?} last={:?} change={:?} commands={:?} survival={} mode={:?}",
        session.mission.extra_item(),
        session.mission.last,
        session.mission.world.gear_change(expected),
        session.commands(),
        session.mission.survival,
        session.mode
    );
    assert!(
        session.commands().ends_with(&format!(";{expected}e")),
        "commands={}",
        session.commands()
    );
    session.key('=').unwrap();
    assert!(session.mission.world.weapon_instance().is_none());

    // Checkpoint encode -> decode -> 'r' restart preserves pickup_limit_capacity.
    let (data, maps) = checkout();
    let mut initial_session = new_game();
    initial_session
        .initial
        .world
        .set_pickup_limit_capacity(true)
        .unwrap();
    initial_session
        .mission
        .world
        .set_pickup_limit_capacity(true)
        .unwrap();
    let encoded = encode(&initial_session);
    let mut resumed = checkpoint::decode_with_maps(&encoded, data, maps).unwrap();
    assert!(resumed.mission.world.pickup_limit_capacity());
    resumed.key('r').unwrap();
    assert!(resumed.mission.world.pickup_limit_capacity());

    // Tampering limit_pickup_capacity onto a pre-UI_PICKUP_RULES save must fail decode.
    let old_mission = Mission::new(data).unwrap();
    let mut old_json: Value = serde_json::from_slice(&encode(&Session::new(old_mission))).unwrap();
    old_json["game"]["limit_pickup_capacity"] = json!(true);
    let err = format!(
        "{:#}",
        checkpoint::signed(old_json)
            .and_then(|bytes| checkpoint::decode(&bytes, data))
            .map(|_| ())
            .unwrap_err()
    );
    assert!(
        err.contains("pickup rules require the rules of the current wave"),
        "{err}"
    );
}

/// What: every action of BN's safe mode manager on the rule under the cursor.
/// Why: the last matching rule wins, so the order, the copy and the disabled
/// mark must survive a save and a replay. How: the same commands that the
/// browser sends, then the list, the match, a reload and a replay.
#[test]
fn the_manager_changes_each_column_and_keeps_the_rule_under_the_cursor() {
    use crate::client::{
        tests::{shelter, Table},
        Command, Input,
    };
    let choose = |row: u64, action: char| Command::Choose {
        panel: "safe_mode".into(),
        row,
        action,
    };
    let mut game = shelter();
    let mut table = Table::new(&game);
    let open = Command::Panel {
        id: "safe_mode".into(),
    };
    table.done(open, &mut game);
    let shown = |game: &Session| {
        let menu = game.panel().cloned().unwrap();
        let list = safe_mode::list(game, &menu, Language::En);
        let rows = list.rows.iter().map(|row| row.cells.join(" "));
        (rows.collect::<Vec<_>>(), menu.row.unwrap_or(1))
    };
    table.done(choose(0, safe_mode::DEFAULTS), &mut game);
    assert_eq!(shown(&game).1, 2);
    table.done(choose(2, DELETE), &mut game);
    assert_eq!(
        shown(&game),
        (vec!["1 * Hostile 0 Blacklist Hostile".to_owned()], 1)
    );

    // Each column has its own action. An allowed creature shows no distance.
    table.done(choose(1, safe_mode::ATTITUDE), &mut game);
    table.done(choose(1, WHITELIST), &mut game);
    assert_eq!(shown(&game).0, ["1 * Neutral --- Whitelist Hostile"]);
    table.done(choose(1, safe_mode::COPY), &mut game);
    assert_eq!(shown(&game).1, 2);
    for (action, text) in [(safe_mode::NAME, "human"), (safe_mode::DISTANCE, "7")] {
        table.done(choose(2, action), &mut game);
        table.press(Input::Backspace, &mut game);
        game.type_text(text).unwrap();
        table.press(Input::Enter, &mut game);
    }
    table.done(choose(2, WHITELIST), &mut game);
    assert_eq!(
        shown(&game).0,
        [
            "1 * Neutral --- Whitelist Hostile",
            "2 human Neutral 7 Blacklist Hostile"
        ]
    );

    // The cursor follows the moved rule, and the order decides.
    let state = |game: &Session| {
        game.safe_mode
            .check_monster("human", MonsterAttitude::Ignore, 3)
    };
    assert_eq!(state(&game), RuleState::Blacklisted);
    table.done(choose(2, safe_mode::LOWER), &mut game);
    assert_eq!(shown(&game).1, 1);
    assert_eq!(state(&game), RuleState::Whitelisted);
    table.done(choose(2, safe_mode::DISABLE), &mut game);
    assert_eq!(state(&game), RuleState::Blacklisted);

    let mut replay = shelter();
    replay.replay(game.commands()).unwrap();
    assert_eq!(replay.safe_mode, game.safe_mode);
    let (data, maps) = checkout();
    let saved = checkpoint::decode_with_maps(&encode(&game), data, maps).unwrap();
    assert_eq!(saved.safe_mode, game.safe_mode);

    table.done(choose(2, DELETE), &mut game);
    assert_eq!(
        shown(&game),
        (vec!["1 human Neutral 7 Blacklist Hostile".to_owned()], 1)
    );
}

/// Both BN defaults belong to the selected scope. Start in the shelter,
/// switch pages and test the wildcard without spending a turn or losing the cursor.
#[test]
fn safe_mode_pages_and_categories_follow_the_saved_rule() {
    use crate::client::{
        tests::{shelter, Table},
        Command, Input,
    };
    let mut game = shelter();
    let mut table = Table::new(&game);
    let list = |game: &Session, language| crate::view::panels::current(game, language).unwrap();
    let pick = |game: &Session, key: char| {
        list(game, Language::En)
            .actions
            .iter()
            .find(|a| a.key == Some(key))
            .unwrap_or_else(|| panic!("missing action {key}"))
            .pick
            .clone()
    };
    let open = Command::Panel {
        id: "safe_mode".into(),
    };
    table.done(open.clone(), &mut game);
    let start = list(&game, Language::En);
    let tabs = start.tabs.as_ref().expect("safe mode scope tabs");
    assert_eq!(tabs.labels, ["Global", "Character"]);
    assert_eq!(tabs.active, 0);
    assert!(start
        .empty
        .unwrap()
        .contains("Press ~ to add a default ruleset"));
    assert!(list(&game, Language::Ko).empty.unwrap().contains('~'));
    assert!(start.rows.is_empty());
    table.done(pick(&game, safe_mode::DEFAULTS), &mut game);
    let defaults = list(&game, Language::En);
    assert_eq!(defaults.rows.len(), 2);
    assert_eq!(
        defaults.rows[0].cells,
        ["1", "*", "Hostile", "0", "Blacklist", "Hostile"]
    );
    assert_eq!(
        defaults.rows[1].cells,
        ["2", "*", "---", "5", "Whitelist", "Sound"]
    );
    assert!(defaults.rows[1].selected);
    assert!(game.safe_mode.is_sound_safe("footsteps", 5));
    assert!(!game.safe_mode.is_sound_safe("footsteps", 4));
    assert_eq!(
        game.safe_mode
            .check_monster("zombie", MonsterAttitude::Attack, 1),
        RuleState::Blacklisted
    );
    let before = game.commands().to_owned();
    table.done(pick(&game, 'l'), &mut game);
    let empty = list(&game, Language::En);
    assert_eq!(empty.tabs.unwrap().active, 1);
    assert!(empty.rows.is_empty());
    assert!(!empty.empty.unwrap().contains("inactive"));
    assert!(game.pick("safe_mode", 1, DELETE).is_err());
    table.done(pick(&game, 'o'), &mut game);
    assert!(list(&game, Language::En).rows[0].selected);
    table.done(pick(&game, 'y'), &mut game);
    let preview = list(&game, Language::En);
    assert!(preview.tabs.is_none() && preview.switched.is_none());
    assert!(preview.title.contains("monsters match: *"));
    assert!(preview.rows.iter().any(|r| r.cells[1] == "zombie"));
    assert!(game.pick("safe_mode", 1, DELETE).is_err());
    let (data, maps) = checkout();
    let mut game = checkpoint::decode_with_maps(&encode(&game), data, maps).unwrap();
    assert_eq!(list(&game, Language::En), preview);
    let mut table = Table::new(&game);
    table.press(Input::Esc, &mut game);
    assert!(list(&game, Language::En).rows[0].selected);
    assert_eq!(game.commands(), before);
    table.done(pick(&game, 'z'), &mut game);
    assert!(!game.safe_mode.is_sound_safe("footsteps", 10));
    assert_eq!(
        game.safe_mode
            .check_monster("zombie", MonsterAttitude::Attack, 1),
        RuleState::None
    );
    table.done(pick(&game, 'z'), &mut game);
    table.done(pick(&game, 'u'), &mut game);
    table.done(pick(&game, 'n'), &mut game);
    table.done(pick(&game, '0'), &mut game);
    let moved = list(&game, Language::Ko);
    assert_eq!(moved.tabs.unwrap().active, 1);
    assert_eq!(moved.rows.len(), 1);
    assert_eq!(moved.rows[0].id, 2);
    assert_eq!(moved.rows[0].cells[0], "1");
    table.done(pick(&game, WHITELIST), &mut game);
    assert_eq!(
        game.safe_mode
            .check_monster("zombie", MonsterAttitude::Attack, 1),
        RuleState::Whitelisted
    );
    let saved = checkpoint::decode_with_maps(&encode(&game), data, maps).unwrap();
    assert_eq!(saved.safe_mode, game.safe_mode);
    assert_eq!(list(&saved, Language::En), list(&game, Language::En));
    let mut replay = shelter();
    replay.replay(game.commands()).unwrap();
    assert_eq!(replay.safe_mode, game.safe_mode);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// Older recordings add a single hostile rule with f and store no scope.
/// Open such a saved editor, then override a newer global rule and replay it.
#[test]
fn safe_mode_old_editor_and_character_exceptions_survive_global_insertion() {
    use crate::{
        client::{tests::shelter, Command, Input, Refused},
        controls::gear_testing::reload,
        view::panels::current,
    };
    let mut game = shelter();
    game.replay("{safe_mode:0:f}{safe_mode:0:rule=7a6f6d626965}{safe_mode:2:m}")
        .unwrap();
    let mut table = crate::client::tests::Table::new(&game);
    table.done(
        Command::Panel {
            id: "safe_mode".into(),
        },
        &mut game,
    );
    let list = |game: &Session| current(game, Language::En).unwrap();
    assert!(list(&game).rows.is_empty());
    let mut old = game.panel().unwrap().clone();
    old.tab = None;
    old.row = Some(2);
    game.restore_panel(old).unwrap();
    table.press(Input::Enter, &mut game);
    let old: Value = serde_json::from_slice(&encode(&game)).unwrap();
    let rules = &old["game"]["state"]["safe_mode"];
    assert!(rules.get("global_count").is_none());
    assert!(rules["rules"][0].get("sound").is_none());
    assert!(old["game"]["panel"].get("tab").is_none());
    let mut game = reload(&game);
    let active = list(&game);
    assert_eq!(active.tabs.unwrap().active, 1);
    assert_eq!(active.rows.len(), 2);
    assert_eq!(active.edit.unwrap().text, "zombie");
    table.press(Input::Esc, &mut game);
    let mut invalid = game.panel().unwrap().clone();
    invalid.tab = Some(1);
    assert!(game.restore_panel(invalid).is_err());
    table.press(Input::Char('['), &mut game);
    table.press(Input::Char(ADD), &mut game);
    let global = list(&game).edit.unwrap();
    table.press(Input::Esc, &mut game);
    table.press(Input::Char(']'), &mut game);
    table.press(Input::Char(ADD), &mut game);
    table.refused(
        Command::SubmitEdit {
            editor: global.editor,
            previous: global.text,
            text: "wolf".into(),
        },
        &mut game,
        Refused::Text,
    );
    table.press(Input::Esc, &mut game);
    table.press(Input::Char('['), &mut game);
    table.press(Input::Char(ADD), &mut game);
    table.type_keys("zom*", &mut game);
    table.press(Input::Enter, &mut game);
    assert_eq!(game.safe_mode.global_count, 1);
    assert_eq!(game.safe_mode.rules[0].name, "zom*");
    assert_eq!(
        game.safe_mode
            .check_monster("zombie", MonsterAttitude::Attack, 1),
        RuleState::Whitelisted
    );
    let before = game.commands().to_owned();
    table.press(Input::Char('/'), &mut game);
    table.type_keys("no match", &mut game);
    table.press(Input::Enter, &mut game);
    let filtered = list(&game);
    assert!(filtered.rows.is_empty());
    assert!(filtered
        .actions
        .iter()
        .all(|a| filtered.whole.contains(&a.key.unwrap())));
    table.refused(
        Command::Choose {
            panel: "safe_mode".into(),
            row: 1,
            action: DELETE,
        },
        &mut game,
        Refused::Gone,
    );
    table.press(Input::Char(']'), &mut game);
    assert!(list(&game).filter.is_empty());
    assert_eq!(list(&game).rows[0].id, 2);
    table.press(Input::Char(safe_mode::LOWER), &mut game);
    assert_eq!(game.commands(), before);
    table.press(Input::Esc, &mut game);
    let mut replay = shelter();
    replay.replay(&before).unwrap();
    assert_eq!(replay.safe_mode, game.safe_mode);
}
