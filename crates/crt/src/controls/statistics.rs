//! The list of what the survivor did. It is read only: reading it costs no
//! time and is not recorded.
use anyhow::{bail, Result};

use super::{
    panels::{Deed, PanelDef, Step},
    Session,
};
use crate::view::statistics::list;

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "statistics",
    key: None,
    label: ("기록", "Statistics"),
    // Also after the end, to read what happened.
    available: |game| game.mission.world.statistics().is_some(),
    open: |_| Step::Free,
    content: list,
    choose,
};

fn choose(_: &mut Session, _: u64, _: &Deed) -> Result<Step> {
    bail!("no such action in the statistics")
}

#[cfg(test)]
mod tests;
