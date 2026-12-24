//! Exercise the lamp, noise and sensory readouts through campaign keys.

use super::*;
use crate::mission::CampaignRules;

/// Switching the light and shouting both spend one second. The paused
/// clock panel must report the local readings without draining the lamp.
#[test]
fn the_lamp_and_shout_update_the_hud_and_rest_panel() {
    let mut game = campaign(None);
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("[^] 손전등 끔 10000s", "[^] Lamp off 10000s")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("[&] 외침  소음 0", "[&] Shout  Noise 0")),
            "{screen}"
        );
    });
    game.key('^').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("[^] 손전등 켬 9999s", "[^] Lamp on 9999s")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("손전등을 켰습니다.", "Flashlight on.")),
            "{screen}"
        );
    });
    game.key('&').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("크게 소리쳤습니다.", "You shouted.")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("소음 80", "Noise 80")),
            "{screen}"
        );
    });
    game.key('~').unwrap();
    screens(&game, |lang, screen| {
        for (ko, en) in [
            ("현 위치 광량 255", "Local light 255"),
            ("소음 80", "Noise 80"),
            ("냄새 160", "Scent 160"),
        ] {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
    });
    assert_eq!(game.mission.world.lamp_seconds(), 9998);
    game.key('1').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("손전등 켬 9938s", "Lamp on 9938s")),
            "{screen}"
        );
        assert!(screen.contains(lang.text("소음 0", "Noise 0")), "{screen}");
    });
    game.key('^').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("손전등 끔 9938s", "Lamp off 9938s")),
            "{screen}"
        );
    });
}

/// Leave the lamp running through an eight-hour wait. A spent reserve
/// must explain the required replacement instead of showing a lit lamp.
#[test]
fn an_empty_lamp_prompts_for_a_light_cell() {
    let mut game = pinned_campaign(None);
    game.replay("^~8").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("[^] 소형 전지 필요", "[^] Need light cell")),
            "{screen}"
        );
    });
}

/// The previous rules already have hunger and sleep. Restoring them
/// retains those controls without adding a lamp, noise or map memory.
#[test]
fn provision_campaigns_have_no_sensory_controls() {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::Provisions,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    for keys in ["", "~z"] {
        game.replay(keys).unwrap();
        screens(&game, |lang, screen| {
            assert!(screen.contains("17400 kcal"), "{screen}");
            for label in ["[^]", "[&]", lang.text("냄새", "Scent")] {
                assert!(!screen.contains(label), "{screen}");
            }
        });
    }
}
