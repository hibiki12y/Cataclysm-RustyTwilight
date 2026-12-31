//! Drive the normal item menu, aiming cursor and map with real BN equipment.
//! Two slow targets are visible. A third sits behind a wall on the firing lane.

use super::*;

const EAST: Point = Point { x: 10, y: 5 };
const SOUTH: Point = Point { x: 5, y: 12 };
const HIDDEN: Point = Point { x: 16, y: 6 };

fn range() -> Session<'static> {
    range_with_survivor(Survivor::new(crate::tests::catalog()))
}

fn range_with_survivor(survivor: Survivor) -> Session<'static> {
    let data = crate::tests::catalog();
    let mut rows = vec![".".repeat(46); 18];
    rows[6].replace_range(12..13, "#");
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": rows, "fill_ter":"t_floor", "terrain":{"#":"t_wall"}
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 4, y: 6 }).unwrap();
    world.set_survivor(survivor).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_ranged().unwrap();
    let rack = Point { x: 5, y: 6 };
    for id in ["glock_19", "glockmag", "grenade", "9mm"] {
        world.place_single_by_id(rack, id).unwrap();
    }
    for position in [EAST, SOUTH, HIDDEN] {
        world
            .spawn_zombie(
                position,
                ZombieStats {
                    hp: if position == HIDDEN { 1234 } else { 1000 },
                    speed: 1,
                    vision_night: 1,
                    melee_dice: 1,
                    melee_dice_sides: 1,
                    attack_cost: 100,
                },
            )
            .unwrap();
    }
    let mut mission = encounter(34, false).mission;
    mission.world = world;
    Session::new(mission)
}

fn loaded() -> Session<'static> {
    let mut session = range();
    session.replay("d;1e:").unwrap();
    assert_eq!(session.mission.last.unwrap().0, Outcome::Reloaded);
    session
}

fn dark_range() -> Session<'static> {
    let mut mission = range().mission;
    mission
        .world
        .place_item(Point { x: 10, y: 4 }, Item::Bandage, 1)
        .unwrap();
    mission
        .world
        .enable_senses(crt_core::Calendar::new(0, 0, 30).unwrap())
        .unwrap();
    let mut game = Session::new(mission);
    game.replay("d;1e:").unwrap();
    game
}

/// The range has a bandage and a zombie on adjacent floor tiles. Reveal
/// both by light, then check that only the floor remains in the dark.
#[test]
fn darkness_hides_live_occupants_but_keeps_remembered_floor() {
    let mut game = dark_range();
    let supplies = Point { x: 10, y: 4 };
    // These squares lie near the top left of the range, so the viewport
    // stays at its map boundary in both the single and double cell layouts.
    for (toggle, item, monster) in [(false, ' ', ' '), (true, '!', 'Z'), (true, '.', '.')] {
        if toggle {
            game.mission.apply(crt_core::Action::ToggleLight);
        }
        for lang in [Language::Ko, Language::En] {
            for (cols, rows, stride) in [(MIN_COLS, MIN_ROWS, 1), (80, 24, 2)] {
                let screen = sized_frame(&game, lang, cols, rows);
                let glyph = |p: Point| {
                    screen
                        .lines()
                        .nth(3 + usize::from(p.y))
                        .unwrap()
                        .chars()
                        .nth(1 + stride * usize::from(p.x))
                        .unwrap_or(' ')
                };
                assert_eq!(glyph(supplies), item, "{screen}");
                assert_eq!(glyph(EAST), monster, "{screen}");
            }
        }
    }
}

/// An unlit firing lane still permits a manual target. Hidden creatures
/// and obstacles must neither be selected automatically nor identified.
#[test]
fn aiming_in_the_dark_keeps_targets_interceptors_and_obstacles_hidden() {
    let mut game = dark_range();
    game.replay("*]").unwrap();
    assert_eq!(game.aim.unwrap().target, game.mission.world.player());
    game.replay("dddddw").unwrap();
    assert_eq!(game.aim.unwrap().target, EAST);
    for keys in ["", "d", "sdd"] {
        game.replay(keys).unwrap();
        check_views(
            &game,
            &[
                ("보이지 않음", "Out of sight"),
                ("사선 미확인", "Line uncertain"),
            ],
        );
        for lang in [Language::Ko, Language::En] {
            let screen = frame(&game, lang);
            for label in [
                "HP 1000",
                lang.text("사선에 생물", "In the way"),
                lang.text("장애물 12,6", "Blocked 12,6"),
            ] {
                assert!(!screen.contains(label), "{screen}");
            }
        }
    }
    game.key('*').unwrap();
    game.mission.apply(crt_core::Action::ToggleLight);
    game.key('*').unwrap();
    assert_eq!(game.aim.unwrap().target, EAST);
    check_views(&game, &[("좀비", "Zombie"), ("HP 1000", "HP 1000")]);
}

fn check_views(game: &Session, labels: &[(&str, &str)]) {
    for lang in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (76, 21), (80, 24)] {
            let screen = sized_frame(game, lang, cols, rows);
            for &(ko, en) in labels {
                let label = lang.text(ko, en);
                assert!(screen.contains(label), "{label}: {screen}");
            }
            assert!(!screen.contains("HP 1234"), "{screen}");
        }
    }
}

