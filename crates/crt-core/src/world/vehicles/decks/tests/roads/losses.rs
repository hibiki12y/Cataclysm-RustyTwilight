//! What becomes of a deck and of who is on it when the vehicle breaks.
use super::*;
use crate::{
    work::{Order, Target, WorkEnd, Worker},
    DamageType,
};

/// Break the parts of one deck that have one of these flags, or all of them.
fn wreck(w: &mut World<'static>, id: u32, flags: &[&str]) {
    let data = w.parts_data().clone();
    let broken = |p: &crate::vehicles::VehiclePart| {
        flags.is_empty() || flags.iter().any(|f| data.part_def(p).has_flag(f))
    };
    let parts = w.vehicle(id).unwrap().parts.iter().enumerate();
    let hit: Vec<_> = parts.filter(|(_, p)| broken(p)).map(|(i, _)| i).collect();
    for i in hit {
        // A blow can fall on another part of the mount first.
        for _ in 0..20 {
            if w.vehicle(id).unwrap().parts[i].hp > 0 {
                w.damage_vehicle_part(id, i, DamageType::Bash, u16::MAX)
                    .unwrap();
            }
        }
        assert_eq!(w.vehicle(id).unwrap().parts[i].hp, 0);
    }
    w.refresh_vehicle_sight();
}

/// What: a bus whose lowest deck is broken to the last part still carries the
/// upper one with a friend, a zombie and the survivor. Why: a broken frame
/// stays in its place, so no deck can lose its base. How: break every part
/// below, wait, save, and look for everybody.
#[test]
fn a_broken_lowest_deck_still_carries_the_upper_one() {
    let (mut w, id) = crowd();
    w.climb_vehicle(Vertical::Up, None, None).unwrap();
    wreck(&mut w, 1, &[]);
    for _ in 0..3 {
        w.apply(Action::Wait);
    }
    let w = reload(&w);
    assert_joined(&w);
    assert_eq!(w.active_zone(), upstairs());
    assert!(w.deck_holds(&upstairs(), w.player));
    assert_eq!(w.npc(id).unwrap().zone, upstairs());
    assert_eq!(w.monsters_in(&upstairs()).len(), 1);
}

/// What: who is upstairs when the stairs break goes over the side and down.
/// Why: nobody may be locked in, and BN lets one climb or jump from a ledge.
/// How: break the stairs, take the wall at the edge off, and climb down.
#[test]
fn a_ledge_is_the_way_down_without_stairs() {
    let mut w = bus(&[]);
    go_up(&mut w);
    wreck(&mut w, 1, &["VEHICLE_STAIRS_UP"]);
    assert!(w.climb_vehicle(Vertical::Down, None, None).is_err());
    let deck = w.vehicle(2).unwrap();
    let (edge, over) = deck
        .parts
        .iter()
        .filter_map(|p| deck.position(p.offset))
        .find_map(|p| {
            let over = p.neighbor(Direction::North)?;
            (!deck.occupies(over)).then_some((p, over))
        })
        .unwrap();
    // The wall at the edge of the deck.
    let mount = deck.mount_at(edge).unwrap();
    for p in &mut w.vehicle_mut(2).parts {
        if p.offset == mount && p.part != "frame_vertical" {
            p.hp = 0;
        }
    }
    if w.boarded_vehicle().is_some() {
        w.vehicle_action(2, VehicleAction::Exit).unwrap();
    }
    w.player = edge;
    w.refresh_vehicle_sight();
    let down = Order {
        worker: Worker::Survivor,
        target: Target::Square(over),
        pick: String::new(),
        tool: None,
        answer: Default::default(),
    };
    let report = w.start_work("climb_down", down, 100_000).unwrap();
    assert_eq!(report.end, WorkEnd::Finished, "{report:?}");
    assert_eq!(w.active_zone(), REGION.zone_id());
    assert_eq!(w.player, over);
    assert!(w.hp > 0);
    reload(&w);
}
