//! Exercise the original subway, both elevator shafts and the glass chamber.
use super::*;

const JOB: &str = "MISSION_ROBOFAC_INTERCOM_4";
const FILE: &str = "physics_anomaly_epsilon";

fn start() -> (World<'static>, Building<'static>) {
    start_in(None)
}

fn start_in(wave: Option<crate::Wave>) -> (World<'static>, Building<'static>) {
    let d = data();
    let book = d.data.community_catalog().unwrap();
    assert!(book.with_lab_routes(JOB, None, d.data, d.maps, 42).is_err());
    assert!(book
        .with_anomaly(JOB, Some("science_rep"), d.data, d.maps, 42)
        .is_err());
    let (rules, owner) = book.with_anomaly(JOB, None, d.data, d.maps, 42).unwrap();
    assert_eq!(owner.as_deref(), Some("robofac_intercom"));
    let mut route = Building::mission_route(d.data, d.maps, &rules, JOB, 42).unwrap();
    assert_eq!(route.len(), 1);
    let mut w = base(&rules, owner.as_deref().unwrap());
    let mut profile = crate::character::CharacterProfile::valley(crate::Survivor::new(d.data), 1);
    profile.skills.insert("computer".into(), 10);
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(profile.survivor(d.data)).unwrap();
    w.enable_training(&profile).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_settlement(Default::default()).unwrap();
    w.enable_traps(42).unwrap();
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    (w, route.pop().unwrap())
}

fn clear_stairs(w: &mut World<'_>) {
    // The sewer population can completely fill the stairwell. Clear
    // both sets of stairs via the normal monster death and drop path.
    for i in (0..w.monsters().len()).rev() {
        let at = w.monsters()[i].position;
        if [Vertical::Down, Vertical::Up]
            .into_iter()
            .any(|d| d.available(w.map().at(at).unwrap()))
        {
            assert!(w.kill_monster(i));
        }
    }
}

fn unlock(w: &mut World<'_>, at: Point) {
    assert!(w.firebreak_console(at));
    approach(w, at);
    let before = w.elapsed_moves();
    assert!(w.unlock_firebreak(at).unwrap());
    assert!(w.elapsed_moves() > before);
}

/// With the rules for terminals a firebreak console has its own screen: the
/// key `z` no longer hacks it. Break the login of security 5, run the unlock
/// command and load the game again.
#[test]
fn anomaly_firebreak_is_hacked_from_its_screen() {
    let (initial, b) = start_in(Some(crate::Wave::CURRENT));
    let mut w = initial.clone();
    enter(&mut w, &b);
    for _ in 0..2 {
        clear_stairs(&mut w);
        change(&mut w, &b, Vertical::Down);
    }
    assert_eq!(w.elevation(), -2);
    let at = Point { x: 9, y: 131 };
    let door = Point { x: 11, y: 136 };
    approach(&mut w, at);
    assert!(!w.firebreak_console(at));
    assert!(w.unlock_firebreak(at).is_err());
    let view = w.terminal(at).unwrap();
    assert_eq!(view.security, 5);
    assert_eq!(view.login.unwrap().block, None);
    let option = view.commands[0].option;
    assert_eq!(
        w.hack_terminal(at).unwrap(),
        crate::HackReport::Passed(None)
    );
    w.run_terminal(at, option).unwrap();
    assert_eq!(w.map().at(door).unwrap().terrain.id, "t_door_metal_c");
    let w = reload(&w, &initial, &b);
    assert_eq!(w.terminal(at).unwrap().security, 0);
    assert_eq!(w.map().at(door).unwrap().terrain.id, "t_door_metal_c");
}