/// The cursor is free and viewport-independent. Cycle targets both ways, move
/// onto a hidden enemy, pan to the map edge and cancel without spending a turn.
#[test]
fn cursor_cycles_only_visible_monsters_and_scrolls_to_the_edge() {
    let mut game = loaded();
    let before = frame(&game, Language::En);
    let actions = game.commands().to_owned();
    let elapsed = game.mission.world.elapsed_moves();
    game.key('*').unwrap();
    assert_eq!(game.mode, Mode::Aim);
    assert_eq!(game.aim.unwrap().target, EAST);
    check_views(
        &game,
        &[
            ("조준 · 일시 정지", "AIM · PAUSED"),
            ("X  (10,5)", "X  (10,5)"),
            ("장전 15/15", "Ammo 15/15"),
            ("사선 확보", "Clear line"),
            ("좀비", "Zombie"),
            ("HP 1000", "HP 1000"),
            ("반동", "Recoil"),
            ("분산", "Dispersion"),
            ("Q 종료", "Q quit"),
        ],
    );
    for (key, point) in [(']', SOUTH), (']', EAST), ('[', SOUTH), ('[', EAST)] {
        game.key(key).unwrap();
        assert_eq!(game.aim.unwrap().target, point);
    }
    game.key('d').unwrap();
    check_views(&game, &[("! 사선에 생물 10,5", "! In the way 10,5")]);
    game.replay("asdddddd").unwrap();
    assert_eq!(game.aim.unwrap().target, HIDDEN);
    check_views(
        &game,
        &[
            ("× 장애물 12,6", "× Blocked 12,6"),
            ("보이지 않음", "Out of sight"),
        ],
    );
    game.replay(&"d".repeat(29)).unwrap();
    assert!(game.key('d').is_err());
    check_views(
        &game,
        &[("X  (45,6)", "X  (45,6)"), ("사거리 안", "in range")],
    );
    for key in ['i', 'f', '?', ';', ',', '!', '5'] {
        assert!(game.key(key).is_err());
    }
    game.key('*').unwrap();
    assert_eq!(game.aim, None);
    assert_eq!(game.commands(), actions);
    assert_eq!(game.mission.world.elapsed_moves(), elapsed);
    assert_eq!(frame(&game, Language::En), before);
}

/// The time shown by the sight is the time paid by '+' and '.'. Check that
/// replaying only committed cursor destinations reproduces the same projectile.
#[test]
fn paid_aim_and_shot_replay_without_cursor_detours() {
    let mut mission = range().mission;
    mission.world.injure(BodyPart::LegL, 40).unwrap();
    let mut game = Session::new(mission);
    game.replay("d;1e:*]ad").unwrap();
    let world = &game.mission.world;
    let initial = world.shot_preview(SOUTH).unwrap();
    let aim = u64::from(world.elapsed_cost(initial.aim_cost));
    let recoil = world.recoil();
    assert!(aim > u64::from(initial.aim_cost));
    check_views(
        &game,
        &[(
            &format!("+ 조준 {}s", seconds(aim)),
            &format!("+ Aim {}s", seconds(aim)),
        )],
    );
    game.key('+').unwrap();
    assert_eq!(game.mission.last, Some((Outcome::Aimed, aim)));
    assert_eq!(game.mode, Mode::Aim);
    assert_eq!(game.aim.unwrap().target, SOUTH);
    let world = &game.mission.world;
    assert!(world.recoil() < recoil);
    assert_eq!(world.aim_target(), Some(SOUTH));
    let next = world.shot_preview(SOUTH).unwrap();
    assert!(next.dispersion < initial.dispersion);
    let shot = u64::from(world.elapsed_cost(next.move_cost));
    let settled = world.recoil();
    game.key(']').unwrap();
    check_views(&game, &[("반동 3000", "Recoil 3000")]);
    assert_eq!(game.mission.world.recoil(), settled);
    game.key('[').unwrap();
    check_views(
        &game,
        &[(&format!("반동 {settled}"), &format!("Recoil {settled}"))],
    );
    check_views(
        &game,
        &[(
            &format!(". 발사 {}s", seconds(shot)),
            &format!(". Fire {}s", seconds(shot)),
        )],
    );
    game.key('.').unwrap();
    assert_eq!(game.mission.last, Some((Outcome::Fired, shot)));
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.aim, None);
    assert_eq!(game.mission.world.wielded_ranged().unwrap().rounds, 14);
    let report = game.mission.world.ranged_report().unwrap();
    assert_eq!(report.target, SOUTH);
    check_views(
        &game,
        &[("목표 (5,12)", "Target (5,12)"), ("착탄", "Impact")],
    );
    let mut other = Session::new(game.initial.clone());
    other.replay(game.commands()).unwrap();
    assert_eq!(other.mode, Mode::Move);
    assert_eq!(other.commands(), game.commands());
    assert_eq!(other.mission.world.ranged_report(), Some(report));
    assert_eq!(frame(&other, Language::En), frame(&game, Language::En));
}

