//! The workshop resolves one exact set of tools and materials before a roll.
//! A shortcut only offers targets that the displayed kit will actually use.

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use crt_core::{crafting::ItemWork, World};

use super::{Candidate, Deed, Session, Step};

/// Two 25-bit physical ids under the disabled bindings and the gear page tag.
/// A replay needs no open page to identify and recheck both copies.
const TAG: u64 = 1 << 50;
const LIMIT: u64 = 1 << 25;

#[derive(Clone, Copy)]
pub(crate) struct Repair {
    pub tool: Candidate<'static>,
    pub target: u64,
}

impl Repair {
    pub(crate) fn row(&self) -> u64 {
        TAG | self.tool.item << 25 | self.target
    }
}

pub(super) fn owns(row: u64) -> bool {
    (TAG..TAG << 1).contains(&row)
}

pub(crate) fn actor(action: &str) -> bool {
    matches!(action, "repair_fabric" | "repair_metal")
}

pub(crate) fn is_page(world: &World, key: u64) -> bool {
    super::super::unpacked(key)
        .ok()
        .and_then(|(item, slot)| world.use_action(item, slot))
        .is_some_and(|(_, used)| actor(&used.action))
}

fn kit(world: &World, item: u64) -> Option<Candidate<'static>> {
    let def = world.item_definition(world.instance(item)?.kind)?;
    let (slot, key) = def.uses.keys().enumerate().find(|(_, key)| actor(key))?;
    let action = if key == "repair_fabric" {
        "repair_fabric"
    } else {
        "repair_metal"
    };
    let required = def.charges_per_use;
    let remaining = world.running_charges(item).unwrap_or(0);
    (remaining >= required).then_some(Candidate {
        action,
        row: super::super::row_for(item, slot)?,
        item,
        required,
        remaining,
    })
}

/// Skip all workshop plans when there is no carried kit.
pub(crate) fn available(game: &Session) -> Vec<Repair> {
    let world = &game.mission.world;
    let Some(recipes) = game.mission.recipes().filter(|_| world.repair_outcomes()) else {
        return Vec::new();
    };
    let tools: BTreeMap<_, _> = world
        .instances()
        .filter(|it| it.id < LIMIT && it.position.is_none())
        .filter_map(|it| Some((it.id, kit(world, it.id)?)))
        .collect();
    if tools.is_empty() {
        return Vec::new();
    }
    world
        .instances()
        .filter(|it| it.id < LIMIT && it.position.map_or(true, |p| world.can_pick_up_at(p)))
        .filter_map(|it| {
            let tool = world.carried_repair_tool(recipes, it.id)?;
            Some(Repair {
                tool: *tools.get(&tool)?,
                target: it.id,
            })
        })
        .collect()
}

/// The tool, target and materials are checked again on a fresh plan, even
/// when a stale row is supplied directly by a client or a replay.
pub(super) fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    ensure!(matches!(deed, Deed::Act('.')), "choose a repair target");
    let work = available(game)
        .into_iter()
        .find(|work| work.row() == row)
        .context("that tool can no longer repair this item")?;
    game.mission.item_work(work.target, ItemWork::Repair)?;
    if let Some(message) = crate::view::unfinished::worked(&game.mission) {
        game.tell(message);
    }
    Ok(Step::Changed)
}
