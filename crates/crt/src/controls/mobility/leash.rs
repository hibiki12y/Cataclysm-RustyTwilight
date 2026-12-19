//! Resolve the same physical rope for the movement panel, F1 and replay.
use super::MobilityMenu;
use anyhow::{ensure, Context, Result};
use crt_core::{LeashAction, LeashState, World};

pub(crate) struct LeashChoices<'a> {
    pub name: &'a str,
    pub state: LeashState,
    pub actions: Vec<(char, LeashAction)>,
    pub ropes: Vec<u64>,
    pub index: usize,
}

impl MobilityMenu {
    pub(crate) fn leash_choices<'a>(&self, world: &'a World) -> Option<LeashChoices<'a>> {
        use LeashAction::*;
        if !world.native_pet_leashes_enabled() || world.is_riding() {
            return None;
        }
        let dir = self.direction?;
        let at = world.player().neighbor(dir)?;
        let animal = world.monsters().iter().find(|m| m.position == at)?;
        let state = world.pet_leash(animal)?;
        let name = world
            .mission_monster_name(animal)
            .or_else(|| animal.pet_name())
            .unwrap_or_else(|| {
                world
                    .monster_definition(animal.kind)
                    .map_or(animal.kind.id(), |d| d.name.as_str())
            });
        let mut actions = Vec::new();
        let mut ropes = Vec::new();
        for action in world.leash_actions(dir) {
            let key = match action {
                Attach(id) => {
                    ropes.push(id);
                    if self.rope.unwrap_or(ropes[0]) != id {
                        continue;
                    }
                    'j'
                }
                Remove => 'j',
                Tie | Untie => 'k',
                Lead | StopLeading => 'e',
            };
            actions.push((key, action));
        }
        let index = match self.rope {
            Some(id) => ropes.iter().position(|&n| n == id)?,
            None => 0,
        };
        Some(LeashChoices {
            name,
            state,
            actions,
            ropes,
            index,
        })
    }

    pub(super) fn cycle_rope(&mut self, world: &World, next: bool) -> Result<()> {
        let choices = self.leash_choices(world).context("select a pet first")?;
        let n = choices.ropes.len();
        ensure!(n > 1, "no other rope available");
        let index = (choices.index + if next { 1 } else { n - 1 }) % n;
        self.rope = (index != 0).then_some(choices.ropes[index]);
        Ok(())
    }

    pub(super) fn use_leash(
        &self,
        world: &mut World,
        key: char,
        history: &mut String,
    ) -> Result<LeashAction> {
        let dir = self.direction.context("select a direction first")?;
        let choices = self
            .leash_choices(world)
            .context("select an adjacent pet")?;
        let (_, action) = choices
            .actions
            .into_iter()
            .find(|&(k, _)| k == key)
            .context("pet action unavailable")?;
        if matches!(action, LeashAction::Attach(_)) {
            // Canonicalize browsing, including wraparound, to the shortest replay.
            let back = choices.ropes.len() - choices.index;
            let (cycle, count) = if choices.index <= back {
                (']', choices.index)
            } else {
                ('[', back)
            };
            history.extend(std::iter::repeat(cycle).take(count));
        }
        world.interact_pet_leash(dir, action)?;
        Ok(action)
    }
}