/// Reloading inside the sight closes it. The attached magazine then vanishes
/// from the carried list until unload restores the original physical id.
#[test]
fn reload_unload_and_failed_shots_preserve_the_correct_magazine() {
    let mut game = range();
    check_views(&game, &[("* 조준", "* aim"), (": 장전", ": load")]);
    game.replay("d;1e*").unwrap();
    let time = game.mission.world.elapsed_moves();
    check_views(&game, &[("탄창", "magazine"), (": 장전", ": Reload")]);
    game.key('.').unwrap();
    assert_eq!(game.mission.last, Some((Outcome::NoMagazine, 0)));
    assert_eq!(game.mission.world.elapsed_moves(), time);
    game.replay("*:").unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.aim, None);
    assert_eq!(game.mission.world.instance(2), None);
    game.key('i').unwrap();
    check_views(
        &game,
        &[("장전 15/15", "Ammo 15/15"), ("탄창 #2", "Mag #2")],
    );
    game.replay(";1").unwrap();
    check_views(
        &game,
        &[("장전 15/15", "Ammo 15/15"), ("- 탄약 빼기", "- unload")],
    );
    game.cancel();
    game.replay("*-").unwrap();
    assert_eq!(game.mission.last.unwrap().0, Outcome::Unloaded);
    assert_eq!(game.mission.world.instance(2).unwrap().position, None);
    let mut other = range();
    other.replay(game.commands()).unwrap();
    assert_eq!(frame(&other, Language::Ko), frame(&game, Language::Ko));
}

/// Select the real grenade from the bag. Cancellation keeps it, confirmation
/// arms it and the displayed fuse follows world time through the next wait.
#[test]
fn thrown_grenade_warns_until_the_blast_and_replays() {
    let mut game = loaded();
    game.replay(";3").unwrap();
    check_views(&game, &[("@ 투척", "@ throw"), ("신관 5s", "Fuse 5s")]);
    game.key('@').unwrap();
    assert_eq!(game.aim.unwrap().thrown, Some(3));
    assert!(game.key('+').is_err());
    check_views(
        &game,
        &[
            ("투척 · 일시 정지", "THROW · PAUSED"),
            ("신관 5s", "Fuse 5s"),
            ("반경 2", "Radius 2"),
            ("파편 사거리 7", "Fragment range 7"),
        ],
    );
    game.cancel();
    assert!(game.mission.world.can_throw(3));
    assert!(game.mission.world.active_explosives().is_empty());
    game.replay(";3@].").unwrap();
    assert_eq!(game.mission.last.unwrap().0, Outcome::Thrown);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.ranged_report().unwrap().target, SOUTH);
    assert!(!game.mission.world.can_throw(3));
    let blast = game.mission.world.active_explosives()[0].clone();
    for _ in 0..2 {
        let left = seconds(blast.detonate_at - game.mission.world.elapsed_moves());
        check_views(
            &game,
            &[
                (
                    &format!("^ 폭발까지 {left}s"),
                    &format!("^ Blast in {left}s"),
                ),
                ("반경 2", "Radius 2"),
                ("파편 7", "Fragments 7"),
            ],
        );
        game.key('5').unwrap();
    }
    for _ in 0..5 {
        if game.mission.world.active_explosives().is_empty() {
            break;
        }
        game.key('5').unwrap();
    }
    assert!(game.mission.world.active_explosives().is_empty());
    assert!(!frame(&game, Language::En).contains("Blast in"));
    check_views(&game, &[("폭발 (", "Detonation (")]);
    game.key('?').unwrap();
    check_views(&game, &[("폭발 피해", "Blast damage")]);
    game.key('?').unwrap();
    let mut other = range();
    other.replay(game.commands()).unwrap();
    assert_eq!(frame(&other, Language::En), frame(&game, Language::En));
}

/// Carry one of each bomb in a range of this rule wave and aim the throw. The
/// panel names what the bomb does, at both screen sizes and in both languages;
/// the warning of a lit bomb and its blast use the same names.
#[test]
fn flash_and_gas_bombs_are_named_in_the_throw_panel() {
    let data = crate::tests::catalog();
    let bombs = [
        (
            "flashbang",
            &[("눈멂·기절·청력 손상", "Blinds, stuns, deafens")][..],
            ("섬광", "Flash"),
        ),
        (
            "gasbomb_makeshift",
            &[("독가스 1-3", "Toxic gas 1-3")][..],
            ("독가스", "Toxic gas"),
        ),
        (
            "mininuke",
            &[("방사성 가스 3", "Nuclear gas 3"), ("폭압 20", "Blast 20")][..],
            ("방사성 가스", "Nuclear gas"),
        ),
    ];
    for (id, hints, (ko, en)) in bombs {
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": vec![".".repeat(46); 18], "fill_ter":"t_floor"
        }))
        .unwrap();
        let mut world = World::new(spec.build(data).unwrap(), Point { x: 4, y: 6 }).unwrap();
        world.enable_wave(crt_core::Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world.enable_ranged().unwrap();
        let bomb = world.place_single_by_id(Point { x: 5, y: 6 }, id).unwrap();
        assert!(matches!(
            world.apply(crt_core::Action::Pickup(bomb)),
            Outcome::PickedUp(_)
        ));
        let mut mission = encounter(34, false).mission;
        mission.world = world;
        let mut game = Session::new(mission);
        arm(&mut game, id);
        game.replay(&format!(";{bomb}@")).unwrap();
        check_views(&game, &[("투척 · 일시 정지", "THROW · PAUSED")]);
        check_views(&game, hints);
        // The mini nuke is too heavy for this survivor to throw.
        if id == "mininuke" {
            continue;
        }
        game.key('d').unwrap();
        game.key('.').unwrap();
        assert_eq!(game.mission.last.unwrap().0, Outcome::Thrown, "{id}");
        check_views(&game, &[(ko, en)]);
    }
}

