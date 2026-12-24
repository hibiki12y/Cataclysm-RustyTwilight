//! BN writes the whole creature into a physical item's `contained_json`
//! variable. Quest chicken cages resolve to `caged_animals`; other carriers
//! resolve to `carried_animals` and enter `World::carriers` with fresh slots.
use super::{
    nearby::{ContainedAnimal, ContainedCat, UNPLACED},
    BnSave, Inventory, StartingItem, World,
};
use crate::{
    world::{
        carriers::{Occupant, CAPTURE},
        gates,
    },
    Catalog,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeSet, sync::Arc};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Occupied {
    slot: usize,
    pub(super) cat: ContainedCat,
}

/// Where an imported general carrier sits inside the normalized save.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub(in crate::world) enum CarrierPlace {
    Profile(Vec<usize>),
    Ground {
        zone: usize,
        stack: usize,
        path: Vec<usize>,
    },
}

/// A ground carrier recorded while reading one `Nearby` area, before floors
/// are sorted and assigned final zone indices.
#[derive(Clone, Debug)]
pub(super) struct LocalCarrier {
    pub(super) stack: usize,
    pub(super) path: Vec<usize>,
    pub(super) animal: ContainedAnimal,
}

/// One general animal carrier and its normalized occupant.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Carried {
    pub(super) place: CarrierPlace,
    pub(super) animal: ContainedAnimal,
}

/// Construction-only mapping from an emitted physical item ID to the
/// normalized `carried_animals` entry it represents.
#[derive(Clone, Debug)]
pub(in crate::world) struct PendingCarrier {
    pub(in crate::world) index: usize,
    pub(in crate::world) zone: String,
    pub(in crate::world) instance: u64,
}

/// Check optional carrier display metadata cached by BN (`contained_name`,
/// `weight`). Missing values are allowed; runtime derives name and mass.
pub(super) fn check_carrier_vars(vars: &Value) -> Result<()> {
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
    Ok(())
}

/// True when a top-level `chicken_cage` holds a mission cat (`mon_cat` with
/// `mission_id > 0`). Non-quest cats in carriers route through `carried_animals`.
fn is_quest_cat_json(text: &str) -> bool {
    let Ok(raw) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    raw["typeid"] == "mon_cat" && raw["mission_id"].as_i64().is_some_and(|id| id > 0)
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
            return self.in_profile_slot(slot, |inv| inv.item(raw, flag, 0));
        };
        let is_cage = raw["typeid"] == "chicken_cage";
        let quest_cat =
            is_cage && (!self.carriers_enabled || value.as_str().is_some_and(is_quest_cat_json));
        if self.native_world && quest_cat {
            check_carrier_vars(vars)?;
            let cat =
                ContainedCat::read(value.as_str().context("invalid BN contained_json")?, self)?;
            let mut shell = raw.clone();
            let fields = shell["item_vars"]
                .as_object_mut()
                .context("missing BN cage variables")?;
            fields.remove("contained_json");
            fields.remove("contained_name");
            let gear = self.without_carrier_path(|inv| inv.item(&shell, flag, 0))?;
            occupied.push(Occupied { slot, cat });
            return Ok(gear);
        }
        ensure!(
            self.native_world && self.carriers_enabled,
            "unsupported BN animal carrier"
        );
        self.in_profile_slot(slot, |inv| inv.item(raw, flag, 0))
    }
}

