//! Report the real job before operating either of the two garage handles.
use super::*;
use crate::community::WinchResult::*;

fn point(w: &World<'_>, x: u16, y: u16) -> Point {
    w.map()
        .section
        .as_ref()
        .unwrap()
        .translate(Point { x, y })
        .unwrap()
}

fn ready() -> (World<'static>, Vec<Area>, World<'static>) {
    ready_with(|_| ())
}

fn ready_with(rules: fn(&mut World<'_>)) -> (World<'static>, Vec<Area>, World<'static>) {
    let (mut initial, route) = setup(JOB);
    rules(&mut initial);
    initial.enable_settlement(Default::default()).unwrap();
    initial
        .enable_vehicles(data().data.vehicle_catalog().unwrap(), Default::default())
        .unwrap();
    let mut w = initial.clone();
    let paper = receive(&mut w, &route);
    assert!(matches!(
        w.apply(Action::Pickup(paper)),
        Outcome::PickedUp(_)
    ));
    visit(&mut w, &route, 1);
    let control = point(&w, 17, 1);
    approach(&mut w, control);
    let moves = w.elapsed_moves();
    assert!(!w.ranch_winch(control));
    assert!(w.operate_ranch_winch(control).is_err());
    assert_eq!(w.elapsed_moves(), moves);
    w.enter_zone("valley", None).unwrap();
    w.interact_npc(1, report()).unwrap();
    visit(&mut w, &route, 1);
    w.player = point(&w, 16, 1);
    (initial, route, w)
}

fn panels(w: &World<'_>, open: bool) {
    assert_eq!(w.ranch_gate_open(), Some(open));
    for x in 7..17 {
        let p = point(w, x, 2);
        assert_eq!(
            w.map().at(p).unwrap().terrain.id,
            if open {
                "t_thconc_floor"
            } else {
                "t_door_metal_locked"
            }
        );
        assert_eq!(w.map().standing_cost(p).is_some(), open);
    }
}

/// Open from outside, restore the parked map and close from inside. A
/// loose tool should move off the closing shutter with the same identity.
#[test]
fn ranch_winch_controls_share_the_original_ten_panels() {
    let (initial, route, mut w) = ready();
    let outside = point(&w, 17, 1);
    let inside = point(&w, 17, 3);
    panels(&w, false);
    assert!(w.operate_ranch_winch(inside).is_err());
    let before = w.elapsed_moves();
    assert_eq!(w.operate_ranch_winch(outside).unwrap(), Opened);
    assert_eq!(w.elapsed_moves() - before, 1800);
    panels(&w, true);
    assert!(w.walking_route(point(&w, 16, 3)).is_some());
    let p = point(&w, 12, 2);
    w.place_item_by_id(p, "hammer", 1).unwrap();
    let id = w
        .instances()
        .find(|i| i.position == Some(p) && w.item_id(i.kind) == "hammer")
        .unwrap()
        .id;
    visit(&mut w, &route, 0);
    let mut w = resume(&w, &route, &initial);
    visit(&mut w, &route, 1);
    panels(&w, true);
    w.player = point(&w, 16, 3);
    assert_eq!(w.operate_ranch_winch(inside).unwrap(), Closed);
    let w = resume(&w, &route, &initial);
    panels(&w, false);
    let moved = w.instance(id).unwrap().position.unwrap();
    assert_ne!(p, moved);
    assert!(w.map().standing_cost(moved).is_some());
    assert_eq!(w.item_id(w.instance(id).unwrap().kind), "hammer");
}

/// Replay the same open garage with a vehicle, resident and survivor
/// in the opening. Never save a living actor inside an impassable panel.
#[test]
fn ranch_winch_handles_vehicle_resident_and_player_impacts() {
    let (initial, route, mut w) = ready();
    let at = point(&w, 17, 1);
    let aisle = point(&w, 12, 2);
    assert_eq!(w.operate_ranch_winch(at).unwrap(), Opened);
    let mut jammed = w.clone();
    let mut cell = jammed.map().at(aisle).unwrap();
    cell.furniture = Some(data().data.furniture("f_chair").unwrap());
    jammed.edit_site(aisle, cell);
    let before = jammed.elapsed_moves();
    assert_eq!(jammed.operate_ranch_winch(at).unwrap(), Blocked);
    assert_eq!(jammed.elapsed_moves() - before, 1800);
    let jammed = resume(&jammed, &route, &initial);
    assert_eq!(
        jammed.map().at(aisle).unwrap().furniture.unwrap().id,
        "f_chair"
    );
    assert_eq!(jammed.ranch_gate_open(), Some(true));
    let mut bike = w.clone();
    let id = bike
        .spawn_vehicle("bicycle", aisle, Direction::East, 0)
        .unwrap();
    let hp = |w: &World<'_>| {
        w.vehicle(id)
            .unwrap()
            .parts
            .iter()
            .map(|p| u32::from(p.hp))
            .sum::<u32>()
    };
    let before = hp(&bike);
    assert_eq!(bike.operate_ranch_winch(at).unwrap(), Blocked);
    let bike = resume(&bike, &route, &initial);
    assert!(hp(&bike) < before);
    panels(&bike, true);

    let mut npc = w.clone();
    let resident = npc.spawn_npc("ranch_construction_1", aisle).unwrap();
    let hp = npc.npc(resident).unwrap().hp;
    assert_eq!(npc.operate_ranch_winch(at).unwrap(), Closed);
    let npc = resume(&npc, &route, &initial);
    let n = npc.npc(resident).unwrap();
    assert_eq!(n.hp, hp - 40);
    assert_ne!(n.position, aisle);
    assert!(npc.map().standing_cost(n.position).is_some());

    w.player = point(&w, 16, 2);
    let hp = w.hp();
    assert_eq!(w.operate_ranch_winch(at).unwrap(), Closed);
    let w = resume(&w, &route, &initial);
    assert_eq!(w.hp(), hp - 40);
    assert!(w.map().standing_cost(w.player()).is_some());
    panels(&w, false);
}

