//! Closing a map door can displace items without picking them up.
use super::*;
use crate::{Cell, DoorNudge};

fn cell(w: &World<'static>, terrain: &str, furniture: Option<&str>) -> Cell<'static> {
    let data = w.map.catalog();
    Cell {
        terrain: data.terrain(terrain).unwrap(),
        furniture: furniture.map(|id| data.furniture(id).unwrap()),
    }
}

fn doorway() -> Result<(World<'static>, Point)> {
    let (mut w, _) = daylight()?;
    w.enable_settlement(Calendar::default())?;
    let door = w.player().neighbor(East).unwrap();
    w.set_site_tile(door, cell(&w, "t_door_o", None));
    w.set_site_tile(door.neighbor(East).unwrap(), cell(&w, "t_floor", None));
    assert!(w.items_at(door).is_empty());
    Ok((w, door))
}

/// Stand indoors at the eastern edge. The parked floor's return square is
/// outside, one tile beyond the opaque door, so testing its side would fail.
fn neighbor_door(w: &mut World<'static>, maps: &MapLibrary) -> Result<(String, Point)> {
    w.apply(Action::Wait);
    w.player = EDGE;
    w.draw_native_neighbor(maps, East)?;
    let (id, door) = w.scenario_neighbor(East).context("east floor")?;
    let beyond = door.neighbor(East).unwrap();
    w.edit_floor(&id, beyond, cell(w, "t_dirt", None))?;
    std::sync::Arc::make_mut(w.zones.parked.get_mut(&id).unwrap()).player = beyond;
    w.edit_floor(&id, door, cell(w, "t_door_c_peep", None))?;
    for y in EDGE.y - 1..=EDGE.y + 1 {
        for x in EDGE.x - 1..=EDGE.x {
            w.set_site_tile(Point { x, y }, cell(w, "t_floor", None));
        }
    }
    w.refresh_senses();
    assert!(w.map.inside(EDGE));
    assert!(!w.zone_map(&id).unwrap().inside(beyond));
    Ok((id, door))
}

/// The only visible fixtures on an unvisited map can all be impassable.
/// A preview does not create the map, but approaching from indoors must
/// allow a paid peek and a reload without ever granting a walk through it.
#[test]
fn visible_neighbor_peephole_or_curtain_allows_a_first_peek_without_entry() -> Result<()> {
    use crate::work::{Target, WorkEnd, Worker};
    for (terrain, job) in [
        ("t_door_boarded_peep", "door_peephole"),
        ("t_curtains", "curtain_peek"),
    ] {
        // Clones of one scenario share terrain previews by origin. Each
        // different mapgen fixture needs its own scenario.
        let (mut initial, _) = daylight()?;
        initial.enable_settlement(Calendar::default())?;
        let maps = walled_neighbor(&initial, terrain)?;
        let mut w = initial.clone();
        w.apply(Action::Wait);
        w.player = EDGE;
        for y in EDGE.y - 1..=EDGE.y + 1 {
            for x in EDGE.x - 1..=EDGE.x {
                w.set_site_tile(Point { x, y }, cell(&w, "t_floor", None));
            }
        }
        w.refresh_senses();
        assert!(w.map.inside(EDGE));
        let preview = w.gaze().scenario_edges(&maps);
        assert!(preview.iter().any(|s| matches!(s,
            EdgeSquare::Shown { at: [120, 60], cell, .. } if cell.terrain.id == terrain
        )));
        assert!(!preview.iter().any(|s| matches!(s,
            EdgeSquare::Shown { at: [120..=239, 0..=119], cell, .. } if cell.move_cost().is_some()
        )));
        w.observe_scenario_edges(&maps);
        assert!(w.scenario_neighbor(East).is_none());
        let before = w.elapsed_moves();
        w.update_scenario_neighborhood(&maps);
        let (id, at) = w.scenario_neighbor(East).context(terrain)?;
        assert!(w.zone_map(&id).unwrap().standing_cost(at).is_none());
        assert!(w.travel_native_horizontal(East).is_err());
        assert_eq!(w.elapsed_moves(), before);
        let target = Target::Neighbor(East);
        let offer = w
            .work_offers(Worker::Survivor, &target)
            .into_iter()
            .find(|o| o.job.id == job)
            .context(job)?;
        let cost = u64::from(w.elapsed_cost(200));
        assert_eq!(
            w.start_work(job, offer.order, u32::MAX)?.end,
            WorkEnd::Finished
        );
        assert_eq!(w.peeked_edge(), Some([120, 60]));
        let saved = w.snapshot()?;
        let mut loaded = initial.clone();
        loaded.redraw_native_areas(&saved, &maps)?;
        loaded.restore_snapshot(&saved, |_| unreachable!())?;
        assert_eq!(loaded.peeked_edge(), Some([120, 60]));
        assert_eq!(loaded.elapsed_moves(), before + cost);
        assert_eq!(loaded.player(), EDGE);
        loaded.end_peek();
        assert!(loaded.travel_native_horizontal(East).is_err());
        assert_eq!(loaded.elapsed_moves(), before + cost);
    }
    Ok(())
}

/// Save partway through a peek, then again with the view open. The door
/// stays closed, the survivor never transfers floors, and closing the view
/// leaves only the remembered terrain of the hidden square.
#[test]
fn scenario_neighbor_peephole_preserves_the_paid_view_across_reload() -> Result<()> {
    use crate::work::{Target, WorkEnd, Worker};
    let (mut initial, maps) = daylight()?;
    initial.enable_settlement(Calendar::default())?;
    let restore = |w: &World<'_>| -> Result<_> {
        let saved = w.snapshot()?;
        let mut fresh = initial.clone();
        fresh.redraw_native_areas(&saved, maps)?;
        fresh.restore_snapshot(&saved, |_| unreachable!())?;
        Ok(fresh)
    };
    let mut w = initial.clone();
    let (id, door) = neighbor_door(&mut w, maps)?;
    let beyond = |game: &World<'_>| {
        game.gaze()
            .scenario_edges(maps)
            .into_iter()
            .find_map(|square| match square {
                EdgeSquare::Shown { at: [121, 60], .. } => Some(true),
                EdgeSquare::Memory { at: [121, 60], .. } => Some(false),
                _ => None,
            })
    };
    let target = Target::Neighbor(East);
    let offers = w.work_offers(Worker::Survivor, &target);
    let [offer] = offers.as_slice() else {
        anyhow::bail!("expected one peephole action");
    };
    assert_eq!(offer.job.id, "door_peephole");
    assert_eq!(offer.plan.as_ref().unwrap().moves, 200);
    assert!(w.nearby_offers().iter().any(|o| o.row() == offer.row()));
    assert_ne!(beyond(&w), Some(true));
    let start = w.elapsed_moves();
    let cost = u64::from(w.elapsed_cost(200));
    let first = w.start_work(offer.job.id, offer.order.clone(), 1)?;
    assert_eq!(first.end, WorkEnd::Spent);
    assert!(w.peeked_edge().is_none());
    let mut game = restore(&w)?;
    assert_eq!(game.current_work(), w.current_work());
    let report = game.continue_work(u32::MAX)?;
    assert_eq!(report.end, WorkEnd::Finished);
    assert_eq!(report.said[0].en, "You peek through the peephole.");
    assert_eq!(game.elapsed_moves() - start, cost);
    game.observe_scenario_edges(maps);
    let mut loaded = restore(&game)?;
    assert!(serde_json::to_vec(&game.snapshot()?)? == serde_json::to_vec(&loaded.snapshot()?)?);
    for survivor in [&mut game, &mut loaded] {
        assert!(survivor.current_work().is_none());
        assert_eq!(survivor.active_zone(), initial.active_zone());
        assert_eq!(survivor.player(), EDGE);
        assert_eq!(survivor.peeked(), None);
        assert_eq!(survivor.peeked_edge(), Some([120, 60]));
        assert_eq!(beyond(survivor), Some(true));
        assert_eq!(
            survivor.zone_map(&id).unwrap().at(door).unwrap().terrain.id,
            "t_door_c_peep"
        );
        survivor.end_peek();
        assert_eq!(survivor.peeked_edge(), None);
        assert_eq!(beyond(survivor), Some(false));
        assert_eq!(survivor.player(), EDGE);
        assert_eq!(survivor.elapsed_moves() - start, cost);
    }
    assert_eq!(beyond(&restore(&loaded)?), Some(false));
    Ok(())
}

