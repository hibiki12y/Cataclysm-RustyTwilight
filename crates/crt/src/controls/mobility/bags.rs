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

impl PetBagMenu {
    fn transfer(self) -> Option<char> {
        match self.action? {
            PetBagAction::Store(_) => Some('s'),
            PetBagAction::Take(_) => Some('t'),
            PetBagAction::Dump => Some('d'),
            _ => None,
        }
    }
}

pub(crate) struct BagChoices {
    pub state: PetBagState,
    actions: Vec<PetBagAction>,
    supplies: Vec<u64>,
    pub index: usize,
    pub content_index: usize,
    transfer: Option<char>,
}

impl BagChoices {
    pub(crate) fn count(&self) -> usize {
        match self.transfer {
            Some('s') => self.supplies.len(),
            Some('d') => 0,
            _ if self.state.equipped => self.state.contents.len(),
            _ => self.actions.len(),
        }
    }

    fn remove(&self) -> Option<PetBagAction> {
        self.actions
            .contains(&PetBagAction::Remove)
            .then_some(PetBagAction::Remove)
    }

    pub(crate) fn offer(&self, key: char) -> Option<PetBagAction> {
        if self.transfer.is_some() {
            return None;
        }
        let action = match key {
            's' => PetBagAction::Store(*self.supplies.first()?),
            't' => PetBagAction::Take(self.state.contents.get(self.content_index)?.slot),
            'd' => PetBagAction::Dump,
            _ => return None,
        };
        self.actions.contains(&action).then_some(action)
    }

    fn selection(&self, index: usize) -> PetBagMenu {
        let content = if matches!(self.transfer, Some('s' | 'd')) {
            self.content_index
        } else {
            index
        };
        let inspect = self
            .state
            .equipped
            .then(|| self.state.contents.get(content))
            .flatten()
            .map(|item| item.slot);
        let action = match self.transfer {
            Some('s') => self.supplies.get(index).copied().map(PetBagAction::Store),
            Some('t') => inspect.map(PetBagAction::Take),
            Some('d') => Some(PetBagAction::Dump),
            _ if self.state.equipped => self.remove(),
            _ => self.actions.get(index).copied(),
        };
        PetBagMenu { action, inspect }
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
        let mut supplies = actions
            .iter()
            .filter_map(|a| match a {
                PetBagAction::Store(id) => Some(*id),
                _ => None,
            })
            .collect::<Vec<_>>();
        // Keep carried items ahead of worn gear so the first confirmation
        // does not unexpectedly take off the player's clothes.
        supplies.sort_by_key(|&id| world.instance(id).is_some_and(|i| i.equipped));
        let mut choices = BagChoices {
            state,
            actions,
            supplies,
            index: 0,
            content_index: 0,
            transfer: self.bag.and_then(PetBagMenu::transfer),
        };
        if let Some(menu) = self.bag {
            if menu.action.is_some_and(|a| !choices.actions.contains(&a)) {
                return None;
            }
            if let Some(slot) = menu.inspect {
                choices.content_index = choices
                    .state
                    .contents
                    .iter()
                    .position(|item| item.slot == slot)?;
            }
            choices.index = (0..choices.count().max(1)).find(|&i| choices.selection(i) == menu)?;
        }
        Some(choices)
    }

    pub(super) fn bag_key(&mut self, world: &World, key: char) -> Result<()> {
        let options = self
            .bag_choices(world)
            .context("select an adjacent pet first")?;
        let Some(mut menu) = self.bag else {
            self.bag = Some(options.selection(0));
            return Ok(());
        };
        match key {
            'a' | '_' | '\u{1b}' if menu.transfer().is_some() => menu.action = options.remove(),
            'a' | '_' | '\u{1b}' => {
                self.bag = None;
                return Ok(());
            }
            '[' | ']' => {
                let n = options.count();
                ensure!(n > 1, "no other bag or item");
                menu = options.selection((options.index + if key == ']' { 1 } else { n - 1 }) % n);
            }
            's' | 't' | 'd' => {
                menu.action = Some(options.offer(key).context("unavailable pet transfer")?)
            }
            _ => bail!("choose a bag action or go back"),
        }
        self.bag = Some(menu);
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
        if let Some(key) = options.transfer {
            history.push(key);
        }
        if matches!(
            action,
            PetBagAction::Attach(_) | PetBagAction::Store(_) | PetBagAction::Take(_)
        ) {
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
