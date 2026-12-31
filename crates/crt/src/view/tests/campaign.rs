//! Exercise the campaign through ordinary keys and rendered terminal frames.

mod ablaze;
mod arson;
mod bionic_powers;
mod blast;
mod builtin_guns;
mod character;
mod community;
mod crafting;
mod deploy;
mod diet;
mod flames;
mod healing;
mod holster_question;
mod homestead;
mod item_information;
mod item_names;
mod levels;
mod masks;
mod mobility;
mod native_animals;
mod native_city;
mod native_construction;
mod native_followups;
mod native_grid_cables;
mod native_horde;
mod native_packs;
mod native_pickup;
mod native_residents;
mod native_tracker;
mod native_travel;
mod needs;
mod open_vessel;
mod powers;
mod relics;
mod senses;
mod special_builds;
mod tactics;
mod tangle;
mod vehicle_names;
mod vehicles;
mod wait;
mod weather;
mod whistle;

use super::*;
use crate::checkpoint::imported_by;
use crate::mission::{CampaignRules, Start};

fn campaign(kit: Option<&str>) -> Session<'static> {
    started(kit, Default::default())
}

/// The same campaign for a script that walks past monsters and then reads
/// exact values. A new rule of a fight does not reach it.
fn pinned_campaign(kit: Option<&str>) -> Session<'static> {
    started(kit, crate::mission::CampaignRules::pinned())
}

fn started(kit: Option<&str>, campaign_rules: crate::mission::CampaignRules) -> Session<'static> {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        campaign_rules,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ranged_kit: kit,
        ..Default::default()
    };
    Session::new(start.build(data, Some(maps)).unwrap())
}

/// Match the CLI startup path so the checkpoint can reconstruct its BN input.
fn imported_campaign(save: crt_core::BnSave, start: Start<'_>) -> Session<'static> {
    let (data, maps) = populated_catalog();
    let rules = start.campaign_rules;
    let mut source = serde_json::to_value(save).unwrap();
    // The BN files carry details that these older clients left out.
    let mut unread: Vec<&str> = Vec::new();
    if rules < CampaignRules::NativeRobotControls {
        unread.extend(["pet_duration", "paid_duration", "paid_bot", "robot_ammo"]);
    }
    if rules < CampaignRules::NativeCompanions {
        unread.extend(["dairy", "sheared", "mount_anger"]);
    }
    let actors = source.pointer_mut("/nearby/actors/states");
    for actor in actors.and_then(|v| v.as_array_mut()).into_iter().flatten() {
        let row = actor.as_object_mut().unwrap();
        row.retain(|key, _| !unread.contains(&key.as_str()));
    }
    let save = imported_by(serde_json::from_value(source).unwrap(), rules);
    let mut mission = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..start
    }
    .prepare(data, Some(maps))
    .unwrap();
    let setup = crate::compat::Options::default()
        .setup(data, None, Some(save))
        .unwrap();
    crate::compat::activate(&mut mission, data, setup, &[]).unwrap();
    mission.activate_start().unwrap();
    Session::new(mission)
}

fn screens(session: &Session, check: impl Fn(Language, &str)) {
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(session, language, cols, rows);
            assert!(
                screen.contains(language.text("Q 종료", "Q quit")),
                "{screen}"
            );
            assert!(
                !screen.contains(language.text("남은 시간", "Time left")),
                "{screen}"
            );
            assert!(!screen.contains("18446744"), "{screen}");
            check(language, &screen);
        }
    }
}

fn shows(game: &Session, labels: &[(&str, &str)]) {
    screens(game, |lang, screen| {
        for (ko, en) in labels {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
    });
}

/// The wave number is a stored rule and not a message. Play the same keys in
/// a new campaign and in one of v0.206, reload both, and compare every frame.
#[test]
fn a_wave_looks_like_the_release_before_it() {
    let (data, maps) = populated_catalog();
    let open = |rules| {
        let start = Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        Session::new(start.build(data, Some(maps)).unwrap())
    };
    let mut new = open(CampaignRules::Wave(
        crt_core::Wave::of_release("0.207.0").unwrap(),
    ));
    let mut old = open(CampaignRules::DeathBlasts);
    for keys in ["", ",14!", "~2", "@", "@"] {
        for session in [&mut new, &mut old] {
            session.replay(keys).unwrap();
            let bytes = crate::checkpoint::encode(data, session).unwrap();
            *session = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        }
        assert!(new.mission.world.in_wave(0));
        assert_eq!(old.mission.world.wave(), None);
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                assert_eq!(
                    sized_frame(&new, language, cols, rows),
                    sized_frame(&old, language, cols, rows),
                    "{keys}"
                );
            }
        }
    }
}