/// Neither stale work nor a saved view bypasses the outside check. A
/// canvas flap supplies its own action and ordinary furniture hides the
/// underlying door, just as on the active map.
#[test]
fn scenario_neighbor_peephole_respects_furniture_and_the_survivors_side() -> Result<()> {
    use crate::work::{Target, Worker};
    let (mut initial, maps) = daylight()?;
    initial.enable_settlement(Calendar::default())?;
    let mut room = initial.clone();
    let (id, door) = neighbor_door(&mut room, maps)?;
    let offers = |w: &World<'_>| w.work_offers(Worker::Survivor, &Target::Neighbor(East));
    let order = offers(&room).pop().context("indoor peephole")?.order;
    for (terrain, furniture, allowed) in [
        ("t_door_locked_peep", None, true),
        ("t_door_c", None, false),
        ("t_door_o_peep", None, false),
        ("t_dirt", Some("f_canvas_door"), true),
        ("t_curtains", Some("f_large_canvas_door"), true),
        ("t_door_c_peep", Some("f_canvas_door_o"), false),
    ] {
        let mut w = room.clone();
        w.edit_floor(&id, door, cell(&w, terrain, furniture))?;
        assert!(w.neighbor_curtain(East).is_none());
        assert_eq!(
            w.neighbor_peephole(East).is_some(),
            allowed,
            "{terrain} {furniture:?}"
        );
        let actions: Vec<_> = offers(&w).iter().map(|o| o.job.id).collect();
        if allowed {
            assert_eq!(actions, ["door_peephole"]);
            w.start_work("door_peephole", order.clone(), u32::MAX)?;
            assert_eq!(w.peeked_edge(), Some([120, 60]));
        } else {
            assert!(actions.is_empty());
            assert!(w
                .start_work("door_peephole", order.clone(), u32::MAX)
                .is_err());
            assert_eq!(w.elapsed_moves(), room.elapsed_moves());
        }
    }
    room.set_site_tile(EDGE, cell(&room, "t_dirt", None));
    assert!(!room.map.inside(EDGE));
    assert!(offers(&room).is_empty());
    let before = serde_json::to_vec(&room.snapshot()?)?;
    assert!(room.start_work("door_peephole", order, u32::MAX).is_err());
    assert!(before == serde_json::to_vec(&room.snapshot()?)?);
    room.peeked_edge = Some(East);
    let invalid = room.snapshot()?;
    initial.redraw_native_areas(&invalid, maps)?;
    let error = initial
        .restore_snapshot(&invalid, |_| unreachable!())
        .unwrap_err();
    assert!(
        error.to_string().contains("invalid neighboring peek"),
        "{error:#}"
    );
    Ok(())
}

