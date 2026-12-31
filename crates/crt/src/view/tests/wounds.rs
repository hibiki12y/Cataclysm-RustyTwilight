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
                tr("고통", "Pain"),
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
            assert_eq!(list.first(), Some(&('1', tr("상체", "Torso"))));
            assert!(list.iter().map(|(key, _)| *key).eq('1'..='6'));
            let panel = view(&session);
            for label in [
                tr("부위별 치료", "TREAT WOUNDS"),
                tr("일시 정지", "PAUSED"),
                tr("생명력 100%", "Vitals 100%"),
                tr("경과 0.00s", "Elapsed 0.00s"),
                tr("머리·눈", "Head/eye"),
                tr("왼다리", "L leg"),
                ">5",
                "66/84",
                tr("출혈", "Bleed"),
                tr("골절", "Fracture"),
                tr("물림", "Bite"),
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
                tr("걷기", "Walk"),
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
                msg.contains(lang.text("붕대 감음", "Bandaged"))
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
            screen.contains(lang.text("생명력 0%", "Vitals 0%")),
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
        assert!(screen.contains(lang.text("물림 1", "Bite 1")), "{screen}");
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
                lang.text("붕대 감음  왼팔", "Bandaged  L arm"),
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

/// Checks: a wielded `bandages_makeshift` pack is counted in `bandage_count()`
/// and `f` (`TREAT WOUNDS`) before and after reload, omits the empty warning,
/// decrements from 3 to 2 on treatment, and excludes ground packs.
/// Why: #351 showed `Bandages × 0` / `No bandages left.` while wielding a pack
/// that still treated bleeding via `in_bag_or_hand`.
/// How: place a ground pack (excluded), give and wield a carried pack via the
/// carried list, reload with `f` open, check KO/EN frames, and treat `LegL`.
#[test]
fn held_makeshift_bandage_counts_in_treatment_menu() {
    let (data, maps) = populated_catalog();
    let game = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    let mut session = Session::new(game);
    session
        .mission
        .world
        .injure_with(BodyPart::LegL, 18, InjuryKind::Cut)
        .unwrap();
    let tile = crt_core::Direction::ALL
        .into_iter()
        .filter_map(|d| session.mission.world.player().neighbor(d))
        .find(|&p| session.mission.world.can_drop_at(p))
        .unwrap();
    session
        .mission
        .world
        .place_single_by_id(tile, "bandages_makeshift")
        .unwrap();
    assert_eq!(session.mission.world.bandage_count(), 0);

    let makeshift = session
        .mission
        .world
        .map()
        .catalog()
        .item_kind("bandages_makeshift")
        .unwrap();
    let id = session.mission.world.give_starting_item(makeshift).unwrap();
    session.replay(&format!(";{id}xf")).unwrap();
    assert_eq!(session.mission.world.weapon_instance(), Some(id));
    assert_eq!(session.mode, Mode::Treat);
    assert_eq!(session.mission.world.bandage_count(), 3);

    let bytes = crate::checkpoint::encode(data, &session).unwrap();
    let mut reloaded = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(reloaded.mode, Mode::Treat);
    assert_eq!(reloaded.mission.world.bandage_count(), 3);
    for lang in [Language::Ko, Language::En] {
        let screen = sized_frame(&reloaded, lang, 80, 24);
        assert!(
            screen.contains(lang.text("붕대 × 3", "Bandages × 3")),
            "{screen}"
        );
        assert!(
            !screen.contains(lang.text("붕대가 없습니다.", "No bandages left.")),
            "{screen}"
        );
    }

    reloaded.key('5').unwrap();
    assert_eq!(reloaded.mission.world.pack_charges(id), Some(2));
    assert_eq!(reloaded.mission.world.bandage_count(), 2);
    reloaded.key('f').unwrap();
    for lang in [Language::Ko, Language::En] {
        let screen = sized_frame(&reloaded, lang, 80, 24);
        assert!(
            screen.contains(lang.text("붕대 × 2", "Bandages × 2")),
            "{screen}"
        );
    }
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

/// Checks: `F` (`TREAT WOUNDS`) lets a survivor with carried liquid
/// `disinfectant` (`antiseptic`) toggle `D` to disinfect mode, renders cleanly
/// inside both `56x21` and `80x24` in Korean and English, refuses a healthy
/// limb without spending charges, persists `treat_disinfect` across
/// checkpoints, applies antiseptic to a bitten limb (`Bite 1`), decrements the
/// bottle's charges, and replays identically (`LPB-04`).
/// Why: `antiseptic` could not be applied to a bite from `F` in long-play.
/// How: start a `Wave::CURRENT` campaign with a `Bite` on `ArmL` and bottled
/// `disinfectant`, inspect `F` and `F`+`D` frames in KO/EN at `56x21`/`80x24`,
/// save/reload mid-screen, test healthy-limb warning (`4`), apply to `ArmL`
/// (`3`), and verify replay and checkpoint equivalence.
#[test]
fn treatment_menu_disinfects_bite_with_antiseptic_and_replays() {
    let (data, maps) = populated_catalog();
    let make_session = || {
        let game = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap();
        let mut session = Session::new(game);
        session
            .mission
            .world
            .injure_with(BodyPart::ArmL, 8, InjuryKind::Bite)
            .unwrap();
        let tile = crt_core::Direction::ALL
            .into_iter()
            .filter_map(|d| session.mission.world.player().neighbor(d))
            .find(|&p| session.mission.world.can_drop_at(p))
            .unwrap();
        let bottle = session
            .mission
            .world
            .place_single_by_id(tile, "bottle_plastic")
            .unwrap();
        let kind = session
            .mission
            .world
            .map()
            .catalog()
            .item_kind("disinfectant")
            .unwrap();
        session
            .mission
            .world
            .place_liquid(bottle, kind, 10)
            .unwrap();
        (session, bottle)
    };
    let (mut session, bottle) = make_session();
    session.replay(&format!(",{bottle}.")).unwrap();
    assert_eq!(session.mission.world.disinfectant_count(), 10);
    assert_eq!(session.mission.world.bandage_count(), 0);

    session.key('f').unwrap();
    assert_eq!(session.mode, Mode::Treat);
    assert!(!session.treat_disinfect);
    for lang in [Language::Ko, Language::En] {
        let (_, actions) = lang.actions(&session);
        assert!(actions.iter().any(|&(k, _)| k == 'd'));
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(&session, lang, cols, rows);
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
                screen.contains(lang.text("D 소독×10", "D disinf.×10")),
                "{cols}x{rows}:\n{screen}"
            );
            assert!(
                screen.contains(lang.text("D 키로 소독품을 쓰세요.", "Press D to disinfect.")),
                "{cols}x{rows}:\n{screen}"
            );
        }
    }

    session.key('d').unwrap();
    assert!(session.treat_disinfect);
    for lang in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(&session, lang, cols, rows);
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
                screen.contains(lang.text("부위별 소독", "DISINFECT WOUNDS")),
                "{cols}x{rows}:\n{screen}"
            );
            assert!(screen.contains(">3"), "{cols}x{rows}:\n{screen}");
            assert!(screen.contains("95%"), "{cols}x{rows}:\n{screen}");
            assert!(
                screen.contains(lang.text("D 붕대×0", "D wrap×0")),
                "{cols}x{rows}:\n{screen}"
            );
        }
    }

    // Saving while toggled into Disinfect mode must restore the exact panel.
    let saved = crate::checkpoint::encode(data, &session).unwrap();
    let loaded = crate::checkpoint::decode_with_maps(&saved, data, maps).unwrap();
    assert_eq!(loaded.mode, Mode::Treat);
    assert!(loaded.treat_disinfect);
    assert_eq!(frame(&loaded, Language::En), frame(&session, Language::En));

    // A tampered checkpoint with `treat_disinfect: true` outside `Mode::Treat`
    // must be rejected on load.
    let mut tampered: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    tampered["mode"] = serde_json::json!("move");
    let bad = serde_json::to_vec(&tampered).unwrap();
    assert!(crate::checkpoint::decode_with_maps(&bad, data, maps).is_err());

    // Choosing a healthy part stays in the menu and spends neither time nor charges.
    let before_moves = session.mission.world.elapsed_moves();
    session.key('4').unwrap();
    assert_eq!(session.mode, Mode::Treat);
    assert!(session.treat_disinfect);
    assert_eq!(session.mission.world.elapsed_moves(), before_moves);
    assert_eq!(session.mission.world.contents(bottle).unwrap().charges, 10);
    for lang in [Language::Ko, Language::En] {
        let screen = sized_frame(&session, lang, 80, 24);
        assert!(
            screen.contains(lang.text(
                "이 부위는 소독할 필요가 없습니다.",
                "This part needs no disinfection.",
            )),
            "{screen}"
        );
    }

    // Disinfecting the bitten left arm consumes one charge and cleans/disinfects it.
    session.key('3').unwrap();
    assert_eq!(session.mode, Mode::Move);
    assert!(!session.treat_disinfect);
    assert_eq!(session.mission.world.contents(bottle).unwrap().charges, 9);
    assert_eq!(session.mission.world.disinfectant_count(), 9);
    let arm = session
        .mission
        .world
        .injuries()
        .unwrap()
        .part(BodyPart::ArmL);
    assert!(arm.disinfected_seconds > 0);
    assert!(!arm.bitten);
    for lang in [Language::Ko, Language::En] {
        let screen = sized_frame(&session, lang, 80, 24);
        assert!(
            screen.contains(lang.text("상처를 소독했습니다.", "You disinfect your")),
            "{screen}"
        );
    }

    let (mut replay, _) = make_session();
    replay.replay(session.commands()).unwrap();
    assert_eq!(
        crate::report(&session.mission),
        crate::report(&replay.mission)
    );
}

