//! A route is a client-side preview. The only persistent changes are the
//! ordinary numbered steps already recorded by Session and its autosave.
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

mod item;
mod overmap;
mod travel;
mod window;

use crate::{
    controls::{campaign::route::RouteStop, step_key, Mode, Session},
    mission::Mission,
    view::scene::MapWindow,
};
use crt_core::{Direction, EdgeSubject, Outcome, Point, World};

pub(crate) struct Walk {
    pub target: Point,
    pub steps: VecDeque<(Direction, Point)>,
    pub due: Option<Instant>,
    /// Set only for routes planned across an area boundary. All points then
    /// use this web scene, including after the active origin changes.
    pub(super) window: Option<MapWindow>,
    /// Private W route. A map click never inherits the next waypoint.
    trip: Option<Box<travel::Itinerary>>,
}

/// Shared single-step safety check used by both local click-to-walk and
/// multi-region overmap auto-travel.
pub(crate) fn step_safe(game: &Session, direction: Direction, pos: Point) -> Option<RouteStop> {
    step_safe_checked(game, direction, pos, true)
}

fn step_safe_checked(
    game: &Session,
    direction: Direction,
    pos: Point,
    check_enemies: bool,
) -> Option<RouteStop> {
    let world = &game.mission.world;
    if let Some(reason) = cannot_walk(game) {
        return Some(reason);
    }
    if world.player().neighbor(direction) != Some(pos) || world.map().at(pos).is_none() {
        return Some(RouteStop::Blocked);
    }
    if world.senses_enabled() && !world.can_see(pos) {
        return Some(RouteStop::Unseen);
    }
    danger_checked(&game.mission, pos, check_enemies)
}

fn cannot_walk(game: &Session) -> Option<RouteStop> {
    if game.mode != Mode::Move {
        return Some(RouteStop::NotMoveMode);
    }
    walking_block(game)
}

fn walking_block(game: &Session) -> Option<RouteStop> {
    let world = &game.mission.world;
    if game.mission.phase.finished() {
        return Some(RouteStop::Finished);
    }
    if world.boarded_vehicle().is_some() {
        return Some(RouteStop::InVehicle);
    }
    if world.webbed() > 0 || world.mount_webbed() > 0 || world.grabbed() {
        return Some(RouteStop::Restrained);
    }
    None
}

pub(super) fn danger_checked(
    mission: &Mission,
    pos: Point,
    check_enemies: bool,
) -> Option<RouteStop> {
    let world = &mission.world;
    if world.trap_on_the_way(pos) {
        return Some(RouteStop::Trap);
    }
    if world.harmful_field(pos) {
        return Some(RouteStop::Hazard);
    }
    if world.radiation_at(pos).is_some_and(|n| n > 0) {
        return Some(RouteStop::Radiation);
    }
    let cell = world.map().at(pos)?;
    if cell.terrain.flags.contains("DEEP_WATER") {
        return Some(RouteStop::DeepWater);
    }
    if world.npc_at(pos).is_some() {
        return Some(RouteStop::Npc);
    }
    // A vehicle square stops the walk only if it can be neither entered nor opened.
    if pos != world.player()
        && world.vehicle_at(pos).is_some()
        && world.walk_cost(world.player(), pos).is_none()
        && !world.can_open_on_step(pos)
    {
        return Some(RouteStop::VehicleBlocked);
    }
    if !check_enemies {
        return None;
    }
    if enemy_near(world, [i32::from(pos.x), i32::from(pos.y)]) {
        return Some(RouteStop::Enemy);
    }
    // The last local step can already put the walker next to a monster
    // on a neighboring map, even when safe mode is off or it was ignored.
    let map = world.map();
    if pos.x == 0 || pos.y == 0 || pos.x + 1 == map.width() || pos.y + 1 == map.height() {
        let maps = mission.scenario_maps()?;
        if world.visible_edge_creatures(maps).iter().any(|creature| {
            matches!(creature.subject, EdgeSubject::Monster { .. })
                && creature.at[0].abs_diff(pos.x as i16) <= 1
                && creature.at[1].abs_diff(pos.y as i16) <= 1
        }) {
            return Some(RouteStop::Enemy);
        }
    }
    None
}

