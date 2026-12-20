//! Keep a physical bag or source inventory slot selected across a reload.
//! Looking through the contents never changes the operation on the bag.
use super::MobilityMenu;
use anyhow::{bail, ensure, Context, Result};
use crt_core::{PetBagAction, PetBagSlot, PetBagState, World};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PetBagMenu {
    pub action: Option<PetBagAction>,
    pub inspect: Option<PetBagSlot>,
}

pub(crate) struct BagChoices {
    pub state: PetBagState,
    pub actions: Vec<PetBagAction>,
    pub index: usize,
}

impl BagChoices {
    pub(crate) fn count(&self) -> usize {
        if self.state.equipped {
            self.state.contents.len()
        } else {
            self.actions.len()
        }
    }

    fn selection(&self, index: usize) -> PetBagMenu {
        if self.state.equipped {
            PetBagMenu {
                action: self.actions.first().copied(),
                inspect: self.state.contents.get(index).map(|item| item.slot),
            }
        } else {
            PetBagMenu {
                action: self.actions.get(index).copied(),
                inspect: None,
            }
        }
    }
}

impl MobilityMenu {
    pub(crate) fn submenu(&self) -> bool {
        self.pet_name.is_some() || self.bag.is_some()
    }

    pub(crate) fn bag_choices(&self, world: &World) -> Option<BagChoices> {
        if !world.native_pet_bags_enabled() || self.pet_name.is_some() {
            return None;
        }
        let state = world.pet_bag(self.pet_target(world)?)?;
        let actions = world.pet_bag_actions(self.direction?);
        let mut choices = BagChoices {
            state,
            actions,
            index: 0,
        };
        if let Some(menu) = self.bag {
            choices.index = (0..choices.count().max(1)).find(|&i| choices.selection(i) == menu)?;
        }
        Some(choices)
    }

    pub(super) fn bag_key(&mut self, world: &World, key: char) -> Result<()> {
        if self.bag.is_some() && matches!(key, 'a' | '_' | '\u{1b}') {
            self.bag = None;
            return Ok(());
        }
        let options = self
            .bag_choices(world)
            .context("select an adjacent pet first")?;
        let n = options.count();
        let index = match key {
            'a' => 0,
            '[' | ']' => {
                ensure!(n > 1, "no other bag or item");
                (options.index + if key == ']' { 1 } else { n - 1 }) % n
            }
            _ => bail!("choose a bag or go back"),
        };
        self.bag = Some(options.selection(index));
        Ok(())
    }

    pub(super) fn use_bag(&self, world: &mut World, history: &mut String) -> Result<PetBagAction> {
        let dir = self.direction.context("select a direction first")?;
        let options = self
            .bag_choices(world)
            .context("select an adjacent pet first")?;
        let action = self
            .bag
            .and_then(|m| m.action)
            .context("no bag action available")?;
        world.interact_pet_bag(dir, action)?;
        history.push('a');
        if matches!(action, PetBagAction::Attach(_)) {
            Self::record_choice(history, options.index, options.count());
        }
        Ok(action)
    }

    /// Collapse wrapping and backtracking into the shortest equivalent input.
    pub(super) fn record_choice(history: &mut String, index: usize, count: usize) {
        let back = count - index;
        let (key, steps) = if index <= back {
            (']', index)
        } else {
            ('[', back)
        };
        history.extend(std::iter::repeat(key).take(steps));
    }
}