/// A deadbolt has a normal opening transition on its inside. Repeat the
/// approach on a single map and at the seam, changing only sky exposure.
/// An interior lock without a transition stays shut even from indoors.
#[test]
fn scenario_walk_checks_the_real_side_of_an_inside_latch() -> Result<()> {
    let (mut initial, maps) = daylight()?;
    initial.enable_settlement(Calendar::default())?;
    initial.player = EDGE;
    initial.draw_native_neighbor(maps, East)?;
    let (east, landing) = initial.scenario_neighbor(East).context("east floor")?;
    let active = initial.active_zone().to_owned();
    for crossing in [false, true] {
        let mut room = initial.clone();
        let from = if crossing {
            EDGE
        } else {
            EDGE.neighbor(West).unwrap()
        };
        room.player = from;
        let wall = cell(&room, "t_wall", None);
        // Leave just one exit. The generated sector originally had open sky.
        std::sync::Arc::make_mut(room.map.native.as_mut().unwrap())
            .sky
            .clear();
        for y in from.y - 1..=from.y + 1 {
            for x in from.x - 1..=from.x + 1 {
                if x > EDGE.x {
                    room.edit_floor(&east, Point { x: 0, y }, wall)?;
                } else {
                    room.edit_floor(&active, Point { x, y }, wall)?;
                    room.map.open_sky(Point { x, y }, false);
                }
            }
        }
        room.edit_floor(&active, from, cell(&room, "t_floor_olight", None))?;
        let (zone, door) = if crossing {
            (&east, landing)
        } else {
            (&active, EDGE)
        };
        let target = [from.x as i16 + 1, from.y as i16];
        for (terrain, exposed, opens) in [
            ("t_door_locked", false, true),
            ("t_door_locked", true, false),
            ("t_door_locked_interior", false, false),
        ] {
            let mut w = room.clone();
            w.edit_floor(zone, door, cell(&w, terrain, None))?;
            w.map.open_sky(from, exposed);
            w.invalidate_visibility();
            w.observe();
            assert_eq!(w.map.inside(from), !exposed);
            let expected = opens.then_some(vec![(East, target), (East, target)]);
            if crossing {
                assert_eq!(w.can_operate_neighbor_door(East, true), opens);
                assert_eq!(w.scenario_walk(maps, target), expected);
            } else {
                assert_eq!(w.can_open_on_step(door), opens);
                assert_eq!(w.walking_route(door).is_some(), opens);
            }
            assert_eq!(w.scenario_approach(maps, target), expected);
            let outcome = if opens {
                Outcome::Opened
            } else {
                Outcome::Blocked
            };
            door_action(
                &mut w,
                Action::Step(East),
                outcome,
                if opens { 100 } else { 0 },
            );
        }
    }
    Ok(())
}