/// Distinguish tile coordinates from neighboring region addresses. The
/// four cardinal entrances and controls must fit without spending a turn.
#[test]
fn paused_map_pairs_each_direction_with_its_gate_and_destination() {
    let mut game = campaign(None);
    let initial = frame(&game, Language::En);
    screens(&game, |lang, screen| {
        assert!(screen.contains(lang.text("황혼 계곡  (0,0)", "Dusk Valley  (0,0)")));
        assert!(screen.contains(lang.text("M 지도 G 출구", "M map G exit")));
        assert!(!screen.contains(lang.text("중계", "relay")));
    });
    game.key('m').unwrap();
    screens(&game, |lang, screen| {
        for (ko, en) in [
            ("캠페인 지도", "CAMPAIGN MAP"),
            ("방문 지역 1", "Visited 1"),
            ("일시 정지", "PAUSED"),
            ("출구 좌표", "Exit tile"),
            ("지역 좌표", "Address"),
            ("현재 위치 (101,77)", "Local tile (101,77)"),
        ] {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
        for (direction, label, destination) in [
            (Direction::North, "W ↑", "(0,-1)"),
            (Direction::East, "D →", "(1,0)"),
            (Direction::South, "S ↓", "(0,1)"),
            (Direction::West, "A ←", "(-1,0)"),
        ] {
            let p = game.mission.region_exit(direction).unwrap();
            let row = screen.lines().find(|line| line.contains(label)).unwrap();
            assert!(row.contains(&format!("({},{})", p.x, p.y)), "{row}");
            assert!(row.contains(lang.text("도시", "City")), "{row}");
            assert!(row.ends_with(&format!("{destination} +")), "{row}");
        }
    });
    assert!(game.key('d').is_err());
    game.key('m').unwrap();
    assert_eq!(frame(&game, Language::En), initial);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// Cycle the route with G. Each local marker must agree with the selected
/// exit on the paused map, including without colors, then clear completely.
#[test]
fn cycling_exits_updates_both_maps_and_does_not_move_the_survivor() {
    let mut game = campaign(None);
    let initial = frame(&game, Language::Ko);
    for (ko, en, key) in [
        ("→ 동쪽 출구", "→ East exit", "D →"),
        ("↓ 남쪽 출구", "↓ South exit", "S ↓"),
        ("← 서쪽 출구", "← West exit", "A ←"),
        ("↑ 북쪽 출구", "↑ North exit", "W ↑"),
    ] {
        game.key('g').unwrap();
        screens(&game, |lang, screen| {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
            assert!(
                screen.contains(lang.text("> 자동 이동", "> auto-walk")),
                "{screen}"
            );
            assert!(screen.contains('•'), "{screen}");
        });
        game.key('m').unwrap();
        screens(&game, |_, screen| {
            assert!(screen.contains(&format!("* {key}")), "{screen}");
            assert_eq!(screen.matches("[+]").count(), 1, "{screen}");
        });
        game.key('m').unwrap();
    }
    game.key('g').unwrap();
    assert_eq!(frame(&game, Language::Ko), initial);
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// Keep the return key visible when the selected exit points ahead. A
/// round trip marks both regions as visited and a restart clears the chart.
#[test]
fn arrival_gate_and_selected_direction_survive_a_round_trip() {
    let mut game = pinned_campaign(None);
    let initial = frame(&game, Language::En);
    // A guard interrupts the initial walk. Equip the bat and jacket, then
    // resume after each contact until the east gate is reachable.
    game.replay("aeddvag>>>>>>>>").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("[D] → 도시", "[D] → City")),
            "{screen}"
        );
    });
    game.key('d').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("도시  (1,0)", "City  (1,0)")),
            "{screen}"
        );
        let title_name = lang.named(
            game.mission.world.map().catalog(),
            crt_core::Named::OvermapTerrain,
            game.mission.region_name(),
        );
        assert!(screen.contains(title_name), "{screen}");
        assert!(
            screen.contains(lang.text("[A] ← 황혼 계곡", "[A] ← Dusk Valley")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("→ 동쪽 출구", "→ East exit")),
            "{screen}"
        );
    });
    game.key('m').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("방문 지역 2", "Visited 2")),
            "{screen}"
        );
        assert!(screen.contains("(0,0) ●"), "{screen}");
        assert!(screen.contains("* D →"), "{screen}");
        assert!(screen.contains(lang.text("도로", "Road")), "{screen}");
    });
    game.replay("mam").unwrap();
    screens(&game, |_, screen| {
        assert!(screen.contains("[●]"), "{screen}");
        assert!(screen.contains("(1,0) ●"), "{screen}");
    });
    game.key('r').unwrap();
    assert_eq!(frame(&game, Language::En), initial);
}