/// A deadline reached during paid aim must close the cursor. Both replay and
/// restart then begin in movement mode, and older runs reject all new keys.
#[test]
fn final_aim_and_restart_clear_transient_target_state() {
    let mut old = prison();
    for key in ['*', ':', '-', '+', '@'] {
        assert!(old.key(key).is_err());
    }
    let mut game = loaded();
    game.mission.limit = game.mission.world.elapsed_moves() + 1;
    game.initial.limit = game.mission.limit;
    game.replay("*+").unwrap();
    assert_eq!(game.mission.phase, Phase::TimedOut);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.aim, None);
    let mut replay = Session::new(game.initial.clone());
    replay.replay(game.commands()).unwrap();
    assert_eq!(replay.mode, Mode::Move);
    assert_eq!(replay.aim, None);
    assert_eq!(frame(&replay, Language::Ko), frame(&game, Language::Ko));
    game.replay("r*dR").unwrap();
    assert!(game.commands().is_empty());
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.aim, None);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// A player may inspect a square without a weapon. Failed aiming is free and
/// cancels to a reproducible status, including after a subsequent movement.
#[test]
fn unarmed_sight_rejects_a_shot_without_changing_the_game_clock() {
    let mut game = range();
    game.replay("*+").unwrap();
    assert_eq!(game.mode, Mode::Aim);
    assert_eq!(game.mission.last, Some((Outcome::NoGun, 0)));
    check_views(
        &game,
        &[("원거리 무기를 먼저", "Wield a ranged weapon first.")],
    );
    game.replay("].").unwrap();
    assert_eq!(game.aim, None);
    assert_eq!(game.mission.last, Some((Outcome::NoGun, 0)));
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    let mut replay = range();
    replay.replay(game.commands()).unwrap();
    assert_eq!(frame(&replay, Language::En), frame(&game, Language::En));
    game.key('d').unwrap();
    let mut direct = range();
    direct.key('d').unwrap();
    assert_eq!(game.commands(), direct.commands());
    assert_eq!(frame(&direct, Language::Ko), frame(&game, Language::Ko));
}

/// Throw an ordinary, unequipped magazine through the filtered bag. The
/// replay must refer to the physical id and leave that same copy on the map.
#[test]
fn throwing_a_filtered_item_keeps_its_id_and_does_not_arm_it() {
    let mut game = range();
    game.replay("d;/glockmag.@").unwrap();
    assert_eq!(game.aim.unwrap().thrown, Some(2));
    assert_eq!(game.menu, Default::default());
    game.replay("[]ad.").unwrap();
    assert_eq!(game.mission.last.unwrap().0, Outcome::Thrown);
    let world = &game.mission.world;
    let shot = world.ranged_report().unwrap();
    assert_eq!(shot.thrown, Some(2));
    assert_eq!(world.instance(2).unwrap().position, Some(shot.impact));
    assert!(world.active_explosives().is_empty());
    assert!(game.commands().ends_with(";2@."));
    let mut other = range();
    other.replay(game.commands()).unwrap();
    assert_eq!(other.mission.world.ranged_report(), Some(shot));
    check_views(&game, &[("목표 (10,5)", "Target (10,5)"), ("#2", "#2")]);
    game.key('?').unwrap();
    check_views(
        &game,
        &[
            ("표적 크기", "Target size"),
            ("탄도 오차", "Shot error"),
            ("착탄", "Impact"),
        ],
    );
    assert!(!frame(&game, Language::En).contains("Dodge roll"));
}

/// The mass of a loaded pistol shortens its throw. Move beyond reach and
/// compare the maximum shown on screen with the engine's in-range preview.
#[test]
fn throwing_a_loaded_pistol_uses_the_magazine_and_cartridge_weight() {
    let mut game = range();
    game.replay("d;1e").unwrap();
    let empty = game.mission.world.throw_preview(1, EAST).unwrap().range;
    game.replay(":;1@").unwrap();
    let full = game.mission.world.throw_preview(1, EAST).unwrap().range;
    assert!(full < empty);
    game.replay(&"d".repeat(20)).unwrap();
    check_views(
        &game,
        &[(&format!("최대 거리 {full}"), &format!("Max range {full}"))],
    );
    game.key('*').unwrap();
    assert_eq!(game.mission.world.wielded_ranged().unwrap().rounds, 15);
}

