//! Breaking terrain and furniture, whoever strikes it.

use anyhow::{Context, Result};

use super::{index, World};
use crate::{random::Random, Cell, Point};

/// Roll what remains of a broken tile before the tile itself changes.
fn debris<'b>(bash: &'b crate::Bash, rolls: &mut Random) -> Vec<(&'b str, u16)> {
    bash.debris
        .iter()
        .filter_map(|d| {
            if rolls.below(100) >= u64::from(d.probability) {
                return None;
            }
            let count = d.min + rolls.below(1 + u64::from(d.max - d.min)) as u16;
            (count > 0).then_some((d.item.as_str(), count))
        })
        .collect()
}

impl<'a> World<'a> {
    /// One strike spends time even when the strength roll fails. Debris
    /// placement and the permanent tile update commit together.
    pub fn bash_at(&mut self, p: Point) -> Result<bool> {
        self.work_square(p)?;
        let force = self.strength().saturating_add(
            self.weapon_instance()
                .and_then(|id| self.weapon_condition(id))
                .map_or(0, |w| w.bashing),
        );
        let success = self.bash_with_force(p, force)?;
        self.noise(p, 95, self.elapsed_moves);
        self.work(self.elapsed_cost(self.attack_cost()))?;
        Ok(success)
    }

    /// Resolve a data-defined transition before changing the map or rolling
    /// any dice. Only pressure can collapse a structural wall to bare floor.
    pub(in crate::world) fn bash_result(
        &self,
        p: Point,
        collapse: bool,
    ) -> Result<(Cell<'a>, &'a crate::Bash)> {
        let mut cell = self.map.at(p).context("outside the map")?;
        let target = cell.furniture.unwrap_or(cell.terrain);
        let bash = target.site.bash.as_ref().context("nothing to bash")?;
        if cell.furniture.is_some() {
            cell.furniture = bash
                .furniture
                .as_deref()
                .map(|id| {
                    self.map
                        .catalog()
                        .furniture(id)
                        .context("missing debris furniture")
                })
                .transpose()?;
        } else {
            let id = match bash.terrain.as_deref() {
                Some("t_null") if collapse && cell.terrain.flags.contains("WALL") => {
                    "t_rock_floor_no_roof"
                }
                Some("t_null") | None => anyhow::bail!("unsupported terrain collapse"),
                Some(id) => id,
            };
            cell.terrain = self
                .map
                .catalog()
                .terrain(id)
                .context("unknown bash result")?;
        }
        Ok((cell, bash))
    }

    /// Pressure tests only solid cover, once per wave. Apply the minimum
    /// breaking force and scatter the debris with the rolls of the blast,
    /// without spending the survivor's bashing rolls.
    pub(in crate::world) fn breach_cover(&mut self, p: Point, pressure: u16, rolls: &mut Random) {
        if !self
            .map
            .resident(p)
            .is_some_and(|c| c.move_cost().is_none())
        {
            return;
        }
        let Ok((cell, bash)) = self.bash_result(p, true) else {
            return;
        };
        if pressure < bash.min {
            return;
        }
        let drops = debris(bash, rolls);
        let i = index(&self.map, p);
        self.site_mut().crops.remove(&i);
        self.edit_site(p, cell);
        if cell.terrain.cost > 0 {
            for (name, count) in drops {
                // An unknown item or a full stack is lost in the blast.
                let _ = self.place_item_by_id(p, name, u32::from(count));
            }
        }
    }

    pub(in crate::world) fn bash_with_force(&mut self, p: Point, force: u16) -> Result<bool> {
        let (cell, bash) = self.bash_result(p, false)?;
        let mut candidate = self.clone();
        let rolls = &mut candidate.settlement.as_mut().expect("settlement").rolls;
        let threshold = bash.min + rolls.below(1 + u64::from(bash.max - bash.min)) as u16;
        let success = force >= threshold;
        if success {
            let drops = debris(bash, rolls);
            let i = index(&self.map, p);
            candidate.site_mut().crops.remove(&i);
            candidate.edit_site(p, cell);
            if cell.terrain.cost > 0 {
                for (name, count) in drops {
                    if self.map.catalog().item_kind(name).is_some() {
                        candidate.place_item_by_id(p, name, u32::from(count))?;
                    }
                }
            }
        }
        *self = candidate;
        Ok(success)
    }
}
