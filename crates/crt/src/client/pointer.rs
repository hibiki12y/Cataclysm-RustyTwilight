//! Meaning of a click on a map square, without pixels. Both buttons lead to
//! the same keys as the keyboard, so a click never has a rule of its own.

use crt_core::{Direction, Point, World};

use super::{walk::Walk, Button, Command};
use crate::controls::{step_key, CommunityMenu, Mode, Session, VehicleMenu};

/// What a click leads to. The last three need more than one key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Command(Command),
    Preview { at: Point, window: bool },
    Aim(Point),
    Inspect(char, u64),
}

impl Act {
    fn key(key: char) -> Self {
        Self::Command(Command::Key { key })
    }
}

/// The square of the numeric keypad for a neighbor, or 5 for no offset.
fn keypad(dx: i32, dy: i32) -> char {
    let index = (dy.signum() + 1) * 3 + dx.signum() + 1;
    char::from(b"789456123"[index as usize])
}

/// A pending pet transfer or animal work has to be finished with its menu.
fn occupied(world: &World) -> bool {
    world.pet_stash_activity().is_some() || world.animal_work().is_some()
}

/// None when the square has no meaning in the current state.
pub(crate) fn click(game: &Session, walk: Option<&Walk>, at: Point, button: Button) -> Option<Act> {
    let world = &game.mission.world;
    let on_map = !game.start_menu_visible() && world.map().at(at).is_some() && !occupied(world);
    match button {
        Button::Secondary if walk.is_some() => Some(Act::Command(Command::Stop {})),
        // BN TARGET uses SELECT for the reticle and FIRE for the right
        // button. A second tap on an already selected tile must stay free.
        _ if game.mode == Mode::Aim && game.mission.scenario_world() => {
            on_map.then(|| match button {
                Button::Primary => Act::Aim(at),
                Button::Secondary => Act::key('.'),
            })
        }
        Button::Secondary
            if game.mode != Mode::Move || game.stair_push.is_some() || game.theft.is_some() =>
        {
            Some(Act::Command(Command::Back {}))
        }
        Button::Secondary => {
            (on_map && !game.mission.phase.finished() && world.boarded_vehicle().is_none())
                .then(|| interaction(world, at, true))?
        }
        Button::Primary => (on_map
            && game.stair_push.is_none()
            && game.theft.is_none()
            && matches!(
                game.mode,
                Mode::Move | Mode::Aim | Mode::Open | Mode::Close | Mode::Reach
            )
            || on_map && game.map_cursor().is_some())
        .then(|| select(game, walk, at))?,
    }
}

fn select(game: &Session, walk: Option<&Walk>, at: Point) -> Option<Act> {
    let world = &game.mission.world;
    let cursor = game.map_cursor().map(|cursor| cursor.at);
    let aim = game.aim.map(|aim| aim.target);
    let here = cursor.or(aim).unwrap_or(world.player());
    let dx = i32::from(at.x) - i32::from(here.x);
    let dy = i32::from(at.y) - i32::from(here.y);
    let near = dx.abs().max(dy.abs()) <= 1;
    if game.mode == Mode::Move && world.boarded_vehicle().is_some() {
        let key = match (dx, dy) {
            (0, 0) if world.passenger_only() => '$',
            // A rider walks to a neighbour square.
            _ if world.rider() && near => step_key(
                Direction::ALL
                    .into_iter()
                    .find(|&dir| world.player().neighbor(dir) == Some(at))?,
            ),
            _ if world.passenger_only() => return None,
            (0, 0) => '5',
            (0, -1) => 'w',
            (0, 1) => 's',
            (-1, 0) => 'a',
            (1, 0) => 'd',
            _ => return None,
        };
        return Some(Act::key(key));
    }
    if game.mode == Mode::Move && !game.mission.phase.finished() {
        if walk.is_some_and(|walk| walk.targets_local(at)) {
            return Some(Act::Command(Command::Walk {}));
        }
        if let Some(action) = interaction(world, at, false) {
            return Some(action);
        }
        if !near {
            return Some(Act::Preview { at, window: false });
        }
    }
    if dx == 0 && dy == 0 {
        return Some(Act::key('.'));
    }
    // A directional click can spend moves. Route it through the same key
    // as an arrow so the client also performs any autosave that is due.
    if game.choosing_adjacent() {
        return near.then(|| Act::key(keypad(dx, dy)));
    }
    if game.mode == Mode::Aim || cursor.is_some() {
        return Some(Act::Aim(at));
    }
    // Directional prompts accept the clicked bearing even at reach.
    let bearing = matches!(game.mode, Mode::Open | Mode::Close | Mode::Reach)
        && (dx == 0 || dy == 0 || dx.abs() == dy.abs());
    (near || bearing).then(|| Act::key(keypad(dx, dy)))
}

