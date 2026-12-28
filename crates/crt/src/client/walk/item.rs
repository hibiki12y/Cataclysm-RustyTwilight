//! V travel uses the same visible, filtered row and window coordinates as
//! the nearby reticle. A browser never supplies the destination itself.

use super::{MapWindow, Mode, Session, Walk};
use crate::{
    client::{Command, Refusal, Refused},
    controls::look::LIST_ITEMS,
    view::{panels, Language},
};
use std::time::Instant;

impl Walk {
    /// A physical T uses the live selection. A button also has to match the
    /// exact action offered for that row, including after a tab or filter change.
    pub(in crate::client) fn from_item(
        game: &mut Session,
        expected: Option<u64>,
    ) -> Result<Self, Refusal> {
        let gone = || Refused::Gone.because("the nearby item selection changed");
        let list = panels::current(game, Language::default())
            .filter(|list| list.id == LIST_ITEMS.id)
            .ok_or_else(gone)?;
        let offered = list.actions.iter().any(|action| {
            matches!(&action.pick, Command::Choose { row, action: 'T', .. }
                if expected.map_or(true, |id| id == *row))
        });
        if !offered {
            return Err(gone());
        }
        let target = list
            .nearby
            .and_then(|preview| preview.at)
            .ok_or_else(gone)?;
        let window = MapWindow::for_mission(&game.mission).ok_or_else(gone)?;
        let mut route = Self::next_to(game, window, target)
            .ok_or_else(|| Refused::Unreachable.because("no known route next to this item"))?;

        // Run the ordinary first-stride checks before closing the list. A
        // failed crossing or a visible threat leaves the filter and row intact.
        game.mode = Mode::Move;
        if route.next(game).is_none() {
            game.mode = Mode::Panel;
            return Err(Refused::WalkStopped.because("the way to this item is unsafe"));
        }
        game.cancel();
        route.due = Some(Instant::now());
        Ok(route)
    }
}

#[cfg(test)]
mod tests;