/// Fifty 500 ml bricks reach the limit exactly. Check every physical id
/// after the move, and reject both a single large item and an excess pile.
#[test]
fn scenario_door_nudges_up_to_25_liters() -> Result<()> {
    let (mut w, at) = doorway()?;
    let to = at.neighbor(East).unwrap();
    let mut large = w.clone();
    large.place_single_by_id(at, "brick")?;
    let log = large.place_single_by_id(at, "log")?;
    door_action(&mut large, Action::Close(East), Outcome::Blocked, 0);
    assert_eq!(
        large.last_door_nudge(),
        Some(DoorNudge::TooBig(large.instance(log).unwrap().kind))
    );
    assert_eq!(large.instance(log).unwrap().position, Some(at));
    assert!(large.can_operate_door(at, false));
    w.place_item_by_id(at, "brick", 50)?;
    let ids: Vec<_> = w.ground_instances_at(at).map(|item| item.id).collect();
    assert_eq!(ids.len(), 50);
    let mut excess = w.clone();
    excess.place_single_by_id(at, "splinter")?;
    let before = excess.items_at(at).to_vec();
    door_action(&mut excess, Action::Close(East), Outcome::Blocked, 0);
    assert_eq!(excess.last_door_nudge(), Some(DoorNudge::TooMuch));
    assert_eq!(excess.items_at(at), before);
    assert!(excess.can_operate_door(at, false));
    door_action(&mut w, Action::Close(East), Outcome::Closed, 140);
    assert_eq!(w.last_door_nudge(), Some(DoorNudge::Pushed(None)));
    assert!(w.items_at(at).is_empty());
    assert!(ids
        .iter()
        .all(|&id| w.instance(id).unwrap().position == Some(to)));
    assert!(!w.map().sees(w.player(), to));
    door_action(&mut w, Action::Open(East), Outcome::Opened, 100);
    assert_eq!(w.last_door_nudge(), None);
    assert!(w.map().sees(w.player(), to));
    door_action(&mut w, Action::Close(East), Outcome::Closed, 90);
    assert_eq!(w.last_door_nudge(), None);
    Ok(())
}

/// Closing a counter gate charges for the whole pile but leaves it there.
/// A safe keeps even a large item, and older games never move loose items.
#[test]
fn scenario_door_respects_storage_and_older_rules() -> Result<()> {
    let (mut w, at) = doorway()?;
    let mut safe = w.clone();
    safe.set_site_tile(at, cell(&safe, "t_floor", Some("f_safe_o")));
    let log = safe.place_single_by_id(at, "log")?;
    door_action(&mut safe, Action::Close(East), Outcome::Closed, 90);
    assert_eq!(safe.last_door_nudge(), None);
    assert_eq!(safe.instance(log).unwrap().position, Some(at));

    w.place_item_by_id(at, "splinter", 3)?;
    let mut older = w.clone();
    older.wave = Wave::of_release("0.209.0");
    door_action(&mut older, Action::Close(East), Outcome::Closed, 100);
    assert_eq!(older.last_door_nudge(), None);
    assert_eq!(older.items_at(at), w.items_at(at));
    w.set_site_tile(at, cell(&w, "t_floor", Some("f_counter_gate_o")));
    door_action(&mut w, Action::Close(East), Outcome::Closed, 91);
    assert_eq!(w.last_door_nudge(), Some(DoorNudge::Pushed(None)));
    assert_eq!(w.items_at(at), older.items_at(at));
    Ok(())
}