/// Move the cursor back onto the player to check self-targeting. Invalid
/// confirmation cannot spend a round, and an aimed empty tile still replays.
#[test]
fn empty_firing_lane_allows_aiming_but_never_fires_at_the_player() {
    let mut game = loaded();
    game.replay("*aaaaas").unwrap();
    assert_eq!(game.aim.unwrap().target, game.mission.world.player());
    let before = game.mission.world.elapsed_moves();
    game.key('.').unwrap();
    assert_eq!(game.mission.last, Some((Outcome::OutOfRange, 0)));
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(game.mission.world.wielded_ranged().unwrap().rounds, 15);
    game.replay("*wwww").unwrap();
    let target = game.aim.unwrap().target;
    for _ in 0..70 {
        if game.mission.world.shot_preview(target).unwrap().aim_cost == 0 {
            break;
        }
        game.key('+').unwrap();
    }
    check_views(&game, &[("조준 완료", "Fully aimed")]);
    let steady = game.mission.world.elapsed_moves();
    game.key('+').unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), steady);
    check_views(&game, &[("더 정밀하게 조준", "Already at maximum aim.")]);
    game.key('.').unwrap();
    assert_eq!(game.mission.world.ranged_report().unwrap().target, target);
    let mut other = range();
    other.replay(game.commands()).unwrap();
    assert_eq!(frame(&other, Language::Ko), frame(&game, Language::Ko));
}