/// Trigger the four hidden pressure pads once, then use each lift in
/// both directions. Loading the lab cannot regenerate the file or coins.
#[test]
fn anomaly_shift_reveals_a_working_lift_and_a_single_procedure() {
    let (initial, b) = start();
    assert_eq!(
        b.elevations().collect::<Vec<_>>(),
        [-10, -6, -4, -3, -2, -1, 0]
    );
    assert_eq!(b.sections(0).unwrap()[0].map, "sub_station");
    assert_eq!(b.sections(-2).unwrap()[0].map, "underground_sub_station");
    assert_eq!(b.sections(-2).unwrap()[1].map, "microlab_sub_station");
    let mut w = initial.clone();
    enter(&mut w, &b);
    for _ in 0..4 {
        clear_stairs(&mut w);
        change(&mut w, &b, Vertical::Down);
        if w.elevation() == -2 {
            unlock(&mut w, Point { x: 9, y: 131 });
            assert_eq!(
                w.map().at(Point { x: 11, y: 136 }).unwrap().terrain.id,
                "t_door_metal_c"
            );
        }
    }
    assert_eq!(w.elevation(), -4);
    unlock(&mut w, Point { x: 14, y: 160 });
    unlock(&mut w, Point { x: 14, y: 40 });
    assert_eq!(
        w.map().at(Point { x: 11, y: 35 }).unwrap().terrain.id,
        "t_door_metal_c"
    );
    w.player = Point { x: 15, y: 10 };
    change(&mut w, &b, Vertical::Down);
    assert_eq!(w.elevation(), -6);
    assert!(b.can_travel(&w, Vertical::Up));
    assert!(!b.can_travel(&w, Vertical::Down));
    let mut w = reload(&w, &initial, &b);
    let lift = Point { x: 8, y: 85 };
    assert_eq!(w.map().at(lift).unwrap().terrain.id, "t_nether_glass_wall");
    let pad = Point { x: 11, y: 74 };
    w.player = Point { x: 11, y: 73 };
    assert!(w.map().standing_cost(w.player()).is_some());
    w.apply(Action::Step(Direction::South));
    assert_eq!(w.player(), pad);
    assert_eq!(
        w.trap_event().unwrap().id,
        "tr_microlab_portal_elevator_physics_shift"
    );
    let mut w = reload(&w, &initial, &b);
    assert_eq!(w.map().at(lift).unwrap().terrain.id, "t_elevator");
    assert!(w.map().route(pad, lift, w.distance).is_some());
    w.player = lift;
    assert!(!b.can_travel(&w, Vertical::Up));
    change(&mut w, &b, Vertical::Down);
    assert_eq!(w.elevation(), -10);
    assert_eq!(w.player(), Point { x: 8, y: 109 });
    let mut w = reload(&w, &initial, &b);
    assert!(w
        .monsters()
        .iter()
        .any(|m| m.kind.id() == "mon_anomaly_boss"));
    let documents = ground(&w, FILE);
    assert_eq!(documents.len(), 1);
    let (file, at) = documents[0];
    assert_eq!(at, Point { x: 14, y: 101 });
    assert!(Direction::ALL
        .into_iter()
        .filter_map(|d| at.neighbor(d))
        .any(|p| w.map().route(w.player(), p, w.distance).is_some()));
    approach(&mut w, at);
    assert!(matches!(
        w.apply(Action::Pickup(file)),
        Outcome::PickedUp(_)
    ));
    w.player = Point { x: 8, y: 109 };
    change(&mut w, &b, Vertical::Up);
    assert_eq!(w.player(), lift);
    let mut w = reload(&w, &initial, &b);
    change(&mut w, &b, Vertical::Down);
    assert!(ground(&w, FILE).is_empty());
    change(&mut w, &b, Vertical::Up);
    w.player = Point { x: 15, y: 10 };
    change(&mut w, &b, Vertical::Up);
    assert_eq!(w.elevation(), -4);
    for _ in 0..4 {
        clear_stairs(&mut w);
        change(&mut w, &b, Vertical::Up);
    }
    w.enter_zone("valley", None).unwrap();
    w.populate_residents(None, 42).unwrap();
    let result = w.interact_npc(1, report()).unwrap();
    assert_eq!(result.completed.as_deref(), Some(JOB));
    assert_eq!(w.npc(1).unwrap().credit, 1000);
    assert_eq!(ground(&w, "RobofacCoin").len(), 4);
    assert!(w.instance(file).is_none());
    let mut w = reload(&w, &initial, &b);
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(ground(&w, "RobofacCoin").len(), 4);
}
