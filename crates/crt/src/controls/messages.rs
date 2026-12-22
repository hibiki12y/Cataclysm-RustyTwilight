//! The list of past messages. Reading and searching it is free. Only
//! erasing it is an action.
use anyhow::{bail, ensure, Result};

use super::{
    panels::{Deed, Step},
    PanelDef, Session,
};
use crate::view::messages::list;

pub(super) const PANEL: PanelDef = PanelDef {
    id: "messages",
    key: Some('\\'),
    label: ("메시지 기록", "Message log"),
    // Also after the end, to read what happened.
    available: |_| true,
    open: |_| Step::Free,
    content: list,
    choose,
};

/// The key that erases all messages.
pub(crate) const ERASE: char = 'e';

fn choose(game: &mut Session, _: u64, deed: &Deed) -> Result<Step> {
    let Deed::Act(ERASE) = deed else {
        bail!("no such action in the message list");
    };
    ensure!(!game.mission.phase.finished(), "the game has ended");
    game.history.clear();
    Ok(Step::Changed)
}