/// An enemy on the departure map may still be next to a landing square
/// whose local coordinate is -1 or just outside the eastern/southern edge.
fn enemy_near(world: &World, [x, y]: [i32; 2]) -> bool {
    world.monsters().iter().any(|m| {
        m.position != world.player()
            && !world.befriended(m)
            && i32::from(m.position.x).abs_diff(x) <= 1
            && i32::from(m.position.y).abs_diff(y) <= 1
            && (!world.senses_enabled() || world.can_see_monster(m))
    })
}

impl Walk {
    pub fn plan(game: &Session, target: Point) -> Option<Self> {
        if game.mode != Mode::Move {
            return None;
        }
        Self::plan_local(game, target)
    }

    fn plan_local(game: &Session, target: Point) -> Option<Self> {
        let world = &game.mission.world;
        let known =
            |p| !world.senses_enabled() || world.can_see(p) || world.remembered(p).is_some();
        let mut here = world.player();
        if game.mission.phase.finished() || target == here || !known(target) {
            return None;
        }
        let mut steps = VecDeque::new();
        let route = world.walking_route(target)?;
        // The route lists a door twice, first to open it.
        for (dir, after) in route.steps.into_iter().zip(route.squares) {
            let next = here.neighbor(dir)?;
            if !known(next) {
                return None;
            }
            steps.push_back((dir, next));
            here = after;
        }
        (here == target).then_some(Self {
            target,
            steps,
            due: None,
            window: None,
            trip: None,
        })
    }

    pub fn next(&self, game: &Session) -> Option<char> {
        // A visible threat anywhere in the scenario, including a neighboring
        // area, cancels auto-walking before a key or trial crossing is issued.
        if game.mission.scenario_world() && game.safe_mode.threat(&game.mission).is_some() {
            return None;
        }
        self.stride_key(game, self.is_chart_walk())
    }

    /// The key of the next step if nothing is in the way. An enemy next to
    /// the way ends a click-to-walk, but a trip asks about it instead.
    fn stride_key(&self, game: &Session, trip: bool) -> Option<char> {
        let &(direction, pos) = self.steps.front()?;
        let opening = self.steps.get(1) == Some(&(direction, pos));
        let pos = if let Some(window) = self.window {
            if window != MapWindow::for_mission(&game.mission)? {
                return None;
            }
            match window.local(pos, &game.mission) {
                Some(local) => local,
                None => return Self::crossing_key(game, window, (direction, pos), opening, trip),
            }
        } else {
            pos
        };
        // `can_enter_on_step` below refuses a creature on the way itself, so
        // a trip skips the discarded `RouteStop::Enemy` scan and edge raycast.
        if step_safe_checked(game, direction, pos, !trip).is_some() {
            return None;
        }
        if game.mission.scenario_world() {
            let world = &game.mission.world;
            // Another actor may have changed the door since the preview.
            // A stride cannot silently substitute a move for an open or vice versa.
            let unchanged = if opening {
                world.can_open_on_step(pos)
            } else {
                world.can_enter_on_step(pos)
            };
            if !unchanged {
                return None;
            }
        }
        Some(step_key(direction))
    }

