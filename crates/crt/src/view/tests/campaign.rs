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
mod homestead;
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
mod native_residents;
mod native_tracker;
mod native_travel;
mod needs;
mod powers;
mod relics;
mod senses;
mod special_builds;
mod tactics;
mod tangle;
mod vehicles;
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
    let name = game.mission.region_name().to_owned();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("도시  (1,0)", "City  (1,0)")),
            "{screen}"
        );
        assert!(screen.contains(&name), "{screen}");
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
        assert!(screen.contains("4way_road"), "{screen}");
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
            assert!(screen.contains(lang.text("경과", "Elapsed")), "{screen}");
            assert!(screen.contains(&seconds(elapsed)), "{screen}");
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
        let wanted = if exact {
            lang.text("봄 16일 08:00:00 ~ 시간", "Spring 16 08:00:00 ~ Wait")
        } else {
            lang.text("봄 16일 아침 ~ 시간", "Spring 16 Morning ~ Wait")
        };
        assert!(screen.contains(wanted), "{screen}");
    });
    let initial = frame(&game, Language::En);
    game.key('~').unwrap();
    screens(&game, |lang, screen| {
        for (ko, en) in [
            ("시간과 대기", "TIME & WAIT"),
            ("일시 정지", "PAUSED"),
            ("1년   봄 16일", "Year 1   Spring 16"),
            ("일출 05:30", "Sunrise 05:30"),
            ("일몰 20:00", "Sunset 20:00"),
            ("보름달", "Full moon"),
            ("주변 광량 112.50", "Ambient light 112.50"),
            ("태양광 112.50", "Sunlight 112.50"),
            ("~ / Esc 취소", "~ / Esc back"),
        ] {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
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
        assert!(
            sunset.contains("11:59:00") && sunset.contains(lang.text("해질녘", "Dusk")),
            "{sunset}"
        );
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
    assert_eq!(approx.label, "Morning");

    let (data, _) = populated_catalog();
    let watch = data.item_kind("wristwatch").unwrap();
    game.mission.world.give_starting_item(watch).unwrap();
    assert!(game.mission.world.shows_exact_time());
    let with_watch = crate::view::snapshot::Snapshot::new(&game, status, Language::En);
    assert!(with_watch.hud.clock.is_some());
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
        assert!(
            row.contains("15:59:58.59") && row.contains(lang.text("밤", "Night")),
            "{row}"
        );
    });
}

/// An armed grenade keeps its warning in the paused panel. A minute-long
/// wait stops at the blast and immediately returns to the local map.
#[test]
fn wait_screen_does_not_hide_an_armed_grenade() {
    let mut game = campaign(Some("glock_19"));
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
