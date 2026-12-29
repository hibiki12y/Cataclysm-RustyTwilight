//! Smash a window frame out of a house in a complete campaign, played with
//! ordinary keys.
use super::*;
use crate::{
    checkpoint,
    client::tests::checkout,
    controls::step_key,
    mission::{CampaignRules, Start},
};
use crt_core::{Direction, Wave};
use serde_json::{json, Value};

fn house(rules: CampaignRules, seed: u64) -> Session<'static> {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: rules,
        seed: Some(seed),
        survivor: Some(Survivor {
            strength: 20,
            ..Survivor::new(data)
        }),
        ..Default::default()
    };
    Session::new(start.build(data, Some(maps)).unwrap())
}

fn encode(game: &Session) -> Vec<u8> {
    checkpoint::encode(&checkout().0, game).unwrap()
}

/// The nearest window from outside, and the keys that lead beside it.
fn window(game: &Session) -> (Point, Direction, String) {
    let w = &game.mission.world;
    let beside = |p: Point| {
        Direction::ALL.into_iter().find_map(|dir| {
            let at = p.neighbor(dir)?;
            let id = &w.map().at(at)?.terrain.id;
            id.starts_with("t_window").then_some((at, dir))
        })
    };
    let (width, height) = (w.map().width(), w.map().height());
    (0..height)
        .flat_map(|y| (0..width).map(move |x| Point { x, y }))
        .filter_map(|p| {
            let (at, dir) = beside(p)?;
            let route = w.walking_route(p)?;
            Some((
                at,
                dir,
                route.steps.into_iter().map(step_key).collect::<String>(),
            ))
        })
        .min_by_key(|(_, _, keys)| keys.len())
        .expect("a window")
}

fn rubble(game: &Session) -> Vec<Point> {
    let map = game.mission.world.map();
    (0..map.height())
        .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
        .filter(|&p| {
            let furniture = map.at(p).and_then(|c| c.furniture);
            furniture.is_some_and(|f| f.id == "f_rubble")
        })
        .collect()
}

fn tile<'a>(game: &'a Session, at: Point) -> &'a str {
    &game.mission.world.map().at(at).unwrap().terrain.id
}

/// The empty frame of a window carries the roof. Knock out the glass and the
/// frame with real keys. The last blow brings down floors inside with the
/// dice of this seed, away from the survivor. Save just before it, let both
/// games strike, and check the result in both languages and sizes.
#[test]
fn breaking_a_window_frame_brings_down_the_room_behind_it() {
    let (data, maps) = checkout();
    let mut game = house(CampaignRules::default(), 51);
    let (at, dir, keys) = window(&game);
    game.replay(&keys).unwrap();
    let blow = format!("|{}x.", step_key(dir));
    game.replay(&blow.repeat(3)).unwrap();
    assert_eq!(tile(&game, at), "t_window_empty");
    assert!(rubble(&game).is_empty());

    let bytes = encode(&game);
    let mut resumed = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    for run in [&mut game, &mut resumed] {
        run.replay(&blow).unwrap();
        assert_eq!(tile(run, at), "t_rock_floor_no_roof");
        assert_eq!(
            rubble(run),
            [(100, 20), (99, 21)].map(|(x, y)| Point { x, y })
        );
    }
    let bytes = encode(&game);
    assert_eq!(encode(&resumed), bytes);
    let after = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(rubble(&after), rubble(&game));
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(&after, language, cols, rows);
            // The status line names the collapse, not only the blow.
            let fallen = language.text("건물 일부가 무너져 내립니다!", "Something collapses!");
            assert!(screen.contains(fallen), "{screen}");
        }
        let told: Vec<_> = after
            .history
            .rows()
            .map(|(_, entry)| entry.message.text(language))
            .collect();
        let fallen = language.text("건물 일부가 무너져 내립니다!", "Something collapses!");
        assert!(told.contains(&fallen), "{told:?}");
    }
}

/// In a campaign from before the wave the same frame stays where it is, also
/// after an update. The blow is refused without spending time or dice.
#[test]
fn an_earlier_campaign_keeps_its_window_frames() {
    let (data, maps) = checkout();
    let last = Wave::of_release("0.208.0").unwrap();
    for (rules, version) in [
        (CampaignRules::DeathBlasts, "0.206.0"),
        (CampaignRules::Wave(last), "0.208.0"),
    ] {
        let mut old = house(rules, 13);
        let (at, dir, keys) = window(&old);
        old.replay(&keys).unwrap();
        let blow = format!("|{}x.", step_key(dir));
        old.replay(&blow.repeat(2)).unwrap();
        let mut file: Value = serde_json::from_slice(&encode(&old)).unwrap();
        file["game"]["version"] = json!(version);
        let bytes = checkpoint::signed(file).unwrap();
        let mut updated = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        let world =
            |game: &Session| serde_json::to_value(game.mission.world.snapshot().unwrap()).unwrap();
        for run in [&mut old, &mut updated] {
            let before = world(run);
            assert!(run.replay(&blow).is_err(), "{version}");
            assert_eq!(world(run), before, "{version}");
            assert_eq!(tile(run, at), "t_window_empty", "{version}");
        }
    }
}

/// Debris that kills the survivor ends the strike before its time passes, so
/// the report has no time to name. Take the report of a real blow, set its
/// time to nothing as such a death does, and read the line in both languages.
/// A new game tells a blow by its sound, so this is a game of 0.209.0.
#[test]
fn a_strike_without_time_names_no_duration() {
    let old = Wave::of_release("0.209.0").unwrap();
    let mut game = house(CampaignRules::Wave(old), 45);
    let (_, dir, keys) = window(&game);
    game.replay(&keys).unwrap();
    game.replay(&format!("|{}x.", step_key(dir))).unwrap();
    let line = |game: &Session, language| {
        let screen = sized_frame(game, language, 80, 24);
        let word = language.text("강타  ", "Bash  ");
        let line = screen.lines().find(|line| line.contains(word));
        line.unwrap_or_else(|| panic!("{screen}")).trim().to_owned()
    };
    for language in [Language::Ko, Language::En] {
        assert!(line(&game, language).ends_with('s'), "{language:?}");
    }
    let campaign = game.mission.campaign.as_mut().unwrap();
    let report = campaign.homestead_report.as_mut().unwrap();
    assert!(report.moves > 0);
    report.moves = 0;
    for language in [Language::Ko, Language::En] {
        let line = line(&game, language);
        assert!(!line.ends_with('s'), "{line}");
    }
}
