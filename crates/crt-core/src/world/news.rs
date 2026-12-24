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
    pub(in crate::world) fn tell_news(&mut self, news: WorldNews) {
        if self.news.len() < MOST {
            self.news.push(news);
        }
    }

    /// Hand over what happened since the last call, oldest first.
    pub fn take_news(&mut self) -> Vec<WorldNews> {
        std::mem::take(&mut self.news)
    }
}