/// A nearby attack stops a long winch action before any terrain changes.
/// The time already spent remains charged to the survivor.
#[test]
fn ranch_winch_interrupts_before_moving_the_door() {
    let (_, _, mut w) = ready();
    let at = point(&w, 17, 1);
    let enemy = point(&w, 15, 1);
    w.spawn_enemy(enemy, crate::ZombieKind::Basic).unwrap();
    let before = w.elapsed_moves();
    assert_eq!(w.operate_ranch_winch(at).unwrap(), Interrupted);
    assert!((1..1800).contains(&(w.elapsed_moves() - before)));
    panels(&w, false);
}

/// The shutters crush a boomer, and the burst staggers a creature onto a
/// panel that was already clear. The panels then stay open: closed, they
/// would hold a living creature. Without such a creature they close. The
/// start time decides who staggers where.
#[test]
fn ranch_winch_jams_when_a_burst_pushes_somebody_under_it() {
    let (_, _, mut w) = ready_with(|w| {
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        if w.lifecycle.is_none() {
            w.enable_lifecycle(5).unwrap();
        }
        w.enable_death_effects().unwrap();
    });
    let at = point(&w, 17, 1);
    assert_eq!(w.operate_ranch_winch(at).unwrap(), Opened);
    // Closer enemies would interrupt the work.
    let boomer = point(&w, 9, 2);
    w.spawn_monster(boomer, "mon_boomer").unwrap();
    for x in 8..11 {
        w.spawn_monster(point(&w, x, 1), "mon_zombie").unwrap();
    }
    for m in &mut w.zombies {
        m.charge_moves(100_000);
    }
    let mut results = [0; 2];
    for wait in 0..60 {
        let mut w = w.clone();
        w.elapsed_moves += wait;
        let kills = w.kills();
        let result = w.operate_ranch_winch(at).unwrap();
        assert_eq!(w.kills(), kills + 1, "{result:?}");
        let under = |m: &crate::Monster<'_>| (7..17).any(|x| m.position == point(&w, x, 2));
        let jammed = w.zombies.iter().any(under);
        assert_eq!(result, if jammed { Blocked } else { Closed }, "{wait}");
        panels(&w, jammed);
        results[usize::from(jammed)] += 1;
    }
    assert!(results.iter().all(|&n| n > 0), "{results:?}");
}

/// The time of the work is over when the shutters come down. They crush a
/// resident who still has bile in the eyes, and no later turn could wipe it
/// off before the game is saved. The dead must not keep it, or the save does
/// not load.
#[test]
fn ranch_winch_leaves_no_bile_on_a_crushed_resident() {
    use crate::CombatCondition::*;
    let (initial, route, mut w) = ready_with(|w| {
        w.enable_wave(crate::Wave::CURRENT).unwrap();
    });
    let at = point(&w, 17, 1);
    assert_eq!(w.operate_ranch_winch(at).unwrap(), Opened);
    let under = point(&w, 10, 2);
    let id = w.spawn_npc("ranch_construction_1", under).unwrap();
    w.npc_mut(id).hp = 30;
    w.soil_resident(id, Blinded);
    w.soil_resident(id, Glowing);
    let mut w = resume(&w, &route, &initial);
    assert_eq!(w.resident_conditions(id).len(), 2);
    assert_eq!(w.operate_ranch_winch(at).unwrap(), Closed);
    assert!(!w.npc(id).unwrap().alive());
    let w = resume(&w, &route, &initial);
    assert!(w.resident_conditions(id).is_empty());
    panels(&w, false);
}

