//! Accept clicks in the same coordinate space as the rendered snapshot. A
//! click across a seam must pass the same checks as a keyboard step.
use crt_core::{Direction, Point};

use crate::{
    client::{self, keys, Button, Command, Desk, Reply},
    controls::{direction_for_key, step_key, Mode, Session},
    view::{scene::MapWindow, screen::map_mode},
};

#[cfg(test)]
mod tests;

/// Both room servers receive positions in the displayed window. Resolve
/// them once, before the shared client interprets the action or records it.
pub(super) fn apply<'a>(command: Command, game: &mut Session<'a>, desk: Desk<'_, 'a, '_>) -> Reply {
    let command = local_command(command, game, desk.slots.selected.is_some());
    client::apply(command, game, desk)
}

pub(super) fn local_command(command: Command, game: &Session, in_slots: bool) -> Command {
    let Some(window) = MapWindow::for_mission(&game.mission) else {
        return command;
    };
    let world = &game.mission.world;
    let command = if let Command::MapClick {
        origin,
        at: [x, y],
        action,
        mode,
        button,
        travel,
    } = command
    {
        let floor =
            i32::from(world.elevation()) + i32::from(game.look_cursor().map_or(0, |c| c.dz));
        let at = Point { x, y };
        if in_slots
            || game.question.is_some()
            || !map_mode(game)
            || mode != game.mode
            || action != game.action_number()
            || origin != [window.origin[0], window.origin[1], floor]
            || !window.contains(at, &game.mission)
        {
            // Unresolved web clicks are ignored before modal handling.
            return command;
        }
        if travel
            && button == Button::Primary
            && mode == Mode::Move
            && world.boarded_vehicle().is_none()
        {
            if game.mission.phase.finished()
                || world.arrest_question().is_some()
                || world.animal_work().is_some()
                || world.pet_stash_activity().is_some()
            {
                return command;
            }
            // BN previews even a one-square route. A click on the player's
            // own square cancels it without waiting a turn or picking up items.
            return if window.local(at, &game.mission) == Some(world.player()) {
                Command::Stop {}
            } else {
                Command::WindowClick { at }
            };
        }
        Command::Click { x, y, button }
    } else {
        command
    };
    if !in_slots && !game.start_menu_visible() && game.question.is_none() {
        if let Some(look) = look_command(&command, game, window) {
            return look;
        }
    }
    let Command::Click { x, y, button } = command else {
        return command;
    };
    let at = Point { x, y };
    if let Some(Point { x, y }) = window.local(at, &game.mission) {
        return Command::Click { x, y, button };
    }
    if button == Button::Primary
        && !in_slots
        && game.question.is_none()
        && (matches!(game.mode, Mode::Open | Mode::Close)
            || game.choosing_adjacent()
                && game.panel().is_some_and(|m| {
                    matches!(m.id.as_str(), "examine" | "pickup" | "smash" | "drop_adj")
                }))
    {
        let mut here = world.player();
        window.translate(&mut here);
        if let Some(dir) = Direction::ALL
            .into_iter()
            .find(|&dir| here.neighbor(dir) == Some(at))
        {
            return Command::Key { key: step_key(dir) };
        }
    }
    if !in_slots
        && !game.start_menu_visible()
        && game.question.is_none()
        && game.mode == Mode::Move
        && !game.mission.phase.finished()
        && game.stair_push.is_none()
        && game.stair_one_way.is_none()
        && game.theft.is_none()
        && world.arrest_question().is_none()
        && world.animal_work().is_none()
        && world.pet_stash_activity().is_none()
        && world.boarded_vehicle().is_none()
    {
        let mut here = world.player();
        window.translate(&mut here);
        if let Some(dir) = Direction::ALL
            .into_iter()
            .find(|&dir| here.neighbor(dir) == Some(at))
        {
            return match button {
                Button::Primary => Command::Key { key: step_key(dir) },
                Button::Secondary => Command::WindowAdjacent { direction: dir },
            };
        }
        if button == Button::Primary && window.contains(at, &game.mission) {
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

/// The server owns the look cursor. A direction and a first click only move
/// it. A second click at exactly the same projected coordinate opens details.
fn look_command(command: &Command, game: &Session, window: MapWindow) -> Option<Command> {
    let cursor = game.look_cursor()?;
    let focus = window.project(cursor.relative())?;
    let key = match *command {
        Command::Click {
            x,
            y,
            button: Button::Primary,
        } => {
            let at = Point { x, y };
            if !window.contains(at, &game.mission) {
                return None;
            }
            return Some(if at == focus {
                Command::Key { key: '.' }
            } else {
                Command::WindowClick { at }
            });
        }
        Command::Key { key } => key,
        Command::Press { key } => match keys::translate(key, game)? {
            Command::Key { key } => key,
            _ => return None,
        },
        _ => return None,
    };
    let at = cursor.scroll(game, focus, direction_for_key(key)?, |p| {
        window.contains(p, &game.mission)
    });
    Some(Command::WindowClick { at })
}
