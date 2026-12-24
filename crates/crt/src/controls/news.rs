//! What happened to the survivor on their own, told once: it goes to the
//! message log, and the notable ones also stand on the notice line.

use crt_core::WorldNews;

use super::Session;
use crate::{messages::Message, view::news::line};

impl Session<'_> {
    /// The lines for what the world queued during the last action.
    pub(crate) fn world_news(&mut self) -> Vec<Message> {
        let news = self.mission.world.take_news();
        let catalog = self.mission.world.map().catalog();
        let lines: Vec<_> = news
            .iter()
            .filter_map(|news| Some((news, line(catalog, news)?)))
            .collect();
        // What the line of the action does not say also stands on the screen.
        let loud = lines.iter().find(|(news, _)| {
            use WorldNews::*;
            matches!(news, Achievement(_) | SlimeTorn | SlimeBorn | SlimeHemmed)
        });
        if let Some((_, message)) = loud {
            if self.report.is_none() {
                self.report = Some(message.clone()).filter(Message::valid);
            }
        }
        lines.into_iter().map(|(_, message)| message).collect()
    }
}

#[cfg(test)]
mod tests;