/// Drawing and running can both fail from exhaustion. On a fresh, winded
/// survivor, check that each key explains its own requirement without acting.
#[test]
fn exhausted_archer_gets_distinct_draw_and_running_messages() {
    let data = crate::tests::catalog();
    let mut mission = range_with_survivor(Survivor {
        stamina: 0,
        ..Survivor::new(data)
    })
    .mission;
    let world = &mut mission.world;
    let bow = world
        .give_starting_item(data.item_kind("shortbow").unwrap())
        .unwrap();
    world
        .give_starting_item(data.item_kind("arrow_wood").unwrap())
        .unwrap();
    world.wield_starting_item(bow).unwrap();
    let mut game = Session::new(mission);
    game.key('*').unwrap();
    let draw = [("활시위를 당길", "Too tired to draw")];
    check_views(&game, &draw);
    game.key('.').unwrap();
    assert_eq!(game.mission.last, Some((Outcome::TooTired, 0)));
    check_views(&game, &draw);
    game.key('!').unwrap();
    assert_eq!(game.mission.last, Some((Outcome::TooTired, 0)));
    check_views(&game, &[("10%를 넘어야", "Need over 10% stamina")]);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// Detaching a partly fired magazine preserves its contents. Emptying it
/// returns the rounds to the same loose pack and clears the loaded label.
#[test]
fn detached_magazine_and_loose_ammo_have_separate_remaining_counts() {
    let mut game = loaded();
    game.replay("*.-;2").unwrap();
    check_views(
        &game,
        &[
            ("잔탄 14", "Rounds left 14"),
            ("9mm 탄약 ×14", "9x19mm JHP ×14"),
            ("35발", "35 rd"),
        ],
    );
    game.cancel();
    game.replay("-;4").unwrap();
    check_views(&game, &[("49발", "49 rd")]);
    assert!(!frame(&game, Language::En).contains("9x19mm JHP ×14"));
    assert!(game.mission.world.magazine_load(2).is_none());
    assert_eq!(game.mission.world.loose_rounds(4), Some(49));
}

/// A bow draws from carried packs. Fire once without reloading in the real
/// valley and check that neither spare packs nor recovered arrows confuse the HUD.
#[test]
fn bow_kit_counts_only_carried_arrows_when_drawing_automatically() {
    let data = crate::tests::catalog();
    let mut mission = crate::mission::Start {
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ranged_kit: Some("shortbow"),
        ..Default::default()
    }
    .build(data, None)
    .unwrap();
    let arrows = data.item_kind("arrow_wood").unwrap();
    let spare = mission.world.give_starting_item(arrows).unwrap();
    let mut game = Session::new(mission);
    check_views(&game, &[("자동 20", "Auto 20"), ("* 조준", "* aim")]);
    game.replay("*dd").unwrap();
    check_views(
        &game,
        &[("자동 20", "Auto 20"), ("Enter 발사", "Enter fire")],
    );
    game.key('.').unwrap();
    assert_eq!(game.mission.last.unwrap().0, Outcome::Fired);
    check_views(&game, &[("자동 19", "Auto 19")]);
    game.replay(&format!(";{spare}.")).unwrap();
    check_views(&game, &[("자동 9", "Auto 9")]);
    game.key('i').unwrap();
    check_views(
        &game,
        &[
            ("자동 9", "Auto 9"),
            ("나무 화살", "wooden broadhead arrow"),
        ],
    );
    game.key('r').unwrap();
    check_views(&game, &[("자동 20", "Auto 20")]);
}

/// Fit and remove either of two real parts using the normal filtered list.
/// Both free actions must survive canonical replay with the magazine untouched.
#[test]
fn gun_mod_menu_preserves_zero_cost_commands_and_rounds() {
    let mut mission = range().mission;
    mission.world.prepare_gun_mods().unwrap();
    let rack = Point { x: 5, y: 6 };
    for id in ["red_dot_sight", "suppressor", "holo_sight"] {
        mission.world.place_single_by_id(rack, id).unwrap();
    }
    let mut game = Session::new(mission);
    game.replay("d;1e:;/red_dot.").unwrap();
    check_views(&game, &[("G 장착", "G install"), ("sights", "sights")]);
    assert!(Language::En
        .actions(&game)
        .1
        .contains(&('g', "Install mod")));
    let loaded = game.mission.world.wielded_ranged().unwrap();
    let time = game.mission.world.elapsed_moves();
    game.replay("g;6g;7").unwrap();
    check_views(&game, &[("가득 찼습니다", "Mount already occupied")]);
    game.replay("g;1").unwrap();
    check_views(&game, &[("G 부착물 분리", "G remove mod"), ("×2", "×2")]);
    game.key('g').unwrap();
    check_views(
        &game,
        &[
            ("총기 부착물", "GUN MODS"),
            ("G / Enter 분리", "G / Enter remove"),
        ],
    );
    assert!(Language::En.actions(&game).1.contains(&('g', "Remove mod")));
    assert!(game.key('e').is_err());
    game.replay("s.").unwrap();
    assert_eq!(game.mission.world.instance(6).unwrap().position, None);
    assert!(game.mission.world.instance(5).is_none());
    assert_eq!(game.mission.world.elapsed_moves(), time);
    assert_eq!(game.mission.world.wielded_ranged(), Some(loaded));
    assert!(
        game.commands().ends_with(";5g;6g;1g6g"),
        "{}",
        game.commands()
    );
    let mut copy = Session::new(game.initial.clone());
    copy.replay(game.commands()).unwrap();
    assert_eq!(
        copy.mission.world.gun_mods(1).collect::<Vec<_>>(),
        game.mission.world.gun_mods(1).collect::<Vec<_>>()
    );
    assert_eq!(frame(&copy, Language::Ko), frame(&game, Language::Ko));
}

/// Render both language variants and replay the real kit key. Free
/// permanent modifications still charge the selected cell exactly once.
#[test]
fn advanced_gun_mod_keys_show_odds_and_keep_the_selected_part() {
    let mut mission = range().mission;
    let w = &mut mission.world;
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    let mut profile = crt_core::character::CharacterProfile::valley(w.survivor().unwrap(), 15);
    for (skill, level) in [("pistol", 6), ("mechanics", 5), ("gun", 2)] {
        profile.skills.insert(skill.into(), level);
    }
    w.enable_training(&profile).unwrap();
    let add = |w: &mut World<'_>, name: &str| {
        w.give_starting_item(w.map().catalog().item_kind(name).unwrap())
            .unwrap()
    };
    let part = add(w, "tuned_mechanism");
    let cell = add(w, "medium_battery_cell");
    w.set_initial_charge(cell, 100).unwrap();
    add(w, "large_repairkit");
    let mut game = Session::new(mission);
    game.replay(&format!("d;1e;{part}")).unwrap();
    check_views(
        &game,
        &[("G 영구 67%", "G Permanent 67%"), ("실패 시 손상", "risk")],
    );
    assert!(Language::En
        .actions(&game)
        .1
        .contains(&('n', "Gunsmith kit 25")));
    let elapsed = game.mission.world.elapsed_moves();
    game.key('n').unwrap();
    assert!(matches!(
        game.mission.last,
        Some((Outcome::GunModInstalled(_), _))
    ));
    assert_eq!(game.mission.world.elapsed_moves(), elapsed);
    assert_eq!(game.mission.world.battery(cell).unwrap().charges, 75);
    assert_eq!(game.mission.world.gun_mods(1).next().unwrap().0, part);
    let mut resumed = Session::new(game.initial.clone());
    resumed.replay(game.commands()).unwrap();
    assert_eq!(resumed.mission.world.battery(cell).unwrap().charges, 75);
    assert_eq!(frame(&resumed, Language::En), frame(&game, Language::En));
    game.replay(&format!(";1g{part}g")).unwrap();
    assert_eq!(
        game.mission.last.unwrap().0,
        Outcome::GunModBlocked(crt_core::GunModError::Permanent)
    );
}

