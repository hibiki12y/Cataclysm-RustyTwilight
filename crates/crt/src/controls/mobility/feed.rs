//! Deciding which portion to offer is free. Once the animal is offered
//! a meal, even a refusal or a declined second helping costs one second.
use super::MobilityMenu;
use anyhow::{bail, ensure, Context, Result};
use crt_core::{Monster, PetFeeding, PetFeedingOutcome, World};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PetFeedMenu {
    pub food: Option<u64>,
    pub confirm: bool,
}

pub(crate) struct FeedChoices {
    pub state: PetFeeding,
    pub index: usize,
}

impl FeedChoices {
    fn confirm(&self) -> bool {
        self.state.tame && self.state.well_fed_seconds > 0 && self.accepted()
    }

    pub(crate) fn accepted(&self) -> bool {
        self.state
            .food_ids
            .get(self.index)
            .is_some_and(|id| self.state.accepted_ids.contains(id))
    }
}

impl MobilityMenu {
    /// Wild animals cannot be selected through the rename command.
    pub(crate) fn food_target<'a, 'd>(&self, world: &'a World<'d>) -> Option<&'a Monster<'d>> {
        world.pet_feeding(self.direction?)?;
        let at = world.player().neighbor(self.direction?)?;
        world.monsters().iter().find(|pet| pet.position == at)
    }

    /// Keep the original mount shortcut. When it would offer another
    /// helping, wait for the same confirmation as the full food picker.
    pub(super) fn confirm_mount_food(&mut self, world: &World) -> bool {
        let Some(dir) = self.direction else {
            return false;
        };
        let Some(care) = world
            .player()
            .neighbor(dir)
            .and_then(|p| world.animal_at(p))
            .and_then(|m| world.animal_care(m))
        else {
            return false;
        };
        if !care.can_feed {
            return false;
        }
        let Some(choices) = self.feed_choices(world) else {
            return false;
        };
        if !choices.state.tame
            || choices.state.well_fed_seconds == 0
            || !care
                .food_id
                .is_some_and(|id| choices.state.accepted_ids.contains(&id))
        {
            return false;
        }
        self.feed = Some(PetFeedMenu {
            food: care.food_id,
            confirm: true,
        });
        true
    }

    pub(crate) fn feed_choices(&self, world: &World) -> Option<FeedChoices> {
        if self.pet_name.is_some() || self.bag.is_some() || self.armor.is_some() {
            return None;
        }
        let state = world.pet_feeding(self.direction?)?;
        let index = if let Some(menu) = self.feed {
            match menu.food {
                Some(id) => state.food_ids.iter().position(|&n| n == id)?,
                None if state.food_ids.is_empty() => 0,
                None => return None,
            }
        } else {
            0
        };
        let choices = FeedChoices { state, index };
        if self.feed.is_some_and(|m| m.confirm) && !choices.confirm() {
            return None;
        }
        Some(choices)
    }

    /// Only a final answer leaves the panel. Normalize Escape to the
    /// explicit negative answer when an offer is already pending.
    pub(super) fn feed_key(&mut self, world: &World, key: char) -> Result<Option<char>> {
        if self.feed.is_some_and(|m| m.confirm) {
            return match key {
                '.' => Ok(Some('.')),
                'n' | '\u{1b}' => Ok(Some('n')),
                _ => bail!("confirm or decline the offer"),
            };
        }
        if self.feed.is_some() && matches!(key, 'w' | '_' | '\u{1b}') {
            self.feed = None;
            return Ok(None);
        }
        let choices = self
            .feed_choices(world)
            .context("select an adjacent animal first")?;
        let n = choices.state.food_ids.len();
        let index = match key {
            'w' => 0,
            '[' | ']' => {
                ensure!(n > 1, "no other food");
                (choices.index + if key == ']' { 1 } else { n - 1 }) % n
            }
            '.' => {
                ensure!(n > 0, "no pet food");
                if !choices.confirm() {
                    return Ok(Some('.'));
                }
                self.feed.as_mut().context("choose pet food first")?.confirm = true;
                return Ok(None);
            }
            _ => bail!("choose pet food or go back"),
        };
        self.feed = Some(PetFeedMenu {
            food: choices.state.food_ids.get(index).copied(),
            confirm: false,
        });
        Ok(None)
    }

    pub(super) fn use_food(
        &self,
        world: &mut World,
        history: &mut String,
        accept: bool,
    ) -> Result<PetFeedingOutcome> {
        let dir = self.direction.context("select a direction first")?;
        let selection = self.feed.context("choose pet food first")?;
        let id = selection.food.context("no pet food")?;
        let choices = self.feed_choices(world).context("invalid pet food")?;
        let outcome = world.offer_pet_food(dir, id, selection.confirm && accept)?;
        history.push('w');
        Self::record_choice(history, choices.index, choices.state.food_ids.len());
        if selection.confirm {
            history.push('.');
        }
        Ok(outcome)
    }
}
