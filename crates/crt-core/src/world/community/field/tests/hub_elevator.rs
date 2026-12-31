//! Visit the real lift through the original Hub intercom chain.
use super::*;
use crate::overmap::{LevelCoord, RegionCoord, Vertical};

const LIGHT: &str = "MISSION_ROBOFAC_INTERCOM_3";

fn trip_hub(seed: u64) -> (World<'static>, Vec<Building<'static>>) {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .with_hub_elevator(LIGHT, None, d.data, d.maps, seed)
        .unwrap();
    let route = Building::mission_route(d.data, d.maps, &rules, LIGHT, seed)
        .unwrap_or_else(|e| panic!("seed {seed}: {e:#}"));
    let mut w = base(&rules, &owner.unwrap());
    w.set_manual_pickup(true);
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    (w, route)
}

/// Inspect the actual Hub special before and after opting into the lift.
/// Its surface stays accessible while the report is pending.
#[test]
fn hub_elevator_requires_the_new_route_and_intercom_clearance() {
    let d = data();
    let (old, _) = d
        .data
        .community_catalog()
        .unwrap()
        .with_photonics(LIGHT, None, d.data, d.maps, 42)
        .unwrap();
    let route = Building::mission_route(d.data, d.maps, &old, LIGHT, 42).unwrap();
    assert_eq!(route[1].elevations().collect::<Vec<_>>(), [0]);
    for seed in [0, 42, 73] {
        let (mut w, route) = trip_hub(seed);
        let b = &route[1];
        assert_eq!(b.id, "hub_01");
        assert!(b.available(&w));
        assert_eq!(b.elevations().collect::<Vec<_>>(), [-7, -6, -4, -3, -2, 0]);
        for (z, count) in [(0, 8), (-2, 12), (-3, 8), (-4, 12), (-6, 8), (-7, 8)] {
            assert_eq!(b.sections(z).unwrap().len(), count);
        }
        let at = Point { x: 39, y: 20 };
        w.enter_zone_at(
            &RegionCoord::new(2, 0).zone_id(),
            Some(b.fresh(0).unwrap()),
            at,
        )
        .unwrap();
        w.populate_residents(b.sections(0), seed).unwrap();
        assert_eq!(
            w.map().at(Point { x: 38, y: 19 }).unwrap().terrain.id,
            "t_elevator_control_off"
        );
        assert!(!b.can_travel(&w, Vertical::Down));
        assert!(b.travel(&mut w, Vertical::Down).is_err());
        assert_eq!(
            w.level_coord(),
            Some(LevelCoord::surface(RegionCoord::new(2, 0)))
        );
        assert_eq!(w.elapsed_moves(), 0);
    }
}

fn visit(w: &mut World<'static>, b: &Building<'static>, at: Point) {
    let id = RegionCoord::new(2, 0).zone_id();
    let fresh = w.zone_map(&id).is_none().then(|| b.fresh(0).unwrap());
    w.enter_zone_at(&id, fresh, at).unwrap();
    w.populate_residents(b.sections(0), 42).unwrap();
}