/// Travel directly from the city to a road without passing through the
/// valley. The local map name, address and trail connections all change.
#[test]
fn a_third_region_keeps_previous_visits_and_marks_trails() {
    let mut game = pinned_campaign(None);
    game.replay("aeddvag>>>>>>>>d>d").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("도로  (2,0)", "Road  (2,0)")),
            "{screen}"
        );
        assert!(screen.contains("road"), "{screen}");
        assert!(
            screen.contains(lang.text("[A] ← 도시", "[A] ← City")),
            "{screen}"
        );
    });
    game.key('m').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("방문 지역 3", "Visited 3")),
            "{screen}"
        );
        assert!(screen.contains(lang.text("샛길", "Trail")), "{screen}");
        assert!(screen.contains("(1,0) ●"), "{screen}");
    });
}

/// Campaigns have no relay deadline. Open each panel from a real ranged
/// loadout and verify the elapsed clock remains paused throughout.
#[test]
fn campaign_inventory_treatment_and_aim_have_no_deadline() {
    let mut game = campaign(Some("glock_19"));
    game.key('5').unwrap();
    let elapsed = game.mission.world.elapsed_moves();
    for keys in ["i", "if", "f*"] {
        game.replay(keys).unwrap();
        screens(&game, |lang, screen| {
            let exact = game.mission.world.shows_exact_time();
            if exact {
                assert!(screen.contains(lang.text("경과", "Elapsed")), "{screen}");
                assert!(screen.contains(&seconds(elapsed)), "{screen}");
            } else {
                assert!(!screen.contains(lang.text("경과", "Elapsed")), "{screen}");
            }
        });
        assert_eq!(game.mission.world.elapsed_moves(), elapsed);
    }
}

/// Open the wait menu from the starting shelter. The default date, light,
/// moon and all eight choices must fit without advancing the game clock.
#[test]
fn clock_and_wait_previews_fit_while_the_shelter_is_paused() {
    let mut game = campaign(None);
    let exact = game.mission.world.shows_exact_time();
    screens(&game, |lang, screen| {
        // 56 cols falls back to season+day when year+time would exceed header room.
        let wanted = if exact {
            lang.text("봄 16일 08:00:00 ~ 시간", "Spring 16 08:00:00 ~ Wait")
        } else {
            lang.text("봄 16일 아침 ~ 시간", "Spring 16 Morning ~ Wait")
        };
        assert!(screen.contains(wanted), "{screen}");
        let wide = View {
            language: lang,
            color: false,
        }
        .frame(&game, 80, 24);
        let wide_wanted = if exact {
            lang.text(
                "1년차 봄 16일 08:00:00 ~ 시간",
                "Year 1 Spring 16 08:00:00 ~ Wait",
            )
        } else {
            lang.text(
                "1년차 봄 16일 아침 ~ 시간",
                "Year 1 Spring 16 Morning ~ Wait",
            )
        };
        assert!(wide.contains(wide_wanted), "{wide}");
    });
    let initial = frame(&game, Language::En);
    game.key('~').unwrap();
    screens(&game, |lang, screen| {
        let exact = game.mission.world.shows_exact_time();
        for (ko, en) in [
            ("시간과 대기", "TIME & WAIT"),
            ("일시 정지", "PAUSED"),
            ("1년차   봄 16일", "Year 1   Spring 16"),
            ("보름달", "Full moon"),
            ("주변 광량 112.50", "Ambient light 112.50"),
            ("태양광 112.50", "Sunlight 112.50"),
            ("~ / Esc 취소", "~ / Esc back"),
        ] {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
        if exact {
            assert!(screen.contains(lang.text("일출 05:30", "Sunrise 05:30")));
            assert!(screen.contains(lang.text("일몰 20:00", "Sunset 20:00")));
        } else {
            assert!(!screen.contains("05:30"), "{screen}");
            assert!(!screen.contains("20:00"), "{screen}");
        }
        let exact = game.mission.world.shows_exact_time();
        for (key, time, ko_approx, en_approx) in [
            ('1', "08:01:00", "아침", "Morning"),
            ('2', "08:05:00", "아침", "Morning"),
            ('3', "09:00:00", "아침", "Morning"),
            ('4', "05:28:00", "새벽", "Dawn"),
            ('5', "20:00:00", "해질녘", "Dusk"),
            ('6', "00:00:00", "밤", "Night"),
            ('7', "08:00:00", "아침", "Morning"),
            ('8', "16:00:00", "오후", "Afternoon"),
        ] {
            let row = screen
                .lines()
                .find(|line| line.starts_with(&format!("  {key}   ")))
                .unwrap();
            let expected = if exact {
                time
            } else {
                lang.text(ko_approx, en_approx)
            };
            assert!(row.contains(expected), "{row}");
            assert_eq!(
                row.contains(lang.text("+1일", "+1d")),
                matches!(key, '4' | '6' | '7'),
                "{row}"
            );
        }
    });
    game.key('~').unwrap();
    assert_eq!(frame(&game, Language::En), initial);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
}

/// A completed wait must immediately refresh both clocks. Reopening the
/// panel prices the next sunset relative to the new local time.
#[test]
fn a_one_minute_wait_updates_the_hud_and_next_sunset() {
    let mut game = campaign(None);
    game.replay("~1").unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), 6_000);
    let exact = game.mission.world.shows_exact_time();
    screens(&game, |lang, screen| {
        let wanted = if exact {
            lang.text("08:01:00 ~ 시간", "08:01:00 ~ Wait")
        } else {
            lang.text("아침 ~ 시간", "Morning ~ Wait")
        };
        assert!(screen.contains(wanted), "{screen}");
    });
    game.key('~').unwrap();
    screens(&game, |lang, screen| {
        let sunset = screen
            .lines()
            .find(|line| line.contains(lang.text("다음 일몰", "Next sunset")))
            .unwrap();
        if exact {
            assert!(
                sunset.contains("11:59:00") && sunset.contains(lang.text("해질녘", "Dusk")),
                "{sunset}"
            );
        } else {
            assert!(
                !sunset.contains("11:59:00")
                    && sunset.contains(lang.text("시각 미정", "Approx."))
                    && sunset.contains(lang.text("해질녘", "Dusk")),
                "{sunset}"
            );
        }
    });
    game.key('r').unwrap();
    let expected = if game.mission.world.shows_exact_time() {
        "08:00:00 ~ Wait"
    } else {
        "Morning ~ Wait"
    };
    assert!(frame(&game, Language::En).contains(expected));
}