/// Switch the live aiming cursor to AUTO without losing its target or
/// spending time, then replay the canonical commands through the same UI.
#[test]
fn burst_fire_changes_mode_in_the_aiming_cursor() {
    let mut mission = range().mission;
    let w = &mut mission.world;
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    let kind = |id| crate::tests::catalog().item_kind(id).unwrap();
    let rifle = w.give_starting_item(kind("m4a1")).unwrap();
    w.wield_starting_item(rifle).unwrap();
    for item in ["stanag30", "223"] {
        w.give_starting_item(kind(item)).unwrap();
    }
    let mut game = Session::new(mission);
    game.replay(":*+").unwrap();
    let time = game.mission.world.elapsed_moves();
    let rounds = game.mission.world.wielded_ranged().unwrap().rounds;
    game.key('M').unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), time);
    assert_eq!(game.aim.unwrap().target, EAST);
    check_views(
        &game,
        &[
            ("M 사격 모드", "M mode"),
            ("AUTO ×4", "AUTO ×4"),
            (". 발사 ×4", ". Fire ×4"),
        ],
    );
    game.key('.').unwrap();
    assert_eq!(
        game.mission.world.wielded_ranged().unwrap().rounds,
        rounds - 4
    );
    check_views(&game, &[("연사 4/4", "Burst 4/4")]);
    let mut copy = Session::new(game.initial.clone());
    copy.replay(game.commands()).unwrap();
    assert_eq!(
        copy.mission.world.ranged_report(),
        game.mission.world.ranged_report()
    );
    assert_eq!(
        copy.mission.world.wielded_ranged(),
        game.mission.world.wielded_ranged()
    );
}

/// Fire a real black-powder load from the cursor. Verify that the stopped
/// burst and the manual cycle cost remain visible in both languages.
#[test]
fn gun_reliability_shows_the_spent_casing_and_next_cycle() {
    let mut mission = range().mission;
    let w = &mut mission.world;
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w.prepare_gun_reliability().unwrap();
    w.seed_combat(42);
    let kind = |id| crate::tests::catalog().item_kind(id).unwrap();
    let id = w.give_starting_item(kind("m4a1")).unwrap();
    w.wield_starting_item(id).unwrap();
    for item in ["stanag30", "bp_223"] {
        w.give_starting_item(kind(item)).unwrap();
    }
    let mut game = Session::new(mission);
    game.replay(":*m.").unwrap();
    let event = game.mission.world.gun_event().unwrap();
    assert_eq!(event.failure, Some(crt_core::GunFailure::SpentChamber));
    assert_eq!(event.fired, 1);
    check_views(
        &game,
        &[("연사 1/4", "Burst 1/4"), ("탄피가 걸려", "Burst stopped")],
    );
    game.key('*').unwrap();
    check_views(
        &game,
        &[
            ("탄피 +50", "Cycle +50"),
            (". 발사 ×4 1.25s", ". Fire ×4 1.25s"),
        ],
    );
}

/// Inspect the same consumable before and after mounting it. Fire through
/// the normal cursor and check the destruction notice at every screen size.
#[test]
fn gun_wear_shows_part_damage_and_destruction_in_both_languages() {
    let mut mission = range().mission;
    let w = &mut mission.world;
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w.prepare_gun_reliability().unwrap();
    w.enable_repair_outcomes(7).unwrap();
    w.prepare_gun_maintenance().unwrap();
    w.prepare_gun_wear().unwrap();
    w.seed_combat(42);
    let kind = |id| crate::tests::catalog().item_kind(id).unwrap();
    let gun = w.give_starting_item(kind("m4a1")).unwrap();
    w.wield_starting_item(gun).unwrap();
    for item in ["stanag30", "223"] {
        w.give_starting_item(kind(item)).unwrap();
    }
    let part = w.give_starting_item(kind("bottle_suppressor")).unwrap();
    let mut game = Session::new(mission);
    game.replay(&format!(":;{part}")).unwrap();
    check_views(&game, &[("손상 0/4000", "wear 0/4000")]);
    game.key('g').unwrap();
    let mut inspect = Session::new(game.initial.clone());
    inspect.replay(game.commands()).unwrap();
    inspect.replay(&format!(";{gun}g")).unwrap();
    check_views(&inspect, &[("손상 0/4000", "wear 0/4000")]);
    game.replay("*.").unwrap();
    assert!(
        game.mission
            .world
            .gun_event()
            .unwrap()
            .attachment
            .unwrap()
            .destroyed
    );
    check_views(&game, &[("부착물이 파괴", "Attachment destroyed")]);
}

/// A shot at a zombie behind a window: aiming names the cover square and the
/// shot says that it broke, in both languages at the smallest and the usual
/// screen. An older game shows the window as an obstacle, as before.
#[test]
fn cover_is_marked_and_the_broken_window_is_named() {
    for wave in [Some(crt_core::Wave::CURRENT), None] {
        let data = crate::tests::catalog();
        let mut rows = vec![".".repeat(46); 18];
        rows[6].replace_range(6..7, "w");
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": rows, "fill_ter":"t_floor", "terrain":{"w":"t_window"}
        }))
        .unwrap();
        let mut world = World::new(spec.build(data).unwrap(), Point { x: 4, y: 6 }).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        if let Some(wave) = wave {
            world.enable_wave(wave).unwrap();
        }
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world.enable_ranged().unwrap();
        world
            .enable_settlement(crt_core::Calendar::default())
            .unwrap();
        for id in ["glock_19", "glockmag", "9mm"] {
            world.place_single_by_id(Point { x: 5, y: 6 }, id).unwrap();
        }
        let mut mission = encounter(34, false).mission;
        mission.world = world;
        let mut game = Session::new(mission);
        game.replay("d;1e:").unwrap();
        game.replay("*ddd").unwrap();
        let target = Point { x: 8, y: 6 };
        assert_eq!(game.aim.unwrap().target, target);
        let mark = if wave.is_some() {
            ("엄폐물 6,6", "Cover 6,6")
        } else {
            ("× 장애물 6,6", "× Blocked 6,6")
        };
        check_views(&game, &[mark]);
        game.key('*').unwrap();
        // A steady aim, so that the round goes through the window.
        for _ in 0..20 {
            game.mission.apply(crt_core::Action::Aim(target));
        }
        game.mission.apply(crt_core::Action::Shoot(target));
        assert_eq!(game.mission.last.unwrap().0, Outcome::Fired);
        for lang in [Language::Ko, Language::En] {
            for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                let screen = sized_frame(&game, lang, cols, rows);
                let text = lang.text("탄에 부서졌습니다: 창문", "The shot breaks the window.");
                assert_eq!(screen.contains(text), wave.is_some(), "{screen}");
            }
        }
    }
}

