//! Holsters, bandoliers and sewing tools in the use menu, after BN
//! `holster_actor`, `bandolier_actor` and `sew_advanced_actor`. The item has
//! one row there; its page lists what it can do. A row id says all of a
//! choice, so the history needs no page.
use anyhow::{bail, ensure, Context, Result};
use crt_core::World;

use super::{
    panels::{Deed, Step},
    Session,
};
use crate::view::{
    gear::done,
    gear_sewing::{destroyed, practised, sewn},
};

/// The place of the gear row among the actions of its item. No item of BN
/// has so many actions.
pub(crate) const GEAR_SLOT: u64 = 60;
const SLOTS: u64 = 64;
/// Marks a row of a gear page. It is below the largest number that JSON
/// keeps exactly.
const TAG: u64 = 1 << 52;
/// Rows from here on belong to other pages of the use menu.
const END: u64 = TAG << 1;
const ITEM: u64 = 1 << 21;
const EXTRA: u64 = 1 << 6;

/// What a row of a gear page does with its host item.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Verb {
    Draw = 1,
    Store = 2,
    Load = 3,
    Unload = 4,
    /// Opens the mods of the garment `other` with the tool `host`.
    Garment = 5,
    Install = 6,
    /// Asks before a mod is destroyed.
    Remove = 7,
    Destroy = 8,
    Practice = 9,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Choice {
    pub verb: Verb,
    pub host: u64,
    /// The other item, or 0.
    pub other: u64,
    /// The place of a mod in the list of the tool.
    pub extra: u64,
}

impl Choice {
    /// The row id. An item number beyond 2^21 has no row.
    pub fn row(self) -> Option<u64> {
        let fits = self.host < ITEM && self.other < ITEM && self.extra < EXTRA;
        let row = TAG | (self.verb as u64) << 48;
        fits.then_some(row | self.extra << 42 | self.host << 21 | self.other)
    }

    pub fn read(row: u64) -> Option<Self> {
        let verb = match (TAG..END).contains(&row).then_some((row >> 48) & 0xf)? {
            1 => Verb::Draw,
            2 => Verb::Store,
            3 => Verb::Load,
            4 => Verb::Unload,
            5 => Verb::Garment,
            6 => Verb::Install,
            7 => Verb::Remove,
            8 => Verb::Destroy,
            9 => Verb::Practice,
            _ => return None,
        };
        Some(Self {
            verb,
            host: (row >> 21) & (ITEM - 1),
            other: row & (ITEM - 1),
            extra: (row >> 42) & (EXTRA - 1),
        })
    }
}

/// The row of the use menu that opens the page of `item`.
pub(crate) fn entry_row(item: u64) -> Option<u64> {
    item.checked_mul(SLOTS)?.checked_add(GEAR_SLOT)
}

/// The item of a row that [`entry_row`] made.
pub(crate) fn entry_item(row: u64) -> Option<u64> {
    (row < TAG && row % SLOTS == GEAR_SLOT && row >= SLOTS).then_some(row / SLOTS)
}

/// Whether a row of the use menu belongs here.
pub(crate) fn owns(row: u64) -> bool {
    (TAG..END).contains(&row) || entry_item(row).is_some()
}

/// The action that asks for a number of rounds, as BN's left and right keys
/// set it in the reload list.
pub(crate) const COUNT: char = 'n';
const ROUNDS: &str = "rounds";

pub(crate) fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let load = Choice::read(row).filter(|choice| choice.verb == Verb::Load);
    let count = match deed {
        Deed::Act('.') => u16::MAX,
        Deed::Act(COUNT) if load.is_some() => {
            return Ok(Step::Text {
                field: ROUNDS,
                label: ("넣을 발수", "Rounds to store"),
                text: String::new(),
                limit: 5,
            });
        }
        Deed::Text { field, text } if field == ROUNDS && load.is_some() => text
            .trim()
            .parse()
            .ok()
            .filter(|&n| n > 0)
            .context("give a number of rounds")?,
        _ => bail!("no such action"),
    };
    if entry_item(row).is_some() {
        return Ok(Step::Page(row));
    }
    let choice = Choice::read(row).context("no such row")?;
    if matches!(choice.verb, Verb::Garment | Verb::Remove) {
        return Ok(Step::Page(row));
    }
    if matches!(choice.verb, Verb::Install | Verb::Destroy | Verb::Practice) {
        return sew(game, choice);
    }
    let world = &mut game.mission.world;
    let Choice {
        verb, host, other, ..
    } = choice;
    let kind = |id: u64| world.instance(id).map(|it| it.kind);
    let (host_kind, other_kind) = (
        kind(host),
        kind(other).or_else(|| world.nested(host).find(|n| n.id == other).map(|n| n.kind)),
    );
    let moves = match verb {
        Verb::Draw => world.draw_holstered(host, other)?,
        Verb::Store => world.holster_item(host, other)?,
        Verb::Load => world.load_bandolier(host, other, count)?,
        Verb::Unload => world.unload_bandolier(host)?,
        _ => bail!("no such row"),
    };
    let message = done(world, choice, host_kind, other_kind, moves);
    game.tell(message);
    Ok(Step::Changed)
}

fn sew(game: &mut Session, choice: Choice) -> Result<Step> {
    let Choice {
        verb,
        host,
        other,
        extra,
    } = choice;
    let world = &mut game.mission.world;
    let message = if verb == Verb::Practice {
        ensure!(world.sewing_spec(host).is_some(), "no sewing tool");
        let moves = world.practice_sewing(other)?;
        practised(world, other, moves)
    } else {
        let mod_id = mod_at(world, host, extra).context("no such mod")?;
        let garment = world.instance(other).map(|it| it.kind);
        if verb == Verb::Install {
            let report = world.install_clothing_mod(host, other, &mod_id)?;
            sewn(world, garment, &report)
        } else {
            world.remove_clothing_mod(host, other, &mod_id)?;
            destroyed(world, garment, &mod_id)
        }
    };
    game.tell(message);
    Ok(Step::Changed)
}

/// The mod that the row number `extra` names.
pub(crate) fn mod_at(world: &World, tool: u64, extra: u64) -> Option<String> {
    let mut mods = world.sewing_spec(tool)?.mods;
    let at = usize::try_from(extra).ok().filter(|&at| at < mods.len())?;
    Some(mods.swap_remove(at))
}

#[cfg(test)]
#[path = "gear_sewing_tests.rs"]
mod sewing_tests;
#[cfg(test)]
#[path = "gear_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "gear_reload_tests.rs"]
mod reload_tests;