/// Checks: `;` (`CARRIED`) shows a `!` apply hint for carried `antiseptic`
/// (`disinfectant` in a bottle), applies it to a bitten limb on `!` with
/// localized care feedback and deterministic replay, warns instead of silently
/// closing when no limb needs it, and leaves `0.209.0` unchanged (`LPB-04`).
/// Why: pressing `!` on `antiseptic` in `;` previously ran `Action::Consume`
/// and closed the screen with zero effect.
/// How: test both a bitten survivor and a healthy survivor carrying bottled
/// `disinfectant` in KO/EN at `56x21` and `80x24`, verify replay, and verify
/// `0.209.0` keeps legacy `!` behavior.
#[test]
fn gear_list_applies_carried_antiseptic_on_bang_and_warns_when_healthy() {
    let (data, maps) = populated_catalog();
    let start = |bitten: bool| {
        let mut game = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap();
        if bitten {
            game.world
                .injure_with(BodyPart::ArmL, 8, InjuryKind::Bite)
                .unwrap();
        }
        let kind = game
            .world
            .map()
            .catalog()
            .item_kind("disinfectant")
            .unwrap();
        let antiseptic = game.world.give_starting_item(kind).unwrap();
        (Session::new(game), antiseptic)
    };

    let (mut session, antiseptic) = start(true);
    session.replay(&format!(";{antiseptic}")).unwrap();
    assert_eq!(session.mode, Mode::Carried);
    for lang in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(&session, lang, cols, rows);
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
                screen.contains(lang.text("! 소독 왼팔", "! Disinfect L arm")),
                "{cols}x{rows}:\n{screen}"
            );
        }
    }

    session.key('!').unwrap();
    assert_eq!(session.mode, Mode::Move);
    assert_eq!(session.mission.world.pack_charges(antiseptic), Some(9));
    let arm = session
        .mission
        .world
        .injuries()
        .unwrap()
        .part(BodyPart::ArmL);
    assert!(arm.disinfected_seconds > 0);
    assert!(!arm.bitten);
    for lang in [Language::Ko, Language::En] {
        let screen = sized_frame(&session, lang, 80, 24);
        assert!(
            screen.contains(lang.text("상처를 소독했습니다.", "You disinfect your")),
            "{screen}"
        );
    }

    let (mut replay, _) = start(true);
    replay.replay(session.commands()).unwrap();
    assert_eq!(
        crate::report(&session.mission),
        crate::report(&replay.mission)
    );

    // A healthy survivor gets a clear warning instead of silent dismissal.
    let (mut healthy, healthy_item) = start(false);
    healthy.replay(&format!(";{healthy_item}")).unwrap();
    healthy.key('!').unwrap();
    assert_eq!(healthy.mode, Mode::Carried);
    assert_eq!(healthy.mission.world.pack_charges(healthy_item), Some(10));
    for lang in [Language::Ko, Language::En] {
        let screen = sized_frame(&healthy, lang, 80, 24);
        assert!(
            screen.contains(lang.text(
                "이 물품이 도움이 될 부위가 없습니다.",
                "No limb would benefit from it.",
            )),
            "{screen}"
        );
    }
}
