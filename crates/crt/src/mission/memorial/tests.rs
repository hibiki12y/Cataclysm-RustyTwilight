use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

use crt_core::{BnSave, Survivor, Wave};
use serde_json::json;

use crate::{
    checkpoint,
    client::tests::checkout,
    compat,
    controls::{Mode, Session},
    mission::{CampaignRules, Mission, Phase, Start},
    view::{memorial, panels::current, Language, View},
};

/// A directory of this test alone, removed at the end.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("crt-memorial-{}-{n}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn files(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).unwrap();
        entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A survivor of BN with a mine in his pack, on open ground. Burying it under
/// his feet kills him.
fn with_mine(rules: CampaignRules) -> Session<'static> {
    static N: AtomicUsize = AtomicUsize::new(0);
    let (data, maps) = checkout();
    let n = N.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("crt-mine-{}-{n}", std::process::id()));
    fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
    let character = json!({"turn": 123, "player": {"id": 1, "name": "Kai", "abs_pos": [-7, -7, 0],
        "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8, "stamina": 8000,
        "worn": [{"typeid": "backpack"}], "inv": [{"typeid": "board_trap"}]}});
    let map = json!([{"version": 30, "coordinates": [-1, -1, 0], "terrain": [["t_floor", 144]],
        "traps": [[6, 5, "tr_landmine_buried"]], "radiation": [0, 144]}]);
    let path = root.join("test.sav");
    fs::write(&path, format!("# version 30\n{character}")).unwrap();
    fs::write(root.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
    let save = BnSave::load_world(&path, data).unwrap();
    fs::remove_dir_all(root).unwrap();
    let mut mission = Start {
        campaign: true,
        campaign_rules: rules,
        seed: Some(40),
        bn_import: Some(&save),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    let setup = compat::Options::default()
        .setup(data, None, Some(save))
        .unwrap();
    compat::activate(&mut mission, data, setup, &[]).unwrap();
    Session::new(mission)
}

/// Bury the mine and set it off.
fn die(game: &mut Session) {
    game.replay("|6o").unwrap();
    game.key('.').unwrap();
    assert_eq!(game.mission.phase, Phase::Dead);
}

fn reload(game: &Session) -> Session<'static> {
    let (data, maps) = checkout();
    let bytes = checkpoint::encode(data, game).unwrap();
    checkpoint::decode_with_maps(&bytes, data, maps).unwrap()
}

/// What: the file of a death. Why: the acceptance names the cause, abilities,
/// skills, kills and belongings. How: die of a mine with an export directory
/// and read the one file.
#[test]
fn a_death_leaves_a_memorial() {
    let dir = Dir::new();
    let mut game = with_mine(CampaignRules::default());
    game.set_export_dir(Some(&dir.0));
    game.set_export_language(Language::En);
    assert!(dir.files().is_empty());
    die(&mut game);
    let files = dir.files();
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(files[0].starts_with("memorial-") && files[0].ends_with(".txt"));
    let text = fs::read_to_string(dir.0.join(&files[0])).unwrap();
    for part in [
        "Cause of death",
        "Fatal wound",
        "Final stats",
        "Str 8",
        "Skills",
        "No monsters were killed.",
        "Inventory",
        "backpack",
        "Scores",
        "0 monsters killed",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
    let korean = memorial::text(&game, Language::Ko);
    for part in [
        "사망 원인",
        "능력치",
        "기술",
        "처치",
        "소지품",
        "처치한 괴물: 0",
    ] {
        assert!(korean.contains(part), "{part}\n{korean}");
    }
}

/// What: the same death again. Why: it must not be recorded twice. How: save
/// before the last key, die, die again from the save, then load the dead game
/// and press a key. A changed file would show that it was written again.
#[test]
fn the_same_death_is_recorded_once() {
    let dir = Dir::new();
    let mut game = with_mine(CampaignRules::default());
    game.replay("|6o").unwrap();
    let before = reload(&game);
    let dead = |mut game: Session<'static>| {
        game.set_export_dir(Some(&dir.0));
        game.key('.').unwrap();
        assert_eq!(game.mission.phase, Phase::Dead);
        game
    };
    let first = dead(before);
    let files = dir.files();
    assert_eq!(files.len(), 1, "{files:?}");
    fs::write(dir.0.join(&files[0]), "kept").unwrap();
    dead(reload(&game));
    let mut loaded = reload(&first);
    loaded.set_export_dir(Some(&dir.0));
    loaded.set_export_language(Language::En);
    loaded.key('i').unwrap();
    assert_eq!(dir.files(), files);
    assert_eq!(fs::read_to_string(dir.0.join(&files[0])).unwrap(), "kept");
}