/// The shutters crush a resident after the time of the work is over, so no
/// clock runs afterwards. The open talk and the accepted job end with the
/// death, else the save does not load. The same holds when a jam leaves the
/// panels open and when the survivor dies under the shutters too.
#[test]
fn ranch_winch_ends_the_talk_and_job_of_a_crushed_resident() {
    use crate::community::{NpcAction, QuestStatus};
    let (initial, route, mut w) = ready_with(|w| {
        w.enable_wave(crate::Wave::CURRENT).unwrap();
    });
    let at = point(&w, 17, 1);
    assert_eq!(w.operate_ranch_winch(at).unwrap(), Opened);
    let under = point(&w, 15, 2);
    let id = w.spawn_npc("ranch_scavenger_1", under).unwrap();
    w.interact_npc(id, NpcAction::Accept).unwrap();
    w.interact_npc(id, NpcAction::Open).unwrap();
    assert!(w.conversation(id).is_some());
    w.npc_mut(id).hp = 30;
    let w = resume(&w, &route, &initial);
    for (jam, dies, result) in [
        (false, false, Closed),
        (true, false, Blocked),
        (false, true, Blocked),
    ] {
        let mut w = w.clone();
        if jam {
            let aisle = point(&w, 8, 2);
            let mut cell = w.map().at(aisle).unwrap();
            cell.furniture = Some(data().data.furniture("f_chair").unwrap());
            w.edit_site(aisle, cell);
        }
        if dies {
            w.player = point(&w, 16, 2);
            w.hp = 30;
        }
        assert_eq!(w.operate_ranch_winch(at).unwrap(), result);
        assert_eq!(w.hp() == 0, dies);
        assert!(!w.npc(id).unwrap().alive());
        let w = resume(&w, &route, &initial);
        assert!(w.conversation(id).is_none());
        let job = w.npc(id).unwrap().quest.as_ref().unwrap();
        assert_eq!(job.status, QuestStatus::Failed);
    }
}

/// What: a disturbed winch goes on after the answer `No` and needs 18 seconds
/// in all, and a game of 0.215.0 keeps nothing of it.
/// Why: the work began afresh each time, so an enemy in sight kept the door
/// shut for good.
/// How: put an enemy that never moves in sight and answer until the end.
#[test]
fn a_disturbed_winch_goes_on_where_it_stopped() {
    let (_, _, w) = ready_with(|w| w.enable_wave(crate::Wave::CURRENT).unwrap());
    let outside = point(&w, 17, 1);
    let watched = |mut w: World<'static>| {
        let at = (0..24)
            .flat_map(|x| (0..24).map(move |y| (x, y)))
            .map(|(x, y)| point(&w, x, y))
            .find(|&at| {
                let from = w.player();
                let far = from.x.abs_diff(at.x).max(from.y.abs_diff(at.y));
                (3..=5).contains(&far) && w.can_see(at) && w.map().standing_cost(at).is_some()
            });
        w.spawn_monster(at.unwrap(), "debug_mon").unwrap();
        w
    };
    let mut w = watched(w);
    let before = w.elapsed_moves();
    let mut result = w.operate_ranch_winch(outside).unwrap();
    let mut stops = 0;
    while let Some(rest) = w.take_disturbed() {
        assert_eq!(result, Interrupted);
        panels(&w, false);
        stops += 1;
        result = w.winch_on(&rest).unwrap();
    }
    assert!(stops > 0);
    assert_eq!(result, Opened);
    assert_eq!(w.elapsed_moves() - before, 1800);
    panels(&w, true);

    let old = |w: &mut World<'_>| {
        let wave = crate::Wave::of_release("0.215.0").unwrap();
        w.enable_wave(wave).unwrap();
    };
    let mut w = watched(ready_with(old).2);
    let outside = point(&w, 17, 1);
    assert_eq!(w.operate_ranch_winch(outside).unwrap(), Interrupted);
    assert!(w.take_disturbed().is_none());
}
