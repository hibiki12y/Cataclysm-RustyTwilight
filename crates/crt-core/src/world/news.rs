//! Things that happen to the survivor on their own and need one line for the
//! player: an achievement, a phase of a trip, a slimespring. The client takes
//! them after each recorded action, so none of them is part of a save.

use super::World;

/// Lines that nobody takes, as in a test of the rules, stop here.
const MOST: usize = 128;

/// One thing to tell the player.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorldNews {
    /// The id of an achievement that was just completed.
    Achievement(String),
    /// A phase of BN's `eff_fun_hallu`.
    Hallu(HalluNews),
    /// A hallucination struck and did no harm (the id of its species).
    PhantomHit(String),
    /// A hit split a slimespring off.
    SlimeTorn,
    /// The survivor split a slimespring off on purpose.
    SlimeBorn,
    /// There was no room for one.
    SlimeHemmed,
    /// The survivor flung quills.
    Barbs,
    /// Ground that BN never saved, of a terrain that CRT cannot draw (its BN id).
    OpenGround(String),
}

/// The lines of BN's `eff_fun_hallu`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HalluNews {
    Strange,
    Dreamlike,
    Nostalgic,
    Breathing,
    Wrong,
    Fractals,
    Boring,
    Normal,
}

impl World<'_> {
    pub(in crate::world) fn has_news(&self, news: &WorldNews) -> bool {
        self.news.contains(news)
    }

    pub(in crate::world) fn drop_news(&mut self, news: &WorldNews) {
        self.news.retain(|line| line != news);
    }

    pub(in crate::world) fn tell_news(&mut self, news: WorldNews) {
        if self.news.len() < MOST {
            self.news.push(news);
        }
    }

    /// Hand over what happened since the last call, oldest first.
    pub fn take_news(&mut self) -> Vec<WorldNews> {
        let news = std::mem::take(&mut self.news);
        for line in &news {
            if let WorldNews::OpenGround(id) = line {
                self.told_open_ground(id);
            }
        }
        news
    }
}
