//! Exercise a real imported pet and the separate friendly-drone menu.
use super::leash::{pen_with, reload};
use super::*;
use crate::{checkpoint, mission::CampaignRules};
use crt_core::Direction;
use serde_json::json;

fn companions(name: &str) -> Session<'static> {
    pen_with(name, Start::default(), |save| {
        let monsters = save["active_monsters"].as_array_mut().unwrap();
        monsters.push(json!({"typeid":"mon_manhack","pos_abs":[2,1,0],"friendly":-1,"hp":8,"unique_name":"Scout"}));
        monsters.push(json!({"typeid":"mon_manhack","pos_abs":[3,1,0],"friendly":-1,"hp":8,"unique_name":"Echo"}));
    })
}

fn commands(s: &Session, rename: bool, order: bool) {
    screens(s, |lang, screen| {
        let (context, actions) = lang.actions(s);
        assert!(context);
        for (key, expected) in [('n', rename), ('o', order)] {
            assert_eq!(
                actions.iter().any(|&(c, _)| c == key),
                expected,
                "{actions:?}\n{screen}"
            );
        }
        assert!(!screen.contains("_6z"));
    });
}

/// Mix uppercase shortcuts, Hangul, a space and backspace. Save inside
/// the editor, then compare a fresh replay with the committed checkpoint.
#[test]
fn a_name_is_text_even_when_it_contains_restart_or_quit() {
    let mut s = companions("edit");
    let initial = s.mission.clone();
    s.replay("_6]").unwrap();
    commands(&s, true, false);
    shows(&s, &[("N 이름 바꾸기", "N Rename")]);
    s.replay("nQRP 온별").unwrap();
    shows(
        &s,
        &[
            ("Juniper", "Juniper"),
            ("QRP 온별", "QRP 온별"),
            ("8/20", "8/20"),
        ],
    );
    commands(&s, false, false);
    assert!(s.commands().is_empty());
    let mut s = reload(&s);
    assert!(s.editing());
    s.replay("\u{8}빛.").unwrap();
    shows(&s, &[("이름을 바꿨습니다.", "Name changed.")]);
    assert!(!s.editing());
    assert!(s.commands().is_ascii());
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    let mut replay = Session::new(initial);
    replay.replay(s.commands()).unwrap();
    let (data, _) = populated_catalog();
    assert_eq!(
        checkpoint::encode(data, &replay).unwrap(),
        checkpoint::encode(data, &s).unwrap()
    );
    let mut s = reload(&s);
    shows(&s, &[("이름을 바꿨습니다.", "Name changed.")]);
    s.replay("_6").unwrap();
    shows(&s, &[("QRP 온빛", "QRP 온빛")]);
    let world = &s.mission.world;
    let dog = s.mobility.pet_target(world).unwrap();
    assert_eq!(world.mission_monster_name(dog), Some("Juniper"));
    assert_eq!(dog.pet_nickname(), Some("QRP 온빛"));
    s.replay("nJuniper._6").unwrap();
    assert_eq!(
        s.mobility
            .pet_target(&s.mission.world)
            .unwrap()
            .pet_nickname(),
        None
    );
}

/// A cancelled edit must keep both the selected pet and the second rope.
/// Count columns instead of bytes, including at the last Korean character.
#[test]
fn cancelling_a_full_name_keeps_the_same_rope_and_direction() {
    let mut s = companions("cancel");
    s.replay("_6]").unwrap();
    let before = s.mobility.clone();
    for name in ["가나다라마바사아자차", "ABCDEFGHIJKLMNOPQRST"] {
        s.replay(&format!("n{name}")).unwrap();
        assert!(s.key('x').is_err());
        assert!(s.key('한').is_err());
        shows(&s, &[(name, name), ("20/20", "20/20")]);
        s.key('\u{1b}').unwrap();
        assert_eq!(s.mobility, before);
        shows(
            &s,
            &[
                ("Juniper", "Juniper"),
                ("#3 rope_6_plastic", "#3 rope_6_plastic"),
            ],
        );
    }
    s.replay("n.n   .").unwrap();
    assert_eq!(s.mobility, before);
    assert!(s.commands().is_empty());
    let mut invalid = before.clone();
    for name in ["a\n", "name.", "가나다라마바사아자차카"] {
        invalid.pet_name = Some(name.into());
        assert!(!invalid.valid(&s.mission, s.mode));
    }
    invalid.pet_name = Some("ok".into());
    invalid.direction = None;
    invalid.rope = None;
    assert!(!invalid.valid(&s.mission, s.mode));
    s.replay("4").unwrap();
    assert!(s.key('o').is_err());
    shows(
        &s,
        &[
            ("N 이름 바꾸기", "N Rename"),
            ("현재 위치와 자세", "Cannot do that"),
        ],
    );
}

/// Only the selected drone should stop fighting. Renaming it must keep
/// the order, and a friendly dog without a leash can still be named.
#[test]
fn individual_orders_survive_renaming_and_do_not_call_other_companions() {
    let mut s = companions("drones");
    s.replay("_2").unwrap();
    commands(&s, true, false);
    assert!(s.key('o').is_err());
    s.replay("nWillow._2").unwrap();
    shows(&s, &[("Willow", "Willow")]);
    s.key('8').unwrap();
    commands(&s, true, true);
    shows(
        &s,
        &[("Scout", "Scout"), ("O 전투 중단", "O Ignore enemies")],
    );
    s.key('o').unwrap();
    shows(
        &s,
        &[("전투 중단을 명령했습니다.", "Ordered to ignore enemies.")],
    );
    s.replay("_8nQuartz.").unwrap();
    let mut s = reload(&s);
    s.replay("_8").unwrap();
    shows(
        &s,
        &[("Quartz", "Quartz"), ("O 전투 재개", "O Engage enemies")],
    );
    let world = &s.mission.world;
    assert!(s.mobility.pet_target(world).unwrap().is_docile());
    assert_eq!(world.monsters().iter().filter(|m| m.is_docile()).count(), 1);
    s.key('o').unwrap();
    shows(
        &s,
        &[("전투 재개를 명령했습니다.", "Ordered to engage enemies.")],
    );
    let s = reload(&s);
    assert!(!s.mission.world.monsters().iter().any(|m| m.is_docile()));
    assert_eq!(s.mission.world.elapsed_moves(), 0);
}

/// Malformed names must not execute a trailing command. Old games retain
/// the leash menu and cannot accept any of the new name or order keys.
#[test]
fn invalid_histories_and_old_campaigns_cannot_commit_a_name() {
    let mut s = companions("malformed");
    s.replay("_6").unwrap();
    for keys in ["z.", "z1.", "zff.", "z20.", "z1b.", "z2e.", "z41r.", "z41"] {
        assert!(s.replay(keys).is_err(), "{keys}");
        assert_eq!(s.mobility.direction, Some(Direction::East));
        assert!(!s.editing());
        assert!(s.commands().is_empty());
    }
    let mut s = pen_with(
        "old-orders",
        Start {
            campaign_rules: CampaignRules::NativePetLeashes,
            ..Start::default()
        },
        |_| {},
    );
    s.replay("_6").unwrap();
    commands(&s, false, false);
    for keys in ["n", "o", "z41."] {
        assert!(s.replay(keys).is_err());
    }
    assert!(s.commands().is_empty());
    s.key('j').unwrap();
    assert_eq!(s.commands(), "_6j");
}
