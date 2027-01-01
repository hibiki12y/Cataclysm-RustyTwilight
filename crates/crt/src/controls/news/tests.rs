use crt_core::{AchievementState, Survivor};
use unicode_width::UnicodeWidthStr;

use crate::{
    client::tests::checkout,
    controls::{panels::SELECT, Session},
    mission::{CampaignRules, Start},
    view::{achievements::PANEL, panels::current, Language, View},
};

const KILL: &str = "achievement_kill_zombie";

fn campaign() -> Session<'static> {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::default(),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    Session::new(start.build(data, Some(maps)).unwrap())
}

/// Every line of the screen stays inside 56x21 and 80x24 in both languages.
fn check_frames(game: &Session, wanted: &str) {
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(56, 21), (80, 24)] {
            let view = View {
                language,
                color: false,
            };
            let frame = view.frame(game, cols, rows);
            assert!(frame.lines().count() <= usize::from(rows), "{frame}");
            for line in frame.lines() {
                assert!(line.width() <= usize::from(cols), "{line:?}\n{frame}");
            }
            if language == Language::En {
                assert!(frame.contains(wanted), "{wanted}\n{frame}");
            }
        }
    }
}

/// Spawn `kind` `steps` squares away in a free direction and return the key
/// that walks toward it.
fn spawn_near(game: &mut Session, kind: &str, steps: u16) -> char {
    use crt_core::Direction::*;
    for (direction, key) in [(East, 'd'), (West, 'a'), (North, 'w'), (South, 's')] {
        let mut at = Some(game.mission.world.player());
        for _ in 0..steps {
            at = at.and_then(|p| p.neighbor(direction));
        }
        if let Some(at) = at {
            if game.mission.world.spawn_monster(at, kind).is_ok() {
                return key;
            }
        }
    }
    panic!("no room for {kind}");
}

/// Bump the zombie beside the survivor until it dies.
fn kill_a_zombie(game: &mut Session) {
    let key = spawn_near(game, "mon_zombie", 1);
    for _ in 0..60 {
        let state = game.mission.world.achievement_state(KILL).unwrap();
        if state != Some(AchievementState::Pending) {
            return;
        }
        game.key(key).unwrap();
    }
    panic!("the zombie lives");
}

/// What: a zombie killed with the direction keys. Why: BN evaluates a goal when
/// its statistic changes and tells the player. How: read the notice, the log
/// and the achievements list.
#[test]
fn a_kill_earns_an_achievement_that_the_player_sees() {
    let mut game = campaign();
    kill_a_zombie(&mut game);
    assert!(matches!(
        game.mission.world.achievement_state(KILL).unwrap(),
        Some(AchievementState::Achieved { .. })
    ));
    check_frames(&game, "You completed the achievement");
    let log = game
        .history
        .rows()
        .map(|(_, e)| e.message.text(Language::En));
    let log: Vec<_> = log.collect();
    let told = log
        .iter()
        .filter(|line| line.contains("One Down, Billions to Go"))
        .count();
    assert_eq!(told, 1, "{log:?}");
    let ko_told = game
        .history
        .rows()
        .map(|(_, e)| e.message.text(Language::Ko))
        .filter(|line| {
            line.contains("전투")
                && line.contains("한 마리 잡았고")
                && !line.contains("One Down, Billions to Go")
        })
        .count();
    assert_eq!(ko_told, 1);

    game.open_panel(PANEL.id).unwrap();
    let list = current(&game, Language::En).unwrap();
    assert!(list.title.starts_with("Achievements 2/"), "{}", list.title);
    // BN lists what is still open first.
    let first = list.rows.iter().position(|row| row.cells[0] == "[DONE]");
    let first = first.unwrap();
    assert_eq!(list.rows[0].cells[0], "[OPEN]");
    assert!(list.rows[first].detail.contains("Completed "));
    for row in list.rows[first..].iter().take(2) {
        game.pick(PANEL.id, row.id, SELECT).unwrap();
        check_frames(&game, "[DONE]");
    }
    assert_eq!(
        current(&game, Language::Ko).unwrap().rows[first].cells[0],
        "[달성]"
    );
}

/// What: a police eyebot near the survivor while turns are waited. Why: its
/// camera is a real special attack of the data. How: wait until it takes the
/// picture and read the screen.
#[test]
fn an_eyebot_takes_a_picture_while_the_survivor_waits() {
    let mut game = campaign();
    spawn_near(&mut game, "mon_eyebot", 3);
    let mut taken = false;
    for _ in 0..80 {
        game.key('.').unwrap();
        taken = game
            .mission
            .world
            .attack_notices()
            .any(|n| n.line.is_some_and(|l| l.en.contains("takes your picture")));
        if taken {
            break;
        }
    }
    assert!(taken, "no picture");
    check_frames(&game, "picture");
}

