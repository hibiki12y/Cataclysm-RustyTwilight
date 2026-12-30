//! A worn bag that is put down with its things, and the pickup of such a
//! group. The history has one record for each, with everything that moved.
use anyhow::{ensure, Context, Result};
use crt_core::{BagDrop, Point, World};

use super::super::{
    direction_for_key, items::pickup, panels::Deed, panels::Step, panels::TEXT_LIMIT, step_key,
    Session,
};

/// The key of the square, the things in the bag and what falls out besides,
/// such as `. 12,15-30,31*4 44`. A star before it: BN tells it in one sentence
/// with the drop just before.
const DROP: &str = "bag_drop";
/// The answer about the bag and the things, such as `. 12,15-30`.
const PICKUP: &str = "bag_pickup";
/// No things at all.
const NOTHING: &str = "-";

/// Ids and amounts, with a range for items in a row that move whole.
fn write(parts: &[(u64, u32)], units: impl Fn(u64) -> u32) -> String {
    let mut text = String::new();
    let mut parts = parts.iter().copied().peekable();
    while let Some((first, count)) = parts.next() {
        if !text.is_empty() {
            text.push(',');
        }
        text.push_str(&first.to_string());
        if count != units(first) {
            text.push_str(&format!("*{count}"));
            continue;
        }
        let mut last = first;
        while let Some((id, _)) =
            parts.next_if(|&(id, count)| Some(id) == last.checked_add(1) && count == units(id))
        {
            last = id;
        }
        if last > first {
            text.push_str(&format!("-{last}"));
        }
    }
    if text.is_empty() {
        text.push_str(NOTHING);
    }
    text
}

fn read(world: &World, text: &str, units: impl Fn(u64) -> u32) -> Result<Vec<(u64, u32)>> {
    if text == NOTHING {
        return Ok(Vec::new());
    }
    let mut parts = Vec::new();
    for part in text.split(',') {
        if let Some((id, count)) = part.split_once('*') {
            parts.push((id.parse()?, count.parse()?));
            continue;
        }
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        // A record of someone else can name a range without an end.
        for id in first.parse::<u64>()?..=last.parse()? {
            ensure!(world.instance(id).is_some(), "missing item");
            parts.push((id, units(id)));
        }
    }
    Ok(parts)
}

fn drop_units(world: &World, id: u64) -> u32 {
    world
        .instance(id)
        .map_or(0, |it| world.drop_units(it).into())
}

fn square(world: &World, key: char) -> Option<Point> {
    match key {
        '.' => Some(world.player()),
        _ => world.player().neighbor(direction_for_key(key)?),
    }
}

impl Session<'_> {
    /// The choice that puts down a bag, or None if it is too long to write.
    pub(in crate::controls) fn bag_drop(&self, load: &BagDrop, key: char) -> Option<Deed> {
        let world = &self.mission.world;
        let list = |parts: &[(u64, u16)]| {
            let parts: Vec<_> = parts.iter().map(|&(id, n)| (id, n.into())).collect();
            write(&parts, |id| drop_units(world, id))
        };
        let joined = if self.together { "*" } else { "" };
        let key = direction_for_key(key).map_or('.', step_key);
        let text = format!(
            "{joined}{key} {} {}",
            list(&load.contents),
            list(&load.spilled)
        );
        (text.len() <= TEXT_LIMIT).then(|| Deed::Text {
            field: DROP.into(),
            text,
        })
    }

    /// The choice that takes a bag with its things, or None if it is too long.
    pub(in crate::controls) fn bag_pickup(
        &self,
        contents: &[(u64, u32)],
        gear: Option<char>,
    ) -> Option<Deed> {
        let world = &self.mission.world;
        let things = write(contents, |id| world.item_units(id));
        let text = format!("{} {things}", gear.unwrap_or('.'));
        (text.len() <= TEXT_LIMIT).then(|| Deed::Text {
            field: PICKUP.into(),
            text,
        })
    }
}

/// The square of a drop that belongs to the one before it.
pub(in crate::controls) fn joins_drop(world: &World, deed: &Deed) -> Option<Point> {
    match deed {
        Deed::Text { field, text } if field == DROP => {
            square(world, text.strip_prefix('*')?.chars().next()?)
        }
        _ => None,
    }
}

/// None if this deed is about something else.
pub(super) fn perform(game: &mut Session, row: u64, deed: &Deed) -> Option<Result<Step>> {
    let Deed::Text { field, text } = deed else {
        return None;
    };
    matches!(field.as_str(), DROP | PICKUP).then(|| {
        ensure!(row > 0 && row % 2 == 0, "invalid bag");
        let world = &mut game.mission.world;
        let before = world.elapsed_moves();
        let outcome = match field.as_str() {
            DROP => put_down(world, row / 2, text)?,
            _ => take(world, row / 2, text)?,
        };
        let spent = world.elapsed_moves() - before;
        game.mission.clear_work_reports();
        game.mission.last = Some((outcome, spent));
        game.mission.update_valley();
        Ok(Step::Changed)
    })
}

fn put_down(world: &mut World, bag: u64, text: &str) -> Result<crt_core::Outcome> {
    let text = text.strip_prefix('*').unwrap_or(text);
    let words: Vec<_> = text.split(' ').collect();
    let [key, contents, spilled] = words[..] else {
        anyhow::bail!("invalid drop of a bag");
    };
    let at = square(world, key.parse()?).context("outside the map")?;
    let list = |text| -> Result<Vec<(u64, u16)>> {
        read(world, text, |id| drop_units(world, id))?
            .into_iter()
            .map(|(id, count)| Ok((id, u16::try_from(count)?)))
            .collect()
    };
    let (contents, spilled) = (list(contents)?, list(spilled)?);
    world.drop_bag(bag, &contents, &spilled, at)
}

fn take(world: &mut World, bag: u64, text: &str) -> Result<crt_core::Outcome> {
    let (key, things) = text.split_once(' ').context("invalid pickup of a bag")?;
    let gear = match key {
        "." => None,
        _ => Some(pickup::recorded_gear(world, key.parse()?).context("invalid bag swap")?),
    };
    let contents = read(world, things, |id| world.item_units(id))?;
    world.pickup_bag(bag, &contents, gear)
}

#[cfg(test)]
mod tests;
