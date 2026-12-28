//! A moving mouse is a local preview. Resolve its square and the next LOOK
//! action together so delayed inspection replies can never select a target.
use super::{Command, Point, Session};
use crate::{
    controls::{direction_for_key, Mode},
    view::{scene::MapWindow, screen::map_mode},
};

/// A pan is private to the browser. Validate the same map, time and
/// input context before opening the cursor, even on an unseen square.
pub(super) fn can_start(game: &Session, origin: [i32; 3], at: Point, action: u64) -> bool {
    let Some(window) = MapWindow::for_mission(&game.mission) else {
        return false;
    };
    let world = &game.mission.world;
    game.mode == Mode::Move
        && game.question.is_none()
        && game.lessons.is_empty()
        && map_mode(game)
        && !game.mission.phase.finished()
        && world.arrest_question().is_none()
        && world.animal_work().is_none()
        && world.pet_stash_activity().is_none()
        && game.action_number() == action
        && origin
            == [
                window.origin[0],
                window.origin[1],
                i32::from(world.elevation()),
            ]
        && window.contains(at, &game.mission)
}

/// A stale pointer must not become a gameplay key after a floor change,
/// a route, a closed cursor, or a switch to another prompt.
pub(super) fn resolve(
    game: &mut Session,
    [x, y, z]: [i32; 3],
    at: Point,
    key: char,
) -> Option<Command> {
    let cursor = game.look_cursor()?;
    let window = MapWindow::for_mission(&game.mission)?;
    let floor = game.mission.world.elevation().checked_add(cursor.dz)?;
    if [x, y] != window.origin
        || z != i32::from(floor)
        || !window.contains(at, &game.mission)
        || game.start_menu_visible()
    {
        return None;
    }
    if let Some(dir) = direction_for_key(key) {
        let at = cursor.scroll(game, at, dir, |p| window.contains(p, &game.mission));
        return Some(Command::WindowClick { at });
    }
    match key {
        // Zoom centers the current pointer without selecting or opening it.
        ' ' => Some(Command::WindowClick { at }),
        '.' | 'e' | 'v' | 'f' | 'T' | '<' | '>' => {
            game.move_look_cursor(at).ok()?;
            Some(Command::Key { key })
        }
        _ => None,
    }
}