/// What: every new `WorldNews` variant (`ShotEffect`, `FieldNews`/`FieldLine`
/// for survivor and resident, `Wail`, `HalluNews::Sick`, and
/// `HalluNews::NpcSay`) renders cleanly in both Korean and English and fits
/// `56x21` and `80x24`, and `Snapshot.visuals` reflects active `visuals`.
/// Why: verifies client-boundary rendering, localization, and layout widths.
/// How: translate each variant through `view::news::line`, write it to the
/// session log, open the messages panel, and check both languages and sizes.
#[test]
fn new_world_news_variants_render_ko_and_en_at_both_sizes() {
    use crt_core::{FieldLine, FieldNews, HalluNews, ShotEffect, WorldNews};

    let mut samples = vec![
        WorldNews::Wail,
        WorldNews::Hallu(HalluNews::Sick),
        WorldNews::Shot(ShotEffect::Tangled),
        WorldNews::Shot(ShotEffect::Paralyzing),
        WorldNews::Shot(ShotEffect::Envenomed),
        WorldNews::Shot(ShotEffect::Venom),
        WorldNews::Shot(ShotEffect::Stunned),
        WorldNews::ColdHarm {
            part: crt_core::BodyPart::Torso,
            frostbite: false,
        },
        WorldNews::ColdHarm {
            part: crt_core::BodyPart::ArmL,
            frostbite: true,
        },
        WorldNews::FishingGrade(1),
        WorldNews::FishingGrade(3),
        WorldNews::FishingGrade(5),
        WorldNews::Overburdened,
        WorldNews::Tumbled,
        WorldNews::Strained,
        WorldNews::Downed,
        WorldNews::LostBalance { who: None },
        WorldNews::LostBalance {
            who: Some("Ada".into()),
        },
    ];
    for pick in 0..4 {
        samples.push(WorldNews::Hallu(HalluNews::NpcSay(pick)));
    }
    for line in [
        FieldLine::Sap,
        FieldLine::Soda,
        FieldLine::Syrup,
        FieldLine::Glue,
        FieldLine::StickyFuel,
        FieldLine::Sludge,
        FieldLine::Oil,
        FieldLine::CookingOil,
        FieldLine::Lubricant,
        FieldLine::SoapyWater,
        FieldLine::Static,
        FieldLine::Pollen,
        FieldLine::Torched,
        FieldLine::FlameProof,
        FieldLine::Teleported,
        FieldLine::Stung,
        FieldLine::IncendiaryBurn,
        FieldLine::IncendiaryMelt,
        FieldLine::GasSick,
    ] {
        samples.push(WorldNews::Field(FieldNews { line, who: None }));
        if matches!(
            line,
            FieldLine::Sap
                | FieldLine::Soda
                | FieldLine::Syrup
                | FieldLine::Glue
                | FieldLine::StickyFuel
                | FieldLine::Oil
                | FieldLine::CookingOil
                | FieldLine::Lubricant
                | FieldLine::SoapyWater
                | FieldLine::Torched
                | FieldLine::IncendiaryBurn
                | FieldLine::IncendiaryMelt
        ) {
            samples.push(WorldNews::Field(FieldNews {
                line,
                who: Some("friend".into()),
            }));
        }
    }

    let mut game = campaign();
    let catalog = game.mission.world.map().catalog();
    let messages: Vec<_> = samples
        .iter()
        .map(|news| {
            let msg = crate::view::news::line(catalog, news, &str::to_owned)
                .unwrap_or_else(|| panic!("missing line for {news:?}"));
            assert!(!msg.text(Language::Ko).is_empty(), "{news:?}");
            assert!(!msg.text(Language::En).is_empty(), "{news:?}");
            msg
        })
        .collect();
    for msg in messages {
        game.tell(msg);
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let view = View {
                    language,
                    color: false,
                };
                let frame = view.frame(&game, cols, rows);
                assert!(frame.lines().count() <= usize::from(rows), "{frame}");
                for line in frame.lines() {
                    assert!(line.width() <= usize::from(cols), "{line:?}\n{frame}");
                }
            }
        }
    }

    let snap = crate::view::snapshot::Snapshot::new(
        &game,
        crate::client::status::Status::default(),
        Language::En,
    );
    assert!(!snap.visuals);
}

/// One uninterrupted action can include several enemy turns. Compare the
/// timed and coalesced blows with separate turns beside the same zombie.
#[test]
fn a_long_action_dates_each_blow_on_the_turn_it_landed() {
    let mut whole = campaign();
    spawn_near(&mut whole, "mon_zombie", 1);
    let mut split = Session::new(whole.mission.clone());
    let blows = |game: &Session| {
        game.history
            .rows()
            .filter_map(|(_, row)| {
                let text = row.message.text(Language::En);
                ["Hit taken", "Critical taken", "You dodged", "Enemy missed"]
                    .iter()
                    .any(|prefix| text.starts_with(prefix))
                    .then(|| (row.at, row.count, row.message.clone()))
            })
            .collect::<Vec<_>>()
    };
    // Use fixed world intervals. A normal step can take longer after an injury.
    let advance = |game: &mut Session, turns| {
        game.mission
            .world
            .advance_time(turns * crt_core::MOVES_PER_TURN)
            .unwrap();
        game.commit_commands();
        game.settle().unwrap();
    };
    for _ in 0..10 {
        advance(&mut split, 1);
    }
    let expected = blows(&split);
    assert!(expected.len() >= 2 && expected.first().unwrap().0 > expected.last().unwrap().0);
    advance(&mut whole, 10);
    assert_eq!(blows(&whole), expected);
    let now = whole.mission.world.elapsed_moves();
    assert_eq!(whole.history.restore(now).unwrap(), whole.history);
}
