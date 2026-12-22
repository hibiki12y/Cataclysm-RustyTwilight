//! News of events that waited for their moment, such as the police robots.

use crt_core::{TimedEventNotice, MOVES_PER_TURN};

use super::{fit_name, View, DANGER};
use crate::mission::Mission;

impl View {
    /// Tell of what a waiting event did during the last action.
    pub(super) fn timed_event_line(&self, game: &Mission, cols: u16) -> Option<String> {
        let report = game.world.timed_event_report()?;
        let (_, spent) = game.last?;
        let start = game.world.elapsed_moves().saturating_sub(spent);
        if report.second * u64::from(MOVES_PER_TURN) <= start {
            return None;
        }
        let text = match report.notice {
            TimedEventNotice::Eyebot => self.language.text(
                "  근처에 아이봇이 급강하했습니다!",
                "  An eyebot swoops down nearby!",
            ),
        };
        Some(self.paint(DANGER, fit_name(text, cols.into())))
    }
}
