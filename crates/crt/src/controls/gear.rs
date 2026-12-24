//! Holsters and bandoliers in the use menu, after BN `holster_actor` and
//! `bandolier_actor`. The item has one row there; its page lists what goes
//! into it and what comes out. A row id says all of a choice, so the history
//! needs no page.
use anyhow::{bail, Context, Result};

use super::{
    panels::{Deed, Step},
    Session,
};
use crate::view::gear::done;

/// The place of the gear row among the actions of its item. No item of BN
/// has so many actions.
pub(crate) const GEAR_SLOT: u64 = 60;
const SLOTS: u64 = 64;
/// Marks a row of a gear page. It is below the largest number that JSON
/// keeps exactly.
const TAG: u64 = 1 << 52;
const ITEM: u64 = 1 << 21;

/// What a row of a gear page does with its host item.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Verb {
    Draw = 1,
    Store = 2,
    Load = 3,
    Unload = 4,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Choice {
    pub verb: Verb,
    pub host: u64,
    /// The other item, or 0.
    pub other: u64,
}

impl Choice {
    /// The row id. An item number beyond 2^21 has no row.
    pub fn row(self) -> Option<u64> {
        (self.host < ITEM && self.other < ITEM)
            .then(|| TAG | (self.verb as u64) << 48 | self.host << 21 | self.other)
    }

    fn read(row: u64) -> Option<Self> {
        let verb = match (row & TAG != 0).then_some((row >> 48) & 0xf)? {
            1 => Verb::Draw,
            2 => Verb::Store,
            3 => Verb::Load,
            4 => Verb::Unload,
            _ => return None,
        };
        Some(Self {
            verb,
            host: (row >> 21) & (ITEM - 1),
            other: row & (ITEM - 1),
        })
    }
}

/// The row of the use menu that opens the page of `item`.
pub(crate) fn entry_row(item: u64) -> Option<u64> {
    item.checked_mul(SLOTS)?.checked_add(GEAR_SLOT)
}

/// The item of a row that [`entry_row`] made.
pub(crate) fn entry_item(row: u64) -> Option<u64> {
    (row & TAG == 0 && row % SLOTS == GEAR_SLOT && row >= SLOTS).then_some(row / SLOTS)
}

/// Whether a row of the use menu belongs here.
pub(crate) fn owns(row: u64) -> bool {
    row & TAG != 0 || entry_item(row).is_some()
}

pub(crate) fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    if !matches!(deed, Deed::Act('.')) {
        bail!("no such action");
    }
    if entry_item(row).is_some() {
        return Ok(Step::Page(row));
    }
    let choice = Choice::read(row).context("no such row")?;
    let world = &mut game.mission.world;
    let Choice { verb, host, other } = choice;
    let kind = |id: u64| world.instance(id).map(|it| it.kind);
    let (host_kind, other_kind) = (
        kind(host),
        kind(other).or_else(|| world.nested(host).find(|n| n.id == other).map(|n| n.kind)),
    );
    let moves = match verb {
        Verb::Draw => world.draw_holstered(host, other)?,
        Verb::Store => world.holster_item(host, other)?,
        Verb::Load => world.load_bandolier(host, other, u16::MAX)?,
        Verb::Unload => world.unload_bandolier(host)?,
    };
    let message = done(world, choice, host_kind, other_kind, moves);
    game.tell(message);
    Ok(Step::Changed)
}

#[cfg(test)]
#[path = "gear_tests.rs"]
mod tests;
