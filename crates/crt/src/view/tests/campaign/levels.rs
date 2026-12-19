//! Use BN's shelter and tower entrances on the real mirrored valley plan.

use super::*;
use crt_core::overmap::Vertical;

fn stairs(dir: Vertical) -> Session<'static> {
    let mut game = campaign(None).mission;
    let (data, _) = populated_catalog();
    let home = Overmap::new(game.seed().unwrap());
    let map = home.generate_layered(data).unwrap();
    game.world = World::new(map, home.vertical_access(dir).unwrap()).unwrap();
    game.world.set_survivor(Survivor::new(data)).unwrap();
    Session::new(game)
}

/// A missing stair costs nothing and leaves a surface guide intact. Enter
/// the shelter, check its controls and return on the same paid key history.
#[test]
fn basement_stairs_clear_only_a_successful_route() {
    let mut game = stairs(Vertical::Down);
    let initial = game.mission.clone();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("[ 아래층으로", "[ downstairs")),
            "{screen}"
        );
    });
    game.key('g').unwrap();
    assert!(game.guide_exit.is_some());
    assert!(game.key(']').is_err());
    assert!(game.guide_exit.is_some());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    game.key('[').unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), 100);
    assert!(game.guide_exit.is_none());
    assert!(!game.guide);
    screens(&game, |lang, screen| {
        assert!(screen.contains("Z-1"), "{screen}");
        assert!(
            screen.contains(lang.text("] 위층으로", "] upstairs")),
            "{screen}"
        );
    });
    game.key('m').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("지상에서만", "Travel between regions on the surface.")),
            "{screen}"
        );
        assert!(
            !screen.contains(lang.text("출구 좌표", "Exit tile")),
            "{screen}"
        );
    });
    game.replay("mg]").unwrap();
    assert_eq!(game.mission.world.player(), initial.world.player());
    assert_eq!(game.commands(), "[]");
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert_eq!(replay.mission.world.elapsed_moves(), 200);
    assert_eq!(
        replay.mission.world.active_zone(),
        game.mission.world.active_zone()
    );
}

/// The exposed tower ends at its sixth floor. An extra ascent must
/// consume no time and the same keys must lead back to the valley.
#[test]
fn tower_keys_respect_the_real_upper_limit() {
    let mut game = stairs(Vertical::Up);
    let start = game.mission.world.player();
    game.replay("]]]]]]").unwrap();
    assert_eq!(game.mission.world.level_coord().unwrap().z, 6);
    assert!(game.key(']').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), 600);
    screens(&game, |_, screen| {
        assert!(screen.contains("Z+6"), "{screen}")
    });
    game.replay("[[[[[[").unwrap();
    assert_eq!(game.mission.world.player(), start);
    assert_eq!(game.mission.world.elapsed_moves(), 1200);
}

/// Pick a stair from the paused map, then walk back to its actual tile.
/// Both local translations must explain the final, separate ascent.
#[test]
fn stair_guide_shows_the_walk_and_stops_before_the_floor_change() {
    let mut run = stairs(Vertical::Down);
    run.key('[').unwrap();
    let landing = run.mission.world.player();
    run.replay("dddm").unwrap();
    assert_ne!(run.mission.world.player(), landing);
    let elapsed = run.mission.world.elapsed_moves();
    let commands = run.commands().to_owned();
    run.key('g').unwrap();
    assert_eq!(run.mode, Mode::Overmap);
    assert_eq!(run.guide_stair, Some(landing));
    assert!(run.key('>').is_err());
    screens(&run, |lang, screen| {
        assert!(
            screen.contains(lang.text("발견한 계단", "Known stairs")),
            "{screen}"
        );
        assert!(
            screen.contains(&format!(
                "* ↑ {} ({},{})",
                lang.text("계단", "Stairs"),
                landing.x,
                landing.y
            )),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("G 계단 순환", "G cycle stairs")),
            "{screen}"
        );
    });
    run.key('m').unwrap();
    assert!(run.key(']').is_err());
    assert_eq!(run.guide_stair, Some(landing));
    screens(&run, |lang, screen| {
        assert!(screen.contains(lang.text("도보", "Walk")), "{screen}");
        assert!(
            screen.contains(lang.text("> 자동 이동", "> auto-walk")),
            "{screen}"
        );
        assert!(screen.contains('•'), "{screen}");
    });
    assert_eq!(run.mission.world.elapsed_moves(), elapsed);
    assert_eq!(run.commands(), commands);
    run.key('>').unwrap();
    assert_eq!(run.mission.world.player(), landing);
    assert_eq!(run.mission.world.elevation(), -1);
    assert!(run.mission.world.elapsed_moves() > elapsed);
    screens(&run, |lang, screen| {
        assert!(
            screen.contains(lang.text("] 위층으로", "] upstairs")),
            "{screen}"
        )
    });
    run.key(']').unwrap();
    assert_eq!(run.mission.world.elevation(), 0);
    assert_eq!(run.guide_stair, None);
    assert!(!run.guide);
}

/// The last tower floor only has a downward ladder. Cycle it off,
/// reselect it and restart, then check the legacy non-surface controls.
#[test]
fn stair_guide_cycles_the_roof_without_changing_old_campaigns() {
    let mut run = stairs(Vertical::Up);
    run.replay("]]]]]]g").unwrap();
    assert_eq!(run.guide_stair, Some(run.mission.world.player()));
    run.key('m').unwrap();
    screens(&run, |lang, screen| {
        assert!(
            screen.contains(&format!("* ↓ {}", lang.text("계단", "Stairs"))),
            "{screen}"
        );
        assert!(screen.contains("Z+6"), "{screen}");
    });
    run.key('g').unwrap();
    assert_eq!(run.guide_stair, None);
    assert!(!run.guide);
    run.replay("gr").unwrap();
    assert!(run.guide_stair.is_none());
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    let mut old = stairs(Vertical::Down);
    old.mission.campaign.as_mut().unwrap().rules = crate::mission::CampaignRules::DialogueModifiers;
    old.replay("[gm").unwrap();
    assert!(old.guide_stair.is_none());
    assert!(old.key('g').is_err());
    assert_eq!(old.mission.world.elapsed_moves(), 100);
}
