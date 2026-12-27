//! Running one implant that acts once, the way BN's bionics menu does.

use anyhow::{bail, ensure, Context, Result};

use super::super::{gates, World};
use super::stimulants::PUMP;
use crate::{Direction, Point};

/// What an implant asks for before it acts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BionicAim {
    None,
    /// A square to shoot at.
    Square,
    /// One of the eight squares around the survivor.
    Adjacent,
}

impl World<'_> {
    /// Whether the installed implant acts once when it is chosen, and what it
    /// asks for. Switches and passive implants give `None`.
    pub fn bionic_use(&self, id: &str) -> Option<BionicAim> {
        let combat = self.in_wave(gates::SM_BIONIC_COMBAT);
        let senses = self.in_wave(gates::SM_BIONIC_SENSES);
        let aim = match id {
            PUMP if self
                .bionics
                .as_ref()
                .is_some_and(|s| s.module_rules().scenario_start) =>
            {
                BionicAim::None
            }
            "bio_time_freeze" | "bio_flashbang" | "bio_shockwave" if combat => BionicAim::None,
            "bio_laser" | "bio_chain_lightning" if combat => BionicAim::Square,
            "bio_teleport" | "bio_magnet" if senses => BionicAim::None,
            "bio_probability_travel" if senses => BionicAim::Adjacent,
            _ => return None,
        };
        (self.bionics_enabled() && self.has_bionic(id)).then_some(aim)
    }

    /// Run the implant. It refuses before it changes anything.
    pub fn use_bionic(&mut self, id: &str, aim: Option<Point>) -> Result<()> {
        let wanted = self.bionic_use(id).context("this implant cannot be run")?;
        ensure!(self.hp > 0, "the survivor is dead");
        ensure!(
            aim.is_some() == (wanted != BionicAim::None),
            "this implant needs another kind of target"
        );
        match (id, aim) {
            (PUMP, None) => self.pump_adrenaline()?,
            ("bio_time_freeze", _) => drop(self.activate_time_freeze()?),
            ("bio_flashbang", _) => self.bionic_flashbang()?,
            ("bio_shockwave", _) => drop(self.bionic_shockwave()?),
            ("bio_teleport", _) => drop(self.bionic_teleport()?),
            ("bio_magnet", _) => drop(self.magnet_pull()?),
            ("bio_probability_travel", Some(to)) => {
                let dir = Direction::ALL
                    .into_iter()
                    .find(|&d| self.player().neighbor(d) == Some(to))
                    .context("choose an adjacent square")?;
                self.probability_travel(dir)?;
            }
            (_, Some(target)) => drop(self.fire_bionic_weapon(id, target)?),
            _ => bail!("this implant cannot be run"),
        }
        Ok(())
    }

    /// Spend the activation cost of an implant, or refuse.
    pub(super) fn pay_activation(&mut self, id: &str) -> Result<()> {
        let cost = self
            .map
            .catalog()
            .bionic(id)
            .map(|b| u64::from(b.activation_j))
            .context("unknown bionic")?;
        ensure!(self.has_bionic(id), "bionic is not installed: {id}");
        ensure!(self.bionic_power_j() >= cost, "insufficient bionic power");
        self.change_implant_power(-(cost as i64));
        Ok(())
    }

    pub(super) fn implant_roll(&mut self, sides: u64) -> u64 {
        self.injury_rolls.below(sides)
    }
}
