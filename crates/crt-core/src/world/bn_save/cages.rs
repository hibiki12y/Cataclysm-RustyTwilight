//! BN writes the whole creature into a top-level physical item. Resolve
//! that slot before the sorted inventory and map stacks are combined.
use super::{nearby::ContainedCat, BnSave, Inventory, StartingItem, World};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Occupied {
    slot: usize,
    pub(super) cat: ContainedCat,
}

impl Inventory<'_> {
    pub(super) fn profile_item(
        &mut self,
        raw: &Value,
        flag: Option<&str>,
        slot: usize,
        occupied: &mut Vec<Occupied>,
    ) -> Result<StartingItem> {
        let vars = &raw["item_vars"];
        let Some(value) = vars.get("contained_json") else {
            return self.item(raw, flag, 0);
        };
        ensure!(
            self.native_world && raw["typeid"] == "chicken_cage",
            "unsupported BN animal carrier"
        );
        if let Some(name) = vars.get("contained_name") {
            ensure!(
                name.as_str().is_some_and(|s| !s.trim().is_empty()
                    && s.len() <= 256
                    && !s.chars().any(char::is_control)),
                "invalid contained BN animal name"
            );
        }
        // BN's display weight is a cache and may be absent. The runtime
        // always uses the catalog mass and the actual equipment instead.
        if let Some(weight) = vars.get("weight") {
            ensure!(
                weight
                    .as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .is_some_and(|n| n > 0),
                "invalid BN cage weight"
            );
        }
        let cat = ContainedCat::read(value.as_str().context("invalid BN contained_json")?, self)?;
        let mut shell = raw.clone();
        let fields = shell["item_vars"]
            .as_object_mut()
            .context("missing BN cage variables")?;
        fields.remove("contained_json");
        fields.remove("contained_name");
        let gear = self.item(&shell, flag, 0)?;
        occupied.push(Occupied { slot, cat });
        Ok(gear)
    }
}

impl BnSave {
    pub fn includes_native_cages(&self) -> bool {
        self.caged_animals.is_some()
    }

    pub(super) fn validate_cages(&self) -> Result<()> {
        let Some(entries) = &self.caged_animals else {
            return Ok(());
        };
        ensure!(
            self.has_world()
                && self.includes_native_evolution()
                && entries.len() <= self.profile.items.len()
                && entries.windows(2).all(|pair| pair[0].slot < pair[1].slot),
            "invalid BN cage revision or slot order"
        );
        let mut assignments = BTreeSet::new();
        for entry in entries {
            let gear = self
                .profile
                .items
                .get(entry.slot)
                .context("missing BN cage slot")?;
            let (uid, origin) = entry
                .cat
                .state
                .mission
                .context("missing BN carrier assignment")?;
            ensure!(
                gear.id == "chicken_cage"
                    && gear.count == 1
                    && gear.container.is_none()
                    && gear.contents.is_empty()
                    && entry.cat.valid(self.turn)
                    && assignments.insert(uid)
                    && self
                        .missions
                        .as_ref()
                        .is_some_and(|j| j.active_cat_job(uid))
                    && !self.native_areas().any(|a| a.occupied_origin(uid, origin)),
                "invalid original BN chicken cage, assignment or occupant"
            );
        }
        Ok(())
    }
}

/// Count the actual payload before the starting outfit chooses a hand
/// or checks its carrying capacity. The allocated number is filled in as
/// soon as the profile object exists.
#[derive(Clone, Debug)]
pub(in crate::world) struct PendingCage {
    pub(in crate::world) instance: Option<u64>,
    pub(in crate::world) weight_mg: u64,
}

impl World<'_> {
    pub(super) fn prepare_profile_cages(&mut self, save: &BnSave) -> Result<()> {
        for entry in save.caged_animals.iter().flatten() {
            let body = self
                .map
                .catalog()
                .monster_definition("mon_cat")
                .context("missing BN cat")?
                .life
                .weight_mg;
            let weight_mg = body
                .checked_add(entry.cat.state.carried_weight(self)?)
                .context("excessive BN cage weight")?;
            self.items.profile_cages.insert(
                entry.slot,
                PendingCage {
                    instance: None,
                    weight_mg,
                },
            );
        }
        Ok(())
    }

    /// Attach occupants atomically after ordinary BN mission and inventory
    /// setup. The cloned world used for restoring does not reopen BN files.
    pub fn enable_native_caged_animals(&mut self, save: &BnSave) -> Result<()> {
        let entries = save
            .caged_animals
            .as_ref()
            .context("BN cage records disabled")?;
        save.validate_cages()?;
        let mut captured = Vec::with_capacity(entries.len());
        for entry in entries {
            let id = self
                .items
                .profile_cages
                .get(&entry.slot)
                .and_then(|pending| pending.instance)
                .context("missing physical BN chicken cage")?;
            let actor = entry.cat.actor(
                self.map.catalog(),
                self.player,
                0x626e_6361_6765_0000 ^ id ^ u64::from(save.turn),
            )?;
            captured.push((id, actor));
        }
        self.enable_imported_cat_carriers(captured)?;
        self.items.profile_cages.clear();
        Ok(())
    }
}
