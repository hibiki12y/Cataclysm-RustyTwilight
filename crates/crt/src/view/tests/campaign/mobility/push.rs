//! Push a companion through the normal movement menu, including on reload.
use super::leash::{pen_with, reload};
use super::*;
use crate::{checkpoint, mission::CampaignRules};
use crt_core::Direction;
use serde_json::json;

fn push_hint(game: &Session, available: bool) {
    screens(game, |lang, screen| {
        let (_, actions) = lang.actions(game);
        assert_eq!(
            actions.iter().any(|&(key, _)| key == '>'),
            available,
            "{actions:?}\n{screen}"
        );
        assert_eq!(
            screen.contains(lang.text("> 밀치기", "> Push away")),
            available,
            "{screen}"
        );
        assert!(screen.contains(lang.text("P 저장", "P save")), "{screen}");
    });
}

/// Selecting a rope must not influence the push. Keep the actual target
/// and the paid command when resuming with the direction already selected.
#[test]
fn push_resumes_with_the_selected_dog_and_replays_in_one_step() {
    let mut s = pen_with("push-east", Start::default(), |_| {});
    let initial = s.mission.clone();
    let player = initial.world.player();
    let from = player.neighbor(Direction::East).unwrap();
    let to = from.neighbor(Direction::East).unwrap();
    s.replay("_6]").unwrap();
    push_hint(&s, true);
    shows(
        &s,
        &[
            ("N 이름 바꾸기", "N Rename"),
            ("Y 놀아주기", "Y Play"),
            ("W 먹이 선택", "W Choose food"),
            ("#3 short plastic rope", "#3 short plastic rope"),
        ],
    );
    let mut s = reload(&s);
    s.key('>').unwrap();
    shows(&s, &[("한 칸 밀어냈습니다.", "Pushed one tile away.")]);
    assert_eq!(s.commands(), "_6>");
    let w = &s.mission.world;
    assert_eq!(w.player(), player);
    assert_eq!(w.elapsed_moves(), 30);
    assert!(w.animal_at(from).is_none());
    let dog = w.animal_at(to).unwrap();
    assert_eq!(w.pet_display_name(dog), Some("Juniper"));
    assert_eq!(dog.hp, 20);
    let mut direct = Session::new(initial);
    direct.replay(s.commands()).unwrap();
    let (data, _) = populated_catalog();
    assert_eq!(
        checkpoint::encode(data, &direct).unwrap(),
        checkpoint::encode(data, &s).unwrap()
    );
    let mut s = reload(&s);
    s.replay("_6").unwrap();
    push_hint(&s, false);
    assert!(s.key('>').is_err());
    assert_eq!(s.commands(), "_6>");
    assert_eq!(s.mission.world.elapsed_moves(), 30);
}

/// A second companion blocks the destination. The attempt costs thirty
/// moves and must leave both animals in place without harming either one.
#[test]
fn a_blocked_pet_push_spends_time_and_preserves_both_companions() {
    let mut s = pen_with("push-busy", Start::default(), |save| {
        save["active_monsters"][1]["pos_abs"] = json!([4, 2, 0]);
    });
    let before = s
        .mission
        .world
        .monsters()
        .iter()
        .map(|m| (m.hp, m.position))
        .collect::<Vec<_>>();
    s.replay("_6").unwrap();
    push_hint(&s, true);
    s.key('>').unwrap();
    shows(
        &s,
        &[(
            "밀었지만 움직이지 않았습니다.",
            "Pushed, but it stayed in place.",
        )],
    );
    let s = reload(&s);
    assert_eq!(s.commands(), "_6>");
    assert_eq!(s.mission.world.elapsed_moves(), 30);
    assert_eq!(
        before,
        s.mission
            .world
            .monsters()
            .iter()
            .map(|m| (m.hp, m.position))
            .collect::<Vec<_>>()
    );
}

