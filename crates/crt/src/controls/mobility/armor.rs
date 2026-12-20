//! A pet's armor is separate from the saddle, bag and loose inventory.
use super::MobilityMenu;
use anyhow::{bail, ensure, Context, Result};
use crt_core::{PetArmorAction, PetArmorState, World};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PetArmorMenu {
    pub action: Option<PetArmorAction>,
}

pub(crate) struct ArmorChoices {
    pub state: PetArmorState,
    pub actions: Vec<PetArmorAction>,
    pub index: usize,
}

impl MobilityMenu {
    pub(crate) fn armor_choices(&self, world: &World) -> Option<ArmorChoices> {
        if !world.native_pet_armor_enabled() || self.pet_name.is_some() || self.bag.is_some() {
            return None;
        }
        let state = world.pet_armor(self.pet_target(world)?)?;
        let actions = world.pet_armor_actions(self.direction?);
        let index = match self.armor {
            Some(PetArmorMenu {
                action: Some(choice),
            }) => actions.iter().position(|&a| a == choice)?,
            Some(PetArmorMenu { action: None }) if !actions.is_empty() => return None,
            _ => 0,
        };
        Some(ArmorChoices {
            state,
            actions,
            index,
        })
    }

    pub(super) fn armor_key(&mut self, world: &World, key: char) -> Result<()> {
        if self.armor.is_some() && matches!(key, 'i' | '_' | '\u{1b}') {
            self.armor = None;
            return Ok(());
        }
        let choices = self
            .armor_choices(world)
            .context("select an adjacent pet first")?;
        let n = choices.actions.len();
        let index = match key {
            'i' => 0,
            '[' | ']' => {
                ensure!(n > 1, "no other armor");
                (choices.index + if key == ']' { 1 } else { n - 1 }) % n
            }
            _ => bail!("choose pet armor or go back"),
        };
        self.armor = Some(PetArmorMenu {
            action: choices.actions.get(index).copied(),
        });
        Ok(())
    }

    pub(super) fn use_armor(
        &self,
        world: &mut World,
        history: &mut String,
    ) -> Result<PetArmorAction> {
        let dir = self.direction.context("select a direction first")?;
        let options = self
            .armor_choices(world)
            .context("select an adjacent pet first")?;
        let action = self
            .armor
            .and_then(|m| m.action)
            .context("no suitable pet armor")?;
        world.interact_pet_armor(dir, action)?;
        history.push('i');
        Self::record_choice(history, options.index, options.actions.len());
        Ok(action)
    }
}
