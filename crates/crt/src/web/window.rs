//! Accept clicks in the same coordinate space as the rendered snapshot. A
//! click across a seam must pass the same checks as a keyboard step.
use crt_core::{Direction, Point};

use crate::{
    client::{Button, Command},
    controls::{step_key, Mode, Session},
    view::scene::MapWindow,
};

pub(super) fn local_command(command: Command, game: &Session, in_slots: bool) -> Command {
    let Command::Click { x, y, button } = command else {
        return command;
    };
    let Some(window) = MapWindow::for_mission(&game.mission) else {
        return command;
    };
    let at = Point { x, y };
    if let Some(Point { x, y }) = window.local(at, &game.mission) {
        return Command::Click { x, y, button };
    }
    let world = &game.mission.world;
    if button == Button::Primary
        && !in_slots
        && !game.start_menu_visible()
        && game.mode == Mode::Move
        && !game.mission.phase.finished()
        && game.stair_push.is_none()
        && game.theft.is_none()
        && world.arrest_question().is_none()
        && world.animal_work().is_none()
        && world.pet_stash_activity().is_none()
        && world.boarded_vehicle().is_none()
    {
        let mut here = world.player();
        here.x += window.padding;
        here.y += window.padding;
        if let Some(dir) = Direction::ALL
            .into_iter()
            .find(|&dir| here.neighbor(dir) == Some(at))
        {
            return Command::Key { key: step_key(dir) };
        }
        if x < world.map().width() + 2 * window.padding
            && y < world.map().height() + 2 * window.padding
        {
            return Command::WindowClick { at };
        }
    }
    // Never interpret a click in the margin as a different, valid local tile.
    // The normal click handler can still cancel a route or a directional prompt.
    Command::Click {
        x: u16::MAX,
        y: u16::MAX,
        button,
    }
}