fn item_at_path<'a>(mut items: &'a [StartingItem], path: &[usize]) -> Option<&'a StartingItem> {
    let (&first, rest) = path.split_first()?;
    let mut current = items.get(first)?;
    for &step in rest {
        items = &current.contents;
        current = items.get(step)?;
    }
    Some(current)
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

    fn carrier_item(&self, place: &CarrierPlace) -> Option<&StartingItem> {
        match place {
            CarrierPlace::Profile(path) => item_at_path(&self.profile.items, path),
            CarrierPlace::Ground { zone, stack, path } => {
                let area = self.native_areas().nth(*zone)?;
                let items = &area.ground.get(*stack)?.1;
                item_at_path(items, path)
            }
        }
    }

    pub(super) fn validate_carried_structure(&self) -> Result<()> {
        if self.carried_animals.is_empty() {
            return Ok(());
        }
        ensure!(
            self.has_world() && self.in_wave(gates::ANIMAL_CARRIER_IMPORT),
            "invalid BN animal carrier revision"
        );
        let mut seen = BTreeSet::new();
        for entry in &self.carried_animals {
            ensure!(
                seen.insert(&entry.place),
                "duplicate BN animal carrier slot"
            );
            let gear = self
                .carrier_item(&entry.place)
                .context("missing BN animal carrier slot")?;
            ensure!(
                gear.count == 1
                    && gear.container.is_none()
                    && gear.contents.is_empty()
                    && entry.animal.valid_structure(self.turn),
                "invalid BN animal carrier entry"
            );
        }
        Ok(())
    }

    pub(super) fn validate_carried_animals(&self, data: &Catalog) -> Result<()> {
        self.validate_carried_structure()?;
        for entry in &self.carried_animals {
            let gear = self
                .carrier_item(&entry.place)
                .context("missing BN animal carrier slot")?;
            let def = data
                .item_definition(&gear.id)
                .with_context(|| format!("unknown BN carrier item {}", gear.id))?;
            let capacity = def
                .creature_capacity
                .filter(|_| def.use_actions.contains(CAPTURE))
                .with_context(|| format!("item {} is not a BN animal carrier", gear.id))?;
            ensure!(
                entry.animal.valid(self.turn, data, capacity),
                "invalid BN animal carrier occupant"
            );
        }
        Ok(())
    }

    pub(in crate::world) fn profile_carrier_targets(
        &self,
    ) -> std::collections::BTreeMap<Vec<usize>, usize> {
        self.carried_animals
            .iter()
            .enumerate()
            .filter_map(|(idx, entry)| match &entry.place {
                CarrierPlace::Profile(path) => Some((path.clone(), idx)),
                CarrierPlace::Ground { .. } => None,
            })
            .collect()
    }

    pub(in crate::world) fn ground_carrier_targets(
        &self,
        zone: usize,
        stack: usize,
    ) -> std::collections::BTreeMap<Vec<usize>, usize> {
        self.carried_animals
            .iter()
            .enumerate()
            .filter_map(|(idx, entry)| match &entry.place {
                CarrierPlace::Ground {
                    zone: z,
                    stack: s,
                    path,
                } if *z == zone && *s == stack => Some((path.clone(), idx)),
                _ => None,
            })
            .collect()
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
        self.enable_native_carried_animals(save)?;
        Ok(())
    }

    /// Attach imported general animal carriers into `World::carriers` with
    /// fresh per-zone monster slots.
    fn enable_native_carried_animals(&mut self, save: &BnSave) -> Result<()> {
        let pending = std::mem::take(&mut self.items.pending_carriers);
        if save.carried_animals.is_empty() {
            ensure!(pending.is_empty(), "unexpected pending BN animal carrier");
            return Ok(());
        }
        save.validate_carried_animals(self.map.catalog())?;
        ensure!(
            self.carriers_possible(),
            "BN animal carriers require carrier rules"
        );
        ensure!(
            pending.len() == save.carried_animals.len(),
            "mismatched physical BN animal carriers"
        );
        let mut seen = BTreeSet::new();
        for item in pending {
            ensure!(
                seen.insert(item.index),
                "duplicate physical BN animal carrier"
            );
            let entry = save
                .carried_animals
                .get(item.index)
                .context("invalid BN animal carrier index")?;
            let slot = self.next_monster_slot_in(&item.zone);
            let actor = entry.animal.actor(
                self.map.catalog(),
                UNPLACED,
                slot,
                0x626e_6361_7272_0000 ^ item.instance ^ u64::from(save.turn),
            )?;
            let present = self.items.set_apart(item.instance)
                || self.is_nested(item.instance)
                || self
                    .zones
                    .parked
                    .get(&item.zone)
                    .is_some_and(|z| z.ground.has_single(item.instance));
            ensure!(present, "missing physical BN animal carrier");
            Arc::make_mut(&mut self.carriers).insert(
                item.instance,
                Occupant {
                    zone: item.zone,
                    caught_at: 0,
                    actor,
                },
            );
        }
        self.validate_carriers()?;
        Ok(())
    }
}
