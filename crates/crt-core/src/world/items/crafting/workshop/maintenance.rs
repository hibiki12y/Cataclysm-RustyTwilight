//! A maintenance activity never rolls a repair outcome, consumes a round,
//! changes damage or creates a replacement gun.
use super::{Consumption, ItemWork, Plan, RecipeCatalog, Task, Workshop, World};
use crate::{
    crafting::{GunMaintenance, GunService},
    world::gates::ITEMS_GUN_UPKEEP_CLOG,
};
use anyhow::{ensure, Context, Result};

impl Workshop {
    pub(in crate::world::items) fn interrupt_maintenance(&mut self, id: u64) {
        if self
            .job
            .as_ref()
            .is_some_and(|j| j.item == id && matches!(j.action, ItemWork::Maintain(_)))
        {
            self.job = None;
        }
    }
}

impl World<'_> {
    pub fn prepare_gun_maintenance(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.gun_reliability && !self.gun_maintenance_enabled(),
            "maintenance requires a new gun reliability campaign"
        );
        let rules = self.map.catalog().recipe_catalog()?.maintenance_rules;
        self.items
            .workshop
            .as_mut()
            .context("missing workshop")?
            .maintenance = Some(rules);
        Ok(())
    }

    pub fn gun_maintenance_enabled(&self) -> bool {
        self.items
            .workshop
            .as_ref()
            .and_then(|w| w.maintenance)
            .is_some()
    }

    /// Keep unavailable methods visible so a player can inspect requirements.
    pub fn gun_maintenance_options(&self, id: u64) -> Vec<(GunMaintenance, &GunService)> {
        if !self.gun_maintenance_enabled() {
            return Vec::new();
        }
        let state = self.gun_condition(id);
        let dusty = self.in_wave(ITEMS_GUN_UPKEEP_CLOG) && self.dusty(id);
        self.map
            .catalog()
            .recipe_catalog()
            .expect("workshop catalog")
            .gun_methods
            .iter()
            .filter(|(&method, _)| match method {
                GunMaintenance::Wipe => dusty,
                _ => state.is_some_and(|state| method.applies(state)),
            })
            .map(|(&method, service)| (method, service))
            .collect()
    }

    pub fn gun_maintenance_preview(&self, id: u64, method: GunMaintenance) -> Result<Consumption> {
        let plan = self.maintenance_plan(self.map.catalog().recipe_catalog()?, id, method)?;
        Ok(plan.use_items)
    }

    pub(super) fn maintenance_plan(
        &self,
        recipes: &RecipeCatalog,
        id: u64,
        method: GunMaintenance,
    ) -> Result<Plan> {
        ensure!(
            self.items.workshop.as_ref().and_then(|w| w.maintenance)
                == Some(recipes.maintenance_rules),
            "gun maintenance is unavailable or rules changed"
        );
        let target = self.instance(id).context("missing maintenance target")?;
        ensure!(
            target.position.map_or(true, |p| self.can_access_items(p)),
            "work item is out of reach"
        );
        if let Some(job) = self
            .items
            .workshop
            .as_ref()
            .and_then(|w| w.job.as_ref())
            .filter(|j| j.item == id && j.action == ItemWork::Maintain(method))
        {
            ensure!(
                job.origin == self.player && job.zone == self.active_zone(),
                "return to the item work site"
            );
        }
        let condition = if method == GunMaintenance::Wipe {
            // The checksum of the released methods leaves this one out.
            let own = self.map.catalog().recipe_catalog()?;
            ensure!(
                std::ptr::eq(own, recipes)
                    || serde_json::to_value(own.gun_service(method))?
                        == serde_json::to_value(recipes.gun_service(method))?,
                "gun maintenance is unavailable or rules changed"
            );
            ensure!(
                self.in_wave(ITEMS_GUN_UPKEEP_CLOG) && self.dusty(id),
                "gun does not have this fault"
            );
            None
        } else {
            let condition = self.gun_condition(id).context("select a gun")?;
            ensure!(method.applies(condition), "gun does not have this fault");
            Some(condition)
        };
        let service = recipes
            .gun_service(method)
            .context("unknown maintenance method")?;
        ensure!(
            service
                .skills
                .iter()
                .all(|(skill, &level)| self.skill(skill) >= level),
            "insufficient maintenance skill"
        );
        let use_items = self.check_requirements(recipes, &service.requirements, 1)?;
        ensure!(
            use_items.components.iter().all(|part| part.id != id),
            "cannot consume the gun being maintained"
        );
        let task = match condition {
            None => Task::Wipe,
            Some(mut after) => {
                match method {
                    GunMaintenance::Eject => after.spent = false,
                    GunMaintenance::Lubricate => after.unlubricated = false,
                    GunMaintenance::Clean
                    | GunMaintenance::CleanAndLube
                    | GunMaintenance::CleanBlackpowder
                    | GunMaintenance::CleanBlackpowderAndLube => {
                        after.dirt = 0;
                        after.blackpowder = false;
                    }
                    GunMaintenance::Wipe => unreachable!("wiping has no condition"),
                }
                if service.turns_unlubricated
                    && !self
                        .item_definition(target.kind)
                        .expect("known gun")
                        .flags
                        .contains("NEEDS_NO_LUBE")
                {
                    after.unlubricated = true;
                }
                if service.also_lubricates {
                    after.unlubricated = false;
                }
                Task::Maintain(after)
            }
        };
        Ok(Plan {
            total: service.moves,
            skill: None,
            use_items,
            task,
        })
    }
}