/// Enclose the doorway in walls and put the survivor on a walkable
/// NOITEM square. A failed overflow must never eat the original item.
#[test]
fn scenario_door_keeps_items_when_no_tile_can_receive_them() -> Result<()> {
    let (mut w, at) = doorway()?;
    let wall = cell(&w, "t_wall", None);
    let here = cell(&w, "t_floor", Some("f_cardboard_door_o"));
    for y in at.y - 2..=at.y + 2 {
        for x in at.x - 2..=at.x + 2 {
            let p = Point { x, y };
            if p != at {
                w.set_site_tile(p, if p == w.player() { here } else { wall });
            }
        }
    }
    let id = w.place_single_by_id(at, "brick")?;
    door_action(&mut w, Action::Close(East), Outcome::Blocked, 0);
    assert_eq!(w.last_door_nudge(), Some(DoorNudge::NoSpace));
    assert_eq!(w.instance(id).unwrap().position, Some(at));
    assert!(w.can_operate_door(at, false));
    Ok(())
}

/// Close a door across the boundary and reload before stepping through.
/// Its ground, the reserved landing, the favorite and the clock must agree.
#[test]
fn scenario_neighbor_door_moves_the_actual_item_and_reloads() -> Result<()> {
    let (mut initial, maps) = daylight()?;
    initial.enable_settlement(Calendar::default())?;
    let mut w = initial.clone();
    w.apply(Action::Wait);
    w.player = EDGE;
    w.draw_native_neighbor(maps, East)?;
    let (zone, at) = w.scenario_neighbor(East).context("east floor")?;
    let to = at.neighbor(East).unwrap();
    w.edit_floor(&zone, at, cell(&w, "t_door_o", None))?;
    w.edit_floor(&zone, to, cell(&w, "t_floor", None))?;
    let brick = w.map.catalog().item_kind("brick").unwrap();
    let id = w
        .with_parked_area(&zone, |far| -> Result<u64> {
            assert!(far.items_at(at).is_empty());
            far.place_ground_stack(at, brick, 1)?;
            let id = far.ground_instances_at(at).next().unwrap().id;
            far.set_item_favorite(id, true)?;
            Ok(id)
        })
        .unwrap()?;
    std::sync::Arc::make_mut(w.zones.parked.get_mut(&zone).unwrap()).player = at;
    let mut blocked = w.clone();
    blocked
        .with_parked_area(&zone, |far| far.place_ground_stack(at, brick, 50))
        .unwrap()?;
    door_action(&mut blocked, Action::Close(East), Outcome::Blocked, 0);
    assert_eq!(blocked.last_door_nudge(), Some(DoorNudge::TooMuch));
    assert_eq!(blocked.zones.parked[&zone].player, at);
    assert!(blocked.can_operate_neighbor_door(East, false));
    door_action(&mut w, Action::Close(East), Outcome::Closed, 91);
    assert_eq!(w.last_door_nudge(), Some(DoorNudge::Pushed(Some(brick))));
    assert!(w.instance(id).is_none());
    assert_ne!(w.zones.parked[&zone].player, at);
    let saved = w.snapshot()?;
    let mut resumed = initial;
    resumed.redraw_native_areas(&saved, maps)?;
    resumed.restore_snapshot(&saved, |_| unreachable!())?;
    assert_eq!(w.elapsed_moves(), resumed.elapsed_moves());
    for game in [&mut w, &mut resumed] {
        door_action(game, Action::Open(East), Outcome::Opened, 100);
        game.travel_native_horizontal(East)?;
        assert_eq!(game.player(), at);
        assert_eq!(game.instance(id).unwrap().position, Some(to));
        assert!(game.item_favorite(id));
    }
    Ok(())
}
