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
/// The field of the question before they are gone for good.
const SURE: &str = "erase";

/// Nothing brings the messages back, also not those that a search hides, so
/// the list asks first.
fn choose(game: &mut Session, _: u64, deed: &Deed) -> Result<Step> {
    ensure!(!game.mission.phase.finished(), "the game has ended");
    match deed {
        Deed::Act(ERASE) => Ok(Step::Text {
            field: SURE,
            label: ("모든 메시지를 지우려면 y", "Type y to erase all messages"),
            text: String::new(),
            limit: 4,
        }),
        // A Korean keyboard types that key as a vowel.
        Deed::Text { field, text } if field == SURE => {
            if !matches!(text.trim(), "y" | "Y" | "ㅛ") {
                return Ok(Step::Free);
            }
            game.history.clear();
            Ok(Step::Changed)
        }
        _ => bail!("no such action in the message list"),
    }
}