/// Without exact time permission, `clock_title` replaces `HH:MM:SS` with the
/// approximate time-of-day label in both Korean and English.
#[test]
fn clock_title_hides_exact_time_when_not_exact() {
    let game = campaign(None);
    let now = game.mission.clock().unwrap();
    let en = View {
        language: Language::En,
        color: false,
    };
    let ko = View {
        language: Language::Ko,
        color: false,
    };
    let approx_en = en.clock_title(now, false, true, "Seed 42", 80);
    let exact_en = en.clock_title(now, true, true, "Seed 42", 80);
    assert!(!approx_en.contains("08:00:00"), "{approx_en}");
    assert!(approx_en.contains("Morning"), "{approx_en}");
    assert!(exact_en.contains("08:00:00"), "{exact_en}");
    let approx_ko = ko.clock_title(now, false, true, "시드 42", 80);
    assert!(!approx_ko.contains("08:00:00"), "{approx_ko}");
    assert!(approx_ko.contains("아침"), "{approx_ko}");
}

/// `Snapshot::new` omits exact `hud.clock` (emitting `approx_clock` instead)
/// when the survivor lacks a watch under `UI_CLOCK_ALARM`, and restores
/// `hud.clock` (omitting `approx_clock`) once a watch is carried.
#[test]
fn snapshot_hud_clock_follows_shows_exact_time() {
    let mut game = campaign(None);
    let status = crate::client::status::Status::default();
    let no_watch = crate::view::snapshot::Snapshot::new(&game, status.clone(), Language::En);
    assert!(!game.mission.world.shows_exact_time());
    assert!(no_watch.hud.clock.is_none());
    let approx = no_watch.hud.approx_clock.expect("approx clock");
    assert_eq!(approx.year, 1);
    assert_eq!(approx.season, crt_core::Season::Spring);
    assert_eq!(approx.label, "Morning");

    let (data, _) = populated_catalog();
    let watch = data.item_kind("wristwatch").unwrap();
    game.mission.world.give_starting_item(watch).unwrap();
    assert!(game.mission.world.shows_exact_time());
    let with_watch = crate::view::snapshot::Snapshot::new(&game, status, Language::En);
    let clock = with_watch.hud.clock.expect("exact clock");
    assert_eq!(clock.year, 1);
    assert_eq!(clock.season, crt_core::Season::Spring);
    assert!(with_watch.hud.approx_clock.is_none());
}

