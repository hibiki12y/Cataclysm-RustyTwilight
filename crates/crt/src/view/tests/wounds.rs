//! Use real BN bandage rules and the same controls as both terminal and replay.

use super::*;
use crate::mission::{InjuryStart, Start, Wound};
use crt_core::InjuryKind;

fn injured(wound: Option<Wound>, supplied: bool) -> Session<'static> {
    let mut game = prison()
        .mission
        .with_injuries(Some(InjuryStart { wound }))
        .unwrap();
    if supplied {
        // Stepping onto the prisoner's square after combat collects the pack.
        game.world
            .place_item(Point { x: 20, y: 12 }, Item::Bandage, 3)
            .unwrap();
    }
    Session::new(game)
}

fn cut(part: BodyPart) -> Wound {
    Wound {
        part,
        kind: InjuryKind::Cut,
        damage: 18,
    }
}

/// A wound may slow the survivor before any time passes. The treatment screen
/// lists real HP pools, movement time and bandage effects even with an empty bag.
#[test]
fn treatment_screen_explains_injury_costs_and_cancels_without_acting() {
    let mut session = injured(Some(cut(BodyPart::LegL)), false);
    for lang in [Language::Ko, Language::En] {
        let tr = |ko, en| lang.text(ko, en);
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let view = |s: &Session| sized_frame(s, lang, cols, rows);
            let map = view(&session);
            for label in [
                tr("통증", "Pain"),
                tr("출혈", "Bleed"),
                tr("F 치료", "F treat"),
            ] {
                assert!(map.contains(label), "{label}: {map}");
            }
            session.replay("i").unwrap();
            assert!(view(&session).contains(tr("F  부위별 치료", "F  Treat wounds")));
            session.key('F').unwrap();
            assert_eq!(session.mode, Mode::Treat);
            let (current, list) = lang.actions(&session);
            assert!(current);
            assert_eq!(list.first(), Some(&('1', tr("몸통", "Torso"))));
            assert!(list.iter().map(|(key, _)| *key).eq('1'..='6'));
            let panel = view(&session);
            for label in [
                tr("부위별 치료", "TREAT WOUNDS"),
                tr("일시 정지", "PAUSED"),
                tr("급소 100%", "Vitals 100%"),
                tr("경과 0.00s", "Elapsed 0.00s"),
                tr("머리·눈", "Head/eye"),
                tr("왼다리", "L leg"),
                ">5",
                "66/84",
                tr("출혈", "Bleed"),
                tr("골절", "Fracture"),
                tr("교상", "Bite"),
                tr("감염", "Infect"),
                tr("지혈 90%", "Stop bleed 90%"),
                tr("즉시 회복 +0 HP", "Immediate +0 HP"),
                tr("붕대가 없습니다.", "No bandages left."),
                tr("F / Esc 취소", "F / Esc cancel"),
                tr("P 저장", "P save"),
                tr("R 재시작", "R restart"),
                tr("Q 종료", "Q quit"),
            ] {
                assert!(panel.contains(label), "{label}: {panel}");
            }
            if cols >= 80 {
                assert!(panel.contains(tr("출혈 남은 시간", "Bleed left")));
            }
            let world = &session.mission.world;
            let walk = world.elapsed_cost(world.movement_cost(MOVES_PER_TURN, false, false));
            assert!(walk > MOVES_PER_TURN);
            assert!(panel.contains(&format!(
                "{} {}s",
                tr("평지 걷기", "Walk"),
                seconds(u64::from(walk))
            )));
            for invalid in ['0', '7', '.', 'w', 'e', 'i', ';', ','] {
                assert!(session.key(invalid).is_err());
                assert_eq!(session.mode, Mode::Treat);
            }
            session.key('f').unwrap();
            assert_eq!(session.mode, Mode::Move);
            assert_eq!(view(&session), map);
            assert!(session.commands().is_empty());
            assert_eq!(session.mission.world.elapsed_moves(), 0);
        }
    }
    session.replay("f5").unwrap();
    assert_eq!(session.mission.last, Some((Outcome::NoBandage, 0)));
    assert_eq!(session.commands(), "f5");
    session.replay("fr").unwrap();
    assert!(session.commands().is_empty());
    assert_eq!(session.mode, Mode::Move);
}