/// What: deaths that must write nothing. Why: a replay has no export
/// directory, and a game without the wave keeps its old rules. How: die
/// without a directory, and die on the valley route with one. The directory
/// changes no byte of a save.
#[test]
fn no_directory_or_an_earlier_game_leaves_no_file() {
    let (data, maps) = checkout();
    let dir = Dir::new();
    let mut plain = with_mine(CampaignRules::default());
    die(&mut plain);
    let mut kept = with_mine(CampaignRules::default());
    kept.set_export_dir(Some(&dir.0));
    die(&mut kept);
    assert_eq!(
        checkpoint::encode(data, &plain).unwrap(),
        checkpoint::encode(data, &kept).unwrap()
    );
    let old = Dir::new();
    let valley = Mission::valley(
        data,
        42,
        Some(Survivor::new(data)),
        None,
        Default::default(),
    );
    let mut route = Session::new(valley.unwrap());
    route.set_export_dir(Some(&old.0));
    route.replay(&format!("ssss{}", ".".repeat(40))).unwrap();
    assert_eq!(route.mission.phase, Phase::Dead);
    assert!(old.files().is_empty());
    let rules = CampaignRules::Wave(Wave::of_release("0.209.0").unwrap());
    let start = Start {
        campaign: true,
        campaign_rules: rules,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    assert!(game.lists().all(|def| def.id != memorial::PANEL.id));
    assert!(game.open_panel(memorial::PANEL.id).is_err());
}

/// What: the score list. Why: it shows the scores of `scores.json` from the
/// counters, in both languages and on both screen sizes, also after a load.
/// How: open it, read the rows, draw them and open it again after a load.
#[test]
fn the_score_list_shows_the_scores_of_the_data() {
    let mut game = with_mine(CampaignRules::default());
    game.open_panel(memorial::PANEL.id).unwrap();
    assert_eq!(game.mode, Mode::Panel);
    let rows = |game: &Session, language| {
        let list = current(game, language).unwrap();
        list.rows.into_iter().map(|r| r.detail).collect::<Vec<_>>()
    };
    let english = rows(&game, Language::En);
    assert_eq!(english.len(), 14, "{english:?}");
    assert_eq!(english[0], "0 monsters killed");
    assert!(
        english.contains(&"0 minimum z level reached".to_owned()),
        "{english:?}"
    );
    assert_eq!(rows(&game, Language::Ko)[0], "처치한 괴물: 0");
    assert!(
        memorial::text(&game, Language::En).contains("swimming and floor changes only"),
        "missing EN movement score note"
    );
    assert!(
        memorial::text(&game, Language::Ko).contains("수영과 층 이동만 셉니다"),
        "missing KO movement score note"
    );
    assert!(current(&game, Language::En)
        .unwrap()
        .passage
        .unwrap()
        .paragraphs
        .iter()
        .any(|p| p.contains("swimming and floor changes only")));
    for language in [Language::Ko, Language::En] {
        for (cols, lines) in [(56, 21), (80, 24)] {
            let view = View {
                language,
                color: false,
            };
            let frame = view.frame(&game, cols, lines);
            assert!(frame.lines().count() <= usize::from(lines), "{frame}");
            assert!(
                frame
                    .lines()
                    .all(|l| unicode_width::UnicodeWidthStr::width(l) <= usize::from(cols)),
                "{frame}"
            );
            assert!(frame.contains(&rows(&game, language)[0]), "{frame}");
        }
    }
    game.key('r').unwrap();
    let mut loaded = reload(&game);
    loaded.open_panel(memorial::PANEL.id).unwrap();
    assert_eq!(rows(&loaded, Language::En), english);
}

/// What: memorials omit the marloss section when no marloss events exist and
/// show both Korean and English lines once marloss events are recorded. Why:
/// ordinary memorials must stay unchanged while marloss runs record BN's
/// `consumes_marloss_item` and `crosses_marloss_threshold` entries. How: check
/// a clean game, then restore a snapshot carrying both statistics rows.
#[test]
fn a_memorial_lists_marloss_events_only_when_present() {
    let clean = with_mine(CampaignRules::default());
    assert!(!memorial::text(&clean, Language::En).contains("Marloss"));
    assert!(!memorial::text(&clean, Language::Ko).contains("마를로스"));

    let mut game = with_mine(CampaignRules::default());
    let mut value = serde_json::to_value(game.mission.world.snapshot().unwrap()).unwrap();
    let features = value
        .as_object_mut()
        .unwrap()
        .entry("features")
        .or_insert_with(|| serde_json::json!({}));
    let stats = features
        .as_object_mut()
        .unwrap()
        .entry("statistics")
        .or_insert_with(|| serde_json::json!({}));
    stats["rows"] = serde_json::json!([
        [{"marloss_item": {"item": "marloss_berry"}}, 2],
        ["marloss_threshold", 1]
    ]);
    let snap = serde_json::from_value(value).unwrap();
    game.mission
        .world
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    let en = memorial::text(&game, Language::En);
    assert!(en.contains("Marloss"), "{en}");
    assert!(en.contains("Consumed a marloss berry. ×2"), "{en}");
    assert!(en.contains("Opened the Marloss Gateway."), "{en}");
    let ko = memorial::text(&game, Language::Ko);
    assert!(ko.contains("마를로스"), "{ko}");
    assert!(ko.contains("섭취 ×2"), "{ko}");
    assert!(ko.contains("말로스 관문을 열었습니다."), "{ko}");
}

/// Checks `LP-BUG-07`: memorial text reports the campaign calendar date and
/// daylight label alongside elapsed time, and `leave_memorial` notifies the
/// player with the written filename fitting `56×21`.
#[test]
fn memorial_shows_calendar_date_and_death_notice() {
    use unicode_width::UnicodeWidthStr;

    let dir = Dir::new();
    let mut game = with_mine(CampaignRules::default());
    game.set_export_dir(Some(&dir.0));
    game.set_export_language(Language::En);
    die(&mut game);

    let files = dir.files();
    assert_eq!(files.len(), 1, "{files:?}");
    let text = fs::read_to_string(dir.0.join(&files[0])).unwrap();
    let died_line = text
        .lines()
        .find(|line| line.starts_with("Died: "))
        .expect("Died line");
    assert!(
        died_line.contains("Year 1") && died_line.contains("Spring") && died_line.contains("Day 1"),
        "{died_line}"
    );
    let ko = memorial::text(&game, Language::Ko);
    let ko_died = ko
        .lines()
        .find(|line| line.starts_with("사망 시각: "))
        .expect("Korean died line");
    assert!(
        ko_died.contains("1년차") && ko_died.contains("봄") && ko_died.contains("1일"),
        "{ko_died}"
    );

    for lang in [Language::Ko, Language::En] {
        let frame = View {
            language: lang,
            color: false,
        }
        .frame(&game, 56, 21);
        assert!(frame.contains(&files[0]), "{frame}");
        assert!(frame.contains(lang.text("사망", "Dead")), "{frame}");
        assert!(!frame.contains(lang.text("걷기", "Walking")), "{frame}");
        assert!(
            frame.lines().map(UnicodeWidthStr::width).max() <= Some(56),
            "{frame}"
        );
    }
}

/// What: a fatal 24h sepsis death sets `NeedDeath::Sepsis` and records the
/// sepsis cause in both English and Korean memorial text.
/// Why: P1-8 survival UX requires fatal sepsis to record its cause instead of
/// falling back to a generic fatal wound.
/// How: infect a campaign survivor's arm via deep bites past 24h, advance to
/// death, and check `memorial::text` in both languages.
#[test]
fn sepsis_death_records_cause_in_memorial_ko_and_en() {
    use crt_core::{BodyPart, InjuryKind, NeedDeath};

    let (data, maps) = checkout();
    let mut game = Session::new(
        Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    let w = &mut game.mission.world;
    for _ in 0..10 {
        w.injure_with(BodyPart::ArmR, 1, InjuryKind::Bite).unwrap();
    }
    w.advance_time(100).unwrap();
    for _ in 0..58 {
        w.injure_with(BodyPart::ArmR, 1, InjuryKind::Bite).unwrap();
    }
    w.advance_time(100).unwrap();
    assert_eq!(w.hp(), 0);
    assert_eq!(w.needs().unwrap().death, Some(NeedDeath::Sepsis));
    game.mission.phase = Phase::Dead;

    let en = memorial::text(&game, Language::En);
    assert!(en.contains("Died of sepsis (infection)."), "{en}");
    let ko = memorial::text(&game, Language::Ko);
    assert!(ko.contains("패혈증(감염)으로 사망했습니다."), "{ko}");
}

/// What: an imported BN survivor's memorial keeps the imported name and
/// includes pre-import play time in the `Died` / `사망 시각` elapsed readout,
/// surviving a save and reload. Why: #364 omitted `bn_import.name` because
/// `survivor_name` checked only character creation options, and #365 passed
/// only `world.elapsed_moves()` instead of `world.seconds_played()`. How:
/// import a `turn=183000` survivor named `Rowan Test` wearing a wristwatch,
/// wait 5 minutes (`~2`), reload, and check EN and KO memorial text.
#[test]
fn imported_memorial_keeps_survivor_name_and_elapsed_time() {
    let (data, maps) = checkout();
    let raw = json!({
        "turn": 183000,
        "calendar_start": 0,
        "game_start": 0,
        "player": {
            "name": "Rowan Test",
            "male": true,
            "str_max": 8,
            "dex_max": 8,
            "int_max": 8,
            "per_max": 8,
            "stamina": 8000,
            "worn": [{"typeid": "wristwatch"}],
        }
    });
    let save = BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let mut mission = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    let setup = compat::Options::default()
        .setup(data, None, Some(save))
        .unwrap();
    compat::activate(&mut mission, data, setup, &[]).unwrap();
    let mut game = Session::new(mission);
    game.replay("~2").unwrap();
    let mut reloaded = reload(&game);
    assert_eq!(reloaded.mission.survivor_name(), Some("Rowan Test"));
    assert_eq!(reloaded.mission.world.seconds_played(), 183_300);
    reloaded.mission.phase = Phase::Dead;

    let en = memorial::text(&reloaded, Language::En);
    assert!(en.contains("\nRowan Test\n"), "{en}");
    let en_died = en.lines().find(|l| l.starts_with("Died:")).unwrap();
    assert!(
        en_died.contains("02:55:00 Night (Day 3 02:55)"),
        "{en_died}"
    );

    let ko = memorial::text(&reloaded, Language::Ko);
    assert!(ko.contains("\nRowan Test\n"), "{ko}");
    let ko_died = ko.lines().find(|l| l.starts_with("사망 시각:")).unwrap();
    assert!(ko_died.contains("02:55:00 밤 (3일 02:55)"), "{ko_died}");
}

/// What: a watchless night memorial prints the time-of-day label once while a
/// watch-wearing survivor keeps wall time plus daylight label. Why: #366
/// repeated `Night Night` / `밤 밤` after watchless `approx_time_label`. How:
/// build midnight campaign imports without and with a `wristwatch` and check
/// the `Died` / `사망 시각` line in both languages.
#[test]
fn watchless_night_memorial_does_not_repeat_time_of_day() {
    let (data, maps) = checkout();
    let build = |worn: serde_json::Value| {
        let raw = json!({
            "turn": 3600,
            "player": {
                "name": "Kai",
                "str_max": 8,
                "dex_max": 8,
                "int_max": 8,
                "per_max": 8,
                "stamina": 8000,
                "worn": worn,
            }
        });
        let save = BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
        let mut game = Session::new(
            Start {
                campaign: true,
                seed: Some(42),
                bn_import: Some(&save),
                ..Default::default()
            }
            .build(data, Some(maps))
            .unwrap(),
        );
        game.mission.phase = Phase::Dead;
        game
    };

    let bare = build(json!([]));
    assert!(!bare.mission.world.shows_exact_time());
    let bare_en = memorial::text(&bare, Language::En);
    let bare_en_died = bare_en.lines().find(|l| l.starts_with("Died:")).unwrap();
    assert!(bare_en_died.contains(" Night ("), "{bare_en_died}");
    assert!(!bare_en_died.contains("Night Night"), "{bare_en_died}");
    let bare_ko = memorial::text(&bare, Language::Ko);
    let bare_ko_died = bare_ko
        .lines()
        .find(|l| l.starts_with("사망 시각:"))
        .unwrap();
    assert!(bare_ko_died.contains(" 밤 ("), "{bare_ko_died}");
    assert!(!bare_ko_died.contains("밤 밤"), "{bare_ko_died}");

    let watch = build(json!([{"typeid": "wristwatch"}]));
    assert!(watch.mission.world.shows_exact_time());
    let watch_en = memorial::text(&watch, Language::En);
    let watch_en_died = watch_en.lines().find(|l| l.starts_with("Died:")).unwrap();
    assert!(watch_en_died.contains(":00 Night ("), "{watch_en_died}");
    let watch_ko = memorial::text(&watch, Language::Ko);
    let watch_ko_died = watch_ko
        .lines()
        .find(|l| l.starts_with("사망 시각:"))
        .unwrap();
    assert!(watch_ko_died.contains(":00 밤 ("), "{watch_ko_died}");
}

/// What: memorials list only vital zero-HP parts (`Head`/`Torso`) as fatal
/// wounds and record `perceived_pain` (omitting Pain when painkillers fully
/// relieve it). Why: #370 listed a previously broken arm as fatal, and #371
/// recorded raw pain `30` when painkillers reduced it to `14` or `0`. How:
/// import BN saves with broken `arm_l` + fatal `torso`, and with `pain=30` and
/// `pkill=0/16/31`.
#[test]
fn memorial_excludes_broken_limbs_from_fatal_and_uses_perceived_pain() {
    let (data, maps) = checkout();
    let import = |player: serde_json::Value| {
        let raw = json!({ "turn": 36000, "player": player });
        let save = BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
        let mut game = Session::new(
            Start {
                campaign: true,
                seed: Some(42),
                bn_import: Some(&save),
                ..Default::default()
            }
            .build(data, Some(maps))
            .unwrap(),
        );
        game.mission.phase = Phase::Dead;
        game
    };

    let mut broken = import(json!({
        "name": "June", "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8, "stamina": 8000,
        "body": {
            "head": {"hp_cur": 84, "hp_max": 84},
            "torso": {"hp_cur": 1, "hp_max": 84},
            "arm_l": {"hp_cur": 0, "hp_max": 84},
            "arm_r": {"hp_cur": 84, "hp_max": 84},
            "leg_l": {"hp_cur": 84, "hp_max": 84},
            "leg_r": {"hp_cur": 84, "hp_max": 84},
        }
    }));
    broken
        .mission
        .world
        .injure_with(crt_core::BodyPart::Torso, 1, crt_core::InjuryKind::Cut)
        .unwrap();
    broken.mission.phase = Phase::Dead;
    let en = memorial::text(&broken, Language::En);
    assert!(en.contains("Fatal wound: Torso\n"), "{en}");
    assert!(!en.contains("Fatal wound: Torso, L arm"), "{en}");
    assert!(en.contains("L arm: 0/84"), "{en}");
    let ko = memorial::text(&broken, Language::Ko);
    assert!(ko.contains("치명상: 상체\n"), "{ko}");
    assert!(!ko.contains("왼팔\n"), "{ko}");

    for (pkill, expected_en, expected_ko) in [
        (0, Some("Pain (30)"), Some("고통 (30)")),
        (16, Some("Pain (14)"), Some("고통 (14)")),
        (31, None, None),
    ] {
        let relieved = import(json!({
            "name": "June", "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
            "stamina": 8000, "pain": 30, "pkill": pkill
        }));
        let en = memorial::text(&relieved, Language::En);
        let ko = memorial::text(&relieved, Language::Ko);
        match (expected_en, expected_ko) {
            (Some(pe), Some(pk)) => {
                assert!(en.contains(pe), "pkill={pkill}\n{en}");
                assert!(ko.contains(pk), "pkill={pkill}\n{ko}");
            }
            _ => {
                assert!(!en.contains("Pain ("), "pkill={pkill}\n{en}");
                assert!(!ko.contains("고통 ("), "pkill={pkill}\n{ko}");
            }
        }
    }
}

/// What: two distinct deaths sharing identical `elapsed_moves`, position,
/// equipment, and kills produce distinct memorial filenames when their
/// survivor name, campaign time, or calendar differs, while repeating or
/// reloading the exact same death writes no duplicate (#335).
/// Why: `identity()` previously omitted `seconds_played`, calendar, zone,
/// survivor name, and ending state, causing a second survivor's portal
/// sacrifice to be dropped silently.
/// How: write memorials from BN imports with identical `elapsed_moves` into
/// one shared directory — differing by name+time, then by time alone — and
/// assert repeating and reloading the first death writes no extra file.
#[test]
fn memorial_keeps_distinct_survivors_sharing_elapsed_moves() {
    let mine_import = |name: &str, turn: u64, calendar_start: u64, game_start: u64| {
        static N: AtomicUsize = AtomicUsize::new(0);
        let (data, maps) = checkout();
        let n = N.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("crt-mine-335-{}-{n}", std::process::id()));
        fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
        let character = json!({
            "turn": turn,
            "calendar_start": calendar_start,
            "game_start": game_start,
            "player": {"id": 1, "name": name, "abs_pos": [-7, -7, 0],
                "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8, "stamina": 8000,
                "worn": [{"typeid": "backpack"}], "inv": [{"typeid": "board_trap"}]}
        });
        let map = json!([{"version": 30, "coordinates": [-1, -1, 0], "terrain": [["t_floor", 144]],
            "traps": [[6, 5, "tr_landmine_buried"]], "radiation": [0, 144]}]);
        let path = root.join("test.sav");
        fs::write(&path, format!("# version 30\n{character}")).unwrap();
        fs::write(root.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
        let save = BnSave::load_world(&path, data).unwrap();
        fs::remove_dir_all(root).unwrap();
        let mut mission = Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(40),
            bn_import: Some(&save),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap();
        let setup = compat::Options::default()
            .setup(data, None, Some(save))
            .unwrap();
        compat::activate(&mut mission, data, setup, &[]).unwrap();
        Session::new(mission)
    };

    let dir = Dir::new();
    let mut first = mine_import("a", 90_000, 3_600, 7_200);
    first.set_export_dir(Some(&dir.0));
    first.set_export_language(Language::En);
    die(&mut first);
    assert_eq!(dir.files().len(), 1);

    // Repeating and reloading the exact same death writes no duplicate file.
    first.leave_memorial();
    let mut first_reload = reload(&first);
    first_reload.set_export_dir(Some(&dir.0));
    first_reload.leave_memorial();
    assert_eq!(dir.files().len(), 1);

    let mut second = mine_import("b", 183_000, 3_600, 10_200);
    second.set_export_dir(Some(&dir.0));
    second.set_export_language(Language::En);
    die(&mut second);
    assert_eq!(
        second.mission.world.elapsed_moves(),
        first.mission.world.elapsed_moves()
    );
    assert_eq!(dir.files().len(), 2, "{:?}", dir.files());

    // Even with the same survivor name, a different played time stays distinct.
    let mut third = mine_import("a", 183_000, 3_600, 7_200);
    third.set_export_dir(Some(&dir.0));
    third.set_export_language(Language::En);
    die(&mut third);
    assert_eq!(
        third.mission.world.elapsed_moves(),
        first.mission.world.elapsed_moves()
    );
    assert_eq!(dir.files().len(), 3, "{:?}", dir.files());
}
