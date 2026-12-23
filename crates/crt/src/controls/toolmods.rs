//! The list of tool modifications: fit a mod or take one out. The rules are in
//! `world::items::toolmods` of the core.
use anyhow::{bail, Context, Result};
use crt_core::ToolModJob;

use super::{
    panels::{Deed, PanelDef, Step},
    Session,
};
use crate::view::toolmods::{self, content};

/// Physical ids from here on share no row with a tool.
const HALF: u64 = 1 << 32;

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "tool-mods",
    key: None,
    label: ("공구 개조", "Tool modifications"),
    available,
    open: |_| Step::Free,
    content,
    choose,
};

fn available(game: &Session) -> bool {
    let world = &game.mission.world;
    world.toolmods_enabled()
        && game.mission.recipes().is_some()
        && !game.mission.phase.finished()
        && world.survivor().is_some()
        && !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
}

/// The row of a removal is the tool. That of a fit holds the mod above it.
pub(crate) fn row(tool: u64, job: ToolModJob) -> Option<u64> {
    let part = match job {
        ToolModJob::Fit { part } => part,
        ToolModJob::Remove => 0,
    };
    (tool < HALF && part < HALF).then(|| part * HALF + tool)
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    if *deed != Deed::Act('.') {
        bail!("no such action");
    }
    let (part, tool) = (row / HALF, row % HALF);
    let job = if part == 0 {
        ToolModJob::Remove
    } else {
        ToolModJob::Fit { part }
    };
    let recipes = game.mission.recipes().context("no tool data")?;
    let report = game.mission.world.work_on_toolmod(recipes, tool, job)?;
    let message = toolmods::done(&game.mission.world, &report);
    game.tell(message);
    Ok(Step::Changed)
}

#[cfg(test)]
mod tests;