/// The range with a resident and, when asked, a car turned to the south-east,
/// in the rules of a release or of the newest wave.
fn people(release: Option<&str>, hour: u8, car: bool) -> Session<'static> {
    let data = crate::tests::catalog();
    let home = Point {
        x: 4,
        y: if car { 12 } else { 6 },
    };
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": vec![".".repeat(46); 18], "fill_ter":"t_floor"
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), home).unwrap();
    let wave = release.map_or(Some(crt_core::Wave::CURRENT), crt_core::Wave::of_release);
    world.enable_wave(wave.unwrap()).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_ranged().unwrap();
    let day = crt_core::Calendar::new(15, hour, 30).unwrap();
    // Only the night game has sight limits; by day everything is in view.
    if hour == 0 {
        world.enable_senses(day).unwrap();
    }
    let cars = data.vehicle_catalog().unwrap();
    world.enable_vehicles(cars, day).unwrap();
    world
        .enable_community(data.community_catalog().unwrap())
        .unwrap();
    let rack = Point {
        x: home.x + 1,
        y: home.y,
    };
    for id in ["glock_19", "glockmag", "9mm"] {
        world.place_single_by_id(rack, id).unwrap();
    }
    if car {
        let at = Point { x: 10, y: 9 };
        world
            .spawn_vehicle("car", at, crt_core::Direction::SouthEast, 0)
            .unwrap();
    } else {
        world
            .spawn_npc("survivor_camper", Point { x: 7, y: 6 })
            .unwrap();
    }
    let mut mission = encounter(34, false).mission;
    mission.world = world;
    let mut game = Session::new(mission);
    game.replay("d;1e:*").unwrap();
    assert_eq!(game.mode, Mode::Aim);
    game
}

fn aim_at(game: &mut Session, x: u16, y: u16) {
    game.aim = Some(crate::controls::AimCursor {
        target: Point { x, y },
        thrown: None,
        reach: false,
        offset: None,
    });
}

/// The sight names a resident on the way, and on the aimed square shows their
/// name and health. A game of an earlier release says neither on the way.
#[test]
fn the_sight_names_a_resident_on_the_way_and_on_the_target() {
    let mut game = people(None, 12, false);
    aim_at(&mut game, 10, 6);
    check_views(&game, &[("! 사선에 주민 7,6", "! Resident 7,6")]);
    aim_at(&mut game, 7, 6);
    let npc = game.mission.world.npc(1).unwrap();
    let (name, health) = (format!("! {}", npc.name), format!("HP {}", npc.hp));
    check_views(&game, &[(&name, &name), (&health, &health)]);

    let mut old = people(Some("0.209.0"), 12, false);
    aim_at(&mut old, 10, 6);
    check_views(&old, &[("사선 확보", "Clear line")]);
}

/// A corner that closes the line is named, and both walls get a cross, in the
/// terminal and in the picture client. Nothing is marked behind them. When a
/// wall is out of sight the row only says that the line is uncertain.
#[test]
fn the_sight_marks_the_walls_of_a_closed_corner() {
    let walls = [Point { x: 7, y: 8 }, Point { x: 8, y: 9 }];
    let behind = Point { x: 8, y: 8 };
    for (hour, seen) in [(12, true), (0, false)] {
        let mut game = people(None, hour, true);
        aim_at(&mut game, behind.x, behind.y);
        let world = &game.mission.world;
        let sight = Sight::new(world, game.aim.unwrap());
        for wall in walls {
            let cross = sight.marker(wall, false).map(|mark| mark.1);
            assert_eq!(cross == Some('×'), seen, "{wall:?}");
        }
        let crosses: Vec<_> = crate::view::sight::Seen::new(&game)
            .marks()
            .into_iter()
            .filter(|mark| mark.glyph == Some('×'))
            .map(|mark| mark.at)
            .collect();
        assert_eq!(crosses, if seen { walls.to_vec() } else { vec![] });
        if seen {
            check_views(&game, &[("× 차량 모서리 8,8", "× Car corner 8,8")]);
        } else {
            check_views(&game, &[("사선 미확인", "Line uncertain")]);
            assert!(!frame(&game, Language::En).contains("Car corner"));
        }
    }
}
