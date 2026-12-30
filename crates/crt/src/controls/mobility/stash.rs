//! Select physical inventory stacks in the order requested. Replaying that
//! order matters when equally sized items compete for space in the bag.
use super::MobilityMenu;
use crate::{controls::Notice, mission::Phase};
use anyhow::{bail, ensure, Context, Result};
use crt_core::{PetStashChoice, PetStashPlan, PetStashReport, World};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PetStashMenu {
    pub cursor: u64,
    pub selected: Vec<PetStashChoice>,
    pub typing: bool,
}

impl PetStashMenu {
    pub(crate) fn quantity(&self, id: u64) -> u16 {
        self.selected
            .iter()
            .find(|item| item.id == id)
            .map_or(0, |item| item.count)
    }

    fn choose(&mut self, item: PetStashChoice, key: char) -> Result<()> {
        let current = self.quantity(item.id);
        let count = match key {
            'x' | ' ' => {
                if current == 0 {
                    item.count
                } else {
                    0
                }
            }
            '\u{8}' => current / 10,
            '0'..='9' => {
                let prefix = if self.typing { current } else { 0 };
                prefix
                    .checked_mul(10)
                    .and_then(|n| n.checked_add(key as u16 - '0' as u16))
                    .context("quantity too large")?
            }
            _ => bail!("choose a quantity or go back"),
        };
        ensure!(count <= item.count, "not enough in this stack");
        if count == 0 {
            self.selected.retain(|choice| choice.id != item.id);
        } else if let Some(choice) = self.selected.iter_mut().find(|choice| choice.id == item.id) {
            choice.count = count;
        } else {
            self.selected.push(PetStashChoice { id: item.id, count });
        }
        self.typing = (key.is_ascii_digit() || key == '\u{8}') && count > 0;
        Ok(())
    }
}

impl MobilityMenu {
    pub(crate) fn stash_items(&self, world: &World) -> Option<Vec<PetStashChoice>> {
        if !world.native_pet_stash_enabled() || self.bag?.transfer().is_some() {
            return None;
        }
        let items = world.pet_stash_items(self.direction?);
        (!items.is_empty()).then_some(items)
    }

    pub(super) fn valid_stash(&self, world: &World) -> bool {
        let Some(menu) = &self.stash else {
            return true;
        };
        self.stash_items(world).is_some_and(|items| {
            items.iter().any(|item| item.id == menu.cursor)
                && (!menu.typing || menu.quantity(menu.cursor) > 0)
                && self
                    .direction
                    .is_some_and(|dir| world.pet_stash_preview(dir, &menu.selected).is_ok())
        })
    }

    pub(super) fn stash_key(&mut self, world: &World, key: char) -> Result<()> {
        let items = self
            .stash_items(world)
            .context("no available pet bag or items")?;
        let Some(menu) = &mut self.stash else {
            self.stash = Some(PetStashMenu {
                cursor: items[0].id,
                selected: Vec::new(),
                typing: false,
            });
            return Ok(());
        };
        let index = items
            .iter()
            .position(|c| c.id == menu.cursor)
            .context("missing item")?;
        match key {
            'a' | '_' | '\u{1b}' => self.stash = None,
            '[' | ']' => {
                let n = items.len();
                menu.cursor = items[(index + if key == ']' { 1 } else { n - 1 }) % n].id;
                menu.typing = false;
            }
            _ => {
                // A charge count can fit numerically yet still be indivisible.
                // Keep the last valid selection if the physical split fails.
                let mut next = menu.clone();
                next.choose(items[index], key)?;
                world.pet_stash_preview(self.direction.context("no pet")?, &next.selected)?;
                *menu = next;
            }
        }
        Ok(())
    }

    pub(super) fn use_stash(
        &self,
        world: &mut World,
        history: &mut String,
    ) -> Result<PetStashPlan> {
        let dir = self.direction.context("select a pet first")?;
        let menu = self.stash.as_ref().context("missing stash selection")?;
        let items = self
            .stash_items(world)
            .context("no available pet bag or items")?;
        history.push_str("am");
        let mut at = 0;
        for choice in &menu.selected {
            let index = items
                .iter()
                .position(|c| c.id == choice.id)
                .context("missing item")?;
            Self::record_choice(
                history,
                (index + items.len() - at) % items.len(),
                items.len(),
            );
            history.push_str(&choice.count.to_string());
            at = index;
        }
        world.stash_pet_items(dir, &menu.selected)
    }
}

impl super::Session<'_> {
    /// Resume the original BN queue, including its move balance. Leaving
    /// this page preserves the queue, while N explicitly abandons it.
    pub(super) fn stash_activity_key(&mut self, key: char) -> Result<()> {
        let (command, notice) = match key {
            '_' | '\u{1b}' => {
                self.cancel();
                return Ok(());
            }
            'n' => {
                self.mission.world.cancel_pet_stash()?;
                ('n', Notice::PetStashCancelled)
            }
            'x' => (
                'x',
                Notice::PetStashProgress(self.stash_on(1, Default::default())?),
            ),
            '.' | 'y' => (
                '.',
                Notice::PetStashProgress(self.stash_on(u32::MAX, Default::default())?),
            ),
            _ => bail!("continue or cancel the pet transfer"),
        };
        self.mission.clear_work_reports();
        self.mission.last = None;
        self.cancel();
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        self.commands.extend(['_', command]);
        self.commit_commands();
        match notice {
            Notice::PetStashProgress(report) => self.report_stash(report),
            notice => self.announce(notice),
        }
        Ok(())
    }

    pub(in crate::controls) fn report_stash(&mut self, report: PetStashReport) {
        if self.mission.world.hp() == 0 {
            self.mission.phase = Phase::Dead;
        }
        self.announce(Notice::PetStashProgress(report));
    }
}