    pub fn advance(&mut self, game: &Session) -> bool {
        let world = &game.mission.world;
        let Some((dir, step)) = self.steps.pop_front() else {
            return false;
        };
        self.due = Some(Instant::now() + Duration::from_millis(28));
        // A trip asks about a wound before its next step, which a hold refuses.
        let unhurt = world.damage_taken() == 0
            && world.last_hit_part().is_none()
            && world.webbed() == 0
            && world.mount_webbed() == 0
            && !world.grabbed();
        let safe = !game.mission.phase.finished()
            && !world.trap_alert()
            && (unhurt || self.is_chart_walk())
            && matches!(
                game.mission.last,
                Some((Outcome::Moved | Outcome::Opened, _))
            );
        if !safe || !self.follow_step(game, dir, step) {
            return false;
        }
        if self.is_chart_walk() {
            return self.advance_chart(game, dir, step);
        }
        !self.steps.is_empty() && !self.targets_local(world.player())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        pointer::{inspect, interaction, Act},
        status::Status,
    };
    use super::*;
    use crate::{
        mission::Start,
        view::{snapshot::Snapshot, Language},
    };

    fn game() -> Session<'static> {
        let data = crate::tests::catalog();
        Session::new(
            Start {
                seed: Some(42),
                survivor: Some(crt_core::Survivor::new(data)),
                ..Default::default()
            }
            .build(data, None)
            .unwrap(),
        )
    }

    /// A queued click may outlive another actor opening or closing a door.
    /// Only a fresh plan may issue the changed action on a visible square.
    #[test]
    fn scenario_walk_stops_if_opening_and_entry_changed_after_preview() {
        let mut game = crate::client::tests::shelter();
        let here = game.mission.world.player();
        let zone = game.mission.world.active_zone().to_owned();
        let door = here.neighbor(Direction::East).unwrap();
        let before = game.mission.world.elapsed_moves();
        for (initial, changed, count) in [("t_door_c", "t_door_o", 2), ("t_door_o", "t_door_c", 1)]
        {
            game.mission
                .world
                .place_test_terrain(&zone, door, initial)
                .unwrap();
            let preview = Walk::plan(&game, door).unwrap();
            assert_eq!(preview.steps.len(), count);
            assert_eq!(preview.next(&game), Some('6'));
            game.mission
                .world
                .place_test_terrain(&zone, door, changed)
                .unwrap();
            assert_eq!(preview.next(&game), None);
            let next = Walk::plan(&game, door).unwrap();
            assert_eq!(next.steps.len(), 3 - count);
            assert_eq!(next.next(&game), Some('6'));
        }
        assert_eq!(game.mission.world.player(), here);
        assert_eq!(game.mission.world.elapsed_moves(), before);
        assert!(game.commands().is_empty());
    }

    /// A saved BN map can have a hot square without a visible gas cloud.
    /// A click may preview the route but must stop before committing the step.
    #[test]
    fn auto_walk_stops_before_lingering_radiation() {
        let game = crate::tests::traps::imported_hazards(None, 230, 42);
        let w = &game.mission.world;
        let target = w.player().neighbor(Direction::East).unwrap();
        let safe = w.player().neighbor(Direction::West).unwrap();
        assert_eq!(w.radiation_at(target), Some(230));
        assert!(w.fields_at(target).next().is_none());
        assert_eq!(Walk::plan(&game, safe).unwrap().next(&game), Some('4'));
        assert_eq!(Walk::plan(&game, target).unwrap().next(&game), None);
        assert!(game.commands().is_empty());
    }

    /// Preview and cancellation spend no turns. A partially completed walk
    /// serializes exactly like the same first step entered on the keyboard.
    #[test]
    fn partial_walk_has_only_committed_steps_in_the_checkpoint() {
        let mut live = game();
        let from = live.mission.world.player();
        let target = Point {
            x: from.x - 3,
            y: from.y,
        };
        let data = crate::tests::catalog();
        let before = crate::checkpoint::encode(data, &live).unwrap();
        let mut walk = Walk::plan(&live, target).unwrap();
        assert!(walk.due.is_none());
        assert_eq!(walk.steps.len(), 3);
        assert_eq!(crate::checkpoint::encode(data, &live).unwrap(), before);
        let ch = walk.next(&live).unwrap();
        assert_eq!(ch, '4');
        live.key(ch).unwrap();
        assert!(walk.advance(&live));
        let mut replay = game();
        replay.replay("4").unwrap();
        assert_eq!(
            crate::checkpoint::encode(data, &live).unwrap(),
            crate::checkpoint::encode(data, &replay).unwrap()
        );
        for _ in 0..2 {
            live.key(walk.next(&live).unwrap()).unwrap();
            walk.advance(&live);
        }
        assert_eq!(live.mission.world.player(), target);
        assert_eq!(live.commands(), "444");
    }

    /// A monster occupying the next square must halt travel before a bump
    /// attack. Map clicks on an adjacent object must only select its real id.
    #[test]
    fn encounters_halt_before_the_next_step_and_inspection_is_free() {
        let mut live = game();
        let from = live.mission.world.player();
        let target = Point {
            x: from.x - 3,
            y: from.y,
        };
        let walk = Walk::plan(&live, target).unwrap();
        let pos = walk.steps[0].1;
        let selection = interaction(&live.mission.world, pos, true).unwrap();
        let Act::Inspect(key, id) = selection else {
            panic!("ordinary item expected")
        };
        inspect(&mut live, key, id).unwrap();
        assert_eq!(live.mode, Mode::Nearby);
        assert_eq!(live.menu.id, Some(id));
        assert_eq!(live.mission.world.instance(id).unwrap().position, Some(pos));
        live.cancel();
        live.mission
            .world
            .spawn_enemy(pos, crt_core::ZombieKind::Basic)
            .unwrap();
        assert!(walk.next(&live).is_none());
        assert_eq!(live.mission.world.elapsed_moves(), 0);
        assert!(live.commands().is_empty());
    }

    /// Right-clicking a known trap fills in the same menu as the keyboard
    /// without spending a turn. Hidden traps never open this menu.
    #[test]
    fn trap_click_only_prepares_a_visible_disarm() {
        let mut game = crate::tests::traps::imported("tr_nailboard", 8);
        let target = game
            .mission
            .world
            .player()
            .neighbor(Direction::East)
            .unwrap();
        assert!(Walk::plan(&game, target).is_none());
        assert!(interaction(&game.mission.world, target, false).is_none());
        let Act::Inspect(key, index) = interaction(&game.mission.world, target, true).unwrap()
        else {
            panic!("expected trap inspector")
        };
        inspect(&mut game, key, index).unwrap();
        assert_eq!(game.mode, Mode::Homestead);
        assert_eq!(
            game.homestead.input,
            crate::controls::HomesteadInput::Disarm
        );
        assert_eq!(game.homestead.target, Direction::East);
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        game.key('.').unwrap();
        assert_eq!(game.commands(), "|6y.");
        assert_eq!(game.mission.world.trap_event().unwrap().recovered, 1);
        let mut hidden = crate::tests::traps::imported("tr_landmine_buried", 40);
        assert!(interaction(&hidden.mission.world, target, true).is_none());
        let walk = Walk::plan(&hidden, target).unwrap();
        assert!(walk.next(&hidden).is_some());
        hidden.key('5').unwrap();
        assert!(walk.next(&hidden).is_none());
        let shown = Snapshot::new(&game, Status::default(), Language::Ko);
        assert!(shown.trap.unwrap().contains("회수 1"));
        hidden.key('r').unwrap();
        let origin = hidden.mission.world.player();
        let mut walk = Walk::plan(
            &hidden,
            Point {
                x: origin.x,
                y: origin.y - 2,
            },
        )
        .unwrap();
        hidden.key(walk.next(&hidden).unwrap()).unwrap();
        assert_eq!(
            hidden.mission.world.trap_event().unwrap().outcome,
            crt_core::TrapOutcome::Spotted
        );
        assert_eq!(walk.steps.len(), 2);
        assert_eq!(hidden.mission.last.unwrap().0, Outcome::Moved);
        assert!(!walk.advance(&hidden));
    }
}
