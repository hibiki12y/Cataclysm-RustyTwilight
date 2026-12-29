//! Check actual training commands and the movement panel across a save.
use super::leash::{pen_with, reload};
use super::*;
use crate::{checkpoint, mission::CampaignRules};
use crt_core::Direction;
use serde_json::json;

fn lesson(name: &str, skill: u8, fed: bool) -> Session<'static> {
    pen_with(name, Start::default(), |save| {
        save["player"]["skills"] = json!({"survival":{"level":skill}});
        save["active_monsters"].as_array_mut().unwrap().truncate(1);
        let dog = &mut save["active_monsters"][0];
        dog["tied_item"] = json!({"typeid":"rope_6_plastic"});
        for id in ["tied", "leashed"] {
            dog["effects"][id] =
                json!({"12":{"eff_type":id,"bp":"num_bp","duration":1,"intensity":1}});
        }
        if fed {
            dog["effects"]["well_fed"] =
                json!({"12":{"eff_type":"well_fed","bp":"num_bp","duration":86400,"intensity":1}});
        }
    })
}

/// The confirmation screen shows both requirements without starting a
/// lesson. Closing it after a reload must leave the original save intact.
#[test]
fn checking_the_training_requirements_is_free() {
    for (mut game, reason) in [
        (
            lesson("train-skill", 2, true),
            ("기술이 부족", "skill is too low"),
        ),
        (
            lesson("train-food", 10, false),
            ("먼저 먹이", "Feed your pet first"),
        ),
    ] {
        let (data, _) = populated_catalog();
        let original = checkpoint::encode(data, &game).unwrap();
        game.replay("_6").unwrap();
        shows(&game, &[("+ 훈련", "+ Train"), ("Y 놀아주기", "Y Play")]);
        let selected = game.mobility.clone();
        game.key('+').unwrap();
        shows(
            &game,
            &[
                ("동물 훈련", "PET TRAINING"),
                ("Juniper", "Juniper"),
                reason,
            ],
        );
        screens(&game, |lang, _| {
            let (context, keys) = lang.actions(&game);
            assert!(context);
            assert_eq!(keys.into_iter().map(|(k, _)| k).collect::<String>(), "n");
        });
        let mut invalid = game.mobility.clone();
        invalid.play = true;
        assert!(!invalid.valid(&game.mission, game.mode));
        for key in ['.', 'x', 'w', 'y'] {
            assert!(game.key(key).is_err());
        }
        let mut game = reload(&game);
        game.key('n').unwrap();
        assert_eq!(game.mobility, selected);
        game.key('+').unwrap();
        game.key('\u{1b}').unwrap();
        assert_eq!(game.mobility, selected);
        game.key('_').unwrap();
        assert_eq!(checkpoint::encode(data, &game).unwrap(), original);
    }
}

/// Ten seconds of training must not consume the meal or award a level.
/// Resume the remaining hour and compare the exact save with a direct replay.
#[test]
fn a_lesson_resumes_without_restarting_its_clock() {
    let mut game = lesson("train-resume", 10, true);
    let start = game.mission.clone();
    game.replay("_6+").unwrap();
    shows(
        &game,
        &[
            ("생존술 10/3", "Survival 10/3"),
            ("배부름", "Well fed"),
            ("3600.00s", "3600.00s"),
            ("최대 10초", "up to 10 s"),
        ],
    );
    game.key('x').unwrap();
    shows(
        &game,
        &[("훈련 중단", "Training paused"), ("359000", "359000")],
    );
    let mut game = reload(&game);
    game.replay("_6").unwrap();
    shows(&game, &[("+ 훈련 계속", "+ Resume training")]);
    game.key('+').unwrap();
    let p = game.mobility.training_preview(&game.mission.world).unwrap();
    assert!(p.well_fed && p.can_train && p.paused);
    assert_eq!(
        (p.remaining_moves, p.waiting_seconds, p.level),
        (Some(359000), 3590, 0)
    );
    shows(
        &game,
        &[
            ("남은 행동력 359000", "Moves left 359000"),
            ("3590.00s", "3590.00s"),
        ],
    );
    let mut game = reload(&game);
    game.key('Y').unwrap();
    shows(
        &game,
        &[
            ("훈련 성공", "Training succeeded"),
            ("최대 HP 36", "Max HP 36"),
        ],
    );
    assert_eq!(game.commands(), "_6+x_6+.");
    let game = reload(&game);
    let w = &game.mission.world;
    let p = w.pet_training_preview(Direction::East).unwrap();
    // Speed changes at minute boundaries. A pause must not repeat the
    // first ten seconds or discard progress when it crosses a boundary.
    let mut uninterrupted = Session::new(start.clone());
    uninterrupted.replay("_6+.").unwrap();
    assert_eq!(
        w.elapsed_moves(),
        uninterrupted.mission.world.elapsed_moves()
    );
    assert_eq!((p.level, p.max_hp, w.monsters()[0].hp), (1, 36, 20));
    assert!(!p.well_fed && !p.can_train);
    assert_eq!((p.remaining_moves, p.waiting_seconds), (None, 0));
    let mut direct = Session::new(start);
    direct.replay(game.commands()).unwrap();
    let (data, _) = populated_catalog();
    assert_eq!(
        checkpoint::encode(data, &direct).unwrap(),
        checkpoint::encode(data, &game).unwrap()
    );
}

/// An old campaign keeps its play command, and a wild dog never exposes
/// a training profile. Pressing + in either menu must leave time untouched.
#[test]
fn training_requires_both_a_pet_and_the_new_rules() {
    let old = pen_with(
        "train-old",
        Start {
            campaign_rules: CampaignRules::NativePetPlay,
            ..Start::default()
        },
        |_| {},
    );
    let wild = pen_with("train-wild", Start::default(), |save| {
        save["active_monsters"] =
            json!([{"typeid":"mon_dog","pos_abs":[3,2,0],"hp":20,"friendly":0}]);
    });
    for mut game in [old, wild] {
        game.replay("_6").unwrap();
        screens(&game, |lang, _| {
            assert!(!lang.actions(&game).1.iter().any(|(k, _)| *k == '+'))
        });
        assert!(game.key('+').is_err());
        assert_eq!(game.mobility.direction, Some(Direction::East));
        assert!(game.commands().is_empty());
        assert_eq!(game.mission.world.elapsed_moves(), 0);
    }
}