fn reload(w: &World<'_>, start: &World<'static>, b: &Building<'static>) -> World<'static> {
    let mut copy = start.clone();
    let saved = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    copy.restore_snapshot(&serde_json::from_slice(&saved).unwrap(), |zone| {
        let at = LevelCoord::from_zone_id(zone).unwrap();
        assert_eq!(at.region, RegionCoord::new(2, 0));
        b.fresh(at.z)
    })
    .unwrap();
    copy.validate_layered_zones().unwrap();
    copy.validate_resident_zones().unwrap();
    assert_eq!(
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap(),
        saved
    );
    copy
}

fn change(w: &mut World<'static>, b: &Building<'static>, dir: Vertical, z: i8) {
    assert!(
        b.can_travel(w, dir),
        "{:?} {dir:?} {:?}",
        w.level_coord(),
        w.player()
    );
    let before = w.elapsed_moves();
    let cost = w.elapsed_cost(crate::MOVES_PER_TURN);
    b.travel(w, dir).unwrap();
    assert_eq!(w.elapsed_moves(), before + u64::from(cost));
    assert_eq!(
        w.level_coord(),
        Some(LevelCoord {
            region: RegionCoord::new(2, 0),
            z
        })
    );
    w.populate_residents(b.sections(z), 42).unwrap();
}

/// Carry a template past the locked entrance, then report it and walk from
/// the west gate. Both missing levels are skipped, including after reload.
#[test]
fn hub_elevator_round_trip_survives_both_gaps_and_preserves_the_guards() {
    let (start, route) = trip_hub(42);
    let b = &route[1];
    let mut w = start.clone();
    let template = w
        .give_starting_item(data().data.item_kind("template_photonics").unwrap())
        .unwrap();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    let gate = b.gate(Direction::West).unwrap();
    let lift = Point { x: 39, y: 20 };
    visit(&mut w, b, gate);
    assert!(w.map().route(gate, lift, w.distance).is_none());
    assert!(!w.hub_clearance());
    w.enter_zone("valley", None).unwrap();
    w.populate_residents(None, 42).unwrap();
    assert_eq!(
        w.interact_npc(1, report()).unwrap().completed.as_deref(),
        Some(LIGHT)
    );
    assert!(w.instance(template).is_none());
    assert!(w.hub_clearance());
    let mut w = reload(&w, &start, b);
    visit(&mut w, b, gate);
    for d in w.walking_route(lift).unwrap().steps {
        w.apply(Action::Step(d));
    }
    assert_eq!(w.player(), lift);
    assert!(!b.can_travel(&w, Vertical::Up));
    for z in [-2, -3, -4, -6, -7] {
        change(&mut w, b, Vertical::Down, z);
        let y = if matches!(z, -2 | -4) { 44 } else { 20 };
        assert_eq!(w.player(), Point { x: 39, y });
        if z == -2 {
            assert_eq!(w.monsters().len(), 9);
            assert!(w
                .monsters()
                .iter()
                .all(|m| m.attitude(w.player()) == crate::MonsterAttitude::Friend));
        }
        if matches!(z, -2 | -6 | -7) {
            w = reload(&w, &start, b);
        }
    }
    assert!(!b.can_travel(&w, Vertical::Down));
    let guards = |w: &World<'_>| {
        w.npcs()
            .filter(|n| n.faction == "robofac_auxiliaries")
            .map(|n| n.id)
            .collect::<Vec<_>>()
    };
    let ids = guards(&w);
    assert_eq!(ids.len(), 26);
    for z in [-6, -4, -3, -2, 0] {
        change(&mut w, b, Vertical::Up, z);
    }
    assert_eq!(w.player(), lift);
    assert_eq!(guards(&w), ids);
    let w = reload(&w, &start, b);
    assert_eq!(guards(&w), ids);
    assert_eq!(w.visited_zones().count(), 7);
}

/// Shift from the lift to actual stairs on B2 and back to the lift on B4.
/// The B6 panel occupies B4's former landing. Reject a forged clearance
/// flag before restoring any of these otherwise valid parked maps.
#[test]
fn hub_elevator_matches_shifted_stairs_and_rejects_an_unauthorized_save() {
    let (start, route) = trip_hub(42);
    let b = &route[1];
    let mut w = start.clone();
    w.give_starting_item(data().data.item_kind("template_photonics").unwrap())
        .unwrap();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    w.interact_npc(1, report()).unwrap();
    visit(&mut w, b, Point { x: 57, y: 10 });
    assert!(!b.can_travel(&w, Vertical::Down));
    w.player = Point { x: 39, y: 20 };
    change(&mut w, b, Vertical::Down, -2);
    w.player = Point { x: 45, y: 41 };
    change(&mut w, b, Vertical::Down, -3);
    assert_eq!(w.player(), Point { x: 45, y: 17 });
    w.player = Point { x: 45, y: 16 };
    change(&mut w, b, Vertical::Down, -4);
    assert_eq!(w.player(), Point { x: 45, y: 40 });
    w.player = Point { x: 38, y: 45 };
    change(&mut w, b, Vertical::Down, -6);
    assert_ne!(w.player(), Point { x: 38, y: 21 });
    assert!(b.can_travel(&w, Vertical::Up));
    let w = reload(&w, &start, b);
    let mut bad = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let flag = &mut bad["community"]["events"]["variables"]["player"]
        ["npctalk_var_dialogue_intercom_completed_robofac_intercom_3"];
    assert_eq!(*flag, "yes");
    *flag = json!("no");
    let mut copy = start.clone();
    let before = serde_json::to_vec(&copy.snapshot().unwrap()).unwrap();
    let result = copy.restore_snapshot(&serde_json::from_value(bad).unwrap(), |zone| {
        b.fresh(LevelCoord::from_zone_id(zone).unwrap().z)
    });
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("unauthorized Hub floor"));
    assert_eq!(
        before,
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap()
    );
}