/// A diagonal step lasts 1.41 seconds. The display rounds down local
/// time but must deduct the entire partial turn from a wait to midnight.
#[test]
fn a_partial_turn_is_included_in_the_midnight_preview() {
    let mut game = campaign(None);
    game.replay("y~").unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), 141);
    let exact = game.mission.world.shows_exact_time();
    screens(&game, |lang, screen| {
        let expected = if exact {
            "08:00:01"
        } else {
            lang.text("아침", "Morning")
        };
        assert!(screen.contains(expected), "{screen}");
        let row = screen
            .lines()
            .find(|line| line.contains(lang.text("다음 자정", "Midnight")))
            .unwrap();
        if exact {
            assert!(
                row.contains("15:59:58.59") && row.contains(lang.text("밤", "Night")),
                "{row}"
            );
        } else {
            assert!(
                !row.contains("15:59:58")
                    && row.contains(lang.text("시각 미정", "Approx."))
                    && row.contains(lang.text("밤", "Night")),
                "{row}"
            );
        }
    });
}

/// An armed grenade keeps its warning in the paused panel. A minute-long
/// wait stops at the blast and immediately returns to the local map.
#[test]
fn wait_screen_does_not_hide_an_armed_grenade() {
    let mut game = campaign(Some("glock_19"));
    arm(&mut game, "grenade");
    game.replay(";/grenade.@ddddd.~").unwrap();
    let detonation = game.mission.world.active_explosives()[0].detonate_at;
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("^ 폭발까지", "^ Blast in")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("일시 정지", "PAUSED")),
            "{screen}"
        );
    });
    game.key('1').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves(), detonation);
    assert!(game.mission.world.active_explosives().is_empty());
    // When the blast collapses a wall or destroys an item in sight, that line
    // takes the single status row while the message log still records the blast.
    let collapsed = game.mission.world.last_collapse().is_some();
    let toll = game.mission.world.blast_toll().is_some();
    screens(&game, |lang, screen| {
        let log: Vec<_> = game
            .history
            .rows()
            .map(|(_, entry)| entry.message.text(lang))
            .collect();
        let blast = lang.text("폭발", "Detonation");
        assert!(
            log.iter().any(|line| line.contains(blast)),
            "missing detonation in log: {log:?}"
        );
        if toll {
            assert!(
                screen.contains(lang.text("폭발로 부서진 물품:", "Detonation destroyed:")),
                "{screen}"
            );
        } else if collapsed {
            assert!(
                screen.contains(lang.text("건물 일부가 무너져 내립니다!", "Something collapses!")),
                "{screen}"
            );
        } else {
            assert!(screen.contains(blast), "{screen}");
        }
    });
}

