//! The list of the effects that the survivor carries without any behaviour.
//! It only reads: the rules are in `world::survivor_effects` of the core.
use anyhow::{bail, Result};

use super::{
    panels::{Deed, PanelDef, Step},
    Session,
};
use crate::view::dormant::list;

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "dormant-effects",
    key: None,
    label: ("동작 없는 효과", "Dormant effects"),
    available: |game| {
        let mission = &game.mission;
        !mission.phase.finished() && mission.world.dormant_effects().any(|e| !e.hidden)
    },
    open: |_| Step::Free,
    content: list,
    choose,
};

fn choose(_: &mut Session, _: u64, _: &Deed) -> Result<Step> {
    bail!("no such action")
}
