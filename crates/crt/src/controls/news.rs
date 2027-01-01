//! What happened to the survivor on their own, told once: it goes to the
//! message log, and the notable ones also stand on the notice line.

use crt_core::{FriendMove, FriendNews, WorldNews};

use super::{Notice, Session};
use crate::{messages::Message, view::news::line};

impl Session<'_> {
    /// The lines for what the world queued during the last action.
    pub(crate) fn world_news(&mut self) -> Vec<(u64, Message)> {
        let news = self.mission.world.take_timed_news();
        let catalog = self.mission.world.map().catalog();
        let world = &self.mission.world;
        let called = |name: &str| world.korean_resident_name(name).to_owned();
        let lines: Vec<_> = news
            .iter()
            .filter_map(|(at, news)| Some((news, (*at, line(catalog, news, &called)?))))
            .collect();
        // What the line of the action does not say also stands on the screen.
        let loud = lines.iter().find(|(news, _)| {
            use WorldNews::*;
            matches!(
                news,
                Achievement(_)
                    | SlimeTorn
                    | SlimeBorn
                    | SlimeHemmed
                    | OpenGround(_)
                    | Furniture(_)
                    | HandsOff
                    | HeldGone
                    | Friend(FriendNews {
                        how: FriendMove::Stuck | FriendMove::Hemmed,
                        ..
                    })
            )
        });
        // A save holds one report only, so this stands beside it as a notice.
        if let Some(message) = loud.map(|(_, (_, message))| message.clone()) {
            if self.announced.is_none() && message.valid() {
                self.announced = Some(message.clone());
                self.notice = Some(Notice::Kept(message));
            }
        }
        lines.into_iter().map(|(_, message)| message).collect()
    }
}

#[cfg(test)]
mod tests;