/// Each numbered key must spend one charge on exactly the requested part.
/// Eyes use the head pool. Replaying the logged command must give the same state.
#[test]
fn treatment_keys_select_exactly_one_wound_and_replay_its_cost() {
    use BodyPart::*;
    for (key, part) in [
        ('1', Torso),
        ('2', Head),
        ('2', Eyes),
        ('3', ArmL),
        ('4', ArmR),
        ('5', LegL),
        ('6', LegR),
    ] {
        let mut session = injured(Some(cut(part)), true);
        session.replay("ssssif").unwrap();
        assert_eq!(session.mode, Mode::Treat);
        let world = &session.mission.world;
        assert_eq!(world.count(Item::Bandage), 3);
        let cost = u64::from(world.treatment_cost().unwrap());
        session.key(key).unwrap();
        assert_eq!(session.mission.last, Some((Outcome::Bandaged, cost)));
        assert_eq!(session.mode, Mode::Move);
        assert_eq!(session.commands(), format!("ssssf{key}"));
        let world = &session.mission.world;
        assert_eq!(world.last_treated(), Some(part.main()));
        assert_eq!(world.count(Item::Bandage), 2);
        assert_eq!(world.healed(), 0);
        for (body, state) in world.injuries().unwrap().parts() {
            assert_eq!(state.bandaged, body == part.main(), "{body:?}, {part:?}");
        }
        let mut replay = Session::new(session.initial.clone());
        replay.replay(session.commands()).unwrap();
        assert_eq!(
            crate::report(&session.mission),
            crate::report(&replay.mission)
        );
        for lang in [Language::Ko, Language::En] {
            let msg = frame(&session, lang);
            assert!(
                msg.contains(lang.text("붕대 사용", "Bandaged"))
                    && msg.contains(lang.body_part(part.main())),
                "{msg}"
            );
            assert!(msg.contains(&seconds(cost)));
        }
    }
}

/// Selecting an unwounded part must not consume a bandage. The game must
/// still accept treatment of a different part in the very next command.
#[test]
fn treating_a_healthy_part_keeps_the_charge_and_time() {
    let mut session = injured(Some(cut(BodyPart::ArmL)), true);
    session.replay("ssss").unwrap();
    let time = session.mission.world.elapsed_moves();
    session.replay("f4").unwrap();
    assert_eq!(session.mission.last, Some((Outcome::FullHealth, 0)));
    assert_eq!(session.mission.world.elapsed_moves(), time);
    assert_eq!(session.mission.world.count(Item::Bandage), 3);
    assert!(frame(&session, Language::En).contains("This part needs no treatment."));
    session.replay("f3f").unwrap();
    assert_eq!(session.commands(), "ssssf3");
    for lang in [Language::Ko, Language::En] {
        let panel = frame(&session, lang);
        let left = panel
            .lines()
            .find(|line| line.contains(lang.body_part(BodyPart::ArmL)))
            .unwrap();
        assert!(left.ends_with('✓'), "{panel}");
    }
}

/// The treatment prompt must not mask death, consume a command after death,
/// or carry the selected mode across a restart.
#[test]
fn a_finished_encounter_cannot_open_treatment() {
    let mut session = injured(None, false);
    session.replay(&".".repeat(300)).unwrap();
    assert_eq!(session.mission.phase, Phase::Dead);
    let history = session.commands().to_owned();
    session.key('f').unwrap();
    assert_eq!(session.mode, Mode::Move);
    assert_eq!(session.commands(), history);
    for lang in [Language::Ko, Language::En] {
        let screen = frame(&session, lang);
        assert!(
            screen.contains(lang.text("급소 0%", "Vitals 0%")),
            "{screen}"
        );
        assert!(screen.contains(lang.text("사망했습니다", "You died")));
        assert!(!screen.contains(lang.text("F 치료", "F treat")));
        assert!(screen.contains(lang.text("I 소지품", "I inventory")));
    }
    session.replay("rf").unwrap();
    assert_eq!(session.mode, Mode::Treat);
    assert!(session.commands().is_empty());
}