/// The separate friendly-monster menu also offers a diagonal push. A
/// hostile or a companion from an older campaign must never spend time.
#[test]
fn a_friendly_drone_can_be_pushed_diagonally_under_the_new_rules() {
    for (name, rules, friendly, available) in [
        ("push-drone", CampaignRules::NativePetPush, true, true),
        ("push-hostile", CampaignRules::NativePetPush, false, false),
        (
            "push-legacy",
            CampaignRules::NativeMountedCombat,
            true,
            false,
        ),
    ] {
        let mut s = pen_with(
            name,
            Start {
                campaign_rules: rules,
                ..Start::default()
            },
            |save| {
                save["active_monsters"] = json!([{
                    "typeid":"mon_manhack","unique_name":"Scout","hp":8,"speed":100,
                    "friendly": if friendly {-1} else {0},"pos_abs":[3,3,0]
                }]);
            },
        );
        s.replay("_3").unwrap();
        let mut s = reload(&s);
        push_hint(&s, available);
        let start = s.mission.world.monsters()[0].position;
        if available {
            s.key('>').unwrap();
            let s = reload(&s);
            assert_eq!(
                s.mission.world.monsters()[0].position,
                start.neighbor(Direction::SouthEast).unwrap()
            );
            assert_eq!(s.commands(), "_3>");
            assert_eq!(s.mission.world.elapsed_moves(), 30);
        } else {
            assert!(s.key('>').is_err());
            assert_eq!(s.mission.world.monsters()[0].position, start);
            assert!(s.commands().is_empty());
            assert_eq!(s.mission.world.elapsed_moves(), 0);
        }
    }
}

/// Submenus keep the selected direction, but their keys apply only to
/// the current edit or offer. Closing each must bring the push action back.
#[test]
fn a_nested_companion_menu_cannot_push_the_selected_dog() {
    let mut game = pen_with("push-submenu", Start::default(), |_| {});
    game.replay("_6").unwrap();
    let start = game.mission.world.monsters()[0].position;
    for key in ['n', 'a', 'i', 'w', 'y', '+'] {
        assert!(game.mobility.can_push(&game.mission.world));
        game.key(key).unwrap();
        assert!(!game.mobility.can_push(&game.mission.world), "{key}");
        screens(&game, |lang, screen| {
            assert!(
                !lang.actions(&game).1.iter().any(|&(c, _)| c == '>'),
                "{key} {screen}"
            );
        });
        if key == 'n' {
            game.key('>').unwrap();
            assert_eq!(game.mobility.pet_name.as_deref(), Some(">"));
        } else {
            assert!(game.key('>').is_err(), "{key}");
        }
        game.key('\u{1b}').unwrap();
        assert!(game.commands().is_empty());
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        assert_eq!(game.mission.world.monsters()[0].position, start);
    }
    push_hint(&game, true);
}

/// A key, a click on the pet and a walk to a square behind it all have to
/// leave the pet alone. Take the first dog of the pen only, compare its health
/// after each way, and read BN's line in both languages.
#[test]
fn no_way_of_walking_hits_a_pet() {
    use crate::client::{
        pointer::{click, Act},
        walk::Walk,
        Button, Command,
    };
    let start = pen_with("walk-into-pet", Start::default(), |save| {
        save["active_monsters"].as_array_mut().unwrap().truncate(1);
    });
    let here = start.mission.world.player();
    let there = here.neighbor(Direction::East).unwrap();
    let behind = there.neighbor(Direction::East).unwrap();
    let dog = |s: &Session| {
        let [dog] = s.mission.world.monsters() else {
            panic!("one dog")
        };
        assert_eq!(dog.hp, 20);
        assert_ne!(dog.position, s.mission.world.player());
        dog.position
    };

    let act = click(&start, None, there, Button::Primary);
    assert_eq!(act, Some(Act::Command(Command::Key { key: '6' })));
    let mut s = Session::new(start.mission.clone());
    s.key('6').unwrap();
    assert_eq!(s.mission.world.player(), there);
    assert_eq!(dog(&s), here);
    for (language, head, tail) in [
        (Language::Ko, "", "와(과) 자리를 바꾸었습니다."),
        (Language::En, "You displace the ", "."),
    ] {
        let species = language.monster_name_by_id(s.mission.world.map().catalog(), "mon_dog");
        let line = format!("{head}{species}: Juniper{tail}");
        let told = s.visible_messages();
        let told: Vec<_> = told.map(|(_, e)| e.message.text(language)).collect();
        assert!(told.contains(&line.as_str()), "{line} {told:?}");
    }
    dog(&reload(&s));

    for target in [there, behind] {
        let mut s = Session::new(start.mission.clone());
        let mut walk = Walk::plan(&s, target).unwrap();
        while let Some(key) = walk.next(&s) {
            s.key(key).unwrap();
            dog(&s);
            if !walk.advance(&s) {
                break;
            }
        }
        assert_eq!(s.mission.world.player(), target);
    }
}
