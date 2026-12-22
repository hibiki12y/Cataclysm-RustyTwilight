//! target_first is the other clip's world tile, target_second the other
//! vehicle's pivot. Never infer a connection from proximity or name alone.
use super::super::{Abs, BnSave, Nearby};
use super::{Inventory, Parked, StartingItem, Vehicle, World};
use crate::vehicles::VehicleCable;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Targets {
    target_first_x: Option<i32>,
    target_first_y: Option<i32>,
    target_first_z: Option<i32>,
    target_second_x: Option<i32>,
    target_second_y: Option<i32>,
    target_second_z: Option<i32>,
}

impl Targets {
    pub(super) fn endpoints(&self) -> Option<(Abs, Abs)> {
        Some((
            [
                self.target_first_x?,
                self.target_first_y?,
                self.target_first_z?,
            ],
            [
                self.target_second_x?,
                self.target_second_y?,
                self.target_second_z?,
            ],
        ))
    }
}

#[derive(Debug, Clone)]
pub(super) struct Clip {
    pub mount: [i16; 2],
    pub remote: Abs,
    pub pivot: Abs,
    pub spool: StartingItem,
}

/// Each original item appears twice in BN. Retain one item and reference
/// the second vehicle by its index in this area, before fleet ids exist.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Cable {
    other: usize,
    mount: [i16; 2],
    remote: [i16; 2],
    spool: StartingItem,
}

impl Parked {
    pub(in crate::world::bn_save) fn cable_items(&self) -> impl Iterator<Item = &StartingItem> {
        self.cables.iter().map(|c| &c.spool)
    }
}

impl Nearby {
    pub(in crate::world::bn_save::nearby) fn resolve_vehicle_cables(
        &mut self,
        inventory: &mut Inventory<'_>,
    ) -> Result<()> {
        if self.fleet.iter().all(|v| v.clips.is_empty()) {
            return Ok(());
        }
        let mut clips = Vec::new();
        let mut by_location = HashMap::new();
        for (idx, car) in self.fleet.iter().enumerate() {
            let v = car.chassis(0);
            for clip in &car.clips {
                let Some((at, to)) = v.position(clip.mount).zip(self.local(clip.remote)) else {
                    inventory
                        .warnings
                        .insert("A power cable beyond this BN area was left disconnected.".into());
                    continue;
                };
                ensure!(
                    by_location.insert((at, to), clips.len()).is_none(),
                    "duplicate BN power cable endpoint"
                );
                clips.push((idx, at, to, clip));
            }
        }
        let mut links = vec![];
        for &(idx, at, to, clip) in &clips {
            let Some(&match_index) = by_location.get(&(to, at)) else {
                inventory
                    .warnings
                    .insert("An unmatched BN power cable was left disconnected.".into());
                continue;
            };
            let (other, _, _, back) = clips[match_index];
            ensure!(
                idx != other
                    && self.local(clip.pivot) == Some(self.fleet[other].origin)
                    && self.local(back.pivot) == Some(self.fleet[idx].origin)
                    && clip.spool == back.spool,
                "inconsistent BN power cable endpoints"
            );
            if idx < other {
                links.push((
                    idx,
                    Cable {
                        other,
                        mount: clip.mount,
                        remote: back.mount,
                        spool: clip.spool.clone(),
                    },
                ));
            }
        }
        for (idx, link) in links {
            self.fleet[idx].cables.push(link);
        }
        for v in &mut self.fleet {
            v.clips.clear();
        }
        Ok(())
    }

    pub(in crate::world::bn_save::nearby) fn validate_vehicle_cables(&self) -> Result<()> {
        let mut links = HashSet::new();
        for (i, v) in self.fleet.iter().enumerate() {
            for link in &v.cables {
                ensure!(
                    i < link.other
                        && links.len() < 4096
                        && links.insert((i, link.other))
                        && v.parts.iter().any(|p| p.offset == link.mount)
                        && self
                            .fleet
                            .get(link.other)
                            .is_some_and(|b| b.parts.iter().any(|p| p.offset == link.remote))
                        && link.spool
                            == StartingItem {
                                id: link.spool.id.clone(),
                                count: 1,
                                mission_uid: link.spool.mission_uid,
                                damage: link.spool.damage,
                                charges: link.spool.charges,
                                native: link.spool.native.clone(),
                                ..Default::default()
                            },
                    "invalid imported vehicle cable"
                );
            }
        }
        Ok(())
    }

    pub(in crate::world::bn_save::nearby) fn materialize_cables(
        &self,
        world: &mut World<'_>,
        fleet: &mut [Vehicle],
    ) -> Result<()> {
        for (i, car) in self.fleet.iter().enumerate() {
            for link in &car.cables {
                let b = fleet
                    .get(link.other)
                    .context("unknown BN power cable endpoint")?;
                let items =
                    world.place_bn_stack(world.player(), std::slice::from_ref(&link.spool))?;
                let [item] = items.as_slice() else {
                    anyhow::bail!("invalid BN cable item")
                };
                world.import_vehicle_cable(VehicleCable {
                    a: fleet[i].id,
                    b: b.id,
                    mount_a: link.mount,
                    mount_b: link.remote,
                    item: *item,
                    cable: link.spool.id.clone(),
                    reach: 0,
                })?;
            }
        }
        if world.vehicle_refrigeration_enabled() {
            for (i, car) in self.fleet.iter().enumerate() {
                if car.enabled_coolers().next().is_some()
                    && car.battery_j == 0
                    && world.imported_cable_power(fleet, fleet[i].id)
                {
                    fleet[i].cooling_parts.extend(car.enabled_coolers());
                }
            }
        }
        Ok(())
    }
}

impl BnSave {
    pub fn has_vehicle_cables(&self) -> bool {
        self.native_areas()
            .any(|area| area.fleet.iter().any(|v| !v.cables.is_empty()))
    }
}
