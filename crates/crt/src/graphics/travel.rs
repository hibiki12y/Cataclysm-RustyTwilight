//! A route is a client-side preview. The only persistent changes are the
//! ordinary numbered steps already recorded by Session and its autosave.
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use super::{Command, Mode, Session};
use crate::controls::{step_key, CommunityMenu, VehicleMenu};
use crt_core::{Direction, Outcome, Point, World};

pub(super) struct Walk {
    pub target: Point,
    pub steps: VecDeque<(Direction, Point)>,
    pub due: Option<Instant>,
}

impl Walk {
    pub fn plan(game: &Session, target: Point) -> Option<Self> {
        let world = &game.mission.world;
        let known =
            |p| !world.senses_enabled() || world.can_see(p) || world.remembered(p).is_some();
        let mut here = world.player();
        if game.mode != Mode::Move
            || game.mission.phase.finished()
            || target == here
            || !known(target)
        {
            return None;
        }
        let mut steps = VecDeque::new();
        let mut opened = None;
        for dir in world.walking_route(target)?.steps {
            let next = here.neighbor(dir)?;
            if !known(next) {
                return None;
            }
            steps.push_back((dir, next));
            // The pathfinder lists a closed door twice, first to open it.
            if opened != Some(next) && world.map().standing_cost(next).is_none() {
                opened = Some(next);
            } else {
                here = next;
                opened = None;
            }
        }
        (here == target).then_some(Self {
            target,
            steps,
            due: None,
        })
    }

    pub fn next(&self, game: &Session) -> Option<char> {
        let &(direction, pos) = self.steps.front()?;
        let world = &game.mission.world;
        if game.mode != Mode::Move
            || game.mission.phase.finished()
            || world.boarded_vehicle().is_some()
            || world.webbed() > 0
            || world.mount_webbed() > 0
            || world.grabbed()
            || world.player().neighbor(direction) != Some(pos)
            || world.senses_enabled() && !world.can_see(pos)
            || world.dangerous_trap(pos)
            || world.fields_at(pos).next().is_some()
            || world.radiation_at(pos).is_some_and(|n| n > 0)
            || world.map().at(pos)?.terrain.flags.contains("DEEP_WATER")
            || world.npc_at(pos).is_some()
            || world.vehicle_at(pos).is_some()
            || world.monsters().iter().any(|m| {
                m.position != world.player()
                    && (m
                        .position
                        .x
                        .abs_diff(pos.x)
                        .max(m.position.y.abs_diff(pos.y))
                        <= 1)
                    && (!world.senses_enabled() || world.can_see(m.position))
            })
        {
            return None;
        }
        Some(step_key(direction))
    }

    pub fn advance(&mut self, game: &Session) -> bool {
        let world = &game.mission.world;
        self.steps.pop_front();
        self.due = Some(Instant::now() + Duration::from_millis(165));
        !self.steps.is_empty()
            && world.player() != self.target
            && !game.mission.phase.finished()
            && !world.trap_alert()
            && world.damage_taken() == 0
            && world.last_hit_part().is_none()
            && world.webbed() == 0
            && world.mount_webbed() == 0
            && !world.grabbed()
            && matches!(
                game.mission.last,
                Some((Outcome::Moved | Outcome::Opened, _))
            )
    }
}

/// Click a visible neighbor or a vehicle mount to open its own console.
/// Right-click an accessible stack to select its exact physical id.
pub(super) fn interaction(world: &World, pos: Point, items: bool) -> Option<Command> {
    if (world.senses_enabled() && !world.can_see(pos)) || !world.can_access_items(pos) {
        return None;
    }
    if items {
        if world.can_disarm_trap(pos) {
            if pos == world.player() {
                return Some(Command::Inspect('|', u64::from('5')));
            }
            let dir = Direction::ALL
                .into_iter()
                .find(|d| world.player().neighbor(*d) == Some(pos))?;
            return Some(Command::Inspect('|', u64::from(step_key(dir))));
        }
        if let Some(it) = world.instances().find(|it| it.position == Some(pos)) {
            return Some(Command::Inspect(',', it.id));
        }
    }
    if let Some(i) = CommunityMenu::neighbors(world).position(|npc| npc.position == pos) {
        return Some(Command::Inspect('"', i as u64));
    }
    if let Some(i) = VehicleMenu::nearby(world)
        .iter()
        .position(|v| v.occupies(pos))
    {
        return Some(Command::Inspect('$', i as u64));
    }
    None
}

/// Move the free aiming cursor through the normal input path. Confirming
/// a target still requires a separate click or the ordinary fire key.
pub(super) fn aim(game: &mut Session, target: Point) -> anyhow::Result<()> {
    use anyhow::{ensure, Context};
    let mut from = game.aim.context("missing aiming cursor")?.target;
    ensure!(
        game.mode == Mode::Aim && game.mission.world.map().at(target).is_some(),
        "target outside the map"
    );
    if from != target {
        for next in from.line_to(target) {
            let dir = Direction::ALL
                .into_iter()
                .find(|&d| from.neighbor(d) == Some(next))
                .context("invalid cursor step")?;
            game.key(step_key(dir))?;
            from = next;
        }
    }
    Ok(())
}

pub(super) fn inspect(game: &mut Session, key: char, index: u64) -> anyhow::Result<()> {
    game.key(key)?;
    if key == '|' {
        let dir = u8::try_from(index)?;
        game.key('y')?;
        game.key(char::from(dir))?;
    } else if key == ',' {
        for ch in index.to_string().chars() {
            game.key(ch)?;
        }
    } else {
        for _ in 0..index {
            game.key(']')?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::Start;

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
        let Command::Inspect(key, id) = selection else {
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
        let Command::Inspect(key, index) = interaction(&game.mission.world, target, true).unwrap()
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
        let panel = crate::view::graphical::Panel::new(&game, crate::view::Language::Ko);
        assert!(panel.trap.unwrap().contains("회수 1"));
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

#[cfg(test)]
mod aim_tests {
    use super::*;
    use crate::{checkpoint, mission::Start};

    /// Moving directly to a distant reticle must produce the same cursor
    /// checkpoint and committed shot as the corresponding keyboard route.
    #[test]
    fn distant_reticle_is_free_and_uses_the_normal_recording_path() {
        let d = crate::tests::catalog();
        let start = Start {
            seed: Some(42),
            survivor: Some(crt_core::Survivor::new(d)),
            combat: true,
            ranged: true,
            injury_start: Some(crate::mission::InjuryStart::default()),
            ranged_kit: Some("glock_19"),
            ..Default::default()
        };
        let mut clicked = Session::new(start.build(d, None).unwrap());
        clicked.replay(":*").unwrap();
        let mut typed = Session::new(clicked.initial.clone());
        typed.replay(":*444").unwrap();
        let before = clicked.mission.world.elapsed_moves();
        let target = typed.aim.unwrap().target;
        aim(&mut clicked, target).unwrap();
        assert_eq!(clicked.mission.world.elapsed_moves(), before);
        let same = |a: &Session, b: &Session| {
            assert_eq!(
                checkpoint::encode(d, a).unwrap(),
                checkpoint::encode(d, b).unwrap()
            )
        };
        same(&clicked, &typed);
        assert!(aim(&mut clicked, Point { x: u16::MAX, y: 0 }).is_err());
        same(&clicked, &typed);
        clicked.key('.').unwrap();
        typed.key('.').unwrap();
        assert!(clicked.mission.world.elapsed_moves() > before);
        same(&clicked, &typed);
    }
}
