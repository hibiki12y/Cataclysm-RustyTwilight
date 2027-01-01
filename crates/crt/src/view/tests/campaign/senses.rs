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

/// A gracken beside a watched survivor must stop the first step before it
/// can attack. Import the same room without the effect and with a zombie,
/// then reload each just before moving through the normal client.
#[test]
fn safe_mode_and_nearby_agree_on_a_watching_gracken() {
    use super::mobility::leash::{pen_with, reload};
    use crate::{
        client::{status::Status, tests::Table, Command, Input},
        view::snapshot::Snapshot,
    };
    use serde_json::json;

    for (case, kind, watched, expected) in [
        ("watch", "mon_gracke", true, "hostile"),
        ("calm", "mon_gracke", false, "neutral"),
        ("zombie", "mon_zombie", true, "hostile"),
        ("friend", "mon_gracke", true, "friendly"),
        ("older", "mon_gracke", true, "neutral"),
    ] {
        let mut start = Start::default();
        if case == "older" {
            start.campaign_rules =
                CampaignRules::Wave(crt_core::Wave::of_release("0.274.0").unwrap());
        }
        let mut game = pen_with(case, start, |raw| {
            if watched {
                raw["player"]["effects"]["attention"]["12"] = json!({
                    "bp":"num_bp", "eff_type":"attention", "duration":3600, "intensity":1
                });
            }
            let hp = if kind == "mon_zombie" { 80 } else { 100 };
            raw["active_monsters"] = json!([{"typeid":kind, "pos_abs":[3,2,0], "hp":hp}]);
            if case == "friend" {
                raw["active_monsters"][0]["friendly"] = json!(-1);
            }
        });
        let mut table = Table::new(&game);
        table.done(
            Command::Panel {
                id: "safe_mode".into(),
            },
            &mut game,
        );
        table.press(Input::Char('t'), &mut game);
        table.press(Input::Esc, &mut game);
        let mut game = reload(&game);
        let before = game.mission.world.player();
        let injuries = game.mission.world.injuries().unwrap().clone();
        let nearby = |s: &Session, lang| {
            let snap = Snapshot::new(s, Status::default(), lang);
            let actor = &snap.nearby[0];
            assert_eq!(
                (actor.attitude, actor.watches),
                (expected, Some(expected)),
                "{case}"
            );
            actor.name.clone()
        };
        let mut languages = crate::translate::Languages::new(std::path::Path::new(""), None);
        languages.enable_names_of(&game.mission);
        let (korean, _) = languages.open(Language::Ko.locale());
        let names = [Language::En, korean].map(|lang| (lang, nearby(&game, lang)));
        if case == "watch" {
            assert_eq!(names[1].1, "그라켄");
        }
        crate::translate::Tongue::with_message_korean(korean, || {
            table.press(Input::Char('2'), &mut game);
        });
        let world = &game.mission.world;
        if expected == "hostile" {
            assert_eq!(world.player(), before, "{case}");
            assert_eq!(world.elapsed_moves(), 0, "{case}");
            assert_eq!(world.injuries(), Some(&injuries), "{case}");
            assert_eq!(
                world
                    .native_modifiers()
                    .find(|m| m.id == "attention")
                    .unwrap()
                    .remaining_moves,
                360_000
            );
            for (lang, name) in names {
                assert_eq!(nearby(&game, lang), name);
                let ko = format!("안전모드: {name} 발견!");
                let en = format!("Safe mode: spotted {name}!");
                let warning = lang.text(&ko, &en);
                assert!(frame(&game, lang).contains(warning));
                let web = Snapshot::for_web(&game, Status::default(), lang);
                assert!(web.hud.reported);
                assert_eq!(web.messages.last().unwrap().text, warning);
                assert_eq!(
                    crate::view::screen::plain(web.screen.notice.as_ref().unwrap()).trim(),
                    warning
                );
            }
            assert_eq!(reload(&game).history, game.history);
        } else {
            assert_eq!(world.player().x, before.x);
            assert_eq!(world.player().y, before.y + 1);
            assert_eq!(world.elapsed_moves(), 100);
            if case == "older" {
                assert!(world.damage_taken() > 0);
            } else {
                assert_eq!(world.injuries(), Some(&injuries), "{case}");
            }
        }
    }
}
