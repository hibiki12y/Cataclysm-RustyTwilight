//! The rows of the build menu that take a tile apart, and what a finished job
//! leaves in the saved report.

use anyhow::{Context, Result};
use crt_core::{
    overmap::LevelCoord, Construction, Point, Takedown, TakedownFailure, Takedowned, World,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{HomesteadInput, HomesteadMenu};
use crate::mission::Mission;

/// One row of the build menu.
#[derive(Clone, Copy)]
pub enum BuildRow<'a> {
    Build(&'a Construction),
    Takedown(&'a Takedown),
}

impl<'a> BuildRow<'a> {
    pub fn id(self) -> &'a str {
        match self {
            Self::Build(plan) => &plan.id,
            Self::Takedown(plan) => &plan.id,
        }
    }

    pub fn takedown(self) -> bool {
        matches!(self, Self::Takedown(_))
    }

    pub fn requirements(self) -> &'a Value {
        match self {
            Self::Build(plan) => &plan.requirements,
            Self::Takedown(plan) => &plan.requirements,
        }
    }

    pub fn skills(self) -> &'a std::collections::BTreeMap<String, u8> {
        match self {
            Self::Build(plan) => &plan.skills,
            Self::Takedown(plan) => &plan.skills,
        }
    }
}

/// The place of a construction in the whole list, which recorded commands
/// use: the buildings as before, then the take-apart plans.
pub(super) fn number(game: &Mission, id: &str) -> Result<usize> {
    let data = game.world.map().catalog();
    data.constructions()
        .map(|plan| plan.id.as_str())
        .chain(game.world.takedowns().map(|plan| plan.id.as_str()))
        .position(|row| row == id)
        .context("unknown construction")
}

impl HomesteadMenu {
    pub fn rows<'a>(&self, game: &Mission<'a>) -> Vec<BuildRow<'a>> {
        let found = |ids: [Option<&String>; 4]| {
            self.filter.is_empty()
                || ids
                    .into_iter()
                    .flatten()
                    .any(|id| id.to_ascii_lowercase().contains(&self.filter))
        };
        let builds = game.world.map().catalog().constructions();
        let builds = builds.filter(|p| {
            found([
                Some(&p.id),
                p.post_terrain.as_ref(),
                p.post_furniture.as_ref(),
                None,
            ])
        });
        let takedowns = game.world.takedowns().filter(|p| {
            found([
                Some(&p.id),
                Some(&p.group),
                p.pre_terrain.as_ref(),
                p.pre_furniture.as_ref(),
            ])
        });
        let mut rows: Vec<_> = builds
            .map(BuildRow::Build)
            .chain(takedowns.map(BuildRow::Takedown))
            .collect();
        if !self.filter.is_empty() {
            let exact = rows
                .iter()
                .position(|row| row.id().eq_ignore_ascii_case(&self.filter));
            if let Some(i) = exact {
                rows[..=i].rotate_right(1);
            }
        }
        rows
    }

    /// Put the cursor on the way to take this square apart, if there is one.
    pub(super) fn start_on_takedown(&mut self, game: &Mission) {
        if self.input != HomesteadInput::Build || !self.filter.is_empty() {
            return;
        }
        let here = self.square(game).and_then(|p| game.world.takedown_here(p));
        let row = here.and_then(|plan| number(game, &plan.id).ok());
        self.index = row.unwrap_or(0);
        self.detail = 0;
    }
}

/// Pieces and charges of a finished take-apart job.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TakedownNote {
    pub placed: u32,
    /// Those that lie on a floor above.
    pub above: u32,
    pub lost: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<TakedownFailure>,
}

impl TakedownNote {
    pub(super) fn new(world: &World, done: &Takedowned) -> Self {
        let level = |zone: &str| LevelCoord::from_zone_id(zone).map_or(0, |c| c.z);
        let here = level(world.active_zone());
        let mut note = Self {
            failed: done.failed,
            lost: done.lost.iter().map(|row| row.1).sum(),
            ..Self::default()
        };
        for piece in &done.pieces {
            if level(&piece.zone) > here {
                note.above += piece.amount;
            } else {
                note.placed += piece.amount;
            }
        }
        note
    }

    pub(crate) fn valid(self) -> bool {
        self.failed.is_none() || (self.placed, self.above, self.lost) == (0, 0, 0)
    }
}

impl Mission<'_> {
    /// Refuse a job that would cut a way before any time is spent on it.
    pub(super) fn check_takedown_passages(&self, p: Point) -> Result<()> {
        for (zone, old, new) in self.world.takedown_changes(p) {
            self.check_stairs(old, new)?;
            if zone == self.world.active_zone() {
                self.check_access(new.move_cost().is_some(), new, p)?;
            }
        }
        Ok(())
    }
}
