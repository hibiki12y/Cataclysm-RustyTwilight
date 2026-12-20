//! Replays record the shortest cursor path. Checkpoints retain the
//! physical vessel or battery, including an uncommitted selection.
use super::{step_key, MobilityMenu, Phase, Session};
use crate::controls::Notice;
use anyhow::{bail, ensure, Context, Result};
use crt_core::{AnimalProduct, MechAction, MechStatus, World};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompanionChoice {
    Milk { vessel: Option<u64> },
    Shear,
    Battery { action: Option<MechAction> },
}

impl CompanionChoice {
    pub(super) fn pending(world: &World) -> Option<Self> {
        let job = world.animal_work()?;
        Some(match job.product {
            AnimalProduct::Milk => Self::Milk {
                vessel: job
                    .vessel
                    .or_else(|| world.animal_work_vessels().first().map(|v| v.id)),
            },
            AnimalProduct::Wool => Self::Shear,
        })
    }

    fn key(self) -> char {
        match self {
            Self::Milk { .. } => ',',
            Self::Shear => 'x',
            Self::Battery { .. } => '-',
        }
    }
}

impl MobilityMenu {
    pub(crate) fn selected_mech(&self, world: &World) -> Option<MechStatus> {
        let m = world.animal_at(world.player().neighbor(self.direction?)?)?;
        world.mech_status(m)
    }

    fn companion_rows(&self, world: &World, key: char) -> Vec<CompanionChoice> {
        use CompanionChoice::*;
        if let Some(job) = world.animal_work() {
            match job.product {
                AnimalProduct::Wool => return vec![Shear],
                AnimalProduct::Milk => {
                    if let Some(id) = job.vessel {
                        return vec![Milk { vessel: Some(id) }];
                    }
                    let vessels = world.animal_work_vessels();
                    if vessels.is_empty() {
                        return vec![Milk { vessel: None }];
                    }
                    return vessels
                        .iter()
                        .map(|v| Milk { vessel: Some(v.id) })
                        .collect();
                }
            }
        }
        let Some(dir) = self.direction else {
            return vec![];
        };
        if key == '-' && self.selected_mech(world).is_some() {
            let actions = world.mech_actions(dir);
            if actions.is_empty() {
                return vec![Battery { action: None }];
            }
            return actions
                .into_iter()
                .map(|a| Battery { action: Some(a) })
                .collect();
        }
        let Some(stock) = world.livestock(dir) else {
            return vec![];
        };
        match key {
            'x' if stock.shearable => vec![Shear],
            ',' if stock.milk.is_some() && stock.vessels.is_empty() => vec![Milk { vessel: None }],
            ',' if stock.milk.is_some() => stock
                .vessels
                .iter()
                .map(|v| Milk { vessel: Some(v.id) })
                .collect(),
            _ => vec![],
        }
    }

    pub(crate) fn companion_cursor(&self, world: &World) -> Option<(usize, usize)> {
        let row = self.companion?;
        let choices = self.companion_rows(world, row.key());
        Some((choices.iter().position(|r| *r == row)?, choices.len()))
    }

    pub(super) fn open_companion(&mut self, world: &World, key: char) -> Result<()> {
        let choice = self
            .companion_rows(world, key)
            .first()
            .copied()
            .context("choose a suitable animal or mech first")?;
        self.rope = None;
        self.companion = Some(choice);
        Ok(())
    }

    pub(super) fn valid_companion(&self, world: &World) -> bool {
        if self.companion.is_none() {
            return world.animal_work().is_none();
        }
        world.native_companions_enabled()
            && self.direction.is_none() == world.animal_work().is_some()
            && self.companion_cursor(world).is_some()
            && *self
                == Self {
                    direction: self.direction,
                    companion: self.companion,
                    ..Self::default()
                }
    }
}

impl Session<'_> {
    pub(super) fn companion_key(&mut self, key: char) -> Result<()> {
        let item = self
            .mobility
            .companion
            .context("missing companion selection")?;
        let world = &self.mission.world;
        let pending = world.animal_work().is_some();
        if matches!(key, '_' | '\u{1b}') || key == 'n' && !pending {
            if pending {
                self.cancel();
            } else {
                self.mobility.companion = None;
            }
            return Ok(());
        }
        let (index, len) = self
            .mobility
            .companion_cursor(world)
            .context("invalid companion selection")?;
        if matches!(key, '[' | ']') {
            let next = (index + if key == ']' { 1 } else { len - 1 }) % len;
            self.mobility.companion = Some(self.mobility.companion_rows(world, item.key())[next]);
            return Ok(());
        }
        let mut action = String::from("_");
        let mut next = world.clone();
        let notice = if key == 'n' && pending {
            next.cancel_animal_work()?;
            action.push('n');
            Notice::AnimalWorkCancelled
        } else {
            ensure!(
                matches!(key, '.' | 'y' | 'x'),
                "continue or cancel the selected action"
            );
            if let Some(dir) = self.mobility.direction {
                action.extend([step_key(dir), item.key()]);
            }
            MobilityMenu::record_choice(&mut action, index, len);
            action.push(if key == 'x' { 'x' } else { '.' });
            match item {
                CompanionChoice::Battery {
                    action: Some(change),
                } => {
                    ensure!(key != 'x', "confirm the battery with .");
                    next.change_mech_battery(
                        self.mobility.direction.context("no selected mech")?,
                        change,
                    )?;
                    Notice::MechBattery(change)
                }
                CompanionChoice::Battery { action: None } => bail!("no compatible battery"),
                CompanionChoice::Milk { vessel: None } => bail!("a milk container is required"),
                _ => {
                    let (product, vessel) = match item {
                        CompanionChoice::Milk { vessel } => (AnimalProduct::Milk, vessel),
                        _ => (AnimalProduct::Wool, None),
                    };
                    if let Some(dir) = self.mobility.direction {
                        next.start_animal_work(dir, product, vessel)?;
                    } else if let Some(id) = vessel {
                        next.select_milk_vessel(id)?;
                    }
                    Notice::AnimalWork(next.continue_animal_work(if key == 'x' {
                        10
                    } else {
                        u32::MAX
                    })?)
                }
            }
        };
        if next.hp() == 0 {
            self.mission.phase = Phase::Dead;
        }
        self.mission.world = next;
        self.mission.clear_work_reports();
        self.mission.last = None;
        self.cancel();
        self.notice = Some(notice);
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        self.commands.push_str(&action);
        self.commit_commands();
        Ok(())
    }
}