/// Click a visible neighbor or a vehicle mount to open its own console.
/// Right-click an accessible stack to select its exact physical id.
pub(super) fn interaction(world: &World, pos: Point, items: bool) -> Option<Act> {
    if (world.senses_enabled() && !world.can_see(pos)) || !world.can_access_items(pos) {
        return None;
    }
    if let Some(i) = CommunityMenu::neighbors(world).position(|npc| npc.position == pos) {
        return Some(Act::Inspect('"', i as u64));
    }
    if items {
        if world.can_disarm_trap(pos) {
            if pos == world.player() {
                return Some(Act::Inspect('|', u64::from('5')));
            }
            let dir = Direction::ALL
                .into_iter()
                .find(|d| world.player().neighbor(*d) == Some(pos))?;
            return Some(Act::Inspect('|', u64::from(step_key(dir))));
        }
        let reached = world.can_pick_up_at(pos);
        if let Some(it) = world
            .instances()
            .find(|it| reached && it.position == Some(pos))
        {
            return Some(Act::Inspect(',', it.id));
        }
    }
    if let Some(i) = VehicleMenu::nearby(world)
        .iter()
        .position(|v| v.occupies(pos))
    {
        return Some(Act::Inspect('$', i as u64));
    }
    None
}

/// Move the free cursor of a list or of a weapon. The aiming cursor goes
/// through the normal input path. Confirming a target still requires a
/// separate fire command.
pub(super) fn aim(game: &mut Session, target: Point) -> anyhow::Result<()> {
    use anyhow::{ensure, Context};
    if game.map_cursor().is_some() {
        return game.move_cursor(target);
    }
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

#[cfg(test)]
mod click_tests {
    use super::super::tests::{assert_same, campaign, checkout, encode, Table};
    use super::super::{Refused, Reply};
    use super::*;
    use crate::{
        checkpoint,
        mission::{CampaignRules, Start},
        tests::traps::{imported, imported_hazards},
    };
    use Button::{Primary, Secondary};

    fn beside(game: &Session, dx: i32, dy: i32) -> Point {
        let at = game.mission.world.player();
        Point {
            x: u16::try_from(i32::from(at.x) + dx).unwrap(),
            y: u16::try_from(i32::from(at.y) + dy).unwrap(),
        }
    }

    fn click(table: &mut Table, at: Point, button: Button, game: &mut Session<'static>) {
        let reply = table.click(at, button, game);
        assert!(matches!(reply, Reply::Done), "{at:?}: {reply:?}");
    }

    /// A click on a far square only shows a route. The next click starts it
    /// and every Stride is one step, equal to its key, also after a save and
    /// load on the way. Any other command, or a second Walk, ends the route.
    #[test]
    fn a_far_click_walks_one_key_per_stride() {
        let (data, maps) = checkout();
        let mut game = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&game);
        let mut typed = Session::new(game.initial.clone());
        let target = (-3..=3)
            .flat_map(|dx| [-3, 3].map(|dy| (dx, dy)))
            .map(|(dx, dy)| beside(&game, dx, dy))
            .find(|&at| Walk::plan(&game, at).is_some_and(|walk| walk.steps.len() == 3))
            .expect("open floor three steps away");
        let before = encode(&game);
        table.refused(Command::Walk {}, &mut game, Refused::NotNow);
        click(&mut table, target, Primary, &mut game);
        table.refused(Command::Stride {}, &mut game, Refused::NotNow);
        assert!(encode(&game) == before);
        click(&mut table, target, Primary, &mut game);
        assert!(encode(&game) == before);
        for done in [1, 2] {
            let walk = table.walk.as_ref().unwrap();
            let (key, square) = (walk.next(&game).unwrap(), walk.steps[0].1);
            table.done(Command::Stride {}, &mut game);
            assert_eq!(game.mission.world.player(), square);
            assert_eq!(game.commands().chars().count(), done);
            typed.key(key).unwrap();
            assert_same(&game, &typed, key);
        }

        // The route is no part of a save. A resumed game plans a new one.
        table.done(Command::Save {}, &mut game);
        assert!(table.walk.is_none());
        let bytes = encode(&game);
        let mut game = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        let far = (-3..=3)
            .flat_map(|dx| [-3, 3].map(|dy| (dx, dy)))
            .map(|(dx, dy)| beside(&game, dx, dy))
            .find(|&at| Walk::plan(&game, at).is_some())
            .expect("known floor");
        for end in [Command::Stop {}, Command::Back {}, Command::Walk {}] {
            click(&mut table, far, Primary, &mut game);
            table.done(Command::Walk {}, &mut game);
            table.done(end, &mut game);
            assert!(table.walk.is_none());
        }
        click(&mut table, far, Primary, &mut game);
        click(&mut table, far, Secondary, &mut game);
        assert!(table.walk.is_none());
        assert!(encode(&game) == bytes);
        table.walk = Walk::plan(&game, target);
        table.done(Command::Walk {}, &mut game);
        let key = table.walk.as_ref().unwrap().next(&game).unwrap();
        table.done(Command::Stride {}, &mut game);
        typed.key(key).unwrap();
        assert_same(&game, &typed, key);
        assert_eq!(game.mission.world.player(), target);
        assert!(table.walk.is_none());

        // A square outside the map has no meaning and changes nothing.
        let outside = Point {
            x: u16::MAX,
            y: u16::MAX,
        };
        for button in [Primary, Secondary] {
            assert!(matches!(
                table.click(outside, button, &mut game),
                Reply::Ignored
            ));
        }
    }

    /// A route that meets radiation stops before the step. The refusal has
    /// its own kind, takes no time and forgets the route.
    #[test]
    fn a_blocked_stride_reports_the_stop() {
        let mut game = imported_hazards(None, 230, 42);
        let mut table = Table::new(&game);
        let before = encode(&game);
        table.walk = Walk::plan(&game, beside(&game, 1, 0));
        table.done(Command::Walk {}, &mut game);
        table.refused(Command::Stride {}, &mut game, Refused::WalkStopped);
        assert!(table.walk.is_none());
        assert!(encode(&game) == before);
    }

    /// Each neighbor stands for one key of the numeric keypad, on the map
    /// and in a direction prompt, and the own square for the waiting key.
    #[test]
    fn a_neighbor_click_equals_its_keypad_key() {
        for (key, dx, dy) in [
            ('7', -1, -1),
            ('8', 0, -1),
            ('9', 1, -1),
            ('4', -1, 0),
            ('.', 0, 0),
            ('6', 1, 0),
            ('1', -1, 1),
            ('2', 0, 1),
            ('3', 1, 1),
        ] {
            let mut game = imported_hazards(None, 0, 8);
            let mut table = Table::new(&game);
            let mut typed = imported_hazards(None, 0, 8);
            let at = beside(&game, dx, dy);
            click(&mut table, at, Primary, &mut game);
            typed.key(key).unwrap();
            assert_same(&game, &typed, key);
            assert_eq!(game.commands(), key.to_string());
        }
        // In a list the map is covered, so a click has no meaning.
        let mut game = imported_hazards(None, 0, 8);
        let mut table = Table::new(&game);
        table.type_keys(";", &mut game);
        let at = beside(&game, 1, 0);
        assert!(matches!(
            table.click(at, Primary, &mut game),
            Reply::Ignored
        ));
        click(&mut table, at, Secondary, &mut game);
        assert_eq!(game.mode, Mode::Move);
    }

    /// Click a bicycle to open its own console, then board it and steer with
    /// clicks beside it. Keys give the same bytes at every stage.
    /// Pinned because residents fighting at the doorway delay this route.
    #[test]
    fn vehicle_clicks_equal_the_console_and_driving_keys() {
        let route = "aeddvawssssssssssssss1aaa";
        let mut game = campaign(CampaignRules::pinned(), None);
        let mut table = Table::new(&game);
        table.type_keys(route, &mut game);
        let mut typed = Session::new(game.initial.clone());
        typed.replay(route).unwrap();
        let near = VehicleMenu::nearby(&game.mission.world);
        let squares: Vec<_> = near
            .iter()
            .enumerate()
            .filter_map(|(i, vehicle)| {
                let at = vehicle
                    .parts
                    .iter()
                    .filter_map(|part| vehicle.position(part.offset))
                    .find(|&at| game.mission.world.can_access_items(at))?;
                Some((i, at))
            })
            .collect();
        assert!(!squares.is_empty());
        for (i, at) in squares {
            click(&mut table, at, Primary, &mut game);
            typed.replay(&format!("${}", "]".repeat(i))).unwrap();
            assert_eq!(game.mode, Mode::Vehicle);
            assert_same(&game, &typed, ());
            table.done(Command::Back {}, &mut game);
            typed.cancel();
        }
        table.type_keys("$b$ew", &mut game);
        table.done(Command::Save {}, &mut game);
        for (key, dx, dy) in [
            ('w', 0, -1),
            ('a', -1, 0),
            ('s', 0, 1),
            ('d', 1, 0),
            ('5', 0, 0),
        ] {
            table.done(Command::Slot { index: Some(0) }, &mut game);
            let _ = table.send(Command::Load {}, &mut game);
            table.done(Command::Load {}, &mut game);
            let mut typed = Session::new(game.initial.clone());
            typed.replay(route).unwrap();
            typed.replay("$b$ew").unwrap();
            assert_same(&game, &typed, key);
            let far = beside(&game, 3, 0);
            let reply = table.click(far, Primary, &mut game);
            assert!(matches!(reply, Reply::Ignored));
            let at = beside(&game, dx, dy);
            click(&mut table, at, Primary, &mut game);
            typed.key(key).unwrap();
            assert_same(&game, &typed, key);
        }
    }

    /// The secondary button selects a stack by its number and prepares the
    /// disarming of a visible trap. Both are free until they are confirmed.
    #[test]
    fn item_and_trap_clicks_equal_their_keys() {
        let data = crate::tests::catalog();
        let start = Start {
            seed: Some(42),
            survivor: Some(crt_core::Survivor::new(data)),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, None).unwrap());
        let mut table = Table::new(&game);
        let world = &game.mission.world;
        let west = beside(&game, -1, 0);
        let id = world
            .instances()
            .find(|item| item.position == Some(west))
            .unwrap()
            .id;
        let mut typed = Session::new(game.initial.clone());
        click(&mut table, west, Secondary, &mut game);
        typed.replay(&format!(",{id}")).unwrap();
        assert_eq!((game.mode, game.menu.id), (Mode::Nearby, Some(id)));
        assert_same(&game, &typed, ());
        assert_eq!(game.mission.world.elapsed_moves(), 0);

        let mut game = imported("tr_nailboard", 8);
        let mut table = Table::new(&game);
        let mut typed = imported("tr_nailboard", 8);
        let trap = beside(&game, 1, 0);
        table.refused(
            Command::Click {
                x: trap.x,
                y: trap.y + 40,
                button: Primary,
            },
            &mut game,
            Refused::Unreachable,
        );
        click(&mut table, trap, Secondary, &mut game);
        typed.replay("|y6").unwrap();
        assert_eq!(game.mission.world.elapsed_moves(), 0);
        assert_same(&game, &typed, ());
        table.press(super::super::Input::Enter, &mut game);
        typed.key('.').unwrap();
        assert_same(&game, &typed, ());
        assert_eq!(game.mission.world.trap_event().unwrap().recovered, 1);
    }

    /// While aiming, a click moves the sight without spending time and a
    /// second click on the same square fires, as the arrows and Enter do.
    #[test]
    fn an_aim_click_equals_the_cursor_keys() {
        let data = crate::tests::catalog();
        let start = Start {
            seed: Some(42),
            survivor: Some(crt_core::Survivor::new(data)),
            combat: true,
            ranged: true,
            injury_start: Some(crate::mission::InjuryStart::default()),
            ranged_kit: Some("glock_19"),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, None).unwrap());
        let mut table = Table::new(&game);
        table.type_keys(":*", &mut game);
        let mut typed = Session::new(game.initial.clone());
        typed.replay(":*444").unwrap();
        let target = typed.aim.unwrap().target;
        click(&mut table, target, Primary, &mut game);
        assert_same(&game, &typed, ());
        let before = game.mission.world.elapsed_moves();
        click(&mut table, target, Primary, &mut game);
        typed.key('.').unwrap();
        assert!(game.mission.world.elapsed_moves() > before);
        assert_same(&game, &typed, ());
    }
}