/// Walk to a real B2 officer, recruit them and ride back upstairs. Loading
/// on either floor must preserve their identity, allegiance and position.
#[test]
fn hub_elevator_preserves_a_guard_who_follows_to_the_surface() {
    let (start, route) = trip_hub(42);
    let b = &route[1];
    let mut w = start.clone();
    w.give_starting_item(data().data.item_kind("template_photonics").unwrap())
        .unwrap();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    w.interact_npc(1, report()).unwrap();
    visit(&mut w, b, Point { x: 39, y: 20 });
    change(&mut w, b, Vertical::Down, -2);
    let lift = w.player();
    let guard = w.npc_at(Point { x: 49, y: 40 }).unwrap().id;
    for target in [Point { x: 48, y: 41 }, lift] {
        for d in w.walking_route(target).unwrap().steps {
            w.apply(Action::Step(d));
        }
        assert_eq!(w.player(), target);
        if target != lift {
            w.interact_npc(guard, NpcAction::Follow).unwrap();
        }
    }
    let mut w = reload(&w, &start, b);
    change(&mut w, b, Vertical::Up, 0);
    let w = reload(&w, &start, b);
    let ally = w.npc(guard).unwrap();
    assert_eq!(ally.zone, w.active_zone());
    assert_eq!(ally.faction, "robofac_auxiliaries");
    assert_eq!(ally.duty, crate::community::Duty::Follow);
}

/// Checks: `restore_factory` allows restoring a native zone (`map.native.is_some()`)
/// containing a lower Hub stop without `hub_clearance()`, while still rejecting
/// non-native zones without clearance. Why: #492 caused saves to fail after
/// `senses/scouted.rs` loaded a visible Hub executive elevator neighbor from a
/// microlab corridor. How: call `restore_factory` directly with a `b.fresh(-2)`
/// zone both without and with `NativeFloor`.
#[test]
fn restore_factory_allows_native_hub_neighbor_without_clearance() {
    let (start, route) = trip_hub(42);
    let b = &route[1];
    let non_native = b.fresh(-2).unwrap();
    assert!(non_native.map.hub_stop().is_some_and(|i| i > 0));
    assert!(non_native.map.native.is_none());
    let mut native = non_native.clone();
    native.map.native = Some(std::sync::Arc::new(crate::map::NativeFloor {
        origin: [2760, 5184, -2],
        saved: 0,
        connections: [0; 6],
        offsets: std::collections::BTreeMap::new(),
        sky: std::collections::BTreeMap::new(),
        bare: std::collections::BTreeMap::new(),
        sites: std::sync::Arc::new(Vec::new()),
    }));
    let mut zones_bad = std::collections::BTreeMap::new();
    zones_bad.insert("bn/2760/5184/-2", non_native.clone());
    let err = start.restore_factory(None, &mut zones_bad).unwrap_err();
    assert!(err.to_string().contains("unauthorized Hub floor"), "{err}");

    let mut zones_ok = std::collections::BTreeMap::new();
    zones_ok.insert("bn/2760/5184/-2", native);
    start.restore_factory(None, &mut zones_ok).unwrap();
    let _ = non_native;
}