/// A real Glock shot should bring more zombies than a quiet hour at the
/// shelter. Only the nearby rumor and visible arrivals may reach either UI.
#[test]
fn wandering_hordes_follow_a_real_shot_and_resume_the_paused_map() {
    let (data, maps) = populated_catalog();
    let make = || {
        Session::new(
            Start {
                campaign: true,
                campaign_rules: CampaignRules::pinned(),
                wandering_hordes: true,
                seed: Some(42),
                survivor: Some(Survivor::new(data)),
                ranged_kit: Some("glock_19"),
                ..Default::default()
            }
            .build(data, Some(maps))
            .unwrap(),
        )
    };
    let mut quiet = make();
    let mut loud = make();
    let count = |game: &Session| {
        game.mission
            .world
            .monsters()
            .iter()
            .filter(|m| game.mission.world.from_horde(m))
            .count()
    };
    let initial = crate::report(&loud.mission);
    assert_eq!(initial["hordes"], serde_json::json!([]));
    assert_eq!(count(&loud), 0);
    quiet.replay("~3").unwrap();
    assert_eq!(count(&quiet), 0);
    // West: a resident stands on the next square east, and aiming at them
    // would turn them hostile and cut the wait short.
    loud.replay(":*4.~3").unwrap();
    assert_eq!(count(&loud), 4);
    let report = crate::report(&loud.mission);
    assert_eq!(
        report["hordes"],
        serde_json::json!([{"region":[0,1],"source":"rumor","large":null}])
    );
    let live = &loud.mission.world;
    assert_eq!(
        report["monsters"].as_array().unwrap().len(),
        live.monsters()
            .iter()
            .filter(|m| !live.from_horde(m) || live.can_see(m.position))
            .count()
    );
    let elapsed = live.elapsed_moves();
    loud.key('m').unwrap();
    screens(&loud, |lang, screen| {
        for (ko, en) in [
            ("z 무리", "z horde"),
            ("Z 큰 무리", "Z large horde"),
            ("? 이웃 소문", "? rumor"),
            ("일시 정지", "PAUSED"),
        ] {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
        assert!(
            screen
                .lines()
                .any(|line| line.contains(" ? ") && !line.contains("Z ")),
            "{screen}"
        );
    });
    assert_eq!(loud.mission.world.elapsed_moves(), elapsed);
    let bytes = crate::checkpoint::encode(data, &loud).unwrap();
    let mut next = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(crate::checkpoint::encode(data, &next).unwrap(), bytes);
    assert_eq!(crate::report(&next.mission), report);
    loud.replay("m~2").unwrap();
    next.replay("m~2").unwrap();
    assert_eq!(crate::report(&loud.mission), crate::report(&next.mission));
    next.key('r').unwrap();
    assert_eq!(crate::report(&next.mission), initial);
}

/// What: a world with more items than the old cap goes into a checkpoint and
/// comes back. Why: the checkpoint keeps the whole import. How: 20,000
/// hammers, BN's limit of 4,000 on each of five squares, saved and reopened.
#[test]
fn a_large_imported_world_reopens_from_its_checkpoint() {
    use std::fs;
    let (data, maps) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-large-{}", std::process::id()));
    let segment = dir.join("maps/-1.-1.0");
    fs::create_dir_all(&segment).unwrap();
    let character = serde_json::json!({"turn":0,"player":{
        "id":1,"name":"Kai","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,
        "per_max":8,"stamina":8000}});
    let hammers = vec![serde_json::json!({"typeid":"hammer"}); 4000];
    let rows = (0..5).flat_map(|x| [x.into(), 0.into(), serde_json::json!(hammers)]);
    let map = serde_json::json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_pavement",144]],"items":rows.collect::<Vec<serde_json::Value>>()}]);
    fs::write(dir.join("test.sav"), format!("# version 30\n{character}")).unwrap();
    fs::write(segment.join("-1.-1.0.map"), map.to_string()).unwrap();
    let save = crt_core::BnSave::load_world(&dir.join("test.sav"), data);
    fs::remove_dir_all(&dir).unwrap();
    let session = imported_campaign(save.unwrap(), Start::default());
    let hammers = |s: &Session| {
        let world = &s.mission.world;
        let hammer = data.item_kind("hammer");
        let kinds = world.instances().filter(|it| Some(it.kind) == hammer);
        kinds.count()
    };
    assert_eq!(hammers(&session), 20_000);
    let bytes = crate::checkpoint::encode(data, &session).unwrap();
    let next = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(hammers(&next), 20_000);
    assert_eq!(crate::checkpoint::encode(data, &next).unwrap(), bytes);
}

/// Checks: remembered wall tiles keep horizontal box-drawing connectors (`─`) between
/// out-of-FOV walls (and between visible and remembered walls), while solid rock (`#`)
/// never gets a horizontal connector, and underground maps keep the sidebar anchored
/// at the right edge without outdoor weather badges.
/// Why: guards against `B-05` dashed FoW walls, `BUG-18` `#─#` rock connectors, and
/// `B-12` Z-1 sidebar shift / underground `# Drizzle`.
/// How: build a campaign with a wooden wall row and rock row, turn senses on, move out
/// of sight, verify rendered wall connectors; then render a 24x24 `Z-1` floor with
/// rain active and verify right-aligned sidebar and hidden outdoor weather badge.
#[test]
fn remembered_walls_keep_connectors_and_underground_keeps_layout() {
    let mut game = campaign(None);
    let view = View {
        language: Language::En,
        color: false,
    };
    // Step south into the shelter doorway so the north shelter wall stays remembered.
    game.replay("sssss").unwrap();
    let frame_out = view.frame(&game, 100, 32);
    let wall_row = frame_out
        .lines()
        .find(|line| line.contains('┌'))
        .unwrap_or_else(|| panic!("expected shelter wall box:\n{frame_out}"));
    assert!(
        wall_row.contains("──"),
        "expected continuous wall connector in FoW:\n{wall_row}"
    );
    assert!(
        !wall_row.contains("#─#"),
        "rock must not draw wall connectors:\n{wall_row}"
    );

    // Underground weather hint is hidden while keeping elevation in the header.
    let (data, maps) = populated_catalog();
    let world = &game.mission.world;
    assert!(view.weather_hint(world, 40).is_some() || world.weather().is_none());
    let underground = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    let mut s = Session::new(underground);
    // Check 24x24 basement padding and underground weather hiding on a real sewer floor.
    let plan = crt_core::overmap::Frontier::new(42).with_wave(Some(crt_core::Wave::CURRENT));
    let sewer_coord = (-9..=9)
        .flat_map(|y| (-9..=9).map(move |x| crt_core::overmap::RegionCoord::new(x, y)))
        .map(|region| crt_core::overmap::LevelCoord { region, z: -1 })
        .find(|&c| {
            matches!(
                plan.tunnel(c),
                Some(crt_core::overmap::Tunnel::Sewer { .. })
            )
        })
        .unwrap();
    let mut sewer = plan.generate_level(data, maps, sewer_coord).unwrap();
    sewer.world.set_survivor(Survivor::new(data)).unwrap();
    s.mission.world = sewer.world;
    assert_eq!(s.mission.world.elevation(), -1);
    assert!(
        view.weather_hint(&s.mission.world, 40).is_none(),
        "outdoor weather must stay hidden underground"
    );
    let frame_sub = view.frame(&s, 100, 32);
    let sidebar_line = frame_sub
        .lines()
        .find(|line| line.contains("kcal") || line.contains("@ "))
        .unwrap_or_else(|| panic!("missing sidebar line:\n{frame_sub}"));
    let col = sidebar_line.find('@').unwrap_or(0);
    assert!(
        col >= 60,
        "expected sidebar anchored on the right edge (got col {col}):\n{sidebar_line}"
    );
    assert!(
        !frame_sub.contains("#─#"),
        "underground rock must not draw wall connectors:\n{frame_sub}"
    );
}

/// Checks: `Nearby work (')` never offers `Light a fire` (`start_fire`) on solid walls
/// (`t_wall`) and never offers `Salvage` (`cut_up`) on wielded or worn equipment, while
/// `World::nearby_offers()` retains equipped salvage for direct BN-parity salvage.
/// Why: guards against `B-11` where `'` listed impossible wall fires and self-destructive
/// salvage of equipped gear.
/// How: place matches, firewood, a knife, a worn jacket, and a wielded bat inside the
/// shelter next to `t_wall`, then inspect both `nearby_menu_offers()` and `nearby_offers()`.
#[test]
fn nearby_work_hides_wall_fires_and_equipped_salvage() {
    use crt_core::{work::Target, Action};

    let mut game = campaign(None);
    let (width, height) = {
        let map = game.mission.world.map();
        (map.width(), map.height())
    };
    let origin = game.mission.world.player();
    let wall_spot = (0..height)
        .flat_map(|y| (0..width).map(move |x| Point { x, y }))
        .filter(|&p| {
            game.mission.world.map().at(p).is_some_and(|c| {
                c.terrain.cost > 0 && c.move_cost().is_some() && c.furniture.is_none()
            }) && Direction::ALL.into_iter().any(|d| {
                p.neighbor(d).is_some_and(|q| {
                    game.mission
                        .world
                        .map()
                        .at(q)
                        .is_some_and(|c| c.terrain.id == "t_wall" && c.move_cost().is_none())
                })
            }) && game.mission.world.walking_route(p).is_some()
        })
        .min_by_key(|&p| p.x.abs_diff(origin.x) + p.y.abs_diff(origin.y))
        .expect("walkable shelter tile next to t_wall");
    if let Some(route) = game.mission.world.walking_route(wall_spot) {
        for dir in route.steps {
            game.mission.world.apply(Action::Step(dir));
        }
    }
    let here = game.mission.world.player();
    assert!(Direction::ALL.into_iter().any(|d| {
        here.neighbor(d).is_some_and(|q| {
            game.mission
                .world
                .map()
                .at(q)
                .is_some_and(|c| c.terrain.id == "t_wall" && c.move_cost().is_none())
        })
    }));
    let extra_floor = Direction::ALL
        .into_iter()
        .filter_map(|d| here.neighbor(d).map(|q| (d, q)))
        .find(|&(_, q)| {
            game.mission.world.map().at(q).is_some_and(|c| {
                c.terrain.cost > 0 && c.move_cost().is_some() && c.furniture.is_none()
            }) && game
                .mission
                .world
                .monsters()
                .iter()
                .all(|m| m.position != q)
                && game
                    .mission
                    .world
                    .npcs()
                    .all(|n| !n.alive() || n.position != q)
        })
        .expect("walkable neighbor");
    let step_out = extra_floor.0;
    let extra_pos = extra_floor.1;
    // Step onto `extra_pos` briefly so we can drop test gear on `here`, then step back.
    let outcome = game.mission.world.apply(Action::Step(step_out));
    assert_ne!(
        game.mission.world.player(),
        here,
        "expected step_out {step_out:?} to leave {here:?}: {outcome:?}"
    );
    for id in ["matches", "stick", "knife_butcher"] {
        game.mission.world.place_single_by_id(here, id).unwrap();
    }
    let jacket = game
        .mission
        .world
        .place_single_by_id(here, "jacket_leather")
        .unwrap();
    let bat = game.mission.world.place_single_by_id(here, "bat").unwrap();
    let back_step = game
        .mission
        .world
        .walking_route(here)
        .expect("route back to wall spot")
        .steps[0];
    game.mission.world.apply(Action::Step(back_step));
    assert_eq!(game.mission.world.player(), here);
    game.mission
        .world
        .place_single_by_id(extra_pos, "stick")
        .unwrap();
    let pick_jacket = game.mission.world.apply(Action::Pickup(jacket));
    assert!(
        game.mission
            .world
            .instance(jacket)
            .is_some_and(|it| it.position.is_none()),
        "failed to pick up jacket {jacket}: {pick_jacket:?}"
    );
    if !game.mission.world.instance(jacket).unwrap().equipped {
        assert!(matches!(
            game.mission.world.apply(Action::ToggleInstance(jacket)),
            Outcome::Worn(_)
        ));
    }
    let pick_bat = game.mission.world.apply(Action::Pickup(bat));
    assert!(
        game.mission
            .world
            .instance(bat)
            .is_some_and(|it| it.position.is_none()),
        "failed to pick up bat {bat}: {pick_bat:?}"
    );
    if game.mission.world.weapon_instance() != Some(bat) {
        game.mission.world.apply(Action::ToggleInstance(bat));
    }
    assert!(game.mission.world.instance(jacket).unwrap().equipped);
    assert_eq!(game.mission.world.weapon_instance(), Some(bat));

    let shown = crate::controls::homestead::work::nearby_menu_offers(&game.mission.world);
    assert!(
        shown.iter().all(|o| {
            !(o.job.id == "start_fire"
                && matches!(
                    o.order.target,
                    Target::Square(p)
                        if game.mission.world.map().at(p).is_some_and(|c| c.move_cost().is_none())
                ))
        }),
        "must not offer start_fire on solid walls"
    );
    assert!(
        shown.iter().all(|o| {
            !(o.job.id == "cut_up"
                && matches!(o.order.target, Target::Item(id) if id == bat || id == jacket))
        }),
        "must not offer cut_up on equipped gear in Nearby work"
    );
    let raw = game.mission.world.nearby_offers();
    assert!(
        raw.iter()
            .any(|o| o.job.id == "cut_up" && o.order.target == Target::Item(bat)),
        "World::nearby_offers retains BN salvage offer"
    );
}

/// Checks `LP-BUG-01`: exit guidance caches the A* route on `Session`, reuses
/// it as the survivor walks along the cached path, and invalidates cleanly when
/// tile passability or running pace changes.
#[test]
fn guide_cache_reuses_route_on_walk_and_invalidates_on_map_edit() {
    let mut game = campaign(None);
    game.key('g').unwrap();
    let target = crate::view::campaign::exits(&game.mission)
        .into_iter()
        .find(|exit| Some(exit.direction) == game.guide_exit)
        .expect("selected exit")
        .position;
    let first = valley::Guide::to_cached(&game, target).expect("initial guide");
    let uncached = valley::Guide::to(&game.mission, target).expect("uncached guide");
    assert_eq!(first.path, uncached.path);
    assert_eq!(
        first.hint(&game.mission, Language::En),
        uncached.hint(&game.mission, Language::En)
    );
    let rev_before = game.mission.world.map().passages_revision();
    let cache_len = game.guide_cache.lock().unwrap().len();
    assert_eq!(cache_len, 1);

    // Walking one step along the route keeps the cached entry without rebuilding.
    let next_step = first.first();
    game.key(crate::controls::step_key(next_step)).unwrap();
    let stepped = valley::Guide::to_cached(&game, target).expect("cached stepped guide");
    let fresh = valley::Guide::to(&game.mission, target).expect("fresh stepped guide");
    assert_eq!(stepped.path, fresh.path);
    assert_eq!(
        stepped.hint(&game.mission, Language::En),
        fresh.hint(&game.mission, Language::En)
    );
    assert_eq!(game.guide_cache.lock().unwrap().len(), 1);
    assert_eq!(game.mission.world.map().passages_revision(), rev_before);

    // Toggling running pace forces a new key and exact recalculation.
    game.key('!').unwrap();
    let running = valley::Guide::to_cached(&game, target).expect("running guide");
    let fresh_run = valley::Guide::to(&game.mission, target).expect("fresh running guide");
    assert_eq!(
        running.hint(&game.mission, Language::En),
        fresh_run.hint(&game.mission, Language::En)
    );
    assert_eq!(game.guide_cache.lock().unwrap().len(), 2);

    // Opening a closed door increments the map passage revision.
    let (data, _) = populated_catalog();
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": ["...", ".+.", "..."],
        "fill_ter": "t_floor",
        "terrain": {"+": "t_door_c"}
    }))
    .unwrap();
    let mut doors = campaign(None);
    doors.mission.world = World::new(spec.build(data).unwrap(), Point { x: 0, y: 1 }).unwrap();
    let rev0 = doors.mission.world.map().passages_revision();
    doors.replay("Od").unwrap();
    assert!(doors.mission.world.map().passages_revision() > rev0);

    // Restarting clears the transient guide cache.
    game.key('r').unwrap();
    assert!(game.guide_cache.lock().unwrap().is_empty());
}