/// A broken leg blocks running even at full stamina. After dressing this
/// injury, the panel must still show the fracture and its reduced healing rate.
#[test]
fn fracture_disables_running_and_reduces_wrap_healing() {
    let mut session = injured(Some("leg_r:bash:100".parse().unwrap()), true);
    session.replay("!").unwrap();
    assert_eq!(session.mission.last, Some((Outcome::TooTired, 0)));
    for lang in [Language::Ko, Language::En] {
        let screen = frame(&session, lang);
        assert!(screen.contains(lang.text("골절 1", "Break 1")), "{screen}");
        assert!(screen.contains(lang.text("다리 부상", "leg injury")));
    }
    session.replay("ssssf6f").unwrap();
    assert_eq!(session.mission.world.last_treated(), Some(BodyPart::LegR));
    for lang in [Language::Ko, Language::En] {
        let screen = frame(&session, lang);
        assert!(
            screen.contains(lang.text("달리기 불가", "Run N/A")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("+1.00 HP/일", "+1.00 HP/day")),
            "{screen}"
        );
        let leg = screen
            .lines()
            .find(|line| line.contains(lang.body_part(BodyPart::LegR)))
            .unwrap();
        assert_eq!(leg.matches('✓').count(), 2, "{leg}");
        assert!(leg.contains("0/84"));
    }
}

/// Spending the last seconds of a relay mission on a bite still consumes
/// the bandage. Keep both the action and the timeout visible after the panel closes.
#[test]
fn treatment_on_the_last_turn_keeps_the_result_and_elapsed_time() {
    let data = crate::tests::catalog();
    let game = Start {
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        injury_start: Some(InjuryStart {
            wound: Some("arm_l:bite:8".parse().unwrap()),
        }),
        ..Start::default()
    }
    .build(data, None)
    .unwrap();
    let mut session = Session::new(game);
    session.replay("s").unwrap();
    let world = &session.mission.world;
    let cost = u64::from(world.treatment_cost().unwrap());
    session.mission.limit = world.elapsed_moves() + u64::from(MOVES_PER_TURN);
    for lang in [Language::Ko, Language::En] {
        let screen = frame(&session, lang);
        assert!(screen.contains(lang.text("교상 1", "Bite 1")), "{screen}");
    }
    session.replay("if").unwrap();
    for lang in [Language::Ko, Language::En] {
        let panel = frame(&session, lang);
        assert!(panel.contains(lang.text("남은 시간 1.00s", "Time left 1.00s")));
        assert!(panel.contains(">3"));
    }
    session.replay("3").unwrap();
    assert_eq!(session.mission.phase, Phase::TimedOut);
    assert_eq!(session.mission.last, Some((Outcome::Bandaged, cost)));
    assert_eq!(session.mission.world.count(Item::Bandage), 2);
    assert_eq!(session.mode, Mode::Move);
    assert_eq!(session.commands(), "sf3");
    for lang in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(&session, lang, cols, rows);
            for label in [
                lang.text("시간 초과", "Time expired"),
                lang.text("붕대 사용  왼팔", "Bandaged  L arm"),
                lang.text("소요 시간", "Elapsed"),
                lang.text("P 저장", "P save"),
                lang.text("R 재시작", "R restart"),
                lang.text("Q 종료", "Q quit"),
                &seconds(cost),
                &seconds(session.mission.world.elapsed_moves()),
            ] {
                assert!(screen.contains(label), "{label}: {screen}");
            }
            assert!(!screen.contains(lang.text("F 치료", "F treat")));
        }
    }
}

/// Checks: `TREAT WOUNDS` displays a prominent danger warning when a visible hostile
/// monster is within two tiles of the survivor, and omits it when no hostile is near.
/// Why: guards against `B-10` multi-turn bandaging silently soaking hits with no warning.
/// How: open `Mode::Treat` in a calm campaign shelter start (no nearby hostile) and in
/// `prison()` (zombie adjacent at `(20, 12)`), checking both Korean and English frames.
#[test]
fn treatment_panel_warns_when_hostile_is_nearby() {
    let (data, maps) = populated_catalog();
    let mut calm = Session::new(
        Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    calm.key('f').unwrap();
    for lang in [Language::Ko, Language::En] {
        let screen = sized_frame(&calm, lang, 80, 24);
        assert!(
            !screen.contains(lang.text("적 근접", "hostile nearby")),
            "{screen}"
        );
    }
    let mut threatened = injured(Some(cut(BodyPart::LegL)), true);
    let bandage_kind = threatened
        .mission
        .world
        .map()
        .catalog()
        .item_kind("bandages")
        .unwrap();
    threatened
        .mission
        .world
        .give_starting_item(bandage_kind)
        .unwrap();
    threatened.key('f').unwrap();
    for lang in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(&threatened, lang, cols, rows);
            assert!(
                screen.lines().count() <= usize::from(rows),
                "{cols}x{rows} overflow ({} lines):\n{screen}",
                screen.lines().count()
            );
            for line in screen.lines() {
                assert!(
                    line.width() <= usize::from(cols),
                    "{cols}x{rows} width {}:\n{line}",
                    line.width()
                );
            }
            assert!(
                screen.contains(lang.text("적 근접", "hostile nearby")),
                "{cols}x{rows}:\n{screen}"
            );
        }
    }
}

