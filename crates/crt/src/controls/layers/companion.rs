//! Dressing an ally changes their gear immediately. Only the layer order
//! stays pending until the player closes Sort Armor and pays the menu cost.
use anyhow::{ensure, Context, Result};
use crt_core::World;
use serde::{Deserialize, Serialize};

use super::{Session, Step, ID};
use crate::controls::panels::{After, Deed};

pub(super) const FIELD: &str = "companion";
pub(super) const REMOVE: &str = "companion-remove";
pub(super) const WEAR: &str = "companion-wear";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CompanionArmor {
    pub(in crate::controls) npc: u32,
    pub(in crate::controls) order: Vec<u64>,
}

impl CompanionArmor {
    pub(super) fn valid(&self, world: &World) -> bool {
        world.valid_companion_armor_order(self.npc, &self.order)
    }

    pub(super) fn swap(&mut self, row: u64, target: u64) -> Result<()> {
        let position = |id| {
            self.order
                .iter()
                .position(|&item| item == id)
                .context("missing companion armor")
        };
        let (from, to) = (position(row)?, position(target)?);
        self.order.swap(from, to);
        Ok(())
    }

    pub(super) fn sort(&mut self, world: &World) {
        self.order.sort_by_key(|&id| {
            world
                .cargo_item(id)
                .and_then(|it| world.armor_profile(it.kind))
                .map(|p| p.layer)
        });
    }

    /// Both equip choices wear the same physical copy. Equip here also
    /// moves it in the pending order, just like a manual layer adjustment.
    pub(super) fn refresh(&mut self, world: &World, item: u64, anchor: Option<u64>) {
        self.order = world.refreshed_companion_armor_order(self.npc, &self.order);
        let index = |id| self.order.iter().position(|&old| old == id);
        if let (Some(from), Some(to)) = (index(item), anchor.and_then(index)) {
            self.order.remove(from);
            self.order.insert(to - usize::from(from < to), item);
        }
    }
}

impl Session<'_> {
    pub(in crate::controls) fn open_companion_armor(&mut self, npc: u32) -> Result<()> {
        let world = &self.mission.world;
        ensure!(
            self.mission.scenario_world() && world.can_sort_companion_armor(npc),
            "choose an adjacent awake ally"
        );
        let order = world.companion_armor_order(npc);
        self.open_panel(ID)?;
        self.panel.companion_armor = Some(Box::new(CompanionArmor { npc, order }));
        Ok(())
    }

    pub(super) fn close_companion_armor(&mut self) -> Result<()> {
        let draft = self
            .panel
            .companion_armor
            .as_ref()
            .context("no companion selected")?;
        if !draft.valid(&self.mission.world) {
            self.cancel();
            return Ok(());
        }
        self.begin(
            ID,
            u64::from(draft.npc),
            Deed::Text {
                field: FIELD.into(),
                text: serde_json::to_string(&draft.order)?,
            },
        )
    }
}

/// A replay has no menu. The core checks ownership, accessibility and the
/// current worn/carried state of the named copy before moving it.
pub(super) fn apply(game: &mut Session, row: u64, field: &str, text: &str) -> Result<Step> {
    ensure!(
        game.mission.scenario_world(),
        "companion armor requires a scenario"
    );
    let world = &mut game.mission.world;
    match field {
        REMOVE => world.remove_companion_armor(serde_json::from_str(text)?, row)?,
        WEAR => world.wear_companion_armor(serde_json::from_str(text)?, row)?,
        FIELD => {
            let npc = u32::try_from(row)?;
            let order: Vec<u64> = serde_json::from_str(text)?;
            world.set_companion_armor_order(npc, &order)?;
            world.finish_companion_armor(npc)?;
            return Ok(Step::Then(After::Map));
        }
        _ => anyhow::bail!("unknown companion armor action"),
    }
    Ok(Step::Changed)
}
