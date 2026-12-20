//! Start, stop and resume play through the same panel and input as a live game.
use super::leash::{pen_with, reload};
use super::*;
use crate::{checkpoint, mission::CampaignRules};
use crt_core::Direction;
use serde_json::json;

fn kennel(name: &str, start: Start<'_>) -> Session<'static> {
    pen_with(name, start, |save| {
        save["active_monsters"].as_array_mut().unwrap().truncate(1);
        let animal = &mut save["active_monsters"][0];
        animal["tied_item"] = json!({"typeid":"rope_6_plastic"});
        for id in ["tied", "leashed"] {
            animal["effects"][id] =
                json!({"12":{"eff_type":id,"bp":"num_bp","duration":1,"intensity":1}});
        }
    })
}

/// An unconfirmed offer does not roll a duration, change the bond or
/// spend time. It must survive a save and preserve the selected animal.
#[test]
fn play_confirmation_returns_to_the_same_companion() {
    let mut game = kennel("play-offer", Start::default());
    let (data, _) = populated_catalog();
    let original = checkpoint::encode(data, &game).unwrap();
    game.replay("_6").unwrap();
    shows(
        &game,
        &[
            ("Y 놀아주기", "Y Play"),
            ("W 먹이 선택", "W Choose food"),
            ("I 방어구", "I Armor"),
        ],
    );
    assert!(game.key('x').is_err());
    assert!(game.key('m').is_err());
    shows(
        &game,
        &[
            ("Y 놀아주기", "Y Play"),
            ("현재 위치와 자세", "Cannot do that"),
        ],
    );
    game.key('6').unwrap();
    let selected = game.mobility.clone();
    game.key('y').unwrap();
    shows(
        &game,
        &[
            ("동물과 놀기", "PLAY WITH PET"),
            ("Juniper", "Juniper"),
            ("5000–12500", "5000–12500"),
            ("최대 10초", "up to 10 s"),
            ("N / Esc 돌아가기", "N / Esc back"),
        ],
    );
    screens(&game, |lang, screen| {
        let (context, commands) = lang.actions(&game);
        assert!(context);
        assert_eq!(
            commands.into_iter().map(|(key, _)| key).collect::<String>(),
            ".xn",
            "{screen}"
        );
    });
    let mut invalid = game.mobility.clone();
    invalid.direction = None;
    assert!(!invalid.valid(&game.mission, game.mode));
    let mut game = reload(&game);
    assert!(game.key('w').is_err());
    game.key('n').unwrap();
    assert_eq!(game.mobility, selected);
    game.key('y').unwrap();
    game.key('\u{1b}').unwrap();
    assert_eq!(game.mobility, selected);
    game.key('_').unwrap();
    assert_eq!(checkpoint::encode(data, &game).unwrap(), original);
}

/// Bonding starts with the activity. Morale belongs to its completion,
/// even if the survivor rests the controls after the first ten seconds.
#[test]
fn a_ten_second_pause_keeps_the_remaining_play_work() {
    let mut game = kennel("play-pause", Start::default());
    let start = game.mission.clone();
    game.replay("_6yx").unwrap();
    shows(&game, &[("놀이 중단", "Play paused"), ("10.00s", "10.00s")]);
    assert_eq!(game.commands(), "_6yx");
    let w = &game.mission.world;
    assert_eq!(w.elapsed_moves(), 1000);
    assert_eq!(w.pet_bond(&w.monsters()[0]).unwrap().bond_level, 1);
    assert_eq!(w.training().unwrap().pet_play_morale(), 0);
    let mut game = reload(&game);
    game.replay("_6").unwrap();
    shows(&game, &[("Y 놀이 계속", "Y Resume play")]);
    game.key('y').unwrap();
    let preview = game.mobility.play_preview(&game.mission.world).unwrap();
    assert!(preview.paused);
    let left = preview.remaining_moves.unwrap();
    assert!(left > 0 && left < 12500);
    shows(
        &game,
        &[("남은 행동력", "Moves left"), ("놀이 계속", "Resume play")],
    );
    let mut game = reload(&game);
    game.key('Y').unwrap();
    shows(
        &game,
        &[
            ("놀이 완료", "Play finished"),
            ("놀이 사기 +", "Play morale +"),
        ],
    );
    assert_eq!(game.commands(), "_6yx_6y.");
    let game = reload(&game);
    let w = &game.mission.world;
    assert_eq!(
        w.elapsed_moves(),
        1000 + u64::from(preview.min_elapsed_moves)
    );
    assert!((3..=10).contains(&w.training().unwrap().pet_play_morale()));
    assert!(!w.pet_play_preview(Direction::East).unwrap().paused);
    let mut direct = Session::new(start);
    direct.replay(game.commands()).unwrap();
    let (data, _) = populated_catalog();
    assert_eq!(
        checkpoint::encode(data, &direct).unwrap(),
        checkpoint::encode(data, &game).unwrap()
    );
}

/// A wild dog and a version 189 pet do not expose the play action.
/// Rejecting the key must leave the current direction and time unchanged.
#[test]
fn play_requires_a_pet_and_the_new_rules() {
    let old = kennel(
        "play-old",
        Start {
            campaign_rules: CampaignRules::NativePetFeeding,
            ..Start::default()
        },
    );
    let wild = pen_with("play-wild", Start::default(), |save| {
        save["active_monsters"] =
            json!([{"typeid":"mon_dog","pos_abs":[3,2,0],"hp":20,"friendly":0}]);
    });
    for mut game in [old, wild] {
        game.replay("_6").unwrap();
        screens(&game, |lang, _| {
            assert!(!lang.actions(&game).1.iter().any(|(k, _)| *k == 'y'))
        });
        assert!(game.key('y').is_err());
        assert_eq!(game.mobility.direction, Some(Direction::East));
        assert!(game.commands().is_empty());
        assert_eq!(game.mission.world.elapsed_moves(), 0);
    }
}