/// Checks: `f` (`TREAT WOUNDS`) recognizes carried `bandages_makeshift`,
/// displays its charge count and healing stats, applies it to a wounded limb,
/// and consumes only one charge (`LP-BUG-05`).
/// Why: crafted makeshift bandages were previously invisible in `f`.
/// How: give an injured `Wave::CURRENT` survivor only `bandages_makeshift`,
/// verify Korean and English frames show `× 3` and `75%`, treat `LegL` (`5`),
/// confirm remaining charges drop to `2`, and verify snapshot round-trip.
#[test]
fn makeshift_bandage_works_in_treatment_menu_and_consumes_one_charge() {
    let (data, maps) = populated_catalog();
    let mut game = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    game.world
        .injure_with(BodyPart::LegL, 18, InjuryKind::Cut)
        .unwrap();
    let makeshift = game
        .world
        .map()
        .catalog()
        .item_kind("bandages_makeshift")
        .unwrap();
    let id = game.world.give_starting_item(makeshift).unwrap();
    assert_eq!(game.world.pack_charges(id), Some(3));
    let mut session = Session::new(game);
    session.key('f').unwrap();
    for lang in [Language::Ko, Language::En] {
        let screen = sized_frame(&session, lang, 80, 24);
        assert!(
            screen.contains(lang.text("붕대 × 3", "Bandages × 3")),
            "{screen}"
        );
        assert!(screen.contains("75%"), "{screen}");
    }
    session.key('5').unwrap();
    assert!(
        session
            .mission
            .world
            .injuries()
            .unwrap()
            .part(BodyPart::LegL)
            .bandaged
    );
    assert_eq!(session.mission.world.pack_charges(id), Some(2));
    assert_eq!(session.mission.world.bandage_count(), 2);
}

/// Checks: plain crafting rags are never counted or used as bandages in `f`,
/// and closed-wave `0.209.0` campaigns keep selecting only `Item::Bandage`.
/// Why: guards against `rag` (`bandage_power == 0, bleed == 0.5`) hijacking
/// wound treatment and against breaking released `0.209.0` saves/replays.
/// How: test a `Wave::CURRENT` survivor carrying only `rag`, and a `0.209.0`
/// world carrying only `bandages_makeshift`.
#[test]
fn plain_rag_ignored_and_closed_wave_keeps_legacy_bandage_rule() {
    let (data, maps) = populated_catalog();
    let mut game = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    game.world
        .injure_with(BodyPart::LegL, 18, InjuryKind::Cut)
        .unwrap();
    let rag = game.world.map().catalog().item_kind("rag").unwrap();
    game.world.give_starting_item(rag).unwrap();
    assert_eq!(game.world.bandage_count(), 0);
    let mut session = Session::new(game);
    session.key('f').unwrap();
    for lang in [Language::Ko, Language::En] {
        let screen = sized_frame(&session, lang, 80, 24);
        assert!(
            screen.contains(lang.text("붕대 × 0", "Bandages × 0")),
            "{screen}"
        );
    }
    session.key('5').unwrap();
    assert_eq!(session.mission.last, Some((Outcome::NoBandage, 0)));

    let spec: crt_core::MapSpec =
        serde_json::from_value(serde_json::json!({"rows":[".."],"fill_ter":"t_floor"})).unwrap();
    let mut old = crt_core::World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    old.enable_wave(crt_core::Wave::of_release("0.209.0").unwrap())
        .unwrap();
    old.set_survivor(Survivor::new(data)).unwrap();
    old.enable_injuries().unwrap();
    old.enable_combat().unwrap();
    old.injure_with(BodyPart::LegL, 18, InjuryKind::Cut)
        .unwrap();
    let makeshift = data.item_kind("bandages_makeshift").unwrap();
    old.give_starting_item(makeshift).unwrap();
    assert_eq!(old.bandage_count(), 0);
    assert_eq!(
        old.apply(crt_core::Action::Treat(BodyPart::LegL)),
        Outcome::NoBandage
    );
}
